//! New packs from folders (REQ-045).

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use macdraft_app::{PackBuild, PackJob, PackState, Settings, Workspace};
use macdraft_core::pack::{thumbnail_place, Pack, PackForm};
use tempfile::TempDir;

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 30, 255]));
    let mut file = Cursor::new(Vec::new());
    image.write_to(&mut file, image::ImageFormat::Png).unwrap();
    file.into_inner()
}

fn source() -> TempDir {
    let folder = TempDir::new().unwrap();
    for (inner, bytes) in [
        ("textures/objects/crate.png", png(300, 150)),
        ("textures/walls/brick.png", png(512, 128)),
        ("textures/walls/brick_end.png", png(64, 128)),
        ("textures/tilesets/smart/wood.png", png(1024, 2048)),
        ("textures/objects/broken.png", b"no image".to_vec()),
    ] {
        let path = folder.path().join(inner);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    folder
}

fn finished(job: &PackJob) -> PackState {
    let start = Instant::now();
    while matches!(job.state(), PackState::Running { .. }) {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    job.state()
}

fn size(bytes: &[u8]) -> (u32, u32) {
    let image = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().unwrap();
    image.into_dimensions().unwrap()
}

#[test]
fn a_folder_becomes_a_pack_with_thumbnails() {
    let source = source();
    let out = TempDir::new().unwrap();
    let target = out.path().join("Mine.dungeondraft_pack");
    let workspace = Workspace::new(1 << 30, Settings::open(None), || ());
    let form = PackForm { name: "Mine".into(), ..PackForm::default() };
    let request =
        PackBuild { folder: source.path().into(), form, thumbnails: true, target: target.clone() };
    let job = PackJob::start(&workspace, request.clone(), || ());
    let PackState::Finished(outcome) = finished(&job) else { panic!("{:?}", job.state()) };
    assert_eq!(outcome.files, 2 + 5 + 4, "descriptions, files and thumbnails");
    assert_eq!(outcome.notes, ["1 images got no thumbnail, they cannot be read"]);

    let pack = Pack::open(&target).unwrap();
    assert_eq!(pack.id(), outcome.id);
    let thumbnail = |inner: &str| {
        let (place, _) = thumbnail_place(pack.id(), inner).unwrap();
        size(&pack.read(&place).unwrap())
    };
    assert_eq!(thumbnail("textures/objects/crate.png"), (64, 32));
    assert_eq!(thumbnail("textures/walls/brick.png"), (128, 32));
    assert_eq!(thumbnail("textures/tilesets/smart/wood.png"), (64, 64));

    // The library finds it.
    workspace.set_packs(vec![out.path().into()], Vec::new());
    let start = Instant::now();
    while workspace.pack_status().is_scanning {
        assert!(start.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(workspace.library().unwrap().pack(pack.id()).is_some());

    // The command line tool builds the same file again, with the id from pack.json.
    let again = out.path().join("again.dungeondraft_pack");
    let status = Command::new(env!("CARGO_BIN_EXE_macdraft"))
        .args(["pack", "create"])
        .arg(source.path())
        .arg("-o")
        .arg(&again)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&status.stdout);
    assert_eq!(status.status.code(), Some(1), "notes about the broken image: {text}");
    assert!(text.contains(&format!("Pack {} written with 11 files", pack.id())), "{text}");
    assert_eq!(fs::read(&again).unwrap(), fs::read(&target).unwrap());

    // Without thumbnails, and with own thresholds.
    let status = Command::new(env!("CARGO_BIN_EXE_macdraft"))
        .args(["pack", "create", "--json", "--no-thumbnails", "--name", "Other"])
        .args(["--color-overrides", "0.3,0.05,0.1", "-o"])
        .arg(&again)
        .arg(source.path())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&status.stdout);
    let created: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(created["files"], 7);
    let other = Pack::open(&again).unwrap();
    assert_eq!(other.description.name, "Other");
    assert_eq!(other.description.color_overrides.unwrap().red_tolerance, 0.05);
    let status = Command::new(env!("CARGO_BIN_EXE_macdraft"))
        .args(["pack", "create", "--color-overrides", "0.3,0.05", "-o"])
        .arg(&again)
        .arg(source.path())
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(2));
}

#[test]
fn a_cancelled_build_leaves_the_old_pack() {
    let source = source();
    let out = TempDir::new().unwrap();
    let target: PathBuf = out.path().join("Mine.dungeondraft_pack");
    fs::write(&target, b"old").unwrap();
    let workspace = Workspace::new(1 << 30, Settings::open(None), || ());
    let form = PackForm { name: "Mine".into(), ..PackForm::default() };
    let request =
        PackBuild { folder: source.path().into(), form, thumbnails: true, target: target.clone() };
    let job = PackJob::start(&workspace, request, || ());
    job.cancel();
    job.wait();
    // It may have ended before it heard of it.
    match job.state() {
        PackState::Cancelled => assert_eq!(fs::read(&target).unwrap(), b"old"),
        PackState::Finished(_) => assert!(Pack::open(&target).is_ok()),
        state => panic!("{state:?}"),
    }
    assert_eq!(fs::read_dir(out.path()).unwrap().count(), 1);

    let form = PackForm::default();
    let request = PackBuild { folder: source.path().into(), form, thumbnails: false, target };
    let job = PackJob::start(&workspace, request, || ());
    assert_eq!(finished(&job), PackState::Failed("the pack needs a name".into()));
}
