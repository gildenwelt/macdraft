//! Drawing pattern shapes and changing them (REQ-034).

use macdraft_core::edit::{
    crosses_itself, pattern_at, pattern_outline, pattern_style, rectangle, Corner, Edit, Editor,
    PatternStyle,
};
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures::{self as fixtures, texture};
use proptest::prelude::*;
use serde_json::{json, Value};

fn read(document: &Value) -> MapFile {
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

fn patterns(map: &MapFile) -> &Vec<Value> {
    map.document()["world"]["levels"]["0"]["patterns"].as_array().unwrap()
}

fn style(layer: i32) -> PatternStyle {
    PatternStyle {
        texture: Some(TextureRef::new(texture("patterns/normal/stones.png"))),
        color: Color { a: 255, r: 1, g: 2, b: 3 },
        rotation: 90.0,
        outline: true,
        layer,
    }
}

/// Applies the edit, checks that the map reads the same from its text without problems, and that
/// taking it back gives the same bytes.
fn apply(map: &mut MapFile, edit: &Edit) {
    assert!(!edit.is_empty());
    let before = map.to_text();
    assert!(map.apply(edit));
    let checked = map.to_checked_text().unwrap();
    let again = MapFile::from_bytes(checked.as_bytes()).unwrap();
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    assert_eq!(again.world.levels[0].patterns, map.world.levels[0].patterns);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn square(x: f64, y: f64, size: f64) -> Vec<Vec2> {
    rectangle(Vec2::new(x, y), Vec2::new(x + size, y + size))
}

#[test]
fn a_pattern_is_drawn_as_in_the_original() {
    let mut map = read(&fixtures::empty_map());
    let edit =
        editor(&map).insert_pattern(&Library::default(), &square(0.0, 0.0, 256.0), &style(100));
    apply(&mut map, &edit);
    let pattern = &patterns(&map)[0];
    let keys: Vec<&str> = pattern.as_object().unwrap().keys().map(String::as_str).collect();
    let order = [
        "position",
        "shape_rotation",
        "scale",
        "points",
        "layer",
        "color",
        "outline",
        "texture",
        "rotation",
        "node_id",
    ];
    assert_eq!(keys, order);
    assert_eq!(pattern["points"], "PoolVector2Array( 0, 0, 256, 0, 256, 256, 0, 256 )");
    assert_eq!(pattern["color"], "ff010203");
    assert!((pattern["rotation"].as_f64().unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-5);
    let ids: Vec<&Value> = map.document()["world"]["levels"]["0"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|value| value.as_array().into_iter().flatten())
        .filter_map(|element| element.get("node_id"))
        .collect();
    assert_eq!(ids.iter().filter(|id| **id == &pattern["node_id"]).count(), 1, "a new id");
    assert_eq!(pattern_style(&map.world.levels[0].patterns[0]), style(100));

    // Plain colours have neither texture nor rotation.
    let plain = PatternStyle { texture: None, ..style(100) };
    let edit = editor(&map).insert_pattern(&Library::default(), &square(512.0, 0.0, 64.0), &plain);
    apply(&mut map, &edit);
    let pattern = patterns(&map)[1].as_object().unwrap();
    assert!(!pattern.contains_key("texture") && !pattern.contains_key("rotation"));
}

#[test]
fn patterns_are_kept_in_the_order_of_their_layers() {
    let mut map = read(&fixtures::empty_map());
    for layer in [100, -100, 300, 100, 200] {
        let edit = editor(&map).insert_pattern(
            &Library::default(),
            &square(0.0, 0.0, 64.0),
            &style(layer),
        );
        apply(&mut map, &edit);
    }
    let layers: Vec<i64> = patterns(&map).iter().map(|p| p["layer"].as_i64().unwrap()).collect();
    assert_eq!(layers, [-100, 100, 100, 200, 300]);
    // The newer pattern of a layer comes after the older one.
    let ids: Vec<&str> = patterns(&map).iter().map(|p| p["node_id"].as_str().unwrap()).collect();
    assert!(ids[1] < ids[2], "{ids:?}");
}

#[test]
fn polygons_that_cross_themselves_are_refused() {
    let point = |x: f64, y: f64| Vec2::new(x, y);
    let bow = [point(0.0, 0.0), point(64.0, 64.0), point(64.0, 0.0), point(0.0, 64.0)];
    assert!(crosses_itself(&bow));
    assert!(crosses_itself(&[point(0.0, 0.0), point(64.0, 0.0)]));
    assert!(crosses_itself(&[point(0.0, 0.0), point(32.0, 0.0), point(64.0, 0.0)]));
    let arrow = [point(0.0, 0.0), point(64.0, 32.0), point(0.0, 64.0), point(16.0, 32.0)];
    assert!(!crosses_itself(&arrow));
    let map = read(&fixtures::empty_map());
    assert!(editor(&map).insert_pattern(&Library::default(), &bow, &style(100)).is_empty());
}

/// A pattern turned by a quarter, at (1000, 0): its frame point (0, 0) is there, and (100, 0)
/// lies at (1000, 100).
fn turned() -> MapFile {
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["patterns"] = json!([{
        "position": "Vector2( 1000, 0 )", "shape_rotation": std::f64::consts::FRAC_PI_2,
        "scale": "Vector2( 2, 1 )", "points": "PoolVector2Array( 0, 0, 100, 0, 100, 100, 0, 100 )",
        "layer": 100, "color": "ffffffff", "outline": false, "node_id": "5"
    }, {
        "position": "Vector2( 0, 0 )", "shape_rotation": 0, "scale": "Vector2( 1, 1 )",
        "points": "PoolVector2Array( 0, 0, 2000, 0, 2000, 2000, 0, 2000 )",
        "layer": -100, "color": "ffffffff", "outline": false, "node_id": "6"
    }]);
    read(&document)
}

#[test]
fn turned_patterns_are_found_and_changed() {
    let mut map = turned();
    let level = &map.world.levels[0];
    let outline = pattern_outline(&level.patterns[0]);
    assert!((outline[1] - Vec2::new(1000.0, 200.0)).length() < 1e-9, "{outline:?}");
    assert_eq!(pattern_at(level, Vec2::new(950.0, 100.0)), Some(0), "the higher layer");
    assert_eq!(pattern_at(level, Vec2::new(1050.0, 100.0)), Some(1));
    assert_eq!(pattern_at(level, Vec2::new(3000.0, 100.0)), None);

    // The corner follows the pointer; the frame stays.
    let edit = editor(&map).move_pattern_corner(0, Corner::Point(2), Vec2::new(800.0, 300.0));
    apply(&mut map, &edit);
    let points = &map.world.levels[0].patterns[0].points;
    assert!((points[2] - Vec2::new(150.0, 200.0)).length() < 1e-9, "{points:?}");
    assert_eq!(patterns(&map)[0]["position"], "Vector2( 1000, 0 )");

    // A new corner on an edge.
    let edit = editor(&map).move_pattern_corner(0, Corner::Edge(0), Vec2::new(1010.0, 100.0));
    apply(&mut map, &edit);
    assert_eq!(map.world.levels[0].patterns[0].points.len(), 5);

    // Corners are removed until three are left; then the whole pattern goes.
    for count in [4, 3] {
        let edit = editor(&map).remove_pattern_corner(0, 1);
        apply(&mut map, &edit);
        assert_eq!(map.world.levels[0].patterns[0].points.len(), count);
    }
    let edit = editor(&map).remove_pattern_corner(0, 0);
    apply(&mut map, &edit);
    assert_eq!(patterns(&map).len(), 1);
    assert_eq!(patterns(&map)[0]["node_id"], "6");
}

#[test]
fn the_look_is_changed() {
    let mut map = turned();
    let edit = editor(&map).restyle_pattern(&Library::default(), 1, &style(500));
    apply(&mut map, &edit);
    let pattern = patterns(&map)[1].as_object().unwrap();
    let keys: Vec<&str> = pattern.keys().map(String::as_str).collect();
    assert_eq!(&keys[5..], ["color", "outline", "texture", "rotation", "node_id"]);
    assert_eq!(pattern["layer"], -100, "the layer stays");
    let changed = pattern_style(&map.world.levels[0].patterns[1]);
    assert_eq!(changed, PatternStyle { layer: -100, ..style(500) });
    assert!(editor(&map).restyle_pattern(&Library::default(), 1, &changed).is_empty());
    let plain = PatternStyle { texture: None, ..changed };
    let edit = editor(&map).restyle_pattern(&Library::default(), 1, &plain);
    apply(&mut map, &edit);
    assert!(!patterns(&map)[1].as_object().unwrap().contains_key("rotation"));
}

#[test]
fn locked_patterns_stay() {
    let mut document = turned().document().clone();
    document["world"]["levels"]["0"]["patterns"][1]["locked"] = json!(true);
    let map = read(&document);
    assert_eq!(pattern_at(&map.world.levels[0], Vec2::new(1500.0, 1500.0)), None);
    assert!(editor(&map).remove_pattern_corner(1, 0).is_empty());
    assert!(editor(&map).restyle_pattern(&Library::default(), 1, &style(1)).is_empty());
}

proptest! {
    #[test]
    fn any_change_can_be_taken_back(
        points in prop::collection::vec((-2000.0..2000.0f64, -2000.0..2000.0f64), 3..8),
        to in (-2000.0..2000.0f64, -2000.0..2000.0f64),
        corner in 0usize..8,
        edge in any::<bool>(),
    ) {
        let mut map = turned();
        let points: Vec<Vec2> = points.into_iter().map(|(x, y)| Vec2::new(x, y)).collect();
        let edit = editor(&map).insert_pattern(&Library::default(), &points, &style(0));
        prop_assert_eq!(edit.is_empty(), crosses_itself(&points));
        if !edit.is_empty() {
            apply(&mut map, &edit);
        }
        let corner = if edge { Corner::Edge(corner) } else { Corner::Point(corner) };
        let to = Vec2::new(to.0, to.1);
        for pattern in 0..map.world.levels[0].patterns.len() {
            let edit = editor(&map).move_pattern_corner(pattern, corner, to);
            if !edit.is_empty() {
                apply(&mut map.clone(), &edit);
            }
            let edit = editor(&map).remove_pattern_corner(pattern, 0);
            apply(&mut map.clone(), &edit);
        }
    }
}
