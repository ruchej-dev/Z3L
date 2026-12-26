//! The final render: one still image at print resolution, drawn by our own tracer.
//!
//! The viewport draws a frame as fast as a device can, and a catalogue needs the opposite trade: one
//! image, minutes of it, no aliasing and no noise. This crate owns that pipeline and nothing else —
//! the BVH over the frame's triangles, the sampler, the WGSL integrator, the à-trous filter that takes
//! the noise the integrator leaves (`crate::denoise`) and the tone map that ends in a PNG. It borrows
//! the device the shell already created instead of opening one: `wgpu` reaches this crate as the
//! shell's own handle, so the renderer and the tracer cannot drift into two versions of the same API
//! (`AGENTS.md` §5).
//!
//! Input is frame data, never document data: the triangles of a [`scene`] frame, the lights it
//! carries in watts with inverse-square falloff (ADR 0039) and the session camera. This crate reads
//! no `Project`, no catalogue and no file of its own; the shell hands it a frame and takes an image
//! back, and the one file it ever touches is the PNG a save writes ([`image::save`], Y12, ADR 0210).
//!
//! Layer: L5, beside `render` and above `scene`. It must not depend on `render` (a sibling, and the
//! tracer owns its own pipelines), on `egui` or a window (the shell owns both), or on `model` (the
//! document is not this crate's input).
//!
//! Refuses: a size, a pixel count or a sample count outside the range this crate can allocate is a
//! [`FinalError`] naming the field and its limit, never an allocation that answers a hostile request
//! with an out-of-memory kill (`AGENTS.md` §4.4). A device that cannot run the tracer's shader is an
//! error the shell reports, not a silently black image.
//!
//! The techniques are implemented from their published sources and cited where they are used — the
//! integrator from Veach 1997 and *Physically Based Rendering*, the binned-SAH build from Wald 2007,
//! the edge-avoiding wavelet from Dammertz et al. 2010 — and `plan/notes/Y1.md` and `plan/notes/Y4.md`
//! carry the measurements and the reasoning behind each choice.
//!
//! Changes when: what one image costs, how a sample is taken, or what the frame hands over changes.
#![deny(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod bsdf;
pub mod bvh;
pub mod cpu;
pub mod denoise;
#[cfg(test)]
mod device_tests;
pub mod gpu;
pub mod image;
pub mod job;
pub mod light;
pub mod look;
pub mod metadata;
pub mod neural;
pub mod ray;
pub mod sampler;
pub mod soup;
pub mod spectral;
pub mod view;
pub mod volume;

pub use bvh::Bvh;
pub use denoise::{ErrorMetrics, Frame, Guide, Sample, error_metrics};
pub use gpu::{
    Accumulation, BatchReport, CacheReject, DEFAULT_BATCH_TARGET, DeviceProbe, FINAL_BATCH_TARGET, Freshness,
    INTERACTIVE_BATCH_TARGET, MAX_PIPELINE_CACHE_BYTES, OpenedDevice, PROGRESSIVE_BATCH_TARGET, PipelineCacheKey,
    PipelineTiming, Progress, SmokeHit, Snapshot, Snapshots, TraceBackend, Tracer, WGPU_VERSION, Watch,
    decode_pipeline_cache, encode_pipeline_cache, open_device, open_device_with, ray_query_supported, shader_build_id,
    smoke_ray_query, with_pipeline_cache,
};
pub use image::{
    AOV_DISTANCE_FULL_SCALE_MM, AOV_VARIANCE_SCALE, Aov, ContactCell, Format, Image, blend, compose_cells,
    contact_sheet, display_u16, encode_aov_png, encode_png, encode_png_with, encode_png_with_metadata, encode_png16,
    encode_png16_with_metadata, encode_rgba8, encode_tiff16, encode_tiff16_with_metadata, encode_with,
    encode_with_metadata, fit_cell, fit_cell_with, save, save_aov, save_rgba8, save_with, save_with_format,
    save_with_format_metadata, save_with_metadata, to_linear_aov8,
};
pub use job::{
    Backend, Input, LightIds, MixFactor, Pictures, RENDER_FINAL_ID, RenderTiming, Revisions, Settings, run, run_cpu,
};
pub use metadata::{
    AdapterMetadata, CameraMetadata, DeviceMetadata, EnvironmentMetadata, MAX_METADATA_BYTES, METADATA_KEY,
    METADATA_VERSION, RenderBackend, RenderMetadata, read_image_metadata,
};

/// The longest render time budget, in seconds: an hour of tracing is a print, and past it a request
/// is a mistake rather than a slow plate.
pub const MAX_TIME_BUDGET_SECONDS: f32 = 3600.0;

/// The lowest legacy GPU load value accepted from an older workspace or metadata record, in
/// percent (Y63). The tracer itself never pauses and always runs at full speed (Y64).
pub const MIN_GPU_LOAD_PERCENT: u32 = 10;

/// The highest GPU load value, in percent: full speed with no pause (Y63, Y64).
pub const MAX_GPU_LOAD_PERCENT: u32 = 100;

/// The GPU load value a fresh render records, in percent: full speed (Y64).
pub const DEFAULT_GPU_LOAD_PERCENT: u32 = 100;

/// The opt-in perf gate's floor for the 32x24 reference-bench fixture's trace rate (Y87).
///
/// The floor is a regression alarm for a hardware run, not a cross-device benchmark promise: the
/// measured RTX 5060 Ti rate is around 1.2M samples/s, so a tenfold traversal/integrator collapse
/// fails while any working GPU (including software BVH) clears it.
pub const PERF_GATE_MIN_TRACE_SAMPLES_PER_SECOND: f64 = 100_000.0;

/// The opt-in perf gate's ceiling for the same 32x24 benchmark's wall time, in seconds (Y87).
pub const PERF_GATE_MAX_WALL_SECONDS: f64 = 5.0;
pub use look::{Curve, Look};
pub use neural::{NeuralPass, Weights};
pub use ray::{Hit, Ray, Triangle};
pub use soup::{Face, MAX_TRIANGLES, faces_of};
pub use volume::Volume;

/// The smallest side of a final image, in pixels.
///
/// Below this the request is a mistake rather than a small picture: a 4×4 crop of a cabinet shows
/// nothing a person made, and the tracer would still pay for a BVH, a device pass and a file.
pub const MIN_SIDE: u32 = 16;

/// The largest side of a final image, in pixels.
///
/// A print is capped by its paper, not by the device: 8192 is A2 at 300 dpi on its longer edge, and
/// a request beyond it is refused by name rather than clamped, because a clamped render is a wrong
/// image with no notice.
pub const MAX_SIDE: u32 = 8192;

/// The largest image the tracer accepts, in pixels.
///
/// A3 at 300 dpi is 17.4 megapixels, and the accumulator behind an image is 16 bytes per pixel
/// (RGBA, `f32`): the cap owns about 256 MB beside the BVH and the device's own buffers.
pub const MAX_PIXELS: u64 = 16_000_000;

/// The fewest light bounces a path may take before it stops.
pub const MIN_BOUNCES: u32 = 1;

/// The most light bounces a path may take before it stops.
pub const MAX_BOUNCES: u32 = 2048;

/// The total bounce count a render starts with (Y88): 12 max as the reference profile.
pub const DEFAULT_BOUNCES: u32 = 12;

/// The diffuse bounce limit a render starts with (Y88): 6 diffuse as the reference profile.
pub const DEFAULT_DIFFUSE_BOUNCES: u32 = 6;

/// The glossy bounce limit a render starts with (Y88): 8 glossy as the reference profile.
pub const DEFAULT_GLOSSY_BOUNCES: u32 = 8;

/// The transmission bounce limit a render starts with (Y88): 12 transmission as the reference.
pub const DEFAULT_TRANSMISSION_BOUNCES: u32 = 12;

/// The indirect radiance clamp a render starts with, in linear radiance (Y88): 10 as the reference.
pub const DEFAULT_INDIRECT_CLAMP: f32 = 10.0;

/// The largest sample-radiance clamp a render accepts, in linear radiance.
///
/// Zero means off; the effective ceiling is this value, the one clamp the tracer always keeps so a
/// path cannot overflow an `f32` accumulator.
pub const MAX_SAMPLE_CLAMP: f32 = 1.0e6;

/// The fewest samples per pixel a render may ask for.
pub const MIN_SAMPLES: u32 = 1;

/// The most samples per pixel a render may ask for.
///
/// A cap exists so that a request cannot become an unbounded job: at 4096 samples the pass is long
/// enough for a print and short enough that its progress and its cancel still mean something.
pub const MAX_SAMPLES: u32 = 4096;

/// The fewest photons one photon-map pass emits.
///
/// A pass of a few hundred photons is a grid of one sample per cell and a caustic made of holes: the
/// floor is a thousandth of the count below, which is what a prototype's caustic needs.
pub const MIN_PHOTON_COUNT: u32 = 1024;

/// The most photons one photon-map pass emits.
///
/// The cap bounds the photon pass's work (Y26): a million paths through the scene is a fraction of
/// a second on a device and a request past it is a mistake rather than a slower image.
pub const MAX_PHOTON_COUNT: u32 = 1_048_576;

/// The photon count a render starts with when the photon map is switched on.
pub const DEFAULT_PHOTON_COUNT: u32 = 131_072;

/// The fewest cells along the longest side of the photon grid.
pub const MIN_PHOTON_RESOLUTION: u32 = 4;

/// The most cells along the longest side of the photon grid.
///
/// The compact hash grid keys at most `32³ × 6` cell-and-normal bins (Y33): its open-addressing
/// table holds twice that many entries of five words each, which is at most 10 MiB and is refused by
/// name before any buffer is allocated (`AGENTS.md` §4.4).
pub const MAX_PHOTON_RESOLUTION: u32 = 32;

/// The most memory a photon map's compact hash grid may hold, in bytes (Y33).
///
/// The table is sized from the grid resolution and the six normal bins, never from the photon count:
/// at the resolution cap it needs 10 MiB, and a request past this ceiling is refused by name instead
/// of allocating a table the device cannot bind.
pub const MAX_PHOTON_BYTES: u64 = 16 * 1024 * 1024;

/// The grid resolution a photon-map render starts with.
pub const DEFAULT_PHOTON_RESOLUTION: u32 = 16;

/// The most scene lights one light-mix render keeps a channel for (Y27).
///
/// A channel is one `vec4` per pixel on the device and one linear triple per pixel on the host,
/// beside the guide; eight lights plus the world channel is what a mixed picture's memory cap
/// carries at a screen plate. A frame with more live scene lights refuses the mix by name instead
/// of silently folding one light into another.
pub const MAX_LIGHT_MIX_LIGHTS: u32 = 32;

/// The most memory a light mix may keep, device and host pictures together, in bytes (Y27).
///
/// Counted as `pixels × (channels × 28 + 44)`: per channel a device `vec4` (16 bytes) and a host
/// linear triple (12 bytes), plus the guide, the kept variance and the sample count per pixel
/// (44 bytes). Past it a mixed request is refused by name rather than allocating an unbounded
/// per-light picture.
pub const MAX_LIGHT_MIX_BYTES: u64 = 1_536 * 1024 * 1024;

/// The fewest fresh light candidates one reservoir vertex draws per sample (Y29).
///
/// A reservoir refines its fresh draw with the four neighbour pixels' reservoirs; zero fresh draws
/// would leave the reuse with nothing to estimate, so the floor is one.
pub const MIN_RESERVOIR_LIGHTS: u32 = 1;

/// The most fresh light candidates one reservoir vertex draws per sample (Y29).
///
/// Each fresh draw costs one shadow ray and one BSDF evaluation per vertex, so the cap bounds the
/// work a hostile request could ask for.
pub const MAX_RESERVOIR_LIGHTS: u32 = 16;

/// The fresh light candidates a reservoir vertex draws by default (Y29).
pub const DEFAULT_RESERVOIR_LIGHTS: u32 = 1;

/// The vertex depths whose direct light a reservoir keeps (Y29): the primary and the first
/// secondary vertex.
pub const RESERVOIR_SLOTS: u32 = 2;

/// The most memory a reservoir run may keep, in bytes (Y29).
///
/// Counted as `pixels × 128`: two halves (double buffered by sample) and four `vec4` words per
/// record carrying up to five source samples. A print-sized image fits; a request past the cap is
/// refused by name rather than allocating an unbounded per-pixel reservoir.
pub const MAX_RESERVOIR_BYTES: u64 = 1_536 * 1024 * 1024;

/// The most memory a pinned full-render accumulation may hold, in bytes (Y74).
///
/// The last resumable full render keeps its band accumulators, mix channels and photon grid so a
/// later render of the same transport inputs continues its samples instead of tracing from zero.
/// A render whose buffers are larger than this cap still finishes and answers its picture, but the
/// buffers are released when it answers: the next render at the same settings starts fresh from
/// sample zero rather than holding a second plate's worth of memory in the worker.
pub const MAX_PINNED_BYTES: u64 = 1_536 * 1024 * 1024;

/// How many pixels beyond a cropped window the denoise filter reads.
///
/// A crop rendered with the filter on traces this many pixels of margin around the requested
/// rectangle and crops the finished image back, so its pixels are the full render's own pixels and
/// the filter sees the neighbours it would see in the full frame. Zero when the filter is off.
pub fn denoise_pad_rows() -> u32 {
    2 << (denoise::MAX_LEVELS.saturating_sub(1))
}

/// A rectangle of a full camera frame, in pixels from its top-left corner.
///
/// The rectangle is the window a render traces: `--crop x,y,w,h` names one by hand and `--region`
/// derives one from a node's projected bounds. Its width and height are also the output image's
/// size, so one pixel of the window is one pixel of the picture and a crop matches the full render
/// over that sub-rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// The first column in the full frame.
    pub x: u32,
    /// The first row in the full frame.
    pub y: u32,
    /// The width of the window, which is the output image's width.
    pub width: u32,
    /// The height of the window, which is the output image's height.
    pub height: u32,
}

impl Window {
    /// The whole of a `width` by `height` frame.
    pub fn whole(width: u32, height: u32) -> Self {
        Self { x: 0, y: 0, width, height }
    }

    /// Whether this window lies inside a `frame_width` by `frame_height` frame.
    pub fn fits(self, frame_width: u32, frame_height: u32) -> bool {
        self.x.checked_add(self.width).is_some_and(|right| right <= frame_width)
            && self.y.checked_add(self.height).is_some_and(|bottom| bottom <= frame_height)
    }
}

/// What a final render was asked for: an image size, a sample count and the camera window.
///
/// Every field is inside the range the crate can allocate, because the only constructor checks them;
/// the tracer therefore never validates a size again and never allocates what a request asked for
/// without a bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    width: u32,
    height: u32,
    samples: u32,
    frame_width: u32,
    frame_height: u32,
    window: Window,
}

impl Request {
    /// Checks one request against the limits above.
    ///
    /// The sentence names the field and the limit, so a refusal can be shown as it is: a session that
    /// asked for a 40000-pixel side reads which bound it crossed, not "invalid parameters".
    pub fn new(width: u32, height: u32, samples: u32) -> Result<Self, FinalError> {
        validate_size(width, height, samples)?;
        Ok(Self {
            width,
            height,
            samples,
            frame_width: width,
            frame_height: height,
            window: Window::whole(width, height),
        })
    }

    /// A request that traces `window` of a `frame_width` by `frame_height` camera frame.
    ///
    /// The output image has the window's size and one pixel of it is one pixel of the full frame;
    /// the camera keeps the full frame's aspect ratio, so a cropped ray is the same ray the full
    /// render takes at that pixel. The full frame and the window are both held to the same bounds
    /// as any image, and the window must lie inside the frame.
    pub fn windowed(frame_width: u32, frame_height: u32, window: Window, samples: u32) -> Result<Self, FinalError> {
        validate_size(frame_width, frame_height, samples)?;
        validate_size(window.width, window.height, samples)?;
        if !window.fits(frame_width, frame_height) {
            return Err(FinalError::WindowOutsideFrame {
                x: window.x,
                y: window.y,
                width: window.width,
                height: window.height,
                frame_width,
                frame_height,
            });
        }
        Ok(Self { width: window.width, height: window.height, samples, frame_width, frame_height, window })
    }

    /// The full frame's width in pixels, which is the output width when no window is cropped.
    pub fn frame_width(self) -> u32 {
        self.frame_width
    }

    /// The full frame's height in pixels, which is the output height when no window is cropped.
    pub fn frame_height(self) -> u32 {
        self.frame_height
    }

    /// The rectangle of the full frame this request traces.
    pub fn window(self) -> Window {
        self.window
    }

    /// The image width in pixels.
    pub fn width(self) -> u32 {
        self.width
    }

    /// The image height in pixels.
    pub fn height(self) -> u32 {
        self.height
    }

    /// The samples taken per pixel.
    pub fn samples(self) -> u32 {
        self.samples
    }

    /// The pixel count, which every buffer of one image is sized by.
    pub fn pixels(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// Checks the side, pixel and sample bounds of one image.
fn validate_size(width: u32, height: u32, samples: u32) -> Result<(), FinalError> {
    for side in [width, height] {
        if side < MIN_SIDE {
            return Err(FinalError::SideTooSmall { side, min: MIN_SIDE });
        }
        if side > MAX_SIDE {
            return Err(FinalError::SideTooLarge { side, max: MAX_SIDE });
        }
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_PIXELS {
        return Err(FinalError::TooManyPixels { pixels, max: MAX_PIXELS });
    }
    if samples < MIN_SAMPLES {
        return Err(FinalError::TooFewSamples { samples, min: MIN_SAMPLES });
    }
    if samples > MAX_SAMPLES {
        return Err(FinalError::TooManySamples { samples, max: MAX_SAMPLES });
    }
    Ok(())
}

/// What the final render refuses.
///
/// Every variant prints a sentence with the field or the path in it, because a refusal reaches the
/// person who asked for the image and "invalid parameters" costs them the next question. The type is
/// not `Copy`: a write names its destination, and a device's refusal carries the driver's own words.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum FinalError {
    /// A side below [`MIN_SIDE`].
    #[error("a final render's side is at least {min} pixels, and {side} was asked for")]
    SideTooSmall {
        /// The side the request carried.
        side: u32,
        /// The smallest side the crate accepts.
        min: u32,
    },
    /// A side above [`MAX_SIDE`].
    #[error("a final render's side is at most {max} pixels, and {side} was asked for")]
    SideTooLarge {
        /// The side the request carried.
        side: u32,
        /// The largest side the crate accepts.
        max: u32,
    },
    /// An image whose pixel count is past [`MAX_PIXELS`].
    #[error("a final render holds at most {max} pixels, and {pixels} were asked for")]
    TooManyPixels {
        /// The pixel count the request carried.
        pixels: u64,
        /// The largest image the crate accepts.
        max: u64,
    },
    /// A sample count below [`MIN_SAMPLES`].
    #[error("a final render takes at least {min} sample per pixel, and {samples} were asked for")]
    TooFewSamples {
        /// The sample count the request carried.
        samples: u32,
        /// The fewest samples the crate accepts.
        min: u32,
    },
    /// A sample count above [`MAX_SAMPLES`].
    #[error("a final render takes at most {max} samples per pixel, and {samples} were asked for")]
    TooManySamples {
        /// The sample count the request carried.
        samples: u32,
        /// The most samples the crate accepts.
        max: u32,
    },
    /// A bounce count outside its range.
    #[error("a final render takes {min} to {max} bounces, and {bounces} was asked for")]
    Bounces {
        /// The bounce count the request carried.
        bounces: u32,
        /// The fewest bounces the crate accepts.
        min: u32,
        /// The most bounces the crate accepts.
        max: u32,
    },
    /// A sample clamp outside its range or not a number.
    #[error("a sample clamp is 0 (off) to {max}, and {value} was asked for")]
    SampleClamp {
        /// The value the request carried.
        value: f32,
        /// The largest clamp the crate accepts.
        max: f32,
    },
    /// An indirect clamp outside its range or not a number.
    #[error("an indirect clamp is 0 (off) to {max}, and {value} was asked for")]
    IndirectClamp {
        /// The value the request carried.
        value: f32,
        /// The largest clamp the crate accepts.
        max: f32,
    },
    /// A crop rectangle that does not lie inside the image it crops.
    #[error("a {image_width} by {image_height} image has no {width} by {height} crop at {x},{y}")]
    CropOutsideImage {
        /// The crop's first column.
        x: u32,
        /// The crop's first row.
        y: u32,
        /// The crop's width.
        width: u32,
        /// The crop's height.
        height: u32,
        /// The source image's width.
        image_width: u32,
        /// The source image's height.
        image_height: u32,
    },
    /// A camera window that does not lie inside the full frame.
    #[error("a final render window of {width} by {height} at {x},{y} leaves the {frame_width} by {frame_height} frame")]
    WindowOutsideFrame {
        /// The window's first column.
        x: u32,
        /// The window's first row.
        y: u32,
        /// The window's width.
        width: u32,
        /// The window's height.
        height: u32,
        /// The full frame's width.
        frame_width: u32,
        /// The full frame's height.
        frame_height: u32,
    },
    /// A frame with more triangles than one render accepts.
    #[error("a final render holds at most {max} triangles, and this frame has {count}")]
    TooManyTriangles {
        /// The triangle count the frame carried.
        count: usize,
        /// The most triangles the crate accepts.
        max: usize,
    },
    /// A hardware ray-tracing scene count past what its acceleration structures can name (Y84).
    #[error("a ray-tracing scene holds at most {max} {what}, and {count} were asked for")]
    RtSceneLimit {
        /// What the scene has too many of, in prose.
        what: &'static str,
        /// The count the scene carried.
        count: usize,
        /// The most the acceleration structures accept.
        max: usize,
    },
    /// A mesh the tracer cannot read: a triangle index past its vertices, or half a triangle.
    #[error("a mesh names the triangle index {index}, which it does not have; a final render refuses it")]
    MalformedMesh {
        /// The index that is not a whole triangle of the mesh.
        index: usize,
    },
    /// An image whose sides do not multiply out to a buffer.
    #[error("a {width} by {height} image has no pixels to trace")]
    ImageSize {
        /// The width the request carried.
        width: u32,
        /// The height the request carried.
        height: u32,
    },
    /// An accumulator the tracer did not write: the wrong length, or no samples.
    #[error(
        "a {width} by {height} image at {samples} samples needs {width} × {height} accumulated pixels, and {pixels} \
         arrived; a final render refuses it"
    )]
    Accumulation {
        /// How many accumulated pixels the device handed back.
        pixels: usize,
        /// The width the render asked for.
        width: u32,
        /// The height the render asked for.
        height: u32,
        /// The sample count the render took.
        samples: u32,
    },
    /// The device could not run the tracer: no adapter, a shader that does not compile, a map that
    /// never lands. The reason is the driver's own sentence.
    #[error("the final render's device cannot trace: {reason}")]
    Device {
        /// What the device or the driver said.
        reason: String,
    },
    /// A studio radiance that is not a finite, non-negative number.
    #[error("the studio behind the scene is a radiance of zero or more, and {value} was asked for")]
    Environment {
        /// The value the request carried.
        value: f32,
    },
    /// A lens radius or a focus distance outside the range a camera accepts.
    #[error(
        "a lens takes a radius of 0 to 500 mm and a focus of at least 1 mm, and {aperture} at {focus} micrometres was asked for"
    )]
    Lens {
        /// The radius the request carried, in micrometres.
        aperture: i64,
        /// The focus distance the request carried, in micrometres.
        focus: i64,
    },
    /// An exposure that is not a positive number of stops.
    #[error("an exposure is a positive number of stops, and {exposure} was asked for")]
    Exposure {
        /// The value the request carried.
        exposure: f32,
    },
    /// A denoise strength outside zero to one, or not a number.
    #[error("a denoise strength is between 0 and 1, and {strength} was asked for")]
    DenoiseStrength {
        /// The value the request carried.
        strength: f32,
    },
    /// The learned denoise pass cannot run on this adapter.
    #[error("the learned denoise pass cannot run on this adapter: {reason}")]
    NeuralUnavailable {
        /// What the adapter or the driver said.
        reason: String,
    },
    /// A learned denoise tile past the limit the adapter can allocate.
    #[error("a learned denoise tile holds at most {max} pixels, and {pixels} were asked for")]
    NeuralTile {
        /// The pixels the tile would hold.
        pixels: u64,
        /// The most the pass accepts or the adapter can bind.
        max: u64,
    },
    /// A weight asset that cannot be read.
    #[error("the learned denoise weights are unreadable: {reason}")]
    NeuralWeights {
        /// What is wrong with the asset.
        reason: String,
    },
    /// A time budget outside its range or not a number.
    #[error("a render time budget is 0 to {max} seconds, and {seconds} was asked for")]
    TimeBudget {
        /// The seconds the request carried.
        seconds: f32,
        /// The longest budget the crate accepts.
        max: f32,
    },
    /// A photon count outside its range.
    #[error("a photon map emits {min} to {max} photons, and {count} was asked for")]
    PhotonCount {
        /// The photon count the request carried.
        count: u32,
        /// The fewest photons the crate accepts.
        min: u32,
        /// The most photons the crate accepts.
        max: u32,
    },
    /// A photon grid resolution outside its range.
    #[error("a photon map grid is {min} to {max} cells along its longest side, and {resolution} was asked for")]
    PhotonResolution {
        /// The grid resolution the request carried.
        resolution: u32,
        /// The fewest cells the crate accepts along the longest side.
        min: u32,
        /// The most cells the crate accepts along the longest side.
        max: u32,
    },
    /// A photon map hash grid whose table would exceed the memory cap (Y33).
    #[error("a photon map hash grid needs {bytes} bytes and keeps at most {max}")]
    PhotonMemory {
        /// The bytes the table would hold.
        bytes: u64,
        /// The most bytes a photon grid keeps.
        max: u64,
    },
    /// A look number outside its bound or not a number.
    #[error("a look's {field} is between {min} and {max}, and {value} was asked for")]
    Look {
        /// The field the look carried.
        field: &'static str,
        /// The value the look carried.
        value: f32,
        /// The smallest value the field accepts.
        min: f32,
        /// The largest value the field accepts.
        max: f32,
    },
    /// Two pictures a blend was asked to mix that are not the same size.
    #[error("a blend takes two pictures of one size, and {width} by {height} met {other_width} by {other_height}")]
    MismatchedPictures {
        /// The first picture's width.
        width: u32,
        /// The first picture's height.
        height: u32,
        /// The second picture's width.
        other_width: u32,
        /// The second picture's height.
        other_height: u32,
    },
    /// A progress counter that belongs to another request's sample count.
    #[error("this render takes {samples} samples and its counter carries {total}; one progress bar, one render")]
    Progress {
        /// The counter's own total.
        total: u32,
        /// The request's sample count.
        samples: u32,
    },
    /// An image that could not be encoded.
    #[error("a final render could not be encoded as a PNG: {reason}")]
    Image {
        /// What the encoder said.
        reason: String,
    },
    /// An image that could not be written to its destination.
    #[error("a final render could not write {}: {reason}", path.display())]
    Write {
        /// The destination that failed.
        path: std::path::PathBuf,
        /// What the filesystem said.
        reason: String,
    },
    /// A render the person stopped: nothing was written and the session returns to idle.
    #[error("the final render was cancelled after {samples} of {total} samples, and no image was written")]
    Cancelled {
        /// How many samples were taken before the cancel.
        samples: u32,
        /// How many the request asked for.
        total: u32,
    },
    /// A frame with more live scene lights than one mixed render keeps channels for.
    #[error("a light mix keeps {max} scene lights and this frame carries {lights}")]
    LightMixTooMany {
        /// How many live scene lights the frame carries.
        lights: usize,
        /// The most lights a mix keeps.
        max: u32,
    },
    /// A light mix whose kept per-light pictures would exceed the memory cap.
    #[error("a light mix of this image needs {bytes} bytes and keeps at most {max}")]
    LightMixMemory {
        /// The bytes the mixed picture would hold.
        bytes: u64,
        /// The most bytes a mix keeps.
        max: u64,
    },
    /// A light mix that cannot share a run with another render setting.
    #[error("a light mix cannot run with {feature}: the mix recombines the kept per-light pictures")]
    LightMixIncompatible {
        /// The setting that has no per-light channel.
        feature: &'static str,
    },
    /// A per-light mix factor that is not a finite non-negative number.
    #[error("a light mix factor is zero or a positive number, and {value} was asked for")]
    MixScale {
        /// The value the factor carried.
        value: f32,
    },
    /// A recombination asked of pictures that kept no per-light channels.
    #[error("this render kept no light mix; render with the light mix switched on to recombine it")]
    LightMixMissing,
    /// A legacy GPU load value outside the accepted compatibility range (Y63).
    #[error("a render's GPU load value is {min} to {max} percent, and {percent} was asked for")]
    GpuLoadLimit {
        /// The percentage the request carried.
        percent: u32,
        /// The lowest percentage accepted.
        min: u32,
        /// The highest percentage accepted.
        max: u32,
    },
    /// A fresh light-candidate count outside its range (Y29).
    #[error("a reservoir draws {min} to {max} light samples per vertex, and {count} were asked for")]
    ReservoirLights {
        /// The candidate count the request carried.
        count: u32,
        /// The fewest candidates the crate accepts.
        min: u32,
        /// The most candidates the crate accepts.
        max: u32,
    },
    /// A reservoir whose per-pixel storage would exceed the memory cap (Y29).
    #[error("a reservoir needs {bytes} bytes for this image and keeps at most {max}")]
    ReservoirMemory {
        /// The bytes the reservoir would hold.
        bytes: u64,
        /// The most bytes a reservoir keeps.
        max: u64,
    },
    /// A direct-light reservoir that cannot share a run with another render setting (Y29).
    #[error("a direct-light reservoir cannot run with {feature}: it averages several lights per vertex")]
    ReservoirIncompatible {
        /// The setting that has no per-light or per-lane channel for the reservoir.
        feature: &'static str,
    },
    /// A spectral render that cannot share a run with another render setting (Y35).
    #[error("a spectral render cannot run with {feature}: the spectral path samples one wavelength per path")]
    SpectralIncompatible {
        /// The setting that has no wavelength channel.
        feature: &'static str,
    },
    /// A volume parameter outside its range or not a finite number (Y72).
    #[error("the volume's {field} is {min} to {max}, and {value} was asked for")]
    Volume {
        /// The named field the refusal is about.
        field: &'static str,
        /// The value the request carried.
        value: f32,
        /// The smallest accepted value.
        min: f32,
        /// The largest accepted value.
        max: f32,
    },
    /// A file format name the image writer does not know (Y35).
    #[error("a final render writes png, png16 or tiff16, and `{name}` was asked for")]
    OutputFormat {
        /// The format word the caller asked for.
        name: String,
    },
    /// A denoise level count outside zero to the filter's fixed depth (Y40).
    #[error("a render's denoise levels are {min} to {max}, and {levels} was asked for")]
    DenoiseLevels {
        /// The level count the request carried.
        levels: u32,
        /// The fewest levels accepted.
        min: u32,
        /// The most levels accepted.
        max: u32,
    },
    /// A render metadata block that could not be read or did not match the canonical form (Y47).
    #[error("the render metadata cannot be read: {reason}")]
    Metadata {
        /// What was wrong with the block.
        reason: String,
    },
    /// An AOV channel name the diagnostic writer does not know (Y40).
    #[error(
        "a render's AOVs are raw, direct, indirect, albedo, normal, distance, variance or visibility, and `{name}` was asked for"
    )]
    AovName {
        /// The channel word the caller asked for.
        name: String,
    },
    /// Two pictures a metric was asked to compare that are not the same non-empty size (Y36).
    #[error("a metric compares two pictures of one size, and {picture} met {reference} pixels")]
    MetricLength {
        /// How many pixels the measured picture holds.
        picture: usize,
        /// How many pixels the reference holds.
        reference: usize,
    },
    /// A render setting the standalone CPU backend does not implement (Y92).
    #[error("the CPU render backend does not support {feature}")]
    CpuUnsupported {
        /// What the request asked the CPU backend to do.
        feature: &'static str,
    },
}

impl FinalError {
    /// Whether this refusal means "the person stopped the render", which a surface reports as itself.
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::Cancelled { .. })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_print_sized_request_is_accepted() {
        // A4 at 300 dpi, the size a catalogue page is printed at.
        let request = Request::new(2480, 3508, 512).expect("A4 at 300 dpi is a legal request");
        assert_eq!(request.width(), 2480);
        assert_eq!(request.height(), 3508);
        assert_eq!(request.pixels(), 8_699_840);
        assert_eq!(request.samples(), 512);
    }

    #[test]
    fn both_end_points_of_every_number_are_refused_by_name() {
        let small = Request::new(MIN_SIDE - 1, 100, 1).expect_err("a side below the floor is a mistake");
        assert!(small.to_string().contains(&(MIN_SIDE - 1).to_string()), "{small}");
        assert!(small.to_string().contains(&MIN_SIDE.to_string()), "the sentence names the bounds: {small}");
        assert!(Request::new(MIN_SIDE, MIN_SIDE, MIN_SAMPLES).is_ok(), "the floor itself is legal");

        let large = Request::new(100, MAX_SIDE + 1, 1).expect_err("a side past the cap is refused");
        assert!(matches!(large, FinalError::SideTooLarge { side, max } if side == MAX_SIDE + 1 && max == MAX_SIDE));

        let many = Request::new(4001, 4000, 1).expect_err("16 megapixels is the cap, not one pixel more");
        assert!(matches!(many, FinalError::TooManyPixels { pixels, max } if pixels == 16_004_000 && max == MAX_PIXELS));
        assert!(Request::new(4000, 4000, 1).is_ok(), "the cap itself is legal");

        let few = Request::new(100, 100, MIN_SAMPLES - 1).expect_err("a sample count of zero draws nothing");
        assert!(matches!(few, FinalError::TooFewSamples { samples, min } if samples == 0 && min == MIN_SAMPLES));

        let too_many = Request::new(100, 100, MAX_SAMPLES + 1).expect_err("a sample count past the cap is refused");
        assert!(
            matches!(too_many, FinalError::TooManySamples { samples, max } if samples == MAX_SAMPLES + 1 && max == MAX_SAMPLES)
        );
    }

    #[test]
    fn the_pixel_cap_is_not_multiplied_into_an_overflow() {
        // Two sides inside the per-side cap whose product would wrap a `u32` in 32-bit arithmetic: the
        // pixel count is `u64` for exactly this request.
        let wide = Request::new(MAX_SIDE, MAX_SIDE, 1).expect_err("8192 squared is past the pixel cap");
        assert!(matches!(wide, FinalError::TooManyPixels { pixels, .. } if pixels == 67_108_864), "{wide}");
    }
}
