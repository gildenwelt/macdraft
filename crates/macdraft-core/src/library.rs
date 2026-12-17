//! All packs the user has made available (REQ-002).

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use walkdir::WalkDir;

use crate::map::PackEntry;
use crate::pack::{self, Pack, PackError};
use crate::texture::{Source, TextureRef};

#[derive(Debug, Default)]
pub struct Library {
    packs: Vec<Arc<Pack>>,
    /// Pack id to the positions of all packs with it, newest version first, then the shortest file
    /// name (DEC-015).
    by_id: BTreeMap<String, Vec<usize>>,
    /// Pack id to the pack chosen by the user.
    preferred: BTreeMap<String, usize>,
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
        Self::rescan(&Self::default(), folders)
    }

    /// Like `scan`, but packs that have not changed since the previous search are not read again.
    /// Choices of the user are not taken over.
    pub fn rescan<P: AsRef<Path>>(previous: &Self, folders: &[P]) -> Self {
        let known: BTreeMap<&Path, &Arc<Pack>> =
            previous.packs.iter().map(|pack| (pack.file.as_path(), pack)).collect();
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
                    if let Some(pack) = known.get(path).filter(|pack| pack.is_current()) {
                        library.add(Arc::clone(pack));
                        continue;
                    }
                    match Pack::open(path) {
                        Ok(pack) => library.add(Arc::new(pack)),
                        Err(error) => library.damaged.push((path.to_owned(), error)),
                    }
                }
            }
        }
        for group in library.by_id.values_mut() {
            group.sort_by_key(|i| {
                let pack = &library.packs[*i];
                // Variants of a pack often differ only by an addition to the file name.
                let name_length = pack.file.file_name().map_or(0, |name| name.len());
                (Reverse(version_key(&pack.description.version)), name_length)
            });
        }
        library
    }

    /// Whether both have the same packs and the same choices, so that maps look the same.
    pub fn is_same(&self, other: &Self) -> bool {
        self.packs.len() == other.packs.len()
            && self.packs.iter().zip(&other.packs).all(|(a, b)| Arc::ptr_eq(a, b))
            && self.preferred == other.preferred
    }

    fn add(&mut self, pack: Arc<Pack>) {
        self.by_id.entry(pack.id().to_owned()).or_default().push(self.packs.len());
        self.packs.push(pack);
    }

    pub fn packs(&self) -> &[Arc<Pack>] {
        &self.packs
    }

    /// The pack chosen by the user, else the newest one.
    pub fn pack(&self, id: &str) -> Option<&Pack> {
        let chosen = self.preferred.get(id).or_else(|| self.by_id.get(id)?.first())?;
        Some(&self.packs[*chosen])
    }

    /// Groups of packs that share an id, newest version first.
    pub fn conflicts(&self) -> impl Iterator<Item = Vec<&Pack>> {
        let groups = self.by_id.values().filter(|group| group.len() > 1);
        groups.map(|group| group.iter().map(|i| &*self.packs[*i]).collect())
    }

    /// Whether the user has chosen this file for its pack id.
    pub fn is_preferred(&self, pack: &Pack) -> bool {
        self.preferred.get(pack.id()).is_some_and(|i| self.packs[*i].file == pack.file)
    }

    /// Uses this file first for its pack id. Returns `false` if it is not part of the library.
    pub fn prefer(&mut self, file: &Path) -> bool {
        let Some(at) = self.packs.iter().position(|pack| pack.file == file) else { return false };
        self.preferred.insert(self.packs[at].id().to_owned(), at);
        true
    }

    /// Finds the pack that holds a texture. Of several packs with the same id, the first one that
    /// contains the file is used: the one chosen by the user, then those that match the entry in the
    /// map by name and version, only version or only name, then the others from new to old
    /// (DEC-015).
    ///
    /// Embedded images are no concern of the library.
    pub fn resolve(
        &self,
        texture: &TextureRef,
        noted: Option<&PackEntry>,
    ) -> Result<&Pack, Missing> {
        match texture.source() {
            Source::Pack(id) => {
                let group = self.by_id.get(id).ok_or(Missing::Pack)?;
                let preferred = self.preferred.get(id);
                let noted = noted.map(|entry| (version_key(&entry.version), entry.name.as_str()));
                let rank = |i: usize| {
                    let found = &self.packs[i].description;
                    let (is_version, is_name) = noted.as_ref().map_or((false, false), |noted| {
                        (version_key(&found.version) == noted.0, found.name == noted.1)
                    });
                    Reverse((preferred == Some(&i), is_version, is_name))
                };
                let mut order = group.clone();
                // Stable: within a rank the newest stays first.
                order.sort_by_key(|i| rank(*i));
                let mut packs = order.into_iter().map(|i| &*self.packs[i]);
                packs.find(|pack| pack.contains(texture.path())).ok_or(Missing::File)
            }
            Source::BuiltIn => Err(Missing::BuiltIn),
            Source::Embedded(_) | Source::Unknown => Err(Missing::Unknown),
        }
    }
}

/// The numbers of a version, for comparison. Authors write both `1.5` and `1,5`.
fn version_key(version: &str) -> Vec<u64> {
    let parts = version.split(|c: char| !c.is_ascii_digit()).filter(|part| !part.is_empty());
    let mut key: Vec<u64> = parts.map(|part| part.parse().unwrap_or(u64::MAX)).collect();
    while key.last() == Some(&0) {
        key.pop();
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        assert!(version_key("3.10") > version_key("3.9"));
        assert_eq!(version_key("1,0"), version_key("1"));
        assert!(version_key("0,8") < version_key("1"));
    }
}
