//! Ordered drawing list of a level, independent of the GPU.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

mod areas;
mod light;
mod text;

pub use light::{sight_lines, SightLines};
pub use text::{text_frame, TextShape};

pub use crate::geometry::ShoreDistance;
use crate::geometry::{self, Crowded, FloorPiece, Opening, RoofShape, Strip, Transform};
use crate::library::Library;
use crate::map::{Joint, Level, MapFile, Path, Pattern, Placement, Portal, Tiles, Wall, WallKind};
use crate::pack::ColorOverrides;
use crate::report;
use crate::texture::TextureRef;
use crate::variant::{Color, Vec2};

/// Map units per cell.
pub const CELL: f64 = 256.0;
/// Size assumed for images that are missing.
pub(crate) const MISSING_IMAGE: Vec2 = Vec2 { x: 256.0, y: 256.0 };
pub(crate) const MISSING_STRIP: Vec2 = Vec2 { x: 256.0, y: 32.0 };
const OBJECT_SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.18];
const GRID_WIDTH: f64 = 8.0;
/// Average tone of the wear texture that the original lays over walls. macDraft
/// has no such texture, only its effect on the brightness (DEC-004).
pub const WEAR: [f32; 3] = [0.846, 0.828, 0.807];

/// Layer of the walls of buildings and of doors in walls.
pub const WALL_LAYER: i32 = layer::WALLS;

/// Layers of elements that have no layer of their own.
pub(crate) mod layer {
    pub const CAVES: i32 = -300;
    pub const FLOORS: i32 = -200;
    pub const WATER: i32 = 0;
    pub const LOW_WALLS: i32 = 599;
    pub const FREE_PORTALS: i32 = 500;
    pub const WALLS: i32 = 600;
    pub const ROOFS: i32 = 800;
}

/// Order of elements on the same layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Material,
    Water,
    Shore,
    Floor,
    Pattern,
    Path,
    Object,
    Portal,
    Wall,
    Roof,
}

/// Tells what the scene needs to know about images and fonts.
pub trait Assets {
    /// Width and height, or nothing if the image is missing or unusable.
    fn size(&self, texture: &TextureRef) -> Option<(u32, u32)>;

    /// Simplified outlines of the opaque parts of an image, in its pixels.
    fn outlines(&self, texture: &TextureRef) -> Arc<Vec<Vec<Vec2>>>;

    /// The outlines of a text in a font, or in another one if it is missing.
    fn text(&self, font: &str, text: &str) -> TextShape;
}

/// How the colour of a pixel follows from texture and vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// Texture times vertex colour.
    Plain,
    /// Vertex colour with the alpha of the texture.
    Silhouette,
    /// The vertex colour replaces reddish pixels of an object.
    Recolor {
        limits: ColorOverrides,
        /// Of the whole object. The alpha of the colour only applies to the replaced pixels.
        opacity: f32,
    },
    /// The vertex colour replaces reddish pixels of a pattern, with a soft transition.
    RecolorPattern,
    /// One of the tiles of 256 pixels in the upper left corner of a tileset. The texture
    /// coordinates run from 0 to 1 within the tile.
    Tile {
        column: u8,
        row: u8,
        /// Columns and rows of tiles that are used.
        sheet: (u8, u8),
        /// The vertex colour replaces reddish pixels as for patterns.
        recolor: bool,
        /// Wear applies to the result.
        worn: bool,
    },
    /// Generated: soft shadow across the strip.
    WallShadow,
    /// Generated: line of a pattern outline.
    Outline,
    /// Generated: grid line.
    Grid(GridStyle),
    /// Generated from the distance to the shore. The vertex colour is that at the shore, the
    /// texture coordinates are the position on the map.
    Water {
        deep: Color,
        /// Distance from the shore to the deep colour in map units.
        blend: f64,
        /// Whether a faint wave runs along the shore.
        ripple: bool,
    },
    /// The vertex colour is the strength of the light, the texture coordinates run from 0 to 1
    /// across its image.
    Light(Falloff),
}

/// How a light becomes weaker with the distance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falloff {
    /// As in the texture.
    Image,
    /// Evenly.
    Soft,
    /// With a bright core.
    Point,
    /// In steps.
    Fragments,
}

impl Falloff {
    /// Of a texture of the original that macDraft draws itself.
    pub fn of(texture: &TextureRef) -> Option<Self> {
        light::built_in(texture)
    }

    /// Strength at a distance from 0 in the middle to 1 at the edge, as the shader draws it.
    pub fn strength(self, distance: f64) -> f64 {
        let step = |low: f64, high: f64| {
            let t = ((distance - low) / (high - low)).clamp(0.0, 1.0);
            1.0 - t * t * (3.0 - 2.0 * t)
        };
        let even = (1.0 - distance).max(0.0);
        match self {
            Self::Point => 0.62 * even + 0.38 * step(0.04, 0.25),
            Self::Fragments => {
                let steps =
                    0.18 * step(0.1, 0.22) + 0.2 * step(0.5, 0.56) + 0.12 * step(0.79, 0.85);
                0.5 * even + steps
            }
            Self::Soft | Self::Image => even,
        }
    }
}

/// What a batch is part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// The picture of the level.
    Level,
    /// The light that falls on it. Colours are added up.
    Light,
    /// What lies above and is not lit: grid and texts.
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridStyle {
    Narrow,
    Thick,
    Dashes,
    Dots,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    /// Width of a strip at this place, as a share of its largest width. 1 for everything else.
    pub taper: f32,
    /// Red, green, blue, alpha; not premultiplied.
    pub color: [f32; 4],
}

/// Triangles that share a texture and an effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
    pub stage: Stage,
    /// Nothing means a plain white area.
    pub texture: Option<TextureRef>,
    pub repeat: bool,
    pub effect: Effect,
    pub indices: Range<u32>,
    /// Upper left and lower right corner.
    pub bounds: [Vec2; 2],
    /// Size of an image pixel in map units, at the place where it is largest.
    pub pixel_size: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TerrainScene {
    pub smooth_blending: bool,
    /// Width of the transition without smooth blending.
    pub transition: f32,
    /// Four or eight. Only textures with weight are listed.
    pub textures: Vec<Option<TextureRef>>,
    /// Red, green, blue and alpha are the weights of four slots.
    pub weights: Vec<Vec<u8>>,
    /// Samples per row and column.
    pub weight_size: (u32, u32),
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    /// In map units.
    pub size: Vec2,
    pub terrain: Option<TerrainScene>,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// In drawing order.
    pub batches: Vec<Batch>,
    /// Light without any lamp: red, green, blue.
    pub ambient: [f32; 3],
    /// For the effect [`Effect::Water`].
    pub shore: Option<ShoreDistance>,
    /// Elements of the level that cannot be drawn completely, by kind (REQ-011).
    pub not_drawn: BTreeMap<&'static str, usize>,
    /// Textures that are replaced by a placeholder.
    pub missing: BTreeSet<TextureRef>,
    /// Fonts that are replaced by another one.
    pub missing_fonts: BTreeSet<String>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SceneOptions {
    pub grid: bool,
}

/// Geometry of one batch before sorting.
struct Part {
    stage: Stage,
    layer: i32,
    kind: Kind,
    texture: Option<TextureRef>,
    repeat: bool,
    effect: Effect,
    pixel_size: f64,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl Scene {
    pub fn build(
        map: &MapFile,
        level: &Level,
        library: &Library,
        assets: &dyn Assets,
        options: SceneOptions,
    ) -> Self {
        let mut builder = Builder {
            map,
            library,
            assets,
            parts: Vec::new(),
            cave_lines: Vec::new(),
            missing: BTreeSet::new(),
            missing_fonts: BTreeSet::new(),
            not_drawn: BTreeMap::new(),
        };
        let (columns, rows) = (map.world.width, map.world.height);
        let size = Vec2::new(f64::from(columns), f64::from(rows)) * CELL;

        let terrain = level.terrain.as_ref().filter(|t| t.enabled).map(|terrain| {
            let used = |slot: &crate::map::TerrainSlot| slot.texture.clone().filter(|_| slot.used);
            let textures: Vec<_> = terrain.slots.iter().map(used).collect();
            textures.iter().flatten().for_each(|t| _ = builder.size(t));
            let weight_size = (columns * 4, rows * 4);
            let weights = terrain.weights.clone();
            TerrainScene {
                smooth_blending: terrain.smooth_blending,
                transition: terrain.transition,
                textures,
                weights,
                weight_size,
            }
        });
        builder.bitmaps(level);
        builder.floors(level);
        let shore = builder.water(&level.water, size);
        level.patterns.iter().for_each(|p| builder.pattern(p));
        level.paths.iter().for_each(|p| builder.path(p));
        level.objects.iter().for_each(|o| builder.object(o));
        level.portals.iter().for_each(|p| builder.portal(p, layer::FREE_PORTALS, Kind::Portal));
        level.walls.iter().for_each(|w| builder.wall(w));
        builder.roofs(level);
        builder.lights(level);
        if level.texts_visible {
            builder.texts(&level.texts);
        }
        if options.grid {
            builder.parts.push(grid(map, size));
        }

        let [red, green, blue, _] = rgba(level.ambient_light);
        let mut scene = Self {
            size,
            terrain,
            not_drawn: builder.not_drawn,
            ambient: [red, green, blue],
            shore,
            missing: builder.missing,
            missing_fonts: builder.missing_fonts,
            ..Self::default()
        };
        // Stable: elements of the same kind keep their order.
        builder.parts.sort_by_key(|part| (part.stage, part.layer, part.kind));
        builder.parts.into_iter().for_each(|part| scene.push(part));
        scene
    }

    fn push(&mut self, part: Part) {
        if part.indices.is_empty() {
            return;
        }
        let Part { stage, texture, repeat, effect, pixel_size, vertices, indices, .. } = part;
        let mut bounds = [
            Vec2::new(f64::INFINITY, f64::INFINITY),
            Vec2::new(f64::NEG_INFINITY, f64::NEG_INFINITY),
        ];
        for vertex in &vertices {
            let [x, y] = vertex.position.map(f64::from);
            bounds[0] = Vec2::new(bounds[0].x.min(x), bounds[0].y.min(y));
            bounds[1] = Vec2::new(bounds[1].x.max(x), bounds[1].y.max(y));
        }
        let (first, start) = (self.vertices.len() as u32, self.indices.len() as u32);
        self.vertices.extend(vertices);
        self.indices.extend(indices.into_iter().map(|i| i + first));
        let indices = start..self.indices.len() as u32;
        self.batches.push(Batch { stage, texture, repeat, effect, indices, bounds, pixel_size });
    }
}

fn is_smart(tileset: &TextureRef) -> bool {
    ["/tilesets/smart/", "/tilesets/smart_double/"].iter().any(|p| tileset.path().contains(p))
}

/// Number of the tileset in a cell, or -1.
fn number(tiles: &Tiles, columns: u32, column: u32, row: u32) -> i32 {
    let at = row as usize * columns as usize + column as usize;
    tiles.cells.get(at).copied().unwrap_or(-1)
}

/// Column and row of the tile that fits the neighbours of a cell. They are given as steps to the
/// right and down.
fn smart_tile(is_same: impl Fn(i32, i32) -> bool, noise: u64) -> (u8, u8) {
    let pick = |tiles: &[(u8, u8)]| tiles[(noise % tiles.len() as u64) as usize];
    let [up, left, right, down] = [(0, -1), (-1, 0), (1, 0), (0, 1)].map(|(x, y)| is_same(x, y));
    match (up, left, right, down) {
        // No tile has borders on all sides.
        (false, false, false, false) => ((noise % 4) as u8, (noise / 4 % 3) as u8),
        (true, true, true, true) => {
            let is_full = [(-1, -1), (1, -1), (-1, 1), (1, 1)].iter().all(|(x, y)| is_same(*x, *y));
            let full = (noise % 15) as u8;
            if is_full {
                (full % 4, full / 4)
            } else {
                (3, 3)
            }
        }
        (false, false, true, true) => (0, 4),
        (false, true, true, false) => pick(&[(1, 4), (2, 7)]),
        (false, true, true, true) => (2, 4),
        (false, true, false, true) => (3, 4),
        (true, false, true, true) => (0, 5),
        (false, true, false, false) => (1, 5),
        (true, false, false, false) => (2, 5),
        (true, false, false, true) => pick(&[(3, 5), (0, 6)]),
        (false, false, false, true) => (1, 6),
        (false, false, true, false) => (2, 6),
        (true, true, false, true) => (3, 6),
        (true, false, true, false) => (0, 7),
        (true, true, true, false) => (1, 7),
        (true, true, false, false) => (3, 7),
    }
}

/// The same number for the same cell of a map, otherwise without any pattern (DEC-009).
fn noise(column: u32, row: u32, seed: i32) -> u64 {
    let mut value = (u64::from(column) << 32 | u64::from(row)) ^ (i64::from(seed) as u64) << 16;
    for factor in [0xbf58_476d_1ce4_e5b9, 0x94d0_49bb_1331_11eb] {
        value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
        value = (value ^ value >> 30).wrapping_mul(factor);
    }
    value ^ value >> 31
}

fn rgba(color: Color) -> [f32; 4] {
    [color.r, color.g, color.b, color.a].map(|c| f32::from(c) / 255.0)
}

fn grey(value: f64) -> [f32; 4] {
    [value as f32, value as f32, value as f32, 1.0]
}

const WHITE: [f32; 4] = [1.0; 4];

fn vertex(position: Vec2, uv: Vec2, color: [f32; 4]) -> Vertex {
    Vertex {
        position: [position.x as f32, position.y as f32],
        uv: [uv.x as f32, uv.y as f32],
        taper: 1.0,
        color,
    }
}

pub(crate) fn object_transform(object: &crate::map::Object) -> Transform {
    let mut transform = transform(&object.placement);
    // The sign of the stored width says the same as `mirror`.
    transform.scale.x = transform.scale.x.abs() * if object.mirror { -1.0 } else { 1.0 };
    transform
}

fn transform(placement: &Placement) -> Transform {
    let Placement { position, rotation, scale } = *placement;
    Transform { position, rotation, scale }
}

struct Builder<'a> {
    map: &'a MapFile,
    library: &'a Library,
    assets: &'a dyn Assets,
    parts: Vec<Part>,
    /// Cave walls, which cast shadows like others, and whether each is closed.
    cave_lines: Vec<(Vec<Vec2>, bool)>,
    missing: BTreeSet<TextureRef>,
    missing_fonts: BTreeSet<String>,
    not_drawn: BTreeMap<&'static str, usize>,
}

/// Looks of a strip.
struct StripStyle {
    texture: Option<TextureRef>,
    effect: Effect,
    color: [f32; 4],
    /// Length of one repetition of the texture.
    repetition: f64,
    pixel_size: f64,
}

impl Builder<'_> {
    /// Tints a colour like the wear texture does, if the map has one.
    fn worn(&self, color: Color) -> [f32; 4] {
        let mut color = rgba(color);
        if self.map.world.building_wear.is_some() {
            color.iter_mut().zip(WEAR).for_each(|(channel, wear)| *channel *= wear);
        }
        color
    }

    /// Size of an image. Missing images are noted.
    fn size(&mut self, texture: &TextureRef) -> Option<Vec2> {
        let size = self.assets.size(texture);
        if size.is_none() {
            self.missing.insert(texture.clone());
        }
        size.map(|(width, height)| Vec2::new(f64::from(width), f64::from(height)))
    }

    fn part(
        &mut self,
        layer: i32,
        kind: Kind,
        texture: Option<TextureRef>,
        effect: Effect,
    ) -> &mut Part {
        self.parts.push(Part {
            stage: Stage::Level,
            layer,
            kind,
            texture,
            repeat: true,
            effect,
            pixel_size: 1.0,
            vertices: Vec::new(),
            indices: Vec::new(),
        });
        self.parts.last_mut().expect("just added")
    }

    /// An image centred on the origin of `transform`.
    #[allow(clippy::too_many_arguments)]
    fn image(
        &mut self,
        layer: i32,
        kind: Kind,
        texture: &TextureRef,
        size: Vec2,
        transform: Transform,
        effect: Effect,
        color: [f32; 4],
    ) {
        let part = self.part(layer, kind, Some(texture.clone()), effect);
        part.repeat = false;
        part.pixel_size = transform.scale.x.abs().max(transform.scale.y.abs());
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let corner = Vec2::new((x - 0.5) * size.x, (y - 0.5) * size.y);
            part.vertices.push(vertex(transform.apply(corner), Vec2::new(x, y), color));
        }
        part.indices.extend([0, 1, 2, 2, 1, 3]);
    }

    /// `alpha` is given the share of the length that has passed.
    fn strip(
        &mut self,
        (layer, kind): (i32, Kind),
        strip: &Strip,
        transform: Transform,
        style: StripStyle,
        alpha: impl Fn(f64) -> f64,
    ) {
        if strip.length <= 0.0 {
            return;
        }
        let repetition = style.repetition.max(1e-3);
        let part = self.part(layer, kind, style.texture, style.effect);
        part.pixel_size = style.pixel_size * transform.scale.x.abs().max(transform.scale.y.abs());
        part.vertices.extend(strip.vertices.iter().map(|v| {
            let mut color = style.color;
            color[3] *= alpha(v.along / strip.length) as f32;
            let uv = Vec2::new(v.along / repetition, v.across);
            Vertex { taper: v.taper as f32, ..vertex(transform.apply(v.position), uv, color) }
        }));
        part.indices.extend(&strip.indices);
    }

    fn object(&mut self, object: &crate::map::Object) {
        let Some(texture) = object.texture.as_ref().filter(|t| !t.is_null()) else { return };
        let size = self.size(texture);
        let transform = object_transform(object);
        let image = size.unwrap_or(MISSING_IMAGE);
        let faded = |[r, g, b, a]: [f32; 4]| [r, g, b, a * object.opacity as f32];
        if object.shadow && size.is_some() {
            let larger = image + Vec2::new(32.0, 32.0);
            let effect = Effect::Silhouette;
            self.image(
                object.layer,
                Kind::Object,
                texture,
                larger,
                transform,
                effect,
                faded(OBJECT_SHADOW),
            );
        }
        let (effect, color) = match object.custom_color {
            Some(color) => {
                let (limits, opacity) = (self.overrides(texture), object.opacity as f32);
                (Effect::Recolor { limits, opacity }, rgba(color))
            }
            None => (Effect::Plain, faded(WHITE)),
        };
        self.image(object.layer, Kind::Object, texture, image, transform, effect, color);
    }

    fn overrides(&self, texture: &TextureRef) -> ColorOverrides {
        let pack = report::resolve(self.map, self.library, texture).ok();
        pack.and_then(|p| p.description.color_overrides).unwrap_or(ColorOverrides::DEFAULT)
    }

    fn portal(&mut self, portal: &Portal, layer: i32, kind: Kind) {
        let Some(texture) = portal.texture.as_ref().filter(|t| !t.is_null()) else { return };
        let size = self.size(texture).unwrap_or(Vec2::new(portal.radius * 2.0, MISSING_STRIP.y));
        let transform = transform(&portal.placement);
        let color = [WHITE[0], WHITE[1], WHITE[2], WHITE[3] * portal.opacity as f32];
        self.image(layer, kind, texture, size, transform, Effect::Plain, color);
    }

    fn floors(&mut self, level: &Level) {
        let tiles = &level.tiles;
        let world = &self.map.world;
        let (columns, seed) = (world.width, world.distortion.as_ref().map_or(0, |d| d.seed));
        let at = |column: u32, row: u32| row as usize * columns as usize + column as usize;
        let number = |column, row| number(tiles, columns, column, row);
        let outlines = &level.shapes.polygons;
        let pieces = geometry::floor_pieces(outlines, CELL, (columns, world.height), |x, y| {
            number(x, y) != -1
        });
        let Some(pieces) = pieces else {
            self.not_drawn.insert("floors", 1);
            return;
        };
        // Cells whose number has no texture.
        let mut unknown = BTreeSet::new();
        let mut groups: BTreeMap<(i32, u8, u8), Vec<FloorPiece>> = BTreeMap::new();
        for piece in pieces {
            let (column, row) = (piece.column, piece.row);
            let number = number(column, row);
            let Some(texture) = tiles.lookup.get(&number) else {
                unknown.insert((column, row));
                continue;
            };
            let noise = noise(column, row, seed);
            let (tile_column, tile_row) = if is_smart(texture) {
                let is_same = |dx: i32, dy: i32| {
                    let (x, y) = (column.checked_add_signed(dx), row.checked_add_signed(dy));
                    let inside = x.zip(y).filter(|(x, _)| *x < columns);
                    inside.is_some_and(|(x, y)| self::number(tiles, columns, x, y) == number)
                };
                smart_tile(is_same, noise)
            } else {
                ((noise % 4) as u8, (noise / 4 % 4) as u8)
            };
            groups.entry((number, tile_column, tile_row)).or_default().push(piece);
        }
        if !unknown.is_empty() {
            self.not_drawn.insert("floors", unknown.len());
        }
        for ((number, column, row), pieces) in groups {
            let texture = &tiles.lookup[&number];
            _ = self.size(texture);
            let pack = report::resolve(self.map, self.library, texture).ok();
            let tileset = pack.and_then(|p| p.tilesets.get(texture.path()));
            let effect = Effect::Tile {
                column,
                row,
                sheet: if is_smart(texture) { (4, 8) } else { (4, 4) },
                recolor: tileset.is_some_and(|t| t.custom_color),
                worn: self.map.world.building_wear.is_some(),
            };
            let default = tileset.and_then(|t| t.color).unwrap_or(Color::WHITE);
            let part = self.part(layer::FLOORS, Kind::Floor, Some(texture.clone()), effect);
            part.repeat = false;
            for FloorPiece { column, row, points } in pieces {
                let color = tiles.colors.as_ref().and_then(|c| c.get(at(column, row)));
                let color = rgba(color.copied().unwrap_or(default));
                let corner = Vec2::new(f64::from(column), f64::from(row));
                let first = part.vertices.len() as u32;
                part.indices.extend(
                    (1..points.len() as u32 - 1).flat_map(|i| [first, first + i, first + i + 1]),
                );
                let uv = |point: Vec2| point * (1.0 / CELL) - corner;
                part.vertices.extend(points.iter().map(|p| vertex(*p, uv(*p), color)));
            }
        }
    }

    fn pattern(&mut self, pattern: &Pattern) {
        let texture = pattern.texture.clone().filter(|t| !t.is_null());
        let size = texture.as_ref().map(|t| self.size(t).unwrap_or(MISSING_IMAGE));
        let effect = match &texture {
            Some(texture) if self.is_colorable(texture) => Effect::RecolorPattern,
            _ => Effect::Plain,
        };
        let transform = Transform {
            position: pattern.position,
            rotation: pattern.shape_rotation,
            scale: pattern.scale,
        };
        let part = self.part(pattern.layer, Kind::Pattern, texture, effect);
        part.pixel_size = pattern.scale.x.abs().max(pattern.scale.y.abs());
        part.indices = geometry::triangulate(&pattern.points);
        let middle = Vec2::new(0.5, 0.5);
        part.vertices.extend(pattern.points.iter().map(|point| {
            // The texture turns around its own centre, in units of its size.
            let uv = size.map_or(middle, |size| {
                let uv = Vec2::new(point.x / size.x, point.y / size.y);
                (uv - middle).rotated(-pattern.texture_rotation) + middle
            });
            vertex(transform.apply(*point), uv, rgba(pattern.color))
        }));
        if pattern.outline {
            let widths = vec![10.0; pattern.points.len()];
            let strip = geometry::strip(&pattern.points, &widths, true, Joint::Round, Crowded::Tip);
            let style = StripStyle {
                texture: None,
                effect: Effect::Outline,
                color: [0.0, 0.0, 0.0, 1.0],
                repetition: 10.0,
                pixel_size: 1.0,
            };
            self.strip((pattern.layer, Kind::Pattern), &strip, transform, style, |_| 1.0);
        }
    }

    fn is_colorable(&self, texture: &TextureRef) -> bool {
        let pack = || report::resolve(self.map, self.library, texture).ok();
        texture.path().contains("colorable")
            || pack()
                .is_some_and(|p| p.tilesets.get(texture.path()).is_some_and(|t| t.custom_color))
    }

    fn path(&mut self, path: &Path) {
        let Some(texture) = path.texture.as_ref().filter(|t| !t.is_null()) else { return };
        let size = self.size(texture).unwrap_or(MISSING_STRIP);
        let points = geometry::smooth(&path.edit_points, path.smoothness, path.closed);
        let widths = geometry::tapered_widths(points.len(), path.width, path.grow, path.shrink);
        let strip = geometry::strip(&points, &widths, path.closed, Joint::Sharp, Crowded::Bevel);
        let scale = path.width / size.y;
        let style = StripStyle {
            texture: Some(texture.clone()),
            effect: Effect::Plain,
            color: [1.0, 1.0, 1.0, path.opacity as f32],
            repetition: size.x * scale,
            pixel_size: scale,
        };
        self.strip((path.layer, Kind::Path), &strip, transform(&path.placement), style, |share| {
            let start = if path.fade_in { share * 10.0 } else { 1.0 };
            let end = if path.fade_out { (1.0 - share) * 10.0 } else { 1.0 };
            start.min(end).clamp(0.0, 1.0)
        });
    }

    fn wall(&mut self, wall: &Wall) {
        let Some(texture) = &wall.texture else { return };
        let size = self.size(texture).unwrap_or(MISSING_STRIP);
        let is_cave = wall.kind == WallKind::Cave;
        let own = if wall.kind == WallKind::Building { layer::WALLS } else { layer::LOW_WALLS };
        let openings: Vec<Opening> = wall.portals.iter().map(|p| self.opening(p)).collect();
        let pieces = geometry::wall_pieces(&wall.points, wall.closed, &openings);
        let closed = wall.closed && openings.is_empty();
        let strips = |width: f64| -> Vec<Strip> {
            let build = |piece: &Vec<Vec2>| {
                geometry::strip(piece, &vec![width; piece.len()], closed, wall.joint, Crowded::Tip)
            };
            pieces.iter().map(build).collect()
        };
        let style = |effect, texture, color, repetition| StripStyle {
            texture,
            effect,
            color,
            repetition,
            pixel_size: 1.0,
        };
        if wall.shadow && !is_cave {
            for strip in strips(size.y * 2.0) {
                let black = [0.0, 0.0, 0.0, wall.opacity as f32];
                let style = style(Effect::WallShadow, None, black, size.y * 2.0);
                let order = (layer::LOW_WALLS, Kind::Wall);
                self.strip(order, &strip, Transform::IDENTITY, style, |_| 1.0);
            }
        }
        let mut color = self.worn(wall.color);
        color[3] *= wall.opacity as f32;
        // Not every wall has an image for its ends.
        let end = texture.wall_end().filter(|_| !is_cave && !closed);
        let end = end.and_then(|end| self.assets.size(&end).map(|size| (end, size)));
        for (strip, piece) in strips(size.y).iter().zip(&pieces) {
            let style = style(Effect::Plain, Some(texture.clone()), color, size.x);
            self.strip((own, Kind::Wall), strip, Transform::IDENTITY, style, |_| 1.0);
            let (Some((end, (width, height))), [first, second, ..]) = (&end, &piece[..]) else {
                continue;
            };
            let size = Vec2::new(f64::from(*width), f64::from(*height));
            let (last, previous) = (piece[piece.len() - 1], piece[piece.len() - 2]);
            for (position, direction, mirror) in
                [(*first, *second - *first, -1.0), (last, last - previous, 1.0)]
            {
                let rotation = direction.y.atan2(direction.x);
                let transform = Transform { position, rotation, scale: Vec2::new(mirror, 1.0) };
                self.image(own, Kind::Wall, end, size, transform, Effect::Plain, color);
            }
        }
        for portal in &wall.portals {
            self.portal(portal, layer::WALLS, Kind::Wall);
        }
    }

    fn opening(&mut self, portal: &Portal) -> Opening {
        let texture = portal.texture.as_ref().filter(|t| !t.is_null());
        let position = portal.placement.position;
        Opening {
            distance: portal.wall_distance,
            begin: position - portal.direction * portal.radius,
            end: position + portal.direction * portal.radius,
            transform: transform(&portal.placement),
            size: texture.and_then(|t| self.size(t)).unwrap_or(MISSING_STRIP),
        }
    }

    fn roofs(&mut self, level: &Level) {
        let settings = &level.roofs;
        let sun = Vec2::new(1.0, 0.0).rotated(settings.sun_direction.to_radians());
        let contrast = settings.shade_contrast;
        for roof in &settings.roofs {
            let shape = geometry::roof_shape(&roof.points, roof.width, roof.kind);
            let (Some(texture), Some(shape)) = (&roof.texture, shape) else { continue };
            let RoofShape { faces, ridge, eave, eave_closed, hips } = shape;
            let transform = transform(&roof.placement);
            let size = self.size(texture).unwrap_or(MISSING_IMAGE);
            for face in faces {
                let shade = if settings.shade {
                    1.0 - contrast * (1.0 - sun.dot(face.downhill)) / 2.0
                } else {
                    1.0
                };
                let part =
                    self.part(layer::ROOFS, Kind::Roof, Some(texture.clone()), Effect::Plain);
                part.pixel_size = transform.scale.x.abs().max(transform.scale.y.abs());
                part.indices = geometry::triangulate(&face.outline);
                // The lower edge of the texture points downhill.
                let angle = face.downhill.x.atan2(face.downhill.y);
                part.vertices.extend(face.outline.iter().map(|point| {
                    let turned = point.rotated(angle);
                    let uv = Vec2::new(turned.x / size.x, turned.y / size.y);
                    vertex(transform.apply(*point), uv, grey(shade))
                }));
            }
            let hips = hips.iter().map(|hip| (hip.to_vec(), "hip", false, Joint::Bevel, WHITE));
            let lines = [
                (ridge, "ridge", false, Joint::Bevel, WHITE),
                (eave, "edge", eave_closed, Joint::Sharp, grey(1.0 - contrast)),
            ];
            for (points, part, closed, joint, color) in lines.into_iter().chain(hips) {
                let Some(texture) = texture.roof_part(part) else { continue };
                let Some(size) = self.size(&texture) else { continue };
                let strip = geometry::strip(
                    &points,
                    &vec![size.y; points.len()],
                    closed,
                    joint,
                    Crowded::Tip,
                );
                let style = StripStyle {
                    texture: Some(texture),
                    effect: Effect::Plain,
                    color,
                    repetition: size.x,
                    pixel_size: 1.0,
                };
                self.strip((layer::ROOFS, Kind::Roof), &strip, transform, style, |_| 1.0);
            }
        }
    }
}

/// Lines on all cell borders, above everything else.
fn grid(map: &MapFile, size: Vec2) -> Part {
    let name = map.world.grid_texture.as_ref().map_or("", |t| t.path());
    let style = match name.rsplit('/').next().and_then(|file| file.split('.').next()) {
        Some("narrow_line") => GridStyle::Narrow,
        Some("thick_line") => GridStyle::Thick,
        Some("dashes") => GridStyle::Dashes,
        _ => GridStyle::Dots,
    };
    let mut part = Part {
        stage: Stage::Overlay,
        layer: 0,
        kind: Kind::Floor,
        texture: None,
        repeat: true,
        effect: Effect::Grid(style),
        pixel_size: 1.0,
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    let color = rgba(map.world.grid_color);
    let mut line = |start: Vec2, end: Vec2| {
        let side = (end - start).normalized().left() * (GRID_WIDTH / 2.0);
        let length = (end - start).length() / GRID_WIDTH;
        let first = part.vertices.len() as u32;
        for (point, u) in [(start, 0.0), (end, length)] {
            part.vertices.push(vertex(point + side, Vec2::new(u, 0.0), color));
            part.vertices.push(vertex(point - side, Vec2::new(u, 1.0), color));
        }
        part.indices.extend([0, 2, 1, 1, 2, 3].map(|i| i + first));
    };
    for column in 0..=map.world.width {
        let x = f64::from(column) * CELL;
        line(Vec2::new(x, 0.0), Vec2::new(x, size.y));
    }
    for row in 0..=map.world.height {
        let y = f64::from(row) * CELL;
        line(Vec2::new(0.0, y), Vec2::new(size.x, y));
    }
    part
}
