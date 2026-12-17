//! Finds objects below the pointer (REQ-018).

use crate::map::{Level, Object};
use crate::scene::{self, Assets};
use crate::variant::Vec2;

/// Objects that can be chosen.
pub fn choosable(level: &Level) -> impl DoubleEndedIterator<Item = &Object> {
    let is_visible = |o: &&Object| o.texture.as_ref().is_some_and(|t| !t.is_null());
    level.objects.iter().filter(|o| !o.common.locked).filter(is_visible)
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

/// The place in the list of the topmost object whose picture is at most `tolerance` away.
pub fn at(level: &Level, assets: &dyn Assets, point: Vec2, tolerance: f64) -> Option<usize> {
    let mut objects: Vec<&Object> = choosable(level).collect();
    // Stable: within a layer the order of the list counts.
    objects.sort_by_key(|object| object.layer);
    objects.into_iter().rev().find(|o| is_hit(o, assets, point, tolerance)).map(|o| o.at)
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

/// All objects that lie completely between two corners.
pub fn within(level: &Level, assets: &dyn Assets, a: Vec2, b: Vec2) -> Vec<usize> {
    let (low, high) =
        (Vec2::new(a.x.min(b.x), a.y.min(b.y)), Vec2::new(a.x.max(b.x), a.y.max(b.y)));
    let is_within = |p: &Vec2| p.x >= low.x && p.y >= low.y && p.x <= high.x && p.y <= high.y;
    choosable(level).filter(|o| corners(o, assets).iter().all(is_within)).map(|o| o.at).collect()
}
