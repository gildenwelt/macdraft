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

#[test]
fn map_export() {
    let folder = folder();
    let export = |output: &str, more: &[&str]| {
        let map = "original.dungeondraft_map";
        let start = ["map", "export", map, "--packs", "packs", "--ppi", "16", "-o", output];
        run(folder.path(), &[&start, more].concat())
    };
    // The sample has a font that does not exist, and its images are not readable.
    let (code, text) = export("a.png", &["--json"]);
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((code, &report["width"], &report["height"]), (1, &48.into(), &32.into()));
    assert_eq!(report["missing_fonts"], serde_json::json!(["Serif"]));
    assert_eq!(report["not_drawn"].get("floors"), None);
    assert!(!report["failed"].as_object().unwrap().is_empty());
    assert!(fs::read(folder.path().join("a.png")).unwrap().starts_with(b"\x89PNG"));

    assert_eq!(export("a.png", &[]).0, 2, "the file exists");
    assert_eq!(export("a.png", &["--force", "--crop", "1,0,2,1", "--grid"]).0, 1);
    assert_eq!(export("a.webp", &["--lossless"]).0, 1);
    let picture = || fs::read(folder.path().join("a.png")).unwrap();
    assert_eq!(export("a.png", &["--force"]).0, 1);
    let lit = picture();
    assert_eq!(export("a.png", &["--force", "--no-light"]).0, 1);
    assert_ne!(picture(), lit);
    for (output, more) in [
        ("b.gif", [].as_slice()),
        ("b.jpg", &["--lossless"]),
        ("b.png", &["--level", "7"]),
        ("b.png", &["--crop", "2,0,2,1"]),
        ("b.png", &["--crop", "1,2"]),
        ("b.png", &["--lossless"]),
        ("b.png", &["--below", "7"]),
        ("b.png", &["--below", "0"]),
        ("b.png", &["--opacity", "50"]),
        ("b.png", &["--filter", "red"]),
        ("b.png", &["--no-light-below"]),
    ] {
        assert_eq!(export(output, more).0, 2, "{output} {more:?}");
        assert!(!folder.path().join(output).exists());
    }
}

#[test]
fn all_levels_are_exported() {
    let folder = folder();
    let mut map = fixtures::sample_map();
    let levels = &mut map["world"]["levels"];
    levels["1"] = fixtures::empty_map()["world"]["levels"]["0"].clone();
    levels["0"]["label"] = "Cellar".into();
    levels["1"]["label"] = "Cellar".into();
    fs::write(folder.path().join("Inn.dungeondraft_map"), map.to_string()).unwrap();
    fs::create_dir(folder.path().join("images")).unwrap();
    let export = |output: &str, more: &[&str]| {
        let start = ["map", "export", "Inn.dungeondraft_map", "--packs", "packs", "--ppi", "16"];
        run(folder.path(), &[&start, ["--all-levels", "-o", output].as_slice(), more].concat())
    };
    let (code, text) = export("images", &["--json"]);
    let reports: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((code, reports.as_array().unwrap().len()), (1, 2));
    for name in ["Inn – Cellar.png", "Inn – Cellar 2.png"] {
        assert!(folder.path().join("images").join(name).is_file(), "{name}");
    }
    assert_eq!(export("images", &[]).0, 2, "the files exist");
    assert_eq!(export("images", &["--force"]).0, 1);
    assert_eq!(export("images", &["--format", "webp"]).0, 1);
    assert_eq!(export("images", &["--level", "1", "--force"]).0, 2);
    assert_eq!(export("gone", &[]).0, 2);
}

#[test]
fn map_measure() {
    let folder = folder();
    let start = ["map", "measure", "original.dungeondraft_map", "--packs", "packs", "--size"];
    let measure = |more: &[&str]| run(folder.path(), &[start.as_slice(), more].concat());
    let (code, text) = measure(&["80,60", "--json"]);
    let report: Value = serde_json::from_str(&text).unwrap();
    assert_eq!((code, report["movements"].as_array().unwrap().len()), (0, 4));
    assert!(report["opening"].as_f64().unwrap() > 0.0);
    let (code, text) = measure(&["80,60"]);
    assert!(code == 0 && text.contains("zooming in"), "{text}");
    assert_eq!(measure(&["80"]).0, 2);
}
