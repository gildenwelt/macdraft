//! Small synthetic maps with pixels that can be calculated.

use std::fs;
use std::io::Cursor;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgba, RgbaImage};
use macdraft_core::edit::{self, Editor, NewLight, NewPortal, TerrainBrush, TerrainWeights};
use macdraft_core::library::Library;
use macdraft_core::map::{MapFile, NewMap};
use macdraft_core::scene::{Scene, SceneOptions};
use macdraft_core::texture::TextureRef;
use macdraft_core::variant::Vec2;
use macdraft_fixtures::{self as fixtures, texture, PACK};
use macdraft_render::{
    decode_picture, export, Area, Composition, ExportError, ExportOptions, Filter, Fonts, Format,
    Gpu, Images, Marks, Renderer, RendererOptions, Selection, Trace, Viewport,
};
use serde_json::{json, Value};
use tempfile::TempDir;

/// Pixels per cell, so one pixel is four map units and the map has 192 x 128 pixels.
const PPI: u32 = 64;
const MIDDLE: (u32, u32) = (96, 64);
const GROUND: [u8; 4] = [0, 128, 0, 255];
const RED: [u8; 4] = [200, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 200, 255];
const YELLOW: [u8; 4] = [200, 200, 0, 255];
const WHITE: [u8; 4] = [255; 4];

fn solid(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    encode(&RgbaImage::from_pixel(width, height, Rgba(color)))
}

fn encode(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::Png).unwrap();
    bytes.into_inner()
}

struct Fixture {
    _folder: TempDir,
    library: Arc<Library>,
    gpu: Arc<Gpu>,
    fonts: Arc<Fonts>,
}

impl Fixture {
    fn new() -> Self {
        let checks = RgbaImage::from_fn(64, 64, |x, y| {
            Rgba([
                (x * 4) as u8,
                (y * 4) as u8,
                if (x / 8 + y / 8) % 2 == 0 { 255 } else { 0 },
                255,
            ])
        });
        // Larger than the used part. Every second tile is white, the rest must never be seen.
        let tiles = RgbaImage::from_fn(1280, 1280, |x, y| {
            Rgba(match (x / 256, y / 256) {
                (4.., _) | (_, 4..) => RED,
                (x, y) if (x + y) % 2 == 0 => WHITE,
                _ => BLUE,
            })
        });
        let tileset = br#"{"path": "textures/tilesets/simple/red.png", "name": "Red", "type": "custom_color", "color": "ff0000ff"}"#;
        // Every tile has its place as its colour.
        let smart = RgbaImage::from_fn(1024, 2048, |x, y| {
            Rgba([(x / 256 * 60) as u8, (y / 256 * 30) as u8, 0, 255])
        });
        // Opaque only in the left half.
        let half = RgbaImage::from_fn(64, 64, |x, _| Rgba(if x < 32 { RED } else { [0; 4] }));
        // Opaque only along both sides of a path, like the edge of a cliff.
        let rim = RgbaImage::from_fn(64, 64, |_, y| {
            Rgba(if !(8..56).contains(&y) { RED } else { [0; 4] })
        });
        let files: [(&str, Vec<u8>); 22] = [
            ("textures/tilesets/smart/places.png", encode(&smart)),
            ("textures/caves/colorable/floor.png", solid(64, 64, WHITE)),
            ("textures/caves/colorable/wall.png", solid(64, 32, WHITE)),
            ("textures/materials/ice_tile.png", solid(64, 64, YELLOW)),
            ("textures/materials/ice_border.png", solid(64, 16, RED)),
            ("textures/lights/flat.png", solid(64, 64, WHITE)),
            ("textures/objects/half.png", encode(&half)),
            ("textures/tilesets/simple/plain.png", solid(1024, 1024, WHITE)),
            ("textures/tilesets/simple/mixed.png", encode(&tiles)),
            ("textures/tilesets/simple/red.png", solid(1024, 1024, RED)),
            ("textures/tilesets/smart/full.png", solid(1024, 2048, WHITE)),
            ("data/tilesets/red.dungeondraft_tileset", tileset.to_vec()),
            ("textures/terrain/grass.png", solid(64, 64, GROUND)),
            ("textures/objects/chair.png", solid(64, 64, RED)),
            ("textures/objects/checks.png", encode(&checks)),
            ("textures/objects/damaged.png", b"no image".to_vec()),
            ("textures/paths/road.png", solid(64, 64, YELLOW)),
            ("textures/paths/rim.png", encode(&rim)),
            ("textures/walls/brick.png", solid(64, 32, BLUE)),
            ("textures/portals/door.png", solid(128, 32, RED)),
            ("textures/patterns/normal/plain.png", solid(64, 64, WHITE)),
            ("textures/roofs/slate/tiles.png", solid(64, 64, WHITE)),
        ];
        let files: Vec<(&str, &[u8])> = files.iter().map(|(p, b)| (*p, b.as_slice())).collect();
        let folder = TempDir::new().unwrap();
        let pack = fixtures::pack(PACK, "1", &files);
        fs::write(folder.path().join("a.dungeondraft_pack"), pack).unwrap();
        let library = Library::scan(&[folder.path()]);
        let gpu = Arc::new(Gpu::new().expect("a Vulkan or Metal driver"));
        let fonts = Arc::new(Fonts::from_files(vec![fixtures::font()]));
        Self { _folder: folder, library: Arc::new(library), gpu, fonts }
    }

    fn with<T>(
        &self,
        map: &Value,
        grid: bool,
        options: RendererOptions,
        work: impl FnOnce(&mut Renderer, &Scene) -> T,
    ) -> T {
        let map = Arc::new(MapFile::from_bytes(map.to_string().as_bytes()).unwrap());
        let images = Images::new(map.clone(), self.library.clone()).with_fonts(self.fonts.clone());
        let images = Arc::new(images);
        let level = &map.world.levels[0];
        let scene = Scene::build(&map, level, &self.library, &*images, SceneOptions { grid });
        let scene = Arc::new(scene);
        work(&mut Renderer::new(self.gpu.clone(), scene.clone(), images, options), &scene)
    }

    /// With the first level above the second one.
    fn with_two<T>(
        &self,
        map: &Value,
        grid: bool,
        options: RendererOptions,
        work: impl FnOnce(&mut Renderer) -> T,
    ) -> T {
        let parsed = MapFile::from_bytes(map.to_string().as_bytes()).unwrap();
        let images = Images::new(Arc::new(parsed.clone()), self.library.clone())
            .with_fonts(self.fonts.clone());
        let level = &parsed.world.levels[1];
        let below =
            Scene::build(&parsed, level, &self.library, &images, SceneOptions { grid: true });
        self.with(map, grid, options, |renderer, _| {
            renderer.set_below(Some(Arc::new(below)));
            work(renderer)
        })
    }

    fn draw(&self, map: &Value) -> RgbaImage {
        self.with(map, false, RendererOptions::default(), |renderer, _| whole(renderer))
    }
}

fn whole(renderer: &mut Renderer) -> RgbaImage {
    RgbaImage::from_raw(192, 128, renderer.draw(PPI, [0, 0], [192, 128]).unwrap()).unwrap()
}

/// An empty map with one change to its only level.
fn map(key: &str, value: Value) -> Value {
    let mut map = fixtures::empty_map();
    let level = &mut map["world"]["levels"]["0"];
    for slot in ["texture_2", "texture_4"] {
        level["terrain"][slot] = Value::Null;
    }
    level[key] = value;
    map
}

fn object(changes: Value) -> Value {
    let mut object = json!({
        "position": "Vector2( 384, 256 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "mirror": false, "texture": texture("objects/chair.png"), "layer": 100,
        "shadow": false, "block_light": false, "node_id": "6"
    });
    let changes = changes.as_object().unwrap().clone();
    object.as_object_mut().unwrap().extend(changes);
    object
}

#[track_caller]
fn assert_pixel(image: &RgbaImage, (x, y): (u32, u32), expected: [u8; 4]) {
    let found = image.get_pixel(x, y).0;
    let is_close = found.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1);
    assert!(is_close, "pixel {x}, {y} is {found:?} instead of {expected:?}");
}

/// Where a piece begins changes the rounding of positions. Colours may differ by one step, and at
/// the edges of a few elements one of the four samples per pixel may be decided differently.
#[track_caller]
fn assert_same(image: &RgbaImage, expected: &RgbaImage) {
    assert_eq!(image.dimensions(), expected.dimensions());
    let difference = |(a, b): (&Rgba<u8>, &Rgba<u8>)| {
        a.0.iter().zip(b.0).map(|(a, b)| a.abs_diff(b)).max().unwrap()
    };
    let visible: Vec<u8> =
        image.pixels().zip(expected.pixels()).map(difference).filter(|d| *d > 1).collect();
    assert!(visible.iter().all(|d| *d <= 64), "{visible:?}");
    assert!(visible.len() * 1000 <= expected.pixels().len(), "{visible:?}");
}

#[test]
fn terrain_fills_the_map() {
    let fixture = Fixture::new();
    let image = fixture.draw(&map("objects", json!([])));
    assert!(image.pixels().all(|pixel| pixel.0 == GROUND));
    let mut without = map("objects", json!([]));
    without["world"]["levels"]["0"]["terrain"]["enabled"] = json!(false);
    assert!(fixture.draw(&without).pixels().all(|pixel| pixel.0[3] == 0));
}

#[test]
fn objects_have_shadows_and_colours() {
    let fixture = Fixture::new();
    let image = fixture.draw(&map("objects", json!([object(json!({}))])));
    assert_pixel(&image, MIDDLE, RED);
    assert_pixel(&image, (MIDDLE.0 + 6, MIDDLE.1), RED);
    assert_pixel(&image, (MIDDLE.0 + 10, MIDDLE.1), GROUND);
    let image = fixture.draw(&map("objects", json!([object(json!({"shadow": true}))])));
    assert_pixel(&image, MIDDLE, RED);
    assert_pixel(&image, (MIDDLE.0 + 10, MIDDLE.1), [0, 105, 0, 255]);
    let image = fixture.draw(&map("objects", json!([object(json!({"custom_color": "ff0000ff"}))])));
    assert_pixel(&image, MIDDLE, BLUE);
}

#[test]
fn layers_decide_the_order() {
    let fixture = Fixture::new();
    let path = json!([{
        "position": "Vector2( 128, 256 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "edit_points": "PoolVector2Array( 0, 0, 512, 0 )", "smoothness": 0,
        "texture": texture("paths/road.png"), "width": 128, "layer": 200, "fade_in": false,
        "fade_out": false, "grow": false, "shrink": false, "block_light": false, "loop": false,
        "node_id": "5"
    }]);
    let mut map = map("paths", path);
    let level = |map: &mut Value, layer: i32| {
        map["world"]["levels"]["0"]["objects"] = json!([object(json!({"layer": layer}))]);
    };
    level(&mut map, 100);
    let image = fixture.draw(&map);
    assert_pixel(&image, MIDDLE, YELLOW);
    assert_pixel(&image, (MIDDLE.0, MIDDLE.1 + 14), YELLOW);
    assert_pixel(&image, (MIDDLE.0, MIDDLE.1 + 18), GROUND);
    level(&mut map, 300);
    assert_pixel(&fixture.draw(&map), MIDDLE, RED);
}

/// The texture must not zigzag where a path becomes narrow.
#[test]
fn tapered_paths_keep_the_middle_of_their_texture() {
    let fixture = Fixture::new();
    let path = json!([{
        "position": "Vector2( 0, 256 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "edit_points": "PoolVector2Array( 0, 0, 768, 0 )", "smoothness": 1,
        "texture": texture("objects/checks.png"), "width": 400, "layer": 200, "fade_in": false,
        "fade_out": false, "grow": true, "shrink": true, "block_light": false, "loop": false,
        "node_id": "5"
    }]);
    let image = fixture.draw(&map("paths", path));
    // Green grows evenly across the path.
    for x in (6..186).step_by(3) {
        let [above, below] = [MIDDLE.1 - 1, MIDDLE.1].map(|y| i32::from(image.get_pixel(x, y)[1]));
        assert!((above + below - 254).abs() < 24, "{above} and {below} at {x}");
    }
}

/// The texture must not be a single stretched slice there (DEC-035).
#[test]
fn corners_of_walls_show_their_texture() {
    let fixture = Fixture::new();
    for joint in [1, 2] {
        let walls = json!([{
            "points": "PoolVector2Array( 144, 512, 400, 256, 656, 512 )",
            "texture": texture("objects/checks.png"), "color": "ffffffff", "loop": false,
            "type": 1, "joint": joint, "normalize_uv": true, "shadow": false, "node_id": "1",
            "portals": []
        }]);
        let image = fixture.draw(&map("walls", walls));
        // Red grows along the wall. The corner points up, and its outer side is level.
        let reds: Vec<u8> = (96..105).map(|x| image.get_pixel(x, 60)[0]).collect();
        let (low, high) = (reds.iter().min().unwrap(), reds.iter().max().unwrap());
        assert!(high - low > 60, "{reds:?} with joint {joint}");
    }
}

/// Where the segments at a bend of a path are too short for their inner sides to meet, the bend is
/// bevelled, and one slice of the texture fills the gap on the outer side.
#[test]
fn crowded_bends_of_paths_are_bevelled() {
    let fixture = Fixture::new();
    // Smoothing turns the corner into many short segments, and the path is wide.
    let path = json!([{
        "position": "Vector2( 0, 0 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "edit_points": "PoolVector2Array( -200, 300, 400, 300, 400, -300 )", "smoothness": 2,
        "texture": texture("objects/checks.png"), "width": 300, "layer": 200, "fade_in": false,
        "fade_out": false, "grow": false, "shrink": false, "block_light": false, "loop": false,
        "node_id": "5"
    }]);
    let image = fixture.draw(&map("paths", path));
    // Red grows along the path. Near the outer side of the bend it stays the same.
    let reds: Vec<u8> = (26..38).map(|x| image.get_pixel(x, 92)[0]).collect();
    let (low, high) = (reds.iter().min().unwrap(), reds.iter().max().unwrap());
    assert!(high - low <= 4, "{reds:?}");
}

/// The slice that fills a crowded bend reaches from the centre line to the outer side. From the
/// inner side it would lay the edge of the texture across the path (DEC-036).
#[test]
fn crowded_bends_of_paths_lay_no_edge_across_the_path() {
    let fixture = Fixture::new();
    let path = json!([{
        "position": "Vector2( 0, 0 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
        "edit_points": "PoolVector2Array( -200, 300, 360, 300, 300, 240, 400, -300 )",
        "smoothness": 1, "texture": texture("paths/rim.png"), "width": 320, "layer": 200,
        "fade_in": false, "fade_out": false, "grow": false, "shrink": false,
        "block_light": false, "loop": false, "node_id": "5"
    }]);
    let image = fixture.draw(&map("paths", path));
    for place in [(50, 56), (52, 57), (62, 44)] {
        assert_pixel(&image, place, GROUND);
    }
}

#[test]
fn walls_have_portals_and_wear() {
    let fixture = Fixture::new();
    let mut portal = fixtures::portal("3", "1");
    portal["position"] = json!("Vector2( 384, 256 )");
    let mut map = map(
        "walls",
        json!([{
            "points": "PoolVector2Array( 0, 256, 768, 256 )",
            "texture": texture("walls/brick.png"), "color": "ffffffff", "loop": false, "type": 0,
            "joint": 1, "normalize_uv": true, "shadow": false, "node_id": "1",
            "portals": [portal]
        }]),
    );
    let image = fixture.draw(&map);
    assert_pixel(&image, (20, MIDDLE.1), BLUE);
    assert_pixel(&image, (20, MIDDLE.1 + 6), GROUND);
    assert_pixel(&image, MIDDLE, RED);
    map["world"]["building_wear"] = json!("res://textures/wear/any.png");
    let image = fixture.draw(&map);
    assert_pixel(&image, (20, MIDDLE.1), [0, 0, 161, 255]);
    assert_pixel(&image, MIDDLE, RED);
}

/// Painted terrain shows where it was painted, and only there (REQ-025).
#[test]
fn painted_terrain_shows_its_slot() {
    let fixture = Fixture::new();
    let mut map = MapFile::from_bytes(map("walls", json!([])).to_string().as_bytes()).unwrap();
    let red = TextureRef::new(texture("objects/chair.png"));
    let change = Editor::new(&map, 0).unwrap().set_terrain_texture(&fixture.library, 1, &red);
    assert!(map.apply(&change));
    let level = &map.world.levels[0];
    let mut weights = TerrainWeights::of(level, map.world.width, map.world.height).unwrap();
    let brush = TerrainBrush { radius: 384.0, strength: 20.0 };
    for _ in 0..20 {
        weights.dab(1, Vec2::new(384.0, 256.0), &brush, 0.25);
    }
    let change = Editor::new(&map, 0).unwrap().paint_terrain(&weights);
    assert!(map.apply(&change));
    let painted: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&painted);
    assert_pixel(&image, MIDDLE, RED);
    assert_pixel(&image, (5, 5), GROUND);
    assert_pixel(&image, (186, 122), GROUND);
}

/// A new map is covered by the terrain chosen for it (REQ-026).
#[test]
fn a_new_map_shows_its_terrain() {
    let fixture = Fixture::new();
    let new = NewMap {
        width: fixtures::WIDTH as u32,
        height: fixtures::HEIGHT as u32,
        terrain: Some(TextureRef::new(texture("objects/chair.png"))),
        ..NewMap::default()
    };
    let map = MapFile::new_map(&new, &fixture.library).unwrap();
    assert!(map.header.packs.iter().any(|pack| pack.id == PACK), "its pack is listed");
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    for at in [(5, 5), MIDDLE, (186, 122)] {
        assert_pixel(&image, at, RED);
    }
}

/// A wider transition mixes textures where a narrow one shows only the strongest (DEC-039).
#[test]
fn a_wide_transition_mixes_the_terrain() {
    let fixture = Fixture::new();
    let mut map = MapFile::from_bytes(map("walls", json!([])).to_string().as_bytes()).unwrap();
    let red = TextureRef::new(texture("objects/chair.png"));
    let change = Editor::new(&map, 0).unwrap().set_terrain_texture(&fixture.library, 1, &red);
    assert!(map.apply(&change));
    let level = &map.world.levels[0];
    let mut weights = TerrainWeights::of(level, map.world.width, map.world.height).unwrap();
    // Little red: the ground stays the strongest everywhere.
    let brush = TerrainBrush { radius: 2000.0, strength: 20.0 };
    weights.dab(1, Vec2::new(384.0, 256.0), &brush, 0.02);
    let change = Editor::new(&map, 0).unwrap().paint_terrain(&weights);
    assert!(map.apply(&change));
    let narrow: Value = serde_json::from_str(&map.to_text()).unwrap();
    assert_pixel(&fixture.draw(&narrow), MIDDLE, GROUND);
    let change = Editor::new(&map, 0).unwrap().set_terrain_transition(0.5);
    assert!(map.apply(&change));
    let wide: Value = serde_json::from_str(&map.to_text()).unwrap();
    let found = fixture.draw(&wide).get_pixel(MIDDLE.0, MIDDLE.1).0;
    assert!(found[0] > 20 && found[1] < 120, "mixed red and green, not {found:?}");
}

/// Doors and openings placed by an edit cut the wall like those of the file (REQ-024).
#[test]
fn placed_doors_cut_their_wall() {
    let fixture = Fixture::new();
    let wall = map(
        "walls",
        json!([{
            "points": "PoolVector2Array( 0, 256, 768, 256 )",
            "texture": texture("walls/brick.png"), "color": "ffffffff", "loop": false, "type": 1,
            "joint": 1, "normalize_uv": true, "shadow": false, "node_id": "1", "portals": []
        }]),
    );
    let image = fixture.draw(&wall);
    assert_pixel(&image, (50, MIDDLE.1), BLUE);
    assert_pixel(&image, (140, MIDDLE.1), BLUE);
    let mut map = MapFile::from_bytes(wall.to_string().as_bytes()).unwrap();
    let library = Library::default();
    let door = TextureRef::new(texture("portals/door.png"));
    for (x, texture) in [(200.0, None), (560.0, Some(door))] {
        let level = &map.world.levels[0];
        let spot = edit::spot(level, Vec2::new(x, 250.0), 16.0, 64.0, false, None).unwrap();
        let portal = NewPortal { texture, radius: 64.0, closed: true, flip: false };
        let (change, _) = Editor::new(&map, 0).unwrap().insert_portal(&library, &portal, &spot);
        assert!(map.apply(&change));
    }
    let placed: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&placed);
    assert_pixel(&image, (50, MIDDLE.1), GROUND);
    assert_pixel(&image, (140, MIDDLE.1), RED);
    assert_pixel(&image, (100, MIDDLE.1), BLUE);
}

/// A map with one kind of tile everywhere, seen through the outlines.
fn floor(tileset: &str, outlines: &[&str]) -> Value {
    let mut map = map("shapes", json!({"polygons": outlines, "walls": []}));
    let level = &mut map["world"]["levels"]["0"];
    level["tiles"]["cells"] = json!("PoolIntArray( 5, 5, 5, 5, 5, 5 )");
    level["tiles"]["lookup"] = json!({"5": texture(&format!("tilesets/{tileset}.png"))});
    map
}

const EVERYWHERE: &str = "PoolVector2Array( 0, 0, 768, 0, 768, 512, 0, 512 )";

#[test]
fn floors_have_holes_tints_and_wear() {
    let fixture = Fixture::new();
    let area = "PoolVector2Array( 64, 64, 704, 64, 704, 448, 64, 448 )";
    let hole = "PoolVector2Array( 320, 192, 320, 320, 448, 320, 448, 192 )";
    let mut map = floor("simple/plain", &[hole, area]);
    let image = fixture.draw(&map);
    assert_pixel(&image, (30, 30), WHITE);
    assert_pixel(&image, (64, 64), WHITE);
    assert_pixel(&image, (12, 64), GROUND);
    assert_pixel(&image, MIDDLE, GROUND);

    let mut colors = vec!["ffffffff"; 6];
    colors[0] = "ff102030";
    map["world"]["levels"]["0"]["tiles"]["colors"] = json!(colors);
    map["world"]["building_wear"] = json!("res://textures/wear/any.png");
    let image = fixture.draw(&map);
    assert_pixel(&image, (30, 30), [14, 26, 39, 255]);
    assert_pixel(&image, (150, 30), [216, 211, 206, 255]);
}

#[test]
fn tilesets_can_be_recoloured() {
    let fixture = Fixture::new();
    let mut map = floor("simple/red", &[EVERYWHERE]);
    let tiles = &mut map["world"]["levels"]["0"]["tiles"];
    tiles["colors"] =
        json!(["ff00ff00", "ff00ff00", "ff00ff00", "ff00ff00", "ff00ff00", "ff00ff00"]);
    assert_pixel(&fixture.draw(&map), MIDDLE, [0, 200, 0, 255]);
    // Without stored colours, that of the tileset applies.
    map["world"]["levels"]["0"]["tiles"].as_object_mut().unwrap().remove("colors");
    assert_pixel(&fixture.draw(&map), MIDDLE, BLUE);
}

#[test]
fn tiles_do_not_mix_with_their_neighbours() {
    let fixture = Fixture::new();
    let map = floor("simple/mixed", &[EVERYWHERE]);
    for ppi in [4, 10, 64] {
        fixture.with(&map, false, RendererOptions::default(), |renderer, scene| {
            let data = renderer.draw(ppi, [0, 0], [3 * ppi, 2 * ppi]).unwrap();
            let is_pure = |p: &[u8]| p == WHITE || p == BLUE;
            assert!(data.chunks_exact(4).all(is_pure), "{ppi} pixels per cell");
            assert!(scene.not_drawn.is_empty());
        });
    }
    assert!(fixture.draw(&map) == fixture.draw(&map));
}

#[test]
fn unknown_tiles_are_reported() {
    let fixture = Fixture::new();
    let reported = |map: &Value| {
        let options = RendererOptions::default();
        fixture.with(map, false, options, |_, scene| scene.not_drawn.clone())
    };
    let mut map = floor("smart/full", &[EVERYWHERE]);
    assert_eq!(reported(&map), [].into());
    map["world"]["levels"]["0"]["tiles"]["lookup"] = json!({});
    assert_eq!(reported(&map), [("floors", 6)].into());
}

#[test]
fn patterns_are_tinted() {
    let image = Fixture::new().draw(&map(
        "patterns",
        json!([{
            "position": "Vector2( 256, 128 )", "shape_rotation": 0, "scale": "Vector2( 1, 1 )",
            "points": "PoolVector2Array( 0, 0, 256, 0, 256, 256, 0, 256 )", "layer": 100,
            "color": "ff102030", "outline": false, "rotation": 0.25, "node_id": "2",
            "texture": texture("patterns/normal/plain.png")
        }]),
    ));
    assert_pixel(&image, MIDDLE, [16, 32, 48, 255]);
    assert_pixel(&image, (40, 64), GROUND);
}

#[test]
fn a_drawn_pattern_appears() {
    let fixture = Fixture::new();
    let mut map = MapFile::from_bytes(map("patterns", json!([])).to_string().as_bytes()).unwrap();
    let style = edit::PatternStyle {
        texture: Some(TextureRef::new(texture("patterns/normal/plain.png"))),
        color: macdraft_core::variant::Color { a: 255, r: 16, g: 32, b: 48 },
        rotation: 0.0,
        outline: false,
        layer: 100,
    };
    let points = edit::rectangle(Vec2::new(256.0, 128.0), Vec2::new(512.0, 384.0));
    let drawn = Editor::new(&map, 0).unwrap().insert_pattern(&Library::default(), &points, &style);
    assert!(map.apply(&drawn));
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    assert_pixel(&image, MIDDLE, [16, 32, 48, 255]);
    assert_pixel(&image, (40, 64), GROUND);
}

#[test]
fn a_mirrored_and_moved_pattern_appears_where_it_went() {
    let fixture = Fixture::new();
    let mut map = MapFile::from_bytes(map("patterns", json!([])).to_string().as_bytes()).unwrap();
    let style = edit::PatternStyle {
        texture: None,
        color: macdraft_core::variant::Color { a: 255, r: 16, g: 32, b: 48 },
        rotation: 0.0,
        outline: false,
        layer: 100,
    };
    // A triangle in the upper right of a square around the middle.
    let points = [Vec2::new(256.0, 128.0), Vec2::new(512.0, 128.0), Vec2::new(512.0, 384.0)];
    let drawn = Editor::new(&map, 0).unwrap().insert_pattern(&Library::default(), &points, &style);
    assert!(map.apply(&drawn));
    let image = fixture.draw(&serde_json::from_str(&map.to_text()).unwrap());
    assert_pixel(&image, (120, 40), [16, 32, 48, 255]);
    assert_pixel(&image, (68, 56), GROUND);

    // Mirrored, it lies in the upper left.
    let place = macdraft_core::map::Place::new(macdraft_core::map::List::Patterns, 0);
    let mirrored = Editor::new(&map, 0).unwrap().mirror(&[place], 384.0);
    assert!(map.apply(&mirrored));
    let image = fixture.draw(&serde_json::from_str(&map.to_text()).unwrap());
    assert_pixel(&image, (68, 56), [16, 32, 48, 255]);
    assert_pixel(&image, (124, 56), GROUND);

    let shift = edit::Motion::shift(Vec2::new(256.0, 0.0));
    let moved = Editor::new(&map, 0).unwrap().transform(&[place], &shift);
    assert!(map.apply(&moved));
    let image = fixture.draw(&serde_json::from_str(&map.to_text()).unwrap());
    assert_pixel(&image, (132, 56), [16, 32, 48, 255]);
    assert_pixel(&image, (68, 56), GROUND);
}

#[test]
fn roofs_are_shaded_by_the_sun() {
    let image = Fixture::new().draw(&map(
        "roofs",
        json!({"shade": true, "shade_contrast": 0.5, "sun_direction": 45, "roofs": [{
            "position": "Vector2( 256, 256 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
            "points": "PoolVector2Array( 0, 0, 256, 0 )",
            "texture": texture("roofs/slate/tiles.png"), "width": 128, "type": 1, "node_id": "9"
        }]}),
    ));
    // 1 - 0.5 * (1 - cos 45°) / 2 and 1 - 0.5 * (1 + cos 45°) / 2
    assert_pixel(&image, (96, 72), [236, 236, 236, 255]);
    assert_pixel(&image, (96, 56), [146, 146, 146, 255]);
}

#[test]
fn a_drawn_roof_appears_and_follows_the_sun() {
    let fixture = Fixture::new();
    let settings = json!({"shade": true, "shade_contrast": 0.5, "sun_direction": 45, "roofs": []});
    let mut map = MapFile::from_bytes(map("roofs", settings).to_string().as_bytes()).unwrap();
    let style = edit::RoofStyle {
        texture: TextureRef::new(texture("roofs/slate/tiles.png")),
        kind: macdraft_core::map::RoofKind::Hip,
        width: 128.0,
    };
    let ridge = [Vec2::new(256.0, 256.0), Vec2::new(512.0, 256.0)];
    let (drawn, _) =
        Editor::new(&map, 0).unwrap().insert_roof(&Library::default(), &ridge, &style, false);
    assert!(map.apply(&drawn));
    let draw = |map: &MapFile| fixture.draw(&serde_json::from_str(&map.to_text()).unwrap());
    let image = draw(&map);
    assert_pixel(&image, (96, 72), [236, 236, 236, 255]);
    assert_pixel(&image, (96, 56), [146, 146, 146, 255]);

    // The sun from the other side, and no shading.
    let turned = edit::RoofShading { sun_direction: Some(-135.0), ..Default::default() };
    assert!(map.apply(&Editor::new(&map, 0).unwrap().set_roof_shading(&turned)));
    let image = draw(&map);
    assert_pixel(&image, (96, 72), [146, 146, 146, 255]);
    assert_pixel(&image, (96, 56), [236, 236, 236, 255]);
    let flat = edit::RoofShading { shade: Some(false), ..Default::default() };
    assert!(map.apply(&Editor::new(&map, 0).unwrap().set_roof_shading(&flat)));
    let image = draw(&map);
    assert_pixel(&image, (96, 72), [255, 255, 255, 255]);
    assert_pixel(&image, (96, 56), [255, 255, 255, 255]);
}

#[test]
fn the_grid_lies_on_the_cell_borders() {
    let fixture = Fixture::new();
    let map = map("objects", json!([]));
    let options = RendererOptions::default();
    let image = fixture.with(&map, true, options, |renderer, _| whole(renderer));
    let changed = |x: u32| (0..128).filter(|y| image.get_pixel(x, *y).0 != GROUND).count();
    assert!(changed(64) + changed(63) > 0);
    // In the middle of a cell only the horizontal lines are crossed.
    assert!((4..60).all(|y| image.get_pixel(32, y).0 == GROUND));
}

/// Many rotated and scaled objects with a detailed image.
fn detailed_map() -> Value {
    let objects: Vec<Value> = (0..24)
        .map(|i| {
            let at = format!("Vector2( {}, {} )", 30 + i * 31, 40 + (i * 97) % 440);
            let texture = texture(["objects/checks.png", "objects/chair.png"][i % 2]);
            object(json!({
                "position": at, "rotation": i as f64 * 0.7, "scale": "Vector2( 1.7, 1.7 )",
                "texture": texture, "shadow": i % 3 == 0
            }))
        })
        .collect();
    map("objects", json!(objects))
}

#[test]
fn tiles_fit_together() {
    let fixture = Fixture::new();
    let map = detailed_map();
    let expected = fixture.draw(&map);
    let options = RendererOptions { tile: 50, ..Default::default() };
    let mut image = RgbaImage::new(192, 128);
    fixture.with(&map, false, options, |renderer, _| {
        for y in (0..128).step_by(50) {
            for x in (0..192).step_by(50) {
                let (width, height) = (50.min(192 - x), 50.min(128 - y));
                let data = renderer.draw(PPI, [x, y], [width, height]).unwrap();
                let tile = RgbaImage::from_raw(width, height, data).unwrap();
                image::imageops::replace(&mut image, &tile, x.into(), y.into());
            }
        }
    });
    assert_same(&image, &expected);
}

#[test]
fn a_small_texture_budget_changes_nothing() {
    let fixture = Fixture::new();
    let map = detailed_map();
    let options = RendererOptions { budget: 1, ..Default::default() };
    let image = fixture.with(&map, false, options, |renderer, _| whole(renderer));
    assert!(image == fixture.draw(&map));
}

#[test]
fn missing_and_damaged_images_are_reported() {
    let fixture = Fixture::new();
    for name in ["objects/gone.png", "objects/damaged.png"] {
        let map = map("objects", json!([object(json!({"texture": texture(name)}))]));
        fixture.with(&map, false, RendererOptions::default(), |renderer, scene| {
            let image = whole(renderer);
            assert_ne!(image.get_pixel(MIDDLE.0, MIDDLE.1).0, GROUND, "{name}");
            let known = scene.missing.iter().chain(renderer.failed().keys());
            assert!(known.map(|t| t.path()).any(|path| path == texture(name)), "{name}");
        });
    }
}

#[test]
fn image_files() {
    let fixture = Fixture::new();
    let folder = TempDir::new().unwrap();
    let map = detailed_map();
    let expected = fixture.draw(&map);
    let area = Area { x: 0, y: 0, width: 3, height: 2 };
    let mut options = ExportOptions { format: Format::Png, ppi: PPI, area, overwrite: false };
    let mut go_on = |_, _| ControlFlow::Continue(());
    fixture.with(&map, false, RendererOptions::default(), |renderer, _| {
        let path = folder.path().join("a.png");
        export(renderer, &options, &path, &mut go_on).unwrap();
        assert!(image::open(&path).unwrap().to_rgba8() == expected);
        let decoder = png::Decoder::new(std::io::BufReader::new(fs::File::open(&path).unwrap()));
        let reader = decoder.read_info().unwrap();
        // 64 pixels per inch
        assert_eq!(reader.info().pixel_dims.unwrap().xppu, 2520);
        let again = export(renderer, &options, &path, &mut go_on);
        assert!(matches!(again, Err(ExportError::Exists)));

        options.area = Area { x: 1, y: 1, width: 2, height: 1 };
        options.overwrite = true;
        export(renderer, &options, &path, &mut go_on).unwrap();
        let part = image::imageops::crop_imm(&expected, 64, 64, 128, 64).to_image();
        assert_same(&image::open(&path).unwrap().to_rgba8(), &part);

        options.area = area;
        options.format = Format::WebpLossless;
        let path = folder.path().join("a.webp");
        export(renderer, &options, &path, &mut go_on).unwrap();
        assert!(image::open(&path).unwrap().to_rgba8() == expected);
        options.format = Format::Webp(90);
        export(renderer, &options, &path, &mut go_on).unwrap();
        assert_eq!(image::image_dimensions(&path).unwrap(), (192, 128));

        // JPEG has a JFIF header, which tabletops look for, and loses little at quality 95.
        options.format = Format::Jpeg(95);
        let path = folder.path().join("a.jpg");
        export(renderer, &options, &path, &mut go_on).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes[..4], [0xFF, 0xD8, 0xFF, 0xE0]);
        assert_eq!(&bytes[6..11], b"JFIF\0");
        assert_eq!(bytes[13..18], [1, 0, 64, 0, 64], "64 dots per inch");
        let jpeg = image::open(&path).unwrap().to_rgb8();
        assert_eq!(jpeg.dimensions(), (192, 128));
        let difference: u64 = jpeg
            .pixels()
            .zip(expected.pixels())
            .flat_map(|(a, b)| {
                (0..3).map(move |i| {
                    // Transparent pixels become black.
                    let wanted = u16::from(b[i]) * u16::from(b[3]) / 255;
                    u64::from(u16::from(a[i]).abs_diff(wanted))
                })
            })
            .sum();
        let mean = difference as f64 / (192.0 * 128.0 * 3.0);
        assert!(mean < 4.0, "mean difference {mean}");
    });
}

#[test]
fn a_cancelled_export_leaves_nothing() {
    let fixture = Fixture::new();
    let folder = TempDir::new().unwrap();
    let area = Area { x: 0, y: 0, width: 3, height: 2 };
    let options = ExportOptions { format: Format::Png, ppi: PPI, area, overwrite: false };
    let renderer_options = RendererOptions { tile: 64, ..Default::default() };
    let map = map("objects", json!([]));
    fixture.with(&map, false, renderer_options, |renderer, _| {
        let mut stop =
            |done, _| if done == 3 { ControlFlow::Break(()) } else { ControlFlow::Continue(()) };
        let result = export(renderer, &options, &folder.path().join("a.png"), &mut stop);
        assert!(matches!(result, Err(ExportError::Cancelled)));
    });
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn impossible_sizes_are_refused() {
    let options = |format, ppi, width| ExportOptions {
        format,
        ppi,
        area: Area { x: 0, y: 0, width, height: 1 },
        overwrite: false,
    };
    let size = |format, ppi, width| options(format, ppi, width).size(90, 90);
    assert_eq!(size(Format::Png, 256, 90).unwrap(), (23040, 256));
    let too_large = size(Format::Webp(90), 256, 90);
    assert!(matches!(too_large, Err(ExportError::TooLargeForWebp { highest: 182 })));
    assert_eq!(size(Format::Jpeg(90), 256, 90).unwrap(), (23040, 256));
    let too_large = size(Format::Jpeg(90), 1024, 90);
    assert!(matches!(too_large, Err(ExportError::TooLargeForJpeg { highest: 728 })));
    assert!(matches!(size(Format::Png, 256, 91), Err(ExportError::Area)));
    assert!(matches!(size(Format::Png, 256, 0), Err(ExportError::Area)));
    assert!(matches!(size(Format::Png, u32::MAX, 90), Err(ExportError::TooLarge)));
}

/// A window that shows the whole map with the scale of the other pictures.
const WINDOW: Viewport = Viewport {
    origin: Vec2 { x: 0.0, y: 0.0 },
    scale: 0.25,
    width: 192,
    height: 128,
    grid: true,
    selection: None,
};

fn picture(renderer: &mut Renderer, viewport: &Viewport) -> (RgbaImage, bool) {
    let frame = renderer.show(viewport);
    let (width, height) = frame.size();
    (RgbaImage::from_raw(width, height, frame.read().unwrap()).unwrap(), frame.is_complete)
}

/// The picture after all textures have arrived.
fn settled(renderer: &mut Renderer, viewport: &Viewport) -> RgbaImage {
    let start = Instant::now();
    loop {
        let (image, is_complete) = picture(renderer, viewport);
        if is_complete {
            return image;
        }
        assert!(start.elapsed() < Duration::from_secs(60), "the textures do not arrive");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn window_and_export_show_the_same() {
    let fixture = Fixture::new();
    fixture.with(&detailed_map(), true, RendererOptions::default(), |renderer, _| {
        let expected = whole(renderer);
        assert_same(&settled(renderer, &WINDOW), &expected);
        let part = Viewport { origin: Vec2::new(64.0, 128.0), width: 80, height: 60, ..WINDOW };
        let expected = image::imageops::crop_imm(&expected, 16, 32, 80, 60).to_image();
        assert_same(&settled(renderer, &part), &expected);
    });
}

#[test]
fn a_window_is_usable_before_textures_arrive() {
    let fixture = Fixture::new();
    let wide = Viewport { origin: Vec2::new(-64.0, -64.0), width: 300, height: 200, ..WINDOW };
    fixture.with(&detailed_map(), false, RendererOptions::default(), |renderer, _| {
        let (image, is_complete) = picture(renderer, &wide);
        assert!(!is_complete);
        let outside = image.get_pixel(5, 5);
        assert_eq!(outside, image.get_pixel(295, 195));
        assert_ne!(outside, image.get_pixel(20, 20), "the border of the map is visible");
        let image = settled(renderer, &wide);
        assert_eq!(outside, image.get_pixel(5, 5), "nothing is drawn around the map");
        let inside = image::imageops::crop_imm(&image, 16, 16, 192, 128).to_image();
        assert_same(&inside, &whole(renderer));
    });
}

#[test]
fn the_grid_can_be_hidden_without_a_new_scene() {
    let fixture = Fixture::new();
    let map = map("objects", json!([]));
    let hidden = Viewport { grid: false, ..WINDOW };
    let plain = fixture.with(&map, false, Default::default(), |r, _| settled(r, &WINDOW));
    fixture.with(&map, true, Default::default(), |renderer, _| {
        assert_ne!(settled(renderer, &WINDOW), plain);
        assert_eq!(settled(renderer, &hidden), plain);
    });
}

#[test]
fn zooming_in_loads_finer_textures() {
    let fixture = Fixture::new();
    let map = detailed_map();
    let far = Viewport { scale: 0.02, ..WINDOW };
    let near = Viewport { origin: Vec2::new(300.0, 200.0), scale: 2.0, ..WINDOW };
    let expected = fixture.with(&map, false, Default::default(), |r, _| settled(r, &near));
    fixture.with(&map, false, Default::default(), |renderer, _| {
        settled(renderer, &far);
        let small = renderer.memory();
        let (_, is_complete) = picture(renderer, &near);
        assert!(!is_complete);
        assert_same(&settled(renderer, &near), &expected);
        assert!(renderer.memory() > small);
    });
}

#[test]
fn a_window_keeps_the_memory_limit() {
    let fixture = Fixture::new();
    let options = RendererOptions { budget: 12_000, ..Default::default() };
    fixture.with(&detailed_map(), false, options, |renderer, _| {
        for scale in [0.05, 0.25, 1.0, 0.25] {
            settled(renderer, &Viewport { scale, ..WINDOW });
            assert!(renderer.memory() <= options.budget, "{} at {scale}", renderer.memory());
        }
        // A limit that shrinks later makes loaded textures coarser.
        renderer.set_budget(3_000);
        let start = Instant::now();
        while renderer.memory() > 3_000 {
            assert!(start.elapsed() < Duration::from_secs(60), "{}", renderer.memory());
            renderer.show(&WINDOW);
            std::thread::sleep(Duration::from_millis(2));
        }
    });
}

#[test]
fn changes_while_loading_do_no_harm() {
    let fixture = Fixture::new();
    fixture.with(&detailed_map(), true, RendererOptions::default(), |renderer, scene| {
        let expected = whole(renderer);
        let scenes = [Arc::new(scene.clone()), Arc::new(Scene::default())];
        for step in 0..40_u32 {
            renderer.set_scene(scenes[step as usize % 2].clone());
            let scale = 0.01 * 1.2_f64.powi(step as i32);
            let origin = Vec2::new(f64::from(step) * 30.0 - 300.0, 1e5 * f64::from(step % 3));
            let (width, height) = (1 + step * 7, 300 - step * 7);
            renderer.show(&Viewport {
                origin,
                scale,
                width,
                height,
                grid: step % 2 == 0,
                selection: None,
            });
        }
        renderer.set_scene(scenes[0].clone());
        assert_same(&settled(renderer, &WINDOW), &expected);
    });
}

/// A level without ground and two overlapping objects, above another level.
fn two_levels(below: &Value) -> Value {
    let second = object(json!({"position": "Vector2( 400, 256 )", "custom_color": "ff0000ff"}));
    let mut map = map("objects", json!([object(json!({})), second]));
    map["world"]["levels"]["0"]["terrain"]["enabled"] = json!(false);
    map["world"]["levels"]["1"] = below["world"]["levels"]["0"].clone();
    map
}

const COVERED: (u32, u32) = (MIDDLE.0 + 2, MIDDLE.1);
const FREE: (u32, u32) = (20, 20);

fn set(renderer: &mut Renderer, brightness: f64, opacity: f64, filter: Filter) {
    renderer.set_composition(Composition { brightness, opacity, filter, ..Default::default() });
}

#[test]
fn levels_fade_as_a_whole() {
    let fixture = Fixture::new();
    let map = two_levels(&map("objects", json!([])));
    fixture.with_two(&map, false, Default::default(), |renderer| {
        let image = whole(renderer);
        assert_pixel(&image, FREE, [0, 64, 0, 255]);
        assert_pixel(&image, COVERED, BLUE);
        set(renderer, 1.0, 0.5, Filter::None);
        let image = whole(renderer);
        assert_pixel(&image, FREE, GROUND);
        // The red object below the blue one does not shine through, the ground does.
        assert_pixel(&image, COVERED, [0, 64, 100, 255]);
        set(renderer, 1.0, 0.0, Filter::None);
        assert!(whole(renderer).pixels().all(|pixel| pixel.0 == GROUND));
        // Without the other level it is always complete.
        renderer.set_below(None);
        let image = whole(renderer);
        assert_pixel(&image, COVERED, BLUE);
        assert_pixel(&image, FREE, [0; 4]);
        set(renderer, f64::NAN, f64::INFINITY, Filter::Printer);
        assert_eq!(whole(renderer).get_pixel(FREE.0, FREE.1).0[3], 0);
    });
}

#[test]
fn areas_without_any_level_stay_transparent() {
    let fixture = Fixture::new();
    let mut below = map("objects", json!([object(json!({"position": "Vector2( 80, 80 )"}))]));
    below["world"]["levels"]["0"]["terrain"]["enabled"] = json!(false);
    fixture.with_two(&two_levels(&below), false, Default::default(), |renderer| {
        set(renderer, 0.5, 0.5, Filter::None);
        let image = whole(renderer);
        assert_pixel(&image, FREE, [100, 0, 0, 255]);
        assert_pixel(&image, COVERED, [0, 0, 200, 128]);
        assert_pixel(&image, (150, 20), [0; 4]);
    });
}

#[test]
fn the_grid_does_not_fade() {
    let fixture = Fixture::new();
    let map = two_levels(&map("objects", json!([])));
    let line = |brightness, opacity| {
        fixture.with_two(&map, true, Default::default(), |renderer| {
            set(renderer, brightness, opacity, Filter::None);
            let (image, window) = (whole(renderer), settled(renderer, &WINDOW));
            assert_same(&window, &image);
            let hidden = settled(renderer, &Viewport { grid: false, ..WINDOW });
            assert_ne!(hidden, window);
            *image.get_pixel(63, 20)
        })
    };
    assert_eq!(line(1.0, 1.0), line(1.0, 0.0));
}

#[test]
fn filters_change_the_whole_picture() {
    let fixture = Fixture::new();
    fixture.with(&map("objects", json!([])), false, Default::default(), |renderer, _| {
        // The mean of the ground is 1/6 and its root 0.408.
        set(renderer, 0.5, 1.0, Filter::Printer);
        let image = whole(renderer);
        assert_pixel(&image, MIDDLE, [208, 208, 208, 255]);
        assert_same(&settled(renderer, &WINDOW), &image);
        set(renderer, 0.5, 1.0, Filter::Sepia);
        let image = whole(renderer);
        assert_pixel(&image, MIDDLE, [104, 80, 57, 255]);
        assert!(image.get_pixel(0, 0).0[0] < 95, "the edges are darker");
        assert_same(&settled(renderer, &WINDOW), &image);
        set(renderer, 0.5, 1.0, Filter::None);
        assert!(whole(renderer).pixels().all(|pixel| pixel.0 == GROUND));
    });
}

#[test]
fn blurred_pictures_fit_together() {
    let fixture = Fixture::new();
    let map = two_levels(&detailed_map());
    let composition = Composition { blur: 1.0, filter: Filter::Sepia, ..Default::default() };
    let folder = TempDir::new().unwrap();
    let draw = |tile, blur| {
        let options = RendererOptions { tile, ..Default::default() };
        fixture.with_two(&map, true, options, |renderer| {
            renderer.set_composition(Composition { blur, ..composition });
            let file = folder.path().join("a.png");
            let area = Area { x: 0, y: 0, width: 3, height: 2 };
            let options = ExportOptions { format: Format::Png, ppi: 256, area, overwrite: true };
            export(renderer, &options, &file, &mut |_, _| ControlFlow::Continue(())).unwrap();
            image::open(file).unwrap().into_rgba8()
        })
    };
    let expected = draw(2048, 1.0);
    assert_same(&draw(150, 1.0), &expected);
    assert_ne!(draw(2048, 0.0), expected);
}

#[test]
fn a_blur_keeps_plain_areas_and_the_border() {
    let fixture = Fixture::new();
    let map = two_levels(&map("objects", json!([])));
    fixture.with_two(&map, false, Default::default(), |renderer| {
        renderer.set_composition(Composition { blur: 1.0, ..Default::default() });
        let image = whole(renderer);
        for at in [(0, 0), (191, 0), (0, 127), (191, 127), FREE] {
            assert_pixel(&image, at, [0, 64, 0, 255]);
        }
        assert_same(&settled(renderer, &WINDOW), &image);
        // Also with the strongest blur in pixels.
        let near = Viewport { scale: 8.0, ..WINDOW };
        assert_pixel(&settled(renderer, &near), (5, 5), [0, 64, 0, 255]);
    });
}

#[test]
fn two_levels_share_the_memory() {
    let fixture = Fixture::new();
    let map = two_levels(&detailed_map());
    let expected = fixture.with_two(&map, true, Default::default(), whole);
    let options = RendererOptions { budget: 1, ..Default::default() };
    assert!(fixture.with_two(&map, true, options, whole) == expected);
    let options = RendererOptions { budget: 12_000, ..Default::default() };
    fixture.with_two(&map, true, options, |renderer| {
        settled(renderer, &WINDOW);
        assert!(renderer.memory() <= options.budget, "{}", renderer.memory());
    });
}

#[test]
fn smart_tiles_follow_their_neighbours() {
    let fixture = Fixture::new();
    let mut map = floor("smart/places", &[EVERYWHERE]);
    let mut tile = |cells: [i32; 6], (column, row): (u32, u32)| {
        let cells = cells.map(|number| number.to_string()).join(", ");
        let tiles = &mut map["world"]["levels"]["0"]["tiles"];
        tiles["cells"] = json!(format!("PoolIntArray( {cells} )"));
        let image = fixture.draw(&map);
        let [x, y, ..] = image.get_pixel(column * 64 + 32, row * 64 + 32).0;
        (x / 60, y / 30)
    };
    let all = [5; 6];
    assert_eq!(tile(all, (0, 0)), (0, 4), "neighbours on the right and below");
    assert_eq!(tile(all, (1, 0)), (2, 4), "nothing above");
    assert_eq!(tile(all, (2, 1)), (3, 7), "nothing on the right and below");
    assert_eq!(tile([5, 5, -1, 5, -1, -1], (1, 0)), (1, 5), "only on the left");
    assert_eq!(tile([-1, 5, -1, -1, 5, -1], (1, 1)), (2, 5), "only above");
    let alone = tile([-1, 5, -1, 5, -1, 5], (1, 0));
    assert!(alone.1 < 3, "a single cell has no borders: {alone:?}");
}

/// Grid points around the middle of the map, for `per_cell` points per cell.
fn middle_points(per_cell: usize) -> String {
    let (columns, rows) =
        (per_cell + 1..=2 * per_cell + 1, per_cell / 2 + 1..=3 * per_cell / 2 + 1);
    let points: Vec<_> = rows.flat_map(|y| columns.clone().map(move |x| (x, y))).collect();
    fixtures::bitmap(per_cell, &points)
}

fn without_offsets(mut map: Value) -> Value {
    map["world"]["msi"]["max_offset_distance"] = json!(0);
    map
}

#[test]
fn materials_have_borders() {
    let fixture = Fixture::new();
    let material = |smooth: bool| {
        without_offsets(map(
            "materials",
            json!({"-400": [{
                "bitmap": middle_points(2), "texture": texture("materials/ice_tile.png"),
                "smooth": smooth
            }]}),
        ))
    };
    let image = fixture.draw(&material(false));
    assert_pixel(&image, MIDDLE, YELLOW);
    // The outline lies half a grid cell outside the points. Its border is four pixels wide.
    assert_pixel(&image, (64 - 16, MIDDLE.1), RED);
    assert_pixel(&image, (64 - 12, MIDDLE.1), YELLOW);
    assert_pixel(&image, (64 - 20, MIDDLE.1), GROUND);
    assert_ne!(image, fixture.draw(&material(true)));
    let mut irregular = material(false);
    irregular["world"]["msi"]["max_offset_distance"] = json!(0.2);
    assert_ne!(image, fixture.draw(&irregular));
}

#[test]
fn a_painted_material_appears() {
    let fixture = Fixture::new();
    let document = without_offsets(map("materials", json!({})));
    assert_pixel(&fixture.draw(&document), MIDDLE, GROUND);
    let mut map = MapFile::from_bytes(document.to_string().as_bytes()).unwrap();
    let ice = TextureRef::new(texture("materials/ice_tile.png"));
    let mut stroke = Editor::new(&map, 0).unwrap().material_stroke(-400, &ice).unwrap();
    assert!(stroke.dab(Vec2::new(384.0, 256.0), 1, true));
    let painted = Editor::new(&map, 0).unwrap().paint_material(&Library::default(), &stroke, false);
    assert!(map.apply(&painted));
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    assert_pixel(&image, MIDDLE, YELLOW);
    assert_pixel(&image, (8, 8), GROUND);
}

fn cave() -> Value {
    without_offsets(map(
        "cave",
        json!({
            "bitmap": middle_points(4), "entrance_bitmap": fixtures::bitmap(4, &[]),
            "ground_color": "ff0000c8", "wall_color": "ffc80000",
            "texture": texture("caves/colorable/floor.png")
        }),
    ))
}

#[test]
fn a_dug_cave_appears() {
    let fixture = Fixture::new();
    let mut document = cave();
    document["world"]["levels"]["0"]["cave"]["bitmap"] = json!(fixtures::bitmap(4, &[]));
    let mut map = MapFile::from_bytes(document.to_string().as_bytes()).unwrap();
    let before = fixture.draw(&document);
    assert_pixel(&before, MIDDLE, GROUND);
    let mut stroke = Editor::new(&map, 0).unwrap().cave_stroke().unwrap();
    assert!(stroke.dab(Vec2::new(384.0, 256.0), 2, false, true));
    let dug = Editor::new(&map, 0).unwrap().paint_cave(&stroke);
    assert!(map.apply(&dug));
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    assert_pixel(&image, MIDDLE, BLUE);
    assert_pixel(&image, (8, MIDDLE.1), GROUND);
    assert!((0..192).any(|x| image.get_pixel(x, MIDDLE.1).0 == RED), "with a wall");
}

#[test]
fn caves_have_walls_and_entrances() {
    let fixture = Fixture::new();
    let mut map = cave();
    let image = fixture.draw(&map);
    let (left, right) = ((64 - 8, MIDDLE.1), (128 + 8, MIDDLE.1));
    assert_pixel(&image, MIDDLE, BLUE);
    assert_pixel(&image, left, RED);
    assert_pixel(&image, right, RED);
    assert_pixel(&image, (40, MIDDLE.1), GROUND);

    // An entrance on the right takes the wall away and lets the floor fade.
    let points: Vec<_> = (4..=6).flat_map(|y| (9..=11).map(move |x| (x, y))).collect();
    map["world"]["levels"]["0"]["cave"]["entrance_bitmap"] = json!(fixtures::bitmap(4, &points));
    let open = fixture.draw(&map);
    assert_pixel(&open, left, RED);
    assert_ne!(open.get_pixel(right.0, right.1).0, RED);
    assert_pixel(&open, (right.0 + 4, right.1), GROUND);
    assert_pixel(&open, MIDDLE, BLUE);
}

#[test]
fn buildings_interrupt_cave_walls() {
    let fixture = Fixture::new();
    let mut map = cave();
    let area = "PoolVector2Array( 128, 192, 320, 192, 320, 320, 128, 320 )";
    map["world"]["levels"]["0"]["shapes"] = json!({"polygons": [area], "walls": []});
    let image = fixture.draw(&map);
    assert_pixel(&image, (64 - 8, MIDDLE.1), BLUE);
    assert_pixel(&image, (64 - 8, MIDDLE.1 + 24), RED);
}

#[test]
fn water_grows_deeper_and_has_islands() {
    let fixture = Fixture::new();
    let node = |polygon: &str, children: Value| {
        json!({
            "polygon": polygon, "deep_color": "ff0000c8", "shallow_color": "ffc80000",
            "blend_distance": 0.5, "children": children
        })
    };
    let island = "PoolVector2Array( 320, 192, 320, 320, 448, 320, 448, 192 )";
    let area = "PoolVector2Array( -64, -64, 832, -64, 832, 576, -64, 576 )";
    let tree = node("PoolVector2Array(  )", json!([node(area, json!([node(island, json!([]))]))]));
    let mut map = map("water", json!({"disable_border": true, "tree": tree}));
    let level = &mut map["world"]["levels"]["0"];
    level["terrain"]["enabled"] = json!(false);
    let image = fixture.draw(&map);
    assert_pixel(&image, MIDDLE, [0; 4]);
    assert_pixel(&image, (40, 64), BLUE);
    // 16 pixels from the island half of the way is done, 32 are the whole way.
    let [red, _, blue, alpha] = image.get_pixel(80 - 16, 64).0;
    assert_eq!(alpha, 255);
    assert!(red.abs_diff(100) < 6 && blue.abs_diff(100) < 6, "{red} {blue}");
    assert!(image.get_pixel(78, 64).0[0] > 180);

    // The ground has a brightness of 1/6, which lets a quarter of the colour through.
    map["world"]["levels"]["0"]["terrain"]["enabled"] = json!(true);
    let image = fixture.draw(&map);
    assert_pixel(&image, MIDDLE, GROUND);
    assert_pixel(&image, (40, 64), [0, 0, 52, 255]);
    let plain = image;
    map["world"]["levels"]["0"]["water"]["disable_border"] = json!(false);
    let image = fixture.draw(&map);
    let (red, before) = (image.get_pixel(79, 64).0[0], plain.get_pixel(79, 64).0[0]);
    assert!(red < before / 2, "the shore is dark: {red}, {before}");
    assert_ne!(image, plain);
}

#[test]
fn painted_water_appears() {
    let fixture = Fixture::new();
    let mut document = map("water", json!({"disable_border": true}));
    document["world"]["levels"]["0"]["terrain"]["enabled"] = json!(false);
    assert_pixel(&fixture.draw(&document), MIDDLE, [0; 4]);
    let mut map = MapFile::from_bytes(document.to_string().as_bytes()).unwrap();
    let style = edit::WaterStyle {
        deep_color: macdraft_core::variant::Color { a: 255, r: 0, g: 0, b: 200 },
        shallow_color: macdraft_core::variant::Color { a: 255, r: 200, g: 0, b: 0 },
        blend_distance: 0.5,
    };
    let shape = edit::rectangle(Vec2::new(-64.0, -64.0), Vec2::new(832.0, 576.0));
    let drawn = Editor::new(&map, 0).unwrap().draw_water(&[shape], false, &style);
    assert!(map.apply(&drawn));
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    assert_pixel(&image, MIDDLE, BLUE);

    // A hole is land again.
    let hole = edit::rectangle(Vec2::new(320.0, 192.0), Vec2::new(448.0, 320.0));
    let cut = Editor::new(&map, 0).unwrap().draw_water(&[hole], true, &style);
    assert!(map.apply(&cut));
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    assert_pixel(&image, MIDDLE, [0; 4]);
    assert_pixel(&image, (40, 64), BLUE);
}

fn light(changes: Value) -> Value {
    let mut light = json!({
        "position": "Vector2( 384, 256 )", "rotation": 0, "range": 4, "intensity": 0.5,
        "color": "ffffffff", "texture": texture("lights/flat.png"), "shadows": true, "node_id": "8"
    });
    light.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    light
}

/// A dark map with lights.
fn night(lights: Value) -> Value {
    let mut map = map("lights", lights);
    map["world"]["levels"]["0"]["environment"]["ambient_light"] = json!("ff000000");
    map
}

const LEFT: (u32, u32) = (40, 64);
const RIGHT: (u32, u32) = (150, 64);
const DARK: [u8; 4] = [0, 0, 0, 255];
const HALF: [u8; 4] = [0, 64, 0, 255];

#[test]
fn lights_add_up() {
    let fixture = Fixture::new();
    let image = fixture.draw(&night(json!([])));
    assert_pixel(&image, MIDDLE, DARK);
    let image = fixture.draw(&night(json!([light(json!({}))])));
    assert_pixel(&image, LEFT, HALF);
    // Stronger than 1 as well.
    let image = fixture.draw(&night(json!([light(json!({})), light(json!({"intensity": 1.0}))])));
    assert_pixel(&image, LEFT, [0, 192, 0, 255]);
    let image = fixture.draw(&night(json!([light(json!({"color": "ffff0000"}))])));
    assert_pixel(&image, LEFT, DARK);
    // Outside its square a light has no effect.
    let image = fixture.draw(&night(json!([light(json!({"range": 1}))])));
    assert_pixel(&image, (96 - 60, 64), HALF);
    assert_pixel(&image, (96 - 70, 64), DARK);

    let built_in = json!({"texture": "res://textures/lights/soft.png", "range": 1, "intensity": 1});
    fixture.with(&night(json!([light(built_in)])), false, Default::default(), |renderer, scene| {
        assert!(scene.missing.is_empty() && scene.not_drawn.is_empty());
        let image = whole(renderer);
        assert!(image.get_pixel(96, 64).0[1] > 120);
        assert!(image.get_pixel(96 - 32, 64).0[1].abs_diff(64) < 4);
        assert_pixel(&image, (96 - 46, 64 - 46), DARK);
        assert_same(&settled(renderer, &WINDOW), &image);
    });
}

#[test]
fn a_placed_light_shines_where_it_was_placed() {
    let fixture = Fixture::new();
    let mut map = MapFile::from_bytes(night(json!([])).to_string().as_bytes()).unwrap();
    for shape in edit::LIGHT_SHAPES {
        let light = NewLight {
            texture: TextureRef::new(shape),
            range: 2.0,
            ..NewLight::usual(Vec2::new(128.0, 256.0))
        };
        let (edit, _) = Editor::new(&map, 0).unwrap().insert_light(&Library::default(), &light);
        assert!(map.apply(&edit));
    }
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    assert!(image.get_pixel(32, 64).0[1] > 100, "lit where it was placed");
    assert_pixel(&image, (170, 64), DARK);
}

#[test]
fn walls_and_doors_cast_shadows() {
    let fixture = Fixture::new();
    let lamp = light(json!({"position": "Vector2( 160, 256 )"}));
    let mut map = night(json!([lamp]));
    let mut portal = fixtures::portal("3", "1");
    portal["position"] = json!("Vector2( 480, 256 )");
    portal["direction"] = json!("Vector2( 0, 1 )");
    portal["rotation"] = json!(std::f64::consts::FRAC_PI_2);
    let draw = |map: &mut Value, portals: Value| {
        map["world"]["levels"]["0"]["walls"] = json!([{
            "points": "PoolVector2Array( 480, -100, 480, 612 )", "color": "ffffffff",
            "texture": texture("walls/brick.png"), "loop": false, "type": 0, "joint": 1,
            "normalize_uv": true, "shadow": false, "node_id": "1", "portals": portals
        }]);
        fixture.draw(map)
    };
    let image = draw(&mut map, json!([]));
    assert_pixel(&image, LEFT, HALF);
    assert_pixel(&image, RIGHT, DARK);
    // The light reaches the middle of the wall.
    assert_pixel(&image, (118, 20), [0, 0, 100, 255]);
    assert_pixel(&image, (121, 20), DARK);

    let image = draw(&mut map, json!([portal]));
    assert_pixel(&image, RIGHT, DARK);
    portal["closed"] = json!(false);
    let image = draw(&mut map, json!([portal]));
    assert_pixel(&image, RIGHT, HALF);
    assert_pixel(&image, (150, 10), DARK);

    let lamp = light(json!({"position": "Vector2( 160, 256 )", "shadows": false}));
    map["world"]["levels"]["0"]["lights"] = json!([lamp]);
    assert_pixel(&draw(&mut map, json!([])), RIGHT, HALF);
    // A light on the wall shines to both sides.
    let lamp = light(json!({"position": "Vector2( 480, 256 )"}));
    map["world"]["levels"]["0"]["lights"] = json!([lamp]);
    let image = draw(&mut map, json!([]));
    assert_pixel(&image, LEFT, HALF);
    assert_pixel(&image, RIGHT, HALF);
}

#[test]
fn objects_and_paths_cast_shadows_if_they_block_light() {
    let fixture = Fixture::new();
    let mut map = night(json!([light(json!({"position": "Vector2( 160, 256 )"}))]));
    let mut draw = |key: &str, value: Value| {
        map["world"]["levels"]["0"][key] = json!([value]);
        fixture.draw(&map)
    };
    let half = |block: bool, mirror: bool| {
        object(json!({
            "texture": texture("objects/half.png"), "block_light": block, "mirror": mirror
        }))
    };
    assert_pixel(&draw("objects", half(false, false)), RIGHT, HALF);
    let image = draw("objects", half(true, false));
    assert_pixel(&image, RIGHT, DARK);
    // The transparent half casts no shadow, its edge in the middle does.
    assert_pixel(&image, (90, 78), HALF);
    let mirrored = draw("objects", half(true, true));
    assert_pixel(&mirrored, (92, 64), HALF);
    assert_pixel(&mirrored, RIGHT, DARK);

    let path = |block: bool| {
        json!({
            "position": "Vector2( 480, 256 )", "rotation": 0, "scale": "Vector2( 1, 1 )",
            "edit_points": "PoolVector2Array( 0, -100, 0, 100 )", "smoothness": 0,
            "texture": texture("paths/road.png"), "width": 32, "layer": 100, "fade_in": false,
            "fade_out": false, "grow": false, "shrink": false, "block_light": block,
            "loop": false, "node_id": "5"
        })
    };
    draw("objects", half(false, false));
    assert_pixel(&draw("paths", path(false)), RIGHT, HALF);
    assert_pixel(&draw("paths", path(true)), RIGHT, DARK);
}

#[test]
fn light_belongs_to_its_level_and_can_be_switched_off() {
    let fixture = Fixture::new();
    let map = two_levels(&night(json!([light(json!({}))])));
    let mut dark = map.clone();
    dark["world"]["levels"]["0"]["environment"]["ambient_light"] = json!("ff000000");
    let usual = Composition { brightness: 1.0, ..Default::default() };
    fixture.with_two(&map, false, Default::default(), |renderer| {
        renderer.set_composition(usual);
        let image = whole(renderer);
        assert_pixel(&image, FREE, HALF);
        assert_pixel(&image, COVERED, BLUE);
        assert_same(&settled(renderer, &WINDOW), &image);
        renderer.set_composition(Composition { light_below: false, ..usual });
        assert_pixel(&whole(renderer), FREE, GROUND);
    });
    fixture.with_two(&dark, false, Default::default(), |renderer| {
        renderer.set_composition(usual);
        assert_pixel(&whole(renderer), COVERED, DARK);
        renderer.set_composition(Composition { light: false, ..usual });
        assert_pixel(&whole(renderer), COVERED, BLUE);
    });
}

fn text(changes: Value) -> Value {
    let mut text = json!({
        "text": "IO", "position": "Vector2( 64, 64 )", "font_name": fixtures::FONT,
        "font_size": 64, "font_color": "ffc80000", "box_shape": 0, "node_id": "a"
    });
    text.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    text
}

#[test]
fn texts_have_their_place() {
    let fixture = Fixture::new();
    let image = fixture.draw(&map("texts", json!([text(json!({}))])));
    // One size is 64 pixels. The text begins half a space to the right of its position, the
    // letters reach from 10 to 80 percent of the size.
    let start = 16 + 8;
    assert_pixel(&image, (start + 2, 16 + 10), RED);
    assert_pixel(&image, (start + 2, 16 + 49), RED);
    assert_pixel(&image, (start - 2, 40), GROUND);
    assert_pixel(&image, (start + 2, 16 + 4), GROUND);
    assert_pixel(&image, (start + 2, 16 + 54), GROUND);
    let second = start + 38;
    assert_pixel(&image, (second + 3, 40), RED);
    assert_pixel(&image, (second + 17, 44), GROUND);

    let text_box = json!({
        "box_shape": 1, "box_border_width": 2, "box_background_color": "ffffffff",
        "box_border_color": "ff0000c8"
    });
    let image = fixture.draw(&map("texts", json!([text(text_box.clone())])));
    assert_pixel(&image, (17, 17), BLUE);
    assert_pixel(&image, (20, 20), WHITE);
    assert_pixel(&image, (start + 4, 40), RED);
    // Two letters, a space and the border on both sides.
    let right = 16 + 77 + 16 + 4;
    assert_pixel(&image, (right - 2, 40), BLUE);
    assert_pixel(&image, (right + 1, 40), GROUND);
    assert_pixel(&image, (40, 16 + 64 + 3), BLUE);
    assert_pixel(&image, (40, 16 + 64 + 5), GROUND);
    let mut round = text(text_box);
    round["box_shape"] = json!(2);
    let image = fixture.draw(&map("texts", json!([round])));
    assert_pixel(&image, (17, 17), GROUND);
    assert_pixel(&image, (17, 50), BLUE);
}

#[test]
fn a_written_text_appears_where_it_was_written() {
    let fixture = Fixture::new();
    let mut map = MapFile::from_bytes(map("texts", json!([])).to_string().as_bytes()).unwrap();
    let red = macdraft_core::variant::Color { a: 255, r: 200, g: 0, b: 0 };
    let style =
        edit::TextStyle { font: fixtures::FONT.into(), size: 64, color: red, text_box: None };
    let text = edit::NewText { content: "IO".into(), position: Vec2::new(64.0, 64.0), style };
    let (written, _) = Editor::new(&map, 0).unwrap().insert_text(&text);
    assert!(map.apply(&written));
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    let start = 16 + 8;
    assert_pixel(&image, (start + 2, 16 + 10), RED);
    assert_pixel(&image, (start - 2, 40), GROUND);
}

#[test]
fn texts_stay_bright_and_gaps_are_reported() {
    let fixture = Fixture::new();
    let at = (16 + 10, 40);
    let mut map = night(json!([]));
    map["world"]["levels"]["0"]["texts"] = json!([text(json!({}))]);
    let image = fixture.draw(&map);
    assert_pixel(&image, at, RED);
    assert_pixel(&image, MIDDLE, DARK);
    // Below another level a text is as dark as the rest of its level.
    fixture.with_two(&two_levels(&map), false, Default::default(), |renderer| {
        assert_pixel(&whole(renderer), at, [100, 0, 0, 255]);
        renderer.set_composition(Composition { light_below: false, ..Default::default() });
        assert_pixel(&whole(renderer), at, [100, 0, 0, 255]);
    });

    let mut gaps = |changes: Value| {
        map["world"]["levels"]["0"]["texts"] = json!([text(changes)]);
        fixture.with(&map, false, Default::default(), |_, scene| {
            (scene.not_drawn.get("texts").copied(), scene.missing_fonts.len())
        })
    };
    assert_eq!(gaps(json!({})), (None, 0));
    assert_eq!(gaps(json!({"font_name": "Gone"})), (None, 1));
    assert_eq!(gaps(json!({"text": "I X"})), (Some(1), 0));
    assert_eq!(gaps(json!({"text": "I\u{4e2d}"})), (Some(1), 0));
    assert_eq!(gaps(json!({"text": "I".repeat(5000)})), (Some(1), 0));
    assert_eq!(gaps(json!({"font_size": 1e9})), (Some(1), 0));
}

/// Something of every kind, partly on top of each other.
fn full_map() -> Value {
    let mut map = cave();
    map["world"]["msi"]["max_offset_distance"] = json!(0.2);
    let other = detailed_map();
    let level = &mut map["world"]["levels"]["0"];
    for key in ["objects", "walls", "paths", "roofs", "patterns"] {
        level[key] = other["world"]["levels"]["0"][key].clone();
    }
    level["environment"]["ambient_light"] = json!("ff606080");
    level["materials"] = json!({"-400": [{
        "bitmap": middle_points(2), "texture": texture("materials/ice_tile.png"), "smooth": true
    }]});
    let area = "PoolVector2Array( 300, 100, 700, 140, 640, 460, 340, 400 )";
    level["water"] = json!({"tree": {"polygon": "PoolVector2Array(  )", "children": [{
        "polygon": area, "deep_color": "ff0000c8", "shallow_color": "80c8c8ff",
        "blend_distance": 1, "children": []
    }]}});
    level["lights"] = json!([
        light(json!({"range": 1.5, "rotation": 0.3})),
        light(json!({"position": "Vector2( 100, 100 )", "texture": null, "color": "ffff8000"}))
    ]);
    level["texts"] = json!([text(json!({"font_size": 20, "box_shape": 2, "box_border_width": 2}))]);
    map
}

#[test]
fn pieces_and_windows_show_every_element_alike() {
    let fixture = Fixture::new();
    let map = full_map();
    let expected = fixture.with(&map, true, Default::default(), |renderer, scene| {
        assert!(scene.not_drawn.is_empty());
        let image = whole(renderer);
        assert_same(&settled(renderer, &WINDOW), &image);
        image
    });
    let mut joined = RgbaImage::new(192, 128);
    let options = RendererOptions { tile: 64, budget: 1 };
    fixture.with(&map, true, options, |renderer, _| {
        for (x, y) in [(0, 0), (64, 0), (128, 0), (0, 64), (64, 64), (128, 64)] {
            let piece = renderer.draw(PPI, [x, y], [64, 64]).unwrap();
            let piece = RgbaImage::from_raw(64, 64, piece).unwrap();
            image::imageops::replace(&mut joined, &piece, x.into(), y.into());
        }
    });
    assert_same(&joined, &expected);
    // The same below another level, with all steps.
    let composition = Composition { blur: 0.5, filter: Filter::Sepia, ..Default::default() };
    fixture.with_two(&two_levels(&map), true, Default::default(), |renderer| {
        renderer.set_composition(composition);
        let image = whole(renderer);
        assert_same(&settled(renderer, &WINDOW), &image);
    });
}

#[test]
fn a_chosen_part_is_framed() {
    let fixture = Fixture::new();
    fixture.with(&map("objects", json!([])), false, Default::default(), |renderer, _| {
        let expected = whole(renderer);
        let corners = [Vec2::new(256.0, 0.0), Vec2::new(512.0, 256.0)];
        let selection = Some(Selection { corners, line: 2.0 });
        let image = settled(renderer, &Viewport { selection, ..WINDOW });
        assert_pixel(&image, (96, 32), GROUND);
        for at in [(64, 32), (65, 32), (126, 32), (127, 32), (96, 63), (96, 0)] {
            assert_pixel(&image, at, WHITE);
        }
        assert_pixel(&image, (62, 32), [0, 13, 0, 255]);
        assert_pixel(&image, (20, 100), [0, 58, 0, 255]);
        // An export never shows it.
        assert_eq!(whole(renderer), expected);
        assert_eq!(settled(renderer, &WINDOW), expected);
    });
}

#[test]
fn selected_elements_are_marked() {
    let fixture = Fixture::new();
    fixture.with(&map("objects", json!([])), false, Default::default(), |renderer, _| {
        let expected = whole(renderer);
        let plain = settled(renderer, &WINDOW);
        renderer.set_marks(Marks {
            lines: vec![[Vec2::new(128.0, 256.0), Vec2::new(384.0, 256.0)]],
            handles: vec![Vec2::new(512.0, 128.0), Vec2::new(512.0, 384.0)],
            chosen: Some(1),
            density: 2.0,
        });

        let image = settled(renderer, &WINDOW);
        for at in [(40, 63), (40, 64), (90, 64), (128, 32), (122, 32)] {
            assert_pixel(&image, at, WHITE);
        }
        let chosen = image.get_pixel(128, 96);
        assert!(chosen[0] > 200 && chosen[2] < 80, "{chosen:?} stands out");
        for at in [(40, 61), (40, 66), (138, 32)] {
            assert!(image.get_pixel(at.0, at.1)[1] < 80, "{at:?} is dark");
        }
        for at in [(40, 58), (20, 64), (100, 64), (128, 46), (138, 22)] {
            assert_eq!(image.get_pixel(at.0, at.1), plain.get_pixel(at.0, at.1), "{at:?}");
        }
        // An export never shows them.
        assert_eq!(whole(renderer), expected);
    });
}

#[test]
fn a_trace_image_is_only_shown_in_windows() {
    let fixture = Fixture::new();
    fixture.with(&map("objects", json!([])), false, Default::default(), |renderer, _| {
        let expected = whole(renderer);
        let plain = settled(renderer, &WINDOW);
        let picture = decode_picture(&solid(4, 4, RED)).unwrap();
        // 4 pixels of 64 units: a square of 256 units, 64 pixels in the window.
        let trace = Trace {
            pixels: Arc::new(picture),
            center: Vec2::new(256.0, 256.0),
            scale: 64.0,
            opacity: 0.5,
        };
        renderer.set_trace(Some(trace));
        let image = settled(renderer, &WINDOW);
        let mixed = image.get_pixel(64, 64);
        assert!((95..=105).contains(&mixed[0]) && (59..=69).contains(&mixed[1]), "{mixed:?}");
        for at in [(20, 64), (100, 64), (64, 20), (64, 100)] {
            assert_eq!(image.get_pixel(at.0, at.1), plain.get_pixel(at.0, at.1), "{at:?}");
        }
        // An export never shows it.
        assert_eq!(whole(renderer), expected);
        renderer.set_trace(None);
        assert_eq!(settled(renderer, &WINDOW), plain);
    });
}

#[test]
fn installed_fonts_are_named_by_family_and_style() {
    let fonts = Fonts::from_files(vec![fixtures::font()]);
    let faces = fonts.faces();
    assert_eq!(faces.len(), 1);
    let face = &faces[0];
    assert_eq!((face.family.as_str(), face.style.as_str()), (fixtures::FONT, "Regular"));
    assert_eq!((face.name.as_str(), face.post_script.as_str()), (fixtures::FONT, "TestBlocks"));
    assert_eq!(fonts.names(), vec![fixtures::FONT.to_owned()]);
}

#[test]
fn a_drawn_building_has_a_floor_and_a_wall() {
    let fixture = Fixture::new();
    let mut map = MapFile::from_bytes(map("texts", json!([])).to_string().as_bytes()).unwrap();
    let white = macdraft_core::variant::Color::WHITE;
    let style = edit::BuildingStyle {
        tileset: TextureRef::new(texture("tilesets/simple/plain.png")),
        floor_color: white,
        wall: Some(TextureRef::new(texture("walls/brick.png"))),
        wall_color: white,
        bevel: true,
    };
    let points = edit::rectangle(Vec2::new(128.0, 64.0), Vec2::new(640.0, 448.0));
    let drawn =
        Editor::new(&map, 0).unwrap().draw_building(&fixture.library, &points, false, &style);
    assert!(map.apply(&drawn));
    let document: Value = serde_json::from_str(&map.to_text()).unwrap();
    let image = fixture.draw(&document);
    assert_pixel(&image, MIDDLE, WHITE);
    assert_pixel(&image, (32, 64), BLUE);
    assert_pixel(&image, (12, 64), GROUND);
}
