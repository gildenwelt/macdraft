//! Builds asset packs from a folder of raw assets, as the original does (REQ-045, DEC-054). The
//! folder is only read, except for its `pack.json`, which keeps the identity of the pack.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use md5::{Digest, Md5};
use serde_json::{json, Map, Value};
use walkdir::WalkDir;

use super::{without_trailing_commas, Category, ColorOverrides, MAX_METADATA, MAX_PATH, ROOT};

/// More files than any pack of the original has.
pub const MAX_FILES: usize = 200_000;
const DESCRIPTION: &str = "pack.json";
/// The original keeps its thumbnails there; macDraft makes them anew.
const THUMBNAILS: &str = "thumbnails";
const ID_LENGTH: usize = 8;
const ID_LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ1234567890";
/// Of notes that concern many files, so many are named.
const EXAMPLES: usize = 3;

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("{0} is not a folder")]
    NotAFolder(PathBuf),
    #[error("the folder holds more than {MAX_FILES} files")]
    TooManyFiles,
    #[error("the pack needs a name")]
    NoName,
    #[error("{0} was changed while the pack was built")]
    SourceChanged(PathBuf),
    #[error("the pack was cancelled")]
    Cancelled,
    #[error("{path}: {error}")]
    Io { path: PathBuf, error: std::io::Error },
}

impl BuildError {
    fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self + '_ {
        move |error| Self::Io { path: path.to_owned(), error }
    }
}

/// What the user enters about a pack. The names follow its `pack.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct PackForm {
    pub name: String,
    pub version: String,
    pub author: String,
    pub keywords: String,
    pub allows_third_party: bool,
    /// Whether the thresholds below take the place of the usual ones.
    pub overrides_color: bool,
    pub color_overrides: ColorOverrides,
}

impl Default for PackForm {
    fn default() -> Self {
        let text = String::new;
        Self {
            name: text(),
            version: "1".into(),
            author: text(),
            keywords: text(),
            allows_third_party: false,
            overrides_color: false,
            color_overrides: ColorOverrides::DEFAULT,
        }
    }
}

/// A file of the folder that goes into the pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFile {
    /// Below the folder, with `/` between the parts.
    pub inner: String,
    pub path: PathBuf,
    pub size: u64,
}

/// What a folder holds for a pack.
#[derive(Debug, Clone)]
pub struct PackSource {
    pub folder: PathBuf,
    /// Sorted by inner path, without `pack.json`.
    pub files: Vec<SourceFile>,
    /// The id of an earlier build.
    pub id: Option<String>,
    /// From the `pack.json` of an earlier build, or empty.
    pub form: PackForm,
    /// What the original would not use, or what is left out.
    pub notes: Vec<String>,
    /// The `pack.json` there, with keys macDraft does not know.
    existing: Map<String, Value>,
}

/// The source of a file in the archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    File { path: PathBuf, size: u64 },
    Bytes(Vec<u8>),
}

impl Content {
    fn size(&self) -> u64 {
        match self {
            Self::File { size, .. } => *size,
            Self::Bytes(bytes) => bytes.len() as u64,
        }
    }
}

impl PackSource {
    /// Reads what is in the folder, but not the contents of the images.
    pub fn scan(folder: &Path) -> Result<Self, BuildError> {
        if !folder.is_dir() {
            return Err(BuildError::NotAFolder(folder.to_owned()));
        }
        let mut notes = Notes::default();
        let mut files = Vec::new();
        let walk = WalkDir::new(folder).follow_links(false).sort_by_file_name();
        let walk = walk.into_iter().filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0
                || !(name.starts_with('.') || entry.depth() == 1 && name == THUMBNAILS)
        });
        for entry in walk {
            let entry = entry.map_err(|error| {
                let path = error.path().unwrap_or(folder).to_owned();
                BuildError::Io { path, error: error.into() }
            })?;
            if entry.file_type().is_dir() {
                continue;
            }
            let relative = entry.path().strip_prefix(folder).unwrap_or(entry.path());
            let inner = relative
                .to_str()
                .filter(|inner| !inner.contains('\\'))
                .map(|inner| inner.replace(std::path::MAIN_SEPARATOR, "/"));
            let Some(inner) = inner else {
                notes.add("names the original cannot read, left out", relative.to_string_lossy());
                continue;
            };
            if entry.path_is_symlink() {
                notes.add("links, left out", inner);
                continue;
            }
            if ROOT.len() + ID_LENGTH + 1 + inner.len() > MAX_PATH {
                notes.add("paths that are too long, left out", inner);
                continue;
            }
            let size = entry.metadata().map_err(|error| BuildError::Io {
                path: entry.path().to_owned(),
                error: error.into(),
            })?;
            files.push(SourceFile { inner, path: entry.path().to_owned(), size: size.len() });
            if files.len() > MAX_FILES {
                return Err(BuildError::TooManyFiles);
            }
        }
        if folder.join(THUMBNAILS).is_dir() {
            notes.single("The folder thumbnails is left out; the pack gets new thumbnails.");
        }

        let mut existing = Map::new();
        if let Some(at) = files.iter().position(|file| file.inner == DESCRIPTION) {
            let file = files.remove(at);
            match read_object(&file.path, file.size) {
                Ok(object) => existing = object,
                Err(problem) => {
                    notes.single(format!("pack.json cannot be read, it is written anew: {problem}"))
                }
            }
        }
        check_contents(&files, &mut notes);
        let id =
            existing.get("id").and_then(Value::as_str).filter(|id| is_id(id)).map(str::to_owned);
        if existing.contains_key("id") && id.is_none() {
            notes.single("The id in pack.json is not usable, the pack gets a new one.");
        }
        let form = form_of(&existing);
        Ok(Self { folder: folder.to_owned(), files, id, form, notes: notes.finish(), existing })
    }

    /// The bytes of all files.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// The description of the pack as the original writes it, with the keys of an earlier one.
    pub fn description(&self, form: &PackForm, id: &str) -> Result<Vec<u8>, BuildError> {
        if form.name.trim().is_empty() {
            return Err(BuildError::NoName);
        }
        let mut object = self.existing.clone();
        object.insert("name".into(), form.name.trim().into());
        object.insert("id".into(), id.into());
        object.insert("version".into(), form.version.trim().into());
        object.insert("author".into(), form.author.trim().into());
        object.insert("keywords".into(), form.keywords.trim().into());
        object.insert(
            "allow_3rd_party_mapping_software_to_read".into(),
            form.allows_third_party.into(),
        );
        let mut overrides = match object.remove("custom_color_overrides") {
            Some(Value::Object(overrides)) => overrides,
            _ => Map::new(),
        };
        let values = form.color_overrides;
        overrides.insert("enabled".into(), form.overrides_color.into());
        overrides.insert("min_redness".into(), json!(values.min_redness));
        overrides.insert("min_saturation".into(), json!(values.min_saturation));
        overrides.insert("red_tolerance".into(), json!(values.red_tolerance));
        object.insert("custom_color_overrides".into(), Value::Object(overrides));
        // Indented with tabs, as by the original.
        let mut text = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
        let mut writer = serde_json::Serializer::with_formatter(&mut text, formatter);
        serde::Serialize::serialize(&Value::Object(object), &mut writer).map_err(|error| {
            BuildError::Io { path: self.folder.join(DESCRIPTION), error: error.into() }
        })?;
        text.push(b'\n');
        Ok(text)
    }

    /// Writes the description into the folder, so that the next build keeps the id.
    pub fn write_description(&self, description: &[u8]) -> Result<(), BuildError> {
        let target = self.folder.join(DESCRIPTION);
        let part = self.folder.join(format!(".{DESCRIPTION}.part"));
        let write = || {
            std::fs::write(&part, description)?;
            std::fs::rename(&part, &target)
        };
        write().map_err(|error| {
            let _ = std::fs::remove_file(&part);
            BuildError::Io { path: target.clone(), error }
        })
    }

    /// All files of the pack in the order of the archive: the description twice, then the files
    /// of the folder.
    pub fn contents(&self, id: &str, description: &[u8]) -> Vec<(String, Content)> {
        let root = format!("{ROOT}{id}/");
        let mut contents = vec![
            (format!("{ROOT}{id}.json"), Content::Bytes(description.to_vec())),
            (format!("{root}{DESCRIPTION}"), Content::Bytes(description.to_vec())),
        ];
        contents.extend(self.files.iter().map(|file| {
            let content = Content::File { path: file.path.clone(), size: file.size };
            (format!("{root}{}", file.inner), content)
        }));
        contents
    }
}

/// A new id of eight letters and digits that `is_taken` does not know.
pub fn new_id(is_taken: impl Fn(&str) -> bool) -> String {
    let state = std::collections::hash_map::RandomState::new();
    let mut attempt = 0u64;
    loop {
        let mut hasher = state.build_hasher();
        hasher.write_u64(attempt);
        let mut number = hasher.finish();
        let id: String = (0..ID_LENGTH)
            .map(|_| {
                let letter = ID_LETTERS[(number % ID_LETTERS.len() as u64) as usize];
                number /= ID_LETTERS.len() as u64;
                char::from(letter)
            })
            .collect();
        if !is_taken(&id) {
            return id;
        }
        attempt += 1;
    }
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// Writes a Godot 3 archive next to `target` and puts it in its place when it is complete.
/// `progress` gets the bytes written and all bytes, and stops the work when it returns false.
pub fn write_archive(
    target: &Path,
    contents: &[(String, Content)],
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), BuildError> {
    if contents.len() > MAX_FILES + 2 {
        return Err(BuildError::TooManyFiles);
    }
    let mut part = target.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let result = write_part(&part, contents, progress)
        .and_then(|()| std::fs::rename(&part, target).map_err(BuildError::io(target)));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

fn write_part(
    part: &Path,
    contents: &[(String, Content)],
    progress: &mut dyn FnMut(u64, u64) -> bool,
) -> Result<(), BuildError> {
    let padded = |path: &str| path.len().div_ceil(4) * 4;
    let table: u64 = contents.iter().map(|(path, _)| 36 + padded(path) as u64).sum();
    let total: u64 = contents.iter().map(|(_, content)| content.size()).sum();
    let io = BuildError::io(part);
    let file = File::create(part).map_err(io)?;
    let mut out = BufWriter::with_capacity(1 << 20, file);
    let mut header = b"GDPC".to_vec();
    // Archive version 1 of an engine of version 3.
    for number in [1u32, 3, 4, 0].into_iter().chain([0; 16]).chain([contents.len() as u32]) {
        header.extend(number.to_le_bytes());
    }
    let start = header.len() as u64 + table;
    let mut sums = Vec::with_capacity(contents.len());
    let write = || -> std::io::Result<Result<(), BuildError>> {
        out.write_all(&header)?;
        // The table gets its checksums at the end.
        out.write_all(&vec![0; table as usize])?;
        let mut done = 0;
        for (_, content) in contents {
            let mut sum = Md5::new();
            match content {
                Content::Bytes(bytes) => {
                    sum.update(bytes);
                    out.write_all(bytes)?;
                    done += bytes.len() as u64;
                }
                Content::File { path, size } => {
                    let mut file = File::open(path)?;
                    let mut buffer = vec![0; 1 << 20];
                    let mut left = *size;
                    while left > 0 {
                        let wanted = buffer.len().min(usize::try_from(left).unwrap_or(usize::MAX));
                        let read = file.read(&mut buffer[..wanted])?;
                        if read == 0 {
                            return Ok(Err(BuildError::SourceChanged(path.clone())));
                        }
                        sum.update(&buffer[..read]);
                        out.write_all(&buffer[..read])?;
                        left -= read as u64;
                        done += read as u64;
                        if !progress(done, total) {
                            return Ok(Err(BuildError::Cancelled));
                        }
                    }
                    if file.read(&mut [0])? != 0 {
                        return Ok(Err(BuildError::SourceChanged(path.clone())));
                    }
                }
            }
            sums.push(sum.finalize());
            if !progress(done, total) {
                return Ok(Err(BuildError::Cancelled));
            }
        }
        out.seek(SeekFrom::Start(header.len() as u64))?;
        let mut offset = start;
        for ((path, content), sum) in contents.iter().zip(&sums) {
            let mut entry = Vec::with_capacity(36 + padded(path));
            entry.extend((padded(path) as u32).to_le_bytes());
            entry.extend(path.as_bytes());
            entry.resize(4 + padded(path), 0);
            entry.extend(offset.to_le_bytes());
            entry.extend(content.size().to_le_bytes());
            entry.extend(sum.as_slice());
            out.write_all(&entry)?;
            offset += content.size();
        }
        let file = out.into_inner().map_err(std::io::IntoInnerError::into_error)?;
        file.sync_all()?;
        Ok(Ok(()))
    };
    let result = write();
    result.map_err(|error| BuildError::Io { path: part.to_owned(), error })?
}

/// Where the original looks for the thumbnail of an image: `inner` is below the folder of the
/// pack. None for files that get no thumbnail. The kind is the folder below `textures`.
pub fn thumbnail_place<'a>(id: &str, inner: &'a str) -> Option<(String, &'a str)> {
    let (_, _, extension) = split_name(inner);
    let parts: Vec<&str> = inner.split('/').collect();
    let is_image = IMAGES.contains(&extension.to_lowercase().as_str());
    if !is_image || parts.len() < 2 || parts[0] == THUMBNAILS {
        return None;
    }
    let full = format!("{ROOT}{id}/{inner}");
    let sum: String =
        Md5::digest(full.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect();
    Some((format!("{ROOT}{id}/{THUMBNAILS}/{sum}.png"), parts[1]))
}

fn read_object(path: &Path, size: u64) -> Result<Map<String, Value>, String> {
    if size > MAX_METADATA {
        return Err("the file is too large".into());
    }
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(bytes)
        .or_else(|error| serde_json::from_slice(&without_trailing_commas(bytes)).map_err(|_| error))
        .map_err(|error| format!("invalid JSON: {error}"))
}

fn form_of(existing: &Map<String, Value>) -> PackForm {
    let text = |key: &str| match existing.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    let defaults = PackForm::default();
    let overrides = existing.get("custom_color_overrides");
    let number = |key: &str, default: f64| {
        overrides.and_then(|o| o.get(key)).and_then(Value::as_f64).unwrap_or(default)
    };
    let standard = ColorOverrides::DEFAULT;
    PackForm {
        name: text("name"),
        version: Some(text("version")).filter(|v| !v.is_empty()).unwrap_or(defaults.version),
        author: text("author"),
        keywords: text("keywords"),
        allows_third_party: existing
            .get("allow_3rd_party_mapping_software_to_read")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        overrides_color: overrides
            .and_then(|o| o.get("enabled"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        color_overrides: ColorOverrides {
            min_redness: number("min_redness", standard.min_redness),
            min_saturation: number("min_saturation", standard.min_saturation),
            red_tolerance: number("red_tolerance", standard.red_tolerance),
        },
    }
}

/// Notes of one kind with a few of their files.
#[derive(Default)]
struct Notes {
    many: BTreeMap<&'static str, (usize, Vec<String>)>,
    single: Vec<String>,
}

impl Notes {
    fn add(&mut self, kind: &'static str, file: impl Into<String>) {
        let (count, examples) = self.many.entry(kind).or_default();
        *count += 1;
        if examples.len() < EXAMPLES {
            examples.push(file.into());
        }
    }

    fn single(&mut self, note: impl Into<String>) {
        self.single.push(note.into());
    }

    fn finish(self) -> Vec<String> {
        let mut notes = self.single;
        for (kind, (count, examples)) in self.many {
            let more = if count > examples.len() { ", …" } else { "" };
            notes.push(format!("{count} {kind}: {}{more}", examples.join(", ")));
        }
        notes
    }
}

const IMAGES: [&str; 4] = ["png", "webp", "jpg", "jpeg"];

fn split_name(inner: &str) -> (&str, &str, &str) {
    let (folder, name) = inner.rsplit_once('/').unwrap_or(("", inner));
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    (folder, stem, extension)
}

/// What the original would not show.
fn check_contents(files: &[SourceFile], notes: &mut Notes) {
    let all: BTreeSet<String> = files.iter().map(|file| file.inner.to_lowercase()).collect();
    let has = |inner: String| all.contains(&inner.to_lowercase());
    if !files.iter().any(|file| file.inner.starts_with("textures/")) {
        notes.single("The folder has no textures folder, the pack shows nothing.");
    }
    let known = [
        "objects/",
        "terrain/",
        "paths/",
        "walls/",
        "portals/",
        "lights/",
        "materials/",
        "patterns/normal/",
        "patterns/colorable/",
        "tilesets/simple/",
        "tilesets/smart/",
        "tilesets/smart_double/",
        "caves/",
        "roofs/",
    ];
    for file in files {
        let inner = file.inner.as_str();
        let (folder, stem, extension) = split_name(inner);
        let is_image = IMAGES.contains(&extension.to_lowercase().as_str());
        if let Some(rest) = inner.strip_prefix("textures/") {
            if is_image && !known.iter().any(|folder| rest.starts_with(folder)) {
                notes.add("images in folders the original does not know", inner);
            }
            match Category::of(inner) {
                Some(Category::Walls) if !has(format!("{folder}/{stem}_end.{extension}")) => {
                    notes.add("walls without an end", inner);
                }
                Some(Category::Materials) => {
                    let border = stem
                        .strip_suffix("_tile")
                        .map(|name| format!("{folder}/{name}_border.{extension}"));
                    if border.is_none_or(|border| !has(border)) {
                        notes.add("materials without a border", inner);
                    }
                }
                _ => {}
            }
        } else if inner.starts_with("data/") {
            check_metadata(file, &all, notes);
        } else if inner != "preview.png" {
            notes.add("files outside textures and data, which the original does not use", inner);
        }
    }
}

fn check_metadata(file: &SourceFile, all: &BTreeSet<String>, notes: &mut Notes) {
    let (_, _, extension) = split_name(&file.inner);
    let is_tags = file.inner == "data/default.dungeondraft_tags";
    let refers = ["dungeondraft_tileset", "dungeondraft_wall"].contains(&extension);
    if !is_tags && !refers && extension != "dungeondraft_biomes" {
        return;
    }
    match read_object(&file.path, file.size) {
        Err(problem) => notes.single(format!("{}: {problem}", file.inner)),
        Ok(object) if refers => {
            let path = object.get("path").and_then(Value::as_str).unwrap_or_default();
            if !all.contains(&path.to_lowercase()) {
                notes.single(format!("{}: texture \"{path}\" does not exist", file.inner));
            }
        }
        Ok(_) => {}
    }
}
