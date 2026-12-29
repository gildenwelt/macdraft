//! Building floors and their walls (REQ-029).

use macdraft_core::edit::{
    building_at, building_look, corner_at, ellipse, rectangle, BuildingStyle, Corner, Edit, Editor,
    FLOOR_CELL,
};
use macdraft_core::library::Library;
use macdraft_core::map::{Joint, MapFile, Wall, WallKind};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures::{self as fixtures, bitmap, HEIGHT, WIDTH};
use proptest::prelude::*;
use serde_json::Value;

fn read(document: &Value) -> MapFile {
    MapFile::from_bytes(document.to_string().as_bytes()).unwrap()
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

fn style() -> BuildingStyle {
    BuildingStyle {
        tileset: TextureRef::new(fixtures::texture("tilesets/smart/wood.png")),
        floor_color: Color { a: 255, r: 0xb2, g: 0x8f, b: 0x6f },
        wall: Some(TextureRef::new(fixtures::texture("walls/stone.png"))),
        wall_color: Color { a: 255, r: 0x80, g: 0x80, b: 0x80 },
        bevel: true,
    }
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
    assert_eq!(again.world.levels[0].shapes, map.world.levels[0].shapes);
    assert_eq!(again.world.levels[0].tiles, map.world.levels[0].tiles);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn draw(map: &mut MapFile, points: &[Vec2], subtract: bool, style: &BuildingStyle) {
    let edit =
        Editor::new(map, 0).unwrap().draw_building(&Library::default(), points, subtract, style);
    apply(map, &edit);
}

fn generated(map: &MapFile) -> Vec<&Wall> {
    let level = &map.world.levels[0];
    let ids = &level.shapes.walls;
    ids.iter()
        .map(|id| level.walls.iter().find(|w| w.common.node_id == Some(*id)).unwrap())
        .collect()
}

fn cell(map: &MapFile, column: usize, row: usize) -> i32 {
    map.world.levels[0].tiles.cells[row * WIDTH + column]
}

fn area(outline: &[Vec2]) -> f64 {
    let next = outline.iter().cycle().skip(1);
    outline.iter().zip(next).map(|(a, b)| a.cross(*b)).sum::<f64>() / 2.0
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

#[test]
fn a_rectangle_makes_a_floor_with_a_wall() {
    let mut map = read(&fixtures::empty_map());
    draw(&mut map, &rectangle(v(256.0, 0.0), v(512.0, 256.0)), false, &style());
    let level = &map.world.levels[0];
    assert_eq!(level.shapes.polygons.len(), 1);
    let outline = &level.shapes.polygons[0];
    assert_eq!(outline.len(), 4);
    // Areas run clockwise on the screen, like those of the original.
    assert!(area(outline) > 0.0);

    let number = level.tiles.lookup.iter().find(|(_, t)| t.path().ends_with("wood.png")).unwrap().0;
    assert_eq!(*number, 1, "the next free number");
    assert_eq!(cell(&map, 1, 0), 1);
    assert_eq!(cell(&map, 0, 0), -1);
    assert_eq!(cell(&map, 1, 1), -1);
    assert_eq!(level.tiles.colors.as_ref().unwrap()[1], style().floor_color);

    let walls = generated(&map);
    assert_eq!(walls.len(), 1);
    let wall = walls[0];
    assert!(wall.closed);
    assert_eq!(wall.kind, WallKind::Building);
    assert_eq!(wall.joint, Joint::Bevel);
    assert_eq!(wall.color, style().wall_color);
    assert_eq!(wall.points.len(), 4);
    // Ids of generated walls are decimal, those of the walls hexadecimal.
    let text = map.to_text();
    assert!(text.contains("\"walls\": [\n\t\t\t\t\t\t64\n"), "{text}");
    let document: Value = serde_json::from_str(&text).unwrap();
    let wall = &document["world"]["levels"]["0"]["walls"][0];
    let keys: Vec<&str> = wall.as_object().unwrap().keys().map(String::as_str).collect();
    let order = [
        "points",
        "texture",
        "color",
        "loop",
        "type",
        "joint",
        "normalize_uv",
        "shadow",
        "node_id",
        "portals",
    ];
    assert_eq!(keys, order);
    assert_eq!(wall["node_id"], "40");
    assert_eq!(document["world"]["next_node_id"], "41");
    let cells = document["world"]["levels"]["0"]["tiles"]["cells"].as_str().unwrap();
    assert_eq!(cells, "PoolIntArray( -1, 1, -1, -1, -1, -1 )");
}

#[test]
fn shapes_are_joined() {
    let mut map = read(&fixtures::empty_map());
    draw(&mut map, &rectangle(v(0.0, 0.0), v(256.0, 256.0)), false, &style());
    let mut other = style();
    other.wall_color = Color::WHITE;
    other.bevel = false;
    draw(&mut map, &rectangle(v(128.0, 128.0), v(512.0, 512.0)), false, &other);
    let level = &map.world.levels[0];
    assert_eq!(level.shapes.polygons.len(), 1);
    assert_eq!(level.shapes.polygons[0].len(), 8);
    let walls = generated(&map);
    assert_eq!(walls.len(), 1);
    assert_eq!(level.walls.len(), 1, "the old wall is gone");
    // As in the original, only a wall with as many points passes on its look.
    assert_eq!(walls[0].color, Color::WHITE);
    assert_eq!(walls[0].joint, Joint::Sharp);
    for (column, row) in [(0, 0), (1, 1), (0, 1), (1, 0)] {
        assert_eq!(cell(&map, column, row), 1, "{column}, {row}");
    }
    assert_eq!(cell(&map, 2, 0), -1);
}

#[test]
fn a_shape_that_is_taken_away_leaves_a_hole_with_a_wall() {
    let mut map = read(&fixtures::empty_map());
    draw(&mut map, &rectangle(v(0.0, 0.0), v(768.0, 512.0)), false, &style());
    draw(&mut map, &rectangle(v(256.0, 128.0), v(512.0, 384.0)), true, &style());
    let level = &map.world.levels[0];
    assert_eq!(level.shapes.polygons.len(), 2);
    let areas: Vec<f64> = level.shapes.polygons.iter().map(|o| area(o)).collect();
    assert!(areas.iter().any(|a| *a > 0.0) && areas.iter().any(|a| *a < 0.0), "{areas:?}");
    let walls = generated(&map);
    assert_eq!(walls.len(), 2);
    assert!(walls.iter().all(|w| w.closed));

    // Taking away everything leaves nothing.
    draw(&mut map, &rectangle(v(-64.0, -64.0), v(1024.0, 1024.0)), true, &style());
    let level = &map.world.levels[0];
    assert!(level.shapes.polygons.is_empty());
    assert!(level.walls.is_empty());
    assert!(level.tiles.cells.iter().all(|c| *c == -1));
}

#[test]
fn floors_without_walls_and_an_ellipse() {
    let mut map = read(&fixtures::empty_map());
    let bare = BuildingStyle { wall: None, ..style() };
    let points = ellipse(v(0.0, 0.0), v(512.0, 512.0));
    assert_eq!(points.len(), 28, "as many points as in the original");
    assert_eq!(ellipse(v(0.0, 0.0), v(4096.0, 4096.0)).len(), 124);
    assert_eq!(ellipse(v(0.0, 0.0), v(8192.0, 8192.0)).len(), 244);
    draw(&mut map, &points, false, &bare);
    let level = &map.world.levels[0];
    assert_eq!(level.shapes.polygons.len(), 1);
    assert!(level.shapes.polygons[0].iter().all(|p| p.x.fract() == 0.0 && p.y.fract() == 0.0));
    assert!(level.walls.is_empty() && level.shapes.walls.is_empty());
}

#[test]
fn a_door_moves_to_the_new_wall() {
    let mut map = read(&fixtures::empty_map());
    draw(&mut map, &rectangle(v(0.0, 0.0), v(512.0, 256.0)), false, &style());
    let wall = generated(&map)[0].clone();
    // A door in the middle of the upper side.
    let mut document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let id = format!("{:x}", wall.common.node_id.unwrap());
    document["world"]["levels"]["0"]["walls"][0]["portals"] =
        serde_json::json!([fixtures::portal("7", &id)]);
    let mut map = read(&document);
    let door = map.world.levels[0].walls[0].portals[0].clone();
    assert_eq!(door.placement.position, v(256.0, 0.0));

    // A room below changes the wall, but not its upper side.
    draw(&mut map, &rectangle(v(0.0, 256.0), v(256.0, 512.0)), false, &style());
    let walls = generated(&map);
    assert_eq!(walls.len(), 1);
    assert_ne!(walls[0].common.node_id, wall.common.node_id);
    let doors = &walls[0].portals;
    assert_eq!(doors.len(), 1);
    assert_eq!(doors[0].common.node_id, door.common.node_id);
    assert_eq!(doors[0].placement.position, v(256.0, 0.0));
    assert_eq!(doors[0].wall_id, walls[0].common.node_id);
}

#[test]
fn corners_are_moved_added_and_removed() {
    let mut map = read(&fixtures::empty_map());
    draw(&mut map, &rectangle(v(0.0, 0.0), v(256.0, 256.0)), false, &style());
    let outlines = map.world.levels[0].shapes.polygons.clone();
    let at = |point: Vec2| outlines[0].iter().position(|p| *p == point).unwrap();
    let (upper_right, lower_right) = (at(v(256.0, 0.0)), at(v(256.0, 256.0)));
    assert_eq!(corner_at(&outlines, v(250.0, 6.0), 16.0), Some((0, Corner::Point(upper_right))));
    let edge = corner_at(&outlines, v(128.0, 4.0), 16.0);
    assert!(matches!(edge, Some((0, Corner::Edge(_)))), "{edge:?}");
    assert_eq!(corner_at(&outlines, v(128.0, 128.0), 16.0), None);

    let library = Library::default();
    let grey = BuildingStyle { wall_color: Color::WHITE, ..style() };
    let to = v(512.0, 256.0);
    let edit = editor(&map).move_corner(&library, 0, Corner::Point(lower_right), to, &grey);
    apply(&mut map, &edit);
    assert!(map.world.levels[0].shapes.polygons[0].contains(&to));
    assert_eq!(cell(&map, 1, 0), 1, "the floor follows");
    // A wall with as many points keeps its look.
    assert_eq!(generated(&map)[0].color, style().wall_color);

    let edge = edge.unwrap().1;
    let edit = editor(&map).move_corner(&library, 0, edge, v(128.0, -64.0), &style());
    apply(&mut map, &edit);
    assert_eq!(map.world.levels[0].shapes.polygons[0].len(), 5);
    assert_eq!(generated(&map)[0].points.len(), 5);

    let edit = Editor::new(&map, 0).unwrap().remove_corner(&library, 0, 1, &style());
    apply(&mut map, &edit);
    assert_eq!(map.world.levels[0].shapes.polygons[0].len(), 4);
    let edit = Editor::new(&map, 0).unwrap().remove_corner(&library, 0, 1, &style());
    apply(&mut map, &edit);
    let edit = Editor::new(&map, 0).unwrap().remove_corner(&library, 0, 0, &style());
    apply(&mut map, &edit);
    let level = &map.world.levels[0];
    assert!(level.shapes.polygons.is_empty());
    assert!(level.walls.is_empty());
}

#[test]
fn the_cave_cuts_the_wall() {
    let mut document = fixtures::empty_map();
    let points: Vec<(usize, usize)> = (0..7).flat_map(|x| (0..7).map(move |y| (x, y))).collect();
    document["world"]["levels"]["0"]["cave"]["bitmap"] = bitmap(4, &points).into();
    let mut map = read(&document);
    draw(&mut map, &rectangle(v(128.0, 128.0), v(640.0, 448.0)), false, &style());
    let walls = generated(&map);
    assert!(!walls.is_empty());
    assert!(walls.iter().all(|w| !w.closed), "the cave opens the wall");
}

#[test]
fn manual_walls_stay() {
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["walls"] = serde_json::json!([{
        "points": "PoolVector2Array( 0, 0, 64, 64 )", "texture": fixtures::texture("walls/stone.png"),
        "color": "ffffffff", "loop": false, "type": 1, "joint": 1, "normalize_uv": true,
        "shadow": true, "node_id": "3", "portals": []
    }]);
    let mut map = read(&document);
    draw(&mut map, &rectangle(v(256.0, 0.0), v(512.0, 256.0)), false, &style());
    draw(&mut map, &rectangle(v(256.0, 256.0), v(512.0, 512.0)), false, &style());
    let level = &map.world.levels[0];
    assert_eq!(level.walls.len(), 2);
    assert_eq!(level.walls[0].common.node_id, Some(3));
    assert_eq!(generated(&map).len(), 1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn any_rectangles_can_be_drawn_and_taken_back(
        shapes in proptest::collection::vec(
            (-300.0..1100.0f64, -300.0..800.0f64, -300.0..1100.0f64, -300.0..800.0f64, any::<bool>()),
            1..6,
        )
    ) {
        let mut map = read(&fixtures::empty_map());
        for (x1, y1, x2, y2, subtract) in shapes {
            let points = rectangle(v(x1, y1), v(x2, y2));
            let edit = Editor::new(&map, 0).unwrap().draw_building(&Library::default(), &points, subtract, &style());
            if !edit.is_empty() {
                apply(&mut map, &edit);
            }
            let level = &map.world.levels[0];
            prop_assert_eq!(level.tiles.cells.len(), WIDTH * HEIGHT);
            prop_assert!(level.walls.len() == level.shapes.walls.len());
            prop_assert!(level.shapes.polygons.iter().all(|o| o.len() >= 3));
        }
        let _ = FLOOR_CELL;
    }
}

#[test]
fn a_click_finds_the_building_but_not_its_hole() {
    let outer = rectangle(v(0.0, 0.0), v(768.0, 512.0));
    let mut hole = rectangle(v(256.0, 128.0), v(512.0, 384.0));
    hole.reverse();
    let inner = rectangle(v(320.0, 192.0), v(448.0, 320.0));
    let outlines = vec![outer, hole, inner];
    assert_eq!(building_at(&outlines, v(100.0, 100.0)), Some(0));
    assert_eq!(building_at(&outlines, v(300.0, 150.0)), None);
    assert_eq!(building_at(&outlines, v(400.0, 250.0)), Some(2));
    assert_eq!(building_at(&outlines, v(900.0, 250.0)), None);
}

#[test]
fn a_building_is_seen_and_restyled() {
    let mut map = read(&fixtures::empty_map());
    draw(&mut map, &rectangle(v(256.0, 0.0), v(512.0, 256.0)), false, &style());
    draw(&mut map, &rectangle(v(0.0, 256.0), v(256.0, 512.0)), false, &style());
    let level = &map.world.levels[0];
    let first = building_at(&level.shapes.polygons, v(300.0, 100.0)).unwrap();
    let look = building_look(level, WIDTH as u32, first, v(300.0, 100.0));
    let wanted = style();
    assert_eq!(look.floor, Some((wanted.tileset.clone(), wanted.floor_color)));
    assert_eq!(look.wall, Some((wanted.wall.clone(), wanted.wall_color, true)));

    // Another floor and wall for one building only.
    let red = Color { a: 255, r: 200, g: 0, b: 0 };
    let other = BuildingStyle {
        tileset: TextureRef::new(fixtures::texture("tilesets/simple/stone.png")),
        floor_color: red,
        wall: Some(TextureRef::new(fixtures::texture("walls/brick.png"))),
        wall_color: red,
        bevel: false,
    };
    let library = Library::default();
    let edit = editor(&map).restyle_building(&library, first, &other, true, true);
    apply(&mut map, &edit);
    let level = &map.world.levels[0];
    let look = building_look(level, WIDTH as u32, first, v(300.0, 100.0));
    assert_eq!(look.floor, Some((other.tileset.clone(), red)));
    assert_eq!(look.wall, Some((other.wall.clone(), red, false)));
    assert_ne!(cell(&map, 1, 0), cell(&map, 0, 1));
    let second = building_at(&level.shapes.polygons, v(100.0, 300.0)).unwrap();
    assert_eq!(
        building_look(level, WIDTH as u32, second, v(100.0, 300.0)).wall.unwrap().1,
        wanted.wall_color
    );
    assert_eq!(generated(&map).len(), 2);
    assert!(editor(&map).restyle_building(&library, first, &other, true, true).is_empty());

    // Without a wall the walls go, and come back with one.
    let bare = BuildingStyle { wall: None, ..other.clone() };
    let edit = editor(&map).restyle_building(&library, first, &bare, false, true);
    apply(&mut map, &edit);
    let level = &map.world.levels[0];
    assert_eq!(building_look(level, WIDTH as u32, first, v(300.0, 100.0)).wall, None);
    assert_eq!(generated(&map).len(), 1);
    let edit = editor(&map).restyle_building(&library, first, &other, false, true);
    apply(&mut map, &edit);
    let level = &map.world.levels[0];
    assert_eq!(
        building_look(level, WIDTH as u32, first, v(300.0, 100.0)).wall,
        Some((other.wall.clone(), red, false))
    );
    assert_eq!(generated(&map).len(), 2);
}
