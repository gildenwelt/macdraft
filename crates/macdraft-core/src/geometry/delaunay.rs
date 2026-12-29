//! Neighbours among points: the Delaunay triangulation and the shortest tree that connects all
//! points (REQ-044).

use crate::variant::Vec2;

/// Pairs of points that are edges of the Delaunay triangulation, each once with the smaller index
/// first. Fewer than three points are all connected with each other.
pub fn delaunay_edges(points: &[Vec2]) -> Vec<(usize, usize)> {
    let count = points.len();
    if count < 3 {
        return (0..count).flat_map(|a| (a + 1..count).map(move |b| (a, b))).collect();
    }
    let (low, high) = points.iter().fold((points[0], points[0]), |(low, high), p| {
        (Vec2::new(low.x.min(p.x), low.y.min(p.y)), Vec2::new(high.x.max(p.x), high.y.max(p.y)))
    });
    let middle = (low + high) * 0.5;
    let reach = (high.x - low.x).max(high.y - low.y).max(1.0) * 20.0;
    // A triangle around all points; its corners come after them.
    let mut all = points.to_vec();
    all.push(middle + Vec2::new(-reach, -reach));
    all.push(middle + Vec2::new(reach * 2.0, -reach));
    all.push(middle + Vec2::new(-reach, reach * 2.0));
    let mut triangles: Vec<[usize; 3]> = vec![[count, count + 1, count + 2]];
    for (index, point) in points.iter().enumerate() {
        let (bad, good): (Vec<[usize; 3]>, Vec<[usize; 3]>) =
            triangles.into_iter().partition(|t| in_circumcircle(&all, *t, *point));
        triangles = good;
        // The edges of the hole that only one of the removed triangles has.
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for [a, b, c] in &bad {
            for edge in [(*a, *b), (*b, *c), (*c, *a)] {
                let key = (edge.0.min(edge.1), edge.0.max(edge.1));
                if let Some(at) = edges.iter().position(|e| *e == key) {
                    edges.swap_remove(at);
                } else {
                    edges.push(key);
                }
            }
        }
        triangles.extend(edges.into_iter().map(|(a, b)| [a, b, index]));
    }
    let mut edges: Vec<(usize, usize)> = triangles
        .iter()
        .flat_map(|[a, b, c]| [(*a, *b), (*b, *c), (*c, *a)])
        .filter(|(a, b)| *a < count && *b < count)
        .map(|(a, b)| (a.min(b), a.max(b)))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges
}

fn in_circumcircle(points: &[Vec2], [a, b, c]: [usize; 3], p: Vec2) -> bool {
    let (a, b, c) = (points[a] - p, points[b] - p, points[c] - p);
    let determinant = (a.x * a.x + a.y * a.y) * (b.x * c.y - c.x * b.y)
        - (b.x * b.x + b.y * b.y) * (a.x * c.y - c.x * a.y)
        + (c.x * c.x + c.y * c.y) * (a.x * b.y - b.x * a.y);
    // The sign depends on the orientation of the triangle.
    let orientation = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if orientation > 0.0 {
        determinant > 0.0
    } else {
        determinant < 0.0
    }
}

/// The edges of the shortest tree that connects all points, each with the smaller index first.
pub fn spanning_tree(points: &[Vec2]) -> Vec<(usize, usize)> {
    let count = points.len();
    if count == 0 {
        return Vec::new();
    }
    let mut inside = vec![false; count];
    let mut nearest: Vec<(f64, usize)> = vec![(f64::INFINITY, 0); count];
    let mut edges = Vec::with_capacity(count - 1);
    let mut current = 0;
    inside[0] = true;
    for _ in 1..count {
        for other in 0..count {
            let distance = (points[other] - points[current]).length();
            if !inside[other] && distance < nearest[other].0 {
                nearest[other] = (distance, current);
            }
        }
        let next = (0..count)
            .filter(|i| !inside[*i])
            .min_by(|a, b| nearest[*a].0.total_cmp(&nearest[*b].0));
        let Some(next) = next else { break };
        inside[next] = true;
        let from = nearest[next].1;
        edges.push((from.min(next), from.max(next)));
        current = next;
    }
    edges
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(list: &[(f64, f64)]) -> Vec<Vec2> {
        list.iter().map(|(x, y)| Vec2::new(*x, *y)).collect()
    }

    #[test]
    fn a_square_has_five_edges() {
        let square = points(&[(0.0, 0.0), (10.0, 0.0), (10.0, 11.0), (0.0, 11.0)]);
        let edges = delaunay_edges(&square);
        assert_eq!(edges.len(), 5, "{edges:?}");
        assert_eq!(spanning_tree(&square).len(), 3);
    }

    #[test]
    fn points_in_a_row_are_connected_to_their_neighbours() {
        let row = points(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)]);
        let edges = delaunay_edges(&row);
        for pair in [(0, 1), (1, 2), (2, 3)] {
            assert!(edges.contains(&pair), "{edges:?}");
        }
        assert_eq!(spanning_tree(&row), [(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn few_points() {
        assert!(delaunay_edges(&[]).is_empty());
        assert_eq!(delaunay_edges(&points(&[(0.0, 0.0), (1.0, 1.0)])), [(0, 1)]);
        assert!(spanning_tree(&points(&[(0.0, 0.0)])).is_empty());
    }
}
