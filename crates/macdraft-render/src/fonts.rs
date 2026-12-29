//! Outlines of texts in the fonts of the system (DEC-023).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use fontdb::{Database, Family, Query, ID};
use macdraft_core::scene::TextShape;
use macdraft_core::variant::Vec2;
use ttf_parser::{name_id, Face, GlyphId, OutlineBuilder};

/// Stand for missing fonts, the first one present is taken. Most texts use a book typeface.
const REPLACEMENTS: [Family; 6] = [
    Family::Name("Libre Baskerville"),
    Family::Name("Baskerville"),
    Family::Name("Georgia"),
    Family::Name("Times New Roman"),
    Family::Serif,
    Family::SansSerif,
];
/// Asked for single characters that a font lacks.
const SUPPLEMENTS: [&str; 4] =
    ["Arial Unicode MS", "Apple Symbols", "Helvetica Neue", "DejaVu Sans"];
/// Lines per curve.
const CURVE_STEPS: u32 = 8;

/// One installed font, named in English as maps name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFace {
    pub family: String,
    pub style: String,
    /// The family, followed by the style unless that is "Regular".
    pub name: String,
    /// The name by which the system knows it.
    pub post_script: String,
}

pub struct Fonts {
    database: Database,
    /// The name consists of family and style, without the style "Regular".
    names: HashMap<String, ID>,
    /// In this order.
    replacements: Vec<ID>,
}

impl Fonts {
    /// The fonts that are installed. They are searched only once.
    pub fn system() -> Arc<Self> {
        static SYSTEM: OnceLock<Arc<Fonts>> = OnceLock::new();
        let load = || {
            let mut database = Database::new();
            database.load_system_fonts();
            Arc::new(Self::new(database))
        };
        SYSTEM.get_or_init(load).clone()
    }

    /// Only the given font files.
    pub fn from_files(files: Vec<Vec<u8>>) -> Self {
        let mut database = Database::new();
        files.into_iter().for_each(|file| database.load_font_data(file));
        Self::new(database)
    }

    fn new(database: Database) -> Self {
        let mut names = HashMap::new();
        for face in database.faces() {
            let found = database.with_face_data(face.id, |data, index| {
                Face::parse(data, index).map(|face| full_names(&face)).unwrap_or_default()
            });
            for name in found.unwrap_or_default() {
                names.entry(name).or_insert(face.id);
            }
        }
        let find =
            |family: Family| database.query(&Query { families: &[family], ..Query::default() });
        let mut replacements: Vec<ID> = REPLACEMENTS.into_iter().filter_map(find).take(1).collect();
        if replacements.is_empty() {
            // A plain one, if there is any.
            let oddness = |face: &&fontdb::FaceInfo| {
                let is_plain = face.style == fontdb::Style::Normal;
                (face.monospaced, !is_plain, face.weight.0.abs_diff(400))
            };
            replacements.extend(database.faces().min_by_key(oddness).map(|face| face.id));
        }
        let supplements = SUPPLEMENTS.into_iter().map(Family::Name).chain([Family::SansSerif]);
        replacements.extend(supplements.filter_map(find));
        Self { database, names, replacements }
    }

    /// Every font once, by family and style.
    pub fn faces(&self) -> Vec<FontFace> {
        let mut faces: Vec<FontFace> = self
            .database
            .faces()
            .filter_map(|info| {
                let found = self.database.with_face_data(info.id, |data, index| {
                    let face = Face::parse(data, index).ok()?;
                    let family = english(&face, name_id::TYPOGRAPHIC_FAMILY)
                        .or_else(|| english(&face, name_id::FAMILY))?;
                    let style = english(&face, name_id::TYPOGRAPHIC_SUBFAMILY)
                        .or_else(|| english(&face, name_id::SUBFAMILY))
                        .unwrap_or_else(|| "Regular".to_owned());
                    let name = if style == "Regular" {
                        family.clone()
                    } else {
                        format!("{family} {style}")
                    };
                    let post_script = info.post_script_name.clone();
                    Some(FontFace { family, style, name, post_script })
                });
                found.flatten()
            })
            .collect();
        faces.sort_by_key(|face| {
            (face.family.to_lowercase(), face.style != "Regular", face.style.clone())
        });
        faces.dedup_by(|a, b| a.name == b.name);
        faces
    }

    /// Names of all fonts, as maps name them, sorted.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.names.keys().cloned().collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    pub fn shape(&self, font: &str, text: &str) -> TextShape {
        let wanted = self.names.get(font).copied();
        let mut shape = TextShape { is_replaced: wanted.is_none(), ..TextShape::default() };
        let mut rest: Vec<(usize, char)> = text.chars().enumerate().collect();
        // Characters come from the first font that has them, their places only from the first one.
        let count = rest.len();
        let mut glyphs: Vec<Option<(f64, Vec<Vec<Vec2>>)>> = vec![None; count];
        let mut is_first = true;
        for id in wanted.into_iter().chain(self.replacements.iter().copied()) {
            if rest.is_empty() && !is_first {
                break;
            }
            self.database.with_face_data(id, |data, index| {
                let Ok(face) = Face::parse(data, index) else { return };
                let unit = 1.0 / f64::from(face.units_per_em().max(1));
                if is_first {
                    shape.ascent = f64::from(face.ascender()) * unit;
                    shape.descent = -f64::from(face.descender()) * unit;
                    let space = face.glyph_index(' ').and_then(|g| face.glyph_hor_advance(g));
                    shape.space = f64::from(space.unwrap_or(0)) * unit;
                    is_first = false;
                }
                let mut previous: Option<(usize, GlyphId)> = None;
                rest.retain(|&(at, character)| {
                    let Some(glyph) = face.glyph_index(character) else { return true };
                    let mut pen = Pen { unit, outlines: Vec::new() };
                    _ = face.outline_glyph(glyph, &mut pen);
                    if pen.outlines.is_empty() && !is_blank(character) {
                        return true;
                    }
                    let advance = f64::from(face.glyph_hor_advance(glyph).unwrap_or(0)) * unit;
                    if let Some((_, left)) = previous.filter(|(last, _)| last + 1 == at) {
                        if let Some((advance, _)) = &mut glyphs[at - 1] {
                            *advance += kerning(&face, left, glyph) * unit;
                        }
                    }
                    previous = Some((at, glyph));
                    glyphs[at] = Some((advance, pen.outlines));
                    false
                });
            });
        }
        shape.unknown = rest.iter().filter(|(_, character)| !is_blank(*character)).count();
        for (advance, mut outlines) in glyphs.into_iter().flatten() {
            let offset = Vec2::new(shape.width, 0.0);
            outlines.iter_mut().flatten().for_each(|point| *point = *point + offset);
            shape.width += advance;
            shape.outlines.extend((!outlines.is_empty()).then_some(outlines));
        }
        shape
    }
}

fn is_blank(character: char) -> bool {
    character.is_whitespace() || character.is_control()
}

/// Family and style, in both notations that fonts may have.
fn full_names(face: &Face) -> Vec<String> {
    let all = |id| {
        let names = face.names().into_iter().filter(move |name| name.name_id == id);
        names.filter_map(|name| name.to_string())
    };
    let pairs = [
        (name_id::TYPOGRAPHIC_FAMILY, name_id::TYPOGRAPHIC_SUBFAMILY),
        (name_id::FAMILY, name_id::SUBFAMILY),
    ];
    let names = pairs.into_iter().flat_map(|(family, style)| {
        let styles: Vec<String> = all(style).collect();
        all(family).flat_map(move |family| {
            let name = |style: &String| match style.as_str() {
                "Regular" => family.clone(),
                style => format!("{family} {style}"),
            };
            let mut names: Vec<String> = styles.iter().map(name).collect();
            if names.is_empty() {
                names.push(family);
            }
            names
        })
    });
    names.collect()
}

/// The name in American English, or else the first one that can be read.
fn english(face: &Face, id: u16) -> Option<String> {
    let names: Vec<_> = face.names().into_iter().filter(|name| name.name_id == id).collect();
    let is_english = |name: &&ttf_parser::name::Name| {
        name.language() == ttf_parser::Language::English_UnitedStates
    };
    let english = names.iter().filter(is_english).find_map(|name| name.to_string());
    english.or_else(|| names.iter().find_map(|name| name.to_string()))
}

fn kerning(face: &Face, left: GlyphId, right: GlyphId) -> f64 {
    let tables = face.tables().kern.iter().flat_map(|kern| kern.subtables);
    let tables = tables.filter(|t| t.horizontal && !t.variable && !t.has_cross_stream);
    tables.filter_map(|table| table.glyphs_kerning(left, right)).map(f64::from).sum()
}

/// Collects lines. Curves are divided into some.
struct Pen {
    unit: f64,
    outlines: Vec<Vec<Vec2>>,
}

impl Pen {
    fn point(&self, x: f32, y: f32) -> Vec2 {
        Vec2::new(f64::from(x) * self.unit, -f64::from(y) * self.unit)
    }

    fn curve(&mut self, at: impl Fn(Vec2, f64) -> Vec2) {
        let Some(outline) = self.outlines.last_mut() else { return };
        let Some(start) = outline.last().copied() else { return };
        let steps = 1..=CURVE_STEPS;
        outline.extend(steps.map(|i| at(start, f64::from(i) / f64::from(CURVE_STEPS))));
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let point = self.point(x, y);
        self.outlines.push(vec![point]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let point = self.point(x, y);
        self.outlines.last_mut().into_iter().for_each(|outline| outline.push(point));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (b, c) = (self.point(x1, y1), self.point(x, y));
        self.curve(|a, t| a.lerp(b, t).lerp(b.lerp(c, t), t));
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (b, c, d) = (self.point(x1, y1), self.point(x2, y2), self.point(x, y));
        self.curve(|a, t| {
            let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
            ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
        });
    }

    fn close(&mut self) {}
}
