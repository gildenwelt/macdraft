//! New maps (REQ-026).

use std::sync::Arc;

use macdraft_core::library::Library;
use macdraft_core::map::{MapError, MapFile, NewMap};
use macdraft_core::scene::{Assets, Scene, SceneOptions, TextShape};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;

/// No images and no fonts.
struct Nothing;

impl Assets for Nothing {
    fn size(&self, _: &TextureRef) -> Option<(u32, u32)> {
        None
    }

    fn outlines(&self, _: &TextureRef) -> Arc<Vec<Vec<Vec2>>> {
        Arc::default()
    }

    fn text(&self, _: &str, _: &str) -> TextShape {
        TextShape::default()
    }
}

fn new_map(width: u32, height: u32) -> NewMap {
    NewMap {
        width,
        height,
        wall_shadow: true,
        object_shadow: false,
        building_wear: true,
        ..NewMap::default()
    }
}

#[test]
fn a_new_map_reads_without_problems() {
    let library = Library::default();
    for (width, height) in [(1, 1), (35, 20), (11, 8), (3, 50)] {
        let map = MapFile::new_map(&new_map(width, height), &library).unwrap();
        assert!(map.issues.is_empty(), "{width}×{height}: {:?}", map.issues);
        assert_eq!((map.world.width, map.world.height), (width, height));
        assert!(!map.world.object_shadow && map.world.wall_shadow);
        // Read again from its own text, it says the same.
        let text = map.to_checked_text().unwrap();
        let again = MapFile::from_bytes(text.as_bytes()).unwrap();
        assert_eq!(again.to_text(), text);
        let level = &map.world.levels[0];
        let terrain = level.terrain.as_ref().unwrap();
        assert!(terrain.slots[0].used && terrain.slots[1..].iter().all(|slot| !slot.used));
        let scene = Scene::build(&map, level, &library, &Nothing, SceneOptions::default());
        assert!(scene.terrain.is_some());
    }
}

#[test]
fn a_new_map_may_have_its_own_terrain_and_no_wear() {
    let library = Library::default();
    let texture = TextureRef::new("res://packs/abc/textures/terrain/moss.png");
    let new = NewMap { terrain: Some(texture.clone()), building_wear: false, ..new_map(4, 3) };
    let map = MapFile::new_map(&new, &library).unwrap();
    assert!(map.issues.is_empty(), "{:?}", map.issues);
    let terrain = map.world.levels[0].terrain.as_ref().unwrap();
    assert_eq!(terrain.slots[0].texture, Some(texture));
    assert!(map.to_text().contains("\"building_wear\": null"));
}

#[test]
fn sizes_beyond_the_limits_are_refused() {
    let library = Library::default();
    for (width, height) in [(0, 5), (5, 0), (501, 5), (5, 501)] {
        let refused = MapFile::new_map(&new_map(width, height), &library);
        assert!(matches!(refused, Err(MapError::InvalidSize)), "{width}×{height}");
    }
}
