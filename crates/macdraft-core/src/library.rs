//! All packs the user has made available (REQ-002).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use walkdir::WalkDir;

use crate::pack::{self, Pack, PackError};
use crate::texture::{Source, TextureRef};

#[derive(Debug, Default)]
pub struct Library {
    packs: Vec<Pack>,
    /// Pack id to the positions of all packs with it. The first one is used.
    by_id: BTreeMap<String, Vec<usize>>,
    pub damaged: Vec<(PathBuf, PackError)>,
    /// Folders that could not be searched.
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// The pack is not in the library.
    Pack,
    /// The pack is there, but without this file.
    File,
    /// Artwork of the original program (DEC-004).
    BuiltIn,
    /// The path is of no known kind, or the map has no such embedded image.
    Unknown,
}

impl Library {
    /// Searches the folders and their subfolders. Never fails as a whole.
    pub fn scan<P: AsRef<Path>>(folders: &[P]) -> Self {
        let mut library = Self::default();
        let mut seen = HashSet::new();
        for folder in folders {
            for item in WalkDir::new(folder).follow_links(true).sort_by_file_name() {
                let item = match item {
                    Ok(item) => item,
                    Err(error) => {
                        library.unreadable.push(error.to_string());
                        continue;
                    }
                };
                let path = item.path();
                // macOS stores attributes in "._" files on foreign volumes.
                let is_pack = item.file_type().is_file()
                    && path.extension().is_some_and(|e| e.eq_ignore_ascii_case(pack::EXTENSION))
                    && !item.file_name().to_string_lossy().starts_with("._");
                let real = path.canonicalize().unwrap_or_else(|_| path.to_owned());
                if is_pack && seen.insert(real) {
                    match Pack::open(path) {
                        Ok(pack) => library.add(pack),
                        Err(error) => library.damaged.push((path.to_owned(), error)),
                    }
                }
            }
        }
        library
    }

    fn add(&mut self, pack: Pack) {
        self.by_id.entry(pack.id().to_owned()).or_default().push(self.packs.len());
        self.packs.push(pack);
    }

    pub fn packs(&self) -> &[Pack] {
        &self.packs
    }

    pub fn pack(&self, id: &str) -> Option<&Pack> {
        Some(&self.packs[*self.by_id.get(id)?.first()?])
    }

    /// Groups of packs that share an id. The first of each group is used.
    pub fn conflicts(&self) -> impl Iterator<Item = Vec<&Pack>> {
        let groups = self.by_id.values().filter(|group| group.len() > 1);
        groups.map(|group| group.iter().map(|i| &self.packs[*i]).collect())
    }

    /// Uses this file for its pack id. Returns `false` if it is not part of the library.
    pub fn prefer(&mut self, file: &Path) -> bool {
        for group in self.by_id.values_mut() {
            if let Some(at) = group.iter().position(|i| self.packs[*i].file == file) {
                group.swap(0, at);
                return true;
            }
        }
        false
    }

    /// Finds the pack that holds a texture. Embedded images are no concern of the library.
    pub fn resolve(&self, texture: &TextureRef) -> Result<&Pack, Missing> {
        match texture.source() {
            Source::Pack(id) => {
                let pack = self.pack(id).ok_or(Missing::Pack)?;
                pack.contains(texture.path()).then_some(pack).ok_or(Missing::File)
            }
            Source::BuiltIn => Err(Missing::BuiltIn),
            Source::Embedded(_) | Source::Unknown => Err(Missing::Unknown),
        }
    }
}
