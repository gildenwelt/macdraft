//! Finding new objects and placing them with the pointer (REQ-020, REQ-021). An object at the
//! pointer is part of the picture only. A click puts it into the map.

use std::cmp::Reverse;
use std::collections::HashMap;

use macdraft_core::browse::{self, Query};
use macdraft_core::edit::{Editor, NewObject};
use macdraft_core::map::{MapFile, Object, Placement};
use macdraft_core::replace::Choices;
use macdraft_core::scene::CELL;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};

use crate::session::Session;
use crate::workspace::lock;

/// Distance of the positions that objects snap to.
const STEP: f64 = CELL / 2.0;
/// Of an object that is not placed yet.
const OPACITY: f64 = 0.6;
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

/// What new objects look like.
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
        }
    }

    /// The object that appears at a position of the map.
    fn object(&self, position: Vec2) -> Option<NewObject> {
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
    /// Objects from the packs. Nothing while these are still being searched. May take a moment.
    pub fn objects(
        &self,
        scope: Scope,
        search: &str,
        pack: Option<&str>,
        tag: Option<&str>,
    ) -> Choices {
        let Some(library) = self.shared.workspace.library() else { return Choices::default() };
        let settings = self.shared.workspace.settings();
        let only = match scope {
            Scope::All => None,
            Scope::Map => Some(self.objects_of_map()),
            Scope::Recent => Some(settings.recent_objects()),
            Scope::Favorites => Some(settings.favorite_objects()),
        };
        let (pack, tag) = (pack.map(str::to_owned), tag.map(str::to_owned));
        browse::objects(&library, &Query { search: search.to_owned(), pack, tag, only })
    }

    fn objects_of_map(&self) -> Vec<TextureRef> {
        let map = self.shared.map();
        let mut counts: HashMap<&TextureRef, usize> = HashMap::new();
        let objects = map.world.levels.iter().flat_map(|level| &level.objects);
        for texture in objects.filter_map(|o| o.texture.as_ref()).filter(|t| !t.is_null()) {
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
        if !(brush.rotation.is_finite() && brush.scale.is_finite()) {
            return;
        }
        let Brush { texture, is_colorable, .. } = before;
        let scale = brush.scale.clamp(0.01, 100.0);
        let rotation = brush.rotation.rem_euclid(360.0);
        self.change_brush(Brush { texture, is_colorable, scale, rotation, ..brush });
    }

    fn change_brush(&self, brush: Brush) {
        self.shared.change(|state| {
            state.editing.brush = Some(brush);
            state.status.selection += 1;
        });
        self.shared.prepare_again();
    }

    /// From now on the object is at the pointer, until `cancel_editing`.
    pub fn start_placing(&self, texture: TextureRef) {
        self.stop_drag();
        self.shared.choose(Vec::new());
        let library = self.shared.workspace.library();
        let is_colorable = library.is_some_and(|l| browse::is_colorable(&l, &texture));
        self.change_brush(Brush { texture: Some(texture), is_colorable, ..self.brush() });
    }

    /// Returns whether an object was at the pointer.
    pub(crate) fn stop_placing(&self) -> bool {
        let brush = self.brush();
        if brush.texture.is_none() {
            return false;
        }
        lock(&self.shared.state).editing.pointer = None;
        self.change_brush(Brush { texture: None, is_colorable: false, ..brush });
        true
    }

    /// The pointer is at a point of the window, or has left it. `invert` turns snapping on or off
    /// for the moment.
    pub fn hover(&self, at: Option<Vec2>, invert: bool) {
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let is_placing = state.editing.brush.as_ref().is_some_and(|b| b.texture.is_some());
            let position = at.filter(|_| is_placing).map(|at| state.view.map_position(at));
            let position = position.map(|at| if snaps { snapped(at) } else { at });
            if state.editing.pointer == position {
                return;
            }
            state.editing.pointer = position;
        }
        self.shared.prepare_again();
    }

    /// Puts the object at the pointer into the map. Returns whether the map has changed. Outside
    /// of the map nothing happens.
    pub fn place(&self, at: Vec2, invert: bool) -> bool {
        self.hover(Some(at), invert);
        let map = self.shared.map();
        let (position, level) = {
            let state = lock(&self.shared.state);
            (state.editing.pointer, state.status.level)
        };
        let size = Vec2::new(f64::from(map.world.width), f64::from(map.world.height)) * CELL;
        let is_inside = |p: &Vec2| (0.0..=size.x).contains(&p.x) && (0.0..=size.y).contains(&p.y);
        let object = position.filter(is_inside).and_then(|p| self.brush().object(p));
        let library = self.shared.workspace.library();
        let editor = level.and_then(|level| Editor::new(&map, level));
        let (Some(object), Some(library), Some(editor)) = (object, library, editor) else {
            return false;
        };
        // The new object is easier to see without another one above it.
        lock(&self.shared.state).editing.pointer = None;
        let (edit, _) = editor.insert(&library, &object);
        let is_changed = self.shared.perform(edit, Vec::new());
        if is_changed {
            self.shared.workspace.settings().add_recent_object(object.texture);
        }
        is_changed
    }
}
