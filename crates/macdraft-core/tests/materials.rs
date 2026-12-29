//! Painting materials with the brush (REQ-033).

use macdraft_core::edit::{
    material_brush_radius, material_smooth, used_materials, Edit, Editor, MaterialStroke,
};
use macdraft_core::library::Library;
use macdraft_core::map::{BitGrid, MapFile, Material};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_fixtures::{self as fixtures, texture};
use proptest::prelude::*;
use serde_json::{json, Value};

const GROUND: i32 = -400;

fn read(document: &Value) -> MapFile {
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn ice() -> TextureRef {
    TextureRef::new(texture("materials/ice_tile.png"))
}

fn mud() -> TextureRef {
    TextureRef::new(texture("materials/mud_tile.png"))
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

fn materials(map: &MapFile) -> &Value {
    &map.document()["world"]["levels"]["0"]["materials"]
}

fn find<'a>(map: &'a MapFile, layer: i32, texture: &TextureRef) -> Option<&'a Material> {
    let materials = &map.world.levels[0].materials;
    materials.iter().find(|m| m.layer == layer && m.texture.as_ref() == Some(texture))
}

fn count(grid: &BitGrid) -> usize {
    (0..grid.height).map(|y| (0..grid.width).filter(|x| grid.get(*x, y)).count()).sum()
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
    assert_eq!(again.world.levels[0].materials, map.world.levels[0].materials);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn stroke(map: &MapFile, layer: i32, texture: &TextureRef) -> MaterialStroke {
    editor(map).material_stroke(layer, texture).unwrap()
}

fn paint(
    map: &mut MapFile,
    layer: i32,
    texture: &TextureRef,
    dabs: &[(f64, f64)],
    size: usize,
    set: bool,
) {
    let mut stroke = stroke(map, layer, texture);
    for (x, y) in dabs {
        stroke.dab(Vec2::new(*x, *y), size, set);
    }
    let edit = editor(map).paint_material(&Library::default(), &stroke, true);
    apply(map, &edit);
}

#[test]
fn a_material_is_painted_and_erased() {
    let mut map = read(&fixtures::empty_map());
    paint(&mut map, GROUND, &ice(), &[(384.0, 256.0)], 1, true);
    let entry = &materials(&map)["-400"][0];
    let keys: Vec<&str> = entry.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["bitmap", "texture", "smooth"], "as the original writes them");
    assert_eq!(entry["smooth"], json!(true));
    let painted = count(&find(&map, GROUND, &ice()).unwrap().bitmap);
    assert_eq!(painted, 12, "a disc four points wide");
    assert_eq!(used_materials(&map.world.levels[0], GROUND), [ice()]);
    assert_eq!(material_smooth(&map.world.levels[0], GROUND, &ice()), Some(true));
    assert_eq!(material_smooth(&map.world.levels[0], GROUND, &mud()), None);

    // A second stroke changes the same material.
    paint(&mut map, GROUND, &ice(), &[(128.0, 128.0)], 1, true);
    assert_eq!(materials(&map)["-400"].as_array().unwrap().len(), 1);
    assert!(count(&find(&map, GROUND, &ice()).unwrap().bitmap) > painted);

    // Erasing only touches this material; empty, it is gone and the layer stays.
    paint(&mut map, GROUND, &mud(), &[(384.0, 256.0)], 0, true);
    paint(&mut map, GROUND, &ice(), &[(384.0, 256.0), (128.0, 128.0)], 4, false);
    assert_eq!(materials(&map)["-400"].as_array().unwrap().len(), 1);
    assert_eq!(materials(&map)["-400"][0]["texture"], json!(mud().path()));
    paint(&mut map, GROUND, &mud(), &[(384.0, 256.0)], 4, false);
    assert_eq!(materials(&map)["-400"], json!([]));

    // Erasing where there is nothing changes nothing.
    let mut stroke = stroke(&map, GROUND, &ice());
    assert!(!stroke.dab(Vec2::new(384.0, 256.0), 4, false));
    assert!(editor(&map).paint_material(&Library::default(), &stroke, true).is_empty());
}

#[test]
fn new_materials_and_layers_come_last() {
    let mut map = read(&fixtures::sample_map());
    let before: Vec<String> = materials(&map).as_object().unwrap().keys().cloned().collect();
    paint(&mut map, 100, &mud(), &[(384.0, 256.0)], 2, true);
    let after: Vec<String> = materials(&map).as_object().unwrap().keys().cloned().collect();
    assert_eq!(after[..before.len()], before[..]);
    assert_eq!(after.last().unwrap(), "100");
    paint(&mut map, -100, &mud(), &[(384.0, 256.0)], 2, true);
    let layer = materials(&map)["-100"].as_array().unwrap();
    assert_eq!(layer.len(), 2);
    assert_eq!(layer[1]["texture"], json!(mud().path()));
    assert_eq!(used_materials(&map.world.levels[0], -100).len(), 2);
}

#[test]
fn the_sizes_are_those_of_the_original() {
    let map = read(&fixtures::empty_map());
    assert_eq!(material_brush_radius(0), 128.0);
    assert_eq!(material_brush_radius(9), 640.0);
    let mut counts = Vec::new();
    for size in 0..5 {
        let mut stroke = stroke(&map, GROUND, &ice());
        assert!(stroke.dab(Vec2::new(384.0, 256.0), size, true));
        counts.push(count(&stroke.grid()));
    }
    assert!(counts.windows(2).all(|pair| pair[0] < pair[1]), "{counts:?}");
    let mut stroke = stroke(&map, GROUND, &ice());
    assert!(stroke.dab(Vec2::new(0.0, 0.0), 0, true));
    assert!(!stroke.dab(Vec2::new(20.0, 0.0), 4, true), "too close to the last one");
    assert!(stroke.dab(Vec2::new(40.0, 0.0), 4, true));
    assert!(!stroke.dab(Vec2::new(f64::NAN, 0.0), 4, true));
}

#[test]
fn smooth_is_changed() {
    let mut map = read(&fixtures::sample_map());
    let ice = TextureRef::new(texture("materials/ice_tile.png"));
    assert_eq!(material_smooth(&map.world.levels[0], -100, &ice), Some(true));
    let edit = editor(&map).set_material_smooth(-100, &ice, false);
    apply(&mut map, &edit);
    assert_eq!(material_smooth(&map.world.levels[0], -100, &ice), Some(false));
    assert!(editor(&map).set_material_smooth(-100, &ice, false).is_empty());
    assert!(editor(&map).set_material_smooth(GROUND, &ice, true).is_empty());
}

#[test]
fn materials_that_cannot_be_read_are_left_alone() {
    let mut document = fixtures::sample_map();
    document["world"]["levels"]["0"]["materials"]["-100"][0]["bitmap"] =
        json!("PoolByteArray( 1 )");
    let map = read(&document);
    assert!(editor(&map).material_stroke(-100, &ice()).is_none());
    assert!(editor(&map).material_stroke(GROUND, &ice()).is_some(), "another layer");
    document["world"]["levels"]["0"]["materials"] = json!("nonsense");
    let map = read(&document);
    assert!(editor(&map).material_stroke(GROUND, &ice()).is_none());
    assert!(editor(&map).set_material_smooth(-100, &ice(), false).is_empty());
}

#[test]
fn a_stroke_belongs_to_its_level() {
    let document = fixtures::empty_map();
    let map = read(&document);
    let mut stroke = stroke(&map, GROUND, &ice());
    stroke.dab(Vec2::new(384.0, 256.0), 1, true);
    assert_eq!((stroke.level(), stroke.layer(), stroke.texture()), (0, GROUND, &ice()));
    assert!(stroke.is_changed());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn strokes_never_break_the_materials(
        dabs in prop::collection::vec(((-300.0f64..1100.0, -300.0f64..800.0), 0usize..6, any::<bool>()), 1..12),
    ) {
        let mut map = read(&fixtures::sample_map());
        for ((x, y), size, set) in dabs {
            let mut stroke = stroke(&map, -100, &mud());
            stroke.dab(Vec2::new(x, y), size, set);
            let edit = editor(&map).paint_material(&Library::default(), &stroke, false);
            if !edit.is_empty() {
                apply(&mut map, &edit);
            }
        }
    }
}
