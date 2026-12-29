//! Changing objects, taking changes back, and finding objects (REQ-018).

use std::collections::BTreeSet;
use std::f64::consts::FRAC_PI_2;
use std::fs;
use std::sync::Arc;

use macdraft_core::edit::{
    self, Edit, Editor, LineStyle, Motion, NewLine, NewObject, NewPortal, Order, Places,
    PointChange, PortalProperty, Property,
};
use macdraft_core::library::Library;
use macdraft_core::map::{Joint, List, MapFile, Object, Path, Place, Placement, PortalPlace, Wall};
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

fn objects(at: impl IntoIterator<Item = usize>) -> Places {
    at.into_iter().map(|at| Place::new(List::Objects, at)).collect()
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
    let edit = editor(&map).transform(&objects([1, 2, 6]), &motion);
    let (removed, added) = apply(&mut map, &edit);
    assert_eq!(removed, [r#""position": "Vector2( 200, 300 )","#]);
    assert_eq!(added, [r#""position": "Vector2( 200.5, 290 )","#]);
    assert!(editor(&map).transform(&objects([1]), &Motion::NONE).is_empty());
    assert!(
        editor(&map).transform(&objects([2, 6, 99]), &motion).is_empty(),
        "unreadable, locked, unknown"
    );
    assert!(!map.apply(&edit), "it does not fit twice");
    assert!(map.to_checked_text().is_ok());
}

#[test]
fn objects_turn_and_grow_around_a_centre() {
    let mut map = read(&document());
    let motion =
        Motion { center: Vec2::new(100.0, 300.0), angle: FRAC_PI_2, factor: 2.0, ..Motion::NONE };
    let edit = editor(&map).transform(&objects([0, 1]), &motion);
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
        let edit = editor(&map).transform(&objects([0]), &Motion { factor, ..Motion::NONE });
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
    let edit = editor(&map).transform(&objects([1]), &turn);
    apply(&mut map, &edit);
    let before = map.to_text();
    let edit = editor(&map).mirror(&objects([1]), 100.0);
    apply(&mut map, &edit);
    let mirrored = find(&map, 1);
    assert!(mirrored.mirror && mirrored.placement.scale.x == -1.0);
    assert_eq!(mirrored.placement.rotation, -0.5);
    let edit = editor(&map).mirror(&objects([1]), 100.0);
    apply(&mut map, &edit);
    assert_eq!(map.to_text(), before);
}

#[test]
fn copies_have_new_ids() {
    let mut map = read(&document());
    let (edit, places) = editor(&map).duplicate(&objects([1, 3, 4, 6]), Vec2::new(10.0, 10.0));
    assert_eq!(places, objects([7, 8, 9]));
    apply(&mut map, &edit);
    let ids: Vec<_> = places.iter().map(|at| find(&map, at.at).common.node_id.unwrap()).collect();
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
        let (edit, _) = editor(&map).duplicate(&objects([0]), Vec2::default());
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
    let (edit, places) = editor(&map).reorder(&objects([0, 3]), Order::Front);
    assert_eq!(places, objects([5, 6]));
    apply(&mut map, &edit);
    assert_eq!(ids(&map), ["21", "22", "24", "25", "26", "20", "23"]);
    let (edit, places) = editor(&map).reorder(&places, Order::Back);
    assert_eq!(places, objects([0, 1]));
    apply(&mut map, &edit);
    assert_eq!(ids(&map), ["20", "23", "21", "22", "24", "25", "26"]);
    assert!(editor(&map).reorder(&places, Order::Back).0.is_empty());

    let (edit, _) = editor(&map).set_layer(&objects([0, 5]), 700);
    let (_, added) = apply(&mut map, &edit);
    assert_eq!((added.len(), find(&map, 0).layer), (0, 700), "the line exists elsewhere");
    let edit = editor(&map).set_shadow(&objects([0]), false);
    apply(&mut map, &edit);
    assert!(!find(&map, 0).shadow);
    let edit = editor(&map).delete(&objects([0, 4, 6]));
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
    assert_eq!(at(5.0, 255.0), Some(Place::new(List::Objects, 4)), "the later one is on top");
    assert_eq!(at(-95.0, 300.0), Some(Place::new(List::Objects, 0)));
    assert_eq!(at(-101.0, 300.0), Some(Place::new(List::Objects, 0)), "a little beside it");
    assert_eq!(at(-104.0, 300.0), None);
    assert_eq!(at(40.0, 300.0), None, "nothing in the middle of the ring");
    assert_eq!(at(200.0, 215.0), Some(Place::new(List::Objects, 1)), "it stands upright");
    assert_eq!(
        at(700.0, 400.0),
        Some(Place::new(List::Objects, 3)),
        "a placeholder is a square of one cell"
    );
    assert_eq!(at(1200.0, 255.0), None, "locked");
    let within = |a: (f64, f64), b: (f64, f64)| {
        pick::within(level, &Rings, Vec2::new(a.0, a.1), Vec2::new(b.0, b.1))
    };
    assert_eq!(within((300.0, 450.0), (-120.0, 190.0)), objects([0, 1, 4]));
    assert_eq!(within((-50.0, 190.0), (300.0, 450.0)), objects([1]), "only complete ones");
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
    assert_eq!(places, objects([7]));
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
    let edit = editor(&map).set_color(&objects([0, 7]), other);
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
    assert!(editor(&map).set_color(&objects([0, 7]), other).is_empty());
    let nowhere = new_object("objects/chair.png", Vec2::new(f64::NAN, 0.0), 1.0);
    assert!(editor(&map).insert(&library, &nowhere).0.is_empty());
}

/// Path 0 is open, path 1 closed. Wall 0 belongs to a building, wall 1 is open with two doors, and
/// wall 2 is a closed square with a door in its last side.
fn lines() -> Value {
    let mut map = document();
    let level = &mut map["world"]["levels"]["0"];
    let mut closed = level["paths"][0].clone();
    closed["node_id"] = "30".into();
    closed["loop"] = true.into();
    closed["edit_points"] = "PoolVector2Array( 0, 0, 100, 0, 100, 100 )".into();
    level["paths"].as_array_mut().unwrap().push(closed);
    let wall = |id: &str, points: &str, closed: bool, portals: Vec<Value>| {
        json!({
            "points": format!("PoolVector2Array( {points} )"), "texture": texture("walls/brick.png"),
            "color": "ffffffff", "loop": closed, "type": 1, "joint": 1, "normalize_uv": true,
            "shadow": false, "node_id": id, "portals": portals
        })
    };
    let door = |id: &str, wall: &str, at: &str, direction: &str, rotation: f64, distance: f64| {
        let mut door = fixtures::portal(id, wall);
        door["position"] = format!("Vector2( {at} )").into();
        door["direction"] = format!("Vector2( {direction} )").into();
        door["rotation"] = json!(rotation);
        door["wall_distance"] = json!(distance);
        door.as_object_mut().unwrap().shift_remove("point_index");
        door
    };
    let mut first = door("32", "31", "256, 0", "1, 0", 0.0, 0.5);
    first["point_index"] = 0.into();
    // This one looks to the other side.
    let second = door("33", "31", "512, 128", "0, 1", -FRAC_PI_2, 1.25);
    let last = door("35", "34", "0, 256", "0, -1", -FRAC_PI_2, 3.5);
    let walls = level["walls"].as_array_mut().unwrap();
    walls.push(wall("31", "0, 0, 512, 0, 512, 512", false, vec![first, second]));
    walls.push(wall("34", "0, 0, 512, 0, 512, 512, 0, 512", true, vec![last]));
    map
}

fn path(map: &MapFile, at: usize) -> &Path {
    &map.world.levels[0].paths[at]
}

fn wall(map: &MapFile, at: usize) -> &Wall {
    &map.world.levels[0].walls[at]
}

/// Every door is in its wall and follows its direction.
fn check_doors(map: &MapFile) {
    for wall in &map.world.levels[0].walls {
        for door in &wall.portals {
            let number = door.wall_distance.floor() as usize;
            let (a, b) = (wall.points[number], wall.points[(number + 1) % wall.points.len()]);
            let along = b - a;
            // Numbers have six digits, so far away they are coarse. Beyond a limit points are held back.
            let far = a.length().max(b.length());
            if along.length() < 1.0 + far / 50.0 || far > 800_000.0 {
                continue;
            }
            let tolerance = 0.02 + far * 2e-4;
            let expected = a.lerp(b, door.wall_distance.fract());
            let distance = (door.placement.position - expected).length();
            assert!(distance < tolerance, "{distance} at {number} of {:?}", wall.points);
            assert!((door.direction - along.normalized()).length() < 0.02, "{door:?}");
            let angle = door.direction.y.atan2(door.direction.x) - door.placement.rotation;
            assert!(angle.sin().abs() < 1e-3, "{door:?}");
            assert_eq!(door.wall_id, wall.common.node_id);
        }
    }
}

fn new_line(list: List, points: &[Vec2], closed: bool) -> NewLine {
    let style = LineStyle {
        width: 100.0,
        smoothness: 1.0,
        layer: 100,
        fade_in: false,
        fade_out: true,
        grow: false,
        shrink: false,
        joint: Joint::Bevel,
        shadow: true,
        color: Color { a: 255, r: 255, g: 255, b: 255 },
    };
    let folder = if list == List::Walls { "walls/brick.png" } else { "paths/road.png" };
    let (texture, points) = (TextureRef::new(texture(folder)), points.to_vec());
    NewLine { list, texture, points, closed, style }
}

#[test]
fn doors_follow_their_wall() {
    let mut map = read(&lines());
    check_doors(&map);
    let place = |at| Place::new(List::Walls, at);
    let turn = Motion { center: Vec2::new(100.0, 0.0), angle: 0.7, factor: 2.0, ..Motion::NONE };
    let edit = editor(&map).transform(&[place(0), place(1), place(2)], &turn);
    apply(&mut map, &edit);
    check_doors(&map);
    assert_eq!(wall(&map, 0).points[1], Vec2::new(512.0, 0.0), "walls of buildings stay");
    assert_eq!(wall(&map, 1).portals[0].radius, 64.0);
    assert!(wall(&map, 1).points[1].x > 600.0);

    let mut map = read(&lines());
    let mut change = |at, change: PointChange| {
        let edit = editor(&map).change_point(place(at), &change);
        let is_changed = !edit.is_empty();
        apply(&mut map, &edit);
        check_doors(&map);
        let doors = wall(&map, at).portals.iter();
        (is_changed, doors.map(|door| door.wall_distance).collect::<Vec<_>>())
    };
    let to = Vec2::new(600.0, 100.0);
    assert_eq!(change(1, PointChange::Move { at: 1, to }), (true, vec![0.5, 1.25]));
    let to = Vec2::new(150.0, 25.0);
    let (_, doors) = change(1, PointChange::Insert { at: 1, to });
    assert!(doors[0] > 1.0 && doors[0] < 2.0 && doors[1] == 2.25, "{doors:?}");
    let (_, doors) = change(1, PointChange::Remove { at: 0 });
    assert!(doors[0] < 1.0 && doors[1] == 1.25, "{doors:?}");
    let (_, doors) = change(1, PointChange::Remove { at: 2 });
    assert!(doors.iter().all(|distance| *distance < 1.0), "{doors:?}");
    assert!(!change(1, PointChange::Remove { at: 0 }).0, "two points have to stay");
    let to = Vec2::new(-50.0, 100.0);
    let (_, doors) = change(2, PointChange::Insert { at: 4, to });
    assert!(doors[0] > 3.0 && doors[0] < 4.0, "{doors:?}");
    let (_, doors) = change(2, PointChange::Remove { at: 0 });
    assert!(doors[0] > 2.0 && doors[0] < 3.0, "{doors:?}");
    assert!(!change(0, PointChange::Move { at: 0, to }).0, "it belongs to a building");

    let edit = editor(&map).set(&[place(2)], &Property::Closed(false));
    apply(&mut map, &edit);
    check_doors(&map);
    let before = wall(&map, 1).portals.clone();
    let edit = editor(&map).mirror(&[place(1)], 300.0);
    apply(&mut map, &edit);
    check_doors(&map);
    // Above the wall is still above it.
    let up = |rotation: f64| Vec2::new(0.0, -1.0).rotated(rotation).y;
    let after = &wall(&map, 1).portals[0];
    assert!((up(after.placement.rotation) - up(before[0].placement.rotation)).abs() < 1e-3);
}

#[test]
fn paths_turn_and_grow_in_their_points() {
    let mut map = read(&lines());
    let place = Place::new(List::Paths, 0);
    let edit = editor(&map).transform(&[place], &Motion::shift(Vec2::new(5.0, 0.0)));
    assert_eq!(apply(&mut map, &edit).1.len(), 1, "only the position changes");
    let motion =
        Motion { center: Vec2::new(15.0, 20.0), angle: FRAC_PI_2, factor: 2.0, ..Motion::NONE };
    let edit = editor(&map).transform(&[place], &motion);
    apply(&mut map, &edit);
    let changed = path(&map, 0);
    assert_eq!((changed.width, changed.placement.rotation), (256.0, 0.0));
    assert!((changed.edit_points[1] - Vec2::new(-100.0, 200.0)).length() < 1e-3);
    let to = Vec2::new(0.0, 0.0);
    let edit = editor(&map).change_point(place, &PointChange::Insert { at: 1, to });
    apply(&mut map, &edit);
    assert_eq!(path(&map, 0).edit_points[1], Vec2::new(-15.0, -20.0));
    let edit = editor(&map).set(&[place, Place::new(List::Walls, 0)], &Property::Width(1e9));
    apply(&mut map, &edit);
    assert_eq!(path(&map, 0).width, 20_000.0);
    assert!(editor(&map).set(&[place], &Property::Width(f64::NAN)).is_empty());
}

#[test]
fn buildings_only_change_their_looks() {
    let mut map = read(&lines());
    let chosen = [Place::new(List::Walls, 0), Place::new(List::Objects, 0)];
    let editor = editor(&map);
    let motion = Motion::shift(Vec2::new(9.0, 9.0));
    let lists = |edit: &Edit| edit.lists().unwrap().into_iter().map(|l| l.1).collect::<Vec<_>>();
    assert_eq!(lists(&editor.transform(&chosen, &motion)), [List::Objects]);
    assert_eq!(lists(&editor.delete(&chosen)), [List::Objects]);
    assert_eq!(editor.duplicate(&chosen, Vec2::default()).1, objects([7]));
    assert!(editor.mirror(&chosen[..1], 0.0).is_empty());
    let red = Color { a: 255, r: 200, g: 0, b: 0 };
    let edit = editor.set_color(&chosen[..1], red);
    let (joint, shadow) = (Property::Joint(Joint::Sharp), false);
    apply(&mut map, &edit);
    let edit = Editor::new(&map, 0).unwrap().set(&chosen, &joint);
    apply(&mut map, &edit);
    let edit = Editor::new(&map, 0).unwrap().set_shadow(&chosen, shadow);
    apply(&mut map, &edit);
    let changed = wall(&map, 0);
    assert_eq!((changed.color, changed.joint, changed.shadow), (red, Joint::Sharp, false));
    let other = TextureRef::new("res://packs/other/textures/walls/new.png");
    let edit = Editor::new(&map, 0).unwrap().set_texture(&Library::default(), &chosen, &other);
    apply(&mut map, &edit);
    assert_eq!(wall(&map, 0).texture.as_ref(), Some(&other));
    assert_ne!(find(&map, 0).texture.as_ref(), Some(&other));
}

#[test]
fn copied_walls_have_doors_of_their_own() {
    let mut map = read(&lines());
    let place = Place::new(List::Walls, 1);
    let (edit, copies) = editor(&map).duplicate(&[place], Vec2::new(0.0, 10.0));
    assert_eq!(copies, [Place::new(List::Walls, 3)]);
    apply(&mut map, &edit);
    check_doors(&map);
    let copy = wall(&map, 3);
    let ids: Vec<_> = copy.portals.iter().map(|door| door.common.node_id).collect();
    assert_eq!((copy.common.node_id, ids), (Some(0x36), vec![Some(0x37), Some(0x38)]));
    assert!(map.issues.iter().all(|issue| !issue.path.contains("walls")), "{:?}", map.issues);
    let edit = editor(&map).delete(&[place]);
    apply(&mut map, &edit);
    assert_eq!(wall(&map, 2).portals.len(), 2);
}

#[test]
fn new_lines_look_like_those_of_the_original() {
    let mut map = read(&document());
    let library = Library::default();
    let points = [(10.0, 20.0), (10.0, 20.0), (110.0, 20.5), (0.0, 90.0)];
    let points = points.map(|(x, y)| Vec2::new(x, y));
    let mut insert = |line: &NewLine| {
        let (edit, places) = editor(&map).insert_line(&library, line);
        apply(&mut map, &edit);
        let list = map.document()["world"]["levels"]["0"][line.list.path()[0]].as_array().unwrap();
        places.first().map(|place| list[place.at].to_string())
    };
    let expected = json!({
        "position": "Vector2( 10, 20 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "edit_points": "PoolVector2Array( 0, 0, 100, 0.5, -10, 70 )", "smoothness": 1,
        "texture": texture("paths/road.png"), "width": 100, "layer": 100, "fade_in": false,
        "fade_out": true, "grow": false, "shrink": false, "block_light": false, "loop": false,
        "node_id": "27"
    });
    let written = insert(&new_line(List::Paths, &points, false));
    assert_eq!(written, Some(expected.to_string()));
    let expected = json!({
        "points": "PoolVector2Array( 10, 20, 110, 20.5, 0, 90 )",
        "texture": texture("walls/brick.png"), "color": "ffffffff", "loop": true, "type": 1,
        "joint": 1, "normalize_uv": true, "shadow": true, "node_id": "28", "portals": []
    });
    assert_eq!(insert(&new_line(List::Walls, &points, true)), Some(expected.to_string()));
    assert_eq!(insert(&new_line(List::Walls, &points[..2], false)), None, "only one place");
    assert_eq!(insert(&new_line(List::Walls, &points[..3], true)), None);
    let nowhere = [Vec2::new(f64::NAN, 0.0), Vec2::default()];
    assert_eq!(insert(&new_line(List::Paths, &nowhere, false)), None);
}

#[test]
fn paths_and_walls_are_picked() {
    let mut document = lines();
    document["world"]["levels"]["0"]["objects"] = json!([]);
    document["world"]["levels"]["0"]["roofs"]["roofs"] = json!([]);
    document["world"]["levels"]["0"]["walls"][0]["points"] =
        "PoolVector2Array( 2000, 0, 2512, 0 )".into();
    let map = read(&document);
    let level = &map.world.levels[0];
    let at = |x: f64, y: f64| pick::at(level, &Rings, Vec2::new(x, y), 2.0);
    let place = |list, at| Some(Place::new(list, at));
    // Walls are 100 wide, paths 128 and become narrower.
    assert_eq!(at(540.0, 300.0), place(List::Walls, 2));
    assert_eq!(at(565.0, 300.0), None);
    assert_eq!(at(2100.0, -40.0), place(List::Walls, 0));
    assert_eq!(at(70.0, 120.0), place(List::Paths, 1));
    assert_eq!(at(-60.0, 400.0), None);
    assert_eq!(at(-45.0, 400.0), place(List::Walls, 2), "the closing side counts");
    let within = pick::within(level, &Rings, Vec2::new(0.0, 10.0), Vec2::new(200.0, 200.0));
    assert_eq!(within, [Place::new(List::Paths, 0), Place::new(List::Paths, 1)]);
}

#[test]
fn doors_are_picked_before_their_wall() {
    let map = read(&lines());
    let level = &map.world.levels[0];
    let at = |x: f64, y: f64| pick::portal_at(level, &Rings, Vec2::new(x, y), 2.0);
    // As wide as the opening, as high as the image.
    assert_eq!(at(30.0, 300.0), Some(PortalPlace { wall: 2, at: 0 }));
    assert_eq!(at(60.0, 300.0), None);
    assert_eq!(at(0.0, 330.0), None);
    assert_eq!(at(256.0, 10.0), Some(PortalPlace { wall: 0, at: 0 }), "buildings lie above");
}

#[derive(Debug, Clone)]
enum Step {
    Transform(Places, f64, f64, f64, f64),
    Mirror(Places, f64),
    Duplicate(Places),
    Delete(Places),
    Layer(Places, i32),
    Shadow(Places, bool),
    Reorder(Places, bool),
    Color(Places, u32),
    Insert(f64, f64, bool),
    Line(bool, Vec<(f64, f64)>, bool),
    Point(Place, u8, usize, f64, f64),
    Set(Places, u8, f64, bool),
}

fn step() -> impl Strategy<Value = Step> {
    let place =
        || (0..List::ALL.len(), 0..8usize).prop_map(|(list, at)| Place::new(List::ALL[list], at));
    let places = move || prop::collection::vec(place(), 0..5);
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
        (any::<bool>(), prop::collection::vec((-1e3..1e3, -1e3..1e3), 0..6), any::<bool>())
            .prop_map(|(wall, points, closed)| Step::Line(wall, points, closed)),
        (place(), 0..3u8, 0..7usize, -1e3..1e3, -1e3..1e3)
            .prop_map(|(p, kind, at, x, y)| Step::Point(p, kind, at, x, y)),
        (places(), 0..8u8, -1.0..900.0, any::<bool>())
            .prop_map(|(p, kind, number, on)| Step::Set(p, kind, number, on)),
    ]
}

proptest! {
    #[test]
    fn everything_can_be_taken_back(steps in prop::collection::vec(step(), 1..20)) {
        let mut map = read(&lines());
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
                Step::Layer(p, layer) => editor.set_layer(&p, layer).0,
                Step::Shadow(p, shadow) => editor.set_shadow(&p, shadow),
                Step::Color(p, color) => {
                    let [a, r, g, b] = color.to_be_bytes();
                    editor.set_color(&p, Color { a, r, g, b })
                }
                Step::Insert(x, scale, mirror) => {
                    let new = new_object("objects/chair.png", Vec2::new(x, -x / 3.0), scale);
                    editor.insert(&Library::default(), &NewObject { mirror, ..new }).0
                }
                Step::Line(is_wall, points, closed) => {
                    let list = if is_wall { List::Walls } else { List::Paths };
                    let points: Vec<_> = points.iter().map(|(x, y)| Vec2::new(*x, *y)).collect();
                    editor.insert_line(&Library::default(), &new_line(list, &points, closed)).0
                }
                Step::Point(place, kind, at, x, y) => {
                    let to = Vec2::new(x, y);
                    editor.change_point(place, &match kind {
                        0 => PointChange::Move { at, to },
                        1 => PointChange::Insert { at, to },
                        _ => PointChange::Remove { at },
                    })
                }
                Step::Set(p, kind, number, on) => editor.set(&p, &match kind {
                    0 => Property::Width(number),
                    1 => Property::Smoothness(number / 900.0),
                    2 => Property::FadeIn(on),
                    3 => Property::FadeOut(on),
                    4 => Property::Grow(on),
                    5 => Property::Shrink(on),
                    6 => Property::Closed(on),
                    _ => Property::Joint(if on { Joint::Sharp } else { Joint::Round }),
                }),
                Step::Reorder(p, front) => {
                    editor.reorder(&p, if front { Order::Front } else { Order::Back }).0
                }
            };
            prop_assert!(map.apply(&edit));
            // The typed view is the same as after opening the file.
            prop_assert!(map.to_checked_text().is_ok());
            check_doors(&map);
            history.push((text, edit));
        }
        for (text, edit) in history.into_iter().rev() {
            prop_assert!(map.apply(&edit.opposite()));
            prop_assert_eq!(map.to_text(), text);
        }
    }
}

fn new_portal(file: Option<&str>, radius: f64) -> NewPortal {
    let texture = file.map(|file| TextureRef::new(texture(file)));
    NewPortal { texture, radius, closed: true, flip: false }
}

fn spot(map: &MapFile, x: f64, y: f64, reach: f64, snap: bool) -> Option<edit::Spot> {
    edit::spot(&map.world.levels[0], Vec2::new(x, y), reach, 64.0, snap, None)
}

fn portal_value(map: &MapFile, place: PortalPlace) -> &Value {
    &map.document()["world"]["levels"]["0"]["walls"][place.wall]["portals"][place.at]
}

#[test]
fn new_doors_look_like_those_of_the_original() {
    let mut map = read(&lines());
    let library = Library::default();
    let found = spot(&map, 300.0, 505.0, 32.0, false).unwrap();
    assert_eq!((found.wall, found.number, found.position), (2, 2, Vec2::new(300.0, 512.0)));
    assert!((found.share - 0.4140625).abs() < 1e-9);
    let door = new_portal(Some("portals/door.png"), 64.0);
    let (edit, place) = editor(&map).insert_portal(&library, &door, &found);
    assert_eq!(place, Some(PortalPlace { wall: 2, at: 1 }));
    apply(&mut map, &edit);
    check_doors(&map);
    let value = portal_value(&map, place.unwrap());
    let keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
    let order = [
        "position",
        "rotation",
        "scale",
        "direction",
        "texture",
        "radius",
        "point_index",
        "wall_id",
        "wall_distance",
        "closed",
        "node_id",
    ];
    assert_eq!(keys, order);
    let expected = json!({
        "position": "Vector2( 300, 512 )", "rotation": "half a turn", "scale": "Vector2( 1, 1 )",
        "direction": "Vector2( -1, 0 )", "texture": texture("portals/door.png"), "radius": 64,
        "point_index": 2, "wall_id": "34", "wall_distance": 2.41406, "closed": true,
        "node_id": "36"
    });
    let mut expected = expected;
    // Six digits, as the original writes numbers.
    expected["rotation"] = serde_json::from_str("3.14159").unwrap();
    assert_eq!(*value, expected);
    assert_eq!(map.document()["world"]["next_node_id"], "37");

    // It looks to the other side, and it is in the way of others.
    let placed = place.unwrap();
    let edit = editor(&map).set_portal(&library, placed, &PortalProperty::Flip(true));
    apply(&mut map, &edit);
    let (_, flipped) = map.world.levels[0].portal(placed).unwrap();
    assert!(flipped.is_flipped() && flipped.placement.rotation.abs() < 1e-5);
    assert!(spot(&map, 330.0, 505.0, 32.0, false).is_none());
    // Not at a bend of the wall.
    assert!(spot(&map, 480.0, 505.0, 20.0, false).is_none());

    // Walls of buildings take doors as well, and openings have no image.
    let building = edit::Spot {
        wall: 0,
        number: 0,
        share: 100.0 / 512.0,
        position: Vec2::new(100.0, 0.0),
        direction: Vec2::new(1.0, 0.0),
    };
    let opening = new_portal(None, 32.0);
    let (edit, place) = editor(&map).insert_portal(&library, &opening, &building);
    assert_eq!(place, Some(PortalPlace { wall: 0, at: 1 }));
    apply(&mut map, &edit);
    check_doors(&map);
    assert_eq!(portal_value(&map, place.unwrap())["texture"], edit::NO_TEXTURE);
    let too_wide = new_portal(None, 200.0);
    assert!(editor(&map).insert_portal(&library, &too_wide, &building).0.is_empty());
}

#[test]
fn doors_snap_to_straight_points() {
    let mut map = read(&lines());
    let to = Vec2::new(256.0, 512.0);
    let edit =
        editor(&map).change_point(Place::new(List::Walls, 2), &PointChange::Insert { at: 3, to });
    apply(&mut map, &edit);
    let found = spot(&map, 260.0, 508.0, 32.0, true).unwrap();
    assert_eq!((found.wall, found.number, found.share, found.position), (2, 3, 0.0, to));
    assert_eq!(found.direction, Vec2::new(-1.0, 0.0));
    let found = spot(&map, 260.0, 508.0, 32.0, false).unwrap();
    assert_eq!((found.number, found.position), (2, Vec2::new(260.0, 512.0)));
}

#[test]
fn doors_move_between_walls_and_change() {
    let mut document = lines();
    document["world"]["levels"]["0"]["walls"][2]["portals"][0]["from_a_mod"] = json!([1.50]);
    let mut map = read(&document);
    let library = Library::default();
    let door = PortalPlace { wall: 2, at: 0 };
    let along = spot(&map, 3.0, 100.0, 32.0, false).unwrap();
    let (edit, place) = editor(&map).move_portal(door, &along);
    assert_eq!(place, Some(door));
    apply(&mut map, &edit);
    check_doors(&map);
    assert_eq!(
        map.world.levels[0].portal(door).unwrap().1.placement.position,
        Vec2::new(0.0, 100.0)
    );

    let other = spot(&map, 505.0, 300.0, 32.0, false).unwrap();
    assert_eq!(other.wall, 1);
    let (edit, place) = editor(&map).move_portal(door, &other);
    let moved = PortalPlace { wall: 1, at: 2 };
    assert_eq!(place, Some(moved));
    apply(&mut map, &edit);
    check_doors(&map);
    assert_eq!(wall(&map, 2).portals.len(), 0);
    assert_eq!(portal_value(&map, moved)["from_a_mod"], json!([1.50]));
    assert!(!map.world.levels[0].portal(moved).unwrap().1.is_flipped(), "it keeps its side");

    let set = |map: &mut MapFile, property: PortalProperty| {
        let edit = editor(map).set_portal(&library, moved, &property);
        let is_changed = !edit.is_empty();
        apply(map, &edit);
        is_changed
    };
    assert!(set(&mut map, PortalProperty::Closed(false)));
    assert!(!map.world.levels[0].portal(moved).unwrap().1.closed);
    assert!(!set(&mut map, PortalProperty::Radius(100.0)), "only openings");
    let window = TextureRef::new("res://packs/other/textures/portals/window.png");
    assert!(set(&mut map, PortalProperty::Texture { texture: window.clone(), radius: 32.0 }));
    let (_, changed) = map.world.levels[0].portal(moved).unwrap();
    assert_eq!((changed.texture.as_ref(), changed.radius), (Some(&window), 32.0));
    let wide = PortalProperty::Texture { texture: window, radius: 400.0 };
    assert!(!set(&mut map, wide), "it would reach into the other door");

    let edit = editor(&map).delete_portal(moved);
    apply(&mut map, &edit);
    assert_eq!(wall(&map, 1).portals.len(), 2);
    assert!(editor(&map).delete_portal(moved).is_empty());
}

#[test]
fn doors_survive_strange_input() {
    let map = read(&lines());
    let library = Library::default();
    assert!(spot(&map, f64::NAN, 0.0, 32.0, true).is_none());
    assert!(edit::spot(
        &map.world.levels[0],
        Vec2::new(300.0, 505.0),
        32.0,
        f64::INFINITY,
        true,
        None
    )
    .is_none());
    let found = spot(&map, 300.0, 505.0, 32.0, false).unwrap();
    let huge = new_portal(None, 1e12);
    assert!(editor(&map).insert_portal(&library, &huge, &found).0.is_empty());
    let nowhere = edit::Spot { wall: 99, ..found };
    assert!(editor(&map).insert_portal(&library, &new_portal(None, 10.0), &nowhere).0.is_empty());
    let missing = PortalPlace { wall: 2, at: 9 };
    assert!(editor(&map).move_portal(missing, &found).0.is_empty());
    assert!(editor(&map).set_portal(&library, missing, &PortalProperty::Closed(false)).is_empty());
}

proptest! {
    #[test]
    fn doors_stay_in_their_walls(
        steps in prop::collection::vec(
            (0u8..4, -100.0..700.0f64, -100.0..700.0f64, 1.0..300.0f64, any::<bool>()), 1..20)
    ) {
        let mut map = read(&lines());
        let library = Library::default();
        for (kind, x, y, radius, snap) in steps {
            let level = &map.world.levels[0];
            let found = edit::spot(level, Vec2::new(x, y), 64.0, radius, snap, None);
            let doors: Vec<PortalPlace> = level.walls.iter().flat_map(|wall| {
                wall.portals.iter().map(|door| PortalPlace { wall: wall.at, at: door.at })
            }).collect();
            let chosen = doors.get((x.abs() as usize) % doors.len().max(1)).copied();
            let editor = editor(&map);
            let edit = match (kind, found, chosen) {
                (0, Some(spot), _) => editor.insert_portal(&library, &new_portal(None, radius), &spot).0,
                (1, Some(spot), Some(door)) => editor.move_portal(door, &spot).0,
                (2, _, Some(door)) => editor.delete_portal(door),
                (3, _, Some(door)) => editor.set_portal(&library, door, &PortalProperty::Flip(snap)),
                _ => continue,
            };
            apply(&mut map, &edit);
            check_doors(&map);
        }
    }
}
