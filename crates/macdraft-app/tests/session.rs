//! Sessions with a window that only remembers its last picture.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use macdraft_app::{Output, Phase, Session, Status, Workspace};
use macdraft_core::map::MapFile;
use macdraft_core::variant::Vec2;
use macdraft_fixtures as fixtures;
use macdraft_render::{Frame, Presented};
use serde_json::Value;
use tempfile::TempDir;

#[derive(Clone, Default)]
struct Picture {
    size: (u32, u32),
    pixels: Vec<u8>,
    count: usize,
}

/// `busy` is the number of pictures that are refused at first.
struct FakeWindow {
    last: Arc<Mutex<Picture>>,
    busy: usize,
}

impl Output for FakeWindow {
    fn present(&mut self, frame: &Frame) -> Presented {
        if self.busy > 0 {
            self.busy -= 1;
            return Presented::Again;
        }
        let mut last = self.last.lock().unwrap();
        let count = last.count + 1;
        *last = Picture { size: frame.size(), pixels: frame.read().unwrap(), count };
        Presented::Shown
    }
}

fn workspace() -> Workspace {
    Workspace::new(1 << 30, || ())
}

fn open(workspace: &Workspace, map: &Value) -> Session {
    let map = MapFile::from_bytes(map.to_string().as_bytes()).unwrap();
    Session::new(workspace, Arc::new(map), || ())
}

fn attach(session: &Session) -> Arc<Mutex<Picture>> {
    let last = Arc::default();
    session.attach(Box::new(FakeWindow { last: Arc::clone(&last), busy: 0 }));
    last
}

fn wait(session: &Session, what: &str, is_reached: impl Fn(&Status) -> bool) -> Status {
    let start = Instant::now();
    loop {
        let status = session.status();
        if is_reached(&status) {
            return status;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{what}: {status:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn is_settled(status: &Status) -> bool {
    status.phase == Phase::Ready && !status.is_loading
}

/// A folder with the pack that the sample map uses.
fn pack_folder() -> (TempDir, Vec<PathBuf>) {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("a.dungeondraft_pack"), fixtures::sample_pack()).unwrap();
    let path = folder.path().to_owned();
    (folder, vec![path])
}

/// The sample map with a second, empty level above.
fn two_levels() -> Value {
    let mut map = fixtures::sample_map();
    let levels = &mut map["world"]["levels"];
    levels["1"] = fixtures::empty_map()["world"]["levels"]["0"].clone();
    map
}

#[test]
fn a_map_appears_when_the_packs_are_known() {
    let workspace = workspace();
    let session = open(&workspace, &fixtures::sample_map());
    assert_eq!(session.status().phase, Phase::WaitingForPacks);
    let picture = attach(&session);
    session.resize(300.0, 200.0, 2.0);
    let (_folder, folders) = pack_folder();
    workspace.set_pack_folders(folders);
    wait(&session, "a picture", is_settled);
    assert_eq!(workspace.pack_status().packs, 1);
    let picture = picture.lock().unwrap();
    assert_eq!(picture.size, (300, 200));
    let first = &picture.pixels[..4];
    assert!(picture.pixels.chunks(4).any(|pixel| pixel != first));
}

#[test]
fn packs_that_come_later_replace_placeholders() {
    let workspace = workspace();
    let session = open(&workspace, &fixtures::sample_map());
    attach(&session);
    session.resize(300.0, 200.0, 1.0);
    workspace.set_pack_folders(Vec::new());
    let before = wait(&session, "without packs", is_settled);
    assert!(!before.missing.is_empty());
    let (_folder, folders) = pack_folder();
    workspace.set_pack_folders(folders);
    wait(&session, "with packs", |s| is_settled(s) && s.missing.len() < before.missing.len());
}

#[test]
fn a_missing_folder_is_reported() {
    let workspace = workspace();
    workspace.set_pack_folders(vec!["/does/not/exist".into()]);
    let start = Instant::now();
    while workspace.pack_status().is_scanning {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(workspace.pack_status().problems.len(), 1);
}

#[test]
fn levels_can_be_changed_while_loading() {
    let workspace = workspace();
    let (_folder, folders) = pack_folder();
    workspace.set_pack_folders(folders);
    let session = open(&workspace, &two_levels());
    attach(&session);
    session.resize(300.0, 200.0, 1.0);
    let levels: Vec<u32> = session.info().levels.iter().map(|level| level.index).collect();
    assert_eq!(levels.len(), 2);
    for _ in 0..20 {
        session.step_level(1);
        session.step_level(-1);
        session.zoom_by(1.1);
    }
    session.step_level(-5);
    assert_eq!(session.status().level, Some(levels[0]));
    session.step_level(5);
    assert_eq!(session.status().level, Some(levels[1]));
    session.select_level(77);
    assert_eq!(session.status().level, Some(levels[1]));
    let status = wait(&session, "the last level", is_settled);
    assert_eq!(status.level, Some(levels[1]));
}

#[test]
fn closing_and_detaching_never_hang() {
    let workspace = workspace();
    let (_folder, folders) = pack_folder();
    workspace.set_pack_folders(folders);
    for step in 0..15 {
        let session = open(&workspace, &two_levels());
        let picture = attach(&session);
        session.resize(200.0, 100.0 + f64::from(step), 1.0);
        std::thread::sleep(Duration::from_millis(step as u64 * 3));
        if step % 3 == 0 {
            session.detach();
            let count = picture.lock().unwrap().count;
            session.redraw();
            std::thread::sleep(Duration::from_millis(5));
            assert_eq!(picture.lock().unwrap().count, count, "drawn after detaching");
            session.detach();
        }
    }
    assert_eq!(workspace.budget(), (1 << 30) / 4, "all sessions are gone");
}

#[test]
fn a_busy_window_gets_its_picture_later() {
    let workspace = workspace();
    workspace.set_pack_folders(Vec::new());
    let session = open(&workspace, &fixtures::empty_map());
    let last: Arc<Mutex<Picture>> = Arc::default();
    session.attach(Box::new(FakeWindow { last: last.clone(), busy: 12 }));
    session.resize(100.0, 100.0, 1.0);
    wait(&session, "a picture", |_| last.lock().unwrap().count > 0);
}

#[test]
fn the_stored_view_is_restored() {
    let mut map = fixtures::empty_map();
    map["header"]["editor_state"]["camera_position"] = "Vector2( 300, 200 )".into();
    map["header"]["editor_state"]["camera_zoom"] = 2.into();
    let session = open(&workspace(), &map);
    session.resize(400.0, 200.0, 2.0);
    assert_eq!(session.status().scale, 1.0);
    let cell = session.cell(Vec2::new(200.0, 100.0)).unwrap();
    assert!((cell.x - 300.0 / 256.0).abs() < 1e-9 && (cell.y - 200.0 / 256.0).abs() < 1e-9);
    // On a screen with half the density half the pixels are enough.
    session.resize(200.0, 100.0, 1.0);
    assert_eq!(session.status().scale, 0.5);
}
