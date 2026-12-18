//! Doors, windows and openings in walls (REQ-024). They are part of their wall, so every change
//! replaces the wall in the file.

use std::f64::consts::PI;

use serde_json::{Map, Value};

use super::shape::{nearest_of, segment, segments};
use super::{list_packs, number, turn, vector, Change, Counter, Edit, Editor};
use crate::library::Library;
use crate::map::{Level, List, Place, Placement, Portal, PortalPlace, Wall, WallKind};
use crate::texture::TextureRef;
use crate::variant::{self, Vec2};

/// Half widths of openings in map units.
pub const RADII: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;
/// Within this distance doors snap to a point of the wall where it goes on straight.
const SNAP: f64 = 16.0;
/// Two segments whose directions differ less go on straight (10 degrees).
const STRAIGHT: f64 = 0.9848;
/// What the original writes for a portal without an image.
pub const NO_TEXTURE: &str = "res://textures/ui/null.png";

/// A place on a wall where a door fits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// Place of the wall in the list of walls.
    pub wall: usize,
    /// Segment of the wall and share of its length.
    pub number: usize,
    pub share: f64,
    pub position: Vec2,
    /// Along the wall.
    pub direction: Vec2,
}

/// A door, window or opening that does not exist yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NewPortal {
    /// Nothing for an opening.
    pub texture: Option<TextureRef>,
    /// Half the width of the opening.
    pub radius: f64,
    /// Blocks light.
    pub closed: bool,
    /// The image looks to the other side.
    pub flip: bool,
}

/// A single value of a door.
#[derive(Debug, Clone, PartialEq)]
pub enum PortalProperty {
    Closed(bool),
    Flip(bool),
    /// Half the width; for openings only.
    Radius(f64),
    /// Another image, with half its width.
    Texture {
        texture: TextureRef,
        radius: f64,
    },
}

impl Portal {
    /// Whether the image looks to the other side than the wall runs.
    pub fn is_flipped(&self) -> bool {
        let angle = self.direction.y.atan2(self.direction.x);
        (self.placement.rotation - angle).cos() < 0.0
    }

    /// Whether it is only an opening.
    pub fn is_opening(&self) -> bool {
        self.texture.as_ref().is_none_or(TextureRef::is_null)
    }
}

fn can_hold_doors(wall: &Wall) -> bool {
    wall.kind != WallKind::Cave && !wall.common.locked && wall.common.node_id.is_some()
}

/// Points where the wall bends, so that no door may be there.
fn bends(wall: &Wall) -> impl Iterator<Item = (Vec2, bool)> + '_ {
    let count = wall.points.len();
    let inner = if wall.closed { 0..count } else { 1..count.saturating_sub(1) };
    inner.map(move |at| {
        let point = wall.points[at];
        let before = (point - wall.points[(at + count - 1) % count]).normalized();
        let after = (wall.points[(at + 1) % count] - point).normalized();
        (point, before.dot(after) > STRAIGHT)
    })
}

/// The place on a wall within `reach` of a position where a door with this half width fits.
/// `except` is a door that is not in the way, because it is the one being moved.
pub fn spot(
    level: &Level,
    position: Vec2,
    reach: f64,
    radius: f64,
    snap: bool,
    except: Option<PortalPlace>,
) -> Option<Spot> {
    if !(position.x.is_finite() && position.y.is_finite() && radius.is_finite()) {
        return None;
    }
    let walls = level.walls.iter().filter(|wall| can_hold_doors(wall) && wall.points.len() >= 2);
    let mut best: Option<(Spot, f64)> = None;
    for wall in walls {
        let count = wall.points.len();
        if snap {
            for (at, _) in wall.points.iter().enumerate().filter(|(at, point)| {
                let is_inner = wall.closed || (*at > 0 && at + 1 < count);
                is_inner && (**point - position).length() < SNAP
            }) {
                let (before, after) =
                    (wall.points[(at + count - 1) % count], wall.points[(at + 1) % count]);
                let is_straight = (wall.points[at] - before)
                    .normalized()
                    .dot((after - wall.points[at]).normalized())
                    > STRAIGHT;
                if is_straight {
                    let direction = (after - before).normalized();
                    let found = Spot {
                        wall: wall.at,
                        number: at,
                        share: 0.0,
                        position: wall.points[at],
                        direction,
                    };
                    if fits(wall, &found, radius, except) {
                        return Some(found);
                    }
                }
            }
        }
        let Some((number, share, distance)) =
            nearest_of(&wall.points, 0..segments(&wall.points, wall.closed), position)
        else {
            continue;
        };
        if distance > reach || best.is_some_and(|(_, known)| known <= distance) {
            continue;
        }
        // The end of a segment is the start of the next one, which gives the direction.
        let (number, share) = if share >= 1.0 && number + 1 < segments(&wall.points, wall.closed) {
            (number + 1, 0.0)
        } else {
            (number, share)
        };
        let (a, b) = segment(&wall.points, number);
        if (b - a).length() < 1e-9 {
            continue;
        }
        let found = Spot {
            wall: wall.at,
            number,
            share,
            position: a.lerp(b, share),
            direction: (b - a).normalized(),
        };
        if fits(wall, &found, radius, except) {
            best = Some((found, distance));
        }
    }
    best.map(|(spot, _)| spot)
}

/// No bend or open end of the wall within the opening, and no other door overlapping it.
fn fits(wall: &Wall, spot: &Spot, radius: f64, except: Option<PortalPlace>) -> bool {
    let is_bend_near = bends(wall)
        .any(|(point, is_straight)| !is_straight && (point - spot.position).length() < radius);
    let ends = match (wall.closed, wall.points.first(), wall.points.last()) {
        (false, Some(first), Some(last)) => vec![*first, *last],
        _ => Vec::new(),
    };
    let is_end_near = ends.iter().any(|end| (*end - spot.position).length() < radius);
    let is_other_near = wall.portals.iter().any(|portal| {
        let is_except = except == Some(PortalPlace { wall: wall.at, at: portal.at });
        !is_except
            && (portal.placement.position - spot.position).length()
                < radius + portal.radius.abs() - 1e-6
    });
    !is_bend_near && !is_end_near && !is_other_near
}

/// The id of the wall as a portal names it. Old formats use a plain number.
fn wall_id(format: i32, id: i32) -> Value {
    if format < 3 {
        id.into()
    } else {
        variant::id_to_text(id).into()
    }
}

/// Writes the place of a door on its wall.
fn put(fields: &mut Map<String, Value>, spot: &Spot, flip: bool) {
    let angle = spot.direction.y.atan2(spot.direction.x);
    let rotation = if flip { turn(angle + PI) } else { turn(angle) };
    let mut set = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
    set("position", vector(spot.position));
    set("rotation", number(rotation));
    set("direction", vector(spot.direction));
    set("point_index", (spot.number as i32).into());
    set("wall_distance", number(spot.number as f64 + spot.share));
}

impl Spot {
    /// The door as it would be at this spot, for the display.
    pub fn show(&self, portal: &NewPortal, opacity: f64) -> Portal {
        let angle = self.direction.y.atan2(self.direction.x);
        Portal {
            at: usize::MAX,
            common: Default::default(),
            placement: Placement {
                position: self.position,
                rotation: if portal.flip { turn(angle + PI) } else { turn(angle) },
                scale: Vec2::new(1.0, 1.0),
            },
            direction: self.direction,
            texture: portal.texture.clone(),
            radius: portal.radius.clamp(*RADII.start(), *RADII.end()),
            point_index: self.number as i32,
            wall_id: None,
            wall_distance: self.number as f64 + self.share,
            closed: portal.closed,
            opacity,
        }
    }
}

impl Level {
    /// Shows a door at the spot it is being moved to, with the same result as the edit.
    pub fn show_portal_moved(&mut self, place: PortalPlace, spot: &Spot) {
        let Some((_, portal)) = self.portal(place) else { return };
        let new = NewPortal {
            texture: portal.texture.clone(),
            radius: portal.radius.abs(),
            closed: portal.closed,
            flip: portal.is_flipped(),
        };
        let mut moved = spot.show(&new, 1.0);
        moved.radius = portal.radius;
        let Some(from) = self.walls.iter_mut().find(|wall| wall.at == place.wall) else { return };
        from.portals.retain(|portal| portal.at != place.at);
        if let Some(to) = self.walls.iter_mut().find(|wall| wall.at == spot.wall) {
            to.portals.push(moved);
        }
    }

    /// Shows a door that does not exist yet.
    pub fn show_new_portal(&mut self, spot: &Spot, portal: &NewPortal, opacity: f64) {
        if let Some(wall) = self.walls.iter_mut().find(|wall| wall.at == spot.wall) {
            wall.portals.push(spot.show(portal, opacity));
        }
    }
}

impl Editor<'_> {
    fn wall_value(&self, at: usize) -> Option<&Value> {
        self.list(List::Walls).get(at)
    }

    /// Replaces a wall by a changed copy of it.
    fn change_wall(
        &self,
        at: usize,
        change: impl FnOnce(&mut Vec<Value>) -> Option<()>,
    ) -> Option<Change> {
        let before = self.wall_value(at)?;
        let mut after = before.clone();
        let fields = after.as_object_mut()?;
        if !matches!(fields.get("portals"), Some(Value::Array(_))) {
            fields.insert("portals".into(), Value::Array(Vec::new()));
        }
        change(fields.get_mut("portals")?.as_array_mut()?)?;
        (after != *before).then(|| Change::Element {
            level: self.level.index,
            place: Place::new(List::Walls, at),
            before: Some(before.clone()),
            after: Some(after),
        })
    }

    /// Adds a door at a spot of a wall, and its pack to the list of the map. Returns its place as
    /// well.
    pub fn insert_portal(
        &self,
        library: &Library,
        portal: &NewPortal,
        spot: &Spot,
    ) -> (Edit, Option<PortalPlace>) {
        self.inserted_portal(library, portal, spot).unwrap_or_default()
    }

    fn inserted_portal(
        &self,
        library: &Library,
        portal: &NewPortal,
        spot: &Spot,
    ) -> Option<(Edit, Option<PortalPlace>)> {
        let wall = self.level.wall(spot.wall).filter(|wall| can_hold_doors(wall))?;
        let radius =
            Some(portal.radius).filter(|r| r.is_finite())?.clamp(*RADII.start(), *RADII.end());
        let is_finite = spot.position.x.is_finite() && spot.position.y.is_finite();
        if !is_finite || !fits(wall, spot, radius, None) {
            return None;
        }
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let id = ids.next()?;
        let texture = portal.texture.clone().unwrap_or_else(|| TextureRef::new(NO_TEXTURE));
        let mut fields = Map::new();
        put(&mut fields, spot, portal.flip);
        // In the order of the original.
        let mut set = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        set("scale", vector(Vec2::new(1.0, 1.0)));
        set("texture", texture.path().into());
        set("radius", number(radius));
        set("wall_id", wall_id(self.map.world.format, wall.common.node_id?));
        set("closed", portal.closed.into());
        set("node_id", id);
        let order = [
            "position",
            "rotation",
            "scale",
            "direction",
            "texture",
            "radius",
            "point_index",
            "wall_id",
            "wall_distance",
            "closed",
            "node_id",
        ];
        let fields: Map<String, Value> = order
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), fields.get(*key)?.clone())))
            .collect();
        let mut at = 0;
        let change = self.change_wall(spot.wall, |list| {
            at = list.len();
            list.push(Value::Object(fields));
            Some(())
        })?;
        let mut changes = vec![change];
        changes.extend(ids.change());
        changes.extend(list_packs(self.map, library, portal.texture.iter()));
        Some((Edit { changes }, Some(PortalPlace { wall: spot.wall, at })))
    }

    /// Puts a door at another spot, on its own wall or on another one. Returns its new place as
    /// well.
    pub fn move_portal(&self, place: PortalPlace, spot: &Spot) -> (Edit, Option<PortalPlace>) {
        self.moved_portal(place, spot).unwrap_or_default()
    }

    fn moved_portal(&self, place: PortalPlace, spot: &Spot) -> Option<(Edit, Option<PortalPlace>)> {
        let (from, portal) = self.level.portal(place)?;
        let to = self.level.wall(spot.wall).filter(|wall| can_hold_doors(wall))?;
        if !can_hold_doors(from) || !fits(to, spot, portal.radius.abs(), Some(place)) {
            return None;
        }
        let flip = portal.is_flipped();
        if from.at == to.at {
            let change = self.change_wall(from.at, |list| {
                put(list.get_mut(place.at)?.as_object_mut()?, spot, flip);
                Some(())
            })?;
            return Some((Edit { changes: vec![change] }, Some(place)));
        }
        let mut value = self.wall_value(from.at)?.get("portals")?.get(place.at)?.clone();
        let fields = value.as_object_mut()?;
        put(fields, spot, flip);
        if fields.contains_key("wall_id") {
            fields.insert("wall_id".into(), wall_id(self.map.world.format, to.common.node_id?));
        }
        let removal = self.change_wall(from.at, |list| {
            (place.at < list.len()).then(|| _ = list.remove(place.at))
        })?;
        let mut at = 0;
        let insertion = self.change_wall(to.at, |list| {
            at = list.len();
            list.push(value);
            Some(())
        })?;
        Some((Edit { changes: vec![removal, insertion] }, Some(PortalPlace { wall: to.at, at })))
    }

    pub fn delete_portal(&self, place: PortalPlace) -> Edit {
        let wall =
            self.level.portal(place).map(|(wall, _)| wall).filter(|wall| can_hold_doors(wall));
        let change = wall.and_then(|_| {
            self.change_wall(place.wall, |list| {
                (place.at < list.len()).then(|| _ = list.remove(place.at))
            })
        });
        Edit { changes: change.into_iter().collect() }
    }

    pub fn set_portal(
        &self,
        library: &Library,
        place: PortalPlace,
        property: &PortalProperty,
    ) -> Edit {
        let Some((wall, portal)) =
            self.level.portal(place).filter(|(wall, _)| can_hold_doors(wall))
        else {
            return Edit::default();
        };
        let here = Spot {
            wall: wall.at,
            number: 0,
            share: 0.0,
            position: portal.placement.position,
            direction: portal.direction,
        };
        let radius = match property {
            PortalProperty::Radius(radius) if portal.is_opening() => Some(*radius),
            PortalProperty::Texture { radius, .. } => Some(*radius),
            PortalProperty::Radius(_) => return Edit::default(),
            _ => None,
        };
        let radius = match radius {
            Some(radius) if radius.is_finite() => {
                let radius = radius.clamp(*RADII.start(), *RADII.end());
                if !fits(wall, &here, radius, Some(place)) {
                    return Edit::default();
                }
                Some(radius)
            }
            Some(_) => return Edit::default(),
            None => None,
        };
        let change = self.change_wall(wall.at, |list| {
            let fields = list.get_mut(place.at)?.as_object_mut()?;
            match property {
                PortalProperty::Closed(closed) => {
                    _ = fields.insert("closed".into(), (*closed).into())
                }
                PortalProperty::Flip(flip) if *flip != portal.is_flipped() => {
                    let rotation = turn(portal.placement.rotation + PI);
                    fields.insert("rotation".into(), number(rotation));
                }
                PortalProperty::Flip(_) => {}
                PortalProperty::Radius(_) => {}
                PortalProperty::Texture { texture, .. } => {
                    fields.insert("texture".into(), texture.path().into());
                }
            }
            if let Some(radius) = radius {
                if number(radius) != number(portal.radius) {
                    fields.insert("radius".into(), number(radius));
                }
            }
            Some(())
        });
        let mut changes: Vec<Change> = change.into_iter().collect();
        if let (false, PortalProperty::Texture { texture, .. }) = (changes.is_empty(), property) {
            changes.extend(list_packs(self.map, library, [texture]));
        }
        Edit { changes }
    }
}
