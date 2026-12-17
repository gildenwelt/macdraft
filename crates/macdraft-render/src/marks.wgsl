// Lines and round handles around selected elements. Colours are premultiplied.

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) half_width: f32,
    @location(2) @interpolate(flat) color: vec4f,
}

@vertex
fn marks_vertex(
    @location(0) position: vec2f,
    @location(1) at: vec2f,
    @location(2) half_width: f32,
    @location(3) color: vec4f,
) -> Varying {
    return Varying(vec4f(position, 0.0, 1.0), at, half_width, color);
}

@fragment
fn marks_fragment(in: Varying) -> @location(0) vec4f {
    // Distance from the line or from the middle of the handle in pixels, with a soft edge.
    return in.color * clamp(in.half_width + 0.5 - length(in.at), 0.0, 1.0);
}
