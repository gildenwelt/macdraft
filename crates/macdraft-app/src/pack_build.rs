//! New packs from folders of raw assets, in the background (REQ-045).

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use macdraft_core::pack::{
    new_id, thumbnail_place, write_archive, BuildError, Content, PackForm, PackSource,
};
use macdraft_render::pack_thumbnail;
use rayon::prelude::*;

use crate::workspace::{lock, Workspace};

/// Larger images get no thumbnail; the original could not show them anyway.
const MAX_IMAGE: u64 = 256 << 20;

#[derive(Debug, Clone)]
pub struct PackBuild {
    pub folder: PathBuf,
    pub form: PackForm,
    /// Thumbnails for the original, which macDraft does not need.
    pub thumbnails: bool,
    /// Replaced when it exists.
    pub target: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackOutcome {
    pub id: String,
    pub files: usize,
    /// Images without a thumbnail and the like.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackPhase {
    Thumbnails,
    Writing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackState {
    Running { phase: PackPhase, done: u64, total: u64 },
    Finished(PackOutcome),
    Cancelled,
    Failed(String),
}

/// Builds a pack. `is_taken` tells ids of other packs. `progress` returns false to cancel.
///
/// The description is written into the folder first, so that a later build keeps the id.
pub fn build_pack(
    request: &PackBuild,
    is_taken: impl Fn(&str) -> bool,
    progress: &mut (dyn FnMut(PackPhase, u64, u64) -> bool + Send),
) -> Result<PackOutcome, BuildError> {
    let source = PackSource::scan(&request.folder)?;
    let id = source.id.clone().unwrap_or_else(|| new_id(is_taken));
    let description = source.description(&request.form, &id)?;
    let mut contents = source.contents(&id, &description);
    let mut notes = Vec::new();
    if request.thumbnails {
        let (thumbnails, failed) = thumbnails(&source, &id, progress)?;
        contents.extend(thumbnails);
        if failed > 0 {
            notes.push(format!("{failed} images got no thumbnail, they cannot be read"));
        }
    }
    source.write_description(&description)?;
    let files = contents.len();
    write_archive(&request.target, &contents, &mut |done, total| {
        progress(PackPhase::Writing, done, total)
    })?;
    Ok(PackOutcome { id, files, notes })
}

/// The thumbnails and the number of images that have none.
fn thumbnails(
    source: &PackSource,
    id: &str,
    progress: &mut (dyn FnMut(PackPhase, u64, u64) -> bool + Send),
) -> Result<(Vec<(String, Content)>, usize), BuildError> {
    let images: Vec<_> = source
        .files
        .iter()
        .filter_map(|file| Some((file, thumbnail_place(id, &file.inner)?)))
        .collect();
    let total = images.len() as u64;
    let progress = Mutex::new((progress, 0u64));
    let cancelled = AtomicBool::new(false);
    let made: Vec<Option<(String, Content)>> = images
        .par_iter()
        .map(|(file, (place, kind))| {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let bytes = (file.size <= MAX_IMAGE).then(|| std::fs::read(&file.path).ok()).flatten();
            let made = bytes.and_then(|bytes| pack_thumbnail(&bytes, kind).ok());
            let mut progress = lock(&progress);
            progress.1 += 1;
            let done = progress.1;
            if !(progress.0)(PackPhase::Thumbnails, done, total) {
                cancelled.store(true, Ordering::Relaxed);
            }
            made.map(|bytes| (place.clone(), Content::Bytes(bytes)))
        })
        .collect();
    if cancelled.into_inner() {
        return Err(BuildError::Cancelled);
    }
    let failed = made.iter().filter(|made| made.is_none()).count();
    Ok((made.into_iter().flatten().collect(), failed))
}

struct Job {
    state: Mutex<PackState>,
    is_cancelled: AtomicBool,
    observer: Box<dyn Fn() + Send + Sync>,
}

/// Cancels the build when it is dropped.
pub struct PackJob {
    job: Arc<Job>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl PackJob {
    /// The observer is called when `state` has changed.
    pub fn start(
        workspace: &Workspace,
        request: PackBuild,
        observer: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let job = Arc::new(Job {
            state: Mutex::new(PackState::Running {
                phase: PackPhase::Thumbnails,
                done: 0,
                total: 0,
            }),
            is_cancelled: AtomicBool::new(false),
            observer: Box::new(observer),
        });
        let library = workspace.library();
        let for_thread = job.clone();
        let thread = std::thread::Builder::new().name("macdraft-pack".into()).spawn(move || {
            let is_taken =
                |id: &str| library.as_ref().is_some_and(|library| library.pack(id).is_some());
            let mut shown = None;
            let mut progress = |phase, done: u64, total: u64| {
                // Only in steps of a thousandth, the window need not hear of every buffer.
                let step = (phase, done.saturating_mul(1000) / total.max(1));
                if shown != Some(step) {
                    shown = Some(step);
                    for_thread.set(PackState::Running { phase, done, total });
                }
                !for_thread.is_cancelled.load(Ordering::Relaxed)
            };
            let result =
                catch_unwind(AssertUnwindSafe(|| build_pack(&request, is_taken, &mut progress)));
            for_thread.set(match result {
                Ok(Ok(outcome)) => PackState::Finished(outcome),
                Ok(Err(BuildError::Cancelled)) => PackState::Cancelled,
                Ok(Err(error)) => PackState::Failed(error.to_string()),
                Err(_) => PackState::Failed("building the pack failed".into()),
            });
        });
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(error) => {
                *lock(&job.state) = PackState::Failed(error.to_string());
                None
            }
        };
        Self { job, thread: Mutex::new(thread) }
    }

    pub fn state(&self) -> PackState {
        lock(&self.job.state).clone()
    }

    /// Returns at once. The build ends soon and leaves the target as it was.
    pub fn cancel(&self) {
        self.job.is_cancelled.store(true, Ordering::Relaxed);
    }

    pub fn wait(&self) {
        if let Some(thread) = lock(&self.thread).take() {
            _ = thread.join();
        }
    }
}

impl Drop for PackJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Job {
    fn set(&self, state: PackState) {
        *lock(&self.state) = state;
        (self.observer)();
    }
}
