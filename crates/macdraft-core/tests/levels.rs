//! Settings of the map, and levels that are created, copied, deleted and ordered (REQ-046).

use std::collections::BTreeSet;

use macdraft_core::edit::{
    set_ambient_light, set_building_wear, set_grid_color, set_grid_style, set_level_label,
    GridStyle, Wear,
};
use macdraft_core::map::{with_level_order, with_new_level, without_level, LevelError, MapFile};
use macdraft_core::variant::Color;
use macdraft_fixtures as fixtures;
use proptest::prelude::*;
use serde_json::Value;

fn sample() -> MapFile {
    MapFile::from_bytes(fixtures::sample_map().to_string().as_bytes()).unwrap()
}

fn read(text: &str) -> MapFile {
    MapFile::from_bytes(text.as_bytes()).unwrap()
}

fn labels(map: &MapFile) -> Vec<String> {
    map.world.levels.iter().map(|level| level.label.clone()).collect()
}

/// Every id in the map, and whether one is there twice.
fn ids(map: &MapFile) -> (BTreeSet<String>, bool) {
    let mut seen = BTreeSet::new();
    let mut twice = false;
    let mut open = vec![&map.document()["world"]["levels"]];
    while let Some(value) = open.pop() {
        match value {
            Value::Array(list) => open.extend(list),
            Value::Object(object) => {
                if let Some(id) = object.get("node_id").and_then(Value::as_str) {
                    twice |= !seen.insert(id.to_owned());
                }
                open.extend(object.values());
            }
            _ => {}
        }
    }
    (seen, twice)
}

#[test]
fn settings_are_steps_to_take_back() {
    let map = sample();
    let red = Color { a: 255, r: 200, g: 0, b: 0 };
    let edits = [
        set_grid_style(&map, GridStyle::ThickLine),
        set_grid_color(&map, red),
        set_building_wear(&map, Some(Wear::Scratched)),
        set_ambient_light(&map, 0, red),
        set_level_label(&map, 0, "  Cellar  "),
    ];
    for edit in &edits {
        assert!(!edit.is_empty());
        let mut changed = map.clone();
        assert!(changed.apply(edit));
        assert!(changed.apply(&edit.opposite()));
        assert_eq!(changed.to_text(), map.to_text());
    }
    let mut changed = map.clone();
    for edit in &edits[..3] {
        assert!(changed.apply(edit));
    }
    assert_eq!(changed.world.grid_texture.as_ref().unwrap().path(), GridStyle::ThickLine.path());
    assert_eq!(changed.world.grid_color, red);
    assert_eq!(changed.world.building_wear.as_ref().unwrap().path(), Wear::Scratched.path());
    let without = set_building_wear(&changed, None);
    assert!(changed.apply(&without));
    assert_eq!(changed.world.building_wear, None);
    assert!(set_building_wear(&changed, None).is_empty());
    let mut changed = map.clone();
    for edit in &edits[3..] {
        assert!(changed.apply(edit));
    }
    assert_eq!(changed.world.levels[0].ambient_light, red);
    assert_eq!(labels(&changed), ["Cellar"]);
    assert_eq!(read(&changed.to_checked_text().unwrap()).world.levels[0].ambient_light, red);

    // Nothing to do, and what cannot be.
    assert!(set_grid_style(
        &changed,
        GridStyle::of(changed.world.grid_texture.as_ref().unwrap().path()).unwrap()
    )
    .is_empty());
    assert!(set_level_label(&map, 0, "   ").is_empty());
    assert!(set_ambient_light(&map, 7, red).is_empty());
    assert_eq!(GridStyle::of("res://textures/grid/own.png"), None);
    assert_eq!(Wear::of(Wear::Dust.path()), Some(Wear::Dust));
}

#[test]
fn a_new_level_comes_first() {
    let map = sample();
    let (text, current) = with_new_level(&map, " Attic ", None).unwrap();
    let new = read(&text);
    assert_eq!(current, 1);
    assert_eq!(labels(&new), ["Attic", "Ground"]);
    assert_eq!(new.header.current_level, 1, "the shown level stays the current one");
    assert!(new.world.levels[0].objects.is_empty() && new.world.levels[0].walls.is_empty());
    let level = |map: &MapFile, key: &str| map.document()["world"]["levels"][key].clone();
    assert_eq!(level(&new, "1"), level(&map, "0"), "the old level moved as it was");
    assert!(new.issues.is_empty(), "{:?}", new.issues);
}

#[test]
fn a_copy_gets_new_ids() {
    let map = sample();
    let (text, _) = with_new_level(&map, "Copy", Some(0)).unwrap();
    let new = read(&text);
    assert!(new.issues.is_empty(), "{:?}", new.issues);
    let (all, twice) = ids(&new);
    assert!(!twice, "{all:?}");
    assert_eq!(all.len(), 2 * ids(&map).0.len());
    let (copy, original) =
        (&new.document()["world"]["levels"]["0"], &new.document()["world"]["levels"]["1"]);
    assert_eq!(copy["label"], "Copy");
    // The door and the floor find the copied wall.
    let wall = copy["walls"][0]["node_id"].as_str().unwrap();
    assert_ne!(wall, original["walls"][0]["node_id"].as_str().unwrap());
    assert_eq!(copy["walls"][0]["portals"][0]["wall_id"], wall);
    let decimal = i64::from_str_radix(wall, 16).unwrap();
    assert_eq!(copy["shapes"]["walls"][0], decimal);
    // Groups are new groups.
    let group = |level: &Value| {
        let objects = level["objects"].as_array().unwrap();
        objects.iter().find_map(|object| object.get("prefab_id").cloned())
    };
    assert_ne!(group(copy), group(original));
    assert!(group(copy).is_some());
    // The counters moved on.
    let next = |key: &str| new.document()["world"][key].as_str().unwrap().to_owned();
    let highest = all.iter().map(|id| i64::from_str_radix(id, 16).unwrap()).max().unwrap();
    assert_eq!(i64::from_str_radix(&next("next_node_id"), 16).unwrap(), highest + 1);
    assert_ne!(next("next_prefab_id"), map.document()["world"]["next_prefab_id"].as_str().unwrap());
    // Apart from ids, the copy is the same.
    let without_ids = |level: &Value| {
        let text = level.to_string();
        let mut level: Value = serde_json::from_str(&text).unwrap();
        strip(&mut level);
        level
    };
    let mut expected = without_ids(original);
    expected["label"] = "Copy".into();
    assert_eq!(without_ids(copy), expected);
    assert!(matches!(with_new_level(&map, "x", Some(3)), Err(LevelError::NoLevel(3))));
}

fn strip(value: &mut Value) {
    match value {
        Value::Array(list) => list.iter_mut().for_each(strip),
        Value::Object(object) => {
            for key in ["node_id", "prefab_id", "wall_id"] {
                object.shift_remove(key);
            }
            if let Some(Value::Object(shapes)) = object.get_mut("shapes") {
                shapes.shift_remove("walls");
            }
            object.values_mut().for_each(strip);
        }
        _ => {}
    }
}

#[test]
fn levels_are_deleted_and_ordered() {
    let map = sample();
    let three = read(
        &with_new_level(&read(&with_new_level(&map, "B", None).unwrap().0), "A", None).unwrap().0,
    );
    assert_eq!(labels(&three), ["A", "B", "Ground"]);
    assert_eq!(three.header.current_level, 2);

    let reversed = read(&with_level_order(&three, &[2, 1, 0]).unwrap().0);
    assert_eq!(labels(&reversed), ["Ground", "B", "A"]);
    assert_eq!(reversed.header.current_level, 0, "the current level moved along");
    assert!(matches!(with_level_order(&three, &[0, 0, 1]), Err(LevelError::Order)));
    assert!(matches!(with_level_order(&three, &[0, 1]), Err(LevelError::Order)));

    let fewer = read(&without_level(&three, 0).unwrap().0);
    assert_eq!(
        (labels(&fewer), fewer.header.current_level),
        (vec!["B".into(), "Ground".into()], 1)
    );
    // The current level goes: the one above it is shown.
    let fewer = read(&without_level(&three, 2).unwrap().0);
    assert_eq!((labels(&fewer), fewer.header.current_level), (vec!["A".into(), "B".into()], 1));
    let first = read(&without_level(&reversed, 0).unwrap().0);
    assert_eq!((labels(&first), first.header.current_level), (vec!["B".into(), "A".into()], 0));
    assert!(matches!(without_level(&map, 0), Err(LevelError::LastLevel)));
    assert!(matches!(without_level(&three, 3), Err(LevelError::NoLevel(3))));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn any_order_keeps_every_level(order in Just(vec![0u32, 1, 2, 3]).prop_shuffle()) {
        let mut map = sample();
        for label in ["C", "B", "A"] {
            map = read(&with_new_level(&map, label, Some(0)).unwrap().0);
        }
        let ordered = read(&with_level_order(&map, &order).unwrap().0);
        let expected: Vec<String> = order.iter().map(|at| labels(&map)[*at as usize].clone()).collect();
        prop_assert_eq!(labels(&ordered), expected);
        prop_assert!(!ids(&ordered).1);
        prop_assert_eq!(ordered.world.levels[ordered.header.current_level as usize].label.as_str(), "Ground");
    }
}
