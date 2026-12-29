//! Writing texts directly on the map (REQ-028). The window shows a field for typing; the map
//! changes when the text is finished.

use macdraft_core::edit::{NewText, Property};
use macdraft_core::map::{List, Place, Text};
use macdraft_core::pick;
use macdraft_core::variant::Vec2;
use macdraft_render::{FontFace, Fonts};

use crate::session::Session;
use crate::workspace::lock;

/// Map units per unit of font sizes.
const SCALE: f64 = 4.0;

/// A text that is being typed: a new one at a position, or one of the map.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Writing {
    pub place: Option<Place>,
    pub position: Vec2,
}

/// Where the window shows the field for typing, in its pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct TextField {
    /// Upper left corner.
    pub at: Vec2,
    /// Height of the font.
    pub size: f64,
    pub content: String,
    pub font: String,
}

impl Session {
    /// Opens the field for a text at a point of the window: for the text there, or with `create`
    /// for a new one. Nothing if there is nothing to type.
    pub fn open_text(&self, at: Vec2, create: bool) -> Option<TextField> {
        let (hit, position) = self.find_text(at)?;
        let scale = lock(&self.shared.state).view.scale();
        let style = self.brush().text;
        let (writing, size, content, font) = match hit {
            Some(text) => {
                let writing = Writing {
                    place: Some(Place::new(List::Texts, text.at)),
                    position: text.position,
                };
                (writing, text.font_size, text.text.clone(), text.font_name.clone())
            }
            None if create => {
                // A new text stands for itself.
                self.shared.choose(Vec::new());
                let writing = Writing { place: None, position };
                (writing, f64::from(style.size), String::new(), style.font)
            }
            None => return None,
        };
        let field = TextField {
            at: (writing.position - self.origin()) * scale,
            size: size * SCALE * scale,
            content,
            font,
        };
        self.shared.change(|state| state.editing.writing = Some(writing));
        self.shared.prepare_again();
        Some(field)
    }

    /// Whether a text that can be changed is at a point of the window.
    pub fn text_at(&self, at: Vec2) -> bool {
        self.find_text(at).is_some_and(|(hit, _)| hit.is_some())
    }

    /// The topmost text at a point of the window that is not locked, and the map position of the
    /// point. Nothing while the level or its images are not known.
    fn find_text(&self, at: Vec2) -> Option<(Option<Text>, Vec2)> {
        let map = self.shared.map();
        let (images, level, position) = {
            let state = lock(&self.shared.state);
            let images = state.images.as_ref().map(|(_, images)| images.clone());
            (images, state.status.level, state.view.map_position(at))
        };
        let level = map.world.levels.iter().find(|known| Some(known.index) == level)?;
        let images = images?;
        let hit = level.texts.iter().rev().filter(|text| !text.common.locked).find(|text| {
            let [low, _, high, _] = pick::text_corners(text, &*images);
            (low.x..=high.x).contains(&position.x) && (low.y..=high.y).contains(&position.y)
        });
        Some((hit.cloned(), position))
    }

    fn origin(&self) -> Vec2 {
        lock(&self.shared.state).view.origin()
    }

    /// Whether a field for typing is open.
    pub fn is_writing(&self) -> bool {
        lock(&self.shared.state).editing.writing.is_some()
    }

    /// Puts the typed line into the map and closes the field. Returns whether the map has changed.
    pub fn finish_text(&self, content: &str) -> bool {
        let Some(writing) = self.close_text() else { return false };
        let map = self.shared.map();
        let level = lock(&self.shared.state).status.level;
        let Some(editor) = level.and_then(|level| macdraft_core::edit::Editor::new(&map, level))
        else {
            return false;
        };
        let (edit, after) = match writing.place {
            Some(place) => {
                (editor.set(&[place], &Property::Content(content.to_owned())), vec![place])
            }
            None => {
                let style = self.brush().text;
                let text =
                    NewText { content: content.to_owned(), position: writing.position, style };
                editor.insert_text(&text)
            }
        };
        self.shared.perform(edit, after)
    }

    /// Closes the field without changing the map.
    pub fn cancel_text(&self) {
        self.close_text();
    }

    fn close_text(&self) -> Option<Writing> {
        let writing = lock(&self.shared.state).editing.writing.take();
        if writing.is_some() {
            self.shared.change(|_| ());
            self.shared.prepare_again();
        }
        writing
    }

    /// Names of the fonts of the map, and the installed fonts by family and style.
    pub fn font_names(&self) -> (Vec<String>, Vec<FontFace>) {
        let map = self.shared.map();
        let mut of_map: Vec<String> = Vec::new();
        let texts = map.world.levels.iter().flat_map(|level| &level.texts);
        for name in texts.map(|text: &Text| &text.font_name) {
            if !name.is_empty() && !of_map.contains(name) {
                of_map.push(name.clone());
            }
        }
        of_map.sort_by_key(|name| name.to_lowercase());
        let installed = Fonts::system().faces();
        (of_map, installed)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use macdraft_core::map::{List, MapFile, Place};
    use macdraft_core::variant::Vec2;

    use super::Writing;
    use crate::editing::Editing;

    #[test]
    fn the_text_being_typed_is_not_shown_twice() {
        let mut document = macdraft_fixtures::empty_map();
        document["world"]["levels"]["0"]["texts"] = serde_json::json!([{
            "text": "Inn", "position": "Vector2( 10, 10 )", "font_name": "", "font_size": 32,
            "font_color": "ff000000", "box_shape": 0, "node_id": "1"
        }]);
        let map = Arc::new(MapFile::from_bytes(document.to_string().as_bytes()).unwrap());
        let mut editing = Editing::default();
        assert_eq!(editing.preview(map.clone(), Some(0)).world.levels[0].texts.len(), 1);
        let place = Some(Place::new(List::Texts, 0));
        editing.writing = Some(Writing { place, position: Vec2::new(10.0, 10.0) });
        assert!(editing.preview(map.clone(), Some(0)).world.levels[0].texts.is_empty());
        editing.writing = Some(Writing { place: None, position: Vec2::default() });
        assert_eq!(editing.preview(map, Some(0)).world.levels[0].texts.len(), 1);
    }
}
