//! The interface between the Swift app and the Rust code (DEC-001). It only translates.

mod surface;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use macdraft_app::{
    BuildingBrush, BuildingShape, ExportJob, ExportRequest, ExportState, Kind, LevelExport,
    PatternShape, Phase, PortalStyle, PrefabProblem, RoofBrush, RoofMode, RoofType, ScatterBrush,
    Session, Settings, WaterShape, Workspace,
};
use macdraft_core::edit::{
    usual_box, LineStyle, Order, PortalProperty, Property, RoofShading, TextStyle, NO_TEXTURE,
};
use macdraft_core::map::{BoxShape, Joint, MapError, MapFile, TextBox, FORMAT};
use macdraft_core::replace::Choices;
use macdraft_core::report::{Origin, Place};
use macdraft_core::scene::CELL;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_render::{Area, ExportError, ExportOptions, Filter, Format, Window};

uniffi::setup_scaffolding!("macdraft");

/// Is called on any thread. Must return at once and must not call back.
#[uniffi::export(with_foreign)]
pub trait ChangeObserver: Send + Sync {
    fn changed(&self);
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum OpenError {
    #[error("the file is not a map")]
    NotAMap,
    #[error("the map has format {found}, only formats up to {supported} are supported")]
    NewerFormat { found: i32, supported: i32 },
    #[error("the map is damaged: {reason}")]
    Damaged { reason: String },
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum WindowError {
    #[error("the graphics device cannot be used: {reason}")]
    Device { reason: String },
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SaveError {
    /// The previous version cannot be kept.
    #[error("the backup copy failed: {reason}")]
    Backup { reason: String },
    #[error("the map cannot be written: {reason}")]
    Map { reason: String },
}

/// Why a map cannot get another size (REQ-041).
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ResizeError {
    #[error("the new size {width} × {height} is outside of the limits")]
    Size { width: i64, height: i64 },
    #[error("{reason}")]
    Map { reason: String },
}

/// The patterns of the grid the original offers (REQ-046).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum GridStyle {
    Dashes,
    Dotted,
    NarrowLine,
    ThickLine,
}

impl From<macdraft_core::edit::GridStyle> for GridStyle {
    fn from(style: macdraft_core::edit::GridStyle) -> Self {
        use macdraft_core::edit::GridStyle as Core;
        match style {
            Core::Dashes => Self::Dashes,
            Core::Dotted => Self::Dotted,
            Core::NarrowLine => Self::NarrowLine,
            Core::ThickLine => Self::ThickLine,
        }
    }
}

impl From<GridStyle> for macdraft_core::edit::GridStyle {
    fn from(style: GridStyle) -> Self {
        match style {
            GridStyle::Dashes => Self::Dashes,
            GridStyle::Dotted => Self::Dotted,
            GridStyle::NarrowLine => Self::NarrowLine,
            GridStyle::ThickLine => Self::ThickLine,
        }
    }
}

/// The wear of buildings and caves: none, one the original offers, or another texture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum WearChoice {
    None,
    Grime,
    Dust,
    Noise,
    Scratched,
    /// A texture the original does not offer; it stays until another is chosen.
    Other,
}

/// The look of the whole map.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MapLook {
    /// Nothing for a grid texture the original does not offer.
    pub grid_style: Option<GridStyle>,
    /// AARRGGBB.
    pub grid_color: u32,
    pub wear: WearChoice,
}

/// A map with levels created, deleted or ordered anew, and the level it shows.
#[derive(uniffi::Record)]
pub struct ChangedLevels {
    pub content: Arc<MapContent>,
    pub level: u32,
}

/// Why the levels cannot be changed (REQ-046).
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LevelChangeError {
    #[error("{reason}")]
    Failed { reason: String },
}

/// Why a pack cannot be built (REQ-045).
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PackBuildError {
    #[error("{reason}")]
    Failed { reason: String },
}

/// What the user enters about a new pack, as its `pack.json` holds it (REQ-045).
#[derive(Clone, PartialEq, Debug, uniffi::Record)]
pub struct PackForm {
    pub name: String,
    pub version: String,
    pub author: String,
    pub keywords: String,
    pub allows_third_party: bool,
    /// Whether the three thresholds take the place of the usual ones.
    pub overrides_color: bool,
    pub min_redness: f64,
    pub red_tolerance: f64,
    pub min_saturation: f64,
}

impl From<macdraft_core::pack::PackForm> for PackForm {
    fn from(form: macdraft_core::pack::PackForm) -> Self {
        let values = form.color_overrides;
        Self {
            name: form.name,
            version: form.version,
            author: form.author,
            keywords: form.keywords,
            allows_third_party: form.allows_third_party,
            overrides_color: form.overrides_color,
            min_redness: values.min_redness,
            red_tolerance: values.red_tolerance,
            min_saturation: values.min_saturation,
        }
    }
}

impl From<PackForm> for macdraft_core::pack::PackForm {
    fn from(form: PackForm) -> Self {
        Self {
            name: form.name,
            version: form.version,
            author: form.author,
            keywords: form.keywords,
            allows_third_party: form.allows_third_party,
            overrides_color: form.overrides_color,
            color_overrides: macdraft_core::pack::ColorOverrides {
                min_redness: form.min_redness,
                min_saturation: form.min_saturation,
                red_tolerance: form.red_tolerance,
            },
        }
    }
}

/// What a folder of raw assets holds for a pack.
#[derive(Debug, uniffi::Record)]
pub struct PackScan {
    /// From the `pack.json` of an earlier build, or empty.
    pub form: PackForm,
    /// Whether an earlier build gave the pack its id, which it keeps.
    pub has_id: bool,
    /// What the original would not use, or what is left out.
    pub notes: Vec<String>,
    pub file_count: u64,
    pub size: u64,
}

/// What the window for new packs starts with.
#[derive(Clone, PartialEq, Debug, uniffi::Record)]
pub struct PackBuildDefaults {
    pub folder: Option<PackFolder>,
    pub author: String,
    pub thumbnails: bool,
}

#[derive(Debug, uniffi::Enum)]
pub enum PackProgress {
    /// Thumbnails first, then the archive.
    Running {
        writing: bool,
        done: u64,
        total: u64,
    },
    Finished {
        id: String,
        files: u64,
        notes: Vec<String>,
    },
    Cancelled,
    Failed {
        reason: String,
    },
}

/// A pack being built in the background. It is cancelled when nobody refers to it any more.
#[derive(uniffi::Object)]
pub struct PackBuilding {
    job: macdraft_app::PackJob,
}

#[uniffi::export]
impl PackBuilding {
    pub fn progress(&self) -> PackProgress {
        use macdraft_app::{PackPhase, PackState};
        match self.job.state() {
            PackState::Running { phase, done, total } => {
                PackProgress::Running { writing: phase == PackPhase::Writing, done, total }
            }
            PackState::Finished(outcome) => PackProgress::Finished {
                id: outcome.id,
                files: outcome.files as u64,
                notes: outcome.notes,
            },
            PackState::Cancelled => PackProgress::Cancelled,
            PackState::Failed(reason) => PackProgress::Failed { reason },
        }
    }

    /// Returns at once. The file that was there stays.
    pub fn cancel(&self) {
        self.job.cancel();
    }

    pub fn wait(&self) {
        self.job.wait();
    }
}

/// The sizes a map can get, in cells.
#[uniffi::export]
pub fn map_size_limits() -> Vec<i64> {
    vec![macdraft_core::map::MIN_SIZE, macdraft_core::map::MAX_SIZE]
}

/// The largest boundary of the map wizard, in cells (REQ-044).
#[uniffi::export]
pub fn wizard_boundary_limit() -> u32 {
    *macdraft_core::generate::BOUNDARIES.end()
}

/// What the map wizard rolls (REQ-044).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MapDesign {
    Dungeon,
    Cave,
}

/// Whose tags the library uses (REQ-039).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TagsMode {
    /// Those of the packs, read only.
    Packs,
    /// The own ones, which take their place.
    Own,
}

impl From<macdraft_app::TagsMode> for TagsMode {
    fn from(mode: macdraft_app::TagsMode) -> Self {
        match mode {
            macdraft_app::TagsMode::Packs => Self::Packs,
            macdraft_app::TagsMode::Own => Self::Own,
        }
    }
}

impl From<TagsMode> for macdraft_app::TagsMode {
    fn from(mode: TagsMode) -> Self {
        match mode {
            TagsMode::Packs => Self::Packs,
            TagsMode::Own => Self::Own,
        }
    }
}

/// The tags by which the library filters objects: those of a set and further ones.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagFilter {
    pub set: Option<String>,
    pub tags: Vec<String>,
}

/// A tag with the texture paths of its objects.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagEntry {
    pub name: String,
    pub textures: Vec<String>,
}

/// A set with its tags.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagSetEntry {
    pub name: String,
    pub tags: Vec<String>,
}

/// Tags and sets, by name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TagBookInfo {
    pub tags: Vec<TagEntry>,
    pub sets: Vec<TagSetEntry>,
}

impl From<&macdraft_core::tags::TagBook> for TagBookInfo {
    fn from(book: &macdraft_core::tags::TagBook) -> Self {
        let tags = book.tags.iter().map(|(name, files)| TagEntry {
            name: name.clone(),
            textures: files.iter().cloned().collect(),
        });
        let sets = book.sets.iter().map(|(name, tags)| TagSetEntry {
            name: name.clone(),
            tags: tags.iter().cloned().collect(),
        });
        Self { tags: tags.collect(), sets: sets.collect() }
    }
}

/// A change of the own tags.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TagChange {
    AddTag {
        name: String,
    },
    RemoveTag {
        name: String,
    },
    /// Gives an object the tag or takes it away.
    Tag {
        tag: String,
        texture: String,
        on: bool,
    },
    AddSet {
        name: String,
    },
    RemoveSet {
        name: String,
    },
    /// Puts a tag into a set or takes it out.
    InSet {
        set: String,
        tag: String,
        on: bool,
    },
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum TagsError {
    #[error("{reason}")]
    File { reason: String },
}

/// Why a prefab cannot be made, read or forgotten (REQ-038).
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum PrefabError {
    #[error("there is no folder for prefabs")]
    NoFolder,
    #[error("the name cannot be used")]
    BadName,
    #[error("a prefab of this name exists in the set")]
    Exists,
    #[error("nothing chosen can be part of a prefab")]
    Nothing,
    #[error("{reason}")]
    File { reason: String },
}

impl From<PrefabProblem> for PrefabError {
    fn from(problem: PrefabProblem) -> Self {
        match problem {
            PrefabProblem::NoFolder => Self::NoFolder,
            PrefabProblem::BadName => Self::BadName,
            PrefabProblem::Exists => Self::Exists,
            PrefabProblem::Nothing => Self::Nothing,
            PrefabProblem::File(reason) => Self::File { reason },
        }
    }
}

/// A prefab file, by set and name (REQ-038).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PrefabEntry {
    pub set: String,
    pub name: String,
    pub file: String,
    /// In macDraft's own folder: it can be forgotten.
    pub is_own: bool,
}

/// All prefab files and the folders that cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PrefabShelf {
    pub prefabs: Vec<PrefabEntry>,
    pub problems: Vec<String>,
}

/// What is known of the prefab at the pointer.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PrefabNotes {
    pub elements: u64,
    /// Free-standing doors, which are left out.
    pub doors: u64,
    /// What could not be understood.
    pub issues: Vec<String>,
}

/// Copies a map before it is replaced (REQ-019). Nothing happens if there is no such file yet.
#[uniffi::export]
pub fn back_up_map(file: String) -> Result<(), SaveError> {
    macdraft_app::back_up(Path::new(&file))
        .map_err(|error| SaveError::Backup { reason: error.to_string() })
}

/// What the pointer can grab at a place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Grip {
    Nothing,
    Turn,
    Scale,
    /// A point of a path or wall.
    Point,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ElementKind {
    Objects,
    Paths,
    Walls,
    /// Doors, windows and openings.
    Portals,
    /// Only for finding textures: terrain is painted.
    Terrain,
    Lights,
    /// Written on the map, without texture.
    Texts,
    /// Floors of buildings, by their tileset.
    Buildings,
    /// Caves are painted; their textures are those of the cave of a level.
    Caves,
    /// Water is painted and has no texture (REQ-032).
    Water,
    /// Materials are painted into a layer (REQ-033).
    Materials,
    /// Patterns are drawn as shapes (REQ-034).
    Patterns,
    /// Roofs are drawn along a ridge (REQ-036).
    Roofs,
    /// Prefabs are files of their own (REQ-038).
    Prefabs,
    /// A picture over the map to draw after (REQ-040).
    Trace,
}

/// The picture over the map to draw after (REQ-040).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TraceInfo {
    /// Nothing without a trace image.
    pub file: Option<String>,
    pub scale: f64,
    pub opacity: f64,
    pub visible: bool,
    pub is_loading: bool,
    /// Why the image cannot be shown.
    pub problem: Option<String>,
}

impl From<Kind> for ElementKind {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Objects => Self::Objects,
            Kind::Paths => Self::Paths,
            Kind::Walls => Self::Walls,
            Kind::Portals => Self::Portals,
            Kind::Terrain => Self::Terrain,
            Kind::Lights => Self::Lights,
            Kind::Texts => Self::Texts,
            Kind::Buildings => Self::Buildings,
            Kind::Caves => Self::Caves,
            Kind::Water => Self::Water,
            Kind::Materials => Self::Materials,
            Kind::Patterns => Self::Patterns,
            Kind::Roofs => Self::Roofs,
            Kind::Prefabs => Self::Prefabs,
            Kind::Trace => Self::Trace,
        }
    }
}

/// The names under which the library tool is remembered.
const LIBRARY_TOOLS: [(ElementKind, &str); 15] = [
    (ElementKind::Objects, "objects"),
    (ElementKind::Paths, "paths"),
    (ElementKind::Walls, "walls"),
    (ElementKind::Portals, "portals"),
    (ElementKind::Terrain, "terrain"),
    (ElementKind::Lights, "lights"),
    (ElementKind::Texts, "texts"),
    (ElementKind::Buildings, "buildings"),
    (ElementKind::Caves, "caves"),
    (ElementKind::Water, "water"),
    (ElementKind::Materials, "materials"),
    (ElementKind::Patterns, "patterns"),
    (ElementKind::Roofs, "roofs"),
    (ElementKind::Prefabs, "prefabs"),
    (ElementKind::Trace, "trace"),
];

impl From<ElementKind> for Kind {
    fn from(kind: ElementKind) -> Self {
        match kind {
            ElementKind::Objects => Self::Objects,
            ElementKind::Paths => Self::Paths,
            ElementKind::Walls => Self::Walls,
            ElementKind::Portals => Self::Portals,
            ElementKind::Terrain => Self::Terrain,
            ElementKind::Lights => Self::Lights,
            ElementKind::Texts => Self::Texts,
            ElementKind::Buildings => Self::Buildings,
            ElementKind::Caves => Self::Caves,
            ElementKind::Water => Self::Water,
            ElementKind::Materials => Self::Materials,
            ElementKind::Patterns => Self::Patterns,
            ElementKind::Roofs => Self::Roofs,
            ElementKind::Prefabs => Self::Prefabs,
            ElementKind::Trace => Self::Trace,
        }
    }
}

/// A value of the chosen door (REQ-024).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum PortalChange {
    /// Blocks light.
    Closed { on: bool },
    /// The image looks to the other side.
    Flip { on: bool },
    /// Of openings only.
    Width { cells: f64 },
}

impl From<PortalChange> for PortalProperty {
    fn from(change: PortalChange) -> Self {
        match change {
            PortalChange::Closed { on } => Self::Closed(on),
            PortalChange::Flip { on } => Self::Flip(on),
            PortalChange::Width { cells } => Self::Radius(cells * CELL / 2.0),
        }
    }
}

/// A value of the chosen lights (REQ-027).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum LightChange {
    Range { cells: f64 },
    Intensity { strength: f64 },
    Rotation { degrees: f64 },
}

impl From<LightChange> for Property {
    fn from(change: LightChange) -> Self {
        match change {
            LightChange::Range { cells } => Self::Range(cells),
            LightChange::Intensity { strength } => Self::Intensity(strength),
            LightChange::Rotation { degrees } => Self::Rotation(degrees.to_radians()),
        }
    }
}

/// A value of the chosen patterns (REQ-035).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum PatternChange {
    Outline {
        on: bool,
    },
    /// Of the texture.
    Rotation {
        degrees: f64,
    },
    /// No texture.
    PlainColor,
}

/// How the pointer draws roofs (REQ-036).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RoofDrawing {
    /// A dragged box.
    Box,
    /// The ridge point by point.
    Ridge,
}

impl From<RoofMode> for RoofDrawing {
    fn from(mode: RoofMode) -> Self {
        match mode {
            RoofMode::Box => Self::Box,
            RoofMode::Ridge => Self::Ridge,
        }
    }
}

impl From<RoofDrawing> for RoofMode {
    fn from(drawing: RoofDrawing) -> Self {
        match drawing {
            RoofDrawing::Box => Self::Box,
            RoofDrawing::Ridge => Self::Ridge,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RoofShape {
    Gable,
    Hip,
    Dormer,
}

impl From<RoofType> for RoofShape {
    fn from(kind: RoofType) -> Self {
        match kind {
            RoofType::Gable => Self::Gable,
            RoofType::Hip => Self::Hip,
            RoofType::Dormer => Self::Dormer,
        }
    }
}

impl From<RoofShape> for RoofType {
    fn from(shape: RoofShape) -> Self {
        match shape {
            RoofShape::Gable => Self::Gable,
            RoofShape::Hip => Self::Hip,
            RoofShape::Dormer => Self::Dormer,
        }
    }
}

/// A value of the chosen roofs (REQ-036).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum RoofChange {
    Shape {
        shape: RoofShape,
    },
    /// From the ridge to the eave, in cells.
    Width {
        cells: f64,
    },
}

impl From<RoofChange> for Property {
    fn from(change: RoofChange) -> Self {
        match change {
            RoofChange::Shape { shape } => Self::RoofKind(RoofType::from(shape).into()),
            RoofChange::Width { cells } => Self::RoofWidth(cells * CELL),
        }
    }
}

/// The shading of all roofs of the shown level (REQ-036).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct RoofLook {
    pub shade: bool,
    /// In degrees, −180 to 180.
    pub sun_direction: f64,
    /// 0 to 1.
    pub contrast: f64,
}

impl From<PatternChange> for Property {
    fn from(change: PatternChange) -> Self {
        match change {
            PatternChange::Outline { on } => Self::Outline(on),
            PatternChange::Rotation { degrees } => Self::TextureRotation(degrees),
            PatternChange::PlainColor => Self::PlainColor,
        }
    }
}

/// A value of the chosen texts (REQ-028).
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum TextChange {
    /// A single line.
    Content {
        line: String,
    },
    Font {
        name: String,
    },
    Size {
        points: i32,
    },
    NoBox,
    /// Colours as AARRGGBB.
    Box {
        rounded: bool,
        width: i32,
        background: u32,
        border: u32,
    },
}

impl From<TextChange> for Property {
    fn from(change: TextChange) -> Self {
        match change {
            TextChange::Content { line } => Self::Content(line),
            TextChange::Font { name } => Self::Font(name),
            TextChange::Size { points } => Self::FontSize(points),
            TextChange::NoBox => Self::TextBox(None),
            TextChange::Box { rounded, width, background, border } => {
                Self::TextBox(Some(text_box(rounded, width, background, border)))
            }
        }
    }
}

fn text_box(rounded: bool, width: i32, background: u32, border: u32) -> TextBox {
    TextBox {
        shape: if rounded { BoxShape::Rounded } else { BoxShape::Square },
        border_width: f64::from(width),
        background: color_of(background),
        border: color_of(border),
    }
}

/// Where the window shows the field for typing a text, in pixels of the window.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TypingField {
    /// Upper left corner.
    pub x: f64,
    pub y: f64,
    /// Height of the font.
    pub size: f64,
    pub content: String,
    pub font: String,
}

/// An installed font that macDraft can draw.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FontFace {
    pub family: String,
    pub style: String,
    /// As maps name it: the family, followed by the style unless that is "Regular".
    pub name: String,
    /// The name by which macOS knows it.
    pub post_script: String,
}

/// Fonts to choose from: those of the map, then those installed, by family.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FontNames {
    pub of_map: Vec<String>,
    pub installed: Vec<FontFace>,
}

/// The chosen door, window or opening.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChosenPortal {
    /// Nothing for an opening.
    pub texture: Option<String>,
    pub closed: bool,
    pub flip: bool,
    /// Of the opening, in cells.
    pub width: f64,
}

/// The texture that stands for an opening without an image.
#[uniffi::export]
pub fn opening_texture() -> String {
    NO_TEXTURE.to_owned()
}

/// How the pointer draws floors (REQ-029).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum FloorShape {
    Rectangle,
    Ellipse,
    Polygon,
}

impl From<BuildingShape> for FloorShape {
    fn from(shape: BuildingShape) -> Self {
        match shape {
            BuildingShape::Rectangle => Self::Rectangle,
            BuildingShape::Ellipse => Self::Ellipse,
            BuildingShape::Polygon => Self::Polygon,
        }
    }
}

/// How the pointer draws patterns (REQ-034).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum PatternForm {
    Rectangle,
    Ellipse,
    Polygon,
}

impl From<PatternShape> for PatternForm {
    fn from(shape: PatternShape) -> Self {
        match shape {
            PatternShape::Rectangle => Self::Rectangle,
            PatternShape::Ellipse => Self::Ellipse,
            PatternShape::Polygon => Self::Polygon,
        }
    }
}

impl From<PatternForm> for PatternShape {
    fn from(form: PatternForm) -> Self {
        match form {
            PatternForm::Rectangle => Self::Rectangle,
            PatternForm::Ellipse => Self::Ellipse,
            PatternForm::Polygon => Self::Polygon,
        }
    }
}

/// How the pointer paints water (REQ-032).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum WaterForm {
    Brush,
    Rectangle,
    Ellipse,
    Polygon,
}

impl From<WaterShape> for WaterForm {
    fn from(shape: WaterShape) -> Self {
        match shape {
            WaterShape::Brush => Self::Brush,
            WaterShape::Rectangle => Self::Rectangle,
            WaterShape::Ellipse => Self::Ellipse,
            WaterShape::Polygon => Self::Polygon,
        }
    }
}

impl From<WaterForm> for WaterShape {
    fn from(form: WaterForm) -> Self {
        match form {
            WaterForm::Brush => Self::Brush,
            WaterForm::Rectangle => Self::Rectangle,
            WaterForm::Ellipse => Self::Ellipse,
            WaterForm::Polygon => Self::Polygon,
        }
    }
}

impl From<FloorShape> for BuildingShape {
    fn from(shape: FloorShape) -> Self {
        match shape {
            FloorShape::Rectangle => Self::Rectangle,
            FloorShape::Ellipse => Self::Ellipse,
            FloorShape::Polygon => Self::Polygon,
        }
    }
}

/// Size of a shape in cells.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct CellSize {
    pub columns: f64,
    pub rows: f64,
}

/// Corners of walls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum WallJoint {
    Sharp,
    Bevel,
    Round,
}

impl From<Joint> for WallJoint {
    fn from(joint: Joint) -> Self {
        match joint {
            Joint::Sharp => Self::Sharp,
            Joint::Bevel => Self::Bevel,
            Joint::Round => Self::Round,
        }
    }
}

impl From<WallJoint> for Joint {
    fn from(joint: WallJoint) -> Self {
        match joint {
            WallJoint::Sharp => Self::Sharp,
            WallJoint::Bevel => Self::Bevel,
            WallJoint::Round => Self::Round,
        }
    }
}

/// A value of paths or walls (REQ-022).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum LineProperty {
    Width { cells: f64 },
    Smoothness { share: f64 },
    FadeIn { on: bool },
    FadeOut { on: bool },
    Grow { on: bool },
    Shrink { on: bool },
    Closed { on: bool },
    Joint { joint: WallJoint },
}

impl From<LineProperty> for Property {
    fn from(property: LineProperty) -> Self {
        match property {
            LineProperty::Width { cells } => Self::Width(cells * CELL),
            LineProperty::Smoothness { share } => Self::Smoothness(share),
            LineProperty::FadeIn { on } => Self::FadeIn(on),
            LineProperty::FadeOut { on } => Self::FadeOut(on),
            LineProperty::Grow { on } => Self::Grow(on),
            LineProperty::Shrink { on } => Self::Shrink(on),
            LineProperty::Closed { on } => Self::Closed(on),
            LineProperty::Joint { joint } => Self::Joint(joint.into()),
        }
    }
}

/// The chosen elements. Values that differ between them are missing. Position, rotation and scale
/// are only known for a single object; the position also for a single light or text, position
/// and rotation for a single pattern.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChosenElements {
    /// Of every kind.
    pub count: u64,
    pub paths: u64,
    pub walls: u64,
    pub lights: u64,
    /// Walls of buildings, whose shape cannot be changed.
    pub fixed: u64,
    /// The points of the chosen path or wall can be changed.
    pub shows_points: bool,
    pub texture: Option<String>,
    /// In cells.
    pub column: Option<f64>,
    pub row: Option<f64>,
    /// In degrees.
    pub rotation: Option<f64>,
    pub scale: Option<f64>,
    pub layer: Option<i32>,
    pub shadow: Option<bool>,
    /// Of those that can have a colour, as AARRGGBB.
    pub color: Option<u32>,
    pub is_colorable: bool,
    /// Of paths, in cells.
    pub width: Option<f64>,
    /// From 0 to 1.
    pub smoothness: Option<f64>,
    pub fade_in: Option<bool>,
    pub fade_out: Option<bool>,
    pub grow: Option<bool>,
    pub shrink: Option<bool>,
    /// Of paths and walls.
    pub closed: Option<bool>,
    /// Of walls.
    pub joint: Option<WallJoint>,
    /// Of lights, in cells.
    pub range: Option<f64>,
    pub intensity: Option<f64>,
    /// Of lights, in degrees.
    pub light_rotation: Option<f64>,
    pub texts: u64,
    /// Of texts.
    pub content: Option<String>,
    pub font: Option<String>,
    pub font_size: Option<i32>,
    /// Whether all texts have a box, or none.
    pub has_box: Option<bool>,
    /// Of the box, if all texts have the same.
    pub box_rounded: Option<bool>,
    pub box_width: Option<i32>,
    /// As AARRGGBB.
    pub box_background: Option<u32>,
    pub box_border: Option<u32>,
    pub patterns: u64,
    /// Of patterns: whether they have a plain colour instead of a texture, the outline, and the
    /// rotation of the texture in degrees.
    pub plain: Option<bool>,
    pub outline: Option<bool>,
    pub texture_rotation: Option<f64>,
    pub roofs: u64,
    pub roof_shape: Option<RoofShape>,
    /// In cells.
    pub roof_width: Option<f64>,
    /// Whether one of them belongs to a group, as those of a placed prefab (REQ-038).
    pub grouped: bool,
    /// The chosen door, if it is chosen. Nothing else is chosen then.
    pub portal: Option<ChosenPortal>,
}

/// Where to look for textures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ObjectScope {
    All,
    /// Those of the map, frequent ones first.
    Map,
    /// Those placed last on any map.
    Recent,
    Favorites,
}

/// What new objects, paths and walls look like.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Brush {
    /// Nothing while nothing is being placed.
    pub texture: Option<String>,
    /// Depends on the texture.
    pub kind: ElementKind,
    /// Whether the texture takes on the colour.
    pub is_colorable: bool,
    /// In degrees.
    pub rotation: f64,
    pub scale: f64,
    pub mirror: bool,
    /// Of objects and paths.
    pub layer: i32,
    pub shadow: bool,
    /// As AARRGGBB.
    pub color: u32,
    /// Of paths, in cells.
    pub width: f64,
    /// From 0 to 1.
    pub smoothness: f64,
    pub fade_in: bool,
    pub fade_out: bool,
    pub grow: bool,
    pub shrink: bool,
    pub joint: WallJoint,
    pub wall_shadow: bool,
    pub wall_color: u32,
    /// New doors block light.
    pub portal_closed: bool,
    /// The image of new doors looks to the other side.
    pub portal_flip: bool,
    /// Of new openings, in cells.
    pub opening_width: f64,
    /// Across, in cells.
    pub terrain_size: f64,
    /// Share of the way to the slot per second, in the middle of the brush.
    pub terrain_strength: f64,
    /// Of new lights, in cells.
    pub light_range: f64,
    pub light_intensity: f64,
    /// As AARRGGBB.
    pub light_color: u32,
    pub light_shadows: bool,
    /// Of new texts. Colours as AARRGGBB.
    pub text_font: String,
    pub text_size: i32,
    pub text_color: u32,
    pub text_box: bool,
    pub text_box_rounded: bool,
    pub text_box_width: i32,
    pub text_background: u32,
    pub text_border: u32,
    pub floor_shape: FloorShape,
    pub floor_color: u32,
    /// Nothing for floors without walls.
    pub floor_wall: Option<String>,
    pub floor_wall_color: u32,
    pub floor_bevel: bool,
    /// 0 to 4.
    pub cave_size: u32,
    /// Blasts cave walls open instead of digging.
    pub cave_blast: bool,
    /// Marks the areas of caves that are blasted open.
    pub cave_shows_blasted: bool,
    pub water_form: WaterForm,
    /// 0 to 4.
    pub water_size: u32,
    pub water_deep_color: u32,
    pub water_shallow_color: u32,
    /// Width of the shore in cells.
    pub water_blend_distance: f64,
    /// 0 to 4.
    pub material_size: u32,
    pub material_layer: i32,
    /// For materials the layer does not have yet.
    pub material_smooth: bool,
    pub pattern_form: PatternForm,
    /// Nothing for a plain colour. Changed with `set_pattern_texture`.
    pub pattern_texture: Option<String>,
    pub pattern_color: u32,
    /// Of the texture, in degrees.
    pub pattern_rotation: f64,
    pub pattern_outline: bool,
    pub pattern_layer: i32,
    pub roof_drawing: RoofDrawing,
    /// New roofs go below the others.
    pub roof_under: bool,
    pub roof_shape: RoofShape,
    /// In cells, for ridges drawn point by point.
    pub roof_width: f64,
    /// The style of new roofs. Changed with `set_roof_texture`.
    pub roof_texture: Option<String>,
    /// Whether the library scatters objects (REQ-037). Changed with `set_scattering`.
    pub scattering: bool,
    /// The objects to scatter. Changed with `choose_scattered`.
    pub scatter_textures: Vec<String>,
    /// From and to, in degrees.
    pub scatter_rotation_from: f64,
    pub scatter_rotation_to: f64,
    pub scatter_scale_from: f64,
    pub scatter_scale_to: f64,
    /// In cells.
    pub scatter_spread: f64,
    /// As AARRGGBB; none keeps the colour of the brush.
    pub scatter_colors: Vec<u32>,
    pub scatter_under: bool,
}

/// The water of the shown level (REQ-032).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WaterLook {
    pub disable_border: bool,
}

/// The cave of the shown level (REQ-031).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CaveLook {
    pub texture: Option<String>,
    pub ground_color: u32,
    pub wall_color: u32,
}

/// What is shown next to a map (REQ-014).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Sidebar {
    Library,
    Selection,
    None,
}

impl From<macdraft_app::Sidebar> for Sidebar {
    fn from(sidebar: macdraft_app::Sidebar) -> Self {
        match sidebar {
            macdraft_app::Sidebar::Library => Self::Library,
            macdraft_app::Sidebar::Selection => Self::Selection,
            macdraft_app::Sidebar::None => Self::None,
        }
    }
}

impl From<Sidebar> for macdraft_app::Sidebar {
    fn from(sidebar: Sidebar) -> Self {
        match sidebar {
            Sidebar::Library => Self::Library,
            Sidebar::Selection => Self::Selection,
            Sidebar::None => Self::None,
        }
    }
}

/// What can be switched for the terrain of a level (REQ-025).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum TerrainSwitch {
    /// Eight instead of four slots.
    Eight,
    /// Linear instead of height blend.
    Smooth,
    Visible,
}

impl From<TerrainSwitch> for macdraft_core::edit::TerrainSwitch {
    fn from(switch: TerrainSwitch) -> Self {
        match switch {
            TerrainSwitch::Eight => Self::Eight,
            TerrainSwitch::Smooth => Self::Smooth,
            TerrainSwitch::Visible => Self::Visible,
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TerrainSlot {
    pub texture: Option<String>,
    /// Has weight somewhere.
    pub used: bool,
}

/// The terrain of the shown level.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TerrainInfo {
    /// Four or eight.
    pub slots: Vec<TerrainSlot>,
    pub smooth: bool,
    /// Width of the transition without smooth blending, 0.01 to 0.5.
    pub transition: f32,
    pub visible: bool,
    /// The weights can be read. Otherwise only filling helps.
    pub is_readable: bool,
    /// The slot being painted.
    pub painting: Option<u32>,
    /// Every brush holds a texture that is painted somewhere.
    pub is_full: bool,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ObjectTag {
    pub name: String,
    pub count: u64,
}

fn changed_levels(
    result: Result<(String, u32), macdraft_core::map::LevelError>,
) -> Result<ChangedLevels, LevelChangeError> {
    let failed = |reason: String| LevelChangeError::Failed { reason };
    let (text, level) = result.map_err(|error| failed(error.to_string()))?;
    let map = MapFile::from_bytes(text.as_bytes()).map_err(|error| failed(error.to_string()))?;
    Ok(ChangedLevels { content: Arc::new(MapContent { map: Arc::new(map) }), level })
}

fn number_of(color: Color) -> u32 {
    u32::from_be_bytes([color.a, color.r, color.g, color.b])
}

fn color_of(number: u32) -> Color {
    let [a, r, g, b] = number.to_be_bytes();
    Color { a, r, g, b }
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct LayerName {
    pub number: i32,
    /// Empty if the map has no name for it.
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct PackStatus {
    pub is_scanning: bool,
    pub packs: u64,
    pub problems: Vec<String>,
}

#[derive(uniffi::Record)]
pub struct PackInfo {
    pub file: String,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub size: u64,
    pub textures: u64,
    pub allows_third_party: Option<bool>,
    pub is_conflict: bool,
    pub is_preferred: bool,
    pub problems: Vec<String>,
}

/// Why textures are missing.
#[derive(uniffi::Enum)]
pub enum MissingOrigin {
    MissingPack { name: String, version: String },
    IncompletePack { name: String, version: String },
    BuiltIn,
    Unknown,
}

#[derive(uniffi::Record)]
pub struct MissingPlace {
    pub level: u32,
    /// In map units. Some elements have no single position.
    pub position: Option<MapPosition>,
}

#[derive(uniffi::Record)]
pub struct MissingTexture {
    pub path: String,
    /// Another texture can be chosen. Not for those that only belong to another one.
    pub is_replaceable: bool,
    pub places: Vec<MissingPlace>,
}

/// A missing texture and the one that is drawn instead.
#[derive(uniffi::Record)]
pub struct ReplacedTexture {
    pub path: String,
    pub chosen: String,
    pub places: Vec<MissingPlace>,
}

#[derive(uniffi::Record)]
pub struct TextureChoice {
    pub path: String,
    /// Name of the pack.
    pub pack: String,
}

#[derive(uniffi::Record)]
pub struct ChoicePack {
    pub id: String,
    pub name: String,
}

/// Textures that fit a missing one, the most similar first. There may be very many, so they are
/// handed out in parts.
#[derive(uniffi::Object)]
pub struct TextureChoices(Choices);

#[uniffi::export]
impl TextureChoices {
    pub fn count(&self) -> u64 {
        self.0.textures.len() as u64
    }

    /// Number of favourites and the like that no pack contains at the moment.
    pub fn unavailable(&self) -> u64 {
        self.0.unavailable as u64
    }

    /// At most `count` textures from a position on.
    pub fn part(&self, start: u64, count: u64) -> Vec<TextureChoice> {
        let number = |value: u64| usize::try_from(value).unwrap_or(usize::MAX);
        let part = self.0.textures.iter().skip(number(start)).take(number(count));
        let choice = |choice: &macdraft_core::replace::Choice| TextureChoice {
            path: choice.texture.path().to_owned(),
            pack: choice.pack.to_string(),
        };
        part.map(choice).collect()
    }

    /// All packs with fitting textures, whatever the search is.
    pub fn packs(&self) -> Vec<ChoicePack> {
        let pack =
            |(id, name): &(String, String)| ChoicePack { id: id.clone(), name: name.clone() };
        self.0.packs.iter().map(pack).collect()
    }
}

fn missing_place(place: &Place) -> MissingPlace {
    MissingPlace {
        level: place.level,
        position: place.position.map(|p| MapPosition { x: p.x, y: p.y }),
    }
}

#[derive(uniffi::Record)]
pub struct MissingGroup {
    pub origin: MissingOrigin,
    pub textures: Vec<MissingTexture>,
}

#[derive(uniffi::Record)]
pub struct MapPosition {
    pub x: f64,
    pub y: f64,
}

#[derive(uniffi::Enum)]
pub enum ImageFormat {
    Png,
    /// Without a quality from 1 to 100 nothing is lost.
    Webp {
        quality: Option<u8>,
    },
    /// Quality from 1 to 100 (REQ-043).
    Jpeg {
        quality: u8,
    },
}

/// Part of a map in cells.
#[derive(Clone, Copy, PartialEq, Debug, uniffi::Record)]
pub struct MapArea {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl From<Area> for MapArea {
    fn from(Area { x, y, width, height }: Area) -> Self {
        Self { x, y, width, height }
    }
}

impl From<MapArea> for Area {
    fn from(MapArea { x, y, width, height }: MapArea) -> Self {
        Self { x, y, width, height }
    }
}

/// A level and where its image goes.
#[derive(uniffi::Record)]
pub struct LevelFile {
    pub level: u32,
    /// The level that is visible below it.
    pub below: Option<u32>,
    pub file: String,
}

/// A folder with packs. Only the app knows what the bookmark means.
#[derive(Clone, PartialEq, Debug, uniffi::Record)]
pub struct PackFolder {
    pub path: String,
    pub bookmark: Option<String>,
}

/// What the export dialog starts with.
#[derive(Clone, PartialEq, Debug, uniffi::Record)]
pub struct ExportDefaults {
    /// `png`, `jpeg` or `webp`.
    pub format: String,
    pub ppi: u32,
    pub quality: u8,
    pub lossless: bool,
    /// Universal VTT files instead of images (REQ-042).
    pub universal_vtt: bool,
}

/// A size for new maps under a name of the user.
#[derive(Clone, PartialEq, Debug, uniffi::Record)]
pub struct SizeTemplate {
    pub name: String,
    pub width: u32,
    pub height: u32,
}

/// What a new map gets (REQ-026), and what the dialog starts with next time.
#[derive(Clone, PartialEq, Debug, uniffi::Record)]
pub struct NewMapChoice {
    /// 1 to 500 cells.
    pub width: u32,
    pub height: u32,
    pub wall_shadow: bool,
    pub object_shadow: bool,
    pub building_wear: bool,
    /// Covers the map in brush 1.
    pub terrain: Option<String>,
    pub templates: Vec<SizeTemplate>,
    /// Opens the map wizard for the new map (REQ-044).
    pub map_wizard: bool,
}

/// Local time when a map is created.
#[derive(Clone, Copy, PartialEq, Eq, Debug, uniffi::Record)]
pub struct CreationDate {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 is Sunday.
    pub weekday: u32,
    pub dst: bool,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// How fast a window is. Times are in milliseconds.
#[derive(uniffi::Record)]
pub struct Performance {
    /// Until the first complete picture.
    pub opening: Option<f64>,
    /// Number of pictures in the last two seconds.
    pub pictures: u32,
    pub mean: f64,
    pub longest: f64,
}

#[derive(uniffi::Record)]
pub struct ExportSettings {
    pub composition: Composition,
    pub grid: bool,
    pub format: ImageFormat,
    pub ppi: u32,
    pub area: MapArea,
    /// Universal VTT files with the image inside (REQ-042).
    pub universal_vtt: bool,
}

#[derive(uniffi::Enum)]
pub enum ExportCheck {
    Possible {
        width: u32,
        height: u32,
    },
    /// `highest` is the largest possible PPI.
    TooLargeForWebp {
        highest: u32,
    },
    /// `highest` is the largest possible PPI.
    TooLargeForJpeg {
        highest: u32,
    },
    TooLarge,
    InvalidArea,
}

#[derive(uniffi::Enum)]
pub enum ExportProgress {
    Running { done: u32, total: u32 },
    Finished,
    Cancelled,
    Failed { reason: String },
}

#[derive(uniffi::Record)]
pub struct LevelName {
    pub index: u32,
    pub label: String,
}

#[derive(uniffi::Record)]
pub struct MapInfo {
    pub width: u32,
    pub height: u32,
    pub levels: Vec<LevelName>,
    pub is_old_format: bool,
    pub issues: u64,
}

#[derive(uniffi::Enum)]
pub enum SessionPhase {
    WaitingForPacks,
    Preparing,
    Ready,
    Failed { reason: String },
}

#[derive(uniffi::Record)]
pub struct ElementCount {
    pub kind: String,
    pub count: u64,
}

#[derive(uniffi::Record)]
pub struct SessionStatus {
    pub phase: SessionPhase,
    /// Grows when `missing` may have changed.
    pub revision: u64,
    /// Grows when `chosen` may have changed.
    pub selection: u64,
    /// Grows when `trace` may have changed.
    pub trace: u64,
    pub level: Option<u32>,
    /// The level that is visible below it.
    pub below: Option<u32>,
    pub composition: Composition,
    pub grid: bool,
    /// Screen pixels per map unit, 1 is the actual size.
    pub scale: f64,
    pub is_loading: bool,
    pub missing: Vec<String>,
    pub failed: Vec<String>,
    pub not_drawn: Vec<ElementCount>,
    /// Names of fonts that are replaced by another one.
    pub missing_fonts: Vec<String>,
}

/// Changes the colours of the whole picture.
#[derive(Clone, Copy, uniffi::Enum)]
pub enum ColorFilter {
    None,
    Printer,
    Sepia,
}

/// How two levels are put together. The numbers are shares from 0 to 1.
#[derive(Clone, Copy, uniffi::Record)]
pub struct Composition {
    /// Of the level below.
    pub brightness: f64,
    /// Of the level below.
    pub blur: f64,
    /// Of the current level.
    pub opacity: f64,
    pub filter: ColorFilter,
    /// Whether the current level is lit.
    pub light: bool,
    /// Whether the level below is lit.
    pub light_below: bool,
}

impl From<Composition> for macdraft_render::Composition {
    fn from(composition: Composition) -> Self {
        let Composition { brightness, blur, opacity, filter, light, light_below } = composition;
        let filter = match filter {
            ColorFilter::None => Filter::None,
            ColorFilter::Printer => Filter::Printer,
            ColorFilter::Sepia => Filter::Sepia,
        };
        Self { brightness, blur, opacity, filter, light, light_below }
    }
}

impl From<macdraft_render::Composition> for Composition {
    fn from(composition: macdraft_render::Composition) -> Self {
        let macdraft_render::Composition { brightness, blur, opacity, filter, light, light_below } =
            composition;
        let filter = match filter {
            Filter::None => ColorFilter::None,
            Filter::Printer => ColorFilter::Printer,
            Filter::Sepia => ColorFilter::Sepia,
        };
        Self { brightness, blur, opacity, filter, light, light_below }
    }
}

/// A position in cells.
#[derive(uniffi::Record)]
pub struct CellPosition {
    pub column: f64,
    pub row: f64,
}

/// The folder of the settings, if the system knows a home folder.
#[uniffi::export]
pub fn settings_folder() -> Option<String> {
    Some(Settings::default_folder()?.to_string_lossy().into_owned())
}

/// Different names for the images of several levels.
#[uniffi::export]
pub fn export_file_names(map: String, levels: Vec<String>, extension: String) -> Vec<String> {
    macdraft_app::file_names(&map, &levels, &extension)
}

/// What all windows share.
#[derive(uniffi::Object)]
pub struct Core {
    workspace: Workspace,
}

#[uniffi::export]
impl Core {
    /// `physical_memory` is the memory of the computer in bytes. Without a folder the settings
    /// last until the app quits.
    #[uniffi::constructor]
    pub fn new(
        physical_memory: u64,
        settings_folder: Option<String>,
        observer: Arc<dyn ChangeObserver>,
    ) -> Arc<Self> {
        let settings = Settings::open(settings_folder.map(PathBuf::from));
        let workspace = Workspace::new(physical_memory, settings, move || observer.changed());
        Arc::new(Self { workspace })
    }

    /// There were no settings when the app started.
    pub fn has_new_settings(&self) -> bool {
        self.workspace.settings().is_new()
    }

    /// Files with settings that cannot be read or written.
    pub fn settings_problems(&self) -> Vec<String> {
        self.workspace.settings().problems()
    }

    /// Writes changed settings now. Otherwise this happens a moment after a change.
    pub fn save_settings(&self) {
        self.workspace.settings().save();
    }

    /// Folders with prefabs besides that of macDraft (REQ-038).
    pub fn prefab_folders(&self) -> Vec<PackFolder> {
        let folders = self.workspace.settings().prefab_folders().into_iter();
        folders.map(|f| PackFolder { path: f.path, bookmark: f.bookmark }).collect()
    }

    pub fn set_prefab_folders(&self, folders: Vec<PackFolder>) {
        let folders = folders.into_iter();
        let folder =
            |f: PackFolder| macdraft_app::PackFolder { path: f.path, bookmark: f.bookmark };
        self.workspace.settings().set_prefab_folders(folders.map(folder).collect());
    }

    /// The prefabs of macDraft's folder and of the further folders, by set and name.
    pub fn prefabs(&self) -> PrefabShelf {
        let shelf = self.workspace.prefabs();
        let prefabs = shelf.prefabs.into_iter().map(|entry| PrefabEntry {
            set: entry.set,
            name: entry.name,
            file: entry.file.to_string_lossy().into_owned(),
            is_own: entry.is_own,
        });
        PrefabShelf { prefabs: prefabs.collect(), problems: shelf.problems }
    }

    /// Deletes a prefab of macDraft's own folder.
    pub fn forget_prefab(&self, file: String) -> Result<(), PrefabError> {
        Ok(self.workspace.forget_prefab(Path::new(&file))?)
    }

    pub fn pack_folders(&self) -> Vec<PackFolder> {
        let folders = self.workspace.settings().pack_folders().into_iter();
        folders.map(|f| PackFolder { path: f.path, bookmark: f.bookmark }).collect()
    }

    pub fn set_pack_folders(&self, folders: Vec<PackFolder>) {
        let folders = folders.into_iter();
        let folder =
            |f: PackFolder| macdraft_app::PackFolder { path: f.path, bookmark: f.bookmark };
        self.workspace.settings().set_pack_folders(folders.map(folder).collect());
    }

    /// Pack id to the file that the user has chosen for it.
    pub fn preferred_packs(&self) -> HashMap<String, String> {
        self.workspace.settings().preferred_packs().into_iter().collect()
    }

    pub fn set_preferred_packs(&self, preferred: HashMap<String, String>) {
        self.workspace.settings().set_preferred_packs(preferred.into_iter().collect());
    }

    pub fn export_defaults(&self) -> ExportDefaults {
        let macdraft_app::ExportDefaults { format, ppi, quality, lossless, universal_vtt } =
            self.workspace.settings().export();
        ExportDefaults { format, ppi, quality, lossless, universal_vtt }
    }

    /// Terrain textures of the packs, for a new map. Takes a moment with many packs.
    pub fn terrain_textures(&self, search: String, pack: Option<String>) -> Arc<TextureChoices> {
        let Some(library) = self.workspace.library() else {
            return Arc::new(TextureChoices(Default::default()));
        };
        let query = macdraft_core::browse::Query { search, pack, ..Default::default() };
        let found = macdraft_core::browse::textures(
            &library,
            macdraft_core::pack::Category::Terrain,
            &query,
        );
        Arc::new(TextureChoices(found))
    }

    /// What a folder holds for a new pack (REQ-045).
    pub fn scan_pack(&self, folder: String) -> Result<PackScan, PackBuildError> {
        let source = macdraft_core::pack::PackSource::scan(Path::new(&folder))
            .map_err(|error| PackBuildError::Failed { reason: error.to_string() })?;
        Ok(PackScan {
            has_id: source.id.is_some(),
            file_count: source.files.len() as u64,
            size: source.size(),
            notes: source.notes.clone(),
            form: source.form.into(),
        })
    }

    /// Builds a pack in the background; `target` is replaced. The observer hears of progress.
    pub fn build_pack(
        &self,
        folder: String,
        form: PackForm,
        thumbnails: bool,
        target: String,
        observer: Arc<dyn ChangeObserver>,
    ) -> Arc<PackBuilding> {
        let request = macdraft_app::PackBuild {
            folder: folder.into(),
            form: form.into(),
            thumbnails,
            target: target.into(),
        };
        let job =
            macdraft_app::PackJob::start(&self.workspace, request, move || observer.changed());
        Arc::new(PackBuilding { job })
    }

    pub fn pack_build_defaults(&self) -> PackBuildDefaults {
        let defaults = self.workspace.settings().pack_build();
        PackBuildDefaults {
            folder: defaults.folder.map(|f| PackFolder { path: f.path, bookmark: f.bookmark }),
            author: defaults.author,
            thumbnails: defaults.thumbnails,
        }
    }

    pub fn set_pack_build_defaults(&self, defaults: PackBuildDefaults) {
        self.workspace.settings().set_pack_build(macdraft_app::PackBuildDefaults {
            folder: defaults
                .folder
                .map(|f| macdraft_app::PackFolder { path: f.path, bookmark: f.bookmark }),
            author: defaults.author,
            thumbnails: defaults.thumbnails,
        });
    }

    /// The last choice for a new map.
    pub fn new_map_defaults(&self) -> NewMapChoice {
        let defaults = self.workspace.settings().new_map();
        let templates = defaults.templates.into_iter();
        NewMapChoice {
            width: defaults.width,
            height: defaults.height,
            wall_shadow: defaults.wall_shadow,
            object_shadow: defaults.object_shadow,
            building_wear: defaults.building_wear,
            terrain: defaults.terrain.map(|t| t.path().to_owned()),
            templates: templates
                .map(|t| SizeTemplate { name: t.name, width: t.width, height: t.height })
                .collect(),
            map_wizard: defaults.map_wizard,
        }
    }

    pub fn set_new_map_defaults(&self, choice: NewMapChoice) {
        let templates = choice.templates.into_iter();
        let defaults = macdraft_app::NewMapDefaults {
            width: choice.width,
            height: choice.height,
            wall_shadow: choice.wall_shadow,
            object_shadow: choice.object_shadow,
            building_wear: choice.building_wear,
            terrain: choice.terrain.map(TextureRef::new),
            templates: templates
                .map(|t| macdraft_app::SizeTemplate {
                    name: t.name,
                    width: t.width,
                    height: t.height,
                })
                .collect(),
            map_wizard: choice.map_wizard,
        };
        self.workspace.settings().set_new_map(defaults);
    }

    pub fn set_export_defaults(&self, defaults: ExportDefaults) {
        let ExportDefaults { format, ppi, quality, lossless, universal_vtt } = defaults;
        let defaults =
            macdraft_app::ExportDefaults { format, ppi, quality, lossless, universal_vtt };
        self.workspace.settings().set_export(defaults);
    }

    /// Searches the folders in the background. `preferred` are files that are used first for their
    /// pack id.
    pub fn set_packs(&self, folders: Vec<String>, preferred: Vec<String>) {
        let paths = |list: Vec<String>| list.into_iter().map(PathBuf::from).collect();
        self.workspace.set_packs(paths(folders), paths(preferred));
    }

    pub fn packs(&self) -> Vec<PackInfo> {
        let packs = self.workspace.packs();
        let info = |pack: &macdraft_app::PackInfo| PackInfo {
            file: pack.file.to_string_lossy().into_owned(),
            id: pack.id.clone(),
            name: pack.name.clone(),
            author: pack.author.clone(),
            version: pack.version.clone(),
            size: pack.size,
            textures: pack.textures as u64,
            allows_third_party: pack.allows_third_party,
            is_conflict: pack.is_conflict,
            is_preferred: pack.is_preferred,
            problems: pack.problems.clone(),
        };
        packs.iter().map(info).collect()
    }

    /// The preview of a pack as a PNG file. Reads from disk.
    pub fn preview(&self, file: String) -> Option<Vec<u8>> {
        self.workspace.preview(Path::new(&file))
    }

    /// A small picture of a texture as a PNG file. Reads from disk.
    pub fn texture_preview(&self, path: String) -> Option<Vec<u8>> {
        let file = self.workspace.texture_preview(&TextureRef::new(path))?;
        Some(file.to_vec())
    }

    /// Tags of objects of the book the library uses, optionally of one pack only. Takes a moment
    /// with many packs.
    pub fn object_tags(&self, pack: Option<String>) -> Vec<ObjectTag> {
        let tags = self.workspace.tag_counts(pack.as_deref()).into_iter();
        tags.map(|(name, count)| ObjectTag { name, count: count as u64 }).collect()
    }

    /// The book the library uses: the own tags or those of the packs (REQ-039).
    pub fn tag_book(&self) -> TagBookInfo {
        TagBookInfo::from(&*self.workspace.tag_book())
    }

    /// The own tags, if there are any yet.
    pub fn own_tags(&self) -> Option<TagBookInfo> {
        self.workspace.own_tags().map(|book| TagBookInfo::from(&*book))
    }

    pub fn tags_mode(&self) -> TagsMode {
        self.workspace.settings().tags_mode().into()
    }

    pub fn set_tags_mode(&self, mode: TagsMode) {
        self.workspace.settings().set_tags_mode(mode.into());
    }

    /// The filter of the library, kept in the settings.
    pub fn tag_filter(&self) -> TagFilter {
        let filter = self.workspace.settings().tag_filter();
        TagFilter { set: filter.set, tags: filter.tags }
    }

    pub fn set_tag_filter(&self, filter: TagFilter) {
        let filter = macdraft_app::TagFilter { set: filter.set, tags: filter.tags };
        self.workspace.settings().set_tag_filter(filter);
    }

    /// What could not be read or written of the own tags.
    pub fn tag_problems(&self) -> Vec<String> {
        self.workspace.tag_problems()
    }

    /// Changes the own tags and writes them. Returns whether they have changed.
    pub fn change_own_tags(&self, change: TagChange) -> Result<bool, TagsError> {
        let changed = self.workspace.change_own_tags(|book| match &change {
            TagChange::AddTag { name } => book.add_tag(name),
            TagChange::RemoveTag { name } => book.remove_tag(name),
            TagChange::Tag { tag, texture, on } => book.set_tagged(tag, texture, *on),
            TagChange::AddSet { name } => book.add_set(name),
            TagChange::RemoveSet { name } => book.remove_set(name),
            TagChange::InSet { set, tag, on } => book.set_in_set(set, tag, *on),
        });
        changed.map_err(|reason| TagsError::File { reason })
    }

    /// All objects of the packs that fit a search, for giving them tags.
    pub fn objects(&self, search: String, pack: Option<String>) -> Arc<TextureChoices> {
        Arc::new(TextureChoices(self.workspace.objects(&search, pack.as_deref())))
    }

    /// Makes the tags of the packs the own ones.
    pub fn copy_pack_tags(&self) -> Result<(), TagsError> {
        self.workspace.copy_pack_tags().map_err(|reason| TagsError::File { reason })
    }

    /// Makes the tags of a file the own ones. Returns what could not be used.
    pub fn import_tags(&self, file: String) -> Result<Vec<String>, TagsError> {
        let imported = self.workspace.import_tags(Path::new(&file));
        imported.map_err(|reason| TagsError::File { reason })
    }

    /// Writes the own tags into a file.
    pub fn export_tags(&self, file: String) -> Result<(), TagsError> {
        self.workspace.export_tags(Path::new(&file)).map_err(|reason| TagsError::File { reason })
    }

    pub fn favorite_objects(&self) -> Vec<String> {
        let favorites = self.workspace.settings().favorite_objects();
        favorites.iter().map(|texture| texture.path().to_owned()).collect()
    }

    pub fn set_favorite_object(&self, path: String, is_favorite: bool) {
        self.workspace.settings().set_favorite_object(TextureRef::new(path), is_favorite);
    }

    /// Whether objects snap to the grid (REQ-021).
    pub fn snaps(&self) -> bool {
        self.workspace.settings().snaps()
    }

    pub fn set_snaps(&self, snaps: bool) {
        self.workspace.settings().set_snaps(snaps);
    }

    /// What is shown next to a map when it is opened: the one used last.
    pub fn sidebar(&self) -> Sidebar {
        self.workspace.settings().sidebar().into()
    }

    pub fn set_sidebar(&self, sidebar: Sidebar) {
        self.workspace.settings().set_sidebar(sidebar.into());
    }

    /// The library tool used last, objects if none or an unknown one (REQ-047).
    pub fn library_tool(&self) -> ElementKind {
        let name = self.workspace.settings().library_tool();
        LIBRARY_TOOLS.iter().find(|(_, n)| *n == name).map_or(ElementKind::Objects, |(k, _)| *k)
    }

    pub fn set_library_tool(&self, tool: ElementKind) {
        if let Some((_, name)) = LIBRARY_TOOLS.iter().find(|(kind, _)| *kind == tool) {
            self.workspace.settings().set_library_tool(name);
        }
    }

    pub fn pack_status(&self) -> PackStatus {
        let status = self.workspace.pack_status();
        PackStatus {
            is_scanning: status.is_scanning,
            packs: status.packs as u64,
            problems: status.problems,
        }
    }
}

/// The contents of a map file as it was opened.
#[derive(uniffi::Object)]
pub struct MapContent {
    map: Arc<MapFile>,
}

#[uniffi::export]
impl MapContent {
    #[uniffi::constructor]
    pub fn new(data: Vec<u8>) -> Result<Arc<Self>, OpenError> {
        let map = MapFile::from_bytes(&data).map_err(|error| match error {
            MapError::NotAMap => OpenError::NotAMap,
            MapError::NewerFormat { found } => OpenError::NewerFormat { found, supported: FORMAT },
            other => OpenError::Damaged { reason: other.to_string() },
        })?;
        Ok(Arc::new(Self { map: Arc::new(map) }))
    }

    /// A new map with one empty level (REQ-026).
    #[uniffi::constructor]
    pub fn new_map(
        core: Arc<Core>,
        choice: NewMapChoice,
        created: CreationDate,
    ) -> Result<Arc<Self>, OpenError> {
        let CreationDate { year, month, day, weekday, dst, hour, minute, second } = created;
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.subsec_nanos() ^ time.as_secs() as u32);
        let new = macdraft_core::map::NewMap {
            width: choice.width,
            height: choice.height,
            wall_shadow: choice.wall_shadow,
            object_shadow: choice.object_shadow,
            building_wear: choice.building_wear,
            terrain: choice.terrain.map(TextureRef::new),
            created: macdraft_core::map::CreationDate {
                year,
                month,
                day,
                weekday,
                dst,
                hour,
                minute,
                second,
            },
            seed,
        };
        let library = core.workspace.library().unwrap_or_default();
        let map = MapFile::new_map(&new, &library)
            .map_err(|error| OpenError::Damaged { reason: error.to_string() })?;
        Ok(Arc::new(Self { map: Arc::new(map) }))
    }
}

/// One map in one window. Positions and distances are in screen pixels from the upper left corner.
#[derive(uniffi::Object)]
pub struct MapSession {
    workspace: Workspace,
    session: Session,
}

#[uniffi::export]
impl MapSession {
    /// With the path of its file a map appears as it was left.
    #[uniffi::constructor]
    pub fn new(
        core: Arc<Core>,
        content: Arc<MapContent>,
        file: Option<String>,
        observer: Arc<dyn ChangeObserver>,
    ) -> Arc<Self> {
        let workspace = core.workspace.clone();
        let session =
            Session::new(&workspace, content.map.clone(), file, move || observer.changed());
        Arc::new(Self { workspace, session })
    }

    pub fn info(&self) -> MapInfo {
        let info = self.session.info();
        let levels = info.levels.into_iter();
        MapInfo {
            width: info.width,
            height: info.height,
            levels: levels.map(|l| LevelName { index: l.index, label: l.label }).collect(),
            is_old_format: info.is_old_format,
            issues: info.issues as u64,
        }
    }

    pub fn status(&self) -> SessionStatus {
        let status = self.session.status();
        let describe = |list: BTreeMap<String, String>| {
            list.into_iter().map(|(path, reason)| format!("{path}: {reason}")).collect()
        };
        let counts = status.not_drawn.into_iter();
        SessionStatus {
            phase: match status.phase {
                Phase::WaitingForPacks => SessionPhase::WaitingForPacks,
                Phase::Preparing => SessionPhase::Preparing,
                Phase::Ready => SessionPhase::Ready,
                Phase::Failed(reason) => SessionPhase::Failed { reason },
            },
            revision: status.revision,
            selection: status.selection,
            trace: status.trace,
            level: status.level,
            below: status.below,
            composition: status.composition.into(),
            grid: status.grid,
            scale: status.scale,
            is_loading: status.is_loading,
            missing: status.missing,
            failed: describe(status.failed),
            missing_fonts: status.missing_fonts,
            not_drawn: counts
                .map(|(kind, count)| ElementCount { kind, count: count as u64 })
                .collect(),
        }
    }

    /// Draws into a `CAMetalLayer` from now on. `layer` is its address. The layer must exist until
    /// `detach` has returned.
    pub fn attach(&self, layer: u64) -> Result<(), WindowError> {
        let failed = |reason: String| WindowError::Device { reason };
        let gpu = self.workspace.gpu().map_err(failed)?;
        let surface = surface::for_layer(&gpu, layer).map_err(failed)?;
        let window = Window::new(gpu, surface).map_err(|e| failed(e.to_string()))?;
        self.session.attach(Box::new(window));
        Ok(())
    }

    /// Afterwards nothing is drawn into the layer any more.
    pub fn detach(&self) {
        self.session.detach();
    }

    /// `density` is the number of pixels per point.
    pub fn resize(&self, width: f64, height: f64, density: f64) {
        self.session.resize(width, height, density);
    }

    pub fn redraw(&self) {
        self.session.redraw();
    }

    pub fn pan(&self, x: f64, y: f64) {
        self.session.pan(Vec2::new(x, y));
    }

    /// The map stays in place at the given point.
    pub fn zoom(&self, factor: f64, x: f64, y: f64) {
        self.session.zoom(factor, Vec2::new(x, y));
    }

    /// Zooms around the middle of the window.
    pub fn zoom_by(&self, factor: f64) {
        self.session.zoom_by(factor);
    }

    pub fn actual_size(&self) {
        self.session.actual_size();
    }

    pub fn fit(&self) {
        self.session.fit();
    }

    pub fn cell(&self, x: f64, y: f64) -> Option<CellPosition> {
        let cell = self.session.cell(Vec2::new(x, y))?;
        Some(CellPosition { column: cell.x, row: cell.y })
    }

    /// Missing textures of the whole map.
    pub fn missing(&self) -> Vec<MissingGroup> {
        let groups = self.session.missing();
        let texture = |texture: &macdraft_core::report::MissingTexture| MissingTexture {
            path: texture.path.path().to_owned(),
            is_replaceable: texture.is_replaceable,
            places: texture.places.iter().map(missing_place).collect(),
        };
        let group = |group: &macdraft_core::report::MissingGroup| MissingGroup {
            origin: match group.origin.clone() {
                Origin::MissingPack { name, version, .. } => {
                    MissingOrigin::MissingPack { name, version }
                }
                Origin::IncompletePack { name, version, .. } => {
                    MissingOrigin::IncompletePack { name, version }
                }
                Origin::BuiltIn => MissingOrigin::BuiltIn,
                Origin::Unknown => MissingOrigin::Unknown,
            },
            textures: group.textures.iter().map(texture).collect(),
        };
        groups.iter().map(group).collect()
    }

    /// Missing textures that are replaced by others at the moment.
    pub fn replaced(&self) -> Vec<ReplacedTexture> {
        let replaced = |replaced: &macdraft_core::replace::Replaced| ReplacedTexture {
            path: replaced.missing.path().to_owned(),
            chosen: replaced.chosen.path().to_owned(),
            places: replaced.places.iter().map(missing_place).collect(),
        };
        self.session.replaced().iter().map(replaced).collect()
    }

    /// Textures that can be drawn instead of a missing one. Takes a moment with many packs.
    pub fn choices(
        &self,
        missing: String,
        search: String,
        pack: Option<String>,
    ) -> Arc<TextureChoices> {
        let missing = TextureRef::new(missing);
        Arc::new(TextureChoices(self.session.choices(&missing, &search, pack.as_deref())))
    }

    /// Draws another texture instead of a missing one, or the placeholder again. Lasts until the
    /// choice is kept or discarded.
    pub fn try_replacement(&self, missing: String, chosen: Option<String>) {
        self.session.try_replacement(TextureRef::new(missing), chosen.map(TextureRef::new));
    }

    pub fn keep_replacement(&self) {
        self.session.keep_replacement();
    }

    pub fn discard_replacement(&self) {
        self.session.discard_replacement();
    }

    /// Shows a place on the map.
    pub fn reveal(&self, place: MissingPlace) {
        self.session.reveal(place.level, place.position.map(|p| Vec2::new(p.x, p.y)));
    }

    /// What an export of a level would show differently. The observer is called if the answer comes
    /// later.
    pub fn not_drawn(&self, level: u32) -> Vec<ElementCount> {
        let counts = self.session.not_drawn(level).into_iter();
        counts.map(|(kind, count)| ElementCount { kind, count: count as u64 }).collect()
    }

    pub fn check_export(&self, settings: ExportSettings) -> ExportCheck {
        match self.session.export_size(&options(&settings)) {
            Ok((width, height)) => ExportCheck::Possible { width, height },
            Err(ExportError::TooLargeForWebp { highest }) if highest > 0 => {
                ExportCheck::TooLargeForWebp { highest }
            }
            Err(ExportError::TooLargeForJpeg { highest }) if highest > 0 => {
                ExportCheck::TooLargeForJpeg { highest }
            }
            Err(
                ExportError::TooLarge
                | ExportError::TooLargeForWebp { .. }
                | ExportError::TooLargeForJpeg { .. },
            ) => ExportCheck::TooLarge,
            Err(_) => ExportCheck::InvalidArea,
        }
    }

    /// Starts an export in the background and replaces existing files. Nothing while the packs
    /// are still being searched.
    pub fn export(
        &self,
        settings: ExportSettings,
        levels: Vec<LevelFile>,
        observer: Arc<dyn ChangeObserver>,
    ) -> Option<Arc<MapExport>> {
        let request = ExportRequest {
            levels: levels
                .into_iter()
                .map(|l| LevelExport { level: l.level, below: l.below, file: l.file.into() })
                .collect(),
            composition: settings.composition.into(),
            grid: settings.grid,
            options: options(&settings),
            universal_vtt: settings.universal_vtt,
        };
        let job = self.session.export(request, move || observer.changed())?;
        Some(Arc::new(MapExport { job }))
    }

    pub fn set_grid(&self, grid: bool) {
        self.session.set_grid(grid);
    }

    /// Lets the user choose a part of the map. Everything else is darkened.
    pub fn start_choosing(&self, area: Option<MapArea>) {
        self.session.start_choosing(area.map(Area::from));
    }

    pub fn stop_choosing(&self) {
        self.session.stop_choosing();
    }

    /// The pointer was pressed.
    pub fn begin_area(&self, x: f64, y: f64) {
        self.session.begin_area(Vec2::new(x, y));
    }

    /// The pointer was moved. Returns the cells touched so far.
    pub fn extend_area(&self, x: f64, y: f64) -> Option<MapArea> {
        self.session.extend_area(Vec2::new(x, y)).map(MapArea::from)
    }

    /// Measures from now on how long pictures take, or stops it.
    pub fn set_measuring(&self, is_measuring: bool) {
        self.session.set_measuring(is_measuring);
    }

    pub fn performance(&self) -> Performance {
        let performance = self.session.performance();
        Performance {
            opening: performance.opening,
            pictures: performance.pictures as u32,
            mean: performance.mean,
            longest: performance.longest,
        }
    }

    /// The level that was chosen to be visible below another one.
    pub fn below(&self, level: u32) -> Option<u32> {
        self.session.below(level)
    }

    /// Shows another level below the current one, or none.
    pub fn set_below(&self, level: Option<u32>) {
        self.session.set_below(level);
    }

    pub fn set_composition(&self, composition: Composition) {
        self.session.set_composition(composition.into());
    }

    pub fn select_level(&self, index: u32) {
        self.session.select_level(index);
    }

    /// Moves down or, with a negative number, up in the list of levels.
    pub fn step_level(&self, by: i32) {
        self.session.step_level(by);
    }

    /// The pointer was pressed to choose or change objects (REQ-018). `extend` adds to the choice,
    /// or takes away from it.
    pub fn press(&self, x: f64, y: f64, extend: bool) {
        self.session.press(Vec2::new(x, y), extend);
    }

    /// The pointer was moved while it is pressed. `steps` turns in steps, `invert` turns snapping to
    /// the grid on or off for the moment.
    pub fn drag(&self, x: f64, y: f64, steps: bool, invert: bool) {
        self.session.drag(Vec2::new(x, y), steps, invert);
    }

    /// The pointer was released. Like all the following methods that return `bool`, it tells
    /// whether the map has changed. Each change can be taken back with `undo`.
    pub fn end_drag(&self) -> bool {
        self.session.release()
    }

    /// The pointer was pressed twice. Shows the points of a path or wall, or adds one where they are
    /// shown already.
    pub fn open_points(&self, x: f64, y: f64) -> bool {
        self.session.open_points(Vec2::new(x, y))
    }

    pub fn close_points(&self) {
        self.session.close_points();
    }

    /// Stops the first of these that is going on: what the pointer is doing, drawing a line, placing,
    /// changing points. Otherwise chooses nothing.
    pub fn cancel_editing(&self) {
        self.session.cancel_editing();
    }

    pub fn grip(&self, x: f64, y: f64) -> Grip {
        match self.session.grip(Vec2::new(x, y)) {
            macdraft_app::Grip::Nothing => Grip::Nothing,
            macdraft_app::Grip::Turn => Grip::Turn,
            macdraft_app::Grip::Scale => Grip::Scale,
            macdraft_app::Grip::Point => Grip::Point,
        }
    }

    /// Chooses everything on the level.
    pub fn choose_all(&self) {
        self.session.choose_all();
    }

    pub fn chosen(&self) -> ChosenElements {
        let chosen = self.session.chosen();
        let same_box = chosen.text_box.clone().flatten();
        let same_box = same_box.as_ref();
        ChosenElements {
            count: chosen.count as u64,
            paths: chosen.paths as u64,
            walls: chosen.walls as u64,
            lights: chosen.lights as u64,
            fixed: chosen.fixed as u64,
            shows_points: chosen.shows_points,
            texture: chosen.texture.map(|texture| texture.path().to_owned()),
            column: chosen.position.map(|position| position.x),
            row: chosen.position.map(|position| position.y),
            rotation: chosen.rotation,
            scale: chosen.scale,
            layer: chosen.layer,
            shadow: chosen.shadow,
            color: chosen.color.map(number_of),
            is_colorable: chosen.is_colorable,
            width: chosen.width.map(|width| width / CELL),
            smoothness: chosen.smoothness,
            fade_in: chosen.fade_in,
            fade_out: chosen.fade_out,
            grow: chosen.grow,
            shrink: chosen.shrink,
            closed: chosen.closed,
            joint: chosen.joint.map(WallJoint::from),
            range: chosen.range,
            intensity: chosen.intensity,
            light_rotation: chosen.light_rotation,
            texts: chosen.texts as u64,
            content: chosen.content,
            font: chosen.font,
            font_size: chosen.font_size,
            has_box: chosen.text_box.as_ref().map(Option::is_some),
            box_rounded: same_box.map(|b| b.shape == BoxShape::Rounded),
            box_width: same_box.map(|b| b.border_width.round() as i32),
            box_background: same_box.map(|b| number_of(b.background)),
            box_border: same_box.map(|b| number_of(b.border)),
            patterns: chosen.patterns as u64,
            plain: chosen.plain,
            outline: chosen.outline,
            texture_rotation: chosen.texture_rotation,
            roofs: chosen.roofs as u64,
            roof_shape: chosen.roof_kind.map(RoofShape::from),
            roof_width: chosen.roof_width,
            grouped: chosen.grouped,
            portal: chosen.portal.map(|portal| ChosenPortal {
                texture: portal.texture.map(|texture| texture.path().to_owned()),
                closed: portal.closed,
                flip: portal.flip,
                width: portal.width / CELL,
            }),
        }
    }

    /// Layers for objects and paths on the current level, lowest first.
    pub fn layers(&self) -> Vec<LayerName> {
        let layers = self.session.layers().into_iter();
        layers.map(|(number, name)| LayerName { number, name }).collect()
    }

    /// Moves the chosen point, or else the chosen elements, by a number of cells.
    pub fn shift_chosen(&self, columns: f64, rows: f64) -> bool {
        self.session.shift_chosen(Vec2::new(columns, rows))
    }

    /// Changes a single object. `at` is in cells, `rotation` in degrees. Missing values stay.
    pub fn place_chosen(
        &self,
        at: Option<CellPosition>,
        rotation: Option<f64>,
        scale: Option<f64>,
    ) -> bool {
        self.session.place_chosen(at.map(|at| Vec2::new(at.column, at.row)), rotation, scale)
    }

    pub fn mirror_chosen(&self) -> bool {
        self.session.mirror_chosen()
    }

    pub fn duplicate_chosen(&self) -> bool {
        self.session.duplicate_chosen()
    }

    /// While points are shown, only the chosen point is deleted.
    pub fn delete_chosen(&self) -> bool {
        self.session.delete_chosen()
    }

    pub fn set_layer(&self, layer: i32) -> bool {
        self.session.set_layer(layer)
    }

    pub fn set_shadow(&self, shadow: bool) -> bool {
        self.session.set_shadow(shadow)
    }

    /// Changes the chosen paths and walls that have this property.
    pub fn set_property(&self, property: LineProperty) -> bool {
        self.session.set_property(&property.into())
    }

    /// Changes the chosen lights.
    pub fn set_light(&self, change: LightChange) -> bool {
        self.session.set_property(&change.into())
    }

    /// Changes the chosen roofs.
    pub fn set_roof(&self, change: RoofChange) -> bool {
        self.session.set_property(&change.into())
    }

    /// Changes the chosen patterns.
    pub fn set_pattern(&self, change: PatternChange) -> bool {
        self.session.set_property(&change.into())
    }

    /// Changes the chosen texts.
    pub fn set_text(&self, change: TextChange) -> bool {
        self.session.set_property(&change.into())
    }

    /// Opens the field for typing at a point of the window: for the text there, or with
    /// `create` for a new one. Nothing if there is nothing to type.
    pub fn open_text(&self, x: f64, y: f64, create: bool) -> Option<TypingField> {
        let field = self.session.open_text(Vec2::new(x, y), create)?;
        Some(TypingField {
            x: field.at.x,
            y: field.at.y,
            size: field.size,
            content: field.content,
            font: field.font,
        })
    }

    /// Puts the typed line into the map and closes the field.
    pub fn finish_text(&self, content: String) -> bool {
        self.session.finish_text(&content)
    }

    /// Whether a text that can be changed is at a point of the window.
    pub fn text_at(&self, x: f64, y: f64) -> bool {
        self.session.text_at(Vec2::new(x, y))
    }

    pub fn cancel_text(&self) {
        self.session.cancel_text();
    }

    /// Floors are taken away instead of added while this is on (REQ-029).
    pub fn set_subtracting(&self, on: bool) {
        self.session.set_subtracting(on);
    }

    /// Grabs a corner of the chosen building, begins a rectangle or ellipse, or chooses a
    /// building. Returns whether the press was taken.
    pub fn press_building(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.press_building(Vec2::new(x, y), invert)
    }

    pub fn drag_building(&self, x: f64, y: f64, invert: bool) {
        self.session.drag_building(Vec2::new(x, y), invert);
    }

    /// Puts the shape or the moved corner into the map, or chooses the building that was clicked.
    /// Returns whether the map has changed.
    pub fn release_building(&self) -> bool {
        self.session.release_building()
    }

    /// Removes the corner of the chosen building under a point. Returns whether the map has
    /// changed.
    pub fn remove_building_corner(&self, x: f64, y: f64) -> bool {
        self.session.remove_building_corner(Vec2::new(x, y))
    }

    /// Gives the chosen building the floor and walls of the brush. Returns whether the map has
    /// changed.
    pub fn restyle_building(&self) -> bool {
        self.session.restyle_building()
    }

    pub fn has_chosen_building(&self) -> bool {
        self.session.has_chosen_building()
    }

    /// While the library shows a kind, only elements of that kind are chosen; nothing means all
    /// (REQ-030).
    pub fn set_focus(&self, kind: Option<ElementKind>) {
        self.session.set_focus(kind.map(Into::into));
    }

    /// The cave of the shown level, or the look of a new one (REQ-031).
    pub fn cave(&self) -> Option<CaveLook> {
        let cave = self.session.cave()?;
        Some(CaveLook {
            texture: cave.texture.map(|t| t.path().to_owned()),
            ground_color: number_of(cave.ground_color),
            wall_color: number_of(cave.wall_color),
        })
    }

    /// Returns whether the map has changed.
    pub fn set_cave_texture(&self, texture: String) -> bool {
        self.session.set_cave_texture(TextureRef::new(texture))
    }

    /// Returns whether the map has changed.
    pub fn set_cave_colors(&self, ground: u32, wall: u32) -> bool {
        self.session.set_cave_colors(color_of(ground), color_of(wall))
    }

    /// Begins a stroke of the cave brush; `erases` fills or closes. Returns whether it has begun.
    pub fn press_cave(&self, x: f64, y: f64, erases: bool) -> bool {
        self.session.press_cave(Vec2::new(x, y), erases)
    }

    pub fn drag_cave(&self, x: f64, y: f64) {
        self.session.drag_cave(Vec2::new(x, y));
    }

    /// Writes the stroke into the map. Returns whether it has changed.
    pub fn release_cave(&self) -> bool {
        self.session.release_cave()
    }

    /// Begins a stroke of the material brush; `erases` takes the material away. Returns whether
    /// it has begun (REQ-033).
    pub fn press_material(&self, x: f64, y: f64, erases: bool) -> bool {
        self.session.press_material(Vec2::new(x, y), erases)
    }

    pub fn drag_material(&self, x: f64, y: f64) {
        self.session.drag_material(Vec2::new(x, y));
    }

    /// Writes the stroke into the map. Returns whether it has changed.
    pub fn release_material(&self) -> bool {
        self.session.release_material()
    }

    /// The materials of the chosen layer of the shown level.
    pub fn used_materials(&self) -> Vec<String> {
        let used = self.session.used_materials().into_iter();
        used.map(|texture| texture.path().to_owned()).collect()
    }

    /// Whether the chosen material is smooth in the chosen layer; nothing if it is not there.
    pub fn material_smooth(&self) -> Option<bool> {
        self.session.material_smooth()
    }

    /// Returns whether the map has changed.
    pub fn set_material_smooth(&self, on: bool) -> bool {
        self.session.set_material_smooth(on)
    }

    /// Turns scattering on or off (REQ-037).
    pub fn set_scattering(&self, on: bool) {
        self.session.set_scattering(on);
    }

    /// Chooses an object to scatter alone, or with `add` in addition, or takes it away.
    pub fn choose_scattered(&self, texture: String, add: bool) {
        self.session.choose_scattered(TextureRef::new(texture), add);
    }

    /// Begins a stroke of scattered objects. Returns whether the pointer scatters.
    pub fn press_scatter(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.press_scatter(Vec2::new(x, y), invert)
    }

    pub fn drag_scatter(&self, x: f64, y: f64, invert: bool) {
        self.session.drag_scatter(Vec2::new(x, y), invert);
    }

    /// Puts the stroke into the map as one step. Returns whether the map has changed.
    pub fn release_scatter(&self) -> bool {
        self.session.release_scatter()
    }

    /// Makes a prefab of the chosen elements in a set of macDraft's folder, and makes them one
    /// group. Returns how many were left out: walls and texts (REQ-038).
    pub fn make_prefab(&self, set: String, name: String) -> Result<u64, PrefabError> {
        Ok(self.session.make_prefab(&set, &name)? as u64)
    }

    /// Hangs a prefab at the pointer, or none.
    pub fn choose_prefab(&self, file: Option<String>) -> Result<Option<PrefabNotes>, PrefabError> {
        let notes = self.session.choose_prefab(file.map(PathBuf::from))?;
        Ok(notes.map(|notes| PrefabNotes {
            elements: notes.elements as u64,
            doors: notes.doors as u64,
            issues: notes.issues,
        }))
    }

    /// The file of the prefab at the pointer.
    pub fn chosen_prefab(&self) -> Option<String> {
        self.session.chosen_prefab().map(|file| file.to_string_lossy().into_owned())
    }

    /// Puts the prefab at the pointer into the map as a group of its own. Returns whether the
    /// map has changed.
    pub fn place_prefab(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.place_prefab(Vec2::new(x, y), invert)
    }

    /// Takes the chosen elements out of their groups. Returns whether the map has changed.
    pub fn separate_chosen(&self) -> bool {
        self.session.separate_chosen()
    }

    /// The picture over the map to draw after (REQ-040).
    pub fn trace(&self) -> TraceInfo {
        let trace = self.session.trace();
        TraceInfo {
            file: trace.file,
            scale: trace.scale,
            opacity: trace.opacity,
            visible: trace.visible,
            is_loading: trace.is_loading,
            problem: trace.problem,
        }
    }

    /// Shows a picture over the map, in its middle. It is read in the background.
    pub fn set_trace_file(&self, file: String) {
        self.session.set_trace_file(&file);
    }

    /// Between 0.1 and 10 map units per pixel of the image.
    pub fn set_trace_scale(&self, scale: f64) {
        self.session.set_trace_scale(scale);
    }

    /// Changes the scale by a factor.
    pub fn scale_trace(&self, factor: f64) {
        self.session.scale_trace(factor);
    }

    /// Between 0.01 and 1.
    pub fn set_trace_opacity(&self, opacity: f64) {
        self.session.set_trace_opacity(opacity);
    }

    pub fn center_trace(&self) {
        self.session.center_trace();
    }

    pub fn set_trace_visible(&self, visible: bool) {
        self.session.set_trace_visible(visible);
    }

    /// Shows or hides the trace image. Returns whether there is one.
    pub fn toggle_trace(&self) -> bool {
        self.session.toggle_trace()
    }

    pub fn remove_trace(&self) {
        self.session.remove_trace();
    }

    /// Takes hold of the trace image at a point of the window. Returns whether it is shown.
    pub fn grab_trace(&self, x: f64, y: f64) -> bool {
        self.session.grab_trace(Vec2::new(x, y))
    }

    pub fn drag_trace(&self, x: f64, y: f64) {
        self.session.drag_trace(Vec2::new(x, y));
    }

    pub fn release_trace(&self) {
        self.session.release_trace();
    }

    /// Begins a box of a roof. Returns whether the press was taken; otherwise it may be a point
    /// of a ridge (REQ-036).
    pub fn press_roof(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.press_roof(Vec2::new(x, y), invert)
    }

    pub fn drag_roof(&self, x: f64, y: f64, invert: bool) {
        self.session.drag_roof(Vec2::new(x, y), invert);
    }

    /// Returns whether the map has changed.
    pub fn release_roof(&self) -> bool {
        self.session.release_roof()
    }

    /// Returns whether the map has changed.
    pub fn add_roof_point(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.add_roof_point(Vec2::new(x, y), invert)
    }

    /// Chooses the style of new roofs.
    pub fn set_roof_texture(&self, texture: Option<String>) {
        self.session.set_roof_texture(texture.map(TextureRef::new));
    }

    /// The shading of the roofs of the shown level.
    pub fn roof_look(&self) -> Option<RoofLook> {
        let look = self.session.roof_look()?;
        Some(RoofLook {
            shade: look.shade,
            sun_direction: look.sun_direction,
            contrast: look.contrast,
        })
    }

    /// Changes the shading of the roofs of the shown level. Returns whether the map has changed.
    pub fn set_roof_look(&self, look: RoofLook) -> bool {
        self.session.set_roof_shading(&RoofShading {
            shade: Some(look.shade),
            sun_direction: Some(look.sun_direction),
            contrast: Some(look.contrast),
        })
    }

    /// The water of the shown level (REQ-032).
    pub fn water(&self) -> Option<WaterLook> {
        let water = self.session.water()?;
        Some(WaterLook { disable_border: water.disable_border })
    }

    /// Returns whether the map has changed.
    pub fn set_water_border(&self, disabled: bool) -> bool {
        self.session.set_water_border(disabled)
    }

    /// Begins a stroke of the water brush or a rectangle or ellipse; `erases` takes water away.
    /// Returns whether the press was taken; polygons take their points one by one.
    pub fn press_water(&self, x: f64, y: f64, erases: bool, invert: bool) -> bool {
        self.session.press_water(Vec2::new(x, y), erases, invert)
    }

    pub fn drag_water(&self, x: f64, y: f64, invert: bool) {
        self.session.drag_water(Vec2::new(x, y), invert);
    }

    /// Puts the stroke or shape into the map, or chooses the lake that was clicked. Returns
    /// whether the map has changed.
    pub fn release_water(&self) -> bool {
        self.session.release_water()
    }

    /// Adds a point to the polygon, or chooses the lake that was clicked. Returns whether the map
    /// has changed.
    pub fn add_water_point(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.add_water_point(Vec2::new(x, y), invert)
    }

    /// Gives the chosen lake the look of the brush. Returns whether the map has changed.
    pub fn restyle_water(&self) -> bool {
        self.session.restyle_water()
    }

    /// Grabs a corner of the chosen pattern, or begins a rectangle or ellipse; a click chooses a
    /// pattern. Returns whether the press was taken; otherwise it may be a point of a polygon
    /// (REQ-034).
    pub fn press_pattern(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.press_pattern(Vec2::new(x, y), invert)
    }

    pub fn drag_pattern(&self, x: f64, y: f64, invert: bool) {
        self.session.drag_pattern(Vec2::new(x, y), invert);
    }

    /// Returns whether the map has changed.
    pub fn release_pattern(&self) -> bool {
        self.session.release_pattern()
    }

    /// Returns whether the map has changed.
    pub fn add_pattern_point(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.add_pattern_point(Vec2::new(x, y), invert)
    }

    /// Whether the last polygon was refused because it crosses itself. Asking forgets it.
    pub fn take_pattern_refusal(&self) -> bool {
        self.session.take_pattern_refusal()
    }

    /// Nothing for a plain colour. Returns whether the chosen pattern has changed.
    pub fn set_pattern_texture(&self, texture: Option<String>) -> bool {
        self.session.set_pattern_texture(texture.map(TextureRef::new))
    }

    /// Returns whether the map has changed.
    pub fn restyle_pattern(&self) -> bool {
        self.session.restyle_pattern()
    }

    /// Returns whether the map has changed.
    pub fn remove_pattern_corner(&self, x: f64, y: f64) -> bool {
        self.session.remove_pattern_corner(Vec2::new(x, y))
    }

    pub fn has_chosen_pattern(&self) -> bool {
        self.session.has_chosen_pattern()
    }

    pub fn has_chosen_water(&self) -> bool {
        self.session.has_chosen_water()
    }

    /// Size of the shape being dragged.
    pub fn building_size(&self) -> Option<CellSize> {
        let size = self.session.building_size()?;
        Some(CellSize { columns: size.x, rows: size.y })
    }

    pub fn is_writing(&self) -> bool {
        self.session.is_writing()
    }

    /// Fonts of the map, then those installed.
    pub fn font_names(&self) -> FontNames {
        let (of_map, installed) = self.session.font_names();
        let installed = installed.into_iter().map(|face| {
            let macdraft_render::FontFace { family, style, name, post_script } = face;
            FontFace { family, style, name, post_script }
        });
        FontNames { of_map, installed: installed.collect() }
    }

    /// Marks lights while they can be chosen or placed (REQ-027).
    pub fn show_lights(&self, shown: bool) {
        self.session.show_lights(shown);
    }

    /// Shows the level lit in the window, not in exports, while lights are being placed.
    pub fn force_lighting(&self, forced: bool) {
        self.session.force_lighting(forced);
    }

    /// The terrain of the shown level, if it has one.
    pub fn terrain(&self) -> Option<TerrainInfo> {
        let terrain = self.session.terrain()?;
        let slots = terrain.slots.into_iter().map(|slot| TerrainSlot {
            texture: slot.texture.map(|texture| texture.path().to_owned()),
            used: slot.used,
        });
        Some(TerrainInfo {
            slots: slots.collect(),
            smooth: terrain.smooth,
            transition: terrain.transition,
            visible: terrain.visible,
            is_readable: terrain.is_readable,
            painting: terrain.painting.and_then(|slot| u32::try_from(slot).ok()),
            is_full: terrain.is_full,
        })
    }

    /// From now on the pointer paints this slot, until `cancel_editing`.
    pub fn start_painting(&self, slot: u32) -> bool {
        self.session.start_painting(slot as usize)
    }

    /// Puts a texture into the brush being painted, or else paints with it in a free brush.
    /// Returns whether that changed the map.
    pub fn paint_with(&self, texture: String) -> bool {
        self.session.paint_with(TextureRef::new(texture))
    }

    pub fn stop_painting(&self) -> bool {
        self.session.stop_painting()
    }

    pub fn set_terrain_texture(&self, slot: u32, texture: String) -> bool {
        self.session.set_terrain_texture(slot as usize, TextureRef::new(texture))
    }

    pub fn fill_terrain(&self, slot: u32) -> bool {
        self.session.fill_terrain(slot as usize)
    }

    pub fn set_terrain_switch(&self, which: TerrainSwitch, on: bool) -> bool {
        self.session.set_terrain_switch(which.into(), on)
    }

    /// Shows another width of the transition while its slider is moved.
    pub fn try_terrain_transition(&self, width: f32) {
        self.session.try_terrain_transition(width);
    }

    /// Sets the width of the transition in one step.
    pub fn set_terrain_transition(&self, width: f32) -> bool {
        self.session.set_terrain_transition(width)
    }

    /// Call it regularly while the pointer is pressed, so that the terrain gets stronger where the
    /// pointer stays.
    pub fn hold(&self) {
        self.session.hold();
    }

    /// Changes the chosen door.
    pub fn set_portal(&self, change: PortalChange) -> bool {
        self.session.set_portal(&change.into())
    }

    /// Changes the chosen paths, walls or door, depending on the kind of the texture.
    pub fn set_texture(&self, texture: String) -> bool {
        self.session.set_texture(&TextureRef::new(texture))
    }

    /// Only changes objects that can have a colour, and walls.
    pub fn set_color(&self, color: u32) -> bool {
        self.session.set_color(color_of(color))
    }

    /// Textures from the packs (REQ-020, REQ-023). Takes a moment with many packs.
    pub fn textures(
        &self,
        kind: ElementKind,
        scope: ObjectScope,
        search: String,
        pack: Option<String>,
        tags: Option<TagFilter>,
    ) -> Arc<TextureChoices> {
        let scope = match scope {
            ObjectScope::All => macdraft_app::Scope::All,
            ObjectScope::Map => macdraft_app::Scope::Map,
            ObjectScope::Recent => macdraft_app::Scope::Recent,
            ObjectScope::Favorites => macdraft_app::Scope::Favorites,
        };
        let tags =
            tags.map(|filter| macdraft_app::TagFilter { set: filter.set, tags: filter.tags });
        let found =
            self.session.textures(kind.into(), scope, &search, pack.as_deref(), tags.as_ref());
        Arc::new(TextureChoices(found))
    }

    /// Colours that the map offers for objects, as AARRGGBB.
    pub fn palette(&self) -> Vec<u32> {
        self.session.palette().into_iter().map(number_of).collect()
    }

    /// Colours that the map offers for lights, as AARRGGBB.
    pub fn light_palette(&self) -> Vec<u32> {
        self.session.light_palette().into_iter().map(number_of).collect()
    }

    pub fn brush(&self) -> Brush {
        let brush = self.session.brush();
        let text_box = brush.text.text_box.clone().unwrap_or_else(usual_box);
        Brush {
            kind: brush.kind().into(),
            texture: brush.texture.map(|texture| texture.path().to_owned()),
            is_colorable: brush.is_colorable,
            rotation: brush.rotation,
            scale: brush.scale,
            mirror: brush.mirror,
            layer: brush.layer,
            shadow: brush.shadow,
            color: number_of(brush.color),
            width: brush.line.width / CELL,
            smoothness: brush.line.smoothness,
            fade_in: brush.line.fade_in,
            fade_out: brush.line.fade_out,
            grow: brush.line.grow,
            shrink: brush.line.shrink,
            joint: brush.line.joint.into(),
            wall_shadow: brush.line.shadow,
            wall_color: number_of(brush.line.color),
            portal_closed: brush.portal.closed,
            portal_flip: brush.portal.flip,
            opening_width: brush.portal.width / CELL,
            terrain_size: brush.terrain.size,
            terrain_strength: brush.terrain.strength,
            light_range: brush.light.range,
            light_intensity: brush.light.intensity,
            light_color: number_of(brush.light.color),
            light_shadows: brush.light.shadows,
            text_font: brush.text.font.clone(),
            text_size: brush.text.size,
            text_color: number_of(brush.text.color),
            text_box: brush.text.text_box.is_some(),
            text_box_rounded: text_box.shape == BoxShape::Rounded,
            text_box_width: text_box.border_width.round() as i32,
            text_background: number_of(text_box.background),
            text_border: number_of(text_box.border),
            floor_shape: brush.building.shape.into(),
            floor_color: number_of(brush.building.floor_color),
            floor_wall: brush.building.wall.as_ref().map(|wall| wall.path().to_owned()),
            floor_wall_color: number_of(brush.building.wall_color),
            floor_bevel: brush.building.bevel,
            cave_size: brush.cave.size as u32,
            cave_blast: brush.cave.blast,
            cave_shows_blasted: brush.cave.shows_blasted,
            water_form: brush.water.shape.into(),
            water_size: brush.water.size as u32,
            water_deep_color: number_of(brush.water.style.deep_color),
            water_shallow_color: number_of(brush.water.style.shallow_color),
            water_blend_distance: brush.water.style.blend_distance,
            material_size: brush.material.size as u32,
            material_layer: brush.material.layer,
            material_smooth: brush.material.smooth,
            pattern_form: brush.pattern.shape.into(),
            pattern_texture: brush.pattern.texture.as_ref().map(|t| t.path().to_owned()),
            pattern_color: number_of(brush.pattern.color),
            pattern_rotation: brush.pattern.rotation,
            pattern_outline: brush.pattern.outline,
            pattern_layer: brush.pattern.layer,
            roof_drawing: brush.roof.mode.into(),
            roof_under: brush.roof.under,
            roof_shape: brush.roof.kind.into(),
            roof_width: brush.roof.width,
            roof_texture: brush.roof.texture.as_ref().map(|t| t.path().to_owned()),
            scattering: brush.scatter.on,
            scatter_textures: brush.scatter.textures.iter().map(|t| t.path().to_owned()).collect(),
            scatter_rotation_from: brush.scatter.rotation.0,
            scatter_rotation_to: brush.scatter.rotation.1,
            scatter_scale_from: brush.scatter.scale.0,
            scatter_scale_to: brush.scatter.scale.1,
            scatter_spread: brush.scatter.spread,
            scatter_colors: brush.scatter.colors.iter().map(|c| number_of(*c)).collect(),
            scatter_under: brush.scatter.under,
        }
    }

    /// Changes everything but the texture.
    pub fn set_brush(&self, brush: Brush) {
        self.session.set_brush(macdraft_app::Brush {
            texture: None,
            is_colorable: false,
            rotation: brush.rotation,
            scale: brush.scale,
            mirror: brush.mirror,
            layer: brush.layer,
            shadow: brush.shadow,
            color: color_of(brush.color),
            line: LineStyle {
                width: brush.width * CELL,
                smoothness: brush.smoothness,
                layer: brush.layer,
                fade_in: brush.fade_in,
                fade_out: brush.fade_out,
                grow: brush.grow,
                shrink: brush.shrink,
                joint: brush.joint.into(),
                shadow: brush.wall_shadow,
                color: color_of(brush.wall_color),
            },
            portal: PortalStyle {
                closed: brush.portal_closed,
                flip: brush.portal_flip,
                width: brush.opening_width * CELL,
            },
            terrain: macdraft_app::TerrainStyle {
                size: brush.terrain_size,
                strength: brush.terrain_strength,
            },
            light: macdraft_app::LightStyle {
                range: brush.light_range,
                intensity: brush.light_intensity,
                color: color_of(brush.light_color),
                shadows: brush.light_shadows,
            },
            text: TextStyle {
                font: brush.text_font,
                size: brush.text_size,
                color: color_of(brush.text_color),
                text_box: brush.text_box.then(|| {
                    let (rounded, width) = (brush.text_box_rounded, brush.text_box_width);
                    text_box(rounded, width, brush.text_background, brush.text_border)
                }),
            },
            building: BuildingBrush {
                shape: brush.floor_shape.into(),
                floor_color: color_of(brush.floor_color),
                wall: brush.floor_wall.map(TextureRef::new),
                wall_color: color_of(brush.floor_wall_color),
                bevel: brush.floor_bevel,
            },
            cave: macdraft_app::CaveStyle {
                size: brush.cave_size as usize,
                blast: brush.cave_blast,
                shows_blasted: brush.cave_shows_blasted,
            },
            water: macdraft_app::WaterBrush {
                shape: brush.water_form.into(),
                size: brush.water_size as usize,
                style: macdraft_core::edit::WaterStyle {
                    deep_color: color_of(brush.water_deep_color),
                    shallow_color: color_of(brush.water_shallow_color),
                    blend_distance: brush.water_blend_distance,
                },
            },
            material: macdraft_app::MaterialStyle {
                size: brush.material_size as usize,
                layer: brush.material_layer,
                smooth: brush.material_smooth,
            },
            pattern: macdraft_app::PatternBrush {
                shape: brush.pattern_form.into(),
                texture: self.session.brush().pattern.texture,
                color: color_of(brush.pattern_color),
                rotation: brush.pattern_rotation,
                outline: brush.pattern_outline,
                layer: brush.pattern_layer,
            },
            roof: RoofBrush {
                mode: brush.roof_drawing.into(),
                under: brush.roof_under,
                kind: brush.roof_shape.into(),
                width: brush.roof_width,
                texture: self.session.brush().roof.texture,
            },
            scatter: ScatterBrush {
                on: brush.scattering,
                textures: Vec::new(),
                rotation: (brush.scatter_rotation_from, brush.scatter_rotation_to),
                scale: (brush.scatter_scale_from, brush.scatter_scale_to),
                spread: brush.scatter_spread,
                colors: brush.scatter_colors.into_iter().map(color_of).collect(),
                under: brush.scatter_under,
            },
            scattered: None,
        });
    }

    /// From now on an object is at the pointer, or a path or wall is drawn, until `stop_placing`.
    pub fn start_placing(&self, texture: String) {
        self.session.start_placing(TextureRef::new(texture));
    }

    /// Puts the texture away, with an unfinished line.
    pub fn stop_placing(&self) {
        self.session.stop_placing();
    }

    /// Whether a path or wall is being drawn.
    pub fn is_drawing(&self) -> bool {
        self.session.is_drawing()
    }

    /// Puts the path or wall that is being drawn into the map.
    pub fn finish_line(&self) -> bool {
        self.session.finish_line()
    }

    pub fn remove_last_point(&self) {
        self.session.remove_last_point();
    }

    /// The pointer was moved without being pressed. `invert` is meant as for `drag`.
    pub fn hover(&self, x: f64, y: f64, invert: bool) {
        self.session.hover(Some(Vec2::new(x, y)), invert);
    }

    /// The pointer has left the window.
    pub fn leave(&self) {
        self.session.hover(None, false);
    }

    /// Puts the object at the pointer into the map, or adds a point to a line. A click on its first
    /// point closes and finishes it.
    pub fn place(&self, x: f64, y: f64, invert: bool) -> bool {
        self.session.place(Vec2::new(x, y), invert)
    }

    /// Within their layer.
    pub fn bring_to_front(&self) -> bool {
        self.session.reorder_chosen(Order::Front)
    }

    /// Within their layer.
    pub fn send_to_back(&self) -> bool {
        self.session.reorder_chosen(Order::Back)
    }

    /// Writes all replaced textures into the map (REQ-017).
    pub fn write_replacements(&self) -> bool {
        self.session.write_replacements()
    }

    pub fn undo(&self) -> bool {
        self.session.undo()
    }

    pub fn redo(&self) -> bool {
        self.session.redo()
    }

    /// The map as it belongs into its file. It was read again and compared with the window.
    pub fn text(&self) -> Result<Vec<u8>, SaveError> {
        let text = self.session.text().map_err(|reason| SaveError::Map { reason })?;
        Ok(text.into_bytes())
    }

    /// The grid and the wear of the map (REQ-046).
    pub fn map_look(&self) -> MapLook {
        use macdraft_core::edit::Wear;
        let look = self.session.map_look();
        MapLook {
            grid_style: look.grid_style.map(GridStyle::from),
            grid_color: number_of(look.grid_color),
            wear: match look.wear {
                None => WearChoice::Other,
                Some(None) => WearChoice::None,
                Some(Some(Wear::Grime)) => WearChoice::Grime,
                Some(Some(Wear::Dust)) => WearChoice::Dust,
                Some(Some(Wear::Noise)) => WearChoice::Noise,
                Some(Some(Wear::Scratched)) => WearChoice::Scratched,
            },
        }
    }

    /// Colours that the map offers for the grid, as AARRGGBB.
    pub fn grid_palette(&self) -> Vec<u32> {
        self.session.grid_palette().into_iter().map(number_of).collect()
    }

    /// Of the shown level, as AARRGGBB.
    pub fn ambient_light(&self) -> Option<u32> {
        self.session.ambient_light().map(number_of)
    }

    /// One step to take back each; they return whether the map has changed.
    pub fn set_grid_style(&self, style: GridStyle) -> bool {
        self.session.set_grid_style(style.into())
    }

    pub fn set_grid_color(&self, color: u32) -> bool {
        self.session.set_grid_color(color_of(color))
    }

    /// `Other` changes nothing.
    pub fn set_building_wear(&self, wear: WearChoice) -> bool {
        use macdraft_core::edit::Wear;
        let wear = match wear {
            WearChoice::None => None,
            WearChoice::Grime => Some(Wear::Grime),
            WearChoice::Dust => Some(Wear::Dust),
            WearChoice::Noise => Some(Wear::Noise),
            WearChoice::Scratched => Some(Wear::Scratched),
            WearChoice::Other => return false,
        };
        self.session.set_building_wear(wear)
    }

    /// Of the shown level.
    pub fn set_ambient_light(&self, color: u32) -> bool {
        self.session.set_ambient_light(color_of(color))
    }

    pub fn rename_level(&self, index: u32, label: String) -> bool {
        self.session.rename_level(index, &label)
    }

    /// The map with a new level on top, as a copy of `copy_of` or empty. This window keeps showing
    /// the old map: the new one takes its place as a whole, without steps to take back.
    pub fn with_new_level(
        &self,
        label: String,
        copy_of: Option<u32>,
        switch_to: bool,
    ) -> Result<ChangedLevels, LevelChangeError> {
        changed_levels(self.session.with_new_level(&label, copy_of, switch_to))
    }

    pub fn without_level(&self, index: u32) -> Result<ChangedLevels, LevelChangeError> {
        changed_levels(self.session.without_level(index))
    }

    /// `order` names the present indices, the new first one first.
    pub fn with_level_order(&self, order: Vec<u32>) -> Result<ChangedLevels, LevelChangeError> {
        changed_levels(self.session.with_level_order(&order))
    }

    /// Replaces the floors, walls of buildings and cave of the shown level with a floor plan of the
    /// map wizard (REQ-044). One step to take back. Returns whether the map has changed.
    pub fn generate(
        &self,
        design: MapDesign,
        boundary: u32,
        complexity: f64,
        density: f64,
        tileset: String,
        wall: Option<String>,
    ) -> bool {
        let design = match design {
            MapDesign::Dungeon => macdraft_core::generate::Design::Dungeon,
            MapDesign::Cave => macdraft_core::generate::Design::Cave,
        };
        let (tileset, wall) = (TextureRef::new(tileset), wall.map(TextureRef::new));
        self.session.generate(design, boundary, complexity, density, tileset, wall)
    }

    /// The map with cells added on each side, negative numbers take cells away (REQ-041). This
    /// window keeps showing the old map: the new one takes its place as a whole.
    pub fn resized(
        &self,
        top: i32,
        bottom: i32,
        left: i32,
        right: i32,
    ) -> Result<Arc<MapContent>, ResizeError> {
        let sides = macdraft_core::map::Sides { top, bottom, left, right };
        let text = self.session.resized(sides).map_err(|error| match error {
            macdraft_core::map::ResizeError::Size { width, height } => {
                ResizeError::Size { width, height }
            }
            other => ResizeError::Map { reason: other.to_string() },
        })?;
        let map = MapFile::from_bytes(text.as_bytes())
            .map_err(|error| ResizeError::Map { reason: error.to_string() })?;
        Ok(Arc::new(MapContent { map: Arc::new(map) }))
    }

    /// The map has another file from now on.
    pub fn set_file(&self, file: String) {
        self.session.set_file(Some(file));
    }
}

fn options(settings: &ExportSettings) -> ExportOptions {
    let ExportSettings { ppi, area, .. } = *settings;
    ExportOptions {
        format: match settings.format {
            ImageFormat::Png => Format::Png,
            ImageFormat::Webp { quality: None } => Format::WebpLossless,
            ImageFormat::Webp { quality: Some(quality) } => Format::Webp(quality),
            ImageFormat::Jpeg { quality } => Format::Jpeg(quality),
        },
        ppi,
        area: area.into(),
        // The dialog of the system has asked already.
        overwrite: true,
    }
}

/// An export in the background. It is cancelled when nobody refers to it any more.
#[derive(uniffi::Object)]
pub struct MapExport {
    job: ExportJob,
}

#[uniffi::export]
impl MapExport {
    pub fn progress(&self) -> ExportProgress {
        match self.job.state() {
            ExportState::Running { done, total } => ExportProgress::Running { done, total },
            ExportState::Finished => ExportProgress::Finished,
            ExportState::Cancelled => ExportProgress::Cancelled,
            ExportState::Failed(reason) => ExportProgress::Failed { reason },
        }
    }

    /// Returns at once.
    pub fn cancel(&self) {
        self.job.cancel();
    }

    /// Waits until the export has ended and left no incomplete file.
    pub fn wait(&self) {
        self.job.wait();
    }
}
