//! The trace image of a map is read, but the map keeps it as it is (REQ-040).

use macdraft_core::map::{MapFile, TraceImage};
use macdraft_core::variant::Vec2;
use macdraft_fixtures as fixtures;
use serde_json::{json, Value};

fn with_trace(trace: Value, visible: Value) -> MapFile {
    let mut map = fixtures::empty_map();
    map["header"]["editor_state"]["trace_image"] = trace;
    map["world"]["trace_image_visible"] = visible;
    MapFile::from_bytes(map.to_string().as_bytes()).unwrap()
}

#[test]
fn the_trace_image_of_the_original_is_read() {
    let trace = json!({
        "image": "/Users/someone/sketch.png", "scale": 2.5, "opacity": 0.3,
        "position": "Vector2( 100, 200.5 )"
    });
    let map = with_trace(trace, json!(false));
    assert!(map.issues.is_empty(), "{:?}", map.issues);
    let expected = TraceImage {
        image: "/Users/someone/sketch.png".into(),
        scale: 2.5,
        opacity: 0.3,
        position: Vec2::new(100.0, 200.5),
    };
    assert_eq!(map.header.trace_image, Some(expected));
    assert!(!map.world.trace_image_visible);
    let again = MapFile::from_bytes(map.to_text().as_bytes()).unwrap();
    assert_eq!(again.header.trace_image, map.header.trace_image, "kept as it is");

    let map = with_trace(Value::Null, Value::Null);
    assert_eq!((map.header.trace_image, map.world.trace_image_visible), (None, true));
}

#[test]
fn wrong_values_are_reported_or_kept_in_range() {
    let trace = json!({"image": "a.png", "scale": 100.0, "opacity": "x", "more": 1});
    let map = with_trace(trace, json!(true));
    let trace = map.header.trace_image.unwrap();
    assert_eq!((trace.scale, trace.opacity, trace.position), (10.0, 0.5, Vec2::new(0.0, 0.0)));
    assert_eq!(map.issues.len(), 2, "{:?}", map.issues);
    let map = with_trace(json!({"scale": 1.0}), json!(true));
    assert_eq!((map.header.trace_image, map.issues.len()), (None, 1));
}
