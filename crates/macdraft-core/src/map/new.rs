//! New maps (REQ-026), with the fields that the original writes into a new map.

use std::ops::RangeInclusive;
use std::sync::Arc;

use serde_json::{json, Value};

use super::{MapError, MapFile, FORMAT};
use crate::edit::Editor;
use crate::library::Library;
use crate::texture::TextureRef;
use crate::variant::{self, Vec2};

/// Width and height of a new map in cells.
pub const NEW_MAP_SIDES: RangeInclusive<u32> = 1..=500;

/// Textures of the original that a new map names, as the original does.
const GRID: &str = "res://textures/grid/dotted_line.png";
/// The palette of the grid in a new map, also for maps without one.
pub const GRID_COLORS: [&str; 4] = ["7fffffff", "7fcccccc", "7f333333", "7f000000"];
const WEAR: &str = "res://textures/wear/grime.png";
const CAVE: &str = "res://textures/caves/colorable/floor.png";
const TERRAIN: [&str; 4] = [
    "res://textures/terrain/terrain_dirt.png",
    "res://textures/terrain/terrain_gravel.png",
    "res://textures/terrain/terrain_sand.png",
    "res://textures/terrain/terrain_snow.png",
];

/// When a map was created, in local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CreationDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 is Sunday.
    pub weekday: u32,
    pub dst: bool,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewMap {
    pub width: u32,
    pub height: u32,
    pub wall_shadow: bool,
    pub object_shadow: bool,
    pub building_wear: bool,
    /// Covers the whole map in brush 1; otherwise the original's first terrain texture does.
    pub terrain: Option<TextureRef>,
    pub created: CreationDate,
    /// Of the organic outlines; any number will do.
    pub seed: u32,
}

impl MapFile {
    /// A map with one empty level. Sizes beyond [`NEW_MAP_SIDES`] are refused.
    pub fn new_map(new: &NewMap, library: &Library) -> Result<Self, MapError> {
        let (width, height) = (new.width, new.height);
        if !NEW_MAP_SIDES.contains(&width) || !NEW_MAP_SIDES.contains(&height) {
            return Err(MapError::InvalidSize);
        }
        let mut map = Self::from_document(Arc::new(document(new)))?;
        if let Some(texture) = &new.terrain {
            let edit = Editor::new(&map, 0)
                .map(|editor| editor.set_terrain_texture(library, 0, texture))
                .unwrap_or_default();
            if !map.apply(&edit) {
                return Err(MapError::NotAMap);
            }
        }
        Ok(map)
    }
}

fn document(new: &NewMap) -> Value {
    let (width, height) = (new.width as usize, new.height as usize);
    let size = Vec2::new(width as f64, height as f64) * 256.0;
    // About the whole map on a screen of a thousand pixels.
    let zoom = (size.x.max(size.y) / 1000.0).max(0.5);
    let date = new.created;
    let colors = |list: &[&str]| json!(list);
    let object_colors = colors(&OBJECT_COLORS);
    json!({
        "header": {
            "creation_build": concat!("macDraft ", env!("CARGO_PKG_VERSION")),
            "creation_date": {
                "year": date.year, "month": date.month, "day": date.day, "weekday": date.weekday,
                "dst": date.dst, "hour": date.hour, "minute": date.minute, "second": date.second
            },
            "uses_default_assets": false,
            "asset_manifest": [],
            "editor_state": {
                "current_level": 0,
                "camera_position": (size * 0.5).to_text(),
                "camera_zoom": zoom,
                "guide_position": "null",
                "trace_image": null,
                "color_palettes": {
                    "object_custom_colors": object_colors,
                    "scatter_custom_colors": object_colors,
                    "light_colors": colors(&["ffeccd8b", "ffeaefca", "ff80beff", "ffffad58", "ff4dd569"]),
                    "grid_colors": colors(&GRID_COLORS),
                    "deep_water_colors": colors(&["ff3aa19a", "ff8bceb0", "ffffcc55", "ff3c8ab8"]),
                    "shallow_water_colors": colors(&["ff3ac3b2", "ff8bceb0", "ffcc5555", "ff54c1da"]),
                    "cave_ground_colors": colors(&["ff7f7e71"]),
                    "cave_wall_colors": colors(&["ff7f7e71"])
                },
                "object_tags_memory": {"set": 0, "tags": []},
                "scatter_tags_memory": {"set": 0, "tags": []},
                "object_library_memory": null,
                "scatter_library_memory": null,
                "path_library_memory": null,
                "sharpen_fonts": true
            }
        },
        "world": {
            "format": FORMAT,
            "width": width,
            "height": height,
            "next_node_id": "0",
            "next_prefab_id": "0",
            "msi": {
                "offset_map_size": 512, "max_offset_distance": 0.2, "cell_size": 64,
                "seed": format!("{:08x}", new.seed)
            },
            "grid": {"color": "7f000000", "texture": GRID},
            "building_wear": new.building_wear.then_some(WEAR),
            "wall_shadow": new.wall_shadow,
            "object_shadow": new.object_shadow,
            "trace_image_visible": false,
            "embedded": {},
            "levels": {"0": level(width, height)}
        }
    })
}

/// An empty level as the original makes it, for new maps and new levels (REQ-046).
pub(crate) fn level(width: usize, height: usize) -> Value {
    let cells = width * height;
    // Four bits per cell and side, and three more.
    let bits = (4 * width + 3) * (4 * height + 3);
    let bitmap = variant::bytes_to_text(&vec![0; bits / 8 + 1]);
    // Brush 1 everywhere, as in a new level of the original.
    let splat: Vec<u8> = [255, 0, 0, 0].repeat(cells * 16);
    json!({
        "label": "Ground",
        "environment": {"baked_lighting": true, "ambient_light": "ffffffff"},
        "layers": {
            "-400": "Below Ground", "-100": "Below Water", "100": "User Layer 1",
            "200": "User Layer 2", "300": "User Layer 3", "400": "User Layer 4",
            "700": "Above Walls", "900": "Above Roofs"
        },
        "shapes": {"polygons": [], "walls": []},
        "tiles": {
            "cells": variant::ints_to_text(&vec![-1; cells]),
            "colors": vec!["ffffffff"; cells],
            "lookup": {}
        },
        "patterns": [],
        "walls": [],
        "portals": [],
        "cave": {
            "bitmap": bitmap,
            "entrance_bitmap": bitmap,
            "ground_color": "ff7f7e71",
            "wall_color": "ff7f7e71",
            "texture": CAVE
        },
        "terrain": {
            "enabled": true,
            "expand_slots": false,
            "smooth_blending": false,
            "texture_1": TERRAIN[0],
            "texture_2": TERRAIN[1],
            "texture_3": TERRAIN[2],
            "texture_4": TERRAIN[3],
            "splat": variant::bytes_to_text(&splat)
        },
        "water": {"disable_border": false},
        "materials": {},
        "paths": [],
        "objects": [],
        "lights": [],
        "roofs": {"shade": true, "shade_contrast": 0.5, "sun_direction": 45, "roofs": []},
        "texts": []
    })
}

/// The original's palette for objects and scatter in a new map.
const OBJECT_COLORS: [&str; 30] = [
    "ff6b3834", "ffac584c", "ff885848", "ffc0866c", "ff8d6d58", "fff3a768", "ff685848", "ff9c8868",
    "ffae9254", "ffd8c888", "ff888868", "ffaab478", "ff92aa58", "ff87a868", "ff679865", "ff789868",
    "ff546d56", "ff68887c", "ff667878", "ff809dab", "ff61788d", "ff535869", "ff786878", "ff886878",
    "ff905868", "ff994858", "ffd8d8d8", "ff8a8a8a", "ff585858", "ff282828",
];
