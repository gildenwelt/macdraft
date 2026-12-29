//! Finding new objects, paths, walls, doors and lights, and placing them with the pointer (REQ-020,
//! REQ-021, REQ-023, REQ-024, REQ-027). What is at the pointer is part of the picture only. A click puts an
//! object or a door into the map, or adds a point to a line.

use std::cmp::Reverse;
use std::collections::HashMap;

use macdraft_core::browse::{self, Query};
use macdraft_core::edit::{
    self, Edit, Editor, LineStyle, NewLight, NewLine, NewObject, NewPortal, Spot, TextStyle,
    CAVE_SIZES, LIGHT_INTENSITIES, LIGHT_RANGES, NO_TEXTURE, RADII, WIDTHS,
};
use macdraft_core::library::Library;
use macdraft_core::map::{
    is_portal, Joint, Level, Light, List, MapFile, Object, Placement, PortalPlace,
};
use macdraft_core::pack::Category;
use macdraft_core::replace::Choices;
use macdraft_core::scene::{Assets as _, CELL};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_render::Images;

use crate::building::{BuildingBrush, BuildingShape};
use crate::editing::NEAR_HANDLE;
use crate::material::MaterialStyle;
use crate::pattern::{PatternBrush, PATTERN_CATEGORIES};
use crate::roof::RoofBrush;
use crate::scatter::{ScatterBrush, Scattered};
use crate::session::Session;
use crate::settings::{CaveStyle, TagFilter};
use crate::terrain::TerrainStyle;
use crate::water::WaterBrush;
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
/// Width of an opening, and of a door whose image cannot be read, as in the original.
const OPENING: f64 = 256.0;
/// In points: how far from a wall the pointer finds a place for a door.
pub(crate) const NEAR_WALL: f64 = 16.0;

/// What is being placed, by the folder of its texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Objects,
    Paths,
    Walls,
    Portals,
    /// Only for finding textures: terrain is painted, not placed.
    Terrain,
    Lights,
    /// Texts have no texture: they are written on the map.
    Texts,
    /// Floors of buildings, by their tileset (REQ-029).
    Buildings,
    /// Caves are painted; their textures are those of the cave of a level (REQ-031).
    Caves,
    /// Water has no texture: it is painted (REQ-032).
    Water,
    /// Materials are painted into a layer (REQ-033).
    Materials,
    /// Patterns are drawn as shapes, with a texture or without (REQ-034).
    Patterns,
    /// Roofs are drawn along a ridge, by their style (REQ-036).
    Roofs,
    /// Prefabs are files of their own, not textures (REQ-038).
    Prefabs,
    /// The trace image is a picture from anywhere, not part of the map (REQ-040).
    Trace,
}

impl Kind {
    pub fn of(texture: &TextureRef) -> Self {
        if texture.path() == NO_TEXTURE || is_portal(texture) {
            return Self::Portals;
        }
        if is_tileset(texture) {
            return Self::Buildings;
        }
        match texture.inner().and_then(Category::of) {
            Some(Category::Caves) => return Self::Caves,
            Some(Category::Materials) => return Self::Materials,
            _ => {}
        }
        match List::of(texture) {
            Some(List::Paths) => Self::Paths,
            Some(List::Walls) => Self::Walls,
            Some(List::Lights) => Self::Lights,
            Some(List::Roofs) => Self::Roofs,
            _ => Self::Objects,
        }
    }

    pub fn category(self) -> Option<Category> {
        match self {
            Self::Objects => Some(Category::Objects),
            Self::Paths => Some(Category::Paths),
            Self::Walls => Some(Category::Walls),
            Self::Portals => Some(Category::Portals),
            Self::Terrain => Some(Category::Terrain),
            Self::Lights => Some(Category::Lights),
            Self::Texts => None,
            Self::Buildings => Some(Category::SmartTilesets),
            Self::Caves => Some(Category::Caves),
            Self::Water => None,
            Self::Materials => Some(Category::Materials),
            Self::Patterns => Some(Category::Patterns),
            Self::Roofs => Some(Category::Roofs),
            Self::Prefabs | Self::Trace => None,
        }
    }
}

impl From<List> for Kind {
    fn from(list: List) -> Self {
        match list {
            List::Patterns => Self::Patterns,
            List::Objects => Self::Objects,
            List::Paths => Self::Paths,
            List::Walls => Self::Walls,
            List::Roofs => Self::Roofs,
            List::Lights => Self::Lights,
            List::Texts => Self::Texts,
        }
    }
}

/// What new doors, windows and openings look like (REQ-024).
#[derive(Debug, Clone, PartialEq)]
pub struct PortalStyle {
    /// Blocks light.
    pub closed: bool,
    /// The image looks to the other side.
    pub flip: bool,
    /// Of openings, in map units.
    pub width: f64,
}

/// What new lights look like (REQ-027). Their rotation is that of the brush.
#[derive(Debug, Clone, PartialEq)]
pub struct LightStyle {
    /// In cells.
    pub range: f64,
    pub intensity: f64,
    pub color: Color,
    pub shadows: bool,
}

impl LightStyle {
    fn new(map: &MapFile) -> Self {
        let usual = NewLight::usual(Vec2::default());
        let color = map.header.light_colors.first().copied().unwrap_or(usual.color);
        Self { range: usual.range, intensity: usual.intensity, color, shadows: usual.shadows }
    }
}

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
    pub portal: PortalStyle,
    pub terrain: TerrainStyle,
    pub light: LightStyle,
    /// Kept in the settings.
    pub text: TextStyle,
    /// Kept in the settings.
    pub building: BuildingBrush,
    /// Kept in the settings.
    pub cave: CaveStyle,
    /// Kept in the settings.
    pub water: WaterBrush,
    /// Kept in the settings.
    pub material: MaterialStyle,
    /// Kept in the settings.
    pub pattern: PatternBrush,
    /// Kept in the settings.
    pub roof: RoofBrush,
    /// Kept in the settings.
    pub scatter: ScatterBrush,
    /// The look of the next scattered object; nothing while placing one at a time.
    pub scattered: Option<Scattered>,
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
            portal: PortalStyle { closed: true, flip: false, width: OPENING },
            terrain: TerrainStyle::default(),
            light: LightStyle::new(map),
            text: TextStyle::default(),
            building: BuildingBrush::default(),
            cave: CaveStyle::default(),
            water: WaterBrush::default(),
            material: MaterialStyle::default(),
            pattern: PatternBrush::default(),
            roof: RoofBrush::default(),
            scatter: ScatterBrush::default(),
            scattered: None,
        }
    }

    /// Objects if nothing is being placed.
    pub fn kind(&self) -> Kind {
        self.texture.as_ref().map_or(Kind::Objects, Kind::of)
    }

    /// A path or wall through these points, nothing for objects and doors.
    pub(crate) fn line(&self, points: Vec<Vec2>, closed: bool) -> Option<NewLine> {
        let list = match self.kind() {
            Kind::Paths => List::Paths,
            Kind::Walls => List::Walls,
            Kind::Objects
            | Kind::Portals
            | Kind::Terrain
            | Kind::Lights
            | Kind::Texts
            | Kind::Buildings
            | Kind::Caves
            | Kind::Water
            | Kind::Materials
            | Kind::Patterns
            | Kind::Roofs
            | Kind::Prefabs
            | Kind::Trace => return None,
        };
        let style = LineStyle { layer: self.layer, ..self.line.clone() };
        Some(NewLine { list, texture: self.texture.clone()?, points, closed, style })
    }

    /// The object that appears at a position of the map.
    pub(crate) fn object(&self, position: Vec2) -> Option<NewObject> {
        if self.kind() != Kind::Objects {
            return None;
        }
        let scattered = self.scattered.filter(|_| self.scatter.on);
        let rotation = scattered.map_or(self.rotation, |s| s.rotation);
        let scale = scattered.map_or(self.scale, |s| s.scale);
        let color = scattered.and_then(|s| s.color).unwrap_or(self.color);
        Some(NewObject {
            texture: self.texture.clone()?,
            placement: Placement {
                position,
                rotation: rotation.to_radians(),
                scale: Vec2::new(scale, scale),
            },
            mirror: self.mirror,
            layer: self.layer,
            shadow: self.shadow,
            color: self.is_colorable.then_some(color),
        })
    }

    /// The light that appears at a position of the map.
    fn new_light(&self, position: Vec2) -> Option<NewLight> {
        let texture = self.texture.clone().filter(|_| self.kind() == Kind::Lights)?;
        let LightStyle { range, intensity, color, shadows } = self.light;
        let rotation = self.rotation.to_radians();
        Some(NewLight { texture, position, rotation, range, intensity, color, shadows })
    }

    /// The light for the picture.
    pub(crate) fn ghost_light(&self, position: Vec2) -> Option<Light> {
        self.new_light(position).map(|light| light.light())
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

/// The categories of floor textures.
const TILESETS: [Category; 3] =
    [Category::SimpleTilesets, Category::SmartTilesets, Category::DoubleSmartTilesets];

fn is_tileset(texture: &TextureRef) -> bool {
    texture.inner().and_then(Category::of).is_some_and(|category| TILESETS.contains(&category))
}

/// Half the width of a door: that of its image, or the chosen one for openings.
pub(crate) fn portal_radius(texture: &TextureRef, width: f64, images: Option<&Images>) -> f64 {
    let width = if texture.path() == NO_TEXTURE {
        width
    } else {
        let size = images.and_then(|images| images.size(texture));
        size.map_or(OPENING, |(width, _)| f64::from(width))
    };
    (width / 2.0).clamp(*RADII.start(), *RADII.end())
}

/// The place on a wall for a door near a position. With snapping it moves along the wall in whole
/// and half cells, and to points where the wall goes on straight.
pub(crate) fn find_spot(
    level: &Level,
    at: Vec2,
    reach: f64,
    radius: f64,
    snaps: bool,
    except: Option<PortalPlace>,
) -> Option<Spot> {
    let found = edit::spot(level, at, reach, radius, snaps, except)?;
    if !snaps || found.share == 0.0 {
        return Some(found);
    }
    let along = (snapped(at) - found.position).dot(found.direction);
    let on_wall = found.position + found.direction * along;
    let moved = edit::spot(level, on_wall, 1.0, radius, false, except);
    Some(moved.filter(|spot| spot.wall == found.wall).unwrap_or(found))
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
        kind: Kind,
        scope: Scope,
        search: &str,
        pack: Option<&str>,
        tags: Option<&TagFilter>,
    ) -> Choices {
        let Some(library) = self.shared.workspace.library() else { return Choices::default() };
        let Some(category) = kind.category() else { return Choices::default() };
        let settings = self.shared.workspace.settings();
        let only = match scope {
            Scope::All => None,
            Scope::Map => Some(self.textures_of_map(kind)),
            Scope::Recent => Some(settings.recent_objects()),
            Scope::Favorites => Some(settings.favorite_objects()),
        };
        let pack = pack.map(str::to_owned);
        let tagged = tags.and_then(|filter| self.shared.workspace.tagged(filter));
        let query = Query { search: search.to_owned(), pack, tagged, only };
        let categories = match kind {
            Kind::Buildings => TILESETS,
            Kind::Patterns => PATTERN_CATEGORIES,
            _ => return browse::textures(&library, category, &query),
        };
        let mut all = Choices::default();
        for category in categories {
            let choices = browse::textures(&library, category, &query);
            all.textures.extend(choices.textures);
            all.unavailable += choices.unavailable;
            for pack in choices.packs {
                if !all.packs.contains(&pack) {
                    all.packs.push(pack);
                }
            }
        }
        all.packs.sort_by_key(|(_, name)| name.to_lowercase());
        all
    }

    fn textures_of_map(&self, kind: Kind) -> Vec<TextureRef> {
        let map = self.shared.map();
        let mut counts: HashMap<&TextureRef, usize> = HashMap::new();
        let levels = map.world.levels.iter();
        let textures: Vec<&TextureRef> = if kind == Kind::Portals {
            let walls = levels.flat_map(|level| &level.walls);
            walls.flat_map(|wall| &wall.portals).filter_map(|p| p.texture.as_ref()).collect()
        } else if kind == Kind::Buildings {
            levels.flat_map(|level| level.tiles.lookup.values()).collect()
        } else if kind == Kind::Caves {
            levels.filter_map(|level| level.cave.as_ref()?.texture.as_ref()).collect()
        } else if kind == Kind::Materials {
            let materials = levels.flat_map(|level| &level.materials);
            materials.filter_map(|material| material.texture.as_ref()).collect()
        } else if kind == Kind::Patterns {
            let patterns = levels.flat_map(|level| &level.patterns);
            patterns.filter_map(|pattern| pattern.texture.as_ref()).collect()
        } else if kind == Kind::Terrain {
            let slots = levels.flat_map(|level| level.terrain.iter().flat_map(|t| &t.slots));
            slots.filter_map(|slot| slot.texture.as_ref()).collect()
        } else {
            let elements = levels.flat_map(|level| level.elements());
            let elements = elements.filter(|element| Kind::from(element.place().list) == kind);
            elements.filter_map(|e| e.texture()).collect()
        };
        for texture in textures.into_iter().filter(|t| !t.is_null()) {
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
        let brush = known.unwrap_or_else(|| Brush::new(&self.shared.map()));
        let settings = self.shared.workspace.settings();
        let cave = settings.cave();
        let cave = CaveStyle { size: cave.size.min(CAVE_SIZES - 1), ..cave };
        let water = settings.water().clamped();
        let material = settings.material();
        let pattern = settings.pattern();
        Brush {
            pattern,
            roof: settings.roof(),
            scatter: settings.scatter(),
            text: settings.text(),
            building: settings.building(),
            cave,
            water,
            material,
            ..brush
        }
    }

    /// Changes everything but the texture.
    pub fn set_brush(&self, brush: Brush) {
        let before = self.brush();
        let numbers = [
            brush.rotation,
            brush.scale,
            brush.line.width,
            brush.line.smoothness,
            brush.portal.width,
            brush.light.range,
            brush.light.intensity,
        ];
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
        let width = (brush.portal.width / 2.0).clamp(*RADII.start(), *RADII.end()) * 2.0;
        let portal = PortalStyle { width, ..brush.portal };
        let Some(terrain) = brush.terrain.clamped() else { return };
        self.shared.workspace.settings().set_text(&brush.text);
        self.shared.workspace.settings().set_building(&brush.building);
        let cave = CaveStyle { size: brush.cave.size.min(CAVE_SIZES - 1), ..brush.cave };
        self.shared.workspace.settings().set_cave(cave);
        self.shared.workspace.settings().set_water(&brush.water.clamped());
        self.shared.workspace.settings().set_material(brush.material);
        self.shared.workspace.settings().set_pattern(&brush.pattern.clone().clamped());
        self.shared.workspace.settings().set_roof(&brush.roof);
        self.shared.workspace.settings().set_scatter(&ScatterBrush {
            on: before.scatter.on,
            textures: before.scatter.textures.clone(),
            ..brush.scatter.clone().clamped()
        });
        let light = LightStyle {
            range: brush.light.range.clamp(*LIGHT_RANGES.start(), *LIGHT_RANGES.end()),
            intensity: brush
                .light
                .intensity
                .clamp(*LIGHT_INTENSITIES.start(), *LIGHT_INTENSITIES.end()),
            ..brush.light
        };
        // The mode and the objects to scatter have their own methods.
        let scatter = ScatterBrush {
            on: before.scatter.on,
            textures: before.scatter.textures.clone(),
            ..brush.scatter.clone().clamped()
        };
        let scatters_otherwise = scatter.on && scatter != before.scatter;
        self.change_brush(Brush {
            texture,
            is_colorable,
            scale,
            rotation,
            line,
            portal,
            terrain,
            light,
            scatter,
            scattered: before.scattered,
            ..brush
        });
        self.follow_blasted();
        if scatters_otherwise {
            self.next_scattered();
        }
    }

    pub(crate) fn change_brush(&self, brush: Brush) {
        self.shared.change(|state| {
            state.editing.brush = Some(brush);
            state.status.selection += 1;
        });
        self.show_new_portal();
        self.shared.prepare_again();
    }

    /// The door at the pointer, or nothing.
    fn new_portal(&self, brush: &Brush) -> Option<NewPortal> {
        let texture = brush.texture.clone().filter(|_| brush.kind() == Kind::Portals)?;
        let images = lock(&self.shared.state).images.clone();
        let radius =
            portal_radius(&texture, brush.portal.width, images.as_ref().map(|(_, i)| &**i));
        let texture = Some(texture).filter(|texture| texture.path() != NO_TEXTURE);
        Some(NewPortal { texture, radius, closed: brush.portal.closed, flip: brush.portal.flip })
    }

    /// Finds the place on a wall for the door at the pointer again.
    fn show_new_portal(&self) {
        let map = self.shared.map();
        let brush = self.brush();
        let (pointer, level) = {
            let state = lock(&self.shared.state);
            (state.editing.portal_pointer, state.status.level)
        };
        let level = map.world.levels.iter().find(|known| Some(known.index) == level);
        let ghost = self.new_portal(&brush).and_then(|portal| {
            let (at, reach, snaps) = pointer?;
            let spot = find_spot(level?, at, reach, portal.radius, snaps, None)?;
            Some((spot, portal))
        });
        let mut state = lock(&self.shared.state);
        if state.editing.ghost != ghost {
            state.editing.ghost = ghost;
            drop(state);
            self.shared.prepare_again();
        }
    }

    /// From now on an object is at the pointer, or a path or wall is drawn, until `cancel_editing`.
    /// A path becomes as wide as its texture is high.
    pub fn start_placing(&self, texture: TextureRef) {
        self.stop_painting();
        self.stop_drag();
        self.shared.choose(Vec::new());
        let library = self.shared.workspace.library();
        let is_colorable = library.is_some_and(|l| browse::is_colorable(&l, &texture));
        let mut brush = self.brush();
        if brush.texture.as_ref() != Some(&texture) && Kind::of(&texture) == Kind::Paths {
            let images = lock(&self.shared.state).images.clone();
            let size = images.and_then(|(_, images)| images.size(&texture));
            brush.line.width = size.map_or(WIDTH, |(_, height)| f64::from(height));
        }
        if brush.texture.as_ref() != Some(&texture) && Kind::of(&texture) == Kind::Buildings {
            // As in the original, a tileset brings its own colour.
            let library = self.shared.workspace.library();
            let pack = library.as_ref().and_then(|l| l.resolve(&texture, None).ok());
            let color = pack.and_then(|p| p.tilesets.get(texture.path()).and_then(|t| t.color));
            brush.building.floor_color = color.unwrap_or(WHITE);
            self.shared.workspace.settings().set_building(&brush.building);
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
        _ = self.forget_building();
        {
            let editing = &mut lock(&self.shared.state).editing;
            editing.pointer = None;
            editing.portal_pointer = None;
            editing.ghost = None;
            editing.line.clear();
        }
        self.change_brush(Brush { texture: None, is_colorable: false, ..brush });
        true
    }

    /// The pointer is at a point of the window, or has left it. `invert` turns snapping on or off
    /// for the moment.
    pub fn hover(&self, at: Option<Vec2>, invert: bool) {
        if self.hover_painting(at) {
            return;
        }
        if self.works_on_buildings() {
            self.hover_building(at);
        }
        if self.paints_caves() {
            self.hover_cave(at);
        }
        if self.draws_water() {
            self.hover_water(at, invert);
            return;
        }
        if self.paints_materials() {
            self.hover_material(at);
            return;
        }
        if self.draws_patterns() {
            self.hover_pattern(at, invert);
            return;
        }
        if self.draws_roofs() {
            self.hover_roof(at, invert);
            return;
        }
        if self.places_prefabs() {
            self.hover_prefab(at, invert);
            return;
        }
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let is_placing = state.editing.is_placing();
            let position = at.filter(|_| is_placing).map(|at| state.view.map_position(at));
            let kind = state.editing.brush.as_ref().map_or(Kind::Objects, Brush::kind);
            if kind == Kind::Portals {
                let reach = NEAR_WALL * state.density.unwrap_or(1.0) / state.view.scale();
                state.editing.portal_pointer = position.map(|at| (at, reach, snaps));
                drop(state);
                self.show_new_portal();
                return;
            }
            let position = position.map(|at| if snaps { snapped(at) } else { at });
            if state.editing.pointer == position {
                return;
            }
            state.editing.pointer = position;
            // Before its first point there is nothing to see of a line.
            let is_line = matches!(kind, Kind::Paths | Kind::Walls | Kind::Buildings);
            if is_line && state.editing.line.is_empty() {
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
        match self.brush().kind() {
            Kind::Paths | Kind::Walls => return self.add_point(at),
            Kind::Portals => return self.place_portal(),
            Kind::Terrain
            | Kind::Texts
            | Kind::Caves
            | Kind::Water
            | Kind::Materials
            | Kind::Patterns
            | Kind::Roofs
            | Kind::Prefabs
            | Kind::Trace => return false,
            Kind::Buildings if self.brush().building.shape == BuildingShape::Polygon => {
                return self.add_point(at)
            }
            Kind::Buildings => return false,
            Kind::Lights => return self.place_light(),
            Kind::Objects => {}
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

    /// Puts the light at the pointer into the map. Like objects, only inside of it.
    fn place_light(&self) -> bool {
        let map = self.shared.map();
        let position = lock(&self.shared.state).editing.pointer;
        let size = Vec2::new(f64::from(map.world.width), f64::from(map.world.height)) * CELL;
        let is_inside = |p: &Vec2| (0.0..=size.x).contains(&p.x) && (0.0..=size.y).contains(&p.y);
        let Some(light) = position.filter(is_inside).and_then(|p| self.brush().new_light(p)) else {
            return false;
        };
        self.insert(&light.texture, |editor, library| editor.insert_light(library, &light).0)
    }

    /// Colours that the map offers for lights.
    pub fn light_palette(&self) -> Vec<Color> {
        self.shared.map().header.light_colors.clone()
    }

    /// Puts the door at the pointer into its wall.
    fn place_portal(&self) -> bool {
        let Some((spot, portal)) = lock(&self.shared.state).editing.ghost.clone() else {
            return false;
        };
        let texture = portal.texture.clone().unwrap_or_else(|| TextureRef::new(NO_TEXTURE));
        let is_changed = self
            .insert(&texture, |editor, library| editor.insert_portal(library, &portal, &spot).0);
        // The next one may not fit there any more.
        self.show_new_portal();
        is_changed
    }

    fn insert(&self, texture: &TextureRef, build: impl FnOnce(&Editor, &Library) -> Edit) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| Editor::new(&map, level));
        let library = self.shared.workspace.library();
        let (Some(editor), Some(library)) = (editor, library) else { return false };
        let is_changed = self.shared.perform(build(&editor, &library), Vec::new());
        if is_changed && texture.path() != NO_TEXTURE {
            self.shared.workspace.settings().add_recent_object(texture.clone());
        }
        is_changed
    }

    /// `at` is where the pointer really is, also if the point snaps to another place.
    pub(crate) fn add_point(&self, at: Vec2) -> bool {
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
        if self.draws_patterns() {
            let is_changed = self.draw_pattern_polygon(&points);
            if is_changed {
                lock(&self.shared.state).editing.line.clear();
                self.line_has_changed();
            }
            return is_changed;
        }
        if self.draws_roofs() {
            let is_changed = self.draw_roof_ridge(&points);
            if is_changed {
                lock(&self.shared.state).editing.line.clear();
                self.line_has_changed();
            }
            return is_changed;
        }
        if self.draws_water() {
            let is_changed = self.draw_water_polygon(&points);
            if is_changed {
                lock(&self.shared.state).editing.line.clear();
                self.line_has_changed();
            }
            return is_changed;
        }
        if self.brush().kind() == Kind::Buildings {
            let is_changed = points.len() >= 3 && self.draw_polygon(&points);
            if is_changed {
                lock(&self.shared.state).editing.line.clear();
                self.line_has_changed();
            }
            return is_changed;
        }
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
