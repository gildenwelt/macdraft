//! Tags and tag sets of the packs and of the user (REQ-039).

use std::collections::BTreeSet;
use std::fs;

use macdraft_core::library::Library;
use macdraft_core::tags::{TagBook, TagError, MAX_TAG_BYTES};
use macdraft_fixtures as fixtures;
use proptest::prelude::*;
use serde_json::json;

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn the_packs_give_one_book() {
    let folder = tempfile::tempdir().unwrap();
    let tags = |tag: &str, set: &str| {
        json!({"tags": {tag: ["textures/objects/a.png"]}, "sets": {set: [tag]}}).to_string()
    };
    for (id, tag, set) in [("One", "Trees", "Forest"), ("Two", "Trees", "Woods")] {
        let text = tags(tag, set);
        let files: [(&str, &[u8]); 2] =
            [("textures/objects/a.png", b""), ("data/default.dungeondraft_tags", text.as_bytes())];
        fs::write(
            folder.path().join(format!("{id}.dungeondraft_pack")),
            fixtures::pack(id, "1", &files),
        )
        .unwrap();
    }
    let book = TagBook::of_packs(&Library::scan(&[folder.path()]));
    let trees =
        set(&["res://packs/One/textures/objects/a.png", "res://packs/Two/textures/objects/a.png"]);
    assert_eq!(book.tags["Trees"], trees);
    assert_eq!(book.sets.keys().collect::<Vec<_>>(), ["Forest", "Woods"]);
    assert_eq!(book.files(Some("Forest"), &[]), trees);
    assert_eq!(book.files(Some("None"), &["Unknown".into()]), BTreeSet::new());
}

#[test]
fn a_book_is_written_and_read_again() {
    let mut book = TagBook::default();
    assert!(book.add_tag("Trees") && book.add_tag("Rocks"));
    assert!(!book.add_tag("Trees") && !book.add_tag(" x") && !book.add_tag(""));
    assert!(book.set_tagged("Trees", "res://packs/A/textures/objects/oak.png", true));
    assert!(!book.set_tagged("Trees", "res://packs/A/textures/objects/oak.png", true));
    assert!(!book.set_tagged("Unknown", "x", true));
    assert!(book.add_set("Outside") && book.set_in_set("Outside", "Trees", true));
    assert!(!book.set_in_set("Outside", "Unknown", true), "only known tags");
    assert!(book.set_in_set("Outside", "Rocks", true));
    let text = book.to_text();
    assert!(text.starts_with("{\n\t\"tags\""), "{text}");
    let (again, problems) = TagBook::read(text.as_bytes()).unwrap();
    assert_eq!((again, problems.len()), (book.clone(), 0));

    // A tag that is taken away leaves its sets as well.
    assert!(book.remove_tag("Rocks"));
    assert_eq!(book.sets["Outside"], set(&["Trees"]));
    assert!(book.remove_set("Outside") && !book.remove_set("Outside"));
}

#[test]
fn files_from_anywhere_are_read_with_care() {
    let read = |text: &str| TagBook::read(text.as_bytes());
    assert!(matches!(read("[]"), Err(TagError::NoTags)));
    assert!(matches!(read("{\"sets\": {}}"), Err(TagError::NoTags)));
    assert!(matches!(read("{"), Err(TagError::Json(_))));
    assert!(matches!(read(&" ".repeat(MAX_TAG_BYTES + 1)), Err(TagError::TooLarge)));
    let many = json!({"tags": {"a": vec!["x"; 100_001]}}).to_string();
    assert!(matches!(read(&many), Err(TagError::TooMany)));

    // Commas before brackets, as some packs have them, and wrong entries.
    let text = "\u{feff}{\"tags\": {\"A\": [\"x\", 5,], \"B\": 3, \" \": [],}, \"sets\": {\"S\": [\"A\"],}, \"more\": 1,}";
    let (book, problems) = read(text).unwrap();
    assert_eq!(book.tags.keys().collect::<Vec<_>>(), ["A"]);
    assert_eq!(book.tags["A"], set(&["x"]));
    assert_eq!(book.sets["S"], set(&["A"]));
    assert_eq!(problems.len(), 4, "{problems:?}");
}

proptest! {
    #[test]
    fn any_text_is_read_without_panic(text in ".{0,200}") {
        _ = TagBook::read(text.as_bytes());
    }
}
