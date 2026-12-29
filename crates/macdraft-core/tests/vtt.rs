//! The Universal VTT export (REQ-042).

use std::sync::Arc;

use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::scene::{sight_lines, Assets, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_core::vtt::{universal_vtt, VttArea};
use macdraft_fixtures as fixtures;
use serde_json::{json, Value};

/// Every image is 64 pixels large; its opaque part is a triangle.
struct Triangles;

impl Assets for Triangles {
    fn size(&self, _: &TextureRef) -> Option<(u32, u32)> {
        Some((64, 64))
    }

    fn outlines(&self, _: &TextureRef) -> Arc<Vec<Vec<Vec2>>> {
        let corners = [(0.0, 0.0), (64.0, 0.0), (64.0, 64.0)];
        Arc::new(vec![corners.map(|(x, y)| Vec2::new(x, y)).to_vec()])
    }

    fn text(&self, _: &str, _: &str) -> TextShape {
        TextShape::default()
    }
}

fn sample() -> MapFile {
    let mut map = fixtures::sample_map();
    let level = &mut map["world"]["levels"]["0"];
    level["walls"].as_array_mut().unwrap().push(json!({
        "points": "PoolVector2Array( 0, 512, 256, 512, 256, 768 )",
        "texture": fixtures::texture("walls/brick.png"), "color": "ffffffff", "loop": true,
        "type": 0, "joint": 1, "normalize_uv": true, "shadow": true, "node_id": "b", "portals": []
    }));
    level["paths"][0]["block_light"] = json!(true);
    level["environment"] = json!({"baked_lighting": false, "ambient_light": "ff808080"});
    MapFile::from_bytes(map.to_string().as_bytes()).unwrap()
}

fn export(map: &MapFile, area: VttArea) -> Value {
    let level = &map.world.levels[0];
    let sight = sight_lines(map, level, &Library::default(), &Triangles).unwrap();
    let text = universal_vtt(map, level, &sight, area, 100, &[1, 2, 3]);
    serde_json::from_str(&text).unwrap()
}

fn point(value: &Value) -> (f64, f64) {
    (value["x"].as_f64().unwrap(), value["y"].as_f64().unwrap())
}

fn line(value: &Value) -> Vec<(f64, f64)> {
    value.as_array().unwrap().iter().map(point).collect()
}

#[test]
fn a_level_is_written_with_walls_doors_and_lights() {
    let map = sample();
    let area = VttArea { x: 0, y: 0, width: 3, height: 2 };
    let vtt = export(&map, area);
    let keys: Vec<&str> = vtt.as_object().unwrap().keys().map(String::as_str).collect();
    let expected = [
        "format",
        "resolution",
        "line_of_sight",
        "objects_line_of_sight",
        "portals",
        "environment",
        "lights",
        "image",
    ];
    assert_eq!(keys, expected, "in the order of the original");
    assert_eq!(vtt["format"].as_f64(), Some(0.3));
    let resolution = json!({
        "map_origin": {"x": 0, "y": 0}, "map_size": {"x": 3, "y": 2}, "pixels_per_grid": 100
    });
    assert_eq!(vtt["resolution"], resolution);

    // The open wall is cut at its door, in cells; the closed one ends where it begins.
    let lines: Vec<Vec<(f64, f64)>> =
        vtt["line_of_sight"].as_array().unwrap().iter().map(line).collect();
    assert!(lines.contains(&vec![(0.0, 0.0), (0.75, 0.0)]), "{lines:?}");
    assert!(lines.contains(&vec![(1.25, 0.0), (2.0, 0.0)]), "{lines:?}");
    assert!(lines.contains(&vec![(0.0, 2.0), (1.0, 2.0), (1.0, 3.0), (0.0, 2.0)]), "{lines:?}");
    let road = lines.iter().any(|l| l.first() == Some(&(10.0 / 256.0, 20.0 / 256.0)));
    assert!(road, "the path that blocks light: {lines:?}");
    assert!(lines.len() > 4, "the walls of the cave are there, too");

    // Only the chair blocks light; its outline is closed.
    let objects = vtt["objects_line_of_sight"].as_array().unwrap();
    assert_eq!(objects.len(), 1);
    let outline = line(&objects[0]);
    assert_eq!(outline.len(), 4);
    assert_eq!(outline.first(), outline.last());

    let portals = vtt["portals"].as_array().unwrap();
    assert_eq!(portals.len(), 2);
    let door = &portals[0];
    assert_eq!(point(&door["position"]), (1.0, 0.0));
    assert_eq!(line(&door["bounds"]), [(0.75, 0.0), (1.25, 0.0)]);
    assert_eq!(door["closed"], json!(true));
    assert_eq!(door["freestanding"], json!(false));
    assert_eq!(portals[1]["freestanding"], json!(true));

    let environment = json!({"baked_lighting": false, "ambient_light": "ff808080"});
    assert_eq!(vtt["environment"], environment);
    let light = &vtt["lights"][0];
    assert_eq!(point(&light["position"]), (1.0 / 256.0, 2.0 / 256.0));
    assert_eq!(light["range"].as_f64(), Some(5.0));
    assert_eq!(light["intensity"].as_f64(), Some(0.75));
    assert_eq!(light["color"], json!("ffefc05c"));
    assert_eq!(light["shadows"], json!(true));
    assert_eq!(vtt["image"], json!("AQID"));
}

#[test]
fn a_part_of_the_map_keeps_map_coordinates() {
    let map = sample();
    let vtt = export(&map, VttArea { x: 1, y: 1, width: 2, height: 1 });
    let resolution = json!({
        "map_origin": {"x": 1, "y": 1}, "map_size": {"x": 2, "y": 1}, "pixels_per_grid": 100
    });
    assert_eq!(vtt["resolution"], resolution);
    assert_eq!(point(&vtt["portals"][0]["position"]), (1.0, 0.0));
}
