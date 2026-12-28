//! Scattering objects with the library (REQ-037): each new object is a random one of the chosen
//! ones, with a random angle, size and colour. While the pointer is held, an object is put down
//! wherever it keeps its distance from those of the same stroke; the stroke is one step.

use std::time::{SystemTime, UNIX_EPOCH};

use macdraft_core::edit::NewObject;
use macdraft_core::geometry::Random;
use macdraft_core::map::Object;
use macdraft_core::pick;
use macdraft_core::scene::{Assets, CELL};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};

use crate::session::Session;
use crate::workspace::lock;

/// In degrees, as in the original.
pub const SCATTER_ROTATIONS: (f64, f64) = (-180.0, 180.0);
pub const SCATTER_SCALES: (f64, f64) = (0.1, 4.0);
/// In cells.
pub const SCATTER_SPREADS: (f64, f64) = (-1.0, 4.0);
/// Most objects to choose from.
const MOST_TEXTURES: usize = 1000;
/// Most colours to choose from.
const MOST_COLORS: usize = 64;

/// How objects are scattered; kept in the settings.
#[derive(Debug, Clone, PartialEq)]
pub struct ScatterBrush {
    /// Whether the library scatters instead of placing one object at a time.
    pub on: bool,
    pub textures: Vec<TextureRef>,
    /// From and to, in degrees.
    pub rotation: (f64, f64),
    pub scale: (f64, f64),
    /// Distance between the objects of a stroke, in cells.
    pub spread: f64,
    /// Colourable objects take one of them; none keeps the colour of the object brush.
    pub colors: Vec<Color>,
    /// New objects go below the others instead of above them.
    pub under: bool,
}

impl Default for ScatterBrush {
    fn default() -> Self {
        Self {
            on: false,
            textures: Vec::new(),
            rotation: SCATTER_ROTATIONS,
            scale: (1.0, 1.0),
            spread: 0.5,
            colors: Vec::new(),
            under: false,
        }
    }
}

fn range((low, high): (f64, f64), (least, most): (f64, f64), usual: (f64, f64)) -> (f64, f64) {
    if !(low.is_finite() && high.is_finite()) {
        return usual;
    }
    let low = (low.clamp(least, most) * 100.0).round() / 100.0;
    let high = (high.clamp(least, most) * 100.0).round() / 100.0;
    (low.min(high), low.max(high))
}

impl ScatterBrush {
    /// Within the ranges of the original; the lower end comes first.
    pub(crate) fn clamped(self) -> Self {
        let usual = Self::default();
        let spread = if self.spread.is_finite() { self.spread } else { usual.spread };
        let mut textures = self.textures;
        textures.truncate(MOST_TEXTURES);
        let mut colors = self.colors;
        colors.truncate(MOST_COLORS);
        Self {
            rotation: range(self.rotation, SCATTER_ROTATIONS, usual.rotation),
            scale: range(self.scale, SCATTER_SCALES, usual.scale),
            spread: (spread.clamp(SCATTER_SPREADS.0, SCATTER_SPREADS.1) * 100.0).round() / 100.0,
            textures,
            colors,
            ..self
        }
    }
}

/// The look of the next scattered object, drawn by chance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scattered {
    /// In degrees.
    pub rotation: f64,
    pub scale: f64,
    pub color: Option<Color>,
}

/// The objects of the stroke being scattered, and the numbers that choose the next.
#[derive(Debug, Default)]
pub(crate) struct Scattering {
    pub(crate) stroke: Vec<NewObject>,
    random: Option<Random>,
}

impl Scattering {
    fn random(&mut self) -> &mut Random {
        self.random.get_or_insert_with(|| {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            Random::new(now.subsec_nanos() as i32 ^ now.as_secs() as i32)
        })
    }

    /// The new objects as they are shown, at full opacity.
    pub(crate) fn objects(&self) -> impl Iterator<Item = Object> + '_ {
        self.stroke.iter().map(|new| Object {
            at: usize::MAX,
            common: Default::default(),
            placement: new.placement.clone(),
            mirror: new.mirror,
            texture: Some(new.texture.clone()),
            layer: new.layer,
            shadow: new.shadow,
            block_light: false,
            custom_color: new.color,
            opacity: 1.0,
        })
    }
}

/// The smallest box around an object, grown by `by` on every side.
fn bounds(object: &NewObject, assets: &dyn Assets, by: f64) -> (Vec2, Vec2) {
    let shown = Object {
        at: usize::MAX,
        common: Default::default(),
        placement: object.placement.clone(),
        mirror: object.mirror,
        texture: Some(object.texture.clone()),
        layer: object.layer,
        shadow: object.shadow,
        block_light: false,
        custom_color: object.color,
        opacity: 1.0,
    };
    let corners = pick::corners(&shown, assets);
    let low = corners
        .iter()
        .fold(Vec2::new(f64::MAX, f64::MAX), |a, c| Vec2::new(a.x.min(c.x), a.y.min(c.y)));
    let high = corners
        .iter()
        .fold(Vec2::new(f64::MIN, f64::MIN), |a, c| Vec2::new(a.x.max(c.x), a.y.max(c.y)));
    (low - Vec2::new(by, by), high + Vec2::new(by, by))
}

fn overlap((a_low, a_high): (Vec2, Vec2), (b_low, b_high): (Vec2, Vec2)) -> bool {
    a_low.x < b_high.x && b_low.x < a_high.x && a_low.y < b_high.y && b_low.y < a_high.y
}

impl Session {
    /// Whether the library scatters objects.
    pub(crate) fn scatters(&self) -> bool {
        self.brush().scatter.on
    }

    /// Turns scattering on or off; the chosen objects stay.
    pub fn set_scattering(&self, on: bool) {
        let mut brush = self.brush();
        if brush.scatter.on == on {
            return;
        }
        brush.scatter.on = on;
        self.shared.workspace.settings().set_scatter(&brush.scatter);
        self.change_brush(brush);
        if on {
            self.next_scattered();
        } else {
            _ = self.stop_placing();
        }
    }

    /// Chooses an object to scatter: alone, or with `add` in addition to the others, or taken away
    /// if it was chosen.
    pub fn choose_scattered(&self, texture: TextureRef, add: bool) {
        let mut brush = self.brush();
        let textures = &mut brush.scatter.textures;
        if !add {
            *textures = vec![texture];
        } else if let Some(at) = textures.iter().position(|t| *t == texture) {
            textures.remove(at);
        } else {
            textures.push(texture);
        }
        brush.scatter = brush.scatter.clone().clamped();
        self.shared.workspace.settings().set_scatter(&brush.scatter);
        self.change_brush(brush);
        self.next_scattered();
    }

    /// Draws the next object by chance and puts it at the pointer; nothing is placed without
    /// chosen objects.
    pub(crate) fn next_scattered(&self) {
        let brush = self.brush();
        let scatter = &brush.scatter;
        if !scatter.on || scatter.textures.is_empty() {
            _ = self.stop_placing();
            return;
        }
        let (texture, scattered) = {
            let editing = &mut lock(&self.shared.state).editing;
            let random = editing.scattering.random();
            let texture = scatter.textures[random.index(scatter.textures.len())].clone();
            let rotation = random.float(scatter.rotation.0, scatter.rotation.1);
            let scale = random.float(scatter.scale.0, scatter.scale.1);
            let color = (!scatter.colors.is_empty())
                .then(|| scatter.colors[random.index(scatter.colors.len())]);
            (texture, Scattered { rotation, scale, color })
        };
        self.start_placing(texture);
        let mut brush = self.brush();
        brush.scattered = Some(scattered);
        self.change_brush(brush);
    }

    /// Puts the object at the pointer into the stroke. Returns whether the pointer scatters.
    pub fn press_scatter(&self, at: Vec2, invert: bool) -> bool {
        if !self.scatters() || !self.is_placing_object() {
            return false;
        }
        lock(&self.shared.state).editing.scattering.stroke.clear();
        self.drag_scatter(at, invert);
        true
    }

    /// Puts the object at the pointer into the stroke, if it keeps its distance from the others.
    pub fn drag_scatter(&self, at: Vec2, invert: bool) {
        if !self.scatters() {
            return;
        }
        self.hover(Some(at), invert);
        let map = self.shared.map();
        let size = Vec2::new(f64::from(map.world.width), f64::from(map.world.height)) * CELL;
        let brush = self.brush();
        let added = {
            let mut state = lock(&self.shared.state);
            let images = state.images.as_ref().map(|(_, images)| images.clone());
            let is_inside =
                |p: &Vec2| (0.0..=size.x).contains(&p.x) && (0.0..=size.y).contains(&p.y);
            let new = state.editing.pointer.filter(is_inside).and_then(|p| brush.object(p));
            let (Some(new), Some(images)) = (new, images) else { return };
            let by = brush.scatter.spread * CELL;
            let stroke = &mut state.editing.scattering.stroke;
            let free = bounds(&new, images.as_ref(), 0.0);
            let fits = stroke.iter().all(|old| !overlap(bounds(old, images.as_ref(), by), free));
            if fits {
                stroke.push(new);
            }
            fits
        };
        if added {
            self.next_scattered();
            self.shared.prepare_again();
        }
    }

    /// Puts the stroke into the map as one step. Returns whether the map has changed.
    pub fn release_scatter(&self) -> bool {
        let stroke = std::mem::take(&mut lock(&self.shared.state).editing.scattering.stroke);
        if stroke.is_empty() {
            return false;
        }
        let under = self.brush().scatter.under;
        let is_changed =
            self.change_level(|editor, library| editor.insert_objects(library, &stroke, under).0);
        if is_changed {
            let settings = self.shared.workspace.settings();
            for new in &stroke {
                settings.add_recent_object(new.texture.clone());
            }
        }
        self.shared.prepare_again();
        is_changed
    }

    /// Forgets the stroke without changing the map. Returns whether there was one.
    pub(crate) fn discard_stroke(&self) -> bool {
        let stroke = std::mem::take(&mut lock(&self.shared.state).editing.scattering.stroke);
        if !stroke.is_empty() {
            self.shared.prepare_again();
        }
        !stroke.is_empty()
    }

    fn is_placing_object(&self) -> bool {
        let brush = self.brush();
        brush.texture.is_some() && brush.kind() == crate::placing::Kind::Objects
    }
}
