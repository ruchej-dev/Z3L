// The viewport's screen-space ambient occlusion pass (Y80).
//
// The scene is a forward raster with one colour target and one depth buffer, so there is no
// material g-buffer to read. This pass reconstructs the world position of every pixel from the
// multisampled depth attachment, reconstructs its normal from the same depth's finite differences,
// and samples a cosine-weighted hemisphere around it. A sample is occluded when the surface the
// sample projects onto is clearly closer to the camera than the sample itself, with a range falloff
// so a distant wall does not darken a shelf across the room. The result multiplies the resolved
// colour in display space, where the viewport's shaded fragments already sit.
//
// It is a post pass, not a geometry pass: the scene's own depth and colour are read once and the
// scratch target is copied back per view region, so a split workspace pays one pass per shaded
// view and no geometry upload. The radius is a world distance (millimetres), independent of zoom.

struct AoUniform {
    inv_view_projection: mat4x4<f32>,
    view_projection: mat4x4<f32>,
    // xyz = eye, w = unused
    eye: vec4<f32>,
    // xy = region origin, zw = region size, in physical pixels
    region: vec4<f32>,
};

@group(0) @binding(0) var color_texture: texture_2d<f32>;
@group(0) @binding(1) var color_sampler: sampler;
@group(0) @binding(2) var depth_texture: texture_depth_multisampled_2d;
@group(0) @binding(3) var<uniform> ao: AoUniform;

const AO_TAPS: i32 = 16;
// The contact radius in world millimetres: one shelf joint and one cabinet corner sit within it.
const AO_RADIUS_MM: f32 = 90.0;
const AO_STRENGTH: f32 = 0.78;
const GOLDEN_ANGLE: f32 = 2.39996323;
const PI: f32 = 3.141592653589793;

fn region_min() -> vec2<i32> {
    return vec2<i32>(i32(round(ao.region.x)), i32(round(ao.region.y)));
}

fn region_max() -> vec2<i32> {
    let size = vec2<i32>(i32(round(max(ao.region.z, 1.0))), i32(round(max(ao.region.w, 1.0))));
    return region_min() + size - vec2<i32>(1);
}

fn world_of(coord: vec2<i32>, depth: f32) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(color_texture));
    let uv = (vec2<f32>(coord) + 0.5) / size;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let clip = ao.inv_view_projection * vec4<f32>(ndc, depth, 1.0);
    if (abs(clip.w) < 1.0e-6) {
        return vec3<f32>(0.0);
    }
    return clip.xyz / clip.w;
}

fn safe_normalize(value: vec3<f32>) -> vec3<f32> {
    let length = sqrt(dot(value, value));
    return select(vec3<f32>(0.0), value / length, length > 1.0e-9);
}

// The surface normal from the depth buffer's finite differences. The nearer of each opposite
// neighbour pair wins, so a silhouette jump on one side does not tilt the normal; when both sides
// jump past the contact radius the pixel is an isolated sliver and returns zero (the pass leaves it
// unoccluded rather than painting a dark outline along every silhouette).
fn surface_normal(coord: vec2<i32>, center: vec3<f32>) -> vec3<f32> {
    let lo = region_min();
    let hi = region_max();
    let left_coord = clamp(coord - vec2<i32>(1, 0), lo, hi);
    let right_coord = clamp(coord + vec2<i32>(1, 0), lo, hi);
    let up_coord = clamp(coord - vec2<i32>(0, 1), lo, hi);
    let down_coord = clamp(coord + vec2<i32>(0, 1), lo, hi);
    let p_left = world_of(left_coord, textureLoad(depth_texture, left_coord, 0));
    let p_right = world_of(right_coord, textureLoad(depth_texture, right_coord, 0));
    let p_up = world_of(up_coord, textureLoad(depth_texture, up_coord, 0));
    let p_down = world_of(down_coord, textureLoad(depth_texture, down_coord, 0));
    let left = center - p_left;
    let right = p_right - center;
    let up = center - p_up;
    let down = p_down - center;
    let limit = AO_RADIUS_MM * 4.0;
    if (min(dot(left, left), dot(right, right)) > limit * limit) {
        return vec3<f32>(0.0);
    }
    if (min(dot(up, up), dot(down, down)) > limit * limit) {
        return vec3<f32>(0.0);
    }
    let dx = select(right, left, dot(left, left) < dot(right, right));
    let dy = select(down, up, dot(up, up) < dot(down, down));
    let normal = safe_normalize(cross(dx, dy));
    return select(-normal, normal, dot(normal, ao.eye.xyz - center) >= 0.0);
}

// Interleaved gradient noise turns the 16-tap pattern per pixel so a flat board's penumbra reads as
// a smooth contact gradient rather than one visible stencil.
fn pixel_rotation(coord: vec2<i32>) -> f32 {
    let p = vec2<f32>(coord);
    let noise = fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
    return noise * 6.2831853;
}

@vertex
fn vs_ao(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_ao(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(color_texture));
    let lo = region_min();
    let hi = region_max();
    let coord = clamp(vec2<i32>(floor(position.xy)), lo, hi);
    let uv = (vec2<f32>(coord) + 0.5) / size;
    let color = textureSampleLevel(color_texture, color_sampler, uv, 0.0);
    let center_depth = textureLoad(depth_texture, coord, 0);
    if (center_depth >= 1.0) {
        return color;
    }
    let center = world_of(coord, center_depth);
    let normal = surface_normal(coord, center);
    if (dot(normal, normal) < 0.5) {
        return color;
    }
    let helper = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(normal.y) > 0.9);
    let tangent = safe_normalize(cross(helper, normal));
    let bitangent = cross(normal, tangent);
    let rotation = pixel_rotation(coord);
    var occlusion = 0.0;
    for (var tap = 0; tap < AO_TAPS; tap = tap + 1) {
        let fi = f32(tap);
        let slice = (fi + 0.5) / f32(AO_TAPS);
        let z = sqrt(slice);
        let radial = sqrt(max(1.0 - z * z, 0.0));
        let angle = fi * GOLDEN_ANGLE + rotation;
        let local = vec3<f32>(cos(angle) * radial, sin(angle) * radial, z);
        let direction = tangent * local.x + bitangent * local.y + normal * local.z;
        let distance = AO_RADIUS_MM * mix(0.2, 1.0, slice);
        let sample = center + direction * distance;
        let clip = ao.view_projection * vec4<f32>(sample, 1.0);
        if (clip.w <= 1.0e-6) {
            continue;
        }
        let ndc = clip.xyz / clip.w;
        let sample_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        let sample_pixel = vec2<i32>(floor(sample_uv * size));
        if (sample_pixel.x < lo.x || sample_pixel.x > hi.x || sample_pixel.y < lo.y || sample_pixel.y > hi.y) {
            continue;
        }
        let occluder_depth = textureLoad(depth_texture, sample_pixel, 0);
        if (occluder_depth >= 1.0) {
            continue;
        }
        let occluder = world_of(sample_pixel, occluder_depth);
        let sample_distance = length(sample - ao.eye.xyz);
        let occluder_distance = length(occluder - ao.eye.xyz);
        let reach = length(occluder - center);
        let near = smoothstep(0.0, 1.0, AO_RADIUS_MM / max(reach, AO_RADIUS_MM));
        if (occluder_distance + AO_RADIUS_MM * 0.02 < sample_distance) {
            occlusion = occlusion + near;
        }
    }
    let factor = clamp(1.0 - AO_STRENGTH * (occlusion / f32(AO_TAPS)), 0.0, 1.0);
    return vec4<f32>(color.rgb * factor, color.a);
}
