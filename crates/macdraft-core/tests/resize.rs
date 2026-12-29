//! Changing the size of a map on every side (REQ-041).

use macdraft_core::map::{resized, Level, MapFile, ResizeError, Sides};
use macdraft_core::variant::Vec2;
use macdraft_fixtures as fixtures;
use proptest::prelude::*;

fn sample() -> MapFile {
    MapFile::from_bytes(fixtures::sample_map().to_string().as_bytes()).unwrap()
}

fn resize(map: &MapFile, top: i32, bottom: i32, left: i32, right: i32) -> MapFile {
    let text = resized(map, Sides { top, bottom, left, right }).unwrap();
    MapFile::from_bytes(text.as_bytes()).unwrap()
}

fn level(map: &MapFile) -> &Level {
    &map.world.levels[0]
}

fn set_bits(level: &Level) -> Vec<(u32, u32)> {
    let bitmap = &level.cave.as_ref().unwrap().bitmap;
    let points = (0..bitmap.height).flat_map(|y| (0..bitmap.width).map(move |x| (x, y)));
    points.filter(|(x, y)| bitmap.get(*x, *y)).collect()
}

#[test]
fn growing_moves_elements_and_grids() {
    let before = sample();
    let after = resize(&before, 4, 2, 3, 2);
    assert_eq!((after.world.width, after.world.height), (8, 8));
    assert!(after.issues.is_empty(), "{:?}", after.issues);
    let (old, new) = (level(&before), level(&after));
    let offset = Vec2::new(3.0 * 256.0, 4.0 * 256.0);
    for (a, b) in old.objects.iter().zip(&new.objects) {
        assert_eq!(b.placement.position, a.placement.position + offset);
    }
    for (a, b) in old.walls.iter().zip(&new.walls) {
        let moved: Vec<Vec2> = a.points.iter().map(|p| *p + offset).collect();
        assert_eq!(b.points, moved);
    }
    let polygon: Vec<Vec2> = old.shapes.polygons[0].iter().map(|p| *p + offset).collect();
    assert_eq!(new.shapes.polygons[0], polygon);
    assert_eq!(new.portals[0].placement.position, old.portals[0].placement.position + offset);

    // The floor cell of the upper left corner moves by three cells and four rows.
    assert_eq!(new.tiles.cells.len(), 64);
    assert_eq!(new.tiles.cells[4 * 8 + 3], old.tiles.cells[0]);
    assert_eq!(new.tiles.cells.iter().filter(|c| **c != -1).count(), 1);

    // Caves have four points per cell.
    let moved: Vec<(u32, u32)> = set_bits(old).iter().map(|(x, y)| (x + 12, y + 16)).collect();
    assert_eq!(set_bits(new), moved);

    // Terrain samples move as well; new ones belong to the first slot.
    let (old_weights, new_weights) =
        (&old.terrain.as_ref().unwrap().weights, &new.terrain.as_ref().unwrap().weights);
    let sample = |weights: &Vec<u8>, width: usize, x: usize, y: usize| {
        weights[(y * width * 4 + x) * 4..][..4].to_vec()
    };
    assert_eq!(sample(&new_weights[0], 8, 12, 16), sample(&old_weights[0], 3, 0, 0));
    assert_eq!(sample(&new_weights[0], 8, 0, 0), [255, 0, 0, 0]);
    assert_eq!(sample(&new_weights[1], 8, 0, 0), [0, 0, 0, 0]);
    assert_eq!(after.document()["mod"], before.document()["mod"], "unknown fields stay");
}

#[test]
fn shrinking_cuts_grids_but_keeps_elements() {
    let big = resize(&sample(), 4, 2, 3, 2);
    let small = resize(&big, 0, 0, -5, 5);
    assert_eq!((small.world.width, small.world.height), (8, 8));
    let (old, new) = (level(&big), level(&small));
    assert_eq!(new.objects.len(), old.objects.len(), "elements are never removed");
    let offset = Vec2::new(-5.0 * 256.0, 0.0);
    for (a, b) in old.objects.iter().zip(&new.objects) {
        assert_eq!(b.placement.position, a.placement.position + offset);
    }
    assert!(new.tiles.cells.iter().all(|cell| *cell == -1), "the floor was cut away");

    // Back again, elements are where they were; the cut grids stay cut.
    let again = resize(&small, 0, 0, 5, -5);
    for (a, b) in level(&big).objects.iter().zip(&level(&again).objects) {
        assert_eq!(b.placement.position, a.placement.position);
    }
}

#[test]
fn sizes_outside_of_the_limits_are_refused() {
    let map = sample();
    let refused = |sides| matches!(resized(&map, sides), Err(ResizeError::Size { .. }));
    assert!(refused(Sides::default()), "3 × 2 is too small");
    assert!(refused(Sides { left: 200, top: 10, ..Sides::default() }));
    assert!(refused(Sides { left: -3, top: 10, right: 5, ..Sides::default() }));
}

proptest! {
    #[test]
    fn any_change_of_size_gives_a_map(
        top in -8i32..8, bottom in -8i32..8, left in -8i32..8, right in -8i32..8,
    ) {
        let big = resize(&sample(), 6, 6, 6, 6);
        let sides = Sides { top, bottom, left, right };
        match resized(&big, sides) {
            Ok(text) => prop_assert!(MapFile::from_bytes(text.as_bytes()).is_ok()),
            Err(ResizeError::Size { .. }) => {}
            Err(other) => prop_assert!(false, "{other}"),
        }
    }
}
