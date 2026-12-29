//! Building floors: outlines with holes, divided along the cells of the map (DEC-017).

use super::triangulate_with_holes;
use crate::variant::Vec2;

/// More pieces are only possible with outlines that overlap themselves many times.
const MAX_PIECES: usize = 1 << 20;

/// The part of a floor inside one cell, or a piece of it. The outline is convex.
#[derive(Debug, Clone, PartialEq)]
pub struct FloorPiece {
    pub column: u32,
    pub row: u32,
    pub points: Vec<Vec2>,
}

/// Divides floors into pieces that lie within one cell each. Only cells for which `is_wanted` is
/// true are returned. Returns nothing if the outlines are too complex.
pub fn floor_pieces(
    outlines: &[Vec<Vec2>],
    cell: f64,
    (columns, rows): (u32, u32),
    is_wanted: impl Fn(u32, u32) -> bool,
) -> Option<Vec<FloorPiece>> {
    let mut pieces = Vec::new();
    for group in groups(outlines) {
        let points: Vec<Vec2> = group.iter().flat_map(|outline| outline.iter().copied()).collect();
        for triangle in triangulate_with_holes(&group).chunks_exact(3) {
            let triangle: Vec<Vec2> = triangle.iter().map(|i| points[*i as usize]).collect();
            for row in range(&triangle, |p| p.y, cell, rows) {
                let band = between(&triangle, |p| p.y, f64::from(row) * cell, cell);
                for column in range(&band, |p| p.x, cell, columns) {
                    if !is_wanted(column, row) {
                        continue;
                    }
                    let points = between(&band, |p| p.x, f64::from(column) * cell, cell);
                    if points.len() >= 3 {
                        if pieces.len() == MAX_PIECES {
                            return None;
                        }
                        pieces.push(FloorPiece { column, row, points });
                    }
                }
            }
        }
    }
    Some(pieces)
}

/// Divides a shape whose holes run in the opposite direction, like a letter, into triangles. The
/// largest outline decides which direction that is.
pub fn fill(outlines: &[Vec<Vec2>]) -> (Vec<Vec2>, Vec<u32>) {
    let largest = outlines.iter().map(|o| area(o)).max_by(|a, b| a.abs().total_cmp(&b.abs()));
    let turned: Vec<Vec<Vec2>>;
    let outlines = if largest.is_some_and(|area| area < 0.0) {
        turned = outlines.iter().map(|o| o.iter().rev().copied().collect()).collect();
        &turned
    } else {
        outlines
    };
    let (mut points, mut indices) = (Vec::new(), Vec::new());
    for group in groups(outlines) {
        let first = points.len() as u32;
        indices.extend(triangulate_with_holes(&group).into_iter().map(|i| i + first));
        points.extend(group.into_iter().flatten());
    }
    (points, indices)
}

/// Outlines of areas, each followed by those of its holes. Holes run in the opposite direction and
/// belong to the smallest area around them.
fn groups(outlines: &[Vec<Vec2>]) -> Vec<Vec<&[Vec2]>> {
    let outlines: Vec<(&[Vec2], f64)> =
        outlines.iter().map(|o| (o.as_slice(), area(o))).filter(|(_, a)| *a != 0.0).collect();
    let mut groups: Vec<(f64, Vec<&[Vec2]>)> = Vec::new();
    let (areas, holes): (Vec<_>, Vec<_>) = outlines.into_iter().partition(|(_, a)| *a > 0.0);
    groups.extend(areas.into_iter().map(|(outline, area)| (area, vec![outline])));
    groups.sort_by(|a, b| a.0.total_cmp(&b.0));
    let count = groups.len();
    for (hole, area) in holes {
        let around = groups[..count].iter_mut().find(|(a, g)| *a > -area && contains(g[0], hole));
        match around {
            Some((_, group)) => group.push(hole),
            // Nothing to cut out of, so the direction means nothing.
            None => groups.push((-area, vec![hole])),
        }
    }
    groups.into_iter().map(|(_, group)| group).collect()
}

/// Positive if the outline runs clockwise on the screen.
fn area(outline: &[Vec2]) -> f64 {
    let next = outline.iter().cycle().skip(1);
    outline.iter().zip(next).map(|(a, b)| a.cross(*b)).sum::<f64>() / 2.0
}

/// Outlines may touch, so most of the points decide.
fn contains(outer: &[Vec2], inner: &[Vec2]) -> bool {
    inner.iter().filter(|point| is_inside(outer, **point)).count() * 2 > inner.len()
}

fn is_inside(outline: &[Vec2], point: Vec2) -> bool {
    let next = outline.iter().cycle().skip(1);
    let crossings = outline.iter().zip(next).filter(|(a, b)| {
        (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
    });
    crossings.count() % 2 == 1
}

/// Cells along one axis that the points touch.
fn range(points: &[Vec2], axis: fn(Vec2) -> f64, cell: f64, count: u32) -> std::ops::Range<u32> {
    let values = || points.iter().map(|p| axis(*p) / cell);
    let low = values().fold(f64::INFINITY, f64::min).floor().max(0.0);
    let high = values().fold(f64::NEG_INFINITY, f64::max).ceil().min(f64::from(count));
    if low < high {
        low as u32..high as u32
    } else {
        0..0
    }
}

/// Part of a convex outline between `start` and `start + length` along one axis.
fn between(points: &[Vec2], axis: fn(Vec2) -> f64, start: f64, length: f64) -> Vec<Vec2> {
    let above = cut(points, |p| axis(p) - start);
    cut(&above, |p| start + length - axis(p))
}

/// Part of a convex outline where `side` is not negative.
fn cut(points: &[Vec2], side: impl Fn(Vec2) -> f64) -> Vec<Vec2> {
    let mut result = Vec::with_capacity(points.len() + 1);
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        let (from, to) = (side(*a), side(*b));
        if from >= 0.0 {
            result.push(*a);
        }
        if (from > 0.0 && to < 0.0) || (from < 0.0 && to > 0.0) {
            result.push(a.lerp(*b, from / (from - to)));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn rectangle(x: f64, y: f64, width: f64, height: f64) -> Vec<Vec2> {
        [(0.0, 0.0), (width, 0.0), (width, height), (0.0, height)]
            .map(|(dx, dy)| Vec2::new(x + dx, y + dy))
            .to_vec()
    }

    fn hole(x: f64, y: f64, width: f64, height: f64) -> Vec<Vec2> {
        rectangle(x, y, width, height).into_iter().rev().collect()
    }

    fn pieces(outlines: &[Vec<Vec2>]) -> Vec<FloorPiece> {
        let pieces = floor_pieces(outlines, 10.0, (10, 10), |_, _| true).unwrap();
        for piece in &pieces {
            let (x, y) = (f64::from(piece.column) * 10.0, f64::from(piece.row) * 10.0);
            for point in &piece.points {
                assert!((x - 1e-9..=x + 10.0 + 1e-9).contains(&point.x), "{piece:?}");
                assert!((y - 1e-9..=y + 10.0 + 1e-9).contains(&point.y), "{piece:?}");
            }
        }
        pieces
    }

    fn total(pieces: &[FloorPiece]) -> f64 {
        pieces.iter().map(|piece| area(&piece.points).abs()).sum()
    }

    #[test]
    fn floors_are_divided_into_cells() {
        let found = pieces(&[rectangle(5.0, 5.0, 20.0, 10.0)]);
        assert!((total(&found) - 200.0).abs() < 1e-9);
        let cells: std::collections::BTreeSet<_> =
            found.iter().map(|piece| (piece.column, piece.row)).collect();
        assert_eq!(cells.len(), 6);
        let only = floor_pieces(&[rectangle(5.0, 5.0, 20.0, 10.0)], 10.0, (10, 10), |x, y| {
            (x, y) == (1, 0)
        });
        assert!((total(&only.unwrap()) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn slanted_edges_are_kept() {
        let triangle = [(0.0, 0.0), (45.0, 0.0), (0.0, 33.0)].map(|(x, y)| Vec2::new(x, y));
        assert!((total(&pieces(&[triangle.to_vec()])) - 45.0 * 33.0 / 2.0).abs() < 1e-9);
    }

    #[test]
    fn holes_and_islands() {
        let outlines = [
            hole(20.0, 20.0, 50.0, 50.0),
            rectangle(0.0, 0.0, 90.0, 90.0),
            rectangle(30.0, 30.0, 25.0, 25.0),
            hole(35.0, 35.0, 5.0, 5.0),
        ];
        let expected = 8100.0 - 2500.0 + 625.0 - 25.0;
        assert!((total(&pieces(&outlines)) - expected).abs() < 1e-6);
        // Without an area around it, the direction has no meaning.
        assert!((total(&pieces(&[hole(0.0, 0.0, 30.0, 10.0)])) - 300.0).abs() < 1e-9);
    }

    #[test]
    fn parts_outside_the_map_are_dropped() {
        let found = pieces(&[rectangle(-50.0, -1e6, 60.0, 2e6)]);
        assert!((total(&found) - 1000.0).abs() < 1e-3);
        assert_eq!(pieces(&[vec![], vec![Vec2::new(1.0, 1.0)]]), []);
    }

    proptest! {
        #[test]
        fn any_outline_is_accepted(
            outlines in prop::collection::vec(
                prop::collection::vec((-1e4..1e4_f64, -1e4..1e4_f64), 0..30), 0..6,
            ),
        ) {
            let outlines: Vec<Vec<Vec2>> = outlines
                .into_iter()
                .map(|o| o.into_iter().map(|(x, y)| Vec2::new(x, y)).collect())
                .collect();
            for piece in floor_pieces(&outlines, 256.0, (40, 40), |_, _| true).unwrap() {
                prop_assert!(piece.column < 40 && piece.row < 40);
                prop_assert!((3..=7).contains(&piece.points.len()));
            }
        }
    }
}
