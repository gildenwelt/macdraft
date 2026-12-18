//! Painting the terrain of the shown level (REQ-025, DEC-038). During a stroke only the picture
//! changes; the map changes once when the pointer is released.

use std::f64::consts::TAU;
use std::time::Instant;

use macdraft_core::edit::{
    Edit, Editor, TerrainBrush, TerrainSwitch, TerrainWeights, BRUSH_SIZES, STRENGTHS,
};
use macdraft_core::library::Library;
use macdraft_core::map::TRANSITIONS;
use macdraft_core::scene::CELL;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;

use crate::session::Session;
use crate::workspace::lock;

/// Size and strength of the brush, as in the original.
pub(crate) const SIZE: f64 = 8.0;
pub(crate) const STRENGTH: f64 = 4.0;
/// Corners of the circle at the pointer.
const CIRCLE: usize = 64;

/// How the terrain is painted.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainStyle {
    /// Across, in cells.
    pub size: f64,
    /// Share of the way to the slot per second, in the middle.
    pub strength: f64,
}

impl Default for TerrainStyle {
    fn default() -> Self {
        Self { size: SIZE, strength: STRENGTH }
    }
}

impl TerrainStyle {
    pub(crate) fn clamped(&self) -> Option<Self> {
        let is_finite = self.size.is_finite() && self.strength.is_finite();
        is_finite.then(|| Self {
            size: self.size.clamp(*BRUSH_SIZES.start(), *BRUSH_SIZES.end()),
            strength: self.strength.clamp(*STRENGTHS.start(), *STRENGTHS.end()),
        })
    }

    fn brush(&self) -> TerrainBrush {
        TerrainBrush { radius: self.size * CELL / 2.0, strength: self.strength }
    }
}

/// A slot of the terrain of the shown level.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainSlotInfo {
    pub texture: Option<TextureRef>,
    /// Has weight somewhere.
    pub used: bool,
}

/// The terrain of the shown level.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainInfo {
    /// Four or eight.
    pub slots: Vec<TerrainSlotInfo>,
    pub smooth: bool,
    /// Width of the transition without smooth blending (DEC-039).
    pub transition: f32,
    pub visible: bool,
    /// The weights can be read. Otherwise only filling helps.
    pub is_readable: bool,
    /// The slot being painted.
    pub painting: Option<usize>,
    /// Every brush holds a texture that is painted somewhere.
    pub is_full: bool,
}

/// Painting goes on until it is stopped.
#[derive(Debug, Clone)]
pub(crate) struct Painting {
    pub slot: usize,
    /// On the map.
    pub pointer: Option<Vec2>,
    pub stroke: Option<Stroke>,
}

#[derive(Debug, Clone)]
pub(crate) struct Stroke {
    pub weights: TerrainWeights,
    last: Instant,
}

impl Painting {
    /// The outline of the brush at the pointer.
    pub(crate) fn circle(&self, size: f64) -> Vec<[Vec2; 2]> {
        let Some(centre) = self.pointer else { return Vec::new() };
        let radius = size * CELL / 2.0;
        let point = |at: usize| {
            let angle = at as f64 * TAU / CIRCLE as f64;
            centre + Vec2::new(angle.cos(), angle.sin()) * radius
        };
        (0..CIRCLE).map(|at| [point(at), point(at + 1)]).collect()
    }
}

impl Session {
    /// The terrain of the shown level, if it has one.
    pub fn terrain(&self) -> Option<TerrainInfo> {
        let map = self.shared.map();
        let (index, painting) = {
            let state = lock(&self.shared.state);
            (state.status.level, state.editing.painting.as_ref().map(|p| p.slot))
        };
        let level = map.world.levels.iter().find(|level| Some(level.index) == index)?;
        let terrain = level.terrain.as_ref()?;
        let slots = terrain.slots.iter();
        let slots = slots.map(|s| TerrainSlotInfo { texture: s.texture.clone(), used: s.used });
        let groups = terrain.slots.len() / 4;
        let samples = map.world.width as usize * 4 * map.world.height as usize * 4 * 4;
        Some(TerrainInfo {
            slots: slots.collect(),
            smooth: terrain.smooth_blending,
            transition: terrain.transition,
            visible: terrain.enabled,
            is_readable: terrain.weights.len() == groups
                && terrain.weights.iter().all(|w| w.len() == samples),
            painting: painting.filter(|slot| *slot < terrain.slots.len()),
            is_full: Editor::new(&map, level.index).is_some_and(|e| e.terrain_is_full()),
        })
    }

    /// From now on the pointer paints this slot, until `cancel_editing`.
    pub fn start_painting(&self, slot: usize) -> bool {
        let Some(terrain) = self.terrain() else { return false };
        if slot >= terrain.slots.len() {
            return false;
        }
        self.stop_placing();
        self.stop_drag();
        self.shared.choose(Vec::new());
        self.shared.change(|state| {
            state.editing.painting = Some(Painting { slot, pointer: None, stroke: None });
            state.status.selection += 1;
        });
        true
    }

    /// Puts a texture into the brush being painted, or else paints with it in a free brush (REQ-025).
    /// Returns whether that changed the map. Without a free brush nothing happens.
    pub fn paint_with(&self, texture: TextureRef) -> bool {
        let map = self.shared.map();
        let (level, current) = {
            let state = lock(&self.shared.state);
            (state.status.level, state.editing.painting.as_ref().map(|p| p.slot))
        };
        let Some(editor) = level.and_then(|level| Editor::new(&map, level)) else { return false };
        let library = self.shared.workspace.library().unwrap_or_default();
        let (edit, slot) = editor.take_terrain_slot(&library, &texture, current);
        let Some(slot) = slot else { return false };
        let is_changed = !edit.is_empty() && self.shared.perform(edit, Vec::new());
        self.shared.workspace.settings().add_recent_object(texture);
        self.start_painting(slot);
        is_changed
    }

    /// Returns whether the terrain was being painted.
    pub fn stop_painting(&self) -> bool {
        let mut had_stroke = false;
        let mut was_painting = false;
        self.shared.change(|state| {
            let painting = state.editing.painting.take();
            was_painting = painting.is_some();
            had_stroke = painting.is_some_and(|p| p.stroke.is_some());
            state.status.selection += 1;
        });
        if had_stroke {
            self.shared.prepare_again();
        }
        was_painting
    }

    /// Puts a texture into a slot.
    pub fn set_terrain_texture(&self, slot: usize, texture: TextureRef) -> bool {
        let is_changed = self
            .edit_terrain(|editor, library| editor.set_terrain_texture(library, slot, &texture));
        if is_changed {
            self.shared.workspace.settings().add_recent_object(texture);
        }
        is_changed
    }

    pub fn fill_terrain(&self, slot: usize) -> bool {
        self.edit_terrain(|editor, _| editor.fill_terrain(slot))
    }

    pub fn set_terrain_switch(&self, switch: TerrainSwitch, on: bool) -> bool {
        let is_changed = self.edit_terrain(|editor, _| editor.set_terrain_switch(switch, on));
        // A slot that is gone cannot be painted.
        let count = self.terrain().map_or(0, |terrain| terrain.slots.len());
        let is_gone =
            lock(&self.shared.state).editing.painting.as_ref().is_some_and(|p| p.slot >= count);
        if is_gone {
            self.stop_painting();
        }
        is_changed
    }

    /// Shows the terrain with another width of its transition, without changing the map.
    pub fn try_terrain_transition(&self, width: f32) {
        let width = width.clamp(*TRANSITIONS.start(), *TRANSITIONS.end());
        self.shared.change(|state| state.editing.transition = Some(width));
    }

    /// Sets the width of the transition in one step, also after trying it out.
    pub fn set_terrain_transition(&self, width: f32) -> bool {
        let is_changed = self.edit_terrain(|editor, _| editor.set_terrain_transition(width));
        self.shared.change(|state| state.editing.transition = None);
        is_changed
    }

    fn edit_terrain(&self, build: impl FnOnce(&Editor, &Library) -> Edit) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| Editor::new(&map, level));
        let library = self.shared.workspace.library().unwrap_or_default();
        let Some(editor) = editor else { return false };
        self.shared.perform(build(&editor, &library), Vec::new())
    }

    /// Shows the brush at the pointer. Returns `false` if nothing is being painted.
    pub(crate) fn hover_painting(&self, at: Option<Vec2>) -> bool {
        {
            let mut state = lock(&self.shared.state);
            let position = at.map(|at| state.view.map_position(at));
            let Some(painting) = state.editing.painting.as_mut() else { return false };
            painting.pointer = position;
        }
        self.shared.change(|_| ());
        true
    }

    /// Starts a stroke. Returns `false` if nothing is being painted.
    pub(crate) fn press_painting(&self, at: Vec2) -> bool {
        if !self.hover_painting(Some(at)) {
            return false;
        }
        let map = self.shared.map();
        let mut state = lock(&self.shared.state);
        let index = state.status.level;
        let level = map.world.levels.iter().find(|level| Some(level.index) == index);
        let weights = level.and_then(|l| TerrainWeights::of(l, map.world.width, map.world.height));
        if let (Some(painting), Some(weights)) = (state.editing.painting.as_mut(), weights) {
            painting.stroke = Some(Stroke { weights, last: Instant::now() });
        }
        true
    }

    /// Moves the brush while it paints. Returns `false` if nothing is being painted.
    pub(crate) fn drag_painting(&self, at: Vec2) -> bool {
        if !self.hover_painting(Some(at)) {
            return false;
        }
        self.hold();
        true
    }

    /// Paints for the time since the last call, where the pointer is. The app calls it regularly
    /// while the pointer is pressed, so that the terrain gets stronger where it stays.
    pub fn hold(&self) {
        let now = Instant::now();
        let seconds = {
            let state = lock(&self.shared.state);
            let Some(stroke) = state.editing.painting.as_ref().and_then(|p| p.stroke.as_ref())
            else {
                return;
            };
            now.duration_since(stroke.last).as_secs_f64()
        };
        self.paint_for(seconds, now);
    }

    fn paint_for(&self, seconds: f64, now: Instant) {
        let style = self.brush().terrain;
        let is_changed = {
            let mut state = lock(&self.shared.state);
            let Some(painting) = state.editing.painting.as_mut() else { return };
            let (slot, pointer) = (painting.slot, painting.pointer);
            let Some(stroke) = painting.stroke.as_mut() else { return };
            stroke.last = now;
            pointer.is_some_and(|at| stroke.weights.dab(slot, at, &style.brush(), seconds))
        };
        if is_changed {
            self.shared.prepare_again();
        }
    }

    /// Writes the stroke into the map. Nothing if nothing is being painted.
    pub(crate) fn release_painting(&self) -> Option<bool> {
        let stroke = {
            let mut state = lock(&self.shared.state);
            let painting = state.editing.painting.as_mut()?;
            painting.stroke.take()
        };
        let Some(stroke) = stroke else { return Some(false) };
        let map = self.shared.map();
        let editor = Editor::new(&map, stroke.weights.level());
        let edit = editor.map(|editor| editor.paint_terrain(&stroke.weights)).unwrap_or_default();
        let is_changed = self.shared.perform(edit, Vec::new());
        if !is_changed {
            self.shared.prepare_again();
        }
        Some(is_changed)
    }
}
