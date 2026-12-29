//! Painting water while the library shows it, with the brush and with shapes, and changing the
//! look of a lake (REQ-032). What is being painted is shown by marks; the water follows in one
//! step when the pointer is released or the polygon is finished.

use std::sync::Arc;

use macdraft_core::edit::{
    ellipse, rectangle, water_at, water_brush_radius, water_node, Edit, Editor, WaterStroke,
    WaterStyle, BLEND_DISTANCES, WATER_SIZES,
};
use macdraft_core::geometry::Offsets;
use macdraft_core::map::{Level, MapFile};
use macdraft_core::variant::Vec2;
use serde::{Deserialize, Serialize};

use crate::cave::circle;
use crate::placing::{snapped, Kind};
use crate::session::Session;
use crate::workspace::lock;

/// A press that moves less far, in points, is a click.
const CLICK: f64 = 3.0;

/// How the pointer paints water.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaterShape {
    #[default]
    Brush,
    Rectangle,
    Ellipse,
    Polygon,
}

/// How new water is painted and what it looks like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterBrush {
    pub shape: WaterShape,
    /// 0 to 4.
    pub size: usize,
    pub style: WaterStyle,
}

impl Default for WaterBrush {
    /// As in the original.
    fn default() -> Self {
        Self { shape: WaterShape::Brush, size: 1, style: WaterStyle::default() }
    }
}

impl WaterBrush {
    /// Within the ranges of the original.
    pub(crate) fn clamped(self) -> Self {
        let blend = self.style.blend_distance;
        let blend = if blend.is_finite() { blend } else { WaterStyle::default().blend_distance };
        let blend = blend.clamp(*BLEND_DISTANCES.start(), *BLEND_DISTANCES.end());
        Self {
            size: self.size.min(WATER_SIZES - 1),
            style: WaterStyle { blend_distance: (blend * 100.0).round() / 100.0, ..self.style },
            ..self
        }
    }
}

/// The water of the shown level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaterInfo {
    pub disable_border: bool,
}

/// The chosen lake: its way through the tree and its outlines.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChosenLake {
    way: Vec<usize>,
    polygon: Vec<Vec2>,
    holes: Vec<Vec<Vec2>>,
}

/// A rectangle or ellipse being dragged, in map units.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shaping {
    start: Vec2,
    end: Vec2,
    is_ellipse: bool,
}

/// What the water tool does at the moment.
#[derive(Default)]
pub(crate) struct Watering {
    /// On the map.
    pointer: Option<Vec2>,
    stroke: Option<WaterStroke>,
    /// The outline of the stroke as it is now.
    painted: Vec<[Vec2; 2]>,
    offsets: Option<Arc<Offsets>>,
    shaping: Option<Shaping>,
    /// Takes water away instead of adding it.
    erases: bool,
    /// Where the pointer was pressed, on the map and in the window, and whether it has moved
    /// farther than a click since.
    origin: Vec2,
    window: Vec2,
    is_moved: bool,
    chosen: Option<ChosenLake>,
}

impl Watering {
    /// What to show, if anything is shown: the brush and the stroke, or the shape, and the
    /// outline of the chosen lake.
    pub(crate) fn marks(&self, size: usize, shape: WaterShape) -> Vec<[Vec2; 2]> {
        if let Some(Shaping { start, end, is_ellipse }) = self.shaping.filter(|_| self.is_moved) {
            let points = if is_ellipse { ellipse(start, end) } else { rectangle(start, end) };
            return closed(&points);
        }
        let mut lines = self.painted.clone();
        if shape == WaterShape::Brush {
            lines.extend(
                self.pointer.map_or_else(Vec::new, |at| circle(at, water_brush_radius(size))),
            );
        }
        if self.stroke.is_none() {
            if let Some(chosen) = &self.chosen {
                lines.extend(closed(&chosen.polygon));
                chosen.holes.iter().for_each(|hole| lines.extend(closed(hole)));
            }
        }
        lines
    }
}

fn closed(points: &[Vec2]) -> Vec<[Vec2; 2]> {
    let next = points.iter().cycle().skip(1);
    points.iter().zip(next).map(|(a, b)| [*a, *b]).collect()
}

fn shown_level(map: &MapFile, index: Option<u32>) -> Option<&Level> {
    map.world.levels.iter().find(|level| Some(level.index) == index)
}

impl Session {
    /// Whether the pointer paints water.
    pub(crate) fn draws_water(&self) -> bool {
        lock(&self.shared.state).editing.focus == Some(Kind::Water)
    }

    /// The water of the shown level. Nothing without a level.
    pub fn water(&self) -> Option<WaterInfo> {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        let level = shown_level(&map, index)?;
        Some(WaterInfo { disable_border: level.water.disable_border })
    }

    /// Shows the water of the shown level without its border, or with it. Returns whether the map
    /// has changed.
    pub fn set_water_border(&self, disabled: bool) -> bool {
        self.change_water(|editor| editor.set_water_border(disabled))
    }

    /// Begins a stroke of the brush, or a rectangle or ellipse, at a point of the window. A click
    /// without `erases` on a lake chooses it instead. `invert` turns snapping on or off for the
    /// moment. Returns whether the press was taken; polygons take their points one by one.
    pub fn press_water(&self, at: Vec2, erases: bool, invert: bool) -> bool {
        if !self.draws_water() {
            return false;
        }
        let brush = self.brush().water;
        let snaps = self.shared.workspace.settings().snaps() != invert;
        let map = self.shared.map();
        let mut state = lock(&self.shared.state);
        let position = state.view.map_position(at);
        let index = state.status.level;
        let watering = &mut state.editing.watering;
        (watering.erases, watering.origin, watering.window) = (erases, position, at);
        watering.is_moved = false;
        match brush.shape {
            WaterShape::Brush => {
                let editor = index.and_then(|index| Editor::new(&map, index));
                let Some(stroke) = editor.and_then(|editor| editor.water_stroke()) else {
                    return false;
                };
                watering.stroke = Some(stroke);
                watering.offsets =
                    map.world.distortion.as_ref().and_then(Offsets::new).map(Arc::new);
                drop(state);
                self.drag_water(at, invert);
            }
            WaterShape::Rectangle | WaterShape::Ellipse => {
                let start = if snaps { snapped(position) } else { position };
                let is_ellipse = brush.shape == WaterShape::Ellipse;
                watering.shaping = Some(Shaping { start, end: start, is_ellipse });
                drop(state);
                self.shared.change(|_| ());
            }
            WaterShape::Polygon => return false,
        }
        true
    }

    /// Paints where the pointer is now, or moves the free corner of the shape.
    pub fn drag_water(&self, at: Vec2, invert: bool) {
        let size = self.brush().water.size;
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let position = state.view.map_position(at);
            let watering = &mut state.editing.watering;
            watering.pointer = Some(position);
            watering.is_moved |= (at - watering.window).length() > CLICK;
            if let Some(shaping) = &mut watering.shaping {
                shaping.end = if snaps { snapped(position) } else { position };
            } else if let Some(stroke) = &mut watering.stroke {
                if stroke.dab(position, size) {
                    let outlines = stroke.outlines(watering.offsets.as_deref());
                    watering.painted = outlines.iter().flat_map(|o| closed(o)).collect();
                }
            } else {
                return;
            }
        }
        self.shared.change(|_| ());
    }

    /// Puts the stroke or the shape into the map, or chooses the lake that was clicked. Returns
    /// whether the map has changed.
    pub fn release_water(&self) -> bool {
        let (stroke, shaping, erases, origin, is_moved) = {
            let watering = &mut lock(&self.shared.state).editing.watering;
            watering.painted.clear();
            watering.offsets = None;
            let taken = (watering.stroke.take(), watering.shaping.take());
            (taken.0, taken.1, watering.erases, watering.origin, watering.is_moved)
        };
        self.shared.change(|_| ());
        if stroke.is_none() && shaping.is_none() {
            return false;
        }
        if !is_moved && !erases && self.lake_under(origin).is_some() {
            self.choose_lake(origin);
            return false;
        }
        let style = self.brush().water.style;
        _ = self.forget_lake();
        if let Some(stroke) = stroke {
            return self.change_water(|editor| editor.paint_water(&stroke, erases, &style));
        }
        let Some(Shaping { start, end, is_ellipse }) = shaping.filter(|_| is_moved) else {
            return false;
        };
        if start.x == end.x || start.y == end.y {
            return false;
        }
        let points = if is_ellipse { ellipse(start, end) } else { rectangle(start, end) };
        self.change_water(|editor| editor.draw_water(&[points], erases, &style))
    }

    /// Adds a point to the polygon at a point of the window; a click on its first point closes
    /// and finishes it. Before the first point, a click on a lake that is not chosen chooses it.
    /// Returns whether the map has changed.
    pub fn add_water_point(&self, at: Vec2, invert: bool) -> bool {
        if !self.draws_water() || self.brush().water.shape != WaterShape::Polygon {
            return false;
        }
        let (position, is_first, subtracts, chosen) = {
            let state = lock(&self.shared.state);
            let chosen = state.editing.watering.chosen.as_ref().map(|c| c.way.clone());
            let editing = &state.editing;
            let first = editing.line.is_empty();
            (state.view.map_position(at), first, editing.building.subtracts, chosen)
        };
        if is_first && !subtracts {
            let found = self.lake_under(position);
            if found.is_some() && found != chosen {
                self.choose_lake(position);
                return false;
            }
        }
        _ = self.forget_lake();
        self.hover_water(Some(at), invert);
        self.add_point(at)
    }

    /// Joins the finished polygon with the water, or takes it away. Returns whether the map has
    /// changed.
    pub(crate) fn draw_water_polygon(&self, points: &[Vec2]) -> bool {
        if points.len() < 3 {
            return false;
        }
        let subtracts = lock(&self.shared.state).editing.building.subtracts;
        let style = self.brush().water.style;
        _ = self.forget_lake();
        self.change_water(|editor| editor.draw_water(&[points.to_vec()], subtracts, &style))
    }

    /// Gives the chosen lake the look of the brush. Returns whether the map has changed.
    pub fn restyle_water(&self) -> bool {
        self.follow_lake();
        let Some(way) =
            lock(&self.shared.state).editing.watering.chosen.as_ref().map(|c| c.way.clone())
        else {
            return false;
        };
        let style = self.brush().water.style;
        self.change_water(|editor| editor.restyle_water(&way, &style))
    }

    /// Whether a lake is chosen.
    pub fn has_chosen_water(&self) -> bool {
        lock(&self.shared.state).editing.watering.chosen.is_some()
    }

    /// Size of the rectangle or ellipse being dragged, in cells.
    pub(crate) fn water_shape_size(&self) -> Option<Vec2> {
        let watering = &lock(&self.shared.state).editing.watering;
        let shaping = watering.shaping.filter(|_| watering.is_moved)?;
        let size = shaping.end - shaping.start;
        Some(Vec2::new(size.x.abs(), size.y.abs()) * (1.0 / macdraft_core::scene::CELL))
    }

    /// Shows the brush or the next point of the polygon at a point of the window, and follows
    /// changes of the chosen lake, for example by undo.
    pub(crate) fn hover_water(&self, at: Option<Vec2>, invert: bool) {
        self.follow_lake();
        let shape = self.brush().water.shape;
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let position = at.map(|at| state.view.map_position(at));
            state.editing.watering.pointer = position;
            let next = position.filter(|_| shape == WaterShape::Polygon);
            state.editing.pointer = next.map(|at| if snaps { snapped(at) } else { at });
        }
        self.shared.change(|_| ());
    }

    /// Chooses no lake. Returns whether one was chosen.
    pub(crate) fn forget_lake(&self) -> bool {
        let was_chosen = lock(&self.shared.state).editing.watering.chosen.take().is_some();
        if was_chosen {
            self.shared.change(|state| state.status.selection += 1);
        }
        was_chosen
    }

    /// Stops painting and drawing a shape, without changing the map.
    pub(crate) fn stop_watering(&self) {
        let watering = &mut lock(&self.shared.state).editing.watering;
        (watering.stroke, watering.shaping, watering.offsets) = (None, None, None);
        watering.painted.clear();
    }

    /// The way to the lake at a position of the map.
    fn lake_under(&self, position: Vec2) -> Option<Vec<usize>> {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        water_at(&shown_level(&map, index)?.water, position)
    }

    /// Chooses the lake at a position of the map, and takes on its look.
    fn choose_lake(&self, position: Vec2) {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        let found = shown_level(&map, index).and_then(|level| {
            let way = water_at(&level.water, position)?;
            let node = water_node(&level.water, &way)?;
            let holes = node.children.iter().map(|hole| hole.polygon.clone()).collect();
            let style = WaterStyle {
                deep_color: node.deep_color,
                shallow_color: node.shallow_color,
                blend_distance: node.blend_distance,
            };
            Some((ChosenLake { way, polygon: node.polygon.clone(), holes }, style))
        });
        let Some((chosen, style)) = found else {
            _ = self.forget_lake();
            return;
        };
        lock(&self.shared.state).editing.watering.chosen = Some(chosen);
        let mut brush = self.brush();
        brush.water = WaterBrush { style, ..brush.water }.clamped();
        self.shared.workspace.settings().set_water(&brush.water);
        self.change_brush(brush);
        self.shared.change(|state| state.status.selection += 1);
    }

    /// Takes the outlines of the chosen lake from the map again; it is no longer chosen if it
    /// has changed.
    fn follow_lake(&self) {
        let map = self.shared.map();
        let changed = {
            let mut state = lock(&self.shared.state);
            let level = shown_level(&map, state.status.level);
            let watering = &mut state.editing.watering;
            let Some(chosen) = &watering.chosen else { return };
            let node = level.and_then(|level| water_node(&level.water, &chosen.way));
            let holes = node.map(|node| node.children.iter().map(|h| &h.polygon));
            let is_same = node.is_some_and(|node| node.polygon == chosen.polygon)
                && holes.is_some_and(|holes| holes.eq(chosen.holes.iter()));
            if !is_same {
                watering.chosen = None;
            }
            !is_same
        };
        if changed {
            self.shared.change(|state| state.status.selection += 1);
        }
    }

    fn change_water(&self, build: impl FnOnce(&Editor) -> Edit) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let Some(editor) = level.and_then(|level| Editor::new(&map, level)) else { return false };
        self.shared.perform(build(&editor), Vec::new())
    }
}
