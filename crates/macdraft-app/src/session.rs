//! One open map in one window. Drawing happens on a thread of its own. Input only changes the state
//! and wakes that thread, so it always draws the newest view and never works off old ones.

use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use macdraft_core::library::Library;
use macdraft_core::map::{MapFile, FORMAT};
use macdraft_core::report::{self, MissingGroup};
use macdraft_core::scene::{not_drawn, Scene, SceneOptions, CELL};
use macdraft_core::variant::Vec2;
use macdraft_render::{
    ExportError, ExportOptions, Frame, Images, Presented, Renderer, Viewport, Window,
};

use crate::export_job::{ExportJob, ExportRequest, Material};
use crate::view::View;
use crate::workspace::{lock, Observer, Workspace};

/// Pixels per map unit and point at which a single element is easy to see.
const REVEAL_SCALE: f64 = 0.4;
/// Time until the next attempt if the system was not ready for a picture.
const RETRY: Duration = Duration::from_millis(30);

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
    pub level: Option<u32>,
    pub grid: bool,
    /// Pixels per map unit, 1 is the actual size.
    pub scale: f64,
    /// Finer textures are on their way.
    pub is_loading: bool,
    /// Textures of the level drawn as placeholders.
    pub missing: Vec<String>,
    /// Images that exist but cannot be read, with the reason.
    pub failed: BTreeMap<String, String>,
    /// Elements of the level that cannot be drawn yet, by kind.
    pub not_drawn: BTreeMap<String, usize>,
}

struct Prepared {
    scene: Arc<Scene>,
    images: Arc<Images>,
}

struct State {
    status: Status,
    view: View,
    /// Screen pixels per point, nothing before the window is known.
    density: Option<f64>,
    images: Option<(Arc<Library>, Arc<Images>)>,
    /// Missing textures of the whole map, for the images above.
    missing: Arc<Vec<MissingGroup>>,
    /// Counts the preparations, so that only the last one has an effect.
    preparation: u64,
    prepared: Option<Prepared>,
    attach: Option<Box<dyn Output>>,
    detach: bool,
    is_attached: bool,
    redraw: bool,
    close: bool,
    /// The drawing thread has ended.
    is_finished: bool,
}

pub(crate) struct Shared {
    workspace: Workspace,
    map: Arc<MapFile>,
    state: Mutex<State>,
    /// For the drawing thread.
    work: Condvar,
    /// For those who wait for the drawing thread.
    done: Condvar,
    observer: Observer,
}

pub struct Session {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Session {
    /// The observer is called when `status` has changed.
    pub fn new(
        workspace: &Workspace,
        map: Arc<MapFile>,
        observer: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let size = Vec2::new(f64::from(map.world.width), f64::from(map.world.height)) * CELL;
        let view = View::new(size);
        let state = State {
            status: Status {
                phase: Phase::WaitingForPacks,
                revision: 0,
                level: map.current_level().map(|level| level.index),
                grid: false,
                scale: view.scale(),
                is_loading: false,
                missing: Vec::new(),
                failed: BTreeMap::new(),
                not_drawn: BTreeMap::new(),
            },
            view,
            density: None,
            images: None,
            missing: Arc::default(),
            preparation: 0,
            prepared: None,
            attach: None,
            detach: false,
            is_attached: false,
            redraw: false,
            close: false,
            is_finished: false,
        };
        let shared = Arc::new(Shared {
            workspace: workspace.clone(),
            map,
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
        Self { shared, thread }
    }

    pub fn info(&self) -> MapInfo {
        let map = &self.shared.map;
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
        let header = &self.shared.map.header;
        self.shared.change(|state| {
            let before = state.density.replace(density);
            state.view.resize(width, height);
            match before {
                // The stored zoom counts map units per point.
                None => {
                    if let (Some(center), Some(zoom)) = (header.camera_position, header.camera_zoom)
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

    /// Missing textures of the whole map with the places where they are used (REQ-003).
    pub fn missing(&self) -> Arc<Vec<MissingGroup>> {
        lock(&self.shared.state).missing.clone()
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

    /// Elements that will be missing in an export of a level.
    pub fn not_drawn(&self, level: u32) -> BTreeMap<String, usize> {
        let state = lock(&self.shared.state);
        // The scene knows more than the file alone.
        if state.status.level == Some(level) && state.status.phase == Phase::Ready {
            return state.status.not_drawn.clone();
        }
        let level = self.shared.map.world.levels.iter().find(|l| l.index == level);
        let counts = level.map(not_drawn).unwrap_or_default();
        counts.into_iter().map(|(kind, count)| (kind.to_owned(), count)).collect()
    }

    /// Size in pixels of an exported image, or why it is not possible.
    pub fn export_size(&self, options: &ExportOptions) -> Result<(u32, u32), ExportError> {
        options.size(self.shared.map.world.width, self.shared.map.world.height)
    }

    /// Starts an export. Nothing while the packs are still being searched.
    pub fn export(
        &self,
        request: ExportRequest,
        observer: impl Fn() + Send + Sync + 'static,
    ) -> Option<ExportJob> {
        let (library, images) = lock(&self.shared.state).images.clone()?;
        let (workspace, map) = (self.shared.workspace.clone(), self.shared.map.clone());
        let material = Material { workspace, map, library, images };
        Some(ExportJob::start(material, request, observer))
    }

    pub fn set_grid(&self, grid: bool) {
        self.shared.change(|state| state.status.grid = grid);
    }

    /// Draws again, for example because the window has become visible.
    pub fn redraw(&self) {
        self.shared.change(|_| ());
    }

    pub fn select_level(&self, index: u32) {
        if !self.shared.map.world.levels.iter().any(|level| level.index == index) {
            return;
        }
        let is_new = {
            let mut state = lock(&self.shared.state);
            state.status.level.replace(index) != Some(index)
        };
        if is_new {
            self.shared.prepare();
        }
    }

    /// Moves down or, with a negative number, up in the list of levels.
    pub fn step_level(&self, by: i32) {
        let levels = &self.shared.map.world.levels;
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
    fn change(&self, change: impl FnOnce(&mut State)) {
        let is_changed = {
            let mut state = lock(&self.state);
            let before = state.status.clone();
            change(&mut state);
            state.status.scale = state.view.scale();
            state.redraw = true;
            state.status != before
        };
        self.work.notify_all();
        if is_changed {
            (self.observer)();
        }
    }

    /// Takes over the packs of the workspace, if there are new ones.
    pub(crate) fn use_library(self: &Arc<Self>) {
        let Some(library) = self.workspace.library() else { return };
        {
            let mut state = lock(&self.state);
            if state.images.as_ref().is_some_and(|(known, _)| Arc::ptr_eq(known, &library)) {
                return;
            }
            let images = Arc::new(Images::new(self.map.clone(), library.clone()));
            state.images = Some((library, images));
        }
        self.prepare();
    }

    /// Builds the scene of the chosen level in the background.
    fn prepare(self: &Arc<Self>) {
        let (preparation, level, library, images) = {
            let mut state = lock(&self.state);
            let Some((library, images)) = state.images.clone() else { return };
            if matches!(state.status.phase, Phase::Failed(_)) {
                return;
            }
            state.preparation += 1;
            state.status.phase = Phase::Preparing;
            (state.preparation, state.status.level, library, images)
        };
        (self.observer)();
        let shared = self.clone();
        std::thread::spawn(move || {
            // Only new packs change the list, but it is cheap compared to the scene.
            let missing = catch_unwind(AssertUnwindSafe(|| {
                report::describe(&shared.map, Some(&library)).missing.unwrap_or_default()
            }));
            let levels = &shared.map.world.levels;
            let scene = catch_unwind(AssertUnwindSafe(|| {
                let level = levels.iter().find(|l| Some(l.index) == level)?;
                // The renderer can hide the grid without a new scene.
                let options = SceneOptions { grid: true };
                Some(Scene::build(&shared.map, level, &library, &*images, options))
            }));
            {
                let mut state = lock(&shared.state);
                if state.preparation != preparation || state.is_finished {
                    return;
                }
                state.status.revision += 1;
                state.missing = Arc::new(missing.unwrap_or_default());
                match scene {
                    Ok(Some(scene)) => {
                        let status = &mut state.status;
                        status.phase = Phase::Ready;
                        let missing = scene.missing.iter().map(|t| t.path().to_owned());
                        let failed = &status.failed;
                        status.missing = missing.filter(|t| !failed.contains_key(t)).collect();
                        let counts = scene.not_drawn.iter();
                        status.not_drawn = counts.map(|(k, n)| ((*k).to_owned(), *n)).collect();
                        status.is_loading = true;
                        state.prepared = Some(Prepared { scene: Arc::new(scene), images });
                        state.redraw = true;
                    }
                    Ok(None) => state.status.phase = Phase::Failed("the map has no levels".into()),
                    Err(_) => {
                        let message = "the level cannot be prepared".to_owned();
                        state.status.phase = Phase::Failed(message);
                    }
                }
            }
            shared.work.notify_all();
            (shared.observer)();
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
            let (prepared, viewport) = {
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
                (state.prepared.take(), state.viewport())
            };
            if let Some(Prepared { scene, images }) = prepared {
                match &mut renderer {
                    Some((known, renderer)) if Arc::ptr_eq(known, &images) => {
                        renderer.set_scene(scene);
                    }
                    _ => {
                        let gpu = self.workspace.gpu()?;
                        let mut new = Renderer::new(gpu, scene, images.clone(), Default::default());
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
            let (Some(output), Some((_, renderer)), Some(viewport)) =
                (&mut output, &mut renderer, viewport)
            else {
                continue;
            };
            renderer.set_budget(self.workspace.budget());
            let frame = renderer.show(&viewport);
            let is_complete = frame.is_complete;
            retry = output.present(&frame) == Presented::Again;
            self.report(renderer, is_complete);
        }
    }

    fn report(&self, renderer: &Renderer, is_complete: bool) {
        let is_changed = {
            let status = &mut lock(&self.state).status;
            let before = (status.is_loading, status.failed.len());
            // While a level is being prepared, the picture still shows the one before.
            status.is_loading = !is_complete || status.phase == Phase::Preparing;
            if status.failed.len() != renderer.failed().len() {
                let failed = renderer.failed().iter();
                status.failed = failed.map(|(t, e)| (t.path().to_owned(), e.clone())).collect();
                let failed = &status.failed;
                status.missing.retain(|path| !failed.contains_key(path));
            }
            before != (status.is_loading, status.failed.len())
        };
        if is_changed {
            (self.observer)();
        }
    }
}

impl State {
    fn viewport(&self) -> Option<Viewport> {
        self.density?;
        let (scale, window, origin) = (self.view.scale(), self.view.window(), self.view.origin());
        // On whole pixels images stay sharp at their actual size.
        let snap = |value: f64| (value * scale).round() / scale;
        Some(Viewport {
            origin: Vec2::new(snap(origin.x), snap(origin.y)),
            scale,
            width: window.x.round() as u32,
            height: window.y.round() as u32,
            grid: self.status.grid,
        })
    }
}
