// The viewport depth-of-field preview (U240).
//
// A gather over a disc whose radius is the thin-lens circle of confusion at the pixel's own depth:
// `scale * |distance - focus| / distance`, where `scale` is `scene::confusion_scale` for this view
// (pixels per millimetre). The physics lives in `scene::camera`; this shader reads its numbers and
// never invents a second lens. The depth is the resolved scene's own depth attachment; the colour is
// the already gamma-corrected resolved image. Sixteen deterministic taps, no temporal accumulation.

struct DofUniform {
    inv_view_projection: mat4x4<f32>,
    // xyz = eye, w = unused
    eye: vec4<f32>,
    // xyz = unit forward, w = unused
    forward: vec4<f32>,
    // x = confusion_scale (px per mm), y = focus (mm), z = max blur radius (px), w = unused
    lens: vec4<f32>,
    // xy = view region origin, zw = view region size, in physical pixels
    region: vec4<f32>,
};

@group(0) @binding(0) var color_texture: texture_2d<f32>;
@group(0) @binding(1) var color_sampler: sampler;
@group(0) @binding(2) var depth_texture: texture_depth_multisampled_2d;
@group(0) @binding(3) var<uniform> dof: DofUniform;

const DOF_TAPS: i32 = 16;
const GOLDEN_ANGLE: f32 = 2.39996323;

@vertex
fn vs_dof(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

fn axis_distance(coord: vec2<i32>, depth: f32) -> f32 {
    let size = vec2<f32>(textureDimensions(color_texture));
    let uv = (vec2<f32>(coord) + 0.5) / size;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let p = dof.inv_view_projection * vec4<f32>(ndc, depth, 1.0);
    if (abs(p.w) < 1.0e-9) {
        return 0.001;
    }
    let world = p.xyz / p.w;
    return max(dot(world - dof.eye.xyz, dof.forward.xyz), 0.001);
}

fn blur_radius(distance: f32) -> f32 {
    let diameter = dof.lens.x * abs(distance - dof.lens.y) / max(distance, 0.001);
    if (!(diameter > 0.0)) {
        return 0.0;
    }
    return min(diameter * 0.5, max(dof.lens.z, 0.0));
}

@fragment
fn fs_dof(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(color_texture));
    let coord = clamp(vec2<i32>(floor(position.xy)), vec2<i32>(0), size - vec2<i32>(1));
    let size_f = vec2<f32>(size);
    let center_uv = (vec2<f32>(coord) + 0.5) / size_f;
    let center = textureSampleLevel(color_texture, color_sampler, center_uv, 0.0);
    let center_depth = textureLoad(depth_texture, coord, 0);
    let center_radius = blur_radius(axis_distance(coord, center_depth));
    if (center_radius < 0.5) {
        return center;
    }
    let min_coord = vec2<i32>(i32(round(dof.region.x)), i32(round(dof.region.y)));
    let max_coord = min_coord + vec2<i32>(i32(round(dof.region.z)), i32(round(dof.region.w))) - vec2<i32>(1);
    var total = center;
    var weights = 1.0;
    let sigma = max(center_radius * 0.55, 0.35);
    for (var tap = 0; tap < DOF_TAPS; tap = tap + 1) {
        let fi = f32(tap);
        let angle = fi * GOLDEN_ANGLE;
        let radius = sqrt((fi + 0.5) / f32(DOF_TAPS)) * center_radius;
        let offset = vec2<f32>(cos(angle), sin(angle)) * radius;
        let sample_coord = clamp(coord + vec2<i32>(round(offset)), min_coord, max_coord);
        let sample_uv = (vec2<f32>(sample_coord) + 0.5) / size_f;
        let weight = exp(-(radius * radius) / (2.0 * sigma * sigma));
        total = total + textureSampleLevel(color_texture, color_sampler, sample_uv, 0.0) * weight;
        weights = weights + weight;
    }
    return total / weights;
}
