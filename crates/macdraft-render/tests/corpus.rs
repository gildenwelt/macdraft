//! Draws real files. They are private and not part of the repository (DEC-013).

use std::path::PathBuf;
use std::sync::Arc;

use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::scene::{Scene, SceneOptions};
use macdraft_render::{Gpu, Images, Renderer};

#[test]
#[ignore = "needs real files, run make test-corpus"]
fn every_level_can_be_drawn() {
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    let root = PathBuf::from(root);
    let library = Arc::new(Library::scan(&[root.join("packs")]));
    let gpu = Arc::new(Gpu::new().unwrap());
    let mut count = 0;
    for file in std::fs::read_dir(root.join("maps")).unwrap() {
        let file = file.unwrap().path();
        if file.extension().is_none_or(|e| e != "dungeondraft_map") {
            continue;
        }
        let map = Arc::new(MapFile::open(&file).unwrap());
        let images = Arc::new(Images::new(map.clone(), library.clone()));
        for level in &map.world.levels {
            let scene = Scene::build(&map, level, &library, &*images, SceneOptions { grid: true });
            let scene = Arc::new(scene);
            let mut renderer =
                Renderer::new(gpu.clone(), scene, images.clone(), Default::default());
            let (width, height) = (map.world.width * 8, map.world.height * 8);
            let image = renderer.draw(8, [0, 0], [width.min(2048), height.min(2048)]).unwrap();
            assert!(image.iter().any(|byte| *byte != 0), "{} is empty", file.display());
            assert!(renderer.failed().is_empty(), "{}: {:?}", file.display(), renderer.failed());
            count += 1;
        }
    }
    assert!(count > 0, "no maps found");
    eprintln!("{count} levels drawn");
}

/// Thumbnails for new packs from real images (REQ-045). Only small packs, for the time.
#[test]
#[ignore = "needs real files, run make test-corpus"]
fn images_of_packs_get_thumbnails() {
    use macdraft_core::pack::{thumbnail_place, Pack};
    use macdraft_render::{pack_thumbnail, thumbnail};
    use rayon::prelude::*;
    let root = std::env::var_os("MACDRAFT_CORPUS").expect("MACDRAFT_CORPUS is not set");
    let packs = walkdir::WalkDir::new(PathBuf::from(root).join("packs")).follow_links(true);
    let (mut count, mut failures) = (0, Vec::new());
    for file in packs.sort_by_file_name() {
        let file = file.unwrap().into_path();
        let is_pack = file.extension().is_some_and(|e| e == "dungeondraft_pack");
        if !is_pack || std::fs::metadata(&file).unwrap().len() > 30 << 20 {
            continue;
        }
        let Ok(pack) = Pack::open(&file) else { continue };
        let root = format!("res://packs/{}/", pack.id());
        let images: Vec<(&String, &str)> = pack
            .entries()
            .keys()
            .filter_map(|path| {
                let inner = path.strip_prefix(&root)?;
                Some((path, thumbnail_place(pack.id(), inner)?.1))
            })
            .collect();
        let failed: Vec<String> = images
            .par_iter()
            .filter_map(|(path, kind)| {
                let bytes = pack.read(path).ok()?;
                // Images that cannot be read at all are no fault of the thumbnails.
                let readable = thumbnail(&bytes, 64, false).is_ok();
                (readable && pack_thumbnail(&bytes, kind).is_err()).then(|| (*path).clone())
            })
            .collect();
        failures.extend(failed);
        count += images.len();
    }
    assert!(failures.is_empty(), "{failures:#?}");
    assert!(count > 0, "no images found");
    eprintln!("{count} thumbnails made");
}
