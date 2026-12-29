//! Choosing and changing elements in a window (REQ-018, REQ-022, REQ-024, REQ-027, REQ-028). While the pointer moves
//! something, only the picture changes; the map changes when it is released. A door is chosen on its
//! own (DEC-037).

use std::collections::BTreeSet;
use std::sync::Arc;

use macdraft_core::browse;
use macdraft_core::edit::{
    self, nearest, pattern_style, Edit, Editor, Motion, NewLine, NewPortal, Order, Places,
    PointChange, PortalProperty, Property, Spot,
};
use macdraft_core::library::Library;
use macdraft_core::map::{
    Element, Joint, Level, Light, List, MapFile, Object, Path, Place, Placement, PortalPlace,
    TextBox, Wall,
};
use macdraft_core::pick;
use macdraft_core::replace;
use macdraft_core::scene::{self, CELL};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_render::{Images, Marks};

use crate::building::Building;
use crate::cave::Caving;
use crate::material::Materializing;
use crate::pattern::Patterning;
use crate::placing::{find_spot, portal_radius, snapped, Brush, Kind, NEAR_WALL, OPACITY};
use crate::prefab::PrefabPlacing;
use crate::roof::{RoofType, Roofing};
use crate::scatter::Scattering;
use crate::session::{Session, Shared};
use crate::terrain::{self, Painting};
use crate::water::{WaterShape, Watering};
use crate::workspace::lock;
use crate::writing::Writing;

/// Steps that can be taken back, and the bytes they may hold together. Painted terrain is large.
const MAX_STEPS: usize = 500;
const MAX_STEP_BYTES: usize = 512 << 20;
/// All in points: how far the pointer may be beside an element or a handle, how far it has to move
/// before something happens, and the distance of the handle that turns.
const NEAR_OBJECT: f64 = 3.0;
pub(crate) const NEAR_HANDLE: f64 = 9.0;
const START: f64 = 3.0;
const TURN_HANDLE: f64 = 24.0;
/// Radius of the mark in the middle of a light.
const LIGHT_MIDDLE: f64 = 5.0;
/// Angles that a turn snaps to.
const SNAP: f64 = std::f64::consts::PI / 12.0;

struct Step {
    level: u32,
    edit: Edit,
    /// See [`Edit::size`].
    size: usize,
    before: Choice,
    after: Choice,
}

/// What is chosen: elements, or a single door.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Choice {
    places: Places,
    portal: Option<PortalPlace>,
}

impl From<Places> for Choice {
    fn from(places: Places) -> Self {
        Self { places, portal: None }
    }
}

#[derive(Clone)]
enum Grab {
    /// `only` is the element that stays chosen if the pointer does not move.
    Move {
        only: Option<Place>,
        /// Position of the element at the pointer, which is the one that snaps to the grid.
        anchor: Vec2,
    },
    Turn,
    Scale,
    /// Moves a point of a path or wall, from where it was.
    Point {
        from: Vec2,
    },
    /// Puts the chosen door somewhere else on a wall.
    Portal,
    /// Chooses everything in a rectangle, in addition to what was chosen before. Without moving,
    /// `hit` is chosen.
    Frame {
        before: Places,
        hit: Option<Place>,
        map: Arc<MapFile>,
    },
}

struct Drag {
    grab: Grab,
    /// In map units.
    start: Vec2,
    end: Vec2,
    is_moving: bool,
}

struct Outline {
    points: Vec<Vec2>,
    is_closed: bool,
    can_move: bool,
}

impl Outline {
    fn lines(&self, motion: &Motion) -> Vec<[Vec2; 2]> {
        let place = |p: Vec2| if self.can_move { motion.point(p) } else { p };
        let points: Vec<Vec2> = self.points.iter().map(|p| place(*p)).collect();
        polyline(&points, self.is_closed)
    }
}

fn polyline(points: &[Vec2], is_closed: bool) -> Vec<[Vec2; 2]> {
    let mut lines: Vec<_> = points.windows(2).map(|ends| [ends[0], ends[1]]).collect();
    if let (true, [first, .., last]) = (is_closed, points) {
        lines.push([*last, *first]);
    }
    lines
}

struct Points {
    place: Place,
    /// On the map, as in the file.
    points: Vec<Vec2>,
    is_closed: bool,
    chosen: Option<usize>,
    /// Where the pointer has moved the chosen point.
    moved: Option<Vec2>,
}

impl Points {
    fn of(element: Element) -> Option<Self> {
        let (points, is_closed) = match element {
            _ if element.is_fixed() || element.common().locked => return None,
            Element::Path(path) => (path.map_points(), path.closed),
            Element::Wall(wall) => (wall.points.clone(), wall.closed),
            // Corners of patterns are changed with the library (REQ-034).
            Element::Object(_)
            | Element::Light(_)
            | Element::Text(_)
            | Element::Pattern(_)
            | Element::Roof(_) => return None,
        };
        let place = element.place();
        Some(Self { place, points, is_closed, chosen: None, moved: None })
    }

    fn change(&self) -> Option<PointChange> {
        Some(PointChange::Move { at: self.chosen?, to: self.moved? })
    }

    /// As they are shown at the moment.
    fn shown(&self) -> Vec<Vec2> {
        let mut points = self.points.clone();
        if let Some(PointChange::Move { at, to }) = self.change() {
            points[at] = to;
        }
        points
    }
}

#[derive(Default)]
pub(crate) struct Editing {
    /// Sorted places of the chosen elements of the current level.
    pub(crate) chosen: Places,
    /// Shapes of the chosen elements, and the frame around those that can be moved, with its upper
    /// left corner first.
    outlines: Vec<Outline>,
    frame: Option<[Vec2; 4]>,
    drag: Option<Drag>,
    /// What the pointer does to the chosen elements at the moment.
    motion: Option<Motion>,
    /// The path or wall whose points can be changed. It is the only chosen element.
    points: Option<Points>,
    /// What new objects look like, nothing before the first one.
    pub brush: Option<Brush>,
    /// Where on the map a new object or the next point would be.
    pub pointer: Option<Vec2>,
    /// Points of a path or wall that is being drawn.
    pub line: Vec<Vec2>,
    /// The chosen door. Nothing else is chosen then.
    portal: Option<PortalPlace>,
    /// Where the chosen door is being moved to.
    moved_portal: Option<Spot>,
    /// The pointer on the map while a door is being placed, how far from a wall it finds a place,
    /// and whether it snaps.
    pub portal_pointer: Option<(Vec2, f64, bool)>,
    /// The new door at the pointer and its place.
    pub ghost: Option<(Spot, NewPortal)>,
    /// The slot of the terrain that the pointer paints.
    pub(crate) painting: Option<Painting>,
    /// The width of the terrain's transition while its slider is moved.
    pub(crate) transition: Option<f32>,
    /// Places, middles and ranges in map units of the lights of the level.
    lights: Vec<(Place, Vec2, f64)>,
    /// Whether the lights are marked (REQ-027).
    pub shows_lights: bool,
    /// Whether the chosen elements can be turned and scaled. Texts cannot.
    has_handles: bool,
    /// The text that is being typed (REQ-028).
    pub(crate) writing: Option<Writing>,
    /// Floors being drawn or changed (REQ-029).
    pub(crate) building: Building,
    /// While the library shows a kind, only elements of that kind are chosen (REQ-030).
    pub(crate) focus: Option<Kind>,
    /// The cave brush (REQ-031).
    pub(crate) caving: Caving,
    /// The water tool (REQ-032).
    pub(crate) watering: Watering,
    /// The material brush (REQ-033).
    pub(crate) materializing: Materializing,
    /// Patterns being drawn or changed (REQ-034).
    pub(crate) patterning: Patterning,
    /// Roofs being drawn (REQ-036).
    pub(crate) roofing: Roofing,
    /// Objects being scattered (REQ-037).
    pub(crate) scattering: Scattering,
    /// The prefab at the pointer (REQ-038).
    pub(crate) prefab: Option<PrefabPlacing>,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

/// What can be grabbed at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Nothing,
    Turn,
    Scale,
    Point,
}

/// The chosen elements. Values that differ between them are missing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chosen {
    /// Of every kind.
    pub count: usize,
    /// Whether one of them belongs to a group, as those of a placed prefab (REQ-038).
    pub grouped: bool,
    pub paths: usize,
    pub walls: usize,
    pub lights: usize,
    /// Walls of buildings, whose shape cannot be changed.
    pub fixed: usize,
    /// The points of the chosen path or wall can be changed.
    pub shows_points: bool,
    /// The same for all, or that of a single element.
    pub texture: Option<TextureRef>,
    /// In cells. Only for a single object, like everything up to the scale.
    pub position: Option<Vec2>,
    /// In degrees.
    pub rotation: Option<f64>,
    pub scale: Option<f64>,
    /// Of objects and paths.
    pub layer: Option<i32>,
    /// Of objects, walls and lights.
    pub shadow: Option<bool>,
    /// Of those that can have a colour.
    pub color: Option<Color>,
    /// Whether any of them can have a colour.
    pub is_colorable: bool,
    /// Of paths, up to `shrink`.
    pub width: Option<f64>,
    pub smoothness: Option<f64>,
    pub fade_in: Option<bool>,
    pub fade_out: Option<bool>,
    pub grow: Option<bool>,
    pub shrink: Option<bool>,
    /// Of paths and walls.
    pub closed: Option<bool>,
    /// Of walls.
    pub joint: Option<Joint>,
    /// Of lights: range in cells, intensity and rotation in degrees.
    pub range: Option<f64>,
    pub intensity: Option<f64>,
    pub light_rotation: Option<f64>,
    /// Of texts: the line, its font and size, and whether all have the same box.
    pub texts: usize,
    pub content: Option<String>,
    pub font: Option<String>,
    pub font_size: Option<i32>,
    pub text_box: Option<Option<TextBox>>,
    /// Of patterns: whether they have a plain colour, the outline and the rotation of the
    /// texture in degrees.
    pub patterns: usize,
    pub plain: Option<bool>,
    pub outline: Option<bool>,
    pub texture_rotation: Option<f64>,
    /// Of roofs: their kind and width in cells.
    pub roofs: usize,
    pub roof_kind: Option<RoofType>,
    pub roof_width: Option<f64>,
    /// The chosen door, if it is chosen. Nothing else is chosen then.
    pub portal: Option<ChosenPortal>,
}

/// A chosen door, window or opening.
#[derive(Debug, Clone, PartialEq)]
pub struct ChosenPortal {
    /// Nothing for an opening.
    pub texture: Option<TextureRef>,
    pub closed: bool,
    pub flip: bool,
    /// Of the opening, in map units.
    pub width: f64,
}

impl Chosen {
    pub fn objects(&self) -> usize {
        self.count - self.paths - self.walls - self.lights - self.texts - self.patterns - self.roofs
    }
}

/// Whether elements of a list can be chosen while the library shows a kind (REQ-030).
pub(crate) fn keeps(focus: Option<Kind>, list: List) -> bool {
    match focus {
        None => true,
        Some(Kind::Objects) => list == List::Objects,
        Some(Kind::Paths) => list == List::Paths,
        Some(Kind::Walls) => list == List::Walls,
        Some(Kind::Lights) => list == List::Lights,
        Some(Kind::Texts) => list == List::Texts,
        Some(
            Kind::Portals
            | Kind::Terrain
            | Kind::Buildings
            | Kind::Caves
            | Kind::Water
            | Kind::Materials
            | Kind::Patterns
            | Kind::Roofs
            | Kind::Trace,
        ) => false,
        // Groups are of several kinds.
        Some(Kind::Prefabs) => true,
    }
}

/// The value, if it is the same everywhere.
fn common<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

impl Editing {
    pub fn clear(&mut self) {
        (self.chosen, self.outlines, self.frame) = Default::default();
        (self.drag, self.motion, self.pointer, self.points) = (None, None, None, None);
        (self.portal, self.moved_portal, self.portal_pointer, self.ghost) =
            (None, None, None, None);
        self.transition = None;
        self.writing = None;
        self.building = Building { subtracts: self.building.subtracts, ..Building::default() };
        self.caving = Caving::default();
        self.watering = Watering::default();
        self.materializing = Materializing::default();
        self.patterning = Patterning::default();
        self.roofing = Roofing::default();
        self.scattering.stroke.clear();
        // Painting goes on, on another level as well.
        if let Some(painting) = &mut self.painting {
            (painting.pointer, painting.stroke) = (None, None);
        }
        self.line.clear();
    }

    pub fn is_moving(&self) -> bool {
        let moves_point = self.points.as_ref().is_some_and(|points| points.moved.is_some());
        let moves_portal = self.moved_portal.is_some() || self.ghost.is_some();
        let paints = self.painting.as_ref().is_some_and(|p| p.stroke.is_some());
        let hides_text = self.writing.as_ref().is_some_and(|w| w.place.is_some());
        paints
            || self.caving.stroke.is_some()
            || self.materializing.stroke.is_some()
            || hides_text
            || self.transition.is_some()
            || self.motion.is_some()
            || self.pointer.is_some()
            || moves_point
            || !self.line.is_empty()
            || moves_portal
    }

    pub fn is_placing(&self) -> bool {
        self.brush.as_ref().is_some_and(|brush| brush.texture.is_some())
    }

    /// The path or wall that is being drawn, up to the pointer.
    fn unfinished_line(&self) -> Option<NewLine> {
        let mut points = self.line.clone();
        points.extend(self.pointer);
        self.brush.as_ref()?.line(points, false)
    }

    /// The map while something is being moved or placed.
    pub fn preview(&self, map: Arc<MapFile>, level: Option<u32>) -> Arc<MapFile> {
        if !self.is_moving() {
            return map;
        }
        let mut map = MapFile::clone(&map);
        let level = map.world.levels.iter_mut().find(|l| Some(l.index) == level);
        let Some(level) = level else { return Arc::new(map) };
        if let Some(motion) = &self.motion {
            level.show_moved(&self.chosen, motion);
        }
        if let Some((place, change)) =
            self.points.as_ref().and_then(|p| Some((p.place, p.change()?)))
        {
            level.show_changed(place, &change);
        }
        if self.brush.as_ref().is_some_and(|brush| brush.scatter.under) {
            level.objects.splice(0..0, self.scattering.objects());
        } else {
            level.objects.extend(self.scattering.objects());
        }
        if let (Some(at), Some(prefab)) = (self.pointer, &self.prefab) {
            prefab.show(level, at);
        }
        level.objects.extend(self.pointer.and_then(|at| self.brush.as_ref()?.ghost(at)));
        level.lights.extend(self.pointer.and_then(|at| self.brush.as_ref()?.ghost_light(at)));
        // The field for typing shows it instead.
        if let Some(place) = self.writing.as_ref().and_then(|w| w.place) {
            level.texts.retain(|text| Place::new(List::Texts, text.at) != place);
        }
        if let (Some(place), Some(spot)) = (self.portal, &self.moved_portal) {
            level.show_portal_moved(place, spot);
        }
        if let Some((spot, portal)) = &self.ghost {
            level.show_new_portal(spot, portal, OPACITY);
        }
        if let Some(stroke) = self.painting.as_ref().and_then(|p| p.stroke.as_ref()) {
            level.show_terrain_weights(&stroke.weights);
        }
        self.caving.show(level);
        self.materializing.show(level);
        if let (Some(width), Some(terrain)) = (self.transition, level.terrain.as_mut()) {
            terrain.transition = width;
        }
        if let Some(line) = self.unfinished_line() {
            match line.list {
                List::Paths => {
                    level.paths.extend(line.path().map(|p| Path { opacity: OPACITY, ..p }))
                }
                List::Walls => {
                    level.walls.extend(line.wall().map(|w| Wall { opacity: OPACITY, ..w }))
                }
                List::Patterns | List::Objects | List::Roofs | List::Lights | List::Texts => {}
            }
        }
        Arc::new(map)
    }

    /// The frame as it is drawn, and the handle that turns it.
    fn handles(&self, distance: f64) -> Option<([Vec2; 4], Vec2)> {
        let motion = self.motion.unwrap_or(Motion::NONE);
        let frame = self.frame.filter(|_| self.points.is_none() && self.has_handles)?;
        let frame = frame.map(|corner| motion.point(corner));
        let top = frame[0].lerp(frame[1], 0.5);
        let up = (top - frame[0].lerp(frame[2], 0.5)).normalized();
        Some((frame, top + up * distance))
    }

    /// `scale` is the number of pixels per map unit, `density` that per point.
    pub fn marks(&self, scale: f64, density: f64) -> Marks {
        let motion = self.motion.unwrap_or(Motion::NONE);
        let closed = |corners: &[Vec2]| polyline(corners, true);
        let mut marks = Marks { density, ..Default::default() };
        if let Some(painting) = &self.painting {
            let size = self.brush.as_ref().map_or(terrain::SIZE, |brush| brush.terrain.size);
            marks.lines = painting.circle(size);
            return marks;
        }
        if self.focus == Some(Kind::Caves) {
            let size = self.brush.as_ref().map_or(1, |brush| brush.cave.size);
            marks.lines = self.caving.circle(size);
            marks.lines.extend_from_slice(&self.caving.blasted);
            return marks;
        }
        let paints_material =
            self.brush.as_ref().is_some_and(|brush| brush.kind() == Kind::Materials);
        if self.focus == Some(Kind::Materials) && paints_material {
            let size = self.brush.as_ref().map_or(1, |brush| brush.material.size);
            marks.lines = self.materializing.circle(size);
            return marks;
        }
        if self.focus == Some(Kind::Roofs) {
            let roof = self.brush.as_ref().map(|brush| brush.roof.clone()).unwrap_or_default();
            if !self.line.is_empty() {
                let mut points = self.line.clone();
                points.extend(self.pointer);
                marks.lines = polyline(&points, false);
                marks.lines.extend(closed(&roof.eave(&points)));
                marks.handles.clone_from(&self.line);
                return marks;
            }
            let outlines = self.roofing.marks(&roof);
            marks.lines = outlines.iter().flat_map(|points| polyline(points, false)).collect();
            return marks;
        }
        if self.focus == Some(Kind::Patterns) {
            if !self.line.is_empty() {
                let mut points = self.line.clone();
                points.extend(self.pointer);
                marks.lines = polyline(&points, false);
                marks.handles.clone_from(&self.line);
                return marks;
            }
            (marks.lines, marks.handles, marks.chosen) = self.patterning.marks();
            return marks;
        }
        if self.focus == Some(Kind::Water) {
            let water = self.brush.as_ref().map(|brush| brush.water).unwrap_or_default();
            if water.shape == WaterShape::Polygon && !self.line.is_empty() {
                let mut points = self.line.clone();
                points.extend(self.pointer);
                marks.lines = polyline(&points, false);
                marks.handles.clone_from(&self.line);
                return marks;
            }
            marks.lines = self.watering.marks(water.size, water.shape);
            return marks;
        }
        let draws_floors =
            self.brush.as_ref().is_some_and(|b| b.kind() == Kind::Buildings && b.texture.is_some());
        if draws_floors || self.focus == Some(Kind::Buildings) {
            if !self.line.is_empty() {
                // Polygons have no picture before they are finished.
                let mut points = self.line.clone();
                points.extend(self.pointer);
                marks.lines = polyline(&points, false);
                marks.handles.clone_from(&self.line);
                return marks;
            }
            (marks.lines, marks.handles, marks.chosen) = self.building.marks();
            return marks;
        }
        if !self.line.is_empty() {
            marks.handles.clone_from(&self.line);
            return marks;
        }
        if let Some(points) = &self.points {
            let shown = points.shown();
            marks.lines = polyline(&shown, points.is_closed);
            marks.chosen = points.chosen;
            marks.handles = shown;
            return marks;
        }
        if self.shows_lights {
            let middle = LIGHT_MIDDLE * density / scale;
            for (place, at, range) in &self.lights {
                let is_moved = self.chosen.binary_search(place).is_ok();
                let (at, range) = if is_moved {
                    (motion.point(*at), range * motion.factor.abs())
                } else {
                    (*at, *range)
                };
                marks.lines.extend(closed(&pick::circle(at, middle)));
                marks.lines.extend(closed(&pick::circle(at, range)));
            }
        }
        marks.lines.extend(self.outlines.iter().flat_map(|outline| outline.lines(&motion)));
        if let Some(Drag { grab: Grab::Frame { .. }, start, end, is_moving: true }) = &self.drag {
            let corners = [*start, Vec2::new(end.x, start.y), *end, Vec2::new(start.x, end.y)];
            marks.lines.extend(closed(&corners));
        } else if let Some((frame, turn)) = self.handles(TURN_HANDLE * density / scale) {
            let is_framed = matches!(&self.outlines[..], [only] if only.points == self.frame.unwrap_or_default());
            if !is_framed {
                marks.lines.extend(closed(&frame));
            }
            marks.lines.push([frame[0].lerp(frame[1], 0.5), turn]);
            marks.handles.extend(frame);
            marks.handles.push(turn);
        }
        marks
    }
}

fn is_colorable(library: Option<&Library>, object: &Object) -> bool {
    let is_known = || {
        object.texture.as_ref().is_some_and(|t| library.is_some_and(|l| browse::is_colorable(l, t)))
    };
    object.custom_color.is_some() || is_known()
}

/// The corner of a line that snaps while the line is moved.
fn nearest_point(points: &[Vec2], to: Vec2) -> Option<Vec2> {
    let distance = |p: &Vec2| (*p - to).length();
    points.iter().copied().min_by(|a, b| distance(a).total_cmp(&distance(b)))
}

pub(crate) fn level(map: &MapFile, index: Option<u32>) -> Option<&Level> {
    map.world.levels.iter().find(|level| Some(level.index) == index)
}

/// The rectangle around all points, with its upper left corner first.
fn around(points: impl Iterator<Item = Vec2>) -> Option<[Vec2; 4]> {
    let bounds = points.fold(None, |bounds: Option<(Vec2, Vec2)>, p| {
        let (low, high) = bounds.unwrap_or((p, p));
        let low = Vec2::new(low.x.min(p.x), low.y.min(p.y));
        Some((low, Vec2::new(high.x.max(p.x), high.y.max(p.y))))
    });
    let (low, high) = bounds?;
    Some([low, Vec2::new(high.x, low.y), high, Vec2::new(low.x, high.y)])
}

impl Shared {
    /// The map with its replaced textures, as far as they are known.
    fn shown_map(&self) -> (Arc<MapFile>, Option<Arc<Images>>, Option<u32>) {
        let (replaced, images, level) = {
            let state = lock(&self.state);
            let images = state.images.as_ref().map(|(_, images)| images.clone());
            (state.replaced.clone(), images, state.status.level)
        };
        (replace::apply(&self.map(), &replaced), images, level)
    }

    /// Finds the frames again after the choice, the map or the packs have changed.
    pub(crate) fn update_frames(&self) {
        let (chosen, portal) = {
            let editing = &lock(&self.state).editing;
            (editing.chosen.clone(), editing.portal)
        };
        let (mut outlines, mut frame) = (Vec::new(), None);
        let mut only_texts = false;
        let mut points = None;
        let mut portal_exists = false;
        if let Some(portal) = portal {
            let (map, images, index) = self.shown_map();
            if let (Some(images), Some(level)) = (images, level(&map, index)) {
                if let Some((_, door)) = level.portal(portal) {
                    let points = pick::portal_corners(door, &*images).to_vec();
                    outlines.push(Outline { points, is_closed: true, can_move: false });
                    portal_exists = true;
                }
            }
        }
        if !chosen.is_empty() {
            let (map, images, index) = self.shown_map();
            if let (Some(images), Some(level)) = (images, level(&map, index)) {
                let elements: Vec<Element> =
                    chosen.iter().filter_map(|place| level.element(*place)).collect();
                let movable: Vec<Element> =
                    elements.iter().copied().filter(|element| !element.is_fixed()).collect();
                // Texts are neither turned nor scaled.
                only_texts =
                    !movable.is_empty() && movable.iter().all(|e| matches!(e, Element::Text(_)));
                frame = match movable[..] {
                    [Element::Object(object)] => Some(pick::corners(object, &*images)),
                    _ => {
                        let bounds = movable.iter().filter_map(|e| pick::bounds(*e, &*images));
                        around(bounds.flat_map(|(low, high)| [low, high]))
                    }
                };
                let outline = |element: Element| {
                    let (points, is_closed) = pick::outline(element, &*images);
                    Outline { points, is_closed, can_move: !element.is_fixed() }
                };
                points = elements.first().copied().and_then(Points::of);
                outlines = elements.into_iter().map(outline).collect();
            }
        }
        let lights = {
            let (map, _, index) = self.shown_map();
            let lights = level(&map, index).map(|level| &level.lights[..]).unwrap_or_default();
            let place = |light: &Light| Place::new(List::Lights, light.at);
            lights.iter().map(|light| (place(light), light.position, light.range * CELL)).collect()
        };
        let mut state = lock(&self.state);
        state.editing.lights = lights;
        if state.editing.chosen == chosen && state.editing.portal == portal {
            if !portal_exists {
                state.editing.portal = None;
            }
            (state.editing.outlines, state.editing.frame) = (outlines, frame);
            state.editing.has_handles = !only_texts;
            // While points are being changed, they follow the map.
            let before = state.editing.points.take();
            state.editing.points = before.and_then(|before| {
                let now = points.filter(|points| points.place == before.place)?;
                let count = now.points.len();
                let chosen = before.chosen.filter(|chosen| *chosen < count);
                Some(Points { chosen, moved: before.moved.filter(|_| chosen.is_some()), ..now })
            });
        }
    }

    pub(crate) fn choose(&self, chosen: Places) {
        self.choose_all_of(chosen.into());
    }

    /// Chooses a door, and nothing else.
    pub(crate) fn choose_portal(&self, portal: PortalPlace) {
        self.choose_all_of(Choice { places: Vec::new(), portal: Some(portal) });
    }

    fn choose_all_of(&self, mut choice: Choice) {
        let focus = lock(&self.state).editing.focus;
        // Elements of a group are chosen together (REQ-038).
        if !choice.places.is_empty() {
            let (map, _, index) = self.shown_map();
            if let Some(level) = level(&map, index) {
                choice.places = pick::with_groups(level, &choice.places);
            }
        }
        choice.places.retain(|place| keeps(focus, place.list));
        if !matches!(focus, None | Some(Kind::Portals)) {
            choice.portal = None;
        }
        choice.places.sort_unstable();
        choice.places.dedup();
        let is_new = {
            let editing = &lock(&self.state).editing;
            editing.chosen != choice.places || editing.portal != choice.portal
        };
        if is_new {
            {
                let editing = &mut lock(&self.state).editing;
                (editing.chosen, editing.portal) = (choice.places, choice.portal);
                editing.points = None;
            }
            self.update_frames();
        }
        self.change(|state| state.status.selection += 1);
    }

    /// Applies an edit of the current level and chooses the given elements.
    pub(crate) fn perform(self: &Arc<Self>, edit: Edit, after: Places) -> bool {
        self.perform_choosing(edit, after.into())
    }

    /// Like `perform`, and chooses elements or a door.
    pub(crate) fn perform_choosing(self: &Arc<Self>, edit: Edit, after: Choice) -> bool {
        let (before, level) = {
            let state = lock(&self.state);
            let editing = &state.editing;
            (Choice { places: editing.chosen.clone(), portal: editing.portal }, state.status.level)
        };
        let Some(level) = level.filter(|_| !edit.is_empty()) else { return false };
        if !self.apply(level, &edit, after.clone()) {
            return false;
        }
        let mut state = lock(&self.state);
        state.editing.redo.clear();
        let size = edit.size();
        state.editing.undo.push(Step { level, edit, size, before, after });
        if state.editing.undo.len() > MAX_STEPS {
            state.editing.undo.remove(0);
        }
        let mut total: usize = state.editing.undo.iter().map(|step| step.size).sum();
        while total > MAX_STEP_BYTES && state.editing.undo.len() > 1 {
            total -= state.editing.undo.remove(0).size;
        }
        true
    }

    fn apply(self: &Arc<Self>, level: u32, edit: &Edit, chosen: Choice) -> bool {
        let mut map = MapFile::clone(&self.map());
        if !map.apply(edit) {
            return false;
        }
        self.set_map(Arc::new(map));
        {
            let mut state = lock(&self.state);
            (state.editing.drag, state.editing.motion) = (None, None);
            state.editing.moved_portal = None;
            (state.editing.chosen, state.editing.portal) = (chosen.places, chosen.portal);
            state.editing.chosen.sort_unstable();
            if let Some(points) = &mut state.editing.points {
                points.moved = None;
            }
            if edit.lists().is_some() {
                state.gaps.remove(&level);
            } else {
                state.gaps.clear();
                state.scenes.clear();
            }
        }
        self.prepare_again();
        self.update_frames();
        self.change(|state| state.status.selection += 1);
        true
    }
}

impl Session {
    /// Builds and applies an edit of the chosen elements.
    fn edit(&self, build: impl FnOnce(&Editor, &[Place]) -> (Edit, Places)) -> bool {
        let map = self.shared.map();
        let (level, chosen) = {
            let state = lock(&self.shared.state);
            (state.status.level, state.editing.chosen.clone())
        };
        let editor = level.and_then(|level| Editor::new(&map, level));
        let Some(editor) = editor.filter(|_| !chosen.is_empty()) else { return false };
        let (edit, after) = build(&editor, &chosen);
        self.shared.perform(edit, after)
    }

    /// Like `edit`, for edits that leave every element in its place in the list.
    fn change_chosen(&self, build: impl FnOnce(&Editor, &[Place]) -> Edit) -> bool {
        self.edit(|editor, chosen| (build(editor, chosen), chosen.to_vec()))
    }

    /// The pointer was pressed at a point of the window. `extend` adds to the choice, or takes
    /// away from it.
    pub fn press(&self, at: Vec2, extend: bool) {
        if self.press_painting(at) {
            return;
        }
        let shared = &self.shared;
        let (start, scale, density) = {
            let state = lock(&shared.state);
            if state.choice.is_some() || state.editing.is_placing() {
                return;
            }
            (state.view.map_position(at), state.view.scale(), state.density.unwrap_or(1.0))
        };
        let drag = |grab| Drag { grab, start, end: start, is_moving: false };
        if let Some(points) = lock(&shared.state).editing.points.as_mut() {
            let reach = NEAR_HANDLE * density / scale;
            let near = points.points.iter().enumerate().map(|(i, p)| (i, (*p - start).length()));
            let near = near.filter(|(_, distance)| *distance <= reach);
            points.chosen = near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i);
        }
        let grabbed = {
            let state = lock(&shared.state);
            let points = state.editing.points.as_ref();
            points.and_then(|p| p.points.get(p.chosen?).copied())
        };
        if let Some(from) = grabbed {
            shared.change(|state| {
                state.editing.drag = Some(drag(Grab::Point { from }));
                state.status.selection += 1;
            });
            return;
        }
        let grab = match self.grip(at) {
            Grip::Turn if !extend => Some(Grab::Turn),
            Grip::Scale if !extend => Some(Grab::Scale),
            _ => None,
        };
        if let Some(grab) = grab {
            lock(&shared.state).editing.drag = Some(drag(grab));
            return;
        }
        let (map, images, index) = shared.shown_map();
        let (Some(images), Some(level)) = (images, level(&map, index)) else { return };
        let (mut chosen, points) = {
            let editing = &lock(&shared.state).editing;
            (editing.chosen.clone(), editing.points.as_ref().map(|points| points.place))
        };
        let focus = lock(&shared.state).editing.focus;
        let keep = |list| keeps(focus, list);
        let hit = pick::at_in(level, &*images, start, NEAR_OBJECT * density / scale, &keep);
        // Doors lie above their walls, but below objects above the walls.
        let is_above_walls = |place: Place| {
            let element = level.element(place);
            element.and_then(|e| e.layer()).is_some_and(|layer| layer > scene::WALL_LAYER)
        };
        let door = pick::portal_at(level, &*images, start, NEAR_OBJECT * density / scale)
            .filter(|_| matches!(focus, None | Some(Kind::Portals)));
        if let Some(door) = door.filter(|_| !extend && !hit.is_some_and(is_above_walls)) {
            lock(&shared.state).editing.drag = Some(drag(Grab::Portal));
            shared.choose_portal(door);
            return;
        }
        if hit.is_some() && hit == points {
            // A double click on its line adds a point.
            shared.change(|state| state.status.selection += 1);
            return;
        }
        let position = |hit| match level.element(hit)? {
            Element::Object(object) => Some(object.placement.position),
            Element::Light(light) => Some(light.position),
            Element::Text(text) => Some(text.position),
            Element::Pattern(pattern) => Some(pattern.position),
            Element::Roof(roof) => Some(roof.placement.position),
            Element::Path(path) => nearest_point(&path.map_points(), start),
            Element::Wall(wall) => nearest_point(&wall.points, start),
        };
        let anchor = hit.and_then(position).unwrap_or(start);
        let grab = match hit {
            Some(hit) if extend => {
                // With its group.
                let group = pick::with_groups(level, &[hit]);
                if chosen.binary_search(&hit).is_ok() {
                    chosen.retain(|place| !group.contains(place));
                } else {
                    chosen.extend(group);
                }
                None
            }
            Some(hit) if chosen.contains(&hit) => Some(Grab::Move { only: Some(hit), anchor }),
            // Paths and walls are often below everything else. They are only moved on purpose.
            Some(hit) if !matches!(hit.list, List::Objects | List::Lights | List::Texts) => {
                chosen.clear();
                Some(Grab::Frame { before: Vec::new(), hit: Some(hit), map: map.clone() })
            }
            Some(hit) => {
                chosen = vec![hit];
                Some(Grab::Move { only: None, anchor })
            }
            None => {
                if !extend {
                    chosen.clear();
                }
                Some(Grab::Frame { before: chosen.clone(), hit: None, map: map.clone() })
            }
        };
        lock(&shared.state).editing.drag = grab.map(drag);
        shared.choose(chosen);
    }

    /// The pointer was pressed twice. Shows the points of a path or wall, or adds one where they are
    /// shown already. Returns whether the map has changed.
    pub fn open_points(&self, at: Vec2) -> bool {
        let shared = &self.shared;
        let (point, scale, density) = {
            let state = lock(&shared.state);
            if state.choice.is_some() || state.editing.is_placing() {
                return false;
            }
            (state.view.map_position(at), state.view.scale(), state.density.unwrap_or(1.0))
        };
        self.stop_drag();
        let (map, images, index) = shared.shown_map();
        let (Some(images), Some(level)) = (images, level(&map, index)) else { return false };
        let reach = NEAR_HANDLE * density / scale;
        let shown = {
            let state = lock(&shared.state);
            let points = state.editing.points.as_ref();
            points.map(|p| (p.place, p.points.clone(), p.is_closed))
        };
        let focus = lock(&shared.state).editing.focus;
        let keep = |list| keeps(focus, list);
        let hit = pick::at_in(level, &*images, point, NEAR_OBJECT * density / scale, &keep);
        if let Some((place, points, is_closed)) = shown {
            if points.iter().any(|known| (*known - point).length() <= reach) {
                return false;
            }
            let found = nearest(&points, is_closed, point);
            let found = found.filter(|(.., distance)| *distance <= reach || hit == Some(place));
            if let Some((number, share, _)) = found {
                let (a, b) = (points[number], points[(number + 1) % points.len()]);
                let at = number + 1;
                let change = PointChange::Insert { at, to: a.lerp(b, share) };
                let is_changed = self.change_point(place, &change);
                if is_changed {
                    self.choose_point(Some(at));
                }
                return is_changed;
            }
        }
        let Some(hit) = hit else { return false };
        shared.choose(vec![hit]);
        let points = level.element(hit).and_then(Points::of);
        shared.change(|state| {
            state.editing.points = points;
            state.status.selection += 1;
        });
        false
    }

    fn choose_point(&self, chosen: Option<usize>) {
        self.shared.change(|state| {
            if let Some(points) = &mut state.editing.points {
                points.chosen = chosen;
            }
            state.status.selection += 1;
        });
    }

    fn change_point(&self, place: Place, change: &PointChange) -> bool {
        self.change_chosen(|editor, _| editor.change_point(place, change))
    }

    /// Place and number of the chosen point, and where it is.
    fn chosen_point(&self) -> Option<(Place, usize, Vec2)> {
        let state = lock(&self.shared.state);
        let points = state.editing.points.as_ref()?;
        Some((points.place, points.chosen?, *points.points.get(points.chosen?)?))
    }

    /// The pointer was moved while it is pressed. `steps` turns in steps, `invert` turns snapping to
    /// the grid on or off for the moment.
    pub fn drag(&self, at: Vec2, steps: bool, invert: bool) {
        if self.drag_painting(at) {
            return;
        }
        let shared = &self.shared;
        let (grab, start, end, frame, images, index, only_texts) = {
            let mut state = lock(&shared.state);
            let end = state.view.map_position(at);
            let threshold = START * state.density.unwrap_or(1.0) / state.view.scale();
            let Some(drag) = &mut state.editing.drag else { return };
            drag.end = end;
            drag.is_moving |= (end - drag.start).length() >= threshold;
            if !drag.is_moving {
                return;
            }
            let (grab, start) = (drag.grab.clone(), drag.start);
            let images = state.images.as_ref().map(|(_, images)| images.clone());
            let only_texts = !state.editing.has_handles;
            (grab, start, end, state.editing.frame, images, state.status.level, only_texts)
        };
        let snaps = shared.workspace.settings().snaps() != invert;
        // Texts do not snap to the grid on their own.
        let moves_snapping = snaps && !only_texts;
        if let Grab::Portal = grab {
            self.drag_portal(end, snaps);
            return;
        }
        if let Grab::Point { from } = grab {
            let to = from + end - start;
            shared.change(|state| {
                if let Some(points) = &mut state.editing.points {
                    points.moved = Some(if snaps { snapped(to) } else { to });
                }
                state.status.selection += 1;
            });
            shared.prepare_again();
            return;
        }
        if let Grab::Frame { mut before, map, .. } = grab {
            if let (Some(images), Some(level)) = (images, level(&map, index)) {
                before.extend(pick::within(level, &*images, start, end));
            }
            shared.choose(before);
            return;
        }
        let Some(frame) = frame else { return };
        let center = frame[0].lerp(frame[2], 0.5);
        let (from, to) = (start - center, end - center);
        let motion = match grab {
            Grab::Turn => {
                let mut angle = from.cross(to).atan2(from.dot(to));
                if steps {
                    // A single object snaps to whole angles, several to steps of the turn.
                    let turned = lock(&shared.state).editing.motion.map_or(0.0, |m| m.angle);
                    let rotation = self.chosen().rotation;
                    let base = rotation.map_or(0.0, |now| now.to_radians() - turned);
                    angle = ((base + angle) / SNAP).round() * SNAP - base;
                }
                Motion { center, angle, ..Motion::NONE }
            }
            Grab::Scale => {
                Motion { center, factor: to.length() / from.length().max(1e-6), ..Motion::NONE }
            }
            Grab::Move { anchor, .. } if moves_snapping => {
                Motion::shift(snapped(anchor + end - start) - anchor)
            }
            _ => Motion::shift(end - start),
        };
        self.shared.change(|state| {
            state.editing.motion = Some(motion);
            state.status.selection += 1;
        });
        shared.prepare_again();
    }

    /// Finds the place on a wall for the chosen door near a position.
    fn drag_portal(&self, end: Vec2, snaps: bool) {
        let shared = &self.shared;
        let (map, _, index) = shared.shown_map();
        let (portal, reach) = {
            let state = lock(&shared.state);
            let reach = NEAR_WALL * state.density.unwrap_or(1.0) / state.view.scale();
            (state.editing.portal, reach)
        };
        let found = portal.zip(level(&map, index)).and_then(|(place, level)| {
            let (_, door) = level.portal(place)?;
            find_spot(level, end, reach, door.radius.abs(), snaps, Some(place))
        });
        shared.change(|state| {
            state.editing.moved_portal = found;
            state.status.selection += 1;
        });
        shared.prepare_again();
    }

    /// The pointer was released. Returns whether the map has changed.
    pub fn release(&self) -> bool {
        if let Some(is_changed) = self.release_painting() {
            return is_changed;
        }
        let (drag, motion, moved, portal) = {
            let mut state = lock(&self.shared.state);
            let editing = &mut state.editing;
            let moved = editing.points.as_ref().and_then(|p| Some((p.place, p.change()?)));
            let portal = editing.portal.zip(editing.moved_portal);
            (editing.drag.take(), editing.motion, moved, portal)
        };
        let is_changed = match (drag, motion) {
            (Some(Drag { grab: Grab::Portal, .. }), _) => {
                portal.is_some_and(|(place, spot)| self.move_portal(place, &spot))
            }
            (Some(Drag { grab: Grab::Point { .. }, .. }), _) => {
                moved.is_some_and(|(place, change)| self.change_point(place, &change))
            }
            (Some(Drag { grab: Grab::Frame { hit: Some(hit), .. }, is_moving: false, .. }), _) => {
                self.shared.choose(vec![hit]);
                false
            }
            (Some(_), Some(motion)) => self.change_chosen(|e, chosen| e.transform(chosen, &motion)),
            (Some(Drag { grab: Grab::Move { only: Some(only), .. }, .. }), None) => {
                self.shared.choose(vec![only]);
                false
            }
            _ => false,
        };
        if !is_changed {
            self.stop_drag();
        }
        is_changed
    }

    /// Returns whether something was being dragged.
    pub(crate) fn stop_drag(&self) -> bool {
        let mut was_dragging = false;
        let mut was_moved = false;
        self.shared.change(|state| {
            was_dragging = state.editing.drag.take().is_some();
            let points = state.editing.points.as_mut();
            let point = points.and_then(|points| points.moved.take());
            let portal = state.editing.moved_portal.take();
            was_moved =
                state.editing.motion.take().is_some() || point.is_some() || portal.is_some();
            state.status.selection += 1;
        });
        if was_moved {
            self.shared.prepare_again();
        }
        was_dragging || was_moved
    }

    /// Stops the first of these that is going on: what the pointer is doing, drawing a line, placing,
    /// changing points. Otherwise chooses nothing.
    pub fn cancel_editing(&self) {
        let is_done = self.stop_drag()
            || self.discard_stroke()
            || self.discard_line()
            || self.stop_placing()
            || self.stop_prefab()
            || self.forget_building()
            || self.forget_lake()
            || self.forget_pattern()
            || self.stop_painting();
        if !is_done && !self.close_points() {
            self.shared.choose(Vec::new());
        }
    }

    /// Returns whether points were shown.
    pub fn close_points(&self) -> bool {
        let mut were_shown = false;
        self.shared.change(|state| {
            were_shown = state.editing.points.take().is_some();
            state.status.selection += 1;
        });
        were_shown
    }

    pub fn grip(&self, at: Vec2) -> Grip {
        let state = lock(&self.shared.state);
        let (scale, density) = (state.view.scale(), state.density.unwrap_or(1.0));
        if let Some(points) = &state.editing.points {
            let at = state.view.map_position(at);
            let is_near = |p: &Vec2| (*p - at).length() * scale <= NEAR_HANDLE * density;
            return if points.points.iter().any(is_near) { Grip::Point } else { Grip::Nothing };
        }
        let Some((frame, turn)) = state.editing.handles(TURN_HANDLE * density / scale) else {
            return Grip::Nothing;
        };
        let at = state.view.map_position(at);
        let is_near = |handle: Vec2| (handle - at).length() * scale <= NEAR_HANDLE * density;
        if is_near(turn) {
            Grip::Turn
        } else if frame.into_iter().any(is_near) {
            Grip::Scale
        } else {
            Grip::Nothing
        }
    }

    /// Only elements of this kind can be chosen while the library shows it; nothing means all
    /// (REQ-030). Of the chosen elements those of other kinds are no longer chosen.
    pub fn set_focus(&self, focus: Option<Kind>) {
        let choice = {
            let editing = &mut lock(&self.shared.state).editing;
            if editing.focus == focus {
                return;
            }
            editing.focus = focus;
            Choice { places: editing.chosen.clone(), portal: editing.portal }
        };
        if focus != Some(Kind::Buildings) {
            _ = self.forget_building();
        }
        if focus != Some(Kind::Water) {
            self.stop_watering();
            _ = self.forget_lake();
        }
        if focus != Some(Kind::Patterns) {
            self.stop_patterning();
            _ = self.forget_pattern();
        }
        if focus != Some(Kind::Roofs) {
            self.stop_roofing();
        }
        if focus != Some(Kind::Prefabs) {
            self.stop_prefab();
        }
        self.follow_blasted();
        self.shared.choose_all_of(choice);
    }

    pub fn choose_all(&self) {
        let (map, _, index) = self.shared.shown_map();
        let Some(level) = level(&map, index) else { return };
        self.shared.choose(pick::choosable(level).map(|element| element.place()).collect());
    }

    /// Describes the chosen elements as they are shown at the moment.
    pub fn chosen(&self) -> Chosen {
        let map = self.shared.map();
        let library = self.shared.workspace.library();
        let state = lock(&self.shared.state);
        let Some(level) = level(&map, state.status.level) else { return Chosen::default() };
        if let Some((_, door)) = state.editing.portal.and_then(|place| level.portal(place)) {
            let texture = door.texture.clone().filter(|_| !door.is_opening());
            let portal = ChosenPortal {
                texture,
                closed: door.closed,
                flip: door.is_flipped(),
                width: door.radius.abs() * 2.0,
            };
            return Chosen { portal: Some(portal), ..Chosen::default() };
        }
        let places = &state.editing.chosen;
        let elements: Vec<Element> =
            places.iter().filter_map(|place| level.element(*place)).collect();
        let (mut objects, mut paths, mut walls) = (Vec::new(), Vec::new(), Vec::new());
        let motion = state.editing.motion.unwrap_or(Motion::NONE);
        let (mut lights, mut texts, mut patterns) = (Vec::new(), Vec::new(), Vec::new());
        let mut roofs = Vec::new();
        for element in &elements {
            match element {
                Element::Roof(roof) => roofs.push(*roof),
                Element::Pattern(pattern) => patterns.push(pattern.moved(&motion)),
                Element::Object(object) => objects.push(*object),
                Element::Path(path) => paths.push(*path),
                Element::Wall(wall) => walls.push(*wall),
                Element::Light(light) => lights.push(light.moved(&motion)),
                Element::Text(text) => texts.push(text.moved(&motion)),
            }
        }
        let shadows = objects.iter().map(|o| o.shadow).chain(walls.iter().map(|w| w.shadow));
        let shadows = shadows.chain(lights.iter().map(|l| l.shadows));
        let colorable = objects.iter().filter(|o| is_colorable(library.as_deref(), o));
        let colors = colorable.map(|o| o.custom_color).chain(walls.iter().map(|w| Some(w.color)));
        let colors = colors.chain(lights.iter().map(|l| Some(l.color)));
        let colors = colors.chain(texts.iter().map(|t| Some(t.color)));
        let colors = colors.chain(patterns.iter().map(|p| Some(p.color)));
        let colors: Vec<Option<Color>> = colors.collect();
        let closed = paths.iter().map(|p| p.closed).chain(walls.iter().map(|w| w.closed));
        let mut chosen = Chosen {
            count: elements.len(),
            paths: paths.len(),
            walls: walls.len(),
            lights: lights.len(),
            fixed: elements.iter().filter(|element| element.is_fixed()).count(),
            shows_points: state.editing.points.is_some(),
            texture: common(elements.iter().map(|e| e.texture())).flatten().cloned(),
            layer: common(elements.iter().filter_map(Element::layer)),
            shadow: common(shadows),
            is_colorable: !colors.is_empty(),
            color: common(colors.into_iter()).flatten(),
            width: common(paths.iter().map(|p| p.width)),
            smoothness: common(paths.iter().map(|p| p.smoothness)),
            fade_in: common(paths.iter().map(|p| p.fade_in)),
            fade_out: common(paths.iter().map(|p| p.fade_out)),
            grow: common(paths.iter().map(|p| p.grow)),
            shrink: common(paths.iter().map(|p| p.shrink)),
            closed: common(closed),
            joint: common(walls.iter().map(|w| w.joint)),
            range: common(lights.iter().map(|l| l.range)),
            intensity: common(lights.iter().map(|l| l.intensity)),
            light_rotation: common(lights.iter().map(|l| l.rotation.to_degrees())),
            texts: texts.len(),
            content: common(texts.iter().map(|t| t.text.clone())),
            font: common(texts.iter().map(|t| t.font_name.clone())),
            font_size: common(texts.iter().map(|t| t.font_size.round() as i32)),
            text_box: common(texts.iter().map(|t| t.text_box.clone())),
            patterns: patterns.len(),
            plain: common(patterns.iter().map(|p| pattern_style(p).texture.is_none())),
            outline: common(patterns.iter().map(|p| p.outline)),
            texture_rotation: common(patterns.iter().map(|p| pattern_style(p).rotation)),
            roofs: roofs.len(),
            roof_kind: common(roofs.iter().map(|r| RoofType::from(r.kind))),
            roof_width: common(roofs.iter().map(|r| r.width / CELL)),
            ..Default::default()
        };
        if let [Element::Object(object)] = elements[..] {
            let motion = state.editing.motion.unwrap_or(Motion::NONE);
            let placement = motion.placement(&object.placement);
            chosen.position = Some(placement.position * (1.0 / CELL));
            chosen.rotation = Some(placement.rotation.to_degrees());
            chosen.scale = Some(placement.scale.y.abs());
        }
        if let ([light], 1) = (&lights[..], elements.len()) {
            chosen.position = Some(light.position * (1.0 / CELL));
        }
        if let ([text], 1) = (&texts[..], elements.len()) {
            chosen.position = Some(text.position * (1.0 / CELL));
        }
        if let ([pattern], 1) = (&patterns[..], elements.len()) {
            chosen.position = Some(pattern.position * (1.0 / CELL));
            chosen.rotation = Some(pattern.shape_rotation.to_degrees());
        }
        if let ([roof], 1) = (&roofs[..], elements.len()) {
            let placement = motion.placement(&roof.placement);
            chosen.position = Some(placement.position * (1.0 / CELL));
            chosen.rotation = Some(placement.rotation.to_degrees());
        }
        chosen.grouped = pick::has_group(level, places);
        chosen
    }

    /// Layers for objects and paths on the current level, lowest first.
    pub fn layers(&self) -> Vec<(i32, String)> {
        let map = self.shared.map();
        let brush = self.brush();
        let index = lock(&self.shared.state).status.level;
        let Some(level) = level(&map, index) else { return Vec::new() };
        let mut layers = level.layers.clone();
        layers.entry(brush.layer).or_default();
        layers.entry(brush.material.layer).or_default();
        layers.entry(brush.pattern.layer).or_default();
        for pattern in &level.patterns {
            layers.entry(pattern.layer).or_default();
        }
        for material in &level.materials {
            layers.entry(material.layer).or_default();
        }
        // Layers without a name are in use as well.
        let used: BTreeSet<i32> = level.elements().filter_map(|e| e.layer()).collect();
        for layer in used {
            layers.entry(layer).or_default();
        }
        layers.into_iter().collect()
    }

    /// The following methods change the map and return whether they did.
    ///
    /// Moves the chosen point, or else the chosen elements, by a distance in cells.
    pub fn shift_chosen(&self, by: Vec2) -> bool {
        let portal = lock(&self.shared.state).editing.portal;
        if let Some(place) = portal {
            return self.shift_portal(place, by * CELL);
        }
        if let Some((place, at, from)) = self.chosen_point() {
            return self.change_point(place, &PointChange::Move { at, to: from + by * CELL });
        }
        self.change_chosen(|e, chosen| e.transform(chosen, &Motion::shift(by * CELL)))
    }

    /// Sets position in cells, rotation in degrees and scale of a single object. Missing values
    /// stay as they are.
    pub fn place_chosen(
        &self,
        position: Option<Vec2>,
        rotation: Option<f64>,
        scale: Option<f64>,
    ) -> bool {
        let map = self.shared.map();
        let (index, chosen) = {
            let state = lock(&self.shared.state);
            (state.status.level, state.editing.chosen.clone())
        };
        let ([place], Some(level)) = (&chosen[..], level(&map, index)) else { return false };
        let before = match level.element(*place) {
            Some(Element::Object(object)) => object.placement.clone(),
            // Their range is set on its own.
            Some(Element::Light(light)) => Placement {
                position: light.position,
                rotation: light.rotation,
                scale: Vec2::new(0.0, 0.0),
            },
            Some(Element::Text(text)) => {
                Placement { position: text.position, rotation: 0.0, scale: Vec2::new(0.0, 0.0) }
            }
            // Their scale is not shown, because it may differ between width and height.
            Some(Element::Pattern(pattern)) => Placement {
                position: pattern.position,
                rotation: pattern.shape_rotation,
                scale: Vec2::new(0.0, 0.0),
            },
            Some(Element::Roof(roof)) => {
                Placement { scale: Vec2::new(0.0, 0.0), ..roof.placement.clone() }
            }
            _ => return false,
        };
        let before = &before;
        let size = before.scale.y.abs();
        let motion = Motion {
            center: before.position,
            shift: position.map_or(Vec2::default(), |p| p * CELL - before.position),
            angle: rotation.map_or(0.0, |degrees| degrees.to_radians() - before.rotation),
            factor: scale.filter(|_| size > 0.0).map_or(1.0, |scale| scale / size),
        };
        self.change_chosen(|e, chosen| e.transform(chosen, &motion))
    }

    /// Moves a door along its wall, as far as the distance goes in its direction.
    fn shift_portal(&self, place: PortalPlace, by: Vec2) -> bool {
        let map = self.shared.map();
        let index = lock(&self.shared.state).status.level;
        let Some(level) = level(&map, index) else { return false };
        let Some((_, door)) = level.portal(place) else { return false };
        let along = by.dot(door.direction);
        let to = door.placement.position + door.direction * along;
        let found = edit::spot(level, to, 1.0, door.radius.abs(), false, Some(place));
        let found = found.filter(|spot| spot.wall == place.wall && along.abs() > 1e-9);
        found.is_some_and(|spot| self.move_portal(place, &spot))
    }

    fn move_portal(&self, place: PortalPlace, spot: &Spot) -> bool {
        self.portal_edit(|editor| editor.move_portal(place, spot))
    }

    /// Builds and applies an edit of a door, and chooses it where it is afterwards.
    fn portal_edit(&self, build: impl FnOnce(&Editor) -> (Edit, Option<PortalPlace>)) -> bool {
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let Some(editor) = level.and_then(|level| Editor::new(&map, level)) else { return false };
        let (edit, after) = build(&editor);
        self.shared.perform_choosing(edit, Choice { places: Vec::new(), portal: after })
    }

    /// Changes the chosen door.
    pub fn set_portal(&self, property: &PortalProperty) -> bool {
        let Some(library) = self.shared.workspace.library() else { return false };
        let Some(place) = lock(&self.shared.state).editing.portal else { return false };
        self.portal_edit(|editor| (editor.set_portal(&library, place, property), Some(place)))
    }

    pub fn mirror_chosen(&self) -> bool {
        let frame = lock(&self.shared.state).editing.frame;
        let Some(frame) = frame else { return false };
        let center = frame[0].lerp(frame[2], 0.5);
        self.change_chosen(|e, chosen| e.mirror(chosen, center.x))
    }

    pub fn set_layer(&self, layer: i32) -> bool {
        self.edit(|e, chosen| e.set_layer(chosen, layer))
    }

    pub fn set_shadow(&self, shadow: bool) -> bool {
        self.change_chosen(|e, chosen| e.set_shadow(chosen, shadow))
    }

    /// Only changes objects that can have a colour, and walls.
    pub fn set_color(&self, color: Color) -> bool {
        let (map, library) = (self.shared.map(), self.shared.workspace.library());
        let index = lock(&self.shared.state).status.level;
        let Some(level) = level(&map, index) else { return false };
        self.change_chosen(|e, chosen| {
            let can_change = |place: &&Place| match level.element(**place) {
                Some(Element::Object(object)) => is_colorable(library.as_deref(), object),
                Some(
                    Element::Wall(_) | Element::Light(_) | Element::Text(_) | Element::Pattern(_),
                ) => true,
                _ => false,
            };
            let chosen: Places = chosen.iter().filter(can_change).copied().collect();
            e.set_color(&chosen, color)
        })
    }

    /// Changes the chosen paths and walls that have this property.
    pub fn set_property(&self, property: &Property) -> bool {
        self.change_chosen(|e, chosen| e.set(chosen, property))
    }

    /// Changes the chosen paths or walls, depending on the kind of the texture.
    pub fn set_texture(&self, texture: &TextureRef) -> bool {
        let has_portal = lock(&self.shared.state).editing.portal.is_some();
        if has_portal {
            if Kind::of(texture) != Kind::Portals {
                return false;
            }
            let images = lock(&self.shared.state).images.clone();
            let images = images.as_ref().map(|(_, images)| &**images);
            let radius = portal_radius(texture, 256.0, images);
            return self.set_portal(&PortalProperty::Texture { texture: texture.clone(), radius });
        }
        let Some(library) = self.shared.workspace.library() else { return false };
        self.change_chosen(|e, chosen| e.set_texture(&library, chosen, texture))
    }

    pub fn reorder_chosen(&self, order: Order) -> bool {
        self.edit(|e, chosen| e.reorder(chosen, order))
    }

    /// The copies are chosen afterwards.
    pub fn duplicate_chosen(&self) -> bool {
        self.edit(|e, chosen| e.duplicate(chosen, Vec2::new(0.5, 0.5) * CELL))
    }

    /// Deletes the chosen point, as long as enough are left. Elements are only deleted while no
    /// points are shown.
    pub fn delete_chosen(&self) -> bool {
        let portal = lock(&self.shared.state).editing.portal;
        if let Some(place) = portal {
            return self.portal_edit(|editor| (editor.delete_portal(place), None));
        }
        if lock(&self.shared.state).editing.points.is_some() {
            let Some((place, at, _)) = self.chosen_point() else { return false };
            let is_changed = self.change_point(place, &PointChange::Remove { at });
            if is_changed {
                self.choose_point(None);
            }
            return is_changed;
        }
        self.edit(|e, chosen| (e.delete(chosen), Vec::new()))
    }

    /// Writes all replaced textures into the map (REQ-017).
    pub fn write_replacements(&self) -> bool {
        let (replaced, library, chosen) = {
            let state = lock(&self.shared.state);
            let Some((library, _)) = state.images.clone() else { return false };
            let editing = &state.editing;
            (
                state.replaced.clone(),
                library,
                Choice { places: editing.chosen.clone(), portal: editing.portal },
            )
        };
        let edit = edit::write_replacements(&self.shared.map(), &library, &replaced);
        self.shared.perform_choosing(edit, chosen)
    }

    /// Takes the last change back.
    pub fn undo(&self) -> bool {
        self.step(true)
    }

    pub fn redo(&self) -> bool {
        self.step(false)
    }

    fn step(&self, is_undo: bool) -> bool {
        let shared = &self.shared;
        let step = {
            let editing = &mut lock(&shared.state).editing;
            if is_undo {
                editing.undo.pop()
            } else {
                editing.redo.pop()
            }
        };
        let Some(step) = step else { return false };
        // The change should be visible.
        self.select_level(step.level);
        let is_changed = if is_undo {
            shared.apply(step.level, &step.edit.opposite(), step.before.clone())
        } else {
            shared.apply(step.level, &step.edit, step.after.clone())
        };
        let editing = &mut lock(&shared.state).editing;
        if is_undo { &mut editing.redo } else { &mut editing.undo }.push(step);
        is_changed
    }

    /// The map as it is written to its file, read again and compared before (REQ-019).
    pub fn text(&self) -> Result<String, String> {
        self.shared.map().to_checked_text().map_err(|error| error.to_string())
    }

    /// The map was saved under another name, where it is remembered from now on.
    pub fn set_file(&self, file: Option<String>) {
        self.shared.set_file(file);
    }
}
