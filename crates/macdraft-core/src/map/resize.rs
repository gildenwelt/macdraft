//! Changing the size of a map on every side (REQ-041), as the original does it: elements move with
//! the cells added on the left and at the top and are kept even outside of the map; the grids of
//! floors, terrain, caves and materials are copied into grids of the new size and cut.
//!
//! The document is changed field by field, so that everything else stays as it is (DEC-003).

use serde_json::{Map, Value};

use super::{MapError, MapFile};
use crate::json;
use crate::scene::CELL;
use crate::variant::{bytes_to_text, ints_to_text, parse_bytes, parse_ints, Vec2};

/// The sizes the original allows, in cells.
pub const MIN_SIZE: i64 = 8;
pub const MAX_SIZE: i64 = 128;

/// Cells to add on each side; negative numbers take cells away.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Sides {
    pub top: i32,
    pub bottom: i32,
    pub left: i32,
    pub right: i32,
}

#[derive(Debug, thiserror::Error)]
pub enum ResizeError {
    #[error("the new size {width} × {height} is outside of {MIN_SIZE} to {MAX_SIZE} cells")]
    Size { width: i64, height: i64 },
    /// A value that cannot be moved; the map is not changed rather than changed in part.
    #[error("{0} cannot be read, so the map cannot be resized")]
    Unreadable(String),
    #[error(transparent)]
    Map(#[from] MapError),
}

/// Weights of a new terrain sample: all for the first slot, as the original fills them.
const FIRST_SLOT: [u8; 4] = [255, 0, 0, 0];

impl Sides {
    /// The size of a map after the change.
    pub fn size(&self, width: u32, height: u32) -> (i64, i64) {
        let width = i64::from(width) + i64::from(self.left) + i64::from(self.right);
        let height = i64::from(height) + i64::from(self.top) + i64::from(self.bottom);
        (width, height)
    }
}

/// The map with its new size, as text. The map itself is not changed.
pub fn resized(map: &MapFile, sides: Sides) -> Result<String, ResizeError> {
    let (old_width, old_height) = (map.world.width, map.world.height);
    let (width, height) = sides.size(old_width, old_height);
    if !(MIN_SIZE..=MAX_SIZE).contains(&width) || !(MIN_SIZE..=MAX_SIZE).contains(&height) {
        return Err(ResizeError::Size { width, height });
    }
    let grid = Grid {
        old: (old_width as usize, old_height as usize),
        new: (width as usize, height as usize),
        shift: (i64::from(sides.left), i64::from(sides.top)),
    };
    let offset = Vec2::new(f64::from(sides.left), f64::from(sides.top)) * CELL;
    let mut document = map.document().clone();
    let world = document.get_mut("world").and_then(Value::as_object_mut);
    let world = world.ok_or_else(|| ResizeError::Unreadable("world".into()))?;
    world.insert("width".into(), width.into());
    world.insert("height".into(), height.into());
    if let Some(levels) = world.get_mut("levels").and_then(Value::as_object_mut) {
        for (index, level) in levels.iter_mut() {
            let Some(level) = level.as_object_mut() else { continue };
            resize_level(level, &format!("level {index}"), offset, &grid)?;
        }
    }
    let text = json::write(&document);
    // Whatever was written must be a map again.
    MapFile::from_bytes(text.as_bytes())?;
    Ok(text)
}

/// Sizes in cells, and how far the old grid moves in the new one.
struct Grid {
    old: (usize, usize),
    new: (usize, usize),
    shift: (i64, i64),
}

impl Grid {
    /// Copies the old samples into a new grid, `per_cell` samples per cell plus `margin` on every
    /// side; new samples are `empty`.
    fn copy<T: Clone>(&self, old: &[T], per_cell: usize, margin: usize, empty: T) -> Vec<T> {
        let side = |cells: usize| cells * per_cell + 2 * margin;
        let (old_width, old_height) = (side(self.old.0), side(self.old.1));
        let (new_width, new_height) = (side(self.new.0), side(self.new.1));
        let (dx, dy) = (self.shift.0 * per_cell as i64, self.shift.1 * per_cell as i64);
        let mut new = vec![empty; new_width * new_height];
        for y in 0..new_height {
            let from_y = y as i64 - dy;
            if !(0..old_height as i64).contains(&from_y) {
                continue;
            }
            for x in 0..new_width {
                let from_x = x as i64 - dx;
                if (0..old_width as i64).contains(&from_x) {
                    let from = from_y as usize * old_width + from_x as usize;
                    if let Some(value) = old.get(from) {
                        new[y * new_width + x] = value.clone();
                    }
                }
            }
        }
        new
    }

    /// A bitmap of the caves or materials: `per_cell` points per cell and a margin of one point
    /// cell, plus one more point on the far sides.
    fn bitmap(&self, bytes: &[u8], per_cell: usize) -> Vec<u8> {
        let side = |cells: usize| cells * per_cell + 3;
        let (old_width, old_height) = (side(self.old.0), side(self.old.1));
        let (new_width, new_height) = (side(self.new.0), side(self.new.1));
        let bits: Vec<bool> = (0..old_width * old_height)
            .map(|bit| bytes.get(bit / 8).is_some_and(|byte| byte >> (bit % 8) & 1 == 1))
            .collect();
        let (dx, dy) = (self.shift.0 * per_cell as i64, self.shift.1 * per_cell as i64);
        let mut new = vec![0u8; new_width * new_height / 8 + 1];
        for y in 0..new_height {
            let from_y = y as i64 - dy;
            if !(0..old_height as i64).contains(&from_y) {
                continue;
            }
            for x in 0..new_width {
                let from_x = x as i64 - dx;
                let is_set = (0..old_width as i64).contains(&from_x)
                    && bits[from_y as usize * old_width + from_x as usize];
                if is_set {
                    let bit = y * new_width + x;
                    new[bit / 8] |= 1 << (bit % 8);
                }
            }
        }
        new
    }
}

fn unreadable(path: &str) -> ResizeError {
    ResizeError::Unreadable(path.to_owned())
}

fn resize_level(
    level: &mut Map<String, Value>,
    name: &str,
    offset: Vec2,
    grid: &Grid,
) -> Result<(), ResizeError> {
    // Elements with a position.
    for list in ["objects", "paths", "lights", "texts", "patterns", "portals"] {
        if let Some(items) = level.get_mut(list).and_then(Value::as_array_mut) {
            for (number, item) in items.iter_mut().enumerate() {
                shift_field(item, "position", offset, &format!("{name}/{list}/{number}"))?;
            }
        }
    }
    if let Some(roofs) = level.get_mut("roofs").and_then(|r| r.get_mut("roofs")) {
        for (number, roof) in roofs.as_array_mut().into_iter().flatten().enumerate() {
            shift_field(roof, "position", offset, &format!("{name}/roofs/{number}"))?;
        }
    }
    // Walls have absolute points, and their doors absolute positions.
    if let Some(walls) = level.get_mut("walls").and_then(Value::as_array_mut) {
        for (number, wall) in walls.iter_mut().enumerate() {
            let path = format!("{name}/walls/{number}");
            shift_points(wall, "points", offset, &path)?;
            if let Some(portals) = wall.get_mut("portals").and_then(Value::as_array_mut) {
                for (index, portal) in portals.iter_mut().enumerate() {
                    shift_field(portal, "position", offset, &format!("{path}/portals/{index}"))?;
                }
            }
        }
    }
    if let Some(shapes) = level.get_mut("shapes") {
        if let Some(polygons) = shapes.get_mut("polygons").and_then(Value::as_array_mut) {
            for (number, polygon) in polygons.iter_mut().enumerate() {
                *polygon = shifted_list(polygon, offset)
                    .ok_or_else(|| unreadable(&format!("{name}/shapes/polygons/{number}")))?;
            }
        }
    }
    if let Some(tree) = level.get_mut("water").and_then(|water| water.get_mut("tree")) {
        shift_tree(tree, offset, &format!("{name}/water"))?;
    }
    resize_tiles(level, name, grid)?;
    resize_terrain(level, name, grid)?;
    if let Some(cave) = level.get_mut("cave").and_then(Value::as_object_mut) {
        for key in ["bitmap", "entrance_bitmap"] {
            resize_bitmap(cave, key, 4, &format!("{name}/cave/{key}"), grid)?;
        }
    }
    if let Some(layers) = level.get_mut("materials").and_then(Value::as_object_mut) {
        for (layer, materials) in layers.iter_mut() {
            for (number, material) in materials.as_array_mut().into_iter().flatten().enumerate() {
                let Some(material) = material.as_object_mut() else { continue };
                let path = format!("{name}/materials/{layer}/{number}");
                resize_bitmap(material, "bitmap", 2, &path, grid)?;
            }
        }
    }
    Ok(())
}

fn shift_field(item: &mut Value, key: &str, offset: Vec2, path: &str) -> Result<(), ResizeError> {
    let Some(value) = item.get_mut(key) else { return Ok(()) };
    let position = value.as_str().and_then(Vec2::parse).ok_or_else(|| unreadable(path))?;
    *value = (position + offset).to_text().into();
    Ok(())
}

fn shifted_list(value: &Value, offset: Vec2) -> Option<Value> {
    let points = Vec2::parse_list(value.as_str()?)?;
    let points: Vec<Vec2> = points.into_iter().map(|point| point + offset).collect();
    Some(Vec2::list_to_text(&points).into())
}

fn shift_points(item: &mut Value, key: &str, offset: Vec2, path: &str) -> Result<(), ResizeError> {
    let Some(value) = item.get_mut(key) else { return Ok(()) };
    *value = shifted_list(value, offset).ok_or_else(|| unreadable(path))?;
    Ok(())
}

/// The areas and holes of water, at any depth. The depth is bounded by the size of the file.
fn shift_tree(node: &mut Value, offset: Vec2, path: &str) -> Result<(), ResizeError> {
    let mut nodes = vec![node];
    while let Some(node) = nodes.pop() {
        let Some(node) = node.as_object_mut() else { continue };
        if let Some(polygon) = node.get_mut("polygon").filter(|p| !p.is_null()) {
            *polygon = shifted_list(polygon, offset).ok_or_else(|| unreadable(path))?;
        }
        if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
            nodes.extend(children.iter_mut());
        }
    }
    Ok(())
}

fn resize_tiles(
    level: &mut Map<String, Value>,
    name: &str,
    grid: &Grid,
) -> Result<(), ResizeError> {
    let path = format!("{name}/tiles");
    let Some(tiles) = level.get_mut("tiles") else { return Ok(()) };
    let tiles = tiles.as_object_mut().ok_or_else(|| unreadable(&path))?;
    let count = grid.old.0 * grid.old.1;
    if let Some(cells) = tiles.get_mut("cells") {
        let old = cells.as_str().and_then(parse_ints).filter(|cells| cells.len() == count);
        let old = old.ok_or_else(|| unreadable(&format!("{path}/cells")))?;
        *cells = ints_to_text(&grid.copy(&old, 1, 0, -1)).into();
    }
    if let Some(colors) = tiles.get_mut("colors") {
        let old = colors.as_array().filter(|colors| colors.len() == count);
        let old = old.ok_or_else(|| unreadable(&format!("{path}/colors")))?;
        // New cells have no floor; the colour of the first cell is as good as any.
        let empty = old.first().cloned().unwrap_or_else(|| "ffffffff".into());
        *colors = Value::Array(grid.copy(old, 1, 0, empty));
    }
    Ok(())
}

fn resize_terrain(
    level: &mut Map<String, Value>,
    name: &str,
    grid: &Grid,
) -> Result<(), ResizeError> {
    let Some(terrain) = level.get_mut("terrain").and_then(Value::as_object_mut) else {
        return Ok(());
    };
    let samples = grid.old.0 * 4 * grid.old.1 * 4;
    for (key, empty) in [("splat", FIRST_SLOT), ("splat2", [0; 4])] {
        let Some(value) = terrain.get_mut(key).filter(|v| !v.is_null()) else { continue };
        let old = value.as_str().and_then(parse_bytes).filter(|b| b.len() == samples * 4);
        let old = old.ok_or_else(|| unreadable(&format!("{name}/terrain/{key}")))?;
        let old: Vec<[u8; 4]> = old.chunks_exact(4).map(|s| [s[0], s[1], s[2], s[3]]).collect();
        let new = grid.copy(&old, 4, 0, empty);
        *value = bytes_to_text(new.as_flattened()).into();
    }
    Ok(())
}

fn resize_bitmap(
    owner: &mut Map<String, Value>,
    key: &str,
    per_cell: usize,
    path: &str,
    grid: &Grid,
) -> Result<(), ResizeError> {
    let Some(value) = owner.get_mut(key).filter(|v| !v.is_null()) else { return Ok(()) };
    let bits = (grid.old.0 * per_cell + 3) * (grid.old.1 * per_cell + 3);
    let old = value.as_str().and_then(parse_bytes).filter(|b| b.len() == bits / 8 + 1);
    let Some(old) = old else {
        // The original ignores an entrance bitmap of the wrong size, and so does macDraft.
        return if key == "entrance_bitmap" { Ok(()) } else { Err(unreadable(path)) };
    };
    *value = bytes_to_text(&grid.bitmap(&old, per_cell)).into();
    Ok(())
}
