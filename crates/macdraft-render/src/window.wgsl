// Copies a finished picture into a window of the same size.

@group(0) @binding(0) var picture: texture_2d<f32>;

@vertex
fn window_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    // One triangle that covers everything.
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    return vec4f(corner * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn window_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    return vec4f(textureLoad(picture, vec2i(position.xy), 0).rgb, 1.0);
}
