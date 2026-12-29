//! Shapes of paths, walls, roofs and areas, in map units and without GPU types.
//! The rules are described in `docs/spec/rendering.md`, section 3.

mod delaunay;
mod floor;
mod outline;
mod random;
mod roof;
mod shore;
mod strip;
mod visibility;
mod wall;

pub use delaunay::{delaunay_edges, spanning_tree};
pub use floor::{fill, floor_pieces, FloorPiece};
pub use outline::{corners, cut_lines, cut_outlines, Bitmap, Fill, Offsets};
pub use random::Random;
pub use roof::{roof_shape, RoofFace, RoofShape};
pub use shore::{shore_distance, ShoreDistance, MAX_DISTANCE};
pub use strip::{strip, Crowded, Strip, StripVertex};
pub use visibility::visible_area;
pub use wall::{wall_pieces, Opening};

use crate::variant::Vec2;

/// Scaling, then rotation, then translation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub position: Vec2,
    pub rotation: f64,
    pub scale: Vec2,
}

impl Transform {
    pub const IDENTITY: Self =
        Self { position: Vec2 { x: 0.0, y: 0.0 }, rotation: 0.0, scale: Vec2 { x: 1.0, y: 1.0 } };

    pub fn apply(&self, point: Vec2) -> Vec2 {
        let scaled = Vec2::new(point.x * self.scale.x, point.y * self.scale.y);
        scaled.rotated(self.rotation) + self.position
    }

    /// The opposite of [`Self::apply`]. A scale of zero leads to infinite values.
    pub fn invert(&self, point: Vec2) -> Vec2 {
        let turned = (point - self.position).rotated(-self.rotation);
        Vec2::new(turned.x / self.scale.x, turned.y / self.scale.y)
    }
}

/// The part of a line inside a rectangle, or nothing if it lies outside.
pub fn clip(a: Vec2, b: Vec2, low: Vec2, high: Vec2) -> Option<(Vec2, Vec2)> {
    let along = b - a;
    let (mut start, mut end) = (0.0_f64, 1.0_f64);
    for (from, step, low, high) in [(a.x, along.x, low.x, high.x), (a.y, along.y, low.y, high.y)] {
        if step == 0.0 {
            if from < low || from > high {
                return None;
            }
            continue;
        }
        let (first, second) = ((low - from) / step, (high - from) / step);
        start = start.max(first.min(second));
        end = end.min(first.max(second));
    }
    let is_usable = start <= end && a.length().is_finite() && b.length().is_finite();
    let start = if start == 0.0 { a } else { a + along * start };
    let end = if end == 1.0 { b } else { a + along * end };
    is_usable.then_some((start, end))
}

/// Smooths a line by cutting its corners. The number of rounds falls with the number of points.
/// A line of two points gets a third one in its middle.
pub fn smooth(points: &[Vec2], smoothness: f64, closed: bool) -> Vec<Vec2> {
    let rounds = match points.len() {
        0 | 1 => return Vec::new(),
        2..=10 => 4,
        11..=30 => 3,
        31..=100 => 2,
        _ => 1,
    };
    cut_corners(points, smoothness, closed, rounds)
}

/// Cuts the corners of a closed outline once.
pub fn smooth_once(outline: &[Vec2]) -> Vec<Vec2> {
    cut_corners(outline, 1.0, true, 1)
}

fn cut_corners(points: &[Vec2], smoothness: f64, closed: bool, rounds: usize) -> Vec<Vec2> {
    let cut = 0.05 + 0.4 * (smoothness * 0.5).clamp(0.0, 1.0);
    let mut line = points.to_vec();
    if let [a, b] = *points {
        line.insert(1, a.lerp(b, 0.5));
    }
    for _ in 0..rounds {
        let mut next = Vec::with_capacity(line.len() * 2 + 2);
        let segments = line.windows(2).map(|s| (s[0], s[1]));
        let closing = closed.then(|| (line[line.len() - 1], line[0]));
        next.extend((!closed).then(|| line[0]));
        for (a, b) in segments.chain(closing) {
            next.extend([a.lerp(b, cut), a.lerp(b, 1.0 - cut)]);
        }
        next.extend((!closed).then(|| line[line.len() - 1]));
        line = next;
    }
    line
}

/// Leaves out points of a closed outline that are closer than `tolerance` to the rest.
pub fn simplify(outline: &[Vec2], tolerance: f64) -> Vec<Vec2> {
    let Some(first) = outline.first() else { return Vec::new() };
    let distance = |i: &usize| (outline[*i] - *first).length();
    let far = (0..outline.len()).max_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap_or(0);
    let mut keep = vec![false; outline.len() + 1];
    let at = |i: usize| outline[i % outline.len()];
    // Two lines, from the first point to the one farthest away and back.
    let mut open = vec![(0, far), (far, outline.len())];
    while let Some((start, end)) = open.pop() {
        (keep[start], keep[end]) = (true, true);
        let (a, along) = (at(start), (at(end) - at(start)).normalized());
        let height = |i: usize| along.cross(at(i) - a).abs();
        let highest = (start + 1..end).max_by(|i, j| height(*i).total_cmp(&height(*j)));
        if let Some(i) = highest.filter(|i| height(*i) > tolerance) {
            open.extend([(start, i), (i, end)]);
        }
    }
    outline.iter().zip(keep).filter(|(_, keep)| *keep).map(|(point, _)| *point).collect()
}

/// Widths along a line whose ends taper to nothing over a third of the points.
pub fn tapered_widths(count: usize, width: f64, start: bool, end: bool) -> Vec<f64> {
    let mut widths = vec![width; count];
    let distance = if count < 100 { count / 3 } else { 50 };
    for i in 1..=distance {
        let x = i as f64 / distance as f64;
        let eased = if x < 0.5 { 2.0 * x * x } else { 1.0 - 2.0 * (1.0 - x) * (1.0 - x) };
        if start {
            widths[distance - i] = width * (1.0 - eased);
        }
        if end {
            widths[count - distance + i - 1] = width * (1.0 - eased);
        }
    }
    widths
}

/// Divides an outline into triangles. Returns positions in the outline, three per triangle.
pub fn triangulate(outline: &[Vec2]) -> Vec<u32> {
    triangulate_with_holes(&[outline])
}

/// Divides an outline and the holes that follow it into triangles. The positions count through all
/// outlines.
pub fn triangulate_with_holes(outlines: &[&[Vec2]]) -> Vec<u32> {
    /// The library refuses much larger numbers with a panic.
    const MAX_POINTS: usize = 1 << 24;
    let mut triangles = Vec::new();
    let mut count = 0;
    let ends = outlines.iter().map(|outline| {
        count += outline.len();
        count as u32
    });
    let ends: Vec<u32> = ends.collect();
    if count <= MAX_POINTS {
        let points = outlines.iter().copied().flatten().map(|p| [p.x, p.y]);
        let holes = &ends[..ends.len().saturating_sub(1)];
        earcut::Earcut::new().earcut(points, holes, &mut triangles);
    }
    triangles
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f64, f64)]) -> Vec<Vec2> {
        points.iter().map(|(x, y)| Vec2::new(*x, *y)).collect()
    }

    #[test]
    fn smoothing_keeps_the_ends_of_open_lines() {
        let points = line(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)]);
        let smoothed = smooth(&points, 1.0, false);
        assert_eq!((smoothed[0], *smoothed.last().unwrap()), (points[0], points[2]));
        assert!(!smoothed.contains(&points[1]));
        assert_eq!(smooth(&points, 1.0, true).len(), 3 * 16);
        assert_eq!(smooth(&points[..1], 1.0, false), []);
    }

    #[test]
    fn simplified_outlines_keep_their_corners() {
        let square = line(&[(0.0, 0.0), (50.0, 2.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
        let expected = line(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
        assert_eq!(simplify(&square, 8.0), expected);
        assert_eq!(simplify(&square, 1.0), square);
        assert_eq!(simplify(&square[..1], 1.0), square[..1]);
    }

    #[test]
    fn two_points_stay_a_straight_line() {
        let smoothed = smooth(&line(&[(0.0, 0.0), (100.0, 50.0)]), 1.0, false);
        assert!(smoothed.iter().all(|p| (p.y * 2.0 - p.x).abs() < 1e-9));
    }

    #[test]
    fn tapering_affects_only_the_chosen_end() {
        let widths = tapered_widths(9, 10.0, true, false);
        assert_eq!((widths[0], widths[3], widths[8]), (0.0, 10.0, 10.0));
        assert!(widths[1] < widths[2]);
        assert_eq!(tapered_widths(2, 10.0, true, true), [10.0, 10.0]);
    }

    #[test]
    fn concave_outlines_are_divided() {
        let outline =
            line(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (2.0, 4.0), (2.0, 2.0), (0.0, 2.0)]);
        let triangles = triangulate(&outline);
        let area: f64 = triangles
            .chunks(3)
            .map(|t| {
                let [a, b, c] = [0, 1, 2].map(|i| outline[t[i] as usize]);
                ((b - a).cross(c - a) / 2.0).abs()
            })
            .sum();
        assert!((area - 12.0).abs() < 1e-9);
        assert!(triangulate(&outline[..2]).is_empty());
    }

    #[test]
    fn transforms_can_be_inverted() {
        let t = Transform {
            position: Vec2::new(5.0, 6.0),
            rotation: std::f64::consts::FRAC_PI_2,
            scale: Vec2::new(2.0, 1.0),
        };
        let p = t.apply(Vec2::new(1.0, 0.0));
        assert!((p - Vec2::new(5.0, 8.0)).length() < 1e-9);
        assert!((t.invert(p) - Vec2::new(1.0, 0.0)).length() < 1e-9);
    }
}
