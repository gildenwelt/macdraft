//! The interface between the Swift app and the Rust code (DEC-001). It only translates.

mod surface;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use macdraft_app::{ExportJob, ExportRequest, ExportState, Phase, Session, Workspace};
use macdraft_core::map::{MapError, MapFile, FORMAT};
use macdraft_core::report::Origin;
use macdraft_core::variant::Vec2;
use macdraft_render::{Area, ExportError, ExportOptions, Format, Window};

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
    pub places: Vec<MissingPlace>,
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

/// Area in cells.
#[derive(uniffi::Record)]
pub struct ExportSettings {
    pub level: u32,
    pub grid: bool,
    pub format: ImageFormat,
    pub ppi: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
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
    pub level: Option<u32>,
    pub grid: bool,
    /// Screen pixels per map unit, 1 is the actual size.
    pub scale: f64,
    pub is_loading: bool,
    pub missing: Vec<String>,
    pub failed: Vec<String>,
    pub not_drawn: Vec<ElementCount>,
}

/// A position in cells.
#[derive(uniffi::Record)]
pub struct CellPosition {
    pub column: f64,
    pub row: f64,
}

/// What all windows share.
#[derive(uniffi::Object)]
pub struct Core {
    workspace: Workspace,
}

#[uniffi::export]
impl Core {
    /// `physical_memory` is the memory of the computer in bytes.
    #[uniffi::constructor]
    pub fn new(physical_memory: u64, observer: Arc<dyn ChangeObserver>) -> Arc<Self> {
        Arc::new(Self { workspace: Workspace::new(physical_memory, move || observer.changed()) })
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

    pub fn pack_status(&self) -> PackStatus {
        let status = self.workspace.pack_status();
        PackStatus {
            is_scanning: status.is_scanning,
            packs: status.packs as u64,
            problems: status.problems,
        }
    }
}

/// The contents of a map file. They never change.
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
    #[uniffi::constructor]
    pub fn new(
        core: Arc<Core>,
        content: Arc<MapContent>,
        observer: Arc<dyn ChangeObserver>,
    ) -> Arc<Self> {
        let workspace = core.workspace.clone();
        let session = Session::new(&workspace, content.map.clone(), move || observer.changed());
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
            level: status.level,
            grid: status.grid,
            scale: status.scale,
            is_loading: status.is_loading,
            missing: status.missing,
            failed: describe(status.failed),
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
        let place = |place: &macdraft_core::report::Place| MissingPlace {
            level: place.level,
            position: place.position.map(|p| MapPosition { x: p.x, y: p.y }),
        };
        let texture = |texture: &macdraft_core::report::MissingTexture| MissingTexture {
            path: texture.path.path().to_owned(),
            places: texture.places.iter().map(place).collect(),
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

    /// Shows a place on the map.
    pub fn reveal(&self, place: MissingPlace) {
        self.session.reveal(place.level, place.position.map(|p| Vec2::new(p.x, p.y)));
    }

    /// Elements of a level that an export would leave out.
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

    /// Starts an export in the background and replaces an existing file. Nothing while the packs
    /// are still being searched.
    pub fn export(
        &self,
        settings: ExportSettings,
        file: String,
        observer: Arc<dyn ChangeObserver>,
    ) -> Option<Arc<MapExport>> {
        let request = ExportRequest {
            level: settings.level,
            grid: settings.grid,
            options: options(&settings),
            file: file.into(),
        };
        let job = self.session.export(request, move || observer.changed())?;
        Some(Arc::new(MapExport { job }))
    }

    pub fn set_grid(&self, grid: bool) {
        self.session.set_grid(grid);
    }

    pub fn select_level(&self, index: u32) {
        self.session.select_level(index);
    }

    /// Moves down or, with a negative number, up in the list of levels.
    pub fn step_level(&self, by: i32) {
        self.session.step_level(by);
    }
}

fn options(settings: &ExportSettings) -> ExportOptions {
    let ExportSettings { ppi, x, y, width, height, .. } = *settings;
    ExportOptions {
        format: match settings.format {
            ImageFormat::Png => Format::Png,
            ImageFormat::Webp { quality: None } => Format::WebpLossless,
            ImageFormat::Webp { quality: Some(quality) } => Format::Webp(quality),
        },
        ppi,
        area: Area { x, y, width, height },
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
