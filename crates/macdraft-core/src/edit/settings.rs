//! Settings of the map and of its levels (REQ-046). Each change is one step to take back.

use serde_json::Value;

use super::{Change, Edit};
use crate::map::MapFile;
use crate::variant::Color;

/// The patterns of the grid, by the built-in textures of the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridStyle {
    Dashes,
    Dotted,
    NarrowLine,
    ThickLine,
}

impl GridStyle {
    pub const ALL: [Self; 4] = [Self::Dashes, Self::Dotted, Self::NarrowLine, Self::ThickLine];

    pub fn path(self) -> &'static str {
        match self {
            Self::Dashes => "res://textures/grid/dashes.png",
            Self::Dotted => "res://textures/grid/dotted_line.png",
            Self::NarrowLine => "res://textures/grid/narrow_line.png",
            Self::ThickLine => "res://textures/grid/thick_line.png",
        }
    }

    /// None for textures the original does not offer, which are kept.
    pub fn of(path: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.path() == path)
    }
}

/// The built-in wear textures of the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wear {
    Grime,
    Dust,
    Noise,
    Scratched,
}

impl Wear {
    pub const ALL: [Self; 4] = [Self::Grime, Self::Dust, Self::Noise, Self::Scratched];

    pub fn path(self) -> &'static str {
        match self {
            Self::Grime => "res://textures/wear/grime.png",
            Self::Dust => "res://textures/wear/dust.png",
            Self::Noise => "res://textures/wear/noise.png",
            Self::Scratched => "res://textures/wear/scratched.png",
        }
    }

    pub fn of(path: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|wear| wear.path() == path)
    }
}

/// Longer names are cut, the original has no limit but lists show little.
pub const MAX_LABEL: usize = 200;

fn set(map: &MapFile, path: &[&str], after: Value) -> Edit {
    let before = path.iter().try_fold(map.document(), |value, key| value.get(*key));
    // A missing parent cannot take a value.
    let parent =
        path[..path.len() - 1].iter().try_fold(map.document(), |value, key| value.get(*key));
    if before == Some(&after) || !parent.is_some_and(Value::is_object) {
        return Edit::default();
    }
    let path = path.iter().map(|key| (*key).to_owned()).collect();
    Edit { changes: vec![Change::Value { path, before: before.cloned(), after: Some(after) }] }
}

pub fn set_grid_style(map: &MapFile, style: GridStyle) -> Edit {
    set(map, &["world", "grid", "texture"], style.path().into())
}

pub fn set_grid_color(map: &MapFile, color: Color) -> Edit {
    set(map, &["world", "grid", "color"], color.to_text().into())
}

/// None takes the wear away.
pub fn set_building_wear(map: &MapFile, wear: Option<Wear>) -> Edit {
    set(map, &["world", "building_wear"], wear.map_or(Value::Null, |wear| wear.path().into()))
}

pub fn set_ambient_light(map: &MapFile, level: u32, color: Color) -> Edit {
    let level = level.to_string();
    set(map, &["world", "levels", &level, "environment", "ambient_light"], color.to_text().into())
}

/// Empty names are refused.
pub fn set_level_label(map: &MapFile, level: u32, label: &str) -> Edit {
    let label: String = label.trim().chars().take(MAX_LABEL).collect();
    if label.is_empty() {
        return Edit::default();
    }
    let level = level.to_string();
    set(map, &["world", "levels", &level, "label"], label.into())
}
