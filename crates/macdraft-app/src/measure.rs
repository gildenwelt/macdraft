//! `macdraft map measure` (REQ-016): how long opening, moving and zooming take.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Args;
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::scene::{Scene, SceneOptions};
use macdraft_core::variant::Vec2;
use macdraft_render::{Gpu, Images, Renderer, Viewport};
use serde::Serialize;

use crate::{export, output, Outcome};

/// A screen with 60 pictures per second waits this long, in milliseconds.
const PICTURE: f64 = 1000.0 / 60.0;
/// Pictures of each movement.
const STEPS: u32 = 120;
/// Longest wait for textures.
const PATIENCE: Duration = Duration::from_secs(120);

#[derive(Args)]
pub struct Arguments {
    map: PathBuf,
    /// Folder with packs. Can be given more than once
    #[arg(long = "packs", value_name = "FOLDER")]
    packs: Vec<PathBuf>,
    /// Number of the level. Without it, the level last edited
    #[arg(long)]
    level: Option<u32>,
    /// Size of the window in pixels
    #[arg(long, value_name = "W,H", default_value = "2880,1800", value_parser = parse_size)]
    size: (u32, u32),
}

fn parse_size(text: &str) -> Result<(u32, u32), String> {
    let side = |text: &str| text.trim().parse().ok().filter(|side| (1..=16384).contains(side));
    let size = text.split_once(',').and_then(|(width, height)| Some((side(width)?, side(height)?)));
    size.ok_or_else(|| "expected width and height, separated by a comma".into())
}

/// Times in milliseconds.
#[derive(Serialize)]
struct Movement {
    name: &'static str,
    pictures: usize,
    mean: f64,
    /// 95 percent of the pictures are at least as fast.
    slowest_twentieth: f64,
    longest: f64,
    /// Percentage of pictures that are too slow for 60 per second.
    too_slow: f64,
}

#[derive(Serialize)]
struct Report {
    device: String,
    level: u32,
    width: u32,
    height: u32,
    packs: f64,
    /// Reading the map, preparing the level and the first complete picture.
    opening: f64,
    reading: f64,
    preparing: f64,
    first_picture: f64,
    movements: Vec<Movement>,
}

fn since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

pub fn run(arguments: &Arguments, json: bool) -> Outcome {
    // The app opens the device and searches the packs before the first map.
    let gpu = Arc::new(Gpu::new().map_err(|e| e.to_string())?);
    let start = Instant::now();
    let library = Arc::new(Library::scan(&arguments.packs));
    let packs = since(start);

    let start = Instant::now();
    let map = Arc::new(MapFile::open(&arguments.map).map_err(|e| e.to_string())?);
    let level = export::level(&map, arguments.level)?;
    let reading = since(start);
    let images = Arc::new(Images::new(map.clone(), library.clone()));
    let scene = Scene::build(&map, level, &library, &*images, SceneOptions { grid: true });
    let preparing = since(start) - reading;
    let mut renderer = Renderer::new(gpu.clone(), Arc::new(scene), images, Default::default());

    let (width, height) = arguments.size;
    let window = Vec2::new(f64::from(width), f64::from(height));
    let size = renderer.map_size();
    let whole = (window.x / size.x).min(window.y / size.y).min(1.0);
    let view = |middle: Vec2, scale: f64| Viewport {
        origin: middle - window * (0.5 / scale),
        scale,
        width,
        height,
        grid: true,
        selection: None,
    };
    let middle = size * 0.5;
    let mut draw = |viewport: Viewport| {
        let start = Instant::now();
        let frame = renderer.show(&viewport);
        frame.finish().map_err(|e| e.to_string())?;
        Ok::<_, String>((since(start), frame.is_complete))
    };
    while !draw(view(middle, whole))?.1 {
        if start.elapsed() > PATIENCE {
            return Err("the textures do not arrive".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let opening = since(start);

    // Textures arrive meanwhile, as they do in the app.
    let mut movements = Vec::new();
    let mut measure = |name, place: &dyn Fn(f64) -> Viewport| {
        let times: Result<Vec<f64>, String> = (0..=STEPS)
            .map(|step| Ok(draw(place(f64::from(step) / f64::from(STEPS)))?.0))
            .collect();
        movements.push(movement(name, times?));
        Ok::<_, String>(())
    };
    let part = |share: f64| Vec2::new(size.x * (0.25 + 0.5 * share), size.y * (0.75 - 0.5 * share));
    measure("moving the whole map", &|share| view(part(share), whole))?;
    measure("zooming in", &|share| view(middle, whole * (1.0 / whole).powf(share)))?;
    measure("moving at actual size", &|share| view(part(share), 1.0))?;
    measure("zooming out", &|share| view(middle, whole.powf(share)))?;

    let report = Report {
        device: gpu.name.clone(),
        level: level.index,
        width,
        height,
        packs,
        opening,
        reading,
        preparing,
        first_picture: opening - reading - preparing,
        movements,
    };
    output::print(json, &report, describe)?;
    Ok(false)
}

fn movement(name: &'static str, mut times: Vec<f64>) -> Movement {
    times.sort_by(f64::total_cmp);
    let count = times.len();
    let slow = times.iter().filter(|time| **time > PICTURE).count();
    Movement {
        name,
        pictures: count,
        mean: times.iter().sum::<f64>() / count as f64,
        slowest_twentieth: times[(count * 95).div_ceil(100) - 1],
        longest: times[count - 1],
        too_slow: slow as f64 * 100.0 / count as f64,
    }
}

fn describe(report: &Report) -> String {
    let mut lines = vec![
        format!("{}, level {}", report.device, report.level),
        format!("Window: {} x {} pixels", report.width, report.height),
        format!("Searching the packs: {:.0} ms", report.packs),
        format!(
            "Opening the map: {:.0} ms (reading {:.0}, preparing {:.0}, first picture {:.0})",
            report.opening, report.reading, report.preparing, report.first_picture
        ),
        format!(
            "{:<24}{:>9}{:>9}{:>9}{:>12}",
            "Time per picture in ms", "mean", "95 %", "longest", "over 16.7"
        ),
    ];
    lines.extend(report.movements.iter().map(|m| {
        format!(
            "{:<24}{:>9.1}{:>9.1}{:>9.1}{:>10.0} %",
            m.name, m.mean, m.slowest_twentieth, m.longest, m.too_slow
        )
    }));
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_are_counted_from_the_slow_end() {
        let times: Vec<f64> = (1..=20).rev().map(f64::from).collect();
        let found = movement("", times);
        assert_eq!((found.mean, found.slowest_twentieth, found.longest), (10.5, 19.0, 20.0));
        assert_eq!(found.too_slow, 20.0);
    }
}
