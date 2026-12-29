//! Drawing building floors with rectangles, ellipses and polygons, choosing buildings and changing
//! their corners and looks (REQ-029). What is being drawn is shown by marks; the floor and its
//! walls follow when the shape is finished.

use macdraft_core::browse;
use macdraft_core::edit::{
    building_at, building_look, corner_at, ellipse, rectangle, BuildingStyle, Corner, Edit, Editor,
};
use macdraft_core::library::Library;
use macdraft_core::scene::CELL;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use serde::{Deserialize, Serialize};

use crate::placing::{snapped, Brush, Kind};
use crate::session::Session;
use crate::workspace::lock;

/// How far from a corner or edge it can be grabbed, in points, as in the original.
const NEAR_CORNER: f64 = 16.0;
/// A press that moves less far, in points, is a click.
const CLICK: f64 = 3.0;

/// How the pointer draws floors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildingShape {
    /// Older settings may still name the way of moving corners, which is always there now.
    #[default]
    #[serde(alias = "points")]
    Rectangle,
    Ellipse,
    Polygon,
}

/// What new floors and their walls look like. The tileset is the texture of the brush.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildingBrush {
    pub shape: BuildingShape,
    pub floor_color: Color,
    /// Nothing for floors without walls.
    pub wall: Option<TextureRef>,
    pub wall_color: Color,
    pub bevel: bool,
}

impl Default for BuildingBrush {
    fn default() -> Self {
        Self {
            shape: BuildingShape::Rectangle,
            floor_color: Color::WHITE,
            wall: None,
            wall_color: Color::WHITE,
            bevel: true,
        }
    }
}

/// A rectangle or ellipse being dragged, in map units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shaping {
    start: Vec2,
    end: Vec2,
    is_ellipse: bool,
    /// Where the pointer was pressed, on the map and in the window.
    origin: Vec2,
    window: Vec2,
    /// Whether it has moved farther than a click.
    is_moved: bool,
}

/// A corner of the chosen building being moved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Reshaping {
    corner: Corner,
    to: Option<Vec2>,
}

/// The chosen building.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChosenBuilding {
    /// The number of its outline in the level.
    pub outline: usize,
    pub points: Vec<Vec2>,
    /// Where it was chosen; the floor there gives its look.
    pub at: Vec2,
}

/// What the pointer does to floors at the moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Building {
    pub chosen: Option<ChosenBuilding>,
    pub shaping: Option<Shaping>,
    pub reshaping: Option<Reshaping>,
    /// The corner or edge of the chosen building under the pointer.
    pub hovered: Option<Corner>,
    /// Shapes are taken away instead of added.
    pub subtracts: bool,
}

impl Building {
    /// Lines and handles to show, with the handle that stands out.
    pub(crate) fn marks(&self) -> (Vec<[Vec2; 2]>, Vec<Vec2>, Option<usize>) {
        let closed = |points: &[Vec2]| {
            let next = points.iter().cycle().skip(1);
            points.iter().zip(next).map(|(a, b)| [*a, *b]).collect::<Vec<_>>()
        };
        if let Some(Shaping { start, end, is_ellipse, is_moved, .. }) = self.shaping {
            if is_moved {
                let points = if is_ellipse { ellipse(start, end) } else { rectangle(start, end) };
                return (closed(&points), Vec::new(), None);
            }
        }
        let Some(chosen) = &self.chosen else { return Default::default() };
        let mut points = chosen.points.clone();
        if let Some(Reshaping { corner, to: Some(to) }) = self.reshaping {
            match corner {
                Corner::Point(at) if at < points.len() => points[at] = to,
                Corner::Edge(at) if at < points.len() => points.insert(at + 1, to),
                _ => {}
            }
        }
        let grabbed = self.reshaping.map(|r| r.corner).or(self.hovered);
        let chosen = match grabbed {
            Some(Corner::Point(at)) => Some(at),
            Some(Corner::Edge(at)) if self.reshaping.is_some() => Some(at + 1),
            _ => None,
        };
        (closed(&points), points, chosen)
    }
}

impl Brush {
    /// The look of new floors, if a tileset is chosen.
    pub(crate) fn building_style(&self) -> Option<BuildingStyle> {
        let tileset = self.texture.clone().filter(|_| self.kind() == Kind::Buildings)?;
        let BuildingBrush { floor_color, wall, wall_color, bevel, .. } = self.building.clone();
        Some(BuildingStyle { tileset, floor_color, wall, wall_color, bevel })
    }
}

impl Session {
    /// Whether the pointer works on buildings: the library shows them or a tileset is chosen.
    pub(crate) fn works_on_buildings(&self) -> bool {
        let focus = lock(&self.shared.state).editing.focus;
        focus == Some(Kind::Buildings) || self.brush().building_style().is_some()
    }

    /// Shapes are taken away while this is on, as long as the key is held in the original.
    pub fn set_subtracting(&self, on: bool) {
        let changed = {
            let mut state = lock(&self.shared.state);
            let building = &mut state.editing.building;
            let changed = building.subtracts != on;
            building.subtracts = on;
            changed
        };
        if changed {
            self.shared.change(|_| ());
        }
    }

    /// Grabs a corner or edge of the chosen building, or begins a rectangle or ellipse, which is
    /// a click that chooses a building if the pointer hardly moves. Before the first point of a
    /// polygon, a click on a building that is not chosen chooses it. `at` is a point of the
    /// window. Returns whether the press was taken.
    pub fn press_building(&self, at: Vec2, invert: bool) -> bool {
        if !self.works_on_buildings() {
            return false;
        }
        let brush = self.brush();
        let snaps = self.shared.workspace.settings().snaps() != invert;
        let mut state = lock(&self.shared.state);
        let position = state.view.map_position(at);
        let reach = NEAR_CORNER * state.density.unwrap_or(1.0) / state.view.scale();
        let building = &mut state.editing.building;
        if let Some(chosen) = &building.chosen {
            let found = corner_at(std::slice::from_ref(&chosen.points), position, reach);
            if let Some((_, corner)) = found {
                building.reshaping = Some(Reshaping { corner, to: None });
                drop(state);
                self.shared.change(|_| ());
                return true;
            }
        }
        let is_ellipse = match brush.building.shape {
            BuildingShape::Rectangle => false,
            BuildingShape::Ellipse => true,
            BuildingShape::Polygon => {
                let chosen = building.chosen.as_ref().map(|c| c.outline);
                if !state.editing.line.is_empty() {
                    return false;
                }
                drop(state);
                let found = self.building_under(position);
                if found.is_none() || found == chosen {
                    _ = self.forget_building();
                    return false;
                }
                self.choose_building(position);
                return true;
            }
        };
        let start = if snaps { snapped(position) } else { position };
        building.shaping = Some(Shaping {
            start,
            end: start,
            is_ellipse,
            origin: position,
            window: at,
            is_moved: false,
        });
        drop(state);
        self.shared.change(|_| ());
        true
    }

    /// Moves the free corner of the shape, or the grabbed corner.
    pub fn drag_building(&self, at: Vec2, invert: bool) {
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let position = state.view.map_position(at);
            let position = if snaps { snapped(position) } else { position };
            let building = &mut state.editing.building;
            if let Some(shaping) = &mut building.shaping {
                shaping.end = position;
                shaping.is_moved |= (at - shaping.window).length() > CLICK;
            } else if let Some(reshaping) = &mut building.reshaping {
                reshaping.to = Some(position);
            } else {
                return;
            }
        }
        self.shared.change(|_| ());
    }

    /// Puts the shape into the map, or the corner at its new place, or chooses the building that
    /// was clicked. Returns whether the map has changed.
    pub fn release_building(&self) -> bool {
        let (shaping, reshaping, subtracts) = {
            let building = &mut lock(&self.shared.state).editing.building;
            (building.shaping.take(), building.reshaping.take(), building.subtracts)
        };
        self.shared.change(|_| ());
        if let Some(Shaping { start, end, is_ellipse, origin, is_moved, .. }) = shaping {
            if !is_moved {
                self.choose_building(origin);
                return false;
            }
            let Some(style) = self.brush().building_style() else { return false };
            if start.x == end.x || start.y == end.y {
                return false;
            }
            let points = if is_ellipse { ellipse(start, end) } else { rectangle(start, end) };
            // The outlines are joined anew; the old number may belong to another one.
            _ = self.forget_building();
            return self.change_floors(&style, |editor, library| {
                editor.draw_building(library, &points, subtracts, &style)
            });
        }
        let Some(Reshaping { corner, to: Some(to) }) = reshaping else { return false };
        let Some(outline) = self.chosen_building().map(|c| c.outline) else { return false };
        let Some(style) = self.brush().building_style() else { return false };
        self.change_floors(&style, |editor, library| {
            editor.move_corner(library, outline, corner, to, &style)
        })
    }

    /// Joins or takes away a polygon. Returns whether the map has changed.
    pub(crate) fn draw_polygon(&self, points: &[Vec2]) -> bool {
        let Some(style) = self.brush().building_style() else { return false };
        let subtracts = lock(&self.shared.state).editing.building.subtracts;
        _ = self.forget_building();
        self.change_floors(&style, |editor, library| {
            editor.draw_building(library, points, subtracts, &style)
        })
    }

    /// Removes the corner of the chosen building under a point of the window. Returns whether the
    /// map has changed.
    pub fn remove_building_corner(&self, at: Vec2) -> bool {
        let found = {
            let state = lock(&self.shared.state);
            let Some(chosen) = &state.editing.building.chosen else { return false };
            let position = state.view.map_position(at);
            let reach = NEAR_CORNER * state.density.unwrap_or(1.0) / state.view.scale();
            let found = corner_at(std::slice::from_ref(&chosen.points), position, reach);
            found.map(|(_, corner)| (chosen.outline, corner))
        };
        let Some((outline, Corner::Point(corner))) = found else { return false };
        let Some(style) = self.brush().building_style() else { return false };
        self.change_floors(&style, |editor, library| {
            editor.remove_corner(library, outline, corner, &style)
        })
    }

    /// Gives the chosen building the look of the brush where they differ. Returns whether the map
    /// has changed.
    pub fn restyle_building(&self) -> bool {
        let Some(chosen) = self.chosen_building() else { return false };
        let Some(style) = self.brush().building_style() else { return false };
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let Some(level) = map.world.levels.iter().find(|l| Some(l.index) == level) else {
            return false;
        };
        let look = building_look(level, map.world.width, chosen.outline, chosen.at);
        let floor = look.floor != Some((style.tileset.clone(), style.floor_color));
        let wall = style.wall.clone().map(|wall| (Some(wall), style.wall_color, style.bevel));
        let walls = look.wall != wall;
        if !(floor || walls) {
            return false;
        }
        self.change_floors(&style, |editor, library| {
            editor.restyle_building(library, chosen.outline, &style, floor, walls)
        })
    }

    /// Whether a building is chosen.
    pub fn has_chosen_building(&self) -> bool {
        self.chosen_building().is_some()
    }

    pub(crate) fn chosen_building(&self) -> Option<ChosenBuilding> {
        lock(&self.shared.state).editing.building.chosen.clone()
    }

    /// The number of the outline of the building at a position of the map.
    fn building_under(&self, position: Vec2) -> Option<usize> {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let level = map.world.levels.iter().find(|l| Some(l.index) == level)?;
        building_at(&level.shapes.polygons, position)
    }

    /// Chooses the building at a position of the map, or none, and takes on its look.
    fn choose_building(&self, position: Vec2) {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let level = map.world.levels.iter().find(|l| Some(l.index) == level);
        let found = level.and_then(|level| {
            let outline = building_at(&level.shapes.polygons, position)?;
            let points = level.shapes.polygons.get(outline)?.clone();
            let look = building_look(level, map.world.width, outline, position);
            Some((ChosenBuilding { outline, points, at: position }, look))
        });
        let Some((chosen, look)) = found else {
            _ = self.forget_building();
            return;
        };
        lock(&self.shared.state).editing.building.chosen = Some(chosen);
        let mut brush = self.brush();
        if let Some((tileset, color)) = look.floor {
            let library = self.shared.workspace.library();
            brush.is_colorable = library.is_some_and(|l| browse::is_colorable(&l, &tileset));
            brush.texture = Some(tileset);
            brush.building.floor_color = color;
        }
        match look.wall {
            Some((texture, color, bevel)) => {
                (brush.building.wall, brush.building.wall_color) = (texture, color);
                brush.building.bevel = bevel;
            }
            None => brush.building.wall = None,
        }
        self.shared.workspace.settings().set_building(&brush.building);
        self.change_brush(brush);
    }

    /// Chooses no building. Returns whether one was chosen.
    pub(crate) fn forget_building(&self) -> bool {
        let was_chosen = {
            let building = &mut lock(&self.shared.state).editing.building;
            building.hovered = None;
            building.chosen.take().is_some()
        };
        if was_chosen {
            self.shared.change(|state| state.status.selection += 1);
        }
        was_chosen
    }

    /// Size of the rectangle or ellipse being dragged, in cells.
    pub fn building_size(&self) -> Option<Vec2> {
        let Some(shaping) = lock(&self.shared.state).editing.building.shaping else {
            return self
                .water_shape_size()
                .or_else(|| self.pattern_shape_size())
                .or_else(|| self.roof_box_size());
        };
        let size = shaping.end - shaping.start;
        Some(Vec2::new(size.x.abs(), size.y.abs()) * (1.0 / CELL))
    }

    /// Marks the corner of the chosen building under a point of the window, and follows changes
    /// of its outline, for example by undo.
    pub(crate) fn hover_building(&self, at: Option<Vec2>) {
        self.follow_building();
        let changed = {
            let mut state = lock(&self.shared.state);
            let reach = NEAR_CORNER * state.density.unwrap_or(1.0) / state.view.scale();
            let position = at.map(|at| state.view.map_position(at));
            let building = &mut state.editing.building;
            let hovered = building.chosen.as_ref().and_then(|chosen| {
                let points = std::slice::from_ref(&chosen.points);
                corner_at(points, position?, reach).map(|(_, corner)| corner)
            });
            let changed = building.hovered != hovered;
            building.hovered = hovered;
            changed
        };
        if changed {
            self.shared.change(|_| ());
        }
    }

    /// Takes the outline of the chosen building from the map again.
    fn follow_building(&self) {
        let map = self.shared.map();
        let changed = {
            let mut state = lock(&self.shared.state);
            let level = state.status.level;
            let level = map.world.levels.iter().find(|l| Some(l.index) == level);
            let building = &mut state.editing.building;
            let Some(chosen) = &mut building.chosen else { return };
            match level.and_then(|level| level.shapes.polygons.get(chosen.outline)) {
                Some(points) if *points == chosen.points => false,
                Some(points) => {
                    chosen.points.clone_from(points);
                    true
                }
                None => {
                    building.chosen = None;
                    true
                }
            }
        };
        if changed {
            self.shared.change(|state| state.status.selection += 1);
        }
    }

    fn change_floors(
        &self,
        style: &BuildingStyle,
        build: impl FnOnce(&Editor, &Library) -> Edit,
    ) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| Editor::new(&map, level));
        let library = self.shared.workspace.library();
        let (Some(editor), Some(library)) = (editor, library) else { return false };
        let is_changed = self.shared.perform(build(&editor, &library), Vec::new());
        if is_changed {
            let settings = self.shared.workspace.settings();
            settings.add_recent_object(style.tileset.clone());
            self.follow_building();
        }
        is_changed
    }
}
