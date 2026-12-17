//! Checks against real files. They are private and not part of the repository (DEC-013).

use std::path::PathBuf;

use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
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
