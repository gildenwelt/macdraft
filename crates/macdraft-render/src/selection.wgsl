// Shows which part of the map is chosen. Colours are premultiplied.

struct Selection {
    // Left, top, right and bottom in pixels.
    area: vec4f,
    map: vec4f,
    // Width of the frame in pixels.
    line: f32,
}

@group(0) @binding(0) var<uniform> selection: Selection;

@vertex
fn selection_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    return vec4f(corner * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn selection_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let at = position.xy;
    if any(at < selection.map.xy) || any(at > selection.map.zw) {
        return vec4f(0.0);
    }
    // Distance from the edge of the area, negative inside.
    let outside = max(selection.area.xy - at, at - selection.area.zw);
    let distance = max(outside.x, outside.y);
    if distance < -selection.line {
        return vec4f(0.0);
    }
    if distance < 0.0 {
        return vec4f(1.0);
    }
    // A dark line around the bright one makes it visible everywhere.
    return vec4f(0.0, 0.0, 0.0, select(0.55, 0.9, distance < selection.line));
}
