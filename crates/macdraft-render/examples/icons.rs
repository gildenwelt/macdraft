//! Draws the icons of the app and of its files in all sizes and writes them into the folder given
//! as argument. The shapes are calculated, so they are sharp at every size.

use std::error::Error;
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use image::{ImageFormat, Rgba, RgbaImage};

type Point = (f32, f32);
type Color = [f32; 3];

const GREEN: Color = [111.0, 150.0, 130.0];
const PALE: Color = [214.0, 236.0, 222.0];
const WHITE: Color = [255.0, 255.0, 255.0];
const PAPER: Color = [250.0, 251.0, 250.0];
const FOLD: Color = [205.0, 215.0, 209.0];
const EDGE: Color = [150.0, 165.0, 156.0];

/// The sign in a square of side 1: three discs, connected to a triangle.
const DISCS: [Point; 3] = [(0.5, 0.24), (0.24, 0.72), (0.76, 0.72)];
const DISC: f32 = 0.115;
const LINE: f32 = 0.0155;

/// Names of the sizes in an icon file. The ones for 16 and 32 pixels on old screens are missing,
/// the system makes them from the others.
const SIZES: [(&[u8; 4], u32); 8] = [
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic07", 128),
    (b"ic13", 256),
    (b"ic08", 256),
    (b"ic14", 512),
    (b"ic09", 512),
    (b"ic10", 1024),
];

fn to_segment(at: Point, a: Point, b: Point) -> f32 {
    let (x, y) = (b.0 - a.0, b.1 - a.1);
    let share = ((at.0 - a.0) * x + (at.1 - a.1) * y) / (x * x + y * y);
    let share = share.clamp(0.0, 1.0);
    (at.0 - a.0 - share * x).hypot(at.1 - a.1 - share * y)
}

/// Distance to a rectangle with round corners, negative inside.
fn to_box(at: Point, middle: Point, half: Point, radius: f32) -> f32 {
    let x = (at.0 - middle.0).abs() - half.0 + radius;
    let y = (at.1 - middle.1).abs() - half.1 + radius;
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
}

/// Part of the sign at a place, or nothing.
fn sign(at: Point, discs: Color, lines: Color) -> Option<Color> {
    let [a, b, c] = DISCS;
    if DISCS.iter().any(|disc| (at.0 - disc.0).hypot(at.1 - disc.1) < DISC) {
        return Some(discs);
    }
    let is_line = [(a, b), (b, c), (c, a)].iter().any(|(a, b)| to_segment(at, *a, *b) < LINE);
    is_line.then_some(lines)
}

/// The usual margin of the system around a square with round corners.
fn app(at: Point) -> Option<Color> {
    let side = 824.0 / 1024.0;
    if to_box(at, (0.5, 0.5), (side / 2.0, side / 2.0), 0.225 * side) > 0.0 {
        return None;
    }
    let within = ((at.0 - 0.5) / side + 0.5, (at.1 - 0.5) / side + 0.5);
    Some(sign(within, WHITE, PALE).unwrap_or(GREEN))
}

/// A sheet with a folded corner.
fn document(at: Point) -> Option<Color> {
    let (half, fold, edge) = ((0.35, 0.45), 0.2, 0.006);
    let distance = to_box(at, (0.5, 0.5), half, 0.03);
    // Distances from the right and the upper edge.
    let (right, top) = (0.5 + half.0 - at.0, at.1 - (0.5 - half.1));
    let cut = (fold - right - top) / std::f32::consts::SQRT_2;
    let distance = distance.max(cut);
    if distance > 0.0 {
        return None;
    }
    if distance > -edge {
        return Some(EDGE);
    }
    if right < fold && top < fold {
        let is_edge = right > fold - edge || top > fold - edge;
        return Some(if is_edge { EDGE } else { FOLD });
    }
    let side = 0.62;
    let within = ((at.0 - 0.5) / side + 0.5, (at.1 - 0.56) / side + 0.5);
    Some(sign(within, GREEN, GREEN).unwrap_or(PAPER))
}

fn draw(size: u32, shape: fn(Point) -> Option<Color>) -> RgbaImage {
    const SAMPLES: u32 = 8;
    RgbaImage::from_fn(size, size, |x, y| {
        let mut sum = [0.0; 3];
        let mut count = 0.0;
        for i in 0..SAMPLES * SAMPLES {
            let place = |pixel: u32, part: u32| {
                (pixel as f32 + (part as f32 + 0.5) / SAMPLES as f32) / size as f32
            };
            if let Some(color) = shape((place(x, i % SAMPLES), place(y, i / SAMPLES))) {
                (0..3).for_each(|channel| sum[channel] += color[channel]);
                count += 1.0;
            }
        }
        let [red, green, blue] = sum.map(|value| (value / f32::max(count, 1.0)).round() as u8);
        let alpha = count / (SAMPLES * SAMPLES) as f32 * 255.0;
        Rgba([red, green, blue, alpha.round() as u8])
    })
}

/// An icon file is a list of PNG files, each with its name and length.
fn icon(shape: fn(Point) -> Option<Color>) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut entries = Vec::new();
    for (name, size) in SIZES {
        let mut png = Cursor::new(Vec::new());
        draw(size, shape).write_to(&mut png, ImageFormat::Png)?;
        let png = png.into_inner();
        entries.extend(name);
        entries.extend(u32::try_from(png.len() + 8)?.to_be_bytes());
        entries.extend(png);
    }
    let mut file = b"icns".to_vec();
    file.extend(u32::try_from(entries.len() + 8)?.to_be_bytes());
    file.extend(entries);
    Ok(file)
}

fn main() -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::args().nth(1).ok_or("expected a folder")?);
    fs::write(folder.join("AppIcon.icns"), icon(app)?)?;
    fs::write(folder.join("MapIcon.icns"), icon(document)?)?;
    println!("Wrote the icons to {}", folder.display());
    Ok(())
}
