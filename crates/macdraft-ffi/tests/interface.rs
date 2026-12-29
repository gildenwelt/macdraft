//! The interface as the app uses it, as far as this is possible without a window.

use std::sync::Arc;

use macdraft_ffi::{
    back_up_map, Brush, ChangeObserver, ColorFilter, Composition, Core, ElementKind, ExportCheck,
    ExportDefaults, ExportProgress, ExportSettings, GridStyle, Grip, ImageFormat, LevelFile,
    LineProperty, MapArea, MapContent, MapSession, MissingOrigin, ObjectScope, ObjectTag,
    OpenError, PackBuildDefaults, PackBuildError, PackFolder, PackProgress, SaveError,
    SessionPhase, WallJoint, WearChoice,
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
    let core = Core::new(1 << 30, None, Arc::new(Silent));
    let map = content(&fixtures::sample_map().to_string()).unwrap();
    let session = MapSession::new(core, map, None, Arc::new(Silent));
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
    let core = Core::new(1 << 30, None, Arc::new(Silent));
    let mut map = fixtures::sample_map();
    map["world"]["levels"]["0"]["terrain"]["texture_1"] = "res://textures/terrain/any.png".into();
    let levels = &mut map["world"]["levels"];
    levels["1"] = fixtures::empty_map()["world"]["levels"]["0"].clone();
    let map = content(&map.to_string()).unwrap();
    let session = MapSession::new(core.clone(), map, None, Arc::new(Silent));
    let info = session.info();
    let settings = |format, ppi| ExportSettings {
        composition: session.status().composition,
        grid: true,
        format,
        ppi,
        area: MapArea { x: 0, y: 0, width: info.width, height: info.height },
        universal_vtt: false,
    };
    let file = folder.path().join("map.png");
    let path = file.to_string_lossy().into_owned();
    let level = info.levels[0].index;
    let files = || vec![LevelFile { level, below: Some(1), file: path.clone() }];
    let start = |settings| session.export(settings, files(), Arc::new(Silent));
    assert!(start(settings(ImageFormat::Png, 16)).is_none(), "the packs are not known yet");

    core.set_packs(vec![folder.path().to_string_lossy().into_owned()], Vec::new());
    let begin = std::time::Instant::now();
    while !matches!(session.status().phase, SessionPhase::Ready) {
        assert!(begin.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(core.packs().len(), 1);
    session.set_below(Some(1));
    session.set_composition(Composition {
        brightness: 0.25,
        blur: 7.0,
        opacity: 0.5,
        filter: ColorFilter::Sepia,
        light: true,
        light_below: false,
    });
    let status = session.status();
    assert_eq!((status.below, status.composition.blur), (Some(1), 1.0));
    assert!(matches!(status.composition.filter, ColorFilter::Sepia));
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
    let jpeg = || ImageFormat::Jpeg { quality: 90 };
    // Larger than JPEG allows, smaller than any image may be.
    let ppi = 70_000 / info.width.max(info.height);
    let ExportCheck::TooLargeForJpeg { highest } = check(jpeg(), ppi) else { panic!() };
    assert!(matches!(check(jpeg(), highest), ExportCheck::Possible { .. }));
    assert!(matches!(check(jpeg(), highest + 1), ExportCheck::TooLargeForJpeg { .. }));
    assert!(matches!(check(ImageFormat::Png, 0), ExportCheck::InvalidArea));

    let export = start(settings(ImageFormat::Png, 16)).unwrap();
    export.wait();
    assert!(matches!(export.progress(), ExportProgress::Finished));
    assert!(file.is_file());
}

#[test]
fn settings_come_back() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_string_lossy().into_owned();
    let open = || Core::new(1 << 30, Some(path.clone()), Arc::new(Silent));
    let core = open();
    assert!(core.has_new_settings());
    let folders = vec![PackFolder { path: "/packs".into(), bookmark: Some("AA==".into()) }];
    core.set_pack_folders(folders.clone());
    core.set_preferred_packs([("a".into(), "/packs/a".into())].into());
    let defaults = ExportDefaults { ppi: 70, lossless: true, ..core.export_defaults() };
    core.set_export_defaults(defaults.clone());
    let pack_build = PackBuildDefaults {
        folder: folders.first().cloned(),
        author: "A".into(),
        thumbnails: false,
    };
    core.set_pack_build_defaults(pack_build.clone());
    core.save_settings();
    let core = open();
    assert_eq!(core.pack_build_defaults(), pack_build);
    assert!(!core.has_new_settings() && core.settings_problems().is_empty());
    assert_eq!((core.pack_folders(), core.export_defaults()), (folders, defaults));
    assert_eq!(core.preferred_packs()["a"], "/packs/a");
}

#[test]
fn packs_are_built_from_folders() {
    let core = Core::new(1 << 30, None, Arc::new(Silent));
    let folder = tempfile::tempdir().unwrap();
    let path = |inner: &str| folder.path().join(inner).to_string_lossy().into_owned();
    std::fs::create_dir_all(folder.path().join("textures/objects")).unwrap();
    std::fs::write(path("textures/objects/a.png"), b"not really").unwrap();
    assert!(matches!(core.scan_pack(path("nothing")), Err(PackBuildError::Failed { .. })));
    let scan = core.scan_pack(path("")).unwrap();
    assert_eq!((scan.file_count, scan.size, scan.has_id), (1, 10, false));
    assert!(scan.notes.is_empty(), "{:?}", scan.notes);
    let mut form = scan.form;
    form.name = "Mine".into();
    form.overrides_color = true;
    form.red_tolerance = 0.07;
    let job = core.build_pack(
        path(""),
        form.clone(),
        true,
        path("Mine.dungeondraft_pack"),
        Arc::new(Silent),
    );
    job.wait();
    let PackProgress::Finished { files, notes, .. } = job.progress() else { panic!() };
    assert_eq!((files, notes.len()), (3, 1), "the image has no thumbnail");
    let again = core.scan_pack(path("")).unwrap();
    assert!(again.has_id);
    assert_eq!(again.form, form);
}

#[test]
fn map_settings_and_levels_change() {
    let core = Core::new(1 << 30, None, Arc::new(Silent));
    let map = content(&fixtures::sample_map().to_string()).unwrap();
    assert_eq!(core.library_tool(), ElementKind::Objects);
    core.set_library_tool(ElementKind::Roofs);
    assert_eq!(core.library_tool(), ElementKind::Roofs);
    let session = MapSession::new(core.clone(), map, None, Arc::new(Silent));
    let look = session.map_look();
    assert_eq!((look.grid_style, look.wear), (Some(GridStyle::Dotted), WearChoice::None));
    assert!(session.set_grid_style(GridStyle::ThickLine));
    assert!(session.set_building_wear(WearChoice::Dust));
    assert!(!session.set_building_wear(WearChoice::Other));
    assert!(session.set_grid_color(0x7fff_0000));
    assert!(session.set_ambient_light(0xff20_3040));
    assert_eq!(session.ambient_light(), Some(0xff20_3040));
    assert!(session.rename_level(0, "Cellar".into()));
    let look = session.map_look();
    assert_eq!(look.grid_color, 0x7fff_0000);
    assert_eq!((look.grid_style, look.wear), (Some(GridStyle::ThickLine), WearChoice::Dust));
    let changed = session.with_new_level("Attic".into(), Some(0), true).unwrap();
    assert_eq!(changed.level, 0);
    let next = MapSession::new(core, changed.content, None, Arc::new(Silent));
    let labels: Vec<String> = next.info().levels.into_iter().map(|level| level.label).collect();
    assert_eq!(labels, ["Attic", "Cellar"]);
    assert!(next.with_level_order(vec![0, 0]).is_err());
    assert_eq!(next.without_level(0).unwrap().level, 0);
}

#[test]
fn maps_are_edited_and_saved() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("a.dungeondraft_map");
    let path = file.to_string_lossy().into_owned();
    back_up_map(path.clone()).unwrap();
    let core = Core::new(1 << 30, None, Arc::new(Silent));
    let map = fixtures::sample_map().to_string();
    let session = MapSession::new(core, content(&map).unwrap(), None, Arc::new(Silent));
    let before = session.status().selection;
    session.choose_all();
    assert!(session.status().selection > before);
    let chosen = session.chosen();
    assert!(chosen.count > 0);
    let original = session.text().unwrap();
    std::fs::write(&file, &original).unwrap();
    assert!(session.delete_chosen());
    assert_eq!(session.chosen().count, 0);
    assert_ne!(session.text().unwrap(), original);
    assert!(session.undo());
    assert_eq!(session.text().unwrap(), original);
    back_up_map(path).unwrap();
    assert_eq!(std::fs::read(folder.path().join("a.dungeondraft_map.bak")).unwrap(), original);
    let lost = folder.path().join("a.dungeondraft_map/b").to_string_lossy().into_owned();
    assert!(matches!(back_up_map(lost), Err(SaveError::Backup { .. })));
}

#[test]
fn objects_are_found_and_placed() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.dungeondraft_pack"), fixtures::sample_pack()).unwrap();
    let core = Core::new(1 << 30, None, Arc::new(Silent));
    let map = content(&fixtures::sample_map().to_string()).unwrap();
    let session = MapSession::new(core.clone(), map, None, Arc::new(Silent));
    let objects = |scope| session.textures(ElementKind::Objects, scope, String::new(), None, None);
    assert_eq!(objects(ObjectScope::All).count(), 0, "the packs are not known yet");
    core.set_packs(vec![folder.path().to_string_lossy().into_owned()], Vec::new());
    let begin = std::time::Instant::now();
    while !matches!(session.status().phase, SessionPhase::Ready) {
        assert!(begin.elapsed().as_secs() < 60);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let found = objects(ObjectScope::All);
    assert_eq!((found.count(), found.unavailable()), (2, 0));
    assert_eq!(core.object_tags(None), [ObjectTag { name: "Colorable".into(), count: 1 }]);
    let chair = fixtures::texture("objects/chair.png");
    core.set_favorite_object(chair.clone(), true);
    core.set_favorite_object("res://packs/lost/textures/objects/a.png".into(), true);
    assert_eq!(core.favorite_objects().len(), 2);
    let favorites = objects(ObjectScope::Favorites);
    assert_eq!((favorites.count(), favorites.unavailable()), (1, 1));
    session.start_placing(chair.clone());
    let brush = session.brush();
    assert_eq!((brush.texture.clone(), brush.is_colorable), (Some(chair), true));
    session.set_brush(Brush { color: 0xff01_0203, ..brush });
    core.set_snaps(true);
    assert!(core.snaps());
    session.resize(300.0, 200.0, 1.0);
    session.fit();
    assert!(session.place(150.0, 100.0, false));
    let text = String::from_utf8(session.text().unwrap()).unwrap();
    assert!(text.contains(r#""custom_color": "ff010203""#) && session.undo());
    session.stop_placing();
    assert_eq!(session.brush().texture, None);

    session.start_placing(fixtures::texture("walls/brick.png"));
    assert_eq!(session.brush().kind, ElementKind::Walls);
    core.set_snaps(false);
    session.place(100.0, 100.0, false);
    session.place(200.0, 100.0, false);
    session.place(200.0, 150.0, false);
    session.remove_last_point();
    assert!(session.is_drawing() && session.finish_line());
    session.stop_placing();
    assert!(!session.open_points(150.0, 100.0));
    let chosen = session.chosen();
    assert!(chosen.shows_points && chosen.walls == 1, "{chosen:?}");
    assert_eq!(session.grip(100.0, 100.0), Grip::Point);
    assert!(session.set_property(LineProperty::Joint { joint: WallJoint::Round }));
    assert_eq!(session.chosen().joint, Some(WallJoint::Round));
    session.close_points();
    assert!(session.undo() && session.undo() && !session.chosen().shows_points);
}
