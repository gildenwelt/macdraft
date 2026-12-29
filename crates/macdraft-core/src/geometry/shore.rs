//! Distance of water to its shore, as a small image (DEC-024).

use super::clip;
use crate::variant::Vec2;

/// Smallest distance between two samples in map units.
const SPACING: f64 = 16.0;
const MAX_SAMPLES: f64 = (1 << 22) as f64;
/// Steps along all shores together.
const MAX_STEPS: usize = 1 << 26;
/// Parts of a map unit that can be told apart.
const PRECISION: f64 = 16.0;
/// Greater distances are cut.
pub const MAX_DISTANCE: f64 = u16::MAX as f64 / PRECISION;

#[derive(Debug, Clone, PartialEq)]
pub struct ShoreDistance {
    /// Position of the upper left corner of the image.
    pub origin: Vec2,
    /// Map units per pixel. The samples lie in the middle of the pixels.
    pub spacing: f64,
    pub width: u32,
    pub height: u32,
    /// Four bytes per pixel. The first two are the distance in 1/16 map units, the higher one
    /// first.
    pub pixels: Vec<u8>,
}

/// Measures distances up to `reach` for the part between two corners. Returns nothing if the
/// shores are too complex.
pub fn shore_distance(
    shores: &[&[Vec2]],
    [low, high]: [Vec2; 2],
    reach: f64,
) -> Option<ShoreDistance> {
    let reach = reach.clamp(0.0, MAX_DISTANCE);
    // Shores outside count as well.
    let margin = Vec2::new(1.0, 1.0) * (reach + SPACING);
    let (low, high) = (low - margin, high + margin);
    let size = high - low;
    let spacing = SPACING.max((size.x * size.y / MAX_SAMPLES).sqrt());
    let count = |length: f64| (length / spacing).ceil().max(1.0) as usize;
    let (width, height) = (count(size.x), count(size.y));
    let position = |x: usize, y: usize| low + Vec2::new(x as f64 + 0.5, y as f64 + 0.5) * spacing;

    let edges: Vec<(Vec2, Vec2)> = shores
        .iter()
        .flat_map(|shore| shore.iter().copied().zip(shore.iter().copied().cycle().skip(1)))
        .filter_map(|(a, b)| clip(a, b, low, high))
        .collect();
    // The nearest edge of every sample. It is known beside the edges and passed on from there.
    let mut nearest: Vec<Option<(f64, u32)>> = vec![None; width * height];
    let offer = |nearest: &mut Vec<Option<(f64, u32)>>, x: usize, y: usize, edge: u32| {
        let (a, b) = edges[edge as usize];
        let distance = distance(position(x, y), a, b);
        let best = &mut nearest[y * width + x];
        if best.is_none_or(|(known, _)| distance < known) {
            *best = Some((distance, edge));
        }
    };
    let mut steps = 0;
    for (number, (a, b)) in edges.iter().enumerate() {
        let count = ((*b - *a).length() / spacing * 2.0).ceil().max(1.0) as usize;
        steps += count;
        if steps > MAX_STEPS {
            return None;
        }
        for step in 0..=count {
            let at = (a.lerp(*b, step as f64 / count as f64) - low) * (1.0 / spacing);
            let (x, y) = ((at.x as usize).min(width - 1), (at.y as usize).min(height - 1));
            for y in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for x in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    offer(&mut nearest, x, y, number as u32);
                }
            }
        }
    }
    for _ in 0..2 {
        for forward in [true, false] {
            for i in 0..width * height {
                let i = if forward { i } else { width * height - 1 - i };
                let (x, y) = ((i % width) as isize, (i / width) as isize);
                let side = if forward { -1 } else { 1 };
                for (dx, dy) in [(side, 0), (0, side), (side, side), (-side, side)] {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx < 0 || ny < 0 || nx >= width as isize || ny >= height as isize {
                        continue;
                    }
                    if let Some((_, edge)) = nearest[ny as usize * width + nx as usize] {
                        offer(&mut nearest, x as usize, y as usize, edge);
                    }
                }
            }
        }
    }
    let pixels = nearest.into_iter().flat_map(|nearest| {
        let distance = nearest.map_or(reach, |(distance, _)| distance.min(reach));
        let [high, low] = ((distance * PRECISION) as u16).to_be_bytes();
        [high, low, 0, 255]
    });
    let pixels = pixels.collect();
    Some(ShoreDistance { origin: low, spacing, width: width as u32, height: height as u32, pixels })
}

fn distance(point: Vec2, a: Vec2, b: Vec2) -> f64 {
    let along = b - a;
    let share = (point - a).dot(along) / along.dot(along).max(1e-12);
    (point - a - along * share.clamp(0.0, 1.0)).length()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_are_those_to_the_nearest_edge() {
        let square = [(0.0, 0.0), (1000.0, 0.0), (1000.0, 800.0), (0.0, 800.0)]
            .map(|(x, y)| Vec2::new(x, y));
        let corners = [square[0], square[2]];
        let field = shore_distance(&[&square], corners, 300.0).unwrap();
        for (i, pixel) in field.pixels.chunks(4).enumerate() {
            let (x, y) = (i as u32 % field.width, i as u32 / field.width);
            let at = Vec2::new(f64::from(x) + 0.5, f64::from(y) + 0.5) * field.spacing;
            let at = at + field.origin;
            let inside = at.x.min(at.y).min(1000.0 - at.x).min(800.0 - at.y);
            if inside > 0.0 {
                let found = f64::from(u16::from_be_bytes([pixel[0], pixel[1]])) / 16.0;
                assert!((found - inside.min(300.0)).abs() < 0.1, "{at:?}: {found} {inside}");
            }
        }
    }

    #[test]
    fn huge_shores_stay_small() {
        let shore = [(-1e12, -1e12), (1e12, 0.0), (0.0, 1e12)].map(|(x, y)| Vec2::new(x, y));
        let corners = [Vec2::new(0.0, 0.0), Vec2::new(32768.0, 32768.0)];
        let field = shore_distance(&[&shore], corners, 1e9).unwrap();
        assert!(field.width * field.height <= 5 << 20);
        assert_eq!(field.pixels.len(), field.width as usize * field.height as usize * 4);
    }
}
