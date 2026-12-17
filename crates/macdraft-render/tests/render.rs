//! Small synthetic maps with pixels that can be calculated.

use std::fs;
use std::io::Cursor;
use std::ops::ControlFlow;

use image::{ImageFormat, Rgba, RgbaImage};
use macdraft_core::library::Library;
use macdraft_core::map::MapFile;
use macdraft_core::scene::{Scene, SceneOptions};
use macdraft_fixtures::{self as fixtures, texture, PACK};
use macdraft_render::{
    export, Area, ExportError, ExportOptions, Format, Gpu, Images, Renderer, RendererOptions,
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
    library: Library,
    gpu: Gpu,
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
        Self { _folder: folder, library, gpu: Gpu::new().expect("a Vulkan or Metal driver") }
    }

    fn with<T>(
        &self,
        map: &Value,
        grid: bool,
        options: RendererOptions,
        work: impl FnOnce(&mut Renderer, &Scene) -> T,
    ) -> T {
        let map = MapFile::from_bytes(map.to_string().as_bytes()).unwrap();
        let images = Images::new(&map, &self.library);
        let level = &map.world.levels[0];
        let scene = Scene::build(&map, level, &self.library, &images, SceneOptions { grid });
        work(&mut Renderer::new(&self.gpu, &scene, &images, options), &scene)
    }

    fn draw(&self, map: &Value) -> RgbaImage {
        self.with(map, false, RendererOptions::new(PPI), |renderer, _| whole(renderer))
    }
}

fn whole(renderer: &mut Renderer) -> RgbaImage {
    RgbaImage::from_raw(192, 128, renderer.draw(0, 0, 192, 128).unwrap()).unwrap()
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
        fixture.with(&map, false, RendererOptions::new(ppi), |renderer, scene| {
            let data = renderer.draw(0, 0, 3 * ppi, 2 * ppi).unwrap();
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
        let options = RendererOptions::new(PPI);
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
    let options = RendererOptions::new(PPI);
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
    let mut options = RendererOptions::new(PPI);
    options.tile = 50;
    let mut image = RgbaImage::new(192, 128);
    fixture.with(&map, false, options, |renderer, _| {
        for y in (0..128).step_by(50) {
            for x in (0..192).step_by(50) {
                let (width, height) = (50.min(192 - x), 50.min(128 - y));
                let data = renderer.draw(x, y, width, height).unwrap();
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
    let mut options = RendererOptions::new(PPI);
    options.budget = 1;
    let image = fixture.with(&map, false, options, |renderer, _| whole(renderer));
    assert!(image == fixture.draw(&map));
}

#[test]
fn missing_and_damaged_images_are_reported() {
    let fixture = Fixture::new();
    for name in ["objects/gone.png", "objects/damaged.png"] {
        let map = map("objects", json!([object(json!({"texture": texture(name)}))]));
        fixture.with(&map, false, RendererOptions::new(PPI), |renderer, scene| {
            let image = whole(renderer);
            assert_ne!(image.get_pixel(MIDDLE.0, MIDDLE.1).0, GROUND, "{name}");
            let known = scene.missing.iter().chain(renderer.failed.keys());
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
    fixture.with(&map, false, RendererOptions::new(PPI), |renderer, _| {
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
    let mut renderer_options = RendererOptions::new(PPI);
    renderer_options.tile = 64;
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
