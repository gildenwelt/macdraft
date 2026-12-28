//! `macdraft map export` (REQ-013, REQ-015).

use std::collections::{BTreeMap, BTreeSet};
use std::io::{IsTerminal, Write as _};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::{Args, ValueEnum};
use macdraft_app::file_names;
use macdraft_core::library::Library;
use macdraft_core::map::{Level, MapFile};
use macdraft_core::replace::{self, Replacements};
use macdraft_core::scene::{sight_lines, Scene, SceneOptions};
use macdraft_core::texture::TextureRef;
use macdraft_core::vtt::{universal_vtt, VttArea};
use macdraft_render::{
    Area, Composition, ExportError, ExportOptions, Filter, Format, Gpu, Images, Renderer,
};
use serde::Serialize;

use crate::{output, Outcome};

#[derive(Args)]
pub struct Arguments {
    map: PathBuf,
    /// Image file to write, with the extension png, jpg, jpeg or webp, or dd2vtt with --vtt. With
    /// --all-levels an existing folder
    #[arg(short, long)]
    output: PathBuf,
    /// Folder with packs. Can be given more than once
    #[arg(long = "packs", value_name = "FOLDER")]
    packs: Vec<PathBuf>,
    /// Number of the level, as shown by `map info`. Without it, the level last edited
    #[arg(long, allow_negative_numbers = true)]
    level: Option<u32>,
    /// Write one image for each level
    #[arg(long, conflicts_with_all = ["level", "below"])]
    all_levels: bool,
    /// Type of the images with --all-levels or --vtt. PNG if not given
    #[arg(long, value_enum)]
    format: Option<FileType>,
    /// Write Universal VTT files, with the image, walls, doors and lights of the level
    #[arg(long)]
    vtt: bool,
    /// Number of another level that is visible below it
    #[arg(long, value_name = "LEVEL")]
    below: Option<u32>,
    /// Brightness of the level below in percent
    #[arg(long, value_name = "PERCENT", requires = "below", default_value_t = 50,
        value_parser = clap::value_parser!(u8).range(0..=100))]
    brightness: u8,
    /// Blur of the level below in percent
    #[arg(long, value_name = "PERCENT", requires = "below", default_value_t = 0,
        value_parser = clap::value_parser!(u8).range(0..=100))]
    blur: u8,
    /// Opacity of the upper level in percent
    #[arg(long, value_name = "PERCENT", requires = "below", default_value_t = 100,
        value_parser = clap::value_parser!(u8).range(0..=100))]
    opacity: u8,
    /// Change of all colours
    #[arg(long, value_enum, default_value_t = ColorFilter::None)]
    filter: ColorFilter,
    /// Ignore the lights and the ambient light
    #[arg(long)]
    no_light: bool,
    /// Ignore those of the level below
    #[arg(long, requires = "below")]
    no_light_below: bool,
    /// Pixels per cell
    #[arg(long, default_value_t = 256, value_parser = clap::value_parser!(u32).range(1..=1024))]
    ppi: u32,
    /// Part of the map in cells: left, top, width, height
    #[arg(long, value_name = "X,Y,W,H", value_parser = parse_area)]
    crop: Option<Area>,
    /// Draw the grid
    #[arg(long)]
    grid: bool,
    /// Quality of a JPEG or WebP file
    #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u8).range(1..=100))]
    quality: u8,
    /// Write a WebP file without loss
    #[arg(long, conflicts_with = "quality")]
    lossless: bool,
    /// Replace an existing file
    #[arg(long)]
    force: bool,
    /// Draw another texture instead of a missing one, both as res:// paths. Can be repeated
    #[arg(long, value_name = "MISSING=TEXTURE", value_parser = parse_replacement)]
    replace: Vec<(TextureRef, TextureRef)>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum FileType {
    Png,
    Jpeg,
    Webp,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ColorFilter {
    None,
    /// Bright shades of grey
    Printer,
    /// Brown shades with darker edges
    Sepia,
}

fn parse_area(text: &str) -> Result<Area, String> {
    let numbers: Result<Vec<u32>, _> = text.split(',').map(|part| part.trim().parse()).collect();
    match numbers.as_deref() {
        Ok([x, y, width, height]) => Ok(Area { x: *x, y: *y, width: *width, height: *height }),
        _ => Err("expected four whole numbers, separated by commas".into()),
    }
}

fn parse_replacement(text: &str) -> Result<(TextureRef, TextureRef), String> {
    // Paths may contain the character as well.
    let (missing, chosen) =
        text.split_once("=res://").ok_or("expected two paths with = between")?;
    Ok((TextureRef::new(missing), TextureRef::new(format!("res://{chosen}"))))
}

#[derive(Serialize)]
struct Report {
    file: String,
    level: u32,
    below: Option<u32>,
    width: u32,
    height: u32,
    device: String,
    #[serde(flatten)]
    gaps: Gaps,
}

/// What is missing in an image.
#[derive(Default, Serialize)]
struct Gaps {
    /// Elements that are missing or incomplete in the image, by kind.
    not_drawn: BTreeMap<&'static str, usize>,
    /// Textures drawn as placeholders.
    missing: Vec<String>,
    /// Fonts replaced by another one.
    missing_fonts: BTreeSet<String>,
    /// Images that exist but cannot be read.
    failed: BTreeMap<String, String>,
}

pub fn run(arguments: &Arguments, json: bool) -> Outcome {
    let output = arguments.output.extension().unwrap_or_default().to_ascii_lowercase();
    if arguments.vtt && !arguments.all_levels && output != "dd2vtt" {
        return Err("the output file must end in .dd2vtt".into());
    }
    let extension = match arguments.format {
        _ if !arguments.all_levels && !arguments.vtt && arguments.format.is_some() => {
            return Err("--format is only for --all-levels or --vtt".into());
        }
        Some(FileType::Webp) => "webp".into(),
        Some(FileType::Jpeg) => "jpg".into(),
        None | Some(FileType::Png) if arguments.all_levels || arguments.vtt => "png".into(),
        _ => output,
    };
    let format = match extension.to_str() {
        Some("png" | "jpg" | "jpeg") if arguments.lossless => {
            return Err("--lossless is only for WebP".into());
        }
        Some("png") => Format::Png,
        Some("jpg" | "jpeg") => Format::Jpeg(arguments.quality),
        Some("webp") if arguments.lossless => Format::WebpLossless,
        Some("webp") => Format::Webp(arguments.quality),
        _ => return Err("the output file must end in .png, .jpg, .jpeg or .webp".into()),
    };
    let map = Arc::new(MapFile::open(&arguments.map).map_err(|e| e.to_string())?);
    let (levels, files) = if arguments.all_levels {
        if !arguments.output.is_dir() {
            return Err(format!("{} is not a folder", arguments.output.display()));
        }
        let levels: Vec<&Level> = map.world.levels.iter().collect();
        let title = |level: &&Level| match level.label.as_str() {
            "" => format!("Level {}", level.index),
            label => label.to_owned(),
        };
        let titles: Vec<String> = levels.iter().map(title).collect();
        let name = arguments.map.file_stem().unwrap_or_default().to_string_lossy();
        let kind = if arguments.vtt { "dd2vtt".into() } else { extension.to_string_lossy() };
        let names = file_names(&name, &titles, &kind);
        let files: Vec<PathBuf> = names.iter().map(|n| arguments.output.join(n)).collect();
        if let Some(file) = files.iter().find(|file| !arguments.force && file.exists()) {
            return Err(format!("{} already exists", file.display()));
        }
        (levels, files)
    } else {
        (vec![level(&map, arguments.level)?], vec![arguments.output.clone()])
    };
    let below = match arguments.below {
        Some(index) if index == levels[0].index => {
            return Err("--below must name another level".into());
        }
        Some(index) => Some(self::level(&map, Some(index))?),
        None => None,
    };
    let (width, height) = (map.world.width, map.world.height);
    let options = ExportOptions {
        format,
        ppi: arguments.ppi,
        area: arguments.crop.unwrap_or(Area { x: 0, y: 0, width, height }),
        overwrite: arguments.force,
    };
    // Reports mistakes before the long work starts.
    let (wide, high) = options.size(width, height).map_err(|e| e.to_string())?;

    let library = Arc::new(Library::scan(&arguments.packs));
    for line in &library.unreadable {
        eprintln!("warning: {line}");
    }
    let replacements: Replacements = arguments.replace.iter().cloned().collect();
    let replaced = replace::replaced(&map, &library, &replacements);
    if let Some(missing) = replacements.keys().find(|m| !replaced.iter().any(|r| r.missing == **m))
    {
        let chosen = replacements[missing].path();
        let missing = missing.path();
        return Err(format!("{missing} is not missing in the map, or no pack contains {chosen}"));
    }
    let shown = replace::apply(&map, &replaced);
    let images = Arc::new(Images::new(map.clone(), library.clone()));
    let build = |level: &Level, grid| {
        let level = shown.world.levels.iter().find(|l| l.index == level.index).unwrap_or(level);
        Arc::new(Scene::build(&shown, level, &library, &*images, SceneOptions { grid }))
    };
    let below = below.map(|level| build(level, false));
    let gpu = Arc::new(Gpu::new().map_err(|e| e.to_string())?);
    let share = |percent: u8| f64::from(percent) / 100.0;
    let composition = Composition {
        brightness: share(arguments.brightness),
        blur: share(arguments.blur),
        opacity: share(arguments.opacity),
        filter: match arguments.filter {
            ColorFilter::None => Filter::None,
            ColorFilter::Printer => Filter::Printer,
            ColorFilter::Sepia => Filter::Sepia,
        },
        light: !arguments.no_light,
        light_below: !arguments.no_light_below,
    };
    let mut renderer: Option<Renderer> = None;
    let mut reports = Vec::new();
    for (level, file) in levels.into_iter().zip(&files) {
        let scene = build(level, arguments.grid);
        let renderer = match &mut renderer {
            Some(renderer) => {
                renderer.set_scene(scene.clone());
                renderer
            }
            None => {
                let (gpu, images) = (gpu.clone(), images.clone());
                renderer.insert(Renderer::new(gpu, scene.clone(), images, Default::default()))
            }
        };
        renderer.set_below(below.clone());
        renderer.set_composition(composition);
        let level = shown.world.levels.iter().find(|l| l.index == level.index).unwrap_or(level);
        let vtt = arguments.vtt.then_some((&*shown, level, &*library, &*images));
        let result = draw(renderer, &options, file, vtt);
        result.map_err(|e| format!("{}: {e}", file.display()))?;
        let scenes = [Some(&*scene), below.as_deref()];
        let (width, height) = (wide, high);
        let (level, below) = (level.index, arguments.below);
        let device = gpu.name.clone();
        let gaps = Gaps::new(renderer, scenes.into_iter().flatten());
        let file = file.display().to_string();
        reports.push(Report { file, level, below, width, height, device, gaps });
    }
    let is_complete = reports.iter().all(|report| report.gaps.is_empty());
    if arguments.all_levels {
        output::print(json, &reports, |reports| reports.iter().map(describe).collect())?;
    } else {
        output::print(json, &reports[0], describe)?;
    }
    Ok(!is_complete)
}

/// What a Universal VTT file needs besides the image.
type Vtt<'a> = (&'a MapFile, &'a Level, &'a Library, &'a Images);

fn draw(
    renderer: &mut Renderer,
    options: &ExportOptions,
    file: &Path,
    vtt: Option<Vtt>,
) -> Result<(), String> {
    let shows_progress = std::io::stderr().is_terminal();
    let mut progress = |done, total| {
        if shows_progress {
            eprint!("\r{done} of {total} tiles");
            _ = std::io::stderr().flush();
        }
        ControlFlow::Continue(())
    };
    let result = match vtt {
        None => macdraft_render::export(renderer, options, file, &mut progress),
        Some((map, level, library, images)) => {
            let sight = sight_lines(map, level, library, images).ok_or(ExportError::Sight);
            let Area { x, y, width, height } = options.area;
            let area = VttArea { x, y, width, height };
            sight.and_then(|sight| {
                macdraft_render::export_wrapped(renderer, options, file, &mut progress, |image| {
                    universal_vtt(map, level, &sight, area, options.ppi, image)
                })
            })
        }
    };
    if shows_progress {
        eprintln!();
    }
    result.map_err(|e| e.to_string())
}

impl Gaps {
    fn new<'a>(renderer: &Renderer, scenes: impl Iterator<Item = &'a Scene>) -> Self {
        let failed = renderer.failed();
        let mut missing = BTreeSet::new();
        let mut gaps = Self::default();
        for scene in scenes {
            missing.extend(scene.missing.iter().filter(|texture| !failed.contains_key(texture)));
            gaps.missing_fonts.extend(scene.missing_fonts.iter().cloned());
            for (kind, count) in &scene.not_drawn {
                *gaps.not_drawn.entry(*kind).or_default() += count;
            }
        }
        gaps.missing = missing.into_iter().map(|t| t.path().to_owned()).collect();
        gaps.failed = failed.iter().map(|(t, e)| (t.path().to_owned(), e.clone())).collect();
        gaps
    }

    fn is_empty(&self) -> bool {
        self.missing.is_empty()
            && self.missing_fonts.is_empty()
            && self.not_drawn.is_empty()
            && self.failed.is_empty()
    }
}

pub fn level(map: &MapFile, wanted: Option<u32>) -> Result<&Level, String> {
    let Some(index) = wanted else {
        return map.current_level().ok_or_else(|| "the map has no levels".into());
    };
    let levels = &map.world.levels;
    levels.iter().find(|level| level.index == index).ok_or_else(|| {
        let known: Vec<String> = levels.iter().map(|level| level.index.to_string()).collect();
        format!("there is no level {index}, only {}", known.join(", "))
    })
}

fn describe(report: &Report) -> String {
    let mut lines = vec![format!(
        "{}: level {}, {} x {} pixels",
        report.file, report.level, report.width, report.height
    )];
    if !report.gaps.not_drawn.is_empty() {
        lines.push("Not drawn completely:".into());
        let kinds = report.gaps.not_drawn.iter();
        lines.extend(kinds.map(|(kind, count)| format!("  {count:>6} {}", kind.replace('_', " "))));
    }
    if !report.gaps.missing.is_empty() {
        lines.push(format!("Placeholders: {}", report.gaps.missing.len()));
        lines.extend(report.gaps.missing.iter().map(|path| format!("  {path}")));
    }
    if !report.gaps.missing_fonts.is_empty() {
        lines.push(format!("Replaced fonts: {}", report.gaps.missing_fonts.len()));
        lines.extend(report.gaps.missing_fonts.iter().map(|name| format!("  {name}")));
    }
    if !report.gaps.failed.is_empty() {
        lines.push(format!("Unreadable images: {}", report.gaps.failed.len()));
        lines.extend(report.gaps.failed.iter().map(|(path, reason)| format!("  {path}: {reason}")));
    }
    lines.join("\n") + "\n"
}
