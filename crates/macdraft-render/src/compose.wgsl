// Puts finished levels together. Colours are stored values and premultiplied, as in shader.wgsl.

struct Composition {
    // Part of the picture that shows the map: left, top, right, bottom in pixels.
    map: vec4f,
    // Left, top, width and height of the whole image in pixels. A picture may be a piece of it.
    frame: vec4f,
    // Colours around the map and below its transparent parts.
    background: vec4f,
    paper: vec4f,
    brightness: f32,
    opacity: f32,
    filter_number: f32,
    unused: f32,
}

struct Blur {
    map: vec4f,
    // Distance between two samples in pixels.
    step: vec2f,
    // Number of samples on each side.
    count: f32,
    // Standard deviation in samples.
    deviation: f32,
}

@vertex
fn compose_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    // One triangle that covers everything.
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    return vec4f(corner * 4.0 - 1.0, 0.0, 1.0);
}

// ---- Blur in one direction ----

@group(0) @binding(0) var<uniform> blur: Blur;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;

@fragment
fn blur_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(source));
    // The border of the map must not mix with the empty area around it.
    let low = blur.map.xy + 0.5;
    let high = max(blur.map.zw - 0.5, low);
    var sum = vec4f(0.0);
    var total = 0.0;
    let count = i32(blur.count);
    for (var i = -count; i <= count; i++) {
        let distance = f32(i) / blur.deviation;
        let weight = exp(-0.5 * distance * distance);
        let at = clamp(position.xy + f32(i) * blur.step, low, high);
        sum += textureSampleLevel(source, source_sampler, at / size, 0.0) * weight;
        total += weight;
    }
    return sum / total;
}

// ---- Light on a level ----

@group(0) @binding(0) var level: texture_2d<f32>;
@group(0) @binding(1) var light: texture_2d<f32>;
// Is not lit.
@group(0) @binding(2) var overlay: texture_2d<f32>;

@fragment
fn light_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let at = vec2i(position.xy);
    let color = pixel(level, at);
    let lit = vec4f(min(color.rgb * pixel(light, at).rgb, vec3f(color.a)), color.a);
    return over(pixel(overlay, at), lit);
}

// ---- Levels, grid and filter ----

@group(0) @binding(0) var<uniform> composition: Composition;
@group(0) @binding(1) var below: texture_2d<f32>;
@group(0) @binding(2) var above: texture_2d<f32>;
@group(0) @binding(3) var grid: texture_2d<f32>;

// Images that are not used have only one pixel.
fn pixel(image: texture_2d<f32>, at: vec2i) -> vec4f {
    return textureLoad(image, min(at, vec2i(textureDimensions(image)) - 1), 0);
}

fn over(top: vec4f, bottom: vec4f) -> vec4f {
    return top + bottom * (1.0 - top.a);
}

fn printer_friendly(color: vec3f) -> vec3f {
    return vec3f(min(2.0 * sqrt((color.r + color.g + color.b) / 3.0), 1.0));
}

// `at` is the position in the whole image, from 0 to 1.
fn sepia(color: vec3f, at: vec2f) -> vec3f {
    let toned = sqrt((color.r + color.g + color.b) / 3.0) * vec3f(1.0, 0.77, 0.55);
    let edge = smoothstep(0.3, 0.75, distance(at, vec2f(0.5)));
    let burned = max(toned - edge * vec3f(0.04, 0.3, 0.45), vec3f(0.0)) * (1.0 - 0.2 * edge);
    return mix(toned, burned, edge);
}

@fragment
fn compose_fragment(@builtin(position) position: vec4f) -> @location(0) vec4f {
    if any(position.xy < composition.map.xy) || any(position.xy > composition.map.zw) {
        return composition.background;
    }
    let at = vec2i(position.xy);
    var lower = pixel(below, at);
    lower = vec4f(lower.rgb * composition.brightness, lower.a);
    var color = over(pixel(above, at) * composition.opacity, lower);
    color = over(pixel(grid, at), color);
    if composition.filter_number > 0.5 && color.a > 0.0 {
        var plain = min(color.rgb / color.a, vec3f(1.0));
        if composition.filter_number < 1.5 {
            plain = printer_friendly(plain);
        } else {
            plain = sepia(plain, (position.xy - composition.frame.xy) / composition.frame.zw);
        }
        color = vec4f(plain * color.a, color.a);
    }
    return over(color, composition.paper);
}
