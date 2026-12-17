//! Small synthetic maps with pixels that can be calculated.

use std::fs;
use std::io::Cursor;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use image::{ImageFormat, Rgba, RgbaImage};
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::scene::{Scene, SceneOptions};
use macdraft_core::variant::Vec2;
use macdraft_fixtures::{self as fixtures, texture, PACK};
use macdraft_render::{
    export, Area, ExportError, ExportOptions, Format, Gpu, Images, Renderer, RendererOptions,
    Viewport,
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
        let files: [(&str, Vec<u8>); 14] = [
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
        Self { _folder: folder, library: Arc::new(library), gpu }
    }

    fn with<T>(
        &self,
        map: &Value,
        grid: bool,
        options: RendererOptions,
        work: impl FnOnce(&mut Renderer, &Scene) -> T,
    ) -> T {
        let map = Arc::new(MapFile::from_bytes(map.to_string().as_bytes()).unwrap());
        let images = Arc::new(Images::new(map.clone(), self.library.clone()));
        let level = &map.world.levels[0];
        let scene = Scene::build(&map, level, &self.library, &*images, SceneOptions { grid });
        let scene = Arc::new(scene);
        work(&mut Renderer::new(self.gpu.clone(), scene.clone(), images, options), &scene)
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
fn inexact_floors_are_reported() {
    let fixture = Fixture::new();
    let reported = |map: &Value| {
        let options = RendererOptions::default();
        fixture.with(map, false, options, |_, scene| scene.not_drawn.clone())
    };
    let mut map = floor("smart/full", &[EVERYWHERE]);
    assert_eq!(reported(&map), [("edges_of_smart_floors", 6)].into());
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
    assert!(matches!(size(Format::Png, 256, 91), Err(ExportError::Area)));
    assert!(matches!(size(Format::Png, 256, 0), Err(ExportError::Area)));
    assert!(matches!(size(Format::Png, u32::MAX, 90), Err(ExportError::TooLarge)));
}

/// A window that shows the whole map with the scale of the other pictures.
const WINDOW: Viewport =
    Viewport { origin: Vec2 { x: 0.0, y: 0.0 }, scale: 0.25, width: 192, height: 128, grid: true };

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
            renderer.show(&Viewport { origin, scale, width, height, grid: step % 2 == 0 });
        }
        renderer.set_scene(scenes[0].clone());
        assert_same(&settled(renderer, &WINDOW), &expected);
    });
}
