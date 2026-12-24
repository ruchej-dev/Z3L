// The GPU port of the edge-avoiding à-trous filter (`crate::denoise`), run on device buffers before
// the learned pass: prepare the direct and demodulated-indirect frames from the traced pixels, guard
// fireflies with the 3x3 luminance median, compute the distance gradients, run the à-trous levels,
// and combine the blended split picture. The host implementation stays as the unit-tested reference.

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

struct Uniform {
    size: vec4<u32>,      // x width, y padded height, z band rows, w pad rows (z/w host metadata)
    params: vec4<f32>,    // x signal sigma, y variance gain, z step, w unused
    selects: vec4<u32>,   // x mode/source, y dest/final direct, z indirect final, w flags (bit0 demodulated)
}

@group(0) @binding(0) var<uniform> params: Uniform;
@group(0) @binding(1) var<storage, read> pixels: array<GpuPixel>;
@group(0) @binding(2) var<storage, read_write> work_a: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> work_b: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> work_c: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> work_d: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> gradients: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> output: array<vec4<f32>>;

const PI: f32 = 3.141592653589793;
const SIGMA_ALBEDO: f32 = 0.012;
const SIGMA_NORMAL: f32 = 32.0;
const SIGMA_GEOMETRIC_NORMAL: f32 = 8.0;
const SIGMA_ROUGHNESS: f32 = 0.05;
const SIGMA_DISTANCE: f32 = 0.02;
const DISTANCE_FLOOR: f32 = 1.0;
const SIGMA_VISIBILITY: f32 = 0.05;
const RADIANCE_FLOOR: f32 = 0.02;
const LIGHT_FLOOR: f32 = 0.001;
const TARGET_RELATIVE_ERROR: f32 = 0.02;
const MIN_SAMPLES: u32 = 32u;
const FIREFLY_RATIO: f32 = 32.0;
const FIREFLY_UNCERTAINTY: f32 = 0.5;
const FIREFLY_UNCERTAIN_RATIO: f32 = 4.0;
const FIREFLY_FLOOR: f32 = 0.02;
const FAR_AWAY: f32 = 1.0e7;
const LUMINANCE: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

fn read_work(which: u32, index: u32) -> vec4<f32> {
    if (which == 0u) { return work_a[index]; }
    if (which == 1u) { return work_b[index]; }
    if (which == 2u) { return work_c[index]; }
    return work_d[index];
}

fn write_work(which: u32, index: u32, value: vec4<f32>) {
    if (which == 0u) { work_a[index] = value; }
    else if (which == 1u) { work_b[index] = value; }
    else if (which == 2u) { work_c[index] = value; }
    else { work_d[index] = value; }
}

fn finite_channel(value: f32) -> f32 {
    return select(0.0, max(value, 0.0), value == value && abs(value) < 3.0e38);
}

fn finite_rgb(value: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(finite_channel(value.x), finite_channel(value.y), finite_channel(value.z));
}

fn luminance(value: vec3<f32>) -> f32 {
    return value.x * LUMINANCE.x + value.y * LUMINANCE.y + value.z * LUMINANCE.z;
}

fn variance_of_mean(sum: vec3<f32>, squares: vec3<f32>, count: f32) -> vec3<f32> {
    if (!(count > 1.0) || !(count < 3.0e38)) {
        return vec3<f32>(0.0);
    }
    let denominator = count * (count - 1.0);
    let r = (squares.x - sum.x * sum.x / count) / denominator;
    let g = (squares.y - sum.y * sum.y / count) / denominator;
    let b = (squares.z - sum.z * sum.z / count) / denominator;
    return vec3<f32>(max(r, 0.0), max(g, 0.0), max(b, 0.0));
}

fn index_of(x: u32, y: u32) -> u32 {
    return y * params.size.x + x;
}

fn guide_normal(value: vec3<f32>) -> vec3<f32> {
    if (value.x == value.x && value.y == value.y && value.z == value.z) {
        let length = sqrt(dot(value, value));
        if (length > 0.0 && length < 3.0e38) {
            return value / length;
        }
    }
    return vec3<f32>(0.0, 0.0, 1.0);
}

fn guide_albedo(pixel: GpuPixel, demodulated: bool) -> vec3<f32> {
    if (demodulated) {
        return vec3<f32>(0.5, 0.5, 0.5);
    }
    return pixel.albedo.xyz;
}

fn guide_distance(pixel: GpuPixel) -> f32 {
    return pixel.albedo.w;
}

fn guide_visibility(pixel: GpuPixel) -> f32 {
    let count = pixel.visibility.y;
    if (!(count > 0.0) || !(count < 3.0e38) || !(pixel.visibility.x == pixel.visibility.x)) {
        return 0.0;
    }
    return clamp(pixel.visibility.x / count, 0.0, 1.0);
}

fn cosine_stop(one: vec3<f32>, other: vec3<f32>, power: f32) -> f32 {
    let cosine = clamp(dot(one, other), 0.0, 1.0);
    return pow(cosine, power);
}

@compute @workgroup_size(8, 8, 1)
fn prepare(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let p = index_of(id.x, id.y);
    if (p >= arrayLength(&pixels)) {
        return;
    }
    let pixel = pixels[p];
    let count = pixel.sum.w;
    let divisor = select(1.0, count, count > 0.0);
    let demodulated = (params.selects.w & 1u) != 0u;
    var mean: vec3<f32>;
    var variance: vec3<f32>;
    if (demodulated) {
        let raw = pixel.indirect.xyz / divisor;
        variance = variance_of_mean(pixel.indirect.xyz, pixel.indirect_squares.xyz, count);
        var reflectance = vec3<f32>(1.0);
        if (pixel.albedo.x == pixel.albedo.x) { reflectance.x = clamp(pixel.albedo.x, 0.02, 1.0); }
        if (pixel.albedo.y == pixel.albedo.y) { reflectance.y = clamp(pixel.albedo.y, 0.02, 1.0); }
        if (pixel.albedo.z == pixel.albedo.z) { reflectance.z = clamp(pixel.albedo.z, 0.02, 1.0); }
        mean = finite_rgb(raw / reflectance);
        variance = variance / (reflectance * reflectance);
    } else {
        mean = finite_rgb(pixel.direct.xyz / divisor);
        variance = variance_of_mean(pixel.direct.xyz, pixel.direct_squares.xyz, count);
    }
    let variance_lum = max(luminance(variance), 0.0);
    write_work(params.selects.y, p, vec4<f32>(mean, variance_lum));
}

fn guide_distance_at(px: i32, py: i32) -> f32 {
    let cx = u32(clamp(px, 0, i32(params.size.x) - 1));
    let cy = u32(clamp(py, 0, i32(params.size.y) - 1));
    return guide_distance(pixels[cy * params.size.x + cx]);
}

@compute @workgroup_size(8, 8, 1)
fn gradient(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let p = index_of(id.x, id.y);
    if (p >= arrayLength(&pixels)) {
        return;
    }
    let x = i32(id.x);
    let y = i32(id.y);
    let here = guide_distance_at(x, y);
    let forward_x = guide_distance_at(x + 1, y) - here;
    let backward_x = here - guide_distance_at(x - 1, y);
    let forward_y = guide_distance_at(x, y + 1) - here;
    let backward_y = here - guide_distance_at(x, y - 1);
    let gx = select(backward_x, forward_x, abs(forward_x) <= abs(backward_x));
    let gy = select(backward_y, forward_y, abs(forward_y) <= abs(backward_y));
    gradients[p] = vec4<f32>(gx, gy, 0.0, 0.0);
}

fn relative_error(mean: vec3<f32>, variance_lum: f32) -> f32 {
    let mean_light = luminance(finite_rgb(mean));
    if (!(variance_lum == variance_lum) || !(abs(variance_lum) < 3.0e38)) {
        return 3.0e38;
    }
    if (mean_light <= LIGHT_FLOOR && variance_lum <= 0.0) {
        return 3.0e38;
    }
    let light = max(mean_light, LIGHT_FLOOR);
    return sqrt(max(variance_lum, 0.0)) / light;
}

@compute @workgroup_size(8, 8, 1)
fn firefly(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let p = index_of(id.x, id.y);
    if (p >= arrayLength(&pixels)) {
        return;
    }
    let source = params.selects.y;
    let dest = params.selects.z;
    let value = read_work(source, p);
    let width = i32(params.size.x);
    let height = i32(params.size.y);
    if (params.size.x <= 2u || params.size.y <= 2u) {
        write_work(dest, p, value);
        return;
    }
    let x = i32(id.x);
    let y = i32(id.y);
    var window: array<f32, 9>;
    var count = 0u;
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let nx = u32(clamp(x + dx, 0, width - 1));
            let ny = u32(clamp(y + dy, 0, height - 1));
            let sample_value = read_work(source, ny * params.size.x + nx);
            window[count] = luminance(finite_rgb(sample_value.xyz));
            count = count + 1u;
        }
    }
    var i = 1u;
    while (i < count) {
        let key = window[i];
        var j = i;
        loop {
            if (j == 0u) {
                break;
            }
            let previous = window[j - 1u];
            if (!(previous > key)) {
                break;
            }
            window[j] = previous;
            j = j - 1u;
        }
        window[j] = key;
        i = i + 1u;
    }
    let median = window[count / 2u];
    let brightness = luminance(finite_rgb(value.xyz));
    let uncertain = relative_error(value.xyz, value.w) > FIREFLY_UNCERTAINTY;
    let floor_value = max(median, FIREFLY_FLOOR);
    let spike = brightness > floor_value * FIREFLY_RATIO
        || (uncertain && brightness > floor_value * FIREFLY_UNCERTAIN_RATIO);
    var out_value = value;
    if (spike && brightness > 0.0) {
        let scale = median / brightness;
        out_value = vec4<f32>(value.xyz * scale, value.w);
    }
    write_work(dest, p, out_value);
}

fn edge_weight(
    centre: GpuPixel,
    other: GpuPixel,
    centre_normal: vec3<f32>,
    other_normal: vec3<f32>,
    centre_geometric: vec3<f32>,
    other_geometric: vec3<f32>,
    gradient: vec2<f32>,
    offset: vec2<i32>,
    tolerance: f32,
    demodulated: bool,
) -> f32 {
    if (centre.material.x != other.material.x) {
        return 0.0;
    }
    let centre_albedo = guide_albedo(centre, demodulated);
    let other_albedo = guide_albedo(other, demodulated);
    let difference = max(abs(centre_albedo.x - other_albedo.x), max(abs(centre_albedo.y - other_albedo.y), abs(centre_albedo.z - other_albedo.z)));
    let step = difference / SIGMA_ALBEDO;
    let albedo = 1.0 / (1.0 + step * step);
    let normal = cosine_stop(centre_normal, other_normal, SIGMA_NORMAL);
    let geometric = cosine_stop(centre_geometric, other_geometric, SIGMA_GEOMETRIC_NORMAL);
    let centre_distance = guide_distance(centre);
    let predicted = centre_distance + gradient.x * f32(offset.x) + gradient.y * f32(offset.y);
    let distance = 1.0 / (1.0 + abs(guide_distance(other) - predicted) / tolerance);
    let rough_step = abs(centre.normal.w - other.normal.w) / SIGMA_ROUGHNESS;
    let roughness = 1.0 / (1.0 + rough_step * rough_step);
    let visible_step = abs(guide_visibility(centre) - guide_visibility(other)) / SIGMA_VISIBILITY;
    let visibility = 1.0 / (1.0 + visible_step * visible_step);
    return albedo * normal * geometric * distance * roughness * visibility;
}

fn kernel_weight(tap: i32) -> f32 {
    if (tap == -2 || tap == 2) { return 1.0 / 16.0; }
    if (tap == -1 || tap == 1) { return 1.0 / 4.0; }
    return 3.0 / 8.0;
}

fn filter_at(x: u32, y: u32, source_which: u32) -> vec4<f32> {
    let width = params.size.x;
    let height = params.size.y;
    let centre_at = index_of(x, y);
    let centre = pixels[centre_at];
    let raw = read_work(source_which, centre_at);
    let raw_rgb = finite_rgb(raw.xyz);
    let centre_normal = guide_normal(centre.normal.xyz);
    let centre_geometric = guide_normal(centre.geometric.xyz);
    let gradient_value = gradients[centre_at];
    let tolerance = SIGMA_DISTANCE * max(abs(guide_distance(centre)), DISTANCE_FLOOR);
    let step = max(i32(params.params.z), 1);
    let signal_sigma = params.params.x;
    let variance_gain = params.params.y;
    let demodulated = (params.selects.w & 1u) != 0u;
    let centre_light = luminance(raw_rgb);
    let centre_var = max(raw.w, 0.0);
    var sum = vec3<f32>(0.0);
    var total = 0.0;
    for (var ty = 0; ty < 5; ty = ty + 1) {
        let offset_y = (ty - 2) * step;
        let ny = u32(clamp(i32(y) + offset_y, 0, i32(height) - 1));
        let ky = kernel_weight(ty - 2);
        for (var tx = 0; tx < 5; tx = tx + 1) {
            let offset_x = (tx - 2) * step;
            let nx = u32(clamp(i32(x) + offset_x, 0, i32(width) - 1));
            let kx = kernel_weight(tx - 2);
            let other_at = index_of(nx, ny);
            let other = pixels[other_at];
            let other_value = read_work(source_which, other_at);
            let other_rgb = finite_rgb(other_value.xyz);
            var weight = kx * ky;
            if (offset_x != 0 || offset_y != 0) {
                let other_normal = guide_normal(other.normal.xyz);
                let other_geometric = guide_normal(other.geometric.xyz);
                weight = weight * edge_weight(
                    centre,
                    other,
                    centre_normal,
                    other_normal,
                    centre_geometric,
                    other_geometric,
                    vec2<f32>(gradient_value.x, gradient_value.y),
                    vec2<i32>(offset_x, offset_y),
                    tolerance,
                    demodulated,
                );
                let other_light = luminance(other_rgb);
                let scale = max(centre_light, other_light);
                let scale_floor = max(scale, RADIANCE_FLOOR);
                let light_step = abs(other_light - centre_light) / (scale_floor * signal_sigma);
                weight = weight * (1.0 / (1.0 + light_step * light_step));
                if (variance_gain > 0.0) {
                    let other_var = max(other_value.w, 0.0);
                    let floor_value = (0.01 * scale_floor) * (0.01 * scale_floor);
                    let denominator = variance_gain * variance_gain * (centre_var + other_var) + floor_value;
                    let difference = other_light - centre_light;
                    weight = weight * (1.0 / (1.0 + difference * difference / denominator));
                }
            }
            if (weight > 0.0 && weight < 3.0e38) {
                sum = sum + other_rgb * weight;
                total = total + weight;
            }
        }
    }
    if (!(total > 0.0) || !(total < 3.0e38)) {
        return vec4<f32>(raw_rgb, raw.w);
    }
    return vec4<f32>(sum / total, raw.w);
}

@compute @workgroup_size(8, 8, 1)
fn atrous(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let p = index_of(id.x, id.y);
    if (p >= arrayLength(&pixels)) {
        return;
    }
    let value = filter_at(id.x, id.y, params.selects.y);
    write_work(params.selects.z, p, value);
}

fn blend_weight_gpu(count: u32, mean: vec3<f32>, variance: vec3<f32>) -> f32 {
    if (count < MIN_SAMPLES) {
        return 0.0;
    }
    let variance_lum = max(luminance(variance), 0.0);
    let error = relative_error(mean, variance_lum);
    if (!(error < 3.0e38)) {
        return 1.0;
    }
    if (error <= TARGET_RELATIVE_ERROR) {
        return 0.0;
    }
    let ratio = TARGET_RELATIVE_ERROR / error;
    return clamp(1.0 - ratio * ratio, 0.0, 1.0);
}

@compute @workgroup_size(8, 8, 1)
fn combine(@builtin(global_invocation_id) id: vec3<u32>) {
    // The pass must cover the whole padded slice, not only the band's own rows: the caller reads
    // the band's picture from the padded frame at its pad offset, and the learned pass's prior
    // needs the padding rows as well (Y81). Writing at the padded coordinate `index_of(id.x,id.y)`
    // keeps every row aligned with the padded frame; a local `id.y` output index shifted the band
    // by the pad and left the tail zero.
    if (id.x >= params.size.x || id.y >= params.size.y) {
        return;
    }
    let p = index_of(id.x, id.y);
    if (p >= arrayLength(&pixels)) {
        return;
    }
    let pixel = pixels[p];
    let count = u32(max(pixel.sum.w, 0.0));
    let divisor = select(1.0, pixel.sum.w, pixel.sum.w > 0.0);
    let direct_raw = finite_rgb(pixel.direct.xyz / divisor);
    let direct_var = variance_of_mean(pixel.direct.xyz, pixel.direct_squares.xyz, pixel.sum.w);
    let direct_filtered = read_work(params.selects.y, p).xyz;
    let direct_blend = blend_weight_gpu(count, direct_raw, direct_var);
    let direct_picture = direct_raw + (finite_rgb(direct_filtered) - direct_raw) * direct_blend;

    let indirect_raw_original = finite_rgb(pixel.indirect.xyz / divisor);
    let indirect_var = variance_of_mean(pixel.indirect.xyz, pixel.indirect_squares.xyz, pixel.sum.w);
    var reflectance = vec3<f32>(1.0);
    if (pixel.albedo.x == pixel.albedo.x) { reflectance.x = clamp(pixel.albedo.x, 0.02, 1.0); }
    if (pixel.albedo.y == pixel.albedo.y) { reflectance.y = clamp(pixel.albedo.y, 0.02, 1.0); }
    if (pixel.albedo.z == pixel.albedo.z) { reflectance.z = clamp(pixel.albedo.z, 0.02, 1.0); }
    let demod_raw = finite_rgb(indirect_raw_original / reflectance);
    let demod_var = indirect_var / (reflectance * reflectance);
    let indirect_filtered = read_work(params.selects.z, p).xyz;
    let indirect_blend = blend_weight_gpu(count, demod_raw, demod_var);
    let indirect_picture = (demod_raw + (finite_rgb(indirect_filtered) - demod_raw) * indirect_blend) * reflectance;
    let picture = direct_picture + indirect_picture;
    output[p] = vec4<f32>(picture, 0.0);
}
