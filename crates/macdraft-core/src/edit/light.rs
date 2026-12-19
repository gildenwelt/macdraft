//! Lights (REQ-027).

use std::ops::RangeInclusive;

use serde_json::{Map, Value};

use super::{limited, number, set, turn, vector, Counter, Edit, Editor, Motion, Places};
use crate::library::Library;
use crate::map::{Light, List};
use crate::texture::TextureRef;
use crate::variant::{Color, Vec2};

/// Radius in cells, as the original offers it.
pub const LIGHT_RANGES: RangeInclusive<f64> = 0.5..=20.0;
pub const LIGHT_INTENSITIES: RangeInclusive<f64> = 0.5..=3.0;
/// Limits for scaling, so that lights beyond the usual ones may stay there.
const SCALED_RANGES: RangeInclusive<f64> = 0.05..=200.0;

/// The shapes of the original that macDraft draws itself (DEC-022): soft, point and fragments.
pub const LIGHT_SHAPES: [&str; 3] = [
    "res://textures/lights/soft.png",
    "res://textures/lights/point.png",
    "res://textures/lights/fragments.png",
];

/// A light that does not exist yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NewLight {
    pub texture: TextureRef,
    pub position: Vec2,
    pub rotation: f64,
    pub range: f64,
    pub intensity: f64,
    pub color: Color,
    pub shadows: bool,
}

impl NewLight {
    /// What the light tool of the original starts with.
    pub fn usual(position: Vec2) -> Self {
        Self {
            texture: TextureRef::new(LIGHT_SHAPES[2]),
            position,
            rotation: 0.0,
            range: 5.0,
            intensity: 1.0,
            color: Color { a: 255, r: 0xec, g: 0xcd, b: 0x8b },
            shadows: true,
        }
    }

    /// As it would be in the map, to be shown before it is placed.
    pub fn light(&self) -> Light {
        Light {
            at: usize::MAX,
            common: Default::default(),
            position: self.position,
            rotation: self.rotation,
            range: self.range,
            intensity: self.intensity,
            color: self.color,
            texture: Some(self.texture.clone()),
            shadows: self.shadows,
        }
    }
}

impl Light {
    /// Position, turn and range after a motion; the range follows the scale.
    pub fn moved(&self, motion: &Motion) -> Light {
        let position = limited(motion.point(self.position)).filter(|_| motion.angle.is_finite());
        let Some(position) = position else { return self.clone() };
        let rotation =
            if motion.angle == 0.0 { self.rotation } else { turn(self.rotation + motion.angle) };
        let range = if motion.factor.is_finite() && motion.factor != 1.0 && self.range > 0.0 {
            let (low, high) =
                (SCALED_RANGES.start().min(self.range), SCALED_RANGES.end().max(self.range));
            (self.range * motion.factor.abs()).clamp(low, high)
        } else {
            self.range
        };
        Light { position, rotation, range, ..self.clone() }
    }
}

pub(super) fn set_moved(fields: &mut Map<String, Value>, light: &Light, motion: &Motion) {
    let moved = light.moved(motion);
    set(fields, "position", vector(light.position), vector(moved.position));
    set(fields, "rotation", number(light.rotation), number(moved.rotation));
    set(fields, "range", number(light.range), number(moved.range));
}

/// Mirrored left and right around a vertical line.
pub(super) fn set_mirrored(fields: &mut Map<String, Value>, light: &Light, line: f64) {
    let position = Vec2::new(2.0 * line - light.position.x, light.position.y);
    set(fields, "position", vector(light.position), vector(position));
    set(fields, "rotation", number(light.rotation), number(turn(-light.rotation)));
}

impl Editor<'_> {
    /// Adds a light after all others, and its pack to the list of the map. Returns its place.
    pub fn insert_light(&self, library: &Library, light: &NewLight) -> (Edit, Places) {
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let position = limited(light.position);
        let numbers = [light.rotation, light.range, light.intensity];
        let is_usable = numbers.iter().all(|n| n.is_finite());
        let (Some(position), true) = (position, is_usable) else {
            return (Edit::default(), Vec::new());
        };
        let Some(id) = ids.next() else { return (Edit::default(), Vec::new()) };
        let mut fields = Map::new();
        let mut put = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        // In the order of the original.
        put("position", vector(position));
        put("rotation", number(turn(light.rotation)));
        put("range", number(light.range.clamp(*LIGHT_RANGES.start(), *LIGHT_RANGES.end())));
        let intensity = light.intensity.clamp(*LIGHT_INTENSITIES.start(), *LIGHT_INTENSITIES.end());
        put("intensity", number(intensity));
        put("color", light.color.to_text().into());
        put("texture", light.texture.path().into());
        put("shadows", light.shadows.into());
        put("node_id", id);
        self.append(library, List::Lights, fields, ids, &light.texture)
    }
}
