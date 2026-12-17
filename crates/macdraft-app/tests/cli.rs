use std::fs;
use std::path::Path;
use std::process::Command;

use macdraft_fixtures as fixtures;
use serde_json::Value;
use tempfile::TempDir;

/// Runs the tool and returns its exit code and standard output.
fn run(folder: &Path, arguments: &[&str]) -> (i32, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_macdraft"))
        .current_dir(folder)
        .args(arguments)
        .output()
        .unwrap();
    (output.status.code().unwrap(), String::from_utf8(output.stdout).unwrap())
}

fn folder() -> TempDir {
    let folder = TempDir::new().unwrap();
    let write = |name: &str, bytes: &[u8]| fs::write(folder.path().join(name), bytes).unwrap();
    let map = fixtures::sample_map();
    write("compact.dungeondraft_map", map.to_string().as_bytes());
    write("original.dungeondraft_map", macdraft_core::json::write(&map).as_bytes());
    fs::create_dir(folder.path().join("packs")).unwrap();
    write("packs/a.dungeondraft_pack", &fixtures::sample_pack());
    folder
}

#[test]
fn map_info() {
    let folder = folder();
    let (code, text) = run(folder.path(), &["map", "info", "original.dungeondraft_map"]);
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("2 portals") && text.contains("not checked"), "{text}");

    let with = |packs: &str| {
        let arguments = ["map", "info", "original.dungeondraft_map", "--packs", packs, "--json"];
        let (code, text) = run(folder.path(), &arguments);
        (code, serde_json::from_str::<Value>(&text).unwrap())
    };
    let (code, report) = with("packs");
    assert_eq!((code, report["missing"].as_array().unwrap().len()), (0, 0));
    fs::create_dir(folder.path().join("none")).unwrap();
    let (code, report) = with("none");
    assert_eq!((code, &report["missing"][0]["origin"]), (1, &Value::from("missing_pack")));
}

#[test]
fn map_check_never_changes_the_file() {
    let folder = folder();
    let check = |name: &str| {
        let before = fs::read(folder.path().join(name)).unwrap();
        let result = run(folder.path(), &["map", "check", name]);
        assert_eq!(fs::read(folder.path().join(name)).unwrap(), before);
        result
    };
    assert_eq!(check("original.dungeondraft_map").0, 0);
    let (code, text) = check("compact.dungeondraft_map");
    assert_eq!(code, 1);
    assert!(text.contains("first in line 1. Content: the same"), "{text}");
}

#[test]
fn packs() {
    let folder = folder();
    let (code, text) = run(folder.path(), &["pack", "info", "packs/a.dungeondraft_pack"]);
    assert_eq!(code, 1, "the sample has a broken metadata file");
    assert!(text.contains("not allowed by the author") && text.contains("2 objects"), "{text}");
    let (code, text) = run(folder.path(), &["pack", "list", "packs"]);
    assert_eq!(code, 1);
    assert!(text.starts_with("Packs: 1\n"), "{text}");
}

#[test]
fn unreadable_files_have_their_own_exit_code() {
    let folder = folder();
    for arguments in [
        ["map", "info", "gone"],
        ["map", "check", "packs/a.dungeondraft_pack"],
        ["pack", "info", "original.dungeondraft_map"],
        ["pack", "list", "gone"],
    ] {
        assert_eq!(run(folder.path(), &arguments).0, 2, "{arguments:?}");
    }
}
