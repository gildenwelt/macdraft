//! Painting the terrain of a level (REQ-025, DEC-038).

use std::ops::RangeInclusive;

use serde_json::Value;

use super::{list_packs, Change, Edit, Editor};
use crate::library::Library;
use crate::map::{Level, Terrain, TRANSITION, TRANSITIONS, TRANSITION_KEY};
use crate::texture::TextureRef;
use crate::variant::{self, Vec2};

/// Map units per weight sample.
pub const SAMPLE: f64 = 64.0;
/// Size of the brush in cells, across.
pub const BRUSH_SIZES: RangeInclusive<f64> = 1.0..=64.0;
/// How fast the brush works, per second.
pub const STRENGTHS: RangeInclusive<f64> = 0.1..=20.0;
/// No step of a stroke counts longer, so that a stalled pointer does not paint at once.
const LONGEST_STEP: f64 = 0.25;

/// A soft round brush.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TerrainBrush {
    /// In map units.
    pub radius: f64,
    /// Share of the way to the slot per second, in the middle of the brush.
    pub strength: f64,
}

/// What can be switched for the terrain of a level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainSwitch {
    /// Eight instead of four slots.
    Eight,
    /// Linear instead of height blend.
    Smooth,
    /// The terrain is shown.
    Visible,
}

impl TerrainSwitch {
    fn key(self) -> &'static str {
        match self {
            Self::Eight => "expand_slots",
            Self::Smooth => "smooth_blending",
            Self::Visible => "enabled",
        }
    }
}

/// The weights of a level while they are painted, as fractions, so that small steps are not lost
/// by rounding.
#[derive(Debug, Clone, PartialEq)]
pub struct TerrainWeights {
    level: u32,
    width: usize,
    height: usize,
    /// Four or eight.
    slots: usize,
    /// Row by row, `slots` values per sample.
    values: Vec<f32>,
}

impl TerrainWeights {
    /// The weights of a shown level, if they can be read.
    pub fn of(level: &Level, columns: u32, rows: u32) -> Option<Self> {
        let terrain = level.terrain.as_ref().filter(|t| t.enabled)?;
        let (width, height) = (columns as usize * 4, rows as usize * 4);
        let count = width.checked_mul(height)?;
        let slots = terrain.slots.len();
        let groups = slots / 4;
        if groups == 0 || terrain.weights.len() != groups {
            return None;
        }
        if terrain.weights.iter().any(|w| w.len() != count * 4) {
            return None;
        }
        let mut values = vec![0.0; count * slots];
        for (group, bytes) in terrain.weights.iter().enumerate() {
            for (sample, weights) in bytes.chunks_exact(4).enumerate() {
                for (channel, weight) in weights.iter().enumerate() {
                    values[sample * slots + group * 4 + channel] = f32::from(*weight) / 255.0;
                }
            }
        }
        Some(Self { level: level.index, width, height, slots, values })
    }

    pub fn level(&self) -> u32 {
        self.level
    }

    /// Moves the weights under the brush towards `slot` for the time given. Returns `false` if
    /// nothing changed.
    pub fn dab(&mut self, slot: usize, at: Vec2, brush: &TerrainBrush, seconds: f64) -> bool {
        let seconds = seconds.clamp(0.0, LONGEST_STEP);
        let radius = brush.radius.clamp(SAMPLE / 2.0, BRUSH_SIZES.end() * 128.0);
        let strength = brush.strength.clamp(*STRENGTHS.start(), *STRENGTHS.end());
        let is_finite = at.x.is_finite() && at.y.is_finite();
        if slot >= self.slots || seconds <= 0.0 || !is_finite {
            return false;
        }
        // Sample i has its centre at (i + 0.5) samples.
        let range = |centre: f64, count: usize| {
            let first = ((centre - radius) / SAMPLE - 0.5).ceil().max(0.0);
            let last = ((centre + radius) / SAMPLE - 0.5).floor().min(count as f64 - 1.0);
            (first <= last).then_some(first as usize..=last as usize)
        };
        let (Some(columns), Some(rows)) = (range(at.x, self.width), range(at.y, self.height))
        else {
            return false;
        };
        let mut changed = false;
        for row in rows {
            for column in columns.clone() {
                let centre = Vec2::new(column as f64 + 0.5, row as f64 + 0.5) * SAMPLE;
                let t = (1.0 - (centre - at).length() / radius).clamp(0.0, 1.0);
                let amount = (t * t * (3.0 - 2.0 * t) * strength * seconds).min(1.0) as f32;
                if amount <= 0.0 {
                    continue;
                }
                let first = (row * self.width + column) * self.slots;
                for (at, value) in self.values[first..first + self.slots].iter_mut().enumerate() {
                    let target = if at == slot { 1.0 } else { 0.0 };
                    *value += (target - *value) * amount;
                }
                changed = true;
            }
        }
        changed
    }

    /// Four bytes per sample, for slots 1 to 4 and then for slots 5 to 8.
    pub fn bytes(&self) -> Vec<Vec<u8>> {
        (0..self.slots / 4)
            .map(|group| {
                self.values
                    .chunks_exact(self.slots)
                    .flat_map(|sample| &sample[group * 4..group * 4 + 4])
                    .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
                    .collect()
            })
            .collect()
    }
}

impl Terrain {
    /// Shows painted weights, for the display while a stroke goes on.
    pub fn show_weights(&mut self, weights: &TerrainWeights) {
        let bytes = weights.bytes();
        for (at, slot) in self.slots.iter_mut().enumerate() {
            let (group, channel) = (at / 4, at % 4);
            slot.used = bytes.get(group).is_some_and(|b| b.chunks(4).any(|w| w[channel] != 0));
        }
        self.weights = bytes;
    }
}

impl Level {
    /// See [`Terrain::show_weights`].
    pub fn show_terrain_weights(&mut self, weights: &TerrainWeights) {
        if let Some(terrain) = self.terrain.as_mut().filter(|_| weights.level == self.index) {
            terrain.show_weights(weights);
        }
    }
}

impl Editor<'_> {
    fn terrain_value(&self) -> Option<&serde_json::Map<String, Value>> {
        self.document.get("terrain")?.as_object()
    }

    /// Replaces or removes one field of the terrain.
    fn terrain_change(&self, key: &str, after: Option<Value>) -> Option<Change> {
        let before = self.terrain_value()?.get(key).cloned();
        let path = ["world", "levels", &self.level.index.to_string(), "terrain", key];
        (before != after).then(|| Change::Value {
            path: path.iter().map(|key| (*key).to_owned()).collect(),
            before,
            after,
        })
    }

    fn weight_changes(&self, groups: &[Vec<u8>]) -> Vec<Change> {
        let keys = ["splat", "splat2"];
        let values = groups.iter().map(|bytes| variant::bytes_to_text(bytes).into());
        keys.iter()
            .zip(values)
            .filter_map(|(key, value)| self.terrain_change(key, Some(value)))
            .collect()
    }

    /// Writes painted weights into the map.
    pub fn paint_terrain(&self, weights: &TerrainWeights) -> Edit {
        if weights.level != self.level.index || self.terrain_value().is_none() {
            return Edit::default();
        }
        Edit { changes: self.weight_changes(&weights.bytes()) }
    }

    /// Gives the whole level to one slot. Weights that could not be read are made anew.
    pub fn fill_terrain(&self, slot: usize) -> Edit {
        let Some(terrain) = &self.level.terrain else { return Edit::default() };
        if slot >= terrain.slots.len() || self.terrain_value().is_none() {
            return Edit::default();
        }
        let samples = self.map.world.width as usize * 4 * self.map.world.height as usize * 4;
        let groups: Vec<Vec<u8>> = (0..terrain.slots.len() / 4)
            .map(|group| {
                let mut weights = [0; 4];
                if slot / 4 == group {
                    weights[slot % 4] = 255;
                }
                weights.repeat(samples)
            })
            .collect();
        Edit { changes: self.weight_changes(&groups) }
    }

    /// Puts a texture into a slot, and its pack into the list of the map.
    pub fn set_terrain_texture(
        &self,
        library: &Library,
        slot: usize,
        texture: &TextureRef,
    ) -> Edit {
        let Some(terrain) = &self.level.terrain else { return Edit::default() };
        if slot >= terrain.slots.len() {
            return Edit::default();
        }
        let key = format!("texture_{}", slot + 1);
        let Some(change) = self.terrain_change(&key, Some(texture.path().into())) else {
            return Edit::default();
        };
        let mut changes = vec![change];
        changes.extend(list_packs(self.map, library, [texture]));
        Edit { changes }
    }

    /// The brush to paint a texture with (REQ-025). With an active brush `current`, the texture
    /// replaces its own. Without one, the brush that holds it already, else the first without a
    /// texture, else the first used nowhere, else brush 5 after switching to eight brushes. Nothing
    /// if all eight are taken. Returns the edit that puts the texture there, empty if it is there
    /// already, and the brush.
    pub fn take_terrain_slot(
        &self,
        library: &Library,
        texture: &TextureRef,
        current: Option<usize>,
    ) -> (Edit, Option<usize>) {
        let Some(terrain) = self.level.terrain.as_ref().filter(|_| self.terrain_value().is_some())
        else {
            return (Edit::default(), None);
        };
        let slots = &terrain.slots;
        let has = |slot: usize| slots[slot].texture.as_ref() == Some(texture);
        let mut changes = Vec::new();
        let slot = match current.filter(|slot| *slot < slots.len()) {
            Some(slot) if has(slot) => return (Edit::default(), Some(slot)),
            Some(slot) => slot,
            None => {
                if let Some(slot) = (0..slots.len()).find(|slot| has(*slot)) {
                    return (Edit::default(), Some(slot));
                }
                let free = slots.iter().position(|slot| slot.texture.is_none());
                match free.or_else(|| slots.iter().position(|slot| !slot.used)) {
                    Some(slot) => slot,
                    None if slots.len() == 4 => {
                        changes.extend(self.set_terrain_switch(TerrainSwitch::Eight, true).changes);
                        4
                    }
                    None => return (Edit::default(), None),
                }
            }
        };
        let key = format!("texture_{}", slot + 1);
        changes.extend(self.terrain_change(&key, Some(texture.path().into())));
        changes.extend(list_packs(self.map, library, [texture]));
        (Edit { changes }, Some(slot))
    }

    /// Whether every brush holds a texture that is painted somewhere, so that a new texture finds
    /// no place without replacing one.
    pub fn terrain_is_full(&self) -> bool {
        let slots = self.level.terrain.as_ref().map_or(&[][..], |t| &t.slots[..]);
        slots.len() == 8 && slots.iter().all(|slot| slot.texture.is_some() && slot.used)
    }

    /// The width of the transition between the strongest textures (DEC-039), in thousandths. The
    /// usual width removes the field, so that maps untouched by it stay as they are.
    pub fn set_terrain_transition(&self, width: f32) -> Edit {
        let width = (f64::from(width.clamp(*TRANSITIONS.start(), *TRANSITIONS.end())) * 1000.0)
            .round()
            / 1000.0;
        let usual = (f64::from(TRANSITION) * 1000.0).round() / 1000.0;
        let after = (width != usual).then(|| width.into());
        Edit { changes: self.terrain_change(TRANSITION_KEY, after).into_iter().collect() }
    }

    /// Eight slots get empty weights for slots 5 to 8. Four slots drop them, as the original does
    /// when it saves.
    pub fn set_terrain_switch(&self, switch: TerrainSwitch, on: bool) -> Edit {
        let Some(terrain) = &self.level.terrain else { return Edit::default() };
        let mut changes: Vec<Change> =
            self.terrain_change(switch.key(), Some(on.into())).into_iter().collect();
        if switch == TerrainSwitch::Eight && !changes.is_empty() {
            let expanded = terrain.slots.len() == 8;
            if on && !expanded {
                let samples =
                    self.map.world.width as usize * 4 * self.map.world.height as usize * 4;
                let empty = variant::bytes_to_text(&vec![0; samples * 4]);
                changes.extend(self.terrain_change("splat2", Some(empty.into())));
            } else if !on {
                let keys = ["texture_5", "texture_6", "texture_7", "texture_8", "splat2"];
                changes.extend(keys.iter().filter_map(|key| self.terrain_change(key, None)));
            }
        }
        Edit { changes }
    }
}
