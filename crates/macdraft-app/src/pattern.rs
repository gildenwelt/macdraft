//! Drawing pattern shapes while the library shows them, choosing one and changing its look and
//! corners (REQ-034). What is being drawn is shown by marks; the pattern follows in one step when
//! the shape is finished.

use macdraft_core::edit::{
    corner_at, crosses_itself, ellipse, pattern_at, pattern_outline, pattern_style, rectangle,
    Corner, Edit, Editor, PatternStyle, PATTERN_ROTATIONS,
};
use macdraft_core::library::Library;
use macdraft_core::map::{Level, MapFile};
use macdraft_core::pack::Category;
use macdraft_core::scene::CELL;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use serde::{Deserialize, Serialize};

use crate::placing::{snapped, Kind};
use crate::session::Session;
use crate::workspace::lock;

/// How far from a corner or edge it can be grabbed, in points, as in the original.
const NEAR_CORNER: f64 = 16.0;
/// A press that moves less far, in points, is a click.
const CLICK: f64 = 3.0;
/// Of a plain pattern, as the original offers it.
const PLAIN: Color = Color { a: 255, r: 0x6b, g: 0x5b, b: 0x51 };
/// Of colourable patterns, as in the original.
const COLORABLE: Color = Color { a: 255, r: 0x6b, g: 0x38, b: 0x34 };
/// User layer 1, as in the original.
const LAYER: i32 = 100;

/// How the pointer draws patterns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatternShape {
    #[default]
    Rectangle,
    Ellipse,
    Polygon,
}

/// How new patterns are drawn and what they look like.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternBrush {
    pub shape: PatternShape,
    /// Nothing for a plain colour.
    pub texture: Option<TextureRef>,
    pub color: Color,
    /// Of the texture, in degrees.
    pub rotation: f64,
    pub outline: bool,
    pub layer: i32,
}

impl Default for PatternBrush {
    fn default() -> Self {
        Self {
            shape: PatternShape::Rectangle,
            texture: None,
            color: PLAIN,
            rotation: 0.0,
            outline: false,
            layer: LAYER,
        }
    }
}

impl PatternBrush {
    /// Within the range of the original, in tenths of a degree.
    pub(crate) fn clamped(self) -> Self {
        let rotation = if self.rotation.is_finite() { self.rotation } else { 0.0 };
        let rotation = rotation.clamp(*PATTERN_ROTATIONS.start(), *PATTERN_ROTATIONS.end());
        Self { rotation: (rotation * 10.0).round() / 10.0, ..self }
    }

    pub(crate) fn style(&self) -> PatternStyle {
        PatternStyle {
            texture: self.texture.clone(),
            color: self.color,
            rotation: self.rotation,
            outline: self.outline,
            layer: self.layer,
        }
    }
}

/// The colour a texture starts with, as in the original: white for patterns, a red brown for
/// colourable ones, that of the tileset for simple tiles.
fn usual_color(library: Option<&Library>, texture: Option<&TextureRef>) -> Color {
    let Some(texture) = texture else { return PLAIN };
    match texture.inner().and_then(Category::of) {
        Some(Category::ColorablePatterns) => COLORABLE,
        Some(Category::SimpleTilesets) => {
            let pack = library.and_then(|library| library.resolve(texture, None).ok());
            let tileset = pack.and_then(|pack| pack.tilesets.get(texture.path()).cloned());
            tileset.and_then(|tileset| tileset.color).unwrap_or(Color::WHITE)
        }
        _ => Color::WHITE,
    }
}

/// The categories of pattern textures.
pub(crate) const PATTERN_CATEGORIES: [Category; 3] =
    [Category::Patterns, Category::ColorablePatterns, Category::SimpleTilesets];

/// A rectangle or ellipse being dragged, in map units.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shaping {
    start: Vec2,
    end: Vec2,
    is_ellipse: bool,
    /// Where the pointer was pressed, on the map and in the window.
    origin: Vec2,
    window: Vec2,
    /// Whether it has moved farther than a click.
    is_moved: bool,
}

/// A corner of the chosen pattern being moved.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reshaping {
    corner: Corner,
    to: Option<Vec2>,
}

/// The chosen pattern.
#[derive(Debug, Clone, PartialEq)]
struct ChosenPattern {
    level: u32,
    /// Its number in the level, and its id, which finds it again after other changes.
    number: usize,
    id: Option<i32>,
    /// On the map.
    outline: Vec<Vec2>,
}

/// What the pointer does to patterns at the moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Patterning {
    chosen: Option<ChosenPattern>,
    shaping: Option<Shaping>,
    reshaping: Option<Reshaping>,
    /// The corner or edge of the chosen pattern under the pointer.
    hovered: Option<Corner>,
    /// Whether the last polygon was refused because it crosses itself.
    refused: bool,
}

impl Patterning {
    /// Lines and handles to show, with the handle that stands out.
    pub(crate) fn marks(&self) -> (Vec<[Vec2; 2]>, Vec<Vec2>, Option<usize>) {
        let closed = |points: &[Vec2]| {
            let next = points.iter().cycle().skip(1);
            points.iter().zip(next).map(|(a, b)| [*a, *b]).collect::<Vec<_>>()
        };
        if let Some(Shaping { start, end, is_ellipse, is_moved: true, .. }) = self.shaping {
            let points = if is_ellipse { ellipse(start, end) } else { rectangle(start, end) };
            return (closed(&points), Vec::new(), None);
        }
        let Some(chosen) = &self.chosen else { return Default::default() };
        let mut points = chosen.outline.clone();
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

    /// Stops drawing and moving a corner.
    pub(crate) fn stop(&mut self) {
        (self.shaping, self.reshaping) = (None, None);
    }
}

fn shown_level(map: &MapFile, index: Option<u32>) -> Option<&Level> {
    map.world.levels.iter().find(|level| Some(level.index) == index)
}

impl Session {
    /// Whether the pointer draws patterns.
    pub(crate) fn draws_patterns(&self) -> bool {
        lock(&self.shared.state).editing.focus == Some(Kind::Patterns)
    }

    /// Grabs a corner or edge of the chosen pattern, or begins a rectangle or ellipse, which is a
    /// click that chooses a pattern if the pointer hardly moves. Before the first point of a
    /// polygon, a click on a pattern that is not chosen chooses it. `at` is a point of the window.
    /// Returns whether the press was taken; otherwise it may be a point of a polygon.
    pub fn press_pattern(&self, at: Vec2, invert: bool) -> bool {
        if !self.draws_patterns() {
            return false;
        }
        self.follow_pattern();
        let shape = self.brush().pattern.shape;
        let snaps = self.shared.workspace.settings().snaps() != invert;
        let mut state = lock(&self.shared.state);
        let position = state.view.map_position(at);
        let reach = NEAR_CORNER * state.density.unwrap_or(1.0) / state.view.scale();
        let is_drawing = !state.editing.line.is_empty();
        let patterning = &mut state.editing.patterning;
        patterning.refused = false;
        if let Some(chosen) = patterning.chosen.as_ref().filter(|_| !is_drawing) {
            let found = corner_at(std::slice::from_ref(&chosen.outline), position, reach);
            if let Some((_, corner)) = found {
                patterning.reshaping = Some(Reshaping { corner, to: None });
                drop(state);
                self.shared.change(|_| ());
                return true;
            }
        }
        let is_ellipse = match shape {
            PatternShape::Rectangle => false,
            PatternShape::Ellipse => true,
            PatternShape::Polygon => {
                if is_drawing {
                    return false;
                }
                let chosen = patterning.chosen.as_ref().map(|c| c.number);
                drop(state);
                let found = self.pattern_under(position);
                if found.is_none() || found == chosen {
                    _ = self.forget_pattern();
                    return false;
                }
                self.choose_pattern(position);
                return true;
            }
        };
        let start = if snaps { snapped(position) } else { position };
        patterning.shaping = Some(Shaping {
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
    pub fn drag_pattern(&self, at: Vec2, invert: bool) {
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let position = state.view.map_position(at);
            let position = if snaps { snapped(position) } else { position };
            let patterning = &mut state.editing.patterning;
            if let Some(shaping) = &mut patterning.shaping {
                shaping.end = position;
                shaping.is_moved |= (at - shaping.window).length() > CLICK;
            } else if let Some(reshaping) = &mut patterning.reshaping {
                reshaping.to = Some(position);
            } else {
                return;
            }
        }
        self.shared.change(|_| ());
    }

    /// Puts the shape into the map, or the corner at its new place, or chooses the pattern that
    /// was clicked. Returns whether the map has changed.
    pub fn release_pattern(&self) -> bool {
        let (shaping, reshaping) = {
            let patterning = &mut lock(&self.shared.state).editing.patterning;
            (patterning.shaping.take(), patterning.reshaping.take())
        };
        self.shared.change(|_| ());
        if let Some(Shaping { start, end, is_ellipse, origin, is_moved, .. }) = shaping {
            if !is_moved {
                self.choose_pattern(origin);
                return false;
            }
            if start.x == end.x || start.y == end.y {
                return false;
            }
            let points = if is_ellipse { ellipse(start, end) } else { rectangle(start, end) };
            _ = self.forget_pattern();
            return self.insert_pattern(&points);
        }
        let Some(Reshaping { corner, to: Some(to) }) = reshaping else { return false };
        let Some(number) = self.chosen_pattern() else { return false };
        self.change_patterns(|editor, _| editor.move_pattern_corner(number, corner, to))
    }

    /// Adds a point to the polygon at a point of the window; a click on its first point closes
    /// and finishes it. Returns whether the map has changed.
    pub fn add_pattern_point(&self, at: Vec2, invert: bool) -> bool {
        if !self.draws_patterns() || self.brush().pattern.shape != PatternShape::Polygon {
            return false;
        }
        _ = self.forget_pattern();
        self.hover_pattern(Some(at), invert);
        self.add_point(at)
    }

    /// Puts the finished polygon into the map. One that crosses itself is refused, and its points
    /// stay. Returns whether the map has changed.
    pub(crate) fn draw_pattern_polygon(&self, points: &[Vec2]) -> bool {
        if crosses_itself(points) {
            lock(&self.shared.state).editing.patterning.refused = true;
            return false;
        }
        self.insert_pattern(points)
    }

    /// Whether the last polygon was refused because it crosses itself. Asking forgets it.
    pub fn take_pattern_refusal(&self) -> bool {
        std::mem::take(&mut lock(&self.shared.state).editing.patterning.refused)
    }

    /// Chooses the texture of new patterns, or a plain colour, and its usual colour. A chosen
    /// pattern takes them on. Returns whether the map has changed.
    pub fn set_pattern_texture(&self, texture: Option<TextureRef>) -> bool {
        let library = self.shared.workspace.library();
        let mut brush = self.brush();
        brush.pattern.color = usual_color(library.as_deref(), texture.as_ref());
        brush.pattern.texture = texture;
        self.shared.workspace.settings().set_pattern(&brush.pattern);
        self.change_brush(brush);
        self.restyle_pattern()
    }

    /// Gives the chosen pattern the look of the brush. Returns whether the map has changed.
    pub fn restyle_pattern(&self) -> bool {
        self.follow_pattern();
        let Some(number) = self.chosen_pattern() else { return false };
        let style = self.brush().pattern.style();
        self.change_patterns(|editor, library| editor.restyle_pattern(library, number, &style))
    }

    /// Removes the corner of the chosen pattern under a point of the window, or the pattern if it
    /// has three. Returns whether the map has changed.
    pub fn remove_pattern_corner(&self, at: Vec2) -> bool {
        self.follow_pattern();
        let found = {
            let state = lock(&self.shared.state);
            let Some(chosen) = &state.editing.patterning.chosen else { return false };
            let position = state.view.map_position(at);
            let reach = NEAR_CORNER * state.density.unwrap_or(1.0) / state.view.scale();
            let found = corner_at(std::slice::from_ref(&chosen.outline), position, reach);
            found.map(|(_, corner)| (chosen.number, corner))
        };
        let Some((number, Corner::Point(corner))) = found else { return false };
        self.change_patterns(|editor, _| editor.remove_pattern_corner(number, corner))
    }

    /// Whether a pattern is chosen.
    pub fn has_chosen_pattern(&self) -> bool {
        self.follow_pattern();
        self.chosen_pattern().is_some()
    }

    /// Size of the rectangle or ellipse being dragged, in cells.
    pub(crate) fn pattern_shape_size(&self) -> Option<Vec2> {
        let patterning = &lock(&self.shared.state).editing.patterning;
        let shaping = patterning.shaping.filter(|shaping| shaping.is_moved)?;
        let size = shaping.end - shaping.start;
        Some(Vec2::new(size.x.abs(), size.y.abs()) * (1.0 / CELL))
    }

    /// Marks the corner of the chosen pattern under a point of the window, shows the next point of
    /// a polygon, and follows changes of the chosen pattern, for example by undo.
    pub(crate) fn hover_pattern(&self, at: Option<Vec2>, invert: bool) {
        self.follow_pattern();
        let shape = self.brush().pattern.shape;
        let snaps = self.shared.workspace.settings().snaps() != invert;
        let changed = {
            let mut state = lock(&self.shared.state);
            let reach = NEAR_CORNER * state.density.unwrap_or(1.0) / state.view.scale();
            let position = at.map(|at| state.view.map_position(at));
            let next = position.filter(|_| shape == PatternShape::Polygon);
            let pointer = next.map(|at| if snaps { snapped(at) } else { at });
            let editing = &mut state.editing;
            let hovered = editing.patterning.chosen.as_ref().and_then(|chosen| {
                let outline = std::slice::from_ref(&chosen.outline);
                corner_at(outline, position?, reach).map(|(_, corner)| corner)
            });
            let changed = editing.patterning.hovered != hovered || editing.pointer != pointer;
            (editing.patterning.hovered, editing.pointer) = (hovered, pointer);
            changed
        };
        if changed {
            self.shared.change(|_| ());
        }
    }

    /// Chooses no pattern. Returns whether one was chosen.
    pub(crate) fn forget_pattern(&self) -> bool {
        let was_chosen = {
            let patterning = &mut lock(&self.shared.state).editing.patterning;
            patterning.hovered = None;
            patterning.chosen.take().is_some()
        };
        if was_chosen {
            self.shared.change(|state| state.status.selection += 1);
        }
        was_chosen
    }

    /// Stops drawing a shape and moving a corner, without changing the map.
    pub(crate) fn stop_patterning(&self) {
        lock(&self.shared.state).editing.patterning.stop();
    }

    fn chosen_pattern(&self) -> Option<usize> {
        lock(&self.shared.state).editing.patterning.chosen.as_ref().map(|chosen| chosen.number)
    }

    /// The number of the pattern at a position of the map.
    fn pattern_under(&self, position: Vec2) -> Option<usize> {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        pattern_at(shown_level(&map, index)?, position)
    }

    /// Chooses the pattern at a position of the map, or none, and takes on its look. The layer
    /// of new patterns stays.
    fn choose_pattern(&self, position: Vec2) {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        let found = shown_level(&map, index).and_then(|level| {
            let number = pattern_at(level, position)?;
            let pattern = level.patterns.get(number)?;
            let chosen = ChosenPattern {
                level: level.index,
                number,
                id: pattern.common.node_id,
                outline: pattern_outline(pattern),
            };
            Some((chosen, pattern_style(pattern)))
        });
        let Some((chosen, style)) = found else {
            _ = self.forget_pattern();
            return;
        };
        lock(&self.shared.state).editing.patterning.chosen = Some(chosen);
        let mut brush = self.brush();
        let pattern = &mut brush.pattern;
        pattern.texture = style.texture;
        pattern.color = style.color;
        pattern.rotation = style.rotation;
        pattern.outline = style.outline;
        brush.pattern = brush.pattern.clamped();
        self.shared.workspace.settings().set_pattern(&brush.pattern);
        self.change_brush(brush);
    }

    /// Finds the chosen pattern in the map again, by its id; it is no longer chosen if it has gone
    /// or the shown level has changed.
    fn follow_pattern(&self) {
        let map = self.shared.map();
        let changed = {
            let mut state = lock(&self.shared.state);
            let level = shown_level(&map, state.status.level);
            let patterning = &mut state.editing.patterning;
            let Some(chosen) = &mut patterning.chosen else { return };
            let found = level.filter(|level| level.index == chosen.level).and_then(|level| {
                let patterns = level.patterns.iter().enumerate();
                let mut same = patterns.filter(|(_, p)| !p.common.locked);
                match chosen.id {
                    Some(id) => same.find(|(_, p)| p.common.node_id == Some(id)),
                    None => same.find(|(number, _)| *number == chosen.number),
                }
            });
            match found {
                Some((number, pattern)) => {
                    let outline = pattern_outline(pattern);
                    let changed = number != chosen.number || outline != chosen.outline;
                    (chosen.number, chosen.outline) = (number, outline);
                    changed
                }
                None => {
                    (patterning.chosen, patterning.hovered) = (None, None);
                    true
                }
            }
        };
        if changed {
            self.shared.change(|state| state.status.selection += 1);
        }
    }

    fn insert_pattern(&self, points: &[Vec2]) -> bool {
        let brush = self.brush().pattern;
        let style = brush.style();
        let is_changed =
            self.change_patterns(|editor, library| editor.insert_pattern(library, points, &style));
        if is_changed {
            if let Some(texture) = brush.texture {
                self.shared.workspace.settings().add_recent_object(texture);
            }
        }
        is_changed
    }

    fn change_patterns(&self, build: impl FnOnce(&Editor, &Library) -> Edit) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| Editor::new(&map, level));
        let library = self.shared.workspace.library().unwrap_or_default();
        let Some(editor) = editor else { return false };
        let is_changed = self.shared.perform(build(&editor, &library), Vec::new());
        if is_changed {
            self.follow_pattern();
        }
        is_changed
    }
}
