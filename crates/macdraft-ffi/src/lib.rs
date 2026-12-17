//! The interface between the Swift app and the Rust code (DEC-001). It only translates.

mod surface;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use macdraft_app::{
    ExportJob, ExportRequest, ExportState, LevelExport, Phase, Session, Settings, Workspace,
};
use macdraft_core::edit::Order;
use macdraft_core::map::{MapError, MapFile, FORMAT};
use macdraft_core::replace::Choices;
use macdraft_core::report::{Origin, Place};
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
}

/// The chosen objects. Values that differ between them are missing. Texture, position, rotation
/// and scale are only known for a single one.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChosenObjects {
    pub count: u64,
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
}

/// Where to look for objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ObjectScope {
    All,
    /// Those of the map, frequent ones first.
    Map,
    /// Those placed last on any map.
    Recent,
    Favorites,
}

/// What new objects look like.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct Brush {
    /// Nothing while no object is being placed.
    pub texture: Option<String>,
    /// Whether the texture takes on the colour.
    pub is_colorable: bool,
    /// In degrees.
    pub rotation: f64,
    pub scale: f64,
    pub mirror: bool,
    pub layer: i32,
    pub shadow: bool,
    /// As AARRGGBB.
    pub color: u32,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ObjectTag {
    pub name: String,
    pub count: u64,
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
    /// `png` or `webp`.
    pub format: String,
    pub ppi: u32,
    pub quality: u8,
    pub lossless: bool,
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
        let macdraft_app::ExportDefaults { format, ppi, quality, lossless } =
            self.workspace.settings().export();
        ExportDefaults { format, ppi, quality, lossless }
    }

    pub fn set_export_defaults(&self, defaults: ExportDefaults) {
        let ExportDefaults { format, ppi, quality, lossless } = defaults;
        let defaults = macdraft_app::ExportDefaults { format, ppi, quality, lossless };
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

    /// Tags of objects, optionally of one pack only. Takes a moment with many packs.
    pub fn object_tags(&self, pack: Option<String>) -> Vec<ObjectTag> {
        let Some(library) = self.workspace.library() else { return Vec::new() };
        let tags = macdraft_core::browse::tags(&library, pack.as_deref()).into_iter();
        tags.map(|(name, count)| ObjectTag { name, count: count as u64 }).collect()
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
            Err(ExportError::TooLarge | ExportError::TooLargeForWebp { .. }) => {
                ExportCheck::TooLarge
            }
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

    /// Stops what the pointer is doing, or else placing objects, or else chooses nothing.
    pub fn cancel_editing(&self) {
        self.session.cancel_editing();
    }

    pub fn grip(&self, x: f64, y: f64) -> Grip {
        match self.session.grip(Vec2::new(x, y)) {
            macdraft_app::Grip::Nothing => Grip::Nothing,
            macdraft_app::Grip::Turn => Grip::Turn,
            macdraft_app::Grip::Scale => Grip::Scale,
        }
    }

    /// Chooses all objects of the level.
    pub fn choose_all(&self) {
        self.session.choose_all();
    }

    pub fn chosen(&self) -> ChosenObjects {
        let chosen = self.session.chosen();
        ChosenObjects {
            count: chosen.count as u64,
            texture: chosen.texture.map(|texture| texture.path().to_owned()),
            column: chosen.position.map(|position| position.x),
            row: chosen.position.map(|position| position.y),
            rotation: chosen.rotation,
            scale: chosen.scale,
            layer: chosen.layer,
            shadow: chosen.shadow,
            color: chosen.color.map(number_of),
            is_colorable: chosen.is_colorable,
        }
    }

    /// Layers for objects on the current level, lowest first.
    pub fn layers(&self) -> Vec<LayerName> {
        let layers = self.session.layers().into_iter();
        layers.map(|(number, name)| LayerName { number, name }).collect()
    }

    /// Moves the chosen objects by a number of cells.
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

    pub fn delete_chosen(&self) -> bool {
        self.session.delete_chosen()
    }

    pub fn set_layer(&self, layer: i32) -> bool {
        self.session.set_layer(layer)
    }

    pub fn set_shadow(&self, shadow: bool) -> bool {
        self.session.set_shadow(shadow)
    }

    /// Only changes objects that can have a colour.
    pub fn set_color(&self, color: u32) -> bool {
        self.session.set_color(color_of(color))
    }

    /// Objects from the packs (REQ-020). Takes a moment with many packs.
    pub fn objects(
        &self,
        scope: ObjectScope,
        search: String,
        pack: Option<String>,
        tag: Option<String>,
    ) -> Arc<TextureChoices> {
        let scope = match scope {
            ObjectScope::All => macdraft_app::Scope::All,
            ObjectScope::Map => macdraft_app::Scope::Map,
            ObjectScope::Recent => macdraft_app::Scope::Recent,
            ObjectScope::Favorites => macdraft_app::Scope::Favorites,
        };
        let found = self.session.objects(scope, &search, pack.as_deref(), tag.as_deref());
        Arc::new(TextureChoices(found))
    }

    /// Colours that the map offers for objects, as AARRGGBB.
    pub fn palette(&self) -> Vec<u32> {
        self.session.palette().into_iter().map(number_of).collect()
    }

    pub fn brush(&self) -> Brush {
        let brush = self.session.brush();
        Brush {
            texture: brush.texture.map(|texture| texture.path().to_owned()),
            is_colorable: brush.is_colorable,
            rotation: brush.rotation,
            scale: brush.scale,
            mirror: brush.mirror,
            layer: brush.layer,
            shadow: brush.shadow,
            color: number_of(brush.color),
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
        });
    }

    /// From now on the object is at the pointer, until `cancel_editing`.
    pub fn start_placing(&self, texture: String) {
        self.session.start_placing(TextureRef::new(texture));
    }

    /// The pointer was moved without being pressed. `invert` is meant as for `drag`.
    pub fn hover(&self, x: f64, y: f64, invert: bool) {
        self.session.hover(Some(Vec2::new(x, y)), invert);
    }

    /// The pointer has left the window.
    pub fn leave(&self) {
        self.session.hover(None, false);
    }

    /// Puts the object at the pointer into the map.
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
