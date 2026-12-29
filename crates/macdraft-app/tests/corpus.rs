//! Moves through real files. They are private and not part of the repository (DEC-013).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use macdraft_app::{
    ExportRequest, ExportState, Kind, LevelExport, Output, Phase, Scope, Session, Settings,
    TagFilter, Workspace,
};
use macdraft_core::map::MapFile;
use macdraft_core::variant::Vec2;
use macdraft_render::{Area, ExportOptions, Format, Frame, Presented};

struct Counter(Arc<Mutex<usize>>);

impl Output for Counter {
    fn present(&mut self, _: &Frame) -> Presented {
        *self.0.lock().unwrap() += 1;
        Presented::Shown
    }
}

#[test]
#[ignore = "needs real files, run make test-corpus"]
fn every_map_can_be_explored() {
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    let root = PathBuf::from(root);
    let workspace = Workspace::new(2 << 30, Settings::open(None), || ());
    workspace.set_packs(vec![root.join("packs")], Vec::new());
    let settle = |session: &Session, name: &str, pictures: &Mutex<usize>| {
        let start = Instant::now();
        // The status is only valid after the change has been drawn.
        let before = *pictures.lock().unwrap();
        loop {
            let status = session.status();
            assert!(!matches!(status.phase, Phase::Failed(_)), "{name}: {status:?}");
            if status.phase == Phase::Ready
                && !status.is_loading
                && *pictures.lock().unwrap() > before + 1
            {
                return start.elapsed().as_millis();
            }
            assert!(start.elapsed() < Duration::from_secs(120), "{name}: {status:?}");
            std::thread::sleep(Duration::from_millis(2));
            session.redraw();
        }
    };
    let mut count = 0;
    for file in std::fs::read_dir(root.join("maps")).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let map = Arc::new(MapFile::open(&file).unwrap());
        let session = Session::new(&workspace, map, None, || ());
        let pictures: Arc<Mutex<usize>> = Arc::default();
        session.attach(Box::new(Counter(Arc::clone(&pictures))));
        session.resize(1200.0, 800.0, 2.0);
        session.fit();
        let whole = settle(&session, &name, &pictures);
        session.actual_size();
        let near = settle(&session, &name, &pictures);
        let start = Instant::now();
        for step in 0..60 {
            session.pan(Vec2::new(-37.0 + f64::from(step), -21.0));
            session.zoom(if step % 20 < 10 { 1.08 } else { 0.93 }, Vec2::new(300.0, 500.0));
            std::thread::sleep(Duration::from_millis(5));
        }
        let moved = start.elapsed().as_millis();
        let drawn = *pictures.lock().unwrap();
        for _ in 1..session.info().levels.len() {
            session.step_level(1);
            settle(&session, &name, &pictures);
        }
        eprintln!("{name}: whole {whole} ms, near {near} ms, {drawn} pictures ({moved} ms moving)");
        count += 1;
    }
    assert!(count > 0, "no maps found");
    eprintln!("{count} maps explored");
}

#[test]
#[ignore = "needs real files, run make test-corpus"]
fn exports_match_the_command_line() {
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    let root = PathBuf::from(root);
    let workspace = Workspace::new(2 << 30, Settings::open(None), || ());
    workspace.set_packs(vec![root.join("packs")], Vec::new());
    while workspace.pack_status().is_scanning {
        std::thread::sleep(Duration::from_millis(5));
    }
    let target = tempfile::tempdir().unwrap();
    let files = std::fs::read_dir(root.join("maps")).unwrap().map(|file| file.unwrap().path());
    let maps = files.filter(|file| file.extension().is_some_and(|e| e == "dungeondraft_map"));
    for file in maps.take(4) {
        let map = Arc::new(MapFile::open(&file).unwrap());
        let level = map.current_level().unwrap().index;
        let area = Area { x: 0, y: 0, width: map.world.width, height: map.world.height };
        let options = ExportOptions { format: Format::Png, ppi: 50, area, overwrite: true };
        let session = Session::new(&workspace, map, None, || ());
        let (ours, theirs) = (target.path().join("a.png"), target.path().join("b.png"));
        let request = ExportRequest {
            levels: vec![LevelExport { level, below: None, file: ours.clone() }],
            composition: Default::default(),
            grid: false,
            options,
            universal_vtt: false,
        };
        let job = session.export(request, || ()).unwrap();
        job.wait();
        assert_eq!(job.state(), ExportState::Finished);
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_macdraft"));
        command.args(["map", "export", "--ppi", "50", "--force", "--packs"]);
        command.arg(root.join("packs")).arg(&file).arg("-o").arg(&theirs).output().unwrap();
        assert!(std::fs::read(ours).unwrap() == std::fs::read(theirs).unwrap());
    }
}

#[test]
#[ignore = "needs real files, run make test-corpus"]
fn every_level_becomes_a_universal_vtt_file() {
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    let root = PathBuf::from(root);
    let workspace = Workspace::new(2 << 30, Settings::open(None), || ());
    workspace.set_packs(vec![root.join("packs")], Vec::new());
    while workspace.pack_status().is_scanning {
        std::thread::sleep(Duration::from_millis(5));
    }
    let target = tempfile::tempdir().unwrap();
    let files = std::fs::read_dir(root.join("maps")).unwrap().map(|file| file.unwrap().path());
    let maps = files.filter(|file| file.extension().is_some_and(|e| e == "dungeondraft_map"));
    let (mut count, mut lines) = (0, 0);
    for (number, file) in maps.enumerate() {
        let map = Arc::new(MapFile::open(&file).unwrap());
        let area = Area { x: 0, y: 0, width: map.world.width, height: map.world.height };
        // Both smaller formats, one map after the other.
        let format = if number % 2 == 0 { Format::Webp(50) } else { Format::Jpeg(50) };
        let options = ExportOptions { format, ppi: 8, area, overwrite: true };
        let session = Session::new(&workspace, map.clone(), None, || ());
        let levels = map.world.levels.iter().map(|level| LevelExport {
            level: level.index,
            below: None,
            file: target.path().join(format!("{}.dd2vtt", level.index)),
        });
        let levels: Vec<LevelExport> = levels.collect();
        let request = ExportRequest {
            levels: levels.clone(),
            composition: Default::default(),
            grid: false,
            options,
            universal_vtt: true,
        };
        let job = session.export(request, || ()).unwrap();
        job.wait();
        let name = file.file_name().unwrap().to_string_lossy();
        assert_eq!(job.state(), ExportState::Finished, "{name}");
        for (export, level) in levels.iter().zip(&map.world.levels) {
            let vtt: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&export.file).unwrap()).unwrap();
            let doors = level.walls.iter().map(|wall| wall.portals.len()).sum::<usize>();
            let portals = vtt["portals"].as_array().unwrap().len();
            assert_eq!(portals, doors + level.portals.len(), "{name}");
            assert_eq!(vtt["lights"].as_array().unwrap().len(), level.lights.len(), "{name}");
            assert!(!vtt["image"].as_str().unwrap().is_empty(), "{name}");
            lines += vtt["line_of_sight"].as_array().unwrap().len();
            count += 1;
        }
    }
    assert!(count > 0, "no maps found");
    eprintln!("{count} levels written with {lines} lines of sight");
}

/// Remembers when the last picture was finished.
struct Clock(Arc<Mutex<Instant>>);

impl Output for Clock {
    fn present(&mut self, _: &Frame) -> Presented {
        *self.0.lock().unwrap() = Instant::now();
        Presented::Shown
    }
}

/// How long it takes until the picture follows the pointer.
#[test]
#[ignore = "needs real files, run make test-corpus"]
fn objects_follow_the_pointer() {
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    let root = PathBuf::from(root);
    let workspace = Workspace::new(2 << 30, Settings::open(None), || ());
    workspace.set_packs(vec![root.join("packs")], Vec::new());
    let (mut count, mut sum, mut slowest) = (0_u32, Duration::ZERO, Duration::ZERO);
    for file in std::fs::read_dir(root.join("maps")).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        let map = Arc::new(MapFile::open(&file).unwrap());
        let Some(level) = map.world.levels.iter().find(|l| !l.objects.is_empty()).cloned() else {
            continue;
        };
        let last = Arc::new(Mutex::new(Instant::now()));
        let session = Session::new(&workspace, map, None, || ());
        session.attach(Box::new(Clock(Arc::clone(&last))));
        session.resize(1200.0, 800.0, 2.0);
        session.select_level(level.index);
        session.fit();
        let settle = || {
            let start = Instant::now();
            loop {
                let status = session.status();
                let is_quiet = last.lock().unwrap().elapsed() > Duration::from_millis(400);
                if status.phase == Phase::Ready && !status.is_loading && is_quiet {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(120),
                    "{}: {status:?}",
                    file.display()
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        settle();
        // A placeholder or a faint object may lie above the first one, any is fine.
        let object = &level.objects[0];
        let place = (session.status().scale, object.placement.position);
        let window = Vec2::new(600.0, 400.0);
        let size = Vec2::new(session.info().width.into(), session.info().height.into()) * 256.0;
        let at = window + (place.1 - size * 0.5) * place.0;
        session.press(at, false);
        if session.chosen().count == 0 {
            continue;
        }
        session.drag(at + Vec2::new(20.0, 20.0), false, false);
        settle();
        let start = Instant::now();
        session.drag(at + Vec2::new(40.0, 30.0), false, false);
        std::thread::sleep(Duration::from_millis(400));
        // The last picture shows the object in its new place.
        let time = last.lock().unwrap().saturating_duration_since(start);
        assert!(time > Duration::ZERO, "{}", file.display());
        assert!(session.release(), "{}", file.display());
        (count, sum, slowest) = (count + 1, sum + time, slowest.max(time));
    }
    assert!(count > 0, "no objects found");
    eprintln!("{count} maps: {:?} on average, at most {slowest:?}", sum / count);
}

/// How long searches in all packs take, and whether all tags can be read.
#[test]
#[ignore = "needs real files, run make test-corpus"]
fn objects_are_found_quickly() {
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    let workspace = Workspace::new(1 << 30, Settings::open(None), || ());
    workspace.set_packs(vec![PathBuf::from(root).join("packs")], Vec::new());
    while workspace.pack_status().is_scanning {
        std::thread::sleep(Duration::from_millis(5));
    }
    let library = workspace.library().unwrap();
    let damaged = library.packs().iter().flat_map(|pack| &pack.problems);
    let damaged: Vec<_> = damaged.filter(|problem| problem.contains("tags")).collect();
    assert!(damaged.is_empty(), "{damaged:?}");
    let start = Instant::now();
    let tags = workspace.tag_counts(None);
    eprintln!("{} tags in {:?}", tags.len(), start.elapsed());
    let tag = tags.iter().max_by_key(|(_, count)| *count).unwrap().0.clone();
    let tag = TagFilter { set: None, tags: vec![tag] };
    let map = Arc::new(
        MapFile::from_bytes(macdraft_fixtures::empty_map().to_string().as_bytes()).unwrap(),
    );
    let session = Session::new(&workspace, map, None, || ());
    for (search, tag) in [("", None), ("tree", None), ("chair wood", None), ("", Some(&tag))] {
        let start = Instant::now();
        let count = session.textures(Kind::Objects, Scope::All, search, None, tag).textures.len();
        let time = start.elapsed();
        eprintln!("\"{search}\" {tag:?}: {count} objects in {time:?}");
        assert!(count > 0 && time < Duration::from_secs(2));
    }
}
