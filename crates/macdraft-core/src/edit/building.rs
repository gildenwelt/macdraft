//! Building floors and the walls generated from them (REQ-029).
//!
//! A shape is joined with the outlines of a level or cut out of them. Then, as in the original,
//! the floor cells in the touched rectangle follow the outlines, and the generated walls are
//! matched with the new outlines: unchanged walls stay, changed ones are replaced and keep their
//! look and doors, new ones get the look of the brush.

use std::collections::BTreeSet;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use serde_json::{Map, Value};

use super::portal::{self, Spot};
use super::{joint_number, list_packs, number, vector, vectors, Change, Counter, Edit, Editor};
use crate::geometry::{self, Bitmap, Offsets};
use crate::library::Library;
use crate::map::{BitGrid, Common, Joint, Level, List, Place, Wall, WallKind};
use crate::texture::TextureRef;
use crate::variant::{self, Color, Vec2};

/// Side of a floor cell in map units.
pub const FLOOR_CELL: f64 = 256.0;
const CAVE_CELL: f64 = 64.0;
/// Farther out nothing is drawn; it keeps the outlines within whole numbers.
const LIMIT: f64 = 16_000_000.0;
/// How far from its old place a door finds a place on a new wall, as in the original.
const PORTAL_REACH: f64 = 64.0;
/// Outlines with more points are not changed any more.
const MAX_POINTS: usize = 1 << 18;

/// What new floors and their walls look like.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildingStyle {
    pub tileset: TextureRef,
    pub floor_color: Color,
    /// Nothing for floors without walls.
    pub wall: Option<TextureRef>,
    pub wall_color: Color,
    /// Bevelled corners instead of sharp ones.
    pub bevel: bool,
}

/// A point of an outline, or the edge after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    Point(usize),
    Edge(usize),
}

/// The rectangle between two corners, clockwise on the screen.
pub fn rectangle(a: Vec2, b: Vec2) -> Vec<Vec2> {
    let (low, high) = (lowest(a, b), highest(a, b));
    vec![low, Vec2::new(high.x, low.y), high, Vec2::new(low.x, high.y)]
}

/// The ellipse within the rectangle between two corners, with as many points as in the original.
pub fn ellipse(a: Vec2, b: Vec2) -> Vec<Vec2> {
    let (low, high) = (lowest(a, b), highest(a, b));
    let size = high - low;
    if !(size.x.is_finite() && size.y.is_finite()) || size.x > LIMIT || size.y > LIMIT {
        return Vec::new();
    }
    let sides = circle_sides(size).clamp(3, 360);
    // The original computes in single precision.
    let half = [(size.x as f32) * 0.5, (size.y as f32) * 0.5];
    let centre = [low.x as f32 + half[0], low.y as f32 + half[1]];
    (0..sides)
        .map(|i| {
            let angle = i as f32 / sides as f32 * 2.0 * std::f32::consts::PI;
            let (sin, cos) = (f64::from(angle).sin() as f32, f64::from(angle).cos() as f32);
            Vec2::new(f64::from(centre[0] + cos * half[0]), f64::from(centre[1] + sin * half[1]))
        })
        .collect()
}

/// Number of points of an ellipse, as in the original.
fn circle_sides(size: Vec2) -> usize {
    let mut sides = (((size.x + size.y) / 64.0) as i64).max(24);
    if sides < 32 {
        sides = sides / 2 + 16;
    }
    ((sides as f32 * 0.24).round() as usize) * 4
}

/// The corner or edge of an outline within `reach` of a position. Corners come first.
pub fn corner_at(outlines: &[Vec<Vec2>], position: Vec2, reach: f64) -> Option<(usize, Corner)> {
    let mut best: Option<(usize, Corner, f64)> = None;
    for (number, outline) in outlines.iter().enumerate() {
        if let Some(at) = outline.iter().position(|p| (*p - position).length() <= reach) {
            return Some((number, Corner::Point(at)));
        }
        for at in 0..outline.len() {
            let (a, b) = (outline[at], outline[(at + 1) % outline.len()]);
            let distance = distance_to_segment(position, a, b);
            if distance <= reach && best.is_none_or(|(_, _, known)| distance < known) {
                best = Some((number, Corner::Edge(at), distance));
            }
        }
    }
    best.map(|(number, corner, _)| (number, corner))
}

fn distance_to_segment(point: Vec2, a: Vec2, b: Vec2) -> f64 {
    let along = b - a;
    let length = along.dot(along);
    let share = if length > 0.0 { ((point - a).dot(along) / length).clamp(0.0, 1.0) } else { 0.0 };
    (point - a.lerp(b, share)).length()
}

/// The outline of the building at a point: the smallest one around it. Nothing if that is a hole.
pub fn building_at(outlines: &[Vec<Vec2>], point: Vec2) -> Option<usize> {
    let around = outlines.iter().enumerate().filter(|(_, o)| o.len() >= 3 && is_inside(o, point));
    let (number, outline) = around.min_by(|a, b| area(a.1).abs().total_cmp(&area(b.1).abs()))?;
    (area(outline) > 0.0).then_some(number)
}

/// Twice the area of an outline; positive for areas, which run clockwise on the screen.
pub(super) fn area(outline: &[Vec2]) -> f64 {
    let count = outline.len();
    (0..count)
        .map(|at| {
            let (a, b) = (outline[at], outline[(at + 1) % count]);
            a.x * b.y - b.x * a.y
        })
        .sum()
}

/// What a building looks like.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildingLook {
    /// Tileset and colour of the floor, if a cell of it has one.
    pub floor: Option<(TextureRef, Color)>,
    /// Texture, colour and bevelled corners of its first wall, if it has one.
    pub wall: Option<(Option<TextureRef>, Color, bool)>,
}

/// The look of the building with an outline. The floor is that of the cell at `point`, or of the
/// first cell of the building with a floor.
pub fn building_look(level: &Level, width: u32, outline: usize, point: Vec2) -> BuildingLook {
    let Some(points) = level.shapes.polygons.get(outline) else {
        return BuildingLook { floor: None, wall: None };
    };
    let tiles = &level.tiles;
    let width = width as usize;
    let floor_at = |column: usize, row: usize| {
        let at = row.checked_mul(width)?.checked_add(column)?;
        let number = *tiles.cells.get(at).filter(|n| **n >= 0)?;
        let tileset = tiles.lookup.get(&number)?.clone();
        let color = tiles.colors.as_ref().and_then(|c| c.get(at).copied()).unwrap_or(Color::WHITE);
        Some((tileset, color))
    };
    let cell = |value: f64| (value / FLOOR_CELL).floor();
    let at_point = (point.x >= 0.0 && point.y >= 0.0)
        .then(|| floor_at(cell(point.x) as usize, cell(point.y) as usize))
        .flatten();
    let floor = at_point.or_else(|| {
        let (low, high) = bounds(points)?;
        let rows = cell(low.y.max(0.0)) as usize..=cell(high.y.max(0.0)) as usize;
        rows.take(4096).find_map(|row| {
            let columns = cell(low.x.max(0.0)) as usize..=cell(high.x.max(0.0)) as usize;
            columns.take(4096).find_map(|column| {
                let corner =
                    Vec2::new(column as f64, row as f64) * FLOOR_CELL + Vec2::new(0.5, 0.5);
                overlaps_cell(points, corner, FLOOR_CELL - 1.0)
                    .then(|| floor_at(column, row))
                    .flatten()
            })
        })
    });
    let walls = level
        .shapes
        .walls
        .iter()
        .filter_map(|id| level.walls.iter().find(|w| w.common.node_id == Some(*id)));
    let wall = walls
        .filter(|wall| lies_on(&wall.points, points))
        .map(|wall| (wall.texture.clone(), wall.color, wall.joint == Joint::Bevel))
        .next();
    BuildingLook { floor, wall }
}

/// Whether every point of a wall lies on an outline.
fn lies_on(wall: &[Vec2], outline: &[Vec2]) -> bool {
    let count = outline.len();
    !wall.is_empty()
        && wall.iter().all(|p| {
            (0..count)
                .any(|at| distance_to_segment(*p, outline[at], outline[(at + 1) % count]) <= 1.0)
        })
}

/// The outlines after a change, and how they came about.
struct Reshaped {
    outlines: Vec<Vec<Vec2>>,
    /// Cells within this rectangle follow the outlines.
    touched: (Vec2, Vec2),
    /// New walls only touch this shape. Nothing means anywhere.
    newest: Option<Vec<Vec2>>,
}

impl Editor<'_> {
    /// Joins a shape with the floors of the level, or cuts it out of them.
    pub fn draw_building(
        &self,
        library: &Library,
        points: &[Vec2],
        subtract: bool,
        style: &BuildingStyle,
    ) -> Edit {
        let Some(shape) = whole(points).filter(|shape| shape.len() >= 3) else {
            return Edit::default();
        };
        let Some(outlines) = overlay(&self.level.shapes.polygons, &shape, subtract) else {
            return Edit::default();
        };
        let Some(touched) = bounds(&shape) else { return Edit::default() };
        let newest = (!subtract).then_some(shape);
        self.rebuild(library, Reshaped { outlines, touched, newest }, style)
    }

    /// Replaces all floors and generated walls of the level by `outlines`, as the map wizard does
    /// (REQ-044). Every new wall gets the look of the style.
    pub(super) fn replace_buildings(
        &self,
        library: &Library,
        outlines: Vec<Vec<Vec2>>,
        style: &BuildingStyle,
    ) -> Edit {
        let (width, height) = (f64::from(self.map.world.width), f64::from(self.map.world.height));
        let touched = (Vec2::new(0.0, 0.0), Vec2::new(width, height) * FLOOR_CELL);
        self.rebuild(library, Reshaped { outlines, touched, newest: None }, style)
    }

    /// Moves a corner of an outline, or adds one on an edge and moves it.
    pub fn move_corner(
        &self,
        library: &Library,
        outline: usize,
        corner: Corner,
        to: Vec2,
        style: &BuildingStyle,
    ) -> Edit {
        let mut outlines = self.level.shapes.polygons.clone();
        let Some(points) = outlines.get_mut(outline) else { return Edit::default() };
        let Some(before) = bounds(points) else { return Edit::default() };
        let Some(to) = whole(&[to]).and_then(|to| to.first().copied()) else {
            return Edit::default();
        };
        match corner {
            Corner::Point(at) if at < points.len() => points[at] = to,
            Corner::Edge(at) if at < points.len() => points.insert(at + 1, to),
            _ => return Edit::default(),
        }
        let touched = (lowest(before.0, to), highest(before.1, to));
        self.rebuild(library, Reshaped { outlines, touched, newest: None }, style)
    }

    /// Removes a corner of an outline, or the whole outline if it has three.
    pub fn remove_corner(
        &self,
        library: &Library,
        outline: usize,
        at: usize,
        style: &BuildingStyle,
    ) -> Edit {
        let mut outlines = self.level.shapes.polygons.clone();
        let Some(points) = outlines.get_mut(outline).filter(|points| at < points.len()) else {
            return Edit::default();
        };
        let Some(touched) = bounds(points) else { return Edit::default() };
        if points.len() <= 3 {
            outlines.remove(outline);
        } else {
            points.remove(at);
        }
        self.rebuild(library, Reshaped { outlines, touched, newest: None }, style)
    }

    /// Gives the floor of a building, or its walls, the look of a brush. Walls are removed for a
    /// brush without one, and made for a building without them.
    pub fn restyle_building(
        &self,
        library: &Library,
        outline: usize,
        style: &BuildingStyle,
        floor: bool,
        walls: bool,
    ) -> Edit {
        self.restyled(library, outline, style, floor, walls).unwrap_or_default()
    }

    fn restyled(
        &self,
        library: &Library,
        outline: usize,
        style: &BuildingStyle,
        floor: bool,
        walls: bool,
    ) -> Option<Edit> {
        let points = self.level.shapes.polygons.get(outline)?;
        let level_key = self.level.index.to_string();
        let path = |key: &str| {
            vec!["world".to_owned(), "levels".to_owned(), level_key.clone(), key.to_owned()]
        };
        let mut changes = Vec::new();
        let mut new_texture = None;
        if walls {
            let generated = self.generated();
            let ours: Vec<bool> = generated.iter().map(|w| lies_on(&w.points, points)).collect();
            let joint = if style.bevel { Joint::Bevel } else { Joint::Sharp };
            let matched = match &style.wall {
                Some(texture) if ours.contains(&true) => {
                    let list = self.list(List::Walls);
                    for wall in generated.iter().zip(&ours).filter(|(_, o)| **o).map(|(w, _)| w) {
                        let before = list.get(wall.at)?;
                        let mut after = before.clone();
                        let fields = after.as_object_mut()?;
                        fields.insert("texture".into(), texture.path().into());
                        fields.insert("color".into(), style.wall_color.to_text().into());
                        fields.insert("joint".into(), joint_number(joint).into());
                        if after != *before {
                            changes.push(Change::Element {
                                level: self.level.index,
                                place: Place::new(List::Walls, wall.at),
                                before: Some(before.clone()),
                                after: Some(after),
                            });
                            new_texture = Some(texture.clone());
                        }
                    }
                    None
                }
                Some(texture) => {
                    let mut ids = Counter::new(self.map, "next_node_id", "node_id");
                    let mut new_walls = Vec::new();
                    for (line, closed) in self.wall_lines(std::slice::from_ref(points))? {
                        let look = Some(texture.clone());
                        let made =
                            self.fresh_wall(line, closed, look, style.wall_color, joint, &mut ids)?;
                        new_walls.push(made);
                    }
                    if new_walls.is_empty() {
                        None
                    } else {
                        let kept = vec![true; generated.len()];
                        let matched =
                            self.walls_changed(generated, kept, Vec::new(), new_walls, None)?;
                        changes.extend(ids.change());
                        new_texture = Some(texture.clone());
                        Some(matched)
                    }
                }
                None if ours.contains(&true) => {
                    let removed = generated.iter().zip(&ours).filter(|(_, o)| **o).map(|(w, _)| *w);
                    let removed = removed.collect();
                    let kept = ours.iter().map(|o| !o).collect();
                    Some(self.walls_changed(generated, kept, removed, Vec::new(), None)?)
                }
                None => None,
            };
            if let Some(matched) = matched {
                let mut all = matched.changes;
                all.append(&mut changes);
                changes = all;
                let before = self.document.get("shapes").cloned();
                let mut shapes = match &before {
                    Some(Value::Object(fields)) => fields.clone(),
                    _ => Map::new(),
                };
                let ids = matched.ids.iter().map(|id| Value::from(*id)).collect();
                shapes.insert("walls".into(), Value::Array(ids));
                changes.push(Change::Value {
                    path: path("shapes"),
                    before,
                    after: Some(Value::Object(shapes)),
                });
            }
        }
        if floor {
            let before = self.document.get("tiles").cloned();
            let tiles = self.floor_cells(
                bounds(points)?,
                std::slice::from_ref(points),
                style,
                before.as_ref(),
                true,
            );
            if before.as_ref() != Some(&tiles) {
                changes.push(Change::Value { path: path("tiles"), before, after: Some(tiles) });
            }
        }
        if changes.is_empty() {
            return None;
        }
        let tileset = floor.then_some(&style.tileset);
        changes.extend(list_packs(
            self.map,
            library,
            tileset.into_iter().chain(new_texture.as_ref()),
        ));
        Some(Edit { changes })
    }

    fn rebuild(&self, library: &Library, change: Reshaped, style: &BuildingStyle) -> Edit {
        self.rebuilt(library, change, style).unwrap_or_default()
    }

    fn rebuilt(&self, library: &Library, change: Reshaped, style: &BuildingStyle) -> Option<Edit> {
        if change.outlines.iter().map(Vec::len).sum::<usize>() > MAX_POINTS {
            return None;
        }
        let level_key = self.level.index.to_string();
        let path = |key: &str| {
            vec!["world".to_owned(), "levels".to_owned(), level_key.clone(), key.to_owned()]
        };
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let walls = self.match_walls(&change, style, &mut ids)?;

        let mut changes = walls.changes;
        let shapes_before = self.document.get("shapes").cloned();
        let mut shapes = match &shapes_before {
            Some(Value::Object(fields)) => fields.clone(),
            _ => Map::new(),
        };
        let polygons = change.outlines.iter().map(|outline| vectors(outline)).collect();
        shapes.insert("polygons".into(), Value::Array(polygons));
        let ids_list = walls.ids.iter().map(|id| Value::from(*id)).collect();
        shapes.insert("walls".into(), Value::Array(ids_list));
        let shapes = Value::Object(shapes);
        if shapes_before.as_ref() != Some(&shapes) {
            changes.push(Change::Value {
                path: path("shapes"),
                before: shapes_before,
                after: Some(shapes),
            });
        }

        let tiles_before = self.document.get("tiles").cloned();
        let tiles =
            self.floor_cells(change.touched, &change.outlines, style, tiles_before.as_ref(), false);
        if tiles_before.as_ref() != Some(&tiles) {
            changes.push(Change::Value {
                path: path("tiles"),
                before: tiles_before,
                after: Some(tiles),
            });
        }
        if changes.is_empty() {
            return None;
        }
        changes.extend(ids.change());
        let textures = [Some(&style.tileset), walls.new_texture.as_ref()];
        changes.extend(list_packs(self.map, library, textures.into_iter().flatten()));
        Some(Edit { changes })
    }

    /// The cells in the touched rectangle: those an outline reaches get the tileset of the brush.
    /// When `restyle` is set, only cells that have a floor change, and the others stay as they are.
    fn floor_cells(
        &self,
        touched: (Vec2, Vec2),
        outlines: &[Vec<Vec2>],
        style: &BuildingStyle,
        before: Option<&Value>,
        restyle: bool,
    ) -> Value {
        let (width, height) = (self.map.world.width as usize, self.map.world.height as usize);
        let count = width * height;
        let mut tiles = match before {
            Some(Value::Object(fields)) => fields.clone(),
            _ => Map::new(),
        };
        let mut cells = self.level.tiles.cells.clone();
        if cells.len() != count {
            cells = vec![-1; count];
        }
        let mut colors: Vec<Value> = match tiles.get("colors") {
            Some(Value::Array(colors)) if colors.len() == count => colors.clone(),
            // Files without colours are older than tinted floors.
            _ => vec![Value::String(Color::WHITE.to_text()); count],
        };
        let mut lookup = match tiles.get("lookup") {
            Some(Value::Object(lookup)) => lookup.clone(),
            _ => Map::new(),
        };
        let number = lookup
            .iter()
            .find(|(_, path)| path.as_str() == Some(style.tileset.path()))
            .and_then(|(key, _)| key.parse::<i32>().ok());
        let number = number.unwrap_or_else(|| {
            let free =
                lookup.keys().filter_map(|key| key.parse::<i32>().ok()).max().map_or(0, |n| n + 1);
            lookup.insert(free.to_string(), style.tileset.path().into());
            free
        });
        let (low, high) = touched;
        let first =
            |value: f64, end: usize| ((value / FLOOR_CELL).floor().max(0.0) as usize).min(end);
        let last =
            |value: f64, end: usize| ((value / FLOOR_CELL).ceil().max(0.0) as usize).min(end);
        let mut is_changed = false;
        for row in first(low.y, height)..last(high.y, height) {
            for column in first(low.x, width)..last(high.x, width) {
                let corner =
                    Vec2::new(column as f64, row as f64) * FLOOR_CELL + Vec2::new(0.5, 0.5);
                let size = FLOOR_CELL - 1.0;
                let has_floor = outlines.iter().any(|o| overlaps_cell(o, corner, size));
                let at = row * width + column;
                if restyle && !(has_floor && cells[at] != -1) {
                    continue;
                }
                cells[at] = if has_floor { number } else { -1 };
                colors[at] = Value::String(style.floor_color.to_text());
                is_changed = true;
            }
        }
        if !is_changed && before.is_some() {
            return before.cloned().unwrap_or(Value::Null);
        }
        let cells = format!(
            "PoolIntArray( {} )",
            cells.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
        );
        tiles.insert("cells".into(), cells.into());
        tiles.insert("colors".into(), Value::Array(colors));
        tiles.insert("lookup".into(), Value::Object(lookup));
        Value::Object(tiles)
    }

    /// The walls generated from the outlines, in the order of their ids.
    fn generated(&self) -> Vec<&Wall> {
        let walls = &self.level.walls;
        let found = |id: &i32| walls.iter().find(|w| w.common.node_id == Some(*id));
        self.level.shapes.walls.iter().filter_map(found).collect()
    }

    /// Walls of the new outlines, in the way of the original.
    fn match_walls(
        &self,
        change: &Reshaped,
        style: &BuildingStyle,
        ids: &mut Counter,
    ) -> Option<Matched> {
        let generated = self.generated();
        let mut kept: Vec<bool> = vec![false; generated.len()];
        let mut new_walls: Vec<(Wall, Value)> = Vec::new();
        let mut new_texture = None;
        let joint = if style.bevel { Joint::Bevel } else { Joint::Sharp };

        for (points, closed) in self.wall_lines(&change.outlines)? {
            let same_length = |wall: &&Wall| wall.points.len() == points.len();
            let shared = |wall: &Wall| points.iter().filter(|p| wall.points.contains(p)).count();
            // The first wall of the same length that shares a point decides.
            let old = generated.iter().enumerate().find(|(_, w)| same_length(w) && shared(w) > 0);
            let fresh = new_walls.iter().find(|(w, _)| same_length(&w) && shared(w) > 0);
            let look = match (old, fresh) {
                (Some((at, wall)), _) => {
                    let distinct: Vec<&Vec2> = dedup(&points);
                    if distinct.iter().all(|p| wall.points.contains(p)) {
                        kept[at] = true;
                        continue;
                    }
                    Some((wall.texture.clone(), wall.color))
                }
                (None, Some((wall, _))) => Some((wall.texture.clone(), wall.color)),
                (None, None) => {
                    let touches = change.newest.as_ref().is_none_or(|newest| {
                        newest.iter().any(|p| is_inside(&points, *p))
                            || points.iter().any(|p| is_inside(newest, *p))
                    });
                    match &style.wall {
                        Some(texture) if touches => {
                            new_texture = Some(texture.clone());
                            Some((Some(texture.clone()), style.wall_color))
                        }
                        _ => None,
                    }
                }
            };
            let Some((texture, color)) = look else { continue };
            new_walls.push(self.fresh_wall(points, closed, texture, color, joint, ids)?);
        }

        let removed: Vec<&Wall> =
            generated.iter().zip(&kept).filter(|(_, kept)| !**kept).map(|(w, _)| *w).collect();
        self.walls_changed(generated, kept, removed, new_walls, new_texture)
    }

    /// A generated wall along a line, with a new id.
    fn fresh_wall(
        &self,
        points: Vec<Vec2>,
        closed: bool,
        texture: Option<TextureRef>,
        color: Color,
        joint: Joint,
        ids: &mut Counter,
    ) -> Option<(Wall, Value)> {
        let shadow = self.map.world.wall_shadow;
        let id = ids.next()?;
        let node_id = variant::parse_id(id.as_str()?);
        let mut fields = Map::new();
        let mut set = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        set("points", vectors(&points));
        set("texture", texture.as_ref().map_or(Value::Null, |t| t.path().into()));
        set("color", color.to_text().into());
        set("loop", closed.into());
        set("type", 0.into());
        set("joint", joint_number(joint).into());
        set("normalize_uv", true.into());
        set("shadow", shadow.into());
        set("node_id", id);
        set("portals", Value::Array(Vec::new()));
        let wall = Wall {
            at: 0,
            common: Common { node_id, ..Common::default() },
            points,
            texture,
            color,
            closed,
            kind: WallKind::Building,
            joint,
            normalize_uv: true,
            shadow,
            portals: Vec::new(),
            opacity: 1.0,
        };
        Some((wall, Value::Object(fields)))
    }

    /// Removes the replaced walls, adds the new ones and puts the doors of the replaced ones on
    /// the walls nearby.
    fn walls_changed(
        &self,
        generated: Vec<&Wall>,
        kept: Vec<bool>,
        removed: Vec<&Wall>,
        new_walls: Vec<(Wall, Value)>,
        new_texture: Option<TextureRef>,
    ) -> Option<Matched> {
        let list = self.list(List::Walls);
        let is_removed = |at: usize| removed.iter().any(|wall| wall.at == at);
        // The walls as they will be, with their final places.
        let mut level = self.level.clone();
        let mut values: Vec<Option<Value>> = Vec::new();
        let mut walls = Vec::new();
        for wall in &self.level.walls {
            if !is_removed(wall.at) {
                let mut wall = wall.clone();
                wall.at = walls.len();
                walls.push(wall);
                values.push(None);
            }
        }
        let first_new = walls.len();
        for (mut wall, value) in new_walls.iter().cloned() {
            wall.at = walls.len();
            walls.push(wall);
            values.push(Some(value));
        }
        level.walls = walls;

        for wall in &removed {
            let Some(Value::Object(fields)) = list.get(wall.at) else { continue };
            let Some(Value::Array(portals)) = fields.get("portals") else { continue };
            for (portal, value) in wall.portals.iter().zip(portals) {
                let reach = PORTAL_REACH;
                let found = portal::spot(
                    &level,
                    portal.placement.position,
                    reach,
                    portal.radius,
                    false,
                    None,
                );
                let Some(spot) = found else { continue };
                let Some(target) = level.walls.get(spot.wall) else { continue };
                let Some(wall_id) = target.common.node_id else { continue };
                let mut moved = value.clone();
                let Some(fields) = moved.as_object_mut() else { continue };
                place_portal(fields, &spot, portal.is_flipped(), self.map.world.format, wall_id);
                let mut shown = portal.clone();
                shown.placement.position = spot.position;
                shown.direction = spot.direction;
                shown.at = level.walls[spot.wall].portals.len();
                level.walls[spot.wall].portals.push(shown);
                let value = values[spot.wall].get_or_insert_with(|| {
                    let old = self.level.walls.iter().filter(|w| !is_removed(w.at)).nth(spot.wall);
                    old.and_then(|w| list.get(w.at)).cloned().unwrap_or(Value::Null)
                });
                let Some(Value::Array(portals)) = value
                    .as_object_mut()
                    .map(|f| f.entry("portals").or_insert(Value::Array(Vec::new())))
                else {
                    continue;
                };
                portals.push(moved);
            }
        }

        let mut changes = Vec::new();
        for wall in removed.iter().map(|w| w.at).collect::<BTreeSet<_>>().iter().rev() {
            let value = list.get(*wall)?;
            changes.push(self.removal(Place::new(List::Walls, *wall), value));
        }
        for (at, value) in values.iter().enumerate().take(first_new) {
            let Some(after) = value else { continue };
            let old = self.level.walls.iter().filter(|w| !is_removed(w.at)).nth(at)?;
            let before = list.get(old.at)?;
            changes.push(Change::Element {
                level: self.level.index,
                place: Place::new(List::Walls, at),
                before: Some(before.clone()),
                after: Some(after.clone()),
            });
        }
        for (at, value) in values.iter().enumerate().skip(first_new) {
            let value = value.clone()?;
            changes.push(self.insertion(Place::new(List::Walls, at), value));
        }

        let mut ids: Vec<i32> = generated
            .iter()
            .zip(&kept)
            .filter(|(_, kept)| **kept)
            .filter_map(|(wall, _)| wall.common.node_id)
            .collect();
        ids.extend(new_walls.iter().filter_map(|(wall, _)| wall.common.node_id));
        Some(Matched { changes, ids, new_texture })
    }

    /// The lines of the walls along the outlines, without the parts inside the cave.
    fn wall_lines(&self, outlines: &[Vec<Vec2>]) -> Option<Vec<(Vec<Vec2>, bool)>> {
        wall_lines_in(outlines, &self.cave_areas())
    }

    /// Cuts the generated walls anew where a cave has these areas. Unlike in the original, every
    /// piece keeps the look of the walls of its outline (DEC-042); outlines without walls get none.
    /// Returns the changes of the walls and of the list of generated walls.
    pub(super) fn reclip_walls(&self, caves: &[Vec<Vec2>]) -> Option<Vec<Change>> {
        let generated = self.generated();
        let mut kept = vec![true; generated.len()];
        let mut new_walls = Vec::new();
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        for outline in &self.level.shapes.polygons {
            let ours: Vec<usize> = (0..generated.len())
                .filter(|at| lies_on(&generated[*at].points, outline))
                .collect();
            let Some(first) = ours.first().map(|at| generated[*at]) else { continue };
            let mut still = vec![false; ours.len()];
            for (points, closed) in wall_lines_in(std::slice::from_ref(outline), caves)? {
                let distinct = dedup(&points);
                let same = ours.iter().position(|at| {
                    let wall = generated[*at];
                    wall.points.len() == points.len()
                        && distinct.iter().all(|p| wall.points.contains(p))
                });
                if let Some(same) = same {
                    still[same] = true;
                    continue;
                }
                // The wall that shares most points with the piece gives its look.
                let shared =
                    |wall: &Wall| points.iter().filter(|p| wall.points.contains(p)).count();
                let look = ours.iter().map(|at| generated[*at]).max_by_key(|w| shared(w));
                let look = look.unwrap_or(first);
                let made = self.fresh_wall(
                    points,
                    closed,
                    look.texture.clone(),
                    look.color,
                    look.joint,
                    &mut ids,
                )?;
                new_walls.push(made);
            }
            for (at, is_still) in ours.iter().zip(still) {
                kept[*at] = is_still;
            }
        }
        let removed: Vec<&Wall> =
            generated.iter().zip(&kept).filter(|(_, kept)| !**kept).map(|(w, _)| *w).collect();
        if removed.is_empty() && new_walls.is_empty() {
            return Some(Vec::new());
        }
        let matched = self.walls_changed(generated, kept, removed, new_walls, None)?;
        let mut changes = matched.changes;
        let before = self.document.get("shapes").cloned();
        let mut shapes = match &before {
            Some(Value::Object(fields)) => fields.clone(),
            _ => Map::new(),
        };
        let list = matched.ids.iter().map(|id| Value::from(*id)).collect();
        shapes.insert("walls".into(), Value::Array(list));
        let path = ["world", "levels", &self.level.index.to_string(), "shapes"];
        changes.push(Change::Value {
            path: path.iter().map(|key| (*key).to_owned()).collect(),
            before,
            after: Some(Value::Object(shapes)),
        });
        changes.extend(ids.change());
        Some(changes)
    }
}

/// The lines of walls along outlines, without the parts inside these cave areas.
fn wall_lines_in(outlines: &[Vec<Vec2>], caves: &[Vec<Vec2>]) -> Option<Vec<(Vec<Vec2>, bool)>> {
    let outlines: Vec<Vec<Vec2>> = outlines.iter().filter(|o| o.len() >= 2).cloned().collect();
    let lines = geometry::cut_outlines(outlines, caves)?;
    Some(
        lines
            .into_iter()
            .map(|(points, closed)| {
                let points = points.iter().map(|p| Vec2::new(p.x.trunc(), p.y.trunc()));
                (points.collect::<Vec<_>>(), closed)
            })
            .filter(|(points, _)| points.len() >= 2)
            .collect(),
    )
}

impl Editor<'_> {
    /// The areas of the cave of the level.
    fn cave_areas(&self) -> Vec<Vec<Vec2>> {
        let Some(cave) = self.level.cave.as_ref().filter(|cave| !cave.bitmap.is_empty()) else {
            return Vec::new();
        };
        let offsets = self.map.world.distortion.as_ref().and_then(Offsets::new);
        cave_areas_of(&cave.bitmap, offsets.as_ref())
    }
}

/// The areas of a cave bitmap.
pub(super) fn cave_areas_of(grid: &BitGrid, offsets: Option<&Offsets>) -> Vec<Vec<Vec2>> {
    Bitmap { grid, cell: CAVE_CELL, offsets, strength: 1.0, margin: 1.0 }.outlines()
}

/// Walls that changed, and the ids of the generated walls afterwards.
struct Matched {
    changes: Vec<Change>,
    ids: Vec<i32>,
    new_texture: Option<TextureRef>,
}

/// Writes the place of a door on its new wall.
fn place_portal(fields: &mut Map<String, Value>, spot: &Spot, flip: bool, format: i32, wall: i32) {
    let angle = spot.direction.y.atan2(spot.direction.x);
    let rotation =
        if flip { super::turn(angle + std::f64::consts::PI) } else { super::turn(angle) };
    let mut set = |key: &str, value: Value| {
        if let Some(old) = fields.get_mut(key) {
            *old = value;
        } else {
            fields.insert(key.to_owned(), value);
        }
    };
    set("position", vector(spot.position));
    set("rotation", number(rotation));
    set("direction", vector(spot.direction));
    set("point_index", (spot.number as i32).into());
    set("wall_id", if format < 3 { wall.into() } else { variant::id_to_text(wall).into() });
    set("wall_distance", number(spot.number as f64 + spot.share));
}

fn dedup(points: &[Vec2]) -> Vec<&Vec2> {
    let mut distinct: Vec<&Vec2> = Vec::new();
    for point in points {
        if !distinct.contains(&point) {
            distinct.push(point);
        }
    }
    distinct
}

/// Whole numbers, as the original keeps outlines. Nothing for points that are too far out.
pub(super) fn whole(points: &[Vec2]) -> Option<Vec<Vec2>> {
    points
        .iter()
        .map(|p| {
            let fits = p.x.is_finite() && p.y.is_finite() && p.x.abs() < LIMIT && p.y.abs() < LIMIT;
            fits.then(|| Vec2::new(p.x.trunc(), p.y.trunc()))
        })
        .collect()
}

fn lowest(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x.min(b.x), a.y.min(b.y))
}

fn highest(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x.max(b.x), a.y.max(b.y))
}

pub(super) fn bounds(points: &[Vec2]) -> Option<(Vec2, Vec2)> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(low, high), p| (lowest(low, *p), highest(high, *p))))
}

/// Joins a shape with outlines, or cuts it out of them. Areas run clockwise on the screen, holes
/// the other way round.
/// The outlines of shapes joined together. Nothing if they cannot be joined.
pub(super) fn joined(shapes: &[Vec<Vec2>]) -> Option<Vec<Vec<Vec2>>> {
    shapes.iter().try_fold(Vec::new(), |outlines, shape| overlay(&outlines, shape, false))
}

fn overlay(outlines: &[Vec<Vec2>], shape: &[Vec2], subtract: bool) -> Option<Vec<Vec<Vec2>>> {
    let point = |p: &Vec2| IntPoint::new(p.x as i32, p.y as i32);
    let subject: Vec<Vec<IntPoint>> = outlines
        .iter()
        .filter(|o| o.len() >= 3)
        .map(|o| whole(o).map(|o| o.iter().map(point).collect()))
        .collect::<Option<_>>()?;
    let clip = vec![shape.iter().map(point).collect::<Vec<_>>()];
    let rule = if subtract { OverlayRule::Difference } else { OverlayRule::Union };
    let shapes = Overlay::with_contours(&subject, &clip).overlay(rule, FillRule::NonZero);
    let to_points = |contour: &Vec<IntPoint>| {
        contour.iter().map(|p| Vec2::new(f64::from(p.x), f64::from(p.y))).collect::<Vec<_>>()
    };
    Some(shapes.iter().flatten().map(to_points).filter(|o| o.len() >= 3).collect())
}

/// Whether a point lies within an outline, by counting crossings.
pub(super) fn is_inside(outline: &[Vec2], point: Vec2) -> bool {
    let mut inside = false;
    let count = outline.len();
    for at in 0..count {
        let (a, b) = (outline[at], outline[(at + count - 1) % count]);
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
    }
    inside
}

/// Whether an outline reaches a cell, as the original decides: an edge crosses a side of the cell
/// or its upper left corner lies within the outline.
fn overlaps_cell(outline: &[Vec2], corner: Vec2, size: f64) -> bool {
    let count = outline.len();
    let sides = [
        (corner, corner + Vec2::new(0.0, size)),
        (corner + Vec2::new(size, 0.0), corner + Vec2::new(size, size)),
        (corner, corner + Vec2::new(size, 0.0)),
        (corner + Vec2::new(0.0, size), corner + Vec2::new(size, size)),
    ];
    let crosses = (0..count).any(|at| {
        let (a, b) = (outline[at], outline[(at + 1) % count]);
        sides.iter().any(|(c, d)| segments_cross(a, b, *c, *d))
    });
    crosses || (count > 0 && is_inside(outline, corner))
}

pub(super) fn segments_cross(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let denominator = (d.y - c.y) * (b.x - a.x) - (d.x - c.x) * (b.y - a.y);
    if denominator == 0.0 {
        return false;
    }
    let first = ((d.x - c.x) * (a.y - c.y) - (d.y - c.y) * (a.x - c.x)) / denominator;
    let second = ((b.x - a.x) * (a.y - c.y) - (b.y - a.y) * (a.x - c.x)) / denominator;
    (0.0..=1.0).contains(&first) && (0.0..=1.0).contains(&second)
}
