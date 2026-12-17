//! Writes a synthetic map with caves, materials, water, lights and texts, and a pack for it, into
//! the folder given as argument. It shows everything that is rare in real maps (DEC-013).

use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use image::{ImageFormat, Rgba, RgbaImage};
use macdraft_core::map::MapFile;
use macdraft_fixtures::{self as fixtures, texture, PACK};
use serde_json::{json, Value};

const WIDTH: u32 = 24;
const HEIGHT: u32 = 16;

/// A soft pattern that can be repeated.
fn pattern(width: u32, height: u32, color: [f32; 3], strength: f32) -> RgbaImage {
    RgbaImage::from_fn(width, height, |x, y| {
        let turn = |value: u32, size: u32, times: f32| {
            (value as f32 / size as f32 * times * std::f32::consts::TAU).sin()
        };
        let wave = turn(x, width, 3.0) * turn(y, height, 2.0)
            + 0.6 * turn(x, width, 7.0) * turn(y, height, 5.0)
            + 0.4 * turn(x + 2 * y, width, 11.0);
        let value = |channel: f32| (channel + strength * wave).clamp(0.0, 255.0) as u8;
        Rgba([value(color[0]), value(color[1]), value(color[2]), 255])
    })
}

fn disc(size: u32, color: [u8; 4]) -> RgbaImage {
    let middle = size as f32 / 2.0;
    RgbaImage::from_fn(size, size, |x, y| {
        let distance = (x as f32 + 0.5 - middle).hypot(y as f32 + 0.5 - middle);
        Rgba(if distance < middle - 4.0 { color } else { [0; 4] })
    })
}

/// Smart tiles with a dark line at every side without a neighbour.
fn smart_tiles() -> RgbaImage {
    // Up 1, left 2, right 4, down 8, row by row from the fourth row on.
    const SIDES: [[u8; 4]; 5] =
        [[15, 15, 15, 15], [12, 6, 14, 10], [13, 2, 1, 9], [9, 8, 4, 11], [5, 7, 6, 3]];
    let wood = pattern(1024, 2048, [176.0, 132.0, 84.0], 10.0);
    RgbaImage::from_fn(1024, 2048, |x, y| {
        let sides =
            (y / 256).checked_sub(3).map_or(15, |row| SIDES[row as usize][x as usize / 256]);
        let (x_in, y_in) = (x % 256, y % 256);
        let borders = [y_in < 24, x_in < 24, x_in >= 232, y_in >= 232];
        let is_border = borders.iter().enumerate().any(|(i, near)| *near && sides >> i & 1 == 0);
        if is_border {
            Rgba([70, 44, 24, 255])
        } else {
            *wood.get_pixel(x, y)
        }
    })
}

fn png(image: &RgbaImage) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

fn bitmap(per_cell: u32, is_set: impl Fn(f32, f32) -> bool) -> String {
    let (width, height) = (WIDTH * per_cell + 3, HEIGHT * per_cell + 3);
    let mut bytes = vec![0_u8; (width * height / 8 + 1) as usize];
    for y in 0..height {
        for x in 0..width {
            let cell = |value: u32| (value as f32 - 1.0) / per_cell as f32;
            if is_set(cell(x), cell(y)) {
                let bit = y * width + x;
                bytes[(bit / 8) as usize] |= 1 << (bit % 8);
            }
        }
    }
    fixtures::byte_list(&bytes)
}

fn ellipse(x: f32, y: f32, (left, top): (f32, f32), (wide, high): (f32, f32)) -> bool {
    ((x - left) / wide).powi(2) + ((y - top) / high).powi(2) < 1.0
}

/// Points around a middle, in cells.
fn ring((x, y): (f64, f64), (wide, high): (f64, f64), reverse: bool) -> String {
    let mut points: Vec<String> = (0..48)
        .map(|i| {
            let angle = f64::from(i) / 48.0 * std::f64::consts::TAU;
            let radius = 1.0 + 0.08 * (angle * 3.0).sin() + 0.05 * (angle * 7.0).cos();
            let (x, y) = (x + wide * radius * angle.cos(), y + high * radius * angle.sin());
            format!("{:.1}, {:.1}", x * 256.0, y * 256.0)
        })
        .collect();
    if reverse {
        points.reverse();
    }
    format!("PoolVector2Array( {} )", points.join(", "))
}

fn light(x: f64, y: f64, range: f64, color: &str, shape: &str, id: &str) -> Value {
    json!({
        "position": format!("Vector2( {}, {} )", x * 256.0, y * 256.0), "rotation": 0,
        "range": range, "intensity": 1.0, "color": color, "shadows": true, "node_id": id,
        "texture": format!("res://textures/lights/{shape}.png")
    })
}

fn text(content: &str, x: f64, y: f64, size: u32, shape: u32, font: &str, id: &str) -> Value {
    json!({
        "text": content, "position": format!("Vector2( {}, {} )", x * 256.0, y * 256.0),
        "font_name": font, "font_size": size, "font_color": "ff20180f", "box_shape": shape,
        "box_border_width": 3, "box_background_color": "ffefe4c8", "box_border_color": "ff5a3c1e",
        "node_id": id
    })
}

fn map() -> Value {
    let cells = (WIDTH * HEIGHT) as usize;
    let mut map = fixtures::empty_map();
    let world = &mut map["world"];
    world["width"] = json!(WIDTH);
    world["height"] = json!(HEIGHT);
    let level = &mut world["levels"]["0"];
    level["environment"]["ambient_light"] = json!("ff5a6080");
    let weights: Vec<u8> = [255, 0, 0, 0].repeat(cells * 16);
    level["terrain"]["splat"] = json!(fixtures::byte_list(&weights));
    for slot in ["texture_2", "texture_4"] {
        level["terrain"][slot] = Value::Null;
    }

    // A cave with an entrance on its right side.
    let cave =
        |x, y| ellipse(x, y, (5.0, 5.0), (3.6, 2.8)) || ellipse(x, y, (9.0, 4.5), (2.5, 1.0));
    level["cave"] = json!({
        "bitmap": bitmap(4, cave),
        "entrance_bitmap": bitmap(4, |x, y| ellipse(x, y, (11.2, 4.5), (1.0, 1.6))),
        "ground_color": "ff9a8f7d", "wall_color": "ff6f675b",
        "texture": texture("caves/colorable/floor.png")
    });
    level["materials"] = json!({"-400": [{
        "bitmap": bitmap(2, |x, y| ellipse(x, y, (17.5, 12.0), (4.0, 2.2))),
        "texture": texture("materials/sand_tile.png"), "smooth": true
    }]});

    let node = |polygon: String, children: Value| {
        json!({
            "ref": 1, "polygon": polygon, "join": 0, "end": 0, "is_open": false,
            "deep_color": "ff1f6f8c", "shallow_color": "c08bceb0", "blend_distance": 1.5,
            "children": children
        })
    };
    let island = node(ring((5.5, 12.0), (1.2, 0.8), true), json!([]));
    let lake = node(ring((5.5, 12.0), (4.2, 2.8), false), json!([island]));
    level["water"] = json!({"disable_border": false, "tree": node("PoolVector2Array(  )".into(), json!([lake]))});

    // A house of five by four cells with a closed door and a window.
    let (columns, rows) = (15..20, 3..7);
    let number = |i: usize| {
        let (x, y) = (i as u32 % WIDTH, i as u32 / WIDTH);
        if columns.contains(&x) && rows.contains(&y) {
            "0"
        } else {
            "-1"
        }
    };
    let numbers: Vec<&str> = (0..cells).map(number).collect();
    level["tiles"] = json!({
        "cells": format!("PoolIntArray( {} )", numbers.join(", ")),
        "colors": vec!["ffffffff"; cells],
        "lookup": {"0": texture("tilesets/smart/wood.png")}
    });
    let house = "PoolVector2Array( 3840, 768, 5120, 768, 5120, 1792, 3840, 1792 )";
    level["shapes"] = json!({"polygons": [house], "walls": [1]});
    let portal = |x: f64, y: f64, distance: f64, closed: bool, id: &str| {
        let mut portal = fixtures::portal(id, "1");
        portal["position"] = json!(format!("Vector2( {x}, {y} )"));
        portal["wall_distance"] = json!(distance);
        portal["closed"] = json!(closed);
        // Portals point along their wall, which runs back on the lower side.
        portal["direction"] =
            json!(if y > 1000.0 { "Vector2( -1, 0 )" } else { "Vector2( 1, 0 )" });
        portal
    };
    level["walls"] = json!([{
        "points": house, "texture": texture("walls/brick.png"), "color": "ff8a6a5a", "loop": true,
        "type": 0, "joint": 1, "normalize_uv": true, "shadow": true, "node_id": "1",
        "portals": [
            portal(4480.0, 768.0, 0.5, true, "2"), portal(4480.0, 1792.0, 2.5, false, "3")
        ]
    }]);
    level["objects"] = json!([
        {
            "position": "Vector2( 4096, 1280 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
            "mirror": false, "texture": texture("objects/column.png"), "layer": 100,
            "shadow": true, "block_light": true, "node_id": "4"
        }
    ]);
    level["lights"] = json!([
        light(17.5, 5.0, 5.0, "ffffc070", "soft", "5"),
        light(4.5, 5.0, 4.0, "ffff8040", "fragments", "6"),
        light(17.5, 12.0, 4.0, "ff80c0ff", "point", "7")
    ]);
    level["texts"] = json!([
        text("Cave", 4.0, 1.0, 40, 1, "Georgia", "8"),
        text("The Old Mill", 15.0, 0.6, 48, 2, "Georgia", "9"),
        text("Lake", 8.2, 13.4, 64, 0, "Baskerville", "a"),
        text("A font nobody has", 14.5, 14.8, 28, 1, "No Such Font", "b")
    ]);
    map
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::args_os().nth(1).ok_or("Name a folder.")?);
    fs::create_dir_all(&folder)?;
    let images = [
        ("terrain/grass.png", pattern(512, 512, [96.0, 128.0, 70.0], 9.0)),
        ("caves/colorable/floor.png", pattern(512, 512, [215.0, 215.0, 215.0], 16.0)),
        ("caves/colorable/wall.png", pattern(512, 48, [200.0, 200.0, 200.0], 30.0)),
        ("materials/sand_tile.png", pattern(512, 512, [214.0, 190.0, 130.0], 8.0)),
        ("materials/sand_border.png", pattern(512, 24, [150.0, 126.0, 80.0], 20.0)),
        ("tilesets/smart/wood.png", smart_tiles()),
        ("walls/brick.png", pattern(256, 40, [220.0, 220.0, 220.0], 20.0)),
        ("portals/door.png", pattern(160, 32, [120.0, 80.0, 40.0], 8.0)),
        ("objects/column.png", disc(160, [150, 150, 158, 255])),
    ];
    let mut files = Vec::new();
    for (path, image) in &images {
        files.push((format!("textures/{path}"), png(image)?));
    }
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (p.as_str(), b.as_slice())).collect();
    let map = MapFile::from_bytes(map().to_string().as_bytes())?;
    fs::write(folder.join("sample.dungeondraft_map"), map.to_text())?;
    fs::write(folder.join("sample.dungeondraft_pack"), fixtures::pack(PACK, "1", &files))?;
    println!("Wrote a map and its pack to {}", folder.display());
    Ok(())
}
