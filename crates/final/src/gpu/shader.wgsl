// The final render's integrator: a path tracer with four lobes, next-event estimation and a
// stratified sampler.
//
// This file is the transcription of the Rust beside it and nothing more: `sampler.rs` owns the
// sequence, `bsdf.rs` owns the lobes and `light.rs` the alias table, and every expression here is the
// one those modules write and test. A change to one without the other is a picture that is wrong in a
// way no test can name, so the rule is the reverse of the usual one: the maths is decided and tested
// on the CPU, and this is where it is retyped for the device. The two tables — Sobol's direction
// numbers and the conductors' energy completion — are uploaded from the same Rust values for the same
// reason, so no number is copied by hand.
//
// The estimator is a path integral:
//
//     L(x, wo) = sum over bounces of  throughput * (direct light + BSDF sample)
//
// where a diffuse surface's direct light is `albedo / PI * E * cos` and every other lobe is evaluated
// by `bsdf_eval`. A point light is chosen by emitted power through the alias table and divided by the
// share it was given; the key light is a sun and is traced at every vertex, because a picture without
// its main shadow is not the picture a person framed. The environment is what a ray sees when it
// leaves the scene — a uniform radiance, not the viewport's background colour — and it is what makes a
// shadow a value instead of a hole.
//
// The one clamp is the sample ceiling: a path that walks into a bright light through a pane can
// carry an arbitrarily large number, and an `f32` accumulator shared by four thousand samples has no
// room for it. Its bias is measured against an unclamped reference rather than chosen by feel
// (`plan/notes/Y2.md`).
//
// Russian roulette past `RR_DEPTH` keeps the tail of a path honest: a path is continued with the
// probability of the throughput it still carries, and divided by that probability, so a long path
// costs its own share of the samples and nothing more.
//
// Refuses: nothing. Every draw is checked before use and a direction that comes out of the surface, a
// zero pdf or a draw below the surface ends the path with the radiance it has, never with a NaN.

const PI: f32 = 3.141592653589793;
const MAX_STACK: u32 = 64u;
// How far a ray must travel before it may hit anything: the camera's near plane, in millimetres.
const T_MIN: f32 = 0.05;
// How far a ray may travel before it hits nothing, which is also the distance a background pixel's
// guide reports (`crate::denoise::FAR_AWAY`).
const FAR_AWAY: f32 = 1.0e7;
// How far off a surface a secondary ray starts, so it does not meet the face it left. The floor is
// 0.1 mm, `SURFACE_BIAS_SCALE` times the incoming ray's distance grows it with the precision lost
// over that travel, and `SURFACE_BIAS_MAX` keeps it below a thirty-second of a 16 mm panel (Y38).
const SURFACE_BIAS: f32 = 0.1;
const SURFACE_BIAS_SCALE: f32 = 1.0e-6;
const SURFACE_BIAS_MAX: f32 = 0.5;
const TILE: u32 = 8u;
// The most one sample may contribute, which is where an `f32` accumulator is stopped before it overflows.
const MAX_SAMPLE_RADIANCE: f32 = 1.0e6;
// How deep a path may go before it is only kept by its own throughput.
const RR_DEPTH: u32 = 3u;
// The hard stop: a pane between two mirrors is a path that never ends.
const MAX_BOUNCE_LIMIT: u32 = 2048u;
// The dimensions the Sobol generator carries, which is `sampler::DIMENSIONS`.
const DIMENSIONS: u32 = 32u;
// The energy table's resolution, which is `bsdf::ENERGY_STEPS`.
const ENERGY_STEPS: u32 = 16u;
// The static tables buffer (Y27): the energy table's words first, then the Sobol directions.
const ENERGY_BASE: u32 = 0u;
const SOBOL_BASE: u32 = 1088u;
// One anisotropy layer of the energy table: sixteen rows of sixteen cells and sixteen averages.
const ENERGY_LAYER_STRIDE: u32 = 272u;
const ENERGY_ANISOTROPY_LAST: u32 = 3u;
// The largest per-channel index offset glass dispersion carries (Y34).
const MAX_DISPERSION: f32 = 0.5;
// The most light-mix channels one sample carries: the world plus eight scene lights (Y27).
const MIX_CHANNELS: u32 = 33u;
// The dynamic light table strides in `scene_data` (Y99): 32 words per point or area light, 16 per
// additional sun, and four words per alias column (probability, alias, share, padding).
const POINT_LIGHT_WORDS: u32 = 32u;
const AREA_LIGHT_WORDS: u32 = 32u;
const SUN_LIGHT_WORDS: u32 = 16u;
const ALIAS_ENTRY_WORDS: u32 = 4u;
// The smallest roughness the lobes are evaluated at, which is `bsdf::MIN_ROUGHNESS`.
const MIN_ROUGHNESS: f32 = 1.0e-3;
// The light index that means "no point light", which the alias table never produces.
const NO_LIGHT: u32 = 4294967295u;
// The exposure that turns a lamp's watts into the key light's own units, the value
// `scene::LIGHT_EXPOSURE` carries. The world is millimetres and watts are defined in metres, so both
// the point lights and the rectangular faces multiply their physical radiance by this one number:
// 1000 W at one metre is about half a key light of intensity one, in the viewport and here alike.
const LIGHT_EXPOSURE: f32 = 0.006;
// The volume's noise octaves, penumbra spread and longest integration distance, `volume.rs`
// (Y72, Y76, Y77): one jittered, stratified camera-ray step per sample with pdf compensation.
const VOLUME_OCTAVES: u32 = 3u;
const VOLUME_PENUMBRA: f32 = 0.04;
const MAX_VOLUME_DISTANCE: f32 = 100000.0;

struct Face {
    // The vertex positions; each `w` carries one component of the world grain axis (Y34).
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    // The shading normal at each corner, in world space: a smooth primitive interpolates them across
    // the face so a ball is not drawn as a low-polygon solid; zero means the mesh had none and the
    // face's own geometric normal is used (U165). `w` carries the normal map's U at that corner (U205).
    normal_a: vec4<f32>,
    normal_b: vec4<f32>,
    normal_c: vec4<f32>,
    // rgb: linear albedo; w: the coat's weight, the share of the surface its layer covers.
    colour: vec4<f32>,
    // x: roughness, y: metallic, z: the index of refraction, w: transmission.
    finish: vec4<f32>,
    // rgb: Beer-Lambert extinction per millimetre; w: the coat's GGX alpha.
    tint: vec4<f32>,
    // The decor's coordinate at the first two corners: xy the first, zw the second.
    uv_a: vec4<f32>,
    // The third corner's coordinate in xy; z: the coat's index of refraction.
    uv_b: vec4<f32>,
    // x: the picture's index plus one, or zero for a surface with no decor; y: the normal map's;
    // z: the procedural roughness pattern code, zero for none; w: the generated emboss map's index
    // plus one, or zero for none (Y19).
    decor: vec4<u32>,
    // rgb: emission colour; w: emission strength.
    emission: vec4<f32>,
    // x: sheen weight, y: sheen roughness, z: bump strength, w: unused.
    sheen: vec4<f32>,
    // rgb: sheen tint; w: the roughness noise cell size in millimetres.
    sheen_tint: vec4<f32>,
    // rgb: coat tint; w: the roughness noise strength.
    coat_tint: vec4<f32>,
    // x: the emission directionality 0..=1; y and z: the near fade's start and end in millimetres;
    // w: one when the face emits from both sides (Y18).
    light: vec4<f32>,
    // x: the emission mask picture's index plus one, or zero; y: the emitter slot plus one, or zero;
    // z and w: the normal map's V at the first and second corners, as bit-cast floats (U205).
    emitter: vec4<u32>,
    // The generated emboss map's coordinate at the first two corners: xy the first, zw the second.
    emboss_uv_a: vec4<f32>,
    // The third corner's emboss coordinate in xy; z: the third corner's normal-map V (U205);
    // w: the coat's GGX anisotropy (Y34).
    emboss_uv_b: vec4<f32>,
    // x: subsurface weight, y: subsurface radius in millimetres, z: base GGX anisotropy,
    // w: glass dispersion (Y34).
    optics: vec4<f32>,
    // x: one when a primary camera ray passes through the face instead of shading it (U211); yzw unused.
    flags: vec4<u32>,
};

// One picture: where its texels start in `decor_texels`, and how many wide and high it is.
struct Decor {
    // x: the first texel, y: the width, z: the height.
    info: vec4<u32>,
};

struct Node {
    min: vec4<f32>,
    max: vec4<f32>,
    // x: a leaf's first face or an interior node's left child; y: a leaf's face count.
    info: vec4<u32>,
};

// One pixel of a strip: its samples' sums and what its primary ray met.
//
// It is one buffer because a compute shader has eight storage bindings in a stage and the frame takes
// six, and because one sample writes all four vectors anyway. The sums and the guide die with the
// strip: the host reads them once, averages them, filters them, and keeps only the picture.
struct Pixel {
    // xyz: the sum of the samples' radiance; w: how many samples there are.
    sum: vec4<f32>,
    // xyz: the sum of the squares of those samples, which is the variance's numerator.
    squares: vec4<f32>,
    // xyz: the linear albedo of the face the ray met, or the studio where it met nothing;
    // w: how far the ray travelled in millimetres, or FAR_AWAY.
    albedo: vec4<f32>,
    // xyz: the shading normal that faced the ray, or the ray's own direction where it met nothing;
    // w: the surface's roughness after decor and noise (Y41).
    normal: vec4<f32>,
    // xyz: the sum of the direct light of each sample; w: how many samples (Y21).
    direct: vec4<f32>,
    // xyz: the sum of the squares of the direct light; w: unused.
    direct_squares: vec4<f32>,
    // xyz: the sum of the diffuse indirect light of each sample; w: how many samples (Y21).
    indirect: vec4<f32>,
    // xyz: the sum of the squares of the diffuse indirect light; w: unused.
    indirect_squares: vec4<f32>,
    // x: the sum of the primary-vertex shadow visibility; y: how many shadow rays were averaged;
    // z and w unused (Y40).
    visibility: vec4<f32>,
    // xyz: the geometric normal of the face the ray met; w: unused (Y41).
    geometric: vec4<f32>,
    // x: a stable id of the face's material; yzw: unused (Y41).
    material: vec4<u32>,
};

struct Uniform {
    eye: vec4<f32>,
    right: vec4<f32>,
    up: vec4<f32>,
    forward: vec4<f32>,
    // x: the tangent of half the vertical field of view, or half the orthographic height;
    // y: the aspect ratio; z and w: the image's width and height.
    view: vec4<f32>,
    // x: the face count; y: the node count; z: the sample index; w: the point-light count.
    counts: vec4<u32>,
    // x: the first image row of this strip; y: its row count; z: one when early retirement is
    // enabled and zero when every pixel takes every sample (Y39); w: one when the frame uses the
    // two-level instance layout (Y48).
    strip: vec4<u32>,
    // xy: the tile's first column and band-local row; zw: its width and height inside the band
    // (Y65). Every tile is a bounded submit of the sample; the coordinates below stay the band's
    // and the full frame's, so splitting a sample changes no seed and no pixel.
    tile: vec4<u32>,
    // x: the fewest samples a pixel takes before it may retire; y: the relative error a finished image
    // is held to; z: the dimmest light a relative error is measured against; w: the wider standard-
    // error bar a retired pixel must fall under (`crate::denoise::MIN_SAMPLES`, `TARGET_RELATIVE_ERROR`,
    // `LIGHT_FLOOR` and `RETIRE_ERROR_BAR`).
    denoise: vec4<f32>,
    // xyz: the key light's irradiance; w: one when it exists.
    key: vec4<f32>,
    // xyz: unit direction towards the key; w: the sun's angular diameter in radians (0 = delta, Y98).
    key_direction: vec4<f32>,
    // The dynamic light tables in `scene_data` (Y99): x the point entries' first word, y the point
    // alias table's first word, z the rectangular entries' first word, w its alias table's first word.
    light_tables: vec4<u32>,
    // Additional authored suns (Y99): x the first word, y the count, z and w unused.
    sun_table: vec4<u32>,
    // x: how many rectangular lights the frame carries; y and z: instance base/count; w unused.
    area_count: vec4<u32>,
    // The key light's per-lobe factors (Y99): x diffuse, y specular, z volume, w unused.
    key_factors: vec4<f32>,
    // The key light's flags (Y99): x cast_shadow, rest unused.
    key_flags: vec4<u32>,
    // The mix channel of each compacted point light, four channels to a vector (Y99).
    point_mix: array<vec4<u32>, 8>,
    // The mix channel of each compacted rectangular light (Y99).
    area_mix: array<vec4<u32>, 8>,
    // The mix channel of each additional sun (Y99).
    sun_mix: array<vec4<u32>, 8>,
    // xyz: the uniform environment's radiance.
    environment: vec4<f32>,
    // x: the lens radius in millimetres; y: the distance it focuses at; z: one when this view has a
    // lens at all, which an orthographic view never does (Y5).
    lens: vec4<f32>,
    // xy: the cropped window's top-left corner in the full frame; zw: its width and height.
    window: vec4<f32>,
    // xy: the full frame's width and height in pixels; z: most bounces one path takes; w: radiance
    // ceiling of one sample.
    frame: vec4<f32>,
    // x: one when any compacted rectangular light has a portal, the rest unused.
    portal_mask: vec4<u32>,
    // x: the word the decor entries start at, y: how many entries there are, z and w: unused (Y26).
    decor_base: vec4<u32>,
    // xyz: the photon grid's minimum corner and w: one cell's side, in millimetres (Y26).
    photon_grid: vec4<f32>,
    // x, y, z: the grid's cells on each axis; w: one when the photon map is active.
    photon_cells: vec4<u32>,
    // xyz: the fixed-point scale of each flux channel; w: the inverse cell area, 1/h².
    photon_scale: vec4<f32>,
    // xyz: the share of a photon draw each emitter class takes; w: the key plane's area.
    photon_weights: vec4<f32>,
    // xyz: the centre of the key light's emission plane.
    photon_key_origin: vec4<f32>,
    // xyz: the half-edge of that plane along its first axis.
    photon_key_u: vec4<f32>,
    // xyz: the half-edge of that plane along its second axis.
    photon_key_v: vec4<f32>,
    // x: how many photons the pass emits, the rest unused.
    photon_control: vec4<u32>,
    // x: the emitting faces' class share of a photon draw, y: the HDR environment's (Y33).
    photon_classes: vec4<f32>,
    // xyz: the centre of the emission sphere around the bounds, w: its radius (Y33).
    photon_bounds: vec4<f32>,
    // x: the compact hash table's bucket count (a power of two), y, z, w unused (Y33).
    photon_hash: vec4<u32>,
    // The HDRI environment map (Y32): x rotation radians, y intensity, z one when active.
    environment_map: vec4<f32>,
    // x first texel word in decor_data, y width, z height, w alias table's first word.
    environment_map_info: vec4<u32>,
    // x texel count, y words per alias column, z and w unused.
    environment_alias: vec4<u32>,
    // xyz the sky's zenith radiance, w one when a physical sky is active.
    sky_zenith: vec4<f32>,
    // xyz the unit direction towards the sky's sun.
    sky_sun: vec4<f32>,
    // xyz the sky sun's direct irradiance on a facing surface.
    sky_sun_irradiance: vec4<f32>,
    // Light mix (Y27): x channel count (zero when off), y the key light's channel (zero folds
    // it into the world channel), z and w unused.
    mix: vec4<u32>,
    // Reservoir (Y29): x the vec4 index in `light_mix` where this band's records start, y one when
    // active, z fresh candidate draws per vertex, w vertex slots.
    reservoir: vec4<u32>,
    // x the point lights' class share of a draw, y the rectangles', z and w unused.
    reservoir_share: vec4<f32>,
    // Spectral transport (Y35): x one when the path samples a wavelength, the rest unused.
    spectral: vec4<u32>,
    // Volume (Y72): x one when enabled, y extinction 1/m, z brightness, w anisotropy.
    volume: vec4<f32>,
    // Volume colour (Y72): xyz linear RGB scattering albedo, w unused.
    volume_color: vec4<f32>,
    // Volume shape (Y76): x noise scale in metres, y band depth, z falloff in metres, w unused.
    volume_shape: vec4<f32>,
    // Scene flags (Y77): x one when any face may be a transmissive pane, so shadow rays keep the
    // pane interface loop; zero lets the any-hit traversal treat every face as opaque and skip
    // material and normal evaluation. y, z, w unused.
    scene_flags: vec4<u32>,
    // The hardware ray-tracing scene tables (Y85): x the template table's first word, y the template
    // count, z the instance-key table's first word, w the instance count, all in one storage buffer.
    // Zero for the software variant and for a scene with no acceleration structures.
    rt: vec4<u32>,
    // The path budget (Y88): x diffuse bounce limit, y glossy bounce limit, z transmission bounce
    // limit, w indirect radiance ceiling in linear units.
    budget: vec4<f32>,
    // The emitting-face bundle's bounding sphere (Y90): xyz the centre, w the radius.
    emitter_bundle: vec4<f32>,
    // The unified light selector's scalar energies (Y90): x the emitting faces' total flux,
    // y the environment map's approximate irradiance, z and w unused.
    light_weights: vec4<f32>,
};

@group(0) @binding(0) var<uniform> camera: Uniform;
@group(0) @binding(1) var<storage, read> faces: array<Face>;
@group(0) @binding(2) var<storage, read> nodes: array<Node>;
// The static tables (Y27), shared-geometry instances (Y48) and decor pictures (Y26) in one
// material buffer: the energy table's words first, then Sobol's direction numbers, then the
// instance records, then the decor texels and entries. Binding 3 serves both arrays because the
// eight storage bindings per compute stage leave no ninth slot.
@group(0) @binding(3) var<storage, read> material_data: array<u32>;
// The render's environment map, IES tables and portal meshes (Y67): light-side tables only, so a
// material edit and a light edit re-upload different buffers.
@group(0) @binding(4) var<storage, read> scene_data: array<u32>;
// The world-space photon grid: four words per cell — fixed-point flux in rgb and a count (Y26).
@group(0) @binding(6) var<storage, read_write> photon_grid: array<atomic<u32>>;
// The emitting faces and the alias table that samples one of them by emitted power (Y18): slot zero
// is the count, and each slot after it is [face index, probability bits, the slot it aliases to,
// share bits].
@group(0) @binding(7) var<storage, read> emitters: array<vec4<u32>>;
// Shared-geometry instances (Y48): the local axes of a template frame in world, its origin and its
// template root / emitter base. Ordinary expanded frames bind one zeroed instance and never read it.
struct Instance {
    fwd_x: vec4<f32>,
    fwd_y: vec4<f32>,
    fwd_z: vec4<f32>,
    translation: vec4<f32>,
    info: vec4<u32>,
};
// One strip's pixels: their sums, their second moment and their guide, in one buffer.
@group(1) @binding(0) var<storage, read_write> pixels: array<Pixel>;
// Light mix (Y27): per pixel, `camera.mix.x` consecutive vec4 sums — the world channel first,
// then each named scene light's channel in frame order.
@group(1) @binding(1) var<storage, read_write> light_mix: array<vec4<f32>>;

struct Ray {
    origin: vec3<f32>,
    direction: vec3<f32>,
    inverse: vec3<f32>,
};

// The nearest hit, the shading normal facing the ray and the face's own geometric normal on the
// same side; `t` is negative when nothing was met.
struct Hit {
    t: f32,
    normal: vec3<f32>,
    geometric: vec3<f32>,
    face: u32,
    instance: u32,
};

// One traversal stack slot: a node index and the entry distance its parent's slab test gave it, so
// a pop compares the stored entry with the current best instead of testing the same box twice (Y77).
struct StackItem {
    index: u32,
    entry: f32,
};

// What a surface is made of, in the shading frame.
struct Material {
    albedo: vec3<f32>,
    roughness: f32,
    metallic: f32,
    ior: f32,
    transmission: f32,
    absorption: vec3<f32>,
    // The opaque dielectric's specular level and the sheen layer.
    specular: f32,
    sheen: f32,
    sheen_roughness: f32,
    sheen_tint: vec3<f32>,
    bump: f32,
    // The normal map's picture index plus one, or zero, and its strength.
    normal_map: u32,
    normal_strength: f32,
    // The procedural roughness pattern code, its strength and its cell size in millimetres.
    roughness_pattern: u32,
    roughness_strength: f32,
    roughness_scale: f32,
    // The clear layer over the base (ADR 0243): its coverage, its GGX alpha, its own index and tint.
    coat_weight: f32,
    coat_alpha: f32,
    coat_ior: f32,
    coat_tint: vec3<f32>,
    // The finish channels of Y34: bounded-diffusion subsurface scattering, GGX anisotropy along
    // the grain axis and per-channel glass dispersion.
    subsurface: f32,
    subsurface_radius: f32,
    anisotropy: f32,
    dispersion: f32,
    coat_anisotropy: f32,
    // The anisotropy axis in the shading frame's XY plane, local +X by default.
    axis: vec2<f32>,
    // The dispersion channel this path carries (0..=2), or 3 when none was chosen yet (Y34).
    channel: u32,
};

// The probability each lobe of one scattering event is drawn with, which adds up to one.
struct Probabilities {
    diffuse: f32,
    subsurface: f32,
    specular: f32,
    completion: f32,
    dielectric: f32,
    sheen: f32,
    coat: f32,
    transmitted: f32,
};

struct Scatter {
    valid: bool,
    // The outgoing direction in the shading frame; below the surface when the ray crossed it.
    direction: vec3<f32>,
    // `f |cos| / pdf`, which the integrator multiplies the throughput by.
    weight: vec3<f32>,
    pdf: f32,
    transmitted: bool,
    // The lobe this scatter belongs to (Y88): 0 diffuse, 1 glossy, 2 transmission.
    lobe: u32,
    // The dispersion channel this path carries (0..=2), or 3 when none was chosen (Y34).
    channel: u32,
};

// The shading frame of one hit: the normal and two tangents, so a local direction becomes a world one.
struct Frame {
    normal: vec3<f32>,
    tangent: vec3<f32>,
    bitangent: vec3<f32>,
};

fn safe_normalize(value: vec3<f32>) -> vec3<f32> {
    let length = sqrt(dot(value, value));
    return select(vec3<f32>(0.0), value / length, length > 1.0e-9);
}

// ---------------------------------------------------------------------------------------------------
// The sampler: `sampler.rs`, word for word.
// ---------------------------------------------------------------------------------------------------

// Wang's hash, so one sample's noise is a property of the pixel and the sample index alone.
fn hash(value: u32) -> u32 {
    var x = value;
    x = (x ^ 61u) ^ (x >> 16u);
    x = x * 9u;
    x = x ^ (x >> 4u);
    x = x * 0x27d4eb2du;
    x = x ^ (x >> 15u);
    return x;
}

fn permute(x: u32, seed: u32) -> u32 {
    var value = x + seed;
    value = value ^ (value * 0x6c50b47cu);
    value = value ^ (value * 0xb82f1e52u);
    value = value ^ (value * 0xc7afe638u);
    value = value ^ (value * 0x8d22f6e6u);
    return value;
}

// Owen's scramble of one direction-number word: the most significant bit is the coarsest stratum, so
// the permutation is applied to the bit-reversed word and the result is read back the same way.
fn scramble(x: u32, seed: u32) -> u32 {
    return reverseBits(permute(reverseBits(x), seed));
}

fn direction(dimension: u32, bit: u32) -> u32 {
    return material_data[SOBOL_BASE + (dimension % DIMENSIONS) * 32u + bit];
}

// The direction-number word of one dimension at one index, read along the index's Gray code.
fn word(dimension: u32, index: u32) -> u32 {
    let gray = index ^ (index >> 1u);
    var bits = 0u;
    var k = 0u;
    loop {
        if (k >= 32u) {
            break;
        }
        if ((gray >> k) & 1u) == 1u {
            bits = bits ^ direction(dimension, k);
        }
        k = k + 1u;
    }
    return bits;
}

fn fraction(bits: u32) -> f32 {
    return f32(bits >> 8u) * (1.0 / 16777216.0);
}

fn sample_1d(dimension: u32, index: u32, seed: u32) -> f32 {
    return fraction(scramble(word(dimension, index), seed ^ hash(dimension)));
}

fn sample_pair(pair: u32, index: u32, seed: u32) -> vec2<f32> {
    let first = (pair % (DIMENSIONS / 2u)) * 2u;
    return vec2<f32>(sample_1d(first, index, seed), sample_1d(first + 1u, index, seed));
}

// ---------------------------------------------------------------------------------------------------
// Traversal: `ray.rs` and `bvh.rs`.
// ---------------------------------------------------------------------------------------------------

fn make_ray(origin: vec3<f32>, direction: vec3<f32>) -> Ray {
    let unit = safe_normalize(direction);
    var ray: Ray;
    ray.origin = origin;
    ray.direction = unit;
    ray.inverse = vec3<f32>(1.0) / unit;
    return ray;
}

// Where a secondary ray leaves a surface hit at `hit_distance`: along the face's geometric normal
// on the side the incoming ray met (the side the new ray leaves from), never the shading normal a
// bump or normal map bent across the face. The floor is `SURFACE_BIAS`, the scale one fraction of
// the incoming hit distance and the ceiling `SURFACE_BIAS_MAX` (Y38).
fn surface_offset(geometric: vec3<f32>, hit_distance: f32) -> vec3<f32> {
    let distance = clamp(hit_distance * SURFACE_BIAS_SCALE, SURFACE_BIAS, SURFACE_BIAS_MAX);
    return geometric * distance;
}

// How far the ray still has to travel to reach a point `distance` from the surface it left, now
// that its origin moved by `offset` (exact to the point, and never a negative reach).
fn surface_reach(distance: f32, offset: vec3<f32>, direction: vec3<f32>) -> f32 {
    return max(distance - dot(offset, direction), T_MIN);
}

fn bounds_entry(ray: Ray, low: vec3<f32>, high: vec3<f32>, t_max: f32) -> f32 {
    var entry = T_MIN;
    var exit = t_max;
    for (var axis = 0u; axis < 3u; axis = axis + 1u) {
        if (ray.direction[axis] == 0.0) {
            if (ray.origin[axis] < low[axis] || ray.origin[axis] > high[axis]) {
                return -1.0;
            }
            continue;
        }
        let inverse = ray.inverse[axis];
        let near = (low[axis] - ray.origin[axis]) * inverse;
        let far = (high[axis] - ray.origin[axis]) * inverse;
        entry = max(entry, min(near, far));
        exit = min(exit, max(near, far));
        if (exit < entry) {
            return -1.0;
        }
    }
    return entry;
}

fn intersect_face(ray: Ray, face: Face, t_max: f32) -> Hit {
    var miss: Hit;
    miss.t = -1.0;
    miss.normal = vec3<f32>(0.0);
    miss.geometric = vec3<f32>(0.0);
    miss.face = 0u;
    miss.instance = 0u;
    let v0 = face.a.xyz;
    let edge1 = face.b.xyz - v0;
    let edge2 = face.c.xyz - v0;
    let pvec = cross(ray.direction, edge2);
    let determinant = dot(edge1, pvec);
    if (abs(determinant) <= 1.0e-9) {
        return miss;
    }
    let inverse = 1.0 / determinant;
    let tvec = ray.origin - v0;
    let u = dot(tvec, pvec) * inverse;
    if (u < 0.0 || u > 1.0) {
        return miss;
    }
    let qvec = cross(tvec, edge1);
    let v = dot(ray.direction, qvec) * inverse;
    if (v < 0.0 || u + v > 1.0) {
        return miss;
    }
    let t = dot(edge2, qvec) * inverse;
    if (t <= T_MIN || t >= t_max) {
        return miss;
    }
    var normal = safe_normalize(cross(edge1, edge2));
    var geometric = normal;
    let shade = face.normal_a.xyz * (1.0 - u - v) + face.normal_b.xyz * u + face.normal_c.xyz * v;
    if (dot(shade, shade) > 1.0e-12) {
        normal = safe_normalize(shade);
    }
    if (dot(normal, ray.direction) > 0.0) {
        normal = -normal;
    }
    if (dot(geometric, ray.direction) > 0.0) {
        geometric = -geometric;
    }
    var hit: Hit;
    hit.t = t;
    hit.normal = normal;
    hit.geometric = geometric;
    hit.face = 0u;
    hit.instance = 0u;
    return hit;
}

// The same triangle test with no hit record, normal or material work: the any-hit shadow traverser
// only needs to know whether the segment meets a face before `t_max` (Y77).
fn intersects_face(ray: Ray, face: Face, t_max: f32) -> bool {
    let v0 = face.a.xyz;
    let edge1 = face.b.xyz - v0;
    let edge2 = face.c.xyz - v0;
    let pvec = cross(ray.direction, edge2);
    let determinant = dot(edge1, pvec);
    if (abs(determinant) <= 1.0e-9) {
        return false;
    }
    let inverse = 1.0 / determinant;
    let tvec = ray.origin - v0;
    let u = dot(tvec, pvec) * inverse;
    if (u < 0.0 || u > 1.0) {
        return false;
    }
    let qvec = cross(tvec, edge1);
    let v = dot(ray.direction, qvec) * inverse;
    if (v < 0.0 || u + v > 1.0) {
        return false;
    }
    let t = dot(edge2, qvec) * inverse;
    return t > T_MIN && t < t_max;
}

// The shared-geometry instance helpers: a rigid transform maps template points and directions to
// world, and its inverse is the three dot products because the axes are orthonormal (Y48). The
// instance records live at the end of `tables` (binding 3), because a compute stage already spends
// all eight storage bindings on the frame's faces, nodes, tables, decors, photon grid, emitters,
// accumulator and light mix.
fn instance_word_f32(index: u32) -> f32 {
    return bitcast<f32>(material_data[index]);
}

fn instance_at(index: u32) -> Instance {
    let base = camera.area_count.y + index * 20u;
    var inst: Instance;
    inst.fwd_x = vec4<f32>(
        instance_word_f32(base),
        instance_word_f32(base + 1u),
        instance_word_f32(base + 2u),
        instance_word_f32(base + 3u),
    );
    inst.fwd_y = vec4<f32>(
        instance_word_f32(base + 4u),
        instance_word_f32(base + 5u),
        instance_word_f32(base + 6u),
        instance_word_f32(base + 7u),
    );
    inst.fwd_z = vec4<f32>(
        instance_word_f32(base + 8u),
        instance_word_f32(base + 9u),
        instance_word_f32(base + 10u),
        instance_word_f32(base + 11u),
    );
    inst.translation = vec4<f32>(
        instance_word_f32(base + 12u),
        instance_word_f32(base + 13u),
        instance_word_f32(base + 14u),
        instance_word_f32(base + 15u),
    );
    inst.info = vec4<u32>(
        material_data[base + 16u],
        material_data[base + 17u],
        material_data[base + 18u],
        material_data[base + 19u],
    );
    return inst;
}

fn instance_point(inst: Instance, local: vec3<f32>) -> vec3<f32> {
    return inst.fwd_x.xyz * local.x + inst.fwd_y.xyz * local.y + inst.fwd_z.xyz * local.z + inst.translation.xyz;
}

fn instance_direction(inst: Instance, local: vec3<f32>) -> vec3<f32> {
    return inst.fwd_x.xyz * local.x + inst.fwd_y.xyz * local.y + inst.fwd_z.xyz * local.z;
}

fn instance_local_point(inst: Instance, world: vec3<f32>) -> vec3<f32> {
    let relative = world - inst.translation.xyz;
    return vec3<f32>(dot(relative, inst.fwd_x.xyz), dot(relative, inst.fwd_y.xyz), dot(relative, inst.fwd_z.xyz));
}

fn instance_local_direction(inst: Instance, world: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(world, inst.fwd_x.xyz), dot(world, inst.fwd_y.xyz), dot(world, inst.fwd_z.xyz));
}

// The world-space view of a template face placed by an instance: positions, shading normals and the
// grain axis turn by the rigid transform; UVs, material and finish are invariant under it.
fn world_face(face_index: u32, instance_index: u32) -> Face {
    if (camera.strip.w == 0u || instance_index >= camera.area_count.z) {
        return faces[face_index];
    }
    let inst = instance_at(instance_index);
    let face = faces[face_index];
    var out = face;
    let grain = instance_direction(inst, vec3<f32>(face.a.w, face.b.w, face.c.w));
    out.a = vec4<f32>(instance_point(inst, face.a.xyz), grain.x);
    out.b = vec4<f32>(instance_point(inst, face.b.xyz), grain.y);
    out.c = vec4<f32>(instance_point(inst, face.c.xyz), grain.z);
    out.normal_a = vec4<f32>(instance_direction(inst, face.normal_a.xyz), face.normal_a.w);
    out.normal_b = vec4<f32>(instance_direction(inst, face.normal_b.xyz), face.normal_b.w);
    out.normal_c = vec4<f32>(instance_direction(inst, face.normal_c.xyz), face.normal_c.w);
    if (face.emitter.y > 0u) {
        out.emitter = vec4<u32>(face.emitter.x, face.emitter.y + inst.info.y, face.emitter.z, face.emitter.w);
    }
    return out;
}

fn hit_face(hit: Hit) -> Face {
    return world_face(hit.face, hit.instance);
}

// Z3L_TRACE_SOFTWARE_BEGIN
// The nearest hit of one template subtree in its own frame.
fn trace_template(template_root: u32, ray: Ray, t_max: f32, decline: bool) -> Hit {
    var miss: Hit;
    miss.t = -1.0;
    miss.normal = vec3<f32>(0.0);
    miss.geometric = vec3<f32>(0.0);
    miss.face = 0u;
    miss.instance = 0u;
    var stack: array<StackItem, MAX_STACK>;
    var top = 1u;
    var best = t_max;
    var best_face = -1;
    var best_normal = vec3<f32>(0.0);
    var best_geometric = vec3<f32>(0.0);
    if (template_root >= camera.counts.y) {
        return miss;
    }
    let root_entry = bounds_entry(ray, nodes[template_root].min.xyz, nodes[template_root].max.xyz, best);
    if (root_entry < 0.0) {
        return miss;
    }
    stack[0] = StackItem(template_root, root_entry);
    while (top > 0u) {
        top = top - 1u;
        let item = stack[top];
        if (item.entry >= best) {
            continue;
        }
        let index = item.index;
        if (index >= camera.counts.y) {
            continue;
        }
        let node = nodes[index];
        if (node.info.y > 0u) {
            let end = min(node.info.x + node.info.y, camera.counts.x);
            for (var face = node.info.x; face < end; face = face + 1u) {
                if (decline && faces[face].flags.x != 0u) {
                    continue;
                }
                let hit = intersect_face(ray, faces[face], best);
                if (hit.t > 0.0) {
                    best = hit.t;
                    best_face = i32(face);
                    best_normal = hit.normal;
                    best_geometric = hit.geometric;
                }
            }
            continue;
        }
        let left = node.info.x;
        if (left + 1u >= camera.counts.y) {
            continue;
        }
        if (top + 2u > MAX_STACK) {
            break;
        }
        let left_entry = bounds_entry(ray, nodes[left].min.xyz, nodes[left].max.xyz, best);
        let right_entry = bounds_entry(ray, nodes[left + 1u].min.xyz, nodes[left + 1u].max.xyz, best);
        let left_hit = left_entry >= 0.0 && left_entry < best;
        let right_hit = right_entry >= 0.0 && right_entry < best;
        if (left_hit && right_hit) {
            if (left_entry <= right_entry) {
                stack[top] = StackItem(left + 1u, right_entry);
                stack[top + 1u] = StackItem(left, left_entry);
            } else {
                stack[top] = StackItem(left, left_entry);
                stack[top + 1u] = StackItem(left + 1u, right_entry);
            }
            top = top + 2u;
        } else if (left_hit) {
            stack[top] = StackItem(left, left_entry);
            top = top + 1u;
        } else if (right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            top = top + 1u;
        }
    }
    if (best_face < 0) {
        return miss;
    }
    var hit: Hit;
    hit.t = best;
    hit.normal = best_normal;
    hit.geometric = best_geometric;
    hit.face = u32(best_face);
    hit.instance = 0u;
    return hit;
}

// The nearest hit of the two-level instanced frame: walk the top-level instance tree in world space,
// transform the ray into each candidate instance's template frame, traverse that template's tree,
// and carry the hit back to world. The template face buffer holds each source geometry once.
fn trace_instanced(ray: Ray, t_max: f32, decline: bool) -> Hit {
    var miss: Hit;
    miss.t = -1.0;
    miss.normal = vec3<f32>(0.0);
    miss.geometric = vec3<f32>(0.0);
    miss.face = 0u;
    miss.instance = 0u;
    var stack: array<StackItem, MAX_STACK>;
    if (camera.counts.y == 0u) {
        return miss;
    }
    let root_entry = bounds_entry(ray, nodes[0].min.xyz, nodes[0].max.xyz, t_max);
    if (root_entry < 0.0) {
        return miss;
    }
    stack[0] = StackItem(0u, root_entry);
    var top = 1u;
    var best = t_max;
    var best_face = -1;
    var best_instance = 0u;
    var best_normal = vec3<f32>(0.0);
    var best_geometric = vec3<f32>(0.0);
    let instance_count = camera.area_count.z;
    while (top > 0u) {
        top = top - 1u;
        let item = stack[top];
        if (item.entry >= best) {
            continue;
        }
        let index = item.index;
        if (index >= camera.counts.y) {
            continue;
        }
        let node = nodes[index];
        if (node.info.y > 0u) {
            let end = min(node.info.x + node.info.y, instance_count);
            for (var ii = node.info.x; ii < end; ii = ii + 1u) {
                let inst = instance_at(ii);
                var local_ray: Ray;
                local_ray.origin = instance_local_point(inst, ray.origin);
                local_ray.direction = instance_local_direction(inst, ray.direction);
                local_ray.inverse = vec3<f32>(1.0) / local_ray.direction;
                let local = trace_template(inst.info.x, local_ray, best, decline);
                if (local.t > 0.0) {
                    best = local.t;
                    best_face = i32(local.face);
                    best_instance = ii;
                    best_normal = instance_direction(inst, local.normal);
                    best_geometric = instance_direction(inst, local.geometric);
                }
            }
            continue;
        }
        let left = node.info.x;
        if (left + 1u >= camera.counts.y) {
            continue;
        }
        if (top + 2u > MAX_STACK) {
            break;
        }
        let left_entry = bounds_entry(ray, nodes[left].min.xyz, nodes[left].max.xyz, best);
        let right_entry = bounds_entry(ray, nodes[left + 1u].min.xyz, nodes[left + 1u].max.xyz, best);
        let left_hit = left_entry >= 0.0 && left_entry < best;
        let right_hit = right_entry >= 0.0 && right_entry < best;
        if (left_hit && right_hit) {
            if (left_entry <= right_entry) {
                stack[top] = StackItem(left + 1u, right_entry);
                stack[top + 1u] = StackItem(left, left_entry);
            } else {
                stack[top] = StackItem(left, left_entry);
                stack[top + 1u] = StackItem(left + 1u, right_entry);
            }
            top = top + 2u;
        } else if (left_hit) {
            stack[top] = StackItem(left, left_entry);
            top = top + 1u;
        } else if (right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            top = top + 1u;
        }
    }
    if (best_face < 0) {
        return miss;
    }
    var hit: Hit;
    hit.t = best;
    hit.normal = best_normal;
    hit.geometric = best_geometric;
    hit.face = u32(best_face);
    hit.instance = best_instance;
    return hit;
}

fn trace(ray: Ray, t_max: f32, decline: bool) -> Hit {
    var miss: Hit;
    miss.t = -1.0;
    miss.normal = vec3<f32>(0.0);
    miss.geometric = vec3<f32>(0.0);
    miss.face = 0u;
    miss.instance = 0u;
    if (camera.counts.y == 0u) {
        return miss;
    }
    if (camera.strip.w != 0u) {
        return trace_instanced(ray, t_max, decline);
    }
    var stack: array<StackItem, MAX_STACK>;
    let root_entry = bounds_entry(ray, nodes[0].min.xyz, nodes[0].max.xyz, t_max);
    if (root_entry < 0.0) {
        return miss;
    }
    stack[0] = StackItem(0u, root_entry);
    var top = 1u;
    var best = t_max;
    var best_face = -1;
    var best_normal = vec3<f32>(0.0);
    var best_geometric = vec3<f32>(0.0);
    while (top > 0u) {
        top = top - 1u;
        let item = stack[top];
        if (item.entry >= best) {
            continue;
        }
        let index = item.index;
        if (index >= camera.counts.y) {
            continue;
        }
        let node = nodes[index];
        if (node.info.y > 0u) {
            let end = min(node.info.x + node.info.y, camera.counts.x);
            for (var face = node.info.x; face < end; face = face + 1u) {
                if (decline && faces[face].flags.x != 0u) {
                    continue;
                }
                let hit = intersect_face(ray, faces[face], best);
                if (hit.t > 0.0) {
                    best = hit.t;
                    best_face = i32(face);
                    best_normal = hit.normal;
                    best_geometric = hit.geometric;
                }
            }
            continue;
        }
        let left = node.info.x;
        if (left + 1u >= camera.counts.y) {
            continue;
        }
        if (top + 2u > MAX_STACK) {
            break;
        }
        let left_entry = bounds_entry(ray, nodes[left].min.xyz, nodes[left].max.xyz, best);
        let right_entry = bounds_entry(ray, nodes[left + 1u].min.xyz, nodes[left + 1u].max.xyz, best);
        let left_hit = left_entry >= 0.0 && left_entry < best;
        let right_hit = right_entry >= 0.0 && right_entry < best;
        if (left_hit && right_hit) {
            if (left_entry <= right_entry) {
                stack[top] = StackItem(left + 1u, right_entry);
                stack[top + 1u] = StackItem(left, left_entry);
            } else {
                stack[top] = StackItem(left, left_entry);
                stack[top + 1u] = StackItem(left + 1u, right_entry);
            }
            top = top + 2u;
        } else if (left_hit) {
            stack[top] = StackItem(left, left_entry);
            top = top + 1u;
        } else if (right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            top = top + 1u;
        }
    }
    if (best_face < 0) {
        return miss;
    }
    var hit: Hit;
    hit.t = best;
    hit.normal = best_normal;
    hit.geometric = best_geometric;
    hit.face = u32(best_face);
    hit.instance = 0u;
    return hit;
}

// The any-hit shadow traversers (Y77): they answer whether a segment meets any face before
// `t_max`, with no nearest-hit ordering, hit normal or material evaluation. They run only for a
// scene the host marked as having no transmissive pane material, so every face is opaque.
fn trace_template_any(ray: Ray, template_root: u32, t_max: f32) -> bool {
    if (template_root >= camera.counts.y) {
        return false;
    }
    let root_entry = bounds_entry(ray, nodes[template_root].min.xyz, nodes[template_root].max.xyz, t_max);
    if (root_entry < 0.0 || root_entry >= t_max) {
        return false;
    }
    var stack: array<StackItem, MAX_STACK>;
    stack[0] = StackItem(template_root, root_entry);
    var top = 1u;
    while (top > 0u) {
        top = top - 1u;
        let item = stack[top];
        if (item.entry >= t_max) {
            continue;
        }
        let index = item.index;
        if (index >= camera.counts.y) {
            continue;
        }
        let node = nodes[index];
        if (node.info.y > 0u) {
            let end = min(node.info.x + node.info.y, camera.counts.x);
            for (var face = node.info.x; face < end; face = face + 1u) {
                if (intersects_face(ray, faces[face], t_max)) {
                    return true;
                }
            }
            continue;
        }
        let left = node.info.x;
        if (left + 1u >= camera.counts.y) {
            continue;
        }
        if (top + 2u > MAX_STACK) {
            break;
        }
        let left_entry = bounds_entry(ray, nodes[left].min.xyz, nodes[left].max.xyz, t_max);
        let right_entry = bounds_entry(ray, nodes[left + 1u].min.xyz, nodes[left + 1u].max.xyz, t_max);
        let left_hit = left_entry >= 0.0 && left_entry < t_max;
        let right_hit = right_entry >= 0.0 && right_entry < t_max;
        if (left_hit && right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            stack[top + 1u] = StackItem(left, left_entry);
            top = top + 2u;
        } else if (left_hit) {
            stack[top] = StackItem(left, left_entry);
            top = top + 1u;
        } else if (right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            top = top + 1u;
        }
    }
    return false;
}

fn trace_any_hit_instanced(ray: Ray, t_max: f32) -> bool {
    if (camera.counts.y == 0u) {
        return false;
    }
    let root_entry = bounds_entry(ray, nodes[0].min.xyz, nodes[0].max.xyz, t_max);
    if (root_entry < 0.0 || root_entry >= t_max) {
        return false;
    }
    var stack: array<StackItem, MAX_STACK>;
    stack[0] = StackItem(0u, root_entry);
    var top = 1u;
    let instance_count = camera.area_count.z;
    while (top > 0u) {
        top = top - 1u;
        let item = stack[top];
        if (item.entry >= t_max) {
            continue;
        }
        let index = item.index;
        if (index >= camera.counts.y) {
            continue;
        }
        let node = nodes[index];
        if (node.info.y > 0u) {
            let end = min(node.info.x + node.info.y, instance_count);
            for (var ii = node.info.x; ii < end; ii = ii + 1u) {
                let inst = instance_at(ii);
                var local_ray: Ray;
                local_ray.origin = instance_local_point(inst, ray.origin);
                local_ray.direction = instance_local_direction(inst, ray.direction);
                local_ray.inverse = vec3<f32>(1.0) / local_ray.direction;
                if (trace_template_any(local_ray, inst.info.x, t_max)) {
                    return true;
                }
            }
            continue;
        }
        let left = node.info.x;
        if (left + 1u >= camera.counts.y) {
            continue;
        }
        if (top + 2u > MAX_STACK) {
            break;
        }
        let left_entry = bounds_entry(ray, nodes[left].min.xyz, nodes[left].max.xyz, t_max);
        let right_entry = bounds_entry(ray, nodes[left + 1u].min.xyz, nodes[left + 1u].max.xyz, t_max);
        let left_hit = left_entry >= 0.0 && left_entry < t_max;
        let right_hit = right_entry >= 0.0 && right_entry < t_max;
        if (left_hit && right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            stack[top + 1u] = StackItem(left, left_entry);
            top = top + 2u;
        } else if (left_hit) {
            stack[top] = StackItem(left, left_entry);
            top = top + 1u;
        } else if (right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            top = top + 1u;
        }
    }
    return false;
}

fn trace_any_hit(ray: Ray, t_max: f32) -> bool {
    if (camera.counts.y == 0u || !(t_max > T_MIN)) {
        return false;
    }
    if (camera.strip.w != 0u) {
        return trace_any_hit_instanced(ray, t_max);
    }
    let root_entry = bounds_entry(ray, nodes[0].min.xyz, nodes[0].max.xyz, t_max);
    if (root_entry < 0.0 || root_entry >= t_max) {
        return false;
    }
    var stack: array<StackItem, MAX_STACK>;
    stack[0] = StackItem(0u, root_entry);
    var top = 1u;
    while (top > 0u) {
        top = top - 1u;
        let item = stack[top];
        if (item.entry >= t_max) {
            continue;
        }
        let index = item.index;
        if (index >= camera.counts.y) {
            continue;
        }
        let node = nodes[index];
        if (node.info.y > 0u) {
            let end = min(node.info.x + node.info.y, camera.counts.x);
            for (var face = node.info.x; face < end; face = face + 1u) {
                if (intersects_face(ray, faces[face], t_max)) {
                    return true;
                }
            }
            continue;
        }
        let left = node.info.x;
        if (left + 1u >= camera.counts.y) {
            continue;
        }
        if (top + 2u > MAX_STACK) {
            break;
        }
        let left_entry = bounds_entry(ray, nodes[left].min.xyz, nodes[left].max.xyz, t_max);
        let right_entry = bounds_entry(ray, nodes[left + 1u].min.xyz, nodes[left + 1u].max.xyz, t_max);
        let left_hit = left_entry >= 0.0 && left_entry < t_max;
        let right_hit = right_entry >= 0.0 && right_entry < t_max;
        if (left_hit && right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            stack[top + 1u] = StackItem(left, left_entry);
            top = top + 2u;
        } else if (left_hit) {
            stack[top] = StackItem(left, left_entry);
            top = top + 1u;
        } else if (right_hit) {
            stack[top] = StackItem(left + 1u, right_entry);
            top = top + 1u;
        }
    }
    return false;
}

// How much light survives the segment from `origin` along `direction` to `distance`: the software
// traversal's shadow and pane loop (Y77). A scene with no transmissive pane asks `trace_any_hit`; a
// scene with glass walks the interfaces with repeated closest-hit traces and accumulates Fresnel and
// Beer-Lambert absorption (Y86).
fn visibility_transport(
    origin: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    inside: bool,
    absorption: vec3<f32>,
) -> vec3<f32> {
    var through = vec3<f32>(1.0);
    // No transmissive pane in the frame: the shadow segment is an opaque any-hit test, so no hit
    // face, normal or material is built at all (Y77).
    if (camera.scene_flags.x == 0u) {
        if (!(distance > T_MIN)) {
            return through;
        }
        let ray = make_ray(origin, direction);
        return select(through, vec3<f32>(0.0), trace_any_hit(ray, distance));
    }
    var within = inside;
    var tint = absorption;
    // How much longer the refracted path inside the slab is than the straight chord between the two
    // faces. A ray that starts inside already travels along the refracted direction, so its ratio is
    // one until it crosses a new interface.
    var scale = 1.0;
    var travelled = 0.0;
    for (var step = 0u; step < 32u; step = step + 1u) {
        let remaining = distance - travelled;
        if (!(remaining > T_MIN)) {
            return through;
        }
        let ray = make_ray(origin + direction * travelled, direction);
        let hit = trace(ray, remaining, false);
        if (hit.t <= 0.0) {
            return through;
        }
        if (within) {
            through = through * exp(-tint * hit.t * scale);
        }
        let position = origin + direction * (travelled + hit.t);
        let face = hit_face(hit);
        let material = material_of(face, position);
        if (!is_pane(material)) {
            return vec3<f32>(0.0);
        }
        let cosine = clamp(-dot(hit.normal, direction), 0.0, 1.0);
        // `intersect_face` turns every normal to face the ray, so this is the angle between the ray
        // and the pane on either side. The shadow ray is not bent: both interfaces are priced at
        // that same angle, which is the entry angle a parallel slab returns the beam at.
        let reflectance = fresnel_dielectric_rgb(cosine, material, false);
        through = through * material.transmission * (vec3<f32>(1.0) - reflectance);
        if (!within) {
            tint = material.absorption;
            let ratio = max(material.ior, 1.0);
            let sin2 = max(1.0 - cosine * cosine, 0.0) / (ratio * ratio);
            let cos_t = sqrt(max(1.0 - sin2, 1.0e-8));
            scale = cosine / max(cos_t, 1.0e-6);
        }
        within = !within;
        travelled = travelled + hit.t;
    }
    return vec3<f32>(0.0);
}

// Z3L_TRACE_SOFTWARE_END
// ---------------------------------------------------------------------------------------------------
// The lobes: `bsdf.rs`, word for word.
// ---------------------------------------------------------------------------------------------------

fn frame_of(normal: vec3<f32>) -> Frame {
    let unit = safe_normalize(normal);
    let helper = select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(unit.z) >= 0.9);
    var frame: Frame;
    frame.normal = unit;
    frame.tangent = safe_normalize(cross(unit, helper));
    frame.bitangent = normalize(cross(unit, frame.tangent));
    return frame;
}

fn to_local(frame: Frame, world: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(dot(world, frame.tangent), dot(world, frame.bitangent), dot(world, frame.normal));
}

fn to_world(frame: Frame, local: vec3<f32>) -> vec3<f32> {
    return frame.tangent * local.x + frame.bitangent * local.y + frame.normal * local.z;
}

// The world grain axis projected into a hit's shading frame as a unit XY tangent (Y34). A zero
// axis (a face with no grain direction) falls back to the frame's local X.
fn axis_in_frame(world_axis: vec3<f32>, frame: Frame) -> vec2<f32> {
    let along = dot(world_axis, frame.tangent);
    let across = dot(world_axis, frame.bitangent);
    let length = sqrt(along * along + across * across);
    if (!(length > 1.0e-6)) {
        return vec2<f32>(1.0, 0.0);
    }
    return vec2<f32>(along / length, across / length);
}

// One eight-bit sRGB channel as linear light, the curve the viewport's sampler applies for it.
fn srgb_to_linear(channel: f32) -> f32 {
    return select(channel / 12.92, pow((channel + 0.055) / 1.055, 2.4), channel > 0.04045);
}

// ---------------------------------------------------------------------------------------------------
// Spectral transport (Y35): one wavelength per path, with a clipped RGB response normalised so the
// unweighted mean over 380..780 nm is white. See `spectral.rs` for the CPU reading.
// ---------------------------------------------------------------------------------------------------
var<private> path_wavelength: f32 = 550.0;
// Primary-vertex shadow visibility accumulated for one sample (Y40): the shadow rays of bounce 0
// add their transmittance here while `guide_visibility_active` is set.
var<private> guide_visibility_sum: f32 = 0.0;
var<private> guide_visibility_count: f32 = 0.0;
var<private> guide_visibility_active: bool = false;

fn spectral_on() -> bool {
    return camera.spectral.x != 0u;
}

fn spectral_lobe(wavelength: f32, mean: f32, left: f32, right: f32) -> f32 {
    let width = select(right, left, wavelength < mean);
    let t = (wavelength - mean) / width;
    return exp(-0.5 * t * t);
}

fn spectral_rgb_response(wavelength: f32) -> vec3<f32> {
    let x = 1.056 * spectral_lobe(wavelength, 599.8, 37.9, 31.0)
        + 0.362 * spectral_lobe(wavelength, 442.0, 16.0, 26.7)
        - 0.065 * spectral_lobe(wavelength, 501.1, 20.4, 26.2);
    let y = 0.821 * spectral_lobe(wavelength, 568.8, 46.9, 40.5)
        + 0.286 * spectral_lobe(wavelength, 530.9, 16.3, 31.1);
    let z = 1.217 * spectral_lobe(wavelength, 437.0, 11.8, 36.0)
        + 0.681 * spectral_lobe(wavelength, 459.0, 26.0, 13.8);
    let r = max(0.0, 3.2406 * x - 1.5372 * y - 0.4986 * z) * 2.2703711;
    let g = max(0.0, -0.9689 * x + 1.8758 * y + 0.0415 * z) * 3.466611;
    let b = max(0.0, 0.0557 * x - 0.2040 * y + 1.0570 * z) * 3.6597808;
    return vec3<f32>(r, g, b);
}

fn spectral_basis(wavelength: f32) -> vec3<f32> {
    let t = clamp((wavelength - 380.0) / 400.0, 0.0, 1.0);
    let blue = max(1.0 - 2.0 * t, 0.0);
    let red = max(2.0 * t - 1.0, 0.0);
    let green = 1.0 - blue - red;
    return vec3<f32>(red, green, blue);
}

fn spectral_scalar(colour: vec3<f32>) -> f32 {
    return dot(colour, spectral_basis(path_wavelength));
}

fn spectral_colour(colour: vec3<f32>) -> vec3<f32> {
    if (!spectral_on()) {
        return colour;
    }
    return vec3<f32>(spectral_scalar(colour));
}

// An integer wrapped into `0..size`, which is what a print does when the board outruns the sample.
fn wrapped(value: i32, size: i32) -> u32 {
    let remainder = value % size;
    return u32(select(remainder + size, remainder, remainder >= 0));
}

// One picture's entry, read back out of the packed table.
fn decor_entry(index: u32) -> Decor {
    let base = camera.decor_base.x + index * 4u;
    var entry: Decor;
    entry.info = vec4<u32>(material_data[base], material_data[base + 1u], material_data[base + 2u], material_data[base + 3u]);
    return entry;
}

// One texel of the picture, as linear light.
fn decor_texel(entry: Decor, x: u32, y: u32) -> vec3<f32> {
    let width = max(entry.info.y, 1u);
    let height = max(entry.info.z, 1u);
    let packed = material_data[entry.info.x + (y % height) * width + (x % width)];
    let red = f32(packed & 255u) / 255.0;
    let green = f32((packed >> 8u) & 255u) / 255.0;
    let blue = f32((packed >> 16u) & 255u) / 255.0;
    return vec3<f32>(srgb_to_linear(red), srgb_to_linear(green), srgb_to_linear(blue));
}

// The picture at `uv`, filtered bilinearly and repeated, which is the sampler the viewport binds.
fn decor_sample(index: u32, uv: vec2<f32>) -> vec3<f32> {
    if (index >= camera.decor_base.y) {
        return vec3<f32>(1.0);
    }
    let entry = decor_entry(index);
    let width = max(entry.info.y, 1u);
    let height = max(entry.info.z, 1u);
    let across = uv.x * f32(width) - 0.5;
    let down = uv.y * f32(height) - 0.5;
    let x = floor(across);
    let y = floor(down);
    let fx = across - x;
    let fy = down - y;
    let left = wrapped(i32(x), i32(width));
    let right = wrapped(i32(x) + 1, i32(width));
    let top = wrapped(i32(y), i32(height));
    let bottom = wrapped(i32(y) + 1, i32(height));
    let upper = mix(decor_texel(entry, left, top), decor_texel(entry, right, top), fx);
    let lower = mix(decor_texel(entry, left, bottom), decor_texel(entry, right, bottom), fx);
    return mix(upper, lower, fy);
}

// One texel of a picture as raw bytes in 0..=1, without the sRGB transfer: a normal map stores
// vectors in its channels and must not be decoded as colour.
fn decor_texel_raw(entry: Decor, x: u32, y: u32) -> vec4<f32> {
    let width = max(entry.info.y, 1u);
    let height = max(entry.info.z, 1u);
    let packed = material_data[entry.info.x + (y % height) * width + (x % width)];
    let red = f32(packed & 255u) / 255.0;
    let green = f32((packed >> 8u) & 255u) / 255.0;
    let blue = f32((packed >> 16u) & 255u) / 255.0;
    let alpha = f32((packed >> 24u) & 255u) / 255.0;
    return vec4<f32>(red, green, blue, alpha);
}

// The picture at `uv`, filtered bilinearly and repeated, as raw bytes in 0..=1; its alpha is the
// roughness a generated emboss map carries (Y19).
fn decor_sample_raw(index: u32, uv: vec2<f32>) -> vec4<f32> {
    if (index >= camera.decor_base.y) {
        return vec4<f32>(0.5, 0.5, 1.0, 0.5);
    }
    let entry = decor_entry(index);
    let width = max(entry.info.y, 1u);
    let height = max(entry.info.z, 1u);
    let across = uv.x * f32(width) - 0.5;
    let down = uv.y * f32(height) - 0.5;
    let x = floor(across);
    let y = floor(down);
    let fx = across - x;
    let fy = down - y;
    let left = wrapped(i32(x), i32(width));
    let right = wrapped(i32(x) + 1, i32(width));
    let top = wrapped(i32(y), i32(height));
    let bottom = wrapped(i32(y) + 1, i32(height));
    let upper = mix(decor_texel_raw(entry, left, top), decor_texel_raw(entry, right, top), fx);
    let lower = mix(decor_texel_raw(entry, left, bottom), decor_texel_raw(entry, right, bottom), fx);
    return mix(upper, lower, fy);
}

// The corner coordinates interpolated where the ray met the face.
//
// The three corners' coordinates are projected from the panel's own frame and carried on the face,
// so this is the barycentric weight of a point in a triangle and nothing else — the same triangle
// the ray test already solved.
fn decor_uv(face: Face, point: vec3<f32>) -> vec2<f32> {
    let a = face.a.xyz;
    let edge0 = face.b.xyz - a;
    let edge1 = face.c.xyz - a;
    let offset = point - a;
    let d00 = dot(edge0, edge0);
    let d01 = dot(edge0, edge1);
    let d11 = dot(edge1, edge1);
    let d20 = dot(offset, edge0);
    let d21 = dot(offset, edge1);
    let denominator = d00 * d11 - d01 * d01;
    if (abs(denominator) < 1.0e-12) {
        return face.uv_a.xy;
    }
    let second = (d11 * d20 - d01 * d21) / denominator;
    let third = (d00 * d21 - d01 * d20) / denominator;
    let first = 1.0 - second - third;
    return first * face.uv_a.xy + second * face.uv_a.zw + third * face.uv_b.xy;
}

// The emboss map's coordinate interpolated where the ray met the face, the same barycentric
// weights as `decor_uv` over the face's own relief coordinate (Y19).
fn emboss_uv(face: Face, point: vec3<f32>) -> vec2<f32> {
    let a = face.a.xyz;
    let edge0 = face.b.xyz - a;
    let edge1 = face.c.xyz - a;
    let offset = point - a;
    let d00 = dot(edge0, edge0);
    let d01 = dot(edge0, edge1);
    let d11 = dot(edge1, edge1);
    let d20 = dot(offset, edge0);
    let d21 = dot(offset, edge1);
    let denominator = d00 * d11 - d01 * d01;
    if (abs(denominator) < 1.0e-12) {
        return face.emboss_uv_a.xy;
    }
    let second = (d11 * d20 - d01 * d21) / denominator;
    let third = (d00 * d21 - d01 * d20) / denominator;
    let first = 1.0 - second - third;
    return first * face.emboss_uv_a.xy + second * face.emboss_uv_a.zw + third * face.emboss_uv_b.xy;
}

// The normal map's own coordinate at the hit, interpolated with the same barycentric weights (U205).
fn normal_uv(face: Face, point: vec3<f32>) -> vec2<f32> {
    let a = face.a.xyz;
    let edge0 = face.b.xyz - a;
    let edge1 = face.c.xyz - a;
    let offset = point - a;
    let d00 = dot(edge0, edge0);
    let d01 = dot(edge0, edge1);
    let d11 = dot(edge1, edge1);
    let d20 = dot(offset, edge0);
    let d21 = dot(offset, edge1);
    let denominator = d00 * d11 - d01 * d01;
    let u0 = vec2<f32>(face.normal_a.w, bitcast<f32>(face.emitter.z));
    let u1 = vec2<f32>(face.normal_b.w, bitcast<f32>(face.emitter.w));
    let u2 = vec2<f32>(face.normal_c.w, face.emboss_uv_b.z);
    if (abs(denominator) < 1.0e-12) {
        return u0;
    }
    let second = (d11 * d20 - d01 * d21) / denominator;
    let third = (d00 * d21 - d01 * d20) / denominator;
    let first = 1.0 - second - third;
    return first * u0 + second * u1 + third * u2;
}

// The surface's tangent frame (tangent, bitangent, base normal) from a face's own UVs. A degenerate
// frame answers zero columns, which the caller reads as "no map".
fn tangent_frame(face: Face, uv0: vec2<f32>, uv1: vec2<f32>, uv2: vec2<f32>, base: vec3<f32>) -> mat3x3<f32> {
    let edge1 = face.b.xyz - face.a.xyz;
    let edge2 = face.c.xyz - face.a.xyz;
    let duv1 = uv1 - uv0;
    let duv2 = uv2 - uv0;
    let det = duv1.x * duv2.y - duv1.y * duv2.x;
    if (abs(det) < 1.0e-12) {
        return mat3x3<f32>(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    var tangent = (edge1 * duv2.y - edge2 * duv1.y) / det;
    var bitangent = (edge2 * duv1.x - edge1 * duv2.x) / det;
    tangent = tangent - base * dot(tangent, base);
    bitangent = bitangent - base * dot(bitangent, base) - tangent * dot(bitangent, tangent);
    let tangent_length = length(tangent);
    let bitangent_length = length(bitangent);
    if (tangent_length < 1.0e-9 || bitangent_length < 1.0e-9) {
        return mat3x3<f32>(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    }
    return mat3x3<f32>(tangent / tangent_length, bitangent / bitangent_length, base);
}

// The shading normal of a hit: the geometric or interpolated normal bent by the material's normal
// map, its bump and its generated emboss relief. Each reads the tangent frame derived from the
// triangle and its own UVs, so a normal map, a bump and an emboss are all tangent-space.
fn shading_normal(face: Face, point: vec3<f32>, normal: vec3<f32>, material: Material) -> vec3<f32> {
    let base = safe_normalize(normal);
    let wants_map = material.normal_map > 0u && material.normal_strength > 0.0;
    let wants_bump = material.bump > 0.0 && face.decor.x > 0u;
    let wants_emboss = face.decor.w > 0u;
    var result = base;
    if (wants_bump) {
        let frame = tangent_frame(face, face.uv_a.xy, face.uv_a.zw, face.uv_b.xy, base);
        let tangent = frame[0];
        let bitangent = frame[1];
        if (dot(tangent, tangent) > 0.5) {
            let uv = decor_uv(face, point);
            let step = 0.001;
            let decor = face.decor.x - 1u;
            let h0 = luminance(decor_sample(decor, uv));
            let hu = luminance(decor_sample(decor, uv + vec2<f32>(step, 0.0)));
            let hv = luminance(decor_sample(decor, uv + vec2<f32>(0.0, step)));
            let scale = material.bump * 0.1 / step;
            result = safe_normalize(result - (tangent * (hu - h0) + bitangent * (hv - h0)) * scale);
        }
    }
    if (wants_emboss) {
        let frame = tangent_frame(face, face.emboss_uv_a.xy, face.emboss_uv_a.zw, face.emboss_uv_b.xy, base);
        let tangent = frame[0];
        let bitangent = frame[1];
        if (dot(tangent, tangent) > 0.5) {
            let uv = emboss_uv(face, point);
            let map = decor_sample_raw(face.decor.w - 1u, uv).rgb;
            let encoded = map * 2.0 - vec3<f32>(1.0);
            result = safe_normalize(tangent * encoded.x + bitangent * encoded.y + base * max(encoded.z, 0.05));
        }
    }
    if (wants_map) {
        let u0 = vec2<f32>(face.normal_a.w, bitcast<f32>(face.emitter.z));
        let u1 = vec2<f32>(face.normal_b.w, bitcast<f32>(face.emitter.w));
        let u2 = vec2<f32>(face.normal_c.w, face.emboss_uv_b.z);
        let frame = tangent_frame(face, u0, u1, u2, base);
        let tangent = frame[0];
        let bitangent = frame[1];
        if (dot(tangent, tangent) > 0.5) {
            let raw = decor_sample_raw(material.normal_map - 1u, normal_uv(face, point)).rgb * 2.0 - vec3<f32>(1.0);
            let mapped = vec3<f32>(raw.x * material.normal_strength, raw.y * material.normal_strength, max(raw.z, 0.05));
            result = safe_normalize(tangent * mapped.x + bitangent * mapped.y + base * mapped.z);
        }
    }
    return result;
}

// The surface's own colour where the ray met it: the picture multiplies the colour, which is what
// every renderer does with a tinted print and what the viewport's fragment computes.
fn albedo_at(face: Face, point: vec3<f32>) -> vec3<f32> {
    let base = clamp(face.colour.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (face.decor.x == 0u) {
        return base;
    }
    return base * decor_sample(face.decor.x - 1u, decor_uv(face, point));
}

// A pseudo-random value in 0..1 for one lattice corner of the roughness noise.
fn noise_hash(p: vec3<f32>) -> f32 {
    var q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    q = q + dot(q, q.yxz + vec3<f32>(33.33));
    return fract((q.x + q.y) * q.z);
}

// Trilinear value noise, periodic by construction only over the lattice: the world position makes
// the pattern its own, and a surfacing seam is a pattern seam like any other.
fn value_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let c000 = noise_hash(i);
    let c100 = noise_hash(i + vec3<f32>(1.0, 0.0, 0.0));
    let c010 = noise_hash(i + vec3<f32>(0.0, 1.0, 0.0));
    let c110 = noise_hash(i + vec3<f32>(1.0, 1.0, 0.0));
    let c001 = noise_hash(i + vec3<f32>(0.0, 0.0, 1.0));
    let c101 = noise_hash(i + vec3<f32>(1.0, 0.0, 1.0));
    let c011 = noise_hash(i + vec3<f32>(0.0, 1.0, 1.0));
    let c111 = noise_hash(i + vec3<f32>(1.0, 1.0, 1.0));
    let x00 = mix(c000, c100, u.x);
    let x10 = mix(c010, c110, u.x);
    let x01 = mix(c001, c101, u.x);
    let x11 = mix(c011, c111, u.x);
    return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

fn roughness_noise_value(pattern: u32, p: vec3<f32>) -> f32 {
    if (pattern == 1u) {
        return value_noise(p * 4.0);
    }
    if (pattern == 2u) {
        return 0.7 * value_noise(vec3<f32>(p.x * 0.35, p.y * 14.0, p.z * 14.0)) + 0.3 * value_noise(p * 6.0);
    }
    if (pattern == 3u) {
        return 0.65 * value_noise(vec3<f32>(p.x * 0.6, p.y * 8.0, p.z * 8.0)) + 0.35 * value_noise(p * 3.0);
    }
    if (pattern == 4u) {
        return value_noise(p * 10.0) * 0.7 + value_noise(p * 4.0) * 0.3;
    }
    if (pattern == 5u) {
        return 0.55 * value_noise(p * 1.5) + 0.3 * value_noise(p * 3.1 + vec3<f32>(7.0)) + 0.15 * value_noise(p * 7.0);
    }
    return 0.5;
}

fn apply_roughness_noise(face: Face, point: vec3<f32>, roughness: f32) -> f32 {
    // A generated emboss map carries the finished roughness in its alpha (Y19): ridges and the
    // valleys between them, so the map's value replaces the scalar.
    if (face.decor.w > 0u) {
        let mapped = decor_sample_raw(face.decor.w - 1u, emboss_uv(face, point)).a;
        return clamp(mapped, 0.02, 0.98);
    }
    let pattern = face.decor.z;
    let strength = clamp(face.coat_tint.w, 0.0, 1.0);
    if (pattern == 0u || strength <= 0.0) {
        return roughness;
    }
    let scale = max(face.sheen_tint.w, 0.001);
    let noise = roughness_noise_value(pattern, point / scale);
    return clamp(roughness * (1.0 + (noise * 2.0 - 1.0) * strength), 0.0, 1.0);
}

fn material_of(face: Face, point: vec3<f32>) -> Material {
    // Every field is clamped where it is used, exactly as `Material::sanitised` does: a document that
    // wrote a NaN must shade as a repaired surface, not poison the accumulator.
    var material: Material;
    material.albedo = albedo_at(face, point);
    material.roughness = apply_roughness_noise(face, point, clamp(face.finish.x, 0.0, 1.0));
    material.metallic = clamp(face.finish.y, 0.0, 1.0);
    material.ior = max(face.finish.z, 1.0);
    material.transmission = clamp(face.finish.w, 0.0, 1.0);
    material.absorption = max(face.tint.rgb, vec3<f32>(0.0));
    // The layer rides in the channels the face had spare, so a face keeps its 144 bytes.
    material.coat_weight = clamp(face.colour.w, 0.0, 1.0);
    material.coat_alpha = clamp(face.tint.w, 0.0, 1.0);
    material.coat_ior = max(face.uv_b.z, 1.0);
    material.coat_tint = clamp(face.coat_tint.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    material.specular = clamp(face.uv_b.w, 0.0, 1.0);
    material.sheen = clamp(face.sheen.x, 0.0, 1.0);
    material.sheen_roughness = clamp(face.sheen.y, 0.0, 1.0);
    material.sheen_tint = clamp(face.sheen_tint.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    material.bump = clamp(face.sheen.z, 0.0, 1.0);
    material.normal_map = face.decor.y;
    material.normal_strength = clamp(face.sheen.w, 0.0, 2.0);
    material.roughness_pattern = face.decor.z;
    material.roughness_strength = clamp(face.coat_tint.w, 0.0, 1.0);
    material.roughness_scale = max(face.sheen_tint.w, 0.001);
    material.subsurface = clamp(face.optics.x, 0.0, 1.0);
    material.subsurface_radius = max(face.optics.y, 0.0);
    material.anisotropy = clamp(face.optics.z, 0.0, 1.0);
    material.dispersion = clamp(face.optics.w, 0.0, MAX_DISPERSION);
    material.coat_anisotropy = clamp(face.emboss_uv_b.w, 0.0, 1.0);
    material.axis = vec2<f32>(1.0, 0.0);
    material.channel = 3u;
    if (spectral_on()) {
        material.albedo = vec3<f32>(spectral_scalar(material.albedo));
        material.absorption = vec3<f32>(spectral_scalar(material.absorption));
        material.sheen_tint = vec3<f32>(spectral_scalar(material.sheen_tint));
        material.coat_tint = vec3<f32>(spectral_scalar(material.coat_tint));
        if (is_pane(material)) {
            let ratio = 550.0 / max(path_wavelength, 380.0);
            let curve = ratio * ratio - 1.0;
            material.ior = max(material.ior + material.dispersion * curve, 1.0);
        }
        material.dispersion = 0.0;
    }
    return material;
}

// The coat's GGX width, which is never a Dirac delta. `Coat::alpha` in `bsdf.rs`.
fn coat_alpha_of(material: Material) -> f32 {
    return max(material.coat_alpha, MIN_ROUGHNESS);
}

// The Fresnel reflectance of the layer at `cos`, times the share of the surface it covers, which is
// `bsdf::Coat::reflectance`. One number serves the layer's lobe and the base's transmittance (ADR
// 0243): what the coat reflects is what the base does not see.
fn coat_reflectance(material: Material, cos: f32) -> f32 {
    return material.coat_weight * fresnel_dielectric(cos, material.coat_ior);
}

// The share of the base's light the coat passes at `cos`, `1 - weight * F`, as `Material::transmittance`.
fn coat_transmittance(material: Material, cos: f32) -> f32 {
    return clamp(1.0 - coat_reflectance(material, cos), 0.0, 1.0);
}

fn coat_reflectance_rgb(material: Material, cos: f32) -> vec3<f32> {
    return material.coat_tint * coat_reflectance(material, cos);
}

// The opaque dielectric's normal-incidence reflectance share, which is `Material::dielectric_specular`.
fn dielectric_specular(material: Material) -> f32 {
    if (material.metallic > 0.0 || is_pane(material)) {
        return 0.0;
    }
    let ior = max(material.ior, 1.0);
    let f0 = ((ior - 1.0) / (ior + 1.0)) * ((ior - 1.0) / (ior + 1.0));
    return clamp(material.specular * f0, 0.0, 1.0);
}

// The share of a non-metal base the sheen layer covers.
fn sheen_share(material: Material) -> f32 {
    if (material.metallic >= 1.0) {
        return 0.0;
    }
    return clamp(material.sheen, 0.0, 1.0);
}

// The grazing weight of the sheen layer at `cos`.
fn sheen_weight(material: Material, cos: f32) -> f32 {
    let exponent = 1.0 + 4.0 * (1.0 - clamp(material.sheen_roughness, 0.0, 1.0));
    return pow(1.0 - clamp(cos, 0.0, 1.0), exponent);
}

fn alpha_of(material: Material) -> f32 {
    let roughness = clamp(material.roughness, 0.0, 1.0);
    return max(roughness * roughness, MIN_ROUGHNESS);
}

fn is_pane(material: Material) -> bool {
    return material.metallic <= 0.0 && material.transmission > 0.0;
}

fn distribution(cos_h: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    let d = cos_h * cos_h * (a2 - 1.0) + 1.0;
    if (d <= 0.0) {
        return 0.0;
    }
    return a2 / (PI * d * d);
}

fn lambda_(cos: f32, alpha: f32) -> f32 {
    // The term is a function of the angle from the normal, so a transmitted direction enters it with
    // the magnitude of its cosine: `bsdf::lambda`.
    let c = clamp(abs(cos), 1.0e-6, 1.0);
    let tan2 = (1.0 - c * c) / (c * c);
    let root = 1.0 + alpha * alpha * tan2;
    if (!(root < 1.0e30)) {
        return 0.0;
    }
    return 0.5 * (sqrt(root) - 1.0);
}

fn masking(cos_o: f32, cos_i: f32, alpha: f32) -> f32 {
    let denominator = 1.0 + lambda_(cos_o, alpha) + lambda_(cos_i, alpha);
    if (!(denominator > 0.0)) {
        return 0.0;
    }
    return 1.0 / denominator;
}

fn fresnel_schlick(cos: f32, f0: vec3<f32>) -> vec3<f32> {
    let m = pow(1.0 - clamp(cos, 0.0, 1.0), 5.0);
    return f0 + (vec3<f32>(1.0) - f0) * m;
}

fn fresnel_dielectric(cos_i_in: f32, eta: f32) -> f32 {
    let cos_i = clamp(cos_i_in, 0.0, 1.0);
    if (!(eta > 0.0)) {
        return 1.0;
    }
    let sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    if (sin2_t >= 1.0) {
        return 1.0;
    }
    let cos_t = sqrt(1.0 - sin2_t);
    let rs = (cos_i - eta * cos_t) / (cos_i + eta * cos_t);
    let rp = (eta * cos_i - cos_t) / (eta * cos_i + cos_t);
    return clamp(0.5 * (rs * rs + rp * rp), 0.0, 1.0);
}

fn refract(wo: vec3<f32>, eta: f32) -> vec3<f32> {
    return refract_about(wo, vec3<f32>(0.0, 0.0, 1.0), eta);
}

// The transmitted direction through a microfacet faced by `h`: Snell's law at the microsurface, which
// is `bsdf::refract_about`. An invalid direction is the caller's rejection, `safe_normalize`'s zero.
fn refract_about(wo: vec3<f32>, h: vec3<f32>, eta: f32) -> vec3<f32> {
    let cos_i = clamp(dot(wo, h), 0.0, 1.0);
    let sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    if (sin2_t >= 1.0) {
        // Total internal reflection at this microfacet: nothing crosses it, and the zero direction is
        // how the caller reads the refusal.
        return vec3<f32>(0.0);
    }
    let cos_t = sqrt(max(0.0, 1.0 - sin2_t));
    return safe_normalize(-wo / eta + h * (cos_i / eta - cos_t));
}

// The microfacet that refracts `wo` towards `wi`, which is `bsdf::transmissive_normal`.
fn transmissive_normal(wo: vec3<f32>, wi: vec3<f32>, eta: f32) -> vec3<f32> {
    let sum = safe_normalize(wo + wi * eta);
    let h = select(sum, -sum, eta > 1.0);
    if (h.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    return h;
}

// The density of one transmitted direction under visible-normal sampling, which is
// `bsdf::transmission_pdf`: the density of the normal times the Jacobian of the refraction.
fn transmission_pdf(wo: vec3<f32>, wi: vec3<f32>, alpha: f32, eta: f32) -> f32 {
    if (wo.z <= 0.0 || wi.z >= 0.0) {
        return 0.0;
    }
    let h = transmissive_normal(wo, wi, eta);
    let cos_h = dot(wo, h);
    let length_squared = dot(wo + wi * eta, wo + wi * eta);
    if (cos_h <= 0.0 || !(length_squared > 0.0)) {
        return 0.0;
    }
    let g1 = 1.0 / (1.0 + lambda_(wo.z, alpha));
    let density = distribution(h.z, alpha) * g1 * cos_h / wo.z;
    let jacobian = eta * eta * abs(dot(wi, h)) / length_squared;
    let value = density * jacobian;
    if (!(value > 0.0)) {
        return 0.0;
    }
    return value;
}

// Heitz's visible-normal sampling, with the warp that makes it the visible distribution rather than a
// plain cap: `bsdf::sample_visible_normal`.
fn sample_visible_normal_heitz(wo: vec3<f32>, alpha: f32, u: vec2<f32>) -> vec3<f32> {
    let scaled = vec3<f32>(alpha * wo.x, alpha * wo.y, wo.z);
    let length = sqrt(dot(scaled, scaled));
    if (length <= 0.0) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    let vh = scaled / length;
    let lensq = vh.x * vh.x + vh.y * vh.y;
    var t1 = vec3<f32>(1.0, 0.0, 0.0);
    if (lensq > 1.0e-12) {
        t1 = vec3<f32>(-vh.y, vh.x, 0.0) / sqrt(lensq);
    }
    let t2 = cross(vh, t1);
    let r = sqrt(u.x);
    let phi = 2.0 * PI * u.y;
    let first = r * cos(phi);
    let s = 0.5 * (1.0 + vh.z);
    let second = (1.0 - s) * sqrt(max(0.0, 1.0 - first * first)) + s * (r * sin(phi));
    let last = sqrt(max(0.0, 1.0 - first * first - second * second));
    let p = t1 * first + t2 * second + vh * last;
    return safe_normalize(vec3<f32>(alpha * p.x, alpha * p.y, max(p.z, 1.0e-9)));
}

// The bounded visible-normal sampling frame (Eto and Tokuyoshi 2023): the Heitz basis and the
// reflection-validity cone in that basis. The construction is `bsdf::bounded_frame`, transcribed:
// a symmetric 3x3 Jacobi eigen-decomposition turns the valid reflections into an exact ellipse in
// the eigenbasis, sampled directly with no below-horizon rejection; the density ratio is pointwise.
struct BoundedVndf {
    vh: vec3<f32>,
    t1: vec3<f32>,
    t2: vec3<f32>,
    e0: vec3<f32>,
    e1: vec3<f32>,
    e2: vec3<f32>,
    a1: f32,
    a2: f32,
    scale: f32,
    ax: f32,
    ay: f32,
    valid: bool,
};

fn bounded_frame(wo: vec3<f32>, ax_in: f32, ay_in: f32) -> BoundedVndf {
    var out: BoundedVndf;
    out.vh = vec3<f32>(0.0, 0.0, 1.0);
    out.t1 = vec3<f32>(1.0, 0.0, 0.0);
    out.t2 = vec3<f32>(0.0, 1.0, 0.0);
    out.e0 = vec3<f32>(1.0, 0.0, 0.0);
    out.e1 = vec3<f32>(0.0, 1.0, 0.0);
    out.e2 = vec3<f32>(0.0, 0.0, 1.0);
    out.a1 = 1.0;
    out.a2 = 1.0;
    out.scale = 1.0;
    out.ax = ax_in;
    out.ay = ay_in;
    out.valid = false;
    if (!(wo.z > 0.0) || !(ax_in > 0.0) || !(ay_in > 0.0) || !(ax_in < 3.0e38) || !(ay_in < 3.0e38)) {
        return out;
    }
    let ax = max(ax_in, 1.0e-9);
    let ay = max(ay_in, 1.0e-9);
    let scaled = vec3<f32>(ax * wo.x, ay * wo.y, wo.z);
    let scaled_len = length(scaled);
    if (!(scaled_len > 0.0) || !(scaled_len < 3.0e38)) {
        return out;
    }
    let vh = scaled / scaled_len;
    let lensq = vh.x * vh.x + vh.y * vh.y;
    var t1 = vec3<f32>(1.0, 0.0, 0.0);
    if (lensq > 1.0e-24) {
        t1 = vec3<f32>(-vh.y, vh.x, 0.0) / sqrt(lensq);
    }
    let t2 = cross(vh, t1);
    let dx = ax * ax;
    let dy = ay * ay;
    let t1d = vec3<f32>(t1.x * dx, t1.y * dy, t1.z);
    let t2d = vec3<f32>(t2.x * dx, t2.y * dy, t2.z);
    let vhd = vec3<f32>(vh.x * dx, vh.y * dy, vh.z);
    let db = array<array<f32, 3>, 3>(
        array<f32, 3>(dot(t1, t1d), dot(t1, t2d), dot(t1, vhd)),
        array<f32, 3>(dot(t2, t1d), dot(t2, t2d), dot(t2, vhd)),
        array<f32, 3>(dot(vh, t1d), dot(vh, t2d), dot(vh, vhd)),
    );
    let zv = array<f32, 3>(t1.z, t2.z, vh.z);
    var a: array<array<f32, 3>, 3>;
    for (var i = 0u; i < 3u; i = i + 1u) {
        for (var j = 0u; j < 3u; j = j + 1u) {
            let e3i = select(0.0, 1.0, i == 2u);
            let e3j = select(0.0, 1.0, j == 2u);
            a[i][j] = zv[i] * e3j + e3i * zv[j] - vh.z * db[i][j];
        }
    }
    var v = array<array<f32, 3>, 3>(
        array<f32, 3>(1.0, 0.0, 0.0),
        array<f32, 3>(0.0, 1.0, 0.0),
        array<f32, 3>(0.0, 0.0, 1.0),
    );
    for (var sweep = 0u; sweep < 10u; sweep = sweep + 1u) {
        for (var which = 0u; which < 3u; which = which + 1u) {
            var p = 0u;
            var q = 1u;
            if (which == 1u) {
                p = 0u;
                q = 2u;
            } else if (which == 2u) {
                p = 1u;
                q = 2u;
            }
            let apq = a[p][q];
            if (abs(apq) > 1.0e-20) {
                let app = a[p][p];
                let aqq = a[q][q];
                let theta = (aqq - app) / (2.0 * apq);
                let sgn = select(-1.0, 1.0, theta >= 0.0);
                let t = sgn / (abs(theta) + sqrt(theta * theta + 1.0));
                let c = 1.0 / sqrt(t * t + 1.0);
                let s = t * c;
                for (var k = 0u; k < 3u; k = k + 1u) {
                    if (k != p && k != q) {
                        let akp = a[k][p];
                        let akq = a[k][q];
                        a[k][p] = c * akp - s * akq;
                        a[p][k] = a[k][p];
                        a[k][q] = s * akp + c * akq;
                        a[q][k] = a[k][q];
                    }
                }
                a[p][p] = c * c * app - 2.0 * s * c * apq + s * s * aqq;
                a[q][q] = s * s * app + 2.0 * s * c * apq + c * c * aqq;
                a[p][q] = 0.0;
                a[q][p] = 0.0;
                for (var k = 0u; k < 3u; k = k + 1u) {
                    let vkp = v[p][k];
                    let vkq = v[q][k];
                    v[p][k] = c * vkp - s * vkq;
                    v[q][k] = s * vkp + c * vkq;
                }
            }
        }
    }
    var vals = array<f32, 3>(a[0][0], a[1][1], a[2][2]);
    var e0 = vec3<f32>(v[0][0], v[0][1], v[0][2]);
    var e1 = vec3<f32>(v[1][0], v[1][1], v[1][2]);
    var e2 = vec3<f32>(v[2][0], v[2][1], v[2][2]);
    if (vals[1] < vals[0]) {
        let tv = vals[0];
        vals[0] = vals[1];
        vals[1] = tv;
        let te = e0;
        e0 = e1;
        e1 = te;
    }
    if (vals[2] < vals[1]) {
        let tv = vals[1];
        vals[1] = vals[2];
        vals[2] = tv;
        let te = e1;
        e1 = e2;
        e2 = te;
    }
    if (vals[1] < vals[0]) {
        let tv = vals[0];
        vals[0] = vals[1];
        vals[1] = tv;
        let te = e0;
        e0 = e1;
        e1 = te;
    }
    if (!(vals[2] > 0.0 && vals[0] < 0.0 && vals[1] < 0.0)) {
        return out;
    }
    if (e2.z < 0.0) {
        e2 = -e2;
    }
    let l0 = vals[2];
    let a1 = (l0 - vals[0]) / l0;
    let a2 = (l0 - vals[1]) / l0;
    let s = 0.5 * (1.0 + vh.z);
    let denominator = s * sqrt(a1 * a2);
    if (!(denominator > 0.0) || !(denominator < 3.0e38)) {
        return out;
    }
    out.vh = vh;
    out.t1 = t1;
    out.t2 = t2;
    out.e0 = e0;
    out.e1 = e1;
    out.e2 = e2;
    out.a1 = a1;
    out.a2 = a2;
    out.scale = 1.0 / denominator;
    out.ax = ax;
    out.ay = ay;
    out.valid = true;
    return out;
}

fn bounded_ratio_of(frame: BoundedVndf, h: vec3<f32>) -> f32 {
    if (!frame.valid) {
        return 0.0;
    }
    let stretched = safe_normalize(vec3<f32>(h.x / frame.ax, h.y / frame.ay, h.z));
    let x = vec3<f32>(dot(stretched, frame.t1), dot(stretched, frame.t2), dot(stretched, frame.vh));
    let y0 = dot(frame.e2, x);
    let c = x.z;
    if (!(y0 > 1.0e-12) || !(c > 0.0) || !(c < 3.0e38)) {
        return 0.0;
    }
    return c * frame.scale / y0;
}

fn bounded_ratio_normal(wo: vec3<f32>, ax: f32, ay: f32, h: vec3<f32>) -> f32 {
    let frame = bounded_frame(wo, ax, ay);
    return bounded_ratio_of(frame, h);
}

fn sample_bounded_vndf(wo: vec3<f32>, ax: f32, ay: f32, u: vec2<f32>) -> vec4<f32> {
    if (!(u.x >= 0.0 && u.x < 1.0 && u.y >= 0.0 && u.y < 1.0)) {
        return vec4<f32>(0.0);
    }
    let frame = bounded_frame(wo, ax, ay);
    if (!frame.valid) {
        return vec4<f32>(0.0);
    }
    let r = sqrt(u.x);
    let phi = 2.0 * PI * u.y;
    let y1 = r * cos(phi) / sqrt(frame.a1);
    let y2 = r * sin(phi) / sqrt(frame.a2);
    let y0_sq = 1.0 - y1 * y1 - y2 * y2;
    if (!(y0_sq >= 0.0)) {
        return vec4<f32>(0.0);
    }
    let y0 = sqrt(y0_sq);
    let x = frame.e0 * y1 + frame.e1 * y2 + frame.e2 * y0;
    let p = frame.t1 * x.x + frame.t2 * x.y + frame.vh * x.z;
    let h = safe_normalize(vec3<f32>(frame.ax * p.x, frame.ay * p.y, p.z));
    if (h.z <= 0.0 || dot(wo, h) <= 0.0) {
        return vec4<f32>(0.0);
    }
    let ratio = bounded_ratio_of(frame, h);
    if (!(ratio > 0.0) || !(ratio < 3.0e38)) {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(h, ratio);
}

fn sample_visible_normal(wo: vec3<f32>, alpha: f32, u: vec2<f32>) -> vec3<f32> {
    return sample_bounded_vndf(wo, alpha, alpha, u).xyz;
}

fn sample_bounded_visible_normal_anisotropic(
    wo: vec3<f32>,
    axis: vec2<f32>,
    alpha_t: f32,
    alpha_b: f32,
    u: vec2<f32>,
) -> vec4<f32> {
    let wo_a = along_axis(wo, axis);
    let sampled = sample_bounded_vndf(wo_a, alpha_t, alpha_b, u);
    if (sampled.w <= 0.0) {
        return vec4<f32>(0.0);
    }
    let h = safe_normalize(from_axis(sampled.xyz, axis));
    return vec4<f32>(h, sampled.w);
}

fn sample_visible_normal_anisotropic(
    wo: vec3<f32>,
    axis: vec2<f32>,
    alpha_t: f32,
    alpha_b: f32,
    u: vec2<f32>,
) -> vec3<f32> {
    return sample_bounded_visible_normal_anisotropic(wo, axis, alpha_t, alpha_b, u).xyz;
}

fn ggx_pdf_heitz(wo: vec3<f32>, wi: vec3<f32>, alpha: f32) -> f32 {
    let h = safe_normalize(wo + wi);
    if (wo.z <= 0.0 || wi.z <= 0.0 || h.z <= 0.0) {
        return 0.0;
    }
    let g1 = 1.0 / (1.0 + lambda_(wo.z, alpha));
    let density = distribution(h.z, alpha) * g1 * dot(wo, h) / wo.z;
    return density / (4.0 * max(abs(dot(wo, h)), 1.0e-9));
}

fn ggx_pdf(wo: vec3<f32>, wi: vec3<f32>, alpha: f32) -> f32 {
    let h = safe_normalize(wo + wi);
    if (wo.z <= 0.0 || wi.z <= 0.0 || h.z <= 0.0) {
        return 0.0;
    }
    let ratio = bounded_ratio_normal(wo, alpha, alpha, h);
    if (!(ratio > 0.0) || !(ratio < 3.0e38)) {
        return 0.0;
    }
    let g1 = 1.0 / (1.0 + lambda_(wo.z, alpha));
    let density = distribution(h.z, alpha) * g1 * dot(wo, h) / wo.z;
    return density / (4.0 * max(abs(dot(wo, h)), 1.0e-9) * ratio);
}

fn ggx_eval(wo: vec3<f32>, wi: vec3<f32>, alpha: f32, f0: vec3<f32>) -> vec3<f32> {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h = safe_normalize(wo + wi);
    if (h.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let d = distribution(h.z, alpha);
    if (d <= 0.0) {
        return vec3<f32>(0.0);
    }
    let g = masking(wo.z, wi.z, alpha);
    let f = fresnel_schlick(clamp(dot(wo, h), 0.0, 1.0), f0);
    return f * (d * g / (4.0 * wo.z * wi.z));
}

// The GGX lobe's value with one reflectance for the whole event, which is the coat's lobe: the layer's
// Fresnel is the split of the beam and not a function of the half angle (ADR 0243), so the weight a
// coat draw is taken with is the microfacet's own `G2 / G1` and a lacquer draws no fireflies.
fn ggx_eval_constant(wo: vec3<f32>, wi: vec3<f32>, alpha: f32, reflectance: vec3<f32>) -> vec3<f32> {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h = safe_normalize(wo + wi);
    if (h.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let d = distribution(h.z, alpha);
    if (d <= 0.0) {
        return vec3<f32>(0.0);
    }
    let g = masking(wo.z, wi.z, alpha);
    return reflectance * (d * g / (4.0 * wo.z * wi.z));
}

fn ggx_eval_dielectric(wo: vec3<f32>, wi: vec3<f32>, alpha: f32, eta: f32) -> vec3<f32> {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h = safe_normalize(wo + wi);
    if (h.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let d = distribution(h.z, alpha);
    if (d <= 0.0) {
        return vec3<f32>(0.0);
    }
    let g = masking(wo.z, wi.z, alpha);
    let f = fresnel_dielectric(clamp(dot(wo, h), 0.0, 1.0), eta);
    return vec3<f32>(f * (d * g / (4.0 * wo.z * wi.z)));
}

fn ggx_eval_dielectric_rgb(wo: vec3<f32>, wi: vec3<f32>, alpha: f32, material: Material, inside: bool) -> vec3<f32> {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h = safe_normalize(wo + wi);
    if (h.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let d = distribution(h.z, alpha);
    if (d <= 0.0) {
        return vec3<f32>(0.0);
    }
    let g = masking(wo.z, wi.z, alpha);
    let f = fresnel_dielectric_rgb(clamp(dot(wo, h), 0.0, 1.0), material, inside);
    return f * (d * g / (4.0 * wo.z * wi.z));
}

// ---------------------------------------------------------------------------------------------------
// The finish channels of Y34: anisotropic GGX, bounded-diffusion subsurface and dispersion.
// ---------------------------------------------------------------------------------------------------

fn anisotropic_alphas(alpha: f32, anisotropy: f32) -> vec2<f32> {
    if (!(anisotropy > 0.0)) {
        return vec2<f32>(alpha, alpha);
    }
    let a = clamp(anisotropy, 0.0, 1.0);
    let aspect = sqrt(max(1.0 - 0.9 * a, 0.0));
    if (aspect <= 0.0) {
        return vec2<f32>(alpha, alpha);
    }
    return vec2<f32>(max(alpha / aspect, MIN_ROUGHNESS), max(alpha * aspect, MIN_ROUGHNESS));
}

fn axis_of(axis: vec2<f32>) -> vec2<f32> {
    let length = max(length(axis), 1.0e-9);
    return select(vec2<f32>(1.0, 0.0), axis / length, length > 1.0e-6 && axis.x == axis.x && axis.y == axis.y);
}

fn along_axis(v: vec3<f32>, axis: vec2<f32>) -> vec3<f32> {
    let t = axis_of(axis);
    return vec3<f32>(v.x * t.x + v.y * t.y, -v.x * t.y + v.y * t.x, v.z);
}

fn from_axis(v: vec3<f32>, axis: vec2<f32>) -> vec3<f32> {
    let t = axis_of(axis);
    return vec3<f32>(v.x * t.x - v.y * t.y, v.x * t.y + v.y * t.x, v.z);
}

fn distribution_anisotropic(h: vec3<f32>, alpha_t: f32, alpha_b: f32) -> f32 {
    let a2 = alpha_t * alpha_t;
    let b2 = alpha_b * alpha_b;
    let d = (h.x * h.x) / a2 + (h.y * h.y) / b2 + h.z * h.z;
    if (!(d > 0.0) || !(d < 3.0e38)) {
        return 0.0;
    }
    let value = 1.0 / (PI * alpha_t * alpha_b * d * d);
    return select(0.0, max(value, 0.0), value == value && value < 3.0e38);
}

fn lambda_anisotropic(v: vec3<f32>, alpha_t: f32, alpha_b: f32) -> f32 {
    let z = clamp(abs(v.z), 1.0e-6, 1.0);
    let ratio2 = (alpha_t * alpha_t * v.x * v.x + alpha_b * alpha_b * v.y * v.y) / (z * z);
    let root = 1.0 + ratio2;
    if (!(root < 3.0e38)) {
        return 0.0;
    }
    return 0.5 * (sqrt(root) - 1.0);
}

fn masking_anisotropic(wo: vec3<f32>, wi: vec3<f32>, alpha_t: f32, alpha_b: f32) -> f32 {
    let denominator = 1.0 + lambda_anisotropic(wo, alpha_t, alpha_b) + lambda_anisotropic(wi, alpha_t, alpha_b);
    if (!(denominator > 0.0) || !(denominator < 3.0e38)) {
        return 0.0;
    }
    return 1.0 / denominator;
}

fn ggx_aniso_shape(wo: vec3<f32>, wi: vec3<f32>, axis: vec2<f32>, alpha_t: f32, alpha_b: f32) -> f32 {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return 0.0;
    }
    let wo_a = along_axis(wo, axis);
    let wi_a = along_axis(wi, axis);
    let h = safe_normalize(wo_a + wi_a);
    if (h.z <= 0.0) {
        return 0.0;
    }
    let d = distribution_anisotropic(h, alpha_t, alpha_b);
    if (d <= 0.0) {
        return 0.0;
    }
    let g = masking_anisotropic(wo_a, wi_a, alpha_t, alpha_b);
    return d * g / (4.0 * wo.z * wi.z);
}

fn ggx_eval_anisotropic_metal(
    wo: vec3<f32>,
    wi: vec3<f32>,
    axis: vec2<f32>,
    alpha_t: f32,
    alpha_b: f32,
    f0: vec3<f32>,
) -> vec3<f32> {
    let shape = ggx_aniso_shape(wo, wi, axis, alpha_t, alpha_b);
    if (shape <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h = safe_normalize(wo + wi);
    let f = fresnel_schlick(clamp(dot(wo, h), 0.0, 1.0), f0);
    return f * shape;
}

fn ggx_eval_anisotropic_constant(
    wo: vec3<f32>,
    wi: vec3<f32>,
    axis: vec2<f32>,
    alpha_t: f32,
    alpha_b: f32,
    reflectance: vec3<f32>,
) -> vec3<f32> {
    let shape = ggx_aniso_shape(wo, wi, axis, alpha_t, alpha_b);
    if (shape <= 0.0) {
        return vec3<f32>(0.0);
    }
    return reflectance * shape;
}

fn ggx_pdf_anisotropic(wo: vec3<f32>, wi: vec3<f32>, axis: vec2<f32>, alpha_t: f32, alpha_b: f32) -> f32 {
    let wo_a = along_axis(wo, axis);
    let wi_a = along_axis(wi, axis);
    let h = safe_normalize(wo_a + wi_a);
    if (wo.z <= 0.0 || wi.z <= 0.0 || h.z <= 0.0) {
        return 0.0;
    }
    let ratio = bounded_ratio_normal(wo_a, alpha_t, alpha_b, h);
    if (!(ratio > 0.0) || !(ratio < 3.0e38)) {
        return 0.0;
    }
    let g1 = 1.0 / (1.0 + lambda_anisotropic(wo_a, alpha_t, alpha_b));
    let density = distribution_anisotropic(h, alpha_t, alpha_b) * g1 * max(dot(wo_a, h), 0.0) / wo.z;
    if (!(density > 0.0) || !(density < 3.0e38)) {
        return 0.0;
    }
    return density / (4.0 * max(abs(dot(wo_a, h)), 1.0e-9) * ratio);
}

fn anisotropic_keep(wo: vec3<f32>, wi: vec3<f32>, axis: vec2<f32>, alpha_t: f32, alpha_b: f32) -> f32 {
    let wo_a = along_axis(wo, axis);
    let wi_a = along_axis(wi, axis);
    return masking_anisotropic(wo_a, wi_a, alpha_t, alpha_b) * (1.0 + lambda_anisotropic(wo_a, alpha_t, alpha_b));
}

fn sample_visible_normal_heitz_anisotropic(
    wo: vec3<f32>,
    axis: vec2<f32>,
    alpha_t: f32,
    alpha_b: f32,
    u: vec2<f32>,
) -> vec3<f32> {
    let wo_a = along_axis(wo, axis);
    let scaled = vec3<f32>(alpha_t * wo_a.x, alpha_b * wo_a.y, wo_a.z);
    let length_scaled = length(scaled);
    if (!(length_scaled > 0.0) || !(length_scaled < 3.0e38)) {
        return vec3<f32>(0.0);
    }
    let vh = scaled / length_scaled;
    let lensq = vh.x * vh.x + vh.y * vh.y;
    var t1 = vec3<f32>(1.0, 0.0, 0.0);
    if (lensq > 1.0e-12) {
        t1 = vec3<f32>(-vh.y, vh.x, 0.0) / sqrt(lensq);
    }
    let t2 = cross(vh, t1);
    let r = sqrt(u.x);
    let phi = 2.0 * PI * u.y;
    let first = r * cos(phi);
    let s = 0.5 * (1.0 + vh.z);
    let second = (1.0 - s) * sqrt(max(1.0 - first * first, 0.0)) + s * (r * sin(phi));
    let last = sqrt(max(0.0, 1.0 - first * first - second * second));
    let p = t1 * first + t2 * second + vh * last;
    let h_a = safe_normalize(vec3<f32>(alpha_t * p.x, alpha_b * p.y, max(p.z, 1.0e-9)));
    return safe_normalize(from_axis(h_a, axis));
}

fn kubelka_munk(a: f32) -> f32 {
    if (!(a > 0.0)) {
        return 0.0;
    }
    if (a >= 1.0) {
        return 1.0;
    }
    let k = (1.0 - a) / a;
    let value = 1.0 / (1.0 + k + sqrt(max(k * k + 2.0 * k, 0.0)));
    return select(0.0, clamp(value, 0.0, 1.0), value == value && value < 3.0e38);
}

fn subsurface_reflectance(albedo: vec3<f32>, absorption: vec3<f32>, radius: f32) -> vec3<f32> {
    let safe_radius = select(0.0, max(radius, 0.0), radius == radius && radius < 3.0e38);
    let a = clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0)) * exp(-max(absorption, vec3<f32>(0.0)) * safe_radius);
    return vec3<f32>(kubelka_munk(a.x), kubelka_munk(a.y), kubelka_munk(a.z));
}

fn fresnel_dielectric_rgb(cos: f32, material: Material, inside: bool) -> vec3<f32> {
    let ior = max(material.ior, 1.0);
    let dispersion = clamp(material.dispersion, 0.0, MAX_DISPERSION);
    let red = max(ior - dispersion, 1.0);
    let blue = max(ior + dispersion, 1.0);
    let ratio_red = select(red, 1.0 / red, inside);
    let ratio_green = select(ior, 1.0 / ior, inside);
    let ratio_blue = select(blue, 1.0 / blue, inside);
    return vec3<f32>(
        fresnel_dielectric(cos, ratio_red),
        fresnel_dielectric(cos, ratio_green),
        fresnel_dielectric(cos, ratio_blue),
    );
}

fn interface_ratio_channel(material: Material, inside: bool, channel: u32) -> f32 {
    let ior = max(material.ior, 1.0);
    let dispersion = clamp(material.dispersion, 0.0, MAX_DISPERSION);
    var n = ior;
    if (channel == 0u) {
        n = max(ior - dispersion, 1.0);
    } else if (channel == 2u) {
        n = max(ior + dispersion, 1.0);
    }
    return select(n, 1.0 / n, inside);
}

// How much of the beam from `origin` along `direction` to `distance` survives the glazing it meets.
//
// An opaque face stops it. A transmissive face multiplies the running transmittance by the Fresnel
// transmission for the ray's angle at that interface and by the material's own transmission; the
// path through the solid then loses Beer-Lambert absorption over every millimetre it travels inside.
// The ray keeps its straight line (ADR 0247's shadow ray learns what it crossed), and `inside` and
// `absorption` are the medium the ray starts in: a shadow ray from a vertex inside a pane starts
// inside it, one from the room starts in air. The distance the light travels in the glass is the
// refracted one (`thickness / cos_t`, Snell), not the straight chord: at a grazing entry the beam
// inside a parallel slab is steeper than the line that leaves it again.
// Records one shadow ray's transmittance for the visibility AOV when the primary vertex is
// active, and returns the value unchanged (Y40).
fn note_visibility(value: vec3<f32>) -> vec3<f32> {
    if (guide_visibility_active) {
        let light = dot(clamp(value, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
        guide_visibility_sum = guide_visibility_sum + light;
        guide_visibility_count = guide_visibility_count + 1.0;
    }
    return value;
}

// The volume model (Y76): Henyey-Greenstein phase, deterministic world-space dust fBm, smooth
// spatial envelope, analytic step radiance and a soft shadow cone. `crates/final/src/volume.rs`
// is the CPU reading of the same formulas. Extinction is per millimetre here and distances are
// millimetres; the volume block converts the uniform's 1/m density once to 1/mm at its boundary
// (Y75). There is no camera transmittance: air outside a shaft leaves the surface picture alone.
fn volume_phase(cosine: f32, anisotropy: f32) -> f32 {
    let cos = clamp(select(0.0, cosine, cosine == cosine), -1.0, 1.0);
    let g = clamp(select(0.0, anisotropy, anisotropy == anisotropy), -0.9, 0.9);
    let denominator = 1.0 + g * g - 2.0 * g * cos;
    if (!(denominator > 0.0)) {
        return 0.0;
    }
    return (1.0 - g * g) / (4.0 * PI * denominator * sqrt(denominator));
}

fn volume_noise(point: vec3<f32>, scale_mm: f32) -> f32 {
    let safe_scale = max(scale_mm, 1.0);
    let q = vec3<f32>(point.x / safe_scale, point.y / safe_scale, point.z / safe_scale * 1.7);
    var sum = 0.0;
    var amplitude = 0.5;
    var frequency = 1.0;
    var norm = 0.0;
    for (var octave = 0u; octave < VOLUME_OCTAVES; octave = octave + 1u) {
        let shift = f32(octave) * 17.0;
        let p = vec3<f32>(q.x * frequency + shift, q.y * frequency + shift, q.z * frequency + shift);
        sum = sum + amplitude * value_noise(p);
        norm = norm + amplitude;
        amplitude = amplitude * 0.5;
        frequency = frequency * 2.0;
    }
    return clamp(sum / max(norm, 1.0e-6), 0.0, 1.0);
}

fn volume_density_factor(noise_value: f32, band_depth: f32) -> f32 {
    let n = clamp(select(0.0, noise_value, noise_value == noise_value), 0.0, 1.0);
    let depth = clamp(select(0.0, band_depth, band_depth == band_depth), 0.0, 1.0);
    let t = clamp((n - 0.25) / 0.5, 0.0, 1.0);
    let shaped = t * t * (3.0 - 2.0 * t);
    return (1.0 - depth) + depth * 2.0 * shaped;
}

fn volume_envelope(distance_mm: f32, height_mm: f32, falloff: f32) -> f32 {
    if (!(falloff > 0.0) || !(falloff == falloff)) {
        return 0.0;
    }
    let scale_mm = max(falloff, 0.5) * 1000.0;
    let distance = max(select(0.0, distance_mm, distance_mm == distance_mm), 0.0);
    let height = max(select(0.0, height_mm, height_mm == height_mm), 0.0);
    return clamp(exp(-distance / scale_mm) * exp(-height / (0.5 * scale_mm)), 0.0, 1.0);
}

fn volume_inscatter(
    weight: f32,
    extinction: f32,
    color: vec3<f32>,
    brightness: f32,
    phase_value: f32,
    light: vec3<f32>,
) -> vec3<f32> {
    let scale = weight * extinction * brightness * phase_value;
    if (!(scale > 0.0)) {
        return vec3<f32>(0.0);
    }
    return max(scale * color * light, vec3<f32>(0.0));
}

// A small deterministic cone of shadow directions averaged over four taps, so a shaft border is a
// smooth penumbra rather than a binary cut. `visibility` keeps the glass Fresnel/absorption and the
// opaque blocking for every tap.
fn volume_soft_visibility(point: vec3<f32>, direction: vec3<f32>, distance: f32) -> vec3<f32> {
    let frame = frame_of(direction);
    var sum = vec3<f32>(0.0);
    let offsets = array<vec2<f32>, 4>(
        vec2<f32>(1.0, 0.0),
        vec2<f32>(-1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, -1.0),
    );
    for (var tap = 0u; tap < 4u; tap = tap + 1u) {
        let offset = offsets[tap];
        let spread = frame.tangent * offset.x + frame.bitangent * offset.y;
        let tap_direction = safe_normalize(direction + spread * VOLUME_PENUMBRA);
        sum = sum + visibility(point, tap_direction, distance, false, vec3<f32>(0.0));
    }
    return sum * 0.25;
}


fn visibility(
    origin: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    inside: bool,
    absorption: vec3<f32>,
) -> vec3<f32> {
    return note_visibility(visibility_transport(origin, direction, distance, inside, absorption));
}

// The medium a shadow ray leaves a vertex through: air, or the glass the path currently sits in.
fn medium_absorption(material: Material, inside: bool) -> vec3<f32> {
    return select(vec3<f32>(0.0), material.absorption, inside);
}

// The energy table's two indices around a value in `0..=1` and the weight between them.
struct Steps {
    low: u32,
    high: u32,
    between: f32,
};

fn steps_of(value: f32) -> Steps {
    let last = ENERGY_STEPS - 1u;
    let scaled = clamp(value, 0.0, 1.0) * f32(last);
    let index = u32(clamp(floor(scaled), 0.0, f32(last)));
    var result: Steps;
    result.low = index;
    result.high = min(index + 1u, last);
    result.between = scaled - floor(scaled);
    return result;
}

fn energy_at(index: u32) -> f32 {
    return bitcast<f32>(material_data[ENERGY_BASE + min(index, 1087u)]);
}

fn energy_cell(layer: u32, row: u32, column: u32) -> f32 {
    let base = min(layer, ENERGY_ANISOTROPY_LAST) * ENERGY_LAYER_STRIDE;
    let index = base + min(row, ENERGY_STEPS - 1u) * ENERGY_STEPS + min(column, ENERGY_STEPS - 1u);
    return max(energy_at(index), 0.0);
}

fn energy_directional_layer(layer: u32, cos: f32, roughness: f32) -> f32 {
    let rows = steps_of(roughness);
    let columns = steps_of(cos);
    let near = mix(energy_cell(layer, rows.low, columns.low), energy_cell(layer, rows.low, columns.high), columns.between);
    let far = mix(energy_cell(layer, rows.high, columns.low), energy_cell(layer, rows.high, columns.high), columns.between);
    return clamp(mix(near, far, rows.between), 0.0, 1.0);
}

fn energy_average_layer(layer: u32, roughness: f32) -> f32 {
    let rows = steps_of(roughness);
    let base = min(layer, ENERGY_ANISOTROPY_LAST) * ENERGY_LAYER_STRIDE + ENERGY_STEPS * ENERGY_STEPS;
    let near = max(energy_at(base + min(rows.low, ENERGY_STEPS - 1u)), 0.0);
    let far = max(energy_at(base + min(rows.high, ENERGY_STEPS - 1u)), 0.0);
    return clamp(mix(near, far, rows.between), 0.0, 1.0);
}

fn anisotropy_steps_of(anisotropy: f32) -> Steps {
    let last = ENERGY_ANISOTROPY_LAST;
    let scaled = clamp(anisotropy, 0.0, 1.0) * f32(last);
    let index = u32(clamp(floor(scaled), 0.0, f32(last)));
    var result: Steps;
    result.low = index;
    result.high = min(index + 1u, last);
    result.between = scaled - floor(scaled);
    return result;
}

fn energy_directional(cos: f32, roughness: f32, anisotropy: f32) -> f32 {
    if (anisotropy <= 0.0) {
        return energy_directional_layer(0u, cos, roughness);
    }
    let layers = anisotropy_steps_of(anisotropy);
    let near = energy_directional_layer(layers.low, cos, roughness);
    if (layers.low == layers.high) {
        return near;
    }
    let far = energy_directional_layer(layers.high, cos, roughness);
    return clamp(mix(near, far, layers.between), 0.0, 1.0);
}

fn energy_average(roughness: f32, anisotropy: f32) -> f32 {
    if (anisotropy <= 0.0) {
        return energy_average_layer(0u, roughness);
    }
    let layers = anisotropy_steps_of(anisotropy);
    let near = energy_average_layer(layers.low, roughness);
    if (layers.low == layers.high) {
        return near;
    }
    let far = energy_average_layer(layers.high, roughness);
    return clamp(mix(near, far, layers.between), 0.0, 1.0);
}

fn luminance(colour: vec3<f32>) -> f32 {
    return 0.2126 * colour.x + 0.7152 * colour.y + 0.0722 * colour.z;
}

fn multiple_scatter_colour(f0: vec3<f32>, average_albedo: f32) -> vec3<f32> {
    let f_avg = (f0 * 20.0 + vec3<f32>(1.0)) / 21.0;
    var colour = vec3<f32>(0.0);
    for (var axis = 0u; axis < 3u; axis = axis + 1u) {
        let f = f_avg[axis];
        let denominator = 1.0 - f * (1.0 - average_albedo);
        if (abs(denominator) > 1.0e-6) {
            colour[axis] = f * f * average_albedo / denominator;
        }
    }
    return colour;
}

fn multiple_scatter_probability(f0: vec3<f32>, roughness: f32, anisotropy: f32) -> f32 {
    let average = energy_average(roughness, anisotropy);
    let colour = multiple_scatter_colour(f0, average);
    let lost = luminance(colour) * max(1.0 - average, 0.0);
    let kept = luminance(f0) * average;
    let total = lost + kept;
    if (!(total > 0.0)) {
        return 0.0;
    }
    return clamp(lost / total, 0.0, 0.999);
}

fn multiple_scatter_eval(f0: vec3<f32>, cos_o: f32, cos_i: f32, roughness: f32, anisotropy: f32) -> vec3<f32> {
    let average = energy_average(roughness, anisotropy);
    if (average >= 1.0 - 1.0e-6) {
        return vec3<f32>(0.0);
    }
    let lost = (1.0 - energy_directional(cos_o, roughness, anisotropy))
        * (1.0 - energy_directional(cos_i, roughness, anisotropy));
    if (lost <= 0.0) {
        return vec3<f32>(0.0);
    }
    return multiple_scatter_colour(f0, average) * (lost / (PI * (1.0 - average)));
}

fn interface_ratio(material: Material, inside: bool) -> f32 {
    return select(material.ior, 1.0 / material.ior, inside);
}

fn probabilities_of(material: Material, wo: vec3<f32>, inside: bool) -> Probabilities {
    var probabilities: Probabilities;
    probabilities.diffuse = 0.0;
    probabilities.subsurface = 0.0;
    probabilities.specular = 0.0;
    probabilities.completion = 0.0;
    probabilities.dielectric = 0.0;
    probabilities.sheen = 0.0;
    probabilities.coat = 0.0;
    probabilities.transmitted = 0.0;
    if (is_pane(material)) {
        // A pane is its own interface and is never a coat (ADR 0243): what is not reflected is crossed,
        // smoothly at zero roughness and about the visible normal above it.
        let reflectance = fresnel_dielectric(wo.z, interface_ratio(material, inside));
        probabilities.specular = reflectance;
        probabilities.transmitted = 1.0 - reflectance;
        return probabilities;
    }
    let metal = material.metallic;
    var multiple = 0.0;
    if (metal > 0.0) {
        multiple = multiple_scatter_probability(material.albedo, material.roughness, material.anisotropy);
    }
    // The coat takes the share of the draws its own reflectance names and leaves the base the rest.
    let coat = coat_reflectance(material, wo.z);
    let base = 1.0 - coat;
    let nonmetal = (1.0 - metal) * base;
    let spec_share = dielectric_specular(material);
    let after_spec = 1.0 - spec_share;
    let sheen = clamp(sheen_share(material), 0.0, 1.0);
    let diffuse_share = nonmetal * after_spec * (1.0 - sheen);
    let subsurface = diffuse_share * clamp(material.subsurface, 0.0, 1.0);
    probabilities.diffuse = diffuse_share - subsurface;
    probabilities.subsurface = subsurface;
    probabilities.specular = metal * (1.0 - multiple) * base;
    probabilities.completion = metal * multiple * base;
    probabilities.dielectric = nonmetal * spec_share;
    probabilities.sheen = nonmetal * after_spec * sheen;
    probabilities.coat = coat;
    return probabilities;
}

fn bsdf_eval(material: Material, wo: vec3<f32>, wi: vec3<f32>, inside: bool) -> vec3<f32> {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let alpha = alpha_of(material);
    if (is_pane(material)) {
        if (material.dispersion > 0.0) {
            return ggx_eval_dielectric_rgb(wo, wi, alpha, material, inside);
        }
        return ggx_eval_dielectric(wo, wi, alpha, interface_ratio(material, inside));
    }
    let metal = material.metallic;
    // The base is seen through the coat, so every base term carries the layer's transmittance.
    let transmittance = coat_transmittance(material, wo.z);
    let nonmetal = (1.0 - metal) * transmittance;
    let spec_share = dielectric_specular(material);
    let after_spec = 1.0 - spec_share;
    let sheen = clamp(sheen_share(material), 0.0, 1.0);
    var total = vec3<f32>(0.0);
    if (metal > 0.0) {
        if (material.anisotropy > 0.0) {
            let alphas = anisotropic_alphas(alpha, material.anisotropy);
            total = total + ggx_eval_anisotropic_metal(wo, wi, material.axis, alphas.x, alphas.y, material.albedo)
                * (metal * transmittance);
        } else {
            total = total + ggx_eval(wo, wi, alpha, material.albedo) * (metal * transmittance);
        }
        total = total + multiple_scatter_eval(material.albedo, wo.z, wi.z, material.roughness, material.anisotropy)
            * (metal * transmittance);
    }
    if (metal < 1.0) {
        let diffuse_share = nonmetal * after_spec * (1.0 - sheen);
        let scatter_share = clamp(material.subsurface, 0.0, 1.0);
        if (scatter_share <= 0.0) {
            total = total + material.albedo * (diffuse_share / PI);
        } else {
            total = total + material.albedo * (diffuse_share * (1.0 - scatter_share) / PI);
            let subsurface = subsurface_reflectance(material.albedo, material.absorption, material.subsurface_radius);
            total = total + subsurface * (diffuse_share * scatter_share / PI);
        }
        if (spec_share > 0.0) {
            total = total + ggx_eval_dielectric(wo, wi, alpha, material.ior) * material.specular * nonmetal;
        }
        if (sheen > 0.0) {
            let weight = sheen_weight(material, wo.z) * sheen_weight(material, wi.z);
            total = total + material.sheen_tint * (sheen * weight * nonmetal / PI);
        }
    }
    // The coat's own reflection, at its own width and with one Fresnel for the whole event.
    if (material.coat_weight > 0.0) {
        let reflectance = coat_reflectance_rgb(material, wo.z);
        if (material.coat_anisotropy > 0.0) {
            let alphas = anisotropic_alphas(coat_alpha_of(material), material.coat_anisotropy);
            total = total + ggx_eval_anisotropic_constant(
                wo, wi, material.axis, alphas.x, alphas.y, reflectance,
            );
        } else {
            total = total + ggx_eval_constant(wo, wi, coat_alpha_of(material), reflectance);
        }
    }
    return total;
}

// The surface response with one light's diffuse and specular factors applied (Y99); a neutral
// pair calls `bsdf_eval` so the legacy path stays byte-identical.
fn bsdf_eval_factored(
    material: Material,
    wo: vec3<f32>,
    wi: vec3<f32>,
    inside: bool,
    diffuse_factor: f32,
    specular_factor: f32,
) -> vec3<f32> {
    if (diffuse_factor == 1.0 && specular_factor == 1.0) {
        return bsdf_eval(material, wo, wi, inside);
    }
    let parts = bsdf_eval_parts(material, wo, wi, inside);
    return parts.diffuse * clamp(diffuse_factor, 0.0, 1.0)
        + parts.specular * clamp(specular_factor, 0.0, 1.0);
}

struct BsdfParts {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
};

fn bsdf_eval_parts(material: Material, wo: vec3<f32>, wi: vec3<f32>, inside: bool) -> BsdfParts {
    var parts = BsdfParts(vec3<f32>(0.0), vec3<f32>(0.0));
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return parts;
    }
    let alpha = alpha_of(material);
    if (is_pane(material)) {
        if (material.dispersion > 0.0) {
            parts.specular = ggx_eval_dielectric_rgb(wo, wi, alpha, material, inside);
        } else {
            parts.specular = ggx_eval_dielectric(wo, wi, alpha, interface_ratio(material, inside));
        }
        return parts;
    }
    let metal = material.metallic;
    let transmittance = coat_transmittance(material, wo.z);
    let nonmetal = (1.0 - metal) * transmittance;
    let spec_share = dielectric_specular(material);
    let after_spec = 1.0 - spec_share;
    let sheen = clamp(sheen_share(material), 0.0, 1.0);
    if (metal > 0.0) {
        if (material.anisotropy > 0.0) {
            let alphas = anisotropic_alphas(alpha, material.anisotropy);
            parts.specular = parts.specular
                + ggx_eval_anisotropic_metal(wo, wi, material.axis, alphas.x, alphas.y, material.albedo)
                    * (metal * transmittance);
        } else {
            parts.specular = parts.specular + ggx_eval(wo, wi, alpha, material.albedo) * (metal * transmittance);
        }
        parts.specular = parts.specular
            + multiple_scatter_eval(material.albedo, wo.z, wi.z, material.roughness, material.anisotropy)
                * (metal * transmittance);
    }
    if (metal < 1.0) {
        let diffuse_share = nonmetal * after_spec * (1.0 - sheen);
        let scatter_share = clamp(material.subsurface, 0.0, 1.0);
        if (scatter_share <= 0.0) {
            parts.diffuse = parts.diffuse + material.albedo * (diffuse_share / PI);
        } else {
            parts.diffuse = parts.diffuse + material.albedo * (diffuse_share * (1.0 - scatter_share) / PI);
            let subsurface = subsurface_reflectance(material.albedo, material.absorption, material.subsurface_radius);
            parts.diffuse = parts.diffuse + subsurface * (diffuse_share * scatter_share / PI);
        }
        if (spec_share > 0.0) {
            parts.specular = parts.specular
                + ggx_eval_dielectric(wo, wi, alpha, material.ior) * material.specular * nonmetal;
        }
        if (sheen > 0.0) {
            let weight = sheen_weight(material, wo.z) * sheen_weight(material, wi.z);
            parts.specular = parts.specular + material.sheen_tint * (sheen * weight * nonmetal / PI);
        }
    }
    if (material.coat_weight > 0.0) {
        let reflectance = coat_reflectance_rgb(material, wo.z);
        if (material.coat_anisotropy > 0.0) {
            let alphas = anisotropic_alphas(coat_alpha_of(material), material.coat_anisotropy);
            parts.specular = parts.specular
                + ggx_eval_anisotropic_constant(wo, wi, material.axis, alphas.x, alphas.y, reflectance);
        } else {
            parts.specular = parts.specular
                + ggx_eval_constant(wo, wi, coat_alpha_of(material), reflectance);
        }
    }
    return parts;
}

// The mixture density of the surface's continuous lobes at `(wo, wi)`, which is `bsdf::pdf`.
//
// A light sample is taken with this weight: the path it finds could also have been found by a sample
// of the surface, so the two strategies share it instead of counting it twice. Only the lobes above the
// surface are in the sum: a pane's transmitted beam crosses below, and the density of the direction
// `sample_bsdf` draws there is what the scatter carries.
fn bsdf_pdf(material: Material, wo: vec3<f32>, wi: vec3<f32>, inside: bool) -> f32 {
    if (wo.z <= 0.0 || wi.z <= 0.0) {
        return 0.0;
    }
    let alpha = alpha_of(material);
    let probabilities = probabilities_of(material, wo, inside);
    let cosine = (probabilities.diffuse + probabilities.subsurface + probabilities.completion + probabilities.sheen)
        * wi.z / PI;
    var metal_pdf = (probabilities.specular + probabilities.dielectric) * ggx_pdf(wo, wi, alpha);
    if (is_pane(material)) {
        metal_pdf = probabilities.specular * ggx_pdf_heitz(wo, wi, alpha);
    }
    if (material.metallic > 0.0 && material.anisotropy > 0.0) {
        let alphas = anisotropic_alphas(alpha, material.anisotropy);
        metal_pdf = probabilities.specular * ggx_pdf_anisotropic(wo, wi, material.axis, alphas.x, alphas.y)
            + probabilities.dielectric * ggx_pdf(wo, wi, alpha);
    }
    var coat_pdf = probabilities.coat * ggx_pdf(wo, wi, coat_alpha_of(material));
    if (material.coat_anisotropy > 0.0) {
        let alphas = anisotropic_alphas(coat_alpha_of(material), material.coat_anisotropy);
        coat_pdf = probabilities.coat * ggx_pdf_anisotropic(wo, wi, material.axis, alphas.x, alphas.y);
    }
    let density = metal_pdf + coat_pdf + cosine;
    if (!(density > 0.0)) {
        return 0.0;
    }
    return density;
}

fn sample_cosine(u: vec2<f32>) -> vec3<f32> {
    let radius = sqrt(u.x);
    let phi = 2.0 * PI * u.y;
    return safe_normalize(vec3<f32>(radius * cos(phi), radius * sin(phi), sqrt(max(0.0, 1.0 - u.x))));
}

fn sample_pane_dispersed(material: Material, wo: vec3<f32>, u: vec2<f32>, pick: f32, inside: bool) -> Scatter {
    var scatter: Scatter;
    scatter.valid = false;
    scatter.direction = vec3<f32>(0.0);
    scatter.weight = vec3<f32>(0.0);
    scatter.pdf = 0.0;
    scatter.transmitted = false;
    scatter.lobe = 0u;
    scatter.channel = material.channel;
    let alpha = alpha_of(material);
    let probabilities = probabilities_of(material, wo, inside);
    let reflected = pick < probabilities.specular;
    var channel = material.channel;
    var factor = 1.0;
    if (channel >= 3u) {
        var relative = 0.0;
        if (reflected) {
            relative = pick / max(probabilities.specular, 1.0e-9);
        } else {
            relative = (pick - probabilities.specular) / max(probabilities.transmitted, 1.0e-9);
        }
        channel = u32(clamp(floor(relative * 3.0), 0.0, 2.0));
        factor = 3.0;
    }
    scatter.channel = channel;
    let ratio = interface_ratio_channel(material, inside, channel);
    if (reflected) {
        let h = sample_visible_normal_heitz(wo, alpha, u);
        let dot_oh = dot(wo, h);
        if (dot_oh <= 0.0) {
            return scatter;
        }
        let wi = h * (2.0 * dot_oh) - wo;
        if (wi.z <= 0.0) {
            return scatter;
        }
        let reflectance = fresnel_dielectric(clamp(dot_oh, 0.0, 1.0), ratio);
        let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda_(wo.z, alpha));
        let value = factor * reflectance * keep / max(probabilities.specular, 1.0e-9);
        var weight = vec3<f32>(0.0);
        if (channel == 0u) {
            weight.x = value;
        } else if (channel == 1u) {
            weight.y = value;
        } else {
            weight.z = value;
        }
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = weight;
        scatter.lobe = 1u;
        scatter.pdf = probabilities.specular * ggx_pdf_heitz(wo, wi, alpha);
        return scatter;
    }
    if (!(probabilities.transmitted > 0.0)) {
        return scatter;
    }
    let transmission = material.transmission;
    if (material.roughness <= 0.0) {
        let wi = refract(wo, ratio);
        let value = factor * transmission * ratio * ratio;
        var weight = vec3<f32>(0.0);
        if (channel == 0u) {
            weight.x = value;
        } else if (channel == 1u) {
            weight.y = value;
        } else {
            weight.z = value;
        }
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = weight;
        scatter.lobe = 2u;
        scatter.pdf = max(probabilities.transmitted, 1.0e-9);
        scatter.transmitted = true;
        return scatter;
    }
    let h = sample_visible_normal_heitz(wo, alpha, u);
    let cos_h = dot(wo, h);
    if (cos_h <= 0.0) {
        return scatter;
    }
    let wi = refract_about(wo, h, ratio);
    if (dot(wi, wi) <= 0.0 || wi.z >= 0.0) {
        return scatter;
    }
    let crossing = 1.0 - fresnel_dielectric(clamp(cos_h, 0.0, 1.0), ratio);
    if (!(crossing > 0.0)) {
        return scatter;
    }
    let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda_(wo.z, alpha));
    let value = factor * transmission * crossing * ratio * ratio * keep / max(probabilities.transmitted, 1.0e-9);
    var weight = vec3<f32>(0.0);
    if (channel == 0u) {
        weight.x = value;
    } else if (channel == 1u) {
        weight.y = value;
    } else {
        weight.z = value;
    }
    scatter.valid = true;
    scatter.direction = wi;
    scatter.weight = weight;
    scatter.lobe = 2u;
    scatter.pdf = probabilities.transmitted * transmission_pdf(wo, wi, alpha, ratio);
    scatter.transmitted = true;
    return scatter;
}

fn sample_bsdf(material: Material, wo: vec3<f32>, u: vec2<f32>, pick: f32, inside: bool) -> Scatter {
    var scatter: Scatter;
    scatter.valid = false;
    scatter.direction = vec3<f32>(0.0);
    scatter.weight = vec3<f32>(0.0);
    scatter.pdf = 0.0;
    scatter.transmitted = false;
    scatter.lobe = 0u;
    scatter.channel = material.channel;
    if (wo.z <= 0.0 || pick < 0.0 || pick >= 1.0) {
        return scatter;
    }
    let alpha = alpha_of(material);
    let probabilities = probabilities_of(material, wo, inside);
    if (is_pane(material)) {
        if (material.dispersion > 0.0) {
            return sample_pane_dispersed(material, wo, u, pick, inside);
        }
        let ratio = interface_ratio(material, inside);
        if (pick < probabilities.specular) {
            let h = sample_visible_normal_heitz(wo, alpha, u);
            let dot_oh = dot(wo, h);
            if (dot_oh <= 0.0) {
                return scatter;
            }
            let wi = h * (2.0 * dot_oh) - wo;
            if (wi.z <= 0.0) {
                return scatter;
            }
            let reflectance = fresnel_dielectric(clamp(dot_oh, 0.0, 1.0), ratio);
            let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda_(wo.z, alpha));
            scatter.valid = true;
            scatter.direction = wi;
            scatter.weight = vec3<f32>(reflectance * keep / max(probabilities.specular, 1.0e-9));
            scatter.lobe = 1u;
            scatter.pdf = probabilities.specular * ggx_pdf_heitz(wo, wi, alpha);
            return scatter;
        }
        if (probabilities.transmitted <= 0.0) {
            return scatter;
        }
        // A clear pane keeps the smooth beam it always had: a roughness of zero draws no normal, so the
        // picture is yesterday's, sample for sample (ADR 0243 keeps a pane off the coat's path).
        if (material.roughness <= 0.0) {
            let wi = refract(wo, ratio);
            scatter.valid = true;
            scatter.direction = wi;
            scatter.weight = vec3<f32>(material.transmission * ratio * ratio);
            scatter.lobe = 2u;
            scatter.pdf = max(probabilities.transmitted, 1.0e-9);
            scatter.transmitted = true;
            return scatter;
        }
        // A frosted pane meets the same visible normal the reflection lobe draws and refracts about it
        // (Walter et al. 2007, §4): the weight is the face's Fresnel over the split's own, its `eta²`
        // radiance gain and the microfacet's `G2 / G1`, because the Jacobian of the refraction cancels
        // against the density the normal is drawn with. A facet past the critical angle crosses nothing.
        let h = sample_visible_normal_heitz(wo, alpha, u);
        let cos_h = dot(wo, h);
        if (cos_h <= 0.0) {
            return scatter;
        }
        let wi = refract_about(wo, h, ratio);
        if (dot(wi, wi) <= 0.0 || wi.z >= 0.0) {
            return scatter;
        }
        let crossing = 1.0 - fresnel_dielectric(clamp(cos_h, 0.0, 1.0), ratio);
        if (!(crossing > 0.0)) {
            return scatter;
        }
        let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda_(wo.z, alpha));
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = vec3<f32>(material.transmission * crossing * ratio * ratio * keep / max(probabilities.transmitted, 1.0e-9));
        scatter.lobe = 2u;
        scatter.pdf = probabilities.transmitted * transmission_pdf(wo, wi, alpha, ratio);
        scatter.transmitted = true;
        return scatter;
    }
    let metal = material.metallic;
    // The shares the base lobes are drawn from before the coat takes its own: the transmittance
    // scales a lobe's value and its draw probability alike, so it cancels out of `f |cos| / pdf`
    // and only decides how often the lobe is drawn.
    var multiple = 0.0;
    if (metal > 0.0) {
        multiple = multiple_scatter_probability(material.albedo, material.roughness, material.anisotropy);
    }
    let after_spec = max(1.0 - dielectric_specular(material), 1.0e-9);
    if (pick < probabilities.diffuse) {
        let wi = sample_cosine(u);
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = material.albedo * (1.0 - metal);
        scatter.lobe = 0u;
        scatter.pdf = probabilities.diffuse * wi.z / PI;
        return scatter;
    }
    let after_diffuse = probabilities.diffuse + probabilities.subsurface;
    if (probabilities.subsurface > 0.0 && pick < after_diffuse) {
        let wi = sample_cosine(u);
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = subsurface_reflectance(material.albedo, material.absorption, material.subsurface_radius);
        scatter.lobe = 0u;
        scatter.pdf = probabilities.subsurface * wi.z / PI;
        return scatter;
    }
    if (pick < after_diffuse + probabilities.completion) {
        let wi = sample_cosine(u);
        let value = multiple_scatter_eval(material.albedo, wo.z, wi.z, material.roughness, material.anisotropy);
        let share = metal * multiple;
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = value * (PI / max(share, 1.0e-9));
        scatter.lobe = 1u;
        scatter.pdf = probabilities.completion * wi.z / PI;
        return scatter;
    }
    if (pick < after_diffuse + probabilities.completion + probabilities.sheen) {
        let wi = sample_cosine(u);
        let weight = sheen_weight(material, wo.z) * sheen_weight(material, wi.z);
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = material.sheen_tint * (weight / after_spec);
        scatter.lobe = 0u;
        scatter.pdf = probabilities.sheen * wi.z / PI;
        return scatter;
    }
    if (pick < after_diffuse + probabilities.completion + probabilities.sheen + probabilities.dielectric) {
        let bounded = sample_bounded_vndf(wo, alpha, alpha, u);
        let h = bounded.xyz;
        let dot_oh = dot(wo, h);
        if (dot_oh <= 0.0) {
            return scatter;
        }
        let wi = h * (2.0 * dot_oh) - wo;
        if (wi.z <= 0.0) {
            return scatter;
        }
        let fresnel = fresnel_dielectric(clamp(dot_oh, 0.0, 1.0), max(material.ior, 1.0)) * material.specular;
        let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda_(wo.z, alpha));
        let share = max(dielectric_specular(material), 1.0e-9);
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = vec3<f32>(fresnel * keep * bounded.w / share);
        scatter.lobe = 1u;
        scatter.pdf = probabilities.dielectric * ggx_pdf(wo, wi, alpha);
        return scatter;
    }
    let coat_turn = after_diffuse
        + probabilities.completion
        + probabilities.sheen
        + probabilities.dielectric
        + probabilities.specular;
    if (probabilities.coat > 0.0 && pick >= coat_turn) {
        // The layer's own reflection, at its own width: the same visible-normal draw and the same
        // masking the conductor uses, weighted by the layer's Fresnel and the share it covers.
        let coat_alpha = coat_alpha_of(material);
        var bounded = sample_bounded_vndf(wo, coat_alpha, coat_alpha, u);
        if (material.coat_anisotropy > 0.0) {
            let alphas = anisotropic_alphas(coat_alpha, material.coat_anisotropy);
            bounded = sample_bounded_visible_normal_anisotropic(wo, material.axis, alphas.x, alphas.y, u);
        }
        let h = bounded.xyz;
        let dot_oh = dot(wo, h);
        if (dot_oh <= 0.0) {
            return scatter;
        }
        let wi = h * (2.0 * dot_oh) - wo;
        if (wi.z <= 0.0) {
            return scatter;
        }
        var keep = masking(wo.z, wi.z, coat_alpha) * (1.0 + lambda_(wo.z, coat_alpha));
        var pdf = probabilities.coat * ggx_pdf(wo, wi, coat_alpha);
        if (material.coat_anisotropy > 0.0) {
            let alphas = anisotropic_alphas(coat_alpha, material.coat_anisotropy);
            keep = anisotropic_keep(wo, wi, material.axis, alphas.x, alphas.y);
            pdf = probabilities.coat * ggx_pdf_anisotropic(wo, wi, material.axis, alphas.x, alphas.y);
        }
        let reflectance = coat_reflectance_rgb(material, wo.z);
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = reflectance * (keep * bounded.w / max(probabilities.coat, 1.0e-9));
        scatter.lobe = 1u;
        scatter.pdf = pdf;
        return scatter;
    }
    if (material.anisotropy > 0.0) {
        let alphas = anisotropic_alphas(alpha, material.anisotropy);
        let bounded = sample_bounded_visible_normal_anisotropic(wo, material.axis, alphas.x, alphas.y, u);
        let h = bounded.xyz;
        let dot_oh = dot(wo, h);
        if (dot_oh <= 0.0) {
            return scatter;
        }
        let wi = h * (2.0 * dot_oh) - wo;
        if (wi.z <= 0.0) {
            return scatter;
        }
        let fresnel = fresnel_schlick(clamp(dot_oh, 0.0, 1.0), material.albedo);
        let keep = anisotropic_keep(wo, wi, material.axis, alphas.x, alphas.y);
        let base = metal * (1.0 - multiple);
        scatter.valid = true;
        scatter.direction = wi;
        scatter.weight = fresnel * (keep * bounded.w * metal / max(base, 1.0e-9));
        scatter.lobe = 1u;
        scatter.pdf = probabilities.specular * ggx_pdf_anisotropic(wo, wi, material.axis, alphas.x, alphas.y);
        return scatter;
    }
    let bounded = sample_bounded_vndf(wo, alpha, alpha, u);
    let h = bounded.xyz;
    let dot_oh = dot(wo, h);
    if (dot_oh <= 0.0) {
        return scatter;
    }
    let wi = h * (2.0 * dot_oh) - wo;
    if (wi.z <= 0.0) {
        return scatter;
    }
    let fresnel = fresnel_schlick(clamp(dot_oh, 0.0, 1.0), material.albedo);
    let keep = masking(wo.z, wi.z, alpha) * (1.0 + lambda_(wo.z, alpha));
    let base = metal * (1.0 - multiple);
    scatter.valid = true;
    scatter.direction = wi;
    scatter.weight = fresnel * (keep * bounded.w * metal / max(base, 1.0e-9));
    scatter.lobe = 1u;
    scatter.pdf = probabilities.specular * ggx_pdf(wo, wi, alpha);
    return scatter;
}

// ---------------------------------------------------------------------------------------------------
// The lights: `light.rs`.
// ---------------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------------
// The environment, sky and photometry tables (Y32).
// ---------------------------------------------------------------------------------------------------

struct EnvironmentSample {
    valid: bool,
    direction: vec3<f32>,
    radiance: vec3<f32>,
    pdf: f32,
};

fn data_f32(index: u32) -> f32 {
    return bitcast<f32>(scene_data[index]);
}

fn environment_uv(direction: vec3<f32>) -> vec2<f32> {
    let unit = safe_normalize(direction);
    let rotation = camera.environment_map.x;
    let cr = cos(rotation);
    let sr = sin(rotation);
    let x = unit.x * cr - unit.y * sr;
    let y = unit.x * sr + unit.y * cr;
    let u = 0.5 + atan2(y, x) / (2.0 * PI);
    let v = acos(clamp(unit.z, -1.0, 1.0)) / PI;
    return vec2<f32>(u, v);
}

fn environment_direction(u: f32, v: f32) -> vec3<f32> {
    let theta = v * PI;
    let phi = (u - 0.5) * 2.0 * PI;
    let st = sin(theta);
    let local = vec3<f32>(st * cos(phi), st * sin(phi), cos(theta));
    let rotation = camera.environment_map.x;
    let cr = cos(rotation);
    let sr = sin(rotation);
    return vec3<f32>(local.x * cr + local.y * sr, -local.x * sr + local.y * cr, local.z);
}

fn environment_texel(index: u32) -> vec3<f32> {
    let base = camera.environment_map_info.x + index * 3u;
    return vec3<f32>(data_f32(base), data_f32(base + 1u), data_f32(base + 2u));
}

fn wrapped_index(value: i32, size: u32) -> u32 {
    let s = i32(size);
    let remainder = value % s;
    return u32(select(remainder + s, remainder, remainder >= 0));
}

fn clamped_index(value: f32, size: u32) -> u32 {
    return u32(clamp(value, 0.0, f32(size) - 1.0));
}

fn environment_bilinear(u: f32, v: f32) -> vec3<f32> {
    let width = camera.environment_map_info.y;
    let height = camera.environment_map_info.z;
    if (width == 0u || height == 0u) {
        return vec3<f32>(0.0);
    }
    let wf = f32(width);
    let hf = f32(height);
    let x = fract(u) * wf - 0.5;
    let y = clamp(v, 0.0, 1.0) * hf - 0.5;
    let xf = floor(x);
    let yf = floor(y);
    let tx = x - xf;
    let ty = y - yf;
    let x0 = wrapped_index(i32(xf), width);
    let x1 = wrapped_index(i32(xf) + 1, width);
    let y0 = clamped_index(yf, height);
    let y1 = clamped_index(yf + 1.0, height);
    let c00 = environment_texel(y0 * width + x0);
    let c10 = environment_texel(y0 * width + x1);
    let c01 = environment_texel(y1 * width + x0);
    let c11 = environment_texel(y1 * width + x1);
    let top = mix(c00, c10, tx);
    let bottom = mix(c01, c11, tx);
    return mix(top, bottom, ty);
}

fn sky_dome_radiance(direction: vec3<f32>) -> vec3<f32> {
    if (camera.sky_zenith.w < 0.5) {
        return vec3<f32>(0.0);
    }
    let unit = safe_normalize(direction);
    if (unit.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let theta = acos(clamp(unit.z, -1.0, 1.0));
    let horizon = 1.0 + 0.35 * theta / (PI * 0.5);
    let cos_gamma = max(dot(unit, safe_normalize(camera.sky_sun.xyz)), 0.0);
    let sun_side = (1.0 + 0.6 * cos_gamma * cos_gamma) / 1.6;
    return camera.sky_zenith.xyz * (horizon * sun_side);
}

fn environment_radiance(direction: vec3<f32>) -> vec3<f32> {
    if (camera.environment_map.z > 0.5) {
        let uv = environment_uv(direction);
        return environment_bilinear(uv.x, uv.y) * camera.environment_map.y;
    }
    if (camera.sky_zenith.w > 0.5) {
        return sky_dome_radiance(direction);
    }
    return camera.environment.xyz;
}

fn environment_pdf(direction: vec3<f32>) -> f32 {
    let count = camera.environment_alias.x;
    let width = camera.environment_map_info.y;
    let height = camera.environment_map_info.z;
    if (camera.environment_map.z < 0.5 || count == 0u || width == 0u || height == 0u) {
        return 0.0;
    }
    let uv = environment_uv(direction);
    let u = fract(uv.x);
    let v = clamp(uv.y, 0.0, 0.999999);
    let tx = min(u32(u * f32(width)), width - 1u);
    let ty = min(u32(v * f32(height)), height - 1u);
    let index = ty * width + tx;
    let base = camera.environment_map_info.w + index * camera.environment_alias.y;
    let share = data_f32(base + 2u);
    let sin_theta = max(sin(v * PI), 0.0);
    let texel_solid = 2.0 * PI * PI * sin_theta / (f32(width) * f32(height));
    if (!(texel_solid > 1.0e-12) || !(share > 0.0)) {
        return 0.0;
    }
    return share / texel_solid;
}

fn sample_environment_map(pick: vec2<f32>, jitter: vec2<f32>) -> EnvironmentSample {
    var sample: EnvironmentSample;
    sample.valid = false;
    sample.direction = vec3<f32>(0.0);
    sample.radiance = vec3<f32>(0.0);
    sample.pdf = 0.0;
    let count = camera.environment_alias.x;
    let width = camera.environment_map_info.y;
    let height = camera.environment_map_info.z;
    if (camera.environment_map.z < 0.5 || count == 0u || width == 0u || height == 0u) {
        return sample;
    }
    let scaled = clamp(pick.x, 0.0, 1.0) * f32(count);
    let column = min(u32(scaled), count - 1u);
    let column_base = camera.environment_map_info.w + column * camera.environment_alias.y;
    let threshold = data_f32(column_base);
    var index = column;
    if ((scaled - f32(column)) >= threshold) {
        index = scene_data[column_base + 1u];
    }
    if (index >= count) {
        return sample;
    }
    let chosen_base = camera.environment_map_info.w + index * camera.environment_alias.y;
    let share = data_f32(chosen_base + 2u);
    let tx = index % width;
    let ty = index / width;
    let u = (f32(tx) + clamp(jitter.x, 0.0, 1.0)) / f32(width);
    let v = (f32(ty) + clamp(jitter.y, 0.0, 1.0)) / f32(height);
    let sin_theta = max(sin(v * PI), 0.0);
    let texel_solid = 2.0 * PI * PI * sin_theta / (f32(width) * f32(height));
    if (!(texel_solid > 1.0e-12) || !(share > 0.0)) {
        return sample;
    }
    sample.valid = true;
    sample.direction = environment_direction(u, v);
    sample.radiance = environment_bilinear(u, v) * camera.environment_map.y;
    sample.pdf = share / texel_solid;
    return sample;
}

// Reads one IES profile from the shared data and returns the candela weight of a local direction,
// normalised by the table's mean over the sphere (a point light) or the emitting hemisphere (a
// rectangular light) so the lamp's watts stay its own.
fn ies_weight(start: u32, direction_local: vec3<f32>, hemisphere: bool) -> f32 {
    if (start == 0u) {
        return 1.0;
    }
    let nv = scene_data[start];
    let nh = scene_data[start + 1u];
    if (nv == 0u || nh == 0u || nv > 256u || nh > 256u) {
        return 1.0;
    }
    let mean = data_f32(start + select(2u, 3u, hemisphere));
    if (!(mean > 0.0)) {
        return 0.0;
    }
    let unit = safe_normalize(direction_local);
    let vertical = acos(clamp(-unit.z, -1.0, 1.0)) * (180.0 / PI);
    var azimuth = atan2(unit.y, unit.x) * (180.0 / PI);
    azimuth = azimuth - floor(azimuth / 360.0) * 360.0;
    let vbase = start + 4u;
    let hbase = vbase + nv;
    let cbase = hbase + nh;
    var v0 = 0u;
    var v1 = 0u;
    var tv = 0.0;
    if (nv == 1u) {
        if (abs(vertical - data_f32(vbase)) > 0.5) {
            return 0.0;
        }
    } else {
        let first_v = data_f32(vbase);
        let last_v = data_f32(vbase + nv - 1u);
        if (vertical < first_v || vertical > last_v) {
            return 0.0;
        }
        var upper = 0u;
        for (var i = 0u; i < nv; i = i + 1u) {
            if (data_f32(vbase + i) <= vertical) {
                upper = i + 1u;
            }
        }
        if (upper == 0u) {
            v0 = 0u;
            v1 = min(1u, nv - 1u);
        } else if (upper >= nv) {
            v0 = nv - 2u;
            v1 = nv - 1u;
            tv = 1.0;
        } else {
            v0 = upper - 1u;
            v1 = upper;
            let a = data_f32(vbase + v0);
            let b = data_f32(vbase + v1);
            tv = select(0.0, clamp((vertical - a) / (b - a), 0.0, 1.0), b > a);
        }
    }
    var h0 = 0u;
    var h1 = 0u;
    var th = 0.0;
    if (nh > 1u) {
        let first_h = data_f32(hbase);
        let last_h = data_f32(hbase + nh - 1u);
        let wraps = first_h <= 1.0e-6 && abs(last_h - 360.0) <= 1.0e-3;
        var angle = azimuth;
        if (wraps && angle < first_h) {
            angle = angle + 360.0;
        }
        if (!wraps && angle < first_h) {
            h0 = 0u;
            h1 = 1u;
            th = 0.0;
        } else if (!wraps && angle > last_h) {
            h0 = nh - 2u;
            h1 = nh - 1u;
            th = 1.0;
        } else {
            var upper = 0u;
            for (var j = 0u; j < nh; j = j + 1u) {
                if (data_f32(hbase + j) <= angle) {
                    upper = j + 1u;
                }
            }
            if (upper == 0u) {
                h0 = 0u;
                h1 = 1u;
                th = 0.0;
            } else if (upper >= nh) {
                if (wraps) {
                    h0 = nh - 1u;
                    h1 = 0u;
                    let a = last_h;
                    let b = first_h + 360.0;
                    th = select(0.0, clamp((angle - a) / (b - a), 0.0, 1.0), b > a);
                } else {
                    h0 = nh - 2u;
                    h1 = nh - 1u;
                    th = 1.0;
                }
            } else {
                h0 = upper - 1u;
                h1 = upper;
                let a = data_f32(hbase + h0);
                let b = data_f32(hbase + h1);
                th = select(0.0, clamp((angle - a) / (b - a), 0.0, 1.0), b > a);
            }
        }
    }
    let low = mix(data_f32(cbase + v0 * nh + h0), data_f32(cbase + v0 * nh + h1), th);
    let high = mix(data_f32(cbase + v1 * nh + h0), data_f32(cbase + v1 * nh + h1), th);
    let candela = mix(low, high, tv);
    return candela / mean;
}

fn rotate_inverse(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let axis = -q.xyz;
    return v + 2.0 * cross(axis, cross(axis, v) + q.w * v);
}

fn point_entry(index: u32) -> u32 {
    return camera.light_tables.x + index * POINT_LIGHT_WORDS;
}

fn point_position_at(index: u32) -> vec3<f32> {
    let base = point_entry(index);
    return vec3<f32>(data_f32(base), data_f32(base + 1u), data_f32(base + 2u));
}

fn point_colour_at(index: u32) -> vec4<f32> {
    let base = point_entry(index);
    return vec4<f32>(data_f32(base + 4u), data_f32(base + 5u), data_f32(base + 6u), data_f32(base + 7u));
}

fn point_direction_at(index: u32) -> vec4<f32> {
    let base = point_entry(index);
    return vec4<f32>(data_f32(base + 8u), data_f32(base + 9u), data_f32(base + 10u), data_f32(base + 11u));
}

fn point_spot_at(index: u32) -> vec4<f32> {
    let base = point_entry(index);
    return vec4<f32>(data_f32(base + 12u), data_f32(base + 13u), data_f32(base + 14u), data_f32(base + 15u));
}

fn point_factors_at(index: u32) -> vec3<f32> {
    let base = point_entry(index);
    return vec3<f32>(data_f32(base + 16u), data_f32(base + 17u), data_f32(base + 18u));
}

fn point_cast_shadow(index: u32) -> bool {
    return scene_data[point_entry(index) + 20u] != 0u;
}

fn point_ies_offset(index: u32) -> u32 {
    return scene_data[point_entry(index) + 21u];
}

fn point_ies_frame(index: u32) -> vec4<f32> {
    let base = point_entry(index);
    return vec4<f32>(data_f32(base + 24u), data_f32(base + 25u), data_f32(base + 26u), data_f32(base + 27u));
}

fn point_mix_of(index: u32) -> u32 {
    if (index < 32u) {
        return camera.point_mix[index / 4u][index % 4u];
    }
    return 0u;
}

fn point_alias_probability(index: u32) -> f32 {
    return data_f32(camera.light_tables.y + index * ALIAS_ENTRY_WORDS);
}

fn point_alias_index(index: u32) -> u32 {
    return scene_data[camera.light_tables.y + index * ALIAS_ENTRY_WORDS + 1u];
}

fn point_alias_share(index: u32) -> f32 {
    return data_f32(camera.light_tables.y + index * ALIAS_ENTRY_WORDS + 2u);
}

fn area_entry(index: u32) -> u32 {
    return camera.light_tables.z + index * AREA_LIGHT_WORDS;
}

fn area_origin_at(index: u32) -> vec3<f32> {
    let base = area_entry(index);
    return vec3<f32>(data_f32(base), data_f32(base + 1u), data_f32(base + 2u));
}

fn area_width_at(index: u32) -> vec3<f32> {
    let base = area_entry(index);
    return vec3<f32>(data_f32(base + 4u), data_f32(base + 5u), data_f32(base + 6u));
}

fn area_height_at(index: u32) -> vec3<f32> {
    let base = area_entry(index);
    return vec3<f32>(data_f32(base + 8u), data_f32(base + 9u), data_f32(base + 10u));
}

fn area_radiance_at(index: u32) -> vec4<f32> {
    let base = area_entry(index);
    return vec4<f32>(data_f32(base + 12u), data_f32(base + 13u), data_f32(base + 14u), data_f32(base + 15u));
}

fn area_form_at(index: u32) -> u32 {
    return scene_data[area_entry(index) + 20u];
}

fn area_cast_shadow(index: u32) -> bool {
    return scene_data[area_entry(index) + 21u] != 0u;
}

fn area_ies_offset(index: u32) -> u32 {
    return scene_data[area_entry(index) + 23u];
}

fn area_spread_at(index: u32) -> f32 {
    return data_f32(area_entry(index) + 24u);
}

fn area_portal_base(index: u32) -> u32 {
    return scene_data[area_entry(index) + 25u];
}

fn area_portal_count(index: u32) -> u32 {
    return scene_data[area_entry(index) + 26u];
}

fn area_portal_area(index: u32) -> f32 {
    return bitcast<f32>(scene_data[area_entry(index) + 27u]);
}

fn area_mix_of(index: u32) -> u32 {
    if (index < 32u) {
        return camera.area_mix[index / 4u][index % 4u];
    }
    return 0u;
}

fn area_alias_probability(index: u32) -> f32 {
    return data_f32(camera.light_tables.w + index * ALIAS_ENTRY_WORDS);
}

fn area_alias_index(index: u32) -> u32 {
    return scene_data[camera.light_tables.w + index * ALIAS_ENTRY_WORDS + 1u];
}

fn area_alias_share(index: u32) -> f32 {
    return data_f32(camera.light_tables.w + index * ALIAS_ENTRY_WORDS + 2u);
}

fn sun_entry(index: u32) -> u32 {
    return camera.sun_table.x + index * SUN_LIGHT_WORDS;
}

fn sun_direction_at(index: u32) -> vec4<f32> {
    let base = sun_entry(index);
    return vec4<f32>(data_f32(base), data_f32(base + 1u), data_f32(base + 2u), data_f32(base + 3u));
}

fn sun_colour_at(index: u32) -> vec3<f32> {
    let base = sun_entry(index);
    return vec3<f32>(data_f32(base + 4u), data_f32(base + 5u), data_f32(base + 6u));
}

fn sun_factors_at(index: u32) -> vec3<f32> {
    let base = sun_entry(index);
    return vec3<f32>(data_f32(base + 8u), data_f32(base + 9u), data_f32(base + 10u));
}

fn sun_cast_shadow(index: u32) -> bool {
    return scene_data[sun_entry(index) + 12u] != 0u;
}

fn sun_mix_of(index: u32) -> u32 {
    if (index < 32u) {
        return camera.sun_mix[index / 4u][index % 4u];
    }
    return 0u;
}

fn point_ies_weight(index: u32, light_to_surface: vec3<f32>) -> f32 {
    let slot = point_ies_offset(index);
    if (slot == 0u) {
        return 1.0;
    }
    let frame = point_ies_frame(index);
    return ies_weight(slot, rotate_inverse(frame, light_to_surface), false);
}

// How much of a point or spot light passes its cone toward a surface (Y97). A point light is
// everywhere; a spot has a full inner cone, a smoothstep blend band and nothing beyond the outer
// cone, the same formula as `scene::SpotCone::attenuation`.
fn point_spot_weight(index: u32, light_to_surface: vec3<f32>) -> f32 {
    if (index >= camera.counts.w) {
        return 1.0;
    }
    let direction_word = point_direction_at(index);
    if (direction_word.w < 0.5) {
        return 1.0;
    }
    let to_surface = safe_normalize(light_to_surface);
    let direction = safe_normalize(direction_word.xyz);
    let half_angle = point_spot_at(index).x;
    if (!(half_angle > 0.0) || !(half_angle <= 1.5707964)) {
        return 0.0;
    }
    let blend = clamp(point_spot_at(index).y, 0.0, 1.0);
    let inner = half_angle * (1.0 - blend);
    let angle = acos(clamp(dot(direction, to_surface), -1.0, 1.0));
    if (angle <= inner) {
        return 1.0;
    }
    if (angle >= half_angle) {
        return 0.0;
    }
    let span = half_angle - inner;
    if (!(span > 0.0)) {
        return 0.0;
    }
    let t = clamp((angle - inner) / span, 0.0, 1.0);
    return 1.0 - t * t * (3.0 - 2.0 * t);
}

// A uniform direction inside the spot's outer cone, used by the photon pass so a spot emits its
// photons where it points.
fn sample_spot_direction(direction: vec3<f32>, half_angle: f32, u: vec2<f32>) -> vec3<f32> {
    let cos_half = cos(clamp(half_angle, 0.0001, 1.5707963));
    let cos_theta = mix(cos_half, 1.0, clamp(u.x, 0.0, 1.0));
    let sin_theta = sqrt(max(0.0, 1.0 - cos_theta * cos_theta));
    let phi = 2.0 * PI * u.y;
    let frame = frame_of(direction);
    return to_world(frame, vec3<f32>(sin_theta * cos(phi), sin_theta * sin(phi), cos_theta));
}

// A uniform point on the unit sphere (Y98), the shader's mirror of `light::sample_sphere`.
fn sample_sphere_point(u: vec2<f32>) -> vec3<f32> {
    let z = 1.0 - 2.0 * clamp(u.x, 0.0, 1.0);
    let radius = sqrt(max(1.0 - z * z, 0.0));
    let phi = 2.0 * PI * clamp(u.y, 0.0, 1.0);
    return vec3<f32>(radius * cos(phi), radius * sin(phi), z);
}

// The solid angle of a cone with half-angle `half_angle`, in steradians (Y98). Computed from
// sin^2(half/2) so a small sun angle does not lose its precision to 1 - cos.
fn cone_solid_angle(half_angle: f32) -> f32 {
    if (!(half_angle > 0.0) || half_angle > PI) {
        return 0.0;
    }
    let sine = sin(0.5 * half_angle);
    return 4.0 * PI * sine * sine;
}

// The radiance scale of a uniform cone whose irradiance along the axis is one (Y98).
fn cone_radiance_scale(half_angle: f32) -> f32 {
    if (!(half_angle > 0.0) || half_angle > PI) {
        return 0.0;
    }
    let sine = sin(half_angle);
    let squared = sine * sine;
    if (!(squared > 0.0)) {
        return 0.0;
    }
    return 1.0 / (PI * squared);
}

// One uniform direction inside a cone around `axis`, uniform in solid angle (Y98).
fn sample_cone_direction(axis: vec3<f32>, half_angle: f32, u: vec2<f32>) -> vec3<f32> {
    let unit_axis = safe_normalize(axis);
    if (!(dot(unit_axis, unit_axis) > 0.5) || !(half_angle > 0.0)) {
        return unit_axis;
    }
    let clamped = min(half_angle, PI);
    let sine_half = sin(0.5 * clamped);
    let t = clamp(u.x, 0.0, 1.0) * 2.0 * sine_half * sine_half;
    let cos_theta = 1.0 - t;
    let sin_theta = sqrt(max(t * (2.0 - t), 0.0));
    let phi = 2.0 * PI * clamp(u.y, 0.0, 1.0);
    let frame = frame_of(unit_axis);
    return safe_normalize(to_world(frame, vec3<f32>(sin_theta * cos(phi), sin_theta * sin(phi), cos_theta)));
}

fn area_ies_weight(index: u32, light_to_surface: vec3<f32>) -> f32 {
    if (index >= camera.area_count.x) {
        return 1.0;
    }
    let slot = area_ies_offset(index);
    if (slot == 0u) {
        return 1.0;
    }
    let x = safe_normalize(area_width_at(index));
    let y = safe_normalize(area_height_at(index));
    let z = cross(x, y);
    let local = vec3<f32>(dot(light_to_surface, x), dot(light_to_surface, y), dot(light_to_surface, z));
    return ies_weight(slot, local, true);
}

fn environment_light(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    probability: f32,
    env_pick: vec2<f32>,
    env_uv: vec2<f32>,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
) -> vec3<f32> {
    var result = vec3<f32>(0.0);
    if (!(probability > 0.0)) {
        return result;
    }
    let absorption = medium_absorption(material, inside);
    if (camera.sky_zenith.w > 0.5) {
        // The sky's sun is a delta emitter inside the sky source: divided by the source selection
        // probability, with no BSDF strategy able to draw its exact direction.
        let to_sun = safe_normalize(camera.sky_sun.xyz);
        if (dot(to_sun, to_sun) > 0.5) {
            let local = to_local(frame, to_sun);
            if (local.z > 0.0) {
                let origin = position + surface_offset(geometric, hit_distance);
                let through = visibility(origin, to_sun, 1.0e7, inside, absorption);
                let value = bsdf_eval(material, wo, local, inside);
                result = result + value * through * local.z * spectral_colour(camera.sky_sun_irradiance.xyz) / probability;
            }
        }
        // The sky dome: a cosine-weighted direction around the shading normal.
        let local_dir = sample_cosine(env_uv);
        if (local_dir.z > 0.0) {
            let direction = to_world(frame, local_dir);
            let radiance = spectral_colour(sky_dome_radiance(direction));
            let pdf = local_dir.z / PI;
            let source_density = probability * pdf;
            if (source_density > 0.0) {
                let origin = position + surface_offset(geometric, hit_distance);
                let through = visibility(origin, direction, 1.0e7, inside, absorption);
                let value = bsdf_eval(material, wo, local_dir, inside);
                let bsdf_density = bsdf_pdf(material, wo, local_dir, inside);
                let mis = select(balance(source_density, bsdf_density), 1.0, direct_only(material));
                result = result + value * through * local_dir.z * radiance * (mis / source_density);
            }
        }
    } else if (camera.environment_map.z > 0.5) {
        let sample = sample_environment_map(env_pick, env_uv);
        let source_density = probability * sample.pdf;
        if (sample.valid && source_density > 0.0) {
            let local = to_local(frame, sample.direction);
            if (local.z > 0.0) {
                let origin = position + surface_offset(geometric, hit_distance);
                let through = visibility(origin, sample.direction, 1.0e7, inside, absorption);
                let value = bsdf_eval(material, wo, local, inside);
                let bsdf_density = bsdf_pdf(material, wo, local, inside);
                let mis = select(balance(source_density, bsdf_density), 1.0, direct_only(material));
                result = result + value * through * local.z * spectral_colour(sample.radiance) * (mis / source_density);
            }
        }
    }
    return result;
}

fn point_threshold(index: u32) -> f32 {
    return point_alias_probability(index);
}

fn point_alias(index: u32) -> u32 {
    return point_alias_index(index);
}

fn point_share(index: u32) -> f32 {
    return point_alias_share(index);
}

// Vose's alias draw: one number picks the column, the other decides whether it answers for itself.
fn pick_point_light(u: vec2<f32>) -> u32 {
    let count = camera.counts.w;
    if (count == 0u) {
        return NO_LIGHT;
    }
    let scaled = clamp(u.x, 0.0, 1.0) * f32(count);
    let column = min(u32(scaled), count - 1u);
    if ((scaled - f32(column)) < point_threshold(column)) {
        return column;
    }
    return point_alias(column);
}

// The power heuristic of Veach: the weight a sample is taken with when a second strategy could have
// found the same path. A point light's direction is exact, so the BSDF's own density there is zero and
// the light sample keeps the whole contribution; an area emitter would fill both terms.
fn balance(first: f32, second: f32) -> f32 {
    let a = max(first, 0.0);
    let b = max(second, 0.0);
    let squares = a * a + b * b;
    if (!(squares > 0.0)) {
        return 0.0;
    }
    return clamp(a * a / squares, 0.0, 1.0);
}

// The power heuristic over three strategies for one path: the first argument's share is the weight,
// so a portal light's area sample, portal sample and BSDF hit add to one (Y24).
fn power_three(first: f32, second: f32, third: f32) -> f32 {
    let a = max(first, 0.0);
    let b = max(second, 0.0);
    let c = max(third, 0.0);
    let squares = a * a + b * b + c * c;
    if (!(squares > 0.0)) {
        return 0.0;
    }
    return clamp(a * a / squares, 0.0, 1.0);
}

// ---------------------------------------------------------------------------------------------------
// The rectangular lights: a window is a face, and a face is sampled by solid angle.
// ---------------------------------------------------------------------------------------------------

fn area_threshold(index: u32) -> f32 {
    return area_alias_probability(index);
}

fn area_alias_of(index: u32) -> u32 {
    return area_alias_index(index);
}

fn area_share_of(index: u32) -> f32 {
    return area_alias_share(index);
}

// The same alias draw the point lights use, over the rectangles' emitted power.
fn pick_area_light(u: vec2<f32>) -> u32 {
    let count = camera.area_count.x;
    if (count == 0u) {
        return NO_LIGHT;
    }
    let scaled = clamp(u.x, 0.0, 1.0) * f32(count);
    let column = min(u32(scaled), count - 1u);
    if ((scaled - f32(column)) < area_threshold(column)) {
        return column;
    }
    return area_alias_of(column);
}

// The unit normal of a rectangle's face, which points the way it emits.
//
// The ring the frame builds runs counter-clockwise seen from the emitting side, so its normal is the
// cross of the *height* edge into the width edge — the order `AreaLight::corners` writes (L2). The
// other order would make every window emit into the wall behind it.
fn area_normal(index: u32) -> vec3<f32> {
    return safe_normalize(cross(area_height_at(index), area_width_at(index)));
}

fn area_factors_at(index: u32) -> vec3<f32> {
    let base = area_entry(index);
    return vec3<f32>(data_f32(base + 16u), data_f32(base + 17u), data_f32(base + 18u));
}

fn area_emits_towards(index: u32, direction: vec3<f32>) -> bool {
    let cosine = -dot(area_normal(index), direction);
    if (!(cosine > 0.0)) {
        return false;
    }
    let spread = area_spread_at(index);
    if (spread >= PI) {
        return true;
    }
    return cosine >= cos(spread * 0.5);
}

// One point of the face, uniform over its area: `u` and `v` in `[0, 1)` are the two halves. A
// disk or ellipse maps the square through the concentric disc transform over its two half-axes.
fn area_point(index: u32, u: vec2<f32>) -> vec3<f32> {
    if (area_form_at(index) == 0u) {
        let across = area_width_at(index) * (2.0 * u.x - 1.0);
        let down = area_height_at(index) * (2.0 * u.y - 1.0);
        return area_origin_at(index) + across + down;
    }
    let disc = concentric_disc(u);
    return area_origin_at(index) + area_width_at(index) * disc.x + area_height_at(index) * disc.y;
}

// The density of one point of a face being drawn: uniform over the area, converted from square
// millimetres to a solid angle at `seen_from`, divided by the cosine the face presents there.
//
// It is the density of the *face*, not of the strategy: a caller multiplies it by the share the alias
// table gave the light, so both strategies price one path the same way (L2).
fn area_pdf(index: u32, point: vec3<f32>, seen_from: vec3<f32>) -> f32 {
    let area = area_radiance_at(index).w;
    if (!(area > 0.0)) {
        return 0.0;
    }
    let to_light = point - seen_from;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0)) {
        return 0.0;
    }
    let direction = to_light * inverseSqrt(distance_squared);
    let cosine = abs(dot(area_normal(index), direction));
    if (!(cosine > 1.0e-6)) {
        return 0.0;
    }
    return distance_squared / (area * cosine);
}

// The distance to the face of rectangle `index` along `ray`, or -1 for no hit, a point outside it, or
// a ray that meets its back.
//
// A rectangle emits from one side only (ADR 0247). From behind it is not a dark obstacle but a hole in
// the wall: the camera sees the scene through it, and a path never ends on it. This is the one place
// that decides both, because the guide, the shadow rays and the path all read this intersection.
fn intersect_area(ray: Ray, index: u32, t_max: f32) -> f32 {
    let origin = area_origin_at(index);
    let normal = area_normal(index);
    let denominator = dot(normal, ray.direction);
    if (abs(denominator) <= 1.0e-9 || denominator >= 0.0) {
        return -1.0;
    }
    let t = dot(origin - ray.origin, normal) / denominator;
    if (t <= T_MIN || t >= t_max) {
        return -1.0;
    }
    let point = ray.origin + ray.direction * t;
    let local = point - origin;
    let across = area_width_at(index);
    let down = area_height_at(index);
    let a = dot(local, across) / max(dot(across, across), 1.0e-9);
    let b = dot(local, down) / max(dot(down, down), 1.0e-9);
    let inside = select(abs(a) <= 1.0 && abs(b) <= 1.0, a * a + b * b <= 1.0, area_form_at(index) != 0u);
    if (!inside) {
        return -1.0;
    }
    return t;
}

// The nearest face of any rectangle along the ray, or -1 for none. The index is the one the alias
// table and the radiance array share.
fn trace_area(ray: Ray, t_max: f32) -> i32 {
    var best = t_max;
    var found = -1;
    let count = camera.area_count.x;
    for (var index = 0u; index < count; index = index + 1u) {
        let t = intersect_area(ray, index, best);
        if (t > 0.0) {
            best = t;
            found = i32(index);
        }
    }
    return found;
}

// ---------------------------------------------------------------------------------------------------
// The portals: an aperture in an occluder between a rectangular light and the room (Y24, Y42).
// ---------------------------------------------------------------------------------------------------

// One triangle of a portal's aperture in the shared scene-data buffer: its three world vertices
// and the cumulative area of the aperture up to and including it, ten words in all (Y42).
const PORTAL_TRIANGLE_WORDS: u32 = 10u;
const PORTAL_CDF_OFFSET: u32 = 9u;

struct PortalTri {
    a: vec3<f32>,
    b: vec3<f32>,
    c: vec3<f32>,
};

fn portal_has(index: u32) -> bool {
    return index < camera.area_count.x && area_portal_count(index) > 0u;
}

fn portal_f32(word: u32) -> f32 {
    return bitcast<f32>(scene_data[word]);
}

fn portal_count(index: u32) -> u32 {
    if (!portal_has(index)) {
        return 0u;
    }
    return area_portal_count(index);
}

fn portal_area(index: u32) -> f32 {
    if (!portal_has(index)) {
        return 0.0;
    }
    let area = area_portal_area(index);
    if (!(area > 0.0)) {
        return 0.0;
    }
    return area;
}

fn portal_triangle(base: u32, tri: u32) -> PortalTri {
    let off = base + tri * PORTAL_TRIANGLE_WORDS;
    let a = vec3<f32>(portal_f32(off), portal_f32(off + 1u), portal_f32(off + 2u));
    let b = vec3<f32>(portal_f32(off + 3u), portal_f32(off + 4u), portal_f32(off + 5u));
    let c = vec3<f32>(portal_f32(off + 6u), portal_f32(off + 7u), portal_f32(off + 8u));
    return PortalTri(a, b, c);
}

fn portal_normal(index: u32) -> vec3<f32> {
    let count = portal_count(index);
    if (count == 0u) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    let tri = portal_triangle(area_portal_base(index), 0u);
    return safe_normalize(cross(tri.b - tri.a, tri.c - tri.a));
}

fn portal_plane_point(index: u32) -> vec3<f32> {
    return portal_triangle(area_portal_base(index), 0u).a;
}

// One point of the aperture, uniform over its area: `pick` binary-searches the cumulative area table
// for a triangle and `u` is the barycentric pair inside it (Y42).
fn portal_point(index: u32, pick: f32, u: vec2<f32>) -> vec3<f32> {
    let count = portal_count(index);
    let area = portal_area(index);
    if (count == 0u || !(area > 0.0)) {
        return vec3<f32>(0.0);
    }
    let base = area_portal_base(index);
    let goal = clamp(pick, 0.0, 1.0) * area;
    var lo = 0u;
    var hi = count - 1u;
    loop {
        if (lo >= hi) {
            break;
        }
        let mid = lo + (hi - lo) / 2u;
        let cumulative = portal_f32(base + mid * PORTAL_TRIANGLE_WORDS + PORTAL_CDF_OFFSET);
        if (cumulative > goal) {
            hi = mid;
        } else {
            lo = mid + 1u;
        }
    }
    let tri = portal_triangle(base, lo);
    let root = sqrt(clamp(u.x, 0.0, 1.0));
    let b0 = 1.0 - root;
    let b1 = root * u.y;
    let b2 = 1.0 - b0 - b1;
    return tri.a * b0 + tri.b * b1 + tri.c * b2;
}

fn portal_triangle_contains(tri: PortalTri, point: vec3<f32>) -> bool {
    let e0 = tri.b - tri.a;
    let e1 = tri.c - tri.a;
    let v = point - tri.a;
    let d00 = dot(e0, e0);
    let d01 = dot(e0, e1);
    let d11 = dot(e1, e1);
    let denominator = d00 * d11 - d01 * d01;
    if (abs(denominator) <= 1.0e-12) {
        return false;
    }
    let d20 = dot(v, e0);
    let d21 = dot(v, e1);
    let beta = (d11 * d20 - d01 * d21) / denominator;
    let gamma = (d00 * d21 - d01 * d20) / denominator;
    let alpha = 1.0 - beta - gamma;
    let epsilon = -1.0e-6;
    return alpha >= epsilon && beta >= epsilon && gamma >= epsilon;
}

fn portal_contains(index: u32, point: vec3<f32>) -> bool {
    let count = portal_count(index);
    if (count == 0u) {
        return false;
    }
    let base = area_portal_base(index);
    for (var tri = 0u; tri < count; tri = tri + 1u) {
        if (portal_triangle_contains(portal_triangle(base, tri), point)) {
            return true;
        }
    }
    return false;
}

// The solid-angle density the portal strategy gives the direction from `seen_from` to `point`: the
// portal point is uniform over the aperture's area and converted through the geometry, exactly as the
// rectangle's own `area_pdf` is. It is zero for a direction that misses the aperture mesh or meets the
// light before it, so a BSDF ray outside the opening is never charged to the portal.
fn portal_pdf(index: u32, point: vec3<f32>, seen_from: vec3<f32>) -> f32 {
    if (!portal_has(index)) {
        return 0.0;
    }
    let count = portal_count(index);
    let area = portal_area(index);
    if (count == 0u || !(area > 0.0)) {
        return 0.0;
    }
    let to_point = point - seen_from;
    let distance_squared = dot(to_point, to_point);
    if (!(distance_squared > 0.0)) {
        return 0.0;
    }
    let distance = sqrt(distance_squared);
    let direction = to_point / distance;
    let normal = portal_normal(index);
    let denominator = dot(normal, direction);
    if (abs(denominator) <= 1.0e-9) {
        return 0.0;
    }
    let plane_point = portal_plane_point(index);
    let t = dot(plane_point - seen_from, normal) / denominator;
    if (!(t > 0.0) || !(t < distance)) {
        return 0.0;
    }
    let hit = seen_from + direction * t;
    if (!portal_contains(index, hit)) {
        return 0.0;
    }
    let cosine = abs(denominator);
    if (!(cosine > 1.0e-6)) {
        return 0.0;
    }
    return t * t / (area * cosine);
}

// One portal sample: a point on the aperture, the ray through it to the light's plane, and the
// contribution of the light it meets. It is rejected when the light is not behind the aperture or
// the ray leaves the light's face; the three strategies share the path with the power heuristic
// against the rectangle's own area sample and the surface's BSDF sample.
fn portal_light(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    picked: u32,
    probability: f32,
    portal_pick: f32,
    portal_uv: vec2<f32>,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
) -> vec3<f32> {
    let point = portal_point(picked, portal_pick, portal_uv);
    let to_portal = point - position;
    let distance_squared = dot(to_portal, to_portal);
    if (!(distance_squared > 0.0)) {
        return vec3<f32>(0.0);
    }
    let distance = sqrt(distance_squared);
    let direction = to_portal / distance;
    let local = to_local(frame, direction);
    if (local.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let normal = area_normal(picked);
    let denominator = dot(normal, direction);
    if (denominator >= 0.0 || abs(denominator) <= 1.0e-9 || !area_emits_towards(picked, direction)) {
        return vec3<f32>(0.0);
    }
    let light_origin = area_origin_at(picked);
    let t = dot(light_origin - position, normal) / denominator;
    if (!(t > distance)) {
        return vec3<f32>(0.0);
    }
    let hit = position + direction * t;
    let local_light = hit - light_origin;
    let across = area_width_at(picked);
    let down = area_height_at(picked);
    let a = dot(local_light, across) / max(dot(across, across), 1.0e-9);
    let b = dot(local_light, down) / max(dot(down, down), 1.0e-9);
    let inside_face = select(abs(a) <= 1.0 && abs(b) <= 1.0, a * a + b * b <= 1.0, area_form_at(picked) != 0u);
    if (!inside_face) {
        return vec3<f32>(0.0);
    }
    let cosine = abs(dot(portal_normal(picked), direction));
    let opening = portal_area(picked);
    if (!(cosine > 1.0e-6) || !(opening > 0.0)) {
        return vec3<f32>(0.0);
    }
    let portal_density = distance_squared / (opening * cosine);
    if (!(portal_density > 0.0)) {
        return vec3<f32>(0.0);
    }
    let offset = surface_offset(geometric, hit_distance);
    let origin = position + offset;
    let reach = surface_reach(t, offset, direction);
    var through = vec3<f32>(1.0);
    if (area_cast_shadow(picked)) {
        through = visibility(origin, direction, reach, inside, medium_absorption(material, inside));
    }
    if (!(through.r > 0.0 || through.g > 0.0 || through.b > 0.0)) {
        return vec3<f32>(0.0);
    }
    let factors = area_factors_at(picked);
    let value = bsdf_eval_factored(material, wo, local, inside, factors.x, factors.y);
    let light_pdf = probability * portal_density;
    let area_density = probability * area_pdf(picked, hit, position);
    let bsdf_density = bsdf_pdf(material, wo, local, inside);
    // The shadow ray crosses a pane now, so the rectangle and portal strategies can find the same
    // light the BSDF sample finds; their densities belong in this vertex's weight.
    let mis = select(power_three(light_pdf, area_density, bsdf_density), 1.0, direct_only(material));
    let ies = area_ies_weight(picked, -direction);
    return value * local.z * spectral_colour(area_radiance_at(picked).rgb) * LIGHT_EXPOSURE * ies * through * (mis / light_pdf);
}

// ---------------------------------------------------------------------------------------------------
// The emitting faces: an emission material is a light source and the surface carries its controls
// (Y18). The alias table in `emitters` samples one of them by emitted power.
// ---------------------------------------------------------------------------------------------------

fn emitter_count() -> u32 {
    return emitters[0].x;
}

fn emitter_face(slot: u32) -> u32 {
    return emitters[slot * 2u].x;
}

fn emitter_instance(slot: u32) -> u32 {
    return emitters[slot * 2u + 1u].x;
}

fn emitter_probability(slot: u32) -> f32 {
    return bitcast<f32>(emitters[slot * 2u].y);
}

fn emitter_alias(slot: u32) -> u32 {
    return emitters[slot * 2u].z;
}

fn emitter_share(slot: u32) -> f32 {
    return bitcast<f32>(emitters[slot * 2u].w);
}

// The same alias draw the point lights and rectangles use, over the emitting faces' power.
fn pick_emitter(u: vec2<f32>) -> u32 {
    let count = emitter_count();
    if (count == 0u) {
        return NO_LIGHT;
    }
    let scaled = clamp(u.x, 0.0, 1.0) * f32(count);
    let column = min(u32(scaled), count - 1u);
    let slot = column + 1u;
    if ((scaled - f32(column)) < emitter_probability(slot)) {
        return slot;
    }
    return emitter_alias(slot);
}

// The winding normal of a face, which is the side a single-sided emitter emits from.
fn face_normal(face: Face) -> vec3<f32> {
    return safe_normalize(cross(face.b.xyz - face.a.xyz, face.c.xyz - face.a.xyz));
}

fn face_area(face: Face) -> f32 {
    return 0.5 * length(cross(face.b.xyz - face.a.xyz, face.c.xyz - face.a.xyz));
}

// How directional an emitter is toward a direction at `cosine` from its face normal:
// `((n + 2) / 2) * cos^n` with `n = 4 spread / (1 - spread)` capped at 4000, so the emitted power
// stays the same as the beam narrows (`materials::beam_exponent`). Zero is an even diffuser.
fn emission_lobe(cosine: f32, spread: f32) -> f32 {
    if (spread <= 0.0) {
        return 1.0;
    }
    let s = min(spread, 0.999999);
    let n = min(4.0 * s / (1.0 - s), 4000.0);
    return ((n + 2.0) * 0.5) * pow(max(cosine, 0.0), n);
}

// The near fade: nothing at or inside `start`, a smooth ramp between, one past `end`; the far
// inverse-square falloff is never touched.
fn near_fade(distance: f32, start: f32, end: f32) -> f32 {
    if (!(end > 0.0) || !(end > start) || distance >= end) {
        return 1.0;
    }
    if (distance <= start) {
        return 0.0;
    }
    let t = (distance - start) / (end - start);
    return t * t * (3.0 - 2.0 * t);
}

// The radiance a point of `face` sends toward `to_viewer`, a unit vector from the point: the
// emission colour and strength, narrowed by the directionality, hidden where the mask is black and
// faded within the near distance. A single-sided face emits from its winding side only. `distance`
// is how far the receiver is, which the near fade reads; a camera ray passes `FAR_AWAY`.
fn emitted_radiance(face: Face, point: vec3<f32>, to_viewer: vec3<f32>, distance: f32) -> vec3<f32> {
    let strength = max(face.emission.w, 0.0);
    if (!(strength > 0.0)) {
        return vec3<f32>(0.0);
    }
    let facing = dot(face_normal(face), to_viewer);
    if (facing <= 0.0 && face.light.w < 0.5) {
        return vec3<f32>(0.0);
    }
    var radiance = clamp(face.emission.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * strength * emission_lobe(abs(facing), face.light.x);
    radiance = radiance * near_fade(distance, face.light.y, face.light.z);
    if (face.emitter.x > 0u) {
        radiance = radiance * decor_sample(face.emitter.x - 1u, decor_uv(face, point));
    }
    if (spectral_on()) {
        radiance = vec3<f32>(spectral_scalar(radiance));
    }
    return radiance;
}

// The solid-angle density of the emitting-face strategy at `point` seen from `from`: the share the
// alias table gave the face, uniform over its area, converted through the geometry.
fn emitter_pdf(face: Face, point: vec3<f32>, seen_from: vec3<f32>, group_probability: f32) -> f32 {
    let slot = face.emitter.y;
    if (slot == 0u || !(group_probability > 0.0)) {
        return 0.0;
    }
    let share = emitter_share(slot);
    let area = face_area(face);
    if (!(share > 0.0) || !(area > 0.0)) {
        return 0.0;
    }
    let to_light = point - seen_from;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0)) {
        return 0.0;
    }
    let cosine = abs(dot(face_normal(face), to_light * inverseSqrt(distance_squared)));
    if (!(cosine > 1.0e-6)) {
        return 0.0;
    }
    return group_probability * share * distance_squared / (area * cosine);
}

// One emitting face drawn by emitted power: a uniform point on its triangle, the radiance it sends
// the vertex, and the two strategies' weights — the BSDF's own density for the same direction
// competes with the light's, the same balance the rectangles use (L2, Y18).
fn emitter_light(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    group_probability: f32,
    pick: vec2<f32>,
    corners: vec2<f32>,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
) -> vec3<f32> {
    if (!(group_probability > 0.0) || !(emitter_count() > 0u)) {
        return vec3<f32>(0.0);
    }
    let slot = pick_emitter(pick);
    if (slot == NO_LIGHT || slot > emitter_count() || !(emitter_share(slot) > 0.0)) {
        return vec3<f32>(0.0);
    }
    let face = world_face(emitter_face(slot), emitter_instance(slot));
    if (!(face_area(face) > 0.0)) {
        return vec3<f32>(0.0);
    }
    // Uniform over the triangle: the square-root warp keeps the density constant over its area.
    let root = sqrt(clamp(corners.x, 0.0, 1.0));
    let second = clamp(corners.y, 0.0, 1.0);
    let first = 1.0 - root;
    let light_point = face.a.xyz * first + face.b.xyz * (root * (1.0 - second)) + face.c.xyz * (root * second);
    let to_light = light_point - position;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0)) {
        return vec3<f32>(0.0);
    }
    let distance = sqrt(distance_squared);
    let direction = to_light / distance;
    let local = to_local(frame, direction);
    if (local.z <= 0.0) {
        return vec3<f32>(0.0);
    }
    let emitted = emitted_radiance(face, light_point, -direction, distance);
    if (!(emitted.r > 0.0 || emitted.g > 0.0 || emitted.b > 0.0)) {
        return vec3<f32>(0.0);
    }
    // The shadow ray runs to a point a hair in front of the sampled one: the emitter itself is in
    // the tree, and a ray to a point on its face would meet that face at the ray's own far end
    // whenever the sampled point sits off the receiver's normal.
    let origin = position + surface_offset(geometric, hit_distance);
    let near_point = light_point - direction * SURFACE_BIAS;
    let shadow = near_point - origin;
    let shadow_distance = length(shadow);
    if (!(shadow_distance > 0.0)) {
        return vec3<f32>(0.0);
    }
    let through = visibility(origin, shadow / shadow_distance, shadow_distance - 0.01, inside, medium_absorption(material, inside));
    if (!(through.r > 0.0 || through.g > 0.0 || through.b > 0.0)) {
        return vec3<f32>(0.0);
    }
    let value = bsdf_eval(material, wo, local, inside);
    let pdf = emitter_pdf(face, light_point, position, group_probability);
    if (!(pdf > 0.0)) {
        return vec3<f32>(0.0);
    }
    let mis = select(balance(pdf, bsdf_pdf(material, wo, local, inside)), 1.0, direct_only(material));
    return value * local.z * emitted * through * (mis / pdf);
}

// The five parts of one vertex's direct light (Y27), kept apart so the light-mix path can tag
// each contribution by the scene light that sent it. Together they add in the same order the
// single sum had before: `((((0 + key) + point) + area) + emitter) + environment`.
struct DirectLight {
    key: vec3<f32>,
    point: vec3<f32>,
    area: vec3<f32>,
    emitter: vec3<f32>,
    environment: vec3<f32>,
    // The light-mix channel of the selected source (Y90): zero folds into the world channel.
    channel: u32,
};

// Adds one contribution to a light-mix channel when the mix is on (Y27); `channel` zero is the
// world channel, and a channel past the fixed array is ignored rather than out of bounds.
fn mix_add(mix: ptr<function, array<vec3<f32>, MIX_CHANNELS>>, channel: u32, value: vec3<f32>) {
    if (channel < MIX_CHANNELS) {
        (*mix)[channel] = (*mix)[channel] + value;
    }
}

// The key light's direct term at one vertex (Y78 factored out of direct_light). Its selection
// probability divides a delta source, which no BSDF direction can find (Y90).
fn key_light_term(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
    probability: f32,
    size_uv: vec2<f32>,
) -> vec3<f32> {
    if (!(camera.key.w > 0.5) || !(probability > 0.0)) {
        return vec3<f32>(0.0);
    }
    if (camera.key_direction.w > 0.0) {
        let half_angle = 0.5 * min(camera.key_direction.w, PI);
        let axis = safe_normalize(camera.key_direction.xyz);
        let direction = sample_cone_direction(axis, half_angle, size_uv);
        let local = to_local(frame, direction);
        if (!(local.z > 0.0)) {
            return vec3<f32>(0.0);
        }
        let omega = cone_solid_angle(half_angle);
        if (!(omega > 0.0)) {
            return vec3<f32>(0.0);
        }
        let light_pdf = probability / omega;
        if (!(light_pdf > 0.0)) {
            return vec3<f32>(0.0);
        }
        let value = bsdf_eval_factored(
            material, wo, local, inside, camera.key_factors.x, camera.key_factors.y,
        );
        let origin = position + surface_offset(geometric, hit_distance);
        var through = vec3<f32>(1.0);
        if (camera.key_flags.x != 0u) {
            through = visibility(origin, direction, 1.0e7, inside, medium_absorption(material, inside));
        }
        let bsdf_density = bsdf_pdf(material, wo, local, inside);
        let mis = select(balance(light_pdf, bsdf_density), 1.0, direct_only(material));
        let radiance_scale = cone_radiance_scale(half_angle);
        return value * through * local.z * spectral_colour(camera.key.xyz) * radiance_scale * mis / light_pdf;
    }
    let local = to_local(frame, camera.key_direction.xyz);
    if (!(local.z > 0.0)) {
        return vec3<f32>(0.0);
    }
    let value = bsdf_eval_factored(
        material, wo, local, inside, camera.key_factors.x, camera.key_factors.y,
    );
    let origin = position + surface_offset(geometric, hit_distance);
    var through = vec3<f32>(1.0);
    if (camera.key_flags.x != 0u) {
        through = visibility(origin, camera.key_direction.xyz, 1.0e7, inside, medium_absorption(material, inside));
    }
    return value * through * local.z * spectral_colour(camera.key.xyz) / probability;
}

// One point light's direct term at one vertex, with the unified selector's probability (Y90).
fn point_light_term(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    picked: u32,
    probability: f32,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
    size_uv: vec2<f32>,
) -> vec3<f32> {
    if (picked >= camera.counts.w || !(probability > 0.0)) {
        return vec3<f32>(0.0);
    }
    let point_spot = point_spot_at(picked);
    let point_colour = point_colour_at(picked);
    let radius = max(point_spot.z, 0.0);
    var light_position = point_position_at(picked);
    if (radius > 0.0) {
        light_position = light_position + sample_sphere_point(size_uv) * radius;
    }
    let to_light = light_position - position;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0)) {
        return vec3<f32>(0.0);
    }
    let distance = sqrt(distance_squared);
    let direction = to_light / distance;
    let local = to_local(frame, direction);
    if (!(local.z > 0.0)) {
        return vec3<f32>(0.0);
    }
    let offset = surface_offset(geometric, hit_distance);
    let origin = position + offset;
    let reach = surface_reach(distance, offset, direction);
    var through = vec3<f32>(1.0);
    if (point_cast_shadow(picked)) {
        through = visibility(origin, direction, reach, inside, medium_absorption(material, inside));
    }
    let factors = point_factors_at(picked);
    let value = bsdf_eval_factored(material, wo, local, inside, factors.x, factors.y);
    let irradiance = LIGHT_EXPOSURE * point_colour.a * 1.0e6 / (4.0 * PI * distance_squared);
    let ies = point_ies_weight(picked, -direction);
    let spot = point_spot_weight(picked, -direction);
    // A point light is a delta source: its BSDF density is zero, so its MIS weight is one.
    return value * through * local.z * spectral_colour(point_colour.rgb) * irradiance * ies * spot / probability;
}

// One additional authored sun's direct term at one vertex (Y99), mirroring the key path.
fn sun_light_term(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    sun_index: u32,
    probability: f32,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
    size_uv: vec2<f32>,
) -> vec3<f32> {
    if (sun_index >= camera.sun_table.y || !(probability > 0.0)) {
        return vec3<f32>(0.0);
    }
    let word = sun_direction_at(sun_index);
    let axis = safe_normalize(word.xyz);
    let colour = sun_colour_at(sun_index);
    let factors = sun_factors_at(sun_index);
    if (word.w > 0.0) {
        let half_angle = 0.5 * min(word.w, PI);
        let direction = sample_cone_direction(axis, half_angle, size_uv);
        let local = to_local(frame, direction);
        if (!(local.z > 0.0)) {
            return vec3<f32>(0.0);
        }
        let omega = cone_solid_angle(half_angle);
        if (!(omega > 0.0)) {
            return vec3<f32>(0.0);
        }
        let light_pdf = probability / omega;
        if (!(light_pdf > 0.0)) {
            return vec3<f32>(0.0);
        }
        let value = bsdf_eval_factored(material, wo, local, inside, factors.x, factors.y);
        let origin = position + surface_offset(geometric, hit_distance);
        var through = vec3<f32>(1.0);
        if (sun_cast_shadow(sun_index)) {
            through = visibility(origin, direction, 1.0e7, inside, medium_absorption(material, inside));
        }
        let bsdf_density = bsdf_pdf(material, wo, local, inside);
        let mis = select(balance(light_pdf, bsdf_density), 1.0, direct_only(material));
        let radiance_scale = cone_radiance_scale(half_angle);
        return value * through * local.z * spectral_colour(colour) * radiance_scale * mis / light_pdf;
    }
    let local = to_local(frame, axis);
    if (!(local.z > 0.0)) {
        return vec3<f32>(0.0);
    }
    let value = bsdf_eval_factored(material, wo, local, inside, factors.x, factors.y);
    let origin = position + surface_offset(geometric, hit_distance);
    var through = vec3<f32>(1.0);
    if (sun_cast_shadow(sun_index)) {
        through = visibility(origin, axis, 1.0e7, inside, medium_absorption(material, inside));
    }
    return value * through * local.z * spectral_colour(colour) / probability;
}

// The unified per-vertex source selection (Y90): every active source leaf carries its local
// irradiance-like importance — emitted energy divided by distance and multiplied by the receiver
// and light cosines where a single emitter has a real direction. One cumulative draw picks exactly
// one source; the shader returns the conditional probability of the leaf it picked, so both the
// estimate and the MIS density of every strategy divide by the true selection probability.
const SOURCE_KEY: u32 = 0u;
const SOURCE_POINT: u32 = 1u;
const SOURCE_AREA: u32 = 2u;
const SOURCE_EMITTER: u32 = 3u;
const SOURCE_ENVIRONMENT: u32 = 4u;
const SOURCE_SUN: u32 = 5u;

struct LightChoice {
    kind: u32,
    index: u32,
    probability: f32,
};

fn key_source_weight(normal: vec3<f32>) -> f32 {
    if (!(camera.key.w > 0.5)) {
        return 0.0;
    }
    let cosine = max(dot(normal, camera.key_direction.xyz), 0.0);
    return max(luminance_of(camera.key.xyz), 0.0) * cosine;
}

fn sun_source_weight(index: u32, normal: vec3<f32>) -> f32 {
    if (index >= camera.sun_table.y) {
        return 0.0;
    }
    let direction = sun_direction_at(index).xyz;
    let cosine = max(dot(normal, direction), 0.0);
    return max(luminance_of(sun_colour_at(index)), 0.0) * cosine;
}

fn point_source_weight(index: u32, position: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (index >= camera.counts.w) {
        return 0.0;
    }
    let colour = point_colour_at(index);
    let to_light = point_position_at(index) - position;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0) || !(colour.a > 0.0)) {
        return 0.0;
    }
    let direction = to_light * inverseSqrt(distance_squared);
    let cosine = max(dot(normal, direction), 0.0);
    if (!(cosine > 0.0)) {
        return 0.0;
    }
    let spot = point_spot_weight(index, -direction);
    if (!(spot > 0.0)) {
        return 0.0;
    }
    return max(luminance_of(colour.rgb), 0.0) * colour.a * LIGHT_EXPOSURE * 1.0e6
        * cosine * spot / (4.0 * PI * distance_squared);
}

fn area_source_weight(index: u32, position: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (index >= camera.area_count.x) {
        return 0.0;
    }
    let value = area_radiance_at(index);
    let to_light = area_origin_at(index) - position;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0) || !(value.a > 0.0)) {
        return 0.0;
    }
    let direction = to_light * inverseSqrt(distance_squared);
    let light_cosine = max(dot(area_normal(index), -direction), 0.0);
    if (!(light_cosine > 0.0)) {
        return 0.0;
    }
    // A large face can be in front of the receiver while its centre sits just behind the receiver's
    // normal; keep a positive floor so no part of the area loses its support and biases the estimate.
    let cosine = max(max(dot(normal, direction), 0.0), 0.05);
    return max(luminance_of(value.rgb), 0.0) * LIGHT_EXPOSURE * value.a
        * cosine * light_cosine / distance_squared;
}

fn emitter_source_weight(position: vec3<f32>) -> f32 {
    if (emitter_count() == 0u || !(camera.light_weights.x > 0.0)) {
        return 0.0;
    }
    let bundle = camera.emitter_bundle;
    let distance = length(position - bundle.xyz);
    let near = max(distance - bundle.w, 0.0);
    let falloff = max(near * near, max(bundle.w * bundle.w, 1.0));
    return camera.light_weights.x / (PI * falloff);
}

fn environment_source_weight(normal: vec3<f32>) -> f32 {
    if (camera.sky_zenith.w > 0.5) {
        let dome = max(luminance_of(camera.sky_zenith.xyz), 0.0) * PI;
        let sun_direction = safe_normalize(camera.sky_sun.xyz);
        let sun_cosine = max(dot(normal, sun_direction), 0.0);
        let sun = max(luminance_of(camera.sky_sun_irradiance.xyz), 0.0) * sun_cosine;
        return max(dome + sun, 0.0);
    }
    if (camera.environment_map.z > 0.5) {
        return max(camera.light_weights.y, 0.0);
    }
    return 0.0;
}

fn light_source_weight(kind: u32, index: u32, position: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (kind == SOURCE_KEY) {
        return key_source_weight(normal);
    }
    if (kind == SOURCE_SUN) {
        return sun_source_weight(index, normal);
    }
    if (kind == SOURCE_POINT) {
        return point_source_weight(index, position, normal);
    }
    if (kind == SOURCE_AREA) {
        return area_source_weight(index, position, normal);
    }
    if (kind == SOURCE_EMITTER) {
        return emitter_source_weight(position);
    }
    if (kind == SOURCE_ENVIRONMENT) {
        return environment_source_weight(normal);
    }
    return 0.0;
}

fn light_total_weight(position: vec3<f32>, normal: vec3<f32>, include_point_area: bool) -> f32 {
    var total = key_source_weight(normal);
    for (var index = 0u; index < camera.sun_table.y; index = index + 1u) {
        total = total + sun_source_weight(index, normal);
    }
    if (include_point_area) {
        let points = camera.counts.w;
        for (var index = 0u; index < points; index = index + 1u) {
            total = total + point_source_weight(index, position, normal);
        }
        let areas = camera.area_count.x;
        for (var index = 0u; index < areas; index = index + 1u) {
            total = total + area_source_weight(index, position, normal);
        }
    }
    total = total + emitter_source_weight(position);
    total = total + environment_source_weight(normal);
    return select(0.0, total, total > 0.0 && total < 1.0e38);
}

fn light_source_probability(
    kind: u32,
    index: u32,
    position: vec3<f32>,
    normal: vec3<f32>,
    include_point_area: bool,
) -> f32 {
    if (!include_point_area && (kind == SOURCE_POINT || kind == SOURCE_AREA)) {
        return 0.0;
    }
    let total = light_total_weight(position, normal, include_point_area);
    if (!(total > 0.0)) {
        return 0.0;
    }
    let weight = light_source_weight(kind, index, position, normal);
    if (!(weight > 0.0)) {
        return 0.0;
    }
    return clamp(weight / total, 0.0, 1.0);
}

fn pick_light_source(
    position: vec3<f32>,
    normal: vec3<f32>,
    include_point_area: bool,
    u: f32,
) -> LightChoice {
    let total = light_total_weight(position, normal, include_point_area);
    if (!(total > 0.0)) {
        return LightChoice(NO_LIGHT, 0u, 0.0);
    }
    let goal = clamp(u, 0.0, 0.999999) * total;
    var cumulative = 0.0;
    var last = LightChoice(NO_LIGHT, 0u, 0.0);
    var weight = key_source_weight(normal);
    if (weight > 0.0) {
        cumulative = cumulative + weight;
        last = LightChoice(SOURCE_KEY, 0u, weight / total);
        if (goal < cumulative) {
            return LightChoice(SOURCE_KEY, 0u, clamp(weight / total, 0.0, 1.0));
        }
    }
    for (var index = 0u; index < camera.sun_table.y; index = index + 1u) {
        weight = sun_source_weight(index, normal);
        if (weight > 0.0) {
            cumulative = cumulative + weight;
            last = LightChoice(SOURCE_SUN, index, weight / total);
            if (goal < cumulative) {
                return LightChoice(SOURCE_SUN, index, clamp(weight / total, 0.0, 1.0));
            }
        }
    }
    if (include_point_area) {
        let points = camera.counts.w;
        for (var index = 0u; index < points; index = index + 1u) {
            weight = point_source_weight(index, position, normal);
            if (weight > 0.0) {
                cumulative = cumulative + weight;
                last = LightChoice(SOURCE_POINT, index, weight / total);
                if (goal < cumulative) {
                    return LightChoice(SOURCE_POINT, index, clamp(weight / total, 0.0, 1.0));
                }
            }
        }
        let areas = camera.area_count.x;
        for (var index = 0u; index < areas; index = index + 1u) {
            weight = area_source_weight(index, position, normal);
            if (weight > 0.0) {
                cumulative = cumulative + weight;
                last = LightChoice(SOURCE_AREA, index, weight / total);
                if (goal < cumulative) {
                    return LightChoice(SOURCE_AREA, index, clamp(weight / total, 0.0, 1.0));
                }
            }
        }
    }
    weight = emitter_source_weight(position);
    if (weight > 0.0) {
        cumulative = cumulative + weight;
        last = LightChoice(SOURCE_EMITTER, 0u, weight / total);
        if (goal < cumulative) {
            return LightChoice(SOURCE_EMITTER, 0u, clamp(weight / total, 0.0, 1.0));
        }
    }
    weight = environment_source_weight(normal);
    if (weight > 0.0) {
        cumulative = cumulative + weight;
        last = LightChoice(SOURCE_ENVIRONMENT, 0u, weight / total);
        if (goal < cumulative) {
            return LightChoice(SOURCE_ENVIRONMENT, 0u, clamp(weight / total, 0.0, 1.0));
        }
    }
    return last;
}

// The direct light one vertex receives (Y90): the unified selector draws exactly one source by
// its local importance, and that source's analytic estimator runs with its selection probability
// in its density and MIS weight. `include_point_area` is false when the reservoir estimates the
// point and rectangle classes itself (Y29), leaving the key, emitting faces and environment in the
// selector.
fn direct_light(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    source_u: f32,
    size_uv: vec2<f32>,
    area_uv: vec2<f32>,
    portal_pick: f32,
    portal_uv: vec2<f32>,
    emitter_pick: vec2<f32>,
    emitter_corners: vec2<f32>,
    env_pick: vec2<f32>,
    env_uv: vec2<f32>,
    include_point_area: bool,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
) -> DirectLight {
    let zero = DirectLight(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), 0u);
    let choice = pick_light_source(position, frame.normal, include_point_area, source_u);
    if (choice.kind == NO_LIGHT || !(choice.probability > 0.0)) {
        return zero;
    }
    if (choice.kind == SOURCE_KEY) {
        let term = key_light_term(
            material,
            frame,
            wo,
            position,
            inside,
            geometric,
            hit_distance,
            choice.probability,
            size_uv,
        );
        return DirectLight(term, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), camera.mix.y);
    }
    if (choice.kind == SOURCE_SUN) {
        let term = sun_light_term(
            material,
            frame,
            wo,
            position,
            choice.index,
            choice.probability,
            inside,
            geometric,
            hit_distance,
            size_uv,
        );
        return DirectLight(term, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), sun_mix_of(choice.index));
    }
    if (choice.kind == SOURCE_POINT) {
        let term = point_light_term(
            material,
            frame,
            wo,
            position,
            choice.index,
            choice.probability,
            inside,
            geometric,
            hit_distance,
            size_uv,
        );
        let channel = point_mix_of(choice.index);
        return DirectLight(vec3<f32>(0.0), term, vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), channel);
    }
    if (choice.kind == SOURCE_AREA) {
        let term = area_light(
            material,
            frame,
            wo,
            position,
            choice.index,
            choice.probability,
            area_uv,
            portal_pick,
            portal_uv,
            inside,
            geometric,
            hit_distance,
        );
        let channel = area_mix_of(choice.index);
        return DirectLight(vec3<f32>(0.0), vec3<f32>(0.0), term, vec3<f32>(0.0), vec3<f32>(0.0), channel);
    }
    if (choice.kind == SOURCE_EMITTER) {
        let term = emitter_light(
            material,
            frame,
            wo,
            position,
            choice.probability,
            emitter_pick,
            emitter_corners,
            inside,
            geometric,
            hit_distance,
        );
        return DirectLight(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), term, vec3<f32>(0.0), 0u);
    }
    if (choice.kind == SOURCE_ENVIRONMENT) {
        let term = environment_light(
            material,
            frame,
            wo,
            position,
            choice.probability,
            env_pick,
            env_uv,
            inside,
            geometric,
            hit_distance,
        );
        return DirectLight(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0), term, 0u);
    }
    return zero;
}

// The light one rectangular emitter gives a vertex: a point on its face, the shadow ray to it, and
// the two strategies' weights. The face is drawn by solid angle, so `pdf` is a per-steradian density
// and the surface's own density for the same direction competes with it (L2).
fn area_light(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    picked: u32,
    probability: f32,
    across_down: vec2<f32>,
    portal_pick: f32,
    portal_uv: vec2<f32>,
    inside: bool,
    geometric: vec3<f32>,
    hit_distance: f32,
) -> vec3<f32> {
    if (picked >= camera.area_count.x || !(probability > 0.0)) {
        return vec3<f32>(0.0);
    }
    // The portal sample is drawn before the rectangle's own sample is tested: the rectangle sample
    // is mostly occluded behind the aperture, and an early return for it must not drop the portal
    // draw or the portal estimator would be biased by the wall's acceptance (Y24).
    var portal_part = vec3<f32>(0.0);
    if (portal_has(picked)) {
        portal_part = portal_light(
            material,
            frame,
            wo,
            position,
            picked,
            probability,
            portal_pick,
            portal_uv,
            inside,
            geometric,
            hit_distance,
        );
    }
    let point = area_point(picked, across_down);
    let to_light = point - position;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0)) {
        return portal_part;
    }
    let distance = sqrt(distance_squared);
    let direction = to_light / distance;
    // The face emits from one side and within its spread: a vertex behind or outside it sees nothing.
    if (!area_emits_towards(picked, direction)) {
        return portal_part;
    }
    let local = to_local(frame, direction);
    if (local.z <= 0.0) {
        return portal_part;
    }
    let density = area_pdf(picked, point, position);
    if (!(density > 0.0)) {
        return portal_part;
    }
    let offset = surface_offset(geometric, hit_distance);
    let origin = position + offset;
    let reach = surface_reach(distance, offset, direction);
    var through = vec3<f32>(1.0);
    if (area_cast_shadow(picked)) {
        through = visibility(origin, direction, reach, inside, medium_absorption(material, inside));
    }
    if (!(through.r > 0.0 || through.g > 0.0 || through.b > 0.0)) {
        return portal_part;
    }
    let factors = area_factors_at(picked);
    let value = bsdf_eval_factored(material, wo, local, inside, factors.x, factors.y);
    let ies = area_ies_weight(picked, -direction);
    let radiance = spectral_colour(area_radiance_at(picked).rgb);
    let pdf = probability * density;
    if (!portal_has(picked)) {
        let mis = select(balance(pdf, bsdf_pdf(material, wo, local, inside)), 1.0, direct_only(material));
        return value * local.z * radiance * LIGHT_EXPOSURE * ies * through * (mis / pdf);
    }
    // A light with a portal keeps this area sample and adds the portal sample beside it, both
    // sharing one path with the BSDF sample by the three-way power heuristic (Y24).
    let bsdf_density = bsdf_pdf(material, wo, local, inside);
    let portal_density = probability * portal_pdf(picked, point, position);
    let mis = select(power_three(pdf, portal_density, bsdf_density), 1.0, direct_only(material));
    let area_part = value * local.z * radiance * LIGHT_EXPOSURE * ies * through * (mis / pdf);
    return area_part + portal_part;
}

// ---------------------------------------------------------------------------------------------------
// The integrator.
// ---------------------------------------------------------------------------------------------------

// The camera ray of one sample, built the way `view::camera_ray` builds it: the sample is the pixel's
// centre plus a jitter inside the pixel, the normalised coordinate grows upwards while the row index
// grows downwards, and the projection is the viewport's own.
//
// A lens bends the same ray: `lens_sample` is a point of the unit square, which becomes a point of the
// lens disc, and the ray runs from there to the point of the focal plane the pinhole ray would have
// met (`view::camera_ray_through`, Y5). A pinhole takes the pinhole branch and costs one comparison.
fn camera_ray(sample_position: vec2<f32>, lens_sample: vec2<f32>) -> Ray {
    let width = camera.view.z;
    let height = camera.view.w;
    // The sample is in the cropped window's own pixels; the camera's normalised coordinates are the
    // full frame's, so a cropped ray is the ray the full render takes at that pixel.
    let full_x = camera.window.x + sample_position.x / width * camera.window.z;
    let full_y = camera.window.y + sample_position.y / height * camera.window.w;
    let x = clamp(full_x / camera.frame.x * 2.0 - 1.0, -16.0, 16.0);
    let y = clamp(1.0 - full_y / camera.frame.y * 2.0, -16.0, 16.0);
    let half_height = camera.view.x;
    let aspect = camera.view.y;
    if (camera.eye.w > 0.5) {
        let half_width = half_height * aspect;
        let origin = camera.eye.xyz + camera.right.xyz * (x * half_width) + camera.up.xyz * (y * half_height);
        return make_ray(origin, camera.forward.xyz);
    }
    let direction =
        camera.forward.xyz + camera.right.xyz * (x * half_height * aspect) + camera.up.xyz * (y * half_height);
    if (camera.lens.z > 0.5 && camera.lens.x > 0.0) {
        let cosine = dot(safe_normalize(direction), camera.forward.xyz);
        if (cosine > 1.0e-9) {
            let focal = camera.eye.xyz + direction * (camera.lens.y / cosine);
            let disc = concentric_disc(lens_sample) * camera.lens.x;
            let lens_point = camera.eye.xyz + camera.right.xyz * disc.x + camera.up.xyz * disc.y;
            return make_ray(lens_point, focal - lens_point);
        }
    }
    return make_ray(camera.eye.xyz, direction);
}

// The concentric map of Shirley and Chiu, which is `sampler::concentric_disc`: a point of the unit
// square becomes a point of the unit disc, uniform by area, with no seam running out of its middle.
fn concentric_disc(u: vec2<f32>) -> vec2<f32> {
    let x = 2.0 * u.x - 1.0;
    let y = 2.0 * u.y - 1.0;
    if (x == 0.0 && y == 0.0) {
        return vec2<f32>(0.0);
    }
    var radius = x;
    var angle = 0.7853981633974483 * (y / x);
    if (abs(x) <= abs(y)) {
        radius = y;
        angle = 1.5707963267948966 - 0.7853981633974483 * (x / y);
    }
    return vec2<f32>(radius * cos(angle), radius * sin(angle));
}

// The variance of the mean of `count` samples, from their sum and their sum of squares, exactly as
// `crate::denoise::variance_of_mean` writes it: the unbiased sample variance divided by the count
// again. The two implementations are one formula, and the test that renders a shape whose variance is
// known is what keeps them one.
fn variance_of_mean(sum: vec3<f32>, squares: vec3<f32>, count: f32) -> vec3<f32> {
    if (!(count > 1.0)) {
        return vec3<f32>(0.0);
    }
    let denominator = count * (count - 1.0);
    return max(vec3<f32>(0.0), (squares - sum * sum / count) / denominator);
}

// The luminance of a colour, Rec. 709's weights, as `crate::denoise::luminance` writes them.
fn luminance_of(colour: vec3<f32>) -> f32 {
    return dot(colour, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Whether a pixel has taken enough samples and has a small enough error to stop being traced:
// `crate::denoise::retires`, whose wider bound arrives in `camera.denoise.w`. The switch-off run
// (`camera.strip.z == 0u`, `--no-retire`, Y39) never retires a pixel before the last sample.
fn retires(pixel: u32) -> bool {
    if (camera.strip.z == 0u) {
        return false;
    }
    let count = pixels[pixel].sum.w;
    if (count < camera.denoise.x) {
        return false;
    }
    let mean = pixels[pixel].sum.xyz / count;
    let variance = variance_of_mean(pixels[pixel].sum.xyz, pixels[pixel].squares.xyz, count);
    let mean_light = luminance_of(mean);
    let width = sqrt(max(luminance_of(variance), 0.0));
    // Zero samples are not proof that the surface is black: a dim pixel can see dark paths early
    // and lit paths later. Treat it as unconverged so it keeps sampling and the blend can lift it
    // from its neighbours instead of freezing a black hole (`crate::denoise::relative_error`).
    if (mean_light <= camera.denoise.z && width <= 0.0) {
        return false;
    }
    let light = max(mean_light, camera.denoise.z);
    return width / light < camera.denoise.w;
}

// A stable id of the face's material (Y41): the finish, coat, decor pictures, relief and optics
// that `material_of` reads. Two neighbouring pixels belong to one material only when the same id
// comes back; the albedo and geometry stops stay beside it.
fn mix_material(current: u32, value: u32) -> u32 {
    return hash(current ^ (value + 0x9e3779b9u + (current << 6u) + (current >> 2u)));
}

fn material_id_of(face: Face) -> u32 {
    var id = 0x811c9dc5u;
    id = mix_material(id, bitcast<u32>(face.finish.x));
    id = mix_material(id, bitcast<u32>(face.finish.y));
    id = mix_material(id, bitcast<u32>(face.finish.z));
    id = mix_material(id, bitcast<u32>(face.finish.w));
    id = mix_material(id, bitcast<u32>(face.colour.w));
    id = mix_material(id, bitcast<u32>(face.tint.x));
    id = mix_material(id, bitcast<u32>(face.tint.y));
    id = mix_material(id, bitcast<u32>(face.tint.z));
    id = mix_material(id, bitcast<u32>(face.tint.w));
    id = mix_material(id, bitcast<u32>(face.uv_b.z));
    id = mix_material(id, bitcast<u32>(face.uv_b.w));
    id = mix_material(id, face.decor.x);
    id = mix_material(id, face.decor.y);
    id = mix_material(id, face.decor.z);
    id = mix_material(id, face.decor.w);
    id = mix_material(id, bitcast<u32>(face.sheen.x));
    id = mix_material(id, bitcast<u32>(face.sheen.y));
    id = mix_material(id, bitcast<u32>(face.sheen.z));
    id = mix_material(id, bitcast<u32>(face.sheen.w));
    id = mix_material(id, bitcast<u32>(face.sheen_tint.w));
    id = mix_material(id, bitcast<u32>(face.coat_tint.w));
    id = mix_material(id, bitcast<u32>(face.optics.x));
    id = mix_material(id, bitcast<u32>(face.optics.y));
    id = mix_material(id, bitcast<u32>(face.optics.z));
    id = mix_material(id, bitcast<u32>(face.optics.w));
    id = mix_material(id, bitcast<u32>(face.emboss_uv_b.w));
    return select(id, 1u, id == 0u);
}

// What the primary ray meets, as the filter reads it: the surface's albedo, shading and geometric
// normals, distance, roughness, material and shadow visibility. One ray, from the pixel's centre, and
// the same answers the path's first bounce would give — a light's face, a body, or the studio (Y4,
// Y6, Y41).
fn write_guide(pixel: u32, guide_ray: Ray) {
    let hit = trace(guide_ray, FAR_AWAY, false);
    let face_of_light = trace_area(guide_ray, select(FAR_AWAY, hit.t, hit.t > 0.0));
    if (face_of_light >= 0) {
        let index = u32(face_of_light);
        let distance = intersect_area(guide_ray, index, FAR_AWAY);
        let normal = area_normal(index);
        // The guide faces the ray, exactly as a body's hit normal does, so the filter compares two
        // normals written the same way. A back face never reaches here: it is not a surface.
        pixels[pixel].albedo = vec4<f32>(area_radiance_at(index).rgb, distance);
        pixels[pixel].normal = vec4<f32>(-normal, 1.0);
        pixels[pixel].geometric = vec4<f32>(-normal, 0.0);
        pixels[pixel].material = vec4<u32>(4294967294u, 0u, 0u, 0u);
        return;
    }
    if (hit.t > 0.0) {
        let point = guide_ray.origin + guide_ray.direction * hit.t;
        let face = hit_face(hit);
        let material = material_of(face, point);
        pixels[pixel].albedo = vec4<f32>(material.albedo, hit.t);
        pixels[pixel].normal = vec4<f32>(hit.normal, material.roughness);
        pixels[pixel].geometric = vec4<f32>(hit.geometric, 0.0);
        pixels[pixel].material = vec4<u32>(material_id_of(face), 0u, 0u, 0u);
        return;
    }
    pixels[pixel].albedo = vec4<f32>(camera.environment.xyz, FAR_AWAY);
    pixels[pixel].normal = vec4<f32>(-guide_ray.direction, 1.0);
    pixels[pixel].geometric = vec4<f32>(-guide_ray.direction, 0.0);
    pixels[pixel].material = vec4<u32>(1u, 0u, 0u, 0u);
}

// ---------------------------------------------------------------------------------------------------
// The photon map (Y26): one forward pass stores flux in a world grid, and the image path gathers it
// at every diffuse surface. The estimates are fixed-point integer sums, so the atomic additions are
// exact and the output is independent of thread order; the grid is a dense table over the frame's
// bounds (at most 32³ cells, 512 KB).
// ---------------------------------------------------------------------------------------------------

// Whether a surface is the diffuse receiver the photon map gathers at: matte, non-metal, opaque.
// It is the same predicate that classifies a first diffuse bounce in the path's own split.
fn is_diffuse_surface(material: Material) -> bool {
    return material.transmission <= 0.01 && material.metallic <= 0.01 && material.roughness >= 0.35;
}

// Whether the diffuse surface's direct light is estimated by the light strategies alone: with the
// photon map on, the image path ends at that surface, so a multiple-importance weight that expected
// the BSDF-sampling complement from a next bounce would leave that share of the direct light out.
fn direct_only(material: Material) -> bool {
    return camera.photon_cells.w != 0u && is_diffuse_surface(material);
}

// The Lambertian outgoing-radiance factor a unit of incoming irradiance gives: the diffuse term of
// `bsdf_eval`, which is the receiver's own albedo over PI times its unoccluded diffuse shares.
fn diffuse_radiance_factor(material: Material, cos_o: f32) -> vec3<f32> {
    let metal = material.metallic;
    let transmittance = coat_transmittance(material, cos_o);
    let nonmetal = (1.0 - metal) * transmittance;
    let spec_share = dielectric_specular(material);
    let sheen = clamp(sheen_share(material), 0.0, 1.0);
    let diffuse_share = nonmetal * (1.0 - spec_share) * (1.0 - sheen);
    let scatter_share = clamp(material.subsurface, 0.0, 1.0);
    if (scatter_share <= 0.0) {
        return material.albedo * (diffuse_share / PI);
    }
    let subsurface = subsurface_reflectance(material.albedo, material.absorption, material.subsurface_radius);
    return (material.albedo * (1.0 - scatter_share) + subsurface * scatter_share) * (diffuse_share / PI);
}

// The compact hash grid (Y33): every entry is a cell and one of six normal bins, keyed by an
// open-addressing hash of the cell and bin. The table is sized by the grid resolution, not by the
// photon count, and holds fixed-point flux sums so integer additions stay exact and independent of
// thread order. Photon records carry the surface normal binned to one of six axis-and-sign bins:
// a receiver weights each bin by the cosine between its normal and the bin's axis (normalised on
// the dominant axis), so two parallel plates facing opposite ways no longer share each other's flux.

const PHOTON_ENTRY_WORDS: u32 = 5u;
const PHOTON_BINS: u32 = 6u;
const PHOTON_BIN_MASK: u32 = 5u;

// The cell coordinates of a world position, clamped to the grid's edge cells. A hit has a few ULPs
// of float error around a plane, and a surface sitting on the grid's minimum corner must not lose
// the half of its photons that fell a hair below the corner.
fn photon_cell_coords(position: vec3<f32>) -> vec3<i32> {
    let h = camera.photon_grid.w;
    let coord = (position - camera.photon_grid.xyz) / h;
    let dims = vec3<i32>(camera.photon_cells.xyz);
    return vec3<i32>(clamp(floor(coord), vec3<f32>(0.0), vec3<f32>(dims - vec3<i32>(1))));
}

// A cell's 24-bit code: eight bits per axis, enough for every grid the resolution cap allows.
fn photon_cell_code(cell: vec3<i32>) -> u32 {
    return (u32(cell.x) & 255u) | ((u32(cell.y) & 255u) << 8u) | ((u32(cell.z) & 255u) << 16u);
}

// The key of one cell and normal bin; the shader adds one so zero means an empty bucket.
fn photon_key(cell_code: u32, bin: u32) -> u32 {
    return cell_code | ((bin & PHOTON_BIN_MASK) << 24u);
}

// The normal bin of a shading normal: the axis with the largest absolute component and its sign.
fn photon_normal_bin(normal: vec3<f32>) -> u32 {
    let n = safe_normalize(normal);
    let a = abs(n);
    if (a.x >= a.y && a.x >= a.z) {
        return select(1u, 0u, n.x >= 0.0);
    }
    if (a.y >= a.z) {
        return select(3u, 2u, n.y >= 0.0);
    }
    return select(5u, 4u, n.z >= 0.0);
}

// The representative axis of one normal bin: +X, -X, +Y, -Y, +Z, -Z.
fn photon_bin_axis(bin: u32) -> vec3<f32> {
    if (bin == 0u) {
        return vec3<f32>(1.0, 0.0, 0.0);
    }
    if (bin == 1u) {
        return vec3<f32>(-1.0, 0.0, 0.0);
    }
    if (bin == 2u) {
        return vec3<f32>(0.0, 1.0, 0.0);
    }
    if (bin == 3u) {
        return vec3<f32>(0.0, -1.0, 0.0);
    }
    if (bin == 4u) {
        return vec3<f32>(0.0, 0.0, 1.0);
    }
    return vec3<f32>(0.0, 0.0, -1.0);
}

// The normal-aware weight of one bin at a receiver with `normal`: cosine between the bin's axis
// and the receiver normal when they face the same way, normalised on the dominant component so a
// flat surface whose normal falls inside a bin keeps weight one.
fn photon_bin_weight(bin: u32, normal: vec3<f32>, max_component: f32) -> f32 {
    let cosine = dot(photon_bin_axis(bin), normal);
    if (cosine <= 0.0 || !(max_component > 0.0)) {
        return 0.0;
    }
    return min(cosine / max_component, 1.0);
}

// Where the key hashes in the table: Wang's hash over the key, masked to the power-of-two size.
fn photon_bucket(key: u32, mask: u32) -> u32 {
    return hash(key * 0x9e3779b9u) & mask;
}

// Quantises `flux` into the grid's fixed-point channel units and adds it to the photon's cell and
// normal bin, claiming an empty bucket by compare-exchange when the key is new.
fn store_photon(position: vec3<f32>, normal: vec3<f32>, flux: vec3<f32>) {
    if (camera.photon_cells.w == 0u) {
        return;
    }
    let h = camera.photon_grid.w;
    if (!(h > 0.0)) {
        return;
    }
    let coord = (position - camera.photon_grid.xyz) / h;
    if (coord.x != coord.x || coord.y != coord.y || coord.z != coord.z) {
        return;
    }
    let cell = photon_cell_coords(position);
    let key = photon_key(photon_cell_code(cell), photon_normal_bin(normal)) + 1u;
    let mask = camera.photon_hash.x - 1u;
    var slot = photon_bucket(key, mask);
    var attempts = 0u;
    loop {
        attempts = attempts + 1u;
        if (attempts > 4096u) {
            return;
        }
        let base = slot * PHOTON_ENTRY_WORDS;
        let existing = atomicLoad(&photon_grid[base]);
        if (existing == key) {
            break;
        }
        if (existing == 0u) {
            let result = atomicCompareExchangeWeak(&photon_grid[base], 0u, key);
            if (result.exchanged || result.old_value == key) {
                break;
            }
            if (result.old_value == 0u) {
                continue;
            }
        }
        slot = (slot + 1u) & mask;
    }
    let base = slot * PHOTON_ENTRY_WORDS;
    let safe = select(vec3<f32>(0.0), flux, flux >= vec3<f32>(0.0));
    let scaled = min(safe * camera.photon_scale.xyz, vec3<f32>(1073741824.0));
    let q = vec3<u32>(floor(scaled + vec3<f32>(0.5)));
    if (q.x > 0u) {
        atomicAdd(&photon_grid[base + 1u], q.x);
    }
    if (q.y > 0u) {
        atomicAdd(&photon_grid[base + 2u], q.y);
    }
    if (q.z > 0u) {
        atomicAdd(&photon_grid[base + 3u], q.z);
    }
    atomicAdd(&photon_grid[base + 4u], 1u);
}

// Finds the base word of `key` in the open-addressing table, or NO_LIGHT when it is absent.
fn lookup_photon(key: u32, mask: u32) -> u32 {
    var slot = photon_bucket(key, mask);
    var attempts = 0u;
    loop {
        attempts = attempts + 1u;
        if (attempts > 4096u) {
            return NO_LIGHT;
        }
        let base = slot * PHOTON_ENTRY_WORDS;
        let existing = atomicLoad(&photon_grid[base]);
        if (existing == key) {
            return base;
        }
        if (existing == 0u) {
            return NO_LIGHT;
        }
        slot = (slot + 1u) & mask;
    }
    return NO_LIGHT;
}

// The quadratic B-spline weight of one of the three cells around the sample on one axis.
fn photon_weight(offset: i32, fraction: f32) -> f32 {
    if (offset == -1) {
        return 0.5 * (1.0 - fraction) * (1.0 - fraction);
    }
    if (offset == 0) {
        return 0.5 + fraction * (1.0 - fraction);
    }
    return 0.5 * fraction * fraction;
}

// The sum of fixed-point flux over the normal bins compatible with `normal` in one cell, weighted
// by the normal-aware kernel. Bins are visited in ascending order and each reads one entry, so the
// floating-point sum is independent of thread order.
fn photon_cell_flux(cell: vec3<i32>, normal: vec3<f32>, max_component: f32, mask: u32) -> vec3<f32> {
    let code = photon_cell_code(cell);
    var value = vec3<f32>(0.0);
    for (var bin = 0u; bin < PHOTON_BINS; bin = bin + 1u) {
        let normal_weight = photon_bin_weight(bin, normal, max_component);
        if (!(normal_weight > 0.0)) {
            continue;
        }
        let base = lookup_photon(photon_key(code, bin) + 1u, mask);
        if (base == NO_LIGHT) {
            continue;
        }
        let flux = vec3<f32>(
            f32(atomicLoad(&photon_grid[base + 1u])),
            f32(atomicLoad(&photon_grid[base + 2u])),
            f32(atomicLoad(&photon_grid[base + 3u])),
        );
        value = value + flux * normal_weight;
    }
    return value;
}

// The irradiance at `position` estimated from the cells around it on the surface's tangent plane,
// in the tracer's own units: a 3x3 B-spline kernel over the two tangent axes of the dominant face
// axis on the one cell layer that holds the surface, summed over the normal-aware bins. The
// tangent weights sum to one, so the flux sum divided by the cell's area `h²` is irradiance without
// a factor lost along the normal.
fn gather_photons(position: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    if (camera.photon_cells.w == 0u) {
        return vec3<f32>(0.0);
    }
    let h = camera.photon_grid.w;
    if (!(h > 0.0)) {
        return vec3<f32>(0.0);
    }
    let dims = vec3<i32>(camera.photon_cells.xyz);
    let coord = (position - camera.photon_grid.xyz) / h;
    let floor_coord = floor(coord);
    let frac = coord - floor_coord;
    let base = vec3<i32>(floor_coord);
    let unit = safe_normalize(normal);
    let absn = abs(unit);
    let max_component = max(absn.x, max(absn.y, absn.z));
    if (!(max_component > 0.0)) {
        return vec3<f32>(0.0);
    }
    let mask = camera.photon_hash.x - 1u;
    var sum = vec3<f32>(0.0);
    var weight_sum = 0.0;
    // The kernel is normalised over the cells inside the grid: a truncated B-spline near the frame's
    // border still weights its valid cells to one, so an edge cell is not counted twice and a
    // constant flux density stays constant up to the border.
    if (absn.z >= absn.x && absn.z >= absn.y) {
        let cz = clamp(base.z, 0, dims.z - 1);
        for (var i = -1; i <= 1; i = i + 1) {
            let cx = base.x + i;
            if (cx >= 0 && cx < dims.x) {
                let wi = photon_weight(i, frac.x);
                for (var j = -1; j <= 1; j = j + 1) {
                    let cy = base.y + j;
                    if (cy >= 0 && cy < dims.y) {
                        let w = wi * photon_weight(j, frac.y);
                        weight_sum = weight_sum + w;
                        sum = sum + w * photon_cell_flux(vec3<i32>(cx, cy, cz), unit, max_component, mask);
                    }
                }
            }
        }
    } else if (absn.y >= absn.x) {
        let cy = clamp(base.y, 0, dims.y - 1);
        for (var i = -1; i <= 1; i = i + 1) {
            let cx = base.x + i;
            if (cx >= 0 && cx < dims.x) {
                let wi = photon_weight(i, frac.x);
                for (var j = -1; j <= 1; j = j + 1) {
                    let cz = base.z + j;
                    if (cz >= 0 && cz < dims.z) {
                        let w = wi * photon_weight(j, frac.z);
                        weight_sum = weight_sum + w;
                        sum = sum + w * photon_cell_flux(vec3<i32>(cx, cy, cz), unit, max_component, mask);
                    }
                }
            }
        }
    } else {
        let cx = clamp(base.x, 0, dims.x - 1);
        for (var i = -1; i <= 1; i = i + 1) {
            let cy = base.y + i;
            if (cy >= 0 && cy < dims.y) {
                let wi = photon_weight(i, frac.y);
                for (var j = -1; j <= 1; j = j + 1) {
                    let cz = base.z + j;
                    if (cz >= 0 && cz < dims.z) {
                        let w = wi * photon_weight(j, frac.z);
                        weight_sum = weight_sum + w;
                        sum = sum + w * photon_cell_flux(vec3<i32>(cx, cy, cz), unit, max_component, mask);
                    }
                }
            }
        }
    }
    if (weight_sum > 0.0) {
        sum = sum / weight_sum;
    }
    let scale = camera.photon_scale.xyz;
    let density = vec3<f32>(
        select(0.0, sum.x / max(scale.x, 1.0e-9), scale.x > 0.0),
        select(0.0, sum.y / max(scale.y, 1.0e-9), scale.y > 0.0),
        select(0.0, sum.z / max(scale.z, 1.0e-9), scale.z > 0.0),
    );
    // Fixed-point flux is per cell; dividing by the cell's cross-section `h²` is irradiance.
    return density * camera.photon_scale.w;
}

// ---------------------------------------------------------------------------------------------------
// The direct-light reservoir: true ReSTIR DI (Y29 reworked by Y78).
//
// A pixel keeps one weighted winner per bounce depth (two halves, double buffered by sample). The
// target p_hat is evaluated without visibility during resampling; one shadow ray is traced for the
// final selected sample. Neighbour reservoirs are reused only across matching geometry (normal,
// depth, material), converted by the area-light solid-angle Jacobian (stored source density over
// current source density), and merged with weighted reservoir sampling.
// ---------------------------------------------------------------------------------------------------

// The light word's top bit marks a rectangular light; its low bits are the light's index. A point
// light carries its index plus one, so zero can mean "no sample" (a fresh buffer's zeros too).
const RESERVOIR_AREA_BIT: u32 = 2147483648u;
const RESERVOIR_INVALID: u32 = 0u;

struct ReservoirTarget {
    colour: vec3<f32>,
    p_hat: f32,
    source: f32,
    direction: vec3<f32>,
    distance: f32,
};

struct ReservoirRecord {
    word: u32,
    uv: vec2<f32>,
    weight: f32,
    count: f32,
    position: vec3<f32>,
    material: u32,
    normal: vec3<f32>,
};

struct ReservoirCandidate {
    word: u32,
    uv: vec2<f32>,
};

struct ReservoirLight {
    colour: vec3<f32>,
};

// One uniform draw from a seed, for the reservoir's own candidates (not the Sobol sampler: the
// reservoir is randomised by design and its seeds are hashed from the pixel, sample and depth).
fn rand01(seed: u32) -> f32 {
    return fraction(hash(seed));
}

// Octahedral unit-normal packing into two eight-bit coordinates and a sixteen-bit material hash,
// enough for the 25-degree neighbour normal test (Y78).
fn reservoir_normal_pack(normal: vec3<f32>) -> u32 {
    let u = safe_normalize(normal);
    let l1 = abs(u.x) + abs(u.y) + abs(u.z);
    if (!(l1 > 0.0)) {
        return 0u;
    }
    var oct = u.xy / l1;
    if (u.z < 0.0) {
        let sx = select(-1.0, 1.0, oct.x >= 0.0);
        let sy = select(-1.0, 1.0, oct.y >= 0.0);
        oct = (vec2<f32>(1.0) - abs(oct.yx)) * vec2<f32>(sx, sy);
    }
    let q = vec2<i32>(clamp(floor((oct * 0.5 + vec2<f32>(0.5)) * 31.0 + vec2<f32>(0.5)), vec2<f32>(0.0), vec2<f32>(31.0)));
    return (u32(q.x) << 5u) | (u32(q.y) & 31u);
}

fn reservoir_normal_unpack(packed: u32) -> vec3<f32> {
    let qx = (packed >> 5u) & 31u;
    let qy = packed & 31u;
    let x = f32(qx) / 31.0 * 2.0 - 1.0;
    let y = f32(qy) / 31.0 * 2.0 - 1.0;
    var n = vec3<f32>(x, y, 1.0 - abs(x) - abs(y));
    if (n.z < 0.0) {
        let sx = select(-1.0, 1.0, n.x >= 0.0);
        let sy = select(-1.0, 1.0, n.y >= 0.0);
        n = vec3<f32>((1.0 - abs(n.y)) * sx, (1.0 - abs(n.x)) * sy, n.z);
    }
    return safe_normalize(n);
}

// One record is two `vec4`s: `[word, uv.x, uv.y, weight]` and `[position, packed normal and
// material as an exact f32 integer]`. The packed integer is 24 bits (7+7 octahedral normal bits
// and a 10-bit material hash), so it stays an ordinary finite float rather than a bit-cast NaN.
// Two bounce depths share the four `vec4`s of one pixel's half (128 bytes per pixel total).
fn reservoir_load(index: u32) -> ReservoirRecord {
    let a = light_mix[index];
    let b = light_mix[index + 1u];
    let word = bitcast<u32>(a.x);
    if (word == RESERVOIR_INVALID) {
        return ReservoirRecord(
            RESERVOIR_INVALID,
            vec2<f32>(0.0),
            0.0,
            0.0,
            vec3<f32>(0.0),
            0u,
            vec3<f32>(0.0, 0.0, 1.0),
        );
    }
    let packed = u32(clamp(b.w, 0.0, 16777215.0));
    return ReservoirRecord(
        word,
        a.yz,
        a.w,
        f32(packed & 255u),
        b.xyz,
        (packed >> 8u) & 63u,
        reservoir_normal_unpack(packed >> 14u),
    );
}

fn reservoir_store(index: u32, record: ReservoirRecord) {
    let count_bits = min(u32(record.count), 255u);
    let material_bits = record.material & 63u;
    let normal_bits = reservoir_normal_pack(record.normal) & 1023u;
    let packed = count_bits | (material_bits << 8u) | (normal_bits << 14u);
    light_mix[index] = vec4<f32>(bitcast<f32>(record.word), record.uv.x, record.uv.y, record.weight);
    light_mix[index + 1u] = vec4<f32>(record.position.x, record.position.y, record.position.z, f32(packed));
}

// The unshadowed target of `word`/`uv` at the current vertex: the light's contribution times its
// multiple-importance weight against BSDF sampling, its luminance (the RIS scalar), and its source
// density `q`. No shadow ray is traced here (Y78); the selected winner alone gets one visibility
// test at the end of reservoir_light. A point light is a delta, so its weight is one; a diffuse
// surface under the photon map ends on this vertex (`direct_only`), so its weight is one too. A
// rectangle is sampled uniformly over its face when the reservoir is on, not through a portal.
fn reservoir_target(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    inside: bool,
    word: u32,
    uv: vec2<f32>,
) -> ReservoirTarget {
    let zero = ReservoirTarget(vec3<f32>(0.0), 0.0, 0.0, vec3<f32>(0.0), 0.0);
    if (word == 0u) {
        return zero;
    }
    if ((word & RESERVOIR_AREA_BIT) == 0u) {
        let index = word - 1u;
        if (index >= camera.counts.w) {
            return zero;
        }
        let share = point_share(index);
        let source = camera.reservoir_share.x * share;
        if (!(share > 0.0) || !(source > 0.0)) {
            return zero;
        }
        let point_spot = point_spot_at(index);
        let radius = max(point_spot.z, 0.0);
        var light_position = point_position_at(index);
        if (radius > 0.0) {
            light_position = light_position + sample_sphere_point(uv) * radius;
        }
        let to_light = light_position - position;
        let distance_squared = dot(to_light, to_light);
        if (!(distance_squared > 0.0)) {
            return zero;
        }
        let distance = sqrt(distance_squared);
        let direction = to_light / distance;
        let local = to_local(frame, direction);
        if (!(local.z > 0.0)) {
            return zero;
        }
        let factors = point_factors_at(index);
        let value = bsdf_eval_factored(material, wo, local, inside, factors.x, factors.y);
        let point_colour = point_colour_at(index);
        let irradiance = LIGHT_EXPOSURE * point_colour.a * 1.0e6 / (4.0 * PI * distance_squared);
        let ies = point_ies_weight(index, -direction);
        let spot = point_spot_weight(index, -direction);
        let colour = value * local.z * spectral_colour(point_colour.rgb) * irradiance * ies * spot;
        return ReservoirTarget(colour, luminance_of(colour), source, direction, distance);
    }
    let index = word & 2147483647u;
    if (index >= camera.area_count.x) {
        return zero;
    }
    let share = area_share_of(index);
    if (!(share > 0.0)) {
        return zero;
    }
    let point = area_point(index, uv);
    let to_light = point - position;
    let distance_squared = dot(to_light, to_light);
    if (!(distance_squared > 0.0)) {
        return zero;
    }
    let distance = sqrt(distance_squared);
    let direction = to_light / distance;
    if (!area_emits_towards(index, direction)) {
        return zero;
    }
    let local = to_local(frame, direction);
    if (!(local.z > 0.0)) {
        return zero;
    }
    let area_density = area_pdf(index, point, position);
    let source = camera.reservoir_share.y * share * area_density;
    if (!(source > 0.0)) {
        return zero;
    }
    let factors = area_factors_at(index);
    let value = bsdf_eval_factored(material, wo, local, inside, factors.x, factors.y);
    let ies = area_ies_weight(index, -direction);
    let unweighted = value * local.z * spectral_colour(area_radiance_at(index).rgb) * LIGHT_EXPOSURE * ies;
    let bsdf_density = bsdf_pdf(material, wo, local, inside);
    let mis = select(balance(source, bsdf_density), 1.0, direct_only(material));
    let colour = unweighted * mis;
    return ReservoirTarget(colour, luminance_of(colour), source, direction, distance);
}

// One fresh candidate: a class (point or rectangle) by emitted power, a light inside the class by
// its alias table, and for a rectangle a uniform point on its face. The draws are arguments so the
// first candidate of a sample can take the Sobol sequence's own dimensions and keep the
// low-discrepancy stratification the plain light draw had.
fn reservoir_candidate(position: vec3<f32>, class_u: f32, pick_u: f32, uv: vec2<f32>) -> ReservoirCandidate {
    let invalid = ReservoirCandidate(RESERVOIR_INVALID, vec2<f32>(0.0));
    if (class_u < camera.reservoir_share.x) {
        let picked = pick_point_light(vec2<f32>(pick_u, 0.0));
        if (picked == NO_LIGHT || picked >= camera.counts.w) {
            return invalid;
        }
        let point_uv = select(vec2<f32>(0.0), uv, point_spot_at(picked).z > 0.0);
        return ReservoirCandidate(picked + 1u, point_uv);
    }
    let picked = pick_area_light(vec2<f32>(pick_u, 0.0));
    if (picked == NO_LIGHT || picked >= camera.area_count.x) {
        return invalid;
    }
    return ReservoirCandidate(picked | RESERVOIR_AREA_BIT, uv);
}

// The source density q of `word`/`uv` at a receiver position: the stored-record conversion reads
// it from the neighbour's stored position to apply the area-light solid-angle Jacobian.
fn reservoir_source(word: u32, uv: vec2<f32>, position: vec3<f32>) -> f32 {
    if (word == RESERVOIR_INVALID) {
        return 0.0;
    }
    if ((word & RESERVOIR_AREA_BIT) == 0u) {
        let index = word - 1u;
        if (index >= camera.counts.w) {
            return 0.0;
        }
        return camera.reservoir_share.x * point_share(index);
    }
    let index = word & 2147483647u;
    if (index >= camera.area_count.x) {
        return 0.0;
    }
    let share = area_share_of(index);
    if (!(share > 0.0)) {
        return 0.0;
    }
    let point = area_point(index, uv);
    return camera.reservoir_share.y * share * area_pdf(index, point, position);
}

// The ReSTIR DI estimator at one vertex (Y78): weighted reservoir sampling over the fresh draws
// and the geometry-compatible temporal/spatial neighbours' one stored winner each. The target is
// unshadowed during resampling; one visibility() ray is traced for the final selected winner.
fn reservoir_light(
    material: Material,
    frame: Frame,
    wo: vec3<f32>,
    position: vec3<f32>,
    inside: bool,
    material_key: u32,
    coords: vec2<u32>,
    pixel: u32,
    sample: u32,
    full_pixel: u32,
    bounce: u32,
    sobol_u: vec2<f32>,
    sobol_area_uv: vec2<f32>,
    geometric: vec3<f32>,
    hit_distance: f32,
) -> ReservoirLight {
    let zero = ReservoirLight(vec3<f32>(0.0));
    let width = u32(camera.view.z);
    let rows = camera.strip.y;
    let band_pixels = width * rows;
    let base = camera.reservoir.x;
    let half = sample & 1u;
    let previous = 1u - half;
    let base_seed = hash(
        hash(full_pixel * 0x9e3779b9u) ^ hash(sample * 0x85ebca6bu + bounce * 0x1b873593u + 0x165667b1u),
    );
    let lights = max(camera.reservoir.z, 1u);
    let current_normal = safe_normalize(frame.normal);
    let current_depth = max(dot(position - camera.eye.xyz, camera.forward.xyz), 1.0e-4);
    let current_material = hash(material_key) & 63u;
    // Opaque frames trace one shadow ray per fresh candidate and include its visibility in the
    // resampling target (Y78); spatial neighbours reuse the visibility of their stored winner,
    // which is why the final selected sample needs no second shadow ray there. Pane frames keep
    // the unshadowed target and trace the final winner's glass-aware visibility once.
    let opaque_shadows = camera.scene_flags.x == 0u;
    var total_weight = 0.0;
    var count = 0.0;
    var winner_word = RESERVOIR_INVALID;
    var winner_uv = vec2<f32>(0.0);
    var winner_colour = vec3<f32>(0.0);
    var winner_hat = 0.0;
    var winner_source = 0.0;
    var winner_direction = vec3<f32>(0.0, 0.0, 1.0);
    var winner_distance = 0.0;
    for (var k = 0u; k < lights; k = k + 1u) {
        let seed = hash(base_seed ^ hash(k * 0x9e3779b9u + 0x7f4a7c15u));
        var class_u = sobol_u.y;
        var pick_u = sobol_u.x;
        var uv = sobol_area_uv;
        if (k > 0u) {
            class_u = rand01(seed ^ 0x68e31da4u);
            pick_u = rand01(seed ^ 0x1b56c4e9u);
            uv = vec2<f32>(rand01(seed ^ 0x846ca68bu), rand01(seed ^ 0x9e3779b9u));
        }
        let candidate = reservoir_candidate(position, class_u, pick_u, uv);
        let seen = reservoir_target(material, frame, wo, position, inside, candidate.word, candidate.uv);
        count = count + 1.0;
        var visible = true;
        if (opaque_shadows && seen.p_hat > 0.0 && seen.source > 0.0) {
            let offset = surface_offset(geometric, hit_distance);
            let origin = position + offset;
            let reach = surface_reach(seen.distance, offset, seen.direction);
            let through = visibility(origin, seen.direction, reach, inside, medium_absorption(material, inside));
            visible = through.r + through.g + through.b > 0.0;
        }
        if (visible && seen.p_hat > 0.0 && seen.source > 0.0) {
            let weight = seen.p_hat / seen.source;
            total_weight = total_weight + weight;
            let draw = rand01(hash(seed ^ 0xa511e9b3u));
            if (draw * total_weight < weight) {
                winner_word = candidate.word;
                winner_uv = candidate.uv;
                winner_colour = seen.colour;
                winner_hat = seen.p_hat;
                winner_source = seen.source;
                winner_direction = seen.direction;
                winner_distance = seen.distance;
            }
        }
    }
    let offsets = array<vec2<i32>, 9>(
        vec2<i32>(0, 0),
        vec2<i32>(1, 0),
        vec2<i32>(-1, 0),
        vec2<i32>(0, 1),
        vec2<i32>(0, -1),
        vec2<i32>(1, 1),
        vec2<i32>(-1, 1),
        vec2<i32>(1, -1),
        vec2<i32>(-1, -1),
    );
    for (var n = 1u; n < 9u; n = n + 1u) {
        let nx = i32(coords.x) + offsets[n].x;
        let ny = i32(coords.y) + offsets[n].y;
        if (nx < 0 || ny < 0 || nx >= i32(width) || ny >= i32(rows)) {
            continue;
        }
        let neighbour = u32(ny) * width + u32(nx);
        let record_index = base + (previous * band_pixels + neighbour) * 4u + bounce * 2u;
        let record = reservoir_load(record_index);
        if (record.word == RESERVOIR_INVALID || !(record.weight > 0.0)) {
            continue;
        }
        // Geometry-aware rejection (Y78): the neighbour's winner is usable only on the same
        // surface patch — matching normal (25 degrees), relative depth (10%), world proximity
        // (10% of depth) and material.
        let neighbour_depth = max(dot(record.position - camera.eye.xyz, camera.forward.xyz), 1.0e-4);
        if (abs(current_depth - neighbour_depth) > 0.1 * current_depth) {
            continue;
        }
        if (length(position - record.position) > 0.1 * current_depth) {
            continue;
        }
        if (dot(current_normal, record.normal) < 0.9063078) {
            continue;
        }
        if (record.material != current_material) {
            continue;
        }
        let seen = reservoir_target(material, frame, wo, position, inside, record.word, record.uv);
        let neighbour_source = reservoir_source(record.word, record.uv, record.position);
        count = count + 1.0;
        if (seen.p_hat > 0.0 && seen.source > 0.0 && neighbour_source > 0.0) {
            let weight = seen.p_hat * record.weight * (neighbour_source / seen.source);
            total_weight = total_weight + weight;
            let draw = rand01(hash(base_seed ^ hash((n + 11u) * 0x9e3779b9u + 0x7f4a7c15u)));
            if (draw * total_weight < weight) {
                winner_word = record.word;
                winner_uv = record.uv;
                winner_colour = seen.colour;
                winner_hat = seen.p_hat;
                winner_source = seen.source;
                winner_direction = seen.direction;
                winner_distance = seen.distance;
            }
        }
    }
    let current_index = base + (half * band_pixels + pixel) * 4u + bounce * 2u;
    if (!(total_weight > 0.0) || !(winner_hat > 0.0) || !(winner_source > 0.0) || !(count > 0.0)) {
        reservoir_store(
            current_index,
            ReservoirRecord(
                RESERVOIR_INVALID,
                vec2<f32>(0.0),
                0.0,
                0.0,
                position,
                current_material,
                current_normal,
            ),
        );
        return zero;
    }
    let weight = total_weight / (count * winner_hat);
    reservoir_store(
        current_index,
        ReservoirRecord(
            winner_word,
            winner_uv,
            weight,
            min(count, 255.0),
            position,
            current_material,
            current_normal,
        ),
    );
    if (opaque_shadows) {
        return ReservoirLight(winner_colour * weight);
    }
    let offset = surface_offset(geometric, hit_distance);
    let origin = position + offset;
    let reach = surface_reach(winner_distance, offset, winner_direction);
    let through = visibility(origin, winner_direction, reach, inside, medium_absorption(material, inside));
    return ReservoirLight(winner_colour * weight * through);
}

// The photon pass: one thread per photon, emitted from a point light, a rectangular light or the
// key light, scattered through the frame's BSDFs and stored at every diffuse hit after the first
// scattering event (the direct first hit is the image path's own NEE and is not stored).
@compute @workgroup_size(64, 1, 1)
fn photons(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if (index >= camera.photon_control.x || camera.photon_cells.w == 0u) {
        return;
    }
    let seed = hash(index * 0x9e3779b9u ^ 0x5f356495u);
    let class_u = sample_1d(0u, index, seed);
    let total = max(f32(camera.photon_control.x), 1.0);
    let p_point = camera.photon_weights.x;
    let p_area = camera.photon_weights.y;
    let p_key = camera.photon_weights.z;
    let p_emitter = camera.photon_classes.x;
    let p_env = camera.photon_classes.y;
    let c_key = p_key;
    let c_area = c_key + p_area;
    let c_point = c_area + p_point;
    let c_emitter = c_point + p_emitter;
    var origin = vec3<f32>(0.0);
    var direction = vec3<f32>(0.0);
    var flux = vec3<f32>(0.0);
    var valid = false;
    if (class_u < c_key && p_key > 0.0) {
        let u = sample_pair(1u, index, seed) * 2.0 - vec2<f32>(1.0);
        origin = camera.photon_key_origin.xyz + camera.photon_key_u.xyz * u.x + camera.photon_key_v.xyz * u.y;
        var key_travel = -camera.key_direction.xyz;
        if (camera.key_direction.w > 0.0) {
            let cone_u = sample_pair(2u, index, seed);
            key_travel = sample_cone_direction(
                safe_normalize(key_travel),
                0.5 * min(camera.key_direction.w, PI),
                cone_u,
            );
        }
        direction = key_travel;
        flux = camera.key.xyz * (camera.photon_weights.w / (total * p_key));
        valid = true;
    } else if (class_u < c_area && p_area > 0.0) {
        let on = sample_pair(1u, index, seed);
        let picked = pick_area_light(sample_pair(3u, index, seed));
        if (picked != NO_LIGHT && picked < camera.area_count.x) {
            let share = area_share_of(picked);
            if (share > 0.0) {
                let point = area_point(picked, on);
                let normal = area_normal(picked);
                let frame = frame_of(normal);
                let hemi = sample_cosine(sample_pair(2u, index, seed));
                direction = to_world(frame, hemi);
                origin = point + surface_offset(normal, 0.0);
                let area_radiance = area_radiance_at(picked);
                let emitted = area_radiance.rgb * area_radiance.w * PI;
                flux = emitted * LIGHT_EXPOSURE * area_ies_weight(picked, direction) / (total * p_area * share);
                valid = true;
            }
        }
    } else if (class_u < c_point && p_point > 0.0) {
        let picked = pick_point_light(sample_pair(3u, index, seed));
        if (picked != NO_LIGHT && picked < camera.counts.w) {
            let share = point_share(picked);
            if (share > 0.0) {
                var point_origin = point_position_at(picked);
                let point_spot = point_spot_at(picked);
                let radius = max(point_spot.z, 0.0);
                if (radius > 0.0) {
                    let offset_u = sample_pair(2u, index, seed);
                    point_origin = point_origin + sample_sphere_point(offset_u) * radius;
                }
                origin = point_origin;
                let u = sample_pair(1u, index, seed);
                var spot_spread = 1.0;
                let point_direction = point_direction_at(picked);
                if (point_direction.w > 0.5) {
                    let half_angle = point_spot.x;
                    direction = sample_spot_direction(point_direction.xyz, half_angle, u);
                    spot_spread = 2.0 * PI * (1.0 - cos(clamp(half_angle, 0.0001, 1.5707963)))
                        * point_spot_weight(picked, direction);
                } else {
                    let z = 1.0 - 2.0 * u.x;
                    let r = sqrt(max(0.0, 1.0 - z * z));
                    let phi = 2.0 * PI * u.y;
                    direction = vec3<f32>(r * cos(phi), r * sin(phi), z);
                }
                let point_colour = point_colour_at(picked);
                let power = point_colour.rgb * point_colour.a * LIGHT_EXPOSURE * 1.0e6;
                flux = power * point_ies_weight(picked, direction) * spot_spread / (total * p_point * share);
                valid = true;
            }
        }
    } else if (class_u < c_emitter && p_emitter > 0.0) {
        let corners = sample_pair(1u, index, seed);
        let hemi = sample_pair(2u, index, seed);
        let pick = sample_pair(3u, index, seed);
        let slot = pick_emitter(pick);
        if (slot != NO_LIGHT && slot <= emitter_count()) {
            let share = emitter_share(slot);
            let face = world_face(emitter_face(slot), emitter_instance(slot));
            let area = face_area(face);
            if (share > 0.0 && area > 0.0) {
                let root = sqrt(clamp(corners.x, 0.0, 1.0));
                let second = clamp(corners.y, 0.0, 1.0);
                let first = 1.0 - root;
                let point =
                    face.a.xyz * first + face.b.xyz * (root * (1.0 - second)) + face.c.xyz * (root * second);
                var side_normal = face_normal(face);
                let two_sided = face.light.w > 0.5;
                if (two_sided && pick.y >= 0.5) {
                    side_normal = -side_normal;
                }
                let frame = frame_of(side_normal);
                let out = to_world(frame, sample_cosine(hemi));
                let emitted = emitted_radiance(face, point, out, FAR_AWAY);
                if (emitted.r > 0.0 || emitted.g > 0.0 || emitted.b > 0.0) {
                    let sides = select(1.0, 2.0, two_sided);
                    flux = emitted * (area * PI * sides / (total * p_emitter * share));
                    direction = out;
                    origin = point + surface_offset(side_normal, 0.0);
                    valid = true;
                }
            }
        }
    } else if (p_env > 0.0) {
        let env_pick = sample_pair(1u, index, seed);
        let env_jitter = sample_pair(2u, index, seed);
        let offset = sample_pair(3u, index, seed) * 2.0 - vec2<f32>(1.0);
        let sampled = sample_environment_map(env_pick, env_jitter);
        if (sampled.valid && sampled.pdf > 0.0) {
            let radius = camera.photon_bounds.w;
            let across = frame_of(sampled.direction);
            origin = camera.photon_bounds.xyz
                + across.tangent * (offset.x * radius)
                + across.bitangent * (offset.y * radius)
                + sampled.direction * (2.0 * radius + SURFACE_BIAS);
            direction = -sampled.direction;
            flux = sampled.radiance * (4.0 * radius * radius / (total * p_env * sampled.pdf));
            valid = true;
        }
    }
    if (!valid) {
        return;
    }
    var weight = vec3<f32>(1.0);
    var ray = make_ray(origin, direction);
    var extinction = vec3<f32>(0.0);
    var inside = false;
    var spectral_channel = 3u;
    let max_bounces = clamp(camera.frame.z, 1.0, f32(MAX_BOUNCE_LIMIT));
    var bounce = 0u;
    loop {
        let hit = trace(ray, FAR_AWAY, false);
        if (hit.t <= 0.0) {
            break;
        }
        weight = weight * exp(-extinction * hit.t);
        let face = hit_face(hit);
        let position = ray.origin + ray.direction * hit.t;
        var material = material_of(face, position);
        let shading = shading_normal(face, position, hit.normal, material);
        let frame = frame_of(shading);
        material.axis = axis_in_frame(vec3<f32>(face.a.w, face.b.w, face.c.w), frame);
        let wo = to_local(frame, -ray.direction);
        if (wo.z <= 0.0) {
            break;
        }
        if (bounce > 0u && is_diffuse_surface(material)) {
            store_photon(position, shading, flux * weight);
        }
        let bounce_seed = hash(seed ^ hash(bounce * 2u + 13u));
        let u = sample_pair(0u, index, bounce_seed);
        let pick = sample_1d(2u, index, bounce_seed);
        material.channel = spectral_channel;
        let scatter = sample_bsdf(material, wo, u, pick, inside);
        if (!scatter.valid) {
            break;
        }
        spectral_channel = scatter.channel;
        weight = weight * scatter.weight;
        if (scatter.transmitted) {
            inside = !inside;
            extinction = select(vec3<f32>(0.0), material.absorption, inside);
        }
        let out = to_world(frame, scatter.direction);
        // A transmitted BSDF ray crosses to the other side of the face it leaves; every other
        // scatter stays on the side the incoming ray met, so a below-plane bump sample is blocked.
        let side = select(hit.geometric, -hit.geometric, scatter.transmitted);
        ray = make_ray(position + surface_offset(side, hit.t), out);
        bounce = bounce + 1u;
        if (f32(bounce) >= max_bounces) {
            break;
        }
        if (bounce > RR_DEPTH) {
            let keep = clamp(max(weight.r, max(weight.g, weight.b)), 0.05, 1.0);
            let roulette = sample_1d(3u, index, bounce_seed);
            if (roulette >= keep) {
                break;
            }
            weight = weight / keep;
        }
    }
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let width = u32(camera.view.z);
    if (id.x >= camera.tile.z || id.y >= camera.tile.w) {
        return;
    }
    let col = camera.tile.x + id.x;
    let band_row = camera.tile.y + id.y;
    if (col >= width || band_row >= camera.strip.y) {
        return;
    }
    let pixel = band_row * width + col;
    if (pixel >= arrayLength(&pixels)) {
        return;
    }
    guide_visibility_sum = 0.0;
    guide_visibility_count = 0.0;
    guide_visibility_active = false;
    let sample = camera.counts.z;
    // A converged pixel costs nothing from here on: the sample it would take cannot move its mean
    // further than the image tolerates, and the count it stops at is the divisor the host averages by.
    // Sample zero always runs: the accumulators are reused between runs (Y67), so its sums replace
    // the previous run's values instead of adding to them.
    if (sample != 0u && retires(pixel)) {
        return;
    }
    // The sampler's seed is the pixel's place in the full frame, not in the cropped window, so a
    // cropped render takes the same samples as the full render at the same pixels.
    let full_col = u32(clamp(
        floor(camera.window.x + (f32(col) + 0.5) / camera.view.z * camera.window.z),
        0.0,
        camera.frame.x - 1.0,
    ));
    let full_row = u32(clamp(
        floor(camera.window.y + (f32(camera.strip.x + band_row) + 0.5) / camera.view.w * camera.window.w),
        0.0,
        camera.frame.y - 1.0,
    ));
    let full_pixel = full_row * u32(camera.frame.x) + full_col;
    // The scramble is per pixel and constant across its samples: changing it with `sample` would
    // move every point independently and destroy the Sobol net's stratification (`sampler.rs`).
    let pixel_seed = hash(full_pixel * 0x9e3779b9u);
    var spectral_response_value = vec3<f32>(1.0);
    if (spectral_on()) {
        let wavelength_u = rand01(hash(pixel_seed ^ hash(sample * 0x9e3779b1u + 0x7f4a7c15u)));
        path_wavelength = 380.0 + 400.0 * wavelength_u;
        spectral_response_value = spectral_rgb_response(path_wavelength);
    }
    let jitter = sample_pair(0u, sample, pixel_seed) - vec2<f32>(0.5);
    // The lens of one sample is the sampler's second pair, which is the eye's own: the pixel's jitter
    // and the point on the lens are the two draws a person notices first, so they keep the
    // sequence's stratification (Y5).
    let lens_sample = sample_pair(1u, sample, pixel_seed);
    // The row is the image's own row, not the strip's or the tile's: the camera ray must not know
    // about either.
    let row = f32(camera.strip.x + band_row);
    let centre = vec2<f32>(f32(col), row) + vec2<f32>(0.5);
    // The guide is what the filter knows about this pixel, so it is the pixel's own centre ray and
    // not the jittered sample: a guide taken through a random sub-pixel offset is noise of its own,
    // and a board's grain is exactly what it has to stop the filter at (Y4, Y9).
    if (sample == 0u) {
        write_guide(pixel, camera_ray(centre, vec2<f32>(0.5, 0.5)));
    }
    var ray = camera_ray(centre + jitter, lens_sample);
    let primary_origin = ray.origin;
    let primary_direction = ray.direction;
    var primary_distance = FAR_AWAY;
    // The path's own settings: a frame of before is twenty-four bounces and the tracer's high
    // ceiling; an explicit bounce count or firefly clamp changes only these two numbers.
    let max_bounces = clamp(camera.frame.z, 1.0, f32(MAX_BOUNCE_LIMIT));
    let sample_ceiling = clamp(camera.frame.w, 1.0e-6, MAX_SAMPLE_RADIANCE);
    let diffuse_limit = clamp(camera.budget.x, 1.0, f32(MAX_BOUNCE_LIMIT));
    let glossy_limit = clamp(camera.budget.y, 1.0, f32(MAX_BOUNCE_LIMIT));
    let transmission_limit = clamp(camera.budget.z, 1.0, f32(MAX_BOUNCE_LIMIT));
    let indirect_ceiling = clamp(camera.budget.w, 1.0e-6, MAX_SAMPLE_RADIANCE);

    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    // The same samples split into direct and indirect light by vertex (Y21, Y41). `indirect_path`
    // turns on at the first diffuse vertex of the path rather than being decided by the first bounce
    // alone, so a mirror or a pane keeps its own transmitted or reflected image in the direct part
    // while a bounce off any diffuse surface — even one reached through glazing — is indirect.
    // `radiance` stays the one total sum of the sample.
    var direct_sum = vec3<f32>(0.0);
    var indirect_sum = vec3<f32>(0.0);
    var indirect_path = false;
    // The light mix (Y27): one sum per channel, channel zero the world; never read when
    // `camera.mix.x` is zero, which is the byte-for-byte path of before.
    let mix_count = min(camera.mix.x, MIX_CHANNELS);
    var mix_sums = array<vec3<f32>, MIX_CHANNELS>(
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0),
        vec3<f32>(0.0)
    );
    // The medium the ray travels in, as its extinction per millimetre: air outside a pane, the
    // material's own tint inside it.
    var extinction = vec3<f32>(0.0);
    var inside = false;
    var spectral_channel = 3u;
    var bounce = 0u;
    var diffuse_bounces = 0u;
    var glossy_bounces = 0u;
    var transmission_bounces = 0u;
    // The shading normal and position of the vertex the current ray was scattered from, for the
    // sky's cosine-weighted NEE density when this ray escapes (Y32) and for the unified selector's
    // probability at that vertex when the ray finds a light or the environment (Y90).
    var last_normal = vec3<f32>(0.0, 0.0, 1.0);
    var last_position = vec3<f32>(0.0);
    // The density of the surface sample that produced the current ray, which is what a rectangle the
    // ray walks into is weighted against: the path could have been found by a light sample too (L2).
    var previous_pdf = 0.0;
    // The direct-light reservoir (Y29): active when the uniform says so; the switch-off run never
    // reads the buffer and takes the old path byte for byte.
    let reservoir_active = camera.reservoir.y != 0u;
    let reservoir_slots = camera.reservoir.w;
    loop {
        let hit = trace(ray, FAR_AWAY, bounce == 0u);
        let face_of_light = trace_area(ray, select(FAR_AWAY, hit.t, hit.t > 0.0));
        if (face_of_light >= 0) {
            // A rectangle is one-sided and emits from the side it faces: `intersect_area` has already
            // refused its back, so a ray that arrives here is in front of it and the path ends with
            // the face's radiance. A ray behind it passes through as if the pane were not there.
            let index = u32(face_of_light);
            let distance = intersect_area(ray, index, FAR_AWAY);
            if (bounce == 0u) {
                primary_distance = distance;
            }
            let point = ray.origin + ray.direction * distance;
            // What a light sample would have paid for this path: the face's own density times the
            // share the alias table gave it, so the two strategies share one path exactly. A vertex
            // that estimated its light with a reservoir (Y29) sampled the same face with the class
            // share and the portal mixture density, so the two weights add to one pointwise.
            let area_density = area_pdf(index, point, ray.origin);
            var weight = 1.0;
            if (bounce > 0u) {
                if (reservoir_active && bounce <= reservoir_slots) {
                    let light_pdf = area_share_of(index) * camera.reservoir_share.y * area_density;
                    weight = balance(previous_pdf, light_pdf);
                } else {
                    let probability = light_source_probability(
                        SOURCE_AREA,
                        index,
                        last_position,
                        last_normal,
                        true,
                    );
                    let light_pdf = probability * area_density;
                    if (portal_has(index)) {
                        let portal_pdf_value = probability * portal_pdf(index, point, ray.origin);
                        weight = power_three(previous_pdf, light_pdf, portal_pdf_value);
                    } else {
                        weight = balance(previous_pdf, light_pdf);
                    }
                }
            }
            let ies = area_ies_weight(index, -ray.direction);
            let term = throughput * spectral_colour(area_radiance_at(index).rgb) * LIGHT_EXPOSURE * ies * weight;
            radiance = radiance + term;
            if (indirect_path) { indirect_sum = indirect_sum + term; } else { direct_sum = direct_sum + term; }
            if (mix_count > 0u) {
                mix_add(&mix_sums, area_mix_of(index), term);
            }
            break;
        }
        if (hit.t <= 0.0) {
            if (bounce == 0u) {
                primary_distance = FAR_AWAY;
            }
            // Nothing there: what the ray sees is the environment, which is the studio the workshop
            // does not build, the HDRI map, or the physical sky (Y32).
            var env_weight = 1.0;
            if (bounce > 0u) {
                let reduced = reservoir_active && bounce <= reservoir_slots;
                let probability = light_source_probability(
                    SOURCE_ENVIRONMENT,
                    0u,
                    last_position,
                    last_normal,
                    !reduced,
                );
                if (camera.environment_map.z > 0.5) {
                    env_weight = balance(previous_pdf, probability * environment_pdf(ray.direction));
                } else if (camera.sky_zenith.w > 0.5) {
                    let sky_pdf = max(dot(last_normal, ray.direction), 0.0) / PI;
                    env_weight = balance(previous_pdf, probability * sky_pdf);
                }
            }
            let term = throughput * spectral_colour(environment_radiance(ray.direction)) * env_weight;
            radiance = radiance + term;
            if (indirect_path) { indirect_sum = indirect_sum + term; } else { direct_sum = direct_sum + term; }
            if (mix_count > 0u) {
                mix_add(&mix_sums, 0u, term);
            }
            // A finite sun is a cone of directions the BSDF sample can land in; its radiance is
            // weighted against the light strategy at the previous vertex (Y98). A zero-angle sun
            // stays a delta and never reaches this branch.
            if (camera.key.w > 0.5 && camera.key_direction.w > 0.0) {
                let half_angle = 0.5 * min(camera.key_direction.w, PI);
                let axis = safe_normalize(camera.key_direction.xyz);
                if (dot(ray.direction, axis) >= cos(half_angle)) {
                    let omega = cone_solid_angle(half_angle);
                    var sun_weight = 1.0;
                    if (bounce > 0u) {
                        let reduced = reservoir_active && bounce <= reservoir_slots;
                        let probability = light_source_probability(
                            SOURCE_KEY,
                            0u,
                            last_position,
                            last_normal,
                            !reduced,
                        );
                        let light_pdf = select(0.0, probability / omega, omega > 0.0 && probability > 0.0);
                        sun_weight = select(0.0, balance(previous_pdf, light_pdf), light_pdf > 0.0);
                    }
                    if (sun_weight > 0.0) {
                        let sun_term = throughput * spectral_colour(camera.key.xyz)
                            * cone_radiance_scale(half_angle) * sun_weight;
                        radiance = radiance + sun_term;
                        if (indirect_path) {
                            indirect_sum = indirect_sum + sun_term;
                        } else {
                            direct_sum = direct_sum + sun_term;
                        }
                        if (mix_count > 0u) {
                            mix_add(&mix_sums, camera.mix.y, sun_term);
                        }
                    }
                }
            }
            for (var sun_index = 0u; sun_index < camera.sun_table.y; sun_index = sun_index + 1u) {
                let sun_word = sun_direction_at(sun_index);
                if (!(sun_word.w > 0.0)) {
                    continue;
                }
                let half_angle = 0.5 * min(sun_word.w, PI);
                let axis = safe_normalize(sun_word.xyz);
                if (dot(ray.direction, axis) < cos(half_angle)) {
                    continue;
                }
                let omega = cone_solid_angle(half_angle);
                var sun_weight = 1.0;
                if (bounce > 0u) {
                    let reduced = reservoir_active && bounce <= reservoir_slots;
                    let probability = light_source_probability(
                        SOURCE_SUN,
                        sun_index,
                        last_position,
                        last_normal,
                        !reduced,
                    );
                    let light_pdf = select(0.0, probability / omega, omega > 0.0 && probability > 0.0);
                    sun_weight = select(0.0, balance(previous_pdf, light_pdf), light_pdf > 0.0);
                }
                if (sun_weight > 0.0) {
                    let sun_term = throughput * spectral_colour(sun_colour_at(sun_index))
                        * cone_radiance_scale(half_angle) * sun_weight;
                    radiance = radiance + sun_term;
                    if (indirect_path) {
                        indirect_sum = indirect_sum + sun_term;
                    } else {
                        direct_sum = direct_sum + sun_term;
                    }
                    if (mix_count > 0u) {
                        mix_add(&mix_sums, sun_mix_of(sun_index), sun_term);
                    }
                }
            }
            break;
        }
        if (bounce == 0u) {
            primary_distance = hit.t;
        }
        // Beer and Lambert: the beam lost this much on the way to the surface it just met.
        throughput = throughput * exp(-extinction * hit.t);
        let face = hit_face(hit);
        let position = ray.origin + ray.direction * hit.t;
        var material = material_of(face, position);
        // The emitted light the path meets: the camera sees the emitter itself, untouched by the near
        // fade, and a scattered ray weighs its own sample against the emitting-face light strategy.
        if (bounce == 0u) {
            let term = throughput * emitted_radiance(face, position, -ray.direction, FAR_AWAY);
            radiance = radiance + term;
            if (indirect_path) { indirect_sum = indirect_sum + term; } else { direct_sum = direct_sum + term; }
            if (mix_count > 0u) {
                mix_add(&mix_sums, 0u, term);
            }
        } else {
            let emission = emitted_radiance(face, position, -ray.direction, hit.t);
            let reduced = reservoir_active && bounce <= reservoir_slots;
            let probability = light_source_probability(
                SOURCE_EMITTER,
                0u,
                last_position,
                last_normal,
                !reduced,
            );
            let light_pdf = emitter_pdf(face, position, ray.origin, probability);
            let term = throughput * emission * balance(previous_pdf, light_pdf);
            radiance = radiance + term;
            if (indirect_path) { indirect_sum = indirect_sum + term; } else { direct_sum = direct_sum + term; }
            if (mix_count > 0u) {
                mix_add(&mix_sums, 0u, term);
            }
        }
        let shading = shading_normal(face, position, hit.normal, material);
        let frame = frame_of(shading);
        material.axis = axis_in_frame(vec3<f32>(face.a.w, face.b.w, face.c.w), frame);
        let wo = to_local(frame, -ray.direction);
        if (wo.z <= 0.0) {
            break;
        }
        let bounce_seed = hash(pixel_seed ^ hash(bounce * 2u + 1u));
        // The surface draw keeps the primary Sobol pair with the per-bounce Owen scramble; the light
        // strategies take disjoint dimensions from the 32-dimensional table (Y79), so a secondary
        // bounce's area or emitter draw is not a second reading of the surface pair.
        let bounce_pair = (bounce % 4u) * 4u;
        let u = sample_pair(0u, sample, bounce_seed);
        let pick = sample_1d(2u, sample, bounce_seed);
        // The rectangle's point on its face is its own pair of dimensions so the light sample is
        // not correlated with the surface's own (L2); the unified selector picks the source itself
        // from its own dimension (Y90).
        let area_point_uv = sample_pair(bounce_pair + 3u, sample, bounce_seed);
        let source_u = sample_1d(4u, sample, bounce_seed);
        // The finite sun cone and the finite point/spot sphere draw from their own pair under their
        // own seed (Y98); a delta source never reads it, so a legacy frame keeps every draw.
        let size_seed = hash(bounce_seed ^ 0x9b1dc3a7u);
        let size_uv = sample_pair(bounce_pair + 2u, sample, size_seed);
        // The emitting face's draws are their own pair under their own seed (Y18).
        let emitter_seed = hash(bounce_seed ^ 0x9e3779b9u);
        let emitter_pick = sample_pair(bounce_pair + 0u, sample, emitter_seed);
        let emitter_corners = sample_pair(bounce_pair + 1u, sample, emitter_seed);
        // The portal's point on the opening is drawn only when the frame carries an aperture, so a
        // scene with no portal takes the same draws and the same arithmetic it always did (Y24).
        var portal_pick = 0.0;
        var portal_uv = vec2<f32>(0.0);
        if (camera.portal_mask.x != 0u) {
            let portal_seed = hash(bounce_seed ^ 0xc2b2ae35u);
            portal_uv = sample_pair(0u, sample, portal_seed);
            portal_pick = sample_1d(2u, sample, portal_seed);
        }
        var env_pick = vec2<f32>(0.0);
        var env_uv = vec2<f32>(0.5);
        if (camera.environment_map.z > 0.5 || camera.sky_zenith.w > 0.5) {
            let env_seed = hash(bounce_seed ^ 0x51f15e5du);
            env_pick = sample_pair(0u, sample, env_seed);
            env_uv = sample_pair(1u, sample, env_seed);
        }
        let use_reservoir = reservoir_active && bounce < reservoir_slots;
        let material_key = select(0u, material_id_of(face), use_reservoir);
        guide_visibility_active = bounce == 0u;
        var direct_light_parts = DirectLight(
            vec3<f32>(0.0),
            vec3<f32>(0.0),
            vec3<f32>(0.0),
            vec3<f32>(0.0),
            vec3<f32>(0.0),
            0u,
        );
        direct_light_parts = direct_light(
            material,
            frame,
            wo,
            position,
            source_u,
            size_uv,
            area_point_uv,
            portal_pick,
            portal_uv,
            emitter_pick,
            emitter_corners,
            env_pick,
            env_uv,
            !use_reservoir,
            inside,
            hit.geometric,
            hit.t,
        );
        guide_visibility_active = false;
        // The reservoir replaces the point and rectangle terms at its two vertex depths (Y29); the
        // unified selector leaves those classes out of its distribution there.
        var point_part = direct_light_parts.point;
        var area_part = direct_light_parts.area;
        if (use_reservoir) {
            let reservoir = reservoir_light(
                material,
                frame,
                wo,
                position,
                inside,
                material_key,
                vec2<u32>(col, band_row),
                pixel,
                sample,
                full_pixel,
                bounce,
                u,
                area_point_uv,
                hit.geometric,
                hit.t,
            );
            point_part = reservoir.colour;
            area_part = vec3<f32>(0.0);
        }
        let direct_unscaled = ((((vec3<f32>(0.0) + direct_light_parts.key) + point_part)
            + area_part) + direct_light_parts.emitter) + direct_light_parts.environment;
        let direct = throughput * direct_unscaled;
        radiance = radiance + direct;
        if (indirect_path) { indirect_sum = indirect_sum + direct; } else { direct_sum = direct_sum + direct; }
        if (mix_count > 0u) {
            let direct_only_term = ((((vec3<f32>(0.0) + direct_light_parts.key) + direct_light_parts.point)
                + direct_light_parts.area) + direct_light_parts.emitter) + direct_light_parts.environment;
            mix_add(&mix_sums, direct_light_parts.channel, throughput * direct_only_term);
            if (use_reservoir) {
                mix_add(&mix_sums, 0u, throughput * point_part);
            }
        }
        // The photon map carries the diffuse indirect light: direct NEE stays as it was, then the
        // gather of the frozen photon grid replaces the diffuse continuation and ends the path, so
        // glossy metal and glass still scatter and see the photon-mapped diffuse surfaces (Y26).
        if (camera.photon_cells.w != 0u && is_diffuse_surface(material)) {
            let gather = gather_photons(position, shading);
            let term = throughput * diffuse_radiance_factor(material, wo.z) * gather;
            radiance = radiance + term;
            indirect_sum = indirect_sum + term;
            if (mix_count > 0u) {
                mix_add(&mix_sums, 0u, term);
            }
            break;
        }
        last_normal = frame.normal;
        last_position = position;
        material.channel = spectral_channel;
        let scatter = sample_bsdf(material, wo, u, pick, inside);
        if (!scatter.valid) {
            break;
        }
        spectral_channel = scatter.channel;
        if (is_diffuse_surface(material)) {
            // The diffuse vertex has now sent the path into the indirect part: every contribution
            // from the next vertex on is indirect light, whatever the first bounce was.
            indirect_path = true;
        }
        previous_pdf = scatter.pdf;
        throughput = throughput * scatter.weight;
        if (scatter.transmitted) {
            inside = !inside;
            extinction = select(vec3<f32>(0.0), material.absorption, inside);
        }
        let direction = to_world(frame, scatter.direction);
        let side = select(hit.geometric, -hit.geometric, scatter.transmitted);
        ray = make_ray(position + surface_offset(side, hit.t), direction);
        if (scatter.lobe == 0u) {
            diffuse_bounces = diffuse_bounces + 1u;
        } else if (scatter.lobe == 1u) {
            glossy_bounces = glossy_bounces + 1u;
        } else {
            transmission_bounces = transmission_bounces + 1u;
        }
        bounce = bounce + 1u;
        if (f32(bounce) >= max_bounces
            || f32(diffuse_bounces) >= diffuse_limit
            || f32(glossy_bounces) >= glossy_limit
            || f32(transmission_bounces) >= transmission_limit) {
            break;
        }
        if (bounce > RR_DEPTH) {
            // Russian roulette: a path is continued with the probability of the light it still
            // carries, and divided by it, so a long path costs its own share of the samples.
            let keep = clamp(max(throughput.r, max(throughput.g, throughput.b)), 0.05, 1.0);
            let roulette = sample_1d(3u, sample, bounce_seed);
            if (roulette >= keep) {
                break;
            }
            throughput = throughput / keep;
        }
    }
    if (camera.volume.x > 0.5
        && camera.volume.y > 0.0
        && (camera.key.w > 0.5
            || camera.sky_zenith.w > 0.5
            || camera.counts.w > 0u
            || camera.area_count.x > 0u
            || emitter_count() > 0u
            || camera.environment_map.z > 0.5
            || dot(camera.environment.xyz, camera.environment.xyz) > 0.0)) {
        // `camera.volume.y` is 1/m (the setting's unit); path lengths below are millimetres.
        let extinction = clamp(camera.volume.y, 0.0, 2.0) * 0.001;
        let brightness = clamp(camera.volume.z, 0.0, 4.0);
        let anisotropy = clamp(camera.volume.w, -0.9, 0.9);
        let color = clamp(camera.volume_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let noise_scale_mm = clamp(camera.volume_shape.x, 0.05, 5.0) * 1000.0;
        let band_depth = clamp(camera.volume_shape.y, 0.0, 1.0);
        let falloff = clamp(camera.volume_shape.z, 0.5, 50.0);
        let distance = min(max(primary_distance, 0.0), MAX_VOLUME_DISTANCE);
        var scattered = vec3<f32>(0.0);
        if (distance > 0.0) {
            // One jittered, stratified position along the camera ray per sample (Y77). A uniform
            // position on the segment has pdf 1 / distance, so its in-scatter weight is `distance`
            // (the old four-segment span is gone): four times fewer volumetric shadow rays for the
            // same Monte Carlo integral.
            let volume_seed = hash(pixel_seed ^ hash(sample * 0x9e3779b1u + 0x7f4a7c15u) ^ 0x51f15e5du);
            let ray_distance = sample_1d(4u, sample, pixel_seed) * distance;
            let point = primary_origin + primary_direction * ray_distance;
            let bands = volume_density_factor(volume_noise(point, noise_scale_mm), band_depth);
            let envelope = volume_envelope(ray_distance, point.z, falloff);
            let local_extinction = extinction * bands * envelope;
            if (local_extinction > 0.0) {
                if (camera.key.w > 0.5 && camera.key_factors.z > 0.0) {
                    let to_sun = safe_normalize(camera.key_direction.xyz);
                    if (dot(to_sun, to_sun) > 0.5) {
                        var through_light = vec3<f32>(1.0);
                        if (camera.key_flags.x != 0u) {
                            through_light = volume_soft_visibility(point, to_sun, FAR_AWAY);
                        }
                        let phase_value = volume_phase(dot(primary_direction, to_sun), anisotropy);
                        scattered = scattered
                            + volume_inscatter(
                                distance,
                                local_extinction,
                                color,
                                brightness,
                                phase_value,
                                camera.key.xyz * through_light * camera.key_factors.z,
                            );
                    }
                }
                for (var sun_index = 0u; sun_index < camera.sun_table.y; sun_index = sun_index + 1u) {
                    let sun_factors = sun_factors_at(sun_index);
                    if (!(sun_factors.z > 0.0)) {
                        continue;
                    }
                    let to_sun = safe_normalize(sun_direction_at(sun_index).xyz);
                    if (dot(to_sun, to_sun) > 0.5) {
                        var through_light = vec3<f32>(1.0);
                        if (sun_cast_shadow(sun_index)) {
                            through_light = volume_soft_visibility(point, to_sun, FAR_AWAY);
                        }
                        let phase_value = volume_phase(dot(primary_direction, to_sun), anisotropy);
                        scattered = scattered
                            + volume_inscatter(
                                distance,
                                local_extinction,
                                color,
                                brightness,
                                phase_value,
                                sun_colour_at(sun_index) * through_light * sun_factors.z,
                            );
                    }
                }
                if (camera.sky_zenith.w > 0.5) {
                    let to_sun = safe_normalize(camera.sky_sun.xyz);
                    if (dot(to_sun, to_sun) > 0.5) {
                        let through_light = volume_soft_visibility(point, to_sun, FAR_AWAY);
                        let phase_value = volume_phase(dot(primary_direction, to_sun), anisotropy);
                        scattered = scattered
                            + volume_inscatter(
                                distance,
                                local_extinction,
                                color,
                                brightness,
                                phase_value,
                                camera.sky_sun_irradiance.xyz * through_light,
                            );
                    }
                }
                if (camera.counts.w > 0u) {
                    let pick = sample_pair(0u, sample, volume_seed);
                    let picked = pick_point_light(pick);
                    if (picked != NO_LIGHT && picked < camera.counts.w) {
                        let share = point_share(picked);
                        let light_factors = point_factors_at(picked);
                        let to_light = point_position_at(picked) - point;
                        let distance_squared = dot(to_light, to_light);
                        if (share > 0.0 && distance_squared > 0.0 && light_factors.z > 0.0) {
                            let light_distance = sqrt(distance_squared);
                            let direction = to_light / light_distance;
                            let reach = max(light_distance - 0.01, T_MIN);
                            var through_light = vec3<f32>(1.0);
                            if (point_cast_shadow(picked)) {
                                through_light = volume_soft_visibility(point, direction, reach);
                            }
                            let phase_value = volume_phase(dot(primary_direction, direction), anisotropy);
                            let point_colour = point_colour_at(picked);
                            let irradiance =
                                LIGHT_EXPOSURE * point_colour.a * 1.0e6 / (4.0 * PI * distance_squared);
                            let ies = point_ies_weight(picked, -direction);
                            let spot = point_spot_weight(picked, -direction);
                            let light = point_colour.rgb * irradiance * ies * spot * through_light
                                * light_factors.z / share;
                            scattered = scattered
                                + volume_inscatter(distance, local_extinction, color, brightness, phase_value, light);
                        }
                    }
                }
                // Rectangular lights: one active window or strip is drawn uniformly and sampled
                // over its face; the shadow ray meets walls and glass exactly as the surface light.
                var active_areas = 0u;
                let area_total = camera.area_count.x;
                for (var active_index = 0u; active_index < area_total; active_index = active_index + 1u) {
                    if (area_factors_at(active_index).z > 0.0) {
                        active_areas = active_areas + 1u;
                    }
                }
                if (active_areas > 0u) {
                    let area_u = sample_1d(1u, sample, volume_seed);
                    let chosen = min(u32(clamp(area_u, 0.0, 0.999999) * f32(active_areas)), active_areas - 1u);
                    var seen_areas = 0u;
                    var picked_area = NO_LIGHT;
                    for (var area_index = 0u; area_index < area_total; area_index = area_index + 1u) {
                        if (area_factors_at(area_index).z > 0.0) {
                            if (seen_areas == chosen) {
                                picked_area = area_index;
                                break;
                            }
                            seen_areas = seen_areas + 1u;
                        }
                    }
                    if (picked_area != NO_LIGHT) {
                        let area_factors = area_factors_at(picked_area);
                        let area_uv = sample_pair(2u, sample, volume_seed);
                        let light_point = area_point(picked_area, area_uv);
                        let to_light = light_point - point;
                        let distance_squared = dot(to_light, to_light);
                        if (distance_squared > 0.0) {
                            let light_distance = sqrt(distance_squared);
                            let direction = to_light / light_distance;
                            let cosine = -dot(area_normal(picked_area), direction);
                            if (area_emits_towards(picked_area, direction) && cosine > 1.0e-9) {
                                let density = area_pdf(picked_area, light_point, point);
                                if (density > 0.0) {
                                    let reach = max(light_distance - 0.01, T_MIN);
                                    var through_light = vec3<f32>(1.0);
                                    if (area_cast_shadow(picked_area)) {
                                        through_light = volume_soft_visibility(point, direction, reach);
                                    }
                                    let ies = area_ies_weight(picked_area, -direction);
                                    let area_phase = volume_phase(dot(primary_direction, direction), anisotropy);
                                    let light_value = area_radiance_at(picked_area).rgb * LIGHT_EXPOSURE * ies
                                        * through_light * area_factors.z * f32(active_areas) / density;
                                    scattered = scattered
                                        + volume_inscatter(
                                            distance,
                                            local_extinction,
                                            color,
                                            brightness,
                                            area_phase,
                                            light_value,
                                        );
                                }
                            }
                        }
                    }
                }
                // Emitting faces (Light materials): one face by emitted power, uniform over its
                // triangle, the same solid-angle density as the surface estimator.
                if (camera.volume_shape.w > 0.5 && emitter_count() > 0u) {
                    let emitter_pick = sample_pair(3u, sample, volume_seed);
                    let emitter_corners = sample_pair(4u, sample, volume_seed);
                    let emitter_slot = pick_emitter(emitter_pick);
                    if (emitter_slot != NO_LIGHT
                        && emitter_slot <= emitter_count()
                        && emitter_share(emitter_slot) > 0.0) {
                        let face = world_face(emitter_face(emitter_slot), emitter_instance(emitter_slot));
                        let area = face_area(face);
                        if (area > 0.0) {
                            let root = sqrt(clamp(emitter_corners.x, 0.0, 1.0));
                            let second = clamp(emitter_corners.y, 0.0, 1.0);
                            let first = 1.0 - root;
                            let light_point = face.a.xyz * first
                                + face.b.xyz * (root * (1.0 - second))
                                + face.c.xyz * (root * second);
                            let to_light = light_point - point;
                            let distance_squared = dot(to_light, to_light);
                            if (distance_squared > 0.0) {
                                let distance_to_light = sqrt(distance_squared);
                                let direction = to_light / distance_to_light;
                                let emitted = emitted_radiance(face, light_point, -direction, distance_to_light);
                                if (emitted.r > 0.0 || emitted.g > 0.0 || emitted.b > 0.0) {
                                    let near_point = light_point - direction * SURFACE_BIAS;
                                    let shadow = near_point - point;
                                    let shadow_distance = length(shadow);
                                    if (shadow_distance > 0.0) {
                                        let through_light = volume_soft_visibility(
                                            point,
                                            direction,
                                            max(shadow_distance - 0.01, T_MIN),
                                        );
                                        let pdf = emitter_pdf(face, light_point, point, 1.0);
                                        if (pdf > 0.0) {
                                            let emitter_phase = volume_phase(dot(primary_direction, direction), anisotropy);
                                            scattered = scattered
                                                + volume_inscatter(
                                                    distance,
                                                    local_extinction,
                                                    color,
                                                    brightness,
                                                    emitter_phase,
                                                    emitted * through_light / pdf,
                                                );
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Environment, HDRI and sky dome: the sky sun is handled above; the dome and map
                // are drawn over the sphere and contribute through the same visibility.
                if (camera.volume_color.w > 0.5) {
                    if (camera.sky_zenith.w > 0.5) {
                        let sky_uv = sample_pair(7u, sample, volume_seed);
                        let direction = sample_cosine(sky_uv);
                        if (direction.z > 0.0) {
                            let radiance = sky_dome_radiance(direction);
                            let pdf = direction.z / PI;
                            if ((radiance.r > 0.0 || radiance.g > 0.0 || radiance.b > 0.0) && pdf > 0.0) {
                                let through_light = volume_soft_visibility(point, direction, FAR_AWAY);
                                let sky_phase = volume_phase(dot(primary_direction, direction), anisotropy);
                                scattered = scattered
                                    + volume_inscatter(
                                        distance,
                                        local_extinction,
                                        color,
                                        brightness,
                                        sky_phase,
                                        radiance * through_light / pdf,
                                    );
                            }
                        }
                    } else if (camera.environment_map.z > 0.5) {
                        let env_pick = sample_pair(5u, sample, volume_seed);
                        let env_uv = sample_pair(6u, sample, volume_seed);
                        let env_sample = sample_environment_map(env_pick, env_uv);
                        if (env_sample.valid && env_sample.pdf > 0.0) {
                            let through_light = volume_soft_visibility(point, env_sample.direction, FAR_AWAY);
                            let env_phase = volume_phase(dot(primary_direction, env_sample.direction), anisotropy);
                            scattered = scattered
                                + volume_inscatter(
                                    distance,
                                    local_extinction,
                                    color,
                                    brightness,
                                    env_phase,
                                    env_sample.radiance * through_light / env_sample.pdf,
                                );
                        }
                    } else if (dot(camera.environment.xyz, camera.environment.xyz) > 0.0) {
                        let env_uv = sample_pair(5u, sample, volume_seed);
                        let z = 2.0 * clamp(env_uv.x, 0.0, 1.0) - 1.0;
                        let radius = sqrt(max(0.0, 1.0 - z * z));
                        let phi = 2.0 * PI * clamp(env_uv.y, 0.0, 1.0);
                        let direction = vec3<f32>(radius * cos(phi), radius * sin(phi), z);
                        let through_light = volume_soft_visibility(point, direction, FAR_AWAY);
                        let env_phase = volume_phase(dot(primary_direction, direction), anisotropy);
                        scattered = scattered
                            + volume_inscatter(
                                distance,
                                local_extinction,
                                color,
                                brightness,
                                env_phase,
                                camera.environment.xyz * through_light * (4.0 * PI),
                            );
                    }
                }
            }
        }
        // No camera transmittance: the dust only adds the light it scatters inside a shaft.
        radiance = radiance + scattered;
        direct_sum = direct_sum + scattered;
        if (mix_count > 0u) {
            mix_sums[0] = mix_sums[0] + scattered;
        }
    }
    if (spectral_on()) {
        radiance = radiance * spectral_response_value;
        direct_sum = direct_sum * spectral_response_value;
        indirect_sum = indirect_sum * spectral_response_value;
        for (var channel = 0u; channel < mix_count; channel = channel + 1u) {
            mix_sums[channel] = mix_sums[channel] * spectral_response_value;
        }
    }
    // One total clamp documented rather than felt, plus the Y88 indirect firefly ceiling matched to
    // the reference (10 linear by default): the direct sum is left alone so a real highlight keeps
    // its energy while an indirect spike past the ceiling is cut before it reaches the picture.
    let direct_radiance = clamp(direct_sum, vec3<f32>(0.0), vec3<f32>(sample_ceiling));
    let indirect_radiance = clamp(
        clamp(indirect_sum, vec3<f32>(0.0), vec3<f32>(indirect_ceiling)),
        vec3<f32>(0.0),
        vec3<f32>(sample_ceiling),
    );
    radiance = clamp(direct_radiance + indirect_radiance, vec3<f32>(0.0), vec3<f32>(sample_ceiling));
    let visibility = vec4<f32>(guide_visibility_sum, guide_visibility_count, 0.0, 0.0);
    /// The accumulators of a run reuse the buffers of the previous run (Y67), so the first sample
    // replaces every sum instead of adding to the old values; later samples add as before.
    let sample_radiance = vec4<f32>(radiance, 1.0);
    let sample_squares = vec4<f32>(radiance * radiance, 0.0);
    let sample_direct = vec4<f32>(direct_radiance, 1.0);
    let sample_direct_squares = vec4<f32>(direct_radiance * direct_radiance, 0.0);
    let sample_indirect = vec4<f32>(indirect_radiance, 1.0);
    let sample_indirect_squares = vec4<f32>(indirect_radiance * indirect_radiance, 0.0);
    if (sample == 0u) {
        pixels[pixel].sum = sample_radiance;
        pixels[pixel].squares = sample_squares;
        pixels[pixel].direct = sample_direct;
        pixels[pixel].direct_squares = sample_direct_squares;
        pixels[pixel].indirect = sample_indirect;
        pixels[pixel].indirect_squares = sample_indirect_squares;
        pixels[pixel].visibility = visibility;
    } else {
        pixels[pixel].sum = pixels[pixel].sum + sample_radiance;
        pixels[pixel].squares = pixels[pixel].squares + sample_squares;
        pixels[pixel].direct = pixels[pixel].direct + sample_direct;
        pixels[pixel].direct_squares = pixels[pixel].direct_squares + sample_direct_squares;
        pixels[pixel].indirect = pixels[pixel].indirect + sample_indirect;
        pixels[pixel].indirect_squares = pixels[pixel].indirect_squares + sample_indirect_squares;
        pixels[pixel].visibility = pixels[pixel].visibility + visibility;
    }
    // The per-light sums of this sample (Y27). Each channel is bounded by the same ceiling the
    // combined sample is clamped to, and a mix-off run stores nothing here.
    if (mix_count > 0u) {
        let base = pixel * mix_count;
        for (var channel = 0u; channel < mix_count; channel = channel + 1u) {
            let value = clamp(mix_sums[channel], vec3<f32>(0.0), vec3<f32>(sample_ceiling));
            let sample_value = vec4<f32>(value, 0.0);
            if (sample == 0u) {
                light_mix[base + channel] = sample_value;
            } else {
                light_mix[base + channel] = light_mix[base + channel] + sample_value;
            }
        }
    }
}
