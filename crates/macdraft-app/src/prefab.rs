//! Prefabs (REQ-038): chosen elements are kept as a file in a set of macDraft's own folder, and
//! put into maps again as groups. Further folders, such as that of the original, are read too.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use macdraft_core::edit::{Prefab, MAX_PREFAB_BYTES, PREFAB_EXTENSION};
use macdraft_core::variant::Vec2;

use crate::placing::{snapped, Kind};
use crate::session::Session;
use crate::settings::Settings;
use crate::workspace::{lock, Workspace};

/// The folder in that of the settings.
const FOLDER: &str = "prefabs";
/// More files are not listed.
const MOST_FILES: usize = 10_000;
/// Longest name of a set or prefab, in characters.
const LONGEST_NAME: usize = 100;

/// A prefab file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefabEntry {
    pub set: String,
    pub name: String,
    pub file: PathBuf,
    /// In macDraft's own folder: it can be forgotten.
    pub is_own: bool,
}

/// All prefab files, by set and name, and folders that cannot be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrefabShelf {
    pub prefabs: Vec<PrefabEntry>,
    pub problems: Vec<String>,
}

/// What is known of the prefab at the pointer.
#[derive(Debug, Clone, PartialEq)]
pub struct PrefabNotes {
    pub elements: usize,
    /// Free-standing doors, which are left out.
    pub doors: usize,
    /// What could not be understood.
    pub issues: Vec<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PrefabProblem {
    #[error("there is no folder for prefabs")]
    NoFolder,
    #[error("the name cannot be used")]
    BadName,
    #[error("a prefab of this name exists in the set")]
    Exists,
    #[error("nothing chosen can be part of a prefab")]
    Nothing,
    #[error("{0}")]
    File(String),
}

/// The prefab at the pointer.
#[derive(Debug, Clone)]
pub(crate) struct PrefabPlacing {
    pub(crate) file: PathBuf,
    pub(crate) prefab: Arc<Prefab>,
    /// Of the box around it, once the images are known.
    pub(crate) middle: Option<Vec2>,
}

impl PrefabPlacing {
    /// Shows the prefab with its middle at the pointer.
    pub(crate) fn show(&self, level: &mut macdraft_core::map::Level, pointer: Vec2) {
        if let Some(middle) = self.middle {
            self.prefab.show(level, pointer - middle);
        }
    }
}

/// macDraft's own folder.
fn own_folder(settings: &Settings) -> Option<PathBuf> {
    Some(settings.folder()?.join(FOLDER))
}

/// Whether a name can be that of a folder or file everywhere.
fn is_usable(name: &str) -> bool {
    let forbidden = |c: char| c.is_control() || matches!(c, '/' | '\\' | ':');
    !name.is_empty()
        && name.trim() == name
        && !name.starts_with('.')
        && name.chars().count() <= LONGEST_NAME
        && !name.contains(forbidden)
}

fn is_prefab(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == PREFAB_EXTENSION)
}

/// Prefabs of a folder: files in subfolders belong to the set of that name, files in the folder
/// itself to the set named like the folder.
fn scan(folder: &Path, is_own: bool, shelf: &mut PrefabShelf) {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(_) if is_own && !folder.exists() => return,
        Err(error) => {
            shelf.problems.push(format!("{}: {error}", folder.display()));
            return;
        }
    };
    let folder_name = folder.file_name().map(|name| name.to_string_lossy().into_owned());
    let add = |set: &str, file: PathBuf, shelf: &mut PrefabShelf| {
        let Some(name) = file.file_stem().map(|name| name.to_string_lossy().into_owned()) else {
            return;
        };
        if shelf.prefabs.len() < MOST_FILES {
            shelf.prefabs.push(PrefabEntry { set: set.to_owned(), name, file, is_own });
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            let set = entry.file_name().to_string_lossy().into_owned();
            let Ok(files) = fs::read_dir(&path) else {
                shelf.problems.push(format!("{}: cannot be read", path.display()));
                continue;
            };
            for file in files.flatten().map(|file| file.path()).filter(|file| is_prefab(file)) {
                add(&set, file, shelf);
            }
        } else if is_prefab(&path) {
            add(folder_name.as_deref().unwrap_or_default(), path, shelf);
        }
    }
}

impl Workspace {
    /// The prefabs of macDraft's own folder and of the further folders, by set and name.
    pub fn prefabs(&self) -> PrefabShelf {
        let settings = self.settings();
        let mut shelf = PrefabShelf::default();
        if let Some(folder) = own_folder(settings) {
            scan(&folder, true, &mut shelf);
        }
        for folder in settings.prefab_folders() {
            scan(Path::new(&folder.path), false, &mut shelf);
        }
        if shelf.prefabs.len() >= MOST_FILES {
            shelf.problems.push(format!("Only {MOST_FILES} prefabs are listed."));
        }
        shelf
            .prefabs
            .sort_by(|a, b| (&a.set, &a.name, !a.is_own).cmp(&(&b.set, &b.name, !b.is_own)));
        shelf
    }

    /// Deletes a prefab of macDraft's own folder.
    pub fn forget_prefab(&self, file: &Path) -> Result<(), PrefabProblem> {
        let own = own_folder(self.settings()).ok_or(PrefabProblem::NoFolder)?;
        let own = fs::canonicalize(own).map_err(|e| PrefabProblem::File(e.to_string()))?;
        let file = fs::canonicalize(file).map_err(|e| PrefabProblem::File(e.to_string()))?;
        if !file.starts_with(&own) || !is_prefab(&file) {
            return Err(PrefabProblem::File(format!(
                "{} is not in macDraft's folder",
                file.display()
            )));
        }
        fs::remove_file(&file).map_err(|e| PrefabProblem::File(format!("{}: {e}", file.display())))
    }
}

/// Reads a prefab file, which may come from anywhere.
fn read(file: &Path) -> Result<Prefab, PrefabProblem> {
    let failed = |reason: String| PrefabProblem::File(format!("{}: {reason}", file.display()));
    let size = fs::metadata(file).map_err(|e| failed(e.to_string()))?.len();
    if size > MAX_PREFAB_BYTES as u64 {
        return Err(failed(format!("larger than {} MiB", MAX_PREFAB_BYTES >> 20)));
    }
    let bytes = fs::read(file).map_err(|e| failed(e.to_string()))?;
    Prefab::read(&bytes).map_err(|e| failed(e.to_string()))
}

impl Session {
    /// Whether the pointer places prefabs.
    pub(crate) fn places_prefabs(&self) -> bool {
        let editing = &lock(&self.shared.state).editing;
        editing.focus == Some(Kind::Prefabs) && editing.prefab.is_some()
    }

    /// Makes a prefab of the chosen elements in a set of macDraft's folder, and makes them one
    /// group (DEC-047). Returns how many were left out because a prefab cannot have them.
    pub fn make_prefab(&self, set: &str, name: &str) -> Result<usize, PrefabProblem> {
        if !is_usable(set) || !is_usable(name) {
            return Err(PrefabProblem::BadName);
        }
        let settings = self.shared.workspace.settings();
        let folder = own_folder(settings).ok_or(PrefabProblem::NoFolder)?.join(set);
        let map = self.shared.map();
        let (chosen, index) = {
            let state = lock(&self.shared.state);
            (state.editing.chosen.clone(), state.status.level)
        };
        let editor = index.and_then(|index| macdraft_core::edit::Editor::new(&map, index));
        let made = editor.as_ref().and_then(|editor| editor.prefab(&chosen));
        let Some((prefab, left_out)) = made else { return Err(PrefabProblem::Nothing) };
        let file = folder.join(format!("{name}.{PREFAB_EXTENSION}"));
        let failed = |e: std::io::Error| PrefabProblem::File(format!("{}: {e}", file.display()));
        fs::create_dir_all(&folder).map_err(failed)?;
        let mut written = match fs::OpenOptions::new().write(true).create_new(true).open(&file) {
            Ok(written) => written,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(PrefabProblem::Exists)
            }
            Err(e) => return Err(failed(e)),
        };
        if let Err(e) =
            written.write_all(prefab.to_text().as_bytes()).and_then(|()| written.sync_all())
        {
            drop(written);
            _ = fs::remove_file(&file);
            return Err(failed(e));
        }
        if let Some(editor) = editor {
            self.shared.perform(editor.group(&chosen), chosen.clone());
        }
        Ok(left_out)
    }

    /// Hangs a prefab at the pointer, or none. Takes the place of an object or line at the
    /// pointer.
    pub fn choose_prefab(
        &self,
        file: Option<PathBuf>,
    ) -> Result<Option<PrefabNotes>, PrefabProblem> {
        let Some(file) = file else {
            self.stop_prefab();
            return Ok(None);
        };
        let prefab = read(&file)?;
        let notes = PrefabNotes {
            elements: prefab.len(),
            doors: prefab.doors,
            issues: prefab.issues.iter().map(ToString::to_string).collect(),
        };
        _ = self.stop_placing();
        self.shared.choose(Vec::new());
        {
            let editing = &mut lock(&self.shared.state).editing;
            editing.prefab = Some(PrefabPlacing { file, prefab: Arc::new(prefab), middle: None });
        }
        self.find_middle();
        self.shared.prepare_again();
        Ok(Some(notes))
    }

    /// The file of the prefab at the pointer.
    pub fn chosen_prefab(&self) -> Option<PathBuf> {
        lock(&self.shared.state).editing.prefab.as_ref().map(|placing| placing.file.clone())
    }

    /// Takes the prefab away from the pointer. Returns whether there was one.
    pub(crate) fn stop_prefab(&self) -> bool {
        let was_there = {
            let editing = &mut lock(&self.shared.state).editing;
            let was_there = editing.prefab.take().is_some();
            if was_there {
                editing.pointer = None;
            }
            was_there
        };
        if was_there {
            self.shared.prepare_again();
        }
        was_there
    }

    /// The middle needs the sizes of the images.
    fn find_middle(&self) {
        let mut state = lock(&self.shared.state);
        let images = state.images.as_ref().map(|(_, images)| images.clone());
        let Some(placing) = state.editing.prefab.as_mut() else { return };
        if placing.middle.is_none() {
            placing.middle = images.and_then(|images| placing.prefab.middle(images.as_ref()));
        }
    }

    /// Moves the prefab with the pointer, at a point of the window.
    pub(crate) fn hover_prefab(&self, at: Option<Vec2>, invert: bool) {
        self.find_middle();
        let snaps = self.shared.workspace.settings().snaps() != invert;
        {
            let mut state = lock(&self.shared.state);
            let position = at.map(|at| state.view.map_position(at));
            let pointer = position.map(|at| if snaps { snapped(at) } else { at });
            if state.editing.pointer == pointer {
                return;
            }
            state.editing.pointer = pointer;
        }
        self.shared.prepare_again();
    }

    /// Puts the prefab at the pointer into the map, as a group of its own. Returns whether the
    /// map has changed.
    pub fn place_prefab(&self, at: Vec2, invert: bool) -> bool {
        if !self.places_prefabs() {
            return false;
        }
        self.hover_prefab(Some(at), invert);
        let (pointer, placing) = {
            let editing = &lock(&self.shared.state).editing;
            (editing.pointer, editing.prefab.clone())
        };
        let Some((pointer, placing)) = pointer.zip(placing) else { return false };
        let Some(middle) = placing.middle else { return false };
        let shift = pointer - middle;
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| macdraft_core::edit::Editor::new(&map, level));
        let library = self.shared.workspace.library().unwrap_or_default();
        let Some(editor) = editor else { return false };
        let (edit, _) = editor.insert_prefab(&library, &placing.prefab, shift);
        // The new elements are not chosen: the next copy hangs at the pointer.
        self.shared.perform(edit, Vec::new())
    }

    /// Takes the chosen elements out of their groups. Returns whether the map has changed.
    pub fn separate_chosen(&self) -> bool {
        let chosen = lock(&self.shared.state).editing.chosen.clone();
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let editor = level.and_then(|level| macdraft_core::edit::Editor::new(&map, level));
        let Some(editor) = editor else { return false };
        self.shared.perform(editor.separate(&chosen), chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_names_are_used() {
        for name in ["Tavern", "Wald und Wiese", "ü"] {
            assert!(is_usable(name), "{name}");
        }
        let long = "x".repeat(LONGEST_NAME + 1);
        for name in ["", " a", "a ", ".", "..", ".hidden", "a/b", "a\\b", "a:b", "a\nb", &long] {
            assert!(!is_usable(name), "{name:?}");
        }
    }
}
