//! Areas that are stored as bitmaps: caves and materials.

use std::collections::{BTreeMap, HashMap};

use super::random::Random;
use crate::map::{BitGrid, Distortion};
use crate::variant::Vec2;

/// Entries per row and column. The original always writes 512.
const MAX_TABLE: i32 = 2048;
/// Outline points that are compared with the edges of an area, altogether.
const MAX_COMPARISONS: usize = 1 << 28;
const MAX_BUCKET_ENTRIES: usize = 1 << 22;
/// Height of the bands that edges are sorted into.
const BAND: f64 = 64.0;

/// Random offsets that make outlines irregular (DEC-008).
pub struct Offsets {
    size: usize,
    values: Vec<[f32; 2]>,
}

impl Offsets {
    /// Returns nothing if the table would be unusable or too large.
    pub fn new(distortion: &Distortion) -> Option<Self> {
        let size =
            (1..=MAX_TABLE).contains(&distortion.size).then_some(distortion.size as usize)?;
        let limit = distortion.max_offset as f32;
        if !limit.is_finite() {
            return None;
        }
        let mut random = Random::new(distortion.seed);
        let values = (0..size * size).map(|_| [random.within(limit), random.within(limit)]);
        Some(Self { size, values: values.collect() })
    }

    fn get(&self, (x, y): Node) -> Vec2 {
        let [x, y] = self.values[y as usize % self.size * self.size + x as usize % self.size];
        Vec2::new(f64::from(x), f64::from(y))
    }
}

/// A position in half grid cells: even numbers are grid points, odd ones lie between them.
type Node = (u32, u32);

/// A bitmap with the rules how it becomes an area.
pub struct Bitmap<'a> {
    pub grid: &'a BitGrid,
    /// Size of a grid cell in map units.
    pub cell: f64,
    pub offsets: Option<&'a Offsets>,
    /// Share of the offsets that is applied.
    pub strength: f64,
    /// Number of grid cells the bitmap begins outside the map.
    pub margin: f64,
}

/// A filled area as triangles.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fill {
    pub points: Vec<Vec2>,
    /// The upper left corner of the grid cell that a point was first used in.
    pub cells: Vec<(u32, u32)>,
    pub indices: Vec<u32>,
}

impl Bitmap<'_> {
    fn position(&self, node: Node) -> Vec2 {
        let offset = self.offsets.map_or(Vec2::default(), |o| o.get(node)) * self.strength;
        let shift = Vec2::new(f64::from(node.0) / 2.0, f64::from(node.1) / 2.0)
            - Vec2::new(1.0, 1.0) * self.margin;
        (shift + offset) * self.cell
    }

    /// The set corners of every cell that has some, clockwise from the upper left one.
    fn cells(&self) -> impl Iterator<Item = ((u32, u32), [bool; 4])> + '_ {
        let (width, height) = (self.grid.width, self.grid.height);
        let cells = (0..height.saturating_sub(1))
            .flat_map(move |y| (0..width.saturating_sub(1)).map(move |x| (x, y)));
        cells
            .map(|(x, y)| ((x, y), corners(self.grid, x, y)))
            .filter(|(_, set)| set.contains(&true))
    }

    pub fn fill(&self) -> Fill {
        let mut fill = Fill::default();
        let mut known = HashMap::new();
        for (cell, set) in self.cells() {
            let shape = cell_shape(cell, set);
            let mut index = |node: Node| {
                *known.entry(node).or_insert_with(|| {
                    fill.points.push(self.position(node));
                    fill.cells.push(cell);
                    fill.points.len() as u32 - 1
                })
            };
            let shape: Vec<u32> = shape.into_iter().map(&mut index).collect();
            let fan = shape[1..].windows(2).flat_map(|pair| [shape[0], pair[0], pair[1]]);
            fill.indices.extend(fan);
        }
        fill
    }

    /// Closed outlines of the area in whole map units. They run clockwise on the screen, those of
    /// holes counter-clockwise.
    pub fn outlines(&self) -> Vec<Vec<Vec2>> {
        // Edges between two cells cancel each other out.
        let mut next: BTreeMap<Node, Node> = BTreeMap::new();
        for (cell, set) in self.cells() {
            let shape = cell_shape(cell, set);
            for (i, from) in shape.iter().enumerate() {
                let to = shape[(i + 1) % shape.len()];
                if next.get(&to) == Some(from) {
                    next.remove(&to);
                } else {
                    next.insert(*from, to);
                }
            }
        }
        let mut outlines = Vec::new();
        while let Some((start, mut node)) = next.pop_first() {
            let mut outline = vec![start];
            while node != start {
                outline.push(node);
                let Some(following) = next.remove(&node) else { break };
                node = following;
            }
            let whole = |node| {
                let Vec2 { x, y } = self.position(node);
                Vec2::new(x.trunc(), y.trunc())
            };
            let outline = without_straight_points(outline.into_iter().map(whole).collect());
            outlines.extend((outline.len() > 2).then_some(outline));
        }
        outlines
    }
}

/// Whether the four corners of a grid cell are set, clockwise from the upper left one.
pub fn corners(grid: &BitGrid, x: u32, y: u32) -> [bool; 4] {
    [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)].map(|(x, y)| grid.get(x, y))
}

/// The part of a cell that belongs to the area. Opposite corners are connected.
fn cell_shape((x, y): (u32, u32), set: [bool; 4]) -> Vec<Node> {
    const CORNERS: [Node; 4] = [(0, 0), (2, 0), (2, 2), (0, 2)];
    let mut shape = Vec::with_capacity(6);
    for i in 0..4 {
        let (corner, following) = (CORNERS[i], CORNERS[(i + 1) % 4]);
        if set[i] {
            shape.push((x * 2 + corner.0, y * 2 + corner.1));
        }
        if set[i] != set[(i + 1) % 4] {
            let middle = ((corner.0 + following.0) / 2, (corner.1 + following.1) / 2);
            shape.push((x * 2 + middle.0, y * 2 + middle.1));
        }
    }
    shape
}

fn without_straight_points(mut outline: Vec<Vec2>) -> Vec<Vec2> {
    outline.dedup();
    let count = outline.len();
    let is_needed = |i: usize| {
        let [before, point, after] = [i + count - 1, i, i + 1].map(|i| outline[i % count]);
        (point - before).cross(after - point) != 0.0 || (point - before).dot(after - point) < 0.0
    };
    (0..count).filter(|i| is_needed(*i)).map(|i| outline[i]).collect()
}

/// Edges of areas, quickly found by their height.
struct Edges {
    top: f64,
    bands: Vec<Vec<(Vec2, Vec2)>>,
}

impl Edges {
    fn new(areas: &[Vec<Vec2>]) -> Option<Self> {
        let points = || areas.iter().flatten();
        if points().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
            return None;
        }
        let top = points().map(|p| p.y).fold(f64::INFINITY, f64::min);
        let bottom = points().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        let count = ((bottom - top) / BAND).floor().max(0.0) + 1.0;
        if count > MAX_BUCKET_ENTRIES as f64 {
            return None;
        }
        let mut edges = Self { top, bands: vec![Vec::new(); count as usize] };
        let mut entries = 0;
        for area in areas {
            for (a, b) in area.iter().zip(area.iter().cycle().skip(1)) {
                let range = edges.range(a.y, b.y);
                entries += range.len();
                if entries > MAX_BUCKET_ENTRIES {
                    return None;
                }
                edges.bands[range].iter_mut().for_each(|band| band.push((*a, *b)));
            }
        }
        Some(edges)
    }

    fn range(&self, a: f64, b: f64) -> std::ops::Range<usize> {
        // Negative values become zero.
        let band = |y: f64| ((y - self.top) / BAND).floor() as usize;
        let last = band(a.max(b));
        let first = if a.max(b) < self.top { 1 } else { band(a.min(b)) };
        first..(last + 1).min(self.bands.len())
    }

    /// Whether a point is inside, where holes run in the opposite direction.
    fn contain(&self, point: Vec2) -> bool {
        let band = self.range(point.y, point.y).next().and_then(|band| self.bands.get(band));
        let mut turns = 0;
        for (a, b) in band.into_iter().flatten() {
            if (a.y <= point.y) != (b.y <= point.y) {
                let side = (*b - *a).cross(point - *a);
                if (side > 0.0) == (b.y > a.y) {
                    turns += if b.y > a.y { 1 } else { -1 };
                }
            }
        }
        turns != 0
    }
}

/// Removes the parts of closed outlines that lie inside `areas`. The direction stays. Returns the
/// remaining lines and whether they are still closed, or nothing if this is too complex.
pub fn cut_outlines(
    outlines: Vec<Vec<Vec2>>,
    areas: &[Vec<Vec2>],
) -> Option<Vec<(Vec<Vec2>, bool)>> {
    let Some(mut cutter) = Cutter::new(areas)? else {
        return Some(outlines.into_iter().map(|outline| (outline, true)).collect());
    };
    let mut result = Vec::new();
    for mut outline in outlines {
        let start = outline[0];
        outline.push(start);
        let (mut lines, was_cut) = cutter.cut(&outline)?;
        if !was_cut {
            outline.pop();
            result.push((outline, true));
            continue;
        }
        // The outline may begin in the middle of a line.
        let ends_at_start = lines.last().and_then(|line| line.last()) == Some(&start);
        if ends_at_start && lines.len() > 1 && lines[0][0] == start {
            let first = lines.remove(0);
            let last = lines.last_mut().expect("more than one");
            last.extend(&first[1..]);
        }
        result.extend(lines.into_iter().map(|line| (line, false)));
    }
    Some(result)
}

/// The same for open lines.
pub fn cut_lines(lines: Vec<Vec<Vec2>>, areas: &[Vec<Vec2>]) -> Option<Vec<Vec<Vec2>>> {
    let Some(mut cutter) = Cutter::new(areas)? else { return Some(lines) };
    let mut result = Vec::new();
    for line in lines {
        result.extend(cutter.cut(&line)?.0);
    }
    Some(result)
}

struct Cutter {
    edges: Edges,
    comparisons: usize,
}

impl Cutter {
    /// The inner value is nothing if there is nothing to cut with, the outer one if it is too much.
    fn new(areas: &[Vec<Vec2>]) -> Option<Option<Self>> {
        if areas.iter().all(|area| area.len() < 3) {
            return Some(None);
        }
        Some(Some(Self { edges: Edges::new(areas)?, comparisons: 0 }))
    }

    /// Returns the parts outside and whether anything was inside.
    fn cut(&mut self, line: &[Vec2]) -> Option<(Vec<Vec<Vec2>>, bool)> {
        let mut lines: Vec<Vec<Vec2>> = Vec::new();
        // Whether the last line continues at the next point.
        let mut is_open = false;
        let mut was_cut = false;
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let mut stops = vec![0.0, 1.0];
            for band in self.edges.range(a.y, b.y) {
                let Some(band) = self.edges.bands.get(band) else { continue };
                self.comparisons += band.len();
                stops.extend(band.iter().filter_map(|edge| crossing((a, b), *edge)));
            }
            if self.comparisons > MAX_COMPARISONS {
                return None;
            }
            stops.sort_by(f64::total_cmp);
            stops.dedup();
            for part in stops.windows(2) {
                self.comparisons += 1;
                if self.edges.contain(a.lerp(b, (part[0] + part[1]) / 2.0)) {
                    (is_open, was_cut) = (false, true);
                    continue;
                }
                let point = |share: f64| if share == 1.0 { b } else { a.lerp(b, share) };
                if !is_open {
                    lines.push(vec![point(part[0])]);
                    is_open = true;
                }
                let line = lines.last_mut().expect("just added");
                // Crossings without effect leave no trace.
                if part[0] > 0.0 && line.len() > 1 {
                    line.pop();
                }
                line.push(point(part[1]));
            }
        }
        Some((lines, was_cut))
    }
}

/// Where the first line meets the second one, as a share of its length.
fn crossing((a, b): (Vec2, Vec2), (c, d): (Vec2, Vec2)) -> Option<f64> {
    let (along, other) = (b - a, d - c);
    let cross = along.cross(other);
    let share = (c - a).cross(other) / cross;
    let across = (c - a).cross(along) / cross;
    (cross != 0.0 && share > 0.0 && share < 1.0 && (0.0..=1.0).contains(&across)).then_some(share)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(rows: &[&str]) -> BitGrid {
        let (width, height) = (rows[0].len(), rows.len());
        let mut bytes = vec![0; width * height / 8 + 1];
        for (i, _) in rows.concat().bytes().enumerate().filter(|(_, b)| *b == b'#') {
            bytes[i / 8] |= 1 << (i % 8);
        }
        BitGrid::new(width as u32, height as u32, bytes).unwrap()
    }

    fn bitmap(grid: &BitGrid) -> Bitmap<'_> {
        Bitmap { grid, cell: 64.0, offsets: None, strength: 1.0, margin: 1.0 }
    }

    fn area(outline: &[Vec2]) -> f64 {
        let next = outline.iter().cycle().skip(1);
        outline.iter().zip(next).map(|(a, b)| a.cross(*b)).sum::<f64>() / 2.0
    }

    fn filled(fill: &Fill) -> f64 {
        let triangles = fill.indices.chunks(3);
        triangles.map(|t| area(&[0, 1, 2].map(|i| fill.points[t[i] as usize]))).sum()
    }

    #[test]
    fn every_cell_shape_has_the_right_area() {
        // Eighths of a cell, by the number that the corners result in.
        let expected = [0, 1, 1, 4, 1, 6, 4, 7, 1, 4, 6, 7, 4, 7, 7, 8];
        for (mask, eighths) in expected.into_iter().enumerate() {
            let set = [0, 1, 2, 3].map(|bit| mask >> bit & 1 == 1);
            let shape: Vec<Vec2> = cell_shape((0, 0), set)
                .iter()
                .map(|n| Vec2::new(f64::from(n.0), f64::from(n.1)))
                .collect();
            assert_eq!(area(&shape), f64::from(eighths) / 2.0, "{mask}");
        }
    }

    #[test]
    fn outlines_enclose_what_is_filled() {
        let grid = grid(&["......", ".####.", ".#..#.", ".####.", "......", "##...."]);
        let bitmap = bitmap(&grid);
        let outlines = bitmap.outlines();
        let areas: Vec<f64> = outlines.iter().map(|outline| area(outline)).collect();
        assert_eq!(outlines.len(), 3);
        assert_eq!(areas.iter().filter(|a| **a < 0.0).count(), 1, "the hole runs backwards");
        assert!((areas.iter().sum::<f64>() - filled(&bitmap.fill())).abs() < 1e-6);
    }

    #[test]
    fn the_first_grid_point_lies_outside_the_map() {
        let grid = grid(&["...", ".#.", "..."]);
        let outlines = bitmap(&grid).outlines();
        let corners = [(0.0, -32.0), (32.0, 0.0), (0.0, 32.0), (-32.0, 0.0)];
        assert_eq!(outlines[0].len(), 4);
        assert!(corners.iter().all(|(x, y)| outlines[0].contains(&Vec2::new(*x, *y))));
    }

    #[test]
    fn offsets_move_points_by_table_position() {
        let distortion = Distortion { size: 4, max_offset: 0.2, cell_size: 64.0, seed: 42 };
        let offsets = Offsets::new(&distortion).unwrap();
        let mut random = Random::new(42);
        let values: Vec<f32> = (0..32).map(|_| random.within(0.2)).collect();
        // Row 1, column 2; the table repeats after four entries.
        let expected = Vec2::new(f64::from(values[12]), f64::from(values[13]));
        assert_eq!(offsets.get((2, 1)), expected);
        assert_eq!(offsets.get((6, 5)), expected);

        let grid = grid(&["...", ".#.", "..."]);
        let bitmap = Bitmap { offsets: Some(&offsets), strength: 0.5, ..bitmap(&grid) };
        let moved = bitmap.position((2, 1));
        assert!((moved - Vec2::new(0.0, -32.0) - expected * 32.0).length() < 1e-9);
        let broken = Distortion { size: i32::MAX, ..distortion };
        assert!(Offsets::new(&broken).is_none());
    }

    fn square(x: f64, y: f64, size: f64) -> Vec<Vec2> {
        [(x, y), (x + size, y), (x + size, y + size), (x, y + size)]
            .map(|(x, y)| Vec2::new(x, y))
            .to_vec()
    }

    #[test]
    fn outlines_are_cut_where_an_area_covers_them() {
        let outline = square(0.0, 0.0, 100.0);
        let cut = cut_outlines(vec![outline.clone()], &[square(80.0, 40.0, 40.0)]).unwrap();
        let expected =
            [(100.0, 80.0), (100.0, 100.0), (0.0, 100.0), (0.0, 0.0), (100.0, 0.0), (100.0, 40.0)];
        let expected = expected.map(|(x, y)| Vec2::new(x, y)).to_vec();
        assert_eq!(cut, [(expected, false)]);

        let apart = cut_outlines(vec![outline.clone()], &[square(10.0, 10.0, 20.0)]).unwrap();
        assert_eq!(apart, [(outline.clone(), true)]);
        let around = [square(-10.0, -10.0, 200.0)];
        assert_eq!(cut_outlines(vec![outline.clone()], &around).unwrap(), []);
        // A hole in the covering area lets the outline through.
        let hole: Vec<Vec2> = square(-5.0, -5.0, 150.0).into_iter().rev().collect();
        let with_hole = [around[0].clone(), hole];
        assert_eq!(cut_outlines(vec![outline.clone()], &with_hole).unwrap(), [(outline, true)]);
    }
}
