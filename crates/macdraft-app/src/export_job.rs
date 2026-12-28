//! An export in the background (REQ-008, REQ-009). The window stays usable meanwhile.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::scene::{sight_lines, Scene, SceneOptions};
use macdraft_core::vtt::{universal_vtt, VttArea};
use macdraft_render::{
    export, export_wrapped, Composition, ExportError, ExportOptions, Images, Renderer,
};

use crate::workspace::{lock, Observer, Workspace};

/// A level and where its image goes.
#[derive(Debug, Clone)]
pub struct LevelExport {
    pub level: u32,
    /// The level that is visible below it.
    pub below: Option<u32>,
    pub file: PathBuf,
}

#[derive(Debug, Clone)]
pub struct ExportRequest {
    /// One after the other. If one fails or the user cancels, the finished ones stay.
    pub levels: Vec<LevelExport>,
    pub composition: Composition,
    pub grid: bool,
    pub options: ExportOptions,
    /// Universal VTT files with the image inside instead of images (REQ-042).
    pub universal_vtt: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportState {
    /// Finished tiles of all images and their number, which is 0 until it is known.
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
            Ok(Err(Failure { error: ExportError::Cancelled, .. })) => ExportState::Cancelled,
            Ok(Err(Failure { file, error })) if request.levels.len() > 1 => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                ExportState::Failed(format!("{name}: {error}"))
            }
            Ok(Err(Failure { error, .. })) => ExportState::Failed(error.to_string()),
            Err(_) => ExportState::Failed("drawing failed".into()),
        });
    }

    fn set(&self, state: ExportState) {
        *lock(&self.state) = state;
        (self.observer)();
    }

    fn export(&self, material: &Material, request: &ExportRequest) -> Result<(), Failure> {
        let mut renderer = None;
        for (number, level) in (0..).zip(&request.levels) {
            let result = self.export_level(material, request, level, number, &mut renderer);
            result.map_err(|error| Failure { file: level.file.clone(), error })?;
        }
        Ok(())
    }

    /// `renderer` is kept for the next level, which often needs the same textures.
    fn export_level(
        &self,
        material: &Material,
        request: &ExportRequest,
        level: &LevelExport,
        number: u32,
        renderer: &mut Option<Renderer>,
    ) -> Result<(), ExportError> {
        let Material { workspace, map, library, images } = material;
        let find = |index: u32| map.world.levels.iter().find(|level| level.index == index);
        let build = |index: u32, grid| {
            let level = find(index).ok_or(ExportError::Level)?;
            let scene = Scene::build(map, level, library, &**images, SceneOptions { grid });
            Ok::<_, ExportError>(Arc::new(scene))
        };
        let scene = build(level.level, request.grid)?;
        let below = level.below.filter(|index| *index != level.level);
        let below = below.map(|index| build(index, false)).transpose()?;
        let renderer = match renderer {
            Some(renderer) => {
                renderer.set_scene(scene);
                renderer
            }
            None => {
                let gpu = workspace.gpu().map_err(macdraft_render::RenderError::Device)?;
                renderer.insert(Renderer::new(gpu, scene, images.clone(), Default::default()))
            }
        };
        renderer.set_below(below);
        renderer.set_composition(request.composition);
        let count = request.levels.len() as u32;
        let mut progress = |done: u32, total: u32| {
            if self.is_cancelled.load(Ordering::Relaxed) {
                return std::ops::ControlFlow::Break(());
            }
            // All images have the same size.
            let done = total.saturating_mul(number).saturating_add(done);
            self.set(ExportState::Running { done, total: total.saturating_mul(count) });
            std::ops::ControlFlow::Continue(())
        };
        if !request.universal_vtt {
            return export(renderer, &request.options, &level.file, &mut progress);
        }
        // Before drawing, so that the user does not wait in vain.
        let shown = find(level.level).ok_or(ExportError::Level)?;
        let sight = sight_lines(map, shown, library, &**images).ok_or(ExportError::Sight)?;
        let options = &request.options;
        let area = options.area;
        let area = VttArea { x: area.x, y: area.y, width: area.width, height: area.height };
        export_wrapped(renderer, options, &level.file, &mut progress, |image| {
            universal_vtt(map, shown, &sight, area, options.ppi, image)
        })
    }
}

struct Failure {
    file: PathBuf,
    error: ExportError,
}
