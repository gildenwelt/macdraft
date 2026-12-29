//! Texts (REQ-028).

use std::ops::RangeInclusive;

use serde_json::{Map, Value};

use super::{limited, set, vector, Counter, Edit, Editor, Motion, Places};
use crate::map::{BoxShape, List, Place, Text, TextBox};
use crate::variant::{Color, Vec2};

/// As the original offers them, in whole numbers.
pub const FONT_SIZES: RangeInclusive<i32> = 8..=256;
pub const BORDER_WIDTHS: RangeInclusive<i32> = 0..=16;
/// The font the original starts with.
pub const USUAL_FONT: &str = "Libre Baskerville";
/// Longest text in characters, as far as it is drawn.
const MAX_LENGTH: usize = 4096;
const BOX_KEYS: [&str; 3] = ["box_border_width", "box_background_color", "box_border_color"];

/// What a text looks like.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    pub font: String,
    pub size: i32,
    pub color: Color,
    pub text_box: Option<TextBox>,
}

impl Default for TextStyle {
    /// What the text tool of the original starts with.
    fn default() -> Self {
        Self { font: USUAL_FONT.to_owned(), size: 32, color: BLACK, text_box: None }
    }
}

const BLACK: Color = Color { a: 255, r: 0, g: 0, b: 0 };
const WHITE: Color = Color { a: 255, r: 255, g: 255, b: 255 };

/// The box the original offers first when it is switched on.
pub fn usual_box() -> TextBox {
    TextBox { shape: BoxShape::Square, border_width: 4.0, background: WHITE, border: BLACK }
}

/// A text that does not exist yet.
#[derive(Debug, Clone, PartialEq)]
pub struct NewText {
    pub content: String,
    /// Upper left corner.
    pub position: Vec2,
    pub style: TextStyle,
}

/// A single line, as long as it can be drawn. Nothing if nothing is left.
pub fn content(text: &str) -> Option<String> {
    let line: String =
        text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_LENGTH).collect();
    (!line.trim().is_empty()).then_some(line)
}

fn size(size: i32) -> Value {
    size.clamp(*FONT_SIZES.start(), *FONT_SIZES.end()).into()
}

fn border_width(width: f64) -> Value {
    let width = if width.is_finite() { width.round() as i32 } else { 0 };
    width.clamp(*BORDER_WIDTHS.start(), *BORDER_WIDTHS.end()).into()
}

fn shape_number(text_box: Option<&TextBox>) -> i32 {
    match text_box.map(|b| b.shape) {
        None => 0,
        Some(BoxShape::Square) => 1,
        Some(BoxShape::Rounded) => 2,
    }
}

fn index_of(fields: &Map<String, Value>, key: &str) -> Option<usize> {
    fields.keys().position(|known| known == key)
}

/// Writes the box after `box_shape`, or takes it away.
pub(super) fn set_box(fields: &mut Map<String, Value>, text_box: Option<&TextBox>) {
    let shape = Value::from(shape_number(text_box));
    match index_of(fields, "box_shape") {
        Some(_) => _ = fields.insert("box_shape".into(), shape),
        None => {
            let at = index_of(fields, "node_id").unwrap_or(fields.len());
            fields.shift_insert(at, "box_shape".into(), shape);
        }
    }
    for key in BOX_KEYS {
        fields.shift_remove(key);
    }
    if let Some(text_box) = text_box {
        let at = index_of(fields, "box_shape").map_or(fields.len(), |at| at + 1);
        let values = [
            border_width(text_box.border_width),
            text_box.background.to_text().into(),
            text_box.border.to_text().into(),
        ];
        for (offset, (key, value)) in BOX_KEYS.into_iter().zip(values).enumerate() {
            fields.shift_insert(at + offset, key.into(), value);
        }
    }
}

/// Texts are only moved, never turned or scaled.
pub(super) fn set_moved(fields: &mut Map<String, Value>, text: &Text, motion: &Motion) {
    let moved = text.moved(motion);
    set(fields, "position", vector(text.position), vector(moved.position));
}

pub(super) fn set_size(fields: &mut Map<String, Value>, new: i32) {
    let after = size(new);
    // Sizes of the same number may be written as 32.0 by others.
    if fields.get("font_size").and_then(Value::as_f64) != after.as_f64() {
        fields.insert("font_size".into(), after);
    }
}

impl Text {
    /// Its upper left corner follows the motion.
    pub fn moved(&self, motion: &Motion) -> Text {
        let position = limited(motion.point(self.position)).filter(|_| motion.angle.is_finite());
        Text { position: position.unwrap_or(self.position), ..self.clone() }
    }
}

impl Editor<'_> {
    /// Adds a text after all others. Returns its place.
    pub fn insert_text(&self, text: &NewText) -> (Edit, Places) {
        let nothing = (Edit::default(), Vec::new());
        let (Some(line), Some(position)) = (content(&text.content), limited(text.position)) else {
            return nothing;
        };
        let mut ids = Counter::new(self.map, "next_node_id", "node_id");
        let Some(id) = ids.next() else { return nothing };
        let style = &text.style;
        let mut fields = Map::new();
        let mut put = |key: &str, value: Value| _ = fields.insert(key.to_owned(), value);
        // In the order of the original.
        put("text", line.into());
        put("position", vector(position));
        put("font_name", style.font.clone().into());
        put("font_size", size(style.size));
        put("font_color", style.color.to_text().into());
        put("node_id", id);
        set_box(&mut fields, style.text_box.as_ref());
        let place = Place::new(List::Texts, self.list(List::Texts).len());
        let mut changes = vec![self.insertion(place, Value::Object(fields))];
        changes.extend(ids.change());
        (Edit { changes }, vec![place])
    }
}
