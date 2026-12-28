//! Drawing roofs while the library shows them, and the shading of the roofs of a level (REQ-036).
//! A roof is drawn by dragging a box or by setting the points of its ridge; once drawn, it is
//! chosen and changed like other elements.

use macdraft_core::edit::{
    roof_box, roof_eave, roof_width, Edit, Editor, RoofShading, RoofStyle, ROOF_WIDTHS,
};
use macdraft_core::library::Library;
use macdraft_core::map::RoofKind;
use macdraft_core::scene::CELL;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use serde::{Deserialize, Serialize};

use crate::placing::{snapped, Kind};
use crate::session::Session;
use crate::workspace::lock;

/// A press that moves less far, in points, is a click.
const CLICK: f64 = 3.0;
/// In cells, as in the original.
const WIDTH: f64 = 3.0;

/// How the pointer draws roofs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofMode {
    /// A dragged box.
    #[default]
    Box,
    /// The ridge point by point.
    Ridge,
}

/// The kind of new roofs, as kept in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoofType {
    #[default]
    Gable,
    Hip,
    Dormer,
}

impl From<RoofType> for RoofKind {
    fn from(kind: RoofType) -> Self {
        match kind {
            RoofType::Gable => Self::Gable,
            RoofType::Hip => Self::Hip,
            RoofType::Dormer => Self::Dormer,
        }
    }
}

impl From<RoofKind> for RoofType {
    fn from(kind: RoofKind) -> Self {
        match kind {
            RoofKind::Gable => Self::Gable,
            RoofKind::Hip => Self::Hip,
            RoofKind::Dormer => Self::Dormer,
        }
    }
}

/// How new roofs are drawn and what they look like.
#[derive(Debug, Clone, PartialEq)]
pub struct RoofBrush {
    pub mode: RoofMode,
    /// New roofs go below the others instead of above them.
    pub under: bool,
    pub kind: RoofType,
    /// From the ridge to the eave, in cells; only for ridges drawn point by point.
    pub width: f64,
    /// The `tiles` file of a roof style; nothing draws no roof.
    pub texture: Option<TextureRef>,
}

impl Default for RoofBrush {
    fn default() -> Self {
        Self {
            mode: RoofMode::Box,
            under: false,
            kind: RoofType::Gable,
            width: WIDTH,
            texture: None,
        }
    }
}

impl RoofBrush {
    /// Within the range of the tool, in tenths of a cell.
    pub(crate) fn clamped(self) -> Self {
        let width = if self.width.is_finite() { self.width } else { WIDTH };
        let width = width.clamp(*ROOF_WIDTHS.start(), *ROOF_WIDTHS.end());
        Self { width: (width * 10.0).round() / 10.0, ..self }
    }

    /// Of a roof along a ridge; `width` in map units.
    fn style(&self, width: f64) -> Option<RoofStyle> {
        Some(RoofStyle { texture: self.texture.clone()?, kind: self.kind.into(), width })
    }

    /// The eave of a roof along these points, if the brush draws one there.
    pub(crate) fn eave(&self, points: &[Vec2]) -> Vec<Vec2> {
        roof_eave(points, self.width * CELL, self.kind.into())
    }
}

/// A box being dragged, in map units.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Boxing {
    start: Vec2,
    end: Vec2,
    /// Where the pointer was pressed in the window.
    window: Vec2,
    /// Whether it has moved farther than a click.
    is_moved: bool,
}

/// What the pointer does to roofs at the moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Roofing {
    boxing: Option<Boxing>,
}

impl Roofing {
    /// The box and the eave of the roof it gives.
    pub(crate) fn marks(&self, brush: &RoofBrush) -> Vec<Vec<Vec2>> {
        let Some(Boxing { start, end, is_moved: true, .. }) = self.boxing else {
            return Vec::new();
        };
        let corners = vec![start, Vec2::new(end.x, start.y), end, Vec2::new(start.x, end.y), start];
        let Some((ridge, width)) = roof_box(start, end) else { return vec![corners] };
        let mut eave = roof_eave(&ridge, width, brush.kind.into());
        eave.extend(eave.first().copied());
        vec![corners, ridge, eave]
    }

    pub(crate) fn stop(&mut self) {
        self.boxing = None;
    }
}

/// The shading of the roofs of a level (REQ-036).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoofLook {
    pub shade: bool,
    /// In degrees.
    pub sun_direction: f64,
    pub contrast: f64,
}

impl Session {
    /// Whether the pointer draws roofs.
    pub(crate) fn draws_roofs(&self) -> bool {
        lock(&self.shared.state).editing.focus == Some(Kind::Roofs)
    }

    /// Begins a box. Returns whether the press was taken; otherwise it may be a point of a ridge.
    /// `at` is a point of the window.
    pub fn press_roof(&self, at: Vec2, invert: bool) -> bool {
        let brush = self.brush().roof;
        if !self.draws_roofs() || brush.mode != RoofMode::Box || brush.texture.is_none() {
            return false;
        }
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let position = state.view.map_position(at);
            let start = if snaps { snapped(position) } else { position };
            let boxing = Boxing { start, end: start, window: at, is_moved: false };
            state.editing.roofing.boxing = Some(boxing);
        }
        self.shared.change(|_| ());
        true
    }

    /// Moves the free corner of the box.
    pub fn drag_roof(&self, at: Vec2, invert: bool) {
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let position = state.view.map_position(at);
            let position = if snaps { snapped(position) } else { position };
            let Some(boxing) = &mut state.editing.roofing.boxing else { return };
            boxing.end = position;
            boxing.is_moved |= (at - boxing.window).length() > CLICK;
        }
        self.shared.change(|_| ());
    }

    /// Puts the roof of the box into the map. Returns whether the map has changed.
    pub fn release_roof(&self) -> bool {
        let boxing = lock(&self.shared.state).editing.roofing.boxing.take();
        self.shared.change(|_| ());
        let Some(Boxing { start, end, is_moved: true, .. }) = boxing else { return false };
        let Some((ridge, width)) = roof_box(start, end) else { return false };
        self.insert_roof(&ridge, width)
    }

    /// Adds a point to the ridge at a point of the window. Returns whether the map has changed.
    pub fn add_roof_point(&self, at: Vec2, invert: bool) -> bool {
        let brush = self.brush().roof;
        if !self.draws_roofs() || brush.mode != RoofMode::Ridge || brush.texture.is_none() {
            return false;
        }
        self.hover_roof(Some(at), invert);
        self.add_point(at)
    }

    /// Puts the roof along the finished ridge into the map. Returns whether the map has changed.
    pub(crate) fn draw_roof_ridge(&self, points: &[Vec2]) -> bool {
        let width = self.brush().roof.width * CELL;
        points.len() >= 2 && self.insert_roof(points, width)
    }

    /// Shows the next point of a ridge.
    pub(crate) fn hover_roof(&self, at: Option<Vec2>, invert: bool) {
        let brush = self.brush();
        let mode = brush.roof.mode;
        let snaps = self.shared.workspace.settings().snaps() != invert;
        let changed = {
            let mut state = lock(&self.shared.state);
            let position = at.filter(|_| mode == RoofMode::Ridge);
            let position = position.map(|at| state.view.map_position(at));
            let pointer = position.map(|at| if snaps { snapped(at) } else { at });
            let changed = state.editing.pointer != pointer;
            state.editing.pointer = pointer;
            // The marks show the eave with the width of the brush.
            state.editing.brush.get_or_insert(brush);
            changed
        };
        if changed {
            self.shared.change(|_| ());
        }
    }

    /// Stops dragging a box, without changing the map.
    pub(crate) fn stop_roofing(&self) {
        lock(&self.shared.state).editing.roofing.stop();
    }

    /// Size of the box being dragged, in cells.
    pub(crate) fn roof_box_size(&self) -> Option<Vec2> {
        let boxing = lock(&self.shared.state).editing.roofing.boxing?;
        let size = boxing.end - boxing.start;
        boxing.is_moved.then(|| Vec2::new(size.x.abs(), size.y.abs()) * (1.0 / CELL))
    }

    /// Chooses the style of new roofs.
    pub fn set_roof_texture(&self, texture: Option<TextureRef>) {
        let mut brush = self.brush();
        brush.roof.texture = texture;
        self.shared.workspace.settings().set_roof(&brush.roof);
        self.change_brush(brush);
    }

    /// The shading of the roofs of the shown level; nothing without a level.
    pub fn roof_look(&self) -> Option<RoofLook> {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level?;
        let level = map.world.levels.iter().find(|level| level.index == index)?;
        let roofs = &level.roofs;
        Some(RoofLook {
            shade: roofs.shade,
            sun_direction: roofs.sun_direction,
            contrast: roofs.shade_contrast,
        })
    }

    /// Changes the shading of all roofs of the shown level. Returns whether the map has changed.
    pub fn set_roof_shading(&self, shading: &RoofShading) -> bool {
        self.change_level(|editor, _| editor.set_roof_shading(shading))
    }

    fn insert_roof(&self, ridge: &[Vec2], width: f64) -> bool {
        let brush = self.brush().roof;
        let Some(width) = roof_width(width) else { return false };
        let Some(style) = brush.style(width) else { return false };
        let under = brush.under;
        let is_changed = self
            .change_level(|editor, library| editor.insert_roof(library, ridge, &style, under).0);
        if is_changed {
            self.shared.workspace.settings().add_recent_object(style.texture);
        }
        is_changed
    }
}

impl Session {
    /// Performs an edit of the shown level. Returns whether the map has changed.
    pub(crate) fn change_level(&self, build: impl FnOnce(&Editor, &Library) -> Edit) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| Editor::new(&map, level));
        let library = self.shared.workspace.library().unwrap_or_default();
        let Some(editor) = editor else { return false };
        self.shared.perform(build(&editor, &library), Vec::new())
    }
}
