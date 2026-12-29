//! Drawing roofs, changing them as elements, and their shading (REQ-036).

use std::sync::Arc;

use macdraft_core::edit::{
    roof_box, Edit, Editor, Motion, Order, Property, RoofShading, RoofStyle,
};
use macdraft_core::library::Library;
use macdraft_core::map::{Issue, IssueKind, List, MapFile, Place, RoofKind};
use macdraft_core::pick;
use macdraft_core::scene::{Assets, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_fixtures::{self as fixtures, texture};
use proptest::prelude::*;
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

fn read(document: &Value) -> MapFile {
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

fn roofs(map: &MapFile) -> &Vec<Value> {
    map.document()["world"]["levels"]["0"]["roofs"]["roofs"].as_array().unwrap()
}

fn place(at: usize) -> Place {
    Place::new(List::Roofs, at)
}

fn style(kind: RoofKind) -> RoofStyle {
    RoofStyle { texture: TextureRef::new(texture("roofs/slate/tiles.png")), kind, width: 128.0 }
}

/// Applies the edit, checks that the map reads the same from its text, and that taking it back
/// gives the same bytes.
fn apply(map: &mut MapFile, edit: &Edit) {
    assert!(!edit.is_empty());
    let before = map.to_text();
    assert!(map.apply(edit));
    let checked = map.to_checked_text().unwrap();
    let again = MapFile::from_bytes(checked.as_bytes()).unwrap();
    let is_unknown = |issue: &Issue| issue.kind == IssueKind::UnknownField;
    assert!(again.issues.iter().all(is_unknown), "{:?}", again.issues);
    assert_eq!(again.world.levels[0].roofs, map.world.levels[0].roofs);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

/// A gable roof from (0, 128) to (512, 128), 128 to both sides.
fn drawn() -> MapFile {
    let mut map = read(&fixtures::empty_map());
    let ridge = [Vec2::new(0.0, 128.0), Vec2::new(512.0, 128.0)];
    let (edit, places) =
        editor(&map).insert_roof(&Library::default(), &ridge, &style(RoofKind::Gable), false);
    apply(&mut map, &edit);
    assert_eq!(places, [place(0)]);
    map
}

#[test]
fn a_roof_is_written_as_in_the_original() {
    let map = drawn();
    let roof = &roofs(&map)[0];
    let keys: Vec<&str> = roof.as_object().unwrap().keys().map(String::as_str).collect();
    let order = ["position", "rotation", "scale", "points", "texture", "width", "type", "node_id"];
    assert_eq!(keys, order);
    assert_eq!(roof["points"], "PoolVector2Array( 0, 128, 512, 128 )");
    assert_eq!((roof["width"].as_f64(), &roof["type"]), (Some(128.0), &json!(0)));
    assert_eq!(roof["node_id"], "40");
    assert_eq!(map.world.levels[0].roofs.roofs.len(), 1);

    // Under puts it below the others.
    let mut map = map;
    let ridge = [Vec2::new(0.0, 512.0), Vec2::new(512.0, 512.0)];
    let (edit, places) =
        editor(&map).insert_roof(&Library::default(), &ridge, &style(RoofKind::Dormer), true);
    apply(&mut map, &edit);
    assert_eq!(places, [place(0)]);
    assert_eq!((&roofs(&map)[0]["type"], &roofs(&map)[1]["node_id"]), (&json!(2), &json!("40")));

    // A ridge without length, a width out of range and a level without roof settings.
    let none = [Vec2::new(5.0, 5.0), Vec2::new(5.0, 5.0)];
    assert!(editor(&map)
        .insert_roof(&Library::default(), &none, &style(RoofKind::Hip), false)
        .0
        .is_empty());
    let mut wide = style(RoofKind::Hip);
    wide.width = 1e9;
    let (edit, _) = editor(&map).insert_roof(&Library::default(), &ridge, &wide, false);
    apply(&mut map, &edit);
    assert_eq!(roofs(&map)[2]["width"].as_f64(), Some(16.0 * 256.0), "at most 16 cells");
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"].as_object_mut().unwrap().shift_remove("roofs");
    let mut map = read(&document);
    let (edit, _) = editor(&map).insert_roof(&Library::default(), &ridge, &wide, false);
    apply(&mut map, &edit);
    assert_eq!(map.document()["world"]["levels"]["0"]["roofs"]["shade"], true);
    assert_eq!(roofs(&map).len(), 1);
}

#[test]
fn a_box_gives_the_ridge_along_its_longer_side() {
    let (ridge, width) = roof_box(Vec2::new(0.0, 0.0), Vec2::new(512.0, 256.0)).unwrap();
    assert_eq!((ridge, width), (vec![Vec2::new(0.0, 128.0), Vec2::new(512.0, 128.0)], 128.0));
    // From the corner where dragging began, which sets the open end of a dormer.
    let (ridge, width) = roof_box(Vec2::new(256.0, 1024.0), Vec2::new(0.0, 0.0)).unwrap();
    assert_eq!((ridge, width), (vec![Vec2::new(128.0, 1024.0), Vec2::new(128.0, 0.0)], 128.0));
    assert!(roof_box(Vec2::new(0.0, 0.0), Vec2::new(0.0, 256.0)).is_none());
}

#[test]
fn roofs_are_chosen_and_changed_like_other_elements() {
    let mut map = drawn();
    let level = &map.world.levels[0];
    assert_eq!(pick::at(level, &Nothing, Vec2::new(256.0, 200.0), 0.0), Some(place(0)));
    assert_eq!(pick::at(level, &Nothing, Vec2::new(256.0, 300.0), 0.0), None);
    let all = pick::within(level, &Nothing, Vec2::new(-10.0, -10.0), Vec2::new(600.0, 300.0));
    assert_eq!(all, [place(0)]);
    assert!(
        pick::within(level, &Nothing, Vec2::new(-10.0, -10.0), Vec2::new(300.0, 300.0)).is_empty()
    );

    let edit = editor(&map).transform(&[place(0)], &Motion::shift(Vec2::new(10.0, 20.0)));
    apply(&mut map, &edit);
    assert_eq!(roofs(&map)[0]["position"], "Vector2( 10, 20 )");
    assert_eq!(roofs(&map)[0]["points"], "PoolVector2Array( 0, 128, 512, 128 )");
    let edit = editor(&map).mirror(&[place(0)], 500.0);
    apply(&mut map, &edit);
    assert_eq!(roofs(&map)[0]["position"], "Vector2( 990, 20 )");
    assert_eq!(roofs(&map)[0]["scale"], "Vector2( -1, 1 )", "as the original mirrors");

    let (edit, copies) = editor(&map).duplicate(&[place(0)], Vec2::new(128.0, 128.0));
    apply(&mut map, &edit);
    assert_eq!(copies, [place(1)]);
    let (edit, places) = editor(&map).reorder(&[place(1)], Order::Back);
    apply(&mut map, &edit);
    assert_eq!(places, [place(0)]);

    let edit = editor(&map).set(&[place(0)], &Property::RoofWidth(512.0));
    apply(&mut map, &edit);
    assert_eq!(roofs(&map)[0]["width"].as_f64(), Some(512.0));
    let edit = editor(&map).set(&[place(0)], &Property::RoofKind(RoofKind::Hip));
    apply(&mut map, &edit);
    assert_eq!(roofs(&map)[0]["type"], 1);
    let thatch = TextureRef::new(texture("roofs/thatch/tiles.png"));
    let edit = editor(&map).set_texture(&Library::default(), &[place(0)], &thatch);
    apply(&mut map, &edit);
    assert_eq!(roofs(&map)[0]["texture"], texture("roofs/thatch/tiles.png"));
    let tree = TextureRef::new(texture("objects/tree.png"));
    assert!(editor(&map).set_texture(&Library::default(), &[place(0)], &tree).is_empty());
    // Roofs have no layer, shadow or colour of their own.
    assert!(editor(&map).set_layer(&[place(0)], 700).0.is_empty());
    assert!(editor(&map).set_shadow(&[place(0)], false).is_empty());

    let edit = editor(&map).delete(&[place(0)]);
    apply(&mut map, &edit);
    assert_eq!(roofs(&map).len(), 1);
}

#[test]
fn the_shading_belongs_to_the_level() {
    let mut map = drawn();
    let shading =
        RoofShading { shade: Some(false), sun_direction: Some(400.0), contrast: Some(0.3) };
    let edit = editor(&map).set_roof_shading(&shading);
    apply(&mut map, &edit);
    let settings = &map.document()["world"]["levels"]["0"]["roofs"];
    assert_eq!(
        (&settings["shade"], settings["sun_direction"].as_f64()),
        (&json!(false), Some(180.0))
    );
    assert_eq!(settings["shade_contrast"].as_f64(), Some(0.3));
    let roofs = &map.world.levels[0].roofs;
    assert_eq!((roofs.shade, roofs.sun_direction, roofs.shade_contrast), (false, 180.0, 0.3));
    assert!(editor(&map).set_roof_shading(&shading).is_empty());
    let nothing = RoofShading { contrast: Some(f64::NAN), ..RoofShading::default() };
    assert!(editor(&map).set_roof_shading(&nothing).is_empty());
}

proptest! {
    #[test]
    fn hostile_ridges_do_not_break_anything(
        points in prop::collection::vec((-1e7..1e7f64, -1e7..1e7f64), 0..6),
        width in prop::num::f64::ANY,
        under in any::<bool>(),
    ) {
        let mut map = read(&fixtures::empty_map());
        let points: Vec<Vec2> = points.into_iter().map(|(x, y)| Vec2::new(x, y)).collect();
        let style = RoofStyle { width, ..style(RoofKind::Hip) };
        let (edit, places) = editor(&map).insert_roof(&Library::default(), &points, &style, under);
        if !edit.is_empty() {
            prop_assert!(map.apply(&edit));
            prop_assert!(map.to_checked_text().is_ok());
            let level = &map.world.levels[0];
            prop_assert!(level.element(places[0]).is_some());
            _ = pick::at(level, &Nothing, Vec2::new(0.0, 0.0), 4.0);
        }
    }
}
