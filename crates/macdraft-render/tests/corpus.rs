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
