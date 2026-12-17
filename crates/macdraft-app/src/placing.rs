//! Finding new objects, paths and walls, and placing them with the pointer (REQ-020, REQ-021,
//! REQ-023). What is at the pointer is part of the picture only. A click puts an object into the
//! map, or adds a point to a line.

use std::cmp::Reverse;
use std::collections::HashMap;

use macdraft_core::browse::{self, Query};
use macdraft_core::edit::{Edit, Editor, LineStyle, NewLine, NewObject, WIDTHS};
use macdraft_core::library::Library;
use macdraft_core::map::{Joint, List, MapFile, Object, Placement};
use macdraft_core::replace::Choices;
use macdraft_core::scene::{Assets as _, CELL};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};

use crate::editing::NEAR_HANDLE;
use crate::session::Session;
use crate::workspace::lock;

/// Distance of the positions that objects snap to.
const STEP: f64 = CELL / 2.0;
/// Of what is not placed yet.
pub(crate) const OPACITY: f64 = 0.6;
const WHITE: Color = Color { a: 255, r: 255, g: 255, b: 255 };
/// Of a path whose texture cannot be read.
const WIDTH: f64 = CELL;
/// For maps without a palette.
const NEUTRAL: Color = Color { a: 255, r: 138, g: 138, b: 138 };
/// Layer 1 of the user.
const LAYER: i32 = 100;

/// Where to look for objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    All,
    /// Those of the map, frequent ones first.
    Map,
    /// Those placed last on any map.
    Recent,
    Favorites,
}

/// What new objects, paths and walls look like.
#[derive(Debug, Clone, PartialEq)]
pub struct Brush {
    /// Nothing while no object is being placed.
    pub texture: Option<TextureRef>,
    /// Whether the texture takes on the colour.
    pub is_colorable: bool,
    /// In degrees.
    pub rotation: f64,
    pub scale: f64,
    pub mirror: bool,
    pub layer: i32,
    pub shadow: bool,
    pub color: Color,
    /// The layer above is used for paths as well.
    pub line: LineStyle,
}

impl Brush {
    pub fn new(map: &MapFile) -> Self {
        Self {
            texture: None,
            is_colorable: false,
            rotation: 0.0,
            scale: 1.0,
            mirror: false,
            layer: LAYER,
            shadow: map.world.object_shadow,
            color: map.header.object_colors.first().copied().unwrap_or(NEUTRAL),
            line: LineStyle {
                width: WIDTH,
                smoothness: 1.0,
                layer: LAYER,
                fade_in: false,
                fade_out: false,
                grow: false,
                shrink: false,
                joint: Joint::Bevel,
                shadow: map.world.wall_shadow,
                color: WHITE,
            },
        }
    }

    /// Objects if nothing is being placed.
    pub fn list(&self) -> List {
        self.texture.as_ref().and_then(List::of).unwrap_or(List::Objects)
    }

    /// A path or wall through these points, nothing for objects.
    pub(crate) fn line(&self, points: Vec<Vec2>, closed: bool) -> Option<NewLine> {
        let list = Some(self.list()).filter(|list| *list != List::Objects)?;
        let style = LineStyle { layer: self.layer, ..self.line.clone() };
        Some(NewLine { list, texture: self.texture.clone()?, points, closed, style })
    }

    /// The object that appears at a position of the map.
    fn object(&self, position: Vec2) -> Option<NewObject> {
        if self.list() != List::Objects {
            return None;
        }
        Some(NewObject {
            texture: self.texture.clone()?,
            placement: Placement {
                position,
                rotation: self.rotation.to_radians(),
                scale: Vec2::new(self.scale, self.scale),
            },
            mirror: self.mirror,
            layer: self.layer,
            shadow: self.shadow,
            color: self.is_colorable.then_some(self.color),
        })
    }

    /// The object for the picture.
    pub(crate) fn ghost(&self, position: Vec2) -> Option<Object> {
        let NewObject { texture, placement, mirror, layer, shadow, color } =
            self.object(position)?;
        Some(Object {
            at: usize::MAX,
            common: Default::default(),
            placement,
            mirror,
            texture: Some(texture),
            layer,
            shadow,
            block_light: false,
            custom_color: color,
            opacity: OPACITY,
        })
    }
}

/// The nearest position on whole and half cells.
pub(crate) fn snapped(position: Vec2) -> Vec2 {
    let snap = |value: f64| (value / STEP).round() * STEP;
    Vec2::new(snap(position.x), snap(position.y))
}

impl Session {
    /// Textures from the packs for elements of one kind. Nothing while the packs are still being
    /// searched. May take a moment.
    pub fn textures(
        &self,
        list: List,
        scope: Scope,
        search: &str,
        pack: Option<&str>,
        tag: Option<&str>,
    ) -> Choices {
        let Some(library) = self.shared.workspace.library() else { return Choices::default() };
        let settings = self.shared.workspace.settings();
        let only = match scope {
            Scope::All => None,
            Scope::Map => Some(self.textures_of_map(list)),
            Scope::Recent => Some(settings.recent_objects()),
            Scope::Favorites => Some(settings.favorite_objects()),
        };
        let (pack, tag) = (pack.map(str::to_owned), tag.map(str::to_owned));
        browse::textures(
            &library,
            list.category(),
            &Query { search: search.to_owned(), pack, tag, only },
        )
    }

    fn textures_of_map(&self, list: List) -> Vec<TextureRef> {
        let map = self.shared.map();
        let mut counts: HashMap<&TextureRef, usize> = HashMap::new();
        let elements = map.world.levels.iter().flat_map(|level| level.elements());
        let elements = elements.filter(|element| element.place().list == list);
        for texture in elements.filter_map(|e| e.texture()).filter(|t| !t.is_null()) {
            *counts.entry(texture).or_default() += 1;
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by_key(|(texture, count)| (Reverse(*count), *texture));
        counts.into_iter().map(|(texture, _)| texture.clone()).collect()
    }

    /// Colours that the map offers for objects.
    pub fn palette(&self) -> Vec<Color> {
        self.shared.map().header.object_colors.clone()
    }

    pub fn brush(&self) -> Brush {
        let known = lock(&self.shared.state).editing.brush.clone();
        known.unwrap_or_else(|| Brush::new(&self.shared.map()))
    }

    /// Changes everything but the texture.
    pub fn set_brush(&self, brush: Brush) {
        let before = self.brush();
        let numbers = [brush.rotation, brush.scale, brush.line.width, brush.line.smoothness];
        if !numbers.iter().all(|number| number.is_finite()) {
            return;
        }
        let Brush { texture, is_colorable, .. } = before;
        let scale = brush.scale.clamp(0.01, 100.0);
        let rotation = brush.rotation.rem_euclid(360.0);
        let line = LineStyle {
            width: brush.line.width.clamp(*WIDTHS.start(), *WIDTHS.end()),
            smoothness: brush.line.smoothness.clamp(0.0, 1.0),
            ..brush.line
        };
        self.change_brush(Brush { texture, is_colorable, scale, rotation, line, ..brush });
    }

    fn change_brush(&self, brush: Brush) {
        self.shared.change(|state| {
            state.editing.brush = Some(brush);
            state.status.selection += 1;
        });
        self.shared.prepare_again();
    }

    /// From now on an object is at the pointer, or a path or wall is drawn, until `cancel_editing`.
    /// A path becomes as wide as its texture is high.
    pub fn start_placing(&self, texture: TextureRef) {
        self.stop_drag();
        self.shared.choose(Vec::new());
        let library = self.shared.workspace.library();
        let is_colorable = library.is_some_and(|l| browse::is_colorable(&l, &texture));
        let mut brush = self.brush();
        if brush.texture.as_ref() != Some(&texture) && List::of(&texture) == Some(List::Paths) {
            let images = lock(&self.shared.state).images.clone();
            let size = images.and_then(|(_, images)| images.size(&texture));
            brush.line.width = size.map_or(WIDTH, |(_, height)| f64::from(height));
        }
        lock(&self.shared.state).editing.line.clear();
        self.change_brush(Brush { texture: Some(texture), is_colorable, ..brush });
    }

    /// Puts the texture away, with an unfinished line. Returns whether there was one.
    pub fn stop_placing(&self) -> bool {
        let brush = self.brush();
        if brush.texture.is_none() {
            return false;
        }
        {
            let editing = &mut lock(&self.shared.state).editing;
            editing.pointer = None;
            editing.line.clear();
        }
        self.change_brush(Brush { texture: None, is_colorable: false, ..brush });
        true
    }

    /// The pointer is at a point of the window, or has left it. `invert` turns snapping on or off
    /// for the moment.
    pub fn hover(&self, at: Option<Vec2>, invert: bool) {
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let is_placing = state.editing.is_placing();
            let position = at.filter(|_| is_placing).map(|at| state.view.map_position(at));
            let position = position.map(|at| if snaps { snapped(at) } else { at });
            if state.editing.pointer == position {
                return;
            }
            state.editing.pointer = position;
            // Before its first point there is nothing to see of a line.
            let brush = state.editing.brush.as_ref();
            if brush.is_some_and(|b| b.list() != List::Objects) && state.editing.line.is_empty() {
                return;
            }
        }
        self.shared.prepare_again();
    }

    /// Puts the object at the pointer into the map, or adds a point to the line. A click on its
    /// first point closes and finishes it. Returns whether the map has changed. Objects are only
    /// placed inside of the map.
    pub fn place(&self, at: Vec2, invert: bool) -> bool {
        self.hover(Some(at), invert);
        if self.brush().list() != List::Objects {
            return self.add_point(at);
        }
        let map = self.shared.map();
        let (position, level) = {
            let state = lock(&self.shared.state);
            (state.editing.pointer, state.status.level)
        };
        let size = Vec2::new(f64::from(map.world.width), f64::from(map.world.height)) * CELL;
        let is_inside = |p: &Vec2| (0.0..=size.x).contains(&p.x) && (0.0..=size.y).contains(&p.y);
        let object = position.filter(is_inside).and_then(|p| self.brush().object(p));
        let Some(object) = object.filter(|_| level.is_some()) else { return false };
        // The new object is easier to see without another one above it.
        lock(&self.shared.state).editing.pointer = None;
        self.insert(&object.texture, |editor, library| editor.insert(library, &object).0)
    }

    fn insert(&self, texture: &TextureRef, build: impl FnOnce(&Editor, &Library) -> Edit) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| Editor::new(&map, level));
        let library = self.shared.workspace.library();
        let (Some(editor), Some(library)) = (editor, library) else { return false };
        let is_changed = self.shared.perform(build(&editor, &library), Vec::new());
        if is_changed {
            self.shared.workspace.settings().add_recent_object(texture.clone());
        }
        is_changed
    }

    /// `at` is where the pointer really is, also if the point snaps to another place.
    fn add_point(&self, at: Vec2) -> bool {
        let closes = {
            let mut state = lock(&self.shared.state);
            let reach = NEAR_HANDLE * state.density.unwrap_or(1.0) / state.view.scale();
            let at = state.view.map_position(at);
            let Some(point) = state.editing.pointer else { return false };
            let line = &mut state.editing.line;
            let is_first = |first: &Vec2| *first == point || (*first - at).length() <= reach;
            let closes = line.len() > 2 && line.first().is_some_and(is_first);
            if !closes && line.last() != Some(&point) {
                line.push(point);
            }
            closes
        };
        if closes {
            return self.end_line(true);
        }
        self.line_has_changed();
        false
    }

    fn line_has_changed(&self) {
        self.shared.change(|state| state.status.selection += 1);
        self.shared.prepare_again();
    }

    /// Puts the line into the map, if it has enough points. Returns whether the map has changed.
    pub fn finish_line(&self) -> bool {
        self.end_line(false)
    }

    fn end_line(&self, closed: bool) -> bool {
        let points = lock(&self.shared.state).editing.line.clone();
        let Some(line) = self.brush().line(points, closed) else { return false };
        let is_changed =
            self.insert(&line.texture, |editor, library| editor.insert_line(library, &line).0);
        if is_changed {
            lock(&self.shared.state).editing.line.clear();
            self.line_has_changed();
        }
        is_changed
    }

    /// Takes the last point of the line away. Returns whether there was one.
    pub fn remove_last_point(&self) -> bool {
        let was_there = lock(&self.shared.state).editing.line.pop().is_some();
        if was_there {
            self.line_has_changed();
        }
        was_there
    }

    /// Returns whether a line was being drawn.
    pub(crate) fn discard_line(&self) -> bool {
        let was_there = !std::mem::take(&mut lock(&self.shared.state).editing.line).is_empty();
        if was_there {
            self.line_has_changed();
        }
        was_there
    }

    /// Whether a line is being drawn.
    pub fn is_drawing(&self) -> bool {
        !lock(&self.shared.state).editing.line.is_empty()
    }
}
