//! Faces and lines of a roof, derived from its ridge.

use crate::map::RoofKind;
use crate::variant::Vec2;

#[derive(Debug, Clone, PartialEq)]
pub struct RoofFace {
    pub outline: Vec<Vec2>,
    /// Horizontal direction from the ridge to the eave.
    pub downhill: Vec2,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RoofShape {
    /// In drawing order.
    pub faces: Vec<RoofFace>,
    pub ridge: Vec<Vec2>,
    pub eave: Vec<Vec2>,
    pub eave_closed: bool,
    /// Lines around the triangular ends of a hip roof.
    pub hips: Vec<[Vec2; 3]>,
}

/// Builds a roof along the line `points`, with `width` from the ridge to the eave.
pub fn roof_shape(points: &[Vec2], width: f64, kind: RoofKind) -> Option<RoofShape> {
    let mut line = points.to_vec();
    line.dedup();
    let [first, .., last] = line[..] else { return None };
    let count = line.len() - 1;
    let direction = |i: usize| (line[i + 1] - line[i]).normalized();
    let is_hip = kind == RoofKind::Hip;

    // Eave points on one side, one per ridge point. -1 is the left side, 1 the right one.
    let eave = |side: f64| -> Vec<Vec2> {
        let out = |i: usize| direction(i).left() * (-side * width);
        let mut eave = vec![first + out(0)];
        for i in 1..count {
            let (a, b) = (direction(i - 1), direction(i));
            let start = line[i - 1] + out(i - 1);
            let meeting = intersection(start, a, line[i + 1] + out(i), b);
            eave.push(meeting.unwrap_or(line[i] + out(i - 1)));
        }
        let mut end = last + out(count - 1);
        if kind == RoofKind::Dormer {
            end = end - direction(count - 1) * width;
        }
        eave.push(end);
        eave
    };
    let (left, right) = (eave(-1.0), eave(1.0));

    let mut shape = RoofShape {
        ridge: if is_hip { shortened(&line, width) } else { line.clone() },
        eave_closed: kind != RoofKind::Dormer,
        ..RoofShape::default()
    };
    for i in 0..count {
        for (side, downhill) in [(&left, direction(i).left()), (&right, direction(i).left() * -1.0)]
        {
            let outline = vec![line[i], line[i + 1], side[i + 1], side[i]];
            shape.faces.push(RoofFace { outline, downhill });
        }
    }
    if is_hip {
        let start = [left[0], shape.ridge[0], right[0]];
        let end = [right[count], shape.ridge[shape.ridge.len() - 1], left[count]];
        for (hip, downhill) in [(start, direction(0) * -1.0), (end, direction(count - 1))] {
            shape.faces.push(RoofFace { outline: hip.to_vec(), downhill });
            shape.hips.push(hip);
        }
    }
    // Around the roof: back along the left side, then forth along the right one.
    shape.eave = left.iter().rev().copied().collect();
    shape.eave.extend((kind == RoofKind::Dormer).then_some(first));
    shape.eave.extend(right);
    Some(shape)
}

fn intersection(a: Vec2, along_a: Vec2, b: Vec2, along_b: Vec2) -> Option<Vec2> {
    let cross = along_a.cross(along_b);
    (cross.abs() > 1e-6).then(|| a + along_a * ((b - a).cross(along_b) / cross))
}

/// Cuts `width` off both ends. If nothing would remain, the ridge is the middle of the line.
fn shortened(line: &[Vec2], width: f64) -> Vec<Vec2> {
    let total: f64 = line.windows(2).map(|s| (s[1] - s[0]).length()).sum();
    if let [a, b] = *line {
        // Short roofs of two points have crossing ends.
        let cut = (b - a).normalized() * width;
        return vec![a + cut, b - cut];
    }
    let cut = width.min(total / 2.0);
    let mut result = Vec::new();
    let mut passed = 0.0;
    for segment in line.windows(2) {
        let length = (segment[1] - segment[0]).length();
        let at = |distance: f64| segment[0].lerp(segment[1], (distance - passed) / length);
        let end = passed + length;
        if result.is_empty() && end >= cut {
            result.push(at(cut));
        }
        if !result.is_empty() {
            if end >= total - cut {
                result.push(at(total - cut));
                break;
            }
            result.push(segment[1]);
        }
        passed = end;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f64, f64)]) -> Vec<Vec2> {
        points.iter().map(|(x, y)| Vec2::new(*x, *y)).collect()
    }

    #[test]
    fn a_gable_roof_has_two_sides() {
        let roof = roof_shape(&line(&[(0.0, 0.0), (10.0, 0.0)]), 3.0, RoofKind::Gable).unwrap();
        assert_eq!((roof.faces.len(), roof.hips.len(), roof.eave_closed), (2, 0, true));
        assert_eq!(roof.eave, line(&[(10.0, -3.0), (0.0, -3.0), (0.0, 3.0), (10.0, 3.0)]));
        assert_eq!(roof.faces[0].downhill, Vec2::new(0.0, -1.0));
    }

    #[test]
    fn a_hip_roof_has_a_shorter_ridge() {
        let points = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let roof = roof_shape(&points, 3.0, RoofKind::Hip).unwrap();
        assert_eq!(roof.ridge, line(&[(3.0, 0.0), (7.0, 0.0)]));
        assert_eq!((roof.faces.len(), roof.hips.len()), (4, 2));
        let points = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        let roof = roof_shape(&points, 3.0, RoofKind::Hip).unwrap();
        assert_eq!(roof.ridge, line(&[(3.0, 0.0), (10.0, 0.0), (10.0, 7.0)]));
    }

    #[test]
    fn a_dormer_is_open_at_one_end() {
        let points = line(&[(0.0, 0.0), (10.0, 0.0)]);
        let roof = roof_shape(&points, 3.0, RoofKind::Dormer).unwrap();
        assert!(!roof.eave_closed);
        assert_eq!(
            roof.eave,
            line(&[(7.0, -3.0), (0.0, -3.0), (0.0, 0.0), (0.0, 3.0), (7.0, 3.0)])
        );
    }

    #[test]
    fn sides_meet_at_bends() {
        let points = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
        let roof = roof_shape(&points, 3.0, RoofKind::Gable).unwrap();
        assert!(roof.eave.contains(&Vec2::new(13.0, -3.0)));
        assert!(roof.eave.contains(&Vec2::new(7.0, 3.0)));
        assert!(roof_shape(&points[..1], 3.0, RoofKind::Gable).is_none());
    }
}
