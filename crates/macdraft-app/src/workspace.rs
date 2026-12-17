//! What all windows share: the graphics device, the packs and the memory for textures.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use macdraft_core::library::Library;
use macdraft_render::Gpu;

use crate::session::Shared;

/// A panic elsewhere does not make the data useless: it is only ever replaced as a whole.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Is called on any thread and must return quickly.
pub(crate) type Observer = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PackStatus {
    pub is_scanning: bool,
    pub packs: usize,
    /// Packs and folders that cannot be read, with the reason.
    pub problems: Vec<String>,
}

#[derive(Default)]
struct Packs {
    status: PackStatus,
    /// Nothing until the first search is finished.
    library: Option<Arc<Library>>,
    /// Counts the searches, so that only the last one has an effect.
    search: u64,
}

pub(crate) struct Inner {
    gpu: OnceLock<Result<Arc<Gpu>, String>>,
    memory: u64,
    packs: Mutex<Packs>,
    observer: Observer,
    sessions: Mutex<Vec<Weak<Shared>>>,
    count: AtomicU64,
}

#[derive(Clone)]
pub struct Workspace {
    pub(crate) inner: Arc<Inner>,
}

impl Workspace {
    /// `physical_memory` is the memory of the computer in bytes. The observer is called when
    /// `pack_status` has changed.
    pub fn new(physical_memory: u64, observer: impl Fn() + Send + Sync + 'static) -> Self {
        let inner = Arc::new(Inner {
            gpu: OnceLock::new(),
            memory: (physical_memory / 4).min(4 << 30),
            packs: Mutex::default(),
            observer: Arc::new(observer),
            sessions: Mutex::default(),
            count: AtomicU64::new(0),
        });
        let workspace = Self { inner };
        // Opening the device takes a moment, the first window should not wait for it.
        let early = workspace.clone();
        std::thread::spawn(move || early.gpu().is_ok());
        workspace
    }

    pub fn gpu(&self) -> Result<Arc<Gpu>, String> {
        let open = || {
            catch_unwind(Gpu::new)
                .map_err(|_| "the graphics device failed".to_owned())?
                .map(Arc::new)
                .map_err(|e| e.to_string())
        };
        self.inner.gpu.get_or_init(open).clone()
    }

    /// Searches the folders in the background. Open maps follow when the search is finished.
    pub fn set_pack_folders(&self, folders: Vec<PathBuf>) {
        let search = {
            let mut packs = lock(&self.inner.packs);
            packs.search += 1;
            packs.status.is_scanning = true;
            packs.search
        };
        (self.inner.observer)();
        let workspace = self.clone();
        std::thread::spawn(move || {
            let library = catch_unwind(AssertUnwindSafe(|| Library::scan(&folders)));
            let library = library.unwrap_or_else(|_| {
                let mut library = Library::default();
                library.unreadable.push("the search failed".into());
                library
            });
            workspace.finish_search(search, Arc::new(library));
        });
    }

    fn finish_search(&self, search: u64, library: Arc<Library>) {
        {
            let mut packs = lock(&self.inner.packs);
            if packs.search != search {
                return;
            }
            let damaged =
                library.damaged.iter().map(|(file, e)| format!("{}: {e}", file.display()));
            packs.status = PackStatus {
                is_scanning: false,
                packs: library.packs().len(),
                problems: library.unreadable.iter().cloned().chain(damaged).collect(),
            };
            packs.library = Some(library);
        }
        (self.inner.observer)();
        let sessions: Vec<_> =
            lock(&self.inner.sessions).iter().filter_map(Weak::upgrade).collect();
        for session in sessions {
            session.use_library();
        }
    }

    pub fn pack_status(&self) -> PackStatus {
        lock(&self.inner.packs).status.clone()
    }

    pub(crate) fn library(&self) -> Option<Arc<Library>> {
        lock(&self.inner.packs).library.clone()
    }

    /// Memory for the textures of one window.
    pub fn budget(&self) -> u64 {
        self.inner.memory / self.inner.count.load(Ordering::Relaxed).max(1)
    }

    pub(crate) fn register(&self, session: &Arc<Shared>) {
        self.inner.count.fetch_add(1, Ordering::Relaxed);
        let mut sessions = lock(&self.inner.sessions);
        sessions.retain(|session| session.strong_count() > 0);
        sessions.push(Arc::downgrade(session));
    }

    pub(crate) fn unregister(&self) {
        self.inner.count.fetch_sub(1, Ordering::Relaxed);
    }
}
