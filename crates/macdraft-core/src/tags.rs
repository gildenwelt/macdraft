//! Tags of objects and sets of tags (REQ-039): those of the packs, or a complete book of the
//! user's own that takes their place, as the original keeps it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::library::Library;

/// Larger files are not read.
pub const MAX_TAG_BYTES: usize = 16 << 20;
/// More tagged objects and tags of sets are not read.
pub const MAX_TAG_ENTRIES: usize = 100_000;
/// Longest name of a tag or set, in characters.
const LONGEST_NAME: usize = 100;

/// Tags with the texture paths of their objects, and sets with their tags.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TagBook {
    pub tags: BTreeMap<String, BTreeSet<String>>,
    pub sets: BTreeMap<String, BTreeSet<String>>,
}

#[derive(Debug, thiserror::Error)]
pub enum TagError {
    #[error("the file is larger than {} MiB", MAX_TAG_BYTES >> 20)]
    TooLarge,
    #[error("the file is not valid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the file has no tags")]
    NoTags,
    #[error("the file has more than {MAX_TAG_ENTRIES} entries")]
    TooMany,
}

/// Whether a text can be the name of a tag or set.
pub fn is_tag_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.trim() == name
        && name.chars().count() <= LONGEST_NAME
        && !name.contains(char::is_control)
}

impl TagBook {
    /// The tags and sets of all packs together.
    pub fn of_packs(library: &Library) -> Self {
        let mut book = Self::default();
        for pack in library.packs() {
            for (tag, files) in &pack.tags {
                book.tags.entry(tag.clone()).or_default().extend(files.iter().cloned());
            }
            for (set, tags) in &pack.tag_sets {
                book.sets.entry(set.clone()).or_default().extend(tags.iter().cloned());
            }
        }
        book
    }

    /// Reads a file, which may come from anywhere. Returns what could not be used as well.
    pub fn read(bytes: &[u8]) -> Result<(Self, Vec<String>), TagError> {
        if bytes.len() > MAX_TAG_BYTES {
            return Err(TagError::TooLarge);
        }
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let value: Value = serde_json::from_slice(bytes).or_else(|error| {
            serde_json::from_slice(&crate::pack::without_trailing_commas(bytes)).map_err(|_| error)
        })?;
        let Some(object) = value.as_object() else { return Err(TagError::NoTags) };
        let Some(tags) = object.get("tags").and_then(Value::as_object) else {
            return Err(TagError::NoTags);
        };
        let mut problems = Vec::new();
        let mut count = 0;
        let mut lists = |key: &str, value: Option<&Value>| {
            let mut read = BTreeMap::new();
            let entries = value.and_then(Value::as_object).into_iter().flatten();
            for (name, items) in entries {
                if !is_tag_name(name) {
                    problems.push(format!("{key}: \"{name}\" cannot be a name"));
                    continue;
                }
                let Some(items) = items.as_array() else {
                    problems.push(format!("{key}/{name}: expected a list"));
                    continue;
                };
                count += items.len();
                let texts = items.iter().filter_map(Value::as_str).map(str::to_owned);
                let texts: BTreeSet<String> = texts.collect();
                if texts.len() < items.len() {
                    problems.push(format!("{key}/{name}: entries that are no texts are left out"));
                }
                read.insert(name.clone(), texts);
            }
            read
        };
        let tags = lists("tags", Some(&Value::Object(tags.clone())));
        let sets = lists("sets", object.get("sets"));
        if count > MAX_TAG_ENTRIES {
            return Err(TagError::TooMany);
        }
        for key in object.keys().filter(|key| !["tags", "sets"].contains(&key.as_str())) {
            problems.push(format!("{key}: unknown field"));
        }
        Ok((Self { tags, sets }, problems))
    }

    /// The text of the file, in the layout of the original.
    pub fn to_text(&self) -> String {
        let lists = |lists: &BTreeMap<String, BTreeSet<String>>| {
            let entries = lists.iter().map(|(name, items)| {
                (name.clone(), Value::Array(items.iter().cloned().map(Value::from).collect()))
            });
            Value::Object(entries.collect::<Map<String, Value>>())
        };
        let mut file = Map::new();
        file.insert("tags".into(), lists(&self.tags));
        file.insert("sets".into(), lists(&self.sets));
        crate::json::write(&Value::Object(file))
    }

    /// The texture paths that have one of the tags, or one of the tags of the set.
    pub fn files(&self, set: Option<&str>, tags: &[String]) -> BTreeSet<String> {
        let of_set = set.and_then(|set| self.sets.get(set)).into_iter().flatten();
        let wanted = of_set.chain(tags);
        wanted.filter_map(|tag| self.tags.get(tag)).flatten().cloned().collect()
    }

    /// Adds an empty tag. Returns whether it is new.
    pub fn add_tag(&mut self, name: &str) -> bool {
        is_tag_name(name) && !self.tags.contains_key(name) && {
            self.tags.insert(name.to_owned(), BTreeSet::new());
            true
        }
    }

    /// Takes a tag away, also from the sets.
    pub fn remove_tag(&mut self, name: &str) -> bool {
        let was_there = self.tags.remove(name).is_some();
        for tags in self.sets.values_mut() {
            tags.remove(name);
        }
        was_there
    }

    /// Gives an object a tag or takes it away. Returns whether that changed anything.
    pub fn set_tagged(&mut self, tag: &str, file: &str, on: bool) -> bool {
        let Some(files) = self.tags.get_mut(tag) else { return false };
        if on {
            files.len() < MAX_TAG_ENTRIES && files.insert(file.to_owned())
        } else {
            files.remove(file)
        }
    }

    /// Adds an empty set. Returns whether it is new.
    pub fn add_set(&mut self, name: &str) -> bool {
        is_tag_name(name) && !self.sets.contains_key(name) && {
            self.sets.insert(name.to_owned(), BTreeSet::new());
            true
        }
    }

    pub fn remove_set(&mut self, name: &str) -> bool {
        self.sets.remove(name).is_some()
    }

    /// Puts a tag into a set or takes it out. Only known tags can be in a set.
    pub fn set_in_set(&mut self, set: &str, tag: &str, on: bool) -> bool {
        if on && !self.tags.contains_key(tag) {
            return false;
        }
        let Some(tags) = self.sets.get_mut(set) else { return false };
        if on {
            tags.insert(tag.to_owned())
        } else {
            tags.remove(tag)
        }
    }
}
