use std::sync::Arc;

use macdraft_core::json;
use macdraft_core::library::Library;
use macdraft_core::map::*;
use macdraft_core::scene::{Assets, Scene, SceneOptions, Stage, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_fixtures::{self as fixtures, byte_list};
use proptest::prelude::*;
use serde_json::{json, Value};

fn read(map: &Value) -> MapFile {
    MapFile::from_bytes(json::write(map).as_bytes()).unwrap()
}

/// Changes the only level of the sample map and returns the issues as text.
fn issues_after(change: impl Fn(&mut Value)) -> Vec<String> {
    let mut map = fixtures::sample_map();
    change(&mut map["world"]["levels"]["0"]);
    read(&map).issues.iter().map(ToString::to_string).collect()
}

#[test]
fn an_empty_map_has_no_issues() {
    let map = read(&fixtures::empty_map());
    assert_eq!(map.issues, []);
    assert_eq!((map.world.width, map.world.height), (3, 2));
    assert_eq!(map.header.camera_position, Some(Vec2::new(384.0, 256.0)));
    assert_eq!(map.world.distortion.unwrap().seed, 0x5f37_59df);
}

#[test]
fn every_element_is_read() {
    let map = read(&fixtures::sample_map());
    assert_eq!(map.issues, []);
    let level = &map.world.levels[0];
    assert_eq!(level.label, "Ground");
    assert_eq!(level.layers[&-400], "Below Ground");

    assert_eq!(level.shapes.walls, [1]);
    assert_eq!(level.shapes.polygons[0].len(), 4);
    assert_eq!(level.tiles.cells[0], 4);
    let pattern = &level.patterns[0];
    assert_eq!((pattern.shape_rotation, pattern.texture_rotation), (0.5, 0.25));

    let wall = &level.walls[0];
    assert_eq!((wall.kind, wall.joint, wall.closed), (WallKind::Building, Joint::Bevel, false));
    assert_eq!(wall.portals[0].wall_id, Some(1));
    assert_eq!(level.portals[0].wall_id, None);

    let cave = level.cave.as_ref().unwrap();
    assert_eq!((cave.bitmap.width, cave.bitmap.height), (15, 11));
    assert!(cave.bitmap.get(1, 0) && cave.bitmap.get(2, 3) && !cave.bitmap.get(0, 0));
    assert!(!cave.bitmap.get(15, 0) && !cave.bitmap.get(0, 11));

    let terrain = level.terrain.as_ref().unwrap();
    let used: Vec<bool> = terrain.slots.iter().map(|slot| slot.used).collect();
    assert_eq!(used, [true, false, false, false, false, false, false, true]);

    assert_eq!(level.water.count(), 2);
    let area = &level.water.root.as_ref().unwrap().children[0];
    assert_eq!((area.blend_distance, area.shallow_color.a), (2.5, 0x80));
    assert_eq!(level.materials[0].layer, -100);
    assert!(level.materials[0].bitmap.get(3, 3));

    assert_eq!(level.paths[0].edit_points[1], Vec2::new(100.0, 50.0));
    let object = &level.objects[0];
    assert_eq!(object.common.node_id, Some(6));
    assert_eq!(object.common.prefab_id.as_deref(), Some("0"));
    assert!(object.common.locked && object.mirror && !object.shadow && object.block_light);
    assert!(level.objects[1].shadow, "objects have a shadow by default");
    assert_eq!(level.lights[0].range, 5.0);
    assert_eq!(level.roofs.roofs[0].kind, RoofKind::Hip);
    assert_eq!(level.texts[0].text, "Hall \"A\"");
    assert_eq!(level.texts[0].text_box.as_ref().unwrap().shape, BoxShape::Rounded);
    assert!(!map.world.embedded["note"].is_png);
}

#[test]
fn writing_returns_the_same_bytes() {
    let mut map = fixtures::sample_map();
    map["world"]["future"] = json!({"z": 1, "a": [true, null]});
    let text = json::write(&map).replace("2.5,", "2.500,");
    let read = MapFile::from_bytes(text.as_bytes()).unwrap();
    assert_eq!(read.to_text(), text);
}

#[test]
fn a_broken_element_does_not_affect_the_others() {
    let mut map = fixtures::sample_map();
    map["world"]["levels"]["0"]["objects"][0]["position"] = json!("Vector2( 1 )");
    let map = read(&map);
    assert_eq!(map.world.levels[0].objects.len(), 1);
    let issues: Vec<String> = map.issues.iter().map(ToString::to_string).collect();
    assert_eq!(issues, ["world/levels/0/objects/0/position: expected a vector"]);
}

#[test]
fn problems_name_their_location() {
    let at = "world/levels/0";
    assert_eq!(
        issues_after(|l| l["objects"][0]["sparkle"] = json!(1)),
        [format!("{at}/objects/0/sparkle: unknown field")]
    );
    assert_eq!(
        issues_after(|l| l["walls"][0]["portals"][0]["node_id"] = json!("6")),
        [format!("{at}/objects: id 6 is used more than once")]
    );
    assert_eq!(
        issues_after(|l| l["roofs"]["roofs"][0]["type"] = json!(9)),
        [format!("{at}/roofs/roofs/0/type: expected a known type number")]
    );
    assert_eq!(
        issues_after(|l| l["terrain"]["splat"] = json!(byte_list(&[1, 2]))),
        [format!("{at}/terrain/splat: expected 384 values, found 2")]
    );
}

#[test]
fn a_damaged_entrance_bitmap_leaves_the_cave_intact() {
    let mut map = fixtures::sample_map();
    map["world"]["levels"]["0"]["cave"]["entrance_bitmap"] = json!(byte_list(&[0]));
    let map = read(&map);
    let cave = map.world.levels[0].cave.as_ref().unwrap();
    assert!(cave.entrances.is_none());
    assert_eq!(map.issues[0].kind, IssueKind::WrongSize { expected: 21, found: 1 });
}

#[test]
fn older_notations_are_accepted() {
    let mut map = fixtures::sample_map();
    map["world"]["format"] = json!(2);
    let level = &mut map["world"]["levels"]["0"];
    level["walls"][0]["portals"][0]["wall_id"] = json!(16);
    level["portals"][0]["wall_id"] = json!(-1);
    level["tiles"] = level["tiles"]["cells"].take();
    for key in ["patterns", "roofs", "texts"] {
        level.as_object_mut().unwrap().shift_remove(key);
    }
    let map = read(&map);
    assert_eq!(map.issues.len(), 1, "{:?}", map.issues);
    assert_eq!(map.issues[0].kind, IssueKind::OlderFormat { found: 2 });
    let level = &map.world.levels[0];
    assert_eq!(level.walls[0].portals[0].wall_id, Some(16));
    assert_eq!(level.portals[0].wall_id, None);
    assert_eq!((level.tiles.cells[0], level.tiles.colors.is_none()), (4, true));
}

#[test]
fn water_colours_may_be_stored_once() {
    let mut map = fixtures::sample_map();
    let water = &mut map["world"]["levels"]["0"]["water"];
    for key in ["deep_color", "shallow_color", "blend_distance"] {
        water["tree"]["children"][0].as_object_mut().unwrap().shift_remove(key);
    }
    water["deep_color"] = json!("ff000001");
    water["blend_distance"] = json!(4);
    let map = read(&map);
    let root = map.world.levels[0].water.root.as_ref().unwrap();
    assert_eq!((root.children[0].deep_color.b, root.children[0].blend_distance), (1, 4.0));

    // As in the original, they cover the look of every area.
    let mut map = fixtures::sample_map();
    map["world"]["levels"]["0"]["water"]["deep_color"] = json!("ff000001");
    let map = read(&map);
    let root = map.world.levels[0].water.root.as_ref().unwrap();
    assert_eq!(root.children[0].deep_color.b, 1);
    assert_eq!(root.children[0].shallow_color.a, 255, "that of the original");
}

#[test]
fn unusable_files_are_refused() {
    let error = |map: &Value| MapFile::from_bytes(map.to_string().as_bytes()).unwrap_err();
    assert!(matches!(MapFile::from_bytes(b"{\"world\""), Err(MapError::Json(_))));
    assert!(matches!(error(&json!([])), MapError::NotAMap));
    assert!(matches!(error(&json!({"world": {}})), MapError::NotAMap));
    let mut map = fixtures::empty_map();
    map["world"]["width"] = json!(1_000_000_000);
    assert!(matches!(error(&map), MapError::InvalidSize));
    map["world"]["format"] = json!(4);
    assert!(matches!(error(&map), MapError::NewerFormat { found: 4 }));
}

/// Paths to all values of a document.
fn pointers(value: &Value, path: String, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            map.iter().for_each(|(k, v)| pointers(v, format!("{path}/{k}"), out));
        }
        Value::Array(items) => {
            items.iter().enumerate().for_each(|(i, v)| pointers(v, format!("{path}/{i}"), out));
        }
        _ => {}
    }
    out.push(path);
}

/// Every image is a square with the same outline, every character a triangle.
struct Anything;

impl Assets for Anything {
    fn size(&self, _: &TextureRef) -> Option<(u32, u32)> {
        Some((64, 64))
    }

    fn outlines(&self, _: &TextureRef) -> Arc<Vec<Vec<Vec2>>> {
        let corners = [(0.0, 0.0), (64.0, 0.0), (64.0, 64.0)];
        Arc::new(vec![corners.map(|(x, y)| Vec2::new(x, y)).to_vec()])
    }

    fn text(&self, _: &str, text: &str) -> TextShape {
        let letter = [(0.0, 0.0), (1.0, 0.0), (0.0, -1.0)].map(|(x, y)| Vec2::new(x, y)).to_vec();
        TextShape {
            outlines: vec![vec![letter]; text.len()],
            width: 1.0,
            ascent: 1.0,
            ..TextShape::default()
        }
    }
}

#[test]
fn every_element_is_part_of_the_scene() {
    let map = read(&fixtures::sample_map());
    let options = SceneOptions { grid: true };
    let scene = Scene::build(&map, &map.world.levels[0], &Library::default(), &Anything, options);
    assert!(scene.not_drawn.is_empty(), "{:?}", scene.not_drawn);
    assert!(scene.shore.is_some());
    let stages: Vec<Stage> = scene.batches.iter().map(|batch| batch.stage).collect();
    assert!(stages.is_sorted() && stages.contains(&Stage::Light));
}

#[test]
fn unusable_random_tables_are_reported() {
    let mut map = fixtures::sample_map();
    map["world"]["msi"]["offset_map_size"] = json!(2_000_000_000);
    let map = read(&map);
    let level = &map.world.levels[0];
    let scene = Scene::build(&map, level, &Library::default(), &Anything, Default::default());
    assert_eq!(scene.not_drawn, [("irregular_outlines", 2)].into());
}

proptest! {
    #[test]
    fn replaced_values_never_panic(index: prop::sample::Index, choice in 0..8usize) {
        let mut map = fixtures::sample_map();
        let mut paths = Vec::new();
        pointers(&map, String::new(), &mut paths);
        *map.pointer_mut(index.get(&paths)).unwrap() = [
            json!(null), json!(-1), json!(1e300), json!("PoolByteArray( 1, 2, 3 )"),
            json!(""), json!([]), json!({}), json!([{}, 1, "x"]),
        ][choice].clone();
        let text = json::write(&map);
        if let Ok(read) = MapFile::from_bytes(text.as_bytes()) {
            prop_assert_eq!(read.to_text(), text);
            let _ = macdraft_core::report::describe(&read, Some(&Default::default()));
            for level in &read.world.levels {
                let options = SceneOptions { grid: true };
                let scene = Scene::build(&read, level, &Library::default(), &Anything, options);
                let count = scene.vertices.len() as u32;
                prop_assert!(scene.indices.iter().all(|index| *index < count));
            }
        }
    }

    #[test]
    fn damaged_files_never_panic(at: prop::sample::Index, byte: u8, cut: bool) {
        let mut bytes = json::write(&fixtures::sample_map()).into_bytes();
        let at = at.index(bytes.len());
        bytes[at] = byte;
        if cut {
            bytes.truncate(at);
        }
        let _ = MapFile::from_bytes(&bytes);
    }
}
