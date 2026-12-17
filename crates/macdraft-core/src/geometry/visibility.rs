//! The area that a light reaches between the things that cast shadows (DEC-022).

use std::f64::consts::{PI, TAU};

use super::clip;
use crate::variant::Vec2;

/// Directions are sorted into parts of a circle, so that only a few edges have to be compared.
const SECTORS: usize = 1024;
/// Edges compared with directions for one light.
const MAX_COMPARISONS: usize = 1 << 26;
/// Crossing edges are followed up to this number of divisions.
const MAX_DEPTH: u32 = 8;

/// An edge in directions of growing angle.
#[derive(Debug, Clone, Copy)]
struct Edge {
    a: Vec2,
    b: Vec2,
}

impl Edge {
    /// How far a ray from the origin gets. The edge is taken as endless.
    fn hit(&self, direction: Vec2) -> f64 {
        let along = self.b - self.a;
        let cross = direction.cross(along);
        if cross.abs() < 1e-12 {
            return f64::INFINITY;
        }
        self.a.cross(along) / cross
    }
}

/// Triangles around a light in the origin, that together cover what it reaches within a square.
/// `half` is half the side of the square. Each item is the second and third corner of a triangle.
/// Returns nothing if there are too many edges.
pub fn visible_area(edges: &[(Vec2, Vec2)], half: f64) -> Option<Vec<[Vec2; 2]>> {
    let corner = |x: f64, y: f64| Vec2::new(x * half, y * half);
    let corners = [corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0)];
    let sides = (0..4).map(|i| (corners[i], corners[(i + 1) % 4]));
    let inner = edges.iter().filter_map(|(a, b)| clip(*a, *b, corners[0], corners[2]));
    let mut sectors: Vec<Vec<Edge>> = vec![Vec::new(); SECTORS];
    let mut angles = Vec::new();
    let sector = |angle: f64| (((angle + PI) / TAU * SECTORS as f64) as usize).min(SECTORS - 1);
    let mut entries = 0;
    for (a, b) in inner.chain(sides) {
        let turn = a.cross(b);
        // A light on an edge is not shaded by it.
        if turn.abs() <= 1e-9 * (b - a).length().max(1.0) * half.max(1.0) {
            continue;
        }
        let edge = if turn > 0.0 { Edge { a, b } } else { Edge { a: b, b: a } };
        let (from, to) = (edge.a.y.atan2(edge.a.x), edge.b.y.atan2(edge.b.x));
        angles.extend([from, to]);
        let (first, last) = (sector(from), sector(to));
        let count = (last + SECTORS - first) % SECTORS;
        // A long way round means that rounding changed the order.
        let count = if count > SECTORS / 2 + 1 { 0 } else { count };
        entries += count + 1;
        if entries > MAX_COMPARISONS / 16 {
            return None;
        }
        (0..=count).for_each(|i| sectors[(first + i) % SECTORS].push(edge));
    }
    // Every sector is looked at on its own.
    angles.extend((0..=SECTORS).map(|i| i as f64 / SECTORS as f64 * TAU - PI));
    angles.sort_by(f64::total_cmp);
    angles.dedup();

    let mut area: Vec<[Vec2; 2]> = Vec::new();
    let mut last: Option<(Vec2, Vec2)> = None;
    let mut comparisons = 0;
    for pair in angles.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if to - from < 1e-12 {
            continue;
        }
        let edges = &sectors[sector((from + to) / 2.0)];
        comparisons += edges.len();
        if comparisons > MAX_COMPARISONS {
            return None;
        }
        let mut add = |edge: Edge, from: f64, to: f64| {
            let point = |angle: f64| {
                let direction = Vec2::new(angle.cos(), angle.sin());
                let point = direction * edge.hit(direction);
                let limit = |value: f64| value.clamp(-half, half);
                Vec2::new(limit(point.x), limit(point.y))
            };
            let (start, end) = (point(from), point(to));
            // Pieces of the same edge become one triangle again.
            match area.last_mut() {
                Some(known) if last == Some((edge.a, edge.b)) => known[1] = end,
                _ => area.push([start, end]),
            }
            last = Some((edge.a, edge.b));
        };
        divide(edges, from, to, 0, &mut add);
    }
    Some(area)
}

fn divide(edges: &[Edge], from: f64, to: f64, depth: u32, add: &mut impl FnMut(Edge, f64, f64)) {
    // Within the range no edge begins or ends, so those in its middle cover all of it.
    let middle = (from + to) / 2.0;
    let covers = |edge: &&Edge| {
        let direction = Vec2::new(middle.cos(), middle.sin());
        edge.a.cross(direction) >= 0.0 && direction.cross(edge.b) >= 0.0
    };
    let nearest = |angle: f64| {
        let direction = Vec2::new(angle.cos(), angle.sin());
        let hits = edges.iter().filter(covers).map(|edge| (edge.hit(direction), *edge));
        hits.filter(|(distance, _)| *distance >= 0.0).min_by(|a, b| a.0.total_cmp(&b.0))
    };
    let step = (to - from) * 1e-3;
    let (Some((_, first)), Some((_, second))) = (nearest(from + step), nearest(to - step)) else {
        return;
    };
    if (first.a, first.b) == (second.a, second.b) || depth == MAX_DEPTH {
        add(first, from, to);
        return;
    }
    // The two edges cross each other.
    let along = first.b - first.a;
    let share = (second.a - first.a).cross(second.b - second.a) / along.cross(second.b - second.a);
    let crossing = first.a + along * share;
    let angle = crossing.y.atan2(crossing.x);
    let angle = if angle > from && angle < to { angle } else { middle };
    divide(edges, from, angle, depth + 1, add);
    divide(edges, angle, to, depth + 1, add);
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn size(area: &[[Vec2; 2]]) -> f64 {
        area.iter().map(|[a, b]| a.cross(*b) / 2.0).sum()
    }

    fn edge(a: (f64, f64), b: (f64, f64)) -> (Vec2, Vec2) {
        (Vec2::new(a.0, a.1), Vec2::new(b.0, b.1))
    }

    fn reaches(area: &[[Vec2; 2]], point: Vec2) -> bool {
        area.iter().any(|[a, b]| {
            a.cross(point) >= 0.0 && point.cross(*b) >= 0.0 && (*b - *a).cross(point - *a) >= 0.0
        })
    }

    #[test]
    fn without_obstacles_the_whole_square_is_lit() {
        let area = visible_area(&[], 100.0).unwrap();
        assert!((size(&area) - 40000.0).abs() < 1e-6);
        assert!(area.len() <= 6, "{}", area.len());
    }

    #[test]
    fn a_wall_casts_a_shadow() {
        // A right angle is covered from half the distance on.
        let area = visible_area(&[edge((50.0, -50.0), (50.0, 50.0))], 100.0).unwrap();
        assert!((size(&area) - (40000.0 - 7500.0)).abs() < 1e-6, "{}", size(&area));
        assert!(reaches(&area, Vec2::new(45.0, 0.0)));
        assert!(!reaches(&area, Vec2::new(55.0, 0.0)));
        assert!(reaches(&area, Vec2::new(-90.0, 90.0)));
    }

    #[test]
    fn crossing_walls_hide_each_other_partly() {
        let walls = [edge((40.0, -20.0), (80.0, 20.0)), edge((80.0, -20.0), (40.0, 20.0))];
        let area = visible_area(&walls, 100.0).unwrap();
        assert!(reaches(&area, Vec2::new(59.0, 0.0)));
        assert!(!reaches(&area, Vec2::new(61.0, 0.0)));
    }

    #[test]
    fn a_light_on_a_wall_shines_to_both_sides() {
        let area = visible_area(&[edge((-50.0, 0.0), (50.0, 0.0))], 100.0).unwrap();
        assert!((size(&area) - 40000.0).abs() < 1e-6);
    }

    proptest! {
        #[test]
        fn any_edges_are_accepted(
            values in prop::collection::vec(-150.0..150.0f64, 0..80), whole: bool,
        ) {
            let value = |v: f64| if whole { (v / 25.0).round() * 25.0 } else { v };
            let edges: Vec<_> = values
                .chunks_exact(4)
                .map(|v| edge((value(v[0]), value(v[1])), (value(v[2]), value(v[3]))))
                .collect();
            let area = visible_area(&edges, 100.0).unwrap();
            let size = size(&area);
            prop_assert!((-1e-6..=40000.0 + 1e-3).contains(&size), "{}", size);
            // The middle of every triangle is visible: nothing lies between it and the light.
            for [a, b] in area.iter().filter(|[a, b]| a.cross(*b) > 1.0) {
                let end = (*a + *b) * 0.49;
                for (c, d) in &edges {
                    let along = *d - *c;
                    let cross = end.cross(along);
                    let (near, at) = (c.cross(along) / cross, c.cross(end) / cross);
                    let blocks = (0.001..0.98).contains(&near) && (0.01..0.99).contains(&at);
                    prop_assert!(!blocks, "{:?} {:?} {:?}", c, d, end);
                }
            }
        }
    }
}
