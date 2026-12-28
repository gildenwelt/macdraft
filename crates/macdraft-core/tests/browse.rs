//! Finding objects in packs (REQ-020).

use std::fs;
use std::sync::Arc;

use macdraft_core::browse::{self, Query};
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::pack::Category;
use macdraft_core::replace::Choices;
use macdraft_core::tags::TagBook;
use macdraft_core::texture::TextureRef;
use macdraft_fixtures as fixtures;

/// Two versions of one pack with tags, and another one without.
fn library() -> (tempfile::TempDir, Library) {
    let folder = tempfile::tempdir().unwrap();
    let write = |name: &str, bytes| fs::write(folder.path().join(name), bytes).unwrap();
    let tags = br#"{"tags": {
        "Trees, big": ["textures/objects/Oak.png", "textures/objects/gone.png",],
        "Colorable": ["textures/objects/pine \",].png", "textures/walls/a.png"],
        "Empty \\\\": [],
    }, "sets": {},}"#;
    let old: [(&str, &[u8]); 3] = [
        ("textures/objects/Oak.png", b""),
        ("textures/objects/pine \",].png", b""),
        ("data/default.dungeondraft_tags", tags),
    ];
    let mut new = old.to_vec();
    new.extend([
        ("textures/objects/new/colorable/oak 2.png", b"".as_slice()),
        ("textures/walls/a.png", b""),
    ]);
    write("a1.dungeondraft_pack", fixtures::pack("Wood", "1", &old));
    write("a2.dungeondraft_pack", fixtures::pack("Wood", "2", &new));
    let stones: [(&str, &[u8]); 1] = [("textures/objects/rock.png", b"")];
    write("b.dungeondraft_pack", fixtures::pack("Stones", "1", &stones));
    let library = Library::scan(&[folder.path()]);
    (folder, library)
}

fn names(choices: &Choices) -> Vec<&str> {
    choices.textures.iter().map(|c| c.texture.path().rsplit('/').next().unwrap()).collect()
}

fn object(pack: &str, name: &str) -> TextureRef {
    TextureRef::new(format!("res://packs/{pack}/textures/objects/{name}"))
}

#[test]
fn objects_are_found_by_every_property() {
    let (_folder, library) = library();
    for pack in library.packs() {
        assert!(pack.problems.is_empty(), "{:?}", pack.problems);
    }
    let find = |query: Query| browse::textures(&library, Category::Objects, &query);
    let all = find(Query::default());
    assert_eq!(names(&all), ["rock.png", "Oak.png", "pine \",].png", "oak 2.png"]);
    assert_eq!(all.packs.len(), 2);
    let search = |search: &str| find(Query { search: search.into(), ..Query::default() });
    assert_eq!(names(&search("OAK")), ["Oak.png", "oak 2.png"]);
    assert_eq!(names(&search("pack oak new")), ["oak 2.png"]);
    let pack = find(Query { pack: Some("Stones".into()), ..Query::default() });
    assert_eq!((names(&pack), pack.packs.len()), (vec!["rock.png"], 2));
    let book = TagBook::of_packs(&library);
    let tagged = |tags: &[&str]| {
        let tags: Vec<String> = tags.iter().map(|tag| (*tag).to_owned()).collect();
        Some(Arc::new(book.files(None, &tags)))
    };
    let tag = |tag: &str| find(Query { tagged: tagged(&[tag]), ..Query::default() });
    assert_eq!(names(&tag("Trees, big")), ["Oak.png"]);
    assert_eq!(names(&tag("Colorable")), ["pine \",].png"], "walls are no objects");
    assert!(names(&tag("Unknown")).is_empty());
    let both = find(Query { tagged: tagged(&["Trees, big", "Colorable"]), ..Query::default() });
    assert_eq!(names(&both), ["Oak.png", "pine \",].png"], "one of the tags is enough");

    let only =
        vec![object("Stones", "rock.png"), object("Lost", "x.png"), object("Wood", "Oak.png")];
    let list = |search: &str, tag: Option<&str>| {
        let search = search.to_owned();
        let tagged = tag.and_then(|tag| tagged(&[tag]));
        find(Query { search, tagged, only: Some(only.clone()), pack: None })
    };
    assert_eq!(names(&list("", None)), ["rock.png", "Oak.png"], "in the order of the list");
    assert_eq!(list("", None).unavailable, 1);
    assert_eq!(names(&list("oak", None)), ["Oak.png"]);
    assert_eq!(names(&list("", Some("Trees, big"))), ["Oak.png"]);
}

#[test]
fn tags_are_counted_once_for_several_versions() {
    let (_folder, library) = library();
    let expected = [("Colorable".to_owned(), 1), ("Trees, big".to_owned(), 1)];
    let book = TagBook::of_packs(&library);
    assert_eq!(browse::tags(&library, &book, None), expected);
    assert_eq!(browse::tags(&library, &book, Some("Wood")), expected);
    assert!(browse::tags(&library, &book, Some("Stones")).is_empty());
    let is_colorable = |name: &str| browse::is_colorable(&library, &object("Wood", name));
    assert!(is_colorable("new/colorable/oak 2.png") && is_colorable("pine \",].png"));
    assert!(!is_colorable("Oak.png") && !is_colorable("gone.png"));
}

#[test]
fn damaged_tags_are_still_reported() {
    let folder = tempfile::tempdir().unwrap();
    let files: [(&str, &[u8]); 1] = [("data/default.dungeondraft_tags", b"{\"tags\": {,,}")];
    let pack = fixtures::pack("Bad", "1", &files);
    fs::write(folder.path().join("a.dungeondraft_pack"), pack).unwrap();
    let library = Library::scan(&[folder.path()]);
    assert_eq!(library.packs()[0].problems.len(), 1);
}

#[test]
fn maps_tell_what_new_objects_look_like() {
    let mut map = fixtures::empty_map();
    let read = |map: &serde_json::Value| MapFile::from_bytes(map.to_string().as_bytes()).unwrap();
    let plain = read(&map);
    assert!(plain.world.object_shadow && plain.header.object_colors.is_empty());
    map["world"]["object_shadow"] = false.into();
    map["header"]["editor_state"]["color_palettes"] =
        serde_json::json!({"object_custom_colors": ["ff010203"], "light_colors": ["ffffffff"]});
    let changed = read(&map);
    assert!(!changed.world.object_shadow && changed.header.object_colors.len() == 1);
    assert_eq!(changed.issues, plain.issues);
    map["header"]["editor_state"]["color_palettes"]["object_custom_colors"] = "red".into();
    assert_eq!(read(&map).issues.len(), plain.issues.len() + 1);
}

#[test]
fn every_kind_is_found_on_its_own() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("a.dungeondraft_pack"), fixtures::sample_pack()).unwrap();
    let library = Library::scan(&[folder.path()]);
    let found = |kind| {
        let found = browse::textures(&library, kind, &Query::default()).textures;
        found.into_iter().map(|choice| choice.texture.path().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(found(Category::Walls), [fixtures::texture("walls/brick.png")], "without its end");
    assert_eq!(found(Category::Paths), [fixtures::texture("paths/road.png")]);
}
