//! An export in the background (REQ-008, REQ-009). The window stays usable meanwhile.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::scene::{Scene, SceneOptions};
use macdraft_render::{export, ExportError, ExportOptions, Images, Renderer, RendererOptions};

use crate::workspace::{lock, Observer, Workspace};

#[derive(Debug, Clone)]
pub struct ExportRequest {
    pub level: u32,
    pub grid: bool,
    pub options: ExportOptions,
    pub file: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportState {
    /// Finished tiles and their number, which is 0 until it is known.
    Running {
        done: u32,
        total: u32,
    },
    Finished,
    Cancelled,
    Failed(String),
}

/// What an export works with.
pub(crate) struct Material {
    pub workspace: Workspace,
    pub map: Arc<MapFile>,
    pub library: Arc<Library>,
    pub images: Arc<Images>,
}

struct Job {
    state: Mutex<ExportState>,
    is_cancelled: AtomicBool,
    observer: Observer,
}

/// Cancels the export when it is dropped.
pub struct ExportJob {
    job: Arc<Job>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl ExportJob {
    /// The observer is called when `state` has changed.
    pub(crate) fn start(
        material: Material,
        request: ExportRequest,
        observer: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let job = Arc::new(Job {
            state: Mutex::new(ExportState::Running { done: 0, total: 0 }),
            is_cancelled: AtomicBool::new(false),
            observer: Arc::new(observer),
        });
        let for_thread = job.clone();
        let thread = std::thread::Builder::new()
            .name("macdraft-export".into())
            .stack_size(8 << 20)
            .spawn(move || for_thread.run(&material, &request));
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                *lock(&job.state) = ExportState::Failed(error.to_string());
                None
            }
        };
        Self { job, thread: Mutex::new(thread) }
    }

    pub fn state(&self) -> ExportState {
        lock(&self.job.state).clone()
    }

    /// Returns at once. The export ends after the current tile.
    pub fn cancel(&self) {
        self.job.is_cancelled.store(true, Ordering::Relaxed);
    }

    /// Waits until the export has ended and its temporary file is gone.
    pub fn wait(&self) {
        if let Some(thread) = lock(&self.thread).take() {
            // Panics are handled on the thread itself.
            _ = thread.join();
        }
    }
}

impl Drop for ExportJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Job {
    fn run(&self, material: &Material, request: &ExportRequest) {
        let result = catch_unwind(AssertUnwindSafe(|| self.export(material, request)));
        self.set(match result {
            Ok(Ok(())) => ExportState::Finished,
            Ok(Err(ExportError::Cancelled)) => ExportState::Cancelled,
            Ok(Err(error)) => ExportState::Failed(error.to_string()),
            Err(_) => ExportState::Failed("drawing failed".into()),
        });
    }

    fn set(&self, state: ExportState) {
        *lock(&self.state) = state;
        (self.observer)();
    }

    fn export(&self, material: &Material, request: &ExportRequest) -> Result<(), ExportError> {
        let Material { workspace, map, library, images } = material;
        let level = map.world.levels.iter().find(|level| level.index == request.level);
        let level = level.ok_or(ExportError::Area)?;
        let options = SceneOptions { grid: request.grid };
        let scene = Scene::build(map, level, library, &**images, options);
        let gpu = workspace.gpu().map_err(macdraft_render::RenderError::Device)?;
        let mut renderer =
            Renderer::new(gpu, Arc::new(scene), images.clone(), RendererOptions::default());
        let mut progress = |done, total| {
            if self.is_cancelled.load(Ordering::Relaxed) {
                return std::ops::ControlFlow::Break(());
            }
            self.set(ExportState::Running { done, total });
            std::ops::ControlFlow::Continue(())
        };
        export(&mut renderer, &request.options, &request.file, &mut progress)
    }
}
