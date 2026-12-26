//! The device's view of a frame: flat faces, flat nodes and one uniform.
//!
//! The BVH and the frame's lights are ours in `f64` and `DVec3`; a shader has neither. This module is
//! the one place a final render's numbers become `f32` and a fixed layout, so the CPU side and the
//! WGSL side are two readings of one struct rather than two guesses: every struct here is `#[repr(C)]`
//! with only `vec4`-shaped members, which is why the WGSL declarations at the top of `shader.wgsl`
//! can name the same offsets without a padding attribute anywhere.
//!
//! Refuses: a tree or a frame larger than a `u32` index can name (past [`MAX_TRIANGLES`], which the
//! soup already caps), and a camera or a light whose numbers are not finite — a NaN vertex in a
//! uniform is a whole image of noise, so a hostile value stops the render instead.
//!
//! Changes when: a field of the shader's input changes, or the tree's layout does.

use geom::DVec3;
use scene::{Camera, Lighting, Projection};

use crate::bsdf;
use crate::bvh::Bvh;
use crate::job::LightIds;
use crate::soup::MAX_TRIANGLES;
use crate::{FinalError, Request};

/// The most `f32` coordinates a triangle takes: three vertices, each a `vec4`.
const VERTEX_SLOTS: usize = 3;

/// The most scene lights one mixed render keeps a channel for, as the array length the uniform reads.
const MAX_MIX: usize = crate::MAX_LIGHT_MIX_LIGHTS as usize;

/// How many `vec4` words one compacted point light occupies in the shared scene-data buffer (Y99).
///
/// The layout is eight `vec4`s: position, colour+power, spot direction+flag, spot cone+radius,
/// diffuse/specular/volume factors, cast_shadow/IES offset/mix channel, IES frame, padding.
const POINT_ENTRY_WORDS: u32 = 32;

/// How many `vec4` words one compacted rectangular light occupies (Y99): origin, two half-edges,
/// radiance+area, factors, flags, spread+portal, padding.
const AREA_ENTRY_WORDS: u32 = 32;

/// How many `vec4` words one additional authored sun occupies (Y99): direction+angle, colour,
/// factors, cast_shadow+mix channel.
const SUN_ENTRY_WORDS: u32 = 16;

/// How many `vec4` slots the uniform reserves for per-light mix channels (Y99).
const MIX_ROWS: usize = MAX_MIX.div_ceil(4);

/// The `vec4` words one pixel's reservoir record occupies in `light_mix` (Y29): two halves
/// (double buffered by sample) and four words carrying up to five source samples. The memory cap
/// counts the same number of bytes.
pub(crate) const RESERVOIR_VEC4_PER_PIXEL: u32 = 2 * 4;

/// The `vec4` index in a band's `light_mix` buffer where the reservoir records start (Y29).
///
/// The mix channels are the buffer's prefix, so the records start right after them and at zero
/// when the mix is off.
pub(crate) fn reservoir_base(rows: u32, width: u32, mix_channels: u32) -> u32 {
    let pixels = u64::from(rows).saturating_mul(u64::from(width));
    let base = pixels.saturating_mul(u64::from(mix_channels));
    u32::try_from(base).unwrap_or(u32::MAX)
}

/// One face as the shader reads it: three vertices and the surface's colour.
///
/// The fourth channel of every vector is unused and zero. It is there because a `vec3` in a storage
/// array is padded to sixteen bytes anyway, and a named slot says so instead of leaving the reader to
/// count.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuFace {
    /// The first vertex; `w` carries the grain axis's X component (Y34).
    pub(crate) a: [f32; 4],
    /// The second vertex; `w` carries the grain axis's Y component.
    pub(crate) b: [f32; 4],
    /// The third vertex; `w` carries the grain axis's Z component.
    pub(crate) c: [f32; 4],
    /// The shading normal at the first vertex, and the padding.
    pub(crate) normal_a: [f32; 4],
    /// The shading normal at the second vertex, and the padding.
    pub(crate) normal_b: [f32; 4],
    /// The shading normal at the third vertex, and the padding.
    pub(crate) normal_c: [f32; 4],
    /// Linear RGB albedo, and the coat's weight in `w`.
    pub(crate) colour: [f32; 4],
    /// The finish: `x` roughness, `y` metallic, `z` the index of refraction, `w` transmission.
    pub(crate) finish: [f32; 4],
    /// The tint: Beer-Lambert extinction per millimetre, linear RGB, and the coat's alpha in `w`.
    pub(crate) tint: [f32; 4],
    /// The decor's coordinate at the first two corners: `xy` the first, `zw` the second.
    pub(crate) uv_a: [f32; 4],
    /// The third corner's coordinate in `xy`, the coat's index of refraction in `z`, the dielectric
    /// specular level in `w`.
    pub(crate) uv_b: [f32; 4],
    /// `x` is the picture's index plus one, or zero for a surface with no decor.
    pub(crate) decor: [u32; 4],
    /// Linear RGB emission colour and its strength in `w`.
    pub(crate) emission: [f32; 4],
    /// `x` sheen weight, `y` sheen roughness, `z` bump strength, `w` normal strength (Y34).
    pub(crate) sheen: [f32; 4],
    /// Linear RGB sheen tint.
    pub(crate) sheen_tint: [f32; 4],
    /// Linear RGB coat tint.
    pub(crate) coat_tint: [f32; 4],
    /// The emission controls (Y18): `x` directionality `0..=1`, `y` and `z` the near fade's start
    /// and end in millimetres, `w` one when the face emits from both sides.
    pub(crate) light: [f32; 4],
    /// `x` the emission mask picture's index plus one (zero for none); `y` the emitter slot plus one
    /// (zero for a face that does not emit); `z` and `w` unused.
    pub(crate) emitter: [u32; 4],
    /// The generated emboss map's coordinate at the first two corners: `xy` the first, `zw` the
    /// second (Y19).
    pub(crate) emboss_uv_a: [f32; 4],
    /// The third corner's emboss coordinate in `xy`; `z` is the third normal-map V and `w` carries
    /// the coat's anisotropy (Y34).
    pub(crate) emboss_uv_b: [f32; 4],
    /// `x` subsurface weight, `y` subsurface radius in millimetres, `z` base GGX anisotropy,
    /// `w` glass dispersion (Y34).
    pub(crate) optics: [f32; 4],
    /// `x` one when a camera ray declines the face (U211), `yzw` unused.
    pub(crate) flags: [u32; 4],
}

/// One picture as the shader reads it: where its texels start, and how many there are.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuDecor {
    /// `x` the first texel's index in the texel array, `y` the width, `z` the height.
    pub(crate) info: [u32; 4],
}

/// The pictures the frame names, packed into one buffer (Y26).
///
/// One buffer and one binding, because the device's eight storage bindings per stage are all spent
/// and the photon grid needs one: the texels come first, one word each, and the picture entries
/// follow as four words apiece (`first texel, width, height, unused`), so `base` is where the table
/// starts.
pub(crate) struct DecorTable {
    /// Every picture's texels, eight-bit sRGB RGBA packed little-endian into one `u32`, then the
    /// entries as four words each.
    pub(crate) data: Vec<u32>,
    /// How many leading words are texels: the first entry starts here.
    pub(crate) base: u32,
    /// How many picture entries follow the texels.
    pub(crate) count: u32,
}

/// The frame's decors as the shader reads them: one run of texels per picture, and its entry.
///
/// The pictures are a storage buffer rather than a sampled texture for the reason the Sobol
/// directions are: the shader does its own filtering — a board is longer than the sample scanned
/// from it, so the coordinate repeats and repeats need a wrap, which a `fract` does without a
/// sampler, a bind group or an sRGB view format to keep in step with the viewport's.
pub(crate) fn decors(decors: &[scene::Decor]) -> DecorTable {
    let mut data = Vec::new();
    let mut entries: Vec<GpuDecor> = Vec::with_capacity(decors.len());
    for decor in decors {
        let image = decor.image();
        let first = data.len() as u32;
        for texel in image.texels() {
            data.push(
                u32::from(texel[0])
                    | (u32::from(texel[1]) << 8)
                    | (u32::from(texel[2]) << 16)
                    | (u32::from(texel[3]) << 24),
            );
        }
        entries.push(GpuDecor { info: [first, image.width(), image.height(), 0] });
    }
    if data.is_empty() {
        // An empty storage buffer cannot be created, and a frame of plain paint is the case a
        // render must not refuse: one black texel answers every coordinate it never asks for.
        data.push(0);
        entries.push(GpuDecor { info: [0, 1, 1, 0] });
    }
    let base = data.len() as u32;
    for entry in &entries {
        data.extend_from_slice(&entry.info);
    }
    let count = entries.len() as u32;
    DecorTable { data, base, count }
}

/// One pixel of a strip as the shader writes it: its samples' sums, and what its primary ray met.
///
/// Eleven `vec4`s (176 bytes) in one buffer and one binding: the accumulator and its second moment,
/// which are what the mean and the variance come from, the direct and indirect split (Y21), the
/// guide — albedo, shading and geometric normals, distance, roughness, material id (Y41) — and the
/// primary shadow visibility (Y40). They travel together because one sample writes all of them and
/// the filter reads them from one buffer — and because a compute shader has eight storage bindings to
/// spend, and the frame's faces, nodes, two tables and two decor arrays already take six of them.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuPixel {
    /// `xyz` the sum of the samples' radiance, `w` how many samples there are.
    pub(crate) sum: [f32; 4],
    /// `xyz` the sum of the squares of those samples, `w` unused.
    pub(crate) squares: [f32; 4],
    /// `xyz` the linear albedo of the surface the primary ray met, or the studio where it met none;
    /// `w` how far that ray travelled in millimetres.
    pub(crate) albedo: [f32; 4],
    /// `xyz` the shading normal that faced the ray, or the ray's own direction where it met nothing;
    /// `w` the surface's roughness after decor and noise (Y41).
    pub(crate) normal: [f32; 4],
    /// `xyz` the sum of the samples' direct light, `w` how many samples (Y21).
    pub(crate) direct: [f32; 4],
    /// `xyz` the sum of the squares of that direct light, `w` unused.
    pub(crate) direct_squares: [f32; 4],
    /// `xyz` the sum of the samples' diffuse indirect light, `w` how many samples (Y21).
    pub(crate) indirect: [f32; 4],
    /// `xyz` the sum of the squares of that indirect light, `w` unused.
    pub(crate) indirect_squares: [f32; 4],
    /// `x` the sum of the primary-vertex shadow visibility, `y` how many shadow-ray
    /// observations it averages; `z` and `w` unused (Y40).
    pub(crate) visibility: [f32; 4],
    /// `xyz` the geometric normal of the face the ray met; `w` unused (Y41).
    pub(crate) geometric: [f32; 4],
    /// `x` a stable id of the face's material; `yzw` unused (Y41).
    pub(crate) material: [u32; 4],
}

impl GpuPixel {
    /// What the primary ray met, as the filter reads it: `crate::denoise::Guide`.
    pub(crate) fn guide(&self) -> crate::denoise::Guide {
        crate::denoise::Guide {
            albedo: [self.albedo[0], self.albedo[1], self.albedo[2]],
            normal: [self.normal[0], self.normal[1], self.normal[2]],
            geometric_normal: [self.geometric[0], self.geometric[1], self.geometric[2]],
            distance: self.albedo[3],
            roughness: self.normal[3],
            material_id: self.material[0],
            visibility: self.visibility_value(),
        }
    }

    /// The pixel's direct-light part as the filter reads it: mean, variance and count.
    pub(crate) fn direct_sample(&self) -> crate::denoise::Sample {
        let count = self.sum[3];
        let divisor = if count > 0.0 { count } else { 1.0 };
        crate::denoise::Sample {
            mean: [self.direct[0] / divisor, self.direct[1] / divisor, self.direct[2] / divisor],
            variance: crate::denoise::variance_of_mean(
                [self.direct[0], self.direct[1], self.direct[2]],
                [self.direct_squares[0], self.direct_squares[1], self.direct_squares[2]],
                count,
            ),
            count: u32::try_from(count.max(0.0) as u64).unwrap_or(u32::MAX),
        }
    }

    /// The pixel's diffuse indirect part as the filter reads it: mean, variance and count.
    pub(crate) fn indirect_sample(&self) -> crate::denoise::Sample {
        let count = self.sum[3];
        let divisor = if count > 0.0 { count } else { 1.0 };
        crate::denoise::Sample {
            mean: [self.indirect[0] / divisor, self.indirect[1] / divisor, self.indirect[2] / divisor],
            variance: crate::denoise::variance_of_mean(
                [self.indirect[0], self.indirect[1], self.indirect[2]],
                [self.indirect_squares[0], self.indirect_squares[1], self.indirect_squares[2]],
                count,
            ),
            count: u32::try_from(count.max(0.0) as u64).unwrap_or(u32::MAX),
        }
    }

    /// The averaged primary-vertex shadow visibility: zero blocked, one clear, and zero where no
    /// shadow ray was traced for the pixel (Y40).
    pub(crate) fn visibility_value(&self) -> f32 {
        let count = self.visibility[1];
        if !count.is_finite() || count <= 0.0 || !self.visibility[0].is_finite() {
            return 0.0;
        }
        (self.visibility[0] / count).clamp(0.0, 1.0)
    }

    /// The visibility channel as an AOV pixel: a grey value in all three channels.
    pub(crate) fn visibility_sample(&self) -> [f32; 3] {
        let value = self.visibility_value();
        [value, value, value]
    }

    /// The pixel as the filter reads it: its mean, the variance of that mean and its sample count.
    pub(crate) fn sample(&self) -> crate::denoise::Sample {
        let count = self.sum[3];
        // A pixel that never took a sample cannot divide; it is black rather than shifted.
        let divisor = if count > 0.0 { count } else { 1.0 };
        crate::denoise::Sample {
            mean: [self.sum[0] / divisor, self.sum[1] / divisor, self.sum[2] / divisor],
            variance: crate::denoise::variance_of_mean(
                [self.sum[0], self.sum[1], self.sum[2]],
                [self.squares[0], self.squares[1], self.squares[2]],
                count,
            ),
            count: u32::try_from(count.max(0.0) as u64).unwrap_or(u32::MAX),
        }
    }
}

/// One node as the shader reads it: a box and what it means.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuNode {
    /// The minimum corner and the padding.
    pub(crate) min: [f32; 4],
    /// The maximum corner and the padding.
    pub(crate) max: [f32; 4],
    /// `x` is a leaf's first face or an interior node's left child, `y` a leaf's face count, and the
    /// rest is unused.
    pub(crate) info: [u32; 4],
}

/// One shared-geometry instance as the shader reads it (Y48).
///
/// The three `fwd` vectors are the local axes of the template's frame in world space; a local point
/// maps to world as `fwd_x * x + fwd_y * y + fwd_z * z + translation`, and the inverse is the dot
/// products with those axes because an instance transform is rigid. `info.x` is the template's node
/// root, `info.y` the emitter-slot base of this instance (zero when the template has no emitters),
/// and `info.z` the template index.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuInstance {
    pub(crate) fwd_x: [f32; 4],
    pub(crate) fwd_y: [f32; 4],
    pub(crate) fwd_z: [f32; 4],
    pub(crate) translation: [f32; 4],
    pub(crate) info: [u32; 4],
}

/// One template's hardware-ray-tracing map descriptor as the shader reads it (Y84).
///
/// The table at `map_start` holds one face id per triangle primitive, in the same order the BLAS
/// was built; `geometry_count` is one until a BLAS carries several geometries.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuRtTemplate {
    /// First entry in the mapping table for this template's geometry.
    pub(crate) map_start: u32,
    /// How many triangle primitives the template's BLAS carries.
    pub(crate) primitive_count: u32,
    /// How many geometries the template's BLAS carries; currently one.
    pub(crate) geometry_count: u32,
    /// Padding to the sixteen-byte slot the shader table keeps.
    pub(crate) pad: u32,
}

/// Everything the shader reads that is not a face or a node: the camera, the lights and the count.
///
/// The camera's basis travels as three unit vectors and a projection kind rather than as a matrix,
/// because the shader builds the ray exactly the way [`scene::Camera::ray_ndc`] does — one formula
/// written twice, in two languages, with a test that compares the two answers (`crate::view`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Uniform {
    /// `xyz` the eye, `w` one for an orthographic view and zero for a perspective one.
    pub(crate) eye: [f32; 4],
    /// `xyz` the view's right vector.
    pub(crate) right: [f32; 4],
    /// `xyz` the view's up vector.
    pub(crate) up: [f32; 4],
    /// `xyz` the view's forward vector.
    pub(crate) forward: [f32; 4],
    /// `x` the half height of the view at unit depth (the tangent of half the vertical field of view,
    /// or half the orthographic height), `y` the aspect ratio, `z` the image width, `w` its height.
    pub(crate) view: [f32; 4],
    /// `x` the face count, `y` the node count, `z` the index of the sample being taken, `w` the light
    /// count including the key light.
    pub(crate) counts: [u32; 4],
    /// `x` the first image row of the strip this dispatch traces, `y` its row count, `z` one when
    /// early retirement is enabled and zero when every pixel takes every sample (Y39); `w` one when
    /// the frame uses the two-level instance layout (Y48).
    /// An image larger than one accumulator buffer is traced strip by strip
    /// (`gpu::MAX_STRIP_PIXELS`), and a strip is traced wider than the rows it owns so the filter's
    /// widest tap has a neighbour.
    pub(crate) strip: [u32; 4],
    /// `xy` the tile's first column and band-local row, `zw` its width and height inside the band
    /// (Y65). A tile is one bounded GPU submission of a sample; the seed, guide and accumulator
    /// index stay in the band's and the full frame's coordinates.
    pub(crate) tile: [u32; 4],
    /// `x` the fewest samples a pixel takes before it may retire, `y` the relative error a finished
    /// image is held to, `z` the dimmest light a relative error is measured against, `w` the wider
    /// standard-error bar the retirement test compares against. All four come from `crate::denoise`,
    /// so the shader's retirement test and the filter's blend are one source.
    pub(crate) denoise: [f32; 4],
    /// `xyz` the key light's colour as irradiance on a surface facing it, `w` one when it exists.
    pub(crate) key: [f32; 4],
    /// `xyz` the unit direction from a surface towards the key light, `w` its angular diameter in
    /// radians (zero for the exact delta path, Y98).
    pub(crate) key_direction: [f32; 4],
    /// Dynamic light tables in the shared scene-data buffer (Y99): `x` the point table's first
    /// word, `y` the point alias table's first word, `z` the rectangular table's first word, `w` its
    /// alias table's first word.
    pub(crate) light_tables: [u32; 4],
    /// Additional authored suns (Y99): `x` the first word, `y` the count, `z` and `w` unused.
    pub(crate) sun_table: [u32; 4],
    /// `x` the number of rectangular lights the frame carries, the rest unused.
    pub(crate) area_count: [u32; 4],
    /// The key light's per-lobe factors (`x` diffuse, `y` specular, `z` volume) and `w` unused (Y99).
    pub(crate) key_factors: [f32; 4],
    /// The key light's flags (`x` cast_shadow) and the rest unused (Y99).
    pub(crate) key_flags: [u32; 4],
    /// Mix channel of each compacted point light, four channels to a vector (Y99).
    pub(crate) point_mix: [[u32; 4]; MIX_ROWS],
    /// Mix channel of each compacted rectangular light, four channels to a vector (Y99).
    pub(crate) area_mix: [[u32; 4]; MIX_ROWS],
    /// Mix channel of each additional sun, four channels to a vector (Y99).
    pub(crate) sun_mix: [[u32; 4]; MIX_ROWS],
    /// `xyz` the uniform environment's radiance, `w` unused.
    pub(crate) environment: [f32; 4],
    /// `x` the lens radius in millimetres, `y` the distance the lens focuses at, `z` one when the view
    /// is a perspective one that can have a lens, `w` unused (Y5).
    pub(crate) lens: [f32; 4],
    /// `xy` the cropped window's top-left corner in the full frame, `zw` its width and height.
    pub(crate) window: [f32; 4],
    /// `xy` the full frame's width and height in pixels; `z` the maximum bounces of one path and
    /// `w` the radiance ceiling of one sample.
    pub(crate) frame: [f32; 4],
    /// `x` one when any compacted rectangular light has a portal; `y`, `z`, `w` unused (Y42, Y99).
    pub(crate) portal_mask: [u32; 4],
    /// `x` the word the decor entries start at, `y` how many entries there are, `z` and `w` unused.
    pub(crate) decor_base: [u32; 4],
    /// `xyz` the photon grid's minimum corner and `w` one cell's side, in millimetres (Y26).
    pub(crate) photon_grid: [f32; 4],
    /// `x`, `y`, `z` the grid's cells on each axis and `w` one when the map is active.
    pub(crate) photon_cells: [u32; 4],
    /// `xyz` the fixed-point scale of each flux channel and `w` the inverse cell area, `1/h²`.
    pub(crate) photon_scale: [f32; 4],
    /// `xyz` the share of a photon draw each emitter class takes and `w` the key light's plane area.
    pub(crate) photon_weights: [f32; 4],
    /// `xyz` the centre of the key light's emission plane, `w` unused.
    pub(crate) photon_key_origin: [f32; 4],
    /// `xyz` the half-edge of that plane along its first axis, `w` unused.
    pub(crate) photon_key_u: [f32; 4],
    /// `xyz` the half-edge of that plane along its second axis, `w` unused.
    pub(crate) photon_key_v: [f32; 4],
    /// `x` how many photons the pass emits, the rest unused.
    pub(crate) photon_control: [u32; 4],
    /// `x` the emitting faces' share of a photon draw and `y` the environment map's (Y33).
    pub(crate) photon_classes: [f32; 4],
    /// `xyz` the centre of the photon emission sphere and `w` its radius, in millimetres (Y33).
    pub(crate) photon_bounds: [f32; 4],
    /// `x` the hash table's bucket count, `y` unused, `z` unused, `w` unused (Y33).
    pub(crate) photon_hash: [u32; 4],
    /// The HDRI environment map (Y32): `x` rotation in radians, `y` intensity, `z` one when the
    /// map replaces the uniform environment, `w` unused.
    pub(crate) environment_map: [f32; 4],
    /// The HDRI map in the shared data buffer: `x` the first texel word (three words per texel,
    /// linear RGB as `f32` bits), `y` the width, `z` the height, `w` the alias table's first word.
    pub(crate) environment_map_info: [u32; 4],
    /// The HDRI alias table: `x` the texel count, `y` the words per column (threshold bits, alias
    /// column, share bits), `z` and `w` unused.
    pub(crate) environment_alias: [u32; 4],
    /// The physical sky's zenith radiance (luminance times colour times intensity) and `w` one when
    /// a sky is active (Y32).
    pub(crate) sky_zenith: [f32; 4],
    /// `xyz` the unit direction towards the sky's sun, `w` unused.
    pub(crate) sky_sun: [f32; 4],
    /// `xyz` the sky sun's direct irradiance on a surface facing it, `w` unused.
    pub(crate) sky_sun_irradiance: [f32; 4],
    /// Light mix (Y27): `x` the channel count (zero when off), `y` the key light's channel (zero
    /// folds it into the world channel), `z` and `w` unused.
    pub(crate) mix: [u32; 4],
    /// Reservoir (Y29): `x` the `vec4` index in `light_mix` where this band's reservoir records
    /// start, `y` one when active, `z` fresh candidate draws per vertex, `w` vertex slots.
    pub(crate) reservoir: [u32; 4],
    /// `x` the point lights' class share of a draw, `y` the rectangles', `z` and `w` unused.
    pub(crate) reservoir_share: [f32; 4],
    /// Spectral transport (Y35): `x` one when the path samples a wavelength, the rest unused.
    pub(crate) spectral: [u32; 4],
    /// Volume (Y72): `x` one when enabled, `y` extinction in `1/m`, `z` in-scatter brightness,
    /// `w` Henyey–Greenstein anisotropy.
    pub(crate) volume: [f32; 4],
    /// Volume colour (Y72): `xyz` linear RGB scattering albedo, `w` unused.
    pub(crate) volume_color: [f32; 4],
    /// Volume shape (Y76): `x` noise scale in metres, `y` band depth `0..=1`, `z` falloff in
    /// metres, `w` unused.
    pub(crate) volume_shape: [f32; 4],
    /// Scene flags (Y77): `x` one when any face may be a transmissive pane, so shadow rays keep the
    /// pane interface loop; zero lets the any-hit traversal treat every face as opaque and skip
    /// material and normal evaluation. `y`, `z`, `w` unused.
    pub(crate) scene_flags: [u32; 4],
    /// The hardware ray-tracing tables (Y85): `x` the template table's first word, `y` its template
    /// count, `z` the instance-key table's first word, `w` its instance count. All zero on the
    /// software path or with no acceleration structures.
    pub(crate) rt: [u32; 4],
    /// The path budget (Y88): `x` the diffuse bounce limit, `y` the glossy one, `z` the
    /// transmission one, `w` the indirect radiance ceiling in linear units.
    pub(crate) budget: [f32; 4],
    /// The emitting-face bundle's bounding sphere (Y90): `xyz` the centre, `w` the radius.
    pub(crate) emitter_bundle: [f32; 4],
    /// The unified light selector's scalar energies (Y90): `x` the emitting faces' total flux,
    /// `y` the environment map's approximate irradiance, `z` and `w` unused.
    pub(crate) light_weights: [f32; 4],
}

/// The light-mix channel of every scene light the frame carries (Y27, Y99).
///
/// Channel zero is the world — the built-in key, the studio, the HDRI map, the sky, emitting
/// faces and any scene light the caller did not name. Channels `1..channels` are the named scene
/// lights in frame order: the authored key when it exists, then additional authored suns, then live
/// non-proxy point lights, then live rectangles, using the same skip rules the light tables use.
/// `channels` is zero when the mix is off, so the shader's `mix.x` gates every per-light store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MixLayout {
    /// Zero when no light mix is kept; otherwise `1 + ids.len()`.
    pub(crate) channels: u32,
    /// The key light's channel, or zero when the key is the built-in default or unnamed.
    pub(crate) key: u32,
    /// The channel of each compacted point light, in the same order as the point table.
    pub(crate) point: Vec<u32>,
    /// The channel of each compacted rectangular light, in the same order as the area table.
    pub(crate) area: Vec<u32>,
    /// The channel of each additional authored sun, in its own table's order.
    pub(crate) sun: Vec<u32>,
    /// The caller's identity for channels `1..1 + ids.len()`, in channel order.
    pub(crate) ids: Vec<u64>,
}

impl MixLayout {
    /// The caller's light ids in channel order.
    pub(crate) fn light_ids(&self) -> &[u64] {
        &self.ids
    }
}

/// Builds the light-mix layout for one run, or refuses it by name past a cap.
///
/// Off is the default and answers the zero layout before reading anything. On, the same skips as
/// [`scene_tables`] and `uniform_quality` decide which lights have a channel, so a proxy or a dead
/// lamp never becomes a mix row. A frame with more live named scene lights than
/// [`crate::MAX_LIGHT_MIX_LIGHTS`] and a request whose per-light pictures would exceed
/// [`crate::MAX_LIGHT_MIX_BYTES`] are named refusals.
pub(crate) fn mix_layout(
    lighting: &Lighting,
    ids: &LightIds,
    pixels: u64,
    enabled: bool,
) -> Result<MixLayout, FinalError> {
    if !enabled {
        return Ok(MixLayout::default());
    }
    let mut layout = MixLayout::default();
    let mut next = 1u32;
    let mut overflow = 0usize;
    let key_lit = lighting.key_color.iter().all(|channel| channel.is_finite())
        && lighting.key_color.iter().any(|channel| *channel > 0.0);
    if !lighting.key_is_default
        && key_lit
        && let Some(id) = ids.key
    {
        if layout.ids.len() < MAX_MIX {
            layout.ids.push(id);
            layout.key = next;
            next = next.saturating_add(1);
        } else {
            overflow += 1;
        }
    }
    for (index, sun) in lighting.suns.iter().enumerate() {
        let lit = sun.direction.is_finite()
            && sun.direction.length() > 0.0
            && sun.color.iter().all(|channel| channel.is_finite())
            && sun.color.iter().any(|channel| *channel > 0.0);
        let mut channel = 0u32;
        if lit && let Some(id) = ids.suns.get(index).copied().flatten() {
            if layout.ids.len() < MAX_MIX {
                layout.ids.push(id);
                channel = next;
                next = next.saturating_add(1);
            } else {
                overflow += 1;
            }
        }
        layout.sun.push(channel);
    }
    for (index, light) in lighting.points.iter().enumerate() {
        if light.proxy || light.power <= 0.0 {
            continue;
        }
        let mut channel = 0u32;
        if let Some(id) = ids.points.get(index).copied().flatten() {
            if layout.ids.len() < MAX_MIX {
                layout.ids.push(id);
                channel = next;
                next = next.saturating_add(1);
            } else {
                overflow += 1;
            }
        }
        layout.point.push(channel);
    }
    for (index, light) in lighting.areas.iter().enumerate() {
        if lighting.area_extent(index) <= 0.0 || light.power <= 0.0 {
            continue;
        }
        let mut channel = 0u32;
        if let Some(id) = ids.areas.get(index).copied().flatten() {
            if layout.ids.len() < MAX_MIX {
                layout.ids.push(id);
                channel = next;
                next = next.saturating_add(1);
            } else {
                overflow += 1;
            }
        }
        layout.area.push(channel);
    }
    if overflow > 0 {
        return Err(FinalError::LightMixTooMany {
            lights: layout.ids.len() + overflow,
            max: crate::MAX_LIGHT_MIX_LIGHTS,
        });
    }
    layout.channels = 1u32.saturating_add(layout.ids.len() as u32);
    let bytes = pixels.saturating_mul(u64::from(layout.channels) * 28 + 44);
    if bytes > crate::MAX_LIGHT_MIX_BYTES {
        return Err(FinalError::LightMixMemory { bytes, max: crate::MAX_LIGHT_MIX_BYTES });
    }
    Ok(layout)
}

///
/// The band's rows are whole blocks of the snapshot, so a snapshot pixel is never the sum of a part
/// of two bands: `band.x` is the band's source width, `band.y` its row count, `band.z` the block one
/// snapshot pixel averages and `band.w` the image row the band starts at. `picture` is the snapshot's
/// own size, which every band of the run shares (`crate::gpu::SNAPSHOT_LONG_SIDE`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ReduceUniform {
    /// The band: `x` its source width, `y` its rows, `z` the block size, `w` its first image row.
    pub(crate) band: [u32; 4],
    /// The picture: `x` its width, `y` its height, the rest unused.
    pub(crate) picture: [u32; 4],
}

/// The frame's faces as the shader reads them, in the tree's order.
/// The shader's code for a roughness pattern, zero meaning no variation.
fn roughness_pattern_code(pattern: scene::RoughnessPattern) -> u32 {
    match pattern {
        scene::RoughnessPattern::Fine => 1,
        scene::RoughnessPattern::Brushed => 2,
        scene::RoughnessPattern::Grain => 3,
        scene::RoughnessPattern::Pores => 4,
        scene::RoughnessPattern::Cloud => 5,
    }
}

/// The emitting faces of one frame as the shader's light sampling reads them (Y18).
pub(crate) struct Emitters {
    /// The table: slot zero is the count, and each slot after it names one face and its alias
    /// column — `[face_index, probability bits, the slot it aliases to, share bits, instance, 0, 0, 0]`.
    pub(crate) table: Vec<[u32; 8]>,
    /// Per face in the tree's order, the slot plus one (ordinary tree), or the face's ordinal
    /// within its template's emitting faces (instanced tree), or zero for a face that does not emit.
    pub(crate) slots: Vec<u32>,
    /// Per instance, the number of logical emitters in earlier instances (instanced tree only).
    pub(crate) instance_bases: Vec<u32>,
    /// The emitting faces' total emitted flux per linear channel, in the tracer's units (Y33).
    pub(crate) flux: [f64; 3],
    /// The bounding sphere of every logical emitter (Y90): `xyz` centre, `w` radius.
    pub(crate) bundle: [f32; 4],
    /// The logical emitters' total luminosity weight times PI (Y90).
    pub(crate) energy: f32,
}

/// The power weight and flux contribution of one emitting face, or `None` when it is not an emitter.
fn emission_of(face: &crate::soup::Face) -> Option<(f32, [f64; 3])> {
    let surface = face.surface;
    let colour = surface.emission;
    let strength = surface.emission_strength;
    if !colour.iter().all(|channel| channel.is_finite()) || !strength.is_finite() || strength <= 0.0 {
        return None;
    }
    let luminance =
        0.2126 * colour[0].clamp(0.0, 1.0) + 0.7152 * colour[1].clamp(0.0, 1.0) + 0.0722 * colour[2].clamp(0.0, 1.0);
    let (a, b, c) = (face.triangle.v0, face.triangle.v1, face.triangle.v2);
    let area = 0.5 * (b - a).cross(c - a).length();
    let weight = f64::from(luminance) * f64::from(strength) * area;
    if !weight.is_finite() || weight <= 0.0 {
        return None;
    }
    let sides = if surface.emission_two_sided { 2.0 } else { 1.0 };
    let scale = f64::from(strength) * area * std::f64::consts::PI * sides;
    let mut flux = [0.0f64; 3];
    for (sum, value) in flux.iter_mut().zip(colour) {
        *sum = f64::from(value.clamp(0.0, 1.0)) * scale;
    }
    Some((weight.min(1.0e30) as f32, flux))
}

/// The emitting faces of `bvh` and the alias table by emitted power that samples one of them.
///
/// A face emits when its surface names a positive emission strength and a colour with luminance: its
/// weight is `luminance(colour) · strength · area`, the light it gives over its own face. Any
/// non-aliased distribution would be unbiased; power is what spends the samples where the light is.
/// An instanced template's emitting faces are expanded once per instance in the alias table, because
/// each instance is one physical light with its own slot; the geometry itself stays unique.
pub(crate) fn emitters(bvh: &Bvh) -> Result<Emitters, FinalError> {
    let faces = bvh.faces();
    let mut slots = vec![0u32; faces.len()];
    let mut logical: Vec<(u32, u32, f32)> = Vec::new();
    let mut instance_bases = vec![0u32; bvh.instance_count()];
    let mut flux = [0.0f64; 3];
    if bvh.is_instanced() {
        // The ordinal of each emitting face within its template: the shader adds the instance base.
        for template in bvh.templates() {
            let mut ordinal = 0u32;
            for face_index in template.face_start..template.face_start.saturating_add(template.face_count) {
                if faces.get(face_index).and_then(emission_of).is_some() {
                    ordinal = ordinal.saturating_add(1);
                    if let Some(slot) = slots.get_mut(face_index) {
                        *slot = ordinal;
                    }
                }
            }
        }
        for (instance_index, instance) in bvh.instances().iter().enumerate() {
            let Some(template) = bvh.templates().get(instance.template) else { continue };
            let base = u32::try_from(logical.len()).unwrap_or(u32::MAX);
            if let Some(slot) = instance_bases.get_mut(instance_index) {
                *slot = base;
            }
            for face_index in template.face_start..template.face_start.saturating_add(template.face_count) {
                let Some(face) = faces.get(face_index) else { continue };
                let Some((weight, contribution)) = emission_of(face) else { continue };
                for (sum, value) in flux.iter_mut().zip(contribution) {
                    *sum += value;
                }
                let Ok(face_index) = u32::try_from(face_index) else {
                    return Err(FinalError::Device {
                        reason: "the frame has more faces than a slot can name".to_owned(),
                    });
                };
                let Ok(instance_index) = u32::try_from(instance_index) else {
                    return Err(FinalError::Device {
                        reason: "the frame has more instances than a slot can name".to_owned(),
                    });
                };
                logical.push((face_index, instance_index, weight));
            }
        }
    } else {
        for (face_index, face) in faces.iter().enumerate() {
            let Some((weight, contribution)) = emission_of(face) else { continue };
            for (sum, value) in flux.iter_mut().zip(contribution) {
                *sum += value;
            }
            let Ok(index) = u32::try_from(face_index) else {
                return Err(FinalError::Device { reason: "the frame has more faces than a slot can name".to_owned() });
            };
            let slot = u32::try_from(logical.len().saturating_add(1)).unwrap_or(u32::MAX);
            if let Some(entry) = slots.get_mut(face_index) {
                *entry = slot;
            }
            logical.push((index, 0, weight));
        }
    }
    let count = u32::try_from(logical.len()).unwrap_or(u32::MAX);
    let weights: Vec<f32> = logical.iter().map(|(_, _, weight)| *weight).collect();
    let alias = crate::light::AliasTable::build(&weights);
    let mut table = Vec::with_capacity(logical.len().saturating_add(1));
    table.push([count, 0, 0, 0, 0, 0, 0, 0]);
    for (local, (face_index, instance_index, _)) in logical.iter().enumerate() {
        let (probability, instead) = match &alias {
            Some(table) => table.column(local),
            None => (0.0, local as u32),
        };
        let share = alias.as_ref().map_or(0.0, |table| table.share(local) as f32);
        table.push([
            *face_index,
            probability.clamp(0.0, 1.0).to_bits(),
            instead.saturating_add(1),
            share.to_bits(),
            *instance_index,
            0,
            0,
            0,
        ]);
    }
    // The emitting faces as one spatial bundle for the unified light selector (Y90): the bounding
    // sphere of every logical emitter in world space and their summed flux weight. A template's
    // face is placed by its instance transform, so an instance's emitters sit at their own places.
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    let mut energy = 0.0f64;
    for &(face_index, instance_index, weight) in &logical {
        let Some(face) = faces.get(face_index as usize) else { continue };
        let corners = [face.triangle.v0, face.triangle.v1, face.triangle.v2];
        let placed = if bvh.is_instanced() {
            let transform = bvh.instances().get(instance_index as usize).map(|instance| instance.transform);
            match transform {
                Some(transform) => [
                    transform.transform_point3(corners[0]),
                    transform.transform_point3(corners[1]),
                    transform.transform_point3(corners[2]),
                ],
                None => corners,
            }
        } else {
            corners
        };
        if placed.iter().any(|corner| !corner.is_finite()) {
            continue;
        }
        for corner in placed {
            low = low.min(corner);
            high = high.max(corner);
        }
        energy += f64::from(weight);
    }
    let (bundle, energy) = if energy.is_finite() && energy > 0.0 && low.is_finite() && high.is_finite() {
        let centre = (low + high) * 0.5;
        let radius = (high - low).length() * 0.5;
        (
            [centre.x as f32, centre.y as f32, centre.z as f32, radius.max(0.0) as f32],
            (energy * std::f64::consts::PI).min(f32::MAX as f64) as f32,
        )
    } else {
        ([0.0; 4], 0.0)
    };
    Ok(Emitters { table, slots, instance_bases, flux, bundle, energy })
}

/// The frame's faces as the shader reads them, in the tree's order.
pub(crate) fn faces(bvh: &Bvh, emitter_slots: &[u32]) -> Result<Vec<GpuFace>, FinalError> {
    if bvh.face_count() > MAX_TRIANGLES {
        return Err(FinalError::TooManyTriangles { count: bvh.face_count(), max: MAX_TRIANGLES });
    }
    let mut faces = Vec::with_capacity(bvh.face_count());
    for (index, face) in bvh.faces().iter().enumerate() {
        let mut slots = [[0.0f32; 4]; VERTEX_SLOTS];
        for (slot, vertex) in slots.iter_mut().zip(face.triangle.vertices()) {
            *slot = [vertex.x as f32, vertex.y as f32, vertex.z as f32, 0.0];
        }
        let [mut a, mut b, mut c] = slots;
        let surface = face.surface;
        let uv = face.uv;
        a[3] = face.grain_axis[0];
        b[3] = face.grain_axis[1];
        c[3] = face.grain_axis[2];
        faces.push(GpuFace {
            a,
            b,
            c,
            // The normals' spare `w` channels carry the U of the three corners of the normal
            // map's own coordinate; its V values ride in `emitter.zw` and `emboss_uv_b.z`, so the
            // face keeps its layout with the grain axis and finish channels (U205, Y34).
            normal_a: [face.normals[0][0], face.normals[0][1], face.normals[0][2], face.normal_uv[0][0]],
            normal_b: [face.normals[1][0], face.normals[1][1], face.normals[1][2], face.normal_uv[1][0]],
            normal_c: [face.normals[2][0], face.normals[2][1], face.normals[2][2], face.normal_uv[2][0]],
            // The coat rides in the three channels a face had spare — `colour.w`, `tint.w` and
            // `uv_b.z` — so a face keeps its 144 bytes and its place in one memory sector
            // (`docs/performance.md` §2, ADR 0243).
            colour: [face.colour[0], face.colour[1], face.colour[2], surface.coat.weight],
            finish: [surface.roughness, surface.metallic, surface.ior, surface.transmission],
            tint: [surface.absorption[0], surface.absorption[1], surface.absorption[2], surface.coat.alpha],
            uv_a: [uv[0][0], uv[0][1], uv[1][0], uv[1][1]],
            uv_b: [uv[2][0], uv[2][1], surface.coat.ior, surface.specular],
            // One-based, so zero — the value a cleared slot holds — is "no picture". `y` names the
            // normal map's picture, if the face has one.
            decor: [
                face.decor.map_or(0, |index| index.saturating_add(1)),
                face.normal_map.map_or(0, |index| index.saturating_add(1)),
                surface.roughness_noise.map_or(0, |noise| roughness_pattern_code(noise.pattern)),
                face.emboss.map_or(0, |index| index.saturating_add(1)),
            ],
            emission: [surface.emission[0], surface.emission[1], surface.emission[2], surface.emission_strength],
            sheen: [surface.sheen, surface.sheen_roughness, surface.bump, face.normal_strength],
            sheen_tint: [
                surface.sheen_tint[0],
                surface.sheen_tint[1],
                surface.sheen_tint[2],
                surface.roughness_noise.map_or(0.0, |noise| noise.scale_mm.max(0.001)),
            ],
            coat_tint: [
                surface.coat.tint[0],
                surface.coat.tint[1],
                surface.coat.tint[2],
                surface.roughness_noise.map_or(0.0, |noise| noise.strength.clamp(0.0, 1.0)),
            ],
            light: [
                if surface.emission_spread.is_finite() { surface.emission_spread.clamp(0.0, 1.0) } else { 0.0 },
                surface.emission_near_fade[0].max(0.0),
                surface.emission_near_fade[1].max(0.0),
                if surface.emission_two_sided { 1.0 } else { 0.0 },
            ],
            emitter: [
                face.emission_mask.map_or(0, |mask| mask.saturating_add(1)),
                emitter_slots.get(index).copied().unwrap_or(0),
                face.normal_uv[0][1].to_bits(),
                face.normal_uv[1][1].to_bits(),
            ],
            emboss_uv_a: [face.emboss_uv[0][0], face.emboss_uv[0][1], face.emboss_uv[1][0], face.emboss_uv[1][1]],
            emboss_uv_b: [
                face.emboss_uv[2][0],
                face.emboss_uv[2][1],
                face.normal_uv[2][1],
                if surface.coat.anisotropy.is_finite() { surface.coat.anisotropy.clamp(0.0, 1.0) } else { 0.0 },
            ],
            optics: [
                if surface.subsurface.is_finite() { surface.subsurface.clamp(0.0, 1.0) } else { 0.0 },
                if surface.subsurface_radius_mm.is_finite() { surface.subsurface_radius_mm.max(0.0) } else { 0.0 },
                if surface.anisotropy.is_finite() { surface.anisotropy.clamp(0.0, 1.0) } else { 0.0 },
                if surface.dispersion.is_finite() { surface.dispersion.clamp(0.0, 1.0) } else { 0.0 },
            ],
            flags: [u32::from(face.hidden_from_camera), 0, 0, 0],
        });
    }
    Ok(faces)
}

/// The tree as the shader reads it: root first, children adjacent, a leaf's run of faces contiguous.
pub(crate) fn nodes(bvh: &Bvh) -> Result<Vec<GpuNode>, FinalError> {
    let mut nodes = Vec::with_capacity(bvh.node_count());
    for node in bvh.nodes() {
        let bounds = node.bounds();
        let first = u32::try_from(node.first())
            .map_err(|_| FinalError::TooManyTriangles { count: bvh.face_count(), max: MAX_TRIANGLES })?;
        let count = u32::try_from(node.count())
            .map_err(|_| FinalError::TooManyTriangles { count: bvh.face_count(), max: MAX_TRIANGLES })?;
        let (min, max) = (bounds.min(), bounds.max());
        nodes.push(GpuNode {
            min: [min.x as f32, min.y as f32, min.z as f32, 0.0],
            max: [max.x as f32, max.y as f32, max.z as f32, 0.0],
            info: [first, count, 0, 0],
        });
    }
    Ok(nodes)
}

/// The frame's instances as the shader reads them, or one zero instance for an ordinary tree.
pub(crate) fn instances(bvh: &Bvh, emitters: &Emitters) -> Vec<GpuInstance> {
    if !bvh.is_instanced() {
        return vec![GpuInstance::default()];
    }
    let mut out = Vec::with_capacity(bvh.instances().len());
    for (index, instance) in bvh.instances().iter().enumerate() {
        let transform = instance.transform;
        let x = transform.x_axis;
        let y = transform.y_axis;
        let z = transform.z_axis;
        let origin = transform.w_axis;
        let template = bvh.templates().get(instance.template);
        let root = template.map_or(0, |template| template.node_root) as u32;
        let base = emitters.instance_bases.get(index).copied().unwrap_or(0);
        let template_index = u32::try_from(instance.template).unwrap_or(u32::MAX);
        out.push(GpuInstance {
            fwd_x: [x.x as f32, x.y as f32, x.z as f32, 0.0],
            fwd_y: [y.x as f32, y.y as f32, y.z as f32, 0.0],
            fwd_z: [z.x as f32, z.y as f32, z.z as f32, 0.0],
            translation: [origin.x as f32, origin.y as f32, origin.z as f32, 0.0],
            info: [root, base, template_index, 0],
        });
    }
    out
}

/// The uniform for one sample of one strip of one image.
///
/// `sample` counts from zero, so the shader's noise changes with it and the same image is reproducible
/// from the same numbers: two renders of one revision and one camera are the same pixels. `counts` is
/// the frame's own face and node counts, and `strip` is the run of rows this dispatch covers.
/// The uniform fields the shared scene-data buffer needs (Y32).
///
/// The buffer holds the decor pictures first, then the HDRI environment map and its alias table,
/// then each IES photometric table. Every field here is an offset or a constant the shader reads
/// from the uniform, so the CPU packer and the shader agree on where each table starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TableFields {
    pub(crate) environment_map: [f32; 4],
    pub(crate) environment_map_info: [u32; 4],
    pub(crate) environment_alias: [u32; 4],
    /// Dynamic light tables in the shared buffer (Y99): `x` point entries base, `y` point alias
    /// base, `z` rectangular entries base, `w` rectangular alias base.
    pub(crate) light_tables: [u32; 4],
    /// Additional suns (Y99): `x` entry base, `y` count, `z` and `w` unused.
    pub(crate) sun_table: [u32; 4],
    /// Live light counts (Y99): `x` point lights, `y` rectangular lights, `z` additional suns,
    /// `w` unused.
    pub(crate) light_counts: [u32; 4],
    /// One when any rectangular light carries a portal mesh (Y42).
    pub(crate) portal_mask: u32,
    /// The HDRI map's approximate irradiance (Y90): mean luminance over the sphere times its
    /// intensity and PI, the weight the unified light selector gives the environment source.
    pub(crate) environment_energy: f32,
}

/// Packs the render's environment map, photometry and portal tables into their own shared buffer
/// (Y32, Y67).
///
/// The light tables no longer ride after the decor pictures: a material edit rebuilds the decor
/// buffer and a light edit rebuilds this one, so neither re-uploads the other. A malformed table or
/// a hostile map is a refusal naming the field, never an allocation or a silent zero.
pub(crate) fn scene_tables(
    lighting: &Lighting,
    map: Option<&scene::EnvironmentMap>,
) -> Result<(Vec<u32>, TableFields), FinalError> {
    let mut data = Vec::with_capacity(1025);
    // Word zero is a reserved sentinel: the shader reads a zero table offset as "no table", so no
    // packed IES, environment or portal table may begin at word zero (Y67).
    data.push(0);
    let mut fields = TableFields::default();
    if let Some(map) = map {
        let image = map.image();
        let width = image.width();
        let height = image.height();
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) != image.texels().len() as u64 {
            return Err(refuse("the HDRI environment map's texel count does not match its size"));
        }
        let texel_start = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
        let mut weights = Vec::with_capacity(image.texels().len());
        for (index, texel) in image.texels().iter().enumerate() {
            if texel.iter().any(|channel| !channel.is_finite() || *channel < 0.0) {
                return Err(refuse("an HDRI environment texel is not a finite non-negative radiance"));
            }
            data.push(texel[0].to_bits());
            data.push(texel[1].to_bits());
            data.push(texel[2].to_bits());
            let row = (index / width as usize) as f32 + 0.5;
            let theta = row / height as f32 * std::f32::consts::PI;
            let luminance = 0.2126 * texel[0] + 0.7152 * texel[1] + 0.0722 * texel[2];
            weights.push((luminance * theta.sin()).max(0.0));
        }
        let alias_start = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
        let mut luminance_sum = 0.0f64;
        let mut solid_angle_sum = 0.0f64;
        for (index, texel) in image.texels().iter().enumerate() {
            let row = (index / width as usize) as f32 + 0.5;
            let theta = row / height as f32 * std::f32::consts::PI;
            let weight = f64::from(theta.sin()).max(0.0);
            let luminance =
                (0.2126 * f64::from(texel[0]) + 0.7152 * f64::from(texel[1]) + 0.0722 * f64::from(texel[2])).max(0.0);
            luminance_sum += luminance * weight;
            solid_angle_sum += weight;
        }
        let average = if solid_angle_sum > 0.0 { luminance_sum / solid_angle_sum } else { 0.0 };
        let intensity = if map.intensity().is_finite() { f64::from(map.intensity()).max(0.0) } else { 0.0 };
        fields.environment_energy = (average * intensity * std::f64::consts::PI).min(f32::MAX as f64) as f32;
        let alias = crate::light::AliasTable::build(&weights);
        let count = alias.as_ref().map_or(0, |table| table.len());
        if let Some(table) = &alias {
            for index in 0..count {
                let (probability, instead) = table.column(index);
                data.push(probability.clamp(0.0, 1.0).to_bits());
                data.push(instead);
                data.push((table.share(index) as f32).to_bits());
            }
        }
        fields.environment_map = [map.rotation(), map.intensity(), 1.0, 0.0];
        fields.environment_map_info = [texel_start, width, height, alias_start];
        fields.environment_alias = [count as u32, 3, 0, 0];
    }
    // The dynamic light tables (Y99): every live authored point, rectangle and additional sun is
    // packed here, with no fixed cap; the shared buffer grows with the document.
    let mut point_entries: Vec<[u32; POINT_ENTRY_WORDS as usize]> = Vec::new();
    let mut point_weights: Vec<f32> = Vec::new();
    for (index, light) in lighting.points.iter().enumerate() {
        let lobe = lighting.point_lobe(index);
        if !light.position.is_finite()
            || !light.power.is_finite()
            || light.color.iter().any(|channel| !channel.is_finite())
            || !light.radius.is_finite()
            || light.radius < 0.0
        {
            return Err(refuse("a point light's numbers are not finite"));
        }
        let spot_direction = match &light.spot {
            Some(spot) => {
                let direction = spot
                    .direction
                    .try_normalize()
                    .ok_or_else(|| refuse("a spot light's direction is not a finite unit vector"))?;
                if !spot.half_angle.is_finite()
                    || spot.half_angle <= 0.0
                    || spot.half_angle > std::f64::consts::FRAC_PI_2
                    || !spot.blend.is_finite()
                    || !(0.0..=1.0).contains(&spot.blend)
                {
                    return Err(refuse("a spot light's cone angle or blend is out of range"));
                }
                Some((direction, *spot))
            }
            None => None,
        };
        if light.proxy || light.power <= 0.0 {
            continue;
        }
        let ies_offset = match lighting.point_ies.get(index).and_then(Option::as_ref) {
            Some(profile) => pack_ies(&mut data, profile)?,
            None => 0,
        };
        let frame = lighting
            .point_ies_frames
            .get(index)
            .and_then(Option::as_ref)
            .map_or([0.0f32, 0.0, 0.0, 1.0], |q| [q.x as f32, q.y as f32, q.z as f32, q.w as f32]);
        let exposure = lobe.exposure_scale() as f32;
        let power = (f64::from(light.power) * f64::from(exposure)).min(f32::MAX as f64) as f32;
        let mut entry = [0u32; POINT_ENTRY_WORDS as usize];
        let set =
            |entry: &mut [u32; POINT_ENTRY_WORDS as usize], slot: usize, value: f32| entry[slot] = value.to_bits();
        set(&mut entry, 0, light.position.x as f32);
        set(&mut entry, 1, light.position.y as f32);
        set(&mut entry, 2, light.position.z as f32);
        set(&mut entry, 4, light.color[0]);
        set(&mut entry, 5, light.color[1]);
        set(&mut entry, 6, light.color[2]);
        set(&mut entry, 7, power);
        if let Some((direction, spot)) = spot_direction {
            set(&mut entry, 8, direction.x as f32);
            set(&mut entry, 9, direction.y as f32);
            set(&mut entry, 10, direction.z as f32);
            set(&mut entry, 11, 1.0);
            set(&mut entry, 12, spot.half_angle as f32);
            set(&mut entry, 13, spot.blend as f32);
            set(&mut entry, 14, light.radius as f32);
        } else {
            set(&mut entry, 8, 0.0);
            set(&mut entry, 9, 0.0);
            set(&mut entry, 10, -1.0);
            set(&mut entry, 11, 0.0);
            set(&mut entry, 12, 0.0);
            set(&mut entry, 13, 0.0);
            set(&mut entry, 14, 0.0);
        }
        set(&mut entry, 16, lobe.diffuse_factor);
        set(&mut entry, 17, lobe.specular_factor);
        set(&mut entry, 18, lobe.volume_factor);
        entry[20] = u32::from(lobe.cast_shadow);
        entry[21] = ies_offset;
        set(&mut entry, 24, frame[0]);
        set(&mut entry, 25, frame[1]);
        set(&mut entry, 26, frame[2]);
        set(&mut entry, 27, frame[3]);
        point_entries.push(entry);
        point_weights.push(power);
    }
    let mut area_entries: Vec<[u32; AREA_ENTRY_WORDS as usize]> = Vec::new();
    let mut area_weights: Vec<f32> = Vec::new();
    let mut any_portal = false;
    for (index, light) in lighting.areas.iter().enumerate() {
        let setting = lighting.area_setting(index);
        let extent = lighting.area_extent(index);
        let finite = light.origin.is_finite()
            && light.half_width.is_finite()
            && light.half_height.is_finite()
            && light.color.iter().all(|channel| channel.is_finite())
            && light.power.is_finite()
            && setting.spread.is_finite();
        if !finite {
            return Err(refuse("a rectangular light's numbers are not finite"));
        }
        if extent <= 0.0 || light.power <= 0.0 {
            continue;
        }
        let ies_offset = match lighting.area_ies.get(index).and_then(Option::as_ref) {
            Some(profile) => pack_ies(&mut data, profile)?,
            None => 0,
        };
        let mut portal = [0u32; 3];
        if let Some(portal_source) = light.portal
            && let Some((base, count, total)) = pack_portal(&mut data, &portal_source)?
        {
            portal = [base, count, total.to_bits()];
            any_portal = true;
        }
        let radiance = lighting.area_radiance(index);
        let weight = lighting.area_effective_power(index);
        let mut entry = [0u32; AREA_ENTRY_WORDS as usize];
        let set = |entry: &mut [u32; AREA_ENTRY_WORDS as usize], slot: usize, value: f32| entry[slot] = value.to_bits();
        set(&mut entry, 0, light.origin.x as f32);
        set(&mut entry, 1, light.origin.y as f32);
        set(&mut entry, 2, light.origin.z as f32);
        set(&mut entry, 4, light.half_width.x as f32);
        set(&mut entry, 5, light.half_width.y as f32);
        set(&mut entry, 6, light.half_width.z as f32);
        set(&mut entry, 8, light.half_height.x as f32);
        set(&mut entry, 9, light.half_height.y as f32);
        set(&mut entry, 10, light.half_height.z as f32);
        set(&mut entry, 12, radiance[0]);
        set(&mut entry, 13, radiance[1]);
        set(&mut entry, 14, radiance[2]);
        set(&mut entry, 15, extent as f32);
        set(&mut entry, 16, setting.lobes.diffuse_factor);
        set(&mut entry, 17, setting.lobes.specular_factor);
        set(&mut entry, 18, setting.lobes.volume_factor);
        entry[20] = match setting.form {
            scene::AreaForm::Rectangle => 0,
            scene::AreaForm::Disk => 1,
            scene::AreaForm::Ellipse => 2,
        };
        entry[21] = u32::from(setting.lobes.cast_shadow);
        entry[23] = ies_offset;
        set(&mut entry, 24, setting.spread as f32);
        entry[25] = portal[0];
        entry[26] = portal[1];
        entry[27] = portal[2];
        area_entries.push(entry);
        area_weights.push(weight);
    }
    let mut sun_entries: Vec<[u32; SUN_ENTRY_WORDS as usize]> = Vec::new();
    for sun in &lighting.suns {
        let lobe = sun.lobes.sanitised();
        if !sun.direction.is_finite()
            || sun.direction.length() <= 0.0
            || !sun.color.iter().all(|channel| channel.is_finite())
            || !sun.angle.is_finite()
            || sun.angle < 0.0
            || sun.angle > std::f64::consts::PI
        {
            return Err(refuse("an additional sun's numbers are not finite"));
        }
        let direction = sun.direction.try_normalize().unwrap_or(DVec3::Z);
        let exposure = lobe.exposure_scale() as f32;
        let mut entry = [0u32; SUN_ENTRY_WORDS as usize];
        let set = |entry: &mut [u32; SUN_ENTRY_WORDS as usize], slot: usize, value: f32| entry[slot] = value.to_bits();
        set(&mut entry, 0, direction.x as f32);
        set(&mut entry, 1, direction.y as f32);
        set(&mut entry, 2, direction.z as f32);
        set(&mut entry, 3, sun.angle as f32);
        set(&mut entry, 4, sun.color[0] * exposure);
        set(&mut entry, 5, sun.color[1] * exposure);
        set(&mut entry, 6, sun.color[2] * exposure);
        set(&mut entry, 8, lobe.diffuse_factor);
        set(&mut entry, 9, lobe.specular_factor);
        set(&mut entry, 10, lobe.volume_factor);
        entry[12] = u32::from(lobe.cast_shadow);
        sun_entries.push(entry);
    }
    let point_base = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
    for entry in &point_entries {
        data.extend_from_slice(entry);
    }
    let point_alias_base = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
    let point_alias = crate::light::AliasTable::build(&point_weights);
    for index in 0..point_entries.len() {
        let (probability, instead) = point_alias.as_ref().map_or((0.0, 0), |table| table.column(index));
        let share = point_alias.as_ref().map_or(0.0, |table| table.share(index) as f32);
        data.push(probability.clamp(0.0, 1.0).to_bits());
        data.push(instead);
        data.push(share.to_bits());
        data.push(0);
    }
    let area_base = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
    for entry in &area_entries {
        data.extend_from_slice(entry);
    }
    let area_alias_base = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
    let area_alias = crate::light::AliasTable::build(&area_weights);
    for index in 0..area_entries.len() {
        let (probability, instead) = area_alias.as_ref().map_or((0.0, 0), |table| table.column(index));
        let share = area_alias.as_ref().map_or(0.0, |table| table.share(index) as f32);
        data.push(probability.clamp(0.0, 1.0).to_bits());
        data.push(instead);
        data.push(share.to_bits());
        data.push(0);
    }
    let sun_base = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
    for entry in &sun_entries {
        data.extend_from_slice(entry);
    }
    fields.light_tables = [point_base, point_alias_base, area_base, area_alias_base];
    fields.sun_table = [sun_base, sun_entries.len() as u32, 0, 0];
    fields.light_counts = [point_entries.len() as u32, area_entries.len() as u32, sun_entries.len() as u32, 0];
    fields.portal_mask = u32::from(any_portal);
    Ok((data, fields))
}

/// Packs one portal's aperture triangles and cumulative area table into the shared data buffer (Y42).
///
/// Each triangle takes ten words: its three world-space vertices as `f32` bits, then the cumulative
/// area of the aperture up to and including it as `f32` bits. The shader binary-searches that table
/// to pick a triangle by area and reads the last word's total as the area density denominator. A
/// zero-area portal appends nothing and answers `None`, so a degenerate one leaves the buffer and the
/// uniform byte for byte as if it were absent; a non-finite vertex is a named refusal.
fn pack_portal(data: &mut Vec<u32>, portal: &scene::Portal) -> Result<Option<(u32, u32, f32)>, FinalError> {
    let count = portal.triangle_count();
    if count == 0 || count > scene::MAX_PORTAL_TRIANGLES {
        return Ok(None);
    }
    if !portal.origin.is_finite() || !portal.half_width.is_finite() || !portal.half_height.is_finite() {
        return Err(refuse("a portal's numbers are not finite"));
    }
    let mut triangles = Vec::with_capacity(count);
    for index in 0..count {
        let Some(triangle) = portal.triangle(index) else { return Ok(None) };
        if !triangle.a.is_finite() || !triangle.b.is_finite() || !triangle.c.is_finite() {
            return Err(refuse("a portal's numbers are not finite"));
        }
        triangles.push(triangle);
    }
    let mut cumulative = 0.0f64;
    let mut cdfs = Vec::with_capacity(count);
    for triangle in &triangles {
        cumulative += triangle.area_mm2();
        cdfs.push(cumulative);
    }
    let total = cumulative as f32;
    if !cumulative.is_finite() || cumulative <= 0.0 || !total.is_finite() || total <= 0.0 {
        return Ok(None);
    }
    let base = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
    for (triangle, cdf) in triangles.iter().zip(cdfs) {
        for point in [triangle.a, triangle.b, triangle.c] {
            data.push((point.x as f32).to_bits());
            data.push((point.y as f32).to_bits());
            data.push((point.z as f32).to_bits());
        }
        data.push((cdf as f32).to_bits());
    }
    Ok(Some((base, count as u32, total)))
}

/// Packs one IES profile into `data` and returns its first word.
///
/// Layout: four header words (vertical count, horizontal count, mean candela over the sphere and
/// mean over the downward hemisphere, both as `f32` bits), then the vertical angles, the horizontal
/// angles and the row-major candela values, each as `f32` bits.
fn pack_ies(data: &mut Vec<u32>, profile: &scene::IesProfile) -> Result<u32, FinalError> {
    profile.validate().map_err(|error| refuse(&format!("an IES photometric profile is refused: {error}")))?;
    let nv = profile.vertical_angles.len();
    let nh = profile.horizontal_angles.len();
    let expected = nv.checked_mul(nh).ok_or_else(|| refuse("an IES profile's table overflows its size"))?;
    if profile.candela.len() != expected {
        return Err(refuse("an IES profile's candela table does not match its angle counts"));
    }
    let start = u32::try_from(data.len()).map_err(|_| refuse("the scene data is too large to index"))?;
    data.push(nv as u32);
    data.push(nh as u32);
    data.push(profile.mean_candela_sphere().to_bits());
    data.push(profile.mean_candela_hemisphere().to_bits());
    for angle in &profile.vertical_angles {
        data.push(angle.to_bits());
    }
    for angle in &profile.horizontal_angles {
        data.push(angle.to_bits());
    }
    for value in &profile.candela {
        data.push(value.to_bits());
    }
    Ok(start)
}

/// The path quality a sample is traced with: its bounce limit, its per-sample radiance clamp, the
/// photon map's grid and emission tables, the packed table offsets and the environment fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Quality {
    /// The most light bounces one path takes.
    pub(crate) bounces: u32,
    /// The diffuse bounce limit (Y88).
    pub(crate) diffuse_bounces: u32,
    /// The glossy bounce limit (Y88).
    pub(crate) glossy_bounces: u32,
    /// The transmission bounce limit (Y88).
    pub(crate) transmission_bounces: u32,
    /// The sample's radiance ceiling in linear units.
    pub(crate) sample_clamp: f32,
    /// The indirect radiance ceiling in linear units (Y88).
    pub(crate) indirect_clamp: f32,
    /// The photon map's grid and emission tables for this run (inactive when the switch is off).
    pub(crate) photons: PhotonSetup,
    /// `x` the word the decor entries start at, `y` how many entries there are.
    pub(crate) decor_base: [u32; 4],
    /// The shared scene-data table offsets and environment fields (Y32).
    pub(crate) tables: TableFields,
    /// The light-mix channels of this run; the zero layout when the mix is off (Y27).
    pub(crate) mix: MixLayout,
    /// The direct-light reservoir of this run (Y29); inactive when the switch is off.
    pub(crate) reservoir: ReservoirSetup,
    /// The `vec4` index in `light_mix` where this band's reservoir records start.
    pub(crate) reservoir_base: u32,
    /// Whether the transport samples one wavelength per path (Y35).
    pub(crate) spectral: bool,
    /// The fewest samples a pixel takes before early retirement (Y36).
    pub(crate) min_samples: u32,
    /// Whether early retirement is enabled (Y39); false traces every pixel to the full request.
    pub(crate) retire: bool,
    /// Whether the frame uploads shared-geometry instances (Y48).
    pub(crate) instanced: bool,
    /// The word offset in `tables` where the instance records start, and how many there are (Y48).
    pub(crate) instance_base: u32,
    pub(crate) instance_count: u32,
    /// `xy` the tile's first column and band-local row, `zw` its width and height (Y65); zero
    /// falls back to the whole band when no scheduler drives the uniform.
    pub(crate) tile: [u32; 4],
    /// The global fog/haze volume (Y72); off by default.
    pub(crate) volume: crate::Volume,
    /// Whether any face of the frame may be a transmissive pane (Y77); false lets shadow rays use
    /// the opaque any-hit traversal.
    pub(crate) has_transmissive: bool,
    /// The hardware ray-tracing table offsets (Y85); zero on the software path.
    pub(crate) rt: [u32; 4],
    /// The emitting faces' bounding sphere and total flux weight (Y90).
    pub(crate) emitter_bundle: [f32; 4],
    pub(crate) emitter_energy: f32,
}

impl Default for Quality {
    fn default() -> Self {
        Self {
            bounces: crate::DEFAULT_BOUNCES,
            diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
            glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
            transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
            sample_clamp: crate::MAX_SAMPLE_CLAMP,
            indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
            photons: PhotonSetup::default(),
            decor_base: [1, 1, 0, 0],
            tables: TableFields::default(),
            mix: MixLayout::default(),
            reservoir: ReservoirSetup::default(),
            reservoir_base: 0,
            spectral: false,
            min_samples: crate::denoise::MIN_SAMPLES,
            retire: true,
            instanced: false,
            instance_base: 0,
            instance_count: 0,
            tile: [0; 4],
            volume: crate::Volume::default(),
            has_transmissive: false,
            rt: [0; 4],
            emitter_bundle: [0.0; 4],
            emitter_energy: 0.0,
        }
    }
}

/// The photon map's grid and emission bookkeeping for one run (Y26).
///
/// The grid is a dense table of 16 bytes per cell over the frame's bounds, with at most 32 cells on
/// each axis: 512 KB at the cap. The scale turns a photon's flux into a fixed-point integer so the
/// atomic sums are exact and order-independent, and the class shares name the probability of each
/// source family so the shader can divide each photon by the draw it cost.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PhotonSetup {
    /// `xyz` the grid's minimum corner and `w` the cell side `h`, in millimetres.
    pub(crate) grid: [f32; 4],
    /// `x`, `y`, `z` the cells on each axis and `w` one when the map is active.
    pub(crate) cells: [u32; 4],
    /// `xyz` the fixed-point scale of each flux channel and `w` the inverse cell area.
    pub(crate) scale: [f32; 4],
    /// `xyz` the point, rectangle and key class shares of a draw and `w` the key light's plane area.
    pub(crate) weights: [f32; 4],
    /// `x` the emitting faces' class share and `y` the HDR environment's (Y33).
    pub(crate) classes: [f32; 4],
    /// `xyz` the centre of the environment beams around the bounds and `w` their half side (Y33).
    pub(crate) bounds: [f32; 4],
    /// `x` the compact hash table's bucket count and `w` how many words the buffer holds (Y33).
    pub(crate) hash: [u32; 4],
    /// `xyz` the centre of the key light's emission plane.
    pub(crate) key_origin: [f32; 4],
    /// `xyz` the half-edge of that plane along its first axis.
    pub(crate) key_u: [f32; 4],
    /// `xyz` the half-edge of that plane along its second axis.
    pub(crate) key_v: [f32; 4],
    /// How many photons the pass emits.
    pub(crate) count: u32,
    /// How many cells the grid buffer holds.
    pub(crate) total_cells: u32,
    /// How many words the hash table's buffer holds.
    pub(crate) total_words: u32,
}

impl Default for PhotonSetup {
    fn default() -> Self {
        Self {
            grid: [0.0; 4],
            cells: [0; 4],
            scale: [0.0; 4],
            weights: [0.0; 4],
            classes: [0.0; 4],
            bounds: [0.0; 4],
            hash: [0; 4],
            key_origin: [0.0; 4],
            key_u: [0.0; 4],
            key_v: [0.0; 4],
            count: 0,
            total_cells: 0,
            total_words: 0,
        }
    }
}

/// How many words one occupied cell-and-normal-bin entry takes in the compact hash table (Y33).
pub(crate) const PHOTON_ENTRY_WORDS: u64 = 5;

/// How many words one normal bin takes: six axis-and-sign bins.
pub(crate) const PHOTON_BINS: u64 = 6;

/// The hash table's bucket count for a grid of `cells` cells, as a power of two (Y33).
///
/// Each cell can hold photons in any of the six normal bins, and an open-addressing table stays
/// below half full when it holds twice as many buckets as the largest possible key count, so a
/// photon always finds a slot independent of thread order.
pub(crate) fn photon_buckets(cells: u32) -> Result<u32, FinalError> {
    let keys = u64::from(cells).saturating_mul(PHOTON_BINS);
    let wanted = keys.saturating_mul(2).max(16);
    let buckets = wanted.next_power_of_two();
    let words = buckets.saturating_mul(PHOTON_ENTRY_WORDS);
    let bytes = words.saturating_mul(4);
    if buckets > u64::from(u32::MAX) || bytes > crate::MAX_PHOTON_BYTES {
        return Err(FinalError::PhotonMemory { bytes, max: crate::MAX_PHOTON_BYTES });
    }
    Ok(buckets as u32)
}

/// The direct-light reservoir's class shares and candidate count for one run (Y29).
///
/// The fresh draw picks a class — point or rectangular light — by the emitted power each carries,
/// then a light inside that class by the alias table the uniform already carries. The class share is
/// one more probability in the source density: a point light drawn with `q_point * share` and a
/// rectangle with `q_area * share * area_pdf`, which is what the multiple-importance weights divide
/// by. `active` is false when the switch is off or the frame carries no light of either class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReservoirSetup {
    /// Whether the shader takes the reservoir path.
    pub(crate) active: bool,
    /// How many fresh light candidates one vertex draws per sample.
    pub(crate) lights: u32,
    /// `x` the point lights' share of a draw, `y` the rectangles', `z` and `w` unused.
    pub(crate) share: [f32; 4],
}

impl Default for ReservoirSetup {
    fn default() -> Self {
        Self { active: false, lights: crate::DEFAULT_RESERVOIR_LIGHTS, share: [0.0; 4] }
    }
}

/// Builds the reservoir setup for one run, or refuses a hostile light count by name (Y29).
///
/// The class shares use the same compaction rules the uniform does: proxy and dead point lights are
/// skipped and every live point and rectangle is counted, the flux of each class being its luminant
/// emitted power including exposure and normalize. A frame with no lit point or rectangular light
/// returns inactive, so the switch on draws the switch-off picture byte for byte.
pub(crate) fn reservoir_setup(lighting: &Lighting, enabled: bool, lights: u32) -> Result<ReservoirSetup, FinalError> {
    if !(crate::MIN_RESERVOIR_LIGHTS..=crate::MAX_RESERVOIR_LIGHTS).contains(&lights) {
        return Err(FinalError::ReservoirLights {
            count: lights,
            min: crate::MIN_RESERVOIR_LIGHTS,
            max: crate::MAX_RESERVOIR_LIGHTS,
        });
    }
    if !enabled {
        return Ok(ReservoirSetup { active: false, lights, share: [0.0; 4] });
    }
    let luminance = |colour: [f64; 3]| 0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2];
    let mut point_flux = 0.0f64;
    for (index, light) in lighting.points.iter().enumerate() {
        if light.proxy || light.power <= 0.0 {
            continue;
        }
        let exposure = lighting.point_lobe(index).exposure_scale();
        let power = f64::from(light.power) * exposure * f64::from(scene::LIGHT_EXPOSURE) * 1.0e6;
        let colour =
            [f64::from(light.color[0]) * power, f64::from(light.color[1]) * power, f64::from(light.color[2]) * power];
        point_flux += luminance(colour);
    }
    let mut area_flux = 0.0f64;
    let mut areas_flux = [0.0f64; 3];
    for (index, light) in lighting.areas.iter().enumerate() {
        let extent = lighting.area_extent(index);
        if extent <= 0.0 || light.power <= 0.0 {
            continue;
        }
        let radiance = lighting.area_radiance(index);
        let scale = f64::from(scene::LIGHT_EXPOSURE) * extent * std::f64::consts::PI;
        let colour = [f64::from(radiance[0]) * scale, f64::from(radiance[1]) * scale, f64::from(radiance[2]) * scale];
        for (sum, value) in areas_flux.iter_mut().zip(colour) {
            *sum += value;
        }
    }
    area_flux += luminance(areas_flux);
    let total = point_flux + area_flux;
    if !total.is_finite() || total <= 0.0 {
        return Ok(ReservoirSetup { active: false, lights, share: [0.0; 4] });
    }
    Ok(ReservoirSetup {
        active: true,
        lights,
        share: [(point_flux / total) as f32, (area_flux / total) as f32, 0.0, 0.0],
    })
}

/// The reservoir's per-pixel storage in bytes for one request, or its named memory refusal (Y29).
///
/// Each pixel holds two halves (double buffered by sample) and four `vec4` words per record: 8
/// `vec4`s, 128 bytes. The check runs before any buffer is allocated.
pub(crate) fn reservoir_memory(pixels: u64) -> Result<(), FinalError> {
    let bytes = pixels.saturating_mul(u64::from(RESERVOIR_VEC4_PER_PIXEL) * 16);
    if bytes > crate::MAX_RESERVOIR_BYTES {
        return Err(FinalError::ReservoirMemory { bytes, max: crate::MAX_RESERVOIR_BYTES });
    }
    Ok(())
}

/// Builds the photon map's compact hash grid and emission tables over `bounds` for one run (Y33).
///
/// Returns the inactive setup when the frame has no geometry or no emitter gives light, so a scene
/// without any source keeps the tracer's own path even with the switch on. The table is keyed by a
/// grid cell and one of six normal bins and holds fixed-point flux sums, so it is compact (sized by
/// the resolution, never by the photon count), exact in its integer additions and independent of
/// thread order. Everything the shader quantises is scaled from the emitters' own total flux, so no
/// number is chosen by hand.
pub(crate) fn photon_setup(
    bounds: Option<(DVec3, DVec3)>,
    lighting: &Lighting,
    environment_map: Option<&scene::EnvironmentMap>,
    emissive_flux: [f64; 3],
    count: u32,
    resolution: u32,
) -> Result<PhotonSetup, FinalError> {
    if !(crate::MIN_PHOTON_COUNT..=crate::MAX_PHOTON_COUNT).contains(&count) {
        return Err(FinalError::PhotonCount { count, min: crate::MIN_PHOTON_COUNT, max: crate::MAX_PHOTON_COUNT });
    }
    if !(crate::MIN_PHOTON_RESOLUTION..=crate::MAX_PHOTON_RESOLUTION).contains(&resolution) {
        return Err(FinalError::PhotonResolution {
            resolution,
            min: crate::MIN_PHOTON_RESOLUTION,
            max: crate::MAX_PHOTON_RESOLUTION,
        });
    }
    let Some((min, max)) = bounds else { return Ok(PhotonSetup::default()) };
    if !min.is_finite() || !max.is_finite() {
        return Err(refuse("the frame's bounds are not finite"));
    }
    let extent = max - min;
    let longest = extent.x.max(extent.y).max(extent.z);
    if !longest.is_finite() || longest <= 0.0 {
        return Ok(PhotonSetup::default());
    }
    let h = (longest / f64::from(resolution)).max(1.0e-3);
    let dim_of = |length: f64| -> u32 {
        let cells = (length / h).ceil();
        if !cells.is_finite() || cells < 1.0 { 1 } else { (cells as u32).min(resolution) }
    };
    let (dx, dy, dz) = (dim_of(extent.x), dim_of(extent.y), dim_of(extent.z));
    let total_cells = dx.saturating_mul(dy).saturating_mul(dz);
    let buckets = photon_buckets(total_cells)?;
    let total_words = u64::from(buckets).saturating_mul(PHOTON_ENTRY_WORDS);
    let total_words = u32::try_from(total_words)
        .map_err(|_| FinalError::PhotonMemory { bytes: total_words.saturating_mul(4), max: crate::MAX_PHOTON_BYTES })?;

    let luminance = |colour: [f64; 3]| 0.2126 * colour[0] + 0.7152 * colour[1] + 0.0722 * colour[2];
    let mut total = [0.0f64; 3];
    let mut point_weight = 0.0f64;
    let mut area_weight = 0.0f64;
    let mut key_weight = 0.0f64;
    // Point lights, in the same compacted order the uniform packs them: proxy and dead lamps are
    // not sources and a hostile number stops the render exactly as the uniform does.
    for (index, light) in lighting.points.iter().enumerate() {
        if !light.position.is_finite()
            || !light.power.is_finite()
            || !light.color.iter().all(|channel| channel.is_finite())
        {
            return Err(refuse("a point light's numbers are not finite"));
        }
        if light.proxy || light.power <= 0.0 {
            continue;
        }
        let exposure = lighting.point_lobe(index).exposure_scale();
        let power = f64::from(light.power) * exposure * f64::from(scene::LIGHT_EXPOSURE) * 1.0e6;
        let flux =
            [f64::from(light.color[0]) * power, f64::from(light.color[1]) * power, f64::from(light.color[2]) * power];
        for (sum, value) in total.iter_mut().zip(flux) {
            *sum += value;
        }
        point_weight += luminance(flux);
    }
    // Rectangular lights, with every live rectangle counted and its effective radiance.
    for (index, light) in lighting.areas.iter().enumerate() {
        let extent = lighting.area_extent(index);
        if extent <= 0.0 || light.power <= 0.0 {
            continue;
        }
        let finite = light.origin.is_finite()
            && light.half_width.is_finite()
            && light.half_height.is_finite()
            && light.color.iter().all(|channel| channel.is_finite())
            && light.power.is_finite();
        if !finite {
            return Err(refuse("a rectangular light's numbers are not finite"));
        }
        let radiance = lighting.area_radiance(index);
        let scale = f64::from(scene::LIGHT_EXPOSURE) * extent * std::f64::consts::PI;
        let flux = [f64::from(radiance[0]) * scale, f64::from(radiance[1]) * scale, f64::from(radiance[2]) * scale];
        for (sum, value) in total.iter_mut().zip(flux) {
            *sum += value;
        }
        area_weight += luminance(flux);
    }
    // The key light, when the uniform would upload one: its power is an irradiance, so the flux is
    // that irradiance over a plane perpendicular to it that covers the whole frame bounds.
    let key_finite = lighting.key_color.iter().all(|channel| channel.is_finite());
    let key_lit =
        key_finite && lighting.key_color.iter().any(|channel| *channel > 0.0) && lighting.key_direction.is_finite();
    if !key_finite {
        return Err(refuse("the key light's colour is not finite"));
    }
    if !lighting.key_direction.is_finite() || lighting.key_direction.length() <= 0.0 {
        return Err(refuse("the key light's direction is not a unit vector"));
    }
    let mut key_origin = [0.0f32; 4];
    let mut key_u = [0.0f32; 4];
    let mut key_v = [0.0f32; 4];
    let mut key_area = 0.0f64;
    if key_lit {
        let direction = lighting.key_direction.try_normalize().unwrap_or(DVec3::Z);
        let helper = if direction.z.abs() < 0.9 { DVec3::Z } else { DVec3::X };
        let u = direction.cross(helper).try_normalize().unwrap_or(DVec3::X);
        let v = direction.cross(u).try_normalize().unwrap_or(DVec3::Y);
        let centre = (min + max) * 0.5;
        let (mut half_u, mut half_v, mut max_proj) = (0.0f64, 0.0f64, 0.0f64);
        for corner_x in [min.x, max.x] {
            for corner_y in [min.y, max.y] {
                for corner_z in [min.z, max.z] {
                    let offset = DVec3::new(corner_x, corner_y, corner_z) - centre;
                    half_u = half_u.max(offset.dot(u).abs());
                    half_v = half_v.max(offset.dot(v).abs());
                    max_proj = max_proj.max(offset.dot(direction));
                }
            }
        }
        let half_u = half_u * 1.02 + 1.0;
        let half_v = half_v * 1.02 + 1.0;
        let origin = centre + direction * (max_proj + 1.0);
        let edge_u = u * half_u;
        let edge_v = v * half_v;
        key_origin = [origin.x as f32, origin.y as f32, origin.z as f32, 0.0];
        key_u = [edge_u.x as f32, edge_u.y as f32, edge_u.z as f32, 0.0];
        key_v = [edge_v.x as f32, edge_v.y as f32, edge_v.z as f32, 0.0];
        key_area = 4.0 * half_u * half_v;
        let key_exposure = lighting.key_lobes.sanitised().exposure_scale();
        let flux = [
            f64::from(lighting.key_color[0]) * key_exposure * key_area,
            f64::from(lighting.key_color[1]) * key_exposure * key_area,
            f64::from(lighting.key_color[2]) * key_exposure * key_area,
        ];
        for (sum, value) in total.iter_mut().zip(flux) {
            *sum += value;
        }
        key_weight += luminance(flux);
    }
    // Emitting faces: their total flux was measured over the frame's faces when the tree was packed.
    let emitter_weight = luminance(emissive_flux);
    for (sum, value) in total.iter_mut().zip(emissive_flux) {
        *sum += value;
    }
    // The HDR environment map: its integral over the sphere, times the area of the emission sphere
    // that encloses the frame bounds, is the flux photons carry into the scene (Y33). A map with
    // non-finite or negative radiance is refused by name, the same rule the shared table applies.
    let centre = (min + max) * 0.5;
    let radius = extent.length() * 0.5 * 1.05 + 1.0;
    let mut environment_weight = 0.0f64;
    if let Some(map) = environment_map {
        let image = map.image();
        let width = image.width();
        let height = image.height();
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) != image.texels().len() as u64 {
            return Err(refuse("the HDRI environment map's texel count does not match its size"));
        }
        let intensity = f64::from(map.intensity());
        if !intensity.is_finite() || intensity < 0.0 {
            return Err(refuse("the HDRI environment map's intensity is not finite"));
        }
        let solid = 2.0 * std::f64::consts::PI * std::f64::consts::PI / (f64::from(width) * f64::from(height));
        let mut integral = [0.0f64; 3];
        for (index, texel) in image.texels().iter().enumerate() {
            if texel.iter().any(|channel| !channel.is_finite() || *channel < 0.0) {
                return Err(refuse("an HDRI environment texel is not a finite non-negative radiance"));
            }
            let row = (index / width as usize) as f64 + 0.5;
            let theta = row / f64::from(height) * std::f64::consts::PI;
            let solid_angle = solid * theta.sin();
            for (sum, value) in integral.iter_mut().zip(texel) {
                *sum += f64::from(*value) * solid_angle;
            }
        }
        // A distant environment is emitted from a square beam of side 2R perpendicular to each
        // sampled direction, so every beam covers the frame bounds without converging at the centre.
        let beam = 4.0 * radius * radius * intensity;
        let flux = [integral[0] * beam, integral[1] * beam, integral[2] * beam];
        for (sum, value) in total.iter_mut().zip(flux) {
            *sum += value;
        }
        environment_weight += luminance(flux);
    }
    let weight_total = point_weight + area_weight + key_weight + emitter_weight + environment_weight;
    if !weight_total.is_finite() || weight_total <= 0.0 {
        return Ok(PhotonSetup::default());
    }
    let scale_of = |channel: f64| -> f32 {
        if channel > 0.0 && channel.is_finite() { (67_108_864.0 / channel) as f32 } else { 0.0 }
    };
    Ok(PhotonSetup {
        grid: [min.x as f32, min.y as f32, min.z as f32, h as f32],
        cells: [dx, dy, dz, 1],
        scale: [scale_of(total[0]), scale_of(total[1]), scale_of(total[2]), (1.0 / (h * h)) as f32],
        weights: [
            (point_weight / weight_total) as f32,
            (area_weight / weight_total) as f32,
            (key_weight / weight_total) as f32,
            key_area as f32,
        ],
        classes: [(emitter_weight / weight_total) as f32, (environment_weight / weight_total) as f32, 0.0, 0.0],
        bounds: [centre.x as f32, centre.y as f32, centre.z as f32, radius as f32],
        hash: [buckets, 0, 0, total_words],
        key_origin,
        key_u,
        key_v,
        count,
        total_cells,
        total_words,
    })
}

#[cfg(test)]
pub(crate) fn uniform(
    camera: Camera,
    lighting: &Lighting,
    request: Request,
    counts: (u32, u32),
    strip: (u32, u32),
    sample: u32,
) -> Result<Uniform, FinalError> {
    let (_, tables) = scene_tables(lighting, None)?;
    let quality = Quality { tables, ..Quality::default() };
    uniform_quality(camera, lighting, request, counts, strip, sample, quality)
}

/// The same uniform with the path's bounce limit and sample clamp carried in the frame's spare
/// channels (`frame.z` and `frame.w`).
pub(crate) fn uniform_quality(
    camera: Camera,
    lighting: &Lighting,
    request: Request,
    counts: (u32, u32),
    strip: (u32, u32),
    sample: u32,
    quality: Quality,
) -> Result<Uniform, FinalError> {
    let finite = |vector: DVec3| vector.is_finite();
    let (eye, right, up, forward) = (camera.eye(), camera.right(), camera.up(), camera.forward());
    if !finite(eye) || !finite(right) || !finite(up) || !finite(forward) {
        return Err(refuse("the camera's basis is not finite"));
    }
    let full_width = request.frame_width();
    let full_height = request.frame_height();
    let Some(aspect) = crate::view::aspect(full_width, full_height) else {
        return Err(FinalError::ImageSize { width: full_width, height: full_height });
    };
    let window = request.window();
    let (orthographic, half_height) = match camera.projection() {
        Projection::Perspective { fov_y } => {
            if !fov_y.is_finite() || fov_y <= 0.0 {
                return Err(refuse("the camera's field of view is not a number"));
            }
            (0.0, (fov_y * 0.5).tan())
        }
        Projection::Orthographic { height } => {
            if !height.is_finite() || height <= 0.0 {
                return Err(refuse("the camera's orthographic height is not a number"));
            }
            (1.0, height * 0.5)
        }
    };
    // The key light is the viewport's sun: its colour is the irradiance a surface facing it receives.
    // A black key light is no light at all, so it does not count towards the light a sample picks.
    let key_lit = lighting.key_color.iter().all(|channel| channel.is_finite())
        && lighting.key_color.iter().any(|channel| *channel > 0.0)
        && lighting.key_direction.is_finite();
    if !key_lit && lighting.key_color.iter().any(|channel| !channel.is_finite()) {
        return Err(refuse("the key light's colour is not finite"));
    }
    if !lighting.key_direction.is_finite() || lighting.key_direction.length() <= 0.0 {
        return Err(refuse("the key light's direction is not a unit vector"));
    }
    if !lighting.key_angle.is_finite() || lighting.key_angle < 0.0 || lighting.key_angle > std::f64::consts::PI {
        return Err(refuse("the key light's angle is not a finite angle"));
    }
    let (face_count, node_count) = counts;
    let point_count = quality.tables.light_counts[0];
    let area_count = quality.tables.light_counts[1];
    let light_count = point_count;
    let direction = lighting.key_direction;
    let key_lobes = lighting.key_lobes.sanitised();
    let key_exposure = key_lobes.exposure_scale() as f32;
    let key_color = lighting.key_color.map(|channel| channel * key_exposure);
    let pack_mix = |channels: &[u32]| {
        let mut rows = [[0u32; 4]; MIX_ROWS];
        for (index, channel) in channels.iter().enumerate() {
            if let Some(slot) = rows.get_mut(index / 4).and_then(|row| row.get_mut(index % 4)) {
                *slot = *channel;
            }
        }
        rows
    };
    let point_mix = pack_mix(&quality.mix.point);
    let area_mix = pack_mix(&quality.mix.area);
    let sun_mix = pack_mix(&quality.mix.sun);
    let environment = lighting.environment.map(|channel| if channel.is_finite() { channel.max(0.0) } else { 0.0 });
    let (sky_zenith, sky_sun, sky_sun_irradiance) = match &lighting.sky {
        Some(sky) => {
            sky.validate().map_err(|error| refuse(&format!("the physical sky is refused: {error}")))?;
            let luminance = sky.zenith_luminance() * sky.intensity;
            let color = sky.zenith_color();
            let direction = sky.sun_direction();
            let irradiance = sky.sun_irradiance();
            (
                [color[0] * luminance, color[1] * luminance, color[2] * luminance, 1.0],
                [direction.x as f32, direction.y as f32, direction.z as f32, 0.0],
                [irradiance[0], irradiance[1], irradiance[2], 0.0],
            )
        }
        None => ([0.0; 4], [0.0; 4], [0.0; 4]),
    };
    let volume_words = quality.volume.uniform();
    Ok(Uniform {
        eye: [eye.x as f32, eye.y as f32, eye.z as f32, orthographic],
        right: [right.x as f32, right.y as f32, right.z as f32, 0.0],
        up: [up.x as f32, up.y as f32, up.z as f32, 0.0],
        forward: [forward.x as f32, forward.y as f32, forward.z as f32, 0.0],
        view: [half_height as f32, aspect as f32, request.width() as f32, request.height() as f32],
        counts: [face_count, node_count, sample, light_count],
        strip: [strip.0, strip.1, u32::from(quality.retire), u32::from(quality.instanced)],
        tile: if quality.tile[2] > 0 && quality.tile[3] > 0 { quality.tile } else { [0, 0, request.width(), strip.1] },
        denoise: [
            quality.min_samples.max(1) as f32,
            crate::denoise::TARGET_RELATIVE_ERROR,
            crate::denoise::LIGHT_FLOOR,
            crate::denoise::RETIRE_ERROR_BAR,
        ],
        key: [
            if key_lit { key_color[0] } else { 0.0 },
            if key_lit { key_color[1] } else { 0.0 },
            if key_lit { key_color[2] } else { 0.0 },
            if key_lit { 1.0 } else { 0.0 },
        ],
        key_direction: [direction.x as f32, direction.y as f32, direction.z as f32, lighting.key_angle as f32],
        light_tables: quality.tables.light_tables,
        sun_table: quality.tables.sun_table,
        area_count: [area_count, quality.instance_base, quality.instance_count, 0],
        key_factors: [key_lobes.diffuse_factor, key_lobes.specular_factor, key_lobes.volume_factor, 0.0],
        key_flags: [u32::from(key_lobes.cast_shadow), 0, 0, 0],
        point_mix,
        area_mix,
        sun_mix,
        environment: [environment[0], environment[1], environment[2], 0.0],
        // A lens is a perspective camera's: an orthographic view has no eye to put a disc at, and the
        // shader reads the flag rather than asking twice (`crate::view::camera_ray_through`).
        lens: [
            camera.aperture() as f32,
            camera.focus() as f32,
            if camera.is_pinhole() || matches!(camera.projection(), Projection::Orthographic { .. }) {
                0.0
            } else {
                1.0
            },
            0.0,
        ],
        window: [window.x as f32, window.y as f32, window.width as f32, window.height as f32],
        frame: [
            full_width as f32,
            full_height as f32,
            quality.bounces.clamp(crate::MIN_BOUNCES, crate::MAX_BOUNCES) as f32,
            if quality.sample_clamp.is_finite() && quality.sample_clamp > 0.0 {
                quality.sample_clamp.min(crate::MAX_SAMPLE_CLAMP)
            } else {
                crate::MAX_SAMPLE_CLAMP
            },
        ],
        portal_mask: [quality.tables.portal_mask, 0, 0, 0],
        decor_base: quality.decor_base,
        photon_grid: quality.photons.grid,
        photon_cells: quality.photons.cells,
        photon_scale: quality.photons.scale,
        photon_weights: quality.photons.weights,
        photon_key_origin: quality.photons.key_origin,
        photon_key_u: quality.photons.key_u,
        photon_key_v: quality.photons.key_v,
        photon_control: [quality.photons.count, 0, 0, 0],
        photon_classes: quality.photons.classes,
        photon_bounds: quality.photons.bounds,
        photon_hash: quality.photons.hash,
        environment_map: quality.tables.environment_map,
        environment_map_info: quality.tables.environment_map_info,
        environment_alias: quality.tables.environment_alias,
        sky_zenith,
        sky_sun,
        sky_sun_irradiance,
        mix: [quality.mix.channels, quality.mix.key, 0, 0],
        reservoir: [
            quality.reservoir_base,
            if quality.reservoir.active { 1 } else { 0 },
            if quality.reservoir.active { quality.reservoir.lights } else { 0 },
            if quality.reservoir.active { crate::RESERVOIR_SLOTS } else { 0 },
        ],
        reservoir_share: quality.reservoir.share,
        spectral: [if quality.spectral { 1 } else { 0 }, 0, 0, 0],
        volume: volume_words.0,
        volume_color: volume_words.1,
        volume_shape: volume_words.2,
        scene_flags: [u32::from(quality.has_transmissive), 0, 0, 0],
        rt: quality.rt,
        budget: [
            quality.diffuse_bounces.clamp(crate::MIN_BOUNCES, crate::MAX_BOUNCES) as f32,
            quality.glossy_bounces.clamp(crate::MIN_BOUNCES, crate::MAX_BOUNCES) as f32,
            quality.transmission_bounces.clamp(crate::MIN_BOUNCES, crate::MAX_BOUNCES) as f32,
            if quality.indirect_clamp.is_finite() && quality.indirect_clamp > 0.0 {
                quality.indirect_clamp.min(crate::MAX_SAMPLE_CLAMP)
            } else {
                crate::MAX_SAMPLE_CLAMP
            },
        ],
        emitter_bundle: quality.emitter_bundle,
        light_weights: [
            if quality.emitter_energy.is_finite() { quality.emitter_energy.max(0.0) } else { 0.0 },
            if quality.tables.environment_energy.is_finite() {
                quality.tables.environment_energy.max(0.0)
            } else {
                0.0
            },
            0.0,
            0.0,
        ],
    })
}

/// Sobol's direction numbers, flattened for the device: four dimensions of thirty-two words.
///
/// The shader reads the same words `sampler::direction_numbers` generated, so the sequence on the
/// device is the sequence the tests measured and no constant is retyped.
pub(crate) fn sobol_directions() -> Vec<u32> {
    let table = crate::sampler::direction_numbers();
    let mut words = Vec::with_capacity(table.len() * 32);
    for dimension in table.iter() {
        words.extend_from_slice(dimension);
    }
    words
}

/// The energy table flattened for the device: sixteen rows of sixteen cells, then the sixteen
/// averages, with the tail padded to a whole `vec4`.
pub(crate) fn energy_values() -> Vec<f32> {
    let table = bsdf::EnergyTable::get();
    let mut values = Vec::with_capacity(ENERGY_VALUES);
    for layer in 0..bsdf::ENERGY_ANISOTROPY_STEPS {
        for row in table.layer_values(layer).iter() {
            values.extend_from_slice(row);
        }
        values.extend_from_slice(table.layer_averages(layer));
    }
    values.resize(ENERGY_VALUES, 0.0);
    values
}

/// The static tables the shader reads: the energy table's words first, then the Sobol direction
/// numbers (Y27 merged them into one binding so the light-mix buffer has a slot).
///
/// The energy values are bit-cast into the same `u32` words; the shader's `ENERGY_BASE` and
/// `SOBOL_BASE` name the two regions.
pub(crate) fn tables() -> Vec<u32> {
    let mut words = Vec::with_capacity(ENERGY_VALUES + DIMENSIONS_WORDS);
    for value in energy_values() {
        words.push(value.to_bits());
    }
    words.extend(sobol_directions());
    words
}

/// How many words the Sobol direction numbers occupy: eight dimensions of thirty-two words.
pub(crate) const DIMENSIONS_WORDS: usize = crate::sampler::DIMENSIONS * 32;

/// How many `f32`s the energy table occupies: four anisotropy layers of sixteen rows, sixteen
/// cells and sixteen averages (`4 × 272 = 1088`, a whole multiple of `vec4`).
pub(crate) const ENERGY_VALUES: usize = bsdf::ENERGY_ANISOTROPY_STEPS * bsdf::ENERGY_LAYER_FLOATS;

/// A refusal the device's input cannot be built from.
fn refuse(reason: &str) -> FinalError {
    FinalError::Device { reason: reason.to_owned() }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::Aabb;
    use scene::{PointLight, SceneFrame};

    use crate::ray::Triangle;
    use crate::soup::Face;

    use super::*;

    fn bvh(faces: Vec<Face>) -> Bvh {
        Bvh::build(faces)
    }

    fn face(v0: DVec3, v1: DVec3, v2: DVec3, colour: [f32; 3]) -> Face {
        Face::matte(Triangle::new(v0, v1, v2), colour)
    }

    fn request() -> Request {
        Request::new(200, 100, 8).expect("a small request")
    }

    #[test]
    fn a_face_reaches_the_device_with_its_vertices_and_its_colour() {
        let tree =
            bvh(vec![face(DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 0.0), [0.25, 0.5, 0.75])]);
        let faces = faces(&tree, &emitters(&tree).expect("emitter slots").slots).expect("a flat face list");
        assert_eq!(faces.len(), 1);
        assert_eq!(faces[0].a, [0.0, 0.0, 0.0, 1.0], "the tile's grain axis rides in the sparse `w`");
        assert_eq!(faces[0].b, [10.0, 0.0, 0.0, 0.0]);
        assert_eq!(faces[0].c, [0.0, 10.0, 0.0, 0.0]);
        assert_eq!(faces[0].optics, [0.0, 1.0, 0.0, 0.0], "a plain finish has the neutral radius and no weights");
        assert_eq!(faces[0].colour, [0.25, 0.5, 0.75, 0.0], "no coat, so the spare channel is zero");
        assert_eq!(faces[0].finish, [1.0, 0.0, 1.5, 0.0], "a face that names no finish is matte paint");
        assert_eq!(
            faces[0].tint,
            [0.0, 0.0, 0.0, scene::Coat::NONE.alpha],
            "a coat that is not there still says its default width"
        );
        assert_eq!(faces[0].uv_b, [0.0, 0.0, scene::Coat::NONE.ior, 0.0], "and its default index");
        assert_eq!(faces[0].flags, [0, 0, 0, 0], "an ordinary face is visible to the camera ray");
    }

    #[test]
    fn the_pixel_guide_carries_geometry_material_roughness_and_visibility() {
        // Y41: the accumulator is eleven vec4 words (176 bytes) and its guide reads back the
        // geometric normal, roughness, material id and averaged shadow visibility beside the three
        // fields Y4 gave it.
        let pixel = GpuPixel {
            albedo: [0.4, 0.5, 0.6, 1234.0],
            normal: [0.0, -1.0, 0.0, 0.3],
            geometric: [0.0, -1.0, 0.0, 0.0],
            material: [42, 0, 0, 0],
            visibility: [3.0, 4.0, 0.0, 0.0],
            ..GpuPixel::default()
        };
        let guide = pixel.guide();
        assert_eq!(guide.albedo, [0.4, 0.5, 0.6]);
        assert_eq!(guide.normal, [0.0, -1.0, 0.0]);
        assert_eq!(guide.geometric_normal, [0.0, -1.0, 0.0]);
        assert_eq!(guide.distance, 1234.0);
        assert_eq!(guide.roughness, 0.3);
        assert_eq!(guide.material_id, 42);
        assert!((guide.visibility - 0.75).abs() < 1.0e-6, "three clear of four: {}", guide.visibility);
        assert_eq!(std::mem::size_of::<GpuPixel>(), 176, "the guide's two new words keep the sixteen-byte alignment");
    }

    #[test]
    fn a_hidden_from_camera_face_reaches_the_shader_with_its_flag() {
        // U211: the shader declines a shell face on the camera's rays alone, so the one extra word
        // carries the flag and nothing else.
        let mut hidden = face(DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 0.0), [0.5; 3]);
        hidden.hidden_from_camera = true;
        let tree = bvh(vec![hidden]);
        let flat = faces(&tree, &emitters(&tree).expect("emitter slots").slots).expect("a flat face list");
        assert_eq!(flat[0].flags, [1, 0, 0, 0], "the flag rides in the first word");
    }

    #[test]
    fn a_coated_face_carries_the_layer_in_the_channels_it_had_spare() {
        // ADR 0243 spends no byte and no extra sector on the coat: the three numbers a layer is made
        // of ride where the face had nothing to say, and the struct is the size it always was.
        let coat = scene::Coat::glossed(1.0, 90.0, 1.5);
        let surface = scene::Surface { coat, ..scene::Surface::MATTE };
        let mut coated = face(DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 0.0), [0.25, 0.5, 0.75]);
        coated.surface = surface;
        let tree = bvh(vec![coated]);
        let faces = faces(&tree, &emitters(&tree).expect("emitter slots").slots).expect("a flat face list");
        assert_eq!(faces[0].colour[3], 1.0, "the coat's weight in the colour's spare channel");
        assert_eq!(faces[0].tint[3], coat.alpha, "its GGX width in the tint's");
        assert_eq!(faces[0].uv_b[2], coat.ior, "and its index in the third corner's");
        assert!((coat.alpha - 0.01).abs() < 1.0e-6, "90 % gloss is a hundredth of a width: {}", coat.alpha);
        // The face carries its normals, the coat, the emission, the sheen, the both tints, the
        // emission controls and the relief coordinate.
        assert_eq!(std::mem::size_of::<GpuFace>(), 352, "the face layout carries the camera-hidden flag (U211)");
        // No coat at all is a zero in the two weights, so the shader reads a surface it always had.
        assert_eq!(surface.coat.weight, 1.0);
        assert_eq!(scene::Coat::NONE.alpha, 1.0);
    }

    #[test]
    fn a_roughness_noise_rides_in_the_spare_channels_and_keeps_the_face_layout() {
        // The shader needs the pattern code, its strength and its cell size. They ride in the two
        // spare words of the decor slot and the spare channel of each tint, so the face stays 256
        // bytes and the shader can evaluate the variation per hit (ADR 0305).
        let noise = scene::RoughnessNoise { pattern: scene::RoughnessPattern::Grain, strength: 0.3, scale_mm: 7.0 };
        let surface = scene::Surface { roughness_noise: Some(noise), ..scene::Surface::MATTE };
        let mut faced = face(DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 0.0), [0.25, 0.5, 0.75]);
        faced.surface = surface;
        let tree = bvh(vec![faced]);
        let flat = faces(&tree, &emitters(&tree).expect("slots").slots).expect("a flat face list");
        assert_eq!(flat[0].decor[2], 3, "grain is the third pattern the shader knows");
        assert_eq!(flat[0].coat_tint[3], 0.3, "the strength in the tint's spare channel");
        assert_eq!(flat[0].sheen_tint[3], 7.0, "the cell size in the sheen tint's");
        assert_eq!(
            std::mem::size_of::<GpuFace>(),
            352,
            "the face layout keeps its one-field growth with the relief coordinate"
        );
        let plain_tree = bvh(vec![face(DVec3::ZERO, DVec3::X, DVec3::Y, [0.5; 3])]);
        let plain = faces(&plain_tree, &emitters(&plain_tree).expect("slots").slots).expect("plain face");
        assert_eq!(plain[0].decor[2], 0, "no noise is code zero and zero strength");
        assert_eq!(plain[0].coat_tint[3], 0.0);
    }

    #[test]
    fn an_emitting_face_is_in_the_alias_table_and_a_dark_one_is_not() {
        let mut emitter = face(DVec3::ZERO, DVec3::X, DVec3::Y, [0.0; 3]);
        emitter.surface.emission = [1.0, 0.5, 0.25];
        emitter.surface.emission_strength = 2.0;
        let tree = bvh(vec![
            face(DVec3::new(0.0, 0.0, 10.0), DVec3::new(10.0, 0.0, 10.0), DVec3::new(0.0, 10.0, 10.0), [0.5; 3]),
            emitter,
        ]);
        let table = emitters(&tree).expect("the table builds");
        assert_eq!(table.table[0][0], 1, "one emitting face of two");
        assert_eq!(table.slots, vec![0, 1], "the second face is the emitter");
        assert_eq!(table.table[1][0], 1, "the slot names the face's index in the tree's order");
        assert_eq!(table.table[1][2], 1, "one emitter aliases to itself");
        assert_eq!(f32::from_bits(table.table[1][3]), 1.0, "and carries the whole share");
    }

    #[test]
    fn an_instanced_emitter_gets_one_alias_slot_per_instance_and_its_template_once() {
        // Y48: the template stores the emitting face once; every instance is one light with its own
        // alias slot and its own emitter base, so the shader resolves its face through the instance.
        let mesh = std::sync::Arc::new(geom::MeshData {
            positions: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
            normals: Vec::new(),
            indices: vec![0, 1, 2],
        });
        let surface = scene::Surface { emission: [1.0, 0.5, 0.25], emission_strength: 2.0, ..scene::Surface::MATTE };
        let id = |value: u64| model::Id::new(value).expect("an id");
        let mut frame = SceneFrame::default();
        frame.push(scene::Drawable::new(id(1), mesh.clone(), geom::DMat4::IDENTITY, [0.0; 4]).with_surface(surface));
        frame.push(
            scene::Drawable::new(id(2), mesh, geom::DMat4::from_translation(DVec3::new(50.0, 0.0, 0.0)), [0.0; 4])
                .with_surface(surface)
                .with_geometry_source(id(1)),
        );
        let soup = crate::soup::faces_of(&frame).expect("the frame flattens");
        let tree = Bvh::from_soup(&soup);
        let emitters = emitters(&tree).expect("the emitter table builds");
        assert_eq!(emitters.table[0][0], 2, "two instances are two emitting lights");
        assert_eq!(emitters.table.len(), 3, "header plus one slot per instance");
        assert_eq!(emitters.table[1][0], emitters.table[2][0], "both slots name the one template face");
        assert_ne!(emitters.table[1][4], emitters.table[2][4], "and each names its own instance");
        assert_eq!(emitters.instance_bases, vec![0, 1], "the second instance's emitter base is one");
        let packed = instances(&tree, &emitters);
        assert_eq!(packed.len(), 2);
        assert_eq!(packed[1].info[1], 1, "the second instance carries its emitter base");
    }

    #[test]
    fn a_leaf_names_a_run_of_faces_and_an_interior_node_names_its_left_child() {
        // Eight quads far enough apart that the build must split them.
        let mut soup = Vec::new();
        for index in 0..8 {
            let x = index as f64 * 100.0;
            let a = DVec3::new(x, 0.0, 0.0);
            let b = DVec3::new(x + 10.0, 0.0, 0.0);
            let c = DVec3::new(x, 10.0, 0.0);
            soup.push(face(a, b, c, [1.0, 1.0, 1.0]));
        }
        let tree = bvh(soup);
        let nodes = nodes(&tree).expect("flat nodes");
        assert_eq!(nodes.len(), tree.node_count());
        assert!(nodes.len() > 1, "eight spread quads split");
        for (index, node) in tree.nodes().iter().enumerate() {
            let flat = nodes[index];
            let bounds: Aabb = node.bounds();
            assert!((flat.min[0] - bounds.min().x as f32).abs() < 1e-3);
            assert!((flat.max[2] - bounds.max().z as f32).abs() < 1e-3);
            if node.is_leaf() {
                assert_eq!(flat.info, [node.first() as u32, node.count() as u32, 0, 0]);
                assert!(node.first() + node.count() <= tree.face_count(), "a leaf stays inside the face list");
            } else {
                assert_eq!(flat.info[1], 0, "an interior node holds no faces");
                assert!(nodes.get(node.first() + 1).is_some(), "an interior node names both children");
            }
        }
        // Every face is named by exactly one leaf: the layout loses nothing and repeats nothing.
        let mut named = vec![0usize; tree.face_count()];
        for node in tree.nodes().iter().filter(|node| node.is_leaf()) {
            for index in node.first()..node.first() + node.count() {
                if let Some(slot) = named.get_mut(index) {
                    *slot += 1;
                }
            }
        }
        assert!(named.iter().all(|count| *count == 1), "{named:?}");
    }

    #[test]
    fn the_uniform_carries_the_view_the_aspect_and_the_lights() {
        let mut frame = SceneFrame::default();
        frame.lighting.points.push(PointLight {
            position: DVec3::new(500.0, 0.0, 300.0),
            color: [1.0, 0.9, 0.8],
            power: 1000.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        frame.lighting.points.push(PointLight {
            position: DVec3::new(0.0, 0.0, 0.0),
            color: [1.0; 3],
            power: 0.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        frame.lighting.points.push(PointLight {
            position: DVec3::new(900.0, 0.0, 0.0),
            color: [1.0; 3],
            power: 5000.0,
            proxy: true,
            radius: 0.0,
            spot: None,
        });
        frame.lighting.points.push(PointLight {
            position: DVec3::new(750.0, 25.0, 300.0),
            color: [0.5, 0.6, 0.7],
            power: 250.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        let camera = Camera::new(DVec3::new(0.0, 0.0, 500.0), 2000.0).expect("a camera");
        let uniform = uniform(camera, &frame.lighting, request(), (3, 5), (0, 100), 7).expect("a uniform");
        assert_eq!(uniform.counts, [3, 5, 7, 2], "a dead lamp and an area proxy are not point lights");
        assert!((uniform.view[0] - (scene::DEFAULT_FOV_Y * 0.5).tan() as f32).abs() < 1e-6);
        assert!((uniform.view[1] - 2.0).abs() < 1e-6, "200 by 100 is two to one");
        assert_eq!(&uniform.view[2..], &[200.0, 100.0]);
        assert_eq!(uniform.eye[3], 0.0, "a perspective view");
        let (data, fields) = scene_tables(&frame.lighting, None).expect("the tables pack");
        let base = fields.light_tables[0] as usize;
        let w = |index: usize, word: usize| f32::from_bits(data[base + index * 32 + word]);
        assert_eq!(fields.light_counts[0], 2, "the dead lamp and the proxy are not uploaded");
        assert_eq!([w(0, 0), w(0, 1), w(0, 2), w(0, 3)], [500.0, 0.0, 300.0, 0.0]);
        assert_eq!([w(0, 4), w(0, 5), w(0, 6), w(0, 7)], [1.0, 0.9, 0.8, 1000.0]);
        assert_eq!(
            [w(1, 4), w(1, 5), w(1, 6), w(1, 7)],
            [0.5, 0.6, 0.7, 250.0],
            "a lit point after a dead light and a proxy is packed into slot one, with no gap"
        );
        assert_eq!(uniform.key_direction[3], 0.0, "the built-in key is a delta sun by default");
        assert_eq!(w(0, 11), 0.0, "a point light carries no cone");
        assert_eq!([w(0, 12), w(0, 13), w(0, 14), w(0, 15)], [0.0; 4], "and no cone parameters");
    }

    #[test]
    fn the_uniform_packs_a_spot_lights_cone_and_refuses_a_hostile_cone() {
        let mut frame = SceneFrame::default();
        frame.lighting.points.push(PointLight {
            position: DVec3::new(100.0, 200.0, 300.0),
            color: [1.0, 0.9, 0.8],
            power: 250.0,
            proxy: false,
            radius: 250.0,
            spot: Some(scene::SpotCone { direction: DVec3::new(0.0, 0.0, -2.0), half_angle: 0.5, blend: 0.25 }),
        });
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let _packed = uniform(camera, &frame.lighting, request(), (0, 0), (0, 10), 0).expect("a uniform");
        let (data, fields) = scene_tables(&frame.lighting, None).expect("the tables pack");
        let base = fields.light_tables[0] as usize;
        let w = |word: usize| f32::from_bits(data[base + word]);
        assert_eq!([w(8), w(9), w(10), w(11)], [0.0, 0.0, -1.0, 1.0], "the direction is normalized and flagged");
        assert_eq!(
            [w(12), w(13), w(14), w(15)],
            [0.5, 0.25, 250.0, 0.0],
            "half angle, blend and radius travel together"
        );

        frame.lighting.points[0].radius = -1.0;
        let error = uniform(camera, &frame.lighting, request(), (0, 0), (0, 10), 0).expect_err("a negative radius");
        assert!(matches!(error, FinalError::Device { .. }), "the refusal names the radius: {error}");
        frame.lighting.points[0].radius = 0.0;
        frame.lighting.points[0].spot = Some(scene::SpotCone { direction: DVec3::ZERO, half_angle: 0.5, blend: 0.0 });
        let error = uniform(camera, &frame.lighting, request(), (0, 0), (0, 10), 0).expect_err("a zero direction");
        assert!(matches!(error, FinalError::Device { .. }), "the refusal names the cone: {error}");
    }

    #[test]
    fn the_uniform_packs_a_finite_sun_angle_and_refuses_a_hostile_one() {
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let mut lighting = scene::Lighting { key_angle: 0.5, ..scene::Lighting::default() };
        let packed = uniform(camera, &lighting, request(), (0, 0), (0, 10), 0).expect("a uniform");
        assert_eq!(packed.key_direction[3], 0.5, "the sun angle rides in the key direction's spare channel");
        for hostile in [-0.1, std::f64::consts::PI + 0.1, f64::NAN, f64::INFINITY] {
            lighting.key_angle = hostile;
            let error =
                uniform(camera, &lighting, request(), (0, 0), (0, 10), 0).expect_err("a hostile sun angle is refused");
            assert!(matches!(error, FinalError::Device { .. }), "{hostile}: {error}");
        }
    }

    #[test]
    fn the_uniform_marks_whether_the_scene_has_a_transmissive_pane() {
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let lighting = scene::Lighting::default();
        let opaque =
            uniform_quality(camera, &lighting, request(), (2, 1), (0, 10), 0, Quality::default()).expect("a uniform");
        assert_eq!(opaque.scene_flags, [0, 0, 0, 0], "no transmissive face lets shadow rays use any-hit");
        let glassy = Quality { has_transmissive: true, ..Quality::default() };
        let pane = uniform_quality(camera, &lighting, request(), (2, 1), (0, 10), 0, glassy).expect("a uniform");
        assert_eq!(pane.scene_flags, [1, 0, 0, 0], "a transmissive pane keeps the pane-aware shadow loop");
    }

    #[test]
    fn a_dead_area_light_is_not_uploaded_and_cannot_block_a_ray() {
        // A light at zero watts is off: it is not a rectangle a path can hit as a black face and not
        // a member of the alias table.
        let mut frame = SceneFrame::default();
        frame.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 500.0, 1000.0),
            half_width: DVec3::new(500.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 0.0, 500.0),
            color: [1.0; 3],
            power: 0.0,
            portal: None,
        });
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let uniform = uniform(camera, &frame.lighting, request(), (0, 0), (0, 100), 0).expect("a uniform");
        assert_eq!(uniform.area_count, [0, 0, 0, 0], "a dead area light is not an emitter to trace");
        assert_eq!(uniform.counts[3], 0, "and its proxy is not a point light");
    }

    #[test]
    fn a_lens_reaches_the_uniform_with_its_radius_and_its_focus() {
        let camera = Camera::new(DVec3::ZERO, 3_000.0).expect("a camera");
        let pinhole =
            uniform(camera, &SceneFrame::default().lighting, request(), (0, 0), (0, 0), 0).expect("a uniform");
        assert_eq!(pinhole.lens, [0.0, 1200.0, 0.0, 0.0], "a pinhole says so, and the shader costs one test");

        let lens = camera.with_lens(45.0, 1_800.0).expect("a lens");
        let packed = uniform(lens, &SceneFrame::default().lighting, request(), (0, 0), (0, 0), 0).expect("a uniform");
        assert_eq!(packed.lens, [45.0, 1_800.0, 1.0, 0.0]);

        // An orthographic view carries the numbers but not the switch: it has no lens to draw from.
        let flat = lens.with_projection(Projection::Orthographic { height: 1_000.0 });
        let packed = uniform(flat, &SceneFrame::default().lighting, request(), (0, 0), (0, 0), 0).expect("a uniform");
        assert_eq!(packed.lens[2], 0.0);
    }

    #[test]
    fn a_rectangular_light_reaches_the_uniform_as_a_face_and_a_share() {
        let mut frame = SceneFrame::default();
        frame.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 1_000.0),
            half_width: DVec3::new(600.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 700.0, 0.0),
            color: [1.0, 0.5, 0.25],
            power: 40.0,
            portal: None,
        });
        frame.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(2_000.0, 0.0, 1_000.0),
            half_width: DVec3::new(100.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 100.0, 0.0),
            color: [1.0; 3],
            power: 40.0,
            portal: None,
        });
        let camera = Camera::new(DVec3::new(0.0, 0.0, 500.0), 2_000.0).expect("a camera");
        let packed = uniform(camera, &frame.lighting, request(), (3, 5), (0, 100), 0).expect("a uniform");
        assert_eq!(packed.area_count[0], 2);
        let (data, fields) = scene_tables(&frame.lighting, None).expect("the tables pack");
        let base = fields.light_tables[2] as usize;
        let alias = fields.light_tables[3] as usize;
        let w = |index: usize, word: usize| f32::from_bits(data[base + index * 32 + word]);
        assert_eq!([w(0, 0), w(0, 1), w(0, 2), w(0, 3)], [0.0, 0.0, 1_000.0, 0.0]);
        assert_eq!([w(0, 4), w(0, 5), w(0, 6), w(0, 7)], [600.0, 0.0, 0.0, 0.0]);
        assert_eq!([w(0, 8), w(0, 9), w(0, 10), w(0, 11)], [0.0, 700.0, 0.0, 0.0]);
        // The radiance is the watts over the area and the hemisphere, and the area travels with it so
        // the shader's pdf needs no second conversion.
        let radiance = 40.0 / (std::f32::consts::PI * 1.68);
        assert!((w(0, 12) - radiance).abs() < 1.0e-3, "radiance {}", w(0, 12));
        assert_eq!(w(0, 13), w(0, 12) * 0.5);
        assert!((w(0, 15) - 1.68e6).abs() < 1.0, "the area is square millimetres");
        // Two equal-wattage faces are drawn equally often.
        let share = |index: usize| f32::from_bits(data[alias + index * 4 + 2]);
        assert!((share(0) - 0.5).abs() < 1.0e-6);
        assert!((share(1) - 0.5).abs() < 1.0e-6);

        // A face with no extent is not uploaded at all: a radiance over no area has no pdf.
        frame.lighting.areas[1].half_width = DVec3::ZERO;
        let skipped = uniform(camera, &frame.lighting, request(), (3, 5), (0, 100), 0).expect("a uniform");
        assert_eq!(skipped.area_count[0], 1, "a degenerate face is skipped");
        let (skipped_data, skipped_fields) = scene_tables(&frame.lighting, None).expect("the tables pack");
        let skipped_share = f32::from_bits(skipped_data[skipped_fields.light_tables[3] as usize + 2]);
        assert_eq!(skipped_share, 1.0, "the one face left takes every draw");

        // A hostile number stops the render instead of poisoning it.
        frame.lighting.areas[0].origin = DVec3::new(f64::NAN, 0.0, 0.0);
        assert!(uniform(camera, &frame.lighting, request(), (3, 5), (0, 100), 0).is_err());
    }

    #[test]
    fn a_portal_reaches_the_uniform_only_when_the_light_has_a_positive_one() {
        let mut frame = SceneFrame::default();
        frame.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 500.0),
            half_width: DVec3::new(600.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 600.0, 0.0),
            color: [1.0; 3],
            power: 40.0,
            portal: None,
        });
        let camera = Camera::new(DVec3::ZERO, 2_000.0).expect("a camera");
        let without = uniform(camera, &frame.lighting, request(), (0, 0), (0, 100), 0).expect("a uniform");
        assert_eq!(without.portal_mask, [0, 0, 0, 0], "a scene with no portal carries no portal bit");

        // A zero-area portal is not a portal: the uniform and the shared data are the same as with none.
        let (without_data, without_fields) = scene_tables(&frame.lighting, None).expect("the tables pack");
        assert_eq!(without_fields.portal_mask, 0, "a scene with no portal packs no portal mesh");
        let mut degenerate = frame.clone();
        degenerate.lighting.areas[0].portal = Some(scene::Portal::rectangle(DVec3::ZERO, DVec3::ZERO, DVec3::ZERO));
        let dropped = uniform(camera, &degenerate.lighting, request(), (0, 0), (0, 100), 0).expect("a uniform");
        assert_eq!(dropped, without, "an empty portal leaves the uniform byte for byte unchanged");
        let (dropped_data, dropped_fields) = scene_tables(&degenerate.lighting, None).expect("the tables pack");
        assert_eq!(dropped_data, without_data, "an empty portal appends no triangle words");
        assert_eq!(dropped_fields.portal_mask, 0);

        frame.lighting.areas[0].portal = Some(scene::Portal::rectangle(
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(200.0, 0.0, 0.0),
            DVec3::new(0.0, 250.0, 0.0),
        ));
        let packed = uniform(camera, &frame.lighting, request(), (0, 0), (0, 100), 0).expect("a uniform");
        assert_eq!(packed.portal_mask, [1, 0, 0, 0]);
        let (data, fields) = scene_tables(&frame.lighting, None).expect("the tables pack");
        let area_base = fields.light_tables[2] as usize;
        let base = data[area_base + 25] as usize;
        let count = data[area_base + 26];
        let area_bits = data[area_base + 27];
        assert_eq!(count, 2, "the fallback rectangle packs two triangles");
        assert!((f32::from_bits(area_bits) - 200_000.0).abs() < 1.0, "the portal area is the rectangle's");
        assert_eq!(fields.portal_mask, 1);
        assert!(data.len() >= base + 2 * 10, "two triangles of ten words each");
        let last = f32::from_bits(data[base + 19]);
        assert!((last - 200_000.0).abs() < 1.0, "the cumulative table ends at the total area: {last}");
        // The first triangle's first vertex is one corner of the rectangle and its area is half.
        let x = f32::from_bits(data[base]);
        let y = f32::from_bits(data[base + 1]);
        assert!((x.abs() - 200.0).abs() < 1.0e-3 && (y.abs() - 250.0).abs() < 1.0e-3, "a corner of the rectangle");

        // A triangulated mesh packs its own triangle list and cumulative areas.
        let triangles = [
            scene::PortalTriangle::new(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(100.0, 0.0, 0.0),
                DVec3::new(100.0, 100.0, 0.0),
            ),
            scene::PortalTriangle::new(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(0.0, 50.0, 0.0),
                DVec3::new(0.0, 0.0, 100.0),
            ),
        ];
        frame.lighting.areas[0].portal = Some(
            scene::Portal::with_triangles(DVec3::new(50.0, 25.0, 0.0), DVec3::X, DVec3::Y, &triangles)
                .expect("two triangles"),
        );
        let (mesh_data, mesh_fields) = scene_tables(&frame.lighting, None).expect("the tables pack");
        let mesh_area_base = mesh_fields.light_tables[2] as usize;
        let mesh_base = mesh_data[mesh_area_base + 25] as usize;
        assert_eq!(mesh_data[mesh_area_base + 26], 2);
        assert!(mesh_data.len() >= mesh_base + 20);
        assert!((f32::from_bits(mesh_data[mesh_base + 9]) - 5_000.0).abs() < 1.0, "first cumulative area");
        assert!((f32::from_bits(mesh_data[mesh_base + 19]) - 7_500.0).abs() < 1.0, "second cumulative area");

        frame.lighting.areas[0].portal = Some(scene::Portal::rectangle(
            DVec3::new(f64::NAN, 0.0, 0.0),
            DVec3::new(200.0, 0.0, 0.0),
            DVec3::new(0.0, 250.0, 0.0),
        ));
        assert!(uniform(camera, &frame.lighting, request(), (0, 0), (0, 100), 0).is_err(), "a NaN portal is refused");
    }

    #[test]
    fn an_orthographic_view_says_so_and_a_black_key_light_is_no_light() {
        let mut camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        camera.set_orthographic();
        let mut frame = SceneFrame::default();
        frame.lighting.key_color = [0.0; 3];
        let uniform = uniform(camera, &frame.lighting, request(), (1, 1), (0, 100), 0).expect("a uniform");
        assert_eq!(uniform.eye[3], 1.0, "an orthographic view");
        assert_eq!(uniform.counts[3], 0, "a black key light lights nothing");
        assert_eq!(uniform.key, [0.0; 4]);
    }

    #[test]
    fn the_frame_quality_channels_carry_the_bounce_limit_and_sample_clamp() {
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let request = request();
        let packed = uniform_quality(
            camera,
            &SceneFrame::default().lighting,
            request,
            (0, 0),
            (0, 100),
            0,
            Quality {
                bounces: 7,
                diffuse_bounces: 3,
                glossy_bounces: 4,
                transmission_bounces: 5,
                sample_clamp: 12.5,
                indirect_clamp: 9.5,
                ..Quality::default()
            },
        )
        .expect("a uniform");
        assert_eq!(packed.frame[2], 7.0);
        assert_eq!(packed.frame[3], 12.5);
        assert_eq!(packed.budget, [3.0, 4.0, 5.0, 9.5]);
        let default =
            uniform(camera, &SceneFrame::default().lighting, request, (0, 0), (0, 100), 0).expect("a uniform");
        assert_eq!(default.frame[2], crate::DEFAULT_BOUNCES as f32);
        assert_eq!(default.frame[3], crate::MAX_SAMPLE_CLAMP);
        assert_eq!(default.budget, [6.0, 8.0, 12.0, 10.0]);
        let hostile = uniform_quality(
            camera,
            &SceneFrame::default().lighting,
            request,
            (0, 0),
            (0, 100),
            0,
            Quality {
                bounces: 0,
                diffuse_bounces: 0,
                glossy_bounces: 0,
                transmission_bounces: 0,
                sample_clamp: f32::NAN,
                indirect_clamp: f32::NAN,
                ..Quality::default()
            },
        )
        .expect("a uniform");
        assert_eq!(hostile.frame[2], crate::MIN_BOUNCES as f32, "bounces are clamped to one");
        assert_eq!(hostile.frame[3], crate::MAX_SAMPLE_CLAMP, "an unusable clamp is the tracer's own");
        assert_eq!(hostile.budget, [1.0, 1.0, 1.0, crate::MAX_SAMPLE_CLAMP], "hostile budget fields fall back safely");
    }

    #[test]
    fn a_frame_with_no_geometry_at_all_still_builds_a_uniform() {
        let empty = SceneFrame::default();
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let uniform = uniform(camera, &empty.lighting, request(), (0, 0), (0, 100), 0).expect("a uniform");
        assert_eq!(uniform.counts[0], 0);
        assert_eq!(uniform.counts[1], 0);
        let empty = Bvh::default();
        assert!(faces(&empty, &emitters(&empty).expect("slots").slots).expect("no faces").is_empty());
        assert!(nodes(&Bvh::default()).expect("no nodes").is_empty());
        // A default frame has a key light and no point light, so the table a sample draws from is
        // empty and every light it traces is the sun.
        assert_eq!(uniform.counts[3], 0);
        assert_eq!(uniform.key[3], 1.0, "the key light is still there");
    }

    #[test]
    fn a_hostile_camera_or_light_is_a_sentence_not_a_uniform_of_nan() {
        let mut camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let mut frame = SceneFrame::default();
        let request = request();
        frame.lighting.points.push(PointLight {
            position: DVec3::NAN,
            color: [1.0; 3],
            power: 10.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        assert!(uniform(camera, &frame.lighting, request, (0, 0), (0, 100), 0).is_err(), "a NaN light is refused");
        frame.lighting.points.clear();
        frame.lighting.key_color = [f32::NAN, 1.0, 1.0];
        assert!(uniform(camera, &frame.lighting, request, (0, 0), (0, 100), 0).is_err(), "a NaN key colour is refused");
        frame.lighting.key_color = [1.0; 3];
        frame.lighting.key_direction = DVec3::ZERO;
        assert!(
            uniform(camera, &frame.lighting, request, (0, 0), (0, 100), 0).is_err(),
            "a sun with no direction is refused"
        );
        frame.lighting.key_direction = DVec3::Z;
        // The scene's own camera refuses a non-finite basis, so a broken view cannot reach the shader
        // through it; the guard here stays for a future caller that builds a uniform from raw numbers.
        camera.roll_to(f64::NAN);
        assert!(camera.right().is_finite() && camera.forward().is_finite(), "the camera keeps a usable basis");
    }
    #[test]
    fn a_normal_map_coordinate_rides_in_the_spare_channels_of_the_face() {
        let mut faced = face(DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 0.0), [0.5; 3]);
        faced.normal_uv = [[0.1, 0.2], [0.3, 0.4], [0.5, 0.6]];
        let tree = bvh(vec![faced]);
        let flat = faces(&tree, &emitters(&tree).expect("slots").slots).expect("a flat face list");
        assert_eq!(std::mem::size_of::<GpuFace>(), 352, "the face stays its two words a channel long");
        assert_eq!(flat[0].normal_a[3], 0.1, "first corner U in the normal's spare channel");
        assert_eq!(flat[0].normal_b[3], 0.3);
        assert_eq!(flat[0].normal_c[3], 0.5);
        assert_eq!(f32::from_bits(flat[0].emitter[2]), 0.2, "first corner V in the emitter's spare word");
        assert_eq!(f32::from_bits(flat[0].emitter[3]), 0.4);
        assert_eq!(flat[0].emboss_uv_b[2], 0.6, "third corner V beside the emboss coordinate");
    }
    #[test]
    fn the_photon_grid_spans_the_bounds_and_keeps_its_memory_capped() {
        let bounds = Some((DVec3::new(0.0, 0.0, 0.0), DVec3::new(1400.0, 1400.0, 500.0)));
        let lighting = scene::Lighting::default();
        let setup = photon_setup(bounds, &lighting, None, [0.0; 3], crate::DEFAULT_PHOTON_COUNT, 16).expect("a setup");
        assert_eq!(setup.cells, [16, 16, 6, 1], "the longest side takes the resolution and z follows");
        assert_eq!(setup.total_cells, 16 * 16 * 6);
        assert_eq!(setup.count, crate::DEFAULT_PHOTON_COUNT);
        assert_eq!(setup.hash[0], photon_buckets(setup.total_cells).expect("buckets"));
        assert_eq!(setup.total_words, setup.hash[0] * PHOTON_ENTRY_WORDS as u32);
        assert_eq!(setup.hash[3], setup.total_words);
        assert!(u64::from(setup.total_words) * 4 <= crate::MAX_PHOTON_BYTES);
        assert_eq!(setup.grid[0..3], [0.0, 0.0, 0.0], "the grid starts at the frame's minimum corner");
        assert!((setup.grid[3] - 87.5).abs() < 1.0e-4, "one cell is {}", setup.grid[3]);
        assert!((setup.scale[3] - 1.0 / (87.5f32 * 87.5)).abs() < 1.0e-9, "the inverse cell area");
        for resolution in [crate::MIN_PHOTON_RESOLUTION, 17, crate::MAX_PHOTON_RESOLUTION] {
            let packed =
                photon_setup(bounds, &lighting, None, [0.0; 3], crate::MIN_PHOTON_COUNT, resolution).expect("a setup");
            let cells = packed.cells[0] * packed.cells[1] * packed.cells[2];
            assert!(cells <= resolution * resolution * resolution, "{resolution}: {cells} cells");
            assert!(cells <= crate::MAX_PHOTON_RESOLUTION.pow(3), "the grid stays inside the resolution cap");
            assert!(
                u64::from(packed.total_words) * 4 <= crate::MAX_PHOTON_BYTES,
                "and the hash table stays inside the memory cap"
            );
        }
        // A frame that is all x extent uses every cell on x and one on the other axes; a degenerate
        // extent still gives a positive cell size and one cell rather than dividing by zero.
        let flat = photon_setup(Some((DVec3::ZERO, DVec3::new(100.0, 0.0, 0.0))), &lighting, None, [0.0; 3], 1024, 16)
            .expect("a flat frame");
        assert_eq!(flat.cells, [16, 1, 1, 1]);
        assert!(flat.grid[3] > 0.0);
        let point =
            photon_setup(Some((DVec3::ZERO, DVec3::ZERO)), &lighting, None, [0.0; 3], 1024, 16).expect("no extent");
        assert_eq!(point.cells[3], 0, "a frame with no extent is not a grid");
    }

    #[test]
    fn the_photon_scale_and_emitter_shares_come_from_the_lights() {
        let bounds = Some((DVec3::ZERO, DVec3::new(1000.0, 1000.0, 500.0)));
        let mut lighting = scene::Lighting { key_color: [0.0; 3], ..scene::Lighting::default() };
        lighting.points.clear();
        lighting.areas.clear();
        lighting.points.push(PointLight {
            position: DVec3::new(0.0, 0.0, 250.0),
            color: [1.0, 0.5, 0.25],
            power: 120.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 300.0),
            half_width: DVec3::new(100.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 100.0, 0.0),
            color: [1.0; 3],
            power: 60.0,
            portal: None,
        });
        let setup = photon_setup(bounds, &lighting, None, [0.0; 3], 131_072, 16).expect("a setup");
        assert_eq!(setup.cells[3], 1);
        assert!((setup.weights[0] + setup.weights[1] + setup.weights[2] - 1.0).abs() < 1.0e-6);
        assert!(setup.weights[0] > 0.0 && setup.weights[1] > 0.0 && setup.weights[2] == 0.0);
        // The fixed point sums to 2^26 over every photon of the class, so scale = 2^26 / total flux.
        let point_flux = 120.0f64 * f64::from(scene::LIGHT_EXPOSURE) * 1.0e6;
        let area_flux = 60.0f64 * f64::from(scene::LIGHT_EXPOSURE) * 1.0e6;
        let total_r = point_flux + area_flux;
        assert!(
            (f64::from(setup.scale[0]) * total_r - 67_108_864.0).abs() / 67_108_864.0 < 1.0e-5,
            "the scale fits 2^26 over the total flux"
        );
        assert!(
            (f64::from(setup.scale[1]) * (0.5 * point_flux + area_flux) - 67_108_864.0).abs() / 67_108_864.0 < 1.0e-5
        );

        // A key light only: the share is one and the emission plane covers every corner of the frame.
        let mut keyed = scene::Lighting {
            key_color: [2.0, 2.0, 2.0],
            key_direction: DVec3::new(0.3, -0.4, 0.8).try_normalize().expect("a unit direction"),
            ..scene::Lighting::default()
        };
        keyed.points.clear();
        keyed.areas.clear();
        let key = photon_setup(bounds, &keyed, None, [0.0; 3], 2048, 16).expect("a key setup");
        assert_eq!(key.weights[2], 1.0, "a key-only scene draws only from the key");
        assert!(key.weights[3] > 0.0, "and its plane has an area");
        assert!((key.weights[0] + key.weights[1]).abs() < 1.0e-7);
        let origin =
            DVec3::new(f64::from(key.key_origin[0]), f64::from(key.key_origin[1]), f64::from(key.key_origin[2]));
        for x in [0.0, 1000.0] {
            for y in [0.0, 1000.0] {
                for z in [0.0, 500.0] {
                    let corner = DVec3::new(x, y, z);
                    assert!(
                        (corner - origin).dot(keyed.key_direction) < 0.0,
                        "the emission plane stands in front of every corner"
                    );
                    let offset = corner - origin;
                    let u = DVec3::new(f64::from(key.key_u[0]), f64::from(key.key_u[1]), f64::from(key.key_u[2]));
                    let v = DVec3::new(f64::from(key.key_v[0]), f64::from(key.key_v[1]), f64::from(key.key_v[2]));
                    assert!(offset.dot(u) <= u.length_squared() + 1.0e-6);
                    assert!(offset.dot(v) <= v.length_squared() + 1.0e-6);
                }
            }
        }
    }

    #[test]
    fn a_dark_or_empty_frame_has_no_active_photon_map_and_hostile_input_is_refused() {
        let bounds = Some((DVec3::ZERO, DVec3::new(100.0, 100.0, 100.0)));
        let mut dark = scene::Lighting { key_color: [0.0; 3], ..scene::Lighting::default() };
        dark.points.clear();
        dark.areas.clear();
        assert_eq!(photon_setup(bounds, &dark, None, [0.0; 3], 1024, 16).expect("dark setup").cells[3], 0);
        assert_eq!(
            photon_setup(None, &scene::Lighting::default(), None, [0.0; 3], 1024, 16).expect("no bounds").cells[3],
            0
        );
        let hostile = Some((DVec3::new(f64::NAN, 0.0, 0.0), DVec3::new(1.0, 1.0, 1.0)));
        assert!(photon_setup(hostile, &scene::Lighting::default(), None, [0.0; 3], 1024, 16).is_err());
        dark.points.push(PointLight {
            position: DVec3::NAN,
            color: [1.0; 3],
            power: 10.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        assert!(photon_setup(bounds, &dark, None, [0.0; 3], 1024, 16).is_err(), "a NaN light is refused");
    }

    #[test]
    fn the_photon_map_refuses_hostile_counts_resolutions_and_memory_by_name() {
        let bounds = Some((DVec3::ZERO, DVec3::new(100.0, 100.0, 100.0)));
        let lighting = scene::Lighting::default();
        for count in [0, crate::MIN_PHOTON_COUNT - 1, crate::MAX_PHOTON_COUNT + 1, u32::MAX] {
            let error = photon_setup(bounds, &lighting, None, [0.0; 3], count, 16)
                .expect_err("a hostile photon count is refused");
            assert!(matches!(error, FinalError::PhotonCount { .. }), "{count}: {error}");
            assert!(error.to_string().contains("photon"), "the sentence names the photon count: {error}");
        }
        for resolution in [0, crate::MIN_PHOTON_RESOLUTION - 1, crate::MAX_PHOTON_RESOLUTION + 1] {
            let error = photon_setup(bounds, &lighting, None, [0.0; 3], 4096, resolution)
                .expect_err("a hostile resolution is refused");
            assert!(matches!(error, FinalError::PhotonResolution { .. }), "{resolution}: {error}");
            assert!(error.to_string().contains("grid"), "the sentence names the grid: {error}");
        }
        let error = photon_buckets(u32::MAX).expect_err("a table past the memory cap is refused");
        assert!(matches!(error, FinalError::PhotonMemory { .. }), "{error}");
        assert!(error.to_string().contains("photon map hash grid"), "the memory refusal names the grid: {error}");
        // Emitting faces and an HDR environment are photon sources of their own (Y33).
        let mut dark = scene::Lighting { key_color: [0.0; 3], ..scene::Lighting::default() };
        dark.points.clear();
        dark.areas.clear();
        let emissive = photon_setup(bounds, &dark, None, [10.0, 10.0, 10.0], 4096, 16).expect("an emitter setup");
        assert_eq!(emissive.cells[3], 1, "a frame lit only by emitting faces has an active map");
        assert!((emissive.classes[0] - 1.0).abs() < 1.0e-6, "and draws every photon from them");
        let image = scene::HdriImage::new(2, 1, vec![[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]]).expect("a white map");
        let map = scene::EnvironmentMap::new(image, 0.0, 1.0).expect("a map");
        let env = photon_setup(bounds, &dark, Some(&map), [0.0; 3], 4096, 16).expect("an environment setup");
        assert_eq!(env.cells[3], 1, "a frame lit only by the HDR map has an active map");
        assert!((env.classes[1] - 1.0).abs() < 1.0e-6, "and draws every photon from the environment");
        assert!(env.bounds[3] > 0.0, "the emission sphere encloses the bounds");
    }

    #[test]
    fn the_uniform_carries_the_photon_grid_and_the_packed_decor_table() {
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let lighting = scene::Lighting::default();
        let bounds = Some((DVec3::ZERO, DVec3::new(500.0, 500.0, 500.0)));
        let photons = photon_setup(bounds, &lighting, None, [0.0; 3], 4096, 8).expect("a setup");
        let quality = Quality { photons, decor_base: [12, 3, 0, 0], ..Quality::default() };
        let packed = uniform_quality(camera, &lighting, request(), (0, 0), (0, 100), 0, quality).expect("a uniform");
        assert_eq!(packed.photon_cells, photons.cells);
        assert_eq!(packed.photon_grid, photons.grid);
        assert_eq!(packed.photon_scale, photons.scale);
        assert_eq!(packed.photon_weights, photons.weights);
        assert_eq!(packed.photon_control, [4096, 0, 0, 0]);
        assert_eq!(packed.decor_base, [12, 3, 0, 0]);
    }

    #[test]
    fn a_reservoir_is_off_by_default_and_its_shares_uniform_and_cap_are_exact() {
        let mut lighting = scene::Lighting { key_color: [0.0; 3], ..scene::Lighting::default() };
        lighting.points.push(scene::PointLight {
            position: DVec3::new(0.0, 0.0, 1000.0),
            color: [1.0; 3],
            power: 500.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 1500.0),
            half_width: DVec3::new(300.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 300.0, 0.0),
            color: [1.0; 3],
            power: 500.0,
            portal: None,
        });
        let off = reservoir_setup(&lighting, false, 1).expect("off");
        assert!(!off.active, "the switch starts off");
        assert_eq!(off.share, [0.0; 4]);
        assert_eq!(off.lights, 1);
        let on = reservoir_setup(&lighting, true, 1).expect("on");
        assert!(on.active);
        assert!((on.share[0] + on.share[1] - 1.0).abs() < 1.0e-6, "the class shares sum to one: {:?}", on.share);
        assert!(on.share[0] > 0.0 && on.share[1] > 0.0, "both classes carry power: {:?}", on.share);
        let dark = scene::Lighting { key_color: [0.0; 3], ..scene::Lighting::default() };
        assert!(!reservoir_setup(&dark, true, 1).expect("dark").active, "a frame with no light is inactive");
        for hostile in [0, crate::MIN_RESERVOIR_LIGHTS - 1, crate::MAX_RESERVOIR_LIGHTS + 1, u32::MAX] {
            let error = reservoir_setup(&lighting, true, hostile).expect_err("a hostile light count is refused");
            assert!(matches!(error, FinalError::ReservoirLights { .. }), "{hostile} was accepted");
        }
        let cap_pixels = crate::MAX_RESERVOIR_BYTES / (u64::from(RESERVOIR_VEC4_PER_PIXEL) * 16);
        assert!(reservoir_memory(cap_pixels).is_ok(), "the memory cap itself is legal");
        let error = reservoir_memory(cap_pixels + 1).expect_err("one pixel past the cap is refused");
        assert!(matches!(error, FinalError::ReservoirMemory { .. }), "{error:?}");
        assert_eq!(reservoir_base(10, 20, 0), 0);
        assert_eq!(reservoir_base(10, 20, 3), 600);

        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let quality = Quality { reservoir: on, reservoir_base: 77, ..Quality::default() };
        let packed = uniform_quality(camera, &lighting, request(), (0, 0), (0, 100), 0, quality).expect("a uniform");
        assert_eq!(packed.reservoir, [77, 1, 1, crate::RESERVOIR_SLOTS]);
        assert_eq!(packed.reservoir_share, on.share);
        let off_quality = Quality { reservoir: off, ..Quality::default() };
        let packed_off =
            uniform_quality(camera, &lighting, request(), (0, 0), (0, 100), 0, off_quality).expect("a uniform");
        assert_eq!(packed_off.reservoir, [0, 0, 0, 0], "the switch off packs no active reservoir");
    }

    #[test]
    fn the_uniform_carries_the_retirement_switch_and_the_wider_error_bar() {
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let lighting = scene::Lighting::default();
        let on = Quality::default();
        let packed = uniform_quality(camera, &lighting, request(), (0, 0), (0, 100), 0, on).expect("a uniform");
        assert_eq!(packed.strip[2], 1, "the default enables early retirement");
        assert_eq!(packed.strip[..2], [0, 100], "the strip's own rows are untouched");
        assert_eq!(packed.denoise[3], crate::denoise::RETIRE_ERROR_BAR, "the wider bar comes from one source");
        const {
            assert!(crate::denoise::RETIRE_ERROR_BAR < crate::denoise::RETIRE_RELATIVE_ERROR);
        }
        let off = Quality { retire: false, ..Quality::default() };
        let packed_off = uniform_quality(camera, &lighting, request(), (0, 0), (0, 100), 0, off).expect("a uniform");
        assert_eq!(packed_off.strip[2], 0, "the switch off tells the shader to retire no pixel");
    }

    #[test]
    fn the_emitter_bundle_and_environment_energy_reach_the_light_selector() {
        // Y90: the unified selector needs one spatial bundle and energy for the emitting faces and an
        // approximate irradiance for an HDRI map; the uniform carries both beside the map energy.
        let mut emitter = face(
            DVec3::new(-100.0, 0.0, 200.0),
            DVec3::new(100.0, 0.0, 200.0),
            DVec3::new(0.0, 100.0, 300.0),
            [0.0; 3],
        );
        emitter.surface.emission = [1.0, 0.5, 0.25];
        emitter.surface.emission_strength = 2.0;
        let tree = bvh(vec![emitter]);
        let packed = emitters(&tree).expect("the emitter packs");
        assert_eq!(packed.bundle[0..3], [0.0, 50.0, 250.0]);
        assert!(packed.bundle[3] > 100.0, "the bundle encloses the triangle");
        assert!(packed.energy > 0.0, "the emitter has a positive selection energy");

        let image = scene::HdriImage::new(2, 1, vec![[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]]).expect("a white map");
        let map = scene::EnvironmentMap::new(image, 0.0, 2.0).expect("a map");
        let (_, fields) = scene_tables(&scene::Lighting::default(), Some(&map)).expect("the tables pack");
        assert!(
            (fields.environment_energy - 2.0 * std::f32::consts::PI).abs() < 1.0e-3,
            "{:?}",
            fields.environment_energy
        );

        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let quality = Quality {
            tables: fields,
            emitter_bundle: packed.bundle,
            emitter_energy: packed.energy,
            ..Quality::default()
        };
        let uniform = uniform_quality(camera, &scene::Lighting::default(), request(), (0, 0), (0, 10), 0, quality)
            .expect("a uniform");
        assert_eq!(uniform.emitter_bundle, packed.bundle);
        assert_eq!(uniform.light_weights[0], packed.energy);
        assert!((uniform.light_weights[1] - fields.environment_energy).abs() < 1.0e-6);
    }

    #[test]
    fn the_dynamic_light_tables_carry_more_than_eight_points_four_areas_and_extra_suns() {
        let mut lighting = scene::Lighting { key_is_default: false, ..scene::Lighting::default() };
        for index in 0..10 {
            lighting.points.push(PointLight {
                position: DVec3::new(index as f64 * 100.0, 0.0, 500.0),
                color: [1.0, 0.9, 0.8],
                power: 100.0 + index as f32 * 10.0,
                proxy: false,
                radius: 0.0,
                spot: None,
            });
            lighting.point_settings.push(scene::LightLobeSettings::default());
        }
        for index in 0..6 {
            lighting.areas.push(scene::AreaLight {
                origin: DVec3::new(index as f64 * 100.0, 200.0, 500.0),
                half_width: DVec3::new(50.0, 0.0, 0.0),
                half_height: DVec3::new(0.0, 40.0, 0.0),
                color: [1.0; 3],
                power: 50.0 + index as f32,
                portal: None,
            });
            lighting.area_settings.push(scene::AreaSettings {
                form: if index % 2 == 0 { scene::AreaForm::Disk } else { scene::AreaForm::Ellipse },
                ..scene::AreaSettings::default()
            });
        }
        for index in 0..2 {
            lighting.suns.push(scene::SunLight {
                direction: DVec3::new(0.0, index as f64 * 0.2, 1.0).try_normalize().expect("direction"),
                color: [0.5; 3],
                angle: 0.01,
                lobes: scene::LightLobeSettings::default(),
            });
        }
        let (data, fields) = scene_tables(&lighting, None).expect("the tables pack");
        assert_eq!(fields.light_counts, [10, 6, 2, 0], "all points, areas and extra suns are packed");
        let point_base = fields.light_tables[0] as usize;
        let point_alias = fields.light_tables[1] as usize;
        let area_base = fields.light_tables[2] as usize;
        let area_alias = fields.light_tables[3] as usize;
        let sun_base = fields.sun_table[0] as usize;
        assert!(data.len() >= point_base + 10 * 32);
        assert!(data.len() >= point_alias + 10 * 4);
        assert!(data.len() >= area_base + 6 * 32);
        assert!(data.len() >= area_alias + 6 * 4);
        assert!(data.len() >= sun_base + 2 * 16);
        let last_point_power = f32::from_bits(data[point_base + 9 * 32 + 7]);
        assert!((last_point_power - 190.0).abs() < 1.0e-4, "the tenth point is past the old cap");
        let last_area_area = f32::from_bits(data[area_base + 5 * 32 + 15]);
        assert!(last_area_area > 0.0, "the sixth area is past the old cap");
        let last_alias_share = f32::from_bits(data[point_alias + 9 * 4 + 2]);
        assert!(last_alias_share > 0.0, "the alias table covers the tenth point");

        let ids = LightIds {
            key: Some(1),
            suns: vec![Some(2), Some(3)],
            points: (0..10).map(|index| Some(10 + index as u64)).collect(),
            areas: (0..6).map(|index| Some(100 + index as u64)).collect(),
        };
        let mix = mix_layout(&lighting, &ids, 16 * 16, true).expect("a light mix holds all eighteen lights");
        assert_eq!(mix.ids.len(), 19, "key, two extra suns, ten points and six areas");
        assert_eq!(mix.channels, 20);
        assert_eq!(mix.sun.len(), 2, "the extra suns have their own channels");
        assert_eq!(mix.point.len(), 10);
        assert_eq!(mix.area.len(), 6);
        let camera = Camera::new(DVec3::ZERO, 1000.0).expect("a camera");
        let mut quality = Quality { tables: fields, mix, ..Quality::default() };
        let uniform =
            uniform_quality(camera, &lighting, request(), (0, 0), (0, 100), 0, quality.clone()).expect("a uniform");
        assert_eq!(uniform.counts[3], 10, "the point count is past the old eight cap");
        assert_eq!(uniform.area_count[0], 6, "the area count is past the old four cap");
        assert_eq!(uniform.sun_table[1], 2, "both extra suns travel in the table");
        assert_eq!(uniform.point_mix[2][1], 13, "the tenth point's channel is in the extended mix table");
        assert_eq!(uniform.sun_mix[0][0], 2, "the first extra sun's channel is packed");
        quality.tile = [1, 2, 3, 4];
        let _ = uniform_quality(camera, &lighting, request(), (0, 0), (0, 100), 0, quality.clone())
            .expect("changing the tile does not disturb the light tables");
    }
}
