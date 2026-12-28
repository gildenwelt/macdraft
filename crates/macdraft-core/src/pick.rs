//! Finds elements below the pointer (REQ-018, REQ-022, REQ-024, REQ-027, REQ-028, REQ-030).

use crate::edit::{pattern_contains, pattern_outline, roof_contains, roof_outline};
use crate::geometry;
use crate::map::{
    Element, Level, List, Object, Path, Place, Portal, PortalPlace, Text, Wall, WallKind,
};
use crate::scene::{self, Assets};
use crate::variant::Vec2;

/// Radius of the mark in the middle of a light, by which it is chosen.
pub const LIGHT_MARK: f64 = 40.0;

/// Elements that can be chosen.
pub fn choosable(level: &Level) -> impl DoubleEndedIterator<Item = Element<'_>> {
    level.elements().filter(|element| {
        let is_visible = match element {
            // Without a texture walls show a placeholder.
            Element::Wall(wall) => wall.texture.is_some(),
            // Without one a light is soft, and a pattern has a plain colour.
            Element::Light(_) | Element::Text(_) | Element::Pattern(_) => true,
            _ => element.texture().is_some_and(|texture| !texture.is_null()),
        };
        is_visible && !element.common().locked
    })
}

/// Lines that show the shape of an element, and whether they are closed.
pub fn outline(element: Element, assets: &dyn Assets) -> (Vec<Vec2>, bool) {
    match element {
        Element::Path(path) => (path_line(path), path.closed),
        Element::Object(object) => (corners(object, assets).to_vec(), true),
        Element::Wall(wall) => (wall.points.clone(), wall.closed),
        Element::Light(light) => (circle(light.position, LIGHT_MARK), true),
        Element::Text(text) => (text_corners(text, assets).to_vec(), true),
        Element::Pattern(pattern) => (pattern_outline(pattern), true),
        Element::Roof(roof) => (roof_outline(roof), true),
    }
}

/// Corners of the field of a text, clockwise from the upper left one.
pub fn text_corners(text: &Text, assets: &dyn Assets) -> [Vec2; 4] {
    let shape = assets.text(&text.font_name, &text.text);
    let (at, size) = scene::text_frame(text, &shape);
    [at, at + Vec2::new(size.x, 0.0), at + size, at + Vec2::new(0.0, size.y)]
}

/// A circle as a polygon.
pub fn circle(middle: Vec2, radius: f64) -> Vec<Vec2> {
    let steps = 24;
    (0..steps)
        .map(|i| {
            let angle = std::f64::consts::TAU * f64::from(i) / f64::from(steps);
            middle + Vec2::new(angle.cos(), angle.sin()) * radius
        })
        .collect()
}

/// Upper left and lower right corner of the area of an element.
pub fn bounds(element: Element, assets: &dyn Assets) -> Option<(Vec2, Vec2)> {
    let reach = match element {
        Element::Path(path) => path.width / 2.0,
        Element::Object(_) | Element::Text(_) | Element::Pattern(_) | Element::Roof(_) => 0.0,
        // The frame of a light shows its range.
        Element::Light(light) => (light.range * scene::CELL - LIGHT_MARK).max(0.0),
        Element::Wall(wall) => wall_height(wall, assets) / 2.0,
    };
    let reach = Vec2::new(reach, reach);
    let points = outline(element, assets).0.into_iter().map(|p| (p - reach, p + reach));
    points.reduce(|(low, high), (a, b)| {
        let low = Vec2::new(low.x.min(a.x), low.y.min(a.y));
        (low, Vec2::new(high.x.max(b.x), high.y.max(b.y)))
    })
}

/// The middle of a path as it is drawn.
fn path_line(path: &Path) -> Vec<Vec2> {
    geometry::smooth(&path.map_points(), path.smoothness, path.closed)
}

fn wall_height(wall: &Wall, assets: &dyn Assets) -> f64 {
    let size = wall.texture.as_ref().and_then(|texture| assets.size(texture));
    size.map_or(scene::MISSING_STRIP.y, |(_, height)| f64::from(height))
}

/// Corners of the image of an object, clockwise from the upper left one of the image.
pub fn corners(object: &Object, assets: &dyn Assets) -> [Vec2; 4] {
    let transform = scene::object_transform(object);
    let half = size(object, assets) * 0.5;
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| transform.apply(Vec2::new(half.x * x, half.y * y)))
}

fn size(object: &Object, assets: &dyn Assets) -> Vec2 {
    let size = object.texture.as_ref().and_then(|texture| assets.size(texture));
    size.map_or(scene::MISSING_IMAGE, |(width, height)| {
        Vec2::new(f64::from(width), f64::from(height))
    })
}

/// Corners of the area of a door, window or opening: as wide as the opening, as high as its image.
pub fn portal_corners(portal: &Portal, assets: &dyn Assets) -> [Vec2; 4] {
    let texture = portal.texture.as_ref().filter(|texture| !texture.is_null());
    let height =
        texture.and_then(|texture| assets.size(texture)).map(|(_, height)| f64::from(height));
    let (along, across) = (portal.radius.abs(), height.unwrap_or(scene::MISSING_STRIP.y) / 2.0);
    let (direction, position) = (portal.direction.normalized(), portal.placement.position);
    let side = Vec2::new(-direction.y, direction.x);
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| position + direction * (along * x) + side * (across * y))
}

/// The topmost door, window or opening whose area is at most `tolerance` away. Walls that cannot
/// be chosen do not count.
pub fn portal_at(
    level: &Level,
    assets: &dyn Assets,
    point: Vec2,
    tolerance: f64,
) -> Option<PortalPlace> {
    let walls = choosable(level).filter_map(|element| match element {
        Element::Wall(wall) if wall.kind != WallKind::Cave => Some(wall),
        _ => None,
    });
    let mut walls: Vec<&Wall> = walls.collect();
    walls.sort_by_key(|wall| wall.kind == WallKind::Building);
    let found = walls.iter().rev().find_map(|wall| {
        let mut portals = wall.portals.iter().rev();
        portals
            .find(|portal| is_inside(&portal_corners(portal, assets), point, tolerance))
            .map(|portal| (wall, portal))
    });
    found.map(|(wall, portal)| PortalPlace { wall: wall.at, at: portal.at })
}

/// Inside a convex shape or at most `tolerance` away from it.
fn is_inside(corners: &[Vec2], point: Vec2, tolerance: f64) -> bool {
    let pairs = corners.iter().zip(corners.iter().cycle().skip(1));
    let sides: Vec<f64> = pairs.clone().map(|(a, b)| (*b - *a).cross(point - *a)).collect();
    let is_within = sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0);
    is_within
        || pairs.into_iter().any(|(a, b)| {
            let along = *b - *a;
            let share = ((point - *a).dot(along) / along.dot(along).max(1e-9)).clamp(0.0, 1.0);
            (*a + along * share - point).length() <= tolerance
        })
}

/// The topmost element whose picture is at most `tolerance` away.
pub fn at(level: &Level, assets: &dyn Assets, point: Vec2, tolerance: f64) -> Option<Place> {
    at_in(level, assets, point, tolerance, &|_| true)
}

/// The same among the elements of the lists for which `keep` holds (REQ-030).
pub fn at_in(
    level: &Level,
    assets: &dyn Assets,
    point: Vec2,
    tolerance: f64,
    keep: &dyn Fn(List) -> bool,
) -> Option<Place> {
    let mut elements: Vec<Element> =
        choosable(level).filter(|element| keep(element.place().list)).collect();
    // Stable: within a layer the order of the kinds and of the list counts.
    elements.sort_by_key(|element| match element {
        Element::Wall(wall) if wall.kind == WallKind::Building => scene::layer::WALLS,
        Element::Wall(_) => scene::layer::LOW_WALLS,
        // Their marks lie above everything, and texts above them.
        Element::Roof(_) => scene::layer::ROOFS,
        Element::Light(_) => i32::MAX - 1,
        Element::Text(_) => i32::MAX,
        _ => element.layer().unwrap_or_default(),
    });
    let is_hit = |element: &Element| match *element {
        Element::Object(object) => is_hit(object, assets, point, tolerance),
        Element::Path(path) => {
            let line = path_line(path);
            let widths = geometry::tapered_widths(line.len(), path.width, path.grow, path.shrink);
            is_near(&line, &widths, path.closed, point, tolerance)
        }
        Element::Wall(wall) => {
            let widths = vec![wall_height(wall, assets); wall.points.len()];
            is_near(&wall.points, &widths, wall.closed, point, tolerance)
        }
        Element::Light(light) => (light.position - point).length() <= LIGHT_MARK + tolerance,
        Element::Text(text) => {
            let [low, _, high, _] = text_corners(text, assets);
            let is_within =
                |at: f64, low: f64, high: f64| at >= low - tolerance && at <= high + tolerance;
            is_within(point.x, low.x, high.x) && is_within(point.y, low.y, high.y)
        }
        Element::Roof(roof) => roof_contains(roof, point),
        Element::Pattern(pattern) => {
            let outline = pattern_outline(pattern);
            pattern_contains(pattern, point)
                || (outline.len() >= 3
                    && is_near(&outline, &vec![0.0; outline.len()], true, point, tolerance))
        }
    };
    elements.into_iter().rev().find(is_hit).map(|element| element.place())
}

fn is_near(line: &[Vec2], widths: &[f64], closed: bool, point: Vec2, tolerance: f64) -> bool {
    let count = if closed { line.len() } else { line.len().saturating_sub(1) };
    (0..count).any(|i| {
        let next = (i + 1) % line.len();
        let along = line[next] - line[i];
        let share = ((point - line[i]).dot(along) / along.dot(along).max(1e-9)).clamp(0.0, 1.0);
        let width = widths[i] + (widths[next] - widths[i]) * share;
        (line[i] + along * share - point).length() <= width / 2.0 + tolerance
    })
}

fn is_hit(object: &Object, assets: &dyn Assets, point: Vec2, tolerance: f64) -> bool {
    let transform = scene::object_transform(object);
    let scale = transform.scale.x.abs().min(transform.scale.y.abs());
    let size = size(object, assets);
    let local = transform.invert(point) + size * 0.5;
    let tolerance = tolerance / scale;
    let is_near = |at: f64, size: f64| at >= -tolerance && at <= size + tolerance;
    // Also false if the object has no size.
    if !(is_near(local.x, size.x) && is_near(local.y, size.y)) {
        return false;
    }
    let Some(texture) = object.texture.as_ref().filter(|t| assets.size(t).is_some()) else {
        return true;
    };
    let outlines = assets.outlines(texture);
    // Faint pictures such as smoke have no outline.
    if outlines.is_empty() {
        return true;
    }
    let mut is_inside = false;
    for outline in outlines.iter() {
        for (a, b) in outline.iter().zip(outline.iter().cycle().skip(1)) {
            let along = *b - *a;
            let share = (local - *a).dot(along) / along.dot(along).max(1e-9);
            if (*a + along * share.clamp(0.0, 1.0) - local).length() <= tolerance {
                return true;
            }
            let crosses = (a.y > local.y) != (b.y > local.y);
            is_inside ^= crosses && local.x < a.x + along.x * (local.y - a.y) / along.y;
        }
    }
    is_inside
}

/// All elements that lie completely between two corners. Of paths and walls their line counts.
pub fn within(level: &Level, assets: &dyn Assets, a: Vec2, b: Vec2) -> Vec<Place> {
    let (low, high) =
        (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
    let is_within = |p: &Vec2| p.x >= low.x && p.y >= low.y && p.x <= high.x && p.y <= high.y;
    let elements = choosable(level).filter(|element| {
        let line = outline(*element, assets).0;
        !line.is_empty() && line.iter().all(is_within)
    });
    elements.map(|element| element.place()).collect()
}

/// The chosen elements with every element that shares a group with one of them (REQ-038), in
/// the order of their places.
pub fn with_groups(level: &Level, places: &[Place]) -> Vec<Place> {
    let chosen: std::collections::BTreeSet<Place> = places.iter().copied().collect();
    let groups: std::collections::BTreeSet<&str> = level
        .elements()
        .filter(|element| chosen.contains(&element.place()))
        .filter_map(|element| element.common().prefab_id.as_deref())
        .collect();
    let mut all: Vec<Place> = choosable(level)
        .filter(|element| {
            let group = element.common().prefab_id.as_deref();
            group.is_some_and(|group| groups.contains(group))
        })
        .map(|element| element.place())
        .chain(chosen)
        .collect();
    all.sort();
    all.dedup();
    all
}

/// Whether one of the chosen elements belongs to a group.
pub fn has_group(level: &Level, places: &[Place]) -> bool {
    let chosen: std::collections::BTreeSet<Place> = places.iter().copied().collect();
    let elements = level.elements().filter(|element| chosen.contains(&element.place()));
    elements.into_iter().any(|element| element.common().prefab_id.is_some())
}
