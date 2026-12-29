//! Image files, drawn in tiles (DEC-007).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::ops::ControlFlow;
use std::path::Path;

use image::codecs::jpeg::{JpegEncoder, PixelDensity};
use image::ExtendedColorType;
use macdraft_core::scene::CELL;
use macdraft_core::variant::Vec2;
use tempfile::NamedTempFile;

use crate::renderer::{RenderError, Renderer};

/// Largest side of a WebP file.
const WEBP_MAX: u32 = 16383;
/// Largest side of a JPEG file.
const JPEG_MAX: u32 = 65535;
/// Larger images are certainly a mistake.
const PNG_MAX: u32 = 1 << 18;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Format {
    Png,
    WebpLossless,
    /// Quality from 1 to 100.
    Webp(u8),
    /// Quality from 1 to 100 (REQ-043).
    Jpeg(u8),
}

/// Part of a map, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct ExportOptions {
    pub format: Format,
    /// Pixels per cell.
    pub ppi: u32,
    pub area: Area,
    /// Replace an existing file.
    pub overwrite: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("the map has no such level")]
    Level,
    #[error("the area is empty or outside the map")]
    Area,
    #[error(
        "WebP allows at most {WEBP_MAX} pixels per side, the highest possible PPI is {highest}"
    )]
    TooLargeForWebp { highest: u32 },
    #[error(
        "JPEG allows at most {JPEG_MAX} pixels per side, the highest possible PPI is {highest}"
    )]
    TooLargeForJpeg { highest: u32 },
    #[error("the JPEG file cannot be created: {0}")]
    Jpeg(String),
    #[error("the image is too large")]
    TooLarge,
    #[error("the file already exists")]
    Exists,
    #[error("the export was cancelled")]
    Cancelled,
    #[error("the file cannot be written: {0}")]
    Io(#[from] std::io::Error),
    #[error("the PNG file cannot be written: {0}")]
    Png(#[from] png::EncodingError),
    #[error("the WebP file cannot be created")]
    Webp,
    #[error("too much blocks the sight for a Universal VTT file")]
    Sight,
    #[error(transparent)]
    Render(#[from] RenderError),
}

/// Called with the number of finished tiles and their total number.
pub type Progress<'a> = &'a mut dyn FnMut(u32, u32) -> ControlFlow<()>;

impl ExportOptions {
    /// Size of the image in pixels, if it is allowed for the format.
    pub fn size(&self, columns: u32, rows: u32) -> Result<(u32, u32), ExportError> {
        let Area { x, y, width, height } = self.area;
        let fits = |start: u32, length: u32, limit| {
            length > 0 && start.checked_add(length).is_some_and(|end| end <= limit)
        };
        if !fits(x, width, columns) || !fits(y, height, rows) || self.ppi == 0 {
            return Err(ExportError::Area);
        }
        let side = |cells: u32| cells.checked_mul(self.ppi).filter(|side| *side <= PNG_MAX);
        let (Some(wide), Some(high)) = (side(width), side(height)) else {
            return Err(ExportError::TooLarge);
        };
        let side = wide.max(high);
        match self.format {
            Format::Png => {}
            Format::Jpeg(_) if side > JPEG_MAX => {
                return Err(ExportError::TooLargeForJpeg { highest: JPEG_MAX / width.max(height) });
            }
            Format::Jpeg(_) => {}
            Format::Webp(_) | Format::WebpLossless if side > WEBP_MAX => {
                return Err(ExportError::TooLargeForWebp { highest: WEBP_MAX / width.max(height) });
            }
            Format::Webp(_) | Format::WebpLossless => {}
        }
        Ok((wide, high))
    }
}

/// Writes an image file. The file appears only when it is complete.
pub fn export(
    renderer: &mut Renderer,
    options: &ExportOptions,
    path: &Path,
    progress: Progress,
) -> Result<(), ExportError> {
    let size = prepare(renderer, options, path)?;
    let mut file = temporary(path)?;
    encode(renderer, options, size, progress, file.as_file_mut())?;
    finish(file, path, options.overwrite)
}

/// Writes a file that holds the encoded image, such as a Universal VTT file (REQ-042). `wrap`
/// makes its content from the image. The file appears only when it is complete.
pub fn export_wrapped(
    renderer: &mut Renderer,
    options: &ExportOptions,
    path: &Path,
    progress: Progress,
    wrap: impl FnOnce(&[u8]) -> String,
) -> Result<(), ExportError> {
    let size = prepare(renderer, options, path)?;
    let mut image = Vec::new();
    encode(renderer, options, size, progress, &mut image)?;
    let content = wrap(&image);
    drop(image);
    let mut file = temporary(path)?;
    file.write_all(content.as_bytes())?;
    finish(file, path, options.overwrite)
}

/// The size of the image, if it can be written to `path`.
fn prepare(
    renderer: &Renderer,
    options: &ExportOptions,
    path: &Path,
) -> Result<(u32, u32), ExportError> {
    let map = renderer.map_size();
    let size = options.size((map.x / CELL) as u32, (map.y / CELL) as u32)?;
    if !options.overwrite && path.exists() {
        return Err(ExportError::Exists);
    }
    Ok(size)
}

/// A file next to `path` that becomes it when it is complete.
fn temporary(path: &Path) -> Result<NamedTempFile, ExportError> {
    let folder = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    builder.prefix(".macdraft-");
    #[cfg(unix)]
    {
        // Like any other new file. The system removes what the user does not allow.
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    Ok(builder.tempfile_in(folder)?)
}

/// Draws the image and writes it in its format.
fn encode(
    renderer: &mut Renderer,
    options: &ExportOptions,
    (width, height): (u32, u32),
    progress: Progress,
    file: &mut dyn Write,
) -> Result<(), ExportError> {
    match options.format {
        Format::Png => {
            let mut out = BufWriter::new(file);
            let mut encoder = png::Encoder::new(&mut out, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            // One cell is one inch.
            let per_metre = (f64::from(options.ppi) / 0.0254).round() as u32;
            let unit = png::Unit::Meter;
            encoder.set_pixel_dims(Some(png::PixelDimensions {
                xppu: per_metre,
                yppu: per_metre,
                unit,
            }));
            let mut image = encoder.write_header()?;
            let mut writer = image.stream_writer()?;
            draw(renderer, options, (width, height), progress, |rows| {
                writer.write_all(rows).map_err(ExportError::from)
            })?;
            writer.finish()?;
            image.finish()?;
            out.flush()?;
        }
        Format::Jpeg(quality) => {
            // Without alpha: what is transparent becomes black, like a premultiplied image
            // (DEC-052). The encoder needs the complete image.
            let mut image = Vec::with_capacity(width as usize * height as usize * 3);
            draw(renderer, options, (width, height), progress, |rows| {
                image.extend(rows.chunks_exact(4).flat_map(|pixel| {
                    let alpha = u16::from(pixel[3]);
                    let channel = |value: u8| ((u16::from(value) * alpha + 127) / 255) as u8;
                    [channel(pixel[0]), channel(pixel[1]), channel(pixel[2])]
                }));
                Ok(())
            })?;
            let mut encoder = JpegEncoder::new_with_quality(file, quality.clamp(1, 100));
            // One cell is one inch.
            let dots = u16::try_from(options.ppi).unwrap_or(u16::MAX);
            encoder.set_pixel_density(PixelDensity::dpi(dots));
            let jpeg = |error: image::ImageError| ExportError::Jpeg(error.to_string());
            encoder.encode(&image, width, height, ExtendedColorType::Rgb8).map_err(jpeg)?;
        }
        Format::Webp(_) | Format::WebpLossless => {
            // The encoder needs the complete image.
            let mut image = Vec::with_capacity(width as usize * height as usize * 4);
            draw(renderer, options, (width, height), progress, |rows| {
                image.extend_from_slice(rows);
                Ok(())
            })?;
            let encoder = webp::Encoder::from_rgba(&image, width, height);
            let mut config = webp::WebPConfig::new().map_err(|()| ExportError::Webp)?;
            if let Format::Webp(quality) = options.format {
                config.quality = f32::from(quality.clamp(1, 100));
            } else {
                config.lossless = 1;
                config.quality = 75.0;
            }
            let encoded = encoder.encode_advanced(&config).map_err(|_| ExportError::Webp)?;
            // Encoding a large image takes a while.
            let side = renderer.tile();
            let Area { x, y, width: columns, height: rows } = options.area;
            let corner = |x: u32, y: u32| Vec2::new(f64::from(x), f64::from(y)) * CELL;
            renderer.set_frame([corner(x, y), corner(x + columns, y + rows)]);
            let total = width.div_ceil(side) * height.div_ceil(side);
            check(progress(total, total))?;
            file.write_all(&encoded)?;
        }
    }
    Ok(())
}

fn finish(file: NamedTempFile, path: &Path, overwrite: bool) -> Result<(), ExportError> {
    file.as_file().sync_all()?;
    let result: Result<File, _> =
        if overwrite { file.persist(path) } else { file.persist_noclobber(path) };
    match result {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(ExportError::Exists)
        }
        Err(error) => Err(error.error.into()),
    }
}

fn check(flow: ControlFlow<()>) -> Result<(), ExportError> {
    if flow.is_break() {
        return Err(ExportError::Cancelled);
    }
    Ok(())
}

/// Draws the image and passes on complete rows from top to bottom.
fn draw(
    renderer: &mut Renderer,
    options: &ExportOptions,
    (width, height): (u32, u32),
    progress: Progress,
    mut write: impl FnMut(&[u8]) -> Result<(), ExportError>,
) -> Result<(), ExportError> {
    let side = renderer.tile();
    let (left, top) = (options.area.x * options.ppi, options.area.y * options.ppi);
    let total = width.div_ceil(side) * height.div_ceil(side);
    let mut done = 0;
    for y in (0..height).step_by(side as usize) {
        let rows = side.min(height - y);
        let stride = width as usize * 4;
        let mut strip = vec![0; stride * rows as usize];
        for x in (0..width).step_by(side as usize) {
            check(progress(done, total))?;
            let columns = side.min(width - x);
            let tile = renderer.draw(options.ppi, [left + x, top + y], [columns, rows])?;
            let start = x as usize * 4;
            for (row, part) in strip.chunks_exact_mut(stride).zip(tile.chunks(columns as usize * 4))
            {
                row[start..start + part.len()].copy_from_slice(part);
            }
            done += 1;
        }
        write(&strip)?;
    }
    // The caller may have changed its mind during the last tile.
    check(progress(done, total))
}
