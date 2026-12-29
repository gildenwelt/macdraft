//! One open map in one window. Drawing happens on a thread of its own. Input only changes the state
//! and wakes that thread, so it always draws the newest view and never works off old ones.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use macdraft_core::library::Library;
use macdraft_core::map::{MapFile, FORMAT};
use macdraft_core::replace::{self, Choices, Replaced, Replacements};
use macdraft_core::report::{self, MissingGroup};
use macdraft_core::scene::{Scene, SceneOptions, CELL};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_render::{
    Area, Composition, ExportError, ExportOptions, Frame, Images, Presented, Renderer, Selection,
    Viewport, Window,
};

use crate::editing::Editing;
use crate::export_job::{ExportJob, ExportRequest, Material};
use crate::settings::{MapState, Place};
use crate::trace::{self, TraceState};
use crate::view::View;
use crate::workspace::{lock, Observer, Workspace};

/// Pixels per map unit and point at which a single element is easy to see.
const REVEAL_SCALE: f64 = 0.4;
/// Time until the next attempt if the system was not ready for a picture.
const RETRY: Duration = Duration::from_millis(30);

/// Pictures of this time count for `Performance`.
const MEASURED: Duration = Duration::from_secs(2);
/// Width of the frame around a chosen area in points.
const FRAME: f64 = 2.0;

/// Where finished pictures go.
pub trait Output: Send {
    fn present(&mut self, frame: &Frame) -> Presented;
}

impl Output for Window {
    fn present(&mut self, frame: &Frame) -> Presented {
        Window::present(self, frame)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LevelName {
    pub index: u32,
    pub label: String,
}

/// What does not change while a map is open.
#[derive(Debug, Clone, PartialEq)]
pub struct MapInfo {
    /// Size in cells.
    pub width: u32,
    pub height: u32,
    /// Topmost level first.
    pub levels: Vec<LevelName>,
    /// The map was written by an older version of the original program.
    pub is_old_format: bool,
    /// Number of things in the file that were not understood.
    pub issues: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// The packs are still being searched.
    WaitingForPacks,
    /// The level is being prepared. A level shown before stays visible.
    Preparing,
    Ready,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub phase: Phase,
    /// Grows when `Session::missing` may have changed.
    pub revision: u64,
    /// Grows when `Session::chosen` may have changed.
    pub selection: u64,
    /// Grows when `Session::trace` may have changed.
    pub trace: u64,
    pub level: Option<u32>,
    /// The level that is visible below it.
    pub below: Option<u32>,
    pub composition: Composition,
    pub grid: bool,
    /// Pixels per map unit, 1 is the actual size.
    pub scale: f64,
    /// Finer textures are on their way.
    pub is_loading: bool,
    /// Textures of the visible levels drawn as placeholders.
    pub missing: Vec<String>,
    /// Images that exist but cannot be read, with the reason.
    pub failed: BTreeMap<String, String>,
    /// Elements of the visible levels that cannot be drawn completely, by kind.
    pub not_drawn: BTreeMap<String, usize>,
    /// Fonts of the visible levels that are replaced by another one.
    pub missing_fonts: Vec<String>,
}

/// How fast the window is (REQ-016). Times are in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Performance {
    /// From opening the map, or from the end of the search for packs if that was later, to the
    /// first complete picture.
    pub opening: Option<f64>,
    /// Pictures of the last two seconds, without waiting for the screen.
    pub pictures: usize,
    pub mean: f64,
    pub longest: f64,
}

/// The user is choosing a part of the map.
pub(crate) struct Choice {
    /// Where the pointer was pressed, in map units.
    start: Option<Vec2>,
    area: Option<Area>,
}

struct Prepared {
    scene: Arc<Scene>,
    below: Option<Arc<Scene>>,
    images: Arc<Images>,
}

pub(crate) struct State {
    pub status: Status,
    pub view: View,
    /// What the window starts with once it is known.
    start: Option<MapState>,
    /// Screen pixels per point, nothing before the window is known.
    pub density: Option<f64>,
    pub choice: Option<Choice>,
    pub editing: Editing,
    /// Beginning of the work for the first picture.
    began: Instant,
    opening: Option<Duration>,
    /// Whether the drawing thread measures. It then waits for the graphics card.
    is_measuring: bool,
    /// When pictures were finished and how long they took.
    pictures: VecDeque<(Instant, Duration)>,
    pub images: Option<(Arc<Library>, Arc<Images>)>,
    /// Textures chosen for missing ones.
    replacements: Replacements,
    /// A choice that is not kept yet: the missing texture and what to draw instead, if anything.
    trial: Option<(TextureRef, Option<TextureRef>)>,
    /// Everything that was tried, to forget the faults of images that are no longer used.
    tried: BTreeSet<TextureRef>,
    /// The replacements that have an effect, for the images above.
    pub replaced: Arc<Vec<Replaced>>,
    /// Missing textures of the whole map, for the images above.
    missing: Arc<Vec<MissingGroup>>,
    /// The choice of the level below for each level.
    below: HashMap<u32, u32>,
    /// The levels prepared last, for the images above. At most two.
    pub scenes: Vec<(u32, Arc<Scene>)>,
    /// Textures of the visible levels that no pack contains.
    placeholders: BTreeSet<String>,
    /// What an export of a level would show differently, by kind. Nothing while it is being found
    /// out.
    pub gaps: HashMap<u32, Option<BTreeMap<String, usize>>>,
    /// Counts the preparations, so that only the last one has an effect.
    preparation: u64,
    /// An edited level is being prepared, and whether it has changed again since.
    is_updating: bool,
    is_outdated: bool,
    prepared: Option<Prepared>,
    attach: Option<Box<dyn Output>>,
    detach: bool,
    is_attached: bool,
    redraw: bool,
    close: bool,
    /// The drawing thread has ended.
    is_finished: bool,
    /// Lights are being placed: the window shows them, whatever the composition says (REQ-027).
    is_lighting_forced: bool,
    /// The picture over the map to draw after (REQ-040).
    pub(crate) trace: TraceState,
    /// The map was resized: the place shown no longer fits it (REQ-041).
    pub(crate) forget_place: bool,
    /// The levels were created, deleted or ordered anew: the level the next window shows, which
    /// has another index in the new map (REQ-046).
    pub(crate) moved_level: Option<u32>,
}

pub(crate) struct Shared {
    pub workspace: Workspace,
    /// Is replaced as a whole when the map is edited. Size and levels stay the same.
    map: Mutex<Arc<MapFile>>,
    /// The map is remembered by the name of its file.
    file: Mutex<Option<String>>,
    pub state: Mutex<State>,
    /// For the drawing thread.
    work: Condvar,
    /// For those who wait for the drawing thread.
    done: Condvar,
    observer: Observer,
}

pub struct Session {
    pub(crate) shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    /// The observer is called when `status` has changed. With the name of its file a map appears as
    /// it was left (REQ-014).
    pub fn new(
        workspace: &Workspace,
        map: Arc<MapFile>,
        file: Option<String>,
        observer: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let size = Vec2::new(f64::from(map.world.width), f64::from(map.world.height)) * CELL;
        let view = View::new(size);
        let start = file.as_ref().and_then(|file| workspace.settings().map(file));
        let exists = |index: &u32| map.world.levels.iter().any(|level| level.index == *index);
        let current = map.current_level().map(|level| level.index);
        let level = start.as_ref().and_then(|s| s.level).filter(exists).or(current);
        let below: HashMap<u32, u32> = start
            .iter()
            .flat_map(|s| &s.below)
            .map(|(a, b)| (*a, *b))
            .filter(|(level, below)| level != below && exists(level) && exists(below))
            .collect();
        let replacements = start.as_ref().map(|s| s.replacements.clone()).unwrap_or_default();
        let trace = match &start {
            Some(start) => start.trace.clone(),
            None => trace::of_map(&map),
        };
        let state = State {
            status: Status {
                phase: Phase::WaitingForPacks,
                revision: 0,
                selection: 0,
                trace: 0,
                level,
                below: level.and_then(|level| below.get(&level).copied()),
                composition: start.clone().map(|s| s.composition.into()).unwrap_or_default(),
                grid: start.as_ref().is_some_and(|s| s.grid),
                scale: view.scale(),
                is_loading: false,
                missing: Vec::new(),
                failed: BTreeMap::new(),
                not_drawn: BTreeMap::new(),
                missing_fonts: Vec::new(),
            },
            view,
            start,
            density: None,
            choice: None,
            editing: Editing::default(),
            began: Instant::now(),
            opening: None,
            is_measuring: false,
            pictures: VecDeque::new(),
            images: None,
            replacements,
            trial: None,
            tried: BTreeSet::new(),
            replaced: Arc::default(),
            missing: Arc::default(),
            below,
            scenes: Vec::new(),
            placeholders: BTreeSet::new(),
            gaps: HashMap::new(),
            preparation: 0,
            is_updating: false,
            is_lighting_forced: false,
            is_outdated: false,
            prepared: None,
            attach: None,
            detach: false,
            is_attached: false,
            redraw: false,
            close: false,
            is_finished: false,
            trace: TraceState::new(trace),
            forget_place: false,
            moved_level: None,
        };
        let shared = Arc::new(Shared {
            workspace: workspace.clone(),
            map: Mutex::new(map),
            file: Mutex::new(file),
            state: Mutex::new(state),
            work: Condvar::new(),
            done: Condvar::new(),
            observer: Arc::new(observer),
        });
        workspace.register(&shared);
        let for_thread = shared.clone();
        let thread = std::thread::Builder::new()
            .name("macdraft-draw".into())
            // The compiler for shaders needs more than the default of some systems.
            .stack_size(8 << 20)
            .spawn(move || for_thread.run())
            .ok();
        if thread.is_none() {
            let mut state = lock(&shared.state);
            state.is_finished = true;
            state.status.phase = Phase::Failed("the system refuses to start a thread".into());
        }
        shared.use_library();
        shared.load_trace();
        Self { shared, thread }
    }

    pub fn info(&self) -> MapInfo {
        let map = self.shared.map();
        let name = |level: &macdraft_core::map::Level| LevelName {
            index: level.index,
            label: level.label.clone(),
        };
        MapInfo {
            width: map.world.width,
            height: map.world.height,
            levels: map.world.levels.iter().map(name).collect(),
            is_old_format: map.world.format < FORMAT,
            issues: map.issues.len(),
        }
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.state).status.clone()
    }

    /// Connects a window. One that was connected before is released.
    pub fn attach(&self, output: Box<dyn Output>) {
        self.detach();
        self.shared.change(|state| {
            if !state.is_finished {
                state.attach = Some(output);
                state.is_attached = true;
            }
        });
    }

    /// Releases the window. Afterwards nothing draws into it any more.
    pub fn detach(&self) {
        let shared = &self.shared;
        let mut state = lock(&shared.state);
        if !state.is_attached || state.is_finished {
            return;
        }
        state.detach = true;
        shared.work.notify_all();
        while state.is_attached && !state.is_finished {
            state = shared.done.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Size of the window in pixels, and the number of pixels per point.
    pub fn resize(&self, width: f64, height: f64, density: f64) {
        let density = if density.is_finite() && density > 0.0 { density } else { 1.0 };
        let map = self.shared.map();
        let header = &map.header;
        self.shared.change(|state| {
            let before = state.density.replace(density);
            state.view.resize(width, height);
            match before {
                // The stored zoom counts map units per point.
                None => {
                    if let Some(start) = state.start.take() {
                        if let Some(Place { x, y, scale }) = start.place {
                            state.view.show(Vec2::new(x, y), scale * density);
                        }
                    } else if let (Some(center), Some(zoom)) =
                        (header.camera_position, header.camera_zoom)
                    {
                        state.view.show(center, density / zoom);
                    }
                }
                // On another screen everything keeps its size.
                Some(before) if before != density => {
                    let middle = state.view.window() * 0.5;
                    state.view.zoom(density / before, middle);
                }
                Some(_) => {}
            }
        });
    }

    pub fn pan(&self, by: Vec2) {
        self.shared.change(|state| state.view.pan(by));
    }

    pub fn zoom(&self, factor: f64, at: Vec2) {
        self.shared.change(|state| state.view.zoom(factor, at));
    }

    /// Zooms around the middle of the window.
    pub fn zoom_by(&self, factor: f64) {
        self.shared.change(|state| state.view.zoom(factor, state.view.window() * 0.5));
    }

    pub fn actual_size(&self) {
        self.shared.change(|state| state.view.zoom_to(1.0, state.view.window() * 0.5));
    }

    pub fn fit(&self) {
        self.shared.change(|state| state.view.fit());
    }

    /// Position in cells below a point of the window, or nothing outside the map.
    pub fn cell(&self, at: Vec2) -> Option<Vec2> {
        lock(&self.shared.state).view.cell(at)
    }

    /// Darkens everything around an area, or around nothing, until `stop_choosing`.
    pub fn start_choosing(&self, area: Option<Area>) {
        self.stop_placing();
        self.shared.change(|state| state.choice = Some(Choice { start: None, area }));
    }

    pub fn stop_choosing(&self) {
        self.shared.change(|state| state.choice = None);
    }

    /// The pointer was pressed at a point of the window to choose an area.
    pub fn begin_area(&self, at: Vec2) {
        self.shared.change(|state| {
            let at = state.view.map_position(at);
            if let Some(choice) = &mut state.choice {
                *choice = Choice { start: Some(at), area: None };
            }
        });
    }

    /// The pointer was moved. Returns all cells touched since `begin_area`, if there are any.
    pub fn extend_area(&self, at: Vec2) -> Option<Area> {
        let map = self.shared.map();
        let world = &map.world;
        let mut area = None;
        self.shared.change(|state| {
            let at = state.view.map_position(at);
            if let Some(Choice { start: Some(start), area: chosen }) = &mut state.choice {
                area = cells(*start, at, (world.width, world.height));
                *chosen = area;
            }
        });
        area
    }

    /// Measuring costs a little, so it has to be wanted.
    pub fn set_measuring(&self, is_measuring: bool) {
        let mut state = lock(&self.shared.state);
        state.is_measuring = is_measuring;
        state.pictures.clear();
    }

    pub fn performance(&self) -> Performance {
        let state = lock(&self.shared.state);
        let milliseconds = |time: Duration| time.as_secs_f64() * 1000.0;
        let recent = state.pictures.iter().filter(|(at, _)| at.elapsed() < MEASURED);
        let times: Vec<f64> = recent.map(|(_, time)| milliseconds(*time)).collect();
        Performance {
            opening: state.opening.map(milliseconds),
            pictures: times.len(),
            mean: times.iter().sum::<f64>() / times.len().max(1) as f64,
            longest: times.iter().copied().fold(0.0, f64::max),
        }
    }

    /// Missing textures of the whole map with the places where they are used (REQ-003).
    pub fn missing(&self) -> Arc<Vec<MissingGroup>> {
        lock(&self.shared.state).missing.clone()
    }

    /// Missing textures that are replaced by others at the moment (REQ-017).
    pub fn replaced(&self) -> Arc<Vec<Replaced>> {
        lock(&self.shared.state).replaced.clone()
    }

    /// Textures that can be drawn instead of a missing one. Takes a moment with many packs. Nothing
    /// while the packs are still being searched.
    pub fn choices(&self, missing: &TextureRef, search: &str, pack: Option<&str>) -> Choices {
        let Some(library) = self.shared.workspace.library() else { return Choices::default() };
        let kinds = replace::fitting(&self.shared.map(), missing);
        replace::choices(&library, &kinds, missing, search, pack)
    }

    /// Draws another texture instead of a missing one, or the placeholder again, until
    /// `keep_replacement` or `discard_replacement`.
    pub fn try_replacement(&self, missing: TextureRef, chosen: Option<TextureRef>) {
        self.shared.replace(|state| {
            state.tried.extend(chosen.clone());
            state.trial = Some((missing, chosen));
        });
    }

    pub fn keep_replacement(&self) {
        self.shared.replace(|state| {
            state.replacements = state.replacements_shown();
            state.trial = None;
        });
        self.shared.remember();
    }

    pub fn discard_replacement(&self) {
        self.shared.replace(|state| state.trial = None);
    }

    /// Shows a place on a level. Without a position only the level changes.
    pub fn reveal(&self, level: u32, position: Option<Vec2>) {
        self.select_level(level);
        if let Some(position) = position {
            self.shared.change(|state| {
                let scale = state.view.scale().max(REVEAL_SCALE * state.density.unwrap_or(1.0));
                state.view.show(position, scale);
            });
        }
    }

    /// What an export of a level would show differently: elements that are not complete, and
    /// replaced fonts. For a level that was not visible yet, this is found out in the background;
    /// the observer is called afterwards.
    pub fn not_drawn(&self, level: u32) -> BTreeMap<String, usize> {
        let (library, images, replacements) = {
            let mut state = lock(&self.shared.state);
            if let Some(known) = state.gaps.get(&level) {
                return known.clone().unwrap_or_default();
            }
            let Some((library, images)) = state.images.clone() else { return BTreeMap::new() };
            state.gaps.insert(level, None);
            (library, images, state.replacements_shown())
        };
        let shared = self.shared.clone();
        let edited = shared.map();
        std::thread::spawn(move || {
            let build = || {
                let replaced = replace::replaced(&edited, &library, &replacements);
                let map = replace::apply(&edited, &replaced);
                let level = map.world.levels.iter().find(|l| l.index == level)?;
                let options = SceneOptions { grid: false };
                Some(gaps(&Scene::build(&map, level, &library, &*images, options)))
            };
            let found = catch_unwind(AssertUnwindSafe(build)).ok().flatten();
            {
                let mut state = lock(&shared.state);
                // New packs or another replacement may have arrived meanwhile.
                let is_current =
                    state.images.as_ref().is_some_and(|(known, _)| Arc::ptr_eq(known, &library))
                        && state.replacements_shown() == replacements
                        && Arc::ptr_eq(&shared.map(), &edited);
                if !is_current {
                    return;
                }
                state.gaps.insert(level, Some(found.unwrap_or_default()));
            }
            (shared.observer)();
        });
        BTreeMap::new()
    }

    /// Size in pixels of an exported image, or why it is not possible.
    pub fn export_size(&self, options: &ExportOptions) -> Result<(u32, u32), ExportError> {
        let map = self.shared.map();
        options.size(map.world.width, map.world.height)
    }

    /// Starts an export. Nothing while the packs are still being searched.
    pub fn export(
        &self,
        request: ExportRequest,
        observer: impl Fn() + Send + Sync + 'static,
    ) -> Option<ExportJob> {
        let ((library, images), replacements) = {
            let state = lock(&self.shared.state);
            (state.images.clone()?, state.replacements_shown())
        };
        let workspace = self.shared.workspace.clone();
        // The image shows the same as the window.
        let map = self.shared.map();
        let replaced = replace::replaced(&map, &library, &replacements);
        let map = replace::apply(&map, &replaced);
        let material = Material { workspace, map, library, images };
        Some(ExportJob::start(material, request, observer))
    }

    pub fn set_grid(&self, grid: bool) {
        self.shared.change(|state| state.status.grid = grid);
    }

    /// The level that was chosen to be visible below another one.
    pub fn below(&self, level: u32) -> Option<u32> {
        lock(&self.shared.state).below.get(&level).copied()
    }

    /// Shows another level below the current one, or none. The choice belongs to the current level.
    pub fn set_below(&self, below: Option<u32>) {
        let map = self.shared.map();
        let levels = &map.world.levels;
        {
            let mut state = lock(&self.shared.state);
            let Some(current) = state.status.level else { return };
            let is_possible =
                |index: u32| index != current && levels.iter().any(|level| level.index == index);
            if below == state.status.below || below.is_some_and(|index| !is_possible(index)) {
                return;
            }
            match below {
                Some(index) => state.below.insert(current, index),
                None => state.below.remove(&current),
            };
            state.status.below = below;
        }
        self.shared.remember();
        self.shared.prepare();
    }

    pub fn set_composition(&self, composition: Composition) {
        self.shared.change(|state| state.status.composition = composition.sanitized());
    }

    /// Shows the level lit in the window, but not in exports, while lights are being placed.
    pub fn force_lighting(&self, forced: bool) {
        self.shared.change(|state| state.is_lighting_forced = forced);
    }

    /// Marks lights while they can be chosen or placed.
    pub fn show_lights(&self, shown: bool) {
        self.shared.change(|state| state.editing.shows_lights = shown);
    }

    /// Draws again, for example because the window has become visible.
    pub fn redraw(&self) {
        self.shared.change(|_| ());
    }

    pub fn select_level(&self, index: u32) {
        if !self.shared.map().world.levels.iter().any(|level| level.index == index) {
            return;
        }
        let is_new = {
            let mut state = lock(&self.shared.state);
            state.status.below = state.below.get(&index).copied();
            let before = state.status.level.replace(index);
            let is_new = before != Some(index);
            if is_new {
                // What is being moved is put back.
                if state.editing.is_moving() {
                    state.scenes.retain(|(known, _)| Some(*known) != before);
                }
                state.editing.clear();
                state.status.selection += 1;
            }
            is_new
        };
        if is_new {
            self.shared.remember();
            self.shared.prepare();
        }
    }

    /// Moves down or, with a negative number, up in the list of levels.
    pub fn step_level(&self, by: i32) {
        let map = self.shared.map();
        let levels = &map.world.levels;
        let current = lock(&self.shared.state).status.level;
        let Some(at) = levels.iter().position(|level| Some(level.index) == current) else { return };
        let wanted = i64::try_from(at).unwrap_or(0) + i64::from(by);
        let wanted = usize::try_from(wanted.max(0)).unwrap_or(0).min(levels.len() - 1);
        self.select_level(levels[wanted].index);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        lock(&self.shared.state).close = true;
        self.shared.work.notify_all();
        if let Some(thread) = self.thread.take() {
            // Panics are handled on the thread itself.
            _ = thread.join();
        }
        self.shared.workspace.unregister();
    }
}

impl Shared {
    pub fn map(&self) -> Arc<MapFile> {
        lock(&self.map).clone()
    }

    pub fn set_map(&self, map: Arc<MapFile>) {
        *lock(&self.map) = map;
    }

    pub fn set_file(&self, file: Option<String>) {
        *lock(&self.file) = file;
        self.remember();
    }

    pub fn change(&self, change: impl FnOnce(&mut State)) {
        let is_changed = {
            let mut state = lock(&self.state);
            let before = state.status.clone();
            change(&mut state);
            state.status.scale = state.view.scale();
            state.redraw = true;
            state.status != before
        };
        self.work.notify_all();
        self.remember();
        if is_changed {
            (self.observer)();
        }
    }

    /// Keeps what the window shows for the next time.
    fn remember(&self) {
        let Some(file) = lock(&self.file).clone() else { return };
        let map = {
            let state = lock(&self.state);
            // Without a window there is nothing to remember yet.
            let Some(density) = state.density else { return };
            let place = |(center, scale): (Vec2, f64)| Place {
                x: center.x,
                y: center.y,
                scale: scale / density,
            };
            MapState {
                level: state.moved_level.or(state.status.level),
                place: state.view.place().map(place).filter(|_| !state.forget_place),
                grid: state.status.grid,
                // Indices of the old levels mean nothing in the new map.
                below: if state.moved_level.is_some() {
                    Default::default()
                } else {
                    state.below.iter().map(|(level, below)| (*level, *below)).collect()
                },
                composition: state.status.composition.into(),
                replacements: state.replacements.clone(),
                trace: state.trace.stored(),
            }
        };
        self.workspace.settings().set_map(&file, map);
    }

    /// Changes the replacements. If that makes a difference, the levels are prepared again. The
    /// images stay, so only new textures are loaded.
    fn replace(self: &Arc<Self>, change: impl FnOnce(&mut State)) {
        {
            let mut state = lock(&self.state);
            let before = state.replacements_shown();
            change(&mut state);
            if state.replacements_shown() == before {
                return;
            }
            state.scenes.clear();
            state.gaps.clear();
        }
        self.prepare();
    }

    /// Takes over the packs of the workspace, if there are new ones.
    pub(crate) fn use_library(self: &Arc<Self>) {
        let Some(library) = self.workspace.library() else { return };
        {
            let mut state = lock(&self.state);
            if state.images.as_ref().is_some_and(|(known, _)| Arc::ptr_eq(known, &library)) {
                return;
            }
            if state.images.is_none() {
                state.began = Instant::now();
            }
            let images = Arc::new(Images::new(self.map(), library.clone()));
            state.images = Some((library, images));
            state.scenes.clear();
            state.gaps.clear();
        }
        self.prepare();
    }

    /// Builds the scene of the chosen level again after an edit. While that is going on, further
    /// edits wait and are then handled together, so that pictures keep coming.
    pub fn prepare_again(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            let Some(level) = state.status.level.filter(|_| state.images.is_some()) else { return };
            state.scenes.retain(|(known, _)| *known != level);
            if state.is_updating {
                state.is_outdated = true;
                return;
            }
            state.is_updating = true;
            state.is_outdated = false;
        }
        self.prepare_for(true);
    }

    /// Builds the scene of the chosen level in the background.
    fn prepare(self: &Arc<Self>) {
        self.prepare_for(false);
    }

    fn finish_update(self: &Arc<Self>) {
        let is_outdated = {
            let mut state = lock(&self.state);
            state.is_updating = false;
            state.is_outdated
        };
        if is_outdated {
            self.prepare_again();
        }
    }

    fn prepare_for(self: &Arc<Self>, is_update: bool) {
        let (preparation, wanted, known, library, images, replacements, edited) = {
            let mut state = lock(&self.state);
            let Some((library, images)) = state.images.clone() else { return };
            if matches!(state.status.phase, Phase::Failed(_)) {
                state.is_updating = false;
                return;
            }
            state.preparation += 1;
            if !is_update {
                state.status.phase = Phase::Preparing;
            }
            let edited = state.editing.preview(self.map(), state.status.level);
            let wanted = (state.status.level, state.status.below);
            let replacements = state.replacements_shown();
            let known = state.scenes.clone();
            (state.preparation, wanted, known, library, images, replacements, edited)
        };
        if !is_update {
            (self.observer)();
        }
        let shared = self.clone();
        std::thread::spawn(move || {
            // Only new packs and replacements change the lists, but they are cheap compared to the
            // scene.
            let lists = catch_unwind(AssertUnwindSafe(|| {
                let replaced = replace::replaced(&edited, &library, &replacements);
                let map = replace::apply(&edited, &replaced);
                let missing = report::describe(&map, Some(&library)).missing.unwrap_or_default();
                (map, missing, replaced)
            }));
            let (map, missing, replaced) =
                lists.unwrap_or_else(|_| (edited.clone(), Vec::new(), Vec::new()));
            let levels = &map.world.levels;
            let build = |index: u32| {
                if let Some((_, scene)) = known.iter().find(|(known, _)| *known == index) {
                    return Some((index, scene.clone()));
                }
                let level = levels.iter().find(|level| level.index == index)?;
                // The renderer can hide the grid without a new scene.
                let options = SceneOptions { grid: true };
                let scene = Scene::build(&map, level, &library, &*images, options);
                Some((index, Arc::new(scene)))
            };
            let scenes = catch_unwind(AssertUnwindSafe(|| {
                Some((build(wanted.0?)?, wanted.1.and_then(&build)))
            }));
            {
                let mut state = lock(&shared.state);
                if state.preparation != preparation || state.is_finished {
                    drop(state);
                    if is_update {
                        shared.finish_update();
                    }
                    return;
                }
                if !is_update || *state.missing != missing || *state.replaced != replaced {
                    state.status.revision += 1;
                }
                state.missing = Arc::new(missing);
                state.replaced = Arc::new(replaced);
                match scenes {
                    Ok(Some((above, below))) => {
                        let status = &mut state.status;
                        status.phase = Phase::Ready;
                        let visible: Vec<_> =
                            [Some(above.clone()), below.clone()].into_iter().flatten().collect();
                        let mut missing = BTreeSet::new();
                        let mut fonts = BTreeSet::new();
                        status.not_drawn.clear();
                        for (_, scene) in &visible {
                            missing.extend(scene.missing.iter().map(|t| t.path().to_owned()));
                            for (kind, count) in &scene.not_drawn {
                                *status.not_drawn.entry((*kind).to_owned()).or_default() += count;
                            }
                        }
                        for (_, scene) in &visible {
                            fonts.extend(scene.missing_fonts.iter().cloned());
                        }
                        status.missing_fonts = fonts.into_iter().collect();
                        status.is_loading |= !is_update;
                        for (index, scene) in &visible {
                            state.gaps.insert(*index, Some(gaps(scene)));
                        }
                        state.placeholders = missing;
                        state.list_missing();
                        state.scenes = visible;
                        if state.is_outdated {
                            let level = state.status.level;
                            state.scenes.retain(|(known, _)| Some(*known) != level);
                        }
                        let (scene, below) = (above.1, below.map(|(_, scene)| scene));
                        state.prepared = Some(Prepared { scene, below, images });
                        state.redraw = true;
                    }
                    Ok(None) => state.status.phase = Phase::Failed("the map has no levels".into()),
                    Err(_) => {
                        let message = "the level cannot be prepared".to_owned();
                        state.status.phase = Phase::Failed(message);
                    }
                }
            }
            shared.update_frames();
            shared.work.notify_all();
            (shared.observer)();
            if is_update {
                shared.finish_update();
            }
        });
    }

    /// The drawing thread.
    fn run(self: Arc<Self>) {
        let result = catch_unwind(AssertUnwindSafe(|| self.draw_until_closed()));
        let error = match result {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error),
            Err(_) => Some("drawing failed".to_owned()),
        };
        let unused = {
            let mut state = lock(&self.state);
            state.is_finished = true;
            state.is_attached = false;
            if let Some(error) = &error {
                state.status.phase = Phase::Failed(error.clone());
            }
            state.attach.take()
        };
        drop(unused);
        self.done.notify_all();
        if error.is_some() {
            (self.observer)();
        }
    }

    fn draw_until_closed(self: &Arc<Self>) -> Result<(), String> {
        let mut output: Option<Box<dyn Output>> = None;
        let mut renderer: Option<(Arc<Images>, Renderer)> = None;
        let mut retry = false;
        loop {
            let (prepared, viewport, composition, is_measuring, marks, trace) = {
                let mut state = lock(&self.state);
                while !(state.close || state.detach || state.attach.is_some() || state.redraw) {
                    if retry {
                        let wait = self.work.wait_timeout(state, RETRY);
                        let (next, timeout) = wait.unwrap_or_else(|e| e.into_inner());
                        state = next;
                        state.redraw |= timeout.timed_out();
                    } else {
                        state = self.work.wait(state).unwrap_or_else(|e| e.into_inner());
                    }
                }
                retry = false;
                if state.close {
                    return Ok(());
                }
                if state.detach {
                    state.detach = false;
                    output = None;
                    // A window may have been given back before it was ever used.
                    state.attach = None;
                    state.is_attached = false;
                    self.done.notify_all();
                    continue;
                }
                if let Some(new) = state.attach.take() {
                    output = Some(new);
                }
                state.redraw = false;
                let mut composition = state.status.composition;
                composition.light |= state.is_lighting_forced;
                let marks = state.editing.marks(state.view.scale(), state.density.unwrap_or(1.0));
                let (prepared, viewport) = (state.prepared.take(), state.viewport());
                let trace = state.trace.shown();
                (prepared, viewport, composition, state.is_measuring, marks, trace)
            };
            if let Some(Prepared { scene, below, images }) = prepared {
                match &mut renderer {
                    Some((known, renderer)) if Arc::ptr_eq(known, &images) => {
                        renderer.set_scene(scene);
                        renderer.set_below(below);
                    }
                    _ => {
                        let gpu = self.workspace.gpu()?;
                        let mut new = Renderer::new(gpu, scene, images.clone(), Default::default());
                        new.set_below(below);
                        let shared = Arc::downgrade(self);
                        new.on_arrival(move || {
                            if let Some(shared) = shared.upgrade() {
                                shared.change(|_| ());
                            }
                        });
                        renderer = Some((images, new));
                    }
                }
            }
            if let Some((_, renderer)) = &mut renderer {
                renderer.set_composition(composition);
                renderer.set_marks(marks);
                renderer.set_trace(trace);
            }
            let (Some(output), Some((_, renderer)), Some(viewport)) =
                (&mut output, &mut renderer, viewport)
            else {
                continue;
            };
            renderer.set_budget(self.workspace.budget());
            let start = Instant::now();
            let frame = renderer.show(&viewport);
            let is_complete = frame.is_complete;
            if is_measuring {
                frame.finish().map_err(|e| e.to_string())?;
                let mut state = lock(&self.state);
                state.pictures.retain(|(at, _)| at.elapsed() < MEASURED);
                state.pictures.push_back((Instant::now(), start.elapsed()));
            }
            retry = output.present(&frame) == Presented::Again;
            self.report(renderer, is_complete);
            if is_complete {
                let mut state = lock(&self.state);
                let time = state.began.elapsed();
                state.opening.get_or_insert(time);
            }
        }
    }

    fn report(&self, renderer: &Renderer, is_complete: bool) {
        let is_changed = {
            let mut state = lock(&self.state);
            let failed: BTreeMap<String, String> = renderer
                .failed()
                .iter()
                .filter(|(texture, _)| !state.is_discarded(texture))
                .map(|(texture, error)| (texture.path().to_owned(), error.clone()))
                .collect();
            let status = &mut state.status;
            let before = status.is_loading;
            // While a level is being prepared, the picture still shows the one before.
            status.is_loading = !is_complete || status.phase == Phase::Preparing;
            let is_changed = status.is_loading != before || status.failed != failed;
            if status.failed != failed {
                status.failed = failed;
                state.list_missing();
            }
            is_changed
        };
        if is_changed {
            (self.observer)();
        }
    }
}

/// All cells touched by the rectangle between two points, as far as they lie on the map.
fn cells(a: Vec2, b: Vec2, (width, height): (u32, u32)) -> Option<Area> {
    let range = |a: f64, b: f64, limit: u32| {
        let cell = |value: f64| (value / CELL).clamp(0.0, f64::from(limit));
        let (low, high) = (cell(a.min(b)).floor() as u32, cell(a.max(b)).ceil() as u32);
        (high > low).then_some((low, high - low))
    };
    let ((x, width), (y, height)) = (range(a.x, b.x, width)?, range(a.y, b.y, height)?);
    Some(Area { x, y, width, height })
}

fn gaps(scene: &Scene) -> BTreeMap<String, usize> {
    let elements = scene.not_drawn.iter().map(|(kind, count)| ((*kind).to_owned(), *count));
    let fonts = scene.missing_fonts.len();
    elements.chain((fonts > 0).then(|| ("replaced_fonts".to_owned(), fonts))).collect()
}

impl State {
    /// With the choice that is not kept yet.
    fn replacements_shown(&self) -> Replacements {
        let mut shown = self.replacements.clone();
        match self.trial.clone() {
            Some((missing, Some(chosen))) => _ = shown.insert(missing, chosen),
            Some((missing, None)) => _ = shown.remove(&missing),
            None => {}
        }
        shown
    }

    /// Whether a texture was only tried.
    fn is_discarded(&self, texture: &TextureRef) -> bool {
        self.tried.contains(texture) && !self.replaced.iter().any(|r| r.chosen == *texture)
    }

    /// Unreadable images have a list of their own.
    fn list_missing(&mut self) {
        let failed = &self.status.failed;
        let missing = self.placeholders.iter().filter(|path| !failed.contains_key(*path));
        self.status.missing = missing.cloned().collect();
    }

    fn viewport(&self) -> Option<Viewport> {
        let density = self.density?;
        let (scale, window, origin) = (self.view.scale(), self.view.window(), self.view.origin());
        // On whole pixels images stay sharp at their actual size.
        let snap = |value: f64| (value * scale).round() / scale;
        Some(Viewport {
            origin: Vec2::new(snap(origin.x), snap(origin.y)),
            scale,
            width: window.x.round() as u32,
            height: window.y.round() as u32,
            grid: self.status.grid,
            selection: self.choice.as_ref().map(|choice| {
                let Area { x, y, width, height } =
                    choice.area.unwrap_or(Area { x: 0, y: 0, width: 0, height: 0 });
                let corner = |x: u32, y: u32| Vec2::new(f64::from(x), f64::from(y)) * CELL;
                // Without an area the frame lies far away.
                let shift = choice.area.map_or(Vec2::new(-1e6, -1e6), |_| Vec2::default());
                Selection {
                    corners: [corner(x, y) + shift, corner(x + width, y + height) + shift],
                    line: (FRAME * density).round().max(1.0),
                }
            }),
        })
    }
}
