//! Synthetic maps and packs for tests (DEC-013).

use serde_json::{json, Value};

/// Cells of [`sample_map`].
pub const WIDTH: usize = 3;
pub const HEIGHT: usize = 2;

pub const PACK: &str = "TestPack";

pub fn texture(path: &str) -> String {
    format!("res://packs/{PACK}/textures/{path}")
}

pub fn byte_list(bytes: &[u8]) -> String {
    let items: Vec<String> = bytes.iter().map(u8::to_string).collect();
    format!("PoolByteArray( {} )", items.join(", "))
}

/// A bitmap for `per_cell` points per cell with the given points set.
pub fn bitmap(per_cell: usize, points: &[(usize, usize)]) -> String {
    let (width, height) = (WIDTH * per_cell + 3, HEIGHT * per_cell + 3);
    let mut bytes = vec![0; width * height / 8 + 1];
    for (x, y) in points {
        let bit = y * width + x;
        bytes[bit / 8] |= 1 << (bit % 8);
    }
    byte_list(&bytes)
}

/// Weights with everything on one channel.
pub fn weights(channel: usize) -> String {
    let mut bytes = vec![0; WIDTH * HEIGHT * 64];
    bytes.iter_mut().skip(channel).step_by(4).for_each(|b| *b = 255);
    byte_list(&bytes)
}

/// A map with a single empty level.
pub fn empty_map() -> Value {
    let cells = ["-1"; WIDTH * HEIGHT].join(", ");
    json!({
        "header": {
            "creation_build": "1.0.0.0 synthetic",
            "creation_date": {"year": 2026, "month": 1, "day": 1},
            "uses_default_assets": false,
            "asset_manifest": [{
                "name": "Test pack", "id": PACK, "version": "1", "author": "Nobody"
            }],
            "editor_state": {
                "current_level": 0,
                "camera_position": "Vector2( 384, 256 )",
                "camera_zoom": 2.5,
                "trace_image": null
            }
        },
        "world": {
            "format": 3,
            "width": WIDTH,
            "height": HEIGHT,
            "next_node_id": "40",
            "next_prefab_id": "1",
            "msi": {
                "offset_map_size": 512, "max_offset_distance": 0.2, "cell_size": 64,
                "seed": "5f3759df"
            },
            "grid": {"color": "7f000000", "texture": "res://textures/grid/dotted_line.png"},
            "building_wear": null,
            "embedded": {},
            "levels": {"0": {
                "label": "Ground",
                "environment": {"baked_lighting": true, "ambient_light": "ffffffff"},
                "layers": {"-400": "Below Ground", "100": "User Layer 1"},
                "shapes": {"polygons": [], "walls": []},
                "tiles": {
                    "cells": format!("PoolIntArray( {cells} )"),
                    "colors": vec!["ffffffff"; WIDTH * HEIGHT],
                    "lookup": {"0": texture("tilesets/simple/unused.png")}
                },
                "patterns": [],
                "walls": [],
                "portals": [],
                "cave": {
                    "bitmap": bitmap(4, &[]),
                    "ground_color": "ff7f7e71", "wall_color": "ff7f7e71",
                    "texture": "res://textures/caves/colorable/floor.png"
                },
                "terrain": {
                    "enabled": true, "expand_slots": false, "smooth_blending": false,
                    "texture_1": texture("terrain/grass.png"),
                    "texture_2": "res://textures/terrain/unused.png",
                    "texture_3": null,
                    "texture_4": "res://textures/terrain/unused.png",
                    "splat": weights(0)
                },
                "water": {"disable_border": false},
                "materials": {},
                "paths": [],
                "objects": [],
                "lights": [],
                "roofs": {
                    "shade": true, "shade_contrast": 0.5, "sun_direction": 45, "roofs": []
                },
                "texts": []
            }}
        }
    })
}

pub fn portal(id: &str, wall: &str) -> Value {
    json!({
        "position": "Vector2( 256, 0 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "direction": "Vector2( 1, 0 )", "texture": texture("portals/door.png"), "radius": 64,
        "point_index": 0, "wall_id": wall, "wall_distance": 0.5, "closed": true, "node_id": id
    })
}

/// A map with at least one element of every kind.
pub fn sample_map() -> Value {
    let mut map = empty_map();
    map["world"]["embedded"] =
        json!({"note": {"width": 1, "height": 1, "format": "raw", "data": "/////w=="}});
    map["mod"] = json!({"some_mod": {"anything": [1, 2.50, "x"]}});
    let level = &mut map["world"]["levels"]["0"];
    level["shapes"] = json!({
        "polygons": ["PoolVector2Array( 0, 0, 256, 0, 256, 256, 0, 256 )"], "walls": [1]
    });
    level["tiles"]["cells"] = json!("PoolIntArray( 4, -1, -1, -1, -1, -1 )");
    level["tiles"]["lookup"]["4"] = json!(texture("tilesets/smart/wood.png"));
    level["patterns"] = json!([{
        "position": "Vector2( 0, 0 )", "shape_rotation": 0.5, "scale": "Vector2( 1, 1 )",
        "points": "PoolVector2Array( 0, 0, 64, 0, 64, 64 )", "layer": 100, "color": "ff102030",
        "outline": true, "texture": texture("patterns/colorable/tiles.png"), "rotation": 0.25,
        "node_id": "2"
    }]);
    level["walls"] = json!([{
        "points": "PoolVector2Array( 0, 0, 512, 0 )", "texture": texture("walls/brick.png"),
        "color": "ffffffff", "loop": false, "type": 0, "joint": 1, "normalize_uv": true,
        "shadow": true, "node_id": "1", "portals": [portal("3", "1")]
    }]);
    level["portals"] = json!([portal("4", "ffffffff")]);
    level["cave"]["bitmap"] = json!(bitmap(4, &[(1, 0), (2, 3)]));
    level["cave"]["entrance_bitmap"] = json!(bitmap(4, &[]));
    level["cave"]["texture"] = json!(texture("caves/rock/floor.png"));
    level["terrain"]["expand_slots"] = json!(true);
    for slot in 5..=8 {
        level["terrain"][format!("texture_{slot}")] = json!(texture("terrain/grass.png"));
    }
    level["terrain"]["splat2"] = json!(weights(3));
    let node = |polygon: &str, children: Value| {
        json!({
            "ref": 1, "polygon": polygon, "join": 0, "end": 0, "is_open": false,
            "deep_color": "ff3aa19a", "shallow_color": "808bceb0", "blend_distance": 2.5,
            "children": children
        })
    };
    let hole = node("PoolVector2Array( 64, 64, 96, 64, 96, 96 )", json!([]));
    let area = node("PoolVector2Array( 0, 0, 256, 0, 256, 256 )", json!([hole]));
    level["water"]["tree"] = node("PoolVector2Array(  )", json!([area]));
    level["materials"] = json!({"-100": [{
        "bitmap": bitmap(2, &[(3, 3)]), "texture": texture("materials/ice_tile.png"), "smooth": true
    }]});
    level["paths"] = json!([{
        "position": "Vector2( 10, 20 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "edit_points": "PoolVector2Array( 0, 0, 100, 50 )", "smoothness": 1,
        "texture": texture("paths/road.png"), "width": 128, "layer": -100, "fade_in": true,
        "fade_out": false, "grow": false, "shrink": true, "block_light": false, "loop": false,
        "node_id": "5"
    }]);
    level["objects"] = json!([
        {
            "position": "Vector2( 100.5, 200 )", "rotation": 1.5, "scale": "Vector2( -1, 1 )",
            "mirror": true, "texture": texture("objects/chair.png"), "layer": 100,
            "shadow": false, "block_light": true, "custom_color": "ff6b3834", "node_id": "6",
            "prefab_id": "0", "locked": true
        },
        {
            "position": "Vector2( 0, 0 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
            "mirror": false, "texture": "embedded://note", "layer": 100, "node_id": "7"
        }
    ]);
    level["lights"] = json!([{
        "position": "Vector2( 1, 2 )", "rotation": 0, "range": 5, "intensity": 0.75,
        "color": "ffefc05c", "texture": texture("lights/soft.png"), "shadows": true, "node_id": "8"
    }]);
    level["roofs"]["roofs"] = json!([{
        "position": "Vector2( 0, 0 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "points": "PoolVector2Array( 0, 0, 256, 0 )", "texture": texture("roofs/slate/tiles.png"),
        "width": 128, "type": 1, "node_id": "9"
    }]);
    level["texts"] = json!([{
        "text": "Hall \"A\"", "position": "Vector2( 5, 6 )", "font_name": "Serif", "font_size": 32,
        "font_color": "ff000000", "box_shape": 2, "box_border_width": 4,
        "box_background_color": "ffffffff", "box_border_color": "ff000000", "node_id": "a"
    }]);
    map
}

/// Builds an archive from paths and contents.
pub fn archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let padded = |path: &str| path.len().div_ceil(4) * 4;
    let table: usize = files.iter().map(|(path, _)| 36 + padded(path)).sum();
    let mut out = b"GDPC".to_vec();
    for number in [1u32, 3, 2, 1].into_iter().chain([0; 16]).chain([files.len() as u32]) {
        out.extend(number.to_le_bytes());
    }
    let mut offset = out.len() + table;
    for (path, content) in files {
        out.extend((padded(path) as u32).to_le_bytes());
        out.extend(path.as_bytes());
        out.resize(out.len() + padded(path) - path.len(), 0);
        out.extend((offset as u64).to_le_bytes());
        out.extend((content.len() as u64).to_le_bytes());
        out.extend([0; 16]);
        offset += content.len();
    }
    files.iter().for_each(|(_, content)| out.extend(content));
    out
}

/// Files of a pack, with paths relative to its folder.
pub fn pack(id: &str, version: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let description = json!({
        "name": format!("Pack {id}"), "id": id, "version": version, "author": "Nobody",
        "allow_3rd_party_mapping_software_to_read": false,
        "custom_color_overrides": {
            "enabled": true, "min_redness": 0.2, "min_saturation": 0.1, "red_tolerance": 0.05
        }
    })
    .to_string()
    .into_bytes();
    let mut all = vec![
        (format!("res://packs/{id}.json"), description.clone()),
        (format!("res://packs/{id}/pack.json"), description),
    ];
    all.extend(files.iter().map(|(path, c)| (format!("res://packs/{id}/{path}"), c.to_vec())));
    archive(&all)
}

/// Everything [`sample_map`] needs. The images are only placeholders.
pub fn sample_pack() -> Vec<u8> {
    const IMAGES: [&str; 20] = [
        "terrain/grass.png",
        "tilesets/smart/wood.png",
        "patterns/colorable/tiles.png",
        "walls/brick.png",
        "walls/brick_end.png",
        "portals/door.png",
        "caves/rock/floor.png",
        "caves/rock/wall.png",
        "materials/ice_tile.png",
        "materials/ice_border.png",
        "paths/road.png",
        "objects/chair.png",
        "objects/garden/bench.webp",
        "objects/readme.txt",
        "lights/soft.png",
        "roofs/slate/tiles.png",
        "roofs/slate/edge.png",
        "roofs/slate/ridge.png",
        "roofs/slate/hip.png",
        "tilesets/simple/stone.png",
    ];
    let images: Vec<String> = IMAGES.iter().map(|path| format!("textures/{path}")).collect();
    let mut files: Vec<(&str, &[u8])> =
        images.iter().map(|path| (path.as_str(), b"image".as_slice())).collect();
    files.extend([
        (
            "data/tilesets/wood.dungeondraft_tileset",
            br#"{"path": "textures/tilesets/smart/wood.png", "name": "Wood", "type": "custom_color", "color": "ffb28f6f"}"#.as_slice(),
        ),
        (
            "data/walls/brick.dungeondraft_wall",
            br#"{"path": "textures/walls/brick.png", "color": "ff605040"}"#,
        ),
        (
            "data/default.dungeondraft_tags",
            br#"{"tags": {"Colorable": ["textures/objects/chair.png"]}, "sets": {"Furniture": ["Colorable"]}}"#,
        ),
        ("data/walls/broken.dungeondraft_wall", b"{"),
    ]);
    pack(PACK, "2", &files)
}
