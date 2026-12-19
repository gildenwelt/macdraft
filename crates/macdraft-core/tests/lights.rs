//! Lights (REQ-027).

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;

use macdraft_core::edit::{Edit, Editor, Motion, NewLight, Property, LIGHT_SHAPES};
use macdraft_core::library::Library;
use macdraft_core::map::{Light, List, MapFile, Place};
use macdraft_core::pick;
use macdraft_core::scene::{Assets, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures as fixtures;
use proptest::prelude::*;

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

fn read() -> MapFile {
    MapFile::from_bytes(fixtures::empty_map().to_string().as_bytes()).unwrap()
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

/// Applies the edit, checks that the map reads the same from its text without problems, and that
/// taking it back gives the same bytes.
fn apply(map: &mut MapFile, edit: &Edit) {
    let before = map.to_text();
    assert!(map.apply(edit));
    let checked = map.to_checked_text().unwrap();
    let again = MapFile::from_bytes(checked.as_bytes()).unwrap();
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn light(map: &MapFile, at: usize) -> &Light {
    map.world.levels[0].lights.iter().find(|light| light.at == at).unwrap()
}

const FIRST: Place = Place { list: List::Lights, at: 0 };

#[test]
fn a_light_is_placed_moved_and_changed() {
    let mut map = read();
    let library = Library::default();
    let new = NewLight { range: 3.0, ..NewLight::usual(Vec2::new(300.0, 200.0)) };
    let (edit, places) = editor(&map).insert_light(&library, &new);
    assert_eq!(places, vec![FIRST]);
    apply(&mut map, &edit);
    let placed = light(&map, 0);
    assert_eq!(
        (placed.position, placed.range, placed.intensity),
        (Vec2::new(300.0, 200.0), 3.0, 1.0)
    );
    assert!(placed.shadows && placed.common.node_id.is_some());
    assert_eq!(placed.texture.as_ref().unwrap().path(), LIGHT_SHAPES[2]);

    // Scaling changes the range, turning the rotation.
    let motion = Motion {
        center: Vec2::new(300.0, 200.0),
        shift: Vec2::new(10.0, 0.0),
        angle: FRAC_PI_2,
        factor: 2.0,
    };
    let edit = editor(&map).transform(&[FIRST], &motion);
    apply(&mut map, &edit);
    let moved = light(&map, 0);
    assert_eq!((moved.position, moved.range), (Vec2::new(310.0, 200.0), 6.0));
    assert!((moved.rotation - FRAC_PI_2).abs() < 1e-4);
    let edit = editor(&map).mirror(&[FIRST], 400.0);
    apply(&mut map, &edit);
    assert_eq!(light(&map, 0).position, Vec2::new(490.0, 200.0));

    for property in [Property::Range(30.0), Property::Intensity(2.5), Property::Rotation(1.0)] {
        let edit = editor(&map).set(&[FIRST], &property);
        apply(&mut map, &edit);
    }
    let changed = light(&map, 0);
    assert_eq!((changed.range, changed.intensity, changed.rotation), (20.0, 2.5, 1.0));
    let edit = editor(&map).set_shadow(&[FIRST], false);
    apply(&mut map, &edit);
    let red = Color { a: 255, r: 255, g: 0, b: 0 };
    let edit = editor(&map).set_color(&[FIRST], red);
    apply(&mut map, &edit);
    let soft = TextureRef::new(LIGHT_SHAPES[0]);
    let edit = editor(&map).set_texture(&library, &[FIRST], &soft);
    apply(&mut map, &edit);
    let changed = light(&map, 0);
    assert!(!changed.shadows);
    assert_eq!((changed.color, changed.texture.clone()), (red, Some(soft)));

    let (edit, copies) = editor(&map).duplicate(&[FIRST], Vec2::new(64.0, 0.0));
    apply(&mut map, &edit);
    assert_eq!(copies, vec![Place { list: List::Lights, at: 1 }]);
    assert_eq!(light(&map, 1).position, Vec2::new(554.0, 200.0));
    assert_ne!(light(&map, 1).common.node_id, light(&map, 0).common.node_id);
    let edit = editor(&map).delete(&[FIRST]);
    apply(&mut map, &edit);
    assert_eq!(map.world.levels[0].lights.len(), 1);
}

#[test]
fn lights_are_chosen_at_their_middle() {
    let mut map = read();
    let (edit, _) =
        editor(&map).insert_light(&Library::default(), &NewLight::usual(Vec2::new(500.0, 300.0)));
    apply(&mut map, &edit);
    let level = &map.world.levels[0];
    assert_eq!(pick::at(level, &Nothing, Vec2::new(520.0, 300.0), 4.0), Some(FIRST));
    assert_eq!(pick::at(level, &Nothing, Vec2::new(600.0, 300.0), 4.0), None);
    let around = pick::within(level, &Nothing, Vec2::new(400.0, 200.0), Vec2::new(600.0, 400.0));
    assert_eq!(around, vec![FIRST]);
}

#[test]
fn a_light_without_texture_is_kept() {
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["lights"] = serde_json::json!([{
        "position": "Vector2( 100, 100 )", "rotation": 0, "range": 2, "intensity": 1,
        "color": "ffffffff", "texture": "res://packs/gone/textures/lights/x.png", "shadows": false,
        "node_id": "30"
    }]);
    let mut map = MapFile::from_bytes(document.to_string().as_bytes()).unwrap();
    let edit = editor(&map).transform(&[FIRST], &Motion::shift(Vec2::new(5.0, 5.0)));
    apply(&mut map, &edit);
    assert!(map.to_text().contains("res://packs/gone/textures/lights/x.png"));
}

proptest! {
    #[test]
    fn lights_stay_readable(
        steps in prop::collection::vec(
            (0u8..5, -1e7..1e7f64, -1e7..1e7f64, -10.0..10.0f64, -100.0..100.0f64), 1..15)
    ) {
        let mut map = read();
        let library = Library::default();
        for (kind, x, y, angle, factor) in steps {
            let editor = editor(&map);
            let places: Vec<Place> =
                map.world.levels[0].lights.iter().map(|l| Place { list: List::Lights, at: l.at }).collect();
            let edit = match kind {
                0 => editor.insert_light(&library, &NewLight { range: factor, intensity: angle, ..NewLight::usual(Vec2::new(x, y)) }).0,
                1 => editor.transform(&places, &Motion { center: Vec2::new(y, x), shift: Vec2::new(x, y), angle, factor }),
                2 => editor.mirror(&places, x),
                3 => editor.set(&places, &Property::Range(factor)),
                _ => editor.duplicate(&places, Vec2::new(x, y)).0,
            };
            if !edit.is_empty() {
                apply(&mut map, &edit);
            }
        }
    }
}

#[test]
fn the_shapes_of_lights_are_found_without_packs() {
    use macdraft_core::browse::{self, Query};
    use macdraft_core::pack::Category;
    let library = Library::default();
    let found = browse::textures(&library, Category::Lights, &Query::default());
    let paths: Vec<&str> = found.textures.iter().map(|c| c.texture.path()).collect();
    assert_eq!(paths, LIGHT_SHAPES);
    let query = Query { search: "point".into(), ..Query::default() };
    assert_eq!(browse::textures(&library, Category::Lights, &query).textures.len(), 1);
    let only = Query { only: Some(vec![TextureRef::new(LIGHT_SHAPES[0])]), ..Query::default() };
    assert_eq!(browse::textures(&library, Category::Lights, &only).textures.len(), 1);
    assert!(browse::textures(&library, Category::Objects, &Query::default()).textures.is_empty());
}
