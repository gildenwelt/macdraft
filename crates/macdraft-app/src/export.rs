//! `macdraft map export` (REQ-013).

use std::collections::BTreeMap;
use std::io::{IsTerminal, Write as _};
use std::ops::ControlFlow;
use std::path::PathBuf;

use clap::Args;
use macdraft_core::library::Library;
use macdraft_core::map::{Level, MapFile};
use macdraft_core::scene::{Scene, SceneOptions};
use macdraft_render::{Area, ExportOptions, Format, Gpu, Images, Renderer, RendererOptions};
use serde::Serialize;

use crate::{output, Outcome};

#[derive(Args)]
pub struct Arguments {
    map: PathBuf,
    /// Image file to write, with the extension png or webp
    #[arg(short, long)]
    output: PathBuf,
    /// Folder with packs. Can be given more than once
    #[arg(long = "packs", value_name = "FOLDER")]
    packs: Vec<PathBuf>,
    /// Number of the level, as shown by `map info`. Without it, the level last edited
    #[arg(long, allow_negative_numbers = true)]
    level: Option<u32>,
    /// Pixels per cell
    #[arg(long, default_value_t = 256, value_parser = clap::value_parser!(u32).range(1..=1024))]
    ppi: u32,
    /// Part of the map in cells: left, top, width, height
    #[arg(long, value_name = "X,Y,W,H", value_parser = parse_area)]
    crop: Option<Area>,
    /// Draw the grid
    #[arg(long)]
    grid: bool,
    /// Quality of a WebP file
    #[arg(long, default_value_t = 90, value_parser = clap::value_parser!(u8).range(1..=100))]
    quality: u8,
    /// Write a WebP file without loss
    #[arg(long, conflicts_with = "quality")]
    lossless: bool,
    /// Replace an existing file
    #[arg(long)]
    force: bool,
}

fn parse_area(text: &str) -> Result<Area, String> {
    let numbers: Result<Vec<u32>, _> = text.split(',').map(|part| part.trim().parse()).collect();
    match numbers.as_deref() {
        Ok([x, y, width, height]) => Ok(Area { x: *x, y: *y, width: *width, height: *height }),
        _ => Err("expected four whole numbers, separated by commas".into()),
    }
}

#[derive(Serialize)]
struct Report {
    file: String,
    level: u32,
    width: u32,
    height: u32,
    device: String,
    /// Elements that are missing in the image, by kind.
    not_drawn: BTreeMap<&'static str, usize>,
    /// Textures drawn as placeholders.
    missing: Vec<String>,
    /// Images that exist but cannot be read.
    failed: BTreeMap<String, String>,
}

pub fn run(arguments: &Arguments, json: bool) -> Outcome {
    let extension = arguments.output.extension().unwrap_or_default().to_ascii_lowercase();
    let format = match extension.to_str() {
        Some("png") if arguments.lossless => return Err("--lossless is only for WebP".into()),
        Some("png") => Format::Png,
        Some("webp") if arguments.lossless => Format::WebpLossless,
        Some("webp") => Format::Webp(arguments.quality),
        _ => return Err("the output file must end in .png or .webp".into()),
    };
    let map = MapFile::open(&arguments.map).map_err(|e| e.to_string())?;
    let level = level(&map, arguments.level)?;
    let (width, height) = (map.world.width, map.world.height);
    let options = ExportOptions {
        format,
        ppi: arguments.ppi,
        area: arguments.crop.unwrap_or(Area { x: 0, y: 0, width, height }),
        overwrite: arguments.force,
    };
    // Reports mistakes before the long work starts.
    let (wide, high) = options.size(width, height).map_err(|e| e.to_string())?;

    let library = Library::scan(&arguments.packs);
    for line in &library.unreadable {
        eprintln!("warning: {line}");
    }
    let images = Images::new(&map, &library);
    let scene = Scene::build(&map, level, &library, &images, SceneOptions { grid: arguments.grid });
    let gpu = Gpu::new().map_err(|e| e.to_string())?;
    let mut renderer = Renderer::new(&gpu, &scene, &images, RendererOptions::new(options.ppi));
    let shows_progress = std::io::stderr().is_terminal();
    let mut progress = |done, total| {
        if shows_progress {
            eprint!("\r{done} of {total} tiles");
            _ = std::io::stderr().flush();
        }
        ControlFlow::Continue(())
    };
    let result = macdraft_render::export(&mut renderer, &options, &arguments.output, &mut progress);
    if shows_progress {
        eprintln!();
    }
    result.map_err(|e| e.to_string())?;

    let failed: BTreeMap<String, String> = renderer
        .failed
        .iter()
        .map(|(texture, reason)| (texture.path().to_owned(), reason.clone()))
        .collect();
    let missing = scene.missing.iter().filter(|t| !renderer.failed.contains_key(t));
    let report = Report {
        file: arguments.output.display().to_string(),
        level: level.index,
        width: wide,
        height: high,
        device: gpu.name.clone(),
        missing: missing.map(|t| t.path().to_owned()).collect(),
        not_drawn: scene.not_drawn.clone(),
        failed,
    };
    output::print(json, &report, describe)?;
    let is_complete =
        report.missing.is_empty() && report.not_drawn.is_empty() && report.failed.is_empty();
    Ok(!is_complete)
}

fn level(map: &MapFile, wanted: Option<u32>) -> Result<&Level, String> {
    let levels = &map.world.levels;
    let find = |index: i64| levels.iter().find(|level| i64::from(level.index) == index);
    match wanted {
        Some(index) => {
            let known: Vec<String> = levels.iter().map(|level| level.index.to_string()).collect();
            let error = || format!("there is no level {index}, only {}", known.join(", "));
            find(i64::from(index)).ok_or_else(error)
        }
        None => find(i64::from(map.header.current_level))
            .or(levels.first())
            .ok_or_else(|| "the map has no levels".into()),
    }
}

fn describe(report: &Report) -> String {
    let mut lines = vec![format!(
        "{}: level {}, {} x {} pixels",
        report.file, report.level, report.width, report.height
    )];
    if !report.not_drawn.is_empty() {
        lines.push("Not drawn yet:".into());
        let kinds = report.not_drawn.iter();
        lines.extend(kinds.map(|(kind, count)| format!("  {count:>6} {}", kind.replace('_', " "))));
    }
    if !report.missing.is_empty() {
        lines.push(format!("Placeholders: {}", report.missing.len()));
        lines.extend(report.missing.iter().map(|path| format!("  {path}")));
    }
    if !report.failed.is_empty() {
        lines.push(format!("Unreadable images: {}", report.failed.len()));
        lines.extend(report.failed.iter().map(|(path, reason)| format!("  {path}: {reason}")));
    }
    lines.join("\n") + "\n"
}
