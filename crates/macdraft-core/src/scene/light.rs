//! Lights and their shadows (DEC-022).

use std::collections::{BTreeMap, BTreeSet};

use super::{rgba, transform, vertex, Assets, Builder, Effect, Falloff, Kind, Stage, CELL};
use crate::geometry::{self, Opening, Transform};
use crate::library::Library;
use crate::map::{Level, Light, MapFile, Portal};
use crate::texture::{Source, TextureRef};
use crate::variant::Vec2;

/// Half the size of the image of a light with the range 1.
const RANGE: f64 = CELL;
const MAX_LIGHTS: usize = 4096;
/// Edges of everything that casts shadows.
const MAX_EDGES: usize = 1 << 20;
/// Edges looked at for all lights together.
const MAX_WORK: usize = 1 << 28;
/// Closed portals cast the shadow of a box of this size, for a radius of 128.
const PORTAL: Vec2 = Vec2 { x: 256.0, y: 32.0 };

type Edge = (Vec2, Vec2);

/// What blocks the sight on a level, in map units (REQ-042).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SightLines {
    /// Walls cut at their doors, cave walls and paths that block light, each with whether it is
    /// closed.
    pub lines: Vec<(Vec<Vec2>, bool)>,
    /// Outlines of objects that block light. They are closed.
    pub objects: Vec<Vec<Vec2>>,
}

/// What blocks the sight on `level`, as for the shadows of lights. Nothing if there is too much
/// of it.
pub fn sight_lines(
    map: &MapFile,
    level: &Level,
    library: &Library,
    assets: &dyn Assets,
) -> Option<SightLines> {
    let mut builder = Builder {
        map,
        library,
        assets,
        parts: Vec::new(),
        cave_lines: Vec::new(),
        missing: BTreeSet::new(),
        missing_fonts: BTreeSet::new(),
        not_drawn: BTreeMap::new(),
    };
    if let Some(cave) = level.cave.as_ref().filter(|c| !c.bitmap.is_empty()) {
        let offsets = builder.offsets(level);
        let lines = super::areas::cave_lines(cave, &level.shapes.polygons, offsets.as_ref());
        builder.cave_lines = lines?;
    }
    builder.sight(level)
}

impl Builder<'_> {
    pub(super) fn lights(&mut self, level: &Level) {
        let is_usable = |light: &&Light| {
            let numbers = [light.position.x, light.position.y, light.rotation, light.intensity];
            numbers.iter().all(|n| n.is_finite()) && light.range.is_finite()
        };
        let lights: Vec<&Light> = level.lights.iter().filter(is_usable).take(MAX_LIGHTS).collect();
        let mut incomplete = level.lights.len() - lights.len();
        let edges = if lights.iter().any(|light| light.shadows) {
            self.edges(level)
        } else {
            Some(Vec::new())
        };
        let mut work = 0;
        for light in lights {
            let half = light.range * RANGE;
            if half <= 0.0 || light.intensity == 0.0 {
                continue;
            }
            let place = Transform {
                position: light.position,
                rotation: light.rotation,
                scale: Vec2::new(1.0, 1.0),
            };
            let area = edges.as_ref().filter(|_| light.shadows).and_then(|edges| {
                work += edges.len();
                let reach = Vec2::new(half, half) * std::f64::consts::SQRT_2;
                let (low, high) = (light.position - reach, light.position + reach);
                let near = edges.iter().filter(|(a, b)| {
                    a.x.min(b.x) <= high.x
                        && a.x.max(b.x) >= low.x
                        && a.y.min(b.y) <= high.y
                        && a.y.max(b.y) >= low.y
                });
                let local = near.map(|(a, b)| (place.invert(*a), place.invert(*b)));
                let local: Vec<Edge> = local.collect();
                (work <= MAX_WORK).then(|| geometry::visible_area(&local, half)).flatten()
            });
            if light.shadows && area.is_none() {
                incomplete += 1;
            }
            let area = area.or_else(|| geometry::visible_area(&[], half)).unwrap_or_default();

            let mut texture = light.texture.clone().filter(|t| !t.is_null());
            let mut falloff = texture.as_ref().map_or(Some(Falloff::Soft), built_in);
            if falloff.is_none() && texture.as_ref().is_some_and(|t| self.size(t).is_none()) {
                falloff = Some(Falloff::Soft);
            }
            if falloff.is_some() {
                texture = None;
            }
            let width = texture.as_ref().and_then(|t| self.size(t)).map_or(1.0, |size| size.x);
            let effect = Effect::Light(falloff.unwrap_or(Falloff::Image));
            let [red, green, blue, alpha] = rgba(light.color);
            let strength = light.intensity as f32 * alpha;
            let color = [red * strength, green * strength, blue * strength, 1.0];
            let part = self.part(0, Kind::Floor, texture, effect);
            part.stage = Stage::Light;
            part.repeat = false;
            part.pixel_size = half * 2.0 / width;
            let mut push = |point: Vec2| {
                let uv = point * (0.5 / half) + Vec2::new(0.5, 0.5);
                part.vertices.push(vertex(place.apply(point), uv, color));
                part.vertices.len() as u32 - 1
            };
            let middle = push(Vec2::default());
            let indices = area.iter().flat_map(|[a, b]| [middle, push(*a), push(*b)]);
            let indices: Vec<u32> = indices.collect();
            part.indices = indices;
        }
        if incomplete > 0 {
            self.not_drawn.insert("lights", incomplete);
        }
    }

    /// Everything that casts shadows, or nothing if there is too much of it.
    fn edges(&mut self, level: &Level) -> Option<Vec<Edge>> {
        let sight = self.sight(level)?;
        let mut edges = Vec::new();
        for (points, closed) in sight.lines {
            add_line(&mut edges, points, closed);
        }
        for points in sight.objects {
            add_line(&mut edges, points, true);
        }
        let portals = level.walls.iter().flat_map(|wall| &wall.portals).chain(&level.portals);
        for portal in portals.filter(|portal| portal.closed) {
            add_line(&mut edges, portal_box(portal), true);
        }
        (edges.len() <= MAX_EDGES).then_some(edges)
    }

    /// Walls, caves, paths and objects that block the sight, or nothing if there is too much.
    fn sight(&mut self, level: &Level) -> Option<SightLines> {
        let mut lines = std::mem::take(&mut self.cave_lines);
        for wall in level.walls.iter().filter(|wall| wall.texture.is_some()) {
            let openings: Vec<Opening> = wall.portals.iter().map(|p| self.opening(p)).collect();
            let closed = wall.closed && openings.is_empty();
            let pieces = geometry::wall_pieces(&wall.points, wall.closed, &openings);
            lines.extend(pieces.into_iter().map(|piece| (piece, closed)));
        }
        for path in level.paths.iter().filter(|path| path.block_light) {
            let points = geometry::smooth(&path.edit_points, path.smoothness, path.closed);
            let transform = transform(&path.placement);
            let points = points.into_iter().map(|point| transform.apply(point)).collect();
            lines.push((points, path.closed));
        }
        let mut count: usize = lines.iter().map(|(points, _)| points.len()).sum();
        let mut objects = Vec::new();
        for object in level.objects.iter().filter(|object| object.block_light) {
            let Some(texture) = object.texture.as_ref().filter(|t| !t.is_null()) else { continue };
            let Some(size) = self.size(texture) else { continue };
            let mut transform = transform(&object.placement);
            transform.scale.x = transform.scale.x.abs() * if object.mirror { -1.0 } else { 1.0 };
            for outline in self.assets.outlines(texture).iter() {
                let points = outline.iter().map(|point| transform.apply(*point - size * 0.5));
                objects.push(points.collect::<Vec<_>>());
                count += outline.len();
            }
            if count > MAX_EDGES {
                return None;
            }
        }
        (count <= MAX_EDGES).then_some(SightLines { lines, objects })
    }
}

pub(super) fn add_line(edges: &mut Vec<Edge>, points: Vec<Vec2>, closed: bool) {
    let closing = closed.then(|| Some((*points.last()?, *points.first()?))).flatten();
    edges.extend(points.windows(2).map(|pair| (pair[0], pair[1])).chain(closing));
}

fn portal_box(portal: &Portal) -> Vec<Vec2> {
    let place = Transform { scale: Vec2::new(1.0, 1.0), ..transform(&portal.placement) };
    let half = PORTAL * (portal.radius / 128.0 / 2.0);
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    corners.map(|(x, y)| place.apply(Vec2::new(x * half.x, y * half.y))).to_vec()
}

/// The images that the original brings along are calculated instead (DEC-004).
pub(super) fn built_in(texture: &TextureRef) -> Option<Falloff> {
    if !matches!(texture.source(), Source::BuiltIn) {
        return None;
    }
    match texture.path().rsplit('/').next()?.split('.').next()? {
        "soft" => Some(Falloff::Soft),
        "point" => Some(Falloff::Point),
        "fragments" => Some(Falloff::Fragments),
        _ => None,
    }
}
