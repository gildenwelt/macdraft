//! Shapes of paths, walls, roofs and areas, in map units and without GPU types.
//! The rules are described in `docs/spec/rendering.md`, section 3.

mod floor;
mod roof;
mod strip;
mod wall;

pub use floor::{floor_pieces, FloorPiece};
pub use roof::{roof_shape, RoofFace, RoofShape};
pub use strip::{strip, Strip, StripVertex};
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
