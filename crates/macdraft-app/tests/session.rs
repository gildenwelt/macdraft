//! Sessions with a window that only remembers its last picture.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use macdraft_app::{
    ExportJob, ExportRequest, ExportState, Output, Phase, Session, Status, Workspace,
};
use macdraft_core::map::MapFile;
use macdraft_core::variant::Vec2;
use macdraft_fixtures as fixtures;
use macdraft_render::{Area, ExportOptions, Format, Frame, Presented};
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
    workspace.set_packs(folders, Vec::new());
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
    workspace.set_packs(Vec::new(), Vec::new());
    let before = wait(&session, "without packs", is_settled);
    assert!(!before.missing.is_empty());
    let (_folder, folders) = pack_folder();
    workspace.set_packs(folders, Vec::new());
    wait(&session, "with packs", |s| is_settled(s) && s.missing.len() < before.missing.len());
}

#[test]
fn a_missing_folder_is_reported() {
    let workspace = workspace();
    workspace.set_packs(vec!["/does/not/exist".into()], Vec::new());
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
    workspace.set_packs(folders, Vec::new());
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
    workspace.set_packs(folders, Vec::new());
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
    workspace.set_packs(Vec::new(), Vec::new());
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

fn search(workspace: &Workspace, folders: &[PathBuf], preferred: Vec<PathBuf>) {
    workspace.set_packs(folders.to_vec(), preferred);
    let start = Instant::now();
    while workspace.pack_status().is_scanning {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_search_without_changes_disturbs_nobody() {
    let workspace = workspace();
    let (folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let session = open(&workspace, &fixtures::sample_map());
    let picture = attach(&session);
    session.resize(100.0, 80.0, 1.0);
    wait(&session, "a picture", is_settled);
    std::thread::sleep(Duration::from_millis(50));
    let count = picture.lock().unwrap().count;
    search(&workspace, &folders, Vec::new());
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(picture.lock().unwrap().count, count);

    // A second file with the same id.
    let other = folder.path().join("b.dungeondraft_pack");
    fs::write(&other, fixtures::sample_pack()).unwrap();
    search(&workspace, &folders, vec![other.clone(), "/gone".into()]);
    let packs = workspace.packs();
    assert!(packs.len() == 2 && packs.iter().all(|pack| pack.is_conflict));
    let preferred: Vec<_> = packs.iter().filter(|p| p.is_preferred).map(|p| &p.file).collect();
    assert_eq!(preferred, [&other]);
    assert_eq!(workspace.preview(&folders[0]), None);
    wait(&session, "the new packs", |s| is_settled(s) && picture.lock().unwrap().count > count);
}

#[test]
fn missing_textures_can_be_found_on_the_map() {
    let workspace = workspace();
    search(&workspace, &[], Vec::new());
    let session = open(&workspace, &two_levels());
    session.resize(400.0, 300.0, 1.0);
    wait(&session, "the level", |s| s.phase == Phase::Ready);
    let groups = session.missing();
    let mut places = groups.iter().flat_map(|g| &g.textures).flat_map(|t| &t.places);
    let place = places.find(|place| place.position.is_some()).unwrap();
    let other = session.info().levels.iter().find(|l| l.index != place.level).unwrap().index;
    session.select_level(other);
    session.reveal(place.level, place.position);
    assert_eq!(session.status().level, Some(place.level));
    let (cell, expected) =
        (session.cell(Vec2::new(200.0, 150.0)).unwrap(), place.position.unwrap());
    assert!((cell.x * 256.0 - expected.x).abs() < 1e-6);
    assert!((cell.y * 256.0 - expected.y).abs() < 1e-6);
    let scale = session.status().scale;
    session.reveal(other, None);
    assert_eq!((session.status().level, session.status().scale), (Some(other), scale));

    let (_folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let count = |groups: &[macdraft_core::report::MissingGroup]| {
        groups.iter().map(|group| group.textures.len()).sum::<usize>()
    };
    wait(&session, "fewer missing textures", |_| count(&session.missing()) < count(&groups));
}

fn export(session: &Session, file: PathBuf, ppi: u32) -> ExportJob {
    let info = session.info();
    let area = Area { x: 0, y: 0, width: info.width, height: info.height };
    let options = ExportOptions { format: Format::Png, ppi, area, overwrite: false };
    let level = session.status().level.unwrap();
    session.export(ExportRequest { level, grid: false, options, file }, || ()).unwrap()
}

#[test]
fn exports_run_in_the_background() {
    let workspace = workspace();
    let (folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let map = fixtures::sample_map();
    let session = open(&workspace, &map);
    let file = |name: &str| folder.path().join(name);
    let both = [export(&session, file("a.png"), 40), export(&session, file("b.png"), 40)];
    for job in &both {
        job.wait();
        assert_eq!(job.state(), ExportState::Finished);
    }
    let image = fs::read(file("a.png")).unwrap();
    assert!(image == fs::read(file("b.png")).unwrap());

    // The command line gives the same file.
    fs::write(file("map.dungeondraft_map"), map.to_string()).unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_macdraft"));
    command.args(["map", "export", "--ppi", "40", "--packs"]).arg(folder.path());
    command.arg(file("map.dungeondraft_map")).arg("-o").arg(file("c.png"));
    command.output().unwrap();
    assert!(image == fs::read(file("c.png")).unwrap());

    let again = export(&session, file("a.png"), 40);
    again.wait();
    assert!(matches!(again.state(), ExportState::Failed(_)), "the file exists");
}

#[test]
fn a_cancelled_export_leaves_no_file() {
    let workspace = workspace();
    let (folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let session = open(&workspace, &fixtures::sample_map());
    let target = tempfile::tempdir().unwrap();
    let job = export(&session, target.path().join("a.png"), 2000);
    job.cancel();
    // Closing the window does not harm a running export.
    drop(session);
    job.wait();
    assert_eq!(job.state(), ExportState::Cancelled);
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
    drop(folder);
}
