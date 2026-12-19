// The learned denoiser's inference pass: a compact guide-aware residual network over a three by three
// patch, one invocation per pixel, in tiles. It is the transcription of `crate::neural::forward`: the
// features, the edge stop and the residual scale are decided and tested in Rust, and this file retypes
// them for the device. A change to one without the other is caught by the crate's device test.
//
// Input and output are linear radiance; the curve and the look happen after the pass. The weights are
// the packed `f32` list `crates/final/assets/denoiser.bin` carries, in the same order: W1 row-major by
// hidden unit and tap and input, then B1, then W2 by output and unit, then B2.

const INPUTS: u32 = 16u;
const PATCH: u32 = 9u;
const HIDDEN: u32 = 48u;
const OUTPUTS: u32 = 3u;
const W1_LEN: u32 = 6912u; // HIDDEN * PATCH * INPUTS
const B1_OFFSET: u32 = 6912u;
const W2_OFFSET: u32 = 6960u; // B1_OFFSET + HIDDEN
const B2_OFFSET: u32 = 7104u; // W2_OFFSET + OUTPUTS * HIDDEN

struct Params {
    // x: tile origin column, y: tile origin row, z: tiles wide, w: tiles high.
    tile: vec4<u32>,
    // x: buffer width with the halo, y: buffer height with the halo, z: image width, w: image height.
    dims: vec4<u32>,
};

// One pixel's features as `crate::neural::PixelFeature` lays them out.
struct Feature {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    d: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> features: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> weights: array<f32>;
@group(0) @binding(3) var<storage, read_write> output: array<vec4<f32>>;

fn compress(value: f32) -> f32 {
    let v = max(select(value, 0.0, !(value == value)), 0.0);
    return v / (1.0 + v);
}

fn stop(difference: f32, sigma: f32) -> f32 {
    let scaled = difference / sigma;
    return 1.0 / (1.0 + scaled * scaled);
}

fn load(tx: u32, ty: u32) -> Feature {
    let base = (ty * params.dims.x + tx) * 4u;
    return Feature(
        features[base],
        features[base + 1u],
        features[base + 2u],
        features[base + 3u],
    );
}

// The sixteen numbers one tap feeds the first layer: `crate::neural::tap_input`.
fn tap_input(tap: Feature, centre: Feature) -> array<f32, 16> {
    let scale = max(dot(centre.a.xyz, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.01);
    let albedo_diff = length(tap.c.xyz - centre.c.xyz);
    let normal_diff = 1.0 - clamp(dot(tap.d.xyz, centre.d.xyz), -1.0, 1.0);
    let distance_diff = tap.c.w - centre.c.w;
    let edge = stop(albedo_diff, 0.05) * stop(normal_diff, 0.1) * stop(distance_diff, 0.03);
    var out: array<f32, 16>;
    out[0] = tanh((tap.b.x - tap.a.x) / scale);
    out[1] = tanh((tap.b.y - tap.a.y) / scale);
    out[2] = tanh((tap.b.z - tap.a.z) / scale);
    out[3] = tanh((tap.a.x - centre.a.x) / scale);
    out[4] = tanh((tap.a.y - centre.a.y) / scale);
    out[5] = tanh((tap.a.z - centre.a.z) / scale);
    out[6] = tanh(tap.a.w / scale);
    out[7] = tap.c.x - centre.c.x;
    out[8] = tap.c.y - centre.c.y;
    out[9] = tap.c.z - centre.c.z;
    out[10] = tap.d.x - centre.d.x;
    out[11] = tap.d.y - centre.d.y;
    out[12] = tap.d.z - centre.d.z;
    out[13] = distance_diff;
    out[14] = edge;
    out[15] = compress(scale);
    return out;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let tile_w = params.tile.z;
    let tile_h = params.tile.w;
    if (id.x >= tile_w || id.y >= tile_h) {
        return;
    }
    let centre = load(id.x + 1u, id.y + 1u);
    var hidden: array<f32, HIDDEN>;
    for (var unit = 0u; unit < HIDDEN; unit = unit + 1u) {
        var sum = weights[B1_OFFSET + unit];
        let row = unit * PATCH * INPUTS;
        for (var ty = 0u; ty < 3u; ty = ty + 1u) {
            for (var tx = 0u; tx < 3u; tx = tx + 1u) {
                let tap = load(id.x + tx, id.y + ty);
                let input = tap_input(tap, centre);
                let base = row + (ty * 3u + tx) * INPUTS;
                for (var index = 0u; index < INPUTS; index = index + 1u) {
                    sum = sum + weights[base + index] * input[index];
                }
            }
        }
        hidden[unit] = max(sum, 0.0);
    }
    var residual = vec3<f32>(0.0);
    for (var channel = 0u; channel < OUTPUTS; channel = channel + 1u) {
        var sum = weights[B2_OFFSET + channel];
        for (var unit = 0u; unit < HIDDEN; unit = unit + 1u) {
            sum = sum + weights[W2_OFFSET + channel * HIDDEN + unit] * hidden[unit];
        }
        if (channel == 0u) {
            residual.x = sum;
        } else if (channel == 1u) {
            residual.y = sum;
        } else {
            residual.z = sum;
        }
    }
    let filtered = centre.a.xyz;
    let scale = max(dot(filtered, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.01);
    let refined = max(filtered + residual * scale, vec3<f32>(0.0));
    output[id.y * tile_w + id.x] = vec4<f32>(refined, 0.0);
}
