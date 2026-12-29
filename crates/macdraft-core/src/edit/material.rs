//! Painting materials with a brush (REQ-033).
//!
//! A level keeps its materials by layer, each with a bitmap, a texture and whether it is smooth. A
//! stroke works on a copy of the bitmap of one material in one layer and is written into the map
//! in one step when it is finished.

use serde_json::{Map, Value};

use super::cave::{is_spaced, paint_disc, Grid};
use super::{list_packs, Change, Edit, Editor};
use crate::library::Library;
use crate::map::{BitGrid, Level};
use crate::texture::TextureRef;
use crate::variant::{self, Vec2};

/// Number of brush sizes, as in the original.
pub const MATERIAL_SIZES: usize = 5;
/// Width of the brushes in cells, as in the original.
const WIDTHS: [usize; MATERIAL_SIZES] = [3, 4, 5, 6, 7];
/// Side of a cell of the bitmaps of materials in map units.
const CELL: f64 = 128.0;

/// Radius of the outline of the brush at the pointer, in map units.
pub fn material_brush_radius(size: usize) -> f64 {
    (size.min(MATERIAL_SIZES - 1) + 1) as f64 * CELL
}

/// The textures of the materials in a layer of a level, in their order.
pub fn used_materials(level: &Level, layer: i32) -> Vec<TextureRef> {
    let materials = level.materials.iter().filter(|material| material.layer == layer);
    materials.filter_map(|material| material.texture.clone()).collect()
}

/// Whether a material of a layer is smooth. Nothing if the layer does not have it.
pub fn material_smooth(level: &Level, layer: i32, texture: &TextureRef) -> Option<bool> {
    let found = level
        .materials
        .iter()
        .find(|material| material.layer == layer && material.texture.as_ref() == Some(texture));
    found.map(|material| material.smooth)
}

/// The bitmap of one material of a layer while a stroke paints it.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialStroke {
    level: u32,
    layer: i32,
    texture: TextureRef,
    width: u32,
    height: u32,
    bits: Vec<u8>,
    last: Option<Vec2>,
    is_changed: bool,
}

impl MaterialStroke {
    pub fn level(&self) -> u32 {
        self.level
    }

    pub fn layer(&self) -> i32 {
        self.layer
    }

    pub fn texture(&self) -> &TextureRef {
        &self.texture
    }

    pub fn is_changed(&self) -> bool {
        self.is_changed
    }

    /// Paints with the brush at a position of the map, or erases with `set` off. Returns whether
    /// a bit has changed.
    pub fn dab(&mut self, at: Vec2, size: usize, set: bool) -> bool {
        if !is_spaced(&mut self.last, at) {
            return false;
        }
        let width = WIDTHS[size.min(MATERIAL_SIZES - 1)];
        let grid = Grid { columns: self.width, rows: self.height, cell: CELL, margin: 1.0 };
        let is_changed = paint_disc(&mut self.bits, grid, at, width, set);
        self.is_changed |= is_changed;
        is_changed
    }

    /// The bitmap as it is now, for showing the stroke.
    pub fn grid(&self) -> BitGrid {
        BitGrid::new(self.width, self.height, self.bits.clone()).unwrap_or_else(BitGrid::empty)
    }
}

impl Editor<'_> {
    /// The materials of the level as they are in the file. Nothing if they cannot be read.
    fn materials(&self) -> Option<Map<String, Value>> {
        match self.document.get("materials") {
            None => Some(Map::new()),
            Some(Value::Object(materials)) => Some(materials.clone()),
            Some(_) => None,
        }
    }

    /// A stroke on a material of a layer, which is empty if the layer does not have it. Nothing
    /// if its bitmap cannot be read; it stays as it is then.
    pub fn material_stroke(&self, layer: i32, texture: &TextureRef) -> Option<MaterialStroke> {
        let width = self.map.world.width.checked_mul(2)?.checked_add(3)?;
        let height = self.map.world.height.checked_mul(2)?.checked_add(3)?;
        let length = (u64::from(width) * u64::from(height) / 8 + 1) as usize;
        let materials = self.materials()?;
        let bits = match find(&materials, layer, texture)? {
            Some(at) => {
                let entry = &materials[&layer.to_string()][at];
                let bits = variant::parse_bytes(entry.get("bitmap")?.as_str()?)?;
                (bits.len() == length).then_some(bits)?
            }
            None => vec![0; length],
        };
        Some(MaterialStroke {
            level: self.level.index,
            layer,
            texture: texture.clone(),
            width,
            height,
            bits,
            last: None,
            is_changed: false,
        })
    }

    /// Writes a stroke into the map. A material the layer does not have yet is added at the end of
    /// its list, smooth or not; one that is erased completely is removed.
    pub fn paint_material(&self, library: &Library, stroke: &MaterialStroke, smooth: bool) -> Edit {
        if stroke.level != self.level.index || !stroke.is_changed {
            return Edit::default();
        }
        let Some(mut materials) = self.materials() else { return Edit::default() };
        let Some(found) = find(&materials, stroke.layer, &stroke.texture) else {
            return Edit::default();
        };
        let is_empty = stroke.bits.iter().all(|byte| *byte == 0);
        let bitmap = Value::from(variant::bytes_to_text(&stroke.bits));
        let key = stroke.layer.to_string();
        let list = materials.entry(key).or_insert_with(|| Value::Array(Vec::new()));
        let Some(list) = list.as_array_mut() else { return Edit::default() };
        match found {
            Some(at) if is_empty => _ = list.remove(at),
            Some(at) => {
                let Some(entry) = list[at].as_object_mut() else { return Edit::default() };
                entry.insert("bitmap".into(), bitmap);
            }
            None if is_empty => return Edit::default(),
            None => {
                let mut entry = Map::new();
                entry.insert("bitmap".into(), bitmap);
                entry.insert("texture".into(), stroke.texture.path().into());
                entry.insert("smooth".into(), smooth.into());
                list.push(Value::Object(entry));
            }
        }
        let mut changes: Vec<Change> = self.materials_change(materials).into_iter().collect();
        if changes.is_empty() {
            return Edit::default();
        }
        changes.extend(list_packs(self.map, library, Some(&stroke.texture)));
        Edit { changes }
    }

    /// Makes a material of a layer smooth or not.
    pub fn set_material_smooth(&self, layer: i32, texture: &TextureRef, smooth: bool) -> Edit {
        let Some(mut materials) = self.materials() else { return Edit::default() };
        let Some(Some(at)) = find(&materials, layer, texture) else { return Edit::default() };
        let entry = materials.get_mut(&layer.to_string()).and_then(|list| list.get_mut(at));
        let Some(entry) = entry.and_then(Value::as_object_mut) else { return Edit::default() };
        entry.insert("smooth".into(), smooth.into());
        Edit { changes: self.materials_change(materials).into_iter().collect() }
    }

    fn materials_change(&self, materials: Map<String, Value>) -> Option<Change> {
        let before = self.document.get("materials").cloned();
        let after = Some(Value::Object(materials));
        let path = ["world", "levels", &self.level.index.to_string(), "materials"];
        (before != after).then(|| Change::Value {
            path: path.iter().map(|key| (*key).to_owned()).collect(),
            before,
            after,
        })
    }
}

/// The place of a material in the list of its layer, if it is there. Nothing if the layer cannot be
/// read.
fn find(materials: &Map<String, Value>, layer: i32, texture: &TextureRef) -> Option<Option<usize>> {
    let Some(list) = materials.get(&layer.to_string()) else { return Some(None) };
    let list = list.as_array()?;
    Some(
        list.iter()
            .position(|entry| entry.get("texture").and_then(Value::as_str) == Some(texture.path())),
    )
}
