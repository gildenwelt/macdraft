//! Prefabs: chosen elements kept in a file of their own and put into maps again (REQ-038).

use serde_json::{Map, Value};

use super::{list_packs, Counter, Edit, Editor, Grouping, Motion, Places};
use crate::library::Library;
use crate::map::{Element, Issue, IssueKind, Level, List, Place};
use crate::pick;
use crate::scene::Assets;
use crate::variant::Vec2;

/// Larger files are not read.
pub const MAX_PREFAB_BYTES: usize = 16 << 20;
/// More elements are not read.
pub const MAX_PREFAB_ELEMENTS: usize = 10_000;
pub const PREFAB_EXTENSION: &str = "dungeondraft_prefab";

/// Lists of a prefab file with their keys in a level, in the order the original writes them.
const LISTS: [(&str, List); 4] = [
    ("objects", List::Objects),
    ("pattern_shapes", List::Patterns),
    ("pathways", List::Paths),
    ("lights", List::Lights),
];
/// Roofs come last, after free-standing doors.
const ROOFS: &str = "roofs";
/// Free-standing doors.
const DOORS: &str = "portals";
/// Marks text copied to the clipboard of the original, which has the same lists.
const CLIPBOARD: &str = "dungeondraft_clipboard";

#[derive(Debug, Clone)]
pub struct Prefab {
    /// The elements, read like those of a level.
    level: Level,
    /// Their fields under the keys of a level.
    document: Value,
    /// Free-standing doors, which cannot be placed yet.
    pub doors: usize,
    /// What could not be understood, with paths in the file.
    pub issues: Vec<Issue>,
}

#[derive(Debug, thiserror::Error)]
pub enum PrefabError {
    #[error("the file is larger than {} MiB", MAX_PREFAB_BYTES >> 20)]
    TooLarge,
    #[error("the file is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the file is not a prefab")]
    NotAPrefab,
    #[error("the prefab has more than {MAX_PREFAB_ELEMENTS} elements")]
    TooMany,
    #[error("the prefab has nothing that can be placed")]
    Empty,
}

impl Prefab {
    /// Reads a file, which may come from anywhere.
    pub fn read(bytes: &[u8]) -> Result<Self, PrefabError> {
        if bytes.len() > MAX_PREFAB_BYTES {
            return Err(PrefabError::TooLarge);
        }
        let Value::Object(fields) = serde_json::from_slice(bytes)? else {
            return Err(PrefabError::NotAPrefab);
        };
        let mut level = Map::new();
        let mut issues = Vec::new();
        let mut doors = 0;
        let mut count = 0;
        let mut issue = |path: &str, kind| issues.push(Issue { path: path.to_owned(), kind });
        for (key, value) in fields {
            let list = LISTS.iter().find(|(known, _)| *known == key).map(|(_, list)| *list);
            let list = list.or_else(|| (key == ROOFS).then_some(List::Roofs));
            match (list, value) {
                (Some(list), Value::Array(items)) => {
                    count += items.len();
                    if count > MAX_PREFAB_ELEMENTS {
                        return Err(PrefabError::TooMany);
                    }
                    put(&mut level, list, Value::Array(items));
                }
                (None, Value::Array(items)) if key == DOORS => doors += items.len(),
                (None, _) if key == CLIPBOARD => {}
                (None, _) => issue(&key, IssueKind::UnknownField),
                (_, _) => issue(&key, IssueKind::InvalidValue { expected: "a list" }),
            }
        }
        let prefab = Self::of_level(Value::Object(level), doors, issues)?;
        if prefab.level.elements().next().is_none() {
            return Err(PrefabError::Empty);
        }
        Ok(prefab)
    }

    fn of_level(
        document: Value,
        doors: usize,
        mut issues: Vec<Issue>,
    ) -> Result<Self, PrefabError> {
        let (level, read) = Level::of_lists(&document).ok_or(PrefabError::NotAPrefab)?;
        issues
            .extend(read.into_iter().map(|issue| Issue { path: file_path(&issue.path), ..issue }));
        Ok(Self { level, document, doors, issues })
    }

    /// The text of the file, in the layout of the original.
    pub fn to_text(&self) -> String {
        let mut fields = Map::new();
        let list = |list: List| {
            let value = list.path().iter().try_fold(&self.document, |value, key| value.get(*key));
            value.filter(|value| value.as_array().is_some_and(|items| !items.is_empty())).cloned()
        };
        for (key, known) in LISTS {
            fields.extend(list(known).map(|value| (key.to_owned(), value)));
        }
        fields.extend(list(List::Roofs).map(|value| (ROOFS.to_owned(), value)));
        crate::json::write(&Value::Object(fields))
    }

    /// Everything that can be placed.
    pub fn elements(&self) -> impl Iterator<Item = Element<'_>> {
        self.level.elements()
    }

    pub fn len(&self) -> usize {
        self.elements().count()
    }

    pub fn is_empty(&self) -> bool {
        self.elements().next().is_none()
    }

    /// The middle of the box around everything, which follows the pointer.
    pub fn middle(&self, assets: &dyn Assets) -> Option<Vec2> {
        let boxes = self.elements().filter_map(|element| pick::bounds(element, assets));
        let (low, high) = boxes.reduce(|(low, high), (a, b)| {
            (Vec2::new(low.x.min(a.x), low.y.min(a.y)), Vec2::new(high.x.max(b.x), high.y.max(b.y)))
        })?;
        Some(low.lerp(high, 0.5))
    }

    /// Shows the elements moved by `shift` in a level, on top of their kind, without changing
    /// the map: for the prefab at the pointer.
    pub fn show(&self, level: &mut Level, shift: Vec2) {
        let motion = Motion::shift(shift);
        let mut moved = self.level.clone();
        let places: Vec<Place> = moved.elements().map(|element| element.place()).collect();
        // Locked elements of the prefab follow the pointer as well.
        moved.objects.iter_mut().for_each(|object| object.common.locked = false);
        moved.paths.iter_mut().for_each(|path| path.common.locked = false);
        moved.lights.iter_mut().for_each(|light| light.common.locked = false);
        moved.patterns.iter_mut().for_each(|pattern| pattern.common.locked = false);
        moved.roofs.roofs.iter_mut().for_each(|roof| roof.common.locked = false);
        moved.show_moved(&places, &motion);
        level.patterns.extend(moved.patterns);
        level.paths.extend(moved.paths);
        level.objects.extend(moved.objects);
        level.lights.extend(moved.lights);
        level.roofs.roofs.extend(moved.roofs.roofs);
    }
}

impl Editor<'_> {
    /// A prefab of the chosen elements, locked ones as well, and how many were left out
    /// because a prefab cannot have them: walls and texts.
    pub fn prefab(&self, places: &[Place]) -> Option<(Prefab, usize)> {
        let mut level = Map::new();
        let mut left_out = 0;
        let mut lists: Vec<(List, Vec<Value>)> = Vec::new();
        for (element, value) in self.with_values(places) {
            let list = element.place().list;
            if matches!(list, List::Walls | List::Texts) {
                left_out += 1;
                continue;
            }
            let mut value = value.clone();
            if let Some(fields) = value.as_object_mut() {
                // Each placed copy gets its own.
                fields.shift_remove("node_id");
                fields.shift_remove("prefab_id");
            }
            match lists.iter_mut().find(|(known, _)| *known == list) {
                Some((_, values)) => values.push(value),
                None => lists.push((list, vec![value])),
            }
        }
        for (list, values) in lists {
            put(&mut level, list, Value::Array(values));
        }
        let prefab = Prefab::of_level(Value::Object(level), 0, Vec::new()).ok()?;
        (!prefab.is_empty()).then_some((prefab, left_out))
    }

    /// Makes the chosen elements one group, as those of a placed prefab, after a prefab was made
    /// of them (DEC-047). Walls and texts stay out, as they do of the prefab.
    pub fn group(&self, places: &[Place]) -> Edit {
        let mut groups = Counter::new(self.map, "next_prefab_id", "prefab_id");
        let Some(group) = groups.next() else { return Edit::default() };
        let places: Vec<Place> = places
            .iter()
            .copied()
            .filter(|place| !matches!(place.list, List::Walls | List::Texts))
            .collect();
        let mut edit = self.each(&places, |_, fields| {
            fields.insert("prefab_id".into(), group.clone());
        });
        if !edit.changes.is_empty() {
            edit.changes.extend(groups.change());
        }
        edit
    }

    /// Takes the chosen elements out of their groups.
    pub fn separate(&self, places: &[Place]) -> Edit {
        self.each(places, |_, fields| _ = fields.shift_remove("prefab_id"))
    }

    /// Places a prefab moved by `shift` on top of everything, as one group with a new
    /// `prefab_id`, and lists its packs in the map. Returns the places of its elements.
    pub fn insert_prefab(&self, library: &Library, prefab: &Prefab, shift: Vec2) -> (Edit, Places) {
        let source = Editor { map: self.map, level: &prefab.level, document: &prefab.document };
        let all: Vec<Place> = prefab.elements().map(|element| element.place()).collect();
        let copies = self.copy_in(source.with_values(&all), &Motion::shift(shift), Grouping::One);
        let Some((mut edit, places)) = copies else { return (Edit::default(), Vec::new()) };
        if !edit.changes.is_empty() {
            let textures = prefab.elements().filter_map(|element| element.texture());
            edit.changes.extend(list_packs(self.map, library, textures));
        }
        (edit, places)
    }
}

/// Puts a list where a level has it.
fn put(level: &mut Map<String, Value>, list: List, items: Value) {
    match list.path() {
        [key] => _ = level.insert((*key).to_owned(), items),
        [outer, inner] => {
            let mut fields = Map::new();
            fields.insert((*inner).to_owned(), items);
            level.insert((*outer).to_owned(), Value::Object(fields));
        }
        _ => {}
    }
}

/// The path in a prefab file of something read from a level.
fn file_path(path: &str) -> String {
    let renamed = [("roofs/roofs", ROOFS), ("patterns", "pattern_shapes"), ("paths", "pathways")];
    for (level, file) in renamed {
        if path == level || path.starts_with(&format!("{level}/")) {
            return format!("{file}{}", &path[level.len()..]);
        }
    }
    path.to_owned()
}
