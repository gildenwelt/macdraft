//! Painting water with the brush and with shapes, and changing lakes (REQ-032).

use macdraft_core::edit::{
    ellipse, rectangle, water_at, water_brush_radius, water_node, Edit, Editor, WaterStyle,
};
use macdraft_core::map::{MapFile, Water};
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures as fixtures;
use proptest::prelude::*;
use serde_json::{json, Value};

const BLUE: WaterStyle = WaterStyle {
    deep_color: Color { a: 255, r: 0, g: 0, b: 200 },
    shallow_color: Color { a: 255, r: 0, g: 100, b: 250 },
    blend_distance: 2.0,
};
const RED: WaterStyle = WaterStyle {
    deep_color: Color { a: 255, r: 200, g: 0, b: 0 },
    shallow_color: Color { a: 128, r: 250, g: 100, b: 0 },
    blend_distance: 0.5,
};

fn read(document: &Value) -> MapFile {
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn without_offsets() -> MapFile {
    let mut document = fixtures::empty_map();
    document["world"]["msi"]["max_offset_distance"] = json!(0);
    read(&document)
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

fn water(map: &MapFile) -> &Water {
    &map.world.levels[0].water
}

fn tree(map: &MapFile) -> &Value {
    &map.document()["world"]["levels"]["0"]["water"]["tree"]
}

fn point(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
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
    assert_eq!(water(&again), water(map));
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn draw(map: &mut MapFile, from: (f64, f64), to: (f64, f64), subtract: bool, style: &WaterStyle) {
    let shape = rectangle(point(from.0, from.1), point(to.0, to.1));
    let edit = editor(map).draw_water(&[shape], subtract, style);
    apply(map, &edit);
}

fn style_at(map: &MapFile, way: &[usize]) -> WaterStyle {
    let node = water_node(water(map), way).unwrap();
    WaterStyle {
        deep_color: node.deep_color,
        shallow_color: node.shallow_color,
        blend_distance: node.blend_distance,
    }
}

/// Whether two outlines have the same points in the same order, beginning anywhere.
fn same_ring(a: &[Vec2], b: &[Vec2]) -> bool {
    (0..a.len())
        .any(|shift| a.len() == b.len() && (0..a.len()).all(|i| a[(i + shift) % a.len()] == b[i]))
}

#[test]
fn a_rectangle_makes_a_lake() {
    let mut map = without_offsets();
    let shape = rectangle(point(0.0, 0.0), point(256.0, 192.0));
    draw(&mut map, (0.0, 0.0), (256.0, 192.0), false, &BLUE);
    let root = water(&map).root.as_ref().unwrap();
    assert!(root.polygon.is_empty());
    assert_eq!(root.children.len(), 1);
    assert!(same_ring(&root.children[0].polygon, &shape));
    assert_eq!(style_at(&map, &[0]), BLUE);
    // The fields are those the original writes, in its order.
    let lake = &tree(&map)["children"][0];
    let keys: Vec<&str> = lake.as_object().unwrap().keys().map(String::as_str).collect();
    let expected = [
        "ref",
        "polygon",
        "join",
        "end",
        "is_open",
        "deep_color",
        "shallow_color",
        "blend_distance",
        "children",
    ];
    assert_eq!(keys, expected);
    assert_eq!(
        (&lake["join"], &lake["end"], &lake["is_open"]),
        (&json!(0), &json!(0), &json!(false))
    );
    assert_eq!(tree(&map)["polygon"], json!("PoolVector2Array(  )"));
    assert_ne!(tree(&map)["ref"], lake["ref"]);

    // A shape within the water changes nothing, nor does taking away where there is none.
    let inner = rectangle(point(64.0, 64.0), point(128.0, 128.0));
    assert!(editor(&map).draw_water(&[inner], false, &RED).is_empty());
    let beside = rectangle(point(384.0, 0.0), point(512.0, 128.0));
    assert!(editor(&map).draw_water(&[beside], true, &RED).is_empty());
    let far = vec![point(1e12, 0.0), point(1e12, 10.0), point(0.0, 10.0)];
    assert!(editor(&map).draw_water(&[far], false, &RED).is_empty());
}

#[test]
fn lakes_that_stay_keep_their_look() {
    let mut map = without_offsets();
    draw(&mut map, (0.0, 0.0), (128.0, 128.0), false, &BLUE);
    let first = tree(&map)["children"][0].clone();
    draw(&mut map, (384.0, 0.0), (512.0, 128.0), false, &RED);
    assert_eq!(tree(&map)["children"].as_array().unwrap().len(), 2);
    assert_eq!(tree(&map)["children"][0], first, "the first lake stays as it was");
    assert_eq!(style_at(&map, &[1]), RED);

    // Joined lakes take the look of the brush.
    draw(&mut map, (64.0, 32.0), (448.0, 96.0), false, &BLUE);
    assert_eq!(tree(&map)["children"].as_array().unwrap().len(), 1);
    assert_eq!(style_at(&map, &[0]), BLUE);
    assert_ne!(tree(&map)["children"][0]["ref"], first["ref"]);

    // Cutting it in two changes both halves.
    draw(&mut map, (192.0, -64.0), (320.0, 256.0), true, &RED);
    assert_eq!(tree(&map)["children"].as_array().unwrap().len(), 2);
    assert_eq!((style_at(&map, &[0]), style_at(&map, &[1])), (RED, RED));
}

#[test]
fn holes_hold_islands() {
    let mut map = without_offsets();
    draw(&mut map, (0.0, 0.0), (768.0, 512.0), false, &BLUE);
    draw(&mut map, (128.0, 128.0), (640.0, 384.0), true, &RED);
    let lake = water_node(water(&map), &[0]).unwrap();
    assert_eq!(lake.children.len(), 1, "a hole");
    assert_eq!(style_at(&map, &[0]), RED, "the lake has changed");
    let hole = &tree(&map)["children"][0]["children"][0];
    assert_eq!(hole["deep_color"], json!("00000000"));

    let before = tree(&map)["children"][0]["polygon"].clone();
    draw(&mut map, (256.0, 192.0), (512.0, 320.0), false, &BLUE);
    assert_eq!(tree(&map)["children"].as_array().unwrap().len(), 1);
    assert_eq!(tree(&map)["children"][0]["polygon"], before);
    assert_eq!(style_at(&map, &[0]), RED, "the lake around keeps its look");
    assert_eq!(style_at(&map, &[0, 0, 0]), BLUE);

    assert_eq!(water_at(water(&map), point(32.0, 32.0)), Some(vec![0]));
    assert_eq!(water_at(water(&map), point(160.0, 160.0)), None, "in the hole");
    assert_eq!(water_at(water(&map), point(384.0, 256.0)), Some(vec![0, 0, 0]));
    assert_eq!(water_at(water(&map), point(-32.0, 32.0)), None);
    assert!(water_node(water(&map), &[0, 5]).is_none());
}

#[test]
fn ellipses_and_polygons_are_shapes_as_well() {
    let mut map = without_offsets();
    let oval = ellipse(point(0.0, 0.0), point(256.0, 128.0));
    let edit = editor(&map).draw_water(&[oval], false, &BLUE);
    apply(&mut map, &edit);
    assert!(water_node(water(&map), &[0]).unwrap().polygon.len() > 8);
    // Polygons may run either way round and cross themselves.
    let bow = vec![point(300.0, 0.0), point(500.0, 200.0), point(500.0, 0.0), point(300.0, 200.0)];
    let edit = editor(&map).draw_water(&[bow], false, &RED);
    apply(&mut map, &edit);
    assert_eq!(tree(&map)["children"].as_array().unwrap().len(), 3);
}

#[test]
fn the_brush_paints_and_takes_away() {
    let mut map = read(&fixtures::empty_map());
    assert_eq!(water_brush_radius(0), 64.0);
    assert_eq!(water_brush_radius(9), 320.0);
    let mut stroke = editor(&map).water_stroke().unwrap();
    assert!(!stroke.is_painted());
    assert!(stroke.dab(point(384.0, 256.0), 2));
    assert!(!stroke.dab(point(390.0, 256.0), 2), "too close to the last one");
    assert!(stroke.is_painted());
    let edit = editor(&map).paint_water(&stroke, false, &BLUE);
    apply(&mut map, &edit);
    let lake = water_node(water(&map), &[0]).unwrap();
    assert_eq!(water_at(water(&map), point(384.0, 256.0)), Some(vec![0]));
    let reach = lake.polygon.iter().map(|p| (*p - point(384.0, 256.0)).length());
    let reach = reach.fold(0.0, f64::max);
    assert!((128.0..=224.0).contains(&reach), "five cells wide: {reach}");

    // The same stroke takes it all away again.
    let edit = editor(&map).paint_water(&stroke, true, &RED);
    apply(&mut map, &edit);
    assert_eq!(tree(&map)["children"], json!([]));

    // The widest brush paints eleven cells, and strokes outside of the map hardly reach it.
    let mut stroke = editor(&map).water_stroke().unwrap();
    stroke.dab(point(384.0, 256.0), 4);
    let edit = editor(&map).paint_water(&stroke, false, &BLUE);
    apply(&mut map, &edit);
    let lake = water_node(water(&map), &[0]).unwrap();
    let widest = lake.polygon.iter().map(|p| p.x).fold(f64::MIN, f64::max)
        - lake.polygon.iter().map(|p| p.x).fold(f64::MAX, f64::min);
    assert!((576.0..=768.0).contains(&widest), "{widest}");
    let mut stroke = editor(&map).water_stroke().unwrap();
    assert!(!stroke.dab(point(5000.0, 5000.0), 4));
    assert!(editor(&map).paint_water(&stroke, false, &BLUE).is_empty());
}

#[test]
fn a_lake_and_the_border_are_changed() {
    let mut map = without_offsets();
    draw(&mut map, (0.0, 0.0), (128.0, 128.0), false, &BLUE);
    let edit = editor(&map).restyle_water(&[0], &RED);
    apply(&mut map, &edit);
    assert_eq!(style_at(&map, &[0]), RED);
    assert!(editor(&map).restyle_water(&[0], &RED).is_empty());
    assert!(editor(&map).restyle_water(&[], &RED).is_empty(), "the root is no lake");
    assert!(editor(&map).restyle_water(&[3], &RED).is_empty());
    let shore = WaterStyle { blend_distance: 9.0, ..RED };
    let edit = editor(&map).restyle_water(&[0], &shore);
    apply(&mut map, &edit);
    assert_eq!(style_at(&map, &[0]).blend_distance, 4.0);

    assert!(!water(&map).disable_border);
    let edit = editor(&map).set_water_border(true);
    apply(&mut map, &edit);
    assert!(water(&map).disable_border);
    assert!(editor(&map).set_water_border(true).is_empty());
}

#[test]
fn the_look_next_to_the_tree_goes_to_every_lake() {
    let mut document = fixtures::empty_map();
    let node = |polygon: &str, children: Value| json!({"ref": 7, "polygon": polygon, "join": 0, "end": 0, "is_open": false, "children": children});
    let lake = node("PoolVector2Array( 0, 0, 128, 0, 128, 128, 0, 128 )", json!([]));
    document["world"]["levels"]["0"]["water"] = json!({
        "disable_border": false, "tree": node("PoolVector2Array(  )", json!([lake])),
        "deep_color": "ff010203", "shallow_color": "ff040506", "blend_distance": 3
    });
    let mut map = read(&document);
    let old = style_at(&map, &[0]);
    draw(&mut map, (384.0, 0.0), (512.0, 128.0), false, &BLUE);
    let water_value = &map.document()["world"]["levels"]["0"]["water"];
    assert!(water_value.get("deep_color").is_none());
    assert_eq!(style_at(&map, &[0]), old);
    assert_eq!(tree(&map)["children"][0]["deep_color"], json!("ff010203"));
    assert_eq!(style_at(&map, &[1]), BLUE);

    let mut map = read(&document);
    let edit = editor(&map).set_water_border(true);
    apply(&mut map, &edit);
    assert_eq!(style_at(&map, &[0]), old);
}

#[test]
fn water_that_cannot_be_read_is_left_alone() {
    let shape = rectangle(point(0.0, 0.0), point(128.0, 128.0));
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["water"] = json!("nonsense");
    let map = read(&document);
    assert!(editor(&map).draw_water(std::slice::from_ref(&shape), false, &BLUE).is_empty());
    assert!(editor(&map).set_water_border(true).is_empty());

    let mut document = fixtures::sample_map();
    document["world"]["levels"]["0"]["water"]["tree"]["children"][0]["polygon"] = json!("bad");
    let map = read(&document);
    assert!(editor(&map).draw_water(std::slice::from_ref(&shape), false, &BLUE).is_empty());
    assert!(editor(&map).restyle_water(&[0], &BLUE).is_empty());
    document["world"]["levels"]["0"]["water"]["tree"]["children"] = json!([1]);
    let map = read(&document);
    assert!(editor(&map).draw_water(&[shape], false, &BLUE).is_empty());
}

#[test]
fn a_sample_lake_keeps_its_hole_and_fields() {
    let mut document = fixtures::sample_map();
    let hole = &mut document["world"]["levels"]["0"]["water"]["tree"]["children"][0]["children"][0];
    hole["polygon"] = json!("PoolVector2Array( 160, 64, 192, 64, 192, 96 )");
    let mut map = read(&document);
    let before = tree(&map)["children"][0].clone();
    draw(&mut map, (512.0, 256.0), (640.0, 384.0), false, &RED);
    assert_eq!(tree(&map)["children"][0], before);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn shapes_never_break_the_water(
        shapes in prop::collection::vec(
            ((-200i32..900, -200i32..700), (-200i32..900, -200i32..700), any::<bool>()),
            1..6,
        ),
    ) {
        let mut map = without_offsets();
        for ((ax, ay), (bx, by), subtract) in shapes {
            let shape = rectangle(point(ax.into(), ay.into()), point(bx.into(), by.into()));
            let edit = editor(&map).draw_water(&[shape], subtract, &BLUE);
            if !edit.is_empty() {
                apply(&mut map, &edit);
            }
        }
    }
}
