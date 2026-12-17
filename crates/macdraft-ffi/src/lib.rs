//! The interface between the Swift app and the Rust code (DEC-001). It only translates.

mod surface;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use macdraft_app::{Phase, Session, Workspace};
use macdraft_core::map::{MapError, MapFile, FORMAT};
use macdraft_core::variant::Vec2;
use macdraft_render::Window;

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

    /// Searches the folders in the background.
    pub fn set_pack_folders(&self, folders: Vec<String>) {
        self.workspace.set_pack_folders(folders.into_iter().map(PathBuf::from).collect());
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
