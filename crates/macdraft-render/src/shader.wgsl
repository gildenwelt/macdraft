// One pass for everything: all colours are stored values, without conversion to linear light.
// The output is premultiplied.

struct View {
    // Map position of the upper left corner and pixels per map unit.
    origin: vec2f,
    scale: f32,
    unused: f32,
    // Size of the target in pixels.
    size: vec2f,
}

@group(0) @binding(0) var<uniform> view: View;

fn project(position: vec2f) -> vec4f {
    let pixel = (position - view.origin) * view.scale / view.size;
    return vec4f(pixel.x * 2.0 - 1.0, 1.0 - pixel.y * 2.0, 0.0, 1.0);
}

// ---- Textured triangles ----

@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;
// Where and how strongly the vertex colour is added to images that can be recoloured.
@group(1) @binding(2) var share_image: texture_2d<f32>;

struct Vertex {
    @location(0) position: vec2f,
    @location(1) uv: vec2f,
    @location(2) color: vec4f,
    // Number of the effect and its parameter.
    @location(3) effect: vec4f,
}

struct Fragment {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
    @location(2) @interpolate(flat) effect: vec4f,
}

@vertex
fn mesh_vertex(in: Vertex) -> Fragment {
    return Fragment(project(in.position), in.uv, in.color, in.effect);
}

// Share of a pixel covered by the band |distance| < half.
fn band(distance: f32, half: f32, pixel: f32) -> f32 {
    let width = max(pixel, 1e-5);
    let low = clamp(distance - width * 0.5, -half, half);
    let high = clamp(distance + width * 0.5, -half, half);
    return (high - low) / width;
}

fn grid_line(style: i32, uv: vec2f, pixel: vec2f) -> f32 {
    let across = uv.y - 0.5;
    let along = fract(uv.x) - 0.5;
    switch style {
        case 0: { return band(across, 0.125, pixel.y); }
        case 1: { return band(across, 0.25, pixel.y); }
        case 2: {
            // Below one pixel per dash only the average remains.
            let dash = mix(band(along, 0.1875, pixel.x), 0.375, clamp(pixel.x, 0.0, 1.0));
            return band(across, 0.125, pixel.y) * dash;
        }
        default: {
            let width = max(max(pixel.x, pixel.y), 1e-5);
            let dot = clamp((0.31 - length(vec2f(along, across))) / width + 0.5, 0.0, 1.0);
            return mix(dot, 0.302, clamp(width, 0.0, 1.0));
        }
    }
}

// A tile of a tileset. Its neighbours must not shine through where the image is shrunk, so the
// position stays half an image pixel away from the border, at the size that is drawn.
fn tile(in: Fragment, dx: vec2f, dy: vec2f) -> vec4f {
    let flags = i32(in.effect.w);
    let side = f32(textureDimensions(image).x) / 4.0;
    let step = max(length(dx), length(dy)) * side;
    let margin = min(0.5 * exp2(ceil(log2(max(step, 1.0)))) / side, 0.5);
    let uv = (in.effect.yz + clamp(in.uv, vec2f(margin), vec2f(1.0 - margin))) / 4.0;
    let texel = textureSampleGrad(image, image_sampler, uv, dx / 4.0, dy / 4.0);
    var color = texel.rgb * in.color.rgb;
    if (flags & 1) != 0 {
        let share = textureSampleGrad(share_image, image_sampler, uv, dx / 4.0, dy / 4.0);
        color = texel.rgb + share.r * in.color.rgb;
    }
    if (flags & 2) != 0 {
        color *= WEAR;
    }
    // Floors hide what is below them.
    return vec4f(color * texel.a * in.color.a, 1.0);
}

@fragment
fn mesh_fragment(in: Fragment) -> @location(0) vec4f {
    let texel = textureSample(image, image_sampler, in.uv);
    let share = textureSample(share_image, image_sampler, in.uv);
    let pixel = fwidth(in.uv);
    let dx = dpdx(in.uv);
    let dy = dpdy(in.uv);
    var color = texel * in.color;
    switch i32(in.effect.x) {
        case 1: { color = vec4f(in.color.rgb, in.color.a * texel.a); }
        case 2: {
            color = vec4f(texel.rgb + share.r * in.color.rgb, texel.a * mix(1.0, in.color.a, share.g));
        }
        case 3: {
            let core = band(in.uv.y - 0.5, 0.227, pixel.y);
            color.a = in.color.a * mix(0.145, 0.216, core);
        }
        case 4: { color.a = in.color.a * band(in.uv.y - 0.45, 0.35, pixel.y); }
        case 5: { color.a = in.color.a * grid_line(i32(in.effect.y), in.uv, pixel); }
        case 6: { color = tile(in, dx, dy); }
        default: {}
    }
    return vec4f(color.rgb * color.a, color.a);
}

// ---- Terrain ----

struct Terrain {
    // Width and height of the map, number of slots, 1 for smooth blending.
    map: vec4f,
    // Per slot: size of the texture, 1 if it is used.
    slots: array<vec4f, 8>,
}

@group(1) @binding(0) var<uniform> terrain: Terrain;
@group(1) @binding(1) var weight_sampler: sampler;
@group(1) @binding(2) var terrain_sampler: sampler;
@group(1) @binding(3) var weights_a: texture_2d<f32>;
@group(1) @binding(4) var weights_b: texture_2d<f32>;
@group(1) @binding(5) var terrain_0: texture_2d<f32>;
@group(1) @binding(6) var terrain_1: texture_2d<f32>;
@group(1) @binding(7) var terrain_2: texture_2d<f32>;
@group(1) @binding(8) var terrain_3: texture_2d<f32>;
@group(1) @binding(9) var terrain_4: texture_2d<f32>;
@group(1) @binding(10) var terrain_5: texture_2d<f32>;
@group(1) @binding(11) var terrain_6: texture_2d<f32>;
@group(1) @binding(12) var terrain_7: texture_2d<f32>;

struct TerrainFragment {
    @builtin(position) position: vec4f,
    @location(0) at: vec2f,
}

@vertex
fn terrain_vertex(@builtin(vertex_index) index: u32) -> TerrainFragment {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u)) * terrain.map.xy;
    return TerrainFragment(project(corner), corner);
}

@fragment
fn terrain_fragment(in: TerrainFragment) -> @location(0) vec4f {
    let at = in.at;
    let a = textureSample(weights_a, weight_sampler, at / terrain.map.xy);
    let b = textureSample(weights_b, weight_sampler, at / terrain.map.xy);
    let texels = array<vec4f, 8>(
        textureSample(terrain_0, terrain_sampler, at / terrain.slots[0].xy),
        textureSample(terrain_1, terrain_sampler, at / terrain.slots[1].xy),
        textureSample(terrain_2, terrain_sampler, at / terrain.slots[2].xy),
        textureSample(terrain_3, terrain_sampler, at / terrain.slots[3].xy),
        textureSample(terrain_4, terrain_sampler, at / terrain.slots[4].xy),
        textureSample(terrain_5, terrain_sampler, at / terrain.slots[5].xy),
        textureSample(terrain_6, terrain_sampler, at / terrain.slots[6].xy),
        textureSample(terrain_7, terrain_sampler, at / terrain.slots[7].xy),
    );
    var shares = array<f32, 8>(a.r, a.g, a.b, a.a, b.r, b.g, b.b, b.a);
    let is_smooth = terrain.map.w > 0.5;
    var highest = 0.0;
    for (var i = 0; i < 8; i++) {
        shares[i] *= terrain.slots[i].z;
        if !is_smooth {
            shares[i] *= texels[i].a;
        }
        highest = max(highest, shares[i]);
    }
    var sum = vec3f(0.0);
    var total = 0.0;
    for (var i = 0; i < 8; i++) {
        var share = shares[i];
        if !is_smooth {
            // Only the highest textures remain, with a narrow transition between them.
            share = max(share - highest + 0.04, 0.0) * terrain.slots[i].z;
        }
        sum += texels[i].rgb * share;
        total += share;
    }
    // Four slots are added up as they are, eight are balanced.
    if !is_smooth || terrain.map.z > 4.5 {
        sum /= max(total, 1e-5);
    }
    return vec4f(sum, 1.0);
}
