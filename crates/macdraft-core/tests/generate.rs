//! The map wizard (REQ-044).

use macdraft_core::edit::{generate, BuildingStyle};
use macdraft_core::generate::{cave, dungeon, CellRect, Design, Wizard};
use macdraft_core::library::Library;
use macdraft_core::map::{resized, BitGrid, MapFile, Sides, WallKind};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Color;
use macdraft_fixtures as fixtures;
use proptest::prelude::*;

fn wizard(design: Design, seed: u64) -> Wizard {
    Wizard { design, boundary: 1, complexity: 0.5, density: 0.5, seed }
}

fn style() -> BuildingStyle {
    BuildingStyle {
        tileset: TextureRef::new(fixtures::texture("tilesets/smart/wood.png")),
        floor_color: Color::WHITE,
        wall: Some(TextureRef::new(fixtures::texture("walls/stone.png"))),
        wall_color: Color { a: 255, r: 0x80, g: 0x80, b: 0x80 },
        bevel: false,
    }
}

/// The sample map, with every kind of element, grown to 29 × 22 cells.
fn sample() -> MapFile {
    let small = MapFile::from_bytes(fixtures::sample_map().to_string().as_bytes()).unwrap();
    let sides = Sides { top: 10, bottom: 10, left: 13, right: 13 };
    let text = resized(&small, sides).unwrap();
    let map = MapFile::from_bytes(text.as_bytes()).unwrap();
    assert_eq!((map.world.width, map.world.height), (29, 22));
    map
}

/// Cells of the plan, row by row.
fn floor(width: u32, height: u32, rects: &[CellRect]) -> Vec<bool> {
    let mut cells = vec![false; (width * height) as usize];
    for rect in rects {
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                cells[(y * width + x) as usize] = true;
            }
        }
    }
    cells
}

/// The set cells that are connected to `start`, four neighbours each.
fn reached(width: usize, cells: &[bool], start: usize) -> Vec<bool> {
    let mut seen = vec![false; cells.len()];
    let mut stack = vec![start];
    while let Some(at) = stack.pop() {
        if seen[at] || !cells[at] {
            continue;
        }
        seen[at] = true;
        let (x, y) = (at % width, at / width);
        if x > 0 {
            stack.push(at - 1);
        }
        if x + 1 < width {
            stack.push(at + 1);
        }
        if y > 0 {
            stack.push(at - width);
        }
        if at + width < cells.len() {
            stack.push(at + width);
        }
    }
    seen
}

fn bits(grid: &BitGrid) -> Vec<bool> {
    (0..grid.height).flat_map(|y| (0..grid.width).map(move |x| grid.get(x, y))).collect()
}

/// Checks what every dungeon must be.
fn check_dungeon(width: u32, height: u32, wizard: &Wizard) {
    let plan = dungeon(width, height, wizard);
    for (at, room) in plan.rooms.iter().enumerate() {
        assert!((4..=10).contains(&room.width) && (4..=10).contains(&room.height), "{room:?}");
        assert!(room.x + room.width <= width && room.y + room.height <= height, "{room:?}");
        for other in &plan.rooms[at + 1..] {
            let apart = room.x + room.width <= other.x
                || other.x + other.width <= room.x
                || room.y + room.height <= other.y
                || other.y + other.height <= room.y;
            assert!(apart, "{room:?} {other:?}");
        }
    }
    for corridor in &plan.corridors {
        assert!(corridor.width == 1 || corridor.height == 1, "{corridor:?}");
        assert!(corridor.x + corridor.width <= width && corridor.y + corridor.height <= height);
    }
    let all: Vec<CellRect> = plan.rooms.iter().chain(&plan.corridors).copied().collect();
    let cells = floor(width, height, &all);
    let Some(first) = plan.rooms.first() else { return };
    let seen = reached(width as usize, &cells, (first.y * width + first.x) as usize);
    for room in &plan.rooms {
        assert!(seen[(room.y * width + room.x) as usize], "{room:?} cannot be reached");
    }
}

/// Checks what every cave must be.
fn check_cave(width: u32, height: u32, wizard: &Wizard) {
    let grid = cave(width, height, wizard);
    assert_eq!((grid.width, grid.height), (width * 4 + 3, height * 4 + 3));
    let cells = bits(&grid);
    let Some(first) = cells.iter().position(|set| *set) else { panic!("an empty cave") };
    let seen = reached(grid.width as usize, &cells, first);
    assert_eq!(seen, cells, "the cave is one area");
    for (at, set) in cells.iter().enumerate() {
        let (x, y) = (at as u32 % grid.width, at as u32 / grid.width);
        let edge = x == 0 || y == 0 || x + 1 == grid.width || y + 1 == grid.height;
        assert!(!(*set && edge), "the margin of the grid stays rock");
    }
}

#[test]
fn the_same_seed_gives_the_same_plan() {
    for design in [Design::Dungeon, Design::Cave] {
        let (a, b) = (wizard(design, 7), wizard(design, 8));
        assert_eq!(dungeon(30, 20, &a), dungeon(30, 20, &a));
        assert_ne!(dungeon(30, 20, &a), dungeon(30, 20, &b));
        assert_eq!(cave(30, 20, &a), cave(30, 20, &a));
        assert_ne!(cave(30, 20, &a), cave(30, 20, &b));
    }
}

#[test]
fn rooms_stay_within_the_boundary_and_are_all_reached() {
    for seed in 0..20 {
        let wizard = Wizard { boundary: 3, ..wizard(Design::Dungeon, seed) };
        check_dungeon(40, 30, &wizard);
        let plan = dungeon(40, 30, &wizard);
        assert!(plan.rooms.len() >= 4, "seed {seed}: {} rooms", plan.rooms.len());
        for room in &plan.rooms {
            assert!(room.x >= 3 && room.y >= 3, "{room:?}");
            assert!(room.x + room.width <= 37 && room.y + room.height <= 27, "{room:?}");
        }
    }
    // Density gives more rooms.
    let count = |density| {
        let rooms = |seed| dungeon(60, 60, &Wizard { density, ..wizard(Design::Dungeon, seed) });
        (0..10).map(|seed| rooms(seed).rooms.len()).sum::<usize>()
    };
    assert!(count(1.0) > count(0.0));
}

#[test]
fn a_cave_is_one_area_within_the_boundary() {
    for seed in 0..10 {
        let wizard = Wizard { boundary: 2, ..wizard(Design::Cave, seed) };
        check_cave(30, 24, &wizard);
        let grid = cave(30, 24, &wizard);
        // Two cells of four points and the margin stay rock.
        for y in 0..grid.height {
            for x in 0..grid.width {
                let inside = (9..grid.width - 9).contains(&x) && (9..grid.height - 9).contains(&y);
                assert!(inside || !grid.get(x, y), "{x}, {y}");
            }
        }
        let open = bits(&grid).iter().filter(|set| **set).count();
        assert!(open > 500, "seed {seed}: only {open} points");
    }
}

#[test]
fn a_dungeon_replaces_floors_walls_and_cave() {
    let before = sample();
    let level = &before.world.levels[0];
    assert!(!level.shapes.polygons.is_empty() && !level.cave.as_ref().unwrap().bitmap.is_empty());
    let edit = generate(&before, 0, &Library::default(), &wizard(Design::Dungeon, 3), &style());
    let edit = edit.unwrap();
    let mut after = before.clone();
    assert!(after.apply(&edit));
    let checked = after.to_checked_text().unwrap();
    let again = MapFile::from_bytes(checked.as_bytes()).unwrap();
    assert!(again.issues.is_empty(), "{:?}", again.issues);

    let (old, new) = (&before.world.levels[0], &again.world.levels[0]);
    assert!(!new.shapes.polygons.is_empty());
    assert!(new.cave.as_ref().unwrap().bitmap.is_empty(), "the cave is gone");
    let generated: Vec<_> = new
        .walls
        .iter()
        .filter(|w| new.shapes.walls.contains(&w.common.node_id.unwrap_or(-1)))
        .collect();
    assert!(!generated.is_empty());
    assert!(generated.iter().all(|wall| wall.texture == style().wall), "all walls look new");
    assert_eq!(new.objects, old.objects, "everything else stays");
    assert_eq!(new.lights, old.lights);
    assert_eq!(new.portals, old.portals);
    let floor_cells = new.tiles.cells.iter().filter(|cell| **cell != -1).count();
    assert!(floor_cells > 30, "{floor_cells} floor cells");

    // One step back gives the map as it was.
    assert!(after.apply(&edit.opposite()));
    assert_eq!(after.to_text(), before.to_text());
}

#[test]
fn a_cave_replaces_floors_and_the_cave() {
    let before = sample();
    let wizard = wizard(Design::Cave, 5);
    let edit = generate(&before, 0, &Library::default(), &wizard, &style()).unwrap();
    let mut after = before.clone();
    assert!(after.apply(&edit));
    let again = MapFile::from_bytes(after.to_checked_text().unwrap().as_bytes()).unwrap();
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    let level = &again.world.levels[0];
    assert!(level.shapes.polygons.is_empty(), "no buildings any more");
    assert!(level.tiles.cells.iter().all(|cell| *cell == -1));
    let cave = level.cave.as_ref().unwrap();
    assert_eq!(cave.bitmap, macdraft_core::generate::cave(29, 22, &wizard));
    assert!(cave.entrances.as_ref().unwrap().is_empty());
    let built = level.walls.iter().filter(|wall| wall.kind == WallKind::Building).count();
    assert_eq!(built, 0, "no walls of buildings");
    assert_eq!(level.objects, before.world.levels[0].objects);
    assert!(generate(&before, 9, &Library::default(), &wizard, &style()).is_none(), "no level 9");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn any_size_and_setting_gives_a_plan(
        width in 8u32..=128,
        height in 8u32..=128,
        boundary in 0u32..=16,
        complexity in 0.0f64..=1.0,
        density in 0.0f64..=1.0,
        seed in any::<u64>(),
    ) {
        let wizard = Wizard { design: Design::Dungeon, boundary, complexity, density, seed };
        check_dungeon(width, height, &wizard);
        check_cave(width, height, &Wizard { design: Design::Cave, ..wizard });
    }
}
