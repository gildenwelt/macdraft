use std::fs;
use std::path::{Path, PathBuf};

use macdraft_core::library::{Library, Missing};
use macdraft_core::map::{MapFile, PackEntry};
use macdraft_core::pack::{Category, Pack, PackError};
use macdraft_core::report::{self, Origin};
use macdraft_core::texture::TextureRef;
use macdraft_fixtures::{self as fixtures, texture, PACK};
use proptest::prelude::*;
use serde_json::json;
use tempfile::TempDir;

fn store(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
    path
}

fn open(bytes: &[u8]) -> Result<Pack, PackError> {
    let folder = TempDir::new().unwrap();
    Pack::open(&store(folder.path(), "a.dungeondraft_pack", bytes))
}

#[test]
fn a_pack_is_indexed() {
    let folder = TempDir::new().unwrap();
    let file = store(folder.path(), "a.dungeondraft_pack", &fixtures::sample_pack());
    let pack = Pack::open(&file).unwrap();
    assert_eq!((pack.id(), pack.description.version.as_str()), (PACK, "2"));
    assert_eq!(pack.description.allows_third_party, Some(false));
    assert_eq!(pack.description.color_overrides.unwrap().min_redness, 0.2);

    let count = |category| pack.textures().filter(|(c, _)| *c == category).count();
    assert_eq!(count(Category::Objects), 2, "text files are no textures");
    for single in [Category::Walls, Category::Caves, Category::Roofs, Category::Materials] {
        assert_eq!(count(single), 1, "companion files are not listed: {single:?}");
    }
    // Reading only the folder of a category finds the same textures.
    for category in [
        Category::Objects,
        Category::Terrain,
        Category::Paths,
        Category::Walls,
        Category::Portals,
        Category::Lights,
        Category::Materials,
        Category::Patterns,
        Category::ColorablePatterns,
        Category::SimpleTilesets,
        Category::SmartTilesets,
        Category::DoubleSmartTilesets,
        Category::Caves,
        Category::Roofs,
    ] {
        let all: Vec<TextureRef> =
            pack.textures().filter(|(c, _)| *c == category).map(|(_, t)| t).collect();
        assert_eq!(pack.textures_of(category).collect::<Vec<_>>(), all, "{category:?}");
    }

    let tileset = &pack.tilesets[&texture("tilesets/smart/wood.png")];
    assert!(tileset.custom_color);
    assert_eq!(pack.wall_colors[&texture("walls/brick.png")].r, 0x60);
    assert_eq!(pack.tags["Colorable"], [texture("objects/chair.png")]);
    assert_eq!(pack.tag_sets["Furniture"], ["Colorable"]);
    assert_eq!(pack.problems.len(), 1);
    assert!(pack.problems[0].starts_with("data/walls/broken.dungeondraft_wall: invalid JSON"));

    assert_eq!(pack.read(&texture("walls/brick.png")).unwrap(), b"image");
    assert!(matches!(pack.read("res://packs/x"), Err(PackError::NoSuchFile(_))));
    fs::write(&file, b"replaced").unwrap();
    assert!(matches!(pack.read(&texture("walls/brick.png")), Err(PackError::Changed)));
}

#[test]
fn unusable_archives_are_refused() {
    assert!(matches!(open(b""), Err(PackError::NotAPack)));
    assert!(matches!(open(&[0; 200]), Err(PackError::NotAPack)));
    assert!(matches!(open(&fixtures::archive(&[])), Err(PackError::NotAPack)));

    let mut version = fixtures::sample_pack();
    version[4] = 2;
    assert!(matches!(open(&version), Err(PackError::UnsupportedVersion(2))));

    let mut count = fixtures::sample_pack();
    count[84..88].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(open(&count), Err(PackError::Damaged(_))));

    let whole = fixtures::sample_pack();
    assert!(matches!(open(&whole[..whole.len() - 1]), Err(PackError::Damaged(_))));

    let no_json = fixtures::archive(&[(format!("res://packs/{PACK}.json"), b"[]".to_vec())]);
    assert!(matches!(open(&no_json), Err(PackError::NoDescription)));
}

#[test]
fn paths_outside_the_pack_folder_are_ignored() {
    let bytes = fixtures::archive(&[
        ("res://packs/Id.json".into(), b"{\"id\": \"Id\", \"version\": 1.5}".to_vec()),
        ("res://packs/Id/../../../etc/passwd".into(), vec![]),
        ("/etc/passwd".into(), vec![]),
    ]);
    let pack = open(&bytes).unwrap();
    assert_eq!((pack.entries().len(), pack.problems.len()), (1, 2));
    assert_eq!(pack.description.version, "1.5");
}

#[test]
fn a_library_finds_packs_conflicts_and_damage() {
    let folder = TempDir::new().unwrap();
    let store = |name: &str, bytes: &[u8]| store(folder.path(), name, bytes);
    let older = store("a.dungeondraft_pack", &fixtures::pack("One", "1", &[("old.png", b"")]));
    store("deep/er/b.DUNGEONDRAFT_PACK", &fixtures::pack("One", "2", &[]));
    store("c.dungeondraft_pack", &fixtures::pack("Two", "1", &[]));
    store("._c.dungeondraft_pack", b"attributes");
    store("d.dungeondraft_pack", b"damaged");
    store("readme.txt", b"");

    // The same folder twice must not create conflicts.
    let folders = [folder.path(), folder.path(), Path::new("/does/not/exist")];
    let mut library = Library::scan(&folders);
    assert_eq!(library.packs().len(), 3);
    assert_eq!((library.damaged.len(), library.unreadable.len()), (1, 1));
    assert_eq!(library.conflicts().count(), 1);
    assert_eq!(library.pack("One").unwrap().description.version, "2");
    let version = |library: &Library, path: &str, noted: Option<&str>| {
        let noted = noted.map(|version| entry("Pack One", version));
        library.resolve(&TextureRef::new(path), noted.as_ref()).unwrap().description.version.clone()
    };
    let common = "res://packs/One/pack.json";
    assert_eq!(version(&library, common, None), "2");
    assert_eq!(version(&library, common, Some("1,0")), "1");
    assert_eq!(version(&library, common, Some("7")), "2");
    assert_eq!(version(&library, "res://packs/One/old.png", Some("2")), "1");
    assert!(library.prefer(&older));
    assert_eq!(version(&library, common, Some("2")), "1");
    assert!(!library.prefer(Path::new("other")));

    let resolve = |path: &str| library.resolve(&TextureRef::new(path), None).map(Pack::id);
    assert_eq!(resolve("res://packs/One/pack.json"), Ok("One"));
    assert_eq!(resolve("res://packs/One/x.png"), Err(Missing::File));
    assert_eq!(resolve("res://packs/Three/x.png"), Err(Missing::Pack));
    assert_eq!(resolve("res://textures/x.png"), Err(Missing::BuiltIn));
}

fn entry(name: &str, version: &str) -> PackEntry {
    PackEntry {
        id: "One".into(),
        name: name.into(),
        version: version.into(),
        author: String::new(),
    }
}

#[test]
fn variants_are_told_apart_by_name() {
    let folder = TempDir::new().unwrap();
    for (name, version) in [("Plain", "1"), ("Bright", "1"), ("Bright", "2"), ("Plain", "3")] {
        let description = format!(r#"{{"id": "One", "name": "{name}", "version": "{version}"}}"#);
        let files = ["res://packs/One.json", "res://packs/One/pack.json"]
            .map(|path| (path.to_owned(), description.clone().into_bytes()));
        let file = format!("{name} {version}.dungeondraft_pack");
        store(folder.path(), &file, &fixtures::archive(&files));
    }
    let library = Library::scan(&[folder.path()]);
    let found = |name: &str, version: &str| {
        let texture = TextureRef::new("res://packs/One/pack.json");
        let pack = library.resolve(&texture, Some(&entry(name, version))).unwrap();
        format!("{} {}", pack.description.name, pack.description.version)
    };
    assert_eq!(found("Bright", "1"), "Bright 1");
    assert_eq!(found("Plain", "1"), "Plain 1");
    assert_eq!(found("Other", "2"), "Bright 2");
    assert_eq!(found("Bright", "7"), "Bright 2");
    assert_eq!(found("Other", "7"), "Plain 3");
}

#[test]
fn missing_textures_are_grouped() {
    let folder = TempDir::new().unwrap();
    store(folder.path(), "a.dungeondraft_pack", &fixtures::sample_pack());
    let library = Library::scan(&[folder.path()]);

    let mut document = fixtures::sample_map();
    let map = MapFile::from_bytes(document.to_string().as_bytes()).unwrap();
    let complete = report::describe(&map, Some(&library));
    assert_eq!(complete.missing, Some(vec![]), "unused textures are not missing");
    assert_eq!(complete.packs.len(), 1);
    assert_eq!(complete.packs[0].available_versions.first().unwrap(), "2");
    assert_eq!(complete.levels[0].elements["portals"], 2);
    assert_eq!(report::describe(&map, None).missing, None);

    let level = &mut document["world"]["levels"]["0"];
    level["objects"][0]["texture"] = json!("res://packs/Gone/textures/objects/a.png");
    level["objects"][1]["texture"] = json!("embedded://gone");
    level["paths"][0]["texture"] = json!(texture("paths/gone.png"));
    level["terrain"]["texture_1"] = json!("res://textures/terrain/snow.png");
    let map = MapFile::from_bytes(document.to_string().as_bytes()).unwrap();
    let missing = report::describe(&map, Some(&library)).missing.unwrap();
    let origins: Vec<_> = missing.iter().map(|group| &group.origin).collect();
    assert!(matches!(origins[0], Origin::MissingPack { id, .. } if id == "Gone"));
    assert!(matches!(origins[1], Origin::IncompletePack { name, .. } if name == "Test pack"));
    assert_eq!(origins[2..], [&Origin::BuiltIn, &Origin::Unknown]);
    assert_eq!(missing[0].textures[0].places[0].element, "object");
}

proptest! {
    #[test]
    fn damaged_archives_never_panic(at: prop::sample::Index, bytes: [u8; 4], in_table: bool, cut: bool) {
        let mut pack = fixtures::sample_pack();
        let end = if in_table { 1500 } else { pack.len() - 4 };
        let at = at.index(end);
        pack[at..at + 4].copy_from_slice(&bytes);
        if cut {
            pack.truncate(at);
        }
        if let Ok(pack) = open(&pack) {
            let _ = pack.textures().count();
        }
    }
}

#[test]
fn unchanged_packs_are_not_read_again() {
    let folder = tempfile::tempdir().unwrap();
    let file = |name: &str| folder.path().join(format!("{name}.dungeondraft_pack"));
    let write = |name: &str, id: &str, version: &str| {
        std::fs::write(file(name), macdraft_fixtures::pack(id, version, &[])).unwrap();
    };
    for (name, id) in [("a", "aaaa"), ("b", "bbbb"), ("c", "cccc")] {
        write(name, id, "1");
    }
    let first = Library::scan(&[folder.path()]);
    let mut again = Library::rescan(&first, &[folder.path()]);
    assert!(again.is_same(&first));
    assert!(again.prefer(&file("a")));
    assert!(!again.is_same(&first), "another choice can change a map");

    write("b", "bbbb", "1.25");
    std::fs::remove_file(file("c")).unwrap();
    write("d", "aaaa", "2");
    let mut changed = Library::rescan(&first, &[folder.path()]);
    assert!(!changed.is_same(&first));
    let versions: Vec<_> = changed.packs().iter().map(|p| p.description.version.clone()).collect();
    assert_eq!(versions, ["1", "1.25", "2"]);
    assert!(std::sync::Arc::ptr_eq(&changed.packs()[0], &first.packs()[0]));
    assert_eq!(changed.conflicts().count(), 1);
    assert!(!changed.prefer(&file("c")), "a file that is gone cannot be chosen");
}
