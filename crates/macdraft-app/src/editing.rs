//! Choosing and changing objects in a window (REQ-018). While the pointer moves something, only the
//! picture changes; the map changes when it is released.

use std::collections::BTreeSet;
use std::sync::Arc;

use macdraft_core::browse;
use macdraft_core::edit::{self, Edit, Editor, Motion, Order, Places};
use macdraft_core::library::Library;
use macdraft_core::map::{Level, MapFile, Object};
use macdraft_core::pick;
use macdraft_core::replace;
use macdraft_core::scene::CELL;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_render::{Images, Marks};

use crate::placing::{snapped, Brush};
use crate::session::{Session, Shared};
use crate::workspace::lock;

/// Steps that can be taken back.
const MAX_STEPS: usize = 500;
/// All in points: how far the pointer may be beside an object or a handle, how far it has to move
/// before something happens, and the distance of the handle that turns.
const NEAR_OBJECT: f64 = 3.0;
const NEAR_HANDLE: f64 = 9.0;
const START: f64 = 3.0;
const TURN_HANDLE: f64 = 24.0;
/// Angles that a turn snaps to.
const SNAP: f64 = std::f64::consts::PI / 12.0;

struct Step {
    level: u32,
    edit: Edit,
    before: Places,
    after: Places,
}

#[derive(Clone)]
enum Grab {
    /// `only` is the object that stays chosen if the pointer does not move.
    Move {
        only: Option<usize>,
        /// Position of the object at the pointer, which is the one that snaps to the grid.
        anchor: Vec2,
    },
    Turn,
    Scale,
    /// Chooses everything in a rectangle, in addition to what was chosen before.
    Frame {
        before: Places,
        map: Arc<MapFile>,
    },
}

struct Drag {
    grab: Grab,
    /// In map units.
    start: Vec2,
    end: Vec2,
    is_moving: bool,
}

#[derive(Default)]
pub(crate) struct Editing {
    /// Sorted places of the chosen objects of the current level.
    chosen: Places,
    /// Corners of the chosen objects, and of the frame around them with its upper left one first.
    outlines: Vec<[Vec2; 4]>,
    frame: Option<[Vec2; 4]>,
    drag: Option<Drag>,
    /// What the pointer does to the chosen objects at the moment.
    motion: Option<Motion>,
    /// What new objects look like, nothing before the first one.
    pub brush: Option<Brush>,
    /// Where on the map a new object would be.
    pub pointer: Option<Vec2>,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// What can be grabbed at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Nothing,
    Turn,
    Scale,
}

/// The chosen objects. Values that differ between them are missing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chosen {
    pub count: usize,
    /// Only for a single object, like everything up to the scale.
    pub texture: Option<TextureRef>,
    /// In cells.
    pub position: Option<Vec2>,
    /// In degrees.
    pub rotation: Option<f64>,
    pub scale: Option<f64>,
    pub layer: Option<i32>,
    pub shadow: Option<bool>,
    /// Of those that can have a colour.
    pub color: Option<Color>,
    /// Whether any of them can have a colour.
    pub is_colorable: bool,
}

impl Editing {
    pub fn clear(&mut self) {
        (self.chosen, self.outlines, self.frame) = Default::default();
        (self.drag, self.motion, self.pointer) = (None, None, None);
    }

    pub fn is_moving(&self) -> bool {
        self.motion.is_some() || self.pointer.is_some()
    }

    /// The map while something is being moved or placed.
    pub fn preview(&self, map: Arc<MapFile>, level: Option<u32>) -> Arc<MapFile> {
        let ghost = self.pointer.and_then(|at| self.brush.as_ref()?.ghost(at));
        if self.motion.is_none() && ghost.is_none() {
            return map;
        }
        let mut map = MapFile::clone(&map);
        let level = map.world.levels.iter_mut().find(|l| Some(l.index) == level);
        let Some(level) = level else { return Arc::new(map) };
        if let Some(motion) = &self.motion {
            for object in &mut level.objects {
                if self.chosen.binary_search(&object.at).is_ok() {
                    object.placement = motion.placement(&object.placement);
                }
            }
        }
        level.objects.extend(ghost);
        Arc::new(map)
    }

    /// The frame as it is drawn, and the handle that turns it.
    fn handles(&self, distance: f64) -> Option<([Vec2; 4], Vec2)> {
        let motion = self.motion.unwrap_or(Motion::NONE);
        let frame = self.frame?.map(|corner| motion.point(corner));
        let top = frame[0].lerp(frame[1], 0.5);
        let up = (top - frame[0].lerp(frame[2], 0.5)).normalized();
        Some((frame, top + up * distance))
    }

    /// `scale` is the number of pixels per map unit, `density` that per point.
    pub fn marks(&self, scale: f64, density: f64) -> Marks {
        let motion = self.motion.unwrap_or(Motion::NONE);
        let closed = |corners: [Vec2; 4]| {
            [[0, 1], [1, 2], [2, 3], [3, 0]].map(|[a, b]| [corners[a], corners[b]])
        };
        let mut marks = Marks { density, ..Default::default() };
        marks.lines.extend(self.outlines.iter().flat_map(|o| closed(o.map(|c| motion.point(c)))));
        if let Some(Drag { grab: Grab::Frame { .. }, start, end, is_moving: true }) = &self.drag {
            let corners = [*start, Vec2::new(end.x, start.y), *end, Vec2::new(start.x, end.y)];
            marks.lines.extend(closed(corners));
        } else if let Some((frame, turn)) = self.handles(TURN_HANDLE * density / scale) {
            if self.outlines.len() > 1 {
                marks.lines.extend(closed(frame));
            }
            marks.lines.push([frame[0].lerp(frame[1], 0.5), turn]);
            marks.handles.extend(frame);
            marks.handles.push(turn);
        }
        marks
    }
}

fn is_colorable(library: Option<&Library>, object: &Object) -> bool {
    let is_known = || {
        object.texture.as_ref().is_some_and(|t| library.is_some_and(|l| browse::is_colorable(l, t)))
    };
    object.custom_color.is_some() || is_known()
}

fn level(map: &MapFile, index: Option<u32>) -> Option<&Level> {
    map.world.levels.iter().find(|level| Some(level.index) == index)
}

/// The rectangle around all points, with its upper left corner first.
fn around(points: impl Iterator<Item = Vec2>) -> Option<[Vec2; 4]> {
    let bounds = points.fold(None, |bounds: Option<(Vec2, Vec2)>, p| {
        let (low, high) = bounds.unwrap_or((p, p));
        let low = Vec2::new(low.x.min(p.x), low.y.min(p.y));
        Some((low, Vec2::new(high.x.max(p.x), high.y.max(p.y))))
    });
    let (low, high) = bounds?;
    Some([low, Vec2::new(high.x, low.y), high, Vec2::new(low.x, high.y)])
}

impl Shared {
    /// The map with its replaced textures, as far as they are known.
    fn shown_map(&self) -> (Arc<MapFile>, Option<Arc<Images>>, Option<u32>) {
        let (replaced, images, level) = {
            let state = lock(&self.state);
            let images = state.images.as_ref().map(|(_, images)| images.clone());
            (state.replaced.clone(), images, state.status.level)
        };
        (replace::apply(&self.map(), &replaced), images, level)
    }

    /// Finds the frames again after the choice, the map or the packs have changed.
    pub(crate) fn update_frames(&self) {
        let chosen = lock(&self.state).editing.chosen.clone();
        let (mut outlines, mut frame) = (Vec::new(), None);
        if !chosen.is_empty() {
            let (map, images, index) = self.shown_map();
            if let (Some(images), Some(level)) = (images, level(&map, index)) {
                let objects = level.objects.iter().filter(|o| chosen.binary_search(&o.at).is_ok());
                outlines = objects.map(|object| pick::corners(object, &*images)).collect();
                frame = match &outlines[..] {
                    [single] => Some(*single),
                    several => around(several.iter().flatten().copied()),
                };
            }
        }
        let mut state = lock(&self.state);
        if state.editing.chosen == chosen {
            (state.editing.outlines, state.editing.frame) = (outlines, frame);
        }
    }

    pub(crate) fn choose(&self, mut chosen: Places) {
        chosen.sort_unstable();
        chosen.dedup();
        if lock(&self.state).editing.chosen != chosen {
            lock(&self.state).editing.chosen = chosen;
            self.update_frames();
        }
        self.change(|state| state.status.selection += 1);
    }

    /// Applies an edit of the current level and chooses the given objects.
    pub(crate) fn perform(self: &Arc<Self>, edit: Edit, after: Places) -> bool {
        let (before, level) = {
            let state = lock(&self.state);
            (state.editing.chosen.clone(), state.status.level)
        };
        let Some(level) = level.filter(|_| !edit.is_empty()) else { return false };
        if !self.apply(level, &edit, after.clone()) {
            return false;
        }
        let mut state = lock(&self.state);
        state.editing.redo.clear();
        state.editing.undo.push(Step { level, edit, before, after });
        if state.editing.undo.len() > MAX_STEPS {
            state.editing.undo.remove(0);
        }
        true
    }

    fn apply(self: &Arc<Self>, level: u32, edit: &Edit, chosen: Places) -> bool {
        let mut map = MapFile::clone(&self.map());
        if !map.apply(edit) {
            return false;
        }
        self.set_map(Arc::new(map));
        {
            let mut state = lock(&self.state);
            (state.editing.drag, state.editing.motion) = (None, None);
            state.editing.chosen = chosen;
            if edit.is_for_objects() {
                state.gaps.remove(&level);
            } else {
                state.gaps.clear();
                state.scenes.clear();
            }
        }
        self.prepare_again();
        self.update_frames();
        self.change(|state| state.status.selection += 1);
        true
    }
}

impl Session {
    /// Builds and applies an edit of the chosen objects.
    fn edit(&self, build: impl FnOnce(&Editor, &[usize]) -> (Edit, Places)) -> bool {
        let map = self.shared.map();
        let (level, chosen) = {
            let state = lock(&self.shared.state);
            (state.status.level, state.editing.chosen.clone())
        };
        let editor = level.and_then(|level| Editor::new(&map, level));
        let Some(editor) = editor.filter(|_| !chosen.is_empty()) else { return false };
        let (edit, after) = build(&editor, &chosen);
        self.shared.perform(edit, after)
    }

    /// Like `edit`, for edits that leave every object in its place in the list.
    fn change_chosen(&self, build: impl FnOnce(&Editor, &[usize]) -> Edit) -> bool {
        self.edit(|editor, chosen| (build(editor, chosen), chosen.to_vec()))
    }

    /// The pointer was pressed at a point of the window. `extend` adds to the choice, or takes
    /// away from it.
    pub fn press(&self, at: Vec2, extend: bool) {
        let shared = &self.shared;
        let (start, scale, density) = {
            let state = lock(&shared.state);
            let is_placing = state.editing.brush.as_ref().is_some_and(|b| b.texture.is_some());
            if state.choice.is_some() || is_placing {
                return;
            }
            (state.view.map_position(at), state.view.scale(), state.density.unwrap_or(1.0))
        };
        let drag = |grab| Drag { grab, start, end: start, is_moving: false };
        let grab = match self.grip(at) {
            Grip::Turn if !extend => Some(Grab::Turn),
            Grip::Scale if !extend => Some(Grab::Scale),
            _ => None,
        };
        if let Some(grab) = grab {
            lock(&shared.state).editing.drag = Some(drag(grab));
            return;
        }
        let (map, images, index) = shared.shown_map();
        let (Some(images), Some(level)) = (images, level(&map, index)) else { return };
        let mut chosen = lock(&shared.state).editing.chosen.clone();
        let hit = pick::at(level, &*images, start, NEAR_OBJECT * density / scale);
        let position =
            |hit| level.objects.iter().find(|o| o.at == hit).map(|o| o.placement.position);
        let anchor = hit.and_then(position).unwrap_or(start);
        let grab = match hit {
            Some(hit) if extend => {
                match chosen.binary_search(&hit) {
                    Ok(at) => _ = chosen.remove(at),
                    Err(at) => chosen.insert(at, hit),
                }
                None
            }
            Some(hit) if chosen.contains(&hit) => Some(Grab::Move { only: Some(hit), anchor }),
            Some(hit) => {
                chosen = vec![hit];
                Some(Grab::Move { only: None, anchor })
            }
            None => {
                if !extend {
                    chosen.clear();
                }
                Some(Grab::Frame { before: chosen.clone(), map: map.clone() })
            }
        };
        lock(&shared.state).editing.drag = grab.map(drag);
        shared.choose(chosen);
    }

    /// The pointer was moved while it is pressed. `steps` turns in steps, `invert` turns snapping to
    /// the grid on or off for the moment.
    pub fn drag(&self, at: Vec2, steps: bool, invert: bool) {
        let shared = &self.shared;
        let (grab, start, end, frame, images, index) = {
            let mut state = lock(&shared.state);
            let end = state.view.map_position(at);
            let threshold = START * state.density.unwrap_or(1.0) / state.view.scale();
            let Some(drag) = &mut state.editing.drag else { return };
            drag.end = end;
            drag.is_moving |= (end - drag.start).length() >= threshold;
            if !drag.is_moving {
                return;
            }
            let (grab, start) = (drag.grab.clone(), drag.start);
            let images = state.images.as_ref().map(|(_, images)| images.clone());
            (grab, start, end, state.editing.frame, images, state.status.level)
        };
        if let Grab::Frame { mut before, map } = grab {
            if let (Some(images), Some(level)) = (images, level(&map, index)) {
                before.extend(pick::within(level, &*images, start, end));
            }
            shared.choose(before);
            return;
        }
        let Some(frame) = frame else { return };
        let center = frame[0].lerp(frame[2], 0.5);
        let (from, to) = (start - center, end - center);
        let motion = match grab {
            Grab::Turn => {
                let mut angle = from.cross(to).atan2(from.dot(to));
                if steps {
                    // A single object snaps to whole angles, several to steps of the turn.
                    let turned = lock(&shared.state).editing.motion.map_or(0.0, |m| m.angle);
                    let rotation = self.chosen().rotation;
                    let base = rotation.map_or(0.0, |now| now.to_radians() - turned);
                    angle = ((base + angle) / SNAP).round() * SNAP - base;
                }
                Motion { center, angle, ..Motion::NONE }
            }
            Grab::Scale => {
                Motion { center, factor: to.length() / from.length().max(1e-6), ..Motion::NONE }
            }
            Grab::Move { anchor, .. } if shared.workspace.settings().snaps() != invert => {
                Motion::shift(snapped(anchor + end - start) - anchor)
            }
            _ => Motion::shift(end - start),
        };
        self.shared.change(|state| {
            state.editing.motion = Some(motion);
            state.status.selection += 1;
        });
        shared.prepare_again();
    }

    /// The pointer was released. Returns whether the map has changed.
    pub fn release(&self) -> bool {
        let (drag, motion) = {
            let mut state = lock(&self.shared.state);
            (state.editing.drag.take(), state.editing.motion)
        };
        let is_changed = match (drag, motion) {
            (Some(_), Some(motion)) => self.change_chosen(|e, chosen| e.transform(chosen, &motion)),
            (Some(Drag { grab: Grab::Move { only: Some(only), .. }, .. }), None) => {
                self.shared.choose(vec![only]);
                false
            }
            _ => false,
        };
        if !is_changed {
            self.stop_drag();
        }
        is_changed
    }

    /// Returns whether something was being dragged.
    pub(crate) fn stop_drag(&self) -> bool {
        let mut was_dragging = false;
        let mut was_moved = false;
        self.shared.change(|state| {
            was_dragging = state.editing.drag.take().is_some();
            was_moved = state.editing.motion.take().is_some();
            state.status.selection += 1;
        });
        if was_moved {
            self.shared.prepare_again();
        }
        was_dragging || was_moved
    }

    /// Stops what the pointer is doing, or else placing objects, or else chooses nothing.
    pub fn cancel_editing(&self) {
        if !self.stop_drag() && !self.stop_placing() {
            self.shared.choose(Vec::new());
        }
    }

    pub fn grip(&self, at: Vec2) -> Grip {
        let state = lock(&self.shared.state);
        let (scale, density) = (state.view.scale(), state.density.unwrap_or(1.0));
        let Some((frame, turn)) = state.editing.handles(TURN_HANDLE * density / scale) else {
            return Grip::Nothing;
        };
        let at = state.view.map_position(at);
        let is_near = |handle: Vec2| (handle - at).length() * scale <= NEAR_HANDLE * density;
        if is_near(turn) {
            Grip::Turn
        } else if frame.into_iter().any(is_near) {
            Grip::Scale
        } else {
            Grip::Nothing
        }
    }

    pub fn choose_all(&self) {
        let (map, _, index) = self.shared.shown_map();
        let Some(level) = level(&map, index) else { return };
        self.shared.choose(pick::choosable(level).map(|object| object.at).collect());
    }

    /// Describes the chosen objects as they are shown at the moment.
    pub fn chosen(&self) -> Chosen {
        let map = self.shared.map();
        let library = self.shared.workspace.library();
        let state = lock(&self.shared.state);
        let Some(level) = level(&map, state.status.level) else { return Chosen::default() };
        let is_chosen = |o: &&Object| state.editing.chosen.binary_search(&o.at).is_ok();
        let objects: Vec<&Object> = level.objects.iter().filter(is_chosen).collect();
        let Some(first) = objects.first() else { return Chosen::default() };
        let mut chosen = Chosen {
            count: objects.len(),
            layer: objects.iter().all(|o| o.layer == first.layer).then_some(first.layer),
            shadow: objects.iter().all(|o| o.shadow == first.shadow).then_some(first.shadow),
            ..Default::default()
        };
        let colors: Vec<Option<Color>> = objects
            .iter()
            .filter(|o| is_colorable(library.as_deref(), o))
            .map(|o| o.custom_color)
            .collect();
        chosen.is_colorable = !colors.is_empty();
        let first = colors.first().copied().flatten();
        chosen.color = first.filter(|_| colors.iter().all(|color| *color == first));
        if let [object] = objects[..] {
            let motion = state.editing.motion.unwrap_or(Motion::NONE);
            let placement = motion.placement(&object.placement);
            chosen.texture = object.texture.clone();
            chosen.position = Some(placement.position * (1.0 / CELL));
            chosen.rotation = Some(placement.rotation.to_degrees());
            chosen.scale = Some(placement.scale.y.abs());
        }
        chosen
    }

    /// Layers for objects on the current level, lowest first.
    pub fn layers(&self) -> Vec<(i32, String)> {
        let map = self.shared.map();
        let brush = self.brush();
        let index = lock(&self.shared.state).status.level;
        let Some(level) = level(&map, index) else { return Vec::new() };
        let mut layers = level.layers.clone();
        layers.entry(brush.layer).or_default();
        // Layers without a name are in use as well.
        let used: BTreeSet<i32> = level.objects.iter().map(|object| object.layer).collect();
        for layer in used {
            layers.entry(layer).or_default();
        }
        layers.into_iter().collect()
    }

    /// The following methods change the map and return whether they did.
    ///
    /// Moves the chosen objects by a distance in cells.
    pub fn shift_chosen(&self, by: Vec2) -> bool {
        self.change_chosen(|e, chosen| e.transform(chosen, &Motion::shift(by * CELL)))
    }

    /// Sets position in cells, rotation in degrees and scale of a single object. Missing values
    /// stay as they are.
    pub fn place_chosen(
        &self,
        position: Option<Vec2>,
        rotation: Option<f64>,
        scale: Option<f64>,
    ) -> bool {
        let map = self.shared.map();
        let (index, chosen) = {
            let state = lock(&self.shared.state);
            (state.status.level, state.editing.chosen.clone())
        };
        let ([at], Some(level)) = (&chosen[..], level(&map, index)) else { return false };
        let Some(object) = level.objects.iter().find(|object| object.at == *at) else {
            return false;
        };
        let before = &object.placement;
        let size = before.scale.y.abs();
        let motion = Motion {
            center: before.position,
            shift: position.map_or(Vec2::default(), |p| p * CELL - before.position),
            angle: rotation.map_or(0.0, |degrees| degrees.to_radians() - before.rotation),
            factor: scale.filter(|_| size > 0.0).map_or(1.0, |scale| scale / size),
        };
        self.change_chosen(|e, chosen| e.transform(chosen, &motion))
    }

    pub fn mirror_chosen(&self) -> bool {
        let frame = lock(&self.shared.state).editing.frame;
        let Some(frame) = frame else { return false };
        let center = frame[0].lerp(frame[2], 0.5);
        self.change_chosen(|e, chosen| e.mirror(chosen, center.x))
    }

    pub fn set_layer(&self, layer: i32) -> bool {
        self.change_chosen(|e, chosen| e.set_layer(chosen, layer))
    }

    pub fn set_shadow(&self, shadow: bool) -> bool {
        self.change_chosen(|e, chosen| e.set_shadow(chosen, shadow))
    }

    /// Only changes objects that can have a colour.
    pub fn set_color(&self, color: Color) -> bool {
        let (map, library) = (self.shared.map(), self.shared.workspace.library());
        let index = lock(&self.shared.state).status.level;
        let Some(level) = level(&map, index) else { return false };
        let is_chosen = lock(&self.shared.state).editing.chosen.clone();
        let objects = level.objects.iter().filter(|o| is_chosen.contains(&o.at));
        let objects = objects.filter(|o| is_colorable(library.as_deref(), o));
        let colorable: BTreeSet<usize> = objects.map(|object| object.at).collect();
        self.change_chosen(|e, chosen| {
            let chosen: Vec<usize> =
                chosen.iter().copied().filter(|at| colorable.contains(at)).collect();
            e.set_color(&chosen, color)
        })
    }

    pub fn reorder_chosen(&self, order: Order) -> bool {
        self.edit(|e, chosen| e.reorder(chosen, order))
    }

    /// The copies are chosen afterwards.
    pub fn duplicate_chosen(&self) -> bool {
        self.edit(|e, chosen| e.duplicate(chosen, Vec2::new(0.5, 0.5) * CELL))
    }

    pub fn delete_chosen(&self) -> bool {
        self.edit(|e, chosen| (e.delete(chosen), Vec::new()))
    }

    /// Writes all replaced textures into the map (REQ-017).
    pub fn write_replacements(&self) -> bool {
        let (replaced, library, chosen) = {
            let state = lock(&self.shared.state);
            let Some((library, _)) = state.images.clone() else { return false };
            (state.replaced.clone(), library, state.editing.chosen.clone())
        };
        let edit = edit::write_replacements(&self.shared.map(), &library, &replaced);
        self.shared.perform(edit, chosen)
    }

    /// Takes the last change back.
    pub fn undo(&self) -> bool {
        self.step(true)
    }

    pub fn redo(&self) -> bool {
        self.step(false)
    }

    fn step(&self, is_undo: bool) -> bool {
        let shared = &self.shared;
        let step = {
            let editing = &mut lock(&shared.state).editing;
            if is_undo {
                editing.undo.pop()
            } else {
                editing.redo.pop()
            }
        };
        let Some(step) = step else { return false };
        // The change should be visible.
        self.select_level(step.level);
        let is_changed = if is_undo {
            shared.apply(step.level, &step.edit.opposite(), step.before.clone())
        } else {
            shared.apply(step.level, &step.edit, step.after.clone())
        };
        let editing = &mut lock(&shared.state).editing;
        if is_undo { &mut editing.redo } else { &mut editing.undo }.push(step);
        is_changed
    }

    /// The map as it is written to its file, read again and compared before (REQ-019).
    pub fn text(&self) -> Result<String, String> {
        self.shared.map().to_checked_text().map_err(|error| error.to_string())
    }

    /// The map was saved under another name, where it is remembered from now on.
    pub fn set_file(&self, file: Option<String>) {
        self.shared.set_file(file);
    }
}
