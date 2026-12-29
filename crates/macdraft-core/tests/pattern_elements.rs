//! Patterns as elements: chosen, moved, mirrored, copied, sorted and changed (REQ-035).

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use macdraft_core::edit::{pattern_outline, Edit, Editor, Motion, Order, Property};
use macdraft_core::library::Library;
use macdraft_core::map::{Issue, IssueKind, List, MapFile, Place};
use macdraft_core::pick;
use macdraft_core::scene::{Assets, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures::{self as fixtures, texture};
use serde_json::{json, Value};

struct Nothing;

impl Assets for Nothing {
    fn size(&self, _: &TextureRef) -> Option<(u32, u32)> {
        None
    }

    fn outlines(&self, _: &TextureRef) -> Arc<Vec<Vec<Vec2>>> {
        Arc::default()
    }

    fn text(&self, _: &str, _: &str) -> TextShape {
        TextShape::default()
    }
}

/// Three squares of 100 by 100, sorted by layer: a plain one on layer -100 at (1000, 0), one
/// with a texture and a field unknown to macDraft on layer 100 at (0, 0), and a plain one on
/// layer 100 at (2000, 0).
fn read() -> MapFile {
    let square = "PoolVector2Array( 0, 0, 100, 0, 100, 100, 0, 100 )";
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["patterns"] = json!([{
        "position": "Vector2( 1000, 0 )", "shape_rotation": 0, "scale": "Vector2( 1, 1 )",
        "points": square, "layer": -100, "color": "ffffffff", "outline": false, "node_id": "6"
    }, {
        "position": "Vector2( 0, 0 )", "shape_rotation": 0, "scale": "Vector2( 1, 1 )",
        "points": square, "layer": 100, "color": "ffffffff", "outline": false,
        "texture": texture("patterns/normal/stones.png"), "rotation": 0.5, "unknown": 7,
        "node_id": "5"
    }, {
        "position": "Vector2( 2000, 0 )", "shape_rotation": 0, "scale": "Vector2( 1, 1 )",
        "points": square, "layer": 100, "color": "ffffffff", "outline": false, "node_id": "7"
    }]);
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

fn place(at: usize) -> Place {
    Place::new(List::Patterns, at)
}

fn patterns(map: &MapFile) -> &Vec<Value> {
    map.document()["world"]["levels"]["0"]["patterns"].as_array().unwrap()
}

fn ids(map: &MapFile) -> Vec<&str> {
    patterns(map).iter().map(|pattern| pattern["node_id"].as_str().unwrap()).collect()
}

/// Applies the edit, checks that the map reads the same from its text without problems, and that
/// taking it back gives the same bytes.
fn apply(map: &mut MapFile, edit: &Edit) {
    assert!(!edit.is_empty());
    let before = map.to_text();
    assert!(map.apply(edit));
    let checked = map.to_checked_text().unwrap();
    let again = MapFile::from_bytes(checked.as_bytes()).unwrap();
    // The unknown field is reported, and nothing else.
    let is_unknown = |issue: &Issue| issue.kind == IssueKind::UnknownField;
    assert!(again.issues.iter().all(is_unknown), "{:?}", again.issues);
    assert_eq!(again.world.levels[0].patterns, map.world.levels[0].patterns);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn close(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-6
}

#[test]
fn patterns_are_chosen_like_other_elements() {
    let map = read();
    let level = &map.world.levels[0];
    assert_eq!(pick::at(level, &Nothing, Vec2::new(1050.0, 50.0), 0.0), Some(place(0)), "plain");
    assert_eq!(pick::at(level, &Nothing, Vec2::new(50.0, 50.0), 0.0), Some(place(1)));
    assert_eq!(pick::at(level, &Nothing, Vec2::new(105.0, 50.0), 10.0), Some(place(1)), "edge");
    assert_eq!(pick::at(level, &Nothing, Vec2::new(150.0, 50.0), 10.0), None);
    let found = pick::within(level, &Nothing, Vec2::new(-10.0, -10.0), Vec2::new(1110.0, 110.0));
    assert_eq!(found, [place(0), place(1)]);
    let partly = pick::within(level, &Nothing, Vec2::new(-10.0, -10.0), Vec2::new(50.0, 110.0));
    assert!(partly.is_empty(), "only those that lie completely inside");
}

#[test]
fn patterns_are_moved_turned_and_mirrored_in_their_frame() {
    let mut map = read();
    let edit = editor(&map).transform(&[place(1)], &Motion::shift(Vec2::new(10.0, 20.0)));
    apply(&mut map, &edit);
    assert_eq!(patterns(&map)[1]["position"], "Vector2( 10, 20 )");
    assert_eq!(patterns(&map)[1]["points"], patterns(&read())[1]["points"], "the points stay");
    assert_eq!(patterns(&map)[1]["unknown"], 7);

    let turn = Motion { center: Vec2::new(10.0, 20.0), angle: FRAC_PI_2, ..Motion::NONE };
    let edit = editor(&map).transform(&[place(1)], &turn);
    apply(&mut map, &edit);
    let outline = pattern_outline(&map.world.levels[0].patterns[1]);
    // Angles are written with six digits.
    assert!((outline[1] - Vec2::new(10.0, 120.0)).length() < 1e-3, "{outline:?}");
    let rotation = patterns(&map)[1]["shape_rotation"].as_f64().unwrap();
    assert!((rotation - FRAC_PI_2).abs() < 1e-5);
    assert_eq!(patterns(&map)[1]["rotation"], 0.5, "the texture keeps its rotation");

    let mut map = read();
    let before = pattern_outline(&map.world.levels[0].patterns[1]);
    let edit = editor(&map).mirror(&[place(1)], 500.0);
    apply(&mut map, &edit);
    let after = pattern_outline(&map.world.levels[0].patterns[1]);
    for point in before {
        let mirrored = Vec2::new(1000.0 - point.x, point.y);
        assert!(after.iter().any(|p| close(*p, mirrored)), "{after:?}");
    }
    assert_eq!(patterns(&map)[1]["scale"], "Vector2( 1, 1 )", "the scale stays positive");
}

#[test]
fn patterns_stay_sorted_by_layer() {
    // Copies lie in front of the others of their layer.
    let mut map = read();
    let (edit, copies) = editor(&map).duplicate(&[place(0)], Vec2::new(32.0, 32.0));
    apply(&mut map, &edit);
    assert_eq!(copies, [place(1)]);
    assert_eq!(ids(&map), ["6", "40", "5", "7"]);
    assert_eq!(patterns(&map)[1]["position"], "Vector2( 1032, 32 )");
    assert_eq!(patterns(&map)[1]["layer"], -100);

    let mut map = read();
    let (edit, copies) = editor(&map).duplicate(&[place(1)], Vec2::new(32.0, 32.0));
    apply(&mut map, &edit);
    assert_eq!((copies, ids(&map)), (vec![place(3)], vec!["6", "5", "7", "40"]));
    assert_eq!(patterns(&map)[3]["unknown"], 7);

    // A new layer puts them in front of the others of it.
    let mut map = read();
    let (edit, places) = editor(&map).set_layer(&[place(2)], -100);
    apply(&mut map, &edit);
    assert_eq!((places, ids(&map)), (vec![place(1)], vec!["6", "7", "5"]));
    let (edit, places) = editor(&map).set_layer(&[place(0), place(1)], -100);
    assert!(edit.is_empty());
    assert_eq!(places, [place(0), place(1)]);

    // Front and back only within their layer.
    let mut map = read();
    let (edit, places) = editor(&map).reorder(&[place(2)], Order::Back);
    apply(&mut map, &edit);
    assert_eq!((places, ids(&map)), (vec![place(1)], vec!["6", "7", "5"]));
    let (edit, places) = editor(&map).reorder(&[place(1)], Order::Front);
    apply(&mut map, &edit);
    assert_eq!((places, ids(&map)), (vec![place(2)], vec!["6", "5", "7"]));
    let (edit, places) = editor(&map).reorder(&[place(0)], Order::Front);
    assert!(edit.is_empty(), "alone on its layer");
    assert_eq!(places, [place(0)]);

    // Deleting leaves the order of the others.
    let mut map = read();
    let edit = editor(&map).delete(&[place(1)]);
    apply(&mut map, &edit);
    assert_eq!(ids(&map), ["6", "7"]);
}

#[test]
fn the_look_of_patterns_is_written_as_by_drawing() {
    let mut map = read();
    let edit = editor(&map).set(&[place(1)], &Property::Outline(true));
    apply(&mut map, &edit);
    assert_eq!(patterns(&map)[1]["outline"], true);
    let edit = editor(&map).set(&[place(1)], &Property::TextureRotation(90.0));
    apply(&mut map, &edit);
    let rotation = patterns(&map)[1]["rotation"].as_f64().unwrap();
    assert!((rotation - FRAC_PI_2).abs() < 1e-5);
    let color = Color { a: 255, r: 1, g: 2, b: 3 };
    let edit = editor(&map).set_color(&[place(1)], color);
    apply(&mut map, &edit);
    assert_eq!(patterns(&map)[1]["color"], "ff010203");

    // A plain colour has neither texture nor rotation.
    let edit = editor(&map).set(&[place(1)], &Property::PlainColor);
    apply(&mut map, &edit);
    let fields = patterns(&map)[1].as_object().unwrap();
    assert!(!fields.contains_key("texture") && !fields.contains_key("rotation"));
    assert_eq!(fields["unknown"], 7);
    let turned = editor(&map).set(&[place(1)], &Property::TextureRotation(45.0));
    assert!(turned.is_empty(), "nothing to turn");

    // A texture comes back before the id, with the rotation it had.
    let colorable = TextureRef::new(texture("patterns/colorable/tiles.png"));
    let edit = editor(&map).set_texture(&Library::default(), &[place(1)], &colorable);
    apply(&mut map, &edit);
    let keys: Vec<&str> =
        patterns(&map)[1].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys[keys.len() - 3..], ["texture", "rotation", "node_id"]);
    assert_eq!(patterns(&map)[1]["texture"], texture("patterns/colorable/tiles.png"));

    // Objects cannot fill patterns.
    let object = TextureRef::new(texture("objects/tree.png"));
    assert!(editor(&map).set_texture(&Library::default(), &[place(0)], &object).is_empty());
}
