//! Changes of a map and their opposites (REQ-018, REQ-022, DEC-030). An edit replaces single values of the
//! document, everything else stays as it is in the file.

mod building;
mod cave;
mod generate;
mod light;
mod material;
mod pattern;
mod portal;
mod prefab;
mod roof;
mod settings;
mod shape;
mod terrain;
mod text;
mod water;

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::{PI, TAU};

use serde_json::{Map, Number, Value};

use crate::library::Library;
use crate::map::{
    Element, Joint, Level, List, MapFile, Object, Path, Place, Placement, Portal, Roof, RoofKind,
    TextBox, Wall, WallKind,
};
use crate::replace::Replaced;
use crate::texture::{Source, TextureRef};
use crate::variant::{self, Color, Vec2};
pub use building::{
    building_at, building_look, corner_at, ellipse, rectangle, BuildingLook, BuildingStyle, Corner,
    FLOOR_CELL,
};
pub use cave::{cave_brush_radius, CaveStroke, CAVE_CELL, CAVE_GREY, CAVE_SIZES};
pub use generate::generate;
pub use light::{NewLight, LIGHT_INTENSITIES, LIGHT_RANGES, LIGHT_SHAPES};
pub use material::{
    material_brush_radius, material_smooth, used_materials, MaterialStroke, MATERIAL_SIZES,
};
pub use pattern::{
    crosses_itself, is_pattern_texture, pattern_at, pattern_contains, pattern_outline,
    pattern_style, PatternStyle, PATTERN_ROTATIONS,
};
pub use portal::{spot, NewPortal, PortalProperty, Spot, NO_TEXTURE, RADII};
pub use prefab::{Prefab, PrefabError, MAX_PREFAB_BYTES, MAX_PREFAB_ELEMENTS, PREFAB_EXTENSION};
pub use roof::{
    roof_box, roof_contains, roof_eave, roof_outline, roof_width, RoofShading, RoofStyle,
    ROOF_WIDTHS, SHADE_CONTRASTS, SUN_DIRECTIONS,
};
pub use settings::{
    set_ambient_light, set_building_wear, set_grid_color, set_grid_style, set_level_label,
    GridStyle, Wear, MAX_LABEL,
};
pub use shape::{least, nearest, PointChange, WIDTHS};
pub use terrain::{TerrainBrush, TerrainSwitch, TerrainWeights, BRUSH_SIZES, SAMPLE, STRENGTHS};
pub use text::{content, usual_box, NewText, TextStyle, BORDER_WIDTHS, FONT_SIZES, USUAL_FONT};
pub use water::{
    water_at, water_brush_radius, water_node, WaterStroke, WaterStyle, BLEND_DISTANCES, WATER_SIZES,
};

pub type Places = Vec<Place>;

/// Farther away nothing can be found again.
const MAX_POSITION: f64 = 900_000.0;
const SCALES: std::ops::RangeInclusive<f64> = 0.01..=100.0;

#[derive(Debug, Clone, PartialEq)]
enum Change {
    /// An element is replaced, inserted or, without a new value, removed.
    Element { level: u32, place: Place, before: Option<Value>, after: Option<Value> },
    /// Any other value, with its keys from the top.
    Value { path: Vec<String>, before: Option<Value>, after: Option<Value> },
}

/// What an edit changes in the typed view of a map.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parts {
    /// Lists of elements, with their levels.
    pub lists: BTreeSet<(u32, List)>,
    /// Levels whose terrain changes.
    pub terrains: BTreeSet<u32>,
    /// Levels whose building outlines, floor cells, cave, water, materials, patterns or roofs
    /// change.
    pub floors: BTreeSet<u32>,
}

/// Changes that belong together, in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Edit {
    changes: Vec<Change>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// About the number of bytes the edit holds, to keep the steps that can be taken back within
    /// bounds.
    pub fn size(&self) -> usize {
        fn size(value: &Value) -> usize {
            match value {
                Value::String(text) => text.len() + 2,
                Value::Array(list) => list.iter().map(size).sum::<usize>() + 2,
                Value::Object(map) => {
                    map.iter().map(|(k, v)| k.len() + 4 + size(v)).sum::<usize>() + 2
                }
                _ => 8,
            }
        }
        let values = |before: &Option<Value>, after: &Option<Value>| {
            before.iter().chain(after).map(size).sum::<usize>()
        };
        self.changes
            .iter()
            .map(|change| match change {
                Change::Element { before, after, .. } => values(before, after),
                Change::Value { path, before, after } => {
                    path.iter().map(String::len).sum::<usize>() + values(before, after)
                }
            })
            .sum()
    }

    /// The edit that takes this one back.
    pub fn opposite(&self) -> Self {
        let changes = self.changes.iter().rev().cloned().map(|change| match change {
            Change::Element { level, place, before, after } => {
                Change::Element { level, place, before: after, after: before }
            }
            Change::Value { path, before, after } => {
                Change::Value { path, before: after, after: before }
            }
        });
        Self { changes: changes.collect() }
    }

    /// The lists of elements that change, with their levels. Nothing if anything else changes in the
    /// typed view, floors included.
    pub fn lists(&self) -> Option<BTreeSet<(u32, List)>> {
        self.parts().filter(|parts| parts.floors.is_empty()).map(|parts| parts.lists)
    }

    /// The lists and terrains that change. Nothing if anything else changes in the typed view.
    pub fn parts(&self) -> Option<Parts> {
        let mut parts = Parts::default();
        for change in &self.changes {
            match change {
                Change::Element { level, place, .. } => {
                    _ = parts.lists.insert((*level, place.list))
                }
                Change::Value { path, .. } => match &path[..] {
                    [world, key] if world == "world" && COUNTERS.contains(&key.as_str()) => {}
                    [world, levels, level, terrain, _]
                        if world == "world" && levels == "levels" && terrain == "terrain" =>
                    {
                        _ = parts.terrains.insert(level.parse().ok()?);
                    }
                    [world, levels, level, floor]
                        if world == "world"
                            && levels == "levels"
                            && ["shapes", "tiles", "cave", "water", "materials", "patterns"]
                                .contains(&floor.as_str()) =>
                    {
                        _ = parts.floors.insert(level.parse().ok()?);
                    }
                    // Settings of the roofs, or all roofs at once.
                    [world, levels, level, roofs, ..]
                        if world == "world" && levels == "levels" && roofs == "roofs" =>
                    {
                        _ = parts.floors.insert(level.parse().ok()?);
                    }
                    _ => return None,
                },
            }
        }
        Some(parts)
    }

    /// Returns `false` if the document is not the one the edit was made for. It may then be changed
    /// in part.
    pub(crate) fn apply_to(&self, document: &mut Value) -> bool {
        self.changes.iter().all(|change| match change {
            Change::Element { level, place: Place { list, at }, before, after } => {
                let level = document["world"]["levels"].get_mut(level.to_string());
                let list = level.and_then(|level| {
                    list.path().iter().try_fold(level, |value, key| value.get_mut(*key))
                });
                let list = list.and_then(Value::as_array_mut);
                let Some(list) = list else { return false };
                if before.is_some() && list.get(*at) != before.as_ref() || *at > list.len() {
                    return false;
                }
                match (before, after) {
                    (Some(_), Some(after)) => list[*at] = after.clone(),
                    (Some(_), None) => _ = list.remove(*at),
                    (None, Some(after)) => list.insert(*at, after.clone()),
                    (None, None) => {}
                }
                true
            }
            Change::Value { path, before, after } => {
                let Some((last, parents)) = path.split_last() else { return false };
                let parent =
                    parents.iter().try_fold(&mut *document, |value, key| child(value, key));
                match parent {
                    Some(Value::Object(object)) => {
                        if object.get(last) != before.as_ref() {
                            return false;
                        }
                        match after {
                            Some(after) => _ = object.insert(last.clone(), after.clone()),
                            None => _ = object.shift_remove(last),
                        }
                        true
                    }
                    // Lists only grow and shrink at their end.
                    Some(Value::Array(list)) => {
                        let Ok(at) = last.parse::<usize>() else { return false };
                        if list.get(at) != before.as_ref() || at > list.len() {
                            return false;
                        }
                        match after {
                            Some(after) if at == list.len() => list.push(after.clone()),
                            Some(after) => list[at] = after.clone(),
                            None => list.truncate(at),
                        }
                        true
                    }
                    _ => false,
                }
            }
        })
    }
}

fn child<'a>(value: &'a mut Value, key: &str) -> Option<&'a mut Value> {
    match value {
        Value::Array(list) => list.get_mut(key.parse::<usize>().ok()?),
        _ => value.get_mut(key),
    }
}

/// Turns and scales around a centre, then shifts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub center: Vec2,
    pub shift: Vec2,
    pub angle: f64,
    pub factor: f64,
}

impl Motion {
    pub const NONE: Self = Self {
        center: Vec2 { x: 0.0, y: 0.0 },
        shift: Vec2 { x: 0.0, y: 0.0 },
        angle: 0.0,
        factor: 1.0,
    };

    pub fn shift(by: Vec2) -> Self {
        Self { shift: by, ..Self::NONE }
    }

    fn is_shift(&self) -> bool {
        self.angle == 0.0 && self.factor == 1.0
    }

    pub fn point(&self, point: Vec2) -> Vec2 {
        ((point - self.center) * self.factor).rotated(self.angle) + self.center + self.shift
    }

    /// Stays within sensible limits.
    pub fn placement(&self, placement: &Placement) -> Placement {
        let size = placement.scale.x.abs().max(placement.scale.y.abs());
        let factor = if size > 0.0 && self.factor.is_finite() {
            // Objects that are already beyond a limit may stay there.
            let (low, high) = (SCALES.start().min(size), SCALES.end().max(size));
            (size * self.factor.abs()).clamp(low, high) / size
        } else {
            1.0
        };
        let position = limited(self.point(placement.position)).filter(|_| self.angle.is_finite());
        let Some(position) = position else { return placement.clone() };
        Placement {
            position,
            rotation: if self.angle == 0.0 {
                placement.rotation
            } else {
                turn(placement.rotation + self.angle)
            },
            scale: placement.scale * factor,
        }
    }
}

/// Within what can be found again. Nothing if it is not a position at all.
fn limited(position: Vec2) -> Option<Vec2> {
    let limit = |value: f64| value.clamp(-MAX_POSITION, MAX_POSITION);
    let is_finite = position.x.is_finite() && position.y.is_finite();
    is_finite.then(|| Vec2::new(limit(position.x), limit(position.y)))
}

/// The same angle between minus and plus half a turn.
fn turn(angle: f64) -> f64 {
    let angle = angle.rem_euclid(TAU);
    if angle > PI {
        angle - TAU
    } else {
        angle
    }
}

fn number(value: f64) -> Value {
    // The original writes no negative zero.
    let text = variant::number(value + 0.0);
    text.parse::<Number>().map_or(Value::Null, Value::Number)
}

fn vector(value: Vec2) -> Value {
    Value::String(Vec2::new(value.x + 0.0, value.y + 0.0).to_text())
}

fn vectors(points: &[Vec2]) -> Value {
    let points: Vec<Vec2> = points.iter().map(|p| Vec2::new(p.x + 0.0, p.y + 0.0)).collect();
    Value::String(Vec2::list_to_text(&points))
}

/// Writes only what is different.
fn set(fields: &mut Map<String, Value>, key: &str, before: Value, after: Value) {
    if before != after {
        fields.insert(key.to_owned(), after);
    }
}

fn set_path(fields: &mut Map<String, Value>, before: &Path, after: &Path) {
    set_placement(fields, &before.placement, &after.placement);
    let (old, new) = (vectors(&before.edit_points), vectors(&after.edit_points));
    set(fields, "edit_points", old, new);
    set(fields, "width", number(before.width), number(after.width));
}

fn set_wall(fields: &mut Map<String, Value>, before: &Wall, after: &Wall) {
    set(fields, "points", vectors(&before.points), vectors(&after.points));
    set(fields, "loop", before.closed.into(), after.closed.into());
    let Some(Value::Array(list)) = fields.get_mut("portals") else { return };
    for (before, after) in before.portals.iter().zip(&after.portals) {
        if let Some(Value::Object(fields)) = list.get_mut(after.at) {
            set_portal(fields, before, after);
        }
    }
}

fn set_portal(fields: &mut Map<String, Value>, before: &Portal, after: &Portal) {
    set_placement(fields, &before.placement, &after.placement);
    set(fields, "direction", vector(before.direction), vector(after.direction));
    if fields.contains_key("point_index") {
        set(fields, "point_index", before.point_index.into(), after.point_index.into());
    }
    set(fields, "wall_distance", number(before.wall_distance), number(after.wall_distance));
}

fn set_placement(object: &mut Map<String, Value>, before: &Placement, after: &Placement) {
    let mut set = |key: &str, before, after| set(object, key, before, after);
    set("position", vector(before.position), vector(after.position));
    set("rotation", number(before.rotation), number(after.rotation));
    set("scale", vector(before.scale), vector(after.scale));
}

/// An object that does not exist yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NewObject {
    pub texture: TextureRef,
    pub placement: Placement,
    pub mirror: bool,
    pub layer: i32,
    pub shadow: bool,
    pub color: Option<Color>,
}

/// A path or wall that does not exist yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NewLine {
    pub list: List,
    pub texture: TextureRef,
    /// On the map.
    pub points: Vec<Vec2>,
    pub closed: bool,
    pub style: LineStyle,
}

/// Looks of a path or wall. Each of them uses only a part of it.
#[derive(Debug, Clone, PartialEq)]
pub struct LineStyle {
    pub width: f64,
    pub smoothness: f64,
    pub layer: i32,
    pub fade_in: bool,
    pub fade_out: bool,
    pub grow: bool,
    pub shrink: bool,
    pub joint: Joint,
    pub shadow: bool,
    pub color: Color,
}

impl NewLine {
    /// The path for the display and for writing it. Nothing if it has too few points.
    pub fn path(&self) -> Option<Path> {
        let points = self.usable_points()?;
        let style = &self.style;
        let position = points[0];
        Some(Path {
            at: usize::MAX,
            common: Default::default(),
            placement: Placement { position, rotation: 0.0, scale: Vec2::new(1.0, 1.0) },
            edit_points: points.iter().map(|point| *point - position).collect(),
            smoothness: style.smoothness.clamp(0.0, 1.0),
            texture: Some(self.texture.clone()),
            width: style.width.clamp(*WIDTHS.start(), *WIDTHS.end()),
            layer: style.layer,
            fade_in: style.fade_in,
            fade_out: style.fade_out,
            grow: style.grow,
            shrink: style.shrink,
            block_light: false,
            closed: self.closed,
            opacity: 1.0,
        })
    }

    pub fn wall(&self) -> Option<Wall> {
        Some(Wall {
            at: usize::MAX,
            common: Default::default(),
            points: self.usable_points()?,
            texture: Some(self.texture.clone()),
            color: self.style.color,
            closed: self.closed,
            kind: WallKind::Manual,
            joint: self.style.joint,
            normalize_uv: true,
            shadow: self.style.shadow,
            portals: Vec::new(),
            opacity: 1.0,
        })
    }

    fn usable_points(&self) -> Option<Vec<Vec2>> {
        let is_usable = self.style.width.is_finite() && self.style.smoothness.is_finite();
        let points: Option<Vec<Vec2>> = self.points.iter().map(|p| limited(*p)).collect();
        let mut points = points.filter(|_| is_usable)?;
        points.dedup();
        (points.len() >= least(self.closed)).then_some(points)
    }
}

/// A single value of paths and walls. Elements that do not have it stay as they are.
#[derive(Debug, Clone, PartialEq)]
pub enum Property {
    Width(f64),
    Smoothness(f64),
    FadeIn(bool),
    FadeOut(bool),
    Grow(bool),
    Shrink(bool),
    Closed(bool),
    Joint(Joint),
    /// Of lights, in cells.
    Range(f64),
    Intensity(f64),
    /// Of lights, in radians.
    Rotation(f64),
    /// Of texts: a single line, the name of the font, its size and the box.
    Content(String),
    Font(String),
    FontSize(i32),
    TextBox(Option<TextBox>),
    /// Of patterns: the outline, the rotation of the texture in degrees, and a plain colour
    /// instead of the texture.
    Outline(bool),
    TextureRotation(f64),
    PlainColor,
    /// Of roofs: the width from ridge to eave in map units, and the kind.
    RoofWidth(f64),
    RoofKind(RoofKind),
}

fn joint_number(joint: Joint) -> i32 {
    match joint {
        Joint::Sharp => 0,
        Joint::Bevel => 1,
        Joint::Round => 2,
    }
}

/// Builds edits for chosen elements of a level.
pub struct Editor<'a> {
    map: &'a MapFile,
    level: &'a Level,
    document: &'a Value,
}

/// Which group copies belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grouping {
    /// The copies of each group form a new group.
    Copied,
    /// All copies form one new group, as a placed prefab does.
    One,
}

/// Order of elements within their layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Front,
    Back,
}

impl<'a> Editor<'a> {
    pub fn new(map: &'a MapFile, level: u32) -> Option<Self> {
        let document = map.document()["world"]["levels"].get(level.to_string())?;
        let level = map.world.levels.iter().find(|l| l.index == level)?;
        Some(Self { map, level, document })
    }

    fn list(&self, list: List) -> &'a [Value] {
        let value = list.path().iter().try_fold(self.document, |value, key| value.get(*key));
        value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    /// Chosen elements that may be changed, in the order of their places.
    fn chosen(&self, places: &[Place]) -> impl Iterator<Item = (Element<'a>, &'a Value)> {
        self.with_values(places).filter(|(e, _)| !e.common().locked)
    }

    /// Chosen elements, locked ones as well, with their fields.
    fn with_values(&self, places: &[Place]) -> impl Iterator<Item = (Element<'a>, &'a Value)> {
        let places: BTreeSet<Place> = places.iter().copied().collect();
        let lists = List::ALL.map(|list| self.list(list));
        let elements = self.level.elements().filter(move |e| places.contains(&e.place()));
        elements.filter_map(move |e| {
            let Place { list, at } = e.place();
            let list = List::ALL.iter().position(|known| *known == list)?;
            Some((e, lists[list].get(at)?))
        })
    }

    /// Those whose place and shape may be changed as well.
    fn movable(&self, places: &[Place]) -> impl Iterator<Item = (Element<'a>, &'a Value)> {
        self.chosen(places).filter(|(element, _)| !element.is_fixed())
    }

    /// Changes the fields of every chosen element.
    fn each(&self, places: &[Place], change: impl Fn(Element, &mut Map<String, Value>)) -> Edit {
        let mut changes = Vec::new();
        for (element, value) in self.chosen(places) {
            let mut after = value.clone();
            change(element, after.as_object_mut().expect("only objects can be read"));
            if after != *value {
                let (level, place) = (self.level.index, element.place());
                let before = Some(value.clone());
                changes.push(Change::Element { level, place, before, after: Some(after) });
            }
        }
        Edit { changes }
    }

    fn insertion(&self, place: Place, value: Value) -> Change {
        Change::Element { level: self.level.index, place, before: None, after: Some(value) }
    }

    fn removal(&self, place: Place, value: &Value) -> Change {
        let before = Some(value.clone());
        Change::Element { level: self.level.index, place, before, after: None }
    }

    pub fn transform(&self, places: &[Place], motion: &Motion) -> Edit {
        self.each(places, |element, fields| match element {
            _ if element.is_fixed() => {}
            Element::Path(path) => set_path(fields, path, &path.moved(motion)),
            Element::Object(Object { placement, .. }) => {
                set_placement(fields, placement, &motion.placement(placement));
            }
            Element::Wall(wall) => set_wall(fields, wall, &wall.moved(motion)),
            Element::Light(light) => light::set_moved(fields, light, motion),
            Element::Text(text) => text::set_moved(fields, text, motion),
            Element::Pattern(pattern) => pattern::set_moved(fields, pattern, motion),
            Element::Roof(Roof { placement, .. }) => {
                set_placement(fields, placement, &motion.placement(placement));
            }
        })
    }

    /// Mirrors left and right around a vertical line.
    pub fn mirror(&self, places: &[Place], line: f64) -> Edit {
        self.each(places, |element, fields| match element {
            _ if element.is_fixed() => {}
            Element::Path(path) => set_path(fields, path, &path.mirrored(line)),
            Element::Wall(wall) => set_wall(fields, wall, &wall.mirrored(line)),
            Element::Light(light) => light::set_mirrored(fields, light, line),
            // Letters are never mirrored.
            Element::Text(_) => {}
            Element::Pattern(pattern) => pattern::set_mirrored(fields, pattern, line),
            // As the original does it.
            Element::Roof(Roof { placement: before, .. }) => {
                let after = Placement {
                    position: Vec2::new(2.0 * line - before.position.x, before.position.y),
                    rotation: -before.rotation,
                    scale: Vec2::new(-before.scale.x, before.scale.y),
                };
                set_placement(fields, before, &after);
            }
            Element::Object(object) => {
                let before = &object.placement;
                let mirror = !object.mirror;
                let width = before.scale.x.abs();
                let after = Placement {
                    position: Vec2::new(2.0 * line - before.position.x, before.position.y),
                    rotation: -before.rotation,
                    // The sign says the same as `mirror`.
                    scale: Vec2::new(if mirror { -width } else { width }, before.scale.y),
                };
                set_placement(fields, before, &after);
                fields.insert("mirror".into(), mirror.into());
            }
        })
    }

    /// Changes one point of a path or wall.
    pub fn change_point(&self, place: Place, change: &PointChange) -> Edit {
        self.each(&[place], |element, fields| match element {
            _ if element.is_fixed() => {}
            Element::Path(path) => {
                if let Some(after) = path.with_change(change) {
                    set_path(fields, path, &after);
                }
            }
            Element::Wall(wall) => {
                if let Some(after) = wall.with_change(change) {
                    set_wall(fields, wall, &after);
                }
            }
            // Corners of patterns are changed with the library (REQ-034).
            Element::Object(_)
            | Element::Light(_)
            | Element::Text(_)
            | Element::Pattern(_)
            | Element::Roof(_) => {}
        })
    }

    pub fn set(&self, places: &[Place], property: &Property) -> Edit {
        self.each(places, |element, fields| {
            let mut put = |key: &str, before: Value, after: Value| set(fields, key, before, after);
            match (element, property) {
                (Element::Path(path), Property::Width(width)) if width.is_finite() => {
                    let width = width.clamp(*WIDTHS.start(), *WIDTHS.end());
                    put("width", number(path.width), number(width));
                }
                (Element::Path(path), Property::Smoothness(value)) if value.is_finite() => {
                    put("smoothness", number(path.smoothness), number(value.clamp(0.0, 1.0)));
                }
                (Element::Path(path), Property::FadeIn(on)) => {
                    put("fade_in", path.fade_in.into(), (*on).into());
                }
                (Element::Path(path), Property::FadeOut(on)) => {
                    put("fade_out", path.fade_out.into(), (*on).into());
                }
                (Element::Path(path), Property::Grow(on)) => {
                    put("grow", path.grow.into(), (*on).into());
                }
                (Element::Path(path), Property::Shrink(on)) => {
                    put("shrink", path.shrink.into(), (*on).into());
                }
                (Element::Path(path), Property::Closed(on)) => {
                    if path.edit_points.len() >= least(*on) {
                        put("loop", path.closed.into(), (*on).into());
                    }
                }
                (Element::Wall(wall), Property::Closed(on)) if !element.is_fixed() => {
                    if let Some(after) = wall.with_closed(*on) {
                        set_wall(fields, wall, &after);
                    }
                }
                (Element::Wall(wall), Property::Joint(joint)) => {
                    let (before, after) = (joint_number(wall.joint), joint_number(*joint));
                    put("joint", before.into(), after.into());
                }
                (Element::Light(light), Property::Range(range)) if range.is_finite() => {
                    let range = range.clamp(*LIGHT_RANGES.start(), *LIGHT_RANGES.end());
                    put("range", number(light.range), number(range));
                }
                (Element::Light(light), Property::Intensity(value)) if value.is_finite() => {
                    let value = value.clamp(*LIGHT_INTENSITIES.start(), *LIGHT_INTENSITIES.end());
                    put("intensity", number(light.intensity), number(value));
                }
                (Element::Light(light), Property::Rotation(angle)) if angle.is_finite() => {
                    put("rotation", number(light.rotation), number(turn(*angle)));
                }
                (Element::Text(before), Property::Content(after)) => {
                    if let Some(after) = text::content(after) {
                        put("text", before.text.as_str().into(), after.into());
                    }
                }
                (Element::Text(before), Property::Font(font)) => {
                    put("font_name", before.font_name.as_str().into(), font.as_str().into());
                }
                (Element::Text(_), Property::FontSize(size)) => text::set_size(fields, *size),
                (Element::Text(before), Property::TextBox(text_box))
                    if before.text_box != *text_box || !fields.contains_key("box_shape") =>
                {
                    text::set_box(fields, text_box.as_ref());
                }
                (Element::Pattern(pattern), Property::Outline(on)) => {
                    set(fields, "outline", pattern.outline.into(), (*on).into());
                }
                (Element::Pattern(pattern), Property::TextureRotation(degrees)) => {
                    pattern::set_rotation(fields, pattern, *degrees);
                }
                (Element::Pattern(pattern), Property::PlainColor) => {
                    pattern::set_pattern_texture(fields, pattern, None);
                }
                (Element::Roof(roof), Property::RoofWidth(width)) => {
                    if let Some(width) = roof_width(*width) {
                        set(fields, "width", number(roof.width), number(width));
                    }
                }
                (Element::Roof(roof), Property::RoofKind(kind)) => {
                    let (before, after) = (roof::kind_number(roof.kind), roof::kind_number(*kind));
                    set(fields, "type", before.into(), after.into());
                }
                _ => {}
            }
        })
    }

    /// For elements of the same kind as the texture. Objects keep theirs, because their colour
    /// depends on it.
    pub fn set_texture(&self, library: &Library, places: &[Place], texture: &TextureRef) -> Edit {
        let mut edit = self.each(places, |element, fields| {
            let list = element.place().list;
            if let Element::Pattern(pattern) = element {
                if is_pattern_texture(texture) {
                    pattern::set_pattern_texture(fields, pattern, Some(texture));
                }
            } else if list != List::Objects && List::of(texture) == Some(list) {
                fields.insert("texture".into(), texture.path().into());
            }
        });
        if !edit.is_empty() {
            edit.changes.extend(list_packs(self.map, library, [texture]));
        }
        edit
    }

    /// Returns the places afterwards: patterns stay sorted by layer (DEC-046).
    pub fn set_layer(&self, places: &[Place], layer: i32) -> (Edit, Places) {
        let (patterns, mut others): (Places, Places) =
            places.iter().partition(|place| place.list == List::Patterns);
        let mut edit = self.each(&others, |element, fields| {
            if element.layer().is_some_and(|known| known != layer) {
                fields.insert("layer".into(), layer.into());
            }
        });
        if patterns.is_empty() {
            return (edit, others);
        }
        let (change, new) = self.set_pattern_layer(&patterns, layer);
        edit.changes.extend(change);
        others.extend(new);
        (edit, others)
    }

    pub fn set_shadow(&self, places: &[Place], shadow: bool) -> Edit {
        self.each(places, |element, fields| {
            let (known, key) = match element {
                Element::Path(_) | Element::Pattern(_) | Element::Roof(_) => return,
                Element::Object(object) => (object.shadow, "shadow"),
                Element::Wall(wall) => (wall.shadow, "shadow"),
                Element::Light(light) => (light.shadows, "shadows"),
                Element::Text(_) => return,
            };
            if known != shadow {
                fields.insert(key.into(), shadow.into());
            }
        })
    }

    pub fn set_color(&self, places: &[Place], color: Color) -> Edit {
        self.each(places, |element, fields| match element {
            Element::Path(_) | Element::Roof(_) => {}
            Element::Pattern(pattern) => {
                set(fields, "color", pattern.color.to_text().into(), color.to_text().into());
            }
            Element::Wall(wall) => {
                set(fields, "color", wall.color.to_text().into(), color.to_text().into());
            }
            Element::Light(light) => {
                set(fields, "color", light.color.to_text().into(), color.to_text().into());
            }
            Element::Text(text) => {
                set(fields, "font_color", text.color.to_text().into(), color.to_text().into());
            }
            Element::Object(object) if object.custom_color == Some(color) => {}
            Element::Object(_) => {
                // Where the original has it.
                let end = fields.len();
                let at = fields.keys().position(|key| key == "custom_color" || key == "node_id");
                let color = color.to_text().into();
                fields.shift_insert(at.unwrap_or(end), "custom_color".into(), color);
            }
        })
    }

    /// Adds an object above all others on its layer, and its pack to the list of the map. Returns
    /// its place as well.
    pub fn insert(&self, library: &Library, object: &NewObject) -> (Edit, Places) {
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let Some(fields) = object_fields(object, &mut ids) else {
            return (Edit::default(), Vec::new());
        };
        self.append(library, List::Objects, fields, ids, &object.texture)
    }

    /// Adds several objects at once, above all others or with `under` below them, in this order
    /// (REQ-037). Returns their places. Objects with values out of range are left out.
    pub fn insert_objects(
        &self,
        library: &Library,
        objects: &[NewObject],
        under: bool,
    ) -> (Edit, Places) {
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let fields: Vec<_> = objects
            .iter()
            .take(MAX_SCATTERED)
            .filter_map(|object| Some((object_fields(object, &mut ids)?, &object.texture)))
            .collect();
        if fields.is_empty() {
            return (Edit::default(), Vec::new());
        }
        let start = if under { 0 } else { self.list(List::Objects).len() };
        let mut changes = Vec::new();
        let mut places = Vec::new();
        for (number, (fields, _)) in fields.iter().enumerate() {
            let place = Place::new(List::Objects, start + number);
            changes.push(self.insertion(place, Value::Object(fields.clone())));
            places.push(place);
        }
        changes.extend(ids.change());
        let textures = fields.iter().map(|(_, texture)| *texture);
        changes.extend(list_packs(self.map, library, textures));
        (Edit { changes }, places)
    }

    /// Like [`Self::insert`] for a path or wall.
    pub fn insert_line(&self, library: &Library, line: &NewLine) -> (Edit, Places) {
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let nothing = (Edit::default(), Vec::new());
        let Some(id) = ids.next() else { return nothing };
        let mut fields = Map::new();
        let mut set = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        match line.list {
            List::Patterns | List::Objects | List::Roofs | List::Lights | List::Texts => {
                return nothing
            }
            List::Paths => {
                let Some(path) = line.path() else { return nothing };
                set("position", vector(path.placement.position));
                set("rotation", number(0.0));
                set("scale", vector(path.placement.scale));
                set("edit_points", vectors(&path.edit_points));
                set("smoothness", number(path.smoothness));
                set("texture", line.texture.path().into());
                set("width", number(path.width));
                set("layer", path.layer.into());
                set("fade_in", path.fade_in.into());
                set("fade_out", path.fade_out.into());
                set("grow", path.grow.into());
                set("shrink", path.shrink.into());
                set("block_light", path.block_light.into());
                set("loop", path.closed.into());
                set("node_id", id);
            }
            List::Walls => {
                let Some(wall) = line.wall() else { return nothing };
                set("points", vectors(&wall.points));
                set("texture", line.texture.path().into());
                set("color", wall.color.to_text().into());
                set("loop", wall.closed.into());
                set("type", 1.into());
                set("joint", joint_number(wall.joint).into());
                set("normalize_uv", wall.normalize_uv.into());
                set("shadow", wall.shadow.into());
                set("node_id", id);
                set("portals", Value::Array(Vec::new()));
            }
        }
        self.append(library, line.list, fields, ids, &line.texture)
    }

    fn append(
        &self,
        library: &Library,
        list: List,
        fields: Map<String, Value>,
        ids: Counter,
        texture: &TextureRef,
    ) -> (Edit, Places) {
        let place = Place::new(list, self.list(list).len());
        let mut changes = vec![self.insertion(place, Value::Object(fields))];
        changes.extend(ids.change());
        changes.extend(list_packs(self.map, library, [texture]));
        (Edit { changes }, vec![place])
    }

    pub fn delete(&self, places: &[Place]) -> Edit {
        let chosen = self.movable(places).map(|(e, value)| self.removal(e.place(), value));
        let mut changes: Vec<Change> = chosen.collect();
        // The places of the others must not change before it is their turn.
        changes.reverse();
        Edit { changes }
    }

    /// Copies lie on top of everything on their layer. Returns their places as well.
    pub fn duplicate(&self, places: &[Place], shift: Vec2) -> (Edit, Places) {
        self.copies(places, shift).unwrap_or_default()
    }

    /// Nothing if there are no free ids.
    fn copies(&self, places: &[Place], shift: Vec2) -> Option<(Edit, Places)> {
        self.copy_in(self.movable(places), &Motion::shift(shift), Grouping::Copied)
    }

    /// Adds moved copies of elements, of this level or from elsewhere, on top of their layer.
    /// Nothing if there are no free ids.
    fn copy_in<'b>(
        &self,
        source: impl Iterator<Item = (Element<'b>, &'b Value)>,
        motion: &Motion,
        grouping: Grouping,
    ) -> Option<(Edit, Places)> {
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let mut groups = Counter::new(self.map, "next_prefab_id", "prefab_id");
        let mut copied_groups: BTreeMap<String, Value> = BTreeMap::new();
        let mut added: BTreeMap<List, Vec<Value>> = BTreeMap::new();
        let mut patterns = Vec::new();
        let one_group = match grouping {
            Grouping::Copied => None,
            Grouping::One => Some(groups.next()?),
        };
        for (element, value) in source {
            let mut copy = value.clone();
            let Some(fields) = copy.as_object_mut() else { continue };
            let id = ids.next()?;
            fields.insert("node_id".into(), id.clone());
            match element {
                Element::Path(path) => set_path(fields, path, &path.moved(motion)),
                Element::Object(Object { placement, .. }) => {
                    set_placement(fields, placement, &motion.placement(placement));
                }
                Element::Light(light) => light::set_moved(fields, light, motion),
                Element::Text(text) => text::set_moved(fields, text, motion),
                Element::Pattern(pattern) => pattern::set_moved(fields, pattern, motion),
                Element::Roof(Roof { placement, .. }) => {
                    set_placement(fields, placement, &motion.placement(placement));
                }
                Element::Wall(wall) => {
                    set_wall(fields, wall, &wall.moved(motion));
                    let portals = fields.get_mut("portals").and_then(Value::as_array_mut);
                    for portal in portals.into_iter().flatten().filter_map(Value::as_object_mut) {
                        portal.insert("node_id".into(), ids.next()?);
                        // Old formats have a plain number here.
                        let is_number = portal.get("wall_id").is_some_and(Value::is_number);
                        let number = id.as_str().and_then(variant::parse_id);
                        let wall = number.filter(|_| is_number).map(Value::from);
                        portal.insert("wall_id".into(), wall.unwrap_or_else(|| id.clone()));
                    }
                }
            }
            if let Some(group) = &one_group {
                fields.insert("prefab_id".into(), group.clone());
            } else if let Some(group) = &element.common().prefab_id {
                // Copies of a group form a group of their own.
                if !copied_groups.contains_key(group) {
                    copied_groups.insert(group.clone(), groups.next()?);
                }
                fields.insert("prefab_id".into(), copied_groups[group].clone());
            }
            let list = element.place().list;
            // They stay sorted by layer (DEC-046).
            if list == List::Patterns {
                patterns.push(copy);
            } else {
                added.entry(list).or_default().push(copy);
            }
        }
        let mut changes = Vec::new();
        let mut copies = Vec::new();
        for (list, values) in added {
            let (change, places) = self.appended(list, values)?;
            changes.extend(change);
            copies.extend(places);
        }
        if !patterns.is_empty() {
            let (change, places) = self.add_patterns(patterns);
            changes.extend(change);
            copies.extend(places);
        }
        if !changes.is_empty() {
            changes.extend(ids.change().into_iter().chain(groups.change()));
        }
        Some((Edit { changes }, copies))
    }

    /// Adds elements at the end of their list, which is made if the level has none. Nothing if
    /// the level has something else in its place.
    fn appended(&self, list: List, values: Vec<Value>) -> Option<(Vec<Change>, Places)> {
        let start = self.list(list).len();
        let places: Places = (start..start + values.len()).map(|at| Place::new(list, at)).collect();
        let exists = list.path().iter().try_fold(self.document, |value, key| value.get(*key));
        match exists {
            Some(Value::Array(_)) => {
                let changes =
                    places.iter().zip(values).map(|(place, value)| self.insertion(*place, value));
                Some((changes.collect(), places))
            }
            Some(_) => None,
            None if list == List::Roofs => {
                // A level without roofs gets their settings as the original writes them.
                let mut settings = self.roof_settings()?;
                settings.insert("roofs".into(), Value::Array(values));
                Some((vec![self.roofs_change(&[], Some(Value::Object(settings)))], places))
            }
            None => {
                let level = self.level.index.to_string();
                let start = ["world", "levels", level.as_str()];
                let path = start.into_iter().chain(list.path().iter().copied());
                let path = path.map(str::to_owned).collect();
                let after = Some(Value::Array(values));
                Some((vec![Change::Value { path, before: None, after }], places))
            }
        }
    }

    /// Moves elements above or below all others of their kind on their layer. Returns their new
    /// places as well.
    pub fn reorder(&self, places: &[Place], order: Order) -> (Edit, Places) {
        let (mut changes, mut new) = (Vec::new(), Vec::new());
        // Patterns only within their layer (DEC-046).
        let patterns: Places =
            places.iter().copied().filter(|place| place.list == List::Patterns).collect();
        if !patterns.is_empty() {
            let (change, places) = self.reorder_patterns(&patterns, order);
            changes.extend(change);
            new.extend(places);
        }
        for list in List::ALL.into_iter().filter(|list| *list != List::Patterns) {
            let chosen = self.movable(places).map(|(element, value)| (element.place(), value));
            let chosen: Vec<(Place, &Value)> =
                chosen.filter(|(place, _)| place.list == list).collect();
            let start = match order {
                Order::Front => self.list(list).len() - chosen.len(),
                Order::Back => 0,
            };
            let places: Places =
                (start..start + chosen.len()).map(|at| Place::new(list, at)).collect();
            if !chosen.iter().map(|(place, _)| *place).eq(places.iter().copied()) {
                let removed = chosen.iter().rev();
                changes.extend(removed.map(|(place, value)| self.removal(*place, value)));
                let inserted = chosen.iter().zip(&places);
                changes.extend(
                    inserted.map(|((_, value), place)| self.insertion(*place, (*value).clone())),
                );
            }
            new.extend(places);
        }
        // Walls of buildings stay chosen.
        let fixed = self.chosen(places).map(|(element, _)| element).filter(Element::is_fixed);
        new.extend(fixed.map(|element| element.place()));
        (Edit { changes }, new)
    }
}

const COUNTERS: &[&str] = &["next_node_id", "next_prefab_id"];

/// Hands out ids that are not used anywhere in the map.
pub(crate) struct Counter {
    key: &'static str,
    stored: Option<Value>,
    next: i64,
    is_used: bool,
}

impl Counter {
    pub(crate) fn new(map: &MapFile, key: &'static str, field: &str) -> Self {
        let stored = map.document()["world"].get(key).cloned();
        let number = |value: &Value| variant::parse_id(value.as_str()?).map(i64::from);
        let mut highest = -1;
        let mut open = vec![&map.document()["world"]["levels"]];
        while let Some(value) = open.pop() {
            match value {
                Value::Array(list) => open.extend(list),
                Value::Object(object) => {
                    highest = highest.max(object.get(field).and_then(number).unwrap_or(-1));
                    open.extend(object.values());
                }
                _ => {}
            }
        }
        let next = stored.as_ref().and_then(number).unwrap_or(0).max(highest + 1);
        Self { key, stored, next, is_used: false }
    }

    pub(crate) fn next(&mut self) -> Option<Value> {
        let id = i32::try_from(self.next).ok()?;
        self.next += 1;
        self.is_used = true;
        Some(variant::id_to_text(id).into())
    }

    /// The value of the counter in the map after the ids taken, if any were.
    pub(crate) fn finish(&self) -> Option<Value> {
        let after = variant::id_to_text(i32::try_from(self.next).ok()?);
        self.is_used.then(|| after.into())
    }

    fn change(self) -> Option<Change> {
        let after = variant::id_to_text(i32::try_from(self.next).ok()?).into();
        let path = vec!["world".into(), self.key.into()];
        self.is_used.then_some(Change::Value { path, before: self.stored, after: Some(after) })
    }
}

/// Writes replaced textures into the map and lists their packs in it (REQ-017).
pub fn write_replacements(map: &MapFile, library: &Library, replaced: &[Replaced]) -> Edit {
    let mut changes = Vec::new();
    let Some(levels) = map.document()["world"]["levels"].as_object() else {
        return Edit::default();
    };
    for (key, level) in levels {
        let path = vec!["world".to_owned(), "levels".to_owned(), key.clone()];
        find_textures(level, path, replaced, &mut changes);
    }
    if changes.is_empty() {
        return Edit::default();
    }
    changes.extend(list_packs(map, library, replaced.iter().map(|r| &r.chosen)));
    Edit { changes }
}

/// Adds the packs of textures to the list of the map, as far as they are not there yet.
fn list_packs<'a>(
    map: &MapFile,
    library: &Library,
    textures: impl IntoIterator<Item = &'a TextureRef>,
) -> Vec<Change> {
    let mut changes = Vec::new();
    let listed: BTreeSet<&str> = map.header.packs.iter().map(|pack| pack.id.as_str()).collect();
    let new: BTreeSet<&str> = textures
        .into_iter()
        .filter_map(|texture| match texture.source() {
            Source::Pack(id) if !listed.contains(id) => Some(id),
            _ => None,
        })
        .collect();
    let path = |keys: &[&str]| keys.iter().map(|key| (*key).to_owned()).collect();
    let manifest = map.document()["header"].get("asset_manifest");
    let known = manifest.and_then(Value::as_array).map(Vec::len);
    if known.is_none() && !new.is_empty() {
        changes.push(Change::Value {
            path: path(&["header", "asset_manifest"]),
            before: manifest.cloned(),
            after: Some(Value::Array(Vec::new())),
        });
    }
    let entries = new.iter().filter_map(|id| library.pack(id)?.manifest_entry());
    for (number, entry) in entries.enumerate() {
        let at = (known.unwrap_or(0) + number).to_string();
        changes.push(Change::Value {
            path: path(&["header", "asset_manifest", &at]),
            before: None,
            after: Some(entry),
        });
    }
    changes
}

/// Every place in a level that names one of the textures.
fn find_textures(value: &Value, path: Vec<String>, replaced: &[Replaced], out: &mut Vec<Change>) {
    let with = |key: &str| {
        let mut path = path.clone();
        path.push(key.to_owned());
        path
    };
    match value {
        Value::Array(list) => {
            for (at, item) in list.iter().enumerate() {
                find_textures(item, with(&at.to_string()), replaced, out);
            }
        }
        Value::Object(object) => {
            let (parent, above) = (path.last(), path.iter().rev().nth(1));
            let is_lookup = parent.is_some_and(|key| key == "lookup");
            let is_wall = above.is_some_and(|key| key == "walls");
            for (key, item) in object {
                let Value::String(text) = item else {
                    find_textures(item, with(key), replaced, out);
                    continue;
                };
                if key != "texture" && !key.starts_with("texture_") && !is_lookup {
                    continue;
                }
                // Without a texture only walls show something.
                let found = replaced
                    .iter()
                    .find(|r| r.missing.path() == text && (is_wall || !r.missing.is_null()));
                if let Some(found) = found {
                    out.push(Change::Value {
                        path: with(key),
                        before: Some(item.clone()),
                        after: Some(found.chosen.path().into()),
                    });
                }
            }
        }
        _ => {}
    }
}

/// Most objects of one stroke of the scatter brush.
const MAX_SCATTERED: usize = 10_000;

/// The fields of a new object in the order of the original, with a new id. Nothing for values out
/// of range or without a free id.
fn object_fields(object: &NewObject, ids: &mut Counter) -> Option<Map<String, Value>> {
    // Limits apply to new objects as well.
    let Placement { position, rotation, scale } = Motion::NONE.placement(&object.placement);
    let numbers = [position.x, position.y, rotation, scale.x, scale.y];
    if !numbers.iter().all(|n| n.is_finite()) {
        return None;
    }
    let id = ids.next()?;
    let width = scale.x.abs() * if object.mirror { -1.0 } else { 1.0 };
    let mut fields = Map::new();
    let mut set = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
    set("position", vector(position));
    set("rotation", number(rotation));
    set("scale", vector(Vec2::new(width, scale.y)));
    set("mirror", object.mirror.into());
    set("texture", object.texture.path().into());
    set("layer", object.layer.into());
    set("shadow", object.shadow.into());
    set("block_light", false.into());
    if let Some(color) = object.color {
        set("custom_color", color.to_text().into());
    }
    set("node_id", id);
    Some(fields)
}
