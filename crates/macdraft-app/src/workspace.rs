//! What all windows share: the graphics device, the packs and the memory for textures.

use std::collections::{BTreeMap, HashMap};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use macdraft_core::library::Library;
use macdraft_core::pack::{Category, Pack};
use macdraft_core::scene::Falloff;
use macdraft_core::texture::TextureRef;
use macdraft_render::{light_preview, thumbnail, Gpu};

use crate::session::Shared;
use crate::settings::Settings;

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

/// Largest side of a preview in pixels.
const PREVIEW_SIDE: u32 = 640;
/// The same for a texture in a list.
const TEXTURE_SIDE: u32 = 192;
/// Memory for previews of textures in bytes.
const MAX_PREVIEWS: usize = 64 << 20;

/// A pack as the list shows it (REQ-002).
#[derive(Debug, Clone, PartialEq)]
pub struct PackInfo {
    pub file: PathBuf,
    pub id: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub size: u64,
    pub textures: usize,
    /// Note of the author on other software, without effect (DEC-005).
    pub allows_third_party: Option<bool>,
    /// Other files have the same id.
    pub is_conflict: bool,
    /// The user has chosen this file among those with the same id.
    pub is_preferred: bool,
    pub problems: Vec<String>,
}

#[derive(Default)]
struct Packs {
    list: Arc<Vec<PackInfo>>,
    status: PackStatus,
    /// Nothing until the first search is finished.
    library: Option<Arc<Library>>,
    /// Counts the searches, so that only the last one has an effect.
    search: u64,
}

/// A preview, or nothing if the texture cannot be read, and when it was last used.
type Preview = (Option<Arc<Vec<u8>>>, u64);

/// Previews of textures within a size. When they become too many, those used longest ago are
/// forgotten (DEC-044).
#[derive(Default)]
struct Previews {
    files: HashMap<TextureRef, Preview>,
    size: usize,
    /// Counts the uses.
    clock: u64,
}

impl Previews {
    fn get(&mut self, texture: &TextureRef) -> Option<Option<Arc<Vec<u8>>>> {
        self.clock += 1;
        let (file, used) = self.files.get_mut(texture)?;
        *used = self.clock;
        Some(file.clone())
    }

    fn insert(&mut self, texture: TextureRef, file: Option<Arc<Vec<u8>>>, limit: usize) {
        self.clock += 1;
        let size = |texture: &TextureRef, file: &Option<Arc<Vec<u8>>>| {
            file.as_ref().map_or(0, |file| file.len()) + texture.path().len()
        };
        self.size += size(&texture, &file);
        if let Some((old, _)) = self.files.insert(texture.clone(), (file, self.clock)) {
            self.size -= size(&texture, &old);
        }
        if self.size <= limit {
            return;
        }
        // Down to three quarters, so that this does not happen again with the next preview.
        let mut by_use: Vec<(u64, TextureRef)> =
            self.files.iter().map(|(texture, (_, used))| (*used, texture.clone())).collect();
        by_use.sort_unstable();
        for (_, texture) in by_use {
            if self.size <= limit / 4 * 3 {
                break;
            }
            if let Some((file, _)) = self.files.remove(&texture) {
                self.size -= size(&texture, &file);
            }
        }
    }
}

pub(crate) struct Inner {
    previews: Mutex<Previews>,
    gpu: OnceLock<Result<Arc<Gpu>, String>>,
    memory: u64,
    settings: Settings,
    packs: Mutex<Packs>,
    observer: Observer,
    sessions: Mutex<Vec<Weak<Shared>>>,
    count: AtomicU64,
    /// Tags of the library (REQ-039).
    pub(crate) tags: Mutex<crate::tags::Tags>,
}

#[derive(Clone)]
pub struct Workspace {
    pub(crate) inner: Arc<Inner>,
}

impl Workspace {
    /// `physical_memory` is the memory of the computer in bytes. The observer is called when
    /// `pack_status` has changed.
    pub fn new(
        physical_memory: u64,
        settings: Settings,
        observer: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let inner = Arc::new(Inner {
            previews: Mutex::default(),
            gpu: OnceLock::new(),
            memory: (physical_memory / 4).min(4 << 30),
            settings,
            packs: Mutex::default(),
            observer: Arc::new(observer),
            sessions: Mutex::default(),
            count: AtomicU64::new(0),
            tags: Mutex::default(),
        });
        let workspace = Self { inner };
        // Opening the device takes a moment, the first window should not wait for it.
        let early = workspace.clone();
        std::thread::spawn(move || early.gpu().is_ok());
        workspace
    }

    pub fn settings(&self) -> &Settings {
        &self.inner.settings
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
    ///
    /// `preferred` are files that are used first for their pack id. Unknown ones are ignored.
    pub fn set_packs(&self, folders: Vec<PathBuf>, preferred: Vec<PathBuf>) {
        let (search, previous) = {
            let mut packs = lock(&self.inner.packs);
            packs.search += 1;
            packs.status.is_scanning = true;
            (packs.search, packs.library.clone().unwrap_or_default())
        };
        (self.inner.observer)();
        let workspace = self.clone();
        std::thread::spawn(move || {
            let library = catch_unwind(AssertUnwindSafe(|| Library::rescan(&previous, &folders)));
            let mut library = library.unwrap_or_else(|_| {
                let mut library = Library::default();
                library.unreadable.push("the search failed".into());
                library
            });
            for file in &preferred {
                library.prefer(file);
            }
            workspace.finish_search(search, library);
        });
    }

    fn finish_search(&self, search: u64, library: Library) {
        let list = Arc::new(list(&library));
        let is_changed = {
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
            packs.list = list;
            // Open maps are not disturbed if everything is as before.
            let is_same = packs.library.as_ref().is_some_and(|known| known.is_same(&library));
            if !is_same {
                packs.library = Some(Arc::new(library));
                *lock(&self.inner.previews) = Previews::default();
            }
            !is_same
        };
        (self.inner.observer)();
        if !is_changed {
            return;
        }
        let sessions: Vec<_> =
            lock(&self.inner.sessions).iter().filter_map(Weak::upgrade).collect();
        for session in sessions {
            session.use_library();
        }
    }

    pub fn pack_status(&self) -> PackStatus {
        lock(&self.inner.packs).status.clone()
    }

    pub fn packs(&self) -> Arc<Vec<PackInfo>> {
        lock(&self.inner.packs).list.clone()
    }

    /// The preview of a pack as a PNG file. Nothing if it has none, or none that can be used.
    pub fn preview(&self, file: &Path) -> Option<Vec<u8>> {
        let library = self.library()?;
        let pack = library.packs().iter().find(|pack| pack.file == file)?;
        thumbnail(&pack.read_preview().ok()?, PREVIEW_SIDE, false).ok()
    }

    /// A small picture of a texture as a PNG file. Reads from disk.
    pub fn texture_preview(&self, texture: &TextureRef) -> Option<Arc<Vec<u8>>> {
        if let Some(known) = lock(&self.inner.previews).get(texture) {
            return known;
        }
        // The shapes of lights that macDraft draws itself.
        if let Some(falloff) = Falloff::of(texture) {
            return light_preview(falloff, TEXTURE_SIDE).ok().map(Arc::new);
        }
        let library = self.library()?;
        let read = || {
            let bytes = library.resolve(texture, None).ok()?.read(texture.path()).ok()?;
            let is_terrain = texture.inner().and_then(Category::of) == Some(Category::Terrain);
            thumbnail(&bytes, TEXTURE_SIDE, is_terrain).ok().map(Arc::new)
        };
        let file = read();
        let is_current = self.library().is_some_and(|now| Arc::ptr_eq(&now, &library));
        if is_current {
            lock(&self.inner.previews).insert(texture.clone(), file.clone(), MAX_PREVIEWS);
        }
        file
    }

    pub fn library(&self) -> Option<Arc<Library>> {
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

fn list(library: &Library) -> Vec<PackInfo> {
    let mut files_per_id: BTreeMap<&str, usize> = BTreeMap::new();
    for pack in library.packs() {
        *files_per_id.entry(pack.id()).or_default() += 1;
    }
    let info = |pack: &Arc<Pack>| PackInfo {
        file: pack.file.clone(),
        id: pack.id().to_owned(),
        name: pack.description.name.clone(),
        author: pack.description.author.clone(),
        version: pack.description.version.clone(),
        size: pack.file_size,
        textures: pack.textures().count(),
        allows_third_party: pack.description.allows_third_party,
        is_conflict: files_per_id[pack.id()] > 1,
        is_preferred: library.is_preferred(pack),
        problems: pack.problems.clone(),
    };
    library.packs().iter().map(info).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texture(number: usize) -> TextureRef {
        TextureRef::new(format!("res://packs/a/textures/objects/{number:04}.png"))
    }

    #[test]
    fn previews_used_longest_ago_are_forgotten() {
        let mut previews = Previews::default();
        let file = Some(Arc::new(vec![0; 1000]));
        for number in 0..10 {
            previews.insert(texture(number), file.clone(), 11_000);
        }
        // The first one is used again; the next ones are not.
        assert!(previews.get(&texture(0)).is_some());
        previews.insert(texture(10), file.clone(), 11_000);
        assert!(previews.size <= 8_250, "{}", previews.size);
        assert!(previews.get(&texture(0)).is_some(), "just used");
        assert!(previews.get(&texture(10)).is_some(), "just made");
        assert!(previews.get(&texture(1)).is_none() && previews.get(&texture(2)).is_none());
        let sizes: usize = previews
            .files
            .iter()
            .map(|(t, (f, _))| f.as_ref().map_or(0, |f| f.len()) + t.path().len())
            .sum();
        assert_eq!(previews.size, sizes);
        // Replacing one does not count it twice.
        previews.insert(texture(0), None, 11_000);
        assert_eq!(previews.size, sizes - 1000);
    }
}
