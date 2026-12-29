//! Parts of a wall between its doors and windows.

use super::Transform;
use crate::variant::Vec2;

/// Wall points this close to the image of a portal are left out.
const CLEARANCE: f64 = 48.0;

/// A portal as an opening in a wall.
#[derive(Debug, Clone, PartialEq)]
pub struct Opening {
    /// Number of the wall point before the portal plus the share of the way to the next one.
    pub distance: f64,
    pub begin: Vec2,
    pub end: Vec2,
    pub transform: Transform,
    /// Size of the image.
    pub size: Vec2,
}

impl Opening {
    fn covers(&self, point: Vec2) -> bool {
        let local = self.transform.invert(point);
        local.x.abs() < self.size.x / 2.0 + CLEARANCE
            && local.y.abs() < self.size.y / 2.0 + CLEARANCE
    }
}

/// Cuts the openings out of a wall. Every returned line is open and has at least two points.
pub fn wall_pieces(points: &[Vec2], closed: bool, openings: &[Opening]) -> Vec<Vec<Vec2>> {
    let mut openings: Vec<&Opening> = openings
        .iter()
        .filter(|o| o.distance >= 0.0 && (o.distance as usize) < points.len())
        .collect();
    openings.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    openings.dedup_by(|a, b| a.distance == b.distance);
    let (Some(first), Some(last)) = (openings.first(), openings.last()) else {
        return vec![points.to_vec()];
    };

    // Points from `from` on, up to the next opening.
    let between = |from: f64, to: f64| {
        let start = (from.ceil() as usize).min(points.len());
        let end = (to.ceil() as usize).clamp(start, points.len());
        points[start..end].iter().copied()
    };
    let rest = f64::INFINITY;
    let mut pieces = Vec::new();
    if closed {
        let mut piece = vec![last.end];
        piece.extend(between(last.distance, rest).skip_while(|p| last.covers(*p)));
        piece.push(points[0]);
        let before = between(f64::MIN_POSITIVE, first.distance);
        piece.extend(before.filter(|p| !first.covers(*p) && !last.covers(*p)));
        piece.push(first.begin);
        pieces.push(piece);
    } else {
        let mut piece = vec![points[0]];
        let before = between(f64::MIN_POSITIVE, first.distance);
        piece.extend(before.filter(|p| !first.covers(*p)));
        piece.push(first.begin);
        pieces.push(piece);
    }
    for pair in openings.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let mut piece = vec![a.end];
        let inside = between(a.distance, b.distance);
        piece.extend(inside.filter(|p| !a.covers(*p) && !b.covers(*p)));
        piece.push(b.begin);
        pieces.push(piece);
    }
    if !closed {
        let mut piece = vec![last.end];
        let end = points[points.len() - 1];
        let after = between(last.distance, (points.len() - 1) as f64);
        piece.extend(after.filter(|p| !last.covers(*p)));
        piece.push(end);
        pieces.push(piece);
    }
    for piece in &mut pieces {
        piece.dedup();
    }
    pieces.retain(|piece| piece.len() > 1);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: [Vec2; 4] = [
        Vec2 { x: 0.0, y: 0.0 },
        Vec2 { x: 1000.0, y: 0.0 },
        Vec2 { x: 1000.0, y: 1000.0 },
        Vec2 { x: 0.0, y: 1000.0 },
    ];

    /// A door of 200 units on the upper side of the square.
    fn door(x: f64) -> Opening {
        let position = Vec2::new(x, 0.0);
        Opening {
            distance: x / 1000.0,
            begin: Vec2::new(x - 100.0, 0.0),
            end: Vec2::new(x + 100.0, 0.0),
            transform: Transform { position, ..Transform::IDENTITY },
            size: Vec2::new(200.0, 32.0),
        }
    }

    #[test]
    fn a_wall_without_openings_stays_whole() {
        assert_eq!(wall_pieces(&SQUARE, true, &[]), [SQUARE.to_vec()]);
    }

    #[test]
    fn a_door_opens_a_closed_wall() {
        let pieces = wall_pieces(&SQUARE, true, &[door(500.0)]);
        let [a, b, c, d] = SQUARE;
        assert_eq!(pieces, [vec![Vec2::new(600.0, 0.0), b, c, d, a, Vec2::new(400.0, 0.0)]]);
    }

    #[test]
    fn doors_divide_an_open_wall() {
        let pieces = wall_pieces(&SQUARE[..2], false, &[door(700.0), door(300.0)]);
        let ends: Vec<_> = pieces.iter().map(|p| (p[0].x, p[p.len() - 1].x)).collect();
        assert_eq!(ends, [(0.0, 200.0), (400.0, 600.0), (800.0, 1000.0)]);
        // Doors side by side leave no wall between them.
        assert_eq!(wall_pieces(&SQUARE[..2], false, &[door(300.0), door(500.0)]).len(), 2);
    }

    #[test]
    fn corners_behind_a_door_are_left_out() {
        let pieces = wall_pieces(&SQUARE, true, &[door(890.0), door(500.0)]);
        assert_eq!(pieces.len(), 2);
        assert!(!pieces.iter().flatten().any(|p| *p == SQUARE[1]));
    }
}
