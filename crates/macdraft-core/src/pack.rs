//! Asset packs. Only the file table and the metadata are read (DEC-006). File contents are
//! read by position when needed (DEC-014).

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::texture::TextureRef;
use crate::variant::Color;

mod write;

pub use write::{
    new_id, thumbnail_place, write_archive, BuildError, Content, PackForm, PackSource, SourceFile,
    MAX_FILES,
};

pub const EXTENSION: &str = "dungeondraft_pack";

pub const ROOT: &str = "res://packs/";
const HEADER_SIZE: u64 = 88;
/// Path length, shortest path, offset, size and checksum.
const MIN_ENTRY_SIZE: u64 = 36;
const MAX_PATH: usize = 4096;
const MAX_METADATA: u64 = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PackError {
    #[error("the file cannot be read: {0}")]
    Io(#[from] std::io::Error),
    #[error("the file is not an asset pack")]
    NotAPack,
    #[error("archive version {0} is not supported")]
    UnsupportedVersion(u32),
    #[error("the archive is damaged: {0}")]
    Damaged(&'static str),
    #[error("the pack has no readable description")]
    NoDescription,
    #[error("the pack does not contain {0}")]
    NoSuchFile(String),
    #[error("the pack was changed after it was indexed")]
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub offset: u64,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct Pack {
    pub file: PathBuf,
    pub file_size: u64,
    modified: Option<SystemTime>,
    pub description: Description,
    entries: BTreeMap<String, Entry>,
    /// Default colour and kind, by full texture path.
    pub tilesets: BTreeMap<String, Tileset>,
    /// Default colour, by full texture path.
    pub wall_colors: BTreeMap<String, Color>,
    /// Tag to full texture paths.
    pub tags: BTreeMap<String, Vec<String>>,
    /// Files with the tag for recolourable objects.
    colorable: HashSet<String>,
    /// Set to tags.
    pub tag_sets: BTreeMap<String, Vec<String>>,
    /// Problems that affect only parts of the pack.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Description {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub keywords: String,
    /// Note of the author, shown but not enforced (DEC-005).
    pub allows_third_party: Option<bool>,
    pub color_overrides: Option<ColorOverrides>,
}

/// Thresholds for recolouring objects of this pack.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ColorOverrides {
    pub min_redness: f64,
    pub min_saturation: f64,
    pub red_tolerance: f64,
}

impl ColorOverrides {
    /// Used by packs without their own values.
    pub const DEFAULT: Self = Self { min_redness: 0.1, min_saturation: 0.0, red_tolerance: 0.04 };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tileset {
    pub name: String,
    pub custom_color: bool,
    pub color: Option<Color>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Objects,
    Terrain,
    Paths,
    Walls,
    Portals,
    Lights,
    Materials,
    Patterns,
    ColorablePatterns,
    SimpleTilesets,
    SmartTilesets,
    DoubleSmartTilesets,
    Caves,
    Roofs,
}

impl Category {
    /// The folder that holds the textures of the category, below the root of the pack.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Objects => "textures/objects/",
            Self::Terrain => "textures/terrain/",
            Self::Paths => "textures/paths/",
            Self::Walls => "textures/walls/",
            Self::Portals => "textures/portals/",
            Self::Lights => "textures/lights/",
            Self::Materials => "textures/materials/",
            Self::Patterns => "textures/patterns/normal/",
            Self::ColorablePatterns => "textures/patterns/colorable/",
            Self::SimpleTilesets => "textures/tilesets/simple/",
            Self::SmartTilesets => "textures/tilesets/smart/",
            Self::DoubleSmartTilesets => "textures/tilesets/smart_double/",
            Self::Caves => "textures/caves/",
            Self::Roofs => "textures/roofs/",
        }
    }

    /// The category of a main texture. Companion files and other files have none.
    pub fn of(inner: &str) -> Option<Self> {
        let rest = inner.strip_prefix("textures/")?;
        let (stem, extension) = rest.rsplit_once('/')?.1.rsplit_once('.')?;
        let stem = stem.to_lowercase();
        if !["png", "webp", "jpg", "jpeg"].contains(&extension.to_lowercase().as_str()) {
            return None;
        }
        let (category, is_main) = match rest.split('/').collect::<Vec<_>>()[..] {
            ["objects", ..] => (Self::Objects, true),
            ["terrain", ..] => (Self::Terrain, true),
            ["paths", ..] => (Self::Paths, true),
            ["walls", ..] => (Self::Walls, !stem.ends_with("end") && !stem.ends_with("pillar")),
            ["portals", ..] => (Self::Portals, true),
            ["lights", ..] => (Self::Lights, true),
            ["materials", ..] => (Self::Materials, !stem.contains("border")),
            ["patterns", "normal", ..] => (Self::Patterns, true),
            ["patterns", "colorable", ..] => (Self::ColorablePatterns, true),
            ["tilesets", "simple", ..] => (Self::SimpleTilesets, true),
            ["tilesets", "smart", ..] => (Self::SmartTilesets, true),
            ["tilesets", "smart_double", ..] => (Self::DoubleSmartTilesets, true),
            ["caves", ..] => (Self::Caves, stem == "floor"),
            ["roofs", ..] => (Self::Roofs, stem == "tiles"),
            _ => return None,
        };
        is_main.then_some(category)
    }
}

impl Pack {
    pub fn open(path: &Path) -> Result<Self, PackError> {
        let file = File::open(path)?;
        let info = file.metadata()?;
        let mut reader = BufReader::new(file);
        let mut problems = Vec::new();
        let entries = read_table(&mut reader, info.len(), &mut problems)?;

        let id = find_id(&entries, &mut problems).ok_or(PackError::NotAPack)?;
        let mut pack = Self {
            file: path.to_owned(),
            file_size: info.len(),
            modified: info.modified().ok(),
            description: Description::empty(id),
            entries,
            tilesets: BTreeMap::new(),
            wall_colors: BTreeMap::new(),
            tags: BTreeMap::new(),
            colorable: HashSet::new(),
            tag_sets: BTreeMap::new(),
            problems,
        };
        pack.read_description(&mut reader)?;
        pack.read_metadata(&mut reader);
        Ok(pack)
    }

    pub fn id(&self) -> &str {
        &self.description.id
    }

    /// Whether the file on disk is still the one that was indexed, judging by size and date.
    pub fn is_current(&self) -> bool {
        std::fs::metadata(&self.file).is_ok_and(|info| {
            info.len() == self.file_size
                && self.modified.is_some()
                && info.modified().ok() == self.modified
        })
    }

    /// The optional picture that describes the pack, still encoded.
    pub fn read_preview(&self) -> Result<Vec<u8>, PackError> {
        self.read(&format!("{}preview.png", self.root()))
    }

    /// The description as maps list it.
    pub fn manifest_entry(&self) -> Option<serde_json::Value> {
        let file = format!("{}pack.json", self.root());
        let file =
            if self.contains(&file) { file } else { format!("res://packs/{}.json", self.id()) };
        let mut entry: serde_json::Value = serde_json::from_slice(&self.read(&file).ok()?).ok()?;
        entry.as_object_mut()?.retain(|key, _| {
            [
                "name",
                "id",
                "version",
                "author",
                "keywords",
                "allow_3rd_party_mapping_software_to_read",
                "custom_color_overrides",
            ]
            .contains(&key.as_str())
        });
        // The identity decides, whatever the file says.
        entry["id"] = self.id().into();
        Some(entry)
    }

    /// Whether an object gets a colour of its own. `path` is complete.
    pub fn is_colorable(&self, path: &str) -> bool {
        path.contains("colorable") || self.colorable.contains(path)
    }

    pub fn contains(&self, path: &str) -> bool {
        self.entries.contains_key(path)
    }

    pub fn entries(&self) -> &BTreeMap<String, Entry> {
        &self.entries
    }

    /// The main textures of one category. Only the folder of the category is read, which is much
    /// faster than [`Self::textures`] in large packs.
    pub fn textures_of(&self, kind: Category) -> impl Iterator<Item = TextureRef> + '_ {
        let root = self.root();
        let start = format!("{root}{}", kind.folder());
        let paths =
            self.entries.range::<str, _>((Bound::Included(start.as_str()), Bound::Unbounded));
        paths.map(|(path, _)| path).take_while(move |path| path.starts_with(&start)).filter_map(
            move |path| {
                let is_kind = Category::of(path.strip_prefix(&root)?) == Some(kind);
                is_kind.then(|| TextureRef::new(path))
            },
        )
    }

    /// Main textures, without companion files such as wall ends.
    pub fn textures(&self) -> impl Iterator<Item = (Category, TextureRef)> + '_ {
        let root = self.root();
        self.entries.keys().filter_map(move |path| {
            Some((Category::of(path.strip_prefix(&root)?)?, TextureRef::new(path)))
        })
    }

    /// Reads one file. Fails if the archive is no longer the one that was indexed.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, PackError> {
        let entry = self.entries.get(path).ok_or_else(|| PackError::NoSuchFile(path.to_owned()))?;
        let mut file = File::open(&self.file)?;
        let info = file.metadata()?;
        if info.len() != self.file_size || info.modified().ok() != self.modified {
            return Err(PackError::Changed);
        }
        read_entry(&mut file, *entry)
    }

    fn root(&self) -> String {
        format!("{ROOT}{}/", self.id())
    }

    fn read_description(&mut self, reader: &mut (impl Read + Seek)) -> Result<(), PackError> {
        let outer = format!("{ROOT}{}.json", self.id());
        let inner = format!("{}pack.json", self.root());
        let found = [outer, inner]
            .iter()
            .find_map(|path| parse_object(reader, *self.entries.get(path)?).ok())
            .ok_or(PackError::NoDescription)?;
        self.description = Description::read(self.id().to_owned(), &found);
        if found.get("id").and_then(Value::as_str) != Some(self.id()) {
            self.problems.push("the id in the description differs from the folder name".into());
        }
        Ok(())
    }

    /// A broken metadata file disables only itself.
    fn read_metadata(&mut self, reader: &mut (impl Read + Seek)) {
        let root = self.root();
        let data = format!("{root}data/");
        let files: Vec<(String, Entry)> = self
            .entries
            .range(data.clone()..)
            .take_while(|(path, _)| path.starts_with(&data))
            .map(|(path, entry)| (path.clone(), *entry))
            .collect();
        for (path, entry) in files {
            let inner = &path[root.len()..];
            let extension = inner.rsplit_once('.').map_or("", |(_, e)| e);
            let is_tags = inner == "data/default.dungeondraft_tags";
            if !is_tags && !["dungeondraft_tileset", "dungeondraft_wall"].contains(&extension) {
                continue;
            }
            let object = match parse_object(reader, entry) {
                Ok(object) => object,
                Err(problem) => {
                    self.problems.push(format!("{inner}: {problem}"));
                    continue;
                }
            };
            if is_tags {
                self.tags = text_lists(object.get("tags"), &root);
                let colorable = self.tags.get("Colorable").into_iter().flatten();
                self.colorable = colorable.cloned().collect();
                self.tag_sets = text_lists(object.get("sets"), "");
                continue;
            }
            let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or_default();
            let target = format!("{root}{}", text("path"));
            if !self.entries.contains_key(&target) {
                self.problems.push(format!("{inner}: texture \"{}\" does not exist", text("path")));
                continue;
            }
            let color = Color::parse(text("color"));
            if extension == "dungeondraft_wall" {
                self.wall_colors.extend(color.map(|color| (target, color)));
            } else {
                let (name, custom_color) =
                    (text("name").to_owned(), text("type") == "custom_color");
                self.tilesets.insert(target, Tileset { name, custom_color, color });
            }
        }
    }
}

impl Description {
    fn empty(id: String) -> Self {
        let text = String::new;
        Self {
            id,
            name: text(),
            version: text(),
            author: text(),
            keywords: text(),
            allows_third_party: None,
            color_overrides: None,
        }
    }

    fn read(id: String, object: &Map<String, Value>) -> Self {
        // Some packs store the version as a number.
        let text = |key: &str| match object.get(key) {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => String::new(),
        };
        let overrides = object
            .get("custom_color_overrides")
            .filter(|o| o.get("enabled").and_then(Value::as_bool) == Some(true))
            .map(|o| {
                let number =
                    |key: &str, default| o.get(key).and_then(Value::as_f64).unwrap_or(default);
                ColorOverrides {
                    min_redness: number("min_redness", ColorOverrides::DEFAULT.min_redness),
                    min_saturation: number(
                        "min_saturation",
                        ColorOverrides::DEFAULT.min_saturation,
                    ),
                    red_tolerance: number("red_tolerance", ColorOverrides::DEFAULT.red_tolerance),
                }
            });
        Self {
            id,
            name: text("name"),
            version: text("version"),
            author: text("author"),
            keywords: text("keywords"),
            allows_third_party: object
                .get("allow_3rd_party_mapping_software_to_read")
                .and_then(Value::as_bool),
            color_overrides: overrides,
        }
    }
}

fn text_lists(value: Option<&Value>, prefix: &str) -> BTreeMap<String, Vec<String>> {
    let Some(object) = value.and_then(Value::as_object) else { return BTreeMap::new() };
    let list = |items: &Value| {
        let texts = items.as_array().into_iter().flatten().filter_map(Value::as_str);
        texts.map(|text| format!("{prefix}{text}")).collect()
    };
    object.iter().map(|(key, items)| (key.clone(), list(items))).collect()
}

/// The id is the name of the description file directly below the root.
fn find_id(entries: &BTreeMap<String, Entry>, problems: &mut Vec<String>) -> Option<String> {
    let mut ids = entries.keys().filter_map(|path| {
        let id = path.strip_prefix(ROOT)?.strip_suffix(".json")?;
        (!id.is_empty() && !id.contains('/')).then(|| id.to_owned())
    });
    let id = ids.next()?;
    if ids.next().is_some() {
        problems.push(format!("more than one description, only {id} is used"));
    }
    Some(id)
}

fn read_entry(reader: &mut (impl Read + Seek), entry: Entry) -> Result<Vec<u8>, PackError> {
    reader.seek(SeekFrom::Start(entry.offset))?;
    // The size was checked against the size of the archive.
    let mut bytes = vec![0; usize::try_from(entry.size).map_err(|_| PackError::Damaged("size"))?];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn parse_object(
    reader: &mut (impl Read + Seek),
    entry: Entry,
) -> Result<Map<String, Value>, String> {
    if entry.size > MAX_METADATA {
        return Err("the file is too large".into());
    }
    let bytes = read_entry(reader, entry).map_err(|e| e.to_string())?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(bytes)
        .or_else(|error| serde_json::from_slice(&without_trailing_commas(bytes)).map_err(|_| error))
        .map_err(|e| format!("invalid JSON: {e}"))
}

/// Several packs have commas before a closing bracket, which the original accepts (DEC-032).
pub(crate) fn without_trailing_commas(json: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(json.len());
    let (mut is_text, mut is_escaped) = (false, false);
    for (at, &byte) in json.iter().enumerate() {
        if is_text {
            is_text = is_escaped || byte != b'"';
            is_escaped = !is_escaped && byte == b'\\';
        } else if byte == b'"' {
            is_text = true;
        } else if byte == b',' {
            let next = json[at + 1..].iter().find(|byte| !byte.is_ascii_whitespace());
            if matches!(next, Some(b']' | b'}')) {
                continue;
            }
        }
        result.push(byte);
    }
    result
}

fn read_table(
    reader: &mut impl Read,
    file_size: u64,
    problems: &mut Vec<String>,
) -> Result<BTreeMap<String, Entry>, PackError> {
    const CUT_OFF: PackError = PackError::Damaged("the file table is cut off");
    let mut header = [0; HEADER_SIZE as usize];
    if file_size < HEADER_SIZE {
        return Err(PackError::NotAPack);
    }
    reader.read_exact(&mut header)?;
    let number = |at: usize| u32::from_le_bytes([0, 1, 2, 3].map(|i| header[at + i]));
    if &header[..4] != b"GDPC" {
        return Err(PackError::NotAPack);
    }
    if number(4) != 1 {
        return Err(PackError::UnsupportedVersion(number(4)));
    }
    let count = number(84);
    if u64::from(count) * MIN_ENTRY_SIZE > file_size - HEADER_SIZE {
        return Err(CUT_OFF);
    }

    let cut_off = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::UnexpectedEof => CUT_OFF,
        _ => PackError::Io(error),
    };
    let mut entries = BTreeMap::new();
    let (mut repeated, mut example) = (0, String::new());
    for _ in 0..count {
        let mut length = [0; 4];
        reader.read_exact(&mut length).map_err(cut_off)?;
        let length = u32::from_le_bytes(length) as usize;
        if length == 0 || length > MAX_PATH {
            return Err(PackError::Damaged("a path has an invalid length"));
        }
        let mut path = vec![0; length];
        reader.read_exact(&mut path).map_err(cut_off)?;
        let mut position = [0; 32];
        reader.read_exact(&mut position).map_err(cut_off)?;
        let number = |at: usize| {
            u64::from_le_bytes([0, 1, 2, 3, 4, 5, 6, 7].map(|i: usize| position[at + i]))
        };
        let entry = Entry { offset: number(0), size: number(8) };
        if entry.offset.checked_add(entry.size).is_none_or(|end| end > file_size) {
            return Err(PackError::Damaged("a file lies outside the archive"));
        }

        while path.last() == Some(&0) {
            path.pop();
        }
        let path =
            String::from_utf8(path).map_err(|_| PackError::Damaged("a path is not valid UTF-8"))?;
        let is_safe = path.strip_prefix(ROOT).is_some_and(|rest| {
            !rest.contains(['\\', '\0'])
                && rest.split('/').all(|part| !["", ".", ".."].contains(&part))
        });
        if !is_safe {
            problems.push(format!("ignored file outside the pack folder: {path:?}"));
        } else if entries.insert(path.clone(), entry).is_some() && !path.contains("/thumbnails/") {
            // Preview images are often stored twice. That is harmless.
            repeated += 1;
            example = path;
        }
    }
    if repeated > 0 {
        problems.push(format!(
            "{repeated} files are stored more than once, the last one is used, for example {example}"
        ));
    }
    Ok(entries)
}
