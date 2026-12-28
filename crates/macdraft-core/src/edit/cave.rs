//! Digging and filling caves, and blasting their walls open (REQ-031).
//!
//! A stroke works on copies of the two bitmaps of the cave of a level. When it is finished, the
//! cave is written into the map in one step, and the walls of the buildings are cut anew where
//! the cave has changed.

use serde_json::{Map, Value};

use super::building::cave_areas_of;
use super::{list_packs, Change, Edit, Editor};
use crate::geometry::Offsets;
use crate::library::Library;
use crate::map::{BitGrid, Level};
use crate::texture::TextureRef;
use crate::variant::{self, Color, Vec2};

/// Side of a cell of the cave bitmaps in map units.
pub const CAVE_CELL: f64 = 64.0;
/// Number of brush sizes, as in the original.
pub const CAVE_SIZES: usize = 5;
/// Width of the brushes in cells, for digging and for blasting, as in the original.
const DIG_WIDTHS: [usize; CAVE_SIZES] = [3, 4, 5, 6, 11];
const BLAST_WIDTHS: [usize; CAVE_SIZES] = [3, 4, 5, 6, 7];
/// While the pointer moves less far, in map units, nothing more is painted, as in the original.
const SPACING: f64 = 32.0;
/// The colour of new caves, as in the original.
pub const CAVE_GREY: Color = Color { a: 255, r: 0x7f, g: 0x7e, b: 0x71 };
/// The texture of new caves, as in the original.
const DEFAULT_TEXTURE: &str = "res://textures/caves/colorable/floor.png";

/// Radius of the outline of the brush at the pointer, in map units.
pub fn cave_brush_radius(size: usize) -> f64 {
    (size.min(CAVE_SIZES - 1) + 1) as f64 * CAVE_CELL
}

/// The two bitmaps of a cave while a stroke paints them.
#[derive(Debug, Clone, PartialEq)]
pub struct CaveStroke {
    level: u32,
    width: u32,
    height: u32,
    bitmap: Vec<u8>,
    /// Nothing if the file has one that cannot be read.
    entrances: Option<Vec<u8>>,
    last: Option<Vec2>,
    dug: bool,
    blasted: bool,
}

impl CaveStroke {
    /// The bitmaps of the cave of a level, or empty ones for a level without a cave.
    fn new(level: &Level, columns: u32, rows: u32, has_bad_entrances: bool) -> Option<Self> {
        let width = columns.checked_mul(4)?.checked_add(3)?;
        let height = rows.checked_mul(4)?.checked_add(3)?;
        let length = (u64::from(width) * u64::from(height) / 8 + 1) as usize;
        let empty = || vec![0; length];
        let (bitmap, entrances) = match &level.cave {
            Some(cave) => {
                let entrances = cave.entrances.as_ref().map(|grid| grid.bytes().to_vec());
                let entrances = entrances.or_else(|| (!has_bad_entrances).then(empty));
                (cave.bitmap.bytes().to_vec(), entrances)
            }
            None => (empty(), Some(empty())),
        };
        if bitmap.len() != length || entrances.as_ref().is_some_and(|e| e.len() != length) {
            return None;
        }
        Some(Self {
            level: level.index,
            width,
            height,
            bitmap,
            entrances,
            last: None,
            dug: false,
            blasted: false,
        })
    }

    pub fn level(&self) -> u32 {
        self.level
    }

    /// Digs or fills the cave with a brush at a position of the map, or blasts its walls open or
    /// closes them. `set` digs or blasts. Returns whether a bit has changed.
    pub fn dab(&mut self, at: Vec2, size: usize, blast: bool, set: bool) -> bool {
        if !is_spaced(&mut self.last, at) {
            return false;
        }
        let size = size.min(CAVE_SIZES - 1);
        let width = if blast { BLAST_WIDTHS[size] } else { DIG_WIDTHS[size] };
        let grid = Grid { columns: self.width, rows: self.height, cell: CAVE_CELL, margin: 1.0 };
        let Some(bytes) = (if blast { self.entrances.as_mut() } else { Some(&mut self.bitmap) })
        else {
            return false;
        };
        let is_changed = paint_disc(bytes, grid, at, width, set);
        if blast {
            self.blasted |= is_changed;
        } else {
            self.dug |= is_changed;
        }
        is_changed
    }

    /// The bitmaps as they are now, for showing the stroke.
    pub fn grids(&self) -> (BitGrid, Option<BitGrid>) {
        let grid = |bytes: &Vec<u8>| BitGrid::new(self.width, self.height, bytes.clone());
        let bitmap = grid(&self.bitmap).unwrap_or_else(BitGrid::empty);
        (bitmap, self.entrances.as_ref().and_then(grid))
    }
}

/// Whether a position of the map is a new one and far enough from the last one that was painted,
/// which it becomes then.
pub(super) fn is_spaced(last: &mut Option<Vec2>, at: Vec2) -> bool {
    if !(at.x.is_finite() && at.y.is_finite()) {
        return false;
    }
    if last.is_some_and(|last| (last - at).length() < SPACING) {
        return false;
    }
    *last = Some(at);
    true
}

/// A bitmap of `columns` and `rows` points, one for each `cell` map units, which begins `margin`
/// cells outside the map.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grid {
    pub columns: u32,
    pub rows: u32,
    pub cell: f64,
    pub margin: f64,
}

/// Sets or clears the points of a disc of `width` points around a position of the map. The points
/// on the edge of the bitmap stay empty. Returns whether a bit has changed.
pub(super) fn paint_disc(bytes: &mut [u8], grid: Grid, at: Vec2, width: usize, set: bool) -> bool {
    let Grid { columns, rows, cell, margin } = grid;
    let middle = at * (1.0 / cell) + Vec2::new(margin, margin);
    let half = (width as f64 - 1.0) / 2.0;
    let first = |value: f64| (value - half).round();
    let (left, top) = (first(middle.x), first(middle.y));
    let (columns, rows, row_bits) = (i64::from(columns), i64::from(rows), columns as usize);
    let mut is_changed = false;
    for row in 0..width {
        for column in 0..width {
            if !is_in_brush(width, column, row) {
                continue;
            }
            let (x, y) = (left + column as f64, top + row as f64);
            if x.abs() > 1e9 || y.abs() > 1e9 {
                continue;
            }
            let (x, y) = (x as i64, y as i64);
            if x < 1 || y < 1 || x >= columns - 1 || y >= rows - 1 {
                continue;
            }
            let bit = (y as usize) * row_bits + x as usize;
            let (byte, mask) = (bit / 8, 1u8 << (bit % 8));
            let Some(value) = bytes.get_mut(byte) else { continue };
            let before = *value;
            *value = if set { before | mask } else { before & !mask };
            is_changed |= *value != before;
        }
    }
    is_changed
}

/// Whether a cell of a brush of this width lies in its disc.
fn is_in_brush(width: usize, column: usize, row: usize) -> bool {
    let middle = width as f64 / 2.0;
    let (x, y) = (column as f64 + 0.5 - middle, row as f64 + 0.5 - middle);
    let radius = middle - 0.1;
    x * x + y * y <= radius * radius
}

impl Editor<'_> {
    /// A stroke on the cave of the level. Nothing if its bitmap cannot be read; it stays as it is
    /// then.
    pub fn cave_stroke(&self) -> Option<CaveStroke> {
        let value = self.document.get("cave");
        if value.is_some() && self.level.cave.is_none() {
            return None;
        }
        let has_bad_entrances = value.and_then(|v| v.get("entrance_bitmap")).is_some()
            && self.level.cave.as_ref().is_some_and(|cave| cave.entrances.is_none());
        CaveStroke::new(self.level, self.map.world.width, self.map.world.height, has_bad_entrances)
    }

    /// Writes a stroke into the map. After digging, the walls of the buildings are cut anew.
    pub fn paint_cave(&self, stroke: &CaveStroke) -> Edit {
        if stroke.level != self.level.index || !(stroke.dug || stroke.blasted) {
            return Edit::default();
        }
        let Some(mut fields) = self.cave_fields() else { return Edit::default() };
        let mut changes = Vec::new();
        if stroke.dug {
            fields.insert("bitmap".into(), variant::bytes_to_text(&stroke.bitmap).into());
            let Some(grid) = BitGrid::new(stroke.width, stroke.height, stroke.bitmap.clone())
            else {
                return Edit::default();
            };
            let offsets = self.map.world.distortion.as_ref().and_then(Offsets::new);
            let Some(walls) = self.reclip_walls(&cave_areas_of(&grid, offsets.as_ref())) else {
                return Edit::default();
            };
            changes.extend(walls);
        }
        if let Some(entrances) = stroke.entrances.as_ref().filter(|_| stroke.blasted) {
            fields.insert("entrance_bitmap".into(), variant::bytes_to_text(entrances).into());
        }
        changes.extend(self.cave_change(fields));
        Edit { changes }
    }

    /// Replaces the cave of the level, without entrances, as the map wizard does (REQ-044).
    pub(super) fn replace_cave(&self, grid: &BitGrid) -> Edit {
        if self.document.get("cave").is_some() && self.level.cave.is_none() {
            return Edit::default();
        }
        let Some(mut fields) = self.cave_fields() else { return Edit::default() };
        let empty = vec![0; grid.bytes().len()];
        fields.insert("bitmap".into(), variant::bytes_to_text(grid.bytes()).into());
        fields.insert("entrance_bitmap".into(), variant::bytes_to_text(&empty).into());
        let offsets = self.map.world.distortion.as_ref().and_then(Offsets::new);
        let Some(mut changes) = self.reclip_walls(&cave_areas_of(grid, offsets.as_ref())) else {
            return Edit::default();
        };
        changes.extend(self.cave_change(fields));
        Edit { changes }
    }

    /// Gives the cave of the level another texture or other colours.
    pub fn set_cave_look(
        &self,
        library: &Library,
        texture: Option<&TextureRef>,
        ground_color: Color,
        wall_color: Color,
    ) -> Edit {
        if self.document.get("cave").is_some() && self.level.cave.is_none() {
            return Edit::default();
        }
        let Some(mut fields) = self.cave_fields() else { return Edit::default() };
        if let Some(texture) = texture {
            fields.insert("texture".into(), texture.path().into());
        }
        fields.insert("ground_color".into(), ground_color.to_text().into());
        fields.insert("wall_color".into(), wall_color.to_text().into());
        let mut changes: Vec<Change> = self.cave_change(fields).into_iter().collect();
        if changes.is_empty() {
            return Edit::default();
        }
        changes.extend(list_packs(self.map, library, texture));
        Edit { changes }
    }

    /// The fields of the cave, or those of a new one.
    fn cave_fields(&self) -> Option<Map<String, Value>> {
        match self.document.get("cave") {
            Some(Value::Object(fields)) => Some(fields.clone()),
            Some(_) => None,
            None => {
                let (width, height) = (self.map.world.width, self.map.world.height);
                let bits = (u64::from(width) * 4 + 3) * (u64::from(height) * 4 + 3);
                let empty = variant::bytes_to_text(&vec![0; (bits / 8 + 1) as usize]);
                let mut fields = Map::new();
                fields.insert("bitmap".into(), empty.clone().into());
                fields.insert("entrance_bitmap".into(), empty.into());
                fields.insert("ground_color".into(), CAVE_GREY.to_text().into());
                fields.insert("wall_color".into(), CAVE_GREY.to_text().into());
                fields.insert("texture".into(), DEFAULT_TEXTURE.into());
                Some(fields)
            }
        }
    }

    fn cave_change(&self, fields: Map<String, Value>) -> Option<Change> {
        let before = self.document.get("cave").cloned();
        let after = Some(Value::Object(fields));
        let path = ["world", "levels", &self.level.index.to_string(), "cave"];
        (before != after).then(|| Change::Value {
            path: path.iter().map(|key| (*key).to_owned()).collect(),
            before,
            after,
        })
    }
}
