//! Textured strips along a line, used for paths, walls and the lines of roofs.

use crate::map::Joint;
use crate::variant::Vec2;

/// Longest allowed tip of a sharp corner, in half widths.
const SHARP_LIMIT: f64 = 2.0;
/// Angle covered by one triangle of a round corner.
const ROUND_STEP: f64 = std::f64::consts::PI / 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripVertex {
    pub position: Vec2,
    /// Distance from the start, measured along the line. Points beside the line count from their
    /// foot on it, so that the texture is not distorted at corners.
    pub along: f64,
    /// 0 on the left side, 1 on the right side.
    pub across: f64,
    /// Width of the strip at this place, as a share of its largest width.
    pub taper: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strip {
    pub vertices: Vec<StripVertex>,
    /// Three per triangle.
    pub indices: Vec<u32>,
    pub length: f64,
}

/// A point on the side of the strip, and how far it lies before or behind the corner.
type End = (Vec2, f64);

/// One corner of the line: where the sides of the segments before and after it end.
struct Corner {
    /// Left and right end of the segment before.
    before: [End; 2],
    /// Left and right start of the segment after.
    after: [End; 2],
    /// Points that fill the gap on the outer side, and the point they are connected to.
    fill: Vec<Vec2>,
    hub: End,
    half: f64,
    /// Position of the hub and of the outer side across the strip.
    across: [f64; 2],
}

/// Builds a strip. `widths` has one value per point.
pub fn strip(points: &[Vec2], widths: &[f64], closed: bool, joint: Joint) -> Strip {
    let mut line: Vec<(Vec2, f64)> = Vec::with_capacity(points.len() + 1);
    for (point, width) in points.iter().zip(widths) {
        if line.last().is_none_or(|(last, _)| last != point) {
            line.push((*point, width / 2.0));
        }
    }
    if closed && line.len() > 1 && line[0].0 == line[line.len() - 1].0 {
        line.pop();
    }
    let mut out = Strip::default();
    if line.len() < 2 {
        return out;
    }
    let closed = closed && line.len() > 2;
    let count = if closed { line.len() } else { line.len() - 1 };
    let at = |i: usize| line[i % line.len()];
    let direction = |i: usize| (at(i + 1).0 - at(i).0).normalized();
    let length = |i: usize| (at(i + 1).0 - at(i).0).length();

    let cap = |i: usize, segment: usize| {
        let (point, half) = at(i);
        let side = direction(segment).left() * half;
        [(point + side, 0.0), (point - side, 0.0)]
    };
    let corner = |i: usize, before: usize| {
        let room = length(before).min(length(i));
        corner(at(i), direction(before), direction(i), room, joint)
    };
    let widest = line.iter().map(|(_, half)| *half).fold(0.0, f64::max);
    let taper = |half: f64| if widest > 0.0 { half / widest } else { 1.0 };
    let first = closed.then(|| corner(0, count - 1));
    let mut start = first.as_ref().map_or_else(|| cap(0, 0), |c| c.after);
    for i in 0..count {
        let along = out.length;
        out.length += length(i);
        let is_last = i + 1 == count;
        let own = (!is_last).then(|| corner(i + 1, i));
        let next = own.as_ref().or(first.as_ref());
        let end = next.map_or_else(|| cap(i + 1, i), |c| c.before);
        out.quad((start, taper(at(i).1)), along, (end, taper(at(i + 1).1)));
        if let Some(next) = next {
            out.fan(next, taper(next.half));
            start = next.after;
        }
    }
    out
}

fn corner(
    (point, half): (Vec2, f64),
    before: Vec2,
    after: Vec2,
    room: f64,
    joint: Joint,
) -> Corner {
    // 0 if the left side is the inner one.
    let inner = usize::from(before.cross(after) > 0.0);
    let sign = if inner == 0 { 1.0 } else { -1.0 };
    let sides = |direction: Vec2| {
        let side = direction.left() * half;
        [(point + side, 0.0), (point - side, 0.0)]
    };
    let mut result = Corner {
        before: sides(before),
        after: sides(after),
        fill: Vec::new(),
        hub: (point, 0.0),
        half,
        across: [0.5, 1.0 - inner as f64],
    };
    let middle = (before.left() + after.left()).normalized();
    let cos = middle.dot(before.left());
    if cos > 1.0 - 1e-9 {
        return result;
    }
    let reach = half / cos.max(1e-6);
    let offset = (reach * reach - half * half).max(0.0).sqrt();
    // The inner sides meet only if both segments are long enough.
    if offset <= room {
        let meeting = point + middle * (sign * reach);
        result.before[inner] = (meeting, -offset);
        result.after[inner] = (meeting, offset);
        result.hub = (meeting, -offset);
        result.across[0] = inner as f64;
    }
    let outer = 1 - inner;
    let (from, to) = (result.before[outer].0, result.after[outer].0);
    match joint {
        Joint::Sharp if reach <= SHARP_LIMIT * half => {
            let tip = point - middle * (sign * reach);
            result.before[outer] = (tip, offset);
            result.after[outer] = (tip, -offset);
        }
        Joint::Round => {
            let angle = before.cross(after).atan2(before.dot(after));
            let steps = (angle.abs() / ROUND_STEP).ceil().max(1.0) as usize;
            let turn = |i| point + (from - point).rotated(angle * i as f64 / steps as f64);
            result.fill = (0..steps).map(turn).chain([to]).collect();
        }
        _ => result.fill = vec![from, to],
    }
    result
}

impl Strip {
    fn push(&mut self, position: Vec2, along: f64, across: f64, taper: f64) -> u32 {
        self.vertices.push(StripVertex { position, along, across, taper });
        (self.vertices.len() - 1) as u32
    }

    fn quad(&mut self, (start, first): ([End; 2], f64), along: f64, (end, last): ([End; 2], f64)) {
        let a = self.push(start[0].0, along + start[0].1, 0.0, first);
        let b = self.push(start[1].0, along + start[1].1, 1.0, first);
        let c = self.push(end[0].0, self.length + end[0].1, 0.0, last);
        let d = self.push(end[1].0, self.length + end[1].1, 1.0, last);
        self.indices.extend([a, c, b, b, c, d]);
    }

    fn fan(&mut self, corner: &Corner, taper: f64) {
        if corner.fill.len() < 2 {
            return;
        }
        let [hub, outer] = corner.across;
        let hub = self.push(corner.hub.0, self.length + corner.hub.1, hub, taper);
        let mut last = self.push(corner.fill[0], self.length, outer, taper);
        for point in &corner.fill[1..] {
            let next = self.push(*point, self.length, outer, taper);
            self.indices.extend([hub, last, next]);
            last = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(points: &[(f64, f64)], closed: bool, joint: Joint) -> Strip {
        let points: Vec<Vec2> = points.iter().map(|(x, y)| Vec2::new(*x, *y)).collect();
        strip(&points, &vec![10.0; points.len()], closed, joint)
    }

    fn area(strip: &Strip) -> f64 {
        let at = |i: u32| strip.vertices[i as usize].position;
        let triangles = strip.indices.chunks(3);
        triangles.map(|t| ((at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])) / 2.0).abs()).sum()
    }

    #[test]
    fn a_straight_line_is_one_rectangle() {
        let strip = build(&[(0.0, 0.0), (100.0, 0.0)], false, Joint::Bevel);
        assert_eq!((strip.vertices.len(), strip.length), (4, 100.0));
        let first = strip.vertices[0];
        assert_eq!((first.position, first.across), (Vec2::new(0.0, -5.0), 0.0));
    }

    #[test]
    fn tapered_ends_are_known() {
        let points = [0.0, 10.0, 20.0, 30.0].map(|x| Vec2::new(x, x * x / 50.0));
        let tapers = |widths: &[f64]| {
            let strip = strip(&points, widths, false, Joint::Bevel);
            let vertices = strip.vertices.iter().map(|v| v.taper);
            vertices.collect::<Vec<_>>()
        };
        assert!(tapers(&[8.0; 4]).iter().all(|taper| *taper == 1.0));
        assert!(tapers(&[0.0; 4]).iter().all(|taper| *taper == 1.0));
        let tapers = tapers(&[0.0, 4.0, 8.0, 8.0]);
        assert_eq!((tapers[0], tapers[2], tapers[tapers.len() - 1]), (0.0, 0.5, 1.0));
    }

    #[test]
    fn corners_are_filled_without_overlap() {
        let points = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)];
        // Both legs with a full corner square, of which a bevel lacks half of the outer quarter.
        assert!((area(&build(&points, false, Joint::Bevel)) - 1987.5).abs() < 1e-6);
        let round = area(&build(&points, false, Joint::Round));
        assert!((1990.0..2000.0).contains(&round), "{round}");
        let points = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
        assert!((area(&build(&points, true, Joint::Bevel)) - 3950.0).abs() < 1e-6);
    }

    #[test]
    fn the_texture_is_not_distorted_at_corners() {
        let strip = build(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], false, Joint::Sharp);
        // First segment along x, second along y: position and distance must agree.
        for vertex in &strip.vertices[..4] {
            assert!((vertex.along - vertex.position.x).abs() < 1e-9);
        }
        for vertex in &strip.vertices[4..] {
            assert!((vertex.along - vertex.position.y - 100.0).abs() < 1e-9);
        }
    }

    #[test]
    fn a_sharp_corner_has_a_tip() {
        let strip = build(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], false, Joint::Sharp);
        let tip = Vec2::new(105.0, -5.0);
        assert!(strip.vertices.iter().any(|v| (v.position - tip).length() < 1e-9));
    }

    #[test]
    fn difficult_lines_are_harmless() {
        assert_eq!(build(&[(1.0, 1.0), (1.0, 1.0)], true, Joint::Sharp), Strip::default());
        for joint in [Joint::Sharp, Joint::Bevel, Joint::Round] {
            let back = build(&[(0.0, 0.0), (9.0, 0.0), (0.0, 0.0), (0.0, 1.0)], true, joint);
            let finite = |v: &StripVertex| v.position.x.is_finite() && v.position.length() < 100.0;
            assert!(back.vertices.iter().all(finite));
        }
    }
}
