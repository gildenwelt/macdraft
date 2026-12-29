//! Maps: a lossless document (DEC-003) and a typed view of it.

mod elements;
mod levels;
mod new;
mod place;
mod read;
mod resize;

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use serde_json::Value;

pub use elements::*;
pub use levels::{with_level_order, with_new_level, without_level, LevelError};
pub use new::{CreationDate, NewMap, GRID_COLORS, NEW_MAP_SIDES};
pub use place::*;
pub use read::{Issue, IssueKind};
pub use resize::{resized, ResizeError, Sides, MAX_SIZE, MIN_SIZE};

use crate::edit::Edit;
use crate::json;
use crate::texture::TextureRef;
use crate::variant::{Color, Vec2};
use read::{FromJson, Id, Issues, Reader};

/// The newest format version this code knows.
pub const FORMAT: i32 = 3;
/// Far beyond what the original can create, small enough for safe arithmetic.
const MAX_SIDE: i32 = 4096;

#[derive(Debug, thiserror::Error)]
pub enum MapError {
    #[error("the file cannot be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("the file is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the file is not a map")]
    NotAMap,
    #[error("the map has format {found}, only formats up to {FORMAT} are supported")]
    NewerFormat { found: i32 },
    #[error("the map has an invalid size")]
    InvalidSize,
    #[error("the text of the map does not say the same as the map")]
    Unfaithful,
}

#[derive(Debug, Clone)]
pub struct MapFile {
    /// Copies with replaced textures share it (DEC-027).
    document: Arc<Value>,
    pub header: Header,
    pub world: World,
    /// Everything in the file that could not be understood.
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Header {
    pub creation_build: Option<String>,
    pub uses_default_assets: bool,
    pub packs: Vec<PackEntry>,
    pub current_level: i32,
    pub camera_position: Option<Vec2>,
    /// Units per screen pixel.
    pub camera_zoom: Option<f64>,
    /// Palette for objects.
    pub object_colors: Vec<Color>,
    /// Palette for lights.
    pub light_colors: Vec<Color>,
    /// A picture over the map to draw after, only in the editor (REQ-040).
    pub trace_image: Option<TraceImage>,
}

/// A picture over the map to draw after. The file is anywhere on the computer that wrote the map.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceImage {
    pub image: String,
    /// Map units per pixel of the image, between `TRACE_SCALES`.
    pub scale: f64,
    /// Between `TRACE_OPACITIES`.
    pub opacity: f64,
    /// Where the middle of the image is, in map units.
    pub position: Vec2,
}

/// The scales of a trace image the original offers.
pub const TRACE_SCALES: (f64, f64) = (0.1, 10.0);
/// The opacities of a trace image the original offers.
pub const TRACE_OPACITIES: (f64, f64) = (0.01, 1.0);

/// A pack that was enabled for the map. It is not necessarily used.
#[derive(Debug, Clone, PartialEq)]
pub struct PackEntry {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct World {
    pub format: i32,
    pub width: u32,
    pub height: u32,
    pub distortion: Option<Distortion>,
    pub grid_color: Color,
    pub grid_texture: Option<TextureRef>,
    pub building_wear: Option<TextureRef>,
    pub embedded: BTreeMap<String, EmbeddedImage>,
    /// Whether the trace image is shown, only in the editor (REQ-040).
    pub trace_image_visible: bool,
    /// Whether new objects have a shadow.
    pub object_shadow: bool,
    /// Whether new walls have a shadow.
    pub wall_shadow: bool,
    /// Topmost level first.
    pub levels: Vec<Level>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Distortion {
    pub size: i32,
    pub max_offset: f64,
    pub cell_size: f64,
    pub seed: i32,
}

/// The pixels stay in the document until they are needed.
#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedImage {
    pub width: i32,
    pub height: i32,
    pub is_png: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Level {
    /// Key in the file.
    pub index: u32,
    pub label: String,
    pub ambient_light: Color,
    pub layers: BTreeMap<i32, String>,
    pub shapes: Shapes,
    pub tiles: Tiles,
    pub patterns: Vec<Pattern>,
    pub walls: Vec<Wall>,
    /// Free-standing portals. The others belong to their wall.
    pub portals: Vec<Portal>,
    pub cave: Option<Cave>,
    pub terrain: Option<Terrain>,
    pub water: Water,
    pub materials: Vec<Material>,
    pub paths: Vec<Path>,
    pub objects: Vec<Object>,
    pub lights: Vec<Light>,
    pub roofs: Roofs,
    pub texts: Vec<Text>,
    pub texts_visible: bool,
}

impl MapFile {
    pub fn open(path: &std::path::Path) -> Result<Self, MapError> {
        Self::from_bytes(&std::fs::read(path)?)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, MapError> {
        Self::from_document(Arc::new(serde_json::from_slice(bytes)?))
    }

    fn from_document(document: Arc<Value>) -> Result<Self, MapError> {
        let issues = Issues::default();
        let (header, world) = {
            let world = document.get("world").filter(|w| w.is_object()).ok_or(MapError::NotAMap)?;
            let context = context(world)?;
            let read = read::root(&document, &issues, |r| {
                // Data of mods is preserved but not interpreted.
                r.known(&["mod"]);
                let header = r.child("header", |r| Some(Header::read(r)));
                if header.is_none() {
                    r.issue("header", IssueKind::MissingField);
                }
                Some((header.unwrap_or_default(), r.child("world", |r| World::read(r, context))?))
            });
            read.ok_or(MapError::NotAMap)?
        };
        let mut issues = issues.into_inner();
        check_ids(&world, &mut issues);
        Ok(Self { document, header, world, issues })
    }

    /// The map as it would be written to disk.
    pub fn to_text(&self) -> String {
        json::write(&self.document)
    }

    /// Encoded pixels of an image stored in the map, as Base64.
    pub fn embedded_data(&self, name: &str) -> Option<&str> {
        self.document.get("world")?.get("embedded")?.get(name)?.get("data")?.as_str()
    }

    /// The level that was edited last.
    pub fn current_level(&self) -> Option<&Level> {
        let current = i64::from(self.header.current_level);
        let levels = &self.world.levels;
        levels.iter().find(|level| i64::from(level.index) == current).or(levels.first())
    }

    pub fn document(&self) -> &Value {
        &self.document
    }

    /// Changes the document and reads the affected elements again, so that they always say the
    /// same (DEC-030). Returns `false`, and leaves the map as it was, if the edit does not fit.
    #[must_use]
    pub fn apply(&mut self, edit: &Edit) -> bool {
        let mut document = self.document.clone();
        if !edit.apply_to(Arc::make_mut(&mut document)) {
            return false;
        }
        if let Some(parts) = edit.parts() {
            let Ok(context) = context(&document["world"]) else { return false };
            self.document = document;
            for (index, list) in parts.lists {
                if let Some(level) = self.world.levels.iter_mut().find(|l| l.index == index) {
                    read_list(&self.document, level, list, context);
                }
            }
            for index in parts.terrains {
                if let Some(level) = self.world.levels.iter_mut().find(|l| l.index == index) {
                    read_terrain(&self.document, level, context);
                }
            }
            for index in parts.floors {
                if let Some(level) = self.world.levels.iter_mut().find(|l| l.index == index) {
                    read_floors(&self.document, level, context);
                }
            }
            return true;
        }
        let Ok(changed) = Self::from_document(document) else { return false };
        *self = changed;
        true
    }

    /// The map as it is written to disk, after it was read again and compared.
    pub fn to_checked_text(&self) -> Result<String, MapError> {
        let text = self.to_text();
        let read = Self::from_bytes(text.as_bytes())?;
        let is_same = read.document == self.document
            && read.header == self.header
            && read.world == self.world;
        is_same.then_some(text).ok_or(MapError::Unfaithful)
    }
}

fn read_terrain(document: &Value, level: &mut Level, context: Context) {
    let levels = document.get("world").and_then(|world| world.get("levels"));
    let value = levels.and_then(|levels| levels.get(level.index.to_string()));
    let issues = Issues::default();
    if let Some(r) = value.and_then(|value| Reader::new(value, String::new(), &issues)) {
        level.terrain = r.child("terrain", |r| Terrain::read(r, context));
    }
}

fn read_floors(document: &Value, level: &mut Level, context: Context) {
    let levels = document.get("world").and_then(|world| world.get("levels"));
    let value = levels.and_then(|levels| levels.get(level.index.to_string()));
    let issues = Issues::default();
    if let Some(r) = value.and_then(|value| Reader::new(value, String::new(), &issues)) {
        level.shapes = r.child("shapes", Shapes::read).unwrap_or_default();
        level.tiles = read_tiles(&r, context);
        level.cave = r.child("cave", |r| Cave::read(r, context));
        level.water = r.child("water", Water::read).unwrap_or_default();
        level.materials =
            r.child("materials", |r| Some(Material::read_all(r, context))).unwrap_or_default();
        level.patterns = r.list("patterns", Pattern::read);
        level.roofs = r.child("roofs", Roofs::read).unwrap_or_default();
    }
}

fn read_list(document: &Value, level: &mut Level, list: List, context: Context) {
    let levels = document.get("world").and_then(|world| world.get("levels"));
    let value = levels.and_then(|levels| levels.get(level.index.to_string()));
    let issues = Issues::default();
    let Some(r) = value.and_then(|value| Reader::new(value, String::new(), &issues)) else {
        return;
    };
    match list {
        List::Patterns => level.patterns = r.list("patterns", Pattern::read),
        List::Roofs => {
            let roofs = r.child("roofs", |r| Some(r.list("roofs", Roof::read)));
            level.roofs.roofs = roofs.unwrap_or_default();
        }
        List::Paths => level.paths = r.list("paths", Path::read),
        List::Objects => level.objects = r.list("objects", Object::read),
        List::Walls => level.walls = r.list("walls", |r| Wall::read(r, context)),
        List::Lights => level.lights = r.list("lights", Light::read),
        List::Texts => level.texts = r.list("texts", Text::read),
    }
}

/// Version and size decide whether the map can be read at all.
fn context(world: &Value) -> Result<Context, MapError> {
    let number = |key: &str| world.get(key).and_then(i32::from_json);
    let format = number("format").ok_or(MapError::NotAMap)?;
    if format > FORMAT {
        return Err(MapError::NewerFormat { found: format });
    }
    let side =
        |key| number(key).filter(|n| (1..=MAX_SIDE).contains(n)).ok_or(MapError::InvalidSize);
    Ok(Context { width: side("width")? as u32, height: side("height")? as u32, format })
}

impl Header {
    fn read(r: &Reader) -> Self {
        r.known(&["creation_date"]);
        let packs = r.list("asset_manifest", |r| {
            r.known(&[
                "keywords",
                "allow_3rd_party_mapping_software_to_read",
                "custom_color_overrides",
            ]);
            let text = |key| r.opt::<String>(key).unwrap_or_default();
            Some(PackEntry {
                id: r.req("id")?,
                name: text("name"),
                version: text("version"),
                author: text("author"),
            })
        });
        let state = r.child("editor_state", |r| {
            let trace_image = r.child("trace_image", |r| {
                let image: String = r.req("image")?;
                let ranged = |key: &str, (low, high): (f64, f64), default: f64| {
                    let value: f64 = r.or(key, default);
                    if value.is_finite() {
                        value.clamp(low, high)
                    } else {
                        r.issue(key, IssueKind::InvalidValue { expected: "a number" });
                        default
                    }
                };
                let scale = ranged("scale", TRACE_SCALES, 1.0);
                let opacity = ranged("opacity", TRACE_OPACITIES, 0.5);
                let position =
                    r.opt::<Vec2>("position").filter(|p| p.x.is_finite() && p.y.is_finite());
                (!image.is_empty()).then_some(TraceImage {
                    image,
                    scale,
                    opacity,
                    position: position.unwrap_or(Vec2::new(0.0, 0.0)),
                })
            });
            r.known(&[
                "guide_position",
                "object_tags_memory",
                "scatter_tags_memory",
                "object_library_memory",
                "scatter_library_memory",
                "path_library_memory",
                "sharpen_fonts",
            ]);
            let palette = |key: &str| {
                let colors = r.raw("color_palettes").and_then(|p| p.get(key));
                let colors = colors.map(<Vec<Color>>::from_json).map(|colors| {
                    colors.unwrap_or_else(|| {
                        let expected = <Vec<Color>>::EXPECTED;
                        r.issue("color_palettes", IssueKind::InvalidValue { expected });
                        Vec::new()
                    })
                });
                colors.unwrap_or_default()
            };
            let colors = (palette("object_custom_colors"), palette("light_colors"));
            let camera = (r.opt("camera_position"), r.opt("camera_zoom"));
            Some((r.or("current_level", 0), camera, colors, trace_image))
        });
        let (
            current_level,
            (camera_position, camera_zoom),
            (object_colors, light_colors),
            trace_image,
        ) = state.unwrap_or_default();
        Self {
            creation_build: r.opt("creation_build"),
            uses_default_assets: r.or("uses_default_assets", false),
            packs,
            current_level,
            camera_position,
            camera_zoom,
            object_colors,
            light_colors,
            trace_image,
        }
    }
}

impl World {
    fn read(r: &Reader, context: Context) -> Option<Self> {
        r.known(&["format", "width", "height", "next_node_id", "next_prefab_id"]);
        if context.format < FORMAT {
            r.issue("format", IssueKind::OlderFormat { found: context.format });
        }
        let distortion = r.child("msi", |r| {
            let (size, seed) = (r.or("offset_map_size", 512), r.req::<Id>("seed"));
            let (max_offset, cell_size) =
                (r.or("max_offset_distance", 0.2), r.or("cell_size", 64.0));
            Some(Distortion { size, max_offset, cell_size, seed: seed?.0 })
        });
        let grid = r.child("grid", |r| Some((r.opt("color"), r.opt("texture"))));
        let (grid_color, grid_texture) = grid.unwrap_or_default();
        Some(Self {
            format: context.format,
            width: context.width,
            height: context.height,
            object_shadow: r.or("object_shadow", true),
            wall_shadow: r.or("wall_shadow", true),
            distortion,
            grid_color: grid_color.unwrap_or(Color { a: 0x7f, r: 0, g: 0, b: 0 }),
            grid_texture,
            building_wear: r.opt("building_wear"),
            trace_image_visible: r.or("trace_image_visible", true),
            embedded: r.child("embedded", |r| Some(read_embedded(r))).unwrap_or_default(),
            levels: r
                .child("levels", |r| Some(read_levels(r, context)))
                .filter(|levels| !levels.is_empty())
                .unwrap_or_else(|| {
                    r.issue("levels", IssueKind::MissingField);
                    Vec::new()
                }),
        })
    }
}

fn read_embedded(r: &Reader) -> BTreeMap<String, EmbeddedImage> {
    let mut images = BTreeMap::new();
    for key in r.keys() {
        let image = r.child(key, |r| {
            r.known(&["data"]);
            let (width, height) = (r.req("width"), r.req("height"));
            let is_png = r.opt::<String>("format").is_some_and(|f| f == "png");
            Some(EmbeddedImage { width: width?, height: height?, is_png })
        });
        images.extend(image.map(|image| (key.to_owned(), image)));
    }
    images
}

fn read_levels(r: &Reader, context: Context) -> Vec<Level> {
    let mut levels: Vec<Level> = Vec::new();
    for key in r.keys() {
        match key.parse() {
            Ok(index) => levels.extend(r.child(key, |r| Some(Level::read(r, index, context)))),
            Err(_) => {
                r.known(&[key]);
                r.issue(key, IssueKind::UnknownField);
            }
        }
    }
    levels.sort_by_key(|level| level.index);
    levels
}

impl Level {
    /// Reads lists kept outside a map, such as those of a prefab (REQ-038), like those of a level.
    /// `value` has the keys of a level.
    pub fn of_lists(value: &Value) -> Option<(Self, Vec<Issue>)> {
        let issues = Issues::default();
        let side = MAX_SIDE as u32;
        let context = Context { width: side, height: side, format: FORMAT };
        let level = read::root(value, &issues, |r| Some(Self::read(r, 0, context)))?;
        Some((level, issues.into_inner()))
    }

    fn read(r: &Reader, index: u32, context: Context) -> Self {
        let ambient_light = r.child("environment", |r| {
            r.known(&["baked_lighting"]);
            r.opt("ambient_light")
        });
        let layers = r.child("layers", |r| {
            let names = r.keys().filter_map(|key| match key.parse() {
                Ok(layer) => Some((layer, r.opt(key)?)),
                Err(_) => {
                    r.known(&[key]);
                    r.issue(key, IssueKind::UnknownField);
                    None
                }
            });
            Some(names.collect())
        });
        Self {
            index,
            label: r.or("label", String::new()),
            ambient_light: ambient_light.unwrap_or(Color { a: 255, r: 255, g: 255, b: 255 }),
            layers: layers.unwrap_or_default(),
            shapes: r.child("shapes", Shapes::read).unwrap_or_default(),
            tiles: read_tiles(r, context),
            patterns: r.list("patterns", Pattern::read),
            walls: r.list("walls", |r| Wall::read(r, context)),
            portals: r.list("portals", |r| Portal::read(r, context)),
            cave: r.child("cave", |r| Cave::read(r, context)),
            terrain: r.child("terrain", |r| Terrain::read(r, context)),
            water: r.child("water", Water::read).unwrap_or_default(),
            materials: r
                .child("materials", |r| Some(Material::read_all(r, context)))
                .unwrap_or_default(),
            paths: r.list("paths", Path::read),
            objects: r.list("objects", Object::read),
            lights: r.list("lights", Light::read),
            roofs: r.child("roofs", Roofs::read).unwrap_or_default(),
            texts: r.list("texts", Text::read),
            texts_visible: r.or("texts_vis", true),
        }
    }

    /// Every stored id with the kind of element that has it.
    fn ids(&self) -> impl Iterator<Item = (&'static str, i32)> + '_ {
        fn of<'a, T>(
            kind: &'static str,
            items: &'a [T],
            common: fn(&T) -> &Common,
        ) -> impl Iterator<Item = (&'static str, i32)> + 'a {
            items.iter().filter_map(move |item| Some((kind, common(item).node_id?)))
        }
        of("patterns", &self.patterns, |e| &e.common)
            .chain(of("walls", &self.walls, |e| &e.common))
            .chain(self.walls.iter().flat_map(|w| of("walls", &w.portals, |e| &e.common)))
            .chain(of("portals", &self.portals, |e| &e.common))
            .chain(of("paths", &self.paths, |e| &e.common))
            .chain(of("objects", &self.objects, |e| &e.common))
            .chain(of("lights", &self.lights, |e| &e.common))
            .chain(of("roofs", &self.roofs.roofs, |e| &e.common))
            .chain(of("texts", &self.texts, |e| &e.common))
    }
}

/// Very old files store only the cells.
fn read_tiles(r: &Reader, context: Context) -> Tiles {
    if r.raw("tiles").is_some_and(Value::is_string) {
        let expected = u64::from(context.width) * u64::from(context.height);
        let cells: Vec<i32> = r.opt("tiles").unwrap_or_default();
        if cells.len() as u64 == expected {
            return Tiles { cells, ..Tiles::default() };
        }
        let found = cells.len() as u64;
        r.issue("tiles", IssueKind::WrongSize { expected, found });
        return Tiles::default();
    }
    r.child("tiles", |r| Tiles::read(r, context)).unwrap_or_default()
}

fn check_ids(world: &World, issues: &mut Vec<Issue>) {
    let mut seen = HashSet::new();
    for level in &world.levels {
        for (kind, id) in level.ids() {
            if !seen.insert(id) {
                issues.push(Issue {
                    path: format!("world/levels/{}/{kind}", level.index),
                    kind: IssueKind::DuplicateId { id },
                });
            }
        }
    }
}
