//! Painting the terrain (REQ-025).

use macdraft_core::edit::{Edit, Editor, TerrainBrush, TerrainSwitch, TerrainWeights};
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_fixtures::{self as fixtures, texture, HEIGHT, WIDTH};
use proptest::prelude::*;
use serde_json::Value;

const BRUSH: TerrainBrush = TerrainBrush { radius: 256.0, strength: 4.0 };

fn read(map: &Value) -> MapFile {
    MapFile::from_bytes(map.to_string().as_bytes()).unwrap()
}

fn weights(map: &MapFile) -> TerrainWeights {
    TerrainWeights::of(&map.world.levels[0], WIDTH as u32, HEIGHT as u32).unwrap()
}

/// Applies the edit, checks that the map reads the same from its text, and that taking it back
/// gives the same bytes.
fn apply(map: &mut MapFile, edit: &Edit) {
    let before = map.to_text();
    assert!(map.apply(edit));
    map.to_checked_text().unwrap();
    let mut back = map.clone();
    assert!(back.apply(&edit.opposite()));
    assert_eq!(back.to_text(), before);
}

/// Weights of one sample: slots 1 to 4, then 5 to 8.
fn sample(map: &MapFile, column: usize, row: usize) -> Vec<u8> {
    let terrain = map.world.levels[0].terrain.as_ref().unwrap();
    let at = (row * WIDTH * 4 + column) * 4;
    terrain.weights.iter().flat_map(|w| w[at..at + 4].to_vec()).collect()
}

#[test]
fn a_brush_moves_weights_towards_its_slot() {
    let mut map = read(&fixtures::empty_map());
    let mut weights = weights(&map);
    assert!(weights.dab(1, Vec2::new(256.0, 256.0), &BRUSH, 0.1));
    assert!(!weights.dab(1, Vec2::new(256.0, 256.0), &BRUSH, 0.0), "no time, no change");
    assert!(!weights.dab(4, Vec2::new(256.0, 256.0), &BRUSH, 0.1), "only four slots");
    assert!(!weights.dab(1, Vec2::new(-900.0, 256.0), &BRUSH, 0.1), "outside the map");
    let edit = Editor::new(&map, 0).unwrap().paint_terrain(&weights);
    apply(&mut map, &edit);
    let middle = sample(&map, 3, 3);
    assert!(middle[1] > 50 && middle[0] < 205, "{middle:?}");
    assert!((i32::from(middle[0]) + i32::from(middle[1]) - 255).abs() <= 1);
    assert_eq!(sample(&map, 10, 7), vec![255, 0, 0, 0], "outside the brush");
    assert!(map.world.levels[0].terrain.as_ref().unwrap().slots[1].used);

    // Holding still makes it stronger, up to the slot alone.
    let mut weights = self::weights(&map);
    for _ in 0..40 {
        weights.dab(1, Vec2::new(256.0, 256.0), &BRUSH, 0.1);
    }
    let edit = Editor::new(&map, 0).unwrap().paint_terrain(&weights);
    apply(&mut map, &edit);
    assert_eq!(sample(&map, 3, 3), vec![0, 255, 0, 0]);
}

#[test]
fn eight_slots_are_painted_across_both_weight_maps() {
    let mut map = read(&fixtures::empty_map());
    let library = Library::default();
    let edit = Editor::new(&map, 0).unwrap().set_terrain_switch(TerrainSwitch::Eight, true);
    apply(&mut map, &edit);
    assert_eq!(map.world.levels[0].terrain.as_ref().unwrap().slots.len(), 8);
    assert!(map.to_text().contains("\"expand_slots\": true"));
    let grass = TextureRef::new(texture("terrain/grass.png"));
    let edit = Editor::new(&map, 0).unwrap().set_terrain_texture(&library, 6, &grass);
    apply(&mut map, &edit);
    let mut weights = weights(&map);
    for _ in 0..40 {
        weights.dab(6, Vec2::new(256.0, 256.0), &BRUSH, 0.1);
    }
    let edit = Editor::new(&map, 0).unwrap().paint_terrain(&weights);
    apply(&mut map, &edit);
    assert_eq!(sample(&map, 3, 3), vec![0, 0, 0, 0, 0, 0, 255, 0]);
    let slot = &map.world.levels[0].terrain.as_ref().unwrap().slots[6];
    assert!(slot.used && slot.texture == Some(grass));

    // Four slots drop the others, as the original does.
    let edit = Editor::new(&map, 0).unwrap().set_terrain_switch(TerrainSwitch::Eight, false);
    apply(&mut map, &edit);
    let text = map.to_text();
    assert!(!text.contains("splat2") && !text.contains("texture_7"));
    assert_eq!(sample(&map, 3, 3), vec![0, 0, 0, 0]);
}

#[test]
fn filling_and_switches_change_the_whole_level() {
    let mut map = read(&fixtures::empty_map());
    let edit = Editor::new(&map, 0).unwrap().fill_terrain(3);
    apply(&mut map, &edit);
    assert_eq!(sample(&map, 0, 0), vec![0, 0, 0, 255]);
    assert_eq!(sample(&map, WIDTH * 4 - 1, HEIGHT * 4 - 1), vec![0, 0, 0, 255]);
    assert!(Editor::new(&map, 0).unwrap().fill_terrain(4).is_empty());
    assert!(Editor::new(&map, 0).unwrap().fill_terrain(3).is_empty(), "nothing changes");

    let edit = Editor::new(&map, 0).unwrap().set_terrain_switch(TerrainSwitch::Smooth, true);
    apply(&mut map, &edit);
    assert!(map.world.levels[0].terrain.as_ref().unwrap().smooth_blending);
    let edit = Editor::new(&map, 0).unwrap().set_terrain_switch(TerrainSwitch::Visible, false);
    apply(&mut map, &edit);
    assert!(!map.world.levels[0].terrain.as_ref().unwrap().enabled);
    let level = &map.world.levels[0];
    assert!(TerrainWeights::of(level, WIDTH as u32, HEIGHT as u32).is_none(), "hidden terrain");
}

#[test]
fn a_new_terrain_texture_lists_its_pack() {
    let mut map = read(&fixtures::empty_map());
    let folder = tempfile::tempdir().unwrap();
    let pack = fixtures::pack("Other", "3", &[("textures/terrain/sand.png", b"")]);
    std::fs::write(folder.path().join("a.dungeondraft_pack"), pack).unwrap();
    let library = Library::scan(&[folder.path()]);
    let texture = TextureRef::new("res://packs/Other/textures/terrain/sand.png");
    let edit = Editor::new(&map, 0).unwrap().set_terrain_texture(&library, 2, &texture);
    let before = map.header.packs.len();
    apply(&mut map, &edit);
    assert_eq!(map.header.packs.len(), before + 1);
    assert_eq!(map.world.levels[0].terrain.as_ref().unwrap().slots[2].texture, Some(texture));
}

#[test]
fn unreadable_weights_are_not_painted_but_filled() {
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["terrain"]["splat"] = fixtures::byte_list(&[1, 2, 3]).into();
    let mut map = read(&document);
    assert!(TerrainWeights::of(&map.world.levels[0], WIDTH as u32, HEIGHT as u32).is_none());
    let edit = Editor::new(&map, 0).unwrap().fill_terrain(0);
    apply(&mut map, &edit);
    assert_eq!(sample(&map, 5, 5), vec![255, 0, 0, 0]);
}

proptest! {
    #[test]
    fn painting_never_fails(
        steps in prop::collection::vec(
            (0usize..9, -1e6..1e6f64, -1e6..1e6f64, -10.0..1e7f64, -1.0..100.0f64, -1.0..2.0f64),
            1..12)
    ) {
        let mut map = read(&fixtures::empty_map());
        let mut weights = weights(&map);
        for (slot, x, y, radius, strength, seconds) in steps {
            let brush = TerrainBrush { radius, strength };
            weights.dab(slot, Vec2::new(x / 1e3, y / 1e3), &brush, seconds);
            weights.dab(slot, Vec2::new(x, y), &brush, seconds);
        }
        let edit = Editor::new(&map, 0).unwrap().paint_terrain(&weights);
        apply(&mut map, &edit);
    }
}

#[test]
fn a_texture_goes_into_the_active_brush_or_a_free_one() {
    let mut map = read(&fixtures::empty_map());
    let library = Library::default();
    let take = |map: &MapFile, path: &str, current| {
        let texture = TextureRef::new(texture(path));
        Editor::new(map, 0).unwrap().take_terrain_slot(&library, &texture, current)
    };
    // A little of the brush in its own corner of the map.
    let paint = |map: &mut MapFile, slot: usize| {
        let mut weights = weights(map);
        let at = Vec2::new(32.0 + 64.0 * slot as f64, 32.0);
        weights.dab(slot, at, &TerrainBrush { radius: 40.0, strength: 20.0 }, 0.25);
        let edit = Editor::new(map, 0).unwrap().paint_terrain(&weights);
        apply(map, &edit);
    };
    // Brush 1 holds it already.
    let (edit, slot) = take(&map, "terrain/grass.png", None);
    assert!(edit.is_empty() && slot == Some(0));
    // Brush 3 has no texture, brushes 2 and 4 have one painted nowhere.
    for (name, expected) in
        [("terrain/sand.png", 2), ("terrain/rock.png", 1), ("terrain/mud.png", 3)]
    {
        let (edit, slot) = take(&map, name, None);
        assert_eq!(slot, Some(expected), "{name}");
        apply(&mut map, &edit);
        paint(&mut map, expected);
    }
    // The active brush gets the texture, also if it is painted.
    let (edit, slot) = take(&map, "terrain/clay.png", Some(1));
    assert_eq!(slot, Some(1));
    apply(&mut map, &edit);
    let terrain = map.world.levels[0].terrain.as_ref().unwrap();
    assert_eq!(terrain.slots[1].texture, Some(TextureRef::new(texture("terrain/clay.png"))));
    assert!(take(&map, "terrain/clay.png", Some(1)).0.is_empty());

    // All four are taken: eight brushes, in one step.
    let (edit, slot) = take(&map, "terrain/snow.png", None);
    assert_eq!(slot, Some(4));
    apply(&mut map, &edit);
    let terrain = map.world.levels[0].terrain.as_ref().unwrap();
    assert_eq!(terrain.slots.len(), 8);
    paint(&mut map, 4);
    for (at, name) in ["terrain/a.png", "terrain/b.png", "terrain/c.png"].iter().enumerate() {
        let (edit, slot) = take(&map, name, None);
        assert_eq!(slot, Some(5 + at));
        apply(&mut map, &edit);
        paint(&mut map, 5 + at);
    }

    // All eight are taken: nothing without an active brush.
    assert!(Editor::new(&map, 0).unwrap().terrain_is_full());
    let (edit, slot) = take(&map, "terrain/d.png", None);
    assert!(edit.is_empty() && slot.is_none());
    let (edit, slot) = take(&map, "terrain/d.png", Some(6));
    assert_eq!(slot, Some(6));
    apply(&mut map, &edit);
}

#[test]
fn the_transition_is_a_field_of_its_own() {
    let mut map = read(&fixtures::empty_map());
    let original = map.to_text();
    let terrain = |map: &MapFile| map.world.levels[0].terrain.clone().unwrap();
    assert_eq!(terrain(&map).transition, 0.04);
    let edit = Editor::new(&map, 0).unwrap().set_terrain_transition(0.2);
    apply(&mut map, &edit);
    assert!((terrain(&map).transition - 0.2).abs() < 1e-6);
    assert!(map.to_text().contains("\"macdraft_transition\""));
    assert!(map.issues.is_empty(), "{:?}", map.issues);
    // The usual width removes the field again.
    let edit = Editor::new(&map, 0).unwrap().set_terrain_transition(0.04);
    apply(&mut map, &edit);
    assert_eq!(map.to_text(), original);
    assert!(Editor::new(&map, 0).unwrap().set_terrain_transition(0.04).is_empty());
    // Too wide is limited.
    let edit = Editor::new(&map, 0).unwrap().set_terrain_transition(9.0);
    apply(&mut map, &edit);
    assert_eq!(terrain(&map).transition, 0.5);

    // A value that is no number is reported and kept.
    let mut document = fixtures::empty_map();
    document["world"]["levels"]["0"]["terrain"]["macdraft_transition"] = "wide".into();
    let map = read(&document);
    assert_eq!(map.world.levels[0].terrain.as_ref().unwrap().transition, 0.04);
    assert!(map.issues.iter().any(|i| format!("{i:?}").contains("macdraft_transition")));
    assert!(map.to_text().contains("\"wide\""));
}
