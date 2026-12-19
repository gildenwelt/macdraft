//! Texts (REQ-028).

use std::sync::Arc;

use macdraft_core::edit::{
    usual_box, Edit, Editor, Motion, NewText, Property, TextStyle, FONT_SIZES, USUAL_FONT,
};
use macdraft_core::map::{BoxShape, List, MapFile, Place, Text, TextBox};
use macdraft_core::pick;
use macdraft_core::scene::{Assets, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures as fixtures;
use proptest::prelude::*;

/// Every character is half as wide as the font is large.
struct Letters;

impl Assets for Letters {
    fn size(&self, _: &TextureRef) -> Option<(u32, u32)> {
        None
    }

    fn outlines(&self, _: &TextureRef) -> Arc<Vec<Vec<Vec2>>> {
        Arc::default()
    }

    fn text(&self, _: &str, text: &str) -> TextShape {
        let width = text.chars().count() as f64 * 0.5;
        TextShape { width, space: 0.25, ascent: 0.75, descent: 0.25, ..TextShape::default() }
    }
}

fn read() -> MapFile {
    MapFile::from_bytes(fixtures::empty_map().to_string().as_bytes()).unwrap()
}

fn editor(map: &MapFile) -> Editor<'_> {
    Editor::new(map, 0).unwrap()
}

/// Applies the edit, checks that the map reads the same from its text without problems, and that
/// taking it back gives the same bytes.
fn apply(map: &mut MapFile, edit: &Edit) {
    let before = map.to_text();
    assert!(map.apply(edit));
    let checked = map.to_checked_text().unwrap();
    let again = MapFile::from_bytes(checked.as_bytes()).unwrap();
    assert!(again.issues.is_empty(), "{:?}", again.issues);
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

fn text(map: &MapFile, at: usize) -> &Text {
    map.world.levels[0].texts.iter().find(|text| text.at == at).unwrap()
}

fn new_text(content: &str, x: f64, y: f64) -> NewText {
    NewText { content: content.into(), position: Vec2::new(x, y), style: TextStyle::default() }
}

const FIRST: Place = Place { list: List::Texts, at: 0 };

#[test]
fn a_text_is_written_as_the_original_writes_it() {
    let mut map = read();
    let (edit, places) = editor(&map).insert_text(&new_text("Tavern\nof the Fox", 100.0, 50.0));
    assert_eq!(places, vec![FIRST]);
    apply(&mut map, &edit);
    let written = map.to_text();
    let keys = ["text", "position", "font_name", "font_size", "font_color", "box_shape", "node_id"];
    let places: Vec<usize> =
        keys.iter().map(|key| written.find(&format!("\"{key}\"")).unwrap()).collect();
    assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "in the order of the original");
    assert!(written.contains("\"font_size\": 32,") && written.contains("\"box_shape\": 0"));
    let placed = text(&map, 0);
    assert_eq!(placed.text, "Tavern of the Fox", "a single line");
    assert_eq!((placed.font_name.as_str(), placed.position), (USUAL_FONT, Vec2::new(100.0, 50.0)));
    assert_eq!(placed.color, Color { a: 255, r: 0, g: 0, b: 0 });

    let editor_ = editor(&map);
    assert!(editor_.insert_text(&new_text("  ", 0.0, 0.0)).0.is_empty(), "nothing to write");
}

#[test]
fn a_text_is_moved_and_changed() {
    let mut map = read();
    let (edit, _) = editor(&map).insert_text(&new_text("Well", 100.0, 50.0));
    apply(&mut map, &edit);
    let motion = Motion {
        center: Vec2::new(100.0, 50.0),
        shift: Vec2::new(10.0, 20.0),
        angle: 1.0,
        factor: 3.0,
    };
    let edit = editor(&map).transform(&[FIRST], &motion);
    apply(&mut map, &edit);
    let moved = text(&map, 0);
    assert_eq!(
        (moved.position, moved.font_size),
        (Vec2::new(110.0, 70.0), 32.0),
        "never turned or scaled"
    );
    let edit = editor(&map).mirror(&[FIRST], 0.0);
    assert!(edit.is_empty());

    let changes = [
        Property::Content("Old Well".into()),
        Property::Font("Courier".into()),
        Property::FontSize(1000),
        Property::TextBox(Some(TextBox {
            shape: BoxShape::Rounded,
            border_width: 99.0,
            ..usual_box()
        })),
    ];
    for change in changes {
        let edit = editor(&map).set(&[FIRST], &change);
        assert!(!edit.is_empty(), "{change:?}");
        apply(&mut map, &edit);
    }
    let edit = editor(&map).set(&[FIRST], &Property::Content("\n".into()));
    assert!(edit.is_empty(), "never empty");
    let red = Color { a: 255, r: 255, g: 0, b: 0 };
    let edit = editor(&map).set_color(&[FIRST], red);
    apply(&mut map, &edit);
    let changed = text(&map, 0);
    assert_eq!((changed.text.as_str(), changed.font_name.as_str()), ("Old Well", "Courier"));
    assert_eq!((changed.font_size, changed.color), (f64::from(*FONT_SIZES.end()), red));
    let text_box = changed.text_box.clone().unwrap();
    assert_eq!((text_box.shape, text_box.border_width), (BoxShape::Rounded, 16.0));
    let written = map.to_text();
    let order =
        ["box_shape", "box_border_width", "box_background_color", "box_border_color", "node_id"];
    let places: Vec<usize> =
        order.iter().map(|key| written.find(&format!("\"{key}\"")).unwrap()).collect();
    assert!(places.windows(2).all(|pair| pair[0] < pair[1]));

    let edit = editor(&map).set(&[FIRST], &Property::TextBox(None));
    apply(&mut map, &edit);
    assert!(!map.to_text().contains("box_border_width"));
    assert!(text(&map, 0).text_box.is_none());

    let (edit, copies) = editor(&map).duplicate(&[FIRST], Vec2::new(0.0, 64.0));
    apply(&mut map, &edit);
    assert_eq!(copies, vec![Place { list: List::Texts, at: 1 }]);
    assert_eq!(text(&map, 1).position, Vec2::new(110.0, 134.0));
    let edit = editor(&map).delete(&[FIRST]);
    apply(&mut map, &edit);
    assert_eq!(map.world.levels[0].texts.len(), 1);
}

#[test]
fn texts_are_chosen_in_their_field() {
    let mut map = read();
    let (edit, _) = editor(&map).insert_text(&new_text("Inn", 100.0, 100.0));
    apply(&mut map, &edit);
    let level = &map.world.levels[0];
    // Size 32 is 128 map units: three letters and a space are 224 wide.
    assert_eq!(pick::at(level, &Letters, Vec2::new(320.0, 220.0), 2.0), Some(FIRST));
    assert_eq!(pick::at(level, &Letters, Vec2::new(330.0, 220.0), 2.0), None);
    assert_eq!(pick::at(level, &Letters, Vec2::new(150.0, 235.0), 2.0), None);
    let around = pick::within(level, &Letters, Vec2::new(90.0, 90.0), Vec2::new(330.0, 235.0));
    assert_eq!(around, vec![FIRST]);
}

proptest! {
    #[test]
    fn texts_stay_readable(
        steps in prop::collection::vec(
            (0u8..5, any::<String>(), -1e7..1e7f64, -1e7..1e7f64, -100i32..1000), 1..12)
    ) {
        let mut map = read();
        for (kind, content, x, y, size) in steps {
            let editor = editor(&map);
            let places: Vec<Place> =
                map.world.levels[0].texts.iter().map(|t| Place { list: List::Texts, at: t.at }).collect();
            let style = TextStyle { size, text_box: (size % 2 == 0).then(usual_box), ..TextStyle::default() };
            let edit = match kind {
                0 => editor.insert_text(&NewText { content, position: Vec2::new(x, y), style }).0,
                1 => editor.transform(&places, &Motion::shift(Vec2::new(x, y))),
                2 => editor.set(&places, &Property::Content(content)),
                3 => editor.set(&places, &Property::FontSize(size)),
                _ => editor.set(&places, &Property::TextBox(style.text_box)),
            };
            if !edit.is_empty() {
                apply(&mut map, &edit);
            }
        }
    }
}
