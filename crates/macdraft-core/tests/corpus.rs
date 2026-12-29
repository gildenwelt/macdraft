//! Checks against real files. They are private and not part of the repository (DEC-013).

use std::path::PathBuf;

use macdraft_core::edit::{Editor, Motion, Order, Places, PointChange};
use macdraft_core::library::Library;
use macdraft_core::map::{Element, List, MapFile, Place};
use macdraft_core::variant::Vec2;
use macdraft_core::{report, variant};
use walkdir::WalkDir;

fn corpus(folder: &str) -> PathBuf {
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    PathBuf::from(root).join(folder)
}

#[test]
#[ignore = "needs real files, run make test-corpus"]
fn maps() {
    let folder = corpus("maps");
    let library = Library::scan(&[folder.with_file_name("packs")]);
    let mut count = 0;
    let mut failures = Vec::new();
    for file in WalkDir::new(folder).follow_links(true).sort_by_file_name() {
        let file = file.unwrap().into_path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        count += 1;
        let name = file.file_name().unwrap().to_string_lossy();
        let text = std::fs::read_to_string(&file).unwrap();
        let map = match MapFile::from_bytes(text.as_bytes()) {
            Ok(map) => map,
            Err(error) => {
                failures.push(format!("{name}: {error}"));
                continue;
            }
        };
        failures.extend(map.issues.iter().map(|issue| format!("{name}: {issue}")));
        if map.to_text() != text {
            failures.push(format!("{name}: not byte-identical after writing"));
        }
        check_vectors(map.document(), &name, &mut failures);
        let _ = report::describe(&map, Some(&library));
    }
    assert!(count > 0, "no maps found");
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    eprintln!("{count} maps checked");
}

/// Reading and writing every vector must return the same text.
fn check_vectors(value: &serde_json::Value, name: &str, failures: &mut Vec<String>) {
    use serde_json::Value;
    match value {
        Value::Object(map) => map.values().for_each(|v| check_vectors(v, name, failures)),
        Value::Array(items) => items.iter().for_each(|v| check_vectors(v, name, failures)),
        Value::String(text) => {
            let written = if text.starts_with("Vector2(") {
                variant::Vec2::parse(text).map(variant::Vec2::to_text)
            } else if text.starts_with("PoolVector2Array(") {
                variant::Vec2::parse_list(text).map(|l| variant::Vec2::list_to_text(&l))
            } else {
                return;
            };
            if written.as_ref() != Some(text) {
                failures.push(format!("{name}: {text:.80} is written as {written:.80?}"));
            }
        }
        _ => {}
    }
}

#[test]
#[ignore = "needs real files, run make test-corpus"]
fn packs() {
    let folder = corpus("packs");
    let library = Library::scan(&[folder]);
    assert!(!library.packs().is_empty(), "no packs found");
    assert!(library.damaged.is_empty(), "{:?}", library.damaged);
    for pack in library.packs() {
        for (path, entry) in pack.entries() {
            assert_eq!(pack.read(path).unwrap().len() as u64, entry.size);
        }
        let textures = pack.textures().count();
        eprintln!("{} files, {textures} textures, {:?}", pack.entries().len(), pack.problems);
    }
}

/// Changes every object in every way, and takes everything back. Nothing is written to disk.
#[test]
#[ignore = "needs real files, run make test-corpus"]
fn every_element_can_be_edited() {
    let (mut maps, mut elements) = (0, 0);
    for file in WalkDir::new(corpus("maps")).follow_links(true).sort_by_file_name() {
        let file = file.unwrap().into_path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        let name = file.file_name().unwrap().to_string_lossy();
        let mut map = MapFile::open(&file).unwrap();
        let text = map.to_text();
        let motion = Motion {
            center: Vec2::new(1000.0, 900.0),
            shift: Vec2::new(12.5, -7.25),
            angle: 0.3,
            factor: 1.2,
        };
        let mut history = Vec::new();
        let levels = map.world.levels.clone();
        for level in &levels {
            let places: Places = level.elements().map(|element| element.place()).collect();
            elements += places.len();
            let lines: Places =
                places.iter().copied().filter(|place| place.list != List::Objects).collect();
            for place in lines {
                let count = match level.element(place).unwrap() {
                    Element::Path(path) => path.edit_points.len(),
                    Element::Wall(wall) => wall.points.len(),
                    Element::Object(_)
                    | Element::Light(_)
                    | Element::Text(_)
                    | Element::Pattern(_)
                    | Element::Roof(_) => 0,
                };
                let to = Vec2::new(1234.5, 678.9);
                for change in [
                    PointChange::Move { at: count / 2, to },
                    PointChange::Insert { at: count / 2 + 1, to },
                    PointChange::Remove { at: 0 },
                ] {
                    let edit = Editor::new(&map, level.index).unwrap().change_point(place, &change);
                    assert!(map.apply(&edit), "{name}");
                    history.push(edit);
                }
            }
            for step in 0..8 {
                let editor = Editor::new(&map, level.index).unwrap();
                let half = &places[..places.len() / 2];
                let edit = match step {
                    0 => editor.transform(&places, &motion),
                    1 => editor.mirror(&places, 500.0),
                    2 => editor.duplicate(half, Vec2::new(128.0, 128.0)).0,
                    3 => editor.set_layer(&places, 700).0,
                    4 => editor.set_shadow(half, false),
                    5 => editor.reorder(half, Order::Front).0,
                    6 => editor.reorder(half, Order::Back).0,
                    _ => editor.delete(half),
                };
                assert!(map.apply(&edit), "{name}");
                history.push(edit);
            }
        }
        map.to_checked_text().unwrap_or_else(|error| panic!("{name}: {error}"));
        for edit in history.iter().rev() {
            assert!(map.apply(&edit.opposite()), "{name}");
        }
        assert!(map.to_text() == text, "{name}: not the same after everything was taken back");
        // A single object changes only its own lines.
        if let Some(level) = levels.iter().find(|level| !level.objects.is_empty()) {
            let editor = Editor::new(&map, level.index).unwrap();
            let edit = editor.transform(&[Place::new(List::Objects, level.objects[0].at)], &motion);
            assert!(map.apply(&edit));
            let after = map.to_text();
            let changed = text.lines().zip(after.lines()).filter(|(a, b)| a != b).count();
            assert_eq!((changed, after.lines().count()), (3, text.lines().count()), "{name}");
        }
        maps += 1;
    }
    assert!(elements > 0, "nothing found");
    eprintln!("{elements} elements on {maps} maps edited");
}

/// Every map grows by two cells on each side and shrinks back: its grids are the same again, and
/// its elements are where they were (REQ-041).
#[test]
#[ignore = "needs real files, run make test-corpus"]
fn maps_change_their_size_and_back() {
    use macdraft_core::map::{resized, Sides, MAX_SIZE};
    let mut count = 0;
    let mut failures = Vec::new();
    for file in WalkDir::new(corpus("maps")).follow_links(true).sort_by_file_name() {
        let file = file.unwrap().into_path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let Ok(map) = MapFile::from_bytes(&std::fs::read(&file).unwrap()) else { continue };
        if i64::from(map.world.width.max(map.world.height)) + 4 > MAX_SIZE {
            continue;
        }
        count += 1;
        let read = |text: String| MapFile::from_bytes(text.as_bytes()).unwrap();
        let grown = Sides { top: 2, bottom: 2, left: 2, right: 2 };
        let shrunk = Sides { top: -2, bottom: -2, left: -2, right: -2 };
        let big = match resized(&map, grown) {
            Ok(text) => read(text),
            Err(error) => {
                failures.push(format!("{name}: {error}"));
                continue;
            }
        };
        if !big.issues.is_empty() {
            failures.push(format!("{name}: {:?}", big.issues));
        }
        let again = read(resized(&big, shrunk).unwrap());
        for (a, b) in map.world.levels.iter().zip(&again.world.levels) {
            let terrain = |level: &macdraft_core::map::Level| {
                level.terrain.as_ref().map(|terrain| terrain.weights.clone())
            };
            let cave = |level: &macdraft_core::map::Level| {
                level.cave.as_ref().map(|cave| cave.bitmap.bytes().to_vec())
            };
            if a.tiles.cells != b.tiles.cells || terrain(a) != terrain(b) || cave(a) != cave(b) {
                failures.push(format!("{name}: the grids of level {} differ", a.index));
            }
            for (x, y) in a.objects.iter().zip(&b.objects) {
                if (x.placement.position - y.placement.position).length() > 0.5 {
                    failures.push(format!("{name}: an object of level {} moved", a.index));
                    break;
                }
            }
        }
    }
    assert!(count > 0, "no maps found");
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    eprintln!("{count} maps resized");
}

#[test]
#[ignore = "needs real files, run make test-corpus"]
fn the_map_wizard_works_on_every_level() {
    use macdraft_core::edit::{generate, BuildingStyle};
    use macdraft_core::generate::{Design, Wizard};
    use macdraft_core::texture::TextureRef;
    use macdraft_core::variant::Color;
    let style = BuildingStyle {
        tileset: TextureRef::new("res://textures/tilesets/smart/stone.png"),
        floor_color: Color::WHITE,
        wall: Some(TextureRef::new("res://textures/walls/stone.png")),
        wall_color: Color::WHITE,
        bevel: true,
    };
    let (mut count, mut failures) = (0, Vec::new());
    for file in WalkDir::new(corpus("maps")).follow_links(true).sort_by_file_name() {
        let file = file.unwrap().into_path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let Ok(map) = MapFile::from_bytes(&std::fs::read(&file).unwrap()) else { continue };
        let text = map.to_text();
        for (seed, level) in map.world.levels.iter().enumerate() {
            for design in [Design::Dungeon, Design::Cave] {
                let wizard = Wizard {
                    design,
                    boundary: 1,
                    complexity: 0.5,
                    density: 0.5,
                    seed: seed as u64,
                };
                let Some(edit) = generate(&map, level.index, &Library::default(), &wizard, &style)
                else {
                    failures.push(format!("{name}, level {}: {design:?} failed", level.index));
                    continue;
                };
                let mut changed = map.clone();
                assert!(changed.apply(&edit), "{name}");
                let again = MapFile::from_bytes(changed.to_checked_text().unwrap().as_bytes());
                if again.map_or(true, |again| again.issues.len() > map.issues.len()) {
                    failures.push(format!("{name}, level {}: {design:?} reads badly", level.index));
                }
                assert!(changed.apply(&edit.opposite()), "{name}");
                if changed.to_text() != text {
                    failures.push(format!("{name}, level {}: {design:?} not undone", level.index));
                }
                count += 1;
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert!(count > 0, "no maps found");
    eprintln!("{count} floor plans generated");
}

/// Unpacks packs into folders and builds them again (REQ-045). Large packs are left out, the test
/// would need too much room.
#[test]
#[ignore = "needs real files, run make test-corpus"]
fn packs_are_built_again_from_their_files() {
    use macdraft_core::pack::{write_archive, Pack, PackSource};
    const LARGEST: u64 = 100 << 20;
    let (mut count, mut files, mut failures) = (0, 0, Vec::new());
    for file in WalkDir::new(corpus("packs")).follow_links(true).sort_by_file_name() {
        let file = file.unwrap().into_path();
        let is_pack = file.extension().is_some_and(|e| e == "dungeondraft_pack");
        if !is_pack || std::fs::metadata(&file).unwrap().len() > LARGEST {
            continue;
        }
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let Ok(pack) = Pack::open(&file) else { continue };
        let root = format!("res://packs/{}/", pack.id());
        let folder = tempfile::TempDir::new().unwrap();
        let mut unpacked = Vec::new();
        for path in pack.entries().keys() {
            let Some(inner) = path.strip_prefix(&root) else { continue };
            // Thumbnails are made anew, hidden files are left out.
            if inner.starts_with("thumbnails/")
                || inner.split('/').any(|part| part.starts_with('.'))
            {
                continue;
            }
            let target = folder.path().join(inner);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::write(&target, pack.read(path).unwrap()).unwrap();
            if inner != "pack.json" {
                unpacked.push(path.clone());
            }
        }
        if !folder.path().join("pack.json").exists() {
            let outer = pack.read(&format!("res://packs/{}.json", pack.id())).unwrap();
            std::fs::write(folder.path().join("pack.json"), outer).unwrap();
        }
        let source = PackSource::scan(folder.path()).unwrap();
        let id = source.id.clone().unwrap_or_else(|| pack.id().to_owned());
        let description = source.description(&source.form, &id).unwrap();
        let target = folder.path().join("again.dungeondraft_pack");
        let contents = source.contents(&id, &description);
        write_archive(&target, &contents, &mut |_, _| true).unwrap();
        let again = Pack::open(&target).unwrap();
        if again.id() != pack.id() {
            failures.push(format!("{name}: id {} became {}", pack.id(), again.id()));
            continue;
        }
        if again.description.name != pack.description.name
            || again.description.version != pack.description.version
        {
            failures.push(format!("{name}: the description changed"));
        }
        for path in &unpacked {
            if again.read(path).ok() != pack.read(path).ok() {
                failures.push(format!("{name}: {path} differs"));
            }
        }
        if again.textures().count() != pack.textures().count() || again.tilesets != pack.tilesets {
            failures.push(format!("{name}: textures or tilesets differ"));
        }
        files += unpacked.len();
        count += 1;
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert!(count > 0, "no packs found");
    eprintln!("{count} packs with {files} files built again");
}

/// Every level of every map is copied and deleted again, and the order of the levels is reversed
/// (REQ-046).
#[test]
#[ignore = "needs real files, run make test-corpus"]
fn levels_are_copied_deleted_and_ordered() {
    use macdraft_core::map::{with_level_order, with_new_level, without_level};
    let ids = |map: &MapFile| {
        let (mut seen, mut twice) = (std::collections::BTreeSet::new(), 0);
        let mut open = vec![&map.document()["world"]["levels"]];
        while let Some(value) = open.pop() {
            match value {
                serde_json::Value::Array(list) => open.extend(list),
                serde_json::Value::Object(object) => {
                    if let Some(id) = object.get("node_id").and_then(serde_json::Value::as_str) {
                        twice += usize::from(!seen.insert(id.to_owned()));
                    }
                    open.extend(object.values());
                }
                _ => {}
            }
        }
        twice
    };
    let (mut count, mut failures) = (0, Vec::new());
    for file in WalkDir::new(corpus("maps")).follow_links(true).sort_by_file_name() {
        let file = file.unwrap().into_path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let Ok(map) = MapFile::from_bytes(&std::fs::read(&file).unwrap()) else { continue };
        let read = |text: &str| MapFile::from_bytes(text.as_bytes()).unwrap();
        let known = ids(&map);
        for level in &map.world.levels {
            let (text, _) = with_new_level(&map, "Copy", Some(level.index)).unwrap();
            let copied = read(&text);
            if copied.issues.len() > map.issues.len() || ids(&copied) > known {
                failures.push(format!("{name}: copy of level {}", level.index));
            }
            let (text, _) = without_level(&copied, 0).unwrap();
            if read(&text).world.levels != map.world.levels {
                failures.push(format!("{name}: copy of level {} not deleted", level.index));
            }
            count += 1;
        }
        let reverse: Vec<u32> = (0..map.world.levels.len() as u32).rev().collect();
        let (text, _) = with_level_order(&map, &reverse).unwrap();
        let (text, _) = with_level_order(&read(&text), &reverse).unwrap();
        if read(&text).world.levels != map.world.levels {
            failures.push(format!("{name}: reversed twice differs"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert!(count > 0, "no maps found");
    eprintln!("{count} levels copied and deleted");
}
