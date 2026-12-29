//! Texts with their boxes (DEC-023).

use super::{rgba, vertex, Builder, Effect, Kind, Stage};
use crate::geometry;
use crate::map::{BoxShape, Text, TextBox};
use crate::variant::{Color, Vec2};

/// Map units per unit of font sizes and border widths.
const SCALE: f64 = 4.0;
const MAX_CORNER: f64 = 256.0;
const CORNER_STEPS: usize = 16;
/// Longest text in characters.
const MAX_LENGTH: usize = 4096;
const MAX_SIZE: f64 = 4096.0;

/// The outlines of a text. Lengths are shares of the font size. The origin is the beginning of the
/// base line, y points down.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextShape {
    /// For each character that has any.
    pub outlines: Vec<Vec<Vec<Vec2>>>,
    pub width: f64,
    /// Width of a space.
    pub space: f64,
    /// Both are positive.
    pub ascent: f64,
    pub descent: f64,
    /// Whether the font is another one than the wanted.
    pub is_replaced: bool,
    /// Characters without a picture in any font.
    pub unknown: usize,
}

/// Upper left corner and size of the field of a text, with its box (REQ-028).
pub fn text_frame(text: &Text, shape: &TextShape) -> (Vec2, Vec2) {
    let size = text.font_size * SCALE;
    let border = text.text_box.as_ref().map_or(0.0, |b| limit(b.border_width)) * SCALE;
    let inner =
        Vec2::new((shape.width + shape.space) * size, (shape.ascent + shape.descent) * size);
    let whole = inner + Vec2::new(border, border) * 2.0;
    let is_usable = whole.x.is_finite() && whole.y.is_finite();
    (text.position, if is_usable { whole } else { Vec2::default() })
}

fn limit(width: f64) -> f64 {
    if width.is_finite() {
        width.clamp(0.0, MAX_SIZE)
    } else {
        0.0
    }
}

impl Builder<'_> {
    pub(super) fn texts(&mut self, texts: &[Text]) {
        let mut incomplete = 0;
        for text in texts {
            let is_usable = text.text.chars().nth(MAX_LENGTH).is_none()
                && (0.0..=MAX_SIZE).contains(&text.font_size)
                && text.position.length().is_finite();
            if !is_usable {
                incomplete += 1;
                continue;
            }
            let shape = self.assets.text(&text.font_name, &text.text);
            if shape.is_replaced {
                self.missing_fonts.insert(text.font_name.clone());
            }
            incomplete += usize::from(shape.unknown > 0);
            self.text(text, &shape);
        }
        if incomplete > 0 {
            self.not_drawn.insert("texts", incomplete);
        }
    }

    fn text(&mut self, text: &Text, shape: &TextShape) {
        let size = text.font_size * SCALE;
        let border = text.text_box.as_ref().map_or(0.0, |b| limit(b.border_width)) * SCALE;
        if let Some(text_box) = &text.text_box {
            // The field is a space wider than the text, which is centred in it.
            let inner = Vec2::new(
                (shape.width + shape.space) * size,
                (shape.ascent + shape.descent) * size,
            );
            self.text_box(text_box, text.position, inner, border);
        }
        let start = text.position
            + Vec2::new(border + shape.space / 2.0 * size, border + shape.ascent * size);
        let color = rgba(text.color);
        let part = self.part(1, Kind::Floor, None, Effect::Plain);
        part.stage = Stage::Overlay;
        for outlines in &shape.outlines {
            let (points, indices) = geometry::fill(outlines);
            let first = part.vertices.len() as u32;
            let points = points.into_iter().map(|point| start + point * size);
            part.vertices.extend(points.map(|point| vertex(point, Vec2::default(), color)));
            part.indices.extend(indices.into_iter().map(|i| i + first));
        }
    }

    fn text_box(&mut self, text_box: &TextBox, position: Vec2, inner: Vec2, border: f64) {
        let size = inner + Vec2::new(border, border) * 2.0;
        let radius = match text_box.shape {
            BoxShape::Square => 0.0,
            BoxShape::Rounded => MAX_CORNER.min(size.x / 2.0).min(size.y / 2.0),
        };
        let outer = rounded(position, size, radius);
        let inside =
            rounded(position + Vec2::new(border, border), inner, (radius - border).max(0.0));
        let part = self.part(1, Kind::Floor, None, Effect::Plain);
        part.stage = Stage::Overlay;
        let mut push = |points: &[Vec2], color: Color| {
            let first = part.vertices.len() as u32;
            let color = rgba(color);
            part.vertices.extend(points.iter().map(|p| vertex(*p, Vec2::default(), color)));
            first
        };
        let count = outer.len() as u32;
        let first = push(&inside, text_box.background);
        let mut indices: Vec<u32> =
            (1..count - 1).flat_map(|i| [first, first + i, first + i + 1]).collect();
        if border > 0.0 {
            let (first, second) = (push(&outer, text_box.border), push(&inside, text_box.border));
            for i in 0..count {
                let next = (i + 1) % count;
                let [a, b, c, d] = [first + i, first + next, second + i, second + next];
                indices.extend([a, b, c, c, b, d]);
            }
        }
        part.indices = indices;
    }
}

/// The outline of a box, with the same number of points for every radius.
fn rounded(position: Vec2, size: Vec2, radius: f64) -> Vec<Vec2> {
    let centres = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    let inner = size - Vec2::new(radius, radius) * 2.0;
    let corner = |(i, (x, y)): (usize, (f64, f64))| {
        let centre = position + Vec2::new(radius + x * inner.x, radius + y * inner.y);
        (0..=CORNER_STEPS).map(move |step| {
            let quarters = i as f64 + step as f64 / CORNER_STEPS as f64;
            let angle = quarters * std::f64::consts::FRAC_PI_2;
            centre + Vec2::new(-radius, 0.0).rotated(angle)
        })
    };
    centres.into_iter().enumerate().flat_map(corner).collect()
}
