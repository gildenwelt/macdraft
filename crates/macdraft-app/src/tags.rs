//! Tags of the library (REQ-039): those of the packs, or the user's own book, which takes their
//! place as in the original. The own book is a file next to the settings, in the format of the
//! original, and is written after every change.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use macdraft_core::browse;
use macdraft_core::library::Library;
use macdraft_core::pack::Category;
use macdraft_core::replace::Choices;
use macdraft_core::tags::{TagBook, MAX_TAG_BYTES};

use crate::settings::{Settings, TagFilter, TagsMode};
use crate::workspace::{lock, Workspace};

/// The file of the own book in the folder of the settings.
const FILE: &str = "tags.dungeondraft_tags";

/// The own book and the book of the packs, as far as they are known.
#[derive(Default)]
pub(crate) struct Tags {
    /// Read once; nothing if there is no file yet.
    own: Option<Option<Arc<TagBook>>>,
    /// That of the packs, with the library it was made of.
    packs: Option<(Arc<Library>, Arc<TagBook>)>,
    problems: Vec<String>,
}

fn file(settings: &Settings) -> Option<PathBuf> {
    Some(settings.folder()?.join(FILE))
}

/// Reads a file of tags, which may come from anywhere.
fn read(path: &Path) -> Result<(TagBook, Vec<String>), String> {
    let failed = |reason: String| format!("{}: {reason}", path.display());
    let size = fs::metadata(path).map_err(|e| failed(e.to_string()))?.len();
    if size > MAX_TAG_BYTES as u64 {
        return Err(failed(format!("larger than {} MiB", MAX_TAG_BYTES >> 20)));
    }
    let bytes = fs::read(path).map_err(|e| failed(e.to_string()))?;
    let (book, problems) = TagBook::read(&bytes).map_err(|e| failed(e.to_string()))?;
    Ok((book, problems.into_iter().map(failed).collect()))
}

/// Writes a book through a temporary file, so that it is never half written.
fn write(path: &Path, book: &TagBook) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("{}: {e}", path.display());
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder).map_err(failed)?;
    let mut file =
        tempfile::Builder::new().prefix(".macdraft-").tempfile_in(folder).map_err(failed)?;
    file.write_all(book.to_text().as_bytes()).map_err(failed)?;
    file.persist(path).map(drop).map_err(|e| failed(e.error))
}

impl Workspace {
    fn own_book(&self) -> Option<Arc<TagBook>> {
        let mut tags = lock(&self.inner.tags);
        if let Some(own) = &tags.own {
            return own.clone();
        }
        let path = file(self.settings()).filter(|path| path.exists());
        let own = match path.map(|path| read(&path)) {
            None => None,
            Some(Ok((book, problems))) => {
                tags.problems = problems;
                Some(Arc::new(book))
            }
            Some(Err(problem)) => {
                tags.problems = vec![problem];
                None
            }
        };
        tags.own = Some(own.clone());
        own
    }

    fn pack_book(&self, library: &Arc<Library>) -> Arc<TagBook> {
        let mut tags = lock(&self.inner.tags);
        if let Some((known, book)) = &tags.packs {
            if Arc::ptr_eq(known, library) {
                return book.clone();
            }
        }
        let book = Arc::new(TagBook::of_packs(library));
        tags.packs = Some((library.clone(), book.clone()));
        book
    }

    /// The book the library uses: the own one, or that of the packs.
    pub fn tag_book(&self) -> Arc<TagBook> {
        match self.settings().tags_mode() {
            TagsMode::Own => self.own_book().unwrap_or_default(),
            TagsMode::Packs => {
                self.library().map(|library| self.pack_book(&library)).unwrap_or_default()
            }
        }
    }

    /// The own book, if there is one.
    pub fn own_tags(&self) -> Option<Arc<TagBook>> {
        self.own_book()
    }

    /// What could not be read or written.
    pub fn tag_problems(&self) -> Vec<String> {
        self.own_book();
        lock(&self.inner.tags).problems.clone()
    }

    /// Tags with the number of their objects in the packs, of the book the library uses.
    pub fn tag_counts(&self, pack: Option<&str>) -> Vec<(String, usize)> {
        let Some(library) = self.library() else { return Vec::new() };
        browse::tags(&library, &self.tag_book(), pack)
    }

    /// All objects of the packs that fit a search, for giving them tags.
    pub fn objects(&self, search: &str, pack: Option<&str>) -> Choices {
        let Some(library) = self.library() else { return Choices::default() };
        let query = browse::Query {
            search: search.to_owned(),
            pack: pack.map(str::to_owned),
            ..Default::default()
        };
        browse::textures(&library, Category::Objects, &query)
    }

    /// The texture paths of the filter, nothing for an empty one.
    pub(crate) fn tagged(
        &self,
        filter: &TagFilter,
    ) -> Option<Arc<std::collections::BTreeSet<String>>> {
        (!filter.is_empty())
            .then(|| Arc::new(self.tag_book().files(filter.set.as_deref(), &filter.tags)))
    }

    /// Changes the own book, which starts empty, and writes it. Returns whether it has changed.
    pub fn change_own_tags(
        &self,
        change: impl FnOnce(&mut TagBook) -> bool,
    ) -> Result<bool, String> {
        let mut book = self.own_book().map(|book| (*book).clone()).unwrap_or_default();
        if !change(&mut book) {
            return Ok(false);
        }
        self.store(book)?;
        Ok(true)
    }

    /// Makes the tags of the packs the own ones.
    pub fn copy_pack_tags(&self) -> Result<(), String> {
        let book = self.library().map(|library| self.pack_book(&library)).unwrap_or_default();
        self.store((*book).clone())
    }

    /// Makes the tags of a file the own ones, such as those the original keeps. Returns what could
    /// not be used, which is kept with the problems as well.
    pub fn import_tags(&self, path: &Path) -> Result<Vec<String>, String> {
        let (book, problems) = read(path)?;
        self.store(book)?;
        lock(&self.inner.tags).problems.extend(problems.iter().cloned());
        Ok(problems)
    }

    /// Writes the own tags into a file.
    pub fn export_tags(&self, path: &Path) -> Result<(), String> {
        let book = self.own_book().unwrap_or_default();
        write(path, &book)
    }

    fn store(&self, book: TagBook) -> Result<(), String> {
        let path = file(self.settings());
        let result = match &path {
            Some(path) => write(path, &book),
            None => Err("there is no folder for the settings".to_owned()),
        };
        let mut tags = lock(&self.inner.tags);
        // Kept for this session even if it could not be written.
        tags.own = Some(Some(Arc::new(book)));
        tags.problems = result.clone().err().into_iter().collect();
        result
    }
}
