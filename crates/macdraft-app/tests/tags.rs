//! Tags of the library: those of the packs, or the user's own (REQ-039).

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use macdraft_app::{Kind, Scope, Session, Settings, TagFilter, TagsMode, Workspace};
use macdraft_core::map::MapFile;
use macdraft_fixtures as fixtures;
use tempfile::TempDir;

/// A pack with two objects, one of them tagged, and a set.
fn workspace(settings: Settings) -> (TempDir, Workspace, Session) {
    let folder = tempfile::tempdir().unwrap();
    let tags =
        br#"{"tags": {"Trees": ["textures/objects/oak.png"],}, "sets": {"Forest": ["Trees"]}}"#;
    let files: [(&str, &[u8]); 3] = [
        ("textures/objects/oak.png", b""),
        ("textures/objects/rock.png", b""),
        ("data/default.dungeondraft_tags", tags),
    ];
    fs::write(folder.path().join("a.dungeondraft_pack"), fixtures::pack("Wood", "1", &files))
        .unwrap();
    let workspace = Workspace::new(1 << 30, settings, || ());
    workspace.set_packs(vec![folder.path().to_owned()], Vec::new());
    let start = Instant::now();
    while workspace.pack_status().is_scanning || workspace.library().is_none() {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    let map = MapFile::from_bytes(fixtures::empty_map().to_string().as_bytes()).unwrap();
    let session = Session::new(&workspace, Arc::new(map), None, || ());
    (folder, workspace, session)
}

fn found(session: &Session, filter: &TagFilter) -> Vec<String> {
    let choices = session.textures(Kind::Objects, Scope::All, "", None, Some(filter));
    let names = choices.textures.iter().map(|c| c.texture.path().rsplit('/').next().unwrap());
    names.map(str::to_owned).collect()
}

fn filter(set: Option<&str>, tags: &[&str]) -> TagFilter {
    TagFilter { set: set.map(str::to_owned), tags: tags.iter().map(|t| (*t).to_owned()).collect() }
}

#[test]
fn the_library_filters_by_the_tags_of_the_packs_or_the_own_ones() {
    let settings_folder = tempfile::tempdir().unwrap();
    let settings = Settings::open(Some(settings_folder.path().to_owned()));
    let (_packs, workspace, session) = workspace(settings);
    assert_eq!(workspace.settings().tags_mode(), TagsMode::Packs);
    assert_eq!(workspace.tag_counts(None), [("Trees".to_owned(), 1)]);
    assert_eq!(found(&session, &filter(None, &[])), ["oak.png", "rock.png"]);
    assert_eq!(found(&session, &filter(None, &["Trees"])), ["oak.png"]);
    assert_eq!(found(&session, &filter(Some("Forest"), &[])), ["oak.png"]);
    assert!(found(&session, &filter(Some("Unknown"), &[])).is_empty());
    assert!(workspace.own_tags().is_none());

    // The own tags start as a copy and take the place of those of the packs.
    workspace.copy_pack_tags().unwrap();
    workspace.settings().set_tags_mode(TagsMode::Own);
    let rock = "res://packs/Wood/textures/objects/rock.png";
    assert!(workspace
        .change_own_tags(|book| book.add_tag("Stones") && book.set_tagged("Stones", rock, true))
        .unwrap());
    assert!(!workspace.change_own_tags(|book| book.add_tag("Stones")).unwrap());
    assert_eq!(found(&session, &filter(None, &["Stones", "Trees"])), ["oak.png", "rock.png"]);
    workspace.settings().set_tags_mode(TagsMode::Packs);
    assert!(found(&session, &filter(None, &["Stones"])).is_empty());

    // They are kept in a file, which can be exported and imported.
    let file = settings_folder.path().join("tags.dungeondraft_tags");
    assert!(fs::read_to_string(&file).unwrap().contains("Stones"));
    let again = Workspace::new(1 << 30, Settings::open(Some(settings_folder.path().into())), || ());
    assert!(again.own_tags().unwrap().tags.contains_key("Stones"));
    let exported = settings_folder.path().join("export/mine.dungeondraft_tags");
    workspace.export_tags(&exported).unwrap();
    fs::write(&file, "{\"tags\": {\"Other\": []}}").unwrap();
    let problems = again.import_tags(&exported).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    assert!(again.own_tags().unwrap().tags.contains_key("Stones"));
    fs::write(&exported, "{\"tags\": {\"Kept\": [], \"Wrong\": 1}}").unwrap();
    assert_eq!(again.import_tags(&exported).unwrap().len(), 1);
    assert_eq!(again.tag_problems().len(), 1, "kept until the next change");
    fs::write(&exported, "[").unwrap();
    assert!(again.import_tags(&exported).is_err());
}

#[test]
fn a_damaged_own_file_is_reported() {
    let settings_folder = tempfile::tempdir().unwrap();
    fs::write(settings_folder.path().join("tags.dungeondraft_tags"), "{").unwrap();
    let settings = Settings::open(Some(settings_folder.path().to_owned()));
    let (_packs, workspace, _session) = workspace(settings);
    assert!(workspace.own_tags().is_none());
    assert_eq!(workspace.tag_problems().len(), 1);

    // Without a folder for the settings the own tags last until the program ends.
    let (_packs, workspace, _session) = workspace_without_folder();
    assert!(workspace.change_own_tags(|book| book.add_tag("A")).is_err());
    assert!(workspace.own_tags().unwrap().tags.contains_key("A"));
}

fn workspace_without_folder() -> (TempDir, Workspace, Session) {
    workspace(Settings::open(None))
}

#[test]
fn all_objects_can_be_listed_for_tags() {
    let (_packs, workspace, _session) = workspace_without_folder();
    assert_eq!(workspace.objects("", None).textures.len(), 2);
    assert_eq!(workspace.objects("rock", None).textures.len(), 1);
    assert!(workspace.objects("", Some("Other")).textures.is_empty());
}
