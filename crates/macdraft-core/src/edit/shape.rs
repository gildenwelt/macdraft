//! Shapes of paths and walls while they are changed (REQ-022). Turning and scaling goes into the
//! points (DEC-033). Doors and windows stay in their wall.

use super::{limited, turn, Motion, SCALES};
use crate::geometry::Transform;
use crate::map::{Element, Level, Path, Place, Placement, Portal, Wall};
use crate::variant::Vec2;

/// Widths of paths in map units.
pub const WIDTHS: std::ops::RangeInclusive<f64> = 1.0..=20_000.0;

/// A change of a single point of a path or wall. Positions are on the map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointChange {
    Move {
        at: usize,
        to: Vec2,
    },
    /// The new point gets the number `at`.
    Insert {
        at: usize,
        to: Vec2,
    },
    Remove {
        at: usize,
    },
}

impl PointChange {
    /// Nothing if it does not fit, or if too few points would be left.
    fn apply(&self, points: &[Vec2], closed: bool) -> Option<Vec<Vec2>> {
        let mut points = points.to_vec();
        match *self {
            Self::Move { at, to } => *points.get_mut(at)? = limited(to)?,
            Self::Insert { at, to } if (1..=points.len()).contains(&at) => {
                points.insert(at, limited(to)?);
            }
            Self::Remove { at } if at < points.len() && points.len() > least(closed) => {
                points.remove(at);
            }
            _ => return None,
        }
        Some(points)
    }
}

/// Fewest points of a line.
pub fn least(closed: bool) -> usize {
    if closed {
        3
    } else {
        2
    }
}

/// The place on a line that is nearest to a point: number of the segment, share of its length,
/// distance.
pub fn nearest(points: &[Vec2], closed: bool, to: Vec2) -> Option<(usize, f64, f64)> {
    nearest_of(points, 0..segments(points, closed), to)
}

pub(super) fn segments(points: &[Vec2], closed: bool) -> usize {
    if closed {
        points.len()
    } else {
        points.len().saturating_sub(1)
    }
}

pub(super) fn segment(points: &[Vec2], number: usize) -> (Vec2, Vec2) {
    (points[number], points[(number + 1) % points.len()])
}

pub(super) fn nearest_of(
    points: &[Vec2],
    numbers: impl IntoIterator<Item = usize>,
    to: Vec2,
) -> Option<(usize, f64, f64)> {
    let found = numbers.into_iter().map(|number| {
        let (a, b) = segment(points, number);
        let along = b - a;
        let share = ((to - a).dot(along) / along.dot(along).max(1e-9)).clamp(0.0, 1.0);
        (number, share, (a + along * share - to).length())
    });
    found.min_by(|a, b| a.2.total_cmp(&b.2))
}

fn transform(placement: &Placement) -> Transform {
    let Placement { position, rotation, scale } = *placement;
    Transform { position, rotation, scale }
}

impl Path {
    /// Its points on the map.
    pub fn map_points(&self) -> Vec<Vec2> {
        let transform = transform(&self.placement);
        self.edit_points.iter().map(|point| transform.apply(*point)).collect()
    }

    fn mapped(&self, position: Vec2, map: impl Fn(Vec2) -> Vec2) -> Option<Self> {
        let mut path = self.clone();
        path.placement.position = limited(position)?;
        let (before, after) = (transform(&self.placement), transform(&path.placement));
        for point in &mut path.edit_points {
            *point = limited(after.invert(map(before.apply(*point))))?;
        }
        Some(path)
    }

    /// Stays as it is if the result would not be usable.
    pub fn moved(&self, motion: &Motion) -> Self {
        let factor = if self.width > 0.0 && motion.factor.is_finite() {
            let (low, high) = (WIDTHS.start().min(self.width), WIDTHS.end().max(self.width));
            (self.width * motion.factor.abs()).clamp(low, high) / self.width
        } else {
            1.0
        };
        let motion = Motion { factor, ..*motion };
        let position = motion.point(self.placement.position);
        let moved = if motion.is_shift() {
            // The points are relative to the position.
            limited(position).map(|position| {
                let placement = Placement { position, ..self.placement.clone() };
                Self { placement, ..self.clone() }
            })
        } else {
            self.mapped(position, |point| motion.point(point))
        };
        let moved = moved.map(|path| Self { width: self.width * factor, ..path });
        moved.unwrap_or_else(|| self.clone())
    }

    pub(super) fn mirrored(&self, line: f64) -> Self {
        let mirror = |p: Vec2| Vec2::new(2.0 * line - p.x, p.y);
        self.mapped(mirror(self.placement.position), mirror).unwrap_or_else(|| self.clone())
    }

    pub fn with_change(&self, change: &PointChange) -> Option<Self> {
        let points = change.apply(&self.map_points(), self.closed)?;
        let transform = transform(&self.placement);
        let known = |point: Vec2| {
            // Others must not change by calculating back and forth.
            let same = self.edit_points.iter().find(|known| transform.apply(**known) == point);
            same.copied().map_or_else(|| limited(transform.invert(point)), Some)
        };
        let edit_points = points.into_iter().map(known).collect::<Option<_>>()?;
        Some(Self { edit_points, ..self.clone() })
    }
}

impl Wall {
    fn mapped(&self, map: impl Fn(Vec2) -> Vec2) -> Option<Self> {
        let mut wall = self.clone();
        for point in &mut wall.points {
            *point = limited(map(*point))?;
        }
        for portal in &mut wall.portals {
            let position = portal.placement.position;
            let after = limited(map(position))?;
            // Far enough away that rounding does not matter.
            let direction = (map(position + portal.direction * 1000.0) - after).normalized();
            portal.placement.position = after;
            portal.point_to(direction);
        }
        Some(wall)
    }

    /// Doors and windows keep their size. Stays as it is if the result would not be usable.
    pub fn moved(&self, motion: &Motion) -> Self {
        let factor = if motion.factor.is_finite() {
            motion.factor.abs().clamp(*SCALES.start(), *SCALES.end())
        } else {
            1.0
        };
        let motion = Motion { factor, ..*motion };
        self.mapped(|point| motion.point(point)).unwrap_or_else(|| self.clone())
    }

    pub(super) fn mirrored(&self, line: f64) -> Self {
        let mut wall =
            self.mapped(|p| Vec2::new(2.0 * line - p.x, p.y)).unwrap_or_else(|| self.clone());
        // What was on one side of the wall is now on the other one.
        for portal in &mut wall.portals {
            portal.placement.rotation = turn(portal.placement.rotation + std::f64::consts::PI);
        }
        wall
    }

    pub fn with_change(&self, change: &PointChange) -> Option<Self> {
        let points = change.apply(&self.points, self.closed)?;
        let (count, last) = (self.points.len(), segments(&points, self.closed).checked_sub(1)?);
        let mut wall = Self { points, ..self.clone() };
        for (portal, before) in wall.portals.iter_mut().zip(&self.portals) {
            let Some((number, share)) = before.anchor(&self.points, self.closed) else { continue };
            match *change {
                PointChange::Move { at, .. } => {
                    if number == at || (number + 1) % count == at {
                        portal.put(&wall.points, number, share);
                    }
                }
                PointChange::Insert { at, .. } => {
                    if number + 1 == at {
                        portal.put_near(&wall.points, [at - 1, at.min(last)]);
                    } else if number >= at {
                        portal.renumber(number + 1, share);
                    }
                }
                PointChange::Remove { at } => {
                    let is_beside = number == at || (number + 1) % count == at;
                    let is_end = !self.closed && (at == 0 || at + 1 == count);
                    if is_beside && is_end {
                        portal.put_near(&wall.points, 0..=last);
                    } else if is_beside {
                        portal.put_near(&wall.points, [at.checked_sub(1).unwrap_or(last)]);
                    } else if number > at {
                        portal.renumber(number - 1, share);
                    }
                }
            }
        }
        Some(wall)
    }

    /// Closes or opens the outline.
    pub(super) fn with_closed(&self, closed: bool) -> Option<Self> {
        if self.points.len() < least(closed) {
            return None;
        }
        let mut wall = Self { closed, ..self.clone() };
        let last = segments(&wall.points, closed).checked_sub(1)?;
        for (portal, before) in wall.portals.iter_mut().zip(&self.portals) {
            let anchor = before.anchor(&self.points, self.closed);
            if anchor.is_some_and(|(number, _)| number > last) {
                portal.put_near(&wall.points, 0..=last);
            }
        }
        Some(wall)
    }
}

impl Portal {
    /// Segment of the wall and share of its length.
    fn anchor(&self, points: &[Vec2], closed: bool) -> Option<(usize, f64)> {
        let (number, share) = (self.wall_distance.floor(), self.wall_distance.fract());
        if number >= 0.0 && (number as usize) < segments(points, closed) {
            return Some((number as usize, share));
        }
        nearest(points, closed, self.placement.position).map(|(number, share, _)| (number, share))
    }

    /// Turns the image as well, which may look to either side.
    fn point_to(&mut self, direction: Vec2) {
        if direction.length() == 0.0 {
            return;
        }
        let angle = self.direction.cross(direction).atan2(self.direction.dot(direction));
        if angle.abs() > 1e-9 {
            self.placement.rotation = turn(self.placement.rotation + angle);
            self.direction = direction;
        }
    }

    fn renumber(&mut self, number: usize, share: f64) {
        self.point_index = number as i32;
        self.wall_distance = number as f64 + share;
    }

    fn put(&mut self, points: &[Vec2], number: usize, share: f64) {
        let (a, b) = segment(points, number);
        self.placement.position = a.lerp(b, share);
        self.point_to((b - a).normalized());
        self.renumber(number, share);
    }

    /// As near as possible to where it is, if possible with the whole opening on one segment.
    fn put_near(&mut self, points: &[Vec2], numbers: impl IntoIterator<Item = usize>) {
        let Some((number, share, _)) = nearest_of(points, numbers, self.placement.position) else {
            return;
        };
        let (a, b) = segment(points, number);
        let edge = self.radius.abs() / (b - a).length().max(1e-9);
        let share = if edge < 0.5 { share.clamp(edge, 1.0 - edge) } else { 0.5 };
        self.put(points, number, share);
    }
}

impl Level {
    /// Moves elements only for the display, with the same result as an edit.
    pub fn show_moved(&mut self, places: &[Place], motion: &Motion) {
        let can_move = |e: Element| {
            places.binary_search(&e.place()).is_ok() && !e.is_fixed() && !e.common().locked
        };
        for path in self.paths.iter_mut().filter(|e| can_move(Element::Path(e))) {
            *path = path.moved(motion);
        }
        for object in self.objects.iter_mut().filter(|e| can_move(Element::Object(e))) {
            object.placement = motion.placement(&object.placement);
        }
        for wall in self.walls.iter_mut().filter(|e| can_move(Element::Wall(e))) {
            *wall = wall.moved(motion);
        }
        for light in self.lights.iter_mut().filter(|e| can_move(Element::Light(e))) {
            *light = light.moved(motion);
        }
        for text in self.texts.iter_mut().filter(|e| can_move(Element::Text(e))) {
            *text = text.moved(motion);
        }
        for pattern in self.patterns.iter_mut().filter(|e| can_move(Element::Pattern(e))) {
            *pattern = pattern.moved(motion);
        }
        for roof in self.roofs.roofs.iter_mut().filter(|e| can_move(Element::Roof(e))) {
            roof.placement = motion.placement(&roof.placement);
        }
    }

    /// Like [`Self::show_moved`] for a single point.
    pub fn show_changed(&mut self, place: Place, change: &PointChange) {
        for path in self.paths.iter_mut().filter(|e| Element::Path(e).place() == place) {
            *path = path.with_change(change).unwrap_or_else(|| path.clone());
        }
        for wall in self.walls.iter_mut().filter(|e| Element::Wall(e).place() == place) {
            *wall = wall.with_change(change).unwrap_or_else(|| wall.clone());
        }
    }
}
