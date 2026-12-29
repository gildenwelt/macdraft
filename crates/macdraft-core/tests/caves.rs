//! Digging, filling and blasting caves (REQ-031).

use macdraft_core::edit::{
    cave_brush_radius, rectangle, BuildingStyle, CaveStroke, Edit, Editor, CAVE_SIZES,
};
use macdraft_core::library::Library;
use macdraft_core::map::{BitGrid, Joint, MapFile};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures::{self as fixtures, bitmap};
use proptest::prelude::*;
use serde_json::Value;

fn read(document: &Value) -> MapFile {
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn stroke(map: &MapFile) -> CaveStroke {
    Editor::new(map, 0).unwrap().cave_stroke().unwrap()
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
    assert_eq!(again.world.levels[0].cave, map.world.levels[0].cave);
    assert_eq!(again.world.levels[0].walls, map.world.levels[0].walls);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn paint(map: &mut MapFile, dabs: &[(f64, f64)], size: usize, blast: bool, set: bool) {
    let mut stroke = stroke(map);
    for (x, y) in dabs {
        stroke.dab(Vec2::new(*x, *y), size, blast, set);
    }
    let edit = Editor::new(map, 0).unwrap().paint_cave(&stroke);
    apply(map, &edit);
}

fn cave(map: &MapFile) -> &BitGrid {
    &map.world.levels[0].cave.as_ref().unwrap().bitmap
}

fn entrances(map: &MapFile) -> &BitGrid {
    map.world.levels[0].cave.as_ref().unwrap().entrances.as_ref().unwrap()
}

fn count(grid: &BitGrid) -> usize {
    (0..grid.height).map(|y| (0..grid.width).filter(|x| grid.get(*x, y)).count()).sum()
}

#[test]
fn a_cave_is_dug_and_filled_again() {
    let mut map = read(&fixtures::empty_map());
    let original = map.to_text();
    // Point (3, 3) of the bitmap lies at 128, 128 of the map.
    paint(&mut map, &[(128.0, 128.0)], 0, false, true);
    let grid = cave(&map);
    assert!(grid.get(3, 3) && grid.get(2, 3) && grid.get(4, 3) && grid.get(3, 2));
    assert!(!grid.get(2, 2), "the brush is round");
    assert_eq!(count(grid), 5);
    assert!(map.world.levels[0].cave.as_ref().unwrap().entrances.is_none(), "not written");
    paint(&mut map, &[(128.0, 128.0)], 0, false, false);
    assert!(cave(&map).is_empty());
    assert_eq!(map.to_text(), original);
    let unchanged = Editor::new(&map, 0).unwrap().paint_cave(&stroke(&map));
    assert!(unchanged.is_empty());
}

#[test]
fn the_sizes_are_those_of_the_original() {
    let widths = |blast: bool| -> Vec<usize> {
        (0..CAVE_SIZES)
            .map(|size| {
                let mut map = read(&fixtures::empty_map());
                // Point (7, 5) is the middle of the bitmap.
                paint(&mut map, &[(384.0, 256.0)], size, blast, true);
                let grid = if blast { entrances(&map) } else { cave(&map) };
                (0..grid.width).filter(|x| grid.get(*x, 5)).count()
            })
            .collect()
    };
    assert_eq!(widths(false), [3, 4, 5, 6, 11]);
    assert_eq!(widths(true), [3, 4, 5, 6, 7]);
    assert_eq!(cave_brush_radius(0), 64.0);
    assert_eq!(cave_brush_radius(4), 320.0);
}

#[test]
fn dabs_close_to_the_last_one_are_left_out() {
    let map = read(&fixtures::empty_map());
    let mut stroke = stroke(&map);
    assert!(stroke.dab(Vec2::new(128.0, 128.0), 0, false, true));
    assert!(!stroke.dab(Vec2::new(150.0, 128.0), 0, false, false), "too close");
    assert!(stroke.dab(Vec2::new(160.0, 128.0), 0, false, false));
}

#[test]
fn blasting_changes_only_the_entrances() {
    let mut map = read(&fixtures::empty_map());
    paint(&mut map, &[(128.0, 128.0)], 1, true, true);
    assert!(cave(&map).is_empty());
    assert!(!entrances(&map).is_empty());
    paint(&mut map, &[(128.0, 128.0)], 1, true, false);
    assert!(entrances(&map).is_empty());
}

#[test]
fn a_missing_cave_is_made() {
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"].as_object_mut().unwrap().remove("cave");
    let mut map = read(&document);
    assert!(map.world.levels[0].cave.is_none());
    paint(&mut map, &[(128.0, 128.0)], 0, false, true);
    let cave = map.world.levels[0].cave.as_ref().unwrap();
    assert_eq!(count(&cave.bitmap), 5);
    assert_eq!(cave.ground_color, Color { a: 255, r: 0x7f, g: 0x7e, b: 0x71 });
}

#[test]
fn a_cave_that_cannot_be_read_is_left_alone() {
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["cave"]["bitmap"] = "PoolByteArray( 0, 1 )".into();
    let map = read(&document);
    let editor = Editor::new(&map, 0).unwrap();
    assert!(editor.cave_stroke().is_none());
    let look = editor.set_cave_look(&Library::default(), None, Color::WHITE, Color::WHITE);
    assert!(look.is_empty());
}

#[test]
fn the_look_of_the_cave_is_changed() {
    let mut map = read(&fixtures::empty_map());
    let texture = TextureRef::new(fixtures::texture("caves/rock/floor.png"));
    let red = Color { a: 255, r: 200, g: 0, b: 0 };
    let editor = Editor::new(&map, 0).unwrap();
    let edit = editor.set_cave_look(&Library::default(), Some(&texture), red, Color::WHITE);
    apply(&mut map, &edit);
    let cave = map.world.levels[0].cave.as_ref().unwrap();
    assert_eq!((cave.texture.as_ref(), cave.ground_color), (Some(&texture), red));
    let again = Editor::new(&map, 0).unwrap().set_cave_look(
        &Library::default(),
        Some(&texture),
        red,
        Color::WHITE,
    );
    assert!(again.is_empty());
}

#[test]
fn digging_cuts_building_walls_that_keep_their_look() {
    let mut map = read(&fixtures::empty_map());
    let grey = Color { a: 255, r: 0x80, g: 0x80, b: 0x80 };
    let style = BuildingStyle {
        tileset: TextureRef::new(fixtures::texture("tilesets/smart/wood.png")),
        floor_color: Color::WHITE,
        wall: Some(TextureRef::new(fixtures::texture("walls/stone.png"))),
        wall_color: grey,
        bevel: false,
    };
    let points = rectangle(Vec2::new(128.0, 128.0), Vec2::new(640.0, 448.0));
    let edit =
        Editor::new(&map, 0).unwrap().draw_building(&Library::default(), &points, false, &style);
    apply(&mut map, &edit);
    let walls = |map: &MapFile| map.world.levels[0].walls.clone();
    assert_eq!(walls(&map).len(), 1);
    assert!(walls(&map)[0].closed);

    // Through the left edge.
    paint(&mut map, &[(128.0, 288.0)], 1, false, true);
    let cut = walls(&map);
    assert!(!cut.is_empty() && cut.iter().all(|w| !w.closed), "{cut:?}");
    for wall in &cut {
        assert_eq!((&wall.texture, wall.color, wall.joint), (&style.wall, grey, Joint::Sharp));
    }
    let ids: Vec<i32> = cut.iter().filter_map(|w| w.common.node_id).collect();
    assert_eq!(map.world.levels[0].shapes.walls, ids);

    // Filled again, the wall is whole.
    paint(&mut map, &[(128.0, 288.0)], 1, false, false);
    let whole = walls(&map);
    assert_eq!(whole.len(), 1);
    assert!(whole[0].closed);
    assert_eq!((&whole[0].texture, whole[0].color), (&style.wall, grey));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn any_stroke_keeps_the_bitmaps_whole(
        dabs in prop::collection::vec((-400.0..1200.0f64, -400.0..900.0f64, 0..8usize, any::<bool>(), any::<bool>()), 1..12),
    ) {
        let mut document = fixtures::empty_map();
        document["world"]["levels"]["0"]["cave"]["bitmap"] = bitmap(4, &[(5, 5)]).into();
        let map = read(&document);
        let mut stroke = stroke(&map);
        for (x, y, size, blast, set) in dabs {
            stroke.dab(Vec2::new(x, y), size, blast, set);
        }
        let edit = Editor::new(&map, 0).unwrap().paint_cave(&stroke);
        let mut changed = map.clone();
        prop_assert!(changed.apply(&edit));
        let again = MapFile::from_bytes(changed.to_text().as_bytes()).unwrap();
        prop_assert!(again.issues.is_empty());
        let grid = cave(&again);
        // The margin stays empty.
        for x in 0..grid.width {
            prop_assert!(!grid.get(x, 0) && !grid.get(x, grid.height - 1));
        }
    }
}
