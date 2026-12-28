//! Typed elements of a level. Field meanings: `docs/spec/map-format.md`, section 5.

use std::collections::BTreeMap;

use super::read::{Bytes, Id, IssueKind, Reader};
use crate::texture::TextureRef;
use crate::variant::{Color, Vec2};

/// Width and height of a map in cells, plus the format version its elements are written in.
#[derive(Debug, Clone, Copy)]
pub(super) struct Context {
    pub width: u32,
    pub height: u32,
    pub format: i32,
}

/// Fields shared by everything that can be selected and placed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Common {
    pub node_id: Option<i32>,
    pub prefab_id: Option<String>,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub position: Vec2,
    pub rotation: f64,
    pub scale: Vec2,
}

impl Common {
    fn read(r: &Reader) -> Self {
        Self {
            node_id: r.opt::<Id>("node_id").map(|id| id.0),
            prefab_id: r.opt("prefab_id"),
            locked: r.or("locked", false),
        }
    }
}

impl Placement {
    fn read(r: &Reader) -> Option<Self> {
        Some(Self {
            position: r.req("position")?,
            rotation: r.or("rotation", 0.0),
            scale: r.or("scale", Vec2::new(1.0, 1.0)),
        })
    }
}

/// Reads a number that stands for one of several variants.
fn choice<T: Copy>(r: &Reader, key: &str, variants: &[T]) -> Option<T> {
    let number: i32 = r.req(key)?;
    let found = usize::try_from(number).ok().and_then(|i| variants.get(i)).copied();
    if found.is_none() {
        r.issue(key, IssueKind::InvalidValue { expected: "a known type number" });
    }
    found
}

/// A grid of bits, row by row, least significant bit first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitGrid {
    pub width: u32,
    pub height: u32,
    bytes: Vec<u8>,
}

impl BitGrid {
    /// `per_cell` points per map cell plus a margin of one grid cell on each side.
    fn read(r: &Reader, key: &str, context: Context, per_cell: u32) -> Option<Self> {
        let bytes = r.req::<Bytes>(key)?.0;
        let (width, height) = (context.width * per_cell + 3, context.height * per_cell + 3);
        let expected = u64::from(width) * u64::from(height) / 8 + 1;
        check_size(r, key, expected, bytes.len())?;
        Some(Self { width, height, bytes })
    }

    /// Without any points.
    pub fn empty() -> Self {
        Self { width: 0, height: 0, bytes: Vec::new() }
    }

    /// `bytes` has one bit per point, row by row. Returns nothing if there are too few.
    pub fn new(width: u32, height: u32, bytes: Vec<u8>) -> Option<Self> {
        let is_complete = u64::from(width) * u64::from(height) <= bytes.len() as u64 * 8;
        is_complete.then_some(Self { width, height, bytes })
    }

    /// Points outside the grid are not set.
    pub fn get(&self, x: u32, y: u32) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let bit = y as usize * self.width as usize + x as usize;
        self.bytes[bit / 8] >> (bit % 8) & 1 == 1
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.iter().all(|byte| *byte == 0)
    }

    /// One bit per point, row by row, least significant bit first.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

fn check_size(r: &Reader, key: &str, expected: u64, found: usize) -> Option<()> {
    let found = found as u64;
    if expected == found {
        return Some(());
    }
    r.issue(key, IssueKind::WrongSize { expected, found });
    None
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shapes {
    pub polygons: Vec<Vec<Vec2>>,
    /// Ids of the walls generated from the polygons.
    pub walls: Vec<i32>,
}

impl Shapes {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        let mut polygons = Vec::new();
        if let Some(list) = r.raw("polygons") {
            let read = list.as_array().map(|items| {
                items.iter().map(|v| Vec2::parse_list(v.as_str()?)).collect::<Option<Vec<_>>>()
            });
            match read.flatten() {
                Some(read) => polygons = read,
                None => {
                    r.issue("polygons", IssueKind::InvalidValue { expected: "a list of outlines" })
                }
            }
        }
        Some(Self { polygons, walls: r.opt("walls").unwrap_or_default() })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tiles {
    /// One entry per cell, row by row. -1 is empty.
    pub cells: Vec<i32>,
    /// One entry per cell, or nothing in old files.
    pub colors: Option<Vec<Color>>,
    pub lookup: BTreeMap<i32, TextureRef>,
}

impl Tiles {
    pub(super) fn read(r: &Reader, context: Context) -> Option<Self> {
        let expected = u64::from(context.width) * u64::from(context.height);
        let cells: Vec<i32> = r.req("cells")?;
        let colors: Option<Vec<Color>> = r.opt("colors");
        let lookup = r.child("lookup", |r| {
            let mut lookup = BTreeMap::new();
            for key in r.keys() {
                match (key.parse(), r.opt::<TextureRef>(key)) {
                    (Ok(number), Some(texture)) => {
                        lookup.insert(number, texture);
                    }
                    (Err(_), _) => r.issue(key, IssueKind::UnknownField),
                    _ => {}
                }
            }
            Some(lookup)
        });
        check_size(r, "cells", expected, cells.len())?;
        let colors = colors.filter(|c| check_size(r, "colors", expected, c.len()).is_some());
        Some(Self { cells, colors, lookup: lookup.unwrap_or_default() })
    }

    /// `true` if at least one cell has a floor.
    pub fn is_used(&self) -> bool {
        self.cells.iter().any(|cell| *cell != -1)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    /// Place in the list of the file.
    pub at: usize,
    pub common: Common,
    pub position: Vec2,
    pub shape_rotation: f64,
    pub scale: Vec2,
    pub points: Vec<Vec2>,
    pub layer: i32,
    pub color: Color,
    pub outline: bool,
    pub texture: Option<TextureRef>,
    pub texture_rotation: f64,
}

const WHITE: Color = Color { a: 255, r: 255, g: 255, b: 255 };

impl Pattern {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        let Placement { position, rotation, scale } = Placement::read(r)?;
        Some(Self {
            at: r.index,
            common: Common::read(r),
            position,
            shape_rotation: r.or("shape_rotation", 0.0),
            scale,
            points: r.req("points")?,
            layer: r.or("layer", 0),
            color: r.or("color", WHITE),
            outline: r.or("outline", false),
            texture: r.opt("texture"),
            texture_rotation: rotation,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallKind {
    Building,
    Manual,
    Cave,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joint {
    Sharp,
    Bevel,
    Round,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wall {
    /// Position in the list of the file. Ids may be missing or used twice.
    pub at: usize,
    pub common: Common,
    pub points: Vec<Vec2>,
    pub texture: Option<TextureRef>,
    pub color: Color,
    pub closed: bool,
    pub kind: WallKind,
    pub joint: Joint,
    pub normalize_uv: bool,
    pub shadow: bool,
    pub portals: Vec<Portal>,
    /// Only for the display: what is not placed yet lets the map shine through.
    pub opacity: f64,
}

impl Wall {
    pub(super) fn read(r: &Reader, context: Context) -> Option<Self> {
        let joint = r
            .raw("joint")
            .and_then(|_| choice(r, "joint", &[Joint::Sharp, Joint::Bevel, Joint::Round]));
        Some(Self {
            at: r.index,
            common: Common::read(r),
            points: r.req("points")?,
            texture: r.req("texture"),
            color: r.or("color", WHITE),
            closed: r.or("loop", false),
            kind: choice(r, "type", &[WallKind::Building, WallKind::Manual, WallKind::Cave])
                .unwrap_or(WallKind::Manual),
            joint: joint.unwrap_or(Joint::Bevel),
            normalize_uv: r.or("normalize_uv", false),
            shadow: r.or("shadow", true),
            portals: r.list("portals", |r| Portal::read(r, context)),
            opacity: 1.0,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Portal {
    /// Position in the list of the file. Ids may be missing or used twice.
    pub at: usize,
    pub common: Common,
    pub placement: Placement,
    pub direction: Vec2,
    /// Without a texture the portal is only an opening.
    pub texture: Option<TextureRef>,
    pub radius: f64,
    pub point_index: i32,
    /// Nothing if the portal stands free.
    pub wall_id: Option<i32>,
    pub wall_distance: f64,
    pub closed: bool,
    /// Only for the display: what is not placed yet lets the map shine through.
    pub opacity: f64,
}

impl Portal {
    pub(super) fn read(r: &Reader, context: Context) -> Option<Self> {
        let wall_id = if context.format < 3 {
            r.opt::<i32>("wall_id")
        } else {
            r.opt::<Id>("wall_id").map(|id| id.0)
        };
        Some(Self {
            at: r.index,
            common: Common::read(r),
            placement: Placement::read(r)?,
            direction: r.or("direction", Vec2::new(1.0, 0.0)),
            texture: r.opt("texture"),
            radius: r.req("radius")?,
            point_index: r.or("point_index", 0),
            wall_id: wall_id.filter(|id| *id != -1),
            wall_distance: r.or("wall_distance", 0.0),
            closed: r.or("closed", true),
            opacity: 1.0,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Cave {
    pub bitmap: BitGrid,
    pub entrances: Option<BitGrid>,
    pub ground_color: Color,
    pub wall_color: Color,
    pub texture: Option<TextureRef>,
}

impl Cave {
    pub(super) fn read(r: &Reader, context: Context) -> Option<Self> {
        const GREY: Color = Color { a: 255, r: 0x7f, g: 0x7e, b: 0x71 };
        let entrances = r.raw("entrance_bitmap");
        Some(Self {
            bitmap: BitGrid::read(r, "bitmap", context, 4)?,
            entrances: entrances.and_then(|_| BitGrid::read(r, "entrance_bitmap", context, 4)),
            ground_color: r.or("ground_color", GREY),
            wall_color: r.or("wall_color", GREY),
            texture: r.opt("texture"),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TerrainSlot {
    pub texture: Option<TextureRef>,
    /// `true` if the texture has weight somewhere on the map.
    pub used: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Terrain {
    pub enabled: bool,
    pub smooth_blending: bool,
    /// Width of the transition between the strongest textures without smooth blending. A field of
    /// macDraft's own (DEC-039).
    pub transition: f32,
    /// Four or eight slots.
    pub slots: Vec<TerrainSlot>,
    /// Four weights per sample for slots 1 to 4, then the same for slots 5 to 8.
    pub weights: Vec<Vec<u8>>,
}

/// The field of the width of the transition, and its range and usual value (DEC-039).
pub const TRANSITION_KEY: &str = "macdraft_transition";
pub const TRANSITIONS: std::ops::RangeInclusive<f32> = 0.01..=0.5;
pub const TRANSITION: f32 = 0.04;

impl Terrain {
    pub(super) fn read(r: &Reader, context: Context) -> Option<Self> {
        let enabled = r.or("enabled", false);
        let expanded = r.or("expand_slots", false);
        let smooth_blending = r.or("smooth_blending", false);
        let transition = r
            .opt::<f64>(TRANSITION_KEY)
            .map_or(TRANSITION, |t| (t as f32).clamp(*TRANSITIONS.start(), *TRANSITIONS.end()));
        let expected = u64::from(context.width) * u64::from(context.height) * 64;
        let mut slots = Vec::new();
        let mut weights = Vec::new();
        for (group, key) in ["splat", "splat2"].iter().enumerate() {
            let names = (1..=4).map(|i| format!("texture_{}", group * 4 + i));
            if group == 1 && !expanded {
                r.known(&[key]);
                names.for_each(|name| r.known(&[&name]));
                break;
            }
            let textures: Vec<Option<TextureRef>> = names.map(|name| r.opt(&name)).collect();
            let map = r
                .req::<Bytes>(key)
                .map(|b| b.0)
                .filter(|b| check_size(r, key, expected, b.len()).is_some());
            for (channel, texture) in textures.into_iter().enumerate() {
                let used = map.as_ref().is_some_and(|m| m.chunks(4).any(|w| w[channel] != 0));
                slots.push(TerrainSlot { texture, used });
            }
            weights.push(map.unwrap_or_default());
        }
        Some(Self { enabled, smooth_blending, transition, slots, weights })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Water {
    pub disable_border: bool,
    pub root: Option<WaterNode>,
}

/// An area of water or, on every second depth, a hole in it.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterNode {
    pub polygon: Vec<Vec2>,
    pub deep_color: Color,
    pub shallow_color: Color,
    /// In cells.
    pub blend_distance: f64,
    pub children: Vec<WaterNode>,
}

impl Water {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        let default = WaterNode {
            polygon: Vec::new(),
            deep_color: r.or("deep_color", Color { a: 255, r: 0x3a, g: 0xa1, b: 0x9a }),
            shallow_color: r.or("shallow_color", Color { a: 255, r: 0x8b, g: 0xce, b: 0xb0 }),
            blend_distance: r.or("blend_distance", 1.5),
            children: Vec::new(),
        };
        // As in the original, the look next to the tree covers that of every area.
        let covers = r.raw("deep_color").is_some();
        Some(Self {
            disable_border: r.or("disable_border", false),
            root: r.child("tree", |r| Some(WaterNode::read(r, &default, covers, false))),
        })
    }

    /// Number of areas and holes.
    pub fn count(&self) -> usize {
        fn count(node: &WaterNode) -> usize {
            usize::from(!node.polygon.is_empty()) + node.children.iter().map(count).sum::<usize>()
        }
        self.root.as_ref().map_or(0, count)
    }
}

impl WaterNode {
    /// `covers` gives every area the default look; `is_area` tells areas from holes.
    fn read(r: &Reader, default: &WaterNode, covers: bool, is_area: bool) -> Self {
        r.known(&["ref", "join", "end", "is_open"]);
        let mut node = Self {
            polygon: r.opt("polygon").unwrap_or_default(),
            deep_color: r.or("deep_color", default.deep_color),
            shallow_color: r.or("shallow_color", default.shallow_color),
            blend_distance: r.or("blend_distance", default.blend_distance),
            children: r.list("children", |r| Some(Self::read(r, default, covers, !is_area))),
        };
        if covers && is_area {
            node.deep_color = default.deep_color;
            node.shallow_color = default.shallow_color;
            node.blend_distance = default.blend_distance;
        }
        node
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Material {
    pub layer: i32,
    pub bitmap: BitGrid,
    pub texture: Option<TextureRef>,
    pub smooth: bool,
}

impl Material {
    pub(super) fn read_all(r: &Reader, context: Context) -> Vec<Self> {
        let mut materials = Vec::new();
        for key in r.keys() {
            let Ok(layer) = key.parse() else {
                r.issue(key, IssueKind::UnknownField);
                r.known(&[key]);
                continue;
            };
            materials.extend(r.list(key, |r| {
                Some(Self {
                    layer,
                    bitmap: BitGrid::read(r, "bitmap", context, 2)?,
                    texture: r.req("texture"),
                    smooth: r.or("smooth", false),
                })
            }));
        }
        materials.sort_by_key(|m| m.layer);
        materials
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    /// Position in the list of the file. Ids may be missing or used twice.
    pub at: usize,
    pub common: Common,
    pub placement: Placement,
    /// Relative to the position.
    pub edit_points: Vec<Vec2>,
    pub smoothness: f64,
    pub texture: Option<TextureRef>,
    pub width: f64,
    pub layer: i32,
    pub fade_in: bool,
    pub fade_out: bool,
    pub grow: bool,
    pub shrink: bool,
    pub block_light: bool,
    pub closed: bool,
    /// Only for the display: what is not placed yet lets the map shine through.
    pub opacity: f64,
}

impl Path {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        Some(Self {
            at: r.index,
            common: Common::read(r),
            placement: Placement::read(r)?,
            edit_points: r.req("edit_points")?,
            smoothness: r.or("smoothness", 0.0),
            texture: r.req("texture"),
            width: r.req("width")?,
            layer: r.or("layer", 0),
            fade_in: r.or("fade_in", false),
            fade_out: r.or("fade_out", false),
            grow: r.or("grow", false),
            shrink: r.or("shrink", false),
            block_light: r.or("block_light", false),
            closed: r.or("loop", false),
            opacity: 1.0,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    /// Position in the list of the file. Ids may be missing or used twice.
    pub at: usize,
    pub common: Common,
    pub placement: Placement,
    pub mirror: bool,
    pub texture: Option<TextureRef>,
    pub layer: i32,
    pub shadow: bool,
    pub block_light: bool,
    pub custom_color: Option<Color>,
    /// Only for the display: what is not placed yet lets the map shine through.
    pub opacity: f64,
}

impl Object {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        Some(Self {
            at: r.index,
            common: Common::read(r),
            placement: Placement::read(r)?,
            mirror: r.or("mirror", false),
            texture: r.req("texture"),
            layer: r.or("layer", 0),
            shadow: r.or("shadow", true),
            block_light: r.or("block_light", false),
            custom_color: r.opt("custom_color"),
            opacity: 1.0,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Light {
    /// Position in the list of the file. Ids may be missing or used twice.
    pub at: usize,
    pub common: Common,
    pub position: Vec2,
    pub rotation: f64,
    /// Radius in cells.
    pub range: f64,
    pub intensity: f64,
    pub color: Color,
    pub texture: Option<TextureRef>,
    pub shadows: bool,
}

impl Light {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        Some(Self {
            at: r.index,
            common: Common::read(r),
            position: r.req("position")?,
            rotation: r.or("rotation", 0.0),
            range: r.req("range")?,
            intensity: r.or("intensity", 1.0),
            color: r.or("color", WHITE),
            texture: r.req("texture"),
            shadows: r.or("shadows", false),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Roofs {
    pub shade: bool,
    pub shade_contrast: f64,
    /// In degrees.
    pub sun_direction: f64,
    pub roofs: Vec<Roof>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoofKind {
    Gable,
    Hip,
    Dormer,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Roof {
    /// Place in the list of the file.
    pub at: usize,
    pub common: Common,
    pub placement: Placement,
    /// The ridge line.
    pub points: Vec<Vec2>,
    pub texture: Option<TextureRef>,
    /// From the ridge to the eave.
    pub width: f64,
    pub kind: RoofKind,
}

impl Roofs {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        Some(Self {
            shade: r.or("shade", false),
            shade_contrast: r.or("shade_contrast", 0.5),
            sun_direction: r.or("sun_direction", 45.0),
            roofs: r.list("roofs", Roof::read),
        })
    }
}

impl Roof {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        Some(Self {
            at: r.index,
            common: Common::read(r),
            placement: Placement::read(r)?,
            points: r.req("points")?,
            texture: r.req("texture"),
            width: r.req("width")?,
            kind: choice(r, "type", &[RoofKind::Gable, RoofKind::Hip, RoofKind::Dormer])?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoxShape {
    Square,
    Rounded,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextBox {
    pub shape: BoxShape,
    pub border_width: f64,
    pub background: Color,
    pub border: Color,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    /// Position in the list of the file.
    pub at: usize,
    pub common: Common,
    pub text: String,
    pub position: Vec2,
    pub font_name: String,
    pub font_size: f64,
    pub color: Color,
    pub text_box: Option<TextBox>,
}

impl Text {
    pub(super) fn read(r: &Reader) -> Option<Self> {
        let shape = r.raw("box_shape").and_then(|_| {
            choice(r, "box_shape", &[None, Some(BoxShape::Square), Some(BoxShape::Rounded)])
        });
        const BOX: [&str; 3] = ["box_border_width", "box_background_color", "box_border_color"];
        r.known(&BOX);
        let text_box = shape.flatten().map(|shape| TextBox {
            shape,
            border_width: r.or(BOX[0], 0.0),
            background: r.or(BOX[1], WHITE),
            border: r.or(BOX[2], WHITE),
        });
        Some(Self {
            at: r.index,
            common: Common::read(r),
            text: r.req("text")?,
            position: r.req("position")?,
            font_name: r.or("font_name", String::new()),
            font_size: r.or("font_size", 32.0),
            color: r.or("font_color", WHITE),
            text_box,
        })
    }
}
