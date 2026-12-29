//! Caves, materials and water.

use super::{
    layer, rgba, vertex, Builder, Effect, Kind, StripStyle, MISSING_IMAGE, MISSING_STRIP, WHITE,
};
use crate::geometry::{self, Bitmap, Crowded, Fill, Offsets, ShoreDistance, Transform};
use crate::map::{BitGrid, Cave, Joint, Level, Material, Wall, WallKind, Water, WaterNode};
use crate::texture::TextureRef;
use crate::variant::Vec2;

/// Size of a grid cell in map units.
const CAVE_CELL: f64 = 64.0;
const MATERIAL_CELL: f64 = 128.0;
/// Share of the colour that a set corner of the entrance bitmap takes away.
const ENTRANCE_FADE: f32 = 0.25;
const DEFAULT_CAVE: &str = "res://textures/caves/colorable/floor.png";
/// The colour of water does not change any more from this distance on.
pub const DEEPEST: f64 = 1024.0;
const SHORE_WIDTH: f64 = 10.0;
/// Areas and holes that lie in each other.
const MAX_DEPTH: usize = 256;

/// An area of water and its holes.
struct Pool<'a> {
    node: &'a WaterNode,
    outlines: Vec<&'a [Vec2]>,
}

/// The walls of a cave: its outline, open at the entrances and where buildings stand, and whether
/// each line is closed. Nothing if they cannot be calculated.
pub(super) fn cave_lines(
    cave: &Cave,
    buildings: &[Vec<Vec2>],
    offsets: Option<&Offsets>,
) -> Option<Vec<(Vec<Vec2>, bool)>> {
    let bitmap = |grid| Bitmap { grid, cell: CAVE_CELL, offsets, strength: 1.0, margin: 1.0 };
    let closed = BitGrid::empty();
    let entrances = cave.entrances.as_ref().unwrap_or(&closed);
    let outlines = bitmap(&cave.bitmap).outlines();
    let lines = geometry::cut_outlines(outlines, &bitmap(entrances).outlines());
    lines.and_then(|lines| cut_again(lines, buildings))
}

impl Builder<'_> {
    /// The table that makes outlines irregular. It is needed only for caves and materials.
    pub(super) fn offsets(&mut self, level: &Level) -> Option<Offsets> {
        let distortion = self.map.world.distortion.as_ref()?;
        let materials = level.materials.iter().filter(|m| !m.bitmap.is_empty()).count();
        let caves = usize::from(level.cave.as_ref().is_some_and(|c| !c.bitmap.is_empty()));
        if materials + caves == 0 {
            return None;
        }
        let offsets = Offsets::new(distortion);
        if offsets.is_none() {
            self.not_drawn.insert("irregular_outlines", materials + caves);
        }
        offsets
    }

    pub(super) fn bitmaps(&mut self, level: &Level) {
        let offsets = self.offsets(level);
        for material in level.materials.iter().filter(|m| !m.bitmap.is_empty()) {
            self.material(material, offsets.as_ref());
        }
        if let Some(cave) = level.cave.as_ref().filter(|c| !c.bitmap.is_empty()) {
            self.cave(cave, &level.shapes.polygons, offsets.as_ref());
        }
    }

    /// Fills an area with a texture that is tiled from the corner of the map.
    fn tiled(
        &mut self,
        (layer, kind): (i32, Kind),
        texture: &TextureRef,
        fill: Fill,
        color: impl Fn((u32, u32)) -> [f32; 4],
    ) {
        let size = self.size(texture).unwrap_or(MISSING_IMAGE);
        let part = self.part(layer, kind, Some(texture.clone()), Effect::Plain);
        part.vertices.extend(fill.points.iter().zip(&fill.cells).map(|(point, cell)| {
            vertex(*point, Vec2::new(point.x / size.x, point.y / size.y), color(*cell))
        }));
        part.indices = fill.indices;
    }

    fn material(&mut self, material: &Material, offsets: Option<&Offsets>) {
        let Some(texture) = material.texture.as_ref().filter(|t| !t.is_null()) else { return };
        let bitmap = Bitmap {
            grid: &material.bitmap,
            cell: MATERIAL_CELL,
            offsets,
            strength: 0.5,
            margin: 1.0,
        };
        let order = (material.layer, Kind::Material);
        self.tiled(order, texture, bitmap.fill(), |_| WHITE);
        let Some(border) = texture.material_border() else { return };
        let size = self.size(&border).unwrap_or(MISSING_STRIP);
        for outline in bitmap.outlines() {
            let outline = if material.smooth { geometry::smooth_once(&outline) } else { outline };
            let widths = vec![size.y; outline.len()];
            let strip = geometry::strip(&outline, &widths, true, Joint::Sharp, Crowded::Tip);
            let style = StripStyle {
                texture: Some(border.clone()),
                effect: Effect::Plain,
                color: WHITE,
                repetition: size.x,
                pixel_size: 1.0,
            };
            self.strip(order, &strip, Transform::IDENTITY, style, |_| 1.0);
        }
    }

    fn cave(&mut self, cave: &Cave, buildings: &[Vec<Vec2>], offsets: Option<&Offsets>) {
        let texture = cave.texture.clone().filter(|t| !t.is_null());
        let texture = texture.unwrap_or_else(|| TextureRef::new(DEFAULT_CAVE));
        let is_colorable = self.is_colorable(&texture);
        let tint = |color| if is_colorable { color } else { crate::variant::Color::WHITE };
        let bitmap = |grid| Bitmap { grid, cell: CAVE_CELL, offsets, strength: 1.0, margin: 1.0 };
        let closed = BitGrid::empty();
        let entrances = cave.entrances.as_ref().unwrap_or(&closed);

        let floor = self.worn(tint(cave.ground_color));
        self.tiled((layer::CAVES, Kind::Floor), &texture, bitmap(&cave.bitmap).fill(), |(x, y)| {
            let open = geometry::corners(entrances, x, y).into_iter().filter(|set| *set).count();
            let [red, green, blue, _] = floor;
            [red, green, blue, 1.0 - ENTRANCE_FADE * open as f32]
        });

        let Some(lines) = cave_lines(cave, buildings, offsets) else {
            self.not_drawn.insert("caves", 1);
            return;
        };
        self.cave_lines.clone_from(&lines);
        for (points, closed) in lines {
            self.wall(&Wall {
                at: 0,
                common: Default::default(),
                points,
                texture: texture.cave_wall(),
                color: tint(cave.wall_color),
                closed,
                kind: WallKind::Cave,
                joint: Joint::Sharp,
                normalize_uv: false,
                shadow: false,
                portals: Vec::new(),
                opacity: 1.0,
            });
        }
    }

    /// Returns the distances to the shore, if there is water.
    pub(super) fn water(&mut self, water: &Water, size: Vec2) -> Option<ShoreDistance> {
        let mut pools = Vec::new();
        let mut too_deep = 0;
        collect(water.root.as_ref()?, 0, &mut pools, &mut too_deep);
        let shores: Vec<&[Vec2]> = pools.iter().flat_map(|p| p.outlines.iter().copied()).collect();
        let points = || shores.iter().copied().flatten();
        points().next()?;
        let (mut low, mut high) = (size, Vec2::default());
        for point in points() {
            low = Vec2::new(low.x.min(point.x), low.y.min(point.y));
            high = Vec2::new(high.x.max(point.x), high.y.max(point.y));
        }
        // Only the part on the map is needed.
        let low = Vec2::new(low.x.max(0.0), low.y.max(0.0));
        let high = Vec2::new(high.x.min(size.x), high.y.min(size.y));
        if low.x >= high.x || low.y >= high.y {
            return None;
        }
        let distance = geometry::shore_distance(&shores, [low, high], DEEPEST);
        if distance.is_none() {
            self.not_drawn.insert("water", water.count());
            return None;
        }
        if too_deep > 0 {
            self.not_drawn.insert("water", too_deep);
        }
        for Pool { node, outlines } in pools {
            let effect = Effect::Water {
                deep: node.deep_color,
                blend: node.blend_distance.max(0.0) * super::CELL,
                ripple: !water.disable_border,
            };
            let part = self.part(layer::WATER, Kind::Water, None, effect);
            let points = outlines.iter().copied().flatten();
            part.vertices.extend(points.map(|p| vertex(*p, *p, rgba(node.shallow_color))));
            part.indices = geometry::triangulate_with_holes(&outlines);
            if water.disable_border {
                continue;
            }
            for outline in outlines {
                let widths = vec![SHORE_WIDTH; outline.len()];
                let strip = geometry::strip(outline, &widths, true, Joint::Round, Crowded::Tip);
                let style = StripStyle {
                    texture: None,
                    effect: Effect::Outline,
                    color: [0.0, 0.0, 0.0, 0.8],
                    repetition: SHORE_WIDTH,
                    pixel_size: 1.0,
                };
                let order = (layer::WATER, Kind::Shore);
                self.strip(order, &strip, Transform::IDENTITY, style, |_| 1.0);
            }
        }
        distance
    }
}

/// Like `cut_outlines`, for lines that may be open already.
fn cut_again(lines: Vec<(Vec<Vec2>, bool)>, areas: &[Vec<Vec2>]) -> Option<Vec<(Vec<Vec2>, bool)>> {
    let (closed, open): (Vec<_>, Vec<_>) = lines.into_iter().partition(|(_, closed)| *closed);
    let points = |lines: Vec<(Vec<Vec2>, bool)>| lines.into_iter().map(|(p, _)| p).collect();
    let mut result = geometry::cut_outlines(points(closed), areas)?;
    let pieces = geometry::cut_lines(points(open), areas)?;
    result.extend(pieces.into_iter().map(|line| (line, false)));
    Some(result)
}

/// Finds areas on every second depth, each with the holes directly inside.
fn collect<'a>(node: &'a WaterNode, depth: usize, pools: &mut Vec<Pool<'a>>, skipped: &mut usize) {
    if depth > MAX_DEPTH {
        *skipped += 1;
        return;
    }
    if depth % 2 == 1 && node.polygon.len() > 2 {
        let holes = node.children.iter().map(|hole| hole.polygon.as_slice());
        let outlines =
            std::iter::once(node.polygon.as_slice()).chain(holes.filter(|h| h.len() > 2));
        pools.push(Pool { node, outlines: outlines.collect() });
    }
    node.children.iter().for_each(|child| collect(child, depth + 1, pools, skipped));
}
