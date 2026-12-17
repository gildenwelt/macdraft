//! Other textures in place of missing ones (REQ-017).

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::pack::Category;
use macdraft_core::replace::{self, Replacements};
use macdraft_core::report;
use macdraft_core::texture::TextureRef;
use macdraft_fixtures::{self as fixtures, texture, PACK};
use tempfile::TempDir;

/// The pack `TestPack` is unknown. `Other` has the same files.
const FILES: [(&str, &str); 11] = [
    ("terrain", "terrain/grass.png"),
    ("cave", "caves/rock/floor.png"),
    ("floor", "tilesets/smart/wood.png"),
    ("pattern", "patterns/colorable/tiles.png"),
    ("material", "materials/ice_tile.png"),
    ("path", "paths/road.png"),
    ("object", "objects/chair.png"),
    ("wall", "walls/brick.png"),
    ("portal", "portals/door.png"),
    ("roof", "roofs/slate/tiles.png"),
    ("light", "lights/soft.png"),
];
const COMPANIONS: [&str; 5] = [
    "caves/rock/wall.png",
    "materials/ice_border.png",
    "roofs/slate/edge.png",
    "roofs/slate/ridge.png",
    "roofs/slate/hip.png",
];

fn other(path: &str) -> TextureRef {
    TextureRef::new(format!("res://packs/Other/textures/{path}"))
}

fn library(packs: &[Vec<u8>]) -> (TempDir, Library) {
    let folder = TempDir::new().unwrap();
    for (number, pack) in packs.iter().enumerate() {
        fs::write(folder.path().join(format!("{number}.dungeondraft_pack")), pack).unwrap();
    }
    let library = Library::scan(&[folder.path()]);
    (folder, library)
}

fn pack(id: &str, version: &str, files: &[&str]) -> Vec<u8> {
    let files: Vec<String> = files.iter().map(|file| format!("textures/{file}")).collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|f| (f.as_str(), b"".as_slice())).collect();
    fixtures::pack(id, version, &files)
}

fn other_pack() -> Vec<u8> {
    let files: Vec<&str> = FILES.iter().map(|(_, file)| *file).chain(COMPANIONS).collect();
    pack("Other", "1", &files)
}

fn sample() -> Arc<MapFile> {
    Arc::new(MapFile::from_bytes(fixtures::sample_map().to_string().as_bytes()).unwrap())
}

fn all() -> Replacements {
    FILES.iter().map(|(_, file)| (TextureRef::new(texture(file)), other(file))).collect()
}

#[test]
fn every_kind_of_element_can_be_replaced() {
    let (map, (_folder, library)) = (sample(), library(&[other_pack()]));
    let missing = |map: &MapFile| {
        let groups = report::describe(map, Some(&library)).missing.unwrap();
        groups.into_iter().flat_map(|group| group.textures).collect::<Vec<_>>()
    };
    let before = missing(&map);
    for (_, file) in FILES {
        let entry = before.iter().find(|m| m.path.path() == texture(file));
        assert!(entry.unwrap().is_replaceable, "{file}");
    }
    for file in COMPANIONS {
        let entry = before.iter().find(|m| m.path.path() == texture(file));
        assert!(!entry.unwrap().is_replaceable, "{file}");
    }

    let replaced = replace::replaced(&map, &library, &all());
    assert_eq!(replaced.len(), FILES.len());
    for (element, file) in FILES {
        let entry = replaced.iter().find(|r| r.missing.path() == texture(file)).unwrap();
        assert!(entry.places.iter().any(|place| place.element == element), "{element}");
    }
    let shown = replace::apply(&map, &replaced);
    let left: Vec<String> = missing(&shown).iter().map(|m| m.path.path().to_owned()).collect();
    assert!(left.iter().all(|path| !path.contains(PACK)), "{left:?}");
    let textures: BTreeSet<TextureRef> =
        report::texture_uses(&shown).into_iter().map(|usage| usage.texture).collect();
    assert!(COMPANIONS.iter().all(|file| textures.contains(&other(file))));

    assert_eq!(shown.to_text(), map.to_text(), "the file would stay the same");
    assert!(Arc::ptr_eq(&replace::apply(&map, &[]), &map));
}

#[test]
fn only_missing_textures_are_replaced_by_existing_ones() {
    let map = sample();
    let wall = TextureRef::new(texture("walls/brick.png"));
    let count = |packs: &[Vec<u8>], chosen: &str| {
        let (_folder, library) = library(packs);
        replace::replaced(&map, &library, &[(wall.clone(), other(chosen))].into()).len()
    };
    assert_eq!(count(&[other_pack()], "walls/brick.png"), 1);
    assert_eq!(count(&[other_pack()], "walls/unknown.png"), 0);
    assert_eq!(count(&[], "walls/brick.png"), 0);
    assert_eq!(count(&[other_pack(), fixtures::sample_pack()], "walls/brick.png"), 0);
    let (_folder, library) = library(&[other_pack()]);
    let unused = [(TextureRef::new("res://textures/walls/unused.png"), other("walls/brick.png"))];
    assert_eq!(replace::replaced(&map, &library, &unused.into()), []);
}

#[test]
fn no_texture_is_only_replaced_for_walls() {
    let mut document = fixtures::sample_map();
    let none = "res://textures/ui/null.png";
    let level = &mut document["world"]["levels"]["0"];
    level["walls"][0]["texture"] = none.into();
    level["portals"][0]["texture"] = none.into();
    let map = Arc::new(MapFile::from_bytes(document.to_string().as_bytes()).unwrap());
    let (_folder, library) = library(&[other_pack()]);
    let chosen = other("walls/brick.png");
    let replacements = [(TextureRef::new(none), chosen.clone())].into();
    let replaced = replace::replaced(&map, &library, &replacements);
    let shown = replace::apply(&map, &replaced);
    let level = &shown.world.levels[0];
    assert_eq!(level.walls[0].texture, Some(chosen));
    assert!(level.portals[0].texture.as_ref().unwrap().is_null());
}

#[test]
fn choices_fit_and_are_sorted() {
    let map = sample();
    let (_folder, library) = library(&[
        pack("A", "1", &["walls/stone.png", "walls/old_brick.png", "walls/old_brick_end.png"]),
        pack("B", "1", &["walls/deep/brick.webp", "objects/brick.png"]),
        pack("B", "2", &["walls/deep/brick.webp"]),
        pack("C", "1", &["objects/brick.png", "tilesets/simple/stone.png"]),
    ]);
    let wall = TextureRef::new(texture("walls/brick.png"));
    let kinds = replace::fitting(&map, &wall);
    assert_eq!(kinds, [Category::Walls].into());
    let find = |search: &str, pack: Option<&str>| {
        let choices = replace::choices(&library, &kinds, &wall, search, pack);
        let names = choices.textures.iter().map(|c| c.texture.path().to_owned());
        assert_eq!(
            choices.packs,
            [("A", "Pack A"), ("B", "Pack B")].map(|(a, b)| (a.into(), b.into()))
        );
        names.map(|name| name.rsplit('/').next().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(find("", None), ["brick.webp", "old_brick.png", "stone.png"]);
    assert_eq!(find("BRICK old", None), ["old_brick.png"]);
    assert_eq!(find("pack deep", None), ["brick.webp"], "folder and pack count as well");
    assert_eq!(find("", Some("A")), ["old_brick.png", "stone.png"]);
    assert_eq!(find("nothing", None), [""; 0]);

    let floor = TextureRef::new(texture("tilesets/smart/wood.png"));
    assert!(replace::fitting(&map, &floor).contains(&Category::SimpleTilesets));
    assert!(replace::fitting(&map, &TextureRef::new(texture("walls/unused.png"))).is_empty());
}
