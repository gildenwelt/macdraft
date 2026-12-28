//! Prefabs: made of chosen elements, written, read again and placed as groups (REQ-038).

use std::sync::Arc;

use macdraft_core::edit::{Edit, Editor, Prefab, PrefabError, MAX_PREFAB_BYTES};
use macdraft_core::library::Library;
use macdraft_core::map::{Issue, IssueKind, List, MapFile, Place};
use macdraft_core::pick;
use macdraft_core::scene::{Assets, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_fixtures as fixtures;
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

/// Every element of the sample map.
fn everything(map: &MapFile) -> Vec<Place> {
    map.world.levels[0].elements().map(|element| element.place()).collect()
}

fn level(map: &MapFile) -> &Value {
    &map.document()["world"]["levels"]["0"]
}

#[test]
fn a_prefab_is_written_read_and_placed_as_one_group() {
    let sample = read(&fixtures::sample_map());
    let editor = Editor::new(&sample, 0).unwrap();
    let (prefab, left_out) = editor.prefab(&everything(&sample)).unwrap();
    // The wall and the text cannot be part of it; the locked chair can.
    assert_eq!(left_out, 2);
    assert_eq!(prefab.len(), 6);
    let text = prefab.to_text();
    let file: Value = serde_json::from_str(&text).unwrap();
    let keys: Vec<&str> = file.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["objects", "pattern_shapes", "pathways", "lights", "roofs"]);
    assert!(!text.contains("node_id") && !text.contains("prefab_id"), "{text}");
    assert_eq!(file["objects"][0]["locked"], true);

    let prefab = Prefab::read(text.as_bytes()).unwrap();
    assert_eq!(prefab.len(), 6);
    assert_eq!((prefab.doors, prefab.issues.len()), (0, 0), "{:?}", prefab.issues);

    let mut map = read(&fixtures::empty_map());
    let library = Library::default();
    let shift = Vec2::new(1000.0, 500.0);
    let (edit, places) = Editor::new(&map, 0).unwrap().insert_prefab(&library, &prefab, shift);
    apply(&mut map, &edit);
    assert_eq!(places.len(), 6);
    let objects = level(&map)["objects"].as_array().unwrap();
    assert_eq!(objects[0]["position"], "Vector2( 1100.5, 700 )");
    assert_eq!(level(&map)["paths"][0]["position"], "Vector2( 1010, 520 )");
    assert_eq!(level(&map)["roofs"]["roofs"][0]["position"], "Vector2( 1000, 500 )");
    let ids = |map: &MapFile| -> Vec<(Option<String>, Option<i32>)> {
        let elements = map.world.levels[0].elements();
        elements.map(|e| (e.common().prefab_id.clone(), e.common().node_id)).collect()
    };
    let first = ids(&map);
    assert!(first.iter().all(|(group, _)| group.as_deref() == Some("1")), "{first:?}");
    let mut node_ids: Vec<i32> = first.iter().filter_map(|(_, id)| *id).collect();
    node_ids.sort();
    assert_eq!(node_ids, (0x40..0x46).collect::<Vec<_>>());
    assert_eq!(map.document()["world"]["next_prefab_id"], "2");

    // A second copy is a group of its own.
    let (edit, second) = Editor::new(&map, 0).unwrap().insert_prefab(&library, &prefab, shift);
    apply(&mut map, &edit);
    let level_now = &map.world.levels[0];
    let groups = pick::with_groups(level_now, &second[..1]);
    let mut expected = second.clone();
    expected.sort();
    // The locked chair cannot be chosen.
    let chair = Place::new(List::Objects, 2);
    expected.retain(|place| *place != chair);
    assert_eq!(groups, expected);
    assert!(pick::has_group(level_now, &second));

    // Separated, they are single elements again.
    let edit = Editor::new(&map, 0).unwrap().separate(&second);
    apply(&mut map, &edit);
    let level_now = &map.world.levels[0];
    assert_eq!(pick::with_groups(level_now, &second[..1]), second[..1]);
    assert!(pick::has_group(level_now, &places));

    // Grouped, they are one group with a new id.
    let edit = Editor::new(&map, 0).unwrap().group(&second);
    apply(&mut map, &edit);
    assert_eq!(map.document()["world"]["next_prefab_id"], "4");
}

#[test]
fn lists_a_level_does_not_have_are_made() {
    let mut document = fixtures::empty_map();
    let level = document["world"]["levels"]["0"].as_object_mut().unwrap();
    level.shift_remove("roofs");
    level.shift_remove("lights");
    let sample = read(&fixtures::sample_map());
    let (prefab, _) = Editor::new(&sample, 0).unwrap().prefab(&everything(&sample)).unwrap();
    let mut map = read(&document);
    let (edit, places) = Editor::new(&map, 0).unwrap().insert_prefab(
        &Library::default(),
        &prefab,
        Vec2::new(0.0, 0.0),
    );
    apply(&mut map, &edit);
    assert_eq!(places.len(), 6);
    assert_eq!(map.world.levels[0].roofs.roofs.len(), 1);
    assert_eq!(map.world.levels[0].lights.len(), 1);
    assert_eq!(map.document()["world"]["levels"]["0"]["roofs"]["shade"], true);
}

#[test]
fn the_middle_follows_the_pointer() {
    let sample = read(&fixtures::sample_map());
    let path = Place::new(List::Paths, 0);
    let (prefab, _) = Editor::new(&sample, 0).unwrap().prefab(&[path]).unwrap();
    // The line from (10, 20) to (110, 70), 128 wide.
    let middle = prefab.middle(&Nothing).unwrap();
    assert!((middle - Vec2::new(60.0, 45.0)).length() < 1e-9, "{middle:?}");
    let mut shown = sample.world.levels[0].clone();
    prefab.show(&mut shown, Vec2::new(100.0, 0.0));
    assert_eq!(shown.paths.len(), 2);
    assert_eq!(shown.paths[1].placement.position, Vec2::new(110.0, 20.0));
}

#[test]
fn files_from_anywhere_are_read_with_care() {
    let error = |text: &str| Prefab::read(text.as_bytes()).unwrap_err();
    assert!(matches!(error("[]"), PrefabError::NotAPrefab));
    assert!(matches!(error("{"), PrefabError::Json(_)));
    assert!(matches!(error("{}"), PrefabError::Empty));
    let large = " ".repeat(MAX_PREFAB_BYTES + 1);
    assert!(matches!(error(&large), PrefabError::TooLarge));
    let many = json!({"objects": vec![json!({}); 10_001]}).to_string();
    assert!(matches!(error(&many), PrefabError::TooMany));

    let sample = fixtures::sample_map();
    let light = sample["world"]["levels"]["0"]["lights"][0].clone();
    let file = json!({
        "dungeondraft_clipboard": 1,
        "objects": 5,
        "pathways": [1, {"position": "nowhere"}],
        "portals": [fixtures::portal("1", "ffffffff")],
        "lights": [light],
        "pets": []
    });
    let prefab = Prefab::read(file.to_string().as_bytes()).unwrap();
    assert_eq!((prefab.len(), prefab.doors), (1, 1));
    let paths: Vec<&str> = prefab.issues.iter().map(|issue| issue.path.as_str()).collect();
    assert!(paths.contains(&"objects"), "{paths:?}");
    assert!(paths.contains(&"pets"), "{paths:?}");
    assert!(paths.iter().any(|path| path.starts_with("pathways/0")), "{paths:?}");
    assert!(paths.iter().any(|path| path.starts_with("pathways/1")), "{paths:?}");
}

proptest! {
    #[test]
    fn any_text_is_read_without_panic(text in ".{0,200}") {
        _ = Prefab::read(text.as_bytes());
    }

    #[test]
    fn any_lists_are_read_without_panic(
        values in prop::collection::vec(prop_oneof![
            Just(json!(1)), Just(json!("x")), Just(json!({})), Just(json!([])),
            Just(json!({"position": "Vector2( 1, 2 )", "rotation": "x"})),
        ], 0..8),
        key in prop_oneof![
            Just("objects"), Just("pattern_shapes"), Just("pathways"), Just("lights"),
            Just("roofs"), Just("portals"),
        ],
    ) {
        let file = json!({ key: values });
        if let Ok(prefab) = Prefab::read(file.to_string().as_bytes()) {
            let map = read(&fixtures::empty_map());
            let editor = Editor::new(&map, 0).unwrap();
            _ = editor.insert_prefab(&Library::default(), &prefab, Vec2::new(0.0, 0.0));
            _ = prefab.middle(&Nothing);
        }
    }
}
