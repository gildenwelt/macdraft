// A picture over the map to draw after, with its opacity. Only windows show it.

struct Varying {
    @builtin(position) position: vec4f,
    @location(0) at: vec2f,
    @location(1) @interpolate(flat) opacity: f32,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var smooth_sampler: sampler;

@vertex
fn trace_vertex(
    @location(0) position: vec2f,
    @location(1) at: vec2f,
    @location(2) opacity: f32,
) -> Varying {
    return Varying(vec4f(position, 0.0, 1.0), at, opacity);
}

@fragment
fn trace_fragment(in: Varying) -> @location(0) vec4f {
    let color = textureSample(picture, smooth_sampler, in.at);
    let alpha = color.a * in.opacity;
    return vec4f(color.rgb * alpha, alpha);
}
