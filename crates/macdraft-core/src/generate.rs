//! The map wizard (REQ-044): floor plans rolled at random, either a dungeon of rooms and corridors
//! or a cave. The behaviour follows the original, the numbers are macDraft's own (DEC-053).

use std::ops::RangeInclusive;

use crate::geometry::{delaunay_edges, spanning_tree};
use crate::map::BitGrid;
use crate::variant::Vec2;

/// Cells of map edge that stay free.
pub const BOUNDARIES: RangeInclusive<u32> = 0..=16;
/// Sides of a room in cells.
const ROOM_SIDES: RangeInclusive<u32> = 4..=10;
/// Rooms farther apart are only joined by the tree that connects all.
const MAX_LINK: f64 = 25.0;
/// Points of the cave grid per cell.
const CAVE_POINTS: u32 = 4;
/// Distances between chambers that may be joined, in cave points.
const MAX_CAVE_LINK: f64 = 200.0;
/// Larger maps are not generated; the work grows with their area.
const MAX_SIDE: u32 = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Design {
    Dungeon,
    Cave,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wizard {
    pub design: Design,
    /// Cells, see [`BOUNDARIES`].
    pub boundary: u32,
    /// From 0 to 1: more connections, more chambers.
    pub complexity: f64,
    /// From 0 to 1: more rooms, more rock taken away.
    pub density: f64,
    pub seed: u64,
}

impl Wizard {
    fn boundary(&self) -> u32 {
        self.boundary.min(*BOUNDARIES.end())
    }

    fn complexity(&self) -> f64 {
        if self.complexity.is_finite() {
            self.complexity.clamp(0.0, 1.0)
        } else {
            0.5
        }
    }

    fn density(&self) -> f64 {
        if self.density.is_finite() {
            self.density.clamp(0.0, 1.0)
        } else {
            0.5
        }
    }
}

/// A rectangle of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl CellRect {
    fn right(&self) -> u32 {
        self.x + self.width
    }

    fn bottom(&self) -> u32 {
        self.y + self.height
    }

    fn middle(&self) -> Vec2 {
        Vec2::new(
            f64::from(self.x) + f64::from(self.width) / 2.0,
            f64::from(self.y) + f64::from(self.height) / 2.0,
        )
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    fn spanning(x: (u32, u32), y: (u32, u32)) -> Self {
        let (left, right) = (x.0.min(x.1), x.0.max(x.1));
        let (top, bottom) = (y.0.min(y.1), y.0.max(y.1));
        Self { x: left, y: top, width: right - left + 1, height: bottom - top + 1 }
    }
}

/// Rooms and the corridors between them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Dungeon {
    pub rooms: Vec<CellRect>,
    pub corridors: Vec<CellRect>,
}

/// Random numbers that depend only on the seed.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        // SplitMix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// From 0 up to, but not including, 1.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A whole number in the range; its start if it is empty.
    fn within(&mut self, range: RangeInclusive<u32>) -> u32 {
        let (low, high) = (*range.start(), *range.end());
        if high <= low {
            return low;
        }
        low + (self.next() % u64::from(high - low + 1)) as u32
    }
}

fn lerp(from: f64, to: f64, share: f64) -> f64 {
    from + (to - from) * share
}

/// The pairs to join: a tree that reaches all, and more neighbours by chance.
fn links(points: &[Vec2], ratio: f64, reach: f64, dice: &mut Dice) -> Vec<(usize, usize)> {
    let mut links = spanning_tree(points);
    for (a, b) in delaunay_edges(points) {
        if links.contains(&(a, b)) || (points[a] - points[b]).length() > reach {
            continue;
        }
        if dice.unit() < ratio {
            links.push((a, b));
        }
    }
    links
}

/// Rooms of 4 to 10 cells that do not overlap, joined by corridors one cell wide.
pub fn dungeon(width: u32, height: u32, wizard: &Wizard) -> Dungeon {
    let mut dice = Dice(wizard.seed);
    if width > MAX_SIDE || height > MAX_SIDE {
        return Dungeon::default();
    }
    let largest = *ROOM_SIDES.end();
    let boundary = wizard
        .boundary()
        .min(width.saturating_sub(largest) / 2)
        .min(height.saturating_sub(largest) / 2);
    let (right, bottom) = (width - boundary, height - boundary);
    let attempts = lerp(10.0, 100.0, wizard.density()).round() as u32;
    let mut rooms: Vec<CellRect> = Vec::new();
    for _ in 0..attempts {
        let x = dice.within(boundary..=right.saturating_sub(*ROOM_SIDES.start()));
        let y = dice.within(boundary..=bottom.saturating_sub(*ROOM_SIDES.start()));
        let room =
            CellRect { x, y, width: dice.within(ROOM_SIDES), height: dice.within(ROOM_SIDES) };
        if room.right() > right || room.bottom() > bottom {
            continue;
        }
        if !rooms.iter().any(|other| other.overlaps(&room)) {
            rooms.push(room);
        }
    }
    let middles: Vec<Vec2> = rooms.iter().map(CellRect::middle).collect();
    let ratio = lerp(0.1, 0.9, wizard.complexity());
    let corridors = links(&middles, ratio, MAX_LINK, &mut dice)
        .into_iter()
        .flat_map(|(a, b)| corridor(&rooms[a], &rooms[b], &mut dice))
        .collect();
    Dungeon { rooms, corridors }
}

/// Straight where the rooms face each other widely enough, otherwise around a corner.
fn corridor(a: &CellRect, b: &CellRect, dice: &mut Dice) -> Vec<CellRect> {
    let side_by_side = |a0: u32, a1: u32, b0: u32, b1: u32| a1.min(b1).saturating_sub(a0.max(b0));
    let across = side_by_side(a.x, a.right(), b.x, b.right());
    let along = side_by_side(a.y, a.bottom(), b.y, b.bottom());
    let (upper, lower) = if a.y <= b.y { (a, b) } else { (b, a) };
    let (left, right) = if a.x <= b.x { (a, b) } else { (b, a) };
    if across > 2 && lower.y > upper.bottom() {
        let x = dice.within(a.x.max(b.x) + 1..=a.right().min(b.right()) - 2);
        return vec![CellRect { x, y: upper.bottom(), width: 1, height: lower.y - upper.bottom() }];
    }
    if along > 2 && right.x > left.right() {
        let y = dice.within(a.y.max(b.y) + 1..=a.bottom().min(b.bottom()) - 2);
        return vec![CellRect { x: left.right(), y, width: right.x - left.right(), height: 1 }];
    }
    if across > 0 || along > 0 {
        // Touching or nearly so: nothing to bridge.
        if lower.y <= upper.bottom() && right.x <= left.right() {
            return Vec::new();
        }
    }
    let middle = |room: &CellRect| (room.x + room.width / 2, room.y + room.height / 2);
    let ((ax, ay), (bx, by)) = (middle(a), middle(b));
    // Along the row of one room, then along the column of the other; which one comes first is
    // chosen by chance.
    if dice.unit() < 0.5 {
        vec![CellRect::spanning((ax, bx), (ay, ay)), CellRect::spanning((bx, bx), (ay, by))]
    } else {
        vec![CellRect::spanning((ax, ax), (ay, by)), CellRect::spanning((ax, bx), (by, by))]
    }
}

/// A cave in the grid of the map: (4 × width + 3) × (4 × height + 3) points, with one point of
/// margin on each side. All of it is connected.
pub fn cave(width: u32, height: u32, wizard: &Wizard) -> BitGrid {
    let mut dice = Dice(wizard.seed);
    let (columns, rows) = (width * CAVE_POINTS + 3, height * CAVE_POINTS + 3);
    let bytes = vec![0; (u64::from(columns) * u64::from(rows) / 8 + 1) as usize];
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return BitGrid::new(columns, rows, bytes).unwrap_or_else(BitGrid::empty);
    }
    let mut grid = Grid::new(columns as usize, rows as usize);
    // The margin of the grid and the boundary stay rock.
    let margin = (1 + wizard.boundary() * CAVE_POINTS) as usize;
    // Room for a chamber of four cells stays even on small maps.
    let margin =
        margin.min((columns.min(rows) as usize).saturating_sub(4 * CAVE_POINTS as usize) / 2);
    let (wide, high) = (grid.columns, grid.rows);
    let inner =
        |x: usize, y: usize| x >= margin && y >= margin && x + margin < wide && y + margin < high;

    let chambers = chambers(&grid, margin, wizard, &mut dice);
    let middles: Vec<Vec2> = chambers.iter().map(|(middle, _)| *middle).collect();
    let ratio = lerp(0.1, 0.9, wizard.complexity());
    let passages = links(&middles, ratio, MAX_CAVE_LINK, &mut dice);

    let open = lerp(0.25, 0.35, wizard.density());
    for y in 0..grid.rows {
        for x in 0..grid.columns {
            grid.cells[y * grid.columns + x] = inner(x, y) && dice.unit() < open;
        }
    }
    // About a third of the square around a point decides, so that the noise clumps into rocks.
    grid = grid.smoothed(4, 26);
    for (middle, radius) in &chambers {
        grid.disc(*middle, radius * 0.4);
    }
    for (a, b) in passages {
        let phase = dice.unit() * 100.0;
        grid.passage(middles[a], middles[b], phase);
    }
    let carved = grid.cells.clone();
    grid = grid.smoothed(1, 5);
    for y in 0..grid.rows {
        for x in 0..grid.columns {
            if !inner(x, y) {
                grid.cells[y * grid.columns + x] = false;
            }
        }
    }
    if !grid.cells.iter().any(|set| *set) {
        // Too little for smoothing: the chambers and passages as they were carved.
        grid.cells = carved;
    }
    let start = middles.first().copied().unwrap_or_default();
    grid.keep_connected(start);

    let mut bytes = bytes;
    for (at, _) in grid.cells.iter().enumerate().filter(|(_, set)| **set) {
        bytes[at / 8] |= 1 << (at % 8);
    }
    BitGrid::new(columns, rows, bytes).unwrap_or_else(BitGrid::empty)
}

/// Round chambers that fit within the margin and touch no other, with their radius. At least one.
fn chambers(grid: &Grid, margin: usize, wizard: &Wizard, dice: &mut Dice) -> Vec<(Vec2, f64)> {
    let attempts = lerp(10.0, 50.0, wizard.complexity()).round() as u32;
    let (columns, rows) = (grid.columns as f64, grid.rows as f64);
    let margin = margin as f64;
    let mut chambers: Vec<(Vec2, f64)> = Vec::new();
    for _ in 0..attempts {
        let radius = lerp(8.0, 12.0, dice.unit());
        let x = dice.unit() * columns;
        let y = dice.unit() * rows;
        let fits = x - radius >= margin
            && y - radius >= margin
            && x + radius <= columns - margin
            && y + radius <= rows - margin;
        let middle = Vec2::new(x, y);
        let apart = chambers.iter().all(|(other, r)| (*other - middle).length() > radius + r);
        if fits && apart {
            chambers.push((middle, radius));
        }
    }
    if chambers.is_empty() {
        let radius = (columns.min(rows) / 2.0 - margin).clamp(5.0, 8.0);
        chambers.push((Vec2::new(columns / 2.0, rows / 2.0), radius));
    }
    chambers
}

/// Points of the cave grid, row by row; set points are open.
struct Grid {
    columns: usize,
    rows: usize,
    cells: Vec<bool>,
}

impl Grid {
    fn new(columns: usize, rows: usize) -> Self {
        Self { columns, rows, cells: vec![false; columns * rows] }
    }

    /// A point is open if at least `least` points of the square of `reach` around it are.
    fn smoothed(&self, reach: usize, least: u32) -> Self {
        let (columns, rows) = (self.columns, self.rows);
        // Sums of all points above and to the left.
        let mut sums = vec![0u32; (columns + 1) * (rows + 1)];
        for y in 0..rows {
            for x in 0..columns {
                let value = u32::from(self.cells[y * columns + x]);
                sums[(y + 1) * (columns + 1) + x + 1] =
                    value + sums[y * (columns + 1) + x + 1] + sums[(y + 1) * (columns + 1) + x]
                        - sums[y * (columns + 1) + x];
            }
        }
        let mut smoothed = Self::new(columns, rows);
        for y in 0..rows {
            for x in 0..columns {
                let (left, top) = (x.saturating_sub(reach), y.saturating_sub(reach));
                let (right, bottom) = ((x + reach + 1).min(columns), (y + reach + 1).min(rows));
                let count = sums[bottom * (columns + 1) + right] + sums[top * (columns + 1) + left]
                    - sums[top * (columns + 1) + right]
                    - sums[bottom * (columns + 1) + left];
                smoothed.cells[y * columns + x] = count >= least;
            }
        }
        smoothed
    }

    fn set_within(&mut self, low: Vec2, high: Vec2, inside: impl Fn(Vec2) -> bool) {
        let clamp = |value: f64, limit: usize| (value.max(0.0) as usize).min(limit);
        let (left, right) =
            (clamp(low.x.floor(), self.columns), clamp(high.x.ceil() + 1.0, self.columns));
        let (top, bottom) =
            (clamp(low.y.floor(), self.rows), clamp(high.y.ceil() + 1.0, self.rows));
        for y in top..bottom {
            for x in left..right {
                if inside(Vec2::new(x as f64, y as f64)) {
                    self.cells[y * self.columns + x] = true;
                }
            }
        }
    }

    fn disc(&mut self, middle: Vec2, radius: f64) {
        let reach = Vec2::new(radius, radius);
        self.set_within(middle - reach, middle + reach, |p| (p - middle).length() <= radius);
    }

    /// A winding passage, three points wide.
    fn passage(&mut self, from: Vec2, to: Vec2, phase: f64) {
        let along = to - from;
        let length = along.length();
        if length < 1.0 {
            return;
        }
        let side = Vec2::new(-along.y, along.x) * (1.0 / length);
        let steps = ((length / 4.0).ceil() as usize).clamp(2, 256);
        let sway = (length * 0.3).min(24.0);
        let mut last = from;
        for step in 1..=steps {
            let t = step as f64 / steps as f64;
            // Fixed at both ends, swaying most in the middle.
            let tent = 1.0 - (2.0 * t - 1.0).abs();
            let point = from + along * t + side * (sway * tent * wave(phase + t * 3.0));
            self.segment(last, point, 1.5);
            last = point;
        }
    }

    fn segment(&mut self, a: Vec2, b: Vec2, half: f64) {
        let reach = Vec2::new(half, half);
        let low = Vec2::new(a.x.min(b.x), a.y.min(b.y)) - reach;
        let high = Vec2::new(a.x.max(b.x), a.y.max(b.y)) + reach;
        let line = b - a;
        let squared = line.x * line.x + line.y * line.y;
        self.set_within(low, high, |p| {
            let t = if squared > 0.0 {
                (((p - a).x * line.x + (p - a).y * line.y) / squared).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (p - (a + line * t)).length() <= half
        });
    }

    /// Only the open points that are connected to the one nearest to `start` stay open.
    fn keep_connected(&mut self, start: Vec2) {
        let distance = |at: usize| {
            let (x, y) = ((at % self.columns) as f64, (at / self.columns) as f64);
            (Vec2::new(x, y) - start).length()
        };
        let first = (0..self.cells.len())
            .filter(|at| self.cells[*at])
            .min_by(|a, b| distance(*a).total_cmp(&distance(*b)));
        let mut kept = vec![false; self.cells.len()];
        let mut stack: Vec<usize> = first.into_iter().collect();
        while let Some(at) = stack.pop() {
            if kept[at] || !self.cells[at] {
                continue;
            }
            kept[at] = true;
            let (x, y) = (at % self.columns, at / self.columns);
            if x > 0 {
                stack.push(at - 1);
            }
            if x + 1 < self.columns {
                stack.push(at + 1);
            }
            if y > 0 {
                stack.push(at - self.columns);
            }
            if y + 1 < self.rows {
                stack.push(at + self.columns);
            }
        }
        self.cells = kept;
    }
}

/// A smooth wave between -1 and 1: a sum of sines at unrelated frequencies.
fn wave(t: f64) -> f64 {
    ((t * 1.7).sin() * 0.6 + (t * 3.1 + 1.3).sin() * 0.3 + (t * 5.3 + 2.9).sin() * 0.1)
        .clamp(-1.0, 1.0)
}
