//! Several objects in one step, as the scatter brush puts them (REQ-037).

use macdraft_core::edit::{Edit, Editor, NewObject};
use macdraft_core::geometry::Random;
use macdraft_core::library::Library;
use macdraft_core::map::{Issue, IssueKind, List, MapFile, Place, Placement};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures::{self as fixtures, texture};
use proptest::prelude::*;
use serde_json::Value;

fn read(document: &Value) -> MapFile {
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn objects(map: &MapFile) -> &Vec<Value> {
    map.document()["world"]["levels"]["0"]["objects"].as_array().unwrap()
}

fn object(name: &str, x: f64) -> NewObject {
    NewObject {
        texture: TextureRef::new(texture(&format!("objects/{name}.png"))),
        placement: Placement {
            position: Vec2::new(x, 128.0),
            rotation: 0.5,
            scale: Vec2::new(1.5, 1.5),
        },
        mirror: false,
        layer: 300,
        shadow: true,
        color: Some(Color { a: 255, r: 1, g: 2, b: 3 }),
    }
}

/// Applies the edit, checks the text, and that taking it back gives the same bytes.
fn apply(map: &mut MapFile, edit: &Edit) {
    assert!(!edit.is_empty());
    let before = map.to_text();
    assert!(map.apply(edit));
    let checked = map.to_checked_text().unwrap();
    let again = MapFile::from_bytes(checked.as_bytes()).unwrap();
    let is_unknown = |issue: &Issue| issue.kind == IssueKind::UnknownField;
    assert!(again.issues.iter().all(is_unknown), "{:?}", again.issues);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

#[test]
fn a_stroke_is_one_step() {
    let mut map = read(&fixtures::empty_map());
    let editor = Editor::new(&map, 0).unwrap();
    let new = [object("tree", 0.0), object("rock", 512.0), object("tree", 1024.0)];
    let (edit, places) = editor.insert_objects(&Library::default(), &new, false);
    apply(&mut map, &edit);
    let place = |at| Place::new(List::Objects, at);
    assert_eq!(places, [place(0), place(1), place(2)]);
    let ids: Vec<&Value> = objects(&map).iter().map(|o| &o["node_id"]).collect();
    assert_eq!(ids, ["40", "41", "42"]);
    assert_eq!(objects(&map)[1]["texture"], texture("objects/rock.png"));
    assert_eq!(objects(&map)[1]["custom_color"], "ff010203");
    assert_eq!(map.world.levels[0].objects.len(), 3);

    // Under puts them before the others, in their order.
    let new = [object("bush", 0.0), object("rock", 256.0)];
    let (edit, places) =
        Editor::new(&map, 0).unwrap().insert_objects(&Library::default(), &new, true);
    apply(&mut map, &edit);
    assert_eq!(places, [place(0), place(1)]);
    assert_eq!(objects(&map)[0]["texture"], texture("objects/bush.png"));
    assert_eq!(objects(&map)[2]["node_id"], "40");

    // Values out of range are left out; nothing is left without an edit.
    let mut wrong = object("tree", f64::NAN);
    let editor = Editor::new(&map, 0).unwrap();
    assert!(editor.insert_objects(&Library::default(), &[wrong.clone()], false).0.is_empty());
    assert!(editor.insert_objects(&Library::default(), &[], false).0.is_empty());
    wrong.placement.position.x = 1.0;
    let (_, places) =
        editor.insert_objects(&Library::default(), &[object("a", f64::NAN), wrong], false);
    assert_eq!(places, [place(5)]);
}

#[test]
fn random_numbers_stay_in_their_range() {
    let mut random = Random::new(7);
    for _ in 0..1000 {
        let value = random.float(-180.0, 180.0);
        assert!((-180.0..180.0).contains(&value));
        assert!(random.index(3) < 3);
        assert_eq!(random.float(2.0, 2.0), 2.0);
    }
    assert_eq!(random.index(0), 0);
    assert_eq!(random.float(0.0, f64::INFINITY), 0.0);
}

proptest! {
    #[test]
    fn hostile_objects_do_not_break_anything(
        values in prop::collection::vec((prop::num::f64::ANY, prop::num::f64::ANY), 0..20),
        under in any::<bool>(),
    ) {
        let mut map = read(&fixtures::empty_map());
        let new: Vec<NewObject> = values
            .iter()
            .map(|(x, scale)| {
                let mut new = object("tree", *x);
                new.placement.scale = Vec2::new(*scale, *scale);
                new
            })
            .collect();
        let editor = Editor::new(&map, 0).unwrap();
        let (edit, places) = editor.insert_objects(&Library::default(), &new, under);
        if !edit.is_empty() {
            prop_assert!(map.apply(&edit));
            prop_assert!(map.to_checked_text().is_ok());
            for place in places {
                prop_assert!(map.world.levels[0].element(place).is_some());
            }
        }
    }
}
