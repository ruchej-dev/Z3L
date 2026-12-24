// The convergence compaction pass (Y79): one invocation per 8x8 block writes 1 when any pixel of
// the block has not yet retired, 0 when the whole block is converged and can be skipped. The host
// reads the small flag array once after MIN_SAMPLES and folds converged tiles out of later batching.

struct GpuPixel {
    sum: vec4<f32>,
    squares: vec4<f32>,
    albedo: vec4<f32>,
    normal: vec4<f32>,
    direct: vec4<f32>,
    direct_squares: vec4<f32>,
    indirect: vec4<f32>,
    indirect_squares: vec4<f32>,
    visibility: vec4<f32>,
    geometric: vec4<f32>,
    material: vec4<u32>,
}

struct CompactUniform {
    // x width, y band rows, z blocks across, w one when retirement is enabled
    size: vec4<u32>,
    // x min_samples, y light floor, z retirement error bar, w unused
    params: vec4<f32>,
}

@group(0) @binding(0) var<uniform> params: CompactUniform;
@group(0) @binding(1) var<storage, read> pixels: array<GpuPixel>;
@group(0) @binding(2) var<storage, read_write> flags: array<u32>;

const LUMINANCE: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

fn luminance_of(colour: vec3<f32>) -> f32 {
    return colour.x * LUMINANCE.x + colour.y * LUMINANCE.y + colour.z * LUMINANCE.z;
}

fn variance_of_mean(sum: vec3<f32>, squares: vec3<f32>, count: f32) -> vec3<f32> {
    if (!(count > 1.0) || !(count < 3.0e38)) {
        return vec3<f32>(0.0);
    }
    let denominator = count * (count - 1.0);
    return vec3<f32>(
        max((squares.x - sum.x * sum.x / count) / denominator, 0.0),
        max((squares.y - sum.y * sum.y / count) / denominator, 0.0),
        max((squares.z - sum.z * sum.z / count) / denominator, 0.0),
    );
}

fn retires(pixel: GpuPixel) -> bool {
    if (params.size.w == 0u) {
        return false;
    }
    let count = pixel.sum.w;
    if (count < params.params.x) {
        return false;
    }
    let mean = pixel.sum.xyz / count;
    let variance = variance_of_mean(pixel.sum.xyz, pixel.squares.xyz, count);
    let mean_light = luminance_of(mean);
    let width = sqrt(max(luminance_of(variance), 0.0));
    if (mean_light <= params.params.y && width <= 0.0) {
        return false;
    }
    let light = max(mean_light, params.params.y);
    return width / light < params.params.z;
}

@compute @workgroup_size(64, 1, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let block = id.x;
    let total = params.size.z * ((params.size.y + 7u) / 8u);
    if (block >= total) {
        return;
    }
    let bx = block % params.size.z;
    let by = block / params.size.z;
    var active_flag = 0u;
    let width = params.size.x;
    let rows = params.size.y;
    for (var dy = 0u; dy < 8u; dy = dy + 1u) {
        let row = by * 8u + dy;
        if (row >= rows) {
            continue;
        }
        for (var dx = 0u; dx < 8u; dx = dx + 1u) {
            let col = bx * 8u + dx;
            if (col >= width) {
                continue;
            }
            let p = row * width + col;
            if (p < arrayLength(&pixels) && !retires(pixels[p])) {
                active_flag = 1u;
            }
        }
    }
    flags[block] = active_flag;
}
