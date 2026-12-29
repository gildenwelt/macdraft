//! Sessions with a window that only remembers its last picture.

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use macdraft_app::{
    back_up, backup_file, Brush, BuildingShape, ExportJob, ExportRequest, ExportState, Grip, Kind,
    LevelExport, Output, PackFolder, PatternShape, Phase, PrefabProblem, PrefabShelf, RoofMode,
    RoofType, Scope, Session, Settings, Status, WaterShape, Workspace,
};
use macdraft_core::edit::{LineStyle, PortalProperty, Property, RoofShading, TerrainSwitch};
use macdraft_core::edit::{Order, WaterStyle, LIGHT_SHAPES};
use macdraft_core::map::{MapFile, RoofKind};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::{Color, Vec2};
use macdraft_fixtures as fixtures;
use macdraft_render::{Area, Composition, ExportOptions, Filter, Format, Frame, Presented};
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
    Workspace::new(1 << 30, Settings::open(None), || ())
}

fn open(workspace: &Workspace, map: &Value) -> Session {
    let map = MapFile::from_bytes(map.to_string().as_bytes()).unwrap();
    Session::new(workspace, Arc::new(map), None, || ())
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

/// The pixels of a picture drawn after everything before has settled. Two pictures are waited
/// for, because the first may have been begun earlier.
fn fresh_pixels(session: &Session, picture: &Arc<Mutex<Picture>>) -> Vec<u8> {
    for _ in 0..2 {
        let count = picture.lock().unwrap().count;
        session.redraw();
        let start = Instant::now();
        while picture.lock().unwrap().count == count {
            assert!(start.elapsed() < Duration::from_secs(60), "no new picture");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    picture.lock().unwrap().pixels.clone()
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
    let Status { level, below, composition, .. } = session.status();
    let level = level.unwrap();
    let levels = vec![LevelExport { level, below, file }];
    let request = ExportRequest { levels, composition, grid: false, options, universal_vtt: false };
    session.export(request, || ()).unwrap()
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

    // JPEG, from the window and from the command line.
    let jpeg = file("d.jpg");
    let info = session.info();
    let area = Area { x: 0, y: 0, width: info.width, height: info.height };
    let options = ExportOptions { format: Format::Jpeg(70), ppi: 40, area, overwrite: false };
    let Status { level, composition, .. } = session.status();
    let levels = vec![LevelExport { level: level.unwrap(), below: None, file: jpeg.clone() }];
    let request = ExportRequest { levels, composition, grid: false, options, universal_vtt: false };
    let job = session.export(request, || ()).unwrap();
    job.wait();
    assert_eq!(job.state(), ExportState::Finished);
    let pixels = macdraft_render::decode_picture(&fs::read(&jpeg).unwrap()).unwrap();
    assert_eq!((pixels.width, pixels.height), (info.width * 40, info.height * 40));
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_macdraft"));
    command.args(["map", "export", "--ppi", "40", "--quality", "70", "--packs"]);
    command.arg(folder.path()).arg(file("map.dungeondraft_map")).arg("-o").arg(file("e.jpeg"));
    command.output().unwrap();
    assert!(fs::read(&jpeg).unwrap() == fs::read(file("e.jpeg")).unwrap());

    let again = export(&session, file("a.png"), 40);
    again.wait();
    assert!(matches!(again.state(), ExportState::Failed(_)), "the file exists");
}

/// Standard Base64, as Universal VTT files hold their image.
fn from_base64(text: &str) -> Vec<u8> {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let values: Vec<u32> = text
        .bytes()
        .filter(|b| *b != b'=')
        .map(|b| DIGITS.iter().position(|d| *d == b).unwrap() as u32)
        .collect();
    let mut bytes = Vec::new();
    for chunk in values.chunks(4) {
        let group = chunk.iter().enumerate().fold(0, |group, (i, v)| group | v << (18 - 6 * i));
        bytes.extend(group.to_be_bytes()[1..chunk.len()].iter());
    }
    bytes
}

#[test]
fn a_universal_vtt_file_holds_the_image_and_the_walls() {
    let workspace = workspace();
    let (folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let map = fixtures::sample_map();
    let session = open(&workspace, &map);
    let info = session.info();
    let area = Area { x: 1, y: 0, width: info.width - 1, height: info.height };
    let Status { level, composition, .. } = session.status();
    let read = |format: Format, name: &str| {
        let file = folder.path().join(name);
        let options = ExportOptions { format, ppi: 40, area, overwrite: false };
        let levels = vec![LevelExport { level: level.unwrap(), below: None, file: file.clone() }];
        let request =
            ExportRequest { levels, composition, grid: false, options, universal_vtt: true };
        let job = session.export(request, || ()).unwrap();
        job.wait();
        assert_eq!(job.state(), ExportState::Finished);
        let text = fs::read_to_string(&file).unwrap();
        let vtt: Value = serde_json::from_str(&text).unwrap();
        let image = from_base64(vtt["image"].as_str().unwrap());
        let pixels = macdraft_render::decode_picture(&image).unwrap();
        assert_eq!((pixels.width, pixels.height), ((info.width - 1) * 40, info.height * 40));
        (text, vtt, image)
    };
    let (text, vtt, png) = read(Format::Png, "a.dd2vtt");
    assert!(png.starts_with(b"\x89PNG"));
    assert_eq!(vtt["resolution"]["map_origin"]["x"], 1);
    assert_eq!(vtt["resolution"]["pixels_per_grid"], 40);
    assert!(!vtt["line_of_sight"].as_array().unwrap().is_empty());
    assert_eq!(vtt["portals"].as_array().unwrap().len(), 2);
    assert_eq!(vtt["lights"].as_array().unwrap().len(), 1);
    let (_, _, webp) = read(Format::WebpLossless, "b.dd2vtt");
    assert!(webp.starts_with(b"RIFF"));
    let (_, _, jpeg) = read(Format::Jpeg(80), "d.dd2vtt");
    assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF, 0xE0]), "JFIF, as tabletops expect");
    let names: Vec<_> =
        fs::read_dir(folder.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(!names.iter().any(|n| n.to_string_lossy().starts_with(".macdraft-")), "{names:?}");

    // The command line gives the same file.
    fs::write(folder.path().join("map.dungeondraft_map"), map.to_string()).unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_macdraft"));
    command.args(["map", "export", "--vtt", "--ppi", "40", "--crop"]);
    command.arg(format!("1,0,{},{}", info.width - 1, info.height)).arg("--packs");
    command.arg(folder.path()).arg(folder.path().join("map.dungeondraft_map"));
    command.arg("-o").arg(folder.path().join("c.dd2vtt"));
    let output = command.output().unwrap();
    let cli = fs::read_to_string(folder.path().join("c.dd2vtt"));
    assert!(cli.is_ok(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(text == cli.unwrap());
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

#[test]
fn each_level_has_its_own_level_below() {
    let workspace = workspace();
    let (_folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let session = open(&workspace, &two_levels());
    let picture = attach(&session);
    session.resize(300.0, 200.0, 1.0);
    let pixels = |what: &str, below: Option<u32>| {
        wait(&session, what, |s| is_settled(s) && s.below == below);
        fresh_pixels(&session, &picture)
    };
    session.select_level(1);
    let alone = pixels("the level alone", None);
    assert!(session.status().missing_fonts.is_empty());
    // A level that was never visible is examined in the background.
    assert!(session.not_drawn(0).is_empty());
    let begin = std::time::Instant::now();
    while session.not_drawn(0).get("replaced_fonts") != Some(&1) {
        assert!(begin.elapsed().as_secs() < 60);
        std::thread::sleep(Duration::from_millis(2));
    }
    session.set_below(Some(0));
    let both = pixels("both levels", Some(0));
    assert_eq!(session.status().level, Some(1));
    assert_eq!(session.status().missing_fonts, ["Serif"], "both levels are reported");
    assert!(session.not_drawn(1).is_empty());
    let is_open = fixtures::empty_map()["world"]["levels"]["0"]["terrain"]["enabled"] == false;
    assert_eq!(both != alone, is_open, "a level with ground hides the other one");
    session.set_composition(Composition { opacity: 0.5, ..Default::default() });
    assert!(pixels("a transparent level", Some(0)) != both);

    // Impossible choices change nothing.
    session.set_below(Some(1));
    session.set_below(Some(99));
    assert_eq!(session.status().below, Some(0));
    session.select_level(0);
    pixels("the other level", None);
    for _ in 0..20 {
        session.step_level(1);
        session.step_level(-1);
        session.set_below(Some(1));
        session.set_below(None);
    }
    session.select_level(1);
    assert!(pixels("the first choice", Some(0)) != both);
    session.set_composition(Composition::default());
    assert!(pixels("the usual numbers", Some(0)) == both);
    session.set_below(None);
    assert!(pixels("the level alone again", None) == alone);
    session.set_below(Some(0));
    let missing = wait(&session, "both again", is_settled).missing.len();
    search(&workspace, &[], Vec::new());
    wait(&session, "without packs", |s| is_settled(s) && s.missing.len() > missing);
    assert_eq!(session.status().below, Some(0));
}

#[test]
fn two_levels_are_exported_like_on_the_command_line() {
    let workspace = workspace();
    let (folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let session = open(&workspace, &two_levels());
    let file = |name: &str| folder.path().join(name);
    session.select_level(1);
    session.set_below(Some(0));
    let filter = Filter::Sepia;
    session.set_composition(Composition {
        brightness: 0.4,
        blur: 0.5,
        opacity: 0.7,
        filter,
        ..Default::default()
    });
    let job = export(&session, file("a.png"), 40);
    job.wait();
    assert_eq!(job.state(), ExportState::Finished);
    fs::write(file("map.dungeondraft_map"), two_levels().to_string()).unwrap();
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_macdraft"));
    command.args(["map", "export", "--ppi", "40", "--level", "1", "--below", "0"]);
    command.args(["--brightness", "40", "--blur", "50", "--opacity", "70", "--filter", "sepia"]);
    command.arg("--packs").arg(folder.path()).arg(file("map.dungeondraft_map"));
    command.arg("-o").arg(file("b.png")).output().unwrap();
    assert!(fs::read(file("a.png")).unwrap() == fs::read(file("b.png")).unwrap());
}

#[test]
fn a_map_appears_as_it_was_left() {
    let folder = tempfile::tempdir().unwrap();
    let open = |levels: &Value| {
        let settings = Settings::open(Some(folder.path().to_owned()));
        let workspace = Workspace::new(1 << 30, settings, || ());
        let map = MapFile::from_bytes(levels.to_string().as_bytes()).unwrap();
        let session = Session::new(&workspace, Arc::new(map), Some("/a map".into()), || ());
        (workspace, session)
    };
    let usual = Session::new(
        &workspace(),
        Arc::new(MapFile::from_bytes(two_levels().to_string().as_bytes()).unwrap()),
        None,
        || (),
    );
    usual.resize(400.0, 300.0, 2.0);
    let (workspace, session) = open(&two_levels());
    session.resize(400.0, 300.0, 2.0);
    assert_eq!(session.status(), usual.status(), "nothing is known at first");

    let composition = Composition { blur: 0.25, light: false, ..Default::default() };
    session.select_level(1);
    session.set_below(Some(0));
    session.set_grid(true);
    session.set_composition(composition);
    session.zoom(3.0, Vec2::new(30.0, 40.0));
    let middle = |session: &Session, x, y| session.cell(Vec2::new(x, y)).unwrap();
    let (before, cell) = (session.status(), middle(&session, 200.0, 150.0));
    drop(session);
    workspace.settings().save();

    let (_workspace, session) = open(&two_levels());
    // Another size and another density, but the same place.
    session.resize(100.0, 60.0, 1.0);
    let after = session.status();
    assert_eq!((after.level, after.below, after.grid), (Some(1), Some(0), true));
    assert_eq!(after.composition, composition);
    assert!((after.scale * 2.0 - before.scale).abs() < 1e-9);
    let again = middle(&session, 50.0, 30.0);
    assert!((again.x - cell.x).abs() < 1e-6 && (again.y - cell.y).abs() < 1e-6);

    // The levels have changed meanwhile.
    let (_workspace, session) = open(&fixtures::sample_map());
    assert_eq!((session.status().level, session.status().below), (Some(0), None));

    // Nonsense does no harm.
    let nonsense = r#"{"/a map": {"level": 9, "place": {"x": 1e300, "y": -5, "scale": -1},
        "below": {"0": 0, "1": 5}, "composition": {"blur": 1e99, "filter": "?"}}}"#;
    fs::write(folder.path().join("maps.json"), nonsense).unwrap();
    let (_workspace, session) = open(&two_levels());
    session.resize(400.0, 300.0, 1.0);
    let status = session.status();
    assert!(status.level.is_some() && status.below.is_none() && status.scale > 0.0);
    assert_eq!(status.composition.blur, 1.0);
}

#[test]
fn a_part_of_the_map_is_chosen_with_the_pointer() {
    let workspace = workspace();
    workspace.set_packs(Vec::new(), Vec::new());
    let session = open(&workspace, &fixtures::empty_map());
    let picture = attach(&session);
    let (width, height) = (session.info().width, session.info().height);
    assert!(width >= 3 && height >= 2);
    let side = 40.0;
    session.resize(side * f64::from(width), side * f64::from(height), 1.0);
    // The map is a little smaller than the window.
    let at = |x: f64, y: f64| {
        let corner = session.cell(Vec2::new(60.0, 60.0)).unwrap();
        let cell = session.status().scale * 256.0;
        Vec2::new(60.0 + (x - corner.x) * cell, 60.0 + (y - corner.y) * cell)
    };
    let choose = |from: (f64, f64), to: (f64, f64)| {
        session.begin_area(at(from.0, from.1));
        session.extend_area(at(to.0, to.1))
    };
    assert_eq!(choose((0.5, 0.5), (1.5, 1.5)), None, "nothing is being chosen");
    let pixels = || {
        std::thread::sleep(Duration::from_millis(50));
        wait(&session, "a picture", is_settled);
        fresh_pixels(&session, &picture)
    };
    let plain = pixels();
    let before = session.status();
    session.start_choosing(None);
    let area = |x, y, width, height| Some(Area { x, y, width, height });
    for (from, to) in [((1.2, 0.3), (2.6, 1.1)), ((2.6, 1.1), (1.2, 0.3)), ((1.2, 1.1), (2.6, 0.3))]
    {
        assert_eq!(choose(from, to), area(1, 0, 2, 2));
    }
    assert_eq!(choose((1.5, 0.5), (1.5, 0.5)), area(1, 0, 1, 1));
    assert_eq!(choose((-50.0, 0.5), (900.0, 0.6)), area(0, 0, width, 1));
    assert_eq!(choose((-50.0, 0.5), (-9.0, 0.6)), None, "beside the map");
    choose((0.5, 0.5), (0.6, 0.6));
    assert_ne!(pixels(), plain);
    session.stop_choosing();
    assert!(pixels() == plain);
    assert_eq!(session.status(), before);
}

#[test]
fn several_levels_are_exported_at_once() {
    let workspace = workspace();
    let (folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    let session = open(&workspace, &two_levels());
    let file = |name: &str| folder.path().join(name);
    let start = |levels: &[(u32, &str)], ppi| {
        let levels = levels.iter();
        let levels = levels.map(|(level, name)| LevelExport {
            level: *level,
            below: None,
            file: file(name),
        });
        let info = session.info();
        let area = Area { x: 0, y: 0, width: info.width, height: info.height };
        let request = ExportRequest {
            levels: levels.collect(),
            composition: Default::default(),
            grid: false,
            options: ExportOptions { format: Format::Png, ppi, area, overwrite: true },
            universal_vtt: false,
        };
        let job = session.export(request, || ()).unwrap();
        job.wait();
        job.state()
    };
    assert_eq!(start(&[(0, "0.png"), (1, "1.png")], 40), ExportState::Finished);
    assert_eq!(start(&[(0, "only0.png")], 40), ExportState::Finished);
    assert_eq!(start(&[(1, "only1.png")], 40), ExportState::Finished);
    assert!(fs::read(file("0.png")).unwrap() == fs::read(file("only0.png")).unwrap());
    assert!(fs::read(file("1.png")).unwrap() == fs::read(file("only1.png")).unwrap());
    // What is finished stays, and the message names the file.
    let state = start(&[(0, "kept.png"), (1, "gone/1.png"), (0, "never.png")], 40);
    assert!(matches!(state, ExportState::Failed(text) if text.starts_with("1.png: ")));
    assert!(file("kept.png").exists() && !file("never.png").exists());
}

#[test]
fn a_window_measures_itself() {
    let workspace = workspace();
    workspace.set_packs(Vec::new(), Vec::new());
    let session = open(&workspace, &fixtures::sample_map());
    attach(&session);
    session.resize(100.0, 80.0, 1.0);
    wait(&session, "a picture", |_| session.performance().opening.is_some());
    assert_eq!(session.performance().pictures, 0, "only if it is wanted");
    session.set_measuring(true);
    session.redraw();
    wait(&session, "a measured picture", |_| session.performance().pictures > 0);
    let found = session.performance();
    assert!(found.opening.unwrap() > 0.0 && found.mean > 0.0 && found.longest >= found.mean);
}

/// A file with a single colour.
fn image(color: [u8; 3]) -> Vec<u8> {
    let mut file = std::io::Cursor::new(Vec::new());
    let image = image::RgbImage::from_pixel(64, 64, image::Rgb(color));
    image.write_to(&mut file, image::ImageFormat::Png).unwrap();
    file.into_inner()
}

#[test]
fn missing_textures_can_be_replaced() {
    let folder = tempfile::tempdir().unwrap();
    let (red, blue) = (image([250, 0, 0]), image([0, 0, 250]));
    let files = [
        ("textures/terrain/red.png", red.as_slice()),
        ("textures/terrain/blue.png", &blue),
        ("textures/terrain/damaged.png", b"damaged"),
    ];
    let packs = folder.path().join("packs");
    fs::create_dir(&packs).unwrap();
    fs::write(packs.join("a.dungeondraft_pack"), fixtures::pack("Other", "1", &files)).unwrap();
    let missing = TextureRef::new("res://textures/terrain/terrain_red.png");
    let chosen = |name: &str| {
        Some(TextureRef::new(format!("res://packs/Other/textures/terrain/{name}.png")))
    };
    let mut map = fixtures::empty_map();
    let level = &mut map["world"]["levels"]["0"];
    level["terrain"]["enabled"] = true.into();
    level["terrain"]["texture_1"] = missing.path().into();
    let file = folder.path().join("map.dungeondraft_map");
    fs::write(&file, map.to_string()).unwrap();

    let open = || {
        let settings = Settings::open(Some(folder.path().join("settings")));
        let workspace = Workspace::new(1 << 30, settings, || ());
        workspace.set_packs(vec![packs.clone()], Vec::new());
        let map = Arc::new(MapFile::open(&file).unwrap());
        let session = Session::new(&workspace, map, Some("/a map".into()), || ());
        let picture = attach(&session);
        session.resize(96.0, 64.0, 1.0);
        session.fit();
        (workspace, session, picture)
    };
    let (workspace, session, picture) = open();
    let shows = |session: &Session, picture: &Arc<Mutex<Picture>>, channel: usize| {
        wait(session, "the colour", |status| {
            let pixels = &picture.lock().unwrap().pixels;
            let middle = pixels.get(pixels.len() / 2 + 48 * 4..).unwrap_or_default();
            let is_color = middle.len() > 4
                && (0..3).all(|i| if i == channel { middle[i] > 200 } else { middle[i] < 50 });
            is_settled(status) && is_color
        })
    };
    wait(&session, "a placeholder", |s| is_settled(s) && s.missing == [missing.path()]);

    let choices = session.choices(&missing, "", None);
    assert_eq!(choices.textures.len(), 3);
    assert_eq!(Some(&choices.textures[0].texture), chosen("red").as_ref());
    let preview = |name| workspace.texture_preview(&chosen(name).unwrap());
    assert_eq!(preview("red"), preview("red"));
    assert!(preview("red").unwrap().starts_with(b"\x89PNG") && preview("damaged").is_none());

    // Trying shows the texture at once, but keeps nothing.
    session.try_replacement(missing.clone(), chosen("damaged"));
    wait(&session, "a damaged image", |s| is_settled(s) && s.failed.len() == 1);
    session.try_replacement(missing.clone(), chosen("red"));
    let status = shows(&session, &picture, 0);
    assert!(status.missing.is_empty() && status.failed.is_empty(), "{status:?}");
    assert!(session.missing().is_empty());
    session.discard_replacement();
    wait(&session, "a placeholder", |s| is_settled(s) && s.missing == [missing.path()]);
    assert!(session.replaced().is_empty() && session.missing().len() == 1);
    session.try_replacement(missing.clone(), chosen("blue"));
    shows(&session, &picture, 2);
    session.keep_replacement();
    session.discard_replacement();
    assert_eq!(Some(&session.replaced()[0].chosen), chosen("blue").as_ref());

    // The export shows the same as the command line.
    let (a, b) = (folder.path().join("a.png"), folder.path().join("b.png"));
    let job = export(&session, a.clone(), 16);
    job.wait();
    assert_eq!(job.state(), ExportState::Finished);
    let run = |replacement: String, output: &PathBuf| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_macdraft"));
        command.args(["map", "export", "--ppi", "16", "--replace", &replacement]);
        command.arg("--packs").arg(&packs).arg(&file).arg("-o").arg(output);
        command.output().unwrap().status.code()
    };
    let blue = chosen("blue").unwrap();
    assert_eq!(run(format!("{}={}", missing.path(), blue.path()), &b), Some(0));
    assert!(fs::read(&a).unwrap() == fs::read(&b).unwrap());
    for wrong in ["nonsense".into(), format!("res://unused.png={}", blue.path())] {
        assert_eq!(run(wrong, &folder.path().join("c.png")), Some(2));
    }

    // The choice is still there the next time, and can be taken back.
    drop(session);
    workspace.settings().save();
    let (_workspace, session, picture) = open();
    shows(&session, &picture, 2);
    session.try_replacement(missing.clone(), None);
    session.keep_replacement();
    wait(&session, "a placeholder", |s| is_settled(s) && s.missing == [missing.path()]);
    assert_eq!(fs::read(&file).unwrap(), map.to_string().as_bytes());
}

/// A map of 3 x 2 cells with two red squares of a quarter cell, in the middle of cells, and a
/// level above. A window shows it with 64 pixels per cell.
fn editable() -> (TempDir, Workspace, Session, Arc<Mutex<Picture>>) {
    editable_with(|_| Settings::open(None))
}

/// Like [`editable`], with settings that may be kept in the folder.
fn editable_with(
    settings: impl FnOnce(&std::path::Path) -> Settings,
) -> (TempDir, Workspace, Session, Arc<Mutex<Picture>>) {
    let folder = tempfile::tempdir().unwrap();
    let red = image([250, 0, 0]);
    let files = [("textures/objects/red.png", red.as_slice())];
    fs::write(folder.path().join("a.dungeondraft_pack"), fixtures::pack("Other", "1", &files))
        .unwrap();
    let object = |x: i32, id: &str| {
        serde_json::json!({
            "position": format!("Vector2( {x}, 128 )"), "rotation": 0, "scale": "Vector2( 1, 1 )",
            "mirror": false, "texture": "res://packs/Other/textures/objects/red.png",
            "layer": 100, "shadow": false, "block_light": false, "node_id": id
        })
    };
    let mut map = two_levels();
    map["world"]["levels"]["0"] = fixtures::empty_map()["world"]["levels"]["0"].clone();
    map["world"]["levels"]["0"]["objects"] = vec![object(128, "20"), object(384, "21")].into();
    map["world"]["next_node_id"] = "22".into();
    let workspace = Workspace::new(1 << 30, settings(folder.path()), || ());
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let session = open(&workspace, &map);
    let picture = attach(&session);
    session.resize(192.0, 128.0, 1.0);
    session.select_level(0);
    session.zoom_by(0.25 / session.status().scale);
    wait(&session, "a picture", is_settled);
    (folder, workspace, session, picture)
}

fn red_at(session: &Session, picture: &Arc<Mutex<Picture>>, expected: &[(usize, usize)]) {
    let cells = [(32, 32), (96, 32), (160, 32), (32, 96), (96, 96), (160, 96)];
    wait(session, "the squares", |status| {
        let pixels = &picture.lock().unwrap().pixels;
        let is_red = |(x, y): (usize, usize)| {
            let at = (y * 192 + x) * 4;
            pixels.len() == 192 * 128 * 4 && pixels[at] > 200 && pixels[at + 1] < 50
        };
        is_settled(status) && cells.iter().all(|at| is_red(*at) == expected.contains(at))
    });
}

fn at(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

#[test]
fn map_settings_and_levels_change() {
    use macdraft_core::edit::{GridStyle, Wear};
    let workspace = workspace();
    let session = open(&workspace, &fixtures::sample_map());
    let original = session.text().unwrap();
    let red = Color { a: 255, r: 200, g: 10, b: 10 };
    assert_eq!(session.map_look().grid_style, Some(GridStyle::Dotted));
    assert_eq!(session.grid_palette().len(), 4);
    assert!(session.set_grid_style(GridStyle::Dashes));
    assert!(session.set_grid_color(red));
    assert!(session.set_building_wear(Some(Wear::Noise)));
    assert!(session.set_ambient_light(red));
    assert!(session.rename_level(0, "Cellar"));
    assert!(!session.rename_level(0, "Cellar"), "nothing changes");
    let look = session.map_look();
    assert_eq!(
        (look.grid_style, look.grid_color, look.wear),
        (Some(GridStyle::Dashes), red, Some(Some(Wear::Noise)))
    );
    assert_eq!(session.ambient_light(), Some(red));
    assert_eq!(session.info().levels[0].label, "Cellar");
    for _ in 0..5 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);

    let (text, shown) = session.with_new_level("Attic", None, false).unwrap();
    let two = MapFile::from_bytes(text.as_bytes()).unwrap();
    assert_eq!((two.world.levels.len(), shown), (2, 1), "the shown level moved down");
    let (_, shown) = session.with_new_level("Attic", Some(0), true).unwrap();
    assert_eq!(shown, 0, "the new level is shown");
    assert!(session.without_level(0).is_err(), "the last level stays");
    let session = open(&workspace, &serde_json::from_str(&text).unwrap());
    session.select_level(1);
    let (text, shown) = session.with_level_order(&[1, 0]).unwrap();
    let swapped = MapFile::from_bytes(text.as_bytes()).unwrap();
    assert_eq!((swapped.world.levels[0].label.as_str(), shown), ("Ground", 0));
    let (text, shown) = session.without_level(1).unwrap();
    let one = MapFile::from_bytes(text.as_bytes()).unwrap();
    assert_eq!((one.world.levels[0].label.as_str(), shown), ("Attic", 0));
}

#[test]
fn the_map_wizard_rolls_one_step_at_a_time() {
    use macdraft_core::generate::{Design, Wizard};
    let workspace = workspace();
    let (_folder, folders) = pack_folder();
    search(&workspace, &folders, Vec::new());
    // Large enough for rooms.
    let small = MapFile::from_bytes(fixtures::sample_map().to_string().as_bytes()).unwrap();
    let sides = macdraft_core::map::Sides { top: 8, bottom: 8, left: 8, right: 8 };
    let large = macdraft_core::map::resized(&small, sides).unwrap();
    let session = open(&workspace, &serde_json::from_str(&large).unwrap());
    let original = session.text().unwrap();
    let tileset = TextureRef::new(fixtures::texture("tilesets/smart/wood.png"));
    let wall = Some(TextureRef::new(fixtures::texture("walls/brick.png")));
    let wizard =
        Wizard { design: Design::Cave, boundary: 0, complexity: 0.5, density: 0.5, seed: 2 };
    assert!(session.generate_with(wizard, tileset.clone(), wall.clone()));
    let cave = session.text().unwrap();
    assert_ne!(cave, original);
    let floors = |text: String| {
        MapFile::from_bytes(text.as_bytes()).unwrap().world.levels[0].shapes.polygons.len()
    };
    assert_eq!(floors(cave.clone()), 0);
    assert!(session.generate(Design::Dungeon, 0, 0.5, 0.5, tileset, wall));
    assert!(floors(session.text().unwrap()) > 0);
    assert!(session.undo());
    assert_eq!(session.text().unwrap(), cave);
    assert!(session.undo());
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn objects_are_moved_with_the_pointer() {
    let (_folder, _workspace, session, picture) = editable();
    let original = session.text().unwrap();
    red_at(&session, &picture, &[(32, 32), (96, 32)]);
    session.press(at(32.0, 32.0), false);
    assert_eq!(session.chosen().count, 1);
    session.drag(at(33.0, 32.0), false, false);
    assert!(!session.release(), "the hand was not quite still");
    assert_eq!(session.text().unwrap(), original);

    session.press(at(32.0, 32.0), false);
    session.drag(at(40.0, 50.0), false, false);
    session.drag(at(32.0, 96.0), false, false);
    red_at(&session, &picture, &[(32, 96), (96, 32)]);
    assert_eq!(session.text().unwrap(), original, "only the picture changes");
    assert_eq!(session.chosen().position, Some(at(0.5, 1.5)));
    assert!(session.release());
    assert!(session.text().unwrap().contains("Vector2( 128, 384 )"));
    red_at(&session, &picture, &[(32, 96), (96, 32)]);

    assert!(session.undo());
    red_at(&session, &picture, &[(32, 32), (96, 32)]);
    assert_eq!(session.text().unwrap(), original);
    assert!(!session.undo());
    assert!(session.redo() && !session.redo());
    red_at(&session, &picture, &[(32, 96), (96, 32)]);

    // Cancelled, and left for another level in the middle.
    let moved = session.text().unwrap();
    for leave in [false, true] {
        session.press(at(32.0, 96.0), false);
        session.drag(at(160.0, 96.0), false, false);
        red_at(&session, &picture, &[(160, 96), (96, 32)]);
        if leave {
            session.select_level(1);
            wait(&session, "the other level", is_settled);
            assert_eq!(session.chosen().count, 0);
            session.select_level(0);
        } else {
            session.cancel_editing();
        }
        assert!(!session.release());
        red_at(&session, &picture, &[(32, 96), (96, 32)]);
        assert_eq!(session.text().unwrap(), moved);
    }
}

#[test]
fn objects_are_chosen_with_the_pointer() {
    let (_folder, _workspace, session, _picture) = editable();
    let click = |x: f64, extend: bool| {
        session.press(at(x, 32.0), extend);
        assert!(!session.release());
        session.chosen().count
    };
    assert_eq!((click(32.0, false), click(96.0, true)), (1, 2));
    assert_eq!(click(96.0, true), 1);
    assert_eq!(click(160.0, true), 1, "nothing there");
    assert_eq!(click(160.0, false), 0);
    let frame = |extend: bool, to: f64| {
        session.press(at(2.0, 2.0), extend);
        session.drag(at(to, 60.0), false, false);
        let count = session.chosen().count;
        assert!(!session.release());
        assert_eq!(session.chosen().count, count);
        count
    };
    assert_eq!((frame(false, 60.0), frame(false, 190.0), frame(false, 20.0)), (1, 2, 0));
    session.choose_all();
    assert_eq!(session.chosen().count, 2);
    assert_eq!(click(32.0, false), 1, "a click on one of several");
    session.cancel_editing();
    assert_eq!(session.chosen().count, 0);
    // While a part for the export is chosen, nothing can be edited.
    session.start_choosing(None);
    assert_eq!(click(32.0, false), 0);
}

#[test]
fn handles_turn_and_scale() {
    let (_folder, _workspace, session, _picture) = editable();
    session.press(at(32.0, 32.0), false);
    session.release();
    // The square has 16 pixels.
    assert_eq!(session.grip(at(40.0, 40.0)), Grip::Scale);
    assert_eq!(session.grip(at(32.0, 0.0)), Grip::Turn);
    assert_eq!(session.grip(at(32.0, 90.0)), Grip::Nothing);
    session.press(at(40.0, 40.0), false);
    session.drag(at(48.0, 48.0), false, false);
    assert_eq!(session.chosen().scale, Some(2.0));
    assert!(session.release());
    session.press(at(32.0, -8.0), false);
    for x in [60.0, 70.0] {
        session.drag(at(x, 2.0), true, false);
    }
    assert!(session.release());
    let rotation = session.chosen().rotation.unwrap();
    assert!((rotation - 45.0).abs() < 1e-3 || (rotation - 60.0).abs() < 1e-3, "{rotation}");
    assert_eq!(session.chosen().position, Some(at(0.5, 0.5)));
}

#[test]
fn commands_change_the_chosen_objects() {
    let (_folder, _workspace, session, picture) = editable();
    let original = session.text().unwrap();
    assert!(!session.delete_chosen() && !session.mirror_chosen(), "nothing is chosen");
    session.press(at(96.0, 32.0), false);
    session.release();
    assert!(session.shift_chosen(at(1.0, 0.0)));
    red_at(&session, &picture, &[(32, 32), (160, 32)]);
    assert!(session.place_chosen(Some(at(1.5, 1.5)), Some(90.0), Some(0.5)));
    let chosen = session.chosen();
    assert_eq!((chosen.position, chosen.scale), (Some(at(1.5, 1.5)), Some(0.5)));
    assert!(!session.place_chosen(Some(at(1.5, 1.5)), None, None), "it is there already");
    assert!(session.set_layer(700) && !session.set_layer(700) && session.set_shadow(true));
    assert!(session.mirror_chosen() && session.reorder_chosen(Order::Back));
    assert!(session.layers().iter().any(|(layer, _)| *layer == 700));
    assert!(session.duplicate_chosen());
    assert_eq!(session.chosen().position, Some(at(2.0, 2.0)));
    session.choose_all();
    let chosen = session.chosen();
    assert_eq!((chosen.count, chosen.layer, chosen.position), (3, None, None));
    assert!(session.delete_chosen());
    red_at(&session, &picture, &[]);
    assert_eq!(session.chosen().count, 0);
    // A change of another level is shown when it is taken back.
    session.select_level(1);
    let mut steps = 0;
    while session.undo() {
        steps += 1;
    }
    assert_eq!((steps, session.status().level), (8, Some(0)));
    assert_eq!(session.text().unwrap(), original);
    red_at(&session, &picture, &[(32, 32), (96, 32)]);
}

#[test]
fn a_saved_map_shows_the_same() {
    let (folder, workspace, session, picture) = editable();
    let file = folder.path().join("a.dungeondraft_map");
    let original = session.text().unwrap();
    fs::write(&file, &original).unwrap();
    session.choose_all();
    assert!(session.shift_chosen(at(0.0, 1.0)));
    back_up(&file).unwrap();
    fs::write(&file, session.text().unwrap()).unwrap();
    session.cancel_editing();
    red_at(&session, &picture, &[(32, 96), (96, 96)]);
    let expected = picture.lock().unwrap().pixels.clone();
    assert_eq!(fs::read_to_string(backup_file(&file)).unwrap(), original);

    let map = Arc::new(MapFile::open(&file).unwrap());
    let again = Session::new(&workspace, map, None, || ());
    let picture = attach(&again);
    again.resize(192.0, 128.0, 1.0);
    again.select_level(0);
    again.zoom_by(0.25 / again.status().scale);
    red_at(&again, &picture, &[(32, 96), (96, 96)]);
    assert!(picture.lock().unwrap().pixels == expected);
}

#[test]
fn new_objects_are_placed_with_the_pointer() {
    let (folder, workspace, session, picture) = editable();
    // A pack that the map does not know yet.
    let red = image([250, 0, 0]);
    let files = [
        ("textures/objects/new.png", red.as_slice()),
        ("textures/objects/colorable/cloth.png", &red),
    ];
    let pack = fixtures::pack("Fresh", "1", &files);
    fs::write(folder.path().join("b.dungeondraft_pack"), pack).unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Objects, Scope::All, "", None, None).textures.len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    let names = |scope| {
        let found = session.textures(Kind::Objects, scope, "", None, None).textures;
        let name = |t: &TextureRef| t.path().rsplit('/').next().unwrap().to_owned();
        found.iter().map(|choice| name(&choice.texture)).collect::<Vec<_>>()
    };
    assert_eq!(names(Scope::Map), ["red.png"]);
    assert!(names(Scope::Recent).is_empty() && names(Scope::Favorites).is_empty());

    let original = session.text().unwrap();
    let texture =
        |path: &str| TextureRef::new(format!("res://packs/Fresh/textures/objects/{path}"));
    session.choose_all();
    session.start_placing(texture("new.png"));
    assert_eq!(session.chosen().count, 0);
    let brush = session.brush();
    assert!(!brush.is_colorable && brush.shadow && brush.layer == 100);
    session.set_brush(Brush { shadow: false, rotation: -90.0, ..brush });
    assert_eq!(session.brush().rotation, 270.0);

    // At the pointer it is paler than the others, and neither in the map nor in an export.
    session.hover(Some(at(34.0, 98.0)), false);
    let start = Instant::now();
    loop {
        let shown = picture.lock().unwrap().pixels[(98 * 192 + 34) * 4..][..3].to_vec();
        if shown[0] > 110 && shown[0] < 245 && shown[0] > shown[1] + 60 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{shown:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(session.text().unwrap(), original);
    let exported = |name: &str| {
        let file = folder.path().join(name);
        let job = export(&session, file.clone(), 16);
        job.wait();
        assert_eq!(job.state(), ExportState::Finished);
        fs::read(file).unwrap()
    };
    let with_ghost = exported("a.png");
    session.hover(None, false);
    assert!(with_ghost == exported("b.png"));
    red_at(&session, &picture, &[(32, 32), (96, 32)]);

    // A click on another object places one as well. The next click places one more.
    assert!(session.place(at(34.0, 98.0), false));
    assert!(session.text().unwrap().contains("Vector2( 136, 392 )"));
    assert!(!session.place(at(300.0, 98.0), false), "outside of the map");
    workspace.settings().set_snaps(true);
    session.press(at(150.0, 90.0), false);
    assert!(session.place(at(150.0, 90.0), false));
    assert!(session.text().unwrap().contains("Vector2( 640, 384 )"), "the middle of a cell");
    assert!(session.place(at(97.0, 97.0), true));
    assert!(session.text().unwrap().contains("Vector2( 388, 388 )"), "not snapped");
    session.hover(None, false);
    let all = [(32, 32), (96, 32), (32, 96), (96, 96), (160, 96)];
    red_at(&session, &picture, &all);
    assert_eq!(names(Scope::Map), ["new.png", "red.png"]);
    assert_eq!(names(Scope::Recent), ["new.png"]);
    let map = MapFile::from_bytes(session.text().unwrap().as_bytes()).unwrap();
    assert!(map.header.packs.iter().any(|pack| pack.id == "Fresh"));
    workspace.settings().set_favorite_object(texture("colorable/cloth.png"), true);
    assert_eq!(names(Scope::Favorites), ["cloth.png"]);

    // The colour belongs to those that can have one.
    let green = Color { a: 255, r: 0, g: 200, b: 0 };
    session.start_placing(texture("colorable/cloth.png"));
    assert!(session.brush().is_colorable);
    session.set_brush(Brush { color: green, ..session.brush() });
    assert!(session.place(at(160.0, 32.0), false));
    session.cancel_editing();
    assert_eq!(session.brush().texture, None);
    session.hover(Some(at(10.0, 10.0)), false);
    assert!(!session.place(at(10.0, 10.0), false), "nothing to place");
    session.press(at(160.0, 32.0), false);
    session.release();
    let chosen = session.chosen();
    assert_eq!((chosen.count, chosen.is_colorable, chosen.color), (1, true, Some(green)));
    session.choose_all();
    assert_eq!(session.chosen().color, Some(green), "the others have none");
    let white = Color { a: 255, r: 255, g: 255, b: 255 };
    assert!(session.set_color(white) && !session.set_color(white));
    assert_eq!(session.text().unwrap().matches("custom_color\"").count(), 1);

    let mut steps = 0;
    while session.undo() {
        steps += 1;
    }
    assert_eq!((steps, session.text().unwrap()), (5, original));
}

#[test]
fn moved_objects_snap_to_the_grid() {
    let (_folder, workspace, session, _picture) = editable();
    let drag = |to: Vec2, invert: bool| {
        session.press(at(32.0, 32.0), false);
        session.drag(to, false, invert);
        let position = session.chosen().position;
        session.cancel_editing();
        position
    };
    assert_eq!(drag(at(41.0, 32.0), false), Some(at(0.640625, 0.5)));
    assert_eq!(drag(at(41.0, 32.0), true), Some(at(0.5, 0.5)));
    assert_eq!(drag(at(51.0, 83.0), true), Some(at(1.0, 1.5)));
    workspace.settings().set_snaps(true);
    assert_eq!(drag(at(51.0, 83.0), false), Some(at(1.0, 1.5)));
    assert_eq!(drag(at(41.0, 32.0), true), Some(at(0.640625, 0.5)));
    // Several keep their distance.
    session.choose_all();
    session.press(at(32.0, 32.0), false);
    session.drag(at(32.0, 83.0), false, false);
    assert!(session.release());
    let text = session.text().unwrap();
    assert!(text.contains("Vector2( 128, 384 )") && text.contains("Vector2( 384, 384 )"));
}

/// The map of `editable` without objects, and textures for paths and walls.
fn drawable() -> (TempDir, Workspace, Session, Arc<Mutex<Picture>>) {
    let (folder, workspace, session, picture) = editable();
    let red = image([250, 0, 0]);
    let files = [("textures/paths/way.png", red.as_slice()), ("textures/walls/stone.png", &red)];
    let pack = fixtures::pack("Lines", "1", &files);
    fs::write(folder.path().join("b.dungeondraft_pack"), pack).unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Walls, Scope::All, "", None, None).textures.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    session.choose_all();
    assert!(session.delete_chosen());
    red_at(&session, &picture, &[]);
    (folder, workspace, session, picture)
}

fn line_texture(path: &str) -> TextureRef {
    TextureRef::new(format!("res://packs/Lines/textures/{path}"))
}

#[test]
fn walls_are_drawn_point_by_point() {
    let (_folder, workspace, session, picture) = drawable();
    let original = session.text().unwrap();
    session.start_placing(line_texture("walls/stone.png"));
    assert_eq!(session.brush().kind(), Kind::Walls);
    session.hover(Some(at(0.0, 32.0)), false);
    assert!(!session.finish_line() && !session.remove_last_point(), "nothing is drawn yet");
    assert!(!session.place(at(0.0, 32.0), false));
    assert!(!session.place(at(0.0, 32.0), false), "the same place counts once");
    assert!(session.is_drawing() && !session.finish_line(), "one point is no wall");
    session.hover(Some(at(190.0, 32.0)), false);
    let start = Instant::now();
    loop {
        let pixel = picture.lock().unwrap().pixels[(32 * 192 + 96) * 4..][..3].to_vec();
        // The unfinished wall lets the map shine through.
        if pixel[0] > 110 && pixel[0] < 245 && pixel[0] > pixel[1] + 60 {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "{pixel:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(session.text().unwrap(), original);
    session.place(at(120.0, 32.0), false);
    session.place(at(150.0, 90.0), false);
    assert!(session.remove_last_point());
    assert!(session.finish_line() && !session.is_drawing());
    assert!(session.text().unwrap().contains("PoolVector2Array( 0, 128, 480, 128 )"));
    session.hover(None, false);
    red_at(&session, &picture, &[(32, 32), (96, 32)]);
    let recent = session.textures(Kind::Walls, Scope::Recent, "", None, None);
    assert_eq!(recent.textures.len(), 1);
    assert_eq!(session.textures(Kind::Paths, Scope::Recent, "", None, None).textures.len(), 0);

    // The same texture stays. A click on the first point closes the line.
    workspace.settings().set_snaps(true);
    for point in [(33.0, 31.0), (95.0, 33.0), (97.0, 95.0)] {
        assert!(!session.place(at(point.0, point.1), false));
    }
    assert!(session.place(at(30.0, 34.0), true));
    let text = session.text().unwrap();
    assert!(text.contains("PoolVector2Array( 128, 128, 384, 128, 384, 384 )"));
    assert!(text.contains(r#""loop": true"#));

    session.place(at(10.0, 10.0), false);
    session.cancel_editing();
    assert!(!session.is_drawing() && session.brush().texture.is_some(), "only the line is gone");
    session.cancel_editing();
    assert_eq!(session.brush().texture, None);
    assert!(session.undo() && session.undo());
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn points_of_paths_are_changed() {
    let (_folder, _workspace, session, picture) = drawable();
    session.start_placing(line_texture("paths/way.png"));
    let brush = session.brush();
    assert!(brush.line.width > 1.0);
    let line = LineStyle { width: 200.0, smoothness: 0.0, ..brush.line.clone() };
    session.set_brush(Brush { line, ..brush });
    session.place(at(0.0, 32.0), false);
    session.place(at(190.0, 32.0), false);
    assert!(session.finish_line());
    session.cancel_editing();
    let original = session.text().unwrap();
    red_at(&session, &picture, &[(32, 32), (96, 32), (160, 32)]);

    // Pulling at a path that is not chosen opens a frame.
    session.press(at(96.0, 40.0), false);
    assert_eq!(session.chosen().count, 0);
    session.drag(at(100.0, 80.0), false, false);
    assert!(!session.release());
    assert_eq!(session.text().unwrap(), original);
    session.press(at(96.0, 40.0), false);
    session.release();
    let chosen = session.chosen();
    assert_eq!((chosen.count, chosen.paths, chosen.width), (1, 1, Some(200.0)));
    session.press(at(96.0, 40.0), false);
    // The line in the middle of the path is marked, so it must not be where pixels are read.
    session.drag(at(96.0, 98.0), false, false);
    red_at(&session, &picture, &[(32, 96), (96, 96), (160, 96)]);
    assert!(session.release() && session.undo());
    assert_eq!(session.text().unwrap(), original);

    // A second double click adds a point in the middle, which is then moved.
    assert!(!session.open_points(at(96.0, 40.0)));
    assert!(session.chosen().shows_points && session.grip(at(0.0, 32.0)) == Grip::Point);
    assert!(session.open_points(at(96.0, 40.0)));
    session.press(at(96.0, 32.0), false);
    session.drag(at(96.0, 84.0), false, false);
    red_at(&session, &picture, &[(32, 32), (160, 32), (96, 96)]);
    assert_eq!(session.text().unwrap().matches("384, 208").count(), 0, "not in the map yet");
    assert!(session.release());
    assert!(session.text().unwrap().contains("PoolVector2Array( 0, 0, 384, 208, 760, 0 )"));
    assert!(session.shift_chosen(at(0.0, 0.5)));
    assert!(session.text().unwrap().contains("384, 336"));
    assert!(session.chosen().shows_points);
    assert!(session.delete_chosen() && !session.delete_chosen(), "no point is chosen any more");
    session.press(at(0.0, 32.0), false);
    session.release();
    assert!(!session.delete_chosen(), "two points stay");
    session.cancel_editing();
    assert!(!session.chosen().shows_points && session.chosen().count == 1);

    assert!(session.set_property(&Property::Grow(true)) && session.set_layer(700));
    let chosen = session.chosen();
    assert_eq!((chosen.grow, chosen.layer), (Some(true), Some(700)));
    assert!(session.duplicate_chosen());
    session.choose_all();
    assert_eq!((session.chosen().paths, session.chosen().count), (2, 2));
    assert!(session.mirror_chosen());
    while session.undo() {}
    while session.redo() {}
    session.choose_all();
    assert!(session.delete_chosen());
    red_at(&session, &picture, &[]);
}

#[test]
fn doors_are_placed_moved_and_changed() {
    let (folder, workspace, session, _picture) = drawable();
    workspace.settings().set_snaps(false);
    let blue = image([0, 0, 250]);
    let files = [("textures/portals/door.png", blue.as_slice())];
    fs::write(folder.path().join("c.dungeondraft_pack"), fixtures::pack("Doors", "1", &files))
        .unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Portals, Scope::All, "", None, None).textures.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    session.start_placing(line_texture("walls/stone.png"));
    session.place(at(0.0, 32.0), false);
    session.place(at(190.0, 32.0), false);
    assert!(session.finish_line());
    session.cancel_editing();
    session.cancel_editing();
    let original = session.text().unwrap();

    // Doors go into walls, as wide as their image.
    let door = TextureRef::new("res://packs/Doors/textures/portals/door.png");
    session.start_placing(door.clone());
    assert_eq!(session.brush().kind(), Kind::Portals);
    assert!(!session.place(at(50.0, 60.0), false), "too far from the wall");
    assert!(session.place(at(50.0, 34.0), false));
    let text = session.text().unwrap();
    assert!(text.contains(r#""radius": 32"#) && text.contains(r#""wall_distance": 0.263158"#));
    assert!(!session.place(at(52.0, 34.0), false), "doors do not overlap");
    assert_eq!(session.textures(Kind::Portals, Scope::Map, "", None, None).textures.len(), 1);

    // Openings have the chosen width.
    session.start_placing(TextureRef::new(macdraft_core::edit::NO_TEXTURE));
    let brush = session.brush();
    let portal = macdraft_app::PortalStyle { width: 128.0, ..brush.portal.clone() };
    session.set_brush(Brush { portal, ..brush });
    assert!(session.place(at(120.0, 30.0), false));
    let text = session.text().unwrap();
    assert!(text.contains("res://textures/ui/null.png") && text.contains(r#""radius": 64"#));
    session.cancel_editing();

    // A door is chosen on its own, and moved along its wall.
    session.press(at(50.0, 32.0), false);
    assert!(!session.release());
    let chosen = session.chosen();
    let portal = chosen.portal.expect("the door is chosen");
    assert_eq!((portal.texture, portal.width, chosen.count), (Some(door), 64.0, 0));
    session.press(at(50.0, 32.0), false);
    session.drag(at(80.0, 33.0), false, false);
    assert!(session.release());
    assert!(session.text().unwrap().contains("Vector2( 320, 128 )"));
    assert!(session.set_portal(&PortalProperty::Flip(true)));
    assert!(session.chosen().portal.unwrap().flip);
    assert!(!session.shift_chosen(at(0.5, 0.0)), "the opening is in the way");
    assert!(session.shift_chosen(at(-0.5, 0.0)));
    assert!(session.text().unwrap().contains("Vector2( 192, 128 )"));
    assert!(session.delete_chosen());
    assert_eq!(session.chosen().portal, None);
    while session.undo() {
        if session.text().unwrap() == original {
            break;
        }
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn terrain_is_painted_in_one_step() {
    let folder = tempfile::tempdir().unwrap();
    let workspace = workspace();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let session = open(&workspace, &fixtures::empty_map());
    let _picture = attach(&session);
    session.resize(192.0, 128.0, 1.0);
    session.select_level(0);
    session.zoom_by(0.25 / session.status().scale);
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    let terrain = session.terrain().unwrap();
    assert_eq!(terrain.slots.len(), 4);
    assert!(terrain.is_readable && terrain.visible && terrain.painting.is_none());
    assert!(!terrain.slots[1].used);
    assert!(!session.start_painting(4));
    assert!(session.start_painting(1));
    assert_eq!(session.terrain().unwrap().painting, Some(1));

    // The stroke shows at once, the map changes when it ends.
    session.press(at(96.0, 64.0), false);
    std::thread::sleep(Duration::from_millis(60));
    session.hold();
    session.drag(at(110.0, 64.0), false, false);
    assert_eq!(session.text().unwrap(), original);
    assert!(session.release());
    assert_ne!(session.text().unwrap(), original);
    assert!(session.terrain().unwrap().slots[1].used);
    assert!(session.undo());
    assert_eq!(session.text().unwrap(), original);
    assert!(session.redo() && session.undo());

    // Filling, eight slots and a texture of a slot are steps as well.
    assert!(session.fill_terrain(2));
    assert!(session.set_terrain_switch(TerrainSwitch::Eight, true));
    let terrain = session.terrain().unwrap();
    assert_eq!(terrain.slots.len(), 8);
    assert!(session.start_painting(6));
    let grass = TextureRef::new(fixtures::texture("terrain/grass.png"));
    assert!(session.set_terrain_texture(6, grass.clone()));
    assert_eq!(session.terrain().unwrap().slots[6].texture, Some(grass));
    assert!(session.set_terrain_switch(TerrainSwitch::Eight, false));
    assert_eq!(session.terrain().unwrap().painting, None, "slot 7 is gone");
    while session.undo() {}
    assert_eq!(session.text().unwrap(), original);

    // A click on a texture paints with it, in a free slot.
    let sand = TextureRef::new(fixtures::texture("terrain/sand.png"));
    assert!(session.paint_with(sand.clone()));
    let terrain = session.terrain().unwrap();
    assert_eq!((terrain.painting, terrain.slots[2].texture.clone()), (Some(2), Some(sand.clone())));
    assert!(!session.paint_with(sand), "it is there already");
    session.press(at(96.0, 64.0), false);
    std::thread::sleep(Duration::from_millis(60));
    session.hold();
    assert!(session.release());
    assert!(session.terrain().unwrap().slots[2].used);
    // Another texture replaces that of the active brush.
    let rock = TextureRef::new(fixtures::texture("terrain/rock.png"));
    assert!(session.paint_with(rock.clone()));
    let terrain = session.terrain().unwrap();
    assert_eq!((terrain.painting, terrain.slots[2].texture.clone()), (Some(2), Some(rock)));
    assert!(!terrain.is_full);
    assert!(session.undo() && session.undo() && session.undo());
    assert_eq!(session.text().unwrap(), original);
    assert!(session.start_painting(0));
    session.cancel_editing();
    assert_eq!(session.terrain().unwrap().painting, None);

    // Trying a transition changes nothing; setting it is one step.
    session.try_terrain_transition(0.3);
    assert_eq!(session.text().unwrap(), original);
    assert!(session.set_terrain_transition(0.3));
    assert!((session.terrain().unwrap().transition - 0.3).abs() < 1e-6);
    assert!(session.undo());
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn lights_are_placed_chosen_and_changed() {
    let (_folder, workspace, session, _picture) = editable();
    let original = session.text().unwrap();
    for shape in LIGHT_SHAPES {
        let preview = workspace.texture_preview(&TextureRef::new(shape)).unwrap();
        assert!(preview.starts_with(b"\x89PNG"), "drawn by macDraft");
    }
    let shapes = session.textures(Kind::Lights, Scope::All, "", None, None).textures;
    let shapes: Vec<&str> = shapes.iter().map(|choice| choice.texture.path()).collect();
    assert_eq!(shapes, LIGHT_SHAPES);

    session.start_placing(TextureRef::new(LIGHT_SHAPES[1]));
    let mut brush = session.brush();
    brush.light.range = 50.0;
    session.set_brush(brush);
    assert_eq!(session.brush().light.range, 20.0, "within what the original offers");
    assert!(session.place(at(30.0, 34.0), false));
    assert!(!session.place(at(300.0, 34.0), false), "outside of the map");
    let text = session.text().unwrap();
    assert!(text.contains("\"position\": \"Vector2( 128, 128 )\""), "snapped");
    assert!(text.contains("\"range\": 20") && text.contains(LIGHT_SHAPES[1]));

    assert!(session.stop_placing());
    session.show_lights(true);
    session.press(at(32.0, 32.0), false);
    assert!(!session.release());
    let chosen = session.chosen();
    assert_eq!((chosen.lights, chosen.count, chosen.range), (1, 1, Some(20.0)));
    assert!(session.set_property(&Property::Range(2.5)));
    assert!(session.set_property(&Property::Intensity(2.0)));
    assert_eq!((session.chosen().range, session.chosen().intensity), (Some(2.5), Some(2.0)));
    session.press(at(32.0, 32.0), false);
    session.drag(at(40.0, 50.0), false, false);
    session.drag(at(96.0, 32.0), false, false);
    assert!(session.release());
    assert!(session.text().unwrap().contains("\"position\": \"Vector2( 384, 128 )\""));

    // Only the window is lit.
    let before = session.status().composition;
    session.force_lighting(true);
    assert_eq!(session.status().composition, before);
    for _ in 0..4 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn texts_are_written_on_the_map() {
    let (_folder, _workspace, session, _picture) = editable();
    let original = session.text().unwrap();
    // Nothing is opened beside a text without `create`.
    assert_eq!(session.open_text(at(100.0, 20.0), false), None);
    session.open_text(at(100.0, 20.0), true).unwrap();
    session.cancel_text();
    assert!(!session.is_writing());
    session.open_text(at(100.0, 20.0), true).unwrap();
    assert!(!session.finish_text(" \n "), "nothing to write");
    assert_eq!(session.text().unwrap(), original);

    let mut brush = session.brush();
    brush.text.size = 40;
    session.set_brush(brush);
    let field = session.open_text(at(100.0, 20.0), true).unwrap();
    assert_eq!((field.at, field.size, field.content.as_str()), (at(100.0, 20.0), 40.0, ""));
    assert!(session.finish_text("Inn"));
    let text = session.text().unwrap();
    assert!(text.contains("\"text\": \"Inn\"") && text.contains("\"font_size\": 40"));

    assert!(session.text_at(at(104.0, 24.0)) && !session.text_at(at(100.0, 70.0)));
    // A new text gives up what was chosen.
    session.press(at(104.0, 24.0), false);
    assert!(!session.release());
    assert_eq!(session.chosen().texts, 1);
    session.open_text(at(100.0, 90.0), true).unwrap();
    assert_eq!(session.chosen().count, 0);
    session.cancel_text();
    let field = session.open_text(at(104.0, 24.0), false).unwrap();
    assert_eq!((field.at, field.content.as_str()), (at(100.0, 20.0), "Inn"));
    assert!(session.is_writing());
    assert!(session.finish_text("Old Inn"));
    assert!(session.text().unwrap().contains("\"text\": \"Old Inn\""));

    session.press(at(104.0, 24.0), false);
    assert!(!session.release());
    let chosen = session.chosen();
    assert_eq!((chosen.texts, chosen.count, chosen.font_size), (1, 1, Some(40)));
    assert_eq!(chosen.content.as_deref(), Some("Old Inn"));
    assert!(session.set_property(&Property::FontSize(20)));
    session.press(at(104.0, 24.0), false);
    session.drag(at(120.0, 40.0), false, false);
    session.drag(at(108.0, 56.0), false, false);
    assert!(session.release());
    let moved = session.text().unwrap();
    assert!(moved.contains("\"position\": \"Vector2( 416, 208 )\""), "{moved}");
    for _ in 0..4 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn buildings_are_drawn_and_changed() {
    let (folder, workspace, session, _picture) = drawable();
    let red = image([250, 0, 0]);
    let files = [("textures/tilesets/simple/red.png", red.as_slice())];
    fs::write(folder.path().join("c.dungeondraft_pack"), fixtures::pack("Floors", "1", &files))
        .unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Buildings, Scope::All, "", None, None).textures.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    let tileset_path = "res://packs/Floors/textures/tilesets/simple/red.png";
    let tileset = TextureRef::new(tileset_path);
    session.start_placing(tileset);
    assert_eq!(session.brush().kind(), Kind::Buildings);
    let mut brush = session.brush();
    brush.building.wall = Some(line_texture("walls/stone.png"));
    session.set_brush(brush.clone());
    assert_eq!(workspace.settings().building().wall, brush.building.wall, "kept");

    // A rectangle over the first cell.
    workspace.settings().set_snaps(true);
    assert!(session.press_building(at(2.0, 2.0), false));
    session.drag_building(at(63.0, 62.0), false);
    assert_eq!(session.building_size(), Some(Vec2::new(1.0, 1.0)));
    assert!(session.release_building());
    let text = session.text().unwrap();
    assert!(text.contains("PoolIntArray( 1, -1, -1, -1, -1, -1 )"), "{text}");
    assert!(text.contains("res://packs/Lines/textures/walls/stone.png"));
    assert!(!session.press_building(at(2.0, 2.0), false) || !session.release_building());

    // A polygon around it takes it away again.
    brush.building.shape = BuildingShape::Polygon;
    session.set_brush(brush.clone());
    session.set_subtracting(true);
    for point in [(-4.0, -4.0), (70.0, -4.0), (70.0, 70.0), (-4.0, 70.0)] {
        assert!(!session.place(at(point.0, point.1), false));
    }
    assert!(session.place(at(-3.0, -3.0), false), "the first point closes it");
    let text = session.text().unwrap();
    assert!(text.contains("PoolIntArray( -1, -1, -1, -1, -1, -1 )"), "{text}");
    session.set_subtracting(false);
    assert!(session.undo());

    // Without a tileset, a click on the building chooses it and takes on its look.
    assert!(session.stop_placing());
    session.set_focus(Some(Kind::Buildings));
    brush.building.shape = BuildingShape::Rectangle;
    brush.building.wall = None;
    session.set_brush(brush.clone());
    assert!(session.press_building(at(30.0, 30.0), false));
    assert!(!session.release_building());
    assert!(session.has_chosen_building());
    let brush = session.brush();
    assert_eq!(brush.texture.as_ref().map(TextureRef::path), Some(tileset_path));
    assert_eq!(brush.building.wall, Some(line_texture("walls/stone.png")));

    // A corner is moved, and the building keeps its tileset.
    session.hover(Some(at(64.0, 64.0)), false);
    assert!(session.press_building(at(64.0, 64.0), false));
    session.drag_building(at(128.0, 64.0), false);
    assert!(session.release_building());
    let text = session.text().unwrap();
    assert!(text.contains("512, 256"), "{text}");
    assert!(text.contains("PoolIntArray( 1, 1, -1, -1, -1, -1 )"), "{text}");

    // The library changes its look.
    let mut changed = brush.clone();
    changed.building.floor_color = Color { a: 255, r: 0x12, g: 0x34, b: 0x56 };
    session.set_brush(changed.clone());
    assert!(session.restyle_building());
    assert!(session.text().unwrap().contains("ff123456"));
    assert!(!session.restyle_building(), "nothing more to change");
    changed.building.wall = None;
    session.set_brush(changed);
    assert!(session.restyle_building());
    assert!(!session.text().unwrap().contains("walls/stone.png"));

    // Escape chooses nothing.
    session.cancel_editing();
    assert!(!session.has_chosen_building());
    for _ in 0..4 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn the_library_chooses_only_its_kind() {
    let (_folder, _workspace, session, _picture) = editable();
    let click = |x: f64| {
        session.press(at(x, 32.0), false);
        assert!(!session.release());
        session.chosen().count
    };
    assert_eq!(click(32.0), 1);
    session.set_focus(Some(Kind::Walls));
    assert_eq!(session.chosen().count, 0, "objects are no longer chosen");
    assert_eq!(click(32.0), 0);
    session.choose_all();
    assert_eq!(session.chosen().count, 0);
    session.set_focus(Some(Kind::Objects));
    assert_eq!(click(32.0), 1);
    session.choose_all();
    assert_eq!(session.chosen().count, 2);
    session.set_focus(None);
    assert_eq!(session.chosen().count, 2);
}

#[test]
fn caves_are_painted() {
    let (_folder, _workspace, session, _picture) = editable();
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    assert!(!session.press_cave(at(32.0, 32.0), false), "only while the library shows caves");
    session.set_focus(Some(Kind::Caves));
    let bitmap = |session: &Session| {
        let text = session.text().unwrap();
        let document: serde_json::Value = serde_json::from_str(&text).unwrap();
        let cave = &document["world"]["levels"]["0"]["cave"];
        (cave["bitmap"].clone(), cave["entrance_bitmap"].clone())
    };
    let (before, _) = bitmap(&session);

    // A stroke is one step.
    assert!(session.press_cave(at(32.0, 32.0), false));
    session.drag_cave(at(48.0, 32.0));
    session.drag_cave(at(64.0, 32.0));
    assert_eq!(session.text().unwrap(), original, "only the picture changes");
    assert!(session.release_cave());
    let (dug, _) = bitmap(&session);
    assert_ne!(dug, before);

    // Filled again with Option.
    assert!(session.press_cave(at(32.0, 32.0), true));
    session.drag_cave(at(48.0, 32.0));
    session.drag_cave(at(64.0, 32.0));
    assert!(session.release_cave());
    assert_eq!(bitmap(&session).0, before);

    // Blasted open.
    let mut brush = session.brush();
    brush.cave.blast = true;
    brush.cave.size = 9;
    session.set_brush(brush);
    assert_eq!(session.brush().cave.size, 4, "the largest");
    assert!(session.press_cave(at(32.0, 32.0), false));
    assert!(session.release_cave());
    let (_, blasted) = bitmap(&session);
    assert!(blasted.as_str().is_some_and(|text| text.contains('1') || text.contains('2')));

    // Colours and texture.
    let red = Color { a: 255, r: 200, g: 0, b: 0 };
    let cave = session.cave().unwrap();
    assert!(session.set_cave_colors(red, cave.wall_color));
    assert!(!session.set_cave_colors(red, cave.wall_color));
    assert_eq!(session.cave().unwrap().ground_color, red);
    let rock = TextureRef::new("res://packs/Other/textures/caves/rock/floor.png");
    assert!(session.set_cave_texture(rock.clone()));
    assert_eq!(session.cave().unwrap().texture, Some(rock));

    // Nothing is chosen with the cave brush.
    session.press(at(32.0, 32.0), false);
    assert!(!session.release());
    assert_eq!(session.chosen().count, 0);

    for _ in 0..5 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn water_is_painted_and_lakes_are_changed() {
    let (_folder, workspace, session, _picture) = editable();
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    assert!(!session.press_water(at(32.0, 32.0), false, false), "only while the library shows it");
    session.set_focus(Some(Kind::Water));
    let tree = |session: &Session| {
        let document: serde_json::Value = serde_json::from_str(&session.text().unwrap()).unwrap();
        document["world"]["levels"]["0"]["water"]["tree"].clone()
    };
    let lakes = |session: &Session| tree(session)["children"].as_array().map_or(0, Vec::len);

    // A stroke of the brush is one step, and Option takes the water away again.
    assert_eq!(session.brush().water.shape, WaterShape::Brush);
    for erases in [false, true] {
        assert!(session.press_water(at(32.0, 32.0), erases, false));
        session.drag_water(at(48.0, 32.0), false);
        session.drag_water(at(64.0, 32.0), false);
        if !erases {
            assert_eq!(session.text().unwrap(), original, "only the marks change");
        }
        assert!(session.release_water());
        assert_eq!(lakes(&session), usize::from(!erases));
    }

    // A rectangle with another look, which is kept.
    let red = WaterStyle {
        deep_color: Color { a: 255, r: 200, g: 0, b: 0 },
        shallow_color: Color { a: 255, r: 250, g: 100, b: 0 },
        blend_distance: 9.0,
    };
    let mut brush = session.brush();
    brush.water.shape = WaterShape::Rectangle;
    brush.water.style = red;
    session.set_brush(brush);
    let red = WaterStyle { blend_distance: 4.0, ..red };
    assert_eq!(session.brush().water.style, red, "within the range of the original");
    assert_eq!(workspace.settings().water().shape, WaterShape::Rectangle);
    workspace.settings().set_snaps(true);
    assert!(session.press_water(at(2.0, 2.0), false, false));
    session.drag_water(at(63.0, 62.0), false);
    assert_eq!(session.building_size(), Some(Vec2::new(1.0, 1.0)));
    assert!(session.release_water());
    assert_eq!(tree(&session)["children"][0]["deep_color"], "ffc80000");

    // A click on the lake chooses it and takes on its look; the library changes it then.
    let mut brush = session.brush();
    brush.water.style = WaterStyle::default();
    session.set_brush(brush);
    assert!(session.press_water(at(32.0, 32.0), false, false));
    assert!(!session.release_water());
    assert!(session.has_chosen_water());
    assert_eq!(session.brush().water.style, red);
    let mut brush = session.brush();
    brush.water.style.deep_color = Color { a: 255, r: 0, g: 200, b: 0 };
    session.set_brush(brush);
    assert!(session.restyle_water());
    assert!(!session.restyle_water());
    assert_eq!(tree(&session)["children"][0]["deep_color"], "ff00c800");
    session.cancel_editing();
    assert!(!session.has_chosen_water());

    // A polygon beside it, finished by a click on its first point.
    let mut brush = session.brush();
    brush.water.shape = WaterShape::Polygon;
    session.set_brush(brush);
    assert!(!session.press_water(at(96.0, 8.0), false, false), "points come one by one");
    for (x, y) in [(96.0, 8.0), (160.0, 8.0), (160.0, 56.0)] {
        assert!(!session.add_water_point(at(x, y), false));
    }
    assert!(session.is_drawing());
    assert!(session.add_water_point(at(96.0, 8.0), false));
    assert!(!session.is_drawing());
    assert_eq!(lakes(&session), 2);

    // The border of the level.
    assert!(!session.water().unwrap().disable_border);
    assert!(session.set_water_border(true));
    assert!(session.water().unwrap().disable_border);

    // Nothing else is chosen while the library shows water.
    session.press(at(32.0, 32.0), false);
    assert!(!session.release());
    assert_eq!(session.chosen().count, 0);

    for _ in 0..6 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn materials_are_painted() {
    let (folder, workspace, session, _picture) = editable();
    let red = image([250, 0, 0]);
    let files = [("textures/materials/ice_tile.png", red.as_slice())];
    fs::write(folder.path().join("d.dungeondraft_pack"), fixtures::pack("Ground", "1", &files))
        .unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Materials, Scope::All, "", None, None).textures.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    let ice = TextureRef::new("res://packs/Ground/textures/materials/ice_tile.png");
    session.set_focus(Some(Kind::Materials));
    assert!(!session.press_material(at(96.0, 64.0), false), "only with a material");
    session.start_placing(ice.clone());
    assert_eq!(session.brush().kind(), Kind::Materials);
    assert_eq!(session.brush().material.layer, -400, "below ground, as in the original");
    let materials = |session: &Session| {
        let document: Value = serde_json::from_str(&session.text().unwrap()).unwrap();
        document["world"]["levels"]["0"]["materials"].clone()
    };
    let stroke = |session: &Session, erases: bool| {
        assert!(session.press_material(at(96.0, 64.0), erases));
        session.drag_material(at(112.0, 64.0));
        session.drag_material(at(128.0, 64.0));
    };

    // A stroke is one step.
    assert!(session.used_materials().is_empty());
    stroke(&session, false);
    assert_eq!(session.text().unwrap(), original, "only the picture changes");
    assert!(session.release_material());
    assert_eq!(materials(&session)["-400"][0]["texture"], ice.path());
    assert_eq!(session.used_materials(), std::slice::from_ref(&ice));
    assert_eq!(session.material_smooth(), Some(false));

    // Smooth belongs to the material.
    assert!(session.set_material_smooth(true));
    assert_eq!(session.material_smooth(), Some(true));
    assert!(workspace.settings().material().smooth, "and to new ones");

    // Erased with Option, it is gone.
    stroke(&session, true);
    assert!(session.release_material());
    assert_eq!(materials(&session)["-400"], serde_json::json!([]));

    // Another layer and size.
    let mut brush = session.brush();
    brush.material.layer = 100;
    brush.material.size = 9;
    session.set_brush(brush);
    assert_eq!(session.brush().material.size, 4, "the largest");
    assert_eq!(workspace.settings().material().layer, 100);
    assert!(session.used_materials().is_empty());
    stroke(&session, false);
    assert!(session.release_material());
    assert_eq!(materials(&session)["100"][0]["smooth"], true);

    // Nothing is chosen with the material brush.
    session.press(at(96.0, 64.0), false);
    assert!(!session.release());
    assert_eq!(session.chosen().count, 0);

    for _ in 0..4 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn patterns_are_drawn_and_changed() {
    let (folder, workspace, session, _picture) = editable();
    let red = image([250, 0, 0]);
    let files = [
        ("textures/patterns/normal/stones.png", red.as_slice()),
        ("textures/patterns/colorable/tiles.png", red.as_slice()),
    ];
    fs::write(folder.path().join("e.dungeondraft_pack"), fixtures::pack("Floors", "1", &files))
        .unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Patterns, Scope::All, "", None, None).textures.len() < 2 {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    let stones = TextureRef::new("res://packs/Floors/textures/patterns/normal/stones.png");
    let tiles = TextureRef::new("res://packs/Floors/textures/patterns/colorable/tiles.png");
    let patterns = |session: &Session| {
        let document: Value = serde_json::from_str(&session.text().unwrap()).unwrap();
        document["world"]["levels"]["0"]["patterns"].as_array().cloned().unwrap_or_default()
    };
    assert!(!session.press_pattern(at(2.0, 2.0), false), "only while the library shows them");
    session.set_focus(Some(Kind::Patterns));
    workspace.settings().set_snaps(true);

    // A rectangle with a colourable texture and its usual colour.
    assert!(!session.set_pattern_texture(Some(tiles.clone())));
    assert_eq!(session.brush().pattern.color, Color { a: 255, r: 0x6b, g: 0x38, b: 0x34 });
    assert_eq!(session.brush().pattern.layer, 100);
    assert!(session.press_pattern(at(2.0, 2.0), false));
    session.drag_pattern(at(63.0, 62.0), false);
    assert_eq!(session.building_size(), Some(Vec2::new(1.0, 1.0)));
    assert_eq!(session.text().unwrap(), original, "only the marks change");
    assert!(session.release_pattern());
    let drawn = patterns(&session);
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0]["points"], "PoolVector2Array( 0, 0, 256, 0, 256, 256, 0, 256 )");
    assert_eq!(drawn[0]["texture"], tiles.path());

    // A click on it chooses it and takes on its look; the library changes it then.
    assert!(!session.set_pattern_texture(None));
    assert!(session.press_pattern(at(32.0, 32.0), false));
    assert!(!session.release_pattern());
    assert!(session.has_chosen_pattern());
    assert_eq!(session.brush().pattern.texture, Some(tiles.clone()));
    assert!(session.set_pattern_texture(Some(stones.clone())));
    assert_eq!(patterns(&session)[0]["color"], "ffffffff");
    let mut brush = session.brush();
    brush.pattern.rotation = 400.0;
    brush.pattern.outline = true;
    session.set_brush(brush);
    assert_eq!(session.brush().pattern.rotation, 180.0, "within the range of the original");
    assert!(session.restyle_pattern());
    assert!(!session.restyle_pattern());
    assert_eq!(patterns(&session)[0]["outline"], true);

    // A corner is moved, and a new one is made on an edge and removed again.
    assert!(session.press_pattern(at(64.0, 64.0), false));
    session.drag_pattern(at(96.0, 64.0), false);
    assert!(session.release_pattern());
    assert_eq!(
        patterns(&session)[0]["points"],
        "PoolVector2Array( 0, 0, 256, 0, 384, 256, 0, 256 )"
    );
    assert!(session.press_pattern(at(0.0, 32.0), false));
    session.drag_pattern(at(-32.0, 32.0), false);
    assert!(session.release_pattern());
    assert!(session.remove_pattern_corner(at(-32.0, 32.0)));
    assert!(!session.remove_pattern_corner(at(200.0, 200.0)));
    session.cancel_editing();
    assert!(!session.has_chosen_pattern());

    // A polygon that crosses itself is refused, and its points stay.
    let mut brush = session.brush();
    brush.pattern.shape = PatternShape::Polygon;
    brush.pattern.layer = -100;
    session.set_brush(brush);
    for (x, y) in [(128.0, 0.0), (192.0, 64.0), (192.0, 0.0), (128.0, 64.0)] {
        assert!(!session.press_pattern(at(x, y), false));
        assert!(!session.add_pattern_point(at(x, y), false));
    }
    assert!(!session.take_pattern_refusal());
    assert!(!session.add_pattern_point(at(128.0, 0.0), false));
    assert!(session.take_pattern_refusal());
    assert!(session.is_drawing());
    assert!(session.remove_last_point());
    assert!(session.add_pattern_point(at(128.0, 0.0), false));
    assert!(!session.is_drawing());
    let drawn = patterns(&session);
    assert_eq!(drawn.len(), 2);
    assert_eq!(drawn[0]["layer"], -100, "the lower layer comes first");

    // Nothing else is chosen while the library shows patterns.
    session.press(at(32.0, 128.0), false);
    assert!(!session.release());
    assert_eq!(session.chosen().count, 0);

    let kept = workspace.settings().pattern();
    assert_eq!((kept.shape, kept.layer, kept.outline), (PatternShape::Polygon, -100, true));

    // Without a kind in the library they are chosen, copied and moved like other elements.
    session.set_focus(None);
    session.press(at(4.0, 4.0), false);
    assert!(!session.release());
    let chosen = session.chosen();
    assert_eq!((chosen.count, chosen.patterns, chosen.layer), (1, 1, Some(100)));
    assert_eq!((chosen.outline, chosen.plain), (Some(true), Some(false)));
    assert!(session.duplicate_chosen());
    assert_eq!(patterns(&session).len(), 3);
    assert_eq!(patterns(&session)[2]["position"], "Vector2( 128, 128 )", "in front of its layer");
    workspace.settings().set_snaps(false);
    // Only the copy reaches below the original.
    session.press(at(50.0, 80.0), false);
    session.drag(at(58.0, 80.0), false, false);
    assert!(session.release());
    assert_eq!(patterns(&session)[2]["position"], "Vector2( 160, 128 )");
    assert!(session.set_layer(-100));
    assert_eq!(patterns(&session)[1]["position"], "Vector2( 160, 128 )", "behind the other layer");
    assert_eq!(session.chosen().layer, Some(-100), "still chosen");
    assert!(session.set_property(&Property::Outline(false)));
    assert_eq!(session.chosen().outline, Some(false));
    for _ in 0..11 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn roofs_are_drawn_and_changed() {
    let (folder, workspace, session, _picture) = editable();
    let red = image([250, 0, 0]);
    let files = [("textures/roofs/slate/tiles.png", red.as_slice())];
    fs::write(folder.path().join("r.dungeondraft_pack"), fixtures::pack("Roofs", "1", &files))
        .unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Roofs, Scope::All, "", None, None).textures.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    let slate = TextureRef::new("res://packs/Roofs/textures/roofs/slate/tiles.png");
    let roofs = |session: &Session| {
        let document: Value = serde_json::from_str(&session.text().unwrap()).unwrap();
        document["world"]["levels"]["0"]["roofs"]["roofs"].as_array().cloned().unwrap_or_default()
    };
    session.set_roof_texture(Some(slate.clone()));
    assert!(!session.press_roof(at(0.0, 64.0), false), "only while the library shows them");
    session.set_focus(Some(Kind::Roofs));
    workspace.settings().set_snaps(true);

    // A box gives the ridge along its longer side.
    assert!(session.press_roof(at(0.0, 64.0), false));
    session.drag_roof(at(127.0, 97.0), false);
    assert_eq!(session.building_size(), Some(Vec2::new(2.0, 0.5)));
    assert_eq!(session.text().unwrap(), original, "only the marks change");
    assert!(session.release_roof());
    let drawn = roofs(&session);
    assert_eq!(drawn.len(), 1);
    assert_eq!(drawn[0]["points"], "PoolVector2Array( 0, 320, 512, 320 )");
    assert_eq!(
        (drawn[0]["width"].as_f64(), &drawn[0]["texture"]),
        (Some(64.0), &slate.path().into())
    );

    // A ridge point by point, below the other roofs.
    let mut brush = session.brush();
    (brush.roof.mode, brush.roof.under, brush.roof.kind) = (RoofMode::Ridge, true, RoofType::Hip);
    brush.roof.width = 40.0;
    session.set_brush(brush);
    assert_eq!(session.brush().roof.width, 16.0, "within the range of the original");
    assert!(!session.press_roof(at(0.0, 112.0), false));
    assert!(!session.add_roof_point(at(0.0, 112.0), false));
    assert!(!session.add_roof_point(at(64.0, 112.0), false));
    assert!(session.finish_line());
    let drawn = roofs(&session);
    assert_eq!(drawn.len(), 2);
    assert_eq!(drawn[0]["points"], "PoolVector2Array( 0, 512, 256, 512 )");
    assert_eq!((drawn[0]["width"].as_f64(), &drawn[0]["type"]), (Some(4096.0), &1.into()));
    let kept = workspace.settings().roof();
    assert_eq!((kept.mode, kept.under, kept.texture), (RoofMode::Ridge, true, Some(slate)));

    // Nothing is chosen while the library shows roofs.
    session.press(at(64.0, 80.0), false);
    assert!(!session.release());
    assert_eq!(session.chosen().count, 0);

    // Without a kind in the library they are chosen and changed like other elements.
    session.set_focus(None);
    session.press(at(64.0, 77.0), false);
    assert!(!session.release());
    let chosen = session.chosen();
    assert_eq!((chosen.count, chosen.roofs, chosen.roof_width), (1, 1, Some(0.25)));
    assert_eq!((chosen.roof_kind, chosen.objects()), (Some(RoofType::Gable), 0));
    assert!(session.set_property(&Property::RoofKind(RoofKind::Dormer)));
    assert_eq!(session.chosen().roof_kind, Some(RoofType::Dormer));
    assert!(session.duplicate_chosen());
    assert_eq!(roofs(&session).len(), 3);

    // The shading of the level.
    let look = session.roof_look().unwrap();
    assert!(look.shade);
    let shading = RoofShading { sun_direction: Some(-90.0), ..RoofShading::default() };
    assert!(session.set_roof_shading(&shading));
    assert_eq!(session.roof_look().unwrap().sun_direction, -90.0);
    for _ in 0..5 {
        assert!(session.undo());
    }
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn objects_are_scattered_in_one_step() {
    let (folder, workspace, session, _picture) = editable();
    let red = image([250, 0, 0]);
    let files = [
        ("textures/objects/stone.png", red.as_slice()),
        ("textures/objects/bush.png", red.as_slice()),
    ];
    fs::write(folder.path().join("s.dungeondraft_pack"), fixtures::pack("Scatter", "1", &files))
        .unwrap();
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while session.textures(Kind::Objects, Scope::All, "", Some("Scatter"), None).textures.len() < 2
    {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    wait(&session, "a picture", is_settled);
    let original = session.text().unwrap();
    let objects = |session: &Session| {
        let document: Value = serde_json::from_str(&session.text().unwrap()).unwrap();
        document["world"]["levels"]["0"]["objects"].as_array().cloned().unwrap_or_default()
    };
    let stone = TextureRef::new("res://packs/Scatter/textures/objects/stone.png");
    let bush = TextureRef::new("res://packs/Scatter/textures/objects/bush.png");
    assert!(!session.press_scatter(at(8.0, 96.0), false), "only while scattering");

    session.set_scattering(true);
    assert!(session.brush().texture.is_none(), "nothing is chosen yet");
    session.choose_scattered(stone.clone(), false);
    session.choose_scattered(bush.clone(), true);
    session.choose_scattered(stone.clone(), true);
    session.choose_scattered(stone.clone(), true);
    assert_eq!(session.brush().scatter.textures, [bush.clone(), stone.clone()]);
    assert!(session.brush().texture.is_some());
    let mut brush = session.brush();
    brush.scatter.rotation = (0.0, 0.0);
    brush.scatter.scale = (9.0, 1.0);
    brush.scatter.spread = 0.0;
    session.set_brush(brush);
    let scatter = session.brush().scatter;
    assert_eq!((scatter.scale, scatter.spread), ((1.0, 4.0), 0.0), "in range, lower end first");
    let mut brush = session.brush();
    brush.scatter.scale = (1.0, 1.0);
    session.set_brush(brush);

    // Objects 64 wide keep their distance within the stroke, which is one step.
    workspace.settings().set_snaps(false);
    assert!(session.press_scatter(at(8.0, 96.0), false));
    let mut x = 8.0;
    while x < 190.0 {
        x += 4.0;
        session.drag_scatter(at(x, 96.0), false);
    }
    assert_eq!(objects(&session).len(), 2, "only shown while the pointer is held");
    assert!(session.release_scatter());
    let all = objects(&session);
    assert_eq!(all.len(), 2 + 12);
    let xs: Vec<f64> = all[2..]
        .iter()
        .map(|o| {
            let text = o["position"].as_str().unwrap();
            text.trim_start_matches("Vector2( ").split(',').next().unwrap().parse().unwrap()
        })
        .collect();
    assert!(xs.windows(2).all(|pair| pair[1] - pair[0] >= 64.0), "{xs:?}");
    assert!(all[2..].iter().all(|o| o["texture"] == stone.path() || o["texture"] == bush.path()));
    assert_eq!(workspace.settings().scatter().textures, [bush, stone]);

    // Under puts the stroke below the others; Escape discards a stroke.
    let mut brush = session.brush();
    brush.scatter.under = true;
    session.set_brush(brush);
    assert!(session.press_scatter(at(32.0, 112.0), false));
    assert!(session.release_scatter());
    assert_eq!(objects(&session)[0]["position"], "Vector2( 128, 448 )");
    assert!(session.press_scatter(at(64.0, 112.0), false));
    session.cancel_editing();
    assert!(!session.release_scatter());
    session.set_scattering(false);
    assert!(session.brush().texture.is_none());
    assert!(session.undo());
    assert!(session.undo());
    assert_eq!(session.text().unwrap(), original);
}

#[test]
fn prefabs_are_made_placed_and_separated() {
    let (folder, workspace, session, _picture) =
        editable_with(|folder| Settings::open(Some(folder.join("settings"))));
    let objects = |session: &Session| {
        let document: Value = serde_json::from_str(&session.text().unwrap()).unwrap();
        document["world"]["levels"]["0"]["objects"].as_array().cloned().unwrap_or_default()
    };
    let group = |object: &Value| object["prefab_id"].as_str().map(str::to_owned);
    assert_eq!(workspace.prefabs(), PrefabShelf::default());

    // Made of the two objects, which become one group.
    session.choose_all();
    assert_eq!(session.make_prefab("Tavern", "a/b"), Err(PrefabProblem::BadName));
    assert_eq!(session.make_prefab("Tavern", "Pair"), Ok(0));
    assert_eq!(session.make_prefab("Tavern", "Pair"), Err(PrefabProblem::Exists));
    let made = objects(&session);
    assert!(group(&made[0]).is_some() && group(&made[0]) == group(&made[1]), "{made:?}");
    assert!(session.chosen().grouped);
    let shelf = workspace.prefabs();
    assert_eq!(shelf.prefabs.len(), 1);
    let entry = shelf.prefabs[0].clone();
    assert_eq!((entry.set.as_str(), entry.name.as_str(), entry.is_own), ("Tavern", "Pair", true));
    assert!(session.undo());
    assert!(objects(&session).iter().all(|object| group(object).is_none()));

    // Placed twice with its middle at the pointer, each copy a group of its own.
    session.set_focus(Some(Kind::Prefabs));
    let notes = session.choose_prefab(Some(entry.file.clone())).unwrap().unwrap();
    assert_eq!((notes.elements, notes.doors, notes.issues.len()), (2, 0, 0));
    assert_eq!(session.chosen_prefab(), Some(entry.file.clone()));
    workspace.settings().set_snaps(false);
    assert!(session.place_prefab(at(96.0, 64.0), false));
    assert!(session.place_prefab(at(96.0, 96.0), false));
    let placed = objects(&session);
    assert_eq!(placed.len(), 6);
    assert_eq!(placed[2]["position"], "Vector2( 256, 256 )");
    assert_eq!(placed[3]["position"], "Vector2( 512, 256 )");
    assert_eq!(placed[4]["position"], "Vector2( 256, 384 )");
    assert!(group(&placed[2]).is_some() && group(&placed[2]) == group(&placed[3]));
    assert!(group(&placed[4]).is_some() && group(&placed[4]) == group(&placed[5]));
    assert_ne!(group(&placed[2]), group(&placed[4]));
    session.cancel_editing();
    assert_eq!(session.chosen_prefab(), None);

    // A click chooses the whole group, which is separated again.
    session.set_focus(None);
    session.press(at(64.0, 64.0), false);
    session.release();
    let chosen = session.chosen();
    assert_eq!((chosen.count, chosen.grouped), (2, true));
    assert!(session.separate_chosen());
    assert!(!session.chosen().grouped);
    session.press(at(64.0, 64.0), false);
    session.release();
    assert_eq!(session.chosen().count, 1);

    // Further folders are read; what cannot be read is reported.
    let other = folder.path().join("other");
    fs::create_dir_all(other.join("Ruins")).unwrap();
    fs::write(other.join("Ruins/broken.dungeondraft_prefab"), "{").unwrap();
    let missing = folder.path().join("missing");
    workspace.settings().set_prefab_folders(vec![
        PackFolder { path: other.to_string_lossy().into(), bookmark: None },
        PackFolder { path: missing.to_string_lossy().into(), bookmark: None },
    ]);
    let shelf = workspace.prefabs();
    assert_eq!(shelf.prefabs.len(), 2);
    assert_eq!(shelf.problems.len(), 1, "{:?}", shelf.problems);
    let broken = shelf.prefabs.iter().find(|entry| entry.set == "Ruins").unwrap();
    assert!(!broken.is_own);
    session.set_focus(Some(Kind::Prefabs));
    assert!(matches!(
        session.choose_prefab(Some(broken.file.clone())),
        Err(PrefabProblem::File(_))
    ));
    assert!(workspace.forget_prefab(&broken.file).is_err(), "only those of macDraft");
    assert!(broken.file.exists());

    // Forgotten, the file is gone.
    workspace.forget_prefab(&entry.file).unwrap();
    assert!(!entry.file.exists());
    assert_eq!(workspace.prefabs().prefabs.len(), 1);
}
