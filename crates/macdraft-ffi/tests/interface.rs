//! The interface as the app uses it, as far as this is possible without a window.

use std::sync::Arc;

use macdraft_ffi::{
    ChangeObserver, Core, ExportCheck, ExportProgress, ExportSettings, ImageFormat, MapContent,
    MapSession, MissingOrigin, OpenError, SessionPhase,
};
use macdraft_fixtures as fixtures;

struct Silent;

impl ChangeObserver for Silent {
    fn changed(&self) {}
}

fn content(map: &str) -> Result<Arc<MapContent>, OpenError> {
    MapContent::new(map.as_bytes().to_vec())
}

#[test]
fn unusable_files_have_typed_errors() {
    assert!(matches!(content("no JSON"), Err(OpenError::Damaged { .. })));
    assert!(matches!(content("{}"), Err(OpenError::NotAMap)));
    let mut map = fixtures::empty_map();
    map["world"]["format"] = 99.into();
    let error = content(&map.to_string()).err();
    assert!(matches!(error, Some(OpenError::NewerFormat { found: 99, .. })));
}

#[test]
fn a_session_describes_its_map() {
    let core = Core::new(1 << 30, Arc::new(Silent));
    let map = content(&fixtures::sample_map().to_string()).unwrap();
    let session = MapSession::new(core, map, Arc::new(Silent));
    let info = session.info();
    assert!(info.width > 0 && info.height > 0 && !info.levels.is_empty());
    assert_eq!(session.status().level, Some(info.levels[0].index));
    assert!(matches!(session.status().phase, SessionPhase::WaitingForPacks));
    assert!(session.attach(0).is_err());
    session.detach();
}

#[test]
fn maps_are_checked_and_exported() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.dungeondraft_pack"), fixtures::sample_pack()).unwrap();
    let core = Core::new(1 << 30, Arc::new(Silent));
    let mut map = fixtures::sample_map();
    map["world"]["levels"]["0"]["terrain"]["texture_1"] = "res://textures/terrain/any.png".into();
    let map = content(&map.to_string()).unwrap();
    let session = MapSession::new(core.clone(), map, Arc::new(Silent));
    let info = session.info();
    let settings = |format, ppi| ExportSettings {
        level: info.levels[0].index,
        grid: true,
        format,
        ppi,
        x: 0,
        y: 0,
        width: info.width,
        height: info.height,
    };
    let file = folder.path().join("map.png");
    let path = file.to_string_lossy().into_owned();
    let start = |settings| session.export(settings, path.clone(), Arc::new(Silent));
    assert!(start(settings(ImageFormat::Png, 16)).is_none(), "the packs are not known yet");

    core.set_packs(vec![folder.path().to_string_lossy().into_owned()], Vec::new());
    let begin = std::time::Instant::now();
    while !matches!(session.status().phase, SessionPhase::Ready) {
        assert!(begin.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(core.packs().len(), 1);
    let groups = session.missing();
    let built_in = groups.iter().find(|g| matches!(g.origin, MissingOrigin::BuiltIn));
    assert_eq!(built_in.unwrap().textures[0].places.len(), 1);

    let check = |format, ppi| session.check_export(settings(format, ppi));
    let size = (info.width * 16, info.height * 16);
    assert!(matches!(check(ImageFormat::Png, 16),
        ExportCheck::Possible { width, height } if (width, height) == size));
    let webp = || ImageFormat::Webp { quality: Some(90) };
    let ExportCheck::TooLargeForWebp { highest } = check(webp(), 16_000) else { panic!() };
    assert!(matches!(check(webp(), highest), ExportCheck::Possible { .. }));
    assert!(matches!(check(webp(), highest + 1), ExportCheck::TooLargeForWebp { .. }));
    assert!(matches!(check(ImageFormat::Png, 0), ExportCheck::InvalidArea));

    let export = start(settings(ImageFormat::Png, 16)).unwrap();
    export.wait();
    assert!(matches!(export.progress(), ExportProgress::Finished));
    assert!(file.is_file());
}
