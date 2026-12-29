//! Reading images from packs and maps.

use std::collections::HashMap;
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, OnceLock};

use base64::Engine;
use image::{ImageReader, Limits};
use macdraft_core::geometry::{self, Bitmap};
use macdraft_core::library::Library;
use macdraft_core::map::{BitGrid, MapFile};
use macdraft_core::pack::PackError;
use macdraft_core::report;
use macdraft_core::scene::{Assets, Effect, Falloff, TextShape};
use macdraft_core::texture::{Source, TextureRef};
use macdraft_core::variant::Vec2;
use rayon::prelude::*;

use crate::fonts::Fonts;

/// Images come from untrusted files: larger ones are refused before they are decoded.
const MAX_SIDE: u32 = 16384;
const MAX_BYTES: u64 = 4 * (MAX_SIDE as u64) * (MAX_SIDE as u64);

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error("the image is not available")]
    Missing,
    #[error("the image is empty or too large")]
    Size,
    #[error(transparent)]
    Pack(#[from] PackError),
    #[error("the image cannot be decoded: {0}")]
    Decode(#[from] image::ImageError),
    #[error("the embedded image is damaged")]
    Embedded,
    #[error("the decoder failed")]
    Panic,
}

/// One size of an image, four bytes per pixel, not premultiplied.
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Decodes a picture from anywhere, such as a trace image (REQ-040). A defect in a decoder does
/// not take the whole program down.
pub fn decode_picture(bytes: &[u8]) -> Result<Pixels, ImageError> {
    let decode = || {
        check(reader(bytes)?.into_dimensions()?)?;
        let image = reader(bytes)?.decode()?.into_rgba8();
        Ok(Pixels { width: image.width(), height: image.height(), data: image.into_raw() })
    };
    catch_unwind(decode).unwrap_or(Err(ImageError::Panic))
}

/// The thumbnail the original keeps in a pack for an image, as a PNG file (REQ-045). `kind` is the
/// folder below `textures`, which decides the shape.
pub fn pack_thumbnail(bytes: &[u8], kind: &str) -> Result<Vec<u8>, ImageError> {
    use image::imageops::{self, FilterType};
    const SIDE: u32 = 64;
    const TILE: u32 = 256;
    const WIDEST: u32 = 228;
    let make = || {
        check(reader(bytes)?.into_dimensions()?)?;
        let mut image = reader(bytes)?.decode()?.into_rgba8();
        let scaled = |width: u32, height: u32, factor: f64| {
            let side = |value: u32| ((f64::from(value) * factor).round() as u32).max(1);
            (side(width), side(height))
        };
        image = match kind {
            // The upper left tile, filled with nothing where the image is smaller.
            "tilesets" | "patterns" => {
                let mut tile = image::RgbaImage::new(TILE, TILE);
                imageops::replace(
                    &mut tile,
                    &imageops::crop_imm(&image, 0, 0, TILE, TILE).to_image(),
                    0,
                    0,
                );
                imageops::resize(&tile, SIDE, SIDE, FilterType::CatmullRom)
            }
            // The visible part, scaled to a height and cut to a width.
            "walls" | "paths" => {
                let height = if kind == "walls" { 32 } else { 48 };
                let visible = image.enumerate_pixels().filter(|(_, _, pixel)| pixel[3] > 0);
                let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
                for (x, y, _) in visible {
                    (left, top, right, bottom) =
                        (left.min(x), top.min(y), right.max(x), bottom.max(y));
                }
                if left <= right {
                    image =
                        imageops::crop_imm(&image, left, top, right - left + 1, bottom - top + 1)
                            .to_image();
                }
                let factor = f64::from(height) / f64::from(image.height());
                let (width, height) = scaled(image.width(), image.height(), factor);
                let image = imageops::resize(&image, width, height, FilterType::CatmullRom);
                imageops::crop_imm(&image, 0, 0, width.min(WIDEST), height).to_image()
            }
            // The whole image within a square.
            _ => {
                let factor = f64::from(SIDE) / f64::from(image.width().max(image.height()));
                let (width, height) = scaled(image.width(), image.height(), factor);
                imageops::resize(&image, width, height, FilterType::CatmullRom)
            }
        };
        let mut file = Cursor::new(Vec::new());
        image.write_to(&mut file, image::ImageFormat::Png)?;
        Ok(file.into_inner())
    };
    catch_unwind(AssertUnwindSafe(make)).unwrap_or(Err(ImageError::Panic))
}

/// Decodes a picture that only describes something, at most `side` pixels wide and high. Returns a
/// PNG file. Opaque pictures ignore the transparency, which means height in terrain.
pub fn thumbnail(bytes: &[u8], side: u32, is_opaque: bool) -> Result<Vec<u8>, ImageError> {
    let shrink = || {
        check(reader(bytes)?.into_dimensions()?)?;
        let image = reader(bytes)?.decode()?.into_rgba8();
        let (width, height) = image.dimensions();
        let mut pixels = Pixels { width, height, data: image.into_raw() };
        if is_opaque {
            pixels.data.chunks_exact_mut(4).for_each(|pixel| pixel[3] = 255);
        }
        while pixels.width.max(pixels.height) > side.max(1) {
            pixels = pixels.halved();
        }
        let Pixels { width, height, data } = pixels;
        let image = image::RgbaImage::from_raw(width, height, data).ok_or(ImageError::Size)?;
        let mut file = Cursor::new(Vec::new());
        image.write_to(&mut file, image::ImageFormat::Png)?;
        Ok(file.into_inner())
    };
    catch_unwind(AssertUnwindSafe(shrink)).unwrap_or(Err(ImageError::Panic))
}

/// A picture of a shape of light that macDraft draws itself, on a dark ground, as a PNG file.
pub fn light_preview(falloff: Falloff, side: u32) -> Result<Vec<u8>, ImageError> {
    const GROUND: f64 = 32.0;
    const LIGHT: [f64; 3] = [236.0, 205.0, 139.0];
    let side = side.clamp(1, 512);
    let half = f64::from(side) / 2.0;
    let image = image::RgbaImage::from_fn(side, side, |x, y| {
        let at = Vec2::new(f64::from(x) + 0.5 - half, f64::from(y) + 0.5 - half);
        let strength = falloff.strength(at.length() / half);
        let channel = |light: f64| (GROUND + light * strength).clamp(0.0, 255.0) as u8;
        image::Rgba([channel(LIGHT[0]), channel(LIGHT[1]), channel(LIGHT[2]), 255])
    });
    let mut file = Cursor::new(Vec::new());
    image.write_to(&mut file, image::ImageFormat::Png)?;
    Ok(file.into_inner())
}

/// All images a map can refer to.
pub struct Images {
    map: Arc<MapFile>,
    library: Arc<Library>,
    sizes: Mutex<HashMap<TextureRef, Option<(u32, u32)>>>,
    outlines: Mutex<HashMap<TextureRef, Arc<Outlines>>>,
    /// Searched when the first text is drawn.
    fonts: OnceLock<Arc<Fonts>>,
}

type Outlines = Vec<Vec<Vec2>>;

/// Images are shrunk to this side before their outlines are followed.
const OUTLINE_SIDE: u32 = 1024;
/// How far outlines may be from the image, in its pixels.
const OUTLINE_TOLERANCE: f64 = 1.5;

impl Images {
    pub fn new(map: Arc<MapFile>, library: Arc<Library>) -> Self {
        let (sizes, outlines) = Default::default();
        Self { map, library, sizes, outlines, fonts: OnceLock::new() }
    }

    /// Uses other fonts than those of the system.
    pub fn with_fonts(mut self, fonts: Arc<Fonts>) -> Self {
        self.fonts = OnceLock::from(fonts);
        self
    }

    fn bytes(&self, texture: &TextureRef) -> Result<Vec<u8>, ImageError> {
        if let Source::Embedded(name) = texture.source() {
            let data = self.map.embedded_data(name).ok_or(ImageError::Missing)?;
            let engine = base64::engine::general_purpose::STANDARD;
            return engine.decode(data).map_err(|_| ImageError::Embedded);
        }
        let pack = report::resolve(&self.map, &self.library, texture);
        Ok(pack.map_err(|_| ImageError::Missing)?.read(texture.path())?)
    }

    /// Size of an embedded image without a file header.
    fn raw_size(&self, texture: &TextureRef) -> Option<(u32, u32)> {
        let Source::Embedded(name) = texture.source() else { return None };
        let image = self.map.world.embedded.get(name).filter(|image| !image.is_png)?;
        Some((u32::try_from(image.width).ok()?, u32::try_from(image.height).ok()?))
    }

    fn read_size(&self, texture: &TextureRef) -> Result<(u32, u32), ImageError> {
        let size = match self.raw_size(texture) {
            Some(size) => size,
            None => reader(&self.bytes(texture)?)?.into_dimensions()?,
        };
        check(size)
    }

    /// A defect in a decoder must not take the whole program down.
    pub fn decode(&self, texture: &TextureRef) -> Result<Pixels, ImageError> {
        let result = catch_unwind(AssertUnwindSafe(|| self.decode_unguarded(texture)));
        result.unwrap_or(Err(ImageError::Panic))
    }

    fn decode_unguarded(&self, texture: &TextureRef) -> Result<Pixels, ImageError> {
        let bytes = self.bytes(texture)?;
        if let Some(size) = self.raw_size(texture) {
            let (width, height) = check(size)?;
            let expected = width as usize * height as usize * 4;
            let is_complete = bytes.len() == expected;
            return is_complete
                .then_some(Pixels { width, height, data: bytes })
                .ok_or(ImageError::Embedded);
        }
        check(reader(&bytes)?.into_dimensions()?)?;
        let image = reader(&bytes)?.decode()?.into_rgba8();
        Ok(Pixels { width: image.width(), height: image.height(), data: image.into_raw() })
    }
}

impl Assets for Images {
    fn size(&self, texture: &TextureRef) -> Option<(u32, u32)> {
        let lock = || self.sizes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(size) = lock().get(texture) {
            return *size;
        }
        let size = self.read_size(texture).ok();
        lock().insert(texture.clone(), size);
        size
    }

    fn outlines(&self, texture: &TextureRef) -> Arc<Outlines> {
        let lock = || self.outlines.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(outlines) = lock().get(texture) {
            return outlines.clone();
        }
        let outlines = self.decode(texture).map(outlines_of).unwrap_or_default();
        let outlines = Arc::new(outlines);
        lock().insert(texture.clone(), outlines.clone());
        outlines
    }

    fn text(&self, font: &str, text: &str) -> TextShape {
        self.fonts.get_or_init(Fonts::system).shape(font, text)
    }
}

/// Outlines of the parts with at least half opacity.
fn outlines_of(mut image: Pixels) -> Outlines {
    let mut scale = 1.0;
    while image.width.max(image.height) > OUTLINE_SIDE {
        image = image.halved();
        scale *= 2.0;
    }
    // One empty point around the image closes all outlines.
    let (width, height) = (image.width + 2, image.height + 2);
    let mut bits = vec![0; (width as usize * height as usize).div_ceil(8)];
    for (i, pixel) in image.data.chunks_exact(4).enumerate() {
        if pixel[3] > 127 {
            let (x, y) = (i % image.width as usize + 1, i / image.width as usize + 1);
            let bit = y * width as usize + x;
            bits[bit / 8] |= 1 << (bit % 8);
        }
    }
    let Some(grid) = BitGrid::new(width, height, bits) else { return Vec::new() };
    let bitmap = Bitmap { grid: &grid, cell: scale, offsets: None, strength: 0.0, margin: 1.0 };
    let middle = Vec2::new(0.5, 0.5) * scale;
    let outlines = bitmap.outlines().into_iter().map(|outline| {
        let outline = outline.into_iter().map(|point| point + middle).collect::<Vec<_>>();
        geometry::simplify(&outline, OUTLINE_TOLERANCE)
    });
    outlines.filter(|outline| outline.len() > 2).collect()
}

fn check((width, height): (u32, u32)) -> Result<(u32, u32), ImageError> {
    let is_valid = (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height);
    is_valid.then_some((width, height)).ok_or(ImageError::Size)
}

fn reader(bytes: &[u8]) -> Result<ImageReader<Cursor<&[u8]>>, ImageError> {
    // The content decides about the format, file names are sometimes wrong.
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(image::ImageError::IoError)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_BYTES * 2);
    reader.limits(limits);
    Ok(reader)
}

impl Pixels {
    /// A pattern that cannot be mistaken for a real texture.
    pub fn placeholder() -> Self {
        let (width, height) = (64, 64);
        let pixel = |i: u32| {
            let is_dark = (i % width / 16 + i / width / 16).is_multiple_of(2);
            if is_dark {
                [40, 0, 40, 255]
            } else {
                [255, 0, 220, 255]
            }
        };
        Self { width, height, data: (0..width * height).flat_map(pixel).collect() }
    }

    pub fn white() -> Self {
        Self { width: 1, height: 1, data: vec![255; 4] }
    }

    /// The upper left part of an image. A smaller image is repeated.
    pub fn window(self, (width, height): (u32, u32)) -> Self {
        if (self.width, self.height) == (width, height) {
            return self;
        }
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        let stride = self.width as usize * 4;
        for y in 0..height {
            let row = &self.data[(y % self.height) as usize * stride..][..stride];
            let part = row.iter().cycle().take(width as usize * 4);
            data.extend(part);
        }
        Self { width, height, data }
    }

    /// Half the width and height. Transparent pixels do not influence the colour of the others.
    pub fn halved(&self) -> Self {
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let columns: Vec<_> = (0..width).map(|x| span(x, width, self.width)).collect();
        let mut data = vec![0; width as usize * height as usize * 4];
        data.par_chunks_mut(width as usize * 4).enumerate().for_each(|(y, row)| {
            let (top, rows) = span(y as u32, height, self.height);
            for (pixel, (left, weights)) in row.chunks_exact_mut(4).zip(&columns) {
                let mut sum = [0.0_f32; 4];
                let mut total = 0.0;
                for (dy, vertical) in rows.iter().enumerate() {
                    for (dx, horizontal) in weights.iter().enumerate() {
                        let at = ((top + dy) * self.width as usize + left + dx) * 4;
                        let source = &self.data[at..at + 4];
                        let weight = vertical * horizontal;
                        let alpha = weight * f32::from(source[3]);
                        for channel in 0..3 {
                            sum[channel] += alpha * f32::from(source[channel]);
                        }
                        sum[3] += alpha;
                        total += weight;
                    }
                }
                if sum[3] > 0.0 {
                    for channel in 0..3 {
                        pixel[channel] = (sum[channel] / sum[3]).round() as u8;
                    }
                }
                pixel[3] = (sum[3] / total).round() as u8;
            }
        });
        Self { width, height, data }
    }
}

/// An image prepared for recolouring. The result is `base + share * colour`. Because this is a sum,
/// it may be filtered and shrunk without disturbing the decision which pixels are recoloured.
pub struct Recolorable {
    pub base: Pixels,
    /// Red is the share of the new colour, green is 1 where its alpha applies.
    pub share: Pixels,
}

impl Recolorable {
    pub fn new(mut base: Pixels, effect: &Effect) -> Self {
        let mut share = vec![0; base.data.len()];
        let pixels = base.data.par_chunks_exact_mut(4).zip(share.par_chunks_exact_mut(4));
        pixels.for_each(|(pixel, share)| {
            let [red, green, blue] = [0, 1, 2].map(|i| f64::from(pixel[i]) / 255.0);
            let rest = (green + blue) / 2.0;
            // Share of the pixel that is recoloured, and what is added as white.
            let (amount, highlight) = match effect {
                Effect::Recolor { limits, .. } => {
                    let is_reddish = (green - blue).abs() <= limits.red_tolerance
                        && 1.0 - rest >= limits.min_saturation
                        && red - rest > limits.min_redness;
                    let brightness = 0.299 * red + 0.587 * green + 0.114 * blue;
                    (f64::from(u8::from(is_reddish)), (brightness - 0.333).max(0.0))
                }
                _ => {
                    let x = ((red - rest) / 0.5).clamp(0.0, 1.0);
                    (x * x * (3.0 - 2.0 * x), 0.0)
                }
            };
            let byte = |value: f64| (value * 255.0).round() as u8;
            for (channel, value) in pixel.iter_mut().zip([red, green, blue]) {
                *channel = byte(value * (1.0 - amount) + highlight * amount);
            }
            let applies = if matches!(effect, Effect::Recolor { .. }) { amount } else { 1.0 };
            let colour = red * amount * (1.0 - highlight);
            share.copy_from_slice(&[byte(colour), byte(applies), 0, pixel[3]]);
        });
        let share = Pixels { width: base.width, height: base.height, data: share };
        Self { base, share }
    }
}

/// First source pixel and the weights of all source pixels below target pixel `i`.
fn span(i: u32, target: u32, source: u32) -> (usize, Vec<f32>) {
    let ratio = f64::from(source) / f64::from(target);
    let (start, end) = (f64::from(i) * ratio, f64::from(i + 1) * ratio);
    let (first, last) = (start.floor() as usize, (end - 1e-6).floor() as usize);
    let weight = |p: usize| (end.min(p as f64 + 1.0) - start.max(p as f64)) as f32;
    (first, (first..=last.min(source as usize - 1)).map(weight).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_ignores_the_colour_of_transparent_pixels() {
        let data = vec![200, 100, 0, 255, 9, 9, 9, 0, 200, 100, 0, 255, 9, 9, 9, 0];
        let half = Pixels { width: 2, height: 2, data }.halved();
        assert_eq!(half, Pixels { width: 1, height: 1, data: vec![200, 100, 0, 128] });
    }

    #[test]
    fn recolouring_keeps_other_pixels() {
        let data = vec![200, 0, 0, 255, 10, 20, 200, 255];
        let image = Pixels { width: 2, height: 1, data };
        let effect =
            Effect::Recolor { limits: macdraft_core::pack::ColorOverrides::DEFAULT, opacity: 1.0 };
        let Recolorable { base, share } = Recolorable::new(image, &effect);
        assert_eq!(base.data, [0, 0, 0, 255, 10, 20, 200, 255]);
        assert_eq!(share.data, [200, 255, 0, 255, 0, 0, 0, 255]);
    }

    #[test]
    fn odd_sizes_use_every_pixel() {
        let data = [0, 0, 255].iter().flat_map(|v| [*v, *v, *v, 255]).collect();
        let half = Pixels { width: 3, height: 1, data }.halved();
        assert_eq!((half.width, half.data[0]), (1, 85));
    }

    #[test]
    fn previews_are_limited() {
        let file = |width, height| {
            let mut file = Cursor::new(Vec::new());
            let image = image::RgbaImage::from_pixel(width, height, image::Rgba([9, 8, 7, 255]));
            image.write_to(&mut file, image::ImageFormat::Png).unwrap();
            file.into_inner()
        };
        let size = |bytes: &[u8]| reader(bytes).unwrap().into_dimensions().unwrap();
        assert_eq!(size(&thumbnail(&file(100, 40), 100, false).unwrap()), (100, 40));
        assert_eq!(size(&thumbnail(&file(100, 40), 99, true).unwrap()), (50, 20));
        assert!(thumbnail(&file(MAX_SIDE + 1, 1), 99, false).is_err());
        assert!(thumbnail(b"no image", 99, false).is_err());
        let damaged = file(100, 40);
        assert!(thumbnail(&damaged[..damaged.len() / 2], 99, false).is_err());
    }

    #[test]
    fn thumbnails_of_packs_follow_their_kind() {
        let file = |width, height, visible: Option<(u32, u32, u32, u32)>| {
            let mut file = Cursor::new(Vec::new());
            let image = image::RgbaImage::from_fn(width, height, |x, y| {
                let shown =
                    visible.is_none_or(|(l, t, r, b)| (l..r).contains(&x) && (t..b).contains(&y));
                image::Rgba([9, 8, 7, if shown { 255 } else { 0 }])
            });
            image.write_to(&mut file, image::ImageFormat::Png).unwrap();
            file.into_inner()
        };
        let size = |bytes: &[u8]| reader(bytes).unwrap().into_dimensions().unwrap();
        let thumb = |bytes: &[u8], kind| size(&pack_thumbnail(bytes, kind).unwrap());
        assert_eq!(thumb(&file(1024, 2048, None), "tilesets"), (64, 64));
        assert_eq!(thumb(&file(100, 100, None), "patterns"), (64, 64));
        // Only the visible 400 × 64 pixels count: half as high, and cut.
        let wall = file(512, 128, Some((10, 20, 410, 84)));
        assert_eq!(thumb(&wall, "walls"), (200, 32));
        assert_eq!(thumb(&file(1000, 96, None), "paths"), (228, 48));
        assert_eq!(thumb(&file(50, 50, Some((0, 0, 0, 0))), "walls"), (32, 32));
        assert_eq!(thumb(&file(300, 150, None), "objects"), (64, 32));
        assert_eq!(thumb(&file(10, 20, None), "portals"), (32, 64), "small images grow");
        assert!(pack_thumbnail(b"no image", "objects").is_err());
        assert!(pack_thumbnail(&file(MAX_SIDE + 1, 1, None), "walls").is_err());
    }

    #[test]
    fn outlines_of_round_images_are_round() {
        let pixel = |i: u32| {
            let distance = (f64::from(i % 256) - 127.5).hypot(f64::from(i / 256) - 127.5);
            [0, 0, 0, if distance < 100.0 { 255 } else { 0 }]
        };
        let data = (0..256 * 256).flat_map(pixel).collect();
        let outlines = outlines_of(Pixels { width: 256, height: 256, data });
        assert_eq!(outlines.len(), 1);
        let line = &outlines[0];
        assert!((12..200).contains(&line.len()), "{}", line.len());
        for (a, b) in line.iter().zip(line.iter().cycle().skip(1)) {
            for point in [*a, a.lerp(*b, 0.5)] {
                let distance = (point - Vec2::new(128.0, 128.0)).length();
                assert!((distance - 100.0).abs() < 2.5, "{distance}");
            }
        }
    }
}
