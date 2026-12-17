//! Changing objects, taking changes back, and finding objects (REQ-018).

use std::collections::BTreeSet;
use std::f64::consts::FRAC_PI_2;
use std::fs;
use std::sync::Arc;

use macdraft_core::edit::{self, Edit, Editor, Motion, NewObject, Order};
use macdraft_core::library::Library;
use macdraft_core::map::{MapFile, Object, Placement};
use macdraft_core::pick;
use macdraft_core::replace::{self, Replacements};
use macdraft_core::scene::{Assets, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures::{self as fixtures, texture};
use proptest::prelude::*;
use serde_json::{json, Value};

fn object(x: f64, y: f64, id: &str) -> Value {
    json!({
        "position": format!("Vector2( {x}, {y} )"), "rotation": 0, "scale": "Vector2( 1, 1 )",
        "mirror": false, "texture": texture("objects/chair.png"), "layer": 100, "shadow": true,
        "block_light": false, "node_id": id, "from_a_mod": [1.50, {"b": null}]
    })
}

/// Seven objects; the third cannot be read and the last one is locked.
fn document() -> Value {
    let mut map = fixtures::sample_map();
    let mut list: Vec<Value> =
        (0..7).map(|i| object(200.0 * f64::from(i), 300.0, &format!("{:x}", 32 + i))).collect();
    list[2]["position"] = "nowhere".into();
    list[3]["prefab_id"] = "4".into();
    list[4]["prefab_id"] = "4".into();
    list[5]["layer"] = 700.into();
    list[6]["locked"] = true.into();
    map["world"]["levels"]["0"]["objects"] = list.into();
    map["world"]["next_node_id"] = "27".into();
    map["world"]["next_prefab_id"] = "5".into();
    map
}

fn read(map: &Value) -> MapFile {
    MapFile::from_bytes(map.to_string().as_bytes()).unwrap()
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

fn find(map: &MapFile, at: usize) -> &Object {
    map.world.levels[0].objects.iter().find(|object| object.at == at).unwrap()
}

/// Applies an edit, checks that it can be taken back, and returns the changed lines.
fn apply(map: &mut MapFile, edit: &Edit) -> (Vec<String>, Vec<String>) {
    let before = map.to_text();
    assert!(map.apply(edit));
    let after = map.to_checked_text().unwrap();
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
    let only = |a: &str, b: &str| {
        let known: BTreeSet<&str> = b.lines().collect();
        a.lines().filter(|l| !known.contains(l)).map(|l| l.trim().to_owned()).collect()
    };
    (only(&before, &after), only(&after, &before))
}

#[test]
fn only_the_affected_values_change() {
    let mut map = read(&document());
    let motion = Motion::shift(Vec2::new(0.5, -10.0));
    let edit = editor(&map).transform(&[1, 2, 6], &motion);
    let (removed, added) = apply(&mut map, &edit);
    assert_eq!(removed, [r#""position": "Vector2( 200, 300 )","#]);
    assert_eq!(added, [r#""position": "Vector2( 200.5, 290 )","#]);
    assert!(editor(&map).transform(&[1], &Motion::NONE).is_empty());
    assert!(editor(&map).transform(&[2, 6, 99], &motion).is_empty(), "unreadable, locked, unknown");
    assert!(!map.apply(&edit), "it does not fit twice");
    assert!(map.to_checked_text().is_ok());
}

#[test]
fn objects_turn_and_grow_around_a_centre() {
    let mut map = read(&document());
    let motion =
        Motion { center: Vec2::new(100.0, 300.0), angle: FRAC_PI_2, factor: 2.0, ..Motion::NONE };
    let edit = editor(&map).transform(&[0, 1], &motion);
    apply(&mut map, &edit);
    let place = |at| find(&map, at).placement.clone();
    assert_eq!(
        (place(0).position, place(1).position),
        (Vec2::new(100.0, 100.0), Vec2::new(100.0, 500.0))
    );
    assert!((place(0).rotation - FRAC_PI_2).abs() < 1e-5);
    assert_eq!(place(0).scale, Vec2::new(2.0, 2.0));
    // Nothing becomes invisible or endless.
    for factor in [0.0, 1e300, f64::NAN, f64::INFINITY] {
        let edit = editor(&map).transform(&[0], &Motion { factor, ..Motion::NONE });
        let mut changed = map.clone();
        apply(&mut changed, &edit);
        let scale = find(&changed, 0).placement.scale.x;
        assert!((0.01..=100.0).contains(&scale), "{factor}: {scale}");
    }
}

#[test]
fn mirroring_twice_changes_nothing() {
    let mut map = read(&document());
    let turn = Motion { angle: 0.5, center: Vec2::new(200.0, 300.0), ..Motion::NONE };
    let edit = editor(&map).transform(&[1], &turn);
    apply(&mut map, &edit);
    let before = map.to_text();
    let edit = editor(&map).mirror(&[1], 100.0);
    apply(&mut map, &edit);
    let mirrored = find(&map, 1);
    assert!(mirrored.mirror && mirrored.placement.scale.x == -1.0);
    assert_eq!(mirrored.placement.rotation, -0.5);
    let edit = editor(&map).mirror(&[1], 100.0);
    apply(&mut map, &edit);
    assert_eq!(map.to_text(), before);
}

#[test]
fn copies_have_new_ids() {
    let mut map = read(&document());
    let (edit, places) = editor(&map).duplicate(&[1, 3, 4, 6], Vec2::new(10.0, 10.0));
    assert_eq!(places, [7, 8, 9]);
    apply(&mut map, &edit);
    let ids: Vec<_> = places.iter().map(|at| find(&map, *at).common.node_id.unwrap()).collect();
    assert_eq!(ids, [0x27, 0x28, 0x29]);
    let group = |at| find(&map, at).common.prefab_id.clone();
    assert_eq!((group(7), group(8), group(9)), (None, Some("5".into()), Some("5".into())));
    let world = &map.document()["world"];
    assert_eq!((&world["next_node_id"], &world["next_prefab_id"]), (&json!("2a"), &json!("6")));
    assert_eq!(world["levels"]["0"]["objects"][7]["from_a_mod"], json!([1.50, {"b": null}]));

    // A counter that lags behind or is missing does not lead to ids that exist already.
    let mut document = document();
    document["world"]["next_node_id"] = "1".into();
    let map = read(&document);
    document["world"].as_object_mut().unwrap().shift_remove("next_node_id");
    for mut map in [map, read(&document)] {
        let (edit, _) = editor(&map).duplicate(&[0], Vec2::default());
        apply(&mut map, &edit);
        assert_eq!(find(&map, 7).common.node_id, Some(0x27));
    }
}

#[test]
fn objects_change_their_order_and_layer() {
    let mut map = read(&document());
    let ids = |map: &MapFile| {
        let list = map.document()["world"]["levels"]["0"]["objects"].as_array().unwrap().clone();
        list.iter().map(|o| o["node_id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    let (edit, places) = editor(&map).reorder(&[0, 3], Order::Front);
    assert_eq!(places, [5, 6]);
    apply(&mut map, &edit);
    assert_eq!(ids(&map), ["21", "22", "24", "25", "26", "20", "23"]);
    let (edit, places) = editor(&map).reorder(&places, Order::Back);
    assert_eq!(places, [0, 1]);
    apply(&mut map, &edit);
    assert_eq!(ids(&map), ["20", "23", "21", "22", "24", "25", "26"]);
    assert!(editor(&map).reorder(&places, Order::Back).0.is_empty());

    let edit = editor(&map).set_layer(&[0, 5], 700);
    let (_, added) = apply(&mut map, &edit);
    assert_eq!((added.len(), find(&map, 0).layer), (0, 700), "the line exists elsewhere");
    let edit = editor(&map).set_shadow(&[0], false);
    apply(&mut map, &edit);
    assert!(!find(&map, 0).shadow);
    let edit = editor(&map).delete(&[0, 4, 6]);
    apply(&mut map, &edit);
    assert_eq!(ids(&map), ["23", "21", "22", "25", "26"], "the locked one stays");
}

#[test]
fn replaced_textures_can_be_written() {
    let mut document = document();
    let none = "res://textures/ui/null.png";
    let level = &mut document["world"]["levels"]["0"];
    level["walls"][0]["texture"] = none.into();
    level["portals"][0]["texture"] = none.into();
    level["tiles"]["lookup"]["4"] = "res://textures/tilesets/simple/a.png".into();
    document["header"]["asset_manifest"] = json!([]);
    document["mod"]["texture"] = "res://textures/tilesets/simple/a.png".into();
    let map = Arc::new(read(&document));
    let folder = tempfile::tempdir().unwrap();
    let files: [(&str, &[u8]); 2] =
        [("textures/walls/new.png", b""), ("textures/tilesets/simple/new.png", b"")];
    let pack = fixtures::pack("Other", "3", &files);
    fs::write(folder.path().join("a.dungeondraft_pack"), pack).unwrap();
    let library = Library::scan(&[folder.path()]);
    let other = |path: &str| TextureRef::new(format!("res://packs/Other/textures/{path}"));
    let replacements: Replacements = [
        (TextureRef::new(none), other("walls/new.png")),
        (TextureRef::new("res://textures/tilesets/simple/a.png"), other("tilesets/simple/new.png")),
    ]
    .into();
    let replaced = replace::replaced(&map, &library, &replacements);
    assert_eq!(replaced.len(), 2);
    let mut changed = MapFile::clone(&map);
    apply(&mut changed, &edit::write_replacements(&map, &library, &replaced));
    let shown = replace::apply(&map, &replaced);
    assert_eq!(changed.world, shown.world, "the map says what was shown before");
    let [entry] = &changed.header.packs[..] else { panic!("one pack") };
    assert_eq!((entry.id.as_str(), entry.version.as_str()), ("Other", "3"));
    assert_eq!(changed.document()["mod"], document["mod"]);
    assert!(replace::replaced(&changed, &library, &replacements).is_empty());
}

/// Every image is a ring of 200 x 100 pixels with an empty middle.
struct Rings;

impl Assets for Rings {
    fn size(&self, texture: &TextureRef) -> Option<(u32, u32)> {
        (!texture.path().contains("missing")).then_some((200, 100))
    }

    fn outlines(&self, _: &TextureRef) -> Arc<Vec<Vec<Vec2>>> {
        let rectangle = |edge: f64| {
            let (right, bottom) = (200.0 - edge, 100.0 - edge);
            [(edge, edge), (right, edge), (right, bottom), (edge, bottom)]
                .map(|(x, y)| Vec2::new(x, y))
                .to_vec()
        };
        Arc::new(vec![rectangle(0.0), rectangle(20.0)])
    }

    fn text(&self, _: &str, _: &str) -> TextShape {
        TextShape::default()
    }
}

#[test]
fn the_visible_shape_is_picked() {
    let mut document = document();
    let list = &mut document["world"]["levels"]["0"]["objects"];
    list[1]["rotation"] = json!(FRAC_PI_2);
    list[3]["texture"] = "res://textures/objects/missing.png".into();
    list[4]["position"] = "Vector2( 10, 300 )".into();
    list[5]["position"] = "Vector2( 1000, 300 )".into();
    let map = read(&document);
    let level = &map.world.levels[0];
    let at = |x: f64, y: f64| pick::at(level, &Rings, Vec2::new(x, y), 2.0);
    assert_eq!(at(5.0, 255.0), Some(4), "the later one is on top");
    assert_eq!(at(-95.0, 300.0), Some(0));
    assert_eq!(at(-101.0, 300.0), Some(0), "a little beside it");
    assert_eq!(at(-104.0, 300.0), None);
    assert_eq!(at(40.0, 300.0), None, "nothing in the middle of the ring");
    assert_eq!(at(200.0, 215.0), Some(1), "it stands upright");
    assert_eq!(at(700.0, 400.0), Some(3), "a placeholder is a square of one cell");
    assert_eq!(at(1200.0, 255.0), None, "locked");
    let within = |a: (f64, f64), b: (f64, f64)| {
        pick::within(level, &Rings, Vec2::new(a.0, a.1), Vec2::new(b.0, b.1))
    };
    assert_eq!(within((300.0, 450.0), (-120.0, 190.0)), [0, 1, 4]);
    assert_eq!(within((-50.0, 190.0), (300.0, 450.0)), [1], "only complete ones");
}

fn new_object(path: &str, position: Vec2, scale: f64) -> NewObject {
    NewObject {
        texture: TextureRef::new(texture(path)),
        placement: Placement { position, rotation: 0.5, scale: Vec2::new(scale, scale) },
        mirror: false,
        layer: 100,
        shadow: true,
        color: None,
    }
}

#[test]
fn new_objects_look_like_those_of_the_original() {
    let mut document = document();
    document["header"]["asset_manifest"] = json!([]);
    let mut map = read(&document);
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("a.dungeondraft_pack"), fixtures::sample_pack()).unwrap();
    let library = Library::scan(&[folder.path()]);
    let color = Color { a: 255, r: 1, g: 2, b: 3 };
    let new = NewObject {
        mirror: true,
        color: Some(color),
        ..new_object("objects/chair.png", Vec2::new(128.0, 1.0 / 3.0), 1.5)
    };
    let (edit, places) = editor(&map).insert(&library, &new);
    assert_eq!(places, [7]);
    apply(&mut map, &edit);
    let expected = json!({
        "position": "Vector2( 128, 0.333333 )", "rotation": 0.5,
        "scale": "Vector2( -1.5, 1.5 )", "mirror": true,
        "texture": texture("objects/chair.png"), "layer": 100, "shadow": true,
        "block_light": false, "custom_color": "ff010203", "node_id": "27"
    });
    let written = &map.document()["world"]["levels"]["0"]["objects"][7];
    // The order counts as well.
    assert_eq!(written.to_string(), expected.to_string());
    assert_eq!(map.document()["world"]["next_node_id"], "28");
    assert_eq!(map.header.packs.len(), 1, "its pack is new");
    let (edit, _) = editor(&map).insert(&library, &new);
    apply(&mut map, &edit);
    assert_eq!(map.header.packs.len(), 1, "the pack is known now");

    let other = Color { r: 9, ..color };
    let edit = editor(&map).set_color(&[0, 7], other);
    apply(&mut map, &edit);
    let keys: Vec<_> = map.document()["world"]["levels"]["0"]["objects"][0]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(keys[8..10], ["custom_color", "node_id"]);
    assert_eq!(
        (find(&map, 0).custom_color, find(&map, 7).custom_color),
        (Some(other), Some(other))
    );
    assert!(editor(&map).set_color(&[0, 7], other).is_empty());
    let nowhere = new_object("objects/chair.png", Vec2::new(f64::NAN, 0.0), 1.0);
    assert!(editor(&map).insert(&library, &nowhere).0.is_empty());
}

#[derive(Debug, Clone)]
enum Step {
    Transform(Vec<usize>, f64, f64, f64, f64),
    Mirror(Vec<usize>, f64),
    Duplicate(Vec<usize>),
    Delete(Vec<usize>),
    Layer(Vec<usize>, i32),
    Shadow(Vec<usize>, bool),
    Reorder(Vec<usize>, bool),
    Color(Vec<usize>, u32),
    Insert(f64, f64, bool),
}

fn step() -> impl Strategy<Value = Step> {
    let places = || prop::collection::vec(0..10usize, 0..5);
    prop_oneof![
        (places(), -1e4..1e4, -1e4..1e4, -7.0..7.0, 0.1..5.0)
            .prop_map(|(p, x, y, a, f)| Step::Transform(p, x, y, a, f)),
        (places(), -1e3..1e3).prop_map(|(p, x)| Step::Mirror(p, x)),
        places().prop_map(Step::Duplicate),
        places().prop_map(Step::Delete),
        (places(), -500..900).prop_map(|(p, l)| Step::Layer(p, l)),
        (places(), any::<bool>()).prop_map(|(p, s)| Step::Shadow(p, s)),
        (places(), any::<bool>()).prop_map(|(p, s)| Step::Reorder(p, s)),
        (places(), any::<u32>()).prop_map(|(p, c)| Step::Color(p, c)),
        (-1e4..1e4, 0.1..9.0, any::<bool>()).prop_map(|(x, s, m)| Step::Insert(x, s, m)),
    ]
}

proptest! {
    #[test]
    fn everything_can_be_taken_back(steps in prop::collection::vec(step(), 1..20)) {
        let mut map = read(&document());
        let mut history = vec![];
        for step in steps {
            let text = map.to_text();
            let editor = editor(&map);
            let edit = match step {
                Step::Transform(p, x, y, angle, factor) => editor.transform(&p, &Motion {
                    center: Vec2::new(y, x), shift: Vec2::new(x, y), angle, factor,
                }),
                Step::Mirror(p, x) => editor.mirror(&p, x),
                Step::Duplicate(p) => editor.duplicate(&p, Vec2::new(3.0, 4.0)).0,
                Step::Delete(p) => editor.delete(&p),
                Step::Layer(p, layer) => editor.set_layer(&p, layer),
                Step::Shadow(p, shadow) => editor.set_shadow(&p, shadow),
                Step::Color(p, color) => {
                    let [a, r, g, b] = color.to_be_bytes();
                    editor.set_color(&p, Color { a, r, g, b })
                }
                Step::Insert(x, scale, mirror) => {
                    let new = new_object("objects/chair.png", Vec2::new(x, -x / 3.0), scale);
                    editor.insert(&Library::default(), &NewObject { mirror, ..new }).0
                }
                Step::Reorder(p, front) => {
                    editor.reorder(&p, if front { Order::Front } else { Order::Back }).0
                }
            };
            prop_assert!(map.apply(&edit));
            // The typed view is the same as after opening the file.
            prop_assert!(map.to_checked_text().is_ok());
            history.push((text, edit));
        }
        for (text, edit) in history.into_iter().rev() {
            prop_assert!(map.apply(&edit.opposite()));
            prop_assert_eq!(map.to_text(), text);
        }
    }
}
