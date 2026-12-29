//! The trace image belongs to the window, not to the map (REQ-040).

use std::fs;
use std::io::Cursor;
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgba, RgbaImage};
use macdraft_app::{Session, Settings, TraceInfo, Workspace};
use macdraft_core::map::MapFile;
use macdraft_fixtures as fixtures;
use serde_json::{json, Value};

fn png() -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::from_pixel(4, 2, Rgba([200, 0, 0, 255]))
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn open(workspace: &Workspace, map: &Value, file: &str) -> Session {
    let map = MapFile::from_bytes(map.to_string().as_bytes()).unwrap();
    // Ending the tests while the device is still being opened in the background may crash.
    _ = workspace.gpu();
    let session = Session::new(workspace, Arc::new(map), Some(file.into()), || ());
    // The state of a map is remembered once there is a window.
    session.resize(192.0, 128.0, 1.0);
    session
}

fn loaded(session: &Session) -> TraceInfo {
    let start = Instant::now();
    loop {
        let trace = session.trace();
        if !trace.is_loading {
            return trace;
        }
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_trace_image_is_kept_with_the_window_not_the_map() {
    let folder = tempfile::tempdir().unwrap();
    let sketch = folder.path().join("sketch.png");
    fs::write(&sketch, png()).unwrap();
    let settings = || Settings::open(Some(folder.path().join("settings")));
    let workspace = Workspace::new(1 << 30, settings(), || ());
    let map = fixtures::empty_map();
    let session = open(&workspace, &map, "/maps/a.dungeondraft_map");
    assert_eq!(session.trace().file, None);
    assert!(!session.toggle_trace(), "there is none");

    session.set_trace_file(sketch.to_str().unwrap());
    let trace = loaded(&session);
    assert_eq!(trace.problem, None);
    assert_eq!((trace.scale, trace.opacity, trace.visible), (1.0, 0.5, true));
    session.set_trace_scale(50.0);
    session.scale_trace(0.5);
    session.set_trace_opacity(0.0);
    assert!(session.toggle_trace());
    assert!(!session.grab_trace(macdraft_core::variant::Vec2::new(10.0, 10.0)), "hidden");
    session.set_trace_visible(true);
    assert!(session.grab_trace(macdraft_core::variant::Vec2::new(10.0, 10.0)));
    session.drag_trace(macdraft_core::variant::Vec2::new(20.0, 10.0));
    session.release_trace();
    let trace = session.trace();
    assert_eq!((trace.scale, trace.opacity), (5.0, 0.01));
    assert!(!session.undo(), "no step");

    // Kept for the next time, moved by the drag.
    let stored = workspace.settings().map("/maps/a.dungeondraft_map").unwrap().trace.unwrap();
    let size = fixtures::empty_map()["world"]["width"].as_f64().unwrap() * 128.0;
    assert!(stored.x > size, "{stored:?}");
    drop(session);
    let again = open(&workspace, &map, "/maps/a.dungeondraft_map");
    assert_eq!(loaded(&again).scale, 5.0);
    again.remove_trace();
    assert_eq!(again.trace().file, None);
}

#[test]
fn the_trace_image_of_the_original_is_taken_over() {
    let folder = tempfile::tempdir().unwrap();
    let workspace = Workspace::new(1 << 30, Settings::open(None), || ());
    let mut map = fixtures::empty_map();
    let missing = folder.path().join("gone.png");
    map["header"]["editor_state"]["trace_image"] = json!({
        "image": missing.to_str().unwrap(), "scale": 2.0, "opacity": 0.3,
        "position": "Vector2( 10, 20 )"
    });
    map["world"]["trace_image_visible"] = json!(false);
    let session = open(&workspace, &map, "/maps/b.dungeondraft_map");
    let trace = loaded(&session);
    assert_eq!(trace.file.as_deref(), missing.to_str());
    assert_eq!((trace.scale, trace.opacity, trace.visible), (2.0, 0.3, false));
    assert!(trace.problem.is_some(), "a missing file is reported");

    // A file that cannot be read leaves the one before.
    let broken = folder.path().join("broken.png");
    fs::write(&broken, b"not a picture").unwrap();
    session.set_trace_file(broken.to_str().unwrap());
    let trace = loaded(&session);
    assert_eq!(trace.file.as_deref(), missing.to_str());
    assert!(trace.problem.unwrap().contains("broken.png"));
}

#[test]
fn a_resized_map_takes_the_trace_image_along() {
    let folder = tempfile::tempdir().unwrap();
    let sketch = folder.path().join("sketch.png");
    fs::write(&sketch, png()).unwrap();
    let workspace = Workspace::new(1 << 30, Settings::open(Some(folder.path().into())), || ());
    let session = open(&workspace, &fixtures::empty_map(), "/maps/c.dungeondraft_map");
    session.set_trace_file(sketch.to_str().unwrap());
    loaded(&session);
    let before = workspace.settings().map("/maps/c.dungeondraft_map").unwrap().trace.unwrap();

    let sides = macdraft_core::map::Sides { top: 6, bottom: 0, left: 5, right: 0 };
    let text = session.resized(sides).unwrap();
    let map = MapFile::from_bytes(text.as_bytes()).unwrap();
    assert_eq!((map.world.width, map.world.height), (8, 8));
    let state = workspace.settings().map("/maps/c.dungeondraft_map").unwrap();
    let trace = state.trace.unwrap();
    assert_eq!((trace.x, trace.y), (before.x + 5.0 * 256.0, before.y + 6.0 * 256.0));
    assert_eq!(state.place, None, "the new map starts with the whole map");
    assert!(session.resized(macdraft_core::map::Sides::default()).is_err(), "too small");
}
