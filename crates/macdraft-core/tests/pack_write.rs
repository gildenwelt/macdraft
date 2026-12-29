//! Building packs from folders (REQ-045).

use std::fs;
use std::path::Path;

use macdraft_core::pack::{
    new_id, thumbnail_place, write_archive, BuildError, Category, Content, Pack, PackForm,
    PackSource,
};
use proptest::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

fn store(folder: &Path, inner: &str, bytes: &[u8]) {
    let path = folder.join(inner);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

/// A folder as an author lays it out.
fn source() -> TempDir {
    let folder = TempDir::new().unwrap();
    let path = folder.path();
    for (inner, bytes) in [
        ("textures/objects/crate.png", &b"crate"[..]),
        ("textures/objects/sub/barrel.webp", b"barrel"),
        ("textures/walls/brick.png", b"brick"),
        ("textures/walls/brick_end.png", b"end"),
        ("textures/walls/lonely.png", b"no end"),
        ("textures/materials/sand_tile.png", b"sand"),
        ("textures/materials/sand_border.png", b"border"),
        ("textures/tilesets/smart/wood.png", b"wood"),
        ("textures/unknown/thing.png", b"thing"),
        ("data/tilesets/wood.dungeondraft_tileset", br#"{"path": "textures/tilesets/smart/wood.png", "name": "Wood", "type": "normal", "color": "ffffff"}"#),
        ("data/walls/gone.dungeondraft_wall", br#"{"path": "textures/walls/gone.png", "color": "ffffff"}"#),
        ("preview.png", b"preview"),
        ("notes.txt", b"notes"),
        (".DS_Store", b"finder"),
        ("textures/.hidden/x.png", b"hidden"),
        ("thumbnails/0123.png", b"old thumbnail"),
    ] {
        store(path, inner, bytes);
    }
    folder
}

fn form(name: &str) -> PackForm {
    PackForm { name: name.into(), author: "Someone".into(), ..PackForm::default() }
}

/// Builds the pack as the app does, without thumbnails.
fn build(folder: &Path, form: &PackForm, target: &Path) -> Pack {
    let source = PackSource::scan(folder).unwrap();
    let id = source.id.clone().unwrap_or_else(|| new_id(|_| false));
    let description = source.description(form, &id).unwrap();
    source.write_description(&description).unwrap();
    write_archive(target, &source.contents(&id, &description), &mut |_, _| true).unwrap();
    Pack::open(target).unwrap()
}

#[test]
fn a_folder_becomes_a_pack() {
    let folder = source();
    let out = TempDir::new().unwrap();
    let target = out.path().join("Mine.dungeondraft_pack");
    let source = PackSource::scan(folder.path()).unwrap();
    assert_eq!(source.id, None);
    assert_eq!(source.files.len(), 13, "{:#?}", source.files);
    let notes = source.notes.join("\n");
    for expected in [
        "thumbnails is left out",
        "1 walls without an end: textures/walls/lonely.png",
        "1 images in folders the original does not know: textures/unknown/thing.png",
        "gone.dungeondraft_wall: texture \"textures/walls/gone.png\" does not exist",
        "1 files outside textures and data, which the original does not use: notes.txt",
    ] {
        assert!(notes.contains(expected), "{expected} in {notes}");
    }
    assert!(!notes.contains("materials"), "{notes}");

    let pack = build(folder.path(), &form(" Mine "), &target);
    // The reader finds the same mistake as the scan.
    assert_eq!(pack.problems.len(), 1, "{:?}", pack.problems);
    assert_eq!(pack.id().len(), 8);
    assert!(pack.id().bytes().all(|byte| byte.is_ascii_alphanumeric()));
    assert_eq!(pack.description.name, "Mine");
    assert_eq!(
        (pack.description.author.as_str(), pack.description.version.as_str()),
        ("Someone", "1")
    );
    assert_eq!(pack.description.allows_third_party, Some(false));
    assert_eq!(pack.description.color_overrides, None);
    let root = format!("res://packs/{}/", pack.id());
    for file in &source.files {
        let bytes = fs::read(&file.path).unwrap();
        assert_eq!(pack.read(&format!("{root}{}", file.inner)).unwrap(), bytes, "{}", file.inner);
    }
    assert_eq!(pack.entries().len(), 15, "two descriptions and the files");
    assert!(!pack.contains(&format!("{root}.DS_Store")));
    assert!(!pack.contains(&format!("{root}thumbnails/0123.png")));
    assert_eq!(pack.textures().filter(|(kind, _)| *kind == Category::Walls).count(), 2);
    assert_eq!(pack.tilesets.len(), 1);
    assert!(pack.manifest_entry().is_some());
    assert!(!out.path().join("Mine.dungeondraft_pack.part").exists());

    // The description lies in the folder, indented with tabs as by the original.
    let written = fs::read_to_string(folder.path().join("pack.json")).unwrap();
    assert!(written.contains("\n\t\"name\": \"Mine\""), "{written}");
    assert_eq!(pack.read(&format!("{root}pack.json")).unwrap(), written.as_bytes());
}

#[test]
fn a_second_build_keeps_the_id_and_unknown_keys() {
    let folder = source();
    let out = TempDir::new().unwrap();
    let first = build(folder.path(), &form("Mine"), &out.path().join("a.dungeondraft_pack"));
    // An author adds a key of their own.
    let file = folder.path().join("pack.json");
    let mut object: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    object["homepage"] = "somewhere".into();
    fs::write(&file, serde_json::to_vec(&object).unwrap()).unwrap();

    let source = PackSource::scan(folder.path()).unwrap();
    assert_eq!(source.id.as_deref(), Some(first.id()));
    assert_eq!(source.form, form("Mine"), "the form starts with the earlier values");
    let mut changed = form("Mine");
    changed.version = "2".into();
    changed.allows_third_party = true;
    changed.overrides_color = true;
    changed.color_overrides.min_redness = 0.3;
    let target = out.path().join("a.dungeondraft_pack");
    let second = build(folder.path(), &changed, &target);
    assert_eq!(second.id(), first.id());
    assert_eq!(second.description.version, "2");
    assert_eq!(second.description.allows_third_party, Some(true));
    assert_eq!(second.description.color_overrides.unwrap().min_redness, 0.3);
    let entry = second.manifest_entry().unwrap();
    assert_eq!(entry["custom_color_overrides"]["enabled"], true);
    let written: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written["homepage"], "somewhere");
    assert_eq!(PackSource::scan(folder.path()).unwrap().form, changed);
}

#[test]
fn ids_are_new_and_unused() {
    let taken = new_id(|_| false);
    for _ in 0..50 {
        let id = new_id(|id| id == taken);
        assert_ne!(id, taken);
        assert_eq!(id.len(), 8);
    }
}

#[test]
fn thumbnails_have_the_places_of_the_original() {
    let (path, kind) = thumbnail_place("abcd1234", "textures/walls/brick.png").unwrap();
    assert_eq!(kind, "walls");
    let name = path.strip_prefix("res://packs/abcd1234/thumbnails/").unwrap();
    assert_eq!(name.len(), 36);
    assert!(name.ends_with(".png"));
    // The MD5 of "res://packs/abcd1234/textures/walls/brick.png".
    assert_eq!(thumbnail_place("abcd1234", "textures/walls/brick.png").unwrap().0, path);
    assert_ne!(thumbnail_place("abcd1234", "textures/walls/stone.png").unwrap().0, path);
    assert_eq!(thumbnail_place("a", "preview.png"), None);
    assert_eq!(thumbnail_place("a", "data/x.json"), None);
    assert_eq!(thumbnail_place("a", "thumbnails/x.png"), None);
}

#[test]
fn the_md5_of_the_original_is_used() {
    // Known value of the MD5 of "abc".
    let (path, _) = thumbnail_place("", "x/y.png").unwrap();
    assert!(path.starts_with("res://packs//thumbnails/"));
    let table = macdraft_fixtures::archive(&[]);
    assert_eq!(&table[..4], b"GDPC");
    let out = TempDir::new().unwrap();
    let target = out.path().join("t.dungeondraft_pack");
    let contents = [("res://packs/a.json".to_owned(), Content::Bytes(b"abc".to_vec()))];
    write_archive(&target, &contents, &mut |_, _| true).unwrap();
    let bytes = fs::read(&target).unwrap();
    let md5 = [
        0x90, 0x01, 0x50, 0x98, 0x3c, 0xd2, 0x4f, 0xb0, 0xd6, 0x96, 0x3f, 0x7d, 0x28, 0xe1, 0x7f,
        0x72,
    ];
    assert_eq!(&bytes[88 + 4 + 20 + 16..88 + 4 + 20 + 32], &md5);
    assert_eq!(&bytes[bytes.len() - 3..], b"abc");
}

#[test]
fn failures_leave_nothing_behind() {
    let folder = source();
    let out = TempDir::new().unwrap();
    let target = out.path().join("a.dungeondraft_pack");
    fs::write(&target, b"the old pack").unwrap();
    let source = PackSource::scan(folder.path()).unwrap();
    assert!(matches!(source.description(&form("  "), "abc"), Err(BuildError::NoName)));
    let description = source.description(&form("Mine"), "abc").unwrap();
    let contents = source.contents("abc", &description);

    let result = write_archive(&target, &contents, &mut |done, _| done < 10);
    assert!(matches!(result, Err(BuildError::Cancelled)));
    assert_eq!(fs::read(&target).unwrap(), b"the old pack");

    let mut changed = contents.clone();
    let Content::File { size, .. } = &mut changed[3].1 else { panic!() };
    *size += 1;
    let result = write_archive(&target, &changed, &mut |_, _| true);
    assert!(matches!(result, Err(BuildError::SourceChanged(_))), "{result:?}");
    assert_eq!(fs::read(&target).unwrap(), b"the old pack");
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1, "no part is left");

    assert!(matches!(PackSource::scan(&target), Err(BuildError::NotAFolder(_))));
}

#[test]
fn a_broken_description_is_reported() {
    let folder = source();
    store(folder.path(), "pack.json", b"{ not json");
    let source = PackSource::scan(folder.path()).unwrap();
    assert!(source.notes.iter().any(|note| note.starts_with("pack.json cannot be read")));
    assert_eq!((source.id, source.form), (None, PackForm::default()));
    store(folder.path(), "pack.json", br#"{"id": "../x", "name": "Old"}"#);
    let source = PackSource::scan(folder.path()).unwrap();
    assert_eq!((source.id, source.form.name.as_str()), (None, "Old"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever the folder holds, the pack reads back with the same files.
    #[test]
    fn any_folder_reads_back(
        files in prop::collection::btree_map("[a-z]{1,6}(/[a-z]{1,6}){0,2}\\.(png|txt)", prop::collection::vec(any::<u8>(), 0..300), 0..12),
    ) {
        let folder = TempDir::new().unwrap();
        let mut written = Vec::new();
        for (inner, bytes) in &files {
            // A file and a folder of the same name cannot both exist.
            if fs::create_dir_all(folder.path().join(inner).parent().unwrap()).is_ok()
                && !folder.path().join(inner).is_dir()
                && fs::write(folder.path().join(inner), bytes).is_ok()
            {
                written.push(inner.clone());
            }
        }
        let out = TempDir::new().unwrap();
        let pack = build(folder.path(), &form("Any"), &out.path().join("p.dungeondraft_pack"));
        for inner in written.iter().filter(|inner| folder.path().join(inner).is_file()) {
            let bytes = fs::read(folder.path().join(inner)).unwrap();
            let read = pack.read(&format!("res://packs/{}/{inner}", pack.id()));
            prop_assert_eq!(read.unwrap(), bytes);
        }
    }
}
