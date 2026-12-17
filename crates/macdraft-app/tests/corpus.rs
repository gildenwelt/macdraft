//! Moves through real files. They are private and not part of the repository (DEC-013).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use macdraft_app::{Output, Phase, Session, Workspace};
use macdraft_core::map::MapFile;
use macdraft_core::variant::Vec2;
use macdraft_render::{Frame, Presented};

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
    let workspace = Workspace::new(2 << 30, || ());
    workspace.set_pack_folders(vec![root.join("packs")]);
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
        let session = Session::new(&workspace, map, || ());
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
