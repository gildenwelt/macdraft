//! Reading images from packs and maps.

use std::collections::HashMap;
use std::io::Cursor;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use base64::Engine;
use image::{ImageReader, Limits};
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::pack::PackError;
use macdraft_core::report;
use macdraft_core::scene::{Effect, ImageSizes};
use macdraft_core::texture::{Source, TextureRef};
use rayon::prelude::*;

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

/// Decodes a picture that only describes something, at most `side` pixels wide and high. Returns a
/// PNG file.
pub fn thumbnail(bytes: &[u8], side: u32) -> Result<Vec<u8>, ImageError> {
    let shrink = || {
        check(reader(bytes)?.into_dimensions()?)?;
        let image = reader(bytes)?.decode()?.into_rgba8();
        let (width, height) = image.dimensions();
        let mut pixels = Pixels { width, height, data: image.into_raw() };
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

/// All images a map can refer to.
pub struct Images {
    map: Arc<MapFile>,
    library: Arc<Library>,
    sizes: Mutex<HashMap<TextureRef, Option<(u32, u32)>>>,
}

impl Images {
    pub fn new(map: Arc<MapFile>, library: Arc<Library>) -> Self {
        Self { map, library, sizes: Mutex::default() }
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

impl ImageSizes for Images {
    fn size(&self, texture: &TextureRef) -> Option<(u32, u32)> {
        let lock = || self.sizes.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(size) = lock().get(texture) {
            return *size;
        }
        let size = self.read_size(texture).ok();
        lock().insert(texture.clone(), size);
        size
    }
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
    pub fn window(self, side: u32) -> Self {
        if self.width == side && self.height == side {
            return self;
        }
        let mut data = Vec::with_capacity(side as usize * side as usize * 4);
        let stride = self.width as usize * 4;
        for y in 0..side {
            let row = &self.data[(y % self.height) as usize * stride..][..stride];
            let part = row.iter().cycle().take(side as usize * 4);
            data.extend(part);
        }
        Self { width: side, height: side, data }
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
                Effect::Recolor(limits) => {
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
            let applies = if matches!(effect, Effect::Recolor(_)) { amount } else { 1.0 };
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
        let effect = Effect::Recolor(macdraft_core::pack::ColorOverrides::DEFAULT);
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
        assert_eq!(size(&thumbnail(&file(100, 40), 100).unwrap()), (100, 40));
        assert_eq!(size(&thumbnail(&file(100, 40), 99).unwrap()), (50, 20));
        assert!(thumbnail(&file(MAX_SIDE + 1, 1), 99).is_err());
        assert!(thumbnail(b"no image", 99).is_err());
        let damaged = file(100, 40);
        assert!(thumbnail(&damaged[..damaged.len() / 2], 99).is_err());
    }
}
