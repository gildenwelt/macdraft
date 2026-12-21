//! Painting materials while the library shows them and one is chosen (REQ-033). A stroke is shown
//! while it is painted and written into the map in one step when the pointer is released.

use macdraft_core::edit::{
    material_brush_radius, material_smooth, used_materials, Editor, MaterialStroke, MATERIAL_SIZES,
};
use macdraft_core::map::{Level, Material};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use serde::{Deserialize, Serialize};

use crate::cave::circle;
use crate::placing::Kind;
use crate::session::Session;
use crate::workspace::lock;

/// How the material brush paints (REQ-033). The material is the texture of the brush.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialStyle {
    /// 0 to 4.
    pub size: usize,
    pub layer: i32,
    /// For materials the layer does not have yet.
    pub smooth: bool,
}

impl Default for MaterialStyle {
    /// As in the original.
    fn default() -> Self {
        Self { size: 1, layer: -400, smooth: false }
    }
}

impl MaterialStyle {
    pub(crate) fn clamped(self) -> Self {
        Self { size: self.size.min(MATERIAL_SIZES - 1), ..self }
    }
}

/// What the material brush does at the moment.
#[derive(Debug, Clone, Default)]
pub(crate) struct Materializing {
    /// On the map.
    pub pointer: Option<Vec2>,
    pub stroke: Option<MaterialStroke>,
    /// Erases instead of painting.
    erases: bool,
    /// Whether a new material is smooth.
    smooth: bool,
}

impl Materializing {
    /// The outline of the brush at the pointer.
    pub(crate) fn circle(&self, size: usize) -> Vec<[Vec2; 2]> {
        self.pointer.map_or_else(Vec::new, |centre| circle(centre, material_brush_radius(size)))
    }

    /// Shows the stroke in a copy of the level.
    pub(crate) fn show(&self, level: &mut Level) {
        let Some(stroke) = &self.stroke else { return };
        let texture = Some(stroke.texture().clone());
        let layer = stroke.layer();
        let found = level.materials.iter_mut().find(|m| m.layer == layer && m.texture == texture);
        match found {
            Some(material) => material.bitmap = stroke.grid(),
            None => {
                let material =
                    Material { layer, bitmap: stroke.grid(), texture, smooth: self.smooth };
                let at = level.materials.partition_point(|m| m.layer <= layer);
                level.materials.insert(at, material);
            }
        }
    }
}

impl Session {
    /// Whether the pointer paints a material.
    pub(crate) fn paints_materials(&self) -> bool {
        let state = lock(&self.shared.state);
        let editing = &state.editing;
        let has_material = editing.brush.as_ref().is_some_and(|b| b.kind() == Kind::Materials);
        editing.focus == Some(Kind::Materials) && has_material
    }

    /// Begins a stroke at a point of the window. `erases` takes the material away. Returns
    /// whether a stroke has begun; not if the material cannot be read.
    pub fn press_material(&self, at: Vec2, erases: bool) -> bool {
        if !self.paints_materials() {
            return false;
        }
        let brush = self.brush();
        let Some(texture) = brush.texture.clone() else { return false };
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| Editor::new(&map, level));
        let stroke =
            editor.and_then(|editor| editor.material_stroke(brush.material.layer, &texture));
        let Some(stroke) = stroke else { return false };
        {
            let painting = &mut lock(&self.shared.state).editing.materializing;
            painting.stroke = Some(stroke);
            (painting.erases, painting.smooth) = (erases, brush.material.smooth);
        }
        self.drag_material(at);
        true
    }

    /// Paints where the pointer is now.
    pub fn drag_material(&self, at: Vec2) {
        let size = self.brush().material.size;
        let is_changed = {
            let mut state = lock(&self.shared.state);
            let position = state.view.map_position(at);
            let painting = &mut state.editing.materializing;
            painting.pointer = Some(position);
            let set = !painting.erases;
            let Some(stroke) = painting.stroke.as_mut() else { return };
            stroke.dab(position, size, set)
        };
        self.shared.change(|_| ());
        if is_changed {
            self.shared.prepare_again();
        }
    }

    /// Writes the stroke into the map. Returns whether it has changed.
    pub fn release_material(&self) -> bool {
        let Some(stroke) = lock(&self.shared.state).editing.materializing.stroke.take() else {
            return false;
        };
        let smooth = self.brush().material.smooth;
        let map = self.shared.map();
        let library = self.shared.workspace.library().unwrap_or_default();
        let edit = Editor::new(&map, stroke.level())
            .map(|editor| editor.paint_material(&library, &stroke, smooth));
        let is_changed = self.shared.perform(edit.unwrap_or_default(), Vec::new());
        if is_changed {
            self.shared.workspace.settings().add_recent_object(stroke.texture().clone());
        } else {
            self.shared.prepare_again();
        }
        is_changed
    }

    /// Shows the brush at a point of the window.
    pub(crate) fn hover_material(&self, at: Option<Vec2>) {
        {
            let mut state = lock(&self.shared.state);
            let position = at.map(|at| state.view.map_position(at));
            state.editing.materializing.pointer = position;
        }
        self.shared.change(|_| ());
    }

    /// The materials of the chosen layer of the shown level.
    pub fn used_materials(&self) -> Vec<TextureRef> {
        let layer = self.brush().material.layer;
        self.with_level(|level| used_materials(level, layer)).unwrap_or_default()
    }

    /// Whether the chosen material of the chosen layer is smooth. Nothing if the layer does not
    /// have it.
    pub fn material_smooth(&self) -> Option<bool> {
        let brush = self.brush();
        if brush.kind() != Kind::Materials {
            return None;
        }
        let texture = brush.texture?;
        self.with_level(|level| material_smooth(level, brush.material.layer, &texture))?
    }

    /// Makes the chosen material smooth or not, in the layer if it has it, and for new ones.
    /// Returns whether the map has changed.
    pub fn set_material_smooth(&self, on: bool) -> bool {
        let mut brush = self.brush();
        brush.material.smooth = on;
        self.shared.workspace.settings().set_material(brush.material);
        let texture = brush.texture.clone().filter(|_| brush.kind() == Kind::Materials);
        let layer = brush.material.layer;
        self.change_brush(brush);
        let Some(texture) = texture else { return false };
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let edit = level
            .and_then(|level| Editor::new(&map, level))
            .map(|editor| editor.set_material_smooth(layer, &texture, on));
        self.shared.perform(edit.unwrap_or_default(), Vec::new())
    }

    fn with_level<T>(&self, read: impl FnOnce(&Level) -> T) -> Option<T> {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        map.world.levels.iter().find(|level| Some(level.index) == index).map(read)
    }
}
