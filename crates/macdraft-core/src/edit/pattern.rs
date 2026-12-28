//! Pattern shapes (REQ-034): drawn as rectangles, ellipses and polygons, changed in their look and
//! their corners. Each pattern keeps its points in its own frame, which its position, rotation and
//! scale place on the map.

use std::ops::RangeInclusive;

use serde_json::{Map, Value};

use super::building::{bounds, is_inside, segments_cross};
use super::{
    limited, list_packs, number, set, turn, vector, vectors, Change, Corner, Counter, Edit, Editor,
    Motion, Order, Places,
};
use crate::geometry::Transform;
use crate::library::Library;
use crate::map::{Level, List, Pattern, Place, Placement};
use crate::pack::Category;
use crate::texture::TextureRef;
use crate::variant::{Color, Vec2};

/// Of the texture, in degrees, as the original offers it.
pub const PATTERN_ROTATIONS: RangeInclusive<f64> = -180.0..=180.0;
/// Farther out nothing is drawn.
const LIMIT: f64 = 16_000_000.0;
/// Patterns with more points are not drawn or changed.
const MAX_POINTS: usize = 1 << 16;

/// What a pattern looks like, and the layer of new ones.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternStyle {
    /// Nothing for a plain colour.
    pub texture: Option<TextureRef>,
    pub color: Color,
    /// Of the texture, in degrees.
    pub rotation: f64,
    pub outline: bool,
    pub layer: i32,
}

/// The look of a pattern, in the units of the brush.
pub fn pattern_style(pattern: &Pattern) -> PatternStyle {
    let degrees = (pattern.texture_rotation.to_degrees() * 10.0).round() / 10.0;
    PatternStyle {
        texture: pattern.texture.clone().filter(|texture| !texture.is_null()),
        color: pattern.color,
        rotation: if degrees.is_finite() { degrees } else { 0.0 },
        outline: pattern.outline,
        layer: pattern.layer,
    }
}

/// Whether the original refuses a polygon: one with fewer than three points or without an area,
/// or whose edges cross.
pub fn crosses_itself(points: &[Vec2]) -> bool {
    let count = points.len();
    if !(3..=MAX_POINTS).contains(&count) {
        return true;
    }
    let twice_area: f64 = (0..count)
        .map(|at| {
            let (a, b) = (points[at], points[(at + 1) % count]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    if twice_area == 0.0 || !twice_area.is_finite() {
        return true;
    }
    let edge = |at: usize| (points[at], points[(at + 1) % count]);
    (0..count).any(|first| {
        // Neighbouring edges meet at their common point.
        (first + 2..count).filter(|second| (second + 1) % count != first).any(|second| {
            let ((a, b), (c, d)) = (edge(first), edge(second));
            segments_cross(a, b, c, d)
        })
    })
}

fn transform(pattern: &Pattern) -> Transform {
    Transform { position: pattern.position, rotation: pattern.shape_rotation, scale: pattern.scale }
}

/// The outline of a pattern on the map.
pub fn pattern_outline(pattern: &Pattern) -> Vec<Vec2> {
    let transform = transform(pattern);
    pattern.points.iter().map(|point| transform.apply(*point)).collect()
}

/// Whether a point of the map lies within a pattern.
pub fn pattern_contains(pattern: &Pattern, point: Vec2) -> bool {
    let outline = pattern_outline(pattern);
    (3..=MAX_POINTS).contains(&outline.len()) && is_inside(&outline, point)
}

/// Whether a texture can fill a pattern: patterns, colourable patterns and simple tilesets.
pub fn is_pattern_texture(texture: &TextureRef) -> bool {
    let category = texture.inner().and_then(Category::of);
    matches!(
        category,
        Some(Category::Patterns | Category::ColorablePatterns | Category::SimpleTilesets)
    )
}

fn placement(pattern: &Pattern) -> Placement {
    Placement { position: pattern.position, rotation: pattern.shape_rotation, scale: pattern.scale }
}

/// Moves, turns and scales the frame of a pattern; its points stay.
pub(super) fn set_moved(fields: &mut Map<String, Value>, pattern: &Pattern, motion: &Motion) {
    let (before, after) = (placement(pattern), motion.placement(&placement(pattern)));
    set(fields, "position", vector(before.position), vector(after.position));
    set(fields, "shape_rotation", number(before.rotation), number(after.rotation));
    set(fields, "scale", vector(before.scale), vector(after.scale));
}

impl Pattern {
    /// Its frame follows the motion, as an edit writes it.
    pub fn moved(&self, motion: &Motion) -> Pattern {
        let Placement { position, rotation, scale } = motion.placement(&placement(self));
        Pattern { position, shape_rotation: rotation, scale, ..self.clone() }
    }
}

/// Mirrors a pattern around a vertical line. Its points are mirrored in its own frame, so that
/// the scale stays as it is; the texture keeps its rotation.
pub(super) fn set_mirrored(fields: &mut Map<String, Value>, pattern: &Pattern, line: f64) {
    let position = Vec2::new(2.0 * line - pattern.position.x, pattern.position.y);
    let Some(position) = limited(position) else { return };
    let points: Vec<Vec2> = pattern.points.iter().map(|p| Vec2::new(-p.x, p.y)).collect();
    set(fields, "position", vector(pattern.position), vector(position));
    let rotation = turn(-pattern.shape_rotation);
    set(fields, "shape_rotation", number(pattern.shape_rotation), number(rotation));
    set(fields, "points", vectors(&pattern.points), vectors(&points));
}

/// Writes the rotation of the texture, in degrees, if the pattern has a texture.
pub(super) fn set_rotation(fields: &mut Map<String, Value>, pattern: &Pattern, degrees: f64) {
    if !degrees.is_finite() {
        return;
    }
    let mut style = pattern_style(pattern);
    if style.texture.is_none() {
        return;
    }
    style.rotation = (degrees * 10.0).round() / 10.0;
    let before = fields.clone();
    set_texture(fields, &style);
    // The same angle may be written differently by others.
    if pattern_style(pattern).rotation == style.rotation {
        *fields = before;
    }
}

/// Gives a pattern a texture with its rotation, or a plain colour.
pub(super) fn set_pattern_texture(
    fields: &mut Map<String, Value>,
    pattern: &Pattern,
    texture: Option<&TextureRef>,
) {
    let mut style = pattern_style(pattern);
    if style.texture.as_ref() != texture {
        style.texture = texture.cloned();
        set_texture(fields, &style);
    }
}

/// Where a pattern goes when the patterns are sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// Behind the others of its layer.
    Back,
    Stays,
    /// In front of the others of its layer.
    Front,
}

/// The number of the pattern at a point of the map: the topmost one that is not locked, in the
/// highest layer and the latest of it.
pub fn pattern_at(level: &Level, point: Vec2) -> Option<usize> {
    let around = level
        .patterns
        .iter()
        .enumerate()
        .filter(|(_, pattern)| !pattern.common.locked && pattern_contains(pattern, point));
    around.max_by_key(|(number, pattern)| (pattern.layer, *number)).map(|(number, _)| number)
}

fn fits(point: Vec2) -> bool {
    point.x.is_finite() && point.y.is_finite() && point.x.abs() < LIMIT && point.y.abs() < LIMIT
}

impl Editor<'_> {
    /// Adds a pattern with the look of a style, behind the others of its layer. Nothing for a
    /// polygon that the original refuses.
    pub fn insert_pattern(&self, library: &Library, points: &[Vec2], style: &PatternStyle) -> Edit {
        if crosses_itself(points) || !points.iter().all(|point| fits(*point)) {
            return Edit::default();
        }
        let Some(mut patterns) = self.patterns() else { return Edit::default() };
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let Some(id) = ids.next() else { return Edit::default() };
        let mut fields = Map::new();
        let mut put = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        // In the order of the original.
        put("position", vector(Vec2::new(0.0, 0.0)));
        put("shape_rotation", number(0.0));
        put("scale", vector(Vec2::new(1.0, 1.0)));
        put("points", vectors(points));
        put("layer", style.layer.into());
        put("color", style.color.to_text().into());
        put("outline", style.outline.into());
        put("node_id", id);
        set_texture(&mut fields, style);
        // The original keeps the patterns of a layer together and the layers in order.
        let layer = |value: &Value| value.get("layer").and_then(Value::as_i64).unwrap_or(0);
        let at = patterns
            .iter()
            .rposition(|value| layer(value) <= i64::from(style.layer))
            .map_or(0, |at| at + 1);
        patterns.insert(at, Value::Object(fields));
        let mut changes: Vec<Change> = self.patterns_change(patterns).into_iter().collect();
        changes.extend(ids.change());
        changes.extend(list_packs(self.map, library, style.texture.as_ref()));
        Edit { changes }
    }

    /// Moves a corner of a pattern to a point of the map, or adds one on an edge there.
    pub fn move_pattern_corner(&self, pattern: usize, corner: Corner, to: Vec2) -> Edit {
        let Some((known, fields, mut patterns)) = self.pattern_fields(pattern) else {
            return Edit::default();
        };
        let local = transform(known).invert(to);
        if !fits(to) || !fits(local) {
            return Edit::default();
        }
        let mut points = known.points.clone();
        match corner {
            Corner::Point(at) if at < points.len() => points[at] = local,
            Corner::Edge(at) if at < points.len() && points.len() < MAX_POINTS => {
                points.insert(at + 1, local)
            }
            _ => return Edit::default(),
        }
        let mut fields = fields.clone();
        fields.insert("points".into(), vectors(&points));
        patterns[known.at] = Value::Object(fields);
        Edit { changes: self.patterns_change(patterns).into_iter().collect() }
    }

    /// Removes a corner of a pattern, or the whole pattern if it has three, as in the original.
    pub fn remove_pattern_corner(&self, pattern: usize, at: usize) -> Edit {
        let Some((known, fields, mut patterns)) = self.pattern_fields(pattern) else {
            return Edit::default();
        };
        if at >= known.points.len() {
            return Edit::default();
        }
        if known.points.len() <= 3 {
            patterns.remove(known.at);
        } else {
            let mut points = known.points.clone();
            points.remove(at);
            let mut fields = fields.clone();
            fields.insert("points".into(), vectors(&points));
            patterns[known.at] = Value::Object(fields);
        }
        Edit { changes: self.patterns_change(patterns).into_iter().collect() }
    }

    /// Gives a pattern the texture, colour, rotation and outline of a style where they differ. Its
    /// layer stays.
    pub fn restyle_pattern(&self, library: &Library, pattern: usize, style: &PatternStyle) -> Edit {
        let Some((known, fields, mut patterns)) = self.pattern_fields(pattern) else {
            return Edit::default();
        };
        let before = pattern_style(known);
        let mut fields = fields.clone();
        if before.color != style.color {
            fields.insert("color".into(), style.color.to_text().into());
        }
        if before.outline != style.outline {
            fields.insert("outline".into(), style.outline.into());
        }
        if before.texture != style.texture || before.rotation != style.rotation {
            set_texture(&mut fields, style);
        }
        patterns[known.at] = Value::Object(fields);
        let mut changes: Vec<Change> = self.patterns_change(patterns).into_iter().collect();
        if !changes.is_empty() {
            changes.extend(list_packs(self.map, library, style.texture.as_ref()));
        }
        Edit { changes }
    }

    /// Gives the chosen patterns a layer, in front of the others of it (DEC-046). Returns their new
    /// places.
    pub(super) fn set_pattern_layer(
        &self,
        places: &[Place],
        layer: i32,
    ) -> (Option<Change>, Places) {
        self.arrange(places, Vec::new(), |pattern, fields| {
            if pattern.layer == layer {
                return Rank::Stays;
            }
            fields.insert("layer".into(), layer.into());
            Rank::Front
        })
    }

    /// Moves the chosen patterns in front of or behind the others of their layer.
    pub(super) fn reorder_patterns(
        &self,
        places: &[Place],
        order: Order,
    ) -> (Option<Change>, Places) {
        self.arrange(places, Vec::new(), |_, _| match order {
            Order::Front => Rank::Front,
            Order::Back => Rank::Back,
        })
    }

    /// Adds copies of patterns in front of the others of their layer. Returns their places.
    pub(super) fn add_patterns(&self, copies: Vec<Value>) -> (Option<Change>, Places) {
        self.arrange(&[], copies, |_, _| Rank::Stays)
    }

    /// Writes all patterns sorted by layer, stably, after the chosen ones were changed and new
    /// ones were added in front of their layer. Returns the places of the chosen or new ones.
    fn arrange(
        &self,
        places: &[Place],
        added: Vec<Value>,
        mut change: impl FnMut(&Pattern, &mut Map<String, Value>) -> Rank,
    ) -> (Option<Change>, Places) {
        let Some(patterns) = self.patterns() else { return (None, Vec::new()) };
        let mut entries: Vec<(Value, Rank, bool)> =
            patterns.into_iter().map(|value| (value, Rank::Stays, false)).collect();
        for (element, _) in self.chosen(places) {
            let (crate::map::Element::Pattern(pattern), Some(entry)) =
                (element, entries.get_mut(element.place().at))
            else {
                continue;
            };
            if let Value::Object(fields) = &mut entry.0 {
                entry.1 = change(pattern, fields);
                entry.2 = true;
            }
        }
        entries.extend(added.into_iter().map(|value| (value, Rank::Front, true)));
        let layer = |value: &Value| value.get("layer").and_then(Value::as_i64).unwrap_or(0);
        entries.sort_by_key(|(value, rank, _)| (layer(value), *rank));
        let marked = entries.iter().enumerate().filter(|(_, entry)| entry.2);
        let new = marked.map(|(at, _)| Place::new(List::Patterns, at)).collect();
        let values = entries.into_iter().map(|(value, ..)| value).collect();
        (self.patterns_change(values), new)
    }

    /// A pattern of the level that may be changed, its fields and all patterns of the document.
    fn pattern_fields(
        &self,
        pattern: usize,
    ) -> Option<(&Pattern, &Map<String, Value>, Vec<Value>)> {
        let known = self.level.patterns.get(pattern).filter(|p| !p.common.locked)?;
        let patterns = self.patterns()?;
        let fields = self.document.get("patterns")?.get(known.at)?.as_object()?;
        bounds(&known.points)?;
        Some((known, fields, patterns))
    }

    /// The patterns of the document. Nothing if they are not a list.
    fn patterns(&self) -> Option<Vec<Value>> {
        match self.document.get("patterns") {
            None => Some(Vec::new()),
            Some(value) => value.as_array().cloned(),
        }
    }

    fn patterns_change(&self, patterns: Vec<Value>) -> Option<Change> {
        let before = self.document.get("patterns").cloned();
        let after = Some(Value::Array(patterns));
        let path = ["world", "levels", &self.level.index.to_string(), "patterns"];
        (before != after).then(|| Change::Value {
            path: path.iter().map(|key| (*key).to_owned()).collect(),
            before,
            after,
        })
    }
}

/// Writes texture and rotation after the outline, or takes them away for a plain colour.
fn set_texture(fields: &mut Map<String, Value>, style: &PatternStyle) {
    let Some(texture) = &style.texture else {
        fields.shift_remove("texture");
        fields.shift_remove("rotation");
        return;
    };
    let rotation = style.rotation.clamp(*PATTERN_ROTATIONS.start(), *PATTERN_ROTATIONS.end());
    let values = [("texture", texture.path().into()), ("rotation", number(rotation.to_radians()))];
    for (key, value) in values {
        match fields.get_mut(key) {
            Some(known) => *known = value,
            None => {
                let before = fields.keys().position(|known| known == "node_id");
                let at = before.unwrap_or(fields.len());
                fields.shift_insert(at, key.to_owned(), value);
            }
        }
    }
}
