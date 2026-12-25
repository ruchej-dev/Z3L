//! The learned denoiser: a compact guide-aware residual network, evaluated on the device in our own
//! WGSL (`neural.wgsl`) and fed the linear samples and guide the tracer already keeps (Y20).
//!
//! The network refines the picture the edge-avoiding à-trous filter produced: its input is a three by
//! three patch of per-pixel features — the filtered radiance, the raw samples' mean, their variance,
//! the guide's albedo, normal and distance, and the guide's edge stop between the centre and the tap —
//! and its output is a residual added to the wavelet picture, scaled by the pixel's own light. The last
//! layer starts at zero, so the shipped weights refine the filter rather than replace it and the
//! à-trous filter is the fallback if the pass is switched off. Linear samples and guides in, linear
//! radiance out; the curve, the look and the tone map happen after it (`crate::look`, `crate::image`).
//!
//! Weights travel as a small little-endian asset beside the crate (`assets/denoiser.bin`, licence and
//! provenance beside it and in `ATTRIBUTION.md`). The format is a header — magic, version, the three
//! dimensions — and the finite `f32` weights in the order the shader reads them; a corrupt or
//! mismatched asset is a named refusal, never a silently different picture. The shader is the same
//! arithmetic as [`forward`] below, which the crate's tests measure against the device.
//!
//! Memory is bounded by a tile: the image is processed in [`TILE_SIDE`] by [`TILE_SIDE`] tiles (a
//! one-pixel halo each side) through one reusable feature buffer, one output buffer and one staging
//! buffer. A tile whose buffers exceed the adapter's storage-binding limit, or an adapter that cannot
//! compile or run the pass, is a named refusal (`FinalError::NeuralTile`, `NeuralUnavailable`), never
//! a black image.
//!
//! Changes when: the feature set, the network shape, the weights asset or the tiling changes.

use wgpu::util::DeviceExt as _;

use crate::FinalError;
use crate::denoise::{Frame, Guide, Sample};

/// The number of features one tap of the patch carries.
pub const INPUTS: usize = 16;
/// The number of taps in the three-by-three patch.
pub const PATCH: usize = 9;
/// The hidden units of the residual network.
pub const HIDDEN: usize = 48;
/// The output channels: one residual per linear RGB channel.
pub const OUTPUTS: usize = 3;
/// The first-layer weight count: `HIDDEN × PATCH × INPUTS`.
pub const W1_LEN: usize = HIDDEN * PATCH * INPUTS;
/// The first-layer bias offset in the packed weight list.
pub const B1_OFFSET: usize = W1_LEN;
/// The second-layer weight offset in the packed weight list.
pub const W2_OFFSET: usize = B1_OFFSET + HIDDEN;
/// The second-layer bias offset in the packed weight list.
pub const B2_OFFSET: usize = W2_OFFSET + OUTPUTS * HIDDEN;
/// The total number of `f32` parameters in one weight asset.
pub const WEIGHTS_LEN: usize = B2_OFFSET + OUTPUTS;

/// The magic bytes at the start of a weight asset.
pub const WEIGHT_MAGIC: &[u8; 4] = b"Z3LD";
/// The version of the weight container.
pub const WEIGHT_VERSION: u32 = 1;
/// The header length of a weight asset, in bytes.
const HEADER_BYTES: usize = 24;

/// The side of one inference tile, in pixels: a 256 by 256 tile holds 4 MiB of features, well inside
/// every adapter's default storage binding and small enough to keep a 16 MP plate's memory bounded.
pub const TILE_SIDE: u32 = 256;

/// The largest tile side the pass accepts, whatever adapter asks for it.
pub const MAX_TILE_SIDE: u32 = 1024;

/// One pixel's uploaded features: four `vec4` records read by the shader.
///
/// `a` is the filtered radiance and the noise scale, `b` the raw samples' mean, `c` the guide's
/// albedo and normalised distance, `d` the unit shading normal. The layout is bytemuck's plain
/// `[f32; 4]` rows, which is also the WGSL `Feature` struct.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PixelFeature {
    /// `xyz` filtered radiance, `w` the square root of the luminance variance.
    pub a: [f32; 4],
    /// `xyz` the raw samples' mean radiance, `w` unused.
    pub b: [f32; 4],
    /// `xyz` the guide's linear albedo, `w` distance normalised to zero..one.
    pub c: [f32; 4],
    /// `xyz` the guide's unit shading normal, `w` unused.
    pub d: [f32; 4],
}

/// The features of one pixel from its sample, its guide and the filtered radiance.
pub fn pixel_feature(sample: &Sample, guide: &Guide, filtered: [f32; 3]) -> PixelFeature {
    let light = crate::denoise::luminance(sample.variance).max(0.0).sqrt();
    let normal = guide.unit_normal();
    let distance = if guide.distance.is_finite() { guide.distance.max(0.0) } else { 0.0 };
    let distance_norm = distance / (1000.0 + distance);
    // The guide stores an emitter's radiance in place of its albedo, which can be hundreds; an albedo
    // is a reflectance in zero to one, so the network reads it clamped and a window is one surface
    // (Y20). A non-finite value falls back to a neutral grey.
    let albedo = |value: f32| if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.5 };
    let filtered = filtered.map(|value| if value.is_finite() { value.max(0.0) } else { 0.0 });
    let raw = sample.mean.map(|value| if value.is_finite() { value.max(0.0) } else { 0.0 });
    PixelFeature {
        a: [filtered[0], filtered[1], filtered[2], light],
        b: [raw[0], raw[1], raw[2], 0.0],
        c: [albedo(guide.albedo[0]), albedo(guide.albedo[1]), albedo(guide.albedo[2]), distance_norm],
        d: [normal[0], normal[1], normal[2], 0.0],
    }
}

/// The sixteen numbers one tap of the patch feeds the first layer: the tap's compressed radiance and
/// variance, its differences from the centre in albedo, normal and distance, the guide's edge stop
/// and a constant.
///
/// The shader computes the same array from the same two [`PixelFeature`] records; the Rust copy is
/// what the tests and the trainer measure against.
pub fn tap_input(tap: &PixelFeature, centre: &PixelFeature) -> [f32; INPUTS] {
    let scale = (centre.a[0] * 0.2126 + centre.a[1] * 0.7152 + centre.a[2] * 0.0722).max(0.01);
    let compress = |value: f32| {
        let value = if value.is_finite() { value.max(0.0) } else { 0.0 };
        value / (1.0 + value)
    };
    let bounded = |value: f32| {
        if value.is_finite() { value.tanh() } else { 0.0 }
    };
    let albedo_diff = {
        let dx = tap.c[0] - centre.c[0];
        let dy = tap.c[1] - centre.c[1];
        let dz = tap.c[2] - centre.c[2];
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let normal_diff = 1.0 - (tap.d[0] * centre.d[0] + tap.d[1] * centre.d[1] + tap.d[2] * centre.d[2]).clamp(-1.0, 1.0);
    let distance_diff = tap.c[3] - centre.c[3];
    let stop = |difference: f32, sigma: f32| {
        let scaled = difference / sigma;
        1.0 / (1.0 + scaled * scaled)
    };
    let edge = stop(albedo_diff, 0.05) * stop(normal_diff, 0.1) * stop(distance_diff, 0.03);
    [
        bounded((tap.b[0] - tap.a[0]) / scale),
        bounded((tap.b[1] - tap.a[1]) / scale),
        bounded((tap.b[2] - tap.a[2]) / scale),
        bounded((tap.a[0] - centre.a[0]) / scale),
        bounded((tap.a[1] - centre.a[1]) / scale),
        bounded((tap.a[2] - centre.a[2]) / scale),
        bounded(tap.a[3] / scale),
        tap.c[0] - centre.c[0],
        tap.c[1] - centre.c[1],
        tap.c[2] - centre.c[2],
        tap.d[0] - centre.d[0],
        tap.d[1] - centre.d[1],
        tap.d[2] - centre.d[2],
        distance_diff,
        edge,
        compress(scale),
    ]
}

/// The network's packed weights, validated once at construction.
#[derive(Clone, Debug, PartialEq)]
pub struct Weights {
    params: Vec<f32>,
}

impl Weights {
    /// Builds weights from the packed parameter list, refusing a wrong count or a non-finite value.
    pub fn from_params(params: Vec<f32>) -> Result<Self, FinalError> {
        if params.len() != WEIGHTS_LEN {
            return Err(FinalError::NeuralWeights {
                reason: format!("the network needs {WEIGHTS_LEN} weights, and {} arrived", params.len()),
            });
        }
        if let Some(bad) = params.iter().position(|value| !value.is_finite()) {
            return Err(FinalError::NeuralWeights { reason: format!("weight {bad} is not a finite number") });
        }
        Ok(Self { params })
    }

    /// The weights the crate ships: the asset beside this module, parsed by [`Weights::parse`].
    pub fn shipped() -> Result<Self, FinalError> {
        Self::parse(include_bytes!("../assets/denoiser.bin"))
    }

    /// Parses a weight asset: the header and the little-endian `f32` parameters.
    pub fn parse(bytes: &[u8]) -> Result<Self, FinalError> {
        if bytes.len() < HEADER_BYTES {
            return Err(FinalError::NeuralWeights {
                reason: format!(
                    "the weight asset is {} bytes, shorter than its {HEADER_BYTES}-byte header",
                    bytes.len()
                ),
            });
        }
        if bytes.get(0..4) != Some(WEIGHT_MAGIC.as_slice()) {
            return Err(FinalError::NeuralWeights { reason: "the weight asset has no Z3LD magic".to_owned() });
        }
        let read_u32 = |offset: usize| -> Result<u32, FinalError> {
            let slice = bytes
                .get(offset..offset + 4)
                .ok_or_else(|| FinalError::NeuralWeights { reason: "the weight header is truncated".to_owned() })?;
            let array: [u8; 4] = slice
                .try_into()
                .map_err(|_| FinalError::NeuralWeights { reason: "the weight header is truncated".to_owned() })?;
            Ok(u32::from_le_bytes(array))
        };
        let version = read_u32(4)?;
        let inputs = read_u32(8)?;
        let patch = read_u32(12)?;
        let hidden = read_u32(16)?;
        let outputs = read_u32(20)?;
        if version != WEIGHT_VERSION {
            return Err(FinalError::NeuralWeights {
                reason: format!("the weight asset is version {version}, and this build reads version {WEIGHT_VERSION}"),
            });
        }
        if (inputs as usize, patch as usize, hidden as usize, outputs as usize) != (INPUTS, PATCH, HIDDEN, OUTPUTS) {
            return Err(FinalError::NeuralWeights {
                reason: format!(
                    "the weight asset is shaped {inputs}x{patch}->{hidden}->{outputs}, and this build needs \
                     {INPUTS}x{PATCH}->{HIDDEN}->{OUTPUTS}"
                ),
            });
        }
        let expected = HEADER_BYTES.checked_add(
            WEIGHTS_LEN
                .checked_mul(4)
                .ok_or_else(|| FinalError::NeuralWeights { reason: "the weight length overflows".to_owned() })?,
        );
        if expected != Some(bytes.len()) {
            return Err(FinalError::NeuralWeights {
                reason: format!(
                    "the weight asset is {} bytes, and {WEIGHTS_LEN} parameters need {} bytes",
                    bytes.len(),
                    HEADER_BYTES + WEIGHTS_LEN * 4
                ),
            });
        }
        let mut params = Vec::with_capacity(WEIGHTS_LEN);
        let payload = bytes.get(HEADER_BYTES..).unwrap_or(&[]);
        for &array in payload.as_chunks::<4>().0 {
            params.push(f32::from_le_bytes(array));
        }
        Self::from_params(params)
    }

    /// The asset bytes of these weights, header included, so the trainer writes what the loader reads.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(HEADER_BYTES + WEIGHTS_LEN * 4);
        bytes.extend_from_slice(WEIGHT_MAGIC);
        bytes.extend_from_slice(&WEIGHT_VERSION.to_le_bytes());
        bytes.extend_from_slice(&(INPUTS as u32).to_le_bytes());
        bytes.extend_from_slice(&(PATCH as u32).to_le_bytes());
        bytes.extend_from_slice(&(HIDDEN as u32).to_le_bytes());
        bytes.extend_from_slice(&(OUTPUTS as u32).to_le_bytes());
        for value in &self.params {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes
    }

    /// The packed parameters in the order the shader reads them.
    pub fn params(&self) -> &[f32] {
        &self.params
    }
}

/// The residual correction one pixel's patch predicts from `centre` and its nine taps, on the host.
///
/// `patch` is row-major from the top-left of the three-by-three window; the return is in units of the
/// pixel's own light, so the refined radiance is `filtered + residual * max(luminance(filtered), 0.01)`.
pub fn forward(weights: &Weights, centre: &PixelFeature, patch: &[PixelFeature; PATCH]) -> [f32; 3] {
    let params = weights.params();
    let mut hidden = [0.0f32; HIDDEN];
    for (unit, slot) in hidden.iter_mut().enumerate() {
        let mut sum = params.get(B1_OFFSET + unit).copied().unwrap_or(0.0);
        let row = unit * PATCH * INPUTS;
        for (tap, feature) in patch.iter().enumerate() {
            let input = tap_input(feature, centre);
            for (index, value) in input.iter().enumerate() {
                sum += params.get(row + tap * INPUTS + index).copied().unwrap_or(0.0) * value;
            }
        }
        *slot = sum.max(0.0);
    }
    let mut out = [0.0f32; OUTPUTS];
    for (channel, slot) in out.iter_mut().enumerate() {
        let mut sum = params.get(B2_OFFSET + channel).copied().unwrap_or(0.0);
        for (unit, value) in hidden.iter().enumerate() {
            sum += params.get(W2_OFFSET + channel * HIDDEN + unit).copied().unwrap_or(0.0) * value;
        }
        *slot = sum;
    }
    out
}

/// The tile size a device's limits can hold, or a named refusal when even a one-pixel tile cannot.
///
/// A tile of `side` pixels needs a feature buffer of `(side + 2)² × 64` bytes (the one-pixel halo on
/// both axes) and an output buffer of `side² × 16` bytes; the weights are a tenth of a megabyte. The
/// check is separate from the pass so a test can prove the refusal with a synthetic limit.
pub fn tile_side_for(device_limits: &wgpu::Limits, asked: u32) -> Result<u32, FinalError> {
    if asked == 0 || asked > MAX_TILE_SIDE {
        return Err(FinalError::NeuralTile { pixels: u64::from(asked), max: u64::from(MAX_TILE_SIDE) });
    }
    let halo = asked.saturating_add(2);
    let feature_pixels = u64::from(halo).saturating_mul(u64::from(halo));
    let output_pixels = u64::from(asked).saturating_mul(u64::from(asked));
    let feature_bytes = feature_pixels.saturating_mul(std::mem::size_of::<PixelFeature>() as u64);
    let output_bytes = output_pixels.saturating_mul(16);
    let weights_bytes = (WEIGHTS_LEN * 4) as u64;
    let largest = feature_bytes.max(output_bytes).max(weights_bytes);
    let limit = device_limits.max_storage_buffer_binding_size;
    if largest > limit {
        return Err(FinalError::NeuralTile {
            pixels: feature_pixels.max(output_pixels),
            max: limit / (std::mem::size_of::<PixelFeature>() as u64).max(1),
        });
    }
    Ok(asked)
}

/// The maximum pixels one tile may cover, for the refusal a caller reads.
pub fn max_tile_pixels() -> u64 {
    u64::from(MAX_TILE_SIDE) * u64::from(MAX_TILE_SIDE)
}

/// The device state of the learned pass: its pipeline, its weights and one reusable set of buffers.
pub struct NeuralPass {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
    weights: wgpu::Buffer,
    features: wgpu::Buffer,
    output: wgpu::Buffer,
    staging: wgpu::Buffer,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    tile: u32,
}

/// One tile's uniform, matching `Params` in `neural.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct NeuralUniform {
    /// `x` origin column, `y` origin row, `z` tile width, `w` tile height.
    tile: [u32; 4],
    /// `x` buffer width with the halo, `y` buffer height with the halo, `z` image width, `w` image height.
    dims: [u32; 4],
}

impl NeuralPass {
    /// Compiles the pass for `device` at the default tile, or refuses by name.
    pub fn new(device: &wgpu::Device) -> Result<Self, FinalError> {
        Self::with_tile(device, TILE_SIDE)
    }

    /// Compiles the pass for `device` at an explicit tile side, checking the adapter's limits first.
    pub fn with_tile(device: &wgpu::Device, asked: u32) -> Result<Self, FinalError> {
        Self::with_tile_and_cache(device, asked, None)
    }

    /// The same compile, optionally handing the learned pass a pipeline cache (Y91).
    pub fn with_tile_and_cache(
        device: &wgpu::Device,
        asked: u32,
        cache: Option<&wgpu::PipelineCache>,
    ) -> Result<Self, FinalError> {
        let tile = tile_side_for(&device.limits(), asked)?;
        let weights = Weights::shipped()?;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Z3L final render learned denoiser"),
            source: wgpu::ShaderSource::Wgsl(include_str!("neural.wgsl").into()),
        });
        let storage = |read_only: bool| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render learned denoiser layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: Some(
                            wgpu::BufferSize::new(std::mem::size_of::<NeuralUniform>() as u64).ok_or_else(|| {
                                FinalError::NeuralUnavailable {
                                    reason: "the tile uniform is not a valid buffer size".to_owned(),
                                }
                            })?,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(false),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render learned denoiser pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Z3L final render learned denoiser pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(FinalError::NeuralUnavailable {
                reason: format!("the learned denoiser shader does not compile: {error}"),
            });
        }
        let halo = tile.saturating_add(2);
        let feature_bytes = u64::from(halo) * u64::from(halo) * std::mem::size_of::<PixelFeature>() as u64;
        let output_bytes = u64::from(tile) * u64::from(tile) * 16;
        let features = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L learned denoiser features"),
            size: feature_bytes.max(16),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let weights_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Z3L learned denoiser weights"),
            contents: bytemuck::cast_slice(weights.params()),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L learned denoiser output"),
            size: output_bytes.max(16),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L learned denoiser staging"),
            size: output_bytes.max(16),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L learned denoiser uniform"),
            size: std::mem::size_of::<NeuralUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Z3L learned denoiser bind group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: features.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: weights_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: output.as_entire_binding() },
            ],
        });
        Ok(Self { pipeline, layout, weights: weights_buffer, features, output, staging, uniform, bind, tile })
    }

    /// The tile side this pass runs at.
    pub fn tile(&self) -> u32 {
        self.tile
    }

    /// Refines `filtered` (the wavelet picture of `frame`) in tiles on the device and returns the
    /// refined linear picture, row-major from the top.
    ///
    /// The frame and the picture must be the same size; a mismatch is a named refusal. The pass is
    /// deterministic: one invocation per pixel, fixed tap order, no atomics and no shared state
    /// between pixels.
    pub fn refine(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &Frame,
        filtered: &[[f32; 3]],
    ) -> Result<Vec<[f32; 3]>, FinalError> {
        let (width, height) = (frame.width(), frame.height());
        if filtered.len() as u64 != u64::from(width) * u64::from(height) {
            return Err(FinalError::Accumulation { pixels: filtered.len(), width, height, samples: 0 });
        }
        let mut refined = vec![[0.0f32; 3]; filtered.len()];
        let tile = self.tile;
        let halo = tile + 2;
        let mut features = vec![PixelFeature::default(); (halo * halo) as usize];
        let mut oy = 0u32;
        while oy < height {
            let tile_h = tile.min(height - oy);
            let mut ox = 0u32;
            while ox < width {
                let tile_w = tile.min(width - ox);
                let buffer_w = tile_w + 2;
                let buffer_h = tile_h + 2;
                features.fill(PixelFeature::default());
                for ty in 0..buffer_h {
                    let source_y = (i64::from(oy) + i64::from(ty) - 1).clamp(0, i64::from(height) - 1) as u32;
                    for tx in 0..buffer_w {
                        let source_x = (i64::from(ox) + i64::from(tx) - 1).clamp(0, i64::from(width) - 1) as u32;
                        let Some(index) = source_y.checked_mul(width).and_then(|i| i.checked_add(source_x)) else {
                            continue;
                        };
                        let Some(sample) = frame.sample_at(source_x, source_y) else { continue };
                        let Some(guide) = frame.guide_at(source_x, source_y) else { continue };
                        let Some(pixel) = filtered.get(index as usize).copied() else { continue };
                        let slot = (ty * buffer_w + tx) as usize;
                        if let Some(feature) = features.get_mut(slot) {
                            *feature = pixel_feature(sample, guide, pixel);
                        }
                    }
                }
                let used = (buffer_w * buffer_h) as usize;
                let bytes = bytemuck::cast_slice(features.get(..used).unwrap_or(&[]));
                queue.write_buffer(&self.features, 0, bytes);
                let uniform =
                    NeuralUniform { tile: [ox, oy, tile_w, tile_h], dims: [buffer_w, buffer_h, width, height] };
                queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
                let mut encoder = device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L learned denoise") });
                {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("Z3L learned denoise"),
                        timestamp_writes: None,
                    });
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &self.bind, &[]);
                    pass.dispatch_workgroups(tile_w.div_ceil(8).max(1), tile_h.div_ceil(8).max(1), 1);
                }
                let bytes_out = u64::from(tile_w) * u64::from(tile_h) * 16;
                encoder.copy_buffer_to_buffer(&self.output, 0, &self.staging, 0, bytes_out);
                queue.submit([encoder.finish()]);
                device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| FinalError::NeuralUnavailable {
                    reason: format!("the device did not finish a learned denoise tile: {error}"),
                })?;
                let pixels = map_output(device, &self.staging, (tile_w * tile_h) as usize)?;
                for (local, pixel) in pixels.iter().enumerate() {
                    let lx = local as u32 % tile_w;
                    let ly = local as u32 / tile_w;
                    let target_x = ox + lx;
                    let target_y = oy + ly;
                    if let Some(slot) = target_y
                        .checked_mul(width)
                        .and_then(|i| i.checked_add(target_x))
                        .and_then(|index| refined.get_mut(index as usize))
                    {
                        *slot = [pixel[0].max(0.0), pixel[1].max(0.0), pixel[2].max(0.0)];
                    }
                }
                ox = ox.saturating_add(tile_w.max(1));
            }
            oy = oy.saturating_add(tile_h.max(1));
        }
        Ok(refined)
    }
}

/// Maps the staging buffer and reads its first `pixels` RGBA records.
fn map_output(device: &wgpu::Device, staging: &wgpu::Buffer, pixels: usize) -> Result<Vec<[f32; 4]>, FinalError> {
    let slice = staging.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).map_err(|error| FinalError::NeuralUnavailable {
        reason: format!("the learned denoise read-back did not finish: {error}"),
    })?;
    receiver
        .recv()
        .map_err(|_| FinalError::NeuralUnavailable {
            reason: "the learned denoise read-back never answered".to_owned(),
        })?
        .map_err(|error| FinalError::NeuralUnavailable {
            reason: format!("the learned denoise did not map: {error}"),
        })?;
    let mut values = Vec::with_capacity(pixels);
    {
        let mapped = slice.get_mapped_range().map_err(|error| FinalError::NeuralUnavailable {
            reason: format!("the learned denoise output is not mapped: {error}"),
        })?;
        let read: &[[f32; 4]] = bytemuck::try_cast_slice(&mapped).map_err(|error| FinalError::NeuralUnavailable {
            reason: format!("the learned denoise output is not readable: {error}"),
        })?;
        values.extend_from_slice(&read[..read.len().min(pixels)]);
    }
    staging.unmap();
    Ok(values)
}

/// Checks that the compiled pass fields are all held (keeps the clippy dead-field lints honest).
impl NeuralPass {
    /// The bind-group layout of the pass, for a caller that rebuilds its bind group (unused in-tree).
    pub fn layout(&self) -> &wgpu::BindGroupLayout {
        &self.layout
    }

    /// The weights buffer, held so the bind group's resource stays alive.
    pub fn weights_buffer(&self) -> &wgpu::Buffer {
        &self.weights
    }
}

/// The refined radiance of one pixel from its residual, for the tests and the training example.
pub fn apply_residual(filtered: [f32; 3], residual: [f32; 3]) -> [f32; 3] {
    let light = crate::denoise::luminance(filtered).max(0.01);
    [
        (filtered[0] + residual[0] * light).max(0.0),
        (filtered[1] + residual[1] * light).max(0.0),
        (filtered[2] + residual[2] * light).max(0.0),
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_shipped_weights_are_a_valid_asset_and_round_trip_through_their_bytes() {
        let weights = Weights::shipped().expect("the shipped asset parses");
        assert_eq!(weights.params().len(), WEIGHTS_LEN);
        let bytes = weights.to_bytes();
        let parsed = Weights::parse(&bytes).expect("the bytes parse again");
        assert_eq!(parsed, weights);
        assert!(Weights::parse(&bytes[..12]).is_err(), "a truncated asset is refused");
        let mut wrong = bytes.clone();
        wrong[0] = b'X';
        let error = Weights::parse(&wrong).expect_err("a bad magic is refused");
        assert!(error.to_string().contains("neural") || error.to_string().contains("weight"), "{error}");
        let mut version = bytes.clone();
        version[4] = 9;
        assert!(Weights::parse(&version).is_err(), "another version is refused");
    }

    #[test]
    fn a_tile_is_refused_by_name_when_the_adapter_cannot_hold_it() {
        let mut limits = wgpu::Limits::default();
        assert_eq!(tile_side_for(&limits, TILE_SIDE).expect("the default tile fits a default device"), TILE_SIDE);
        limits.max_storage_buffer_binding_size = 1024;
        let error = tile_side_for(&limits, TILE_SIDE).expect_err("a tiny limit refuses the tile");
        assert!(matches!(error, FinalError::NeuralTile { .. }), "{error}");
        assert!(error.to_string().contains("tile"), "{error}");
        let huge = tile_side_for(&wgpu::Limits::default(), MAX_TILE_SIDE + 1).expect_err("a tile past the cap");
        assert!(matches!(huge, FinalError::NeuralTile { .. }), "{huge}");
    }

    #[test]
    fn the_zero_residual_network_is_the_identity_and_the_residual_is_scaled_by_light() {
        let weights = Weights::from_params(vec![0.0; WEIGHTS_LEN]).expect("zero weights");
        let centre = PixelFeature {
            a: [0.3, 0.2, 0.1, 0.02],
            b: [0.31, 0.21, 0.11, 0.0],
            c: [0.8, 0.7, 0.6, 0.5],
            d: [0.0, 0.0, 1.0, 0.0],
        };
        let patch = [centre; PATCH];
        assert_eq!(forward(&weights, &centre, &patch), [0.0; 3], "zero weights predict no change");
        assert_eq!(apply_residual([0.3, 0.2, 0.1], [0.0; 3]), [0.3, 0.2, 0.1]);
        let changed = apply_residual([0.3, 0.2, 0.1], [1.0, -1.0, 0.5]);
        assert!(changed[0] > 0.3 && changed[1] < 0.2, "{changed:?}");
    }

    #[test]
    fn the_shader_parses_and_validates_as_wgsl() {
        let source = include_str!("neural.wgsl");
        let module = naga::front::wgsl::parse_str(source).expect("the learned denoiser is valid WGSL");
        let mut validator =
            naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
        validator.validate(&module).expect("the learned denoiser validates");
        assert!(module.entry_points.iter().any(|entry| entry.name == "main"));
        assert!(source.contains("const HIDDEN: u32 = 48u"), "the shader matches the network shape");
    }

    #[test]
    fn the_tap_features_read_both_records_and_the_edge_stop_follows_the_guide() {
        let centre = PixelFeature {
            a: [0.5, 0.5, 0.5, 0.1],
            b: [0.6, 0.6, 0.6, 0.0],
            c: [0.8, 0.8, 0.8, 0.5],
            d: [0.0, 0.0, 1.0, 0.0],
        };
        let mut noiseless = centre;
        noiseless.b = [centre.a[0], centre.a[1], centre.a[2], 0.0];
        let same = tap_input(&noiseless, &centre);
        assert!(same[0].abs() < 1e-6, "a pixel whose samples equal the filter has no noise difference");
        assert!(same[3].abs() < 1e-6, "and no filtered difference from the centre");
        assert!((same[14] - 1.0).abs() < 1e-6, "the same surface has an edge stop of one");
        let noisy = tap_input(&centre, &centre);
        assert!(noisy[0] > 0.0, "a raw mean above the filtered picture reads as a positive noise difference");
        let mut other = centre;
        other.c[0] += 0.5;
        let across = tap_input(&other, &centre);
        assert!(across[14] < 0.1, "an albedo step stops the tap: {}", across[14]);
        assert!((across[15] - 0.5 / 1.5).abs() < 1e-6, "the fifteenth input carries the compressed centre light");
    }
}
