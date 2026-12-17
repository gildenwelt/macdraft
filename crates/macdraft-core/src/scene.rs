//! Ordered drawing list of a level, independent of the GPU.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use crate::geometry::{self, Opening, RoofShape, Strip, Transform};
use crate::library::Library;
use crate::map::{Joint, Level, MapFile, Path, Pattern, Placement, Portal, Wall, WallKind};
use crate::pack::ColorOverrides;
use crate::report;
use crate::texture::TextureRef;
use crate::variant::{Color, Vec2};

/// Map units per cell.
pub const CELL: f64 = 256.0;
/// Size assumed for images that are missing.
const MISSING_IMAGE: Vec2 = Vec2 { x: 256.0, y: 256.0 };
const MISSING_STRIP: Vec2 = Vec2 { x: 256.0, y: 32.0 };
const OBJECT_SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.18];
const GRID_WIDTH: f64 = 8.0;
/// Average tone of the wear texture that the original lays over walls. macDraft
/// has no such texture, only its effect on the brightness (DEC-004).
const WEAR: [f32; 3] = [0.846, 0.828, 0.807];

/// Layers of elements that have no layer of their own.
mod layer {
    pub const LOW_WALLS: i32 = 599;
    pub const FREE_PORTALS: i32 = 500;
    pub const WALLS: i32 = 600;
    pub const ROOFS: i32 = 800;
}

/// Order of elements on the same layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Pattern,
    Path,
    Object,
    Portal,
    Wall,
    Roof,
}

/// Tells the size of an image without decoding it.
pub trait ImageSizes {
    /// Width and height, or nothing if the image is missing or unusable.
    fn size(&self, texture: &TextureRef) -> Option<(u32, u32)>;
}

/// How the colour of a pixel follows from texture and vertex.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Effect {
    /// Texture times vertex colour.
    Plain,
    /// Vertex colour with the alpha of the texture.
    Silhouette,
    /// The vertex colour replaces reddish pixels of an object.
    Recolor(ColorOverrides),
    /// The vertex colour replaces reddish pixels of a pattern, with a soft transition.
    RecolorPattern,
    /// Generated: soft shadow across the strip.
    WallShadow,
    /// Generated: line of a pattern outline.
    Outline,
    /// Generated: grid line.
    Grid(GridStyle),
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
    /// Red, green, blue, alpha; not premultiplied.
    pub color: [f32; 4],
}

/// Triangles that share a texture and an effect.
#[derive(Debug, Clone, PartialEq)]
pub struct Batch {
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
    /// Elements of the level that cannot be drawn yet, by kind (REQ-011).
    pub not_drawn: BTreeMap<&'static str, usize>,
    /// Textures that are replaced by a placeholder.
    pub missing: BTreeSet<TextureRef>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SceneOptions {
    pub grid: bool,
}

/// Geometry of one batch before sorting.
struct Part {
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
        sizes: &dyn ImageSizes,
        options: SceneOptions,
    ) -> Self {
        let mut builder =
            Builder { map, library, sizes, parts: Vec::new(), missing: BTreeSet::new() };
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
                textures,
                weights,
                weight_size,
            }
        });
        level.patterns.iter().for_each(|p| builder.pattern(p));
        level.paths.iter().for_each(|p| builder.path(p));
        level.objects.iter().for_each(|o| builder.object(o));
        level.portals.iter().for_each(|p| builder.portal(p, layer::FREE_PORTALS, Kind::Portal));
        level.walls.iter().for_each(|w| builder.wall(w));
        builder.roofs(level);

        let mut scene = Self {
            size,
            terrain,
            not_drawn: not_drawn(level),
            missing: builder.missing,
            ..Self::default()
        };
        // Stable: elements of the same kind keep their order.
        builder.parts.sort_by_key(|part| (part.layer, part.kind));
        builder.parts.into_iter().for_each(|part| scene.push(part));
        if options.grid {
            scene.push(grid(map, size));
        }
        scene
    }

    fn push(&mut self, part: Part) {
        if part.indices.is_empty() {
            return;
        }
        let Part { texture, repeat, effect, pixel_size, vertices, indices, .. } = part;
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
        self.batches.push(Batch { texture, repeat, effect, indices, bounds, pixel_size });
    }
}

/// Kinds of elements the renderer does not support yet.
fn not_drawn(level: &Level) -> BTreeMap<&'static str, usize> {
    let white = Color { a: 255, r: 255, g: 255, b: 255 };
    let is_tinted = Color { a: 255, ..level.ambient_light } != white;
    let counts = [
        ("caves", usize::from(level.cave.as_ref().is_some_and(|c| !c.bitmap.is_empty()))),
        ("floors", usize::from(level.tiles.is_used() && !level.shapes.polygons.is_empty())),
        ("water", level.water.count()),
        ("materials", level.materials.iter().filter(|m| !m.bitmap.is_empty()).count()),
        ("lights", level.lights.len()),
        ("ambient_light", usize::from(is_tinted)),
        ("texts", if level.texts_visible { level.texts.len() } else { 0 }),
    ];
    counts.into_iter().filter(|(_, count)| *count > 0).collect()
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
        color,
    }
}

fn transform(placement: &Placement) -> Transform {
    let Placement { position, rotation, scale } = *placement;
    Transform { position, rotation, scale }
}

struct Builder<'a> {
    map: &'a MapFile,
    library: &'a Library,
    sizes: &'a dyn ImageSizes,
    parts: Vec<Part>,
    missing: BTreeSet<TextureRef>,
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
        let size = self.sizes.size(texture);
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
            vertex(transform.apply(v.position), uv, color)
        }));
        part.indices.extend(&strip.indices);
    }

    fn object(&mut self, object: &crate::map::Object) {
        let Some(texture) = object.texture.as_ref().filter(|t| !t.is_null()) else { return };
        let size = self.size(texture);
        let mut transform = transform(&object.placement);
        // The sign of the stored width says the same as `mirror`.
        transform.scale.x = transform.scale.x.abs() * if object.mirror { -1.0 } else { 1.0 };
        let image = size.unwrap_or(MISSING_IMAGE);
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
                OBJECT_SHADOW,
            );
        }
        let (effect, color) = match object.custom_color {
            Some(color) => (Effect::Recolor(self.overrides(texture)), rgba(color)),
            None => (Effect::Plain, WHITE),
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
        self.image(layer, kind, texture, size, transform, Effect::Plain, WHITE);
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
            let strip = geometry::strip(&pattern.points, &widths, true, Joint::Round);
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
        let strip = geometry::strip(&points, &widths, path.closed, Joint::Sharp);
        let scale = path.width / size.y;
        let style = StripStyle {
            texture: Some(texture.clone()),
            effect: Effect::Plain,
            color: WHITE,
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
                geometry::strip(piece, &vec![width; piece.len()], closed, wall.joint)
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
                let black = [0.0, 0.0, 0.0, 1.0];
                let style = style(Effect::WallShadow, None, black, size.y * 2.0);
                let order = (layer::LOW_WALLS, Kind::Wall);
                self.strip(order, &strip, Transform::IDENTITY, style, |_| 1.0);
            }
        }
        // Not every wall has an image for its ends.
        let end = texture.wall_end().filter(|_| !is_cave && !closed);
        let end = end.and_then(|end| self.sizes.size(&end).map(|size| (end, size)));
        for (strip, piece) in strips(size.y).iter().zip(&pieces) {
            let style = style(Effect::Plain, Some(texture.clone()), self.worn(wall.color), size.x);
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
                let color = self.worn(wall.color);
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
                let strip = geometry::strip(&points, &vec![size.y; points.len()], closed, joint);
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
        layer: i32::MAX,
        kind: Kind::Roof,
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
