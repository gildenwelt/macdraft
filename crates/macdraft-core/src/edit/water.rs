//! Painting water with a brush and with shapes, and changing the look of a lake (REQ-032).
//!
//! Water is a tree of outlines: areas, holes in them, islands in the holes and so on. A shape is
//! joined with all water of the level or cut out of it, in whole map units as in the original. A
//! lake that stays as it is keeps its look; a new or changed one takes that of the brush.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::Overlay;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use serde_json::{Map, Value};

use super::building::{area, bounds, is_inside, whole};
use super::cave::{is_spaced, paint_disc, Grid};
use super::{number, vectors, Change, Edit, Editor};
use crate::geometry::{Bitmap, Offsets};
use crate::map::{BitGrid, Water, WaterNode};
use crate::variant::{Color, Vec2};

/// Number of brush sizes, as in the original.
pub const WATER_SIZES: usize = 5;
/// Width of the brushes in cells of 64 map units, as in the original.
const WIDTHS: [usize; WATER_SIZES] = [3, 4, 5, 6, 11];
/// The bitmap of a stroke begins this many cells outside the map, as in the original.
const MARGIN: u32 = 4;
const CELL: f64 = 64.0;
/// Width of the shore in cells, as the original offers it.
pub const BLEND_DISTANCES: RangeInclusive<f64> = 0.5..=4.0;
/// Trees deeper than this are not changed.
const MAX_DEPTH: usize = 64;
/// Values the original writes next to the tree in older files. They would cover the look of every
/// lake.
const OLD_LOOK: [&str; 3] = ["deep_color", "shallow_color", "blend_distance"];

/// What a lake looks like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterStyle {
    pub deep_color: Color,
    pub shallow_color: Color,
    /// In cells.
    pub blend_distance: f64,
}

impl Default for WaterStyle {
    /// As in the original.
    fn default() -> Self {
        Self {
            deep_color: Color { a: 255, r: 0x3a, g: 0xa1, b: 0x9a },
            shallow_color: Color { a: 255, r: 0x8b, g: 0xce, b: 0xb0 },
            blend_distance: 1.5,
        }
    }
}

impl WaterStyle {
    fn of(node: &WaterNode) -> Self {
        Self {
            deep_color: node.deep_color,
            shallow_color: node.shallow_color,
            blend_distance: node.blend_distance,
        }
    }

    /// The width of the shore within the range of the original, in hundredths.
    fn blend(&self) -> f64 {
        let distance = if self.blend_distance.is_finite() { self.blend_distance } else { 1.5 };
        (distance.clamp(*BLEND_DISTANCES.start(), *BLEND_DISTANCES.end()) * 100.0).round() / 100.0
    }

    fn write(&self, fields: &mut Map<String, Value>) {
        fields.insert("deep_color".into(), self.deep_color.to_text().into());
        fields.insert("shallow_color".into(), self.shallow_color.to_text().into());
        fields.insert("blend_distance".into(), number(self.blend()));
    }
}

/// Radius of the outline of the brush at the pointer, in map units.
pub fn water_brush_radius(size: usize) -> f64 {
    (size.min(WATER_SIZES - 1) + 1) as f64 * CELL
}

/// The water painted by a stroke of the brush, before it is joined with that of the level.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterStroke {
    level: u32,
    width: u32,
    height: u32,
    bits: Vec<u8>,
    last: Option<Vec2>,
    is_painted: bool,
}

impl WaterStroke {
    pub fn level(&self) -> u32 {
        self.level
    }

    pub fn is_painted(&self) -> bool {
        self.is_painted
    }

    /// Paints with the brush at a position of the map. Returns whether a bit has changed.
    pub fn dab(&mut self, at: Vec2, size: usize) -> bool {
        if !is_spaced(&mut self.last, at) {
            return false;
        }
        let width = WIDTHS[size.min(WATER_SIZES - 1)];
        let margin = f64::from(MARGIN);
        let grid = Grid { columns: self.width, rows: self.height, cell: CELL, margin };
        let is_changed = paint_disc(&mut self.bits, grid, at, width, true);
        self.is_painted |= is_changed;
        is_changed
    }

    /// Outlines of the painted area, moved by the offsets of the map as in the original.
    pub fn outlines(&self, offsets: Option<&Offsets>) -> Vec<Vec<Vec2>> {
        let Some(grid) = BitGrid::new(self.width, self.height, self.bits.clone()) else {
            return Vec::new();
        };
        let margin = f64::from(MARGIN);
        Bitmap { grid: &grid, cell: CELL, offsets, strength: 1.0, margin }.outlines()
    }
}

/// The lake at a position: its way through the tree, from the root. Nothing for land, holes
/// included.
pub fn water_at(water: &Water, point: Vec2) -> Option<Vec<usize>> {
    let mut node = water.root.as_ref()?;
    let mut way = Vec::new();
    while way.len() < MAX_DEPTH {
        let inner = node
            .children
            .iter()
            .position(|child| child.polygon.len() >= 3 && is_inside(&child.polygon, point));
        let Some(inner) = inner else { break };
        way.push(inner);
        node = &node.children[inner];
    }
    (way.len() % 2 == 1).then_some(way)
}

/// The node at a way through the tree.
pub fn water_node<'a>(water: &'a Water, way: &[usize]) -> Option<&'a WaterNode> {
    way.iter().try_fold(water.root.as_ref()?, |node, &at| node.children.get(at))
}

/// A node of the tree as it is in the file, with the look it is shown with.
struct Node {
    fields: Map<String, Value>,
    ring: Vec<Vec2>,
    style: WaterStyle,
    children: Vec<Node>,
}

impl Node {
    /// Nothing if a part of it cannot be read; it stays as it is then.
    fn read(value: &Value, shown: &WaterNode, depth: usize) -> Option<Self> {
        let fields = value.as_object()?;
        if depth > MAX_DEPTH {
            return None;
        }
        let ring = match fields.get("polygon") {
            None => Vec::new(),
            Some(text) => Vec2::parse_list(text.as_str()?)?,
        };
        let values = match fields.get("children") {
            None => &[][..],
            Some(children) => children.as_array()?.as_slice(),
        };
        if values.len() != shown.children.len() {
            return None;
        }
        let children = values.iter().zip(&shown.children);
        let children = children.map(|(value, shown)| Self::read(value, shown, depth + 1));
        Some(Self {
            fields: fields.clone(),
            ring,
            style: WaterStyle::of(shown),
            children: children.collect::<Option<_>>()?,
        })
    }

    fn refs(&self, refs: &mut BTreeSet<i64>) {
        refs.extend(self.fields.get("ref").and_then(Value::as_i64));
        self.children.iter().for_each(|child| child.refs(refs));
    }

    /// Every outline, areas clockwise on the screen and holes the other way round.
    fn contours(&self, is_area: bool, contours: &mut Vec<Vec<Vec2>>) {
        if self.ring.len() >= 3 {
            let mut ring = self.ring.clone();
            if (area(&ring) > 0.0) != is_area {
                ring.reverse();
            }
            contours.push(ring);
        }
        self.children.iter().for_each(|child| child.contours(!is_area, contours));
    }

    /// The areas below this node, in the order of the file.
    fn areas<'a>(&'a self, is_area: bool, areas: &mut Vec<&'a Node>) {
        if is_area {
            areas.push(self);
        }
        self.children.iter().for_each(|child| child.areas(!is_area, areas));
    }
}

/// A lake of the result: its outline, its holes and the islands in each of them.
struct Lake {
    outline: Vec<Vec2>,
    holes: Vec<Vec<Vec2>>,
    islands: Vec<Vec<usize>>,
}

/// Whether two outlines have the same points in the same order, beginning anywhere and running
/// either way round.
fn same_ring(a: &[Vec2], b: &[Vec2]) -> bool {
    let count = a.len();
    if count != b.len() || count == 0 {
        return false;
    }
    let starts = (0..count).filter(|&shift| a[shift] == b[0]);
    starts.into_iter().any(|shift| {
        (0..count).all(|at| a[(shift + at) % count] == b[at])
            || (0..count).all(|at| a[(shift + count - at) % count] == b[at])
    })
}

/// Whether most points of an outline lie within another one.
fn lies_within(inner: &[Vec2], outer: &[Vec2]) -> bool {
    let (Some((low, high)), Some((inner_low, inner_high))) = (bounds(outer), bounds(inner)) else {
        return false;
    };
    let fits = low.x <= inner_low.x
        && low.y <= inner_low.y
        && inner_high.x <= high.x
        && inner_high.y <= high.y;
    fits && inner.iter().filter(|p| is_inside(outer, **p)).count() * 2 > inner.len()
}

/// Joins shapes with outlines, or cuts them out of them. Each lake comes with its holes.
fn overlay(
    contours: &[Vec<Vec2>],
    shapes: &[Vec<Vec2>],
    subtract: bool,
) -> Option<Vec<Vec<Vec<Vec2>>>> {
    let point = |p: &Vec2| IntPoint::new(p.x as i32, p.y as i32);
    let ints = |outlines: &[Vec<Vec2>]| -> Option<Vec<Vec<IntPoint>>> {
        let outlines = outlines.iter().filter(|o| o.len() >= 3);
        outlines.map(|o| whole(o).map(|o| o.iter().map(point).collect())).collect()
    };
    let (subject, clip) = (ints(contours)?, ints(shapes)?);
    let rule = if subtract { OverlayRule::Difference } else { OverlayRule::Union };
    let result = Overlay::with_contours(&subject, &clip).overlay(rule, FillRule::NonZero);
    let to_points = |contour: &Vec<IntPoint>| {
        contour.iter().map(|p| Vec2::new(f64::from(p.x), f64::from(p.y))).collect::<Vec<_>>()
    };
    let lakes = result
        .iter()
        .map(|shape| shape.iter().map(to_points).filter(|o| o.len() >= 3).collect::<Vec<_>>());
    Some(lakes.filter(|lake| !lake.is_empty()).collect())
}

/// Sorts lakes into the holes of others. Returns the lakes at the top.
fn nest(shapes: Vec<Vec<Vec<Vec2>>>) -> (Vec<Lake>, Vec<usize>) {
    let mut lakes: Vec<Lake> = shapes
        .into_iter()
        .map(|mut shape| {
            let outline = shape.remove(0);
            let islands = vec![Vec::new(); shape.len()];
            Lake { outline, holes: shape, islands }
        })
        .collect();
    let mut top = Vec::new();
    for number in 0..lakes.len() {
        let mut best: Option<(usize, usize, f64)> = None;
        for (other, lake) in lakes.iter().enumerate().filter(|(other, _)| *other != number) {
            for (hole, ring) in lake.holes.iter().enumerate() {
                let size = area(ring).abs();
                let is_smaller = best.is_none_or(|(_, _, known)| size < known);
                if is_smaller && lies_within(&lakes[number].outline, ring) {
                    best = Some((other, hole, size));
                }
            }
        }
        match best {
            Some((other, hole, _)) => lakes[other].islands[hole].push(number),
            None => top.push(number),
        }
    }
    (lakes, top)
}

/// Builds the tree of the result, keeping what stays the same.
struct Builder<'a> {
    lakes: Vec<Lake>,
    /// Areas of the file, in its order, and whether one was taken already.
    old: Vec<&'a Node>,
    taken: Vec<bool>,
    style: WaterStyle,
    refs: BTreeSet<i64>,
    next: i64,
    /// Older files keep the look next to the tree; every lake gets its own then.
    has_old_look: bool,
}

impl Builder<'_> {
    fn new_ref(&mut self) -> i64 {
        loop {
            if self.next > i64::from(i32::MAX) {
                self.next = 1;
            }
            let value = self.next;
            self.next += 1;
            if self.refs.insert(value) {
                return value;
            }
        }
    }

    fn fresh(&mut self, ring: &[Vec2], style: Option<WaterStyle>) -> Map<String, Value> {
        let mut fields = Map::new();
        fields.insert("ref".into(), self.new_ref().into());
        fields.insert("polygon".into(), vectors(ring));
        fields.insert("join".into(), 0.into());
        fields.insert("end".into(), 0.into());
        fields.insert("is_open".into(), false.into());
        match style {
            Some(style) => style.write(&mut fields),
            None => {
                // Holes have no look; the original writes that of nothing.
                fields.insert("deep_color".into(), "00000000".into());
                fields.insert("shallow_color".into(), "00000000".into());
                fields.insert("blend_distance".into(), 0.into());
            }
        }
        fields
    }

    /// The area of the file that has the same outline and holes as a lake.
    fn find(&mut self, lake: usize) -> Option<usize> {
        let Lake { outline, holes, .. } = &self.lakes[lake];
        let found = self.old.iter().enumerate().position(|(at, old)| {
            !self.taken[at]
                && same_ring(&old.ring, outline)
                && old.children.len() == holes.len()
                && holes.iter().all(|hole| old.children.iter().any(|o| same_ring(&o.ring, hole)))
        })?;
        self.taken[found] = true;
        Some(found)
    }

    /// Lakes in the order of the file, new ones after them.
    fn ordered(&mut self, lakes: &[usize]) -> Vec<(usize, Option<usize>)> {
        let mut found: Vec<_> = lakes.iter().map(|&lake| (lake, self.find(lake))).collect();
        found.sort_by_key(|(lake, old)| (old.is_none(), old.unwrap_or(0), *lake));
        found
    }

    fn lake(&mut self, lake: usize, old: Option<usize>) -> Value {
        let holes = self.lakes[lake].holes.clone();
        let islands = self.lakes[lake].islands.clone();
        let Some(old) = old.map(|at| self.old[at]) else {
            let outline = self.lakes[lake].outline.clone();
            let mut fields = self.fresh(&outline, Some(self.style));
            let children = holes
                .iter()
                .zip(&islands)
                .map(|(ring, inner)| {
                    let fields = self.fresh(ring, None);
                    self.hole(fields, inner)
                })
                .collect();
            fields.insert("children".into(), Value::Array(children));
            return Value::Object(fields);
        };
        let mut fields = old.fields.clone();
        if self.has_old_look || OLD_LOOK.iter().any(|key| !fields.contains_key(*key)) {
            old.style.write(&mut fields);
        }
        let children = old
            .children
            .iter()
            .filter_map(|hole| {
                let at = holes.iter().position(|ring| same_ring(&hole.ring, ring))?;
                Some(self.hole(hole.fields.clone(), &islands[at]))
            })
            .collect();
        fields.insert("children".into(), Value::Array(children));
        Value::Object(fields)
    }

    fn hole(&mut self, mut fields: Map<String, Value>, islands: &[usize]) -> Value {
        let children = self.ordered(islands);
        let children = children.into_iter().map(|(lake, old)| self.lake(lake, old)).collect();
        fields.insert("children".into(), Value::Array(children));
        Value::Object(fields)
    }
}

impl Editor<'_> {
    /// A stroke of the water brush on the level.
    pub fn water_stroke(&self) -> Option<WaterStroke> {
        let side = |cells: u32| cells.checked_mul(4)?.checked_add(1 + 2 * MARGIN);
        let (width, height) = (side(self.map.world.width)?, side(self.map.world.height)?);
        let length = (u64::from(width) * u64::from(height)).div_ceil(8) as usize;
        Some(WaterStroke {
            level: self.level.index,
            width,
            height,
            bits: vec![0; length],
            last: None,
            is_painted: false,
        })
    }

    /// Joins the water of a stroke with that of the level, or takes it away.
    pub fn paint_water(&self, stroke: &WaterStroke, subtract: bool, style: &WaterStyle) -> Edit {
        if stroke.level != self.level.index || !stroke.is_painted {
            return Edit::default();
        }
        let offsets = self.map.world.distortion.as_ref().and_then(Offsets::new);
        self.draw_water(&stroke.outlines(offsets.as_ref()), subtract, style)
    }

    /// Joins shapes with the water of the level, or takes them away. Shapes whose points are too
    /// far out change nothing, nor does water that cannot be read.
    pub fn draw_water(&self, shapes: &[Vec<Vec2>], subtract: bool, style: &WaterStyle) -> Edit {
        self.water_edit(|water, tree, has_old_look| {
            let mut contours = Vec::new();
            if let Some(tree) = tree {
                tree.children.iter().for_each(|area| area.contours(true, &mut contours));
            }
            let (lakes, top) = nest(overlay(&contours, shapes, subtract)?);
            let mut old = Vec::new();
            let mut refs = BTreeSet::new();
            if let Some(tree) = tree {
                tree.children.iter().for_each(|area| area.areas(true, &mut old));
                tree.refs(&mut refs);
            }
            let next = refs.last().map_or(1, |last| last.saturating_add(1).max(1));
            let mut builder = Builder {
                lakes,
                taken: vec![false; old.len()],
                old,
                style: *style,
                refs,
                next,
                has_old_look,
            };
            let children = builder.ordered(&top);
            let children: Vec<Value> =
                children.into_iter().map(|(lake, old)| builder.lake(lake, old)).collect();
            let mut root = match tree {
                Some(tree) => tree.fields.clone(),
                None => {
                    let mut fields = builder.fresh(&[], None);
                    fields.insert("polygon".into(), vectors(&[]));
                    fields
                }
            };
            root.insert("children".into(), Value::Array(children));
            water.insert("tree".into(), Value::Object(root));
            Some(())
        })
    }

    /// Gives the lake at a way through the tree another look.
    pub fn restyle_water(&self, way: &[usize], style: &WaterStyle) -> Edit {
        if way.len().is_multiple_of(2) {
            return Edit::default();
        }
        self.water_edit(|water, _, _| {
            let mut node = water.get_mut("tree")?;
            for &at in way {
                node = node.get_mut("children")?.get_mut(at)?;
            }
            style.write(node.as_object_mut()?);
            Some(())
        })
    }

    /// Shows the water of the level without its border, or with it.
    pub fn set_water_border(&self, disabled: bool) -> Edit {
        self.water_edit(|water, _, _| {
            water.insert("disable_border".into(), disabled.into());
            Some(())
        })
    }

    /// Changes the water of the level. Older files keep the look of all lakes next to the tree;
    /// every lake gets its own instead.
    fn water_edit(
        &self,
        change: impl FnOnce(&mut Map<String, Value>, Option<&Node>, bool) -> Option<()>,
    ) -> Edit {
        let before = self.document.get("water");
        let mut water = match before {
            None => {
                let mut water = Map::new();
                water.insert("disable_border".into(), false.into());
                water
            }
            Some(Value::Object(water)) => water.clone(),
            Some(_) => return Edit::default(),
        };
        let tree = match (water.get("tree"), &self.level.water.root) {
            (None, _) => None,
            (Some(value), Some(shown)) => match Node::read(value, shown, 0) {
                Some(tree) => Some(tree),
                None => return Edit::default(),
            },
            (Some(_), None) => return Edit::default(),
        };
        let has_old_look = OLD_LOOK.iter().any(|key| water.contains_key(*key));
        if has_old_look {
            if let (Some(tree), Some(Value::Object(root))) = (&tree, water.get_mut("tree")) {
                write_looks(root, tree, false);
            }
            OLD_LOOK.iter().for_each(|key| _ = water.remove(*key));
        }
        if change(&mut water, tree.as_ref(), has_old_look).is_none() {
            return Edit::default();
        }
        let after = Some(Value::Object(water));
        if before.cloned() == after {
            return Edit::default();
        }
        let path = ["world", "levels", &self.level.index.to_string(), "water"];
        let path = path.iter().map(|key| (*key).to_owned()).collect();
        Edit { changes: vec![Change::Value { path, before: before.cloned(), after }] }
    }
}

/// Writes the look every area is shown with into it. The fields belong to the node.
fn write_looks(fields: &mut Map<String, Value>, node: &Node, is_area: bool) {
    if is_area {
        node.style.write(fields);
    }
    let Some(Value::Array(children)) = fields.get_mut("children") else { return };
    for (child, node) in children.iter_mut().zip(&node.children) {
        if let Some(child) = child.as_object_mut() {
            write_looks(child, node, !is_area);
        }
    }
}
