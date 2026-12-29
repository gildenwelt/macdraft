//! Output as text or JSON.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write as _;

use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::pack::{Category, Description, Pack};
use macdraft_core::report::{MapReport, MissingGroup, Origin};
use serde::Serialize;

pub fn print<T: Serialize>(json: bool, value: &T, text: fn(&T) -> String) -> Result<(), String> {
    let output = if json {
        serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n"
    } else {
        text(value)
    };
    match std::io::stdout().write_all(output.as_bytes()) {
        // The reader, for example `head`, has seen enough.
        Err(error) if error.kind() != std::io::ErrorKind::BrokenPipe => Err(error.to_string()),
        _ => Ok(()),
    }
}

/// Appends a line. Writing to a string cannot fail.
macro_rules! line {
    ($out:expr, $($text:tt)*) => {{
        let _ = writeln!($out, $($text)*);
    }};
}

pub fn map_info(report: &MapReport) -> String {
    let mut out = String::new();
    let build = report.creation_build.as_deref().unwrap_or("unknown");
    line!(out, "{} x {} cells, format {}", report.width, report.height, report.format);
    line!(out, "Created with: {build}");
    for level in &report.levels {
        line!(out, "\nLevel {} \"{}\"", level.index, level.label);
        for (kind, count) in &level.elements {
            line!(out, "  {count:>6} {}", kind.replace('_', " "));
        }
    }
    line!(out, "\nUsed packs: {}", report.packs.len());
    for pack in &report.packs {
        let versions: Vec<&str> = pack.available_versions.iter().map(String::as_str).collect();
        let state = match versions[..] {
            [] if report.missing.is_some() => ", not found".into(),
            [] => String::new(),
            [version] if version == pack.version => String::new(),
            _ => format!(", taken from version {}", versions.join(" and ")),
        };
        line!(
            out,
            "  {} [{}] version {}: {} uses{state}",
            pack.name,
            pack.id,
            pack.version,
            pack.uses
        );
    }
    match &report.missing {
        None => line!(out, "\nMissing textures: not checked, use --packs"),
        Some(groups) => missing(&mut out, groups),
    }
    line!(out, "\nProblems in the file: {}", report.issues.len());
    for issue in &report.issues {
        line!(out, "  {issue}");
    }
    out
}

fn missing(out: &mut String, groups: &[MissingGroup]) {
    let count: usize = groups.iter().map(|group| group.textures.len()).sum();
    line!(out, "\nMissing textures: {count}");
    for group in groups {
        let title = match &group.origin {
            Origin::MissingPack { id, name, version } => {
                format!("Pack not found: {name} [{id}] version {version}")
            }
            Origin::IncompletePack { id, name, .. } => format!("Not in pack {name} [{id}]"),
            Origin::BuiltIn => "Built-in assets of the original program".into(),
            Origin::Unknown => "Unknown source".into(),
        };
        line!(out, "  {title}");
        for texture in &group.textures {
            line!(out, "  {:>6} x {}", texture.uses, texture.path.path());
        }
    }
}

#[derive(Serialize)]
pub struct Check {
    /// The same bytes.
    pub identical: bool,
    /// The same content, possibly in another notation.
    pub same_content: bool,
    /// First line that differs, counted from 1.
    pub first_difference: Option<usize>,
}

impl Check {
    pub fn new(original: &[u8], map: &MapFile) -> Self {
        let written = map.to_text();
        let identical = written.as_bytes() == original;
        let first_difference = (!identical).then(|| {
            let mut lines = original.split(|b| *b == b'\n');
            let same = written.split('\n').take_while(|line| lines.next() == Some(line.as_bytes()));
            same.count() + 1
        });
        let same_content =
            MapFile::from_bytes(written.as_bytes()).is_ok_and(|m| m.document() == map.document());
        Self { identical, same_content, first_difference }
    }
}

pub fn map_check(check: &Check) -> String {
    match check.first_difference {
        None => "The map would be written back byte by byte.\n".into(),
        Some(line) => format!(
            "The map would be written differently, first in line {line}. Content: {}.\n",
            if check.same_content { "the same" } else { "different" }
        ),
    }
}

#[derive(Serialize)]
pub struct PackInfo<'a> {
    #[serde(flatten)]
    description: &'a Description,
    files: usize,
    size: u64,
    textures: BTreeMap<Category, usize>,
    tags: usize,
    pub problems: &'a [String],
}

impl<'a> PackInfo<'a> {
    pub fn new(pack: &'a Pack) -> Self {
        let mut textures = BTreeMap::new();
        for (category, _) in pack.textures() {
            *textures.entry(category).or_insert(0) += 1;
        }
        Self {
            description: &pack.description,
            files: pack.entries().len(),
            size: pack.file_size,
            textures,
            tags: pack.tags.len(),
            problems: &pack.problems,
        }
    }
}

fn megabytes(size: u64) -> String {
    format!("{:.1} MB", size as f64 / 1e6)
}

pub fn pack_info(info: &PackInfo) -> String {
    let mut out = String::new();
    let d = info.description;
    line!(out, "{} [{}]", d.name, d.id);
    line!(out, "Version {} by {}", d.version, d.author);
    if !d.keywords.is_empty() {
        line!(out, "Keywords: {}", d.keywords);
    }
    let note = match d.allows_third_party {
        Some(true) => "allowed by the author",
        Some(false) => "not allowed by the author",
        None => "not stated",
    };
    line!(out, "Use in other software: {note}");
    line!(out, "{} files, {}, {} tags", info.files, megabytes(info.size), info.tags);
    for (category, count) in &info.textures {
        line!(out, "  {count:>6} {}", category_name(*category));
    }
    line!(out, "Problems: {}", info.problems.len());
    for problem in info.problems {
        line!(out, "  {problem}");
    }
    out
}

fn category_name(category: Category) -> &'static str {
    match category {
        Category::Objects => "objects",
        Category::Terrain => "terrain",
        Category::Paths => "paths",
        Category::Walls => "walls",
        Category::Portals => "portals",
        Category::Lights => "lights",
        Category::Materials => "materials",
        Category::Patterns => "patterns",
        Category::ColorablePatterns => "colorable patterns",
        Category::SimpleTilesets => "simple tilesets",
        Category::SmartTilesets => "smart tilesets",
        Category::DoubleSmartTilesets => "double smart tilesets",
        Category::Caves => "caves",
        Category::Roofs => "roofs",
    }
}

#[derive(Serialize)]
pub struct PackList {
    packs: Vec<ListedPack>,
    pub problems: Vec<String>,
}

#[derive(Serialize)]
struct ListedPack {
    id: String,
    name: String,
    version: String,
    author: String,
    textures: usize,
    size: u64,
    file: String,
}

impl PackList {
    pub fn new(library: &Library) -> Self {
        let packs = library.packs().iter().map(|pack| ListedPack {
            id: pack.id().to_owned(),
            name: pack.description.name.clone(),
            version: pack.description.version.clone(),
            author: pack.description.author.clone(),
            textures: pack.textures().count(),
            size: pack.file_size,
            file: pack.file.display().to_string(),
        });
        Self { packs: packs.collect(), problems: library_problems(library) }
    }
}

pub fn library_problems(library: &Library) -> Vec<String> {
    let conflicts = library.conflicts().map(|group| {
        let files: Vec<_> = group.iter().map(|pack| pack.file.display().to_string()).collect();
        format!("same id {}, newest first: {}", group[0].id(), files.join(", "))
    });
    let damaged = library.damaged.iter().map(|(file, e)| format!("{}: {e}", file.display()));
    let parts = library.packs().iter().flat_map(|pack| {
        pack.problems.iter().map(|problem| format!("{}: {problem}", pack.file.display()))
    });
    conflicts.chain(damaged).chain(parts).chain(library.unreadable.iter().cloned()).collect()
}

pub fn pack_list(list: &PackList) -> String {
    let mut out = String::new();
    line!(out, "Packs: {}", list.packs.len());
    for pack in &list.packs {
        let size = megabytes(pack.size);
        line!(out, "  {} [{}] version {} by {}", pack.name, pack.id, pack.version, pack.author);
        line!(out, "    {} textures, {size}, {}", pack.textures, pack.file);
    }
    line!(out, "Problems: {}", list.problems.len());
    for problem in &list.problems {
        line!(out, "  {problem}");
    }
    out
}

/// A pack built from a folder (REQ-045).
#[derive(Serialize)]
pub struct CreatedPack {
    pub id: String,
    pub files: usize,
    /// What the original would not use, and images without thumbnails.
    pub notes: Vec<String>,
}

impl CreatedPack {
    pub fn new(outcome: macdraft_app::PackOutcome, scanned: Vec<String>) -> Self {
        let notes = scanned.into_iter().chain(outcome.notes).collect();
        Self { id: outcome.id, files: outcome.files, notes }
    }
}

pub fn created_pack(created: &CreatedPack) -> String {
    let mut text = format!("Pack {} written with {} files\n", created.id, created.files);
    for note in &created.notes {
        text += &format!("note: {note}\n");
    }
    text
}
