//! Painting caves while the library shows them (REQ-031). A stroke is shown while it is painted
//! and written into the map in one step when the pointer is released.

use std::f64::consts::TAU;

use macdraft_core::edit::{cave_brush_radius, CaveStroke, Editor, CAVE_CELL, CAVE_GREY};
use macdraft_core::geometry::{Bitmap, Offsets};
use macdraft_core::map::{BitGrid, Cave, Level};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};

use crate::placing::Kind;
use crate::session::Session;
use crate::workspace::lock;

/// Number of lines of the circle at the pointer.
const CIRCLE: usize = 64;
/// The texture of the caves of the original, which new caves have.
const DEFAULT_TEXTURE: &str = "res://textures/caves/colorable/floor.png";

/// The cave of the shown level.
#[derive(Debug, Clone, PartialEq)]
pub struct CaveInfo {
    pub texture: Option<TextureRef>,
    pub ground_color: Color,
    pub wall_color: Color,
}

/// What the cave brush does at the moment.
#[derive(Debug, Clone, Default)]
pub(crate) struct Caving {
    /// On the map.
    pub pointer: Option<Vec2>,
    pub stroke: Option<CaveStroke>,
    /// Fills or closes instead of digging or blasting.
    erases: bool,
    /// The outlines of the areas blasted open, while they are shown.
    pub blasted: Vec<[Vec2; 2]>,
}

impl Caving {
    /// The outline of the brush at the pointer.
    pub(crate) fn circle(&self, size: usize) -> Vec<[Vec2; 2]> {
        self.pointer.map_or_else(Vec::new, |centre| circle(centre, cave_brush_radius(size)))
    }

    /// Shows the stroke in a copy of the level.
    pub(crate) fn show(&self, level: &mut Level) {
        let Some(stroke) = &self.stroke else { return };
        let (bitmap, entrances) = stroke.grids();
        let cave = level.cave.get_or_insert_with(|| Cave {
            bitmap: BitGrid::empty(),
            entrances: None,
            ground_color: CAVE_GREY,
            wall_color: CAVE_GREY,
            texture: Some(TextureRef::new(DEFAULT_TEXTURE)),
        });
        cave.bitmap = bitmap;
        cave.entrances = entrances;
    }
}

/// The outline of a brush.
pub(crate) fn circle(centre: Vec2, radius: f64) -> Vec<[Vec2; 2]> {
    let point = |at: usize| {
        let angle = at as f64 * TAU / CIRCLE as f64;
        centre + Vec2::new(angle.cos(), angle.sin()) * radius
    };
    (0..CIRCLE).map(|at| [point(at), point(at + 1)]).collect()
}

impl Session {
    /// Whether the pointer paints caves.
    pub(crate) fn paints_caves(&self) -> bool {
        lock(&self.shared.state).editing.focus == Some(Kind::Caves)
    }

    /// The cave of the shown level, or the look of a new one. Nothing without a level.
    pub fn cave(&self) -> Option<CaveInfo> {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        let level = map.world.levels.iter().find(|level| Some(level.index) == index)?;
        Some(match &level.cave {
            Some(cave) => CaveInfo {
                texture: cave.texture.clone(),
                ground_color: cave.ground_color,
                wall_color: cave.wall_color,
            },
            None => CaveInfo {
                texture: Some(TextureRef::new(DEFAULT_TEXTURE)),
                ground_color: CAVE_GREY,
                wall_color: CAVE_GREY,
            },
        })
    }

    /// Gives the cave of the shown level a texture. Returns whether the map has changed.
    pub fn set_cave_texture(&self, texture: TextureRef) -> bool {
        let Some(cave) = self.cave() else { return false };
        let is_changed = self.edit_cave(|editor, library| {
            editor.set_cave_look(library, Some(&texture), cave.ground_color, cave.wall_color)
        });
        if is_changed {
            self.shared.workspace.settings().add_recent_object(texture);
        }
        is_changed
    }

    /// Gives the cave of the shown level other colours. Returns whether the map has changed.
    pub fn set_cave_colors(&self, ground: Color, wall: Color) -> bool {
        self.edit_cave(|editor, library| editor.set_cave_look(library, None, ground, wall))
    }

    fn edit_cave(
        &self,
        build: impl FnOnce(&Editor, &macdraft_core::library::Library) -> macdraft_core::edit::Edit,
    ) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let Some(editor) = level.and_then(|level| Editor::new(&map, level)) else { return false };
        let library = self.shared.workspace.library().unwrap_or_default();
        self.shared.perform(build(&editor, &library), Vec::new())
    }

    /// Begins a stroke at a point of the window. `erases` fills the cave or closes its walls.
    /// Returns whether a stroke has begun; not if the cave cannot be read.
    pub fn press_cave(&self, at: Vec2, erases: bool) -> bool {
        if !self.paints_caves() {
            return false;
        }
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let stroke = level.and_then(|level| Editor::new(&map, level)?.cave_stroke());
        let Some(stroke) = stroke else { return false };
        {
            let caving = &mut lock(&self.shared.state).editing.caving;
            caving.stroke = Some(stroke);
            caving.erases = erases;
        }
        self.drag_cave(at);
        true
    }

    /// Paints where the pointer is now.
    pub fn drag_cave(&self, at: Vec2) {
        let style = self.brush().cave;
        let is_changed = {
            let mut state = lock(&self.shared.state);
            let position = state.view.map_position(at);
            let caving = &mut state.editing.caving;
            caving.pointer = Some(position);
            let set = !caving.erases;
            let Some(stroke) = caving.stroke.as_mut() else { return };
            stroke.dab(position, style.size, style.blast, set)
        };
        self.shared.change(|_| ());
        if is_changed {
            self.follow_blasted();
            self.shared.prepare_again();
        }
    }

    /// Writes the stroke into the map. Returns whether it has changed.
    pub fn release_cave(&self) -> bool {
        let Some(stroke) = lock(&self.shared.state).editing.caving.stroke.take() else {
            return false;
        };
        let map = self.shared.map();
        let edit = Editor::new(&map, stroke.level()).map(|editor| editor.paint_cave(&stroke));
        let is_changed = self.shared.perform(edit.unwrap_or_default(), Vec::new());
        if !is_changed {
            self.shared.prepare_again();
        }
        self.follow_blasted();
        is_changed
    }

    /// Shows the brush at the pointer, and the areas blasted open if they are shown.
    pub(crate) fn hover_cave(&self, at: Option<Vec2>) {
        {
            let mut state = lock(&self.shared.state);
            let position = at.map(|at| state.view.map_position(at));
            state.editing.caving.pointer = position;
        }
        self.follow_blasted();
        self.shared.change(|_| ());
    }

    /// Takes the outlines of the areas blasted open from the map, or from the stroke.
    pub(crate) fn follow_blasted(&self) {
        let shows = self.paints_caves() && self.brush().cave.shows_blasted;
        let map = self.shared.map();
        let mut state = lock(&self.shared.state);
        if !shows {
            state.editing.caving.blasted.clear();
            return;
        }
        let index = state.status.level;
        let level = map.world.levels.iter().find(|level| Some(level.index) == index);
        let painted = state.editing.caving.stroke.as_ref().and_then(|s| s.grids().1);
        let grid = painted.or_else(|| level?.cave.as_ref()?.entrances.clone());
        let offsets = map.world.distortion.as_ref().and_then(Offsets::new);
        let lines = grid.map_or_else(Vec::new, |grid| {
            let bitmap = Bitmap {
                grid: &grid,
                cell: CAVE_CELL,
                offsets: offsets.as_ref(),
                strength: 1.0,
                margin: 1.0,
            };
            let outlines = bitmap.outlines();
            outlines
                .iter()
                .flat_map(|outline| {
                    let next = outline.iter().cycle().skip(1);
                    outline.iter().zip(next).map(|(a, b)| [*a, *b]).collect::<Vec<_>>()
                })
                .collect()
        });
        state.editing.caving.blasted = lines;
    }
}
