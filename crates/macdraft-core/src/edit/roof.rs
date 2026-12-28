//! Roofs (REQ-036): drawn along a ridge line, by a dragged box or point by point, and the shading
//! of all roofs of a level.

use std::ops::RangeInclusive;

use serde_json::{Map, Value};

use super::{limited, list_packs, number, vector, vectors, Change, Counter, Edit, Editor, Places};
use crate::geometry::{self, Transform};
use crate::library::Library;
use crate::map::{List, Place, Roof, RoofKind};
use crate::scene::CELL;
use crate::texture::TextureRef;
use crate::variant::Vec2;

/// From the ridge to the eave, in cells. The original also offers a tiny negative width, which
/// turns the roof inside out; macDraft starts at a tenth.
pub const ROOF_WIDTHS: RangeInclusive<f64> = 0.1..=16.0;
/// In degrees.
pub const SUN_DIRECTIONS: RangeInclusive<f64> = -180.0..=180.0;
pub const SHADE_CONTRASTS: RangeInclusive<f64> = 0.0..=1.0;
/// Roofs with more points are not drawn.
const MAX_POINTS: usize = 1 << 12;

/// What a new roof looks like.
#[derive(Debug, Clone, PartialEq)]
pub struct RoofStyle {
    /// The `tiles` file of a roof style.
    pub texture: TextureRef,
    pub kind: RoofKind,
    /// In map units.
    pub width: f64,
}

/// The settings of the roofs of a level; missing ones stay as they are.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RoofShading {
    pub shade: Option<bool>,
    /// In degrees.
    pub sun_direction: Option<f64>,
    pub contrast: Option<f64>,
}

pub(super) fn kind_number(kind: RoofKind) -> i32 {
    match kind {
        RoofKind::Gable => 0,
        RoofKind::Hip => 1,
        RoofKind::Dormer => 2,
    }
}

/// A width in map units within the range of the tool.
pub fn roof_width(width: f64) -> Option<f64> {
    let cells = width / CELL;
    cells.is_finite().then(|| cells.clamp(*ROOF_WIDTHS.start(), *ROOF_WIDTHS.end()) * CELL)
}

/// The ridge and width of a roof that covers a box, as in the original: the ridge runs through the
/// middle along the longer side, from the corner where dragging began. Nothing without an area.
pub fn roof_box(start: Vec2, end: Vec2) -> Option<(Vec<Vec2>, f64)> {
    let size = Vec2::new((end.x - start.x).abs(), (end.y - start.y).abs());
    if size.x == 0.0 || size.y == 0.0 || !(size.x.is_finite() && size.y.is_finite()) {
        return None;
    }
    let middle = start.lerp(end, 0.5);
    let ridge = if size.y > size.x {
        vec![Vec2::new(middle.x, start.y), Vec2::new(middle.x, end.y)]
    } else {
        vec![Vec2::new(start.x, middle.y), Vec2::new(end.x, middle.y)]
    };
    Some((ridge, size.x.min(size.y) * 0.5))
}

fn transform(roof: &Roof) -> Transform {
    let placement = &roof.placement;
    Transform { position: placement.position, rotation: placement.rotation, scale: placement.scale }
}

/// The eave of a roof along a ridge line, in the frame of the ridge.
pub fn roof_eave(points: &[Vec2], width: f64, kind: RoofKind) -> Vec<Vec2> {
    if points.len() > MAX_POINTS {
        return Vec::new();
    }
    geometry::roof_shape(points, width, kind).map(|shape| shape.eave).unwrap_or_default()
}

/// The eave of a roof on the map.
pub fn roof_outline(roof: &Roof) -> Vec<Vec2> {
    let transform = transform(roof);
    let eave = roof_eave(&roof.points, roof.width, roof.kind);
    eave.iter().map(|point| transform.apply(*point)).collect()
}

/// Whether a point of the map lies on a roof.
pub fn roof_contains(roof: &Roof, point: Vec2) -> bool {
    if roof.points.len() > MAX_POINTS {
        return false;
    }
    let Some(shape) = geometry::roof_shape(&roof.points, roof.width, roof.kind) else {
        return false;
    };
    let local = transform(roof).invert(point);
    shape.faces.iter().any(|face| super::building::is_inside(&face.outline, local))
}

fn fits(points: &[Vec2]) -> bool {
    (2..=MAX_POINTS).contains(&points.len())
        && points.iter().all(|point| limited(*point) == Some(*point))
        && points.windows(2).any(|pair| pair[0] != pair[1])
}

impl Editor<'_> {
    /// Adds a roof above the others, or below them with `under`, and lists its pack. Returns its
    /// place. Nothing for a ridge without length or a width out of range.
    pub fn insert_roof(
        &self,
        library: &Library,
        points: &[Vec2],
        style: &RoofStyle,
        under: bool,
    ) -> (Edit, Places) {
        let nothing = (Edit::default(), Vec::new());
        let Some(width) = roof_width(style.width).filter(|_| fits(points)) else { return nothing };
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let Some(id) = ids.next() else { return nothing };
        let mut fields = Map::new();
        let mut put = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        // In the order of the original.
        put("position", vector(Vec2::new(0.0, 0.0)));
        put("rotation", number(0.0));
        put("scale", vector(Vec2::new(1.0, 1.0)));
        put("points", vectors(points));
        put("texture", style.texture.path().into());
        put("width", number(width));
        put("type", kind_number(style.kind).into());
        put("node_id", id);
        let roof = Value::Object(fields);
        let count = self.list(List::Roofs).len();
        let place = Place::new(List::Roofs, if under { 0 } else { count });
        let mut changes = Vec::new();
        if self.document.get("roofs").and_then(|r| r.get("roofs")).is_some_and(Value::is_array) {
            changes.push(self.insertion(place, roof));
        } else {
            // A level without roofs gets their settings as the original writes them.
            let mut settings = self.roof_settings().unwrap_or_default();
            settings.insert("roofs".into(), Value::Array(vec![roof]));
            changes.push(self.roofs_change(&[], Some(Value::Object(settings))));
        }
        changes.extend(ids.change());
        changes.extend(list_packs(self.map, library, [&style.texture]));
        (Edit { changes }, vec![place])
    }

    /// Changes the shading of all roofs of the level.
    pub fn set_roof_shading(&self, shading: &RoofShading) -> Edit {
        let Some(settings) = self.roof_settings() else { return Edit::default() };
        let mut after = settings.clone();
        if let Some(shade) = shading.shade {
            after.insert("shade".into(), shade.into());
        }
        let limit = |value: f64, range: &RangeInclusive<f64>| {
            value.is_finite().then(|| value.clamp(*range.start(), *range.end()))
        };
        if let Some(direction) = shading.sun_direction.and_then(|d| limit(d, &SUN_DIRECTIONS)) {
            after.insert("sun_direction".into(), number(direction));
        }
        if let Some(contrast) = shading.contrast.and_then(|c| limit(c, &SHADE_CONTRASTS)) {
            after.insert("shade_contrast".into(), number(contrast));
        }
        let mut changes = Vec::new();
        for (key, value) in &after {
            if settings.get(key) != Some(value) {
                changes.push(self.roofs_change(&[key], Some(value.clone())));
            }
        }
        if self.document.get("roofs").is_none() && !changes.is_empty() {
            changes = vec![self.roofs_change(&[], Some(Value::Object(after)))];
        }
        Edit { changes }
    }

    /// The settings of the roofs, or those the original writes for a new level. Nothing if they
    /// are not an object.
    pub(super) fn roof_settings(&self) -> Option<Map<String, Value>> {
        match self.document.get("roofs") {
            Some(Value::Object(settings)) => Some(settings.clone()),
            Some(_) => None,
            None => {
                let mut settings = Map::new();
                settings.insert("shade".into(), true.into());
                settings.insert("shade_contrast".into(), number(0.5));
                settings.insert("sun_direction".into(), number(45.0));
                settings.insert("roofs".into(), Value::Array(Vec::new()));
                Some(settings)
            }
        }
    }

    /// A change of the roof settings, or of a value below them.
    pub(super) fn roofs_change(&self, keys: &[&str], after: Option<Value>) -> Change {
        let level = self.level.index.to_string();
        let mut path: Vec<String> =
            ["world", "levels", &level, "roofs"].iter().map(|key| (*key).to_owned()).collect();
        path.extend(keys.iter().map(|key| (*key).to_owned()));
        let before =
            keys.iter().try_fold(self.document.get("roofs"), |value, key| Some(value?.get(*key)));
        Change::Value { path, before: before.flatten().cloned(), after }
    }
}
