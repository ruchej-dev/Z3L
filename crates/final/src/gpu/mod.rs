//! The tracer on the device: the WGSL integrator, its buffers and the read-back.
//!
//! The crate borrows a [`wgpu::Device`] the shell already made — it opens no instance, chooses no
//! adapter and knows no surface — and owns exactly three things: the compute pipeline, the frame
//! uploaded as faces and nodes, and an accumulator that is read back and averaged. A render is a
//! loop of one dispatch per sample, so the progress a person watches and the cancel they press are
//! the loop's own counters rather than a guess (`crate::job`).
//!
//! The frame is cached by revision: the BVH is the expensive part of a final render (tens of
//! milliseconds for a kitchen) and a second image of the same document must not rebuild it. The key
//! is a revision number the shell supplies — a document counter, never a wall clock — so the same
//! document twice builds one tree and a changed one builds a second (`AGENTS.md` §4.2).
//!
//! Why one sample per dispatch instead of a loop inside the shader: a submit is the point at which a
//! cancel is honoured and the progress bar moves, and a storage buffer is the only thing a shader can
//! accumulate into. The cost is one fence per sample, small against a sample that traces an image.
//!
//! Why sample-major rather than strip-major (Y6): the accumulators of every band stay on the device
//! for the whole run, so one sample over the whole image refines the picture already on screen instead
//! of finishing a strip nobody can see. A checkpoint averages the accumulators down to a display-sized
//! picture on the device (`gpu/reduce.wgsl`) and only that picture crosses the bus, because a plate's
//! accumulator is half a gigabyte.
//!
//! Refuses: a device that cannot compile the shader or allocate a buffer is a [`FinalError::Device`]
//! with the driver's own sentence; a size or a frame past the crate's caps is the cap's own error.
//!
//! Changes when: the shader's interface, the accumulator's layout or the cache's key changes.

pub(crate) mod denoise;
pub mod device;
pub(crate) mod layout;
pub mod pipeline_cache;
pub(crate) mod rt;

pub use device::{
    DeviceProbe, OpenedDevice, SmokeHit, TraceBackend, open_device, open_device_with, ray_query_supported,
    smoke_ray_query, with_pipeline_cache, with_ray_query,
};
pub use pipeline_cache::{
    CacheReject, MAX_PIPELINE_CACHE_BYTES, PipelineCacheKey, PipelineTiming, WGPU_VERSION, decode_pipeline_cache,
    encode_pipeline_cache, shader_build_id,
};

pub(crate) use layout::Uniform;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use wgpu::util::DeviceExt as _;

use geom::DVec3;
use scene::{Camera, Lighting, SceneFrame};

use crate::image::{Aov, Image};
use crate::job::{RenderTiming, Revisions};
use crate::soup::faces_of;
use crate::{Bvh, FinalError, Request};

/// The most pixels one accumulator buffer holds.
///
/// A device's largest storage binding is 128 MB by default and the accumulator is 176 bytes per
/// pixel — its sums, its second moment, the guide with its geometric normal, roughness and material
/// id (Y41), the split direct/indirect light (Y21) and the primary shadow visibility (Y40) — so half
/// a million pixels is a band of 88 MB that fits on any device the editor runs on. The image is
/// traced in bands of whole rows, which keeps the cap on the operator's paper rather than the binding.
const MAX_STRIP_PIXELS: u64 = 500_000;

/// The longest side of a snapshot, in pixels.
///
/// A picture the shell shows is a display picture: two thousand pixels is the room of a place on a
/// large screen, and a bigger one would cost a quarter of a gigabyte a second across the bus for
/// pixels nobody can see. A thousand was visibly soft on a print plate, whose preview was averaged
/// down and then stretched back over the room (U161). The finished image is unaffected — the file is
/// written from the accumulators.
const SNAPSHOT_LONG_SIDE: u32 = 2048;

/// The shortest time between two snapshots of one run.
///
/// Four pictures a second is what a person reads as "it is moving" and what keeps the reduce pass, the
/// read-back and the tone map off the critical path of a sample: at a print plate that is one
/// checkpoint every couple of samples, and it costs a fraction of the sample it interrupts.
const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(250);

/// How many snapshots a run publishes however short it is.
///
/// An interval alone would publish nothing for a draft that takes 60 ms, and a page with no picture is
/// the defect this task exists to close. So a run also publishes at evenly spaced sample counts, and
/// the two rules together cover a second-long draft and a minute-long plate.
const MIN_CHECKPOINTS: u32 = 8;

/// How many rows beyond the ones a band owns the filter reads, so its widest tap has a neighbour.
///
/// The à-trous kernel is five taps wide and its last level steps the doubling of `LEVELS`, so a pixel
/// at the band's edge reaches that many rows past it. Those rows are not traced twice — the
/// accumulators of the whole image are held for the run — they are read out of the neighbouring
/// band's buffer.
fn pad_rows() -> u32 {
    crate::denoise_pad_rows()
}

/// How a run's snapshots are sized: the block one snapshot pixel averages and the picture it makes.
///
/// The block is a power of two, so the bands of the run — which own whole blocks each — cut the image
/// on the snapshot's own grid and a snapshot pixel is never the average of part of two bands. One
/// block is a snapshot pixel for pixel when the image already fits [`SNAPSHOT_LONG_SIDE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SnapshotShape {
    /// How many image pixels a snapshot pixel averages, on both axes.
    stride: u32,
    /// The snapshot's width in pixels.
    width: u32,
    /// The snapshot's height in pixels.
    height: u32,
}

impl SnapshotShape {
    /// The shape a snapshot of a `width` by `height` image has.
    fn of(width: u32, height: u32) -> Self {
        let longest = width.max(height).max(1);
        let mut stride = 1u32;
        while longest.div_ceil(stride) > SNAPSHOT_LONG_SIDE {
            stride = stride.saturating_mul(2);
        }
        Self { stride, width: width.max(1).div_ceil(stride), height: height.max(1).div_ceil(stride) }
    }

    /// How many pixels the picture has.
    fn pixels(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// The default Balanced target duration of one GPU batch (Y70): 16 ms is the top of the 8–16 ms
/// band whose adaptive tile still keeps p95 at or under 16 ms while giving a preview roughly twice
/// the throughput of the Y65 8 ms default (measured 0.89 vs 0.47 Msample-px/s on the etalon scene).
pub const DEFAULT_BATCH_TARGET: Duration = Duration::from_millis(16);

/// The batch target of an interactive preview draft (Y70): 8 ms keeps the draft's individual
/// batches short for a responsive camera move; the draft has only 480 px and four samples.
pub const INTERACTIVE_BATCH_TARGET: Duration = Duration::from_millis(8);

/// The batch target of a progressive preview (Y70): the Balanced mode, p95 within 16 ms.
pub const PROGRESSIVE_BATCH_TARGET: Duration = Duration::from_millis(16);

/// The batch target of an explicit final render (Y70): 256 ms lets the adaptive balanced tile grow
/// to the roughly 400 px square that occupies the device's SMs, restoring full-render throughput
/// to within a few percent of the single-tile-per-band baseline (measured 1.37 vs 1.41 Msample-px/s).
/// A cancel is answered inside the 50 ms budget by the timed poll in [`wait_tile`].
pub const FINAL_BATCH_TARGET: Duration = Duration::from_millis(256);

/// How many tiles one final-mode submission carries (Y79): each tile owns one aligned slice of its
/// band's uniform buffer, and the whole batch crosses the queue as one submit and one completion wait.
const BATCH_TILES: usize = 64;

/// The target the initial tile side is scaled from (Y70): 64 px at 8 ms, square-root scaled.
const REFERENCE_BATCH_TARGET_MS: f32 = 8.0;

/// The side of the first tile a sample is split into (Y65): 64 × 64 px is small enough that its
/// first batch is a few milliseconds on a heavy scene, and the scheduler grows or shrinks it from
/// the measured completion time.
const INITIAL_TILE_SIDE: u32 = 64;

/// The smallest tile is 48 × 48 px: 36 workgroups, one wave on a typical GPU. Shrinking below one
/// workgroup-latency wave does not shorten a batch on a heavy scene; it only multiplies submits, so
/// 48 is the practical lower bound of the adaptive scheduler.
const MIN_TILE_SIDE: u32 = 48;

/// The largest tile keeps a batch bounded even on a tiny frame or an idle load; it also lets a
/// probe request one whole band as a single-tile baseline (Y65).
const MAX_TILE_SIDE: u32 = 8192;

/// A batch slower than this is shrunk at once instead of smoothed (Y65: 20–25 ms threshold).
const BATCH_SHRINK_THRESHOLD_MS: f32 = 22.0;

/// Exponential smoothing of the tile area when a batch is faster than the target or between the
/// target and the hard shrink threshold; shrinking below the target is faster than growing.
const BATCH_GROW_SMOOTHING: f32 = 0.35;
const BATCH_SHRINK_SMOOTHING: f32 = 0.5;

/// How many recent batch timings one report keeps; the count, total and maximum cover every batch.
const MAX_RECORDED_BATCHES: usize = 16_384;

/// Adapts the tile side from the measured wall time of completed GPU submissions (Y65).
///
/// One batch is one submit and one per-submission wait, so the measurement is the GPU work plus
/// the submission round trip; no readback and no artificial pause sit in the loop. The side is
/// smoothed, clamped and quantised to the 8 px workgroup so a tile edge never falls inside a
/// workgroup; the lower bound is [`MIN_TILE_SIDE`].
#[derive(Clone, Copy, Debug)]
struct BatchScheduler {
    /// The target batch duration in milliseconds.
    target_ms: f32,
    /// The continuously adapted tile side before quantisation.
    tile_side: f32,
    /// The smallest side a shrink may reach after a shrink that did not improve the time: one
    /// workgroup's latency is a floor on a heavy scene, and chasing below it only multiplies batches.
    floor_side: f32,
    /// The previous row strip's side and mean/max milliseconds, for the plateau test.
    previous: Option<(f32, f32, f32)>,
}

impl BatchScheduler {
    /// A scheduler for `target` milliseconds whose first tile is [`INITIAL_TILE_SIDE`] scaled by
    /// the square root of the target's ratio to [`REFERENCE_BATCH_TARGET_MS`] (Y70): a 16 ms
    /// Balanced batch starts around 90 px and a 256 ms final batch around 362 px, so the first
    /// sample is already near the target instead of spending samples growing from 64 px.
    fn new(target: Duration, override_side: Option<u32>) -> Self {
        let ms = target.as_secs_f64() * 1000.0;
        let target_ms =
            if ms.is_finite() && ms > 0.0 { ms as f32 } else { DEFAULT_BATCH_TARGET.as_secs_f64() as f32 * 1000.0 };
        let scaled = INITIAL_TILE_SIDE as f32 * (target_ms / REFERENCE_BATCH_TARGET_MS).clamp(0.25, 64.0).sqrt();
        let start = override_side.map_or(scaled, |side| side as f32).clamp(MIN_TILE_SIDE as f32, MAX_TILE_SIDE as f32);
        Self { target_ms, tile_side: start, floor_side: MIN_TILE_SIDE as f32, previous: None }
    }

    /// The current tile side in pixels, a multiple of the 8 px workgroup.
    fn side(&self) -> u32 {
        quantize_side(self.tile_side)
    }

    /// Adapts the tile side after one sample of `side` measured `mean` and `max` milliseconds.
    ///
    /// One sample is the unit where the side changes (Y70), so content differences between rows
    /// of the same sample cannot oscillate the size. When a shrunk sample did not get at least
    /// 10 % faster than the previous one, the previous size is restored and becomes the floor:
    /// below that the GPU is dominated by one workgroup's latency and smaller tiles only add
    /// submissions.
    fn observe_sample(&mut self, side: f32, mean: Duration, max: Duration) {
        let mean_ms = (mean.as_secs_f64() * 1000.0) as f32;
        let max_ms = (max.as_secs_f64() * 1000.0) as f32;
        if !mean_ms.is_finite() || mean_ms <= 0.0 || !max_ms.is_finite() || max_ms <= 0.0 {
            return;
        }
        if let Some((previous_side, previous_mean, previous_max)) = self.previous
            && side < previous_side
            && mean_ms >= previous_mean * 0.9
            && max_ms >= previous_max * 0.9
        {
            self.floor_side = self.floor_side.max(previous_side);
            self.tile_side = self.tile_side.max(previous_side);
            self.previous = Some((previous_side, previous_mean.min(mean_ms), previous_max.min(max_ms)));
            return;
        }
        self.previous = Some((side, mean_ms, max_ms));
        // Adapt from the strip's slowest full tile, not its mean: content varies across rows, and
        // sizing for an easy strip lets a heavy strip run far past the target (Y70 measured p95
        // 86 ms for a 32 ms target with the mean). The hard threshold scales with the target so a
        // 32 ms final batch is not shrunk by the preview's 22 ms rule.
        let threshold_ms = BATCH_SHRINK_THRESHOLD_MS.max(self.target_ms * 2.0);
        let driving_ms = max_ms.max(mean_ms * 0.5);
        let ratio = (self.target_ms / driving_ms.max(0.05)).clamp(0.25, 2.0);
        // Over the hard threshold the shrink is immediate so a pathological batch cannot repeat;
        // otherwise the area change is smoothed differently up and down.
        let factor = if driving_ms >= threshold_ms {
            (self.target_ms / driving_ms).clamp(0.25, 1.0)
        } else if ratio < 1.0 {
            1.0 + BATCH_SHRINK_SMOOTHING * (ratio - 1.0)
        } else {
            1.0 + BATCH_GROW_SMOOTHING * (ratio - 1.0)
        };
        let linear = factor.sqrt();
        let next = (self.tile_side * linear).clamp(self.floor_side.max(MIN_TILE_SIDE as f32), MAX_TILE_SIDE as f32);
        self.tile_side = next;
    }
}

/// Rounds a side to a workgroup multiple inside the scheduler's bounds.
fn quantize_side(side: f32) -> u32 {
    let rounded = side.round().clamp(MIN_TILE_SIDE as f32, MAX_TILE_SIDE as f32) as u32;
    rounded.div_ceil(8).saturating_mul(8).clamp(MIN_TILE_SIDE, MAX_TILE_SIDE)
}

/// A band's balanced tile partition (Y70): the grid that covers `rows` x `width` with tiles no
/// larger than `side`, spreading the remainder across every tile instead of leaving a thin strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TileGrid {
    /// How many tiles across the band.
    columns: u32,
    /// The nominal tile width in pixels.
    width: u32,
    /// How many tile rows down the band.
    rows: u32,
    /// The nominal tile height in pixels.
    height: u32,
}

/// Partitions `width` by `rows` into near-equal tiles sized around `side` (Y70).
///
/// Ceil division is used twice: `ceil(width / side)` columns, each `ceil(width / columns)` wide,
/// so a 1568 px band cut at 256 px becomes seven 224 px tiles rather than six 256 px tiles and a
/// thin 32 px remainder that cannot occupy the device. Every tile is within one pixel of the
/// others and the grid covers the band exactly once.
fn tile_grid(width: u32, rows: u32, side: u32) -> TileGrid {
    let side = side.max(1);
    let columns = width.max(1).div_ceil(side).max(1);
    let width = width.max(1).div_ceil(columns).max(1);
    let tile_rows = rows.max(1).div_ceil(side).max(1);
    let height = rows.max(1).div_ceil(tile_rows).max(1);
    TileGrid { columns, width, rows: tile_rows, height }
}

/// How long one cancellation poll waits before checking the flag again (Y70).
///
/// A final render's 32–64 ms tile would otherwise make a cancel wait for a whole batch; polling in
/// short slices keeps the cancel answer inside the 50 ms budget while adding no sleep to the GPU
/// path (the poll returns as soon as the tile's submission completes).
const CANCEL_POLL_SLICE: Duration = Duration::from_millis(8);

/// Waits for one tile submission, checking cancellation every [`CANCEL_POLL_SLICE`] (Y70).
///
/// A cancelled wait returns the refusal at once; the tile still queued finishes in queue order and
/// its accumulators are never announced as a completed sample or published as a checkpoint.
fn wait_tile(device: &wgpu::Device, submission: wgpu::SubmissionIndex, progress: &Progress) -> Result<(), FinalError> {
    loop {
        match device
            .poll(wgpu::PollType::Wait { submission_index: Some(submission.clone()), timeout: Some(CANCEL_POLL_SLICE) })
        {
            Ok(_) => return Ok(()),
            Err(wgpu::PollError::Timeout) => {
                if progress.outdated() {
                    return Err(progress.refusal());
                }
            }
            Err(error) => {
                return Err(FinalError::Device { reason: format!("the device did not finish a sample tile: {error}") });
            }
        }
    }
}

/// The timing record of one render's GPU batches (Y65): a bounded sample of recent durations
/// beside the exact count, total and maximum, which the performance note and tests read.
#[derive(Clone, Debug, Default)]
pub struct BatchReport {
    count: u64,
    total: Duration,
    max: Duration,
    recorded: Vec<Duration>,
    next: usize,
}

impl BatchReport {
    /// Adds one completed batch's wall time.
    fn record(&mut self, elapsed: Duration) {
        self.count = self.count.saturating_add(1);
        self.total = self.total.saturating_add(elapsed);
        if elapsed > self.max {
            self.max = elapsed;
        }
        if self.recorded.len() < MAX_RECORDED_BATCHES {
            self.recorded.push(elapsed);
        } else if let Some(slot) = self.recorded.get_mut(self.next) {
            *slot = elapsed;
            self.next = self.next.saturating_add(1) % MAX_RECORDED_BATCHES;
        }
    }

    /// How many GPU batches ran.
    pub fn batches(&self) -> u64 {
        self.count
    }

    /// The total time spent waiting for the batches.
    pub fn total(&self) -> Duration {
        self.total
    }

    /// The slowest batch in the run.
    pub fn max(&self) -> Duration {
        self.max
    }

    /// The mean batch time in milliseconds.
    pub fn mean_ms(&self) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        self.total.as_secs_f64() * 1000.0 / self.count as f64
    }

    /// The nearest-rank percentile of the recorded batch times in milliseconds.
    pub fn percentile_ms(&self, percentile: f64) -> f64 {
        if self.recorded.is_empty() {
            return 0.0;
        }
        let mut sorted = self.recorded.clone();
        sorted.sort();
        let fraction = percentile.clamp(0.0, 1.0);
        let rank = ((fraction * sorted.len() as f64).ceil() as usize).saturating_sub(1);
        let index = rank.min(sorted.len().saturating_sub(1));
        sorted.get(index).map_or(0.0, |duration| duration.as_secs_f64() * 1000.0)
    }

    /// The median batch time in milliseconds.
    pub fn p50_ms(&self) -> f64 {
        self.percentile_ms(0.50)
    }

    /// The 95th percentile batch time in milliseconds.
    pub fn p95_ms(&self) -> f64 {
        self.percentile_ms(0.95)
    }

    /// The 99th percentile batch time in milliseconds.
    pub fn p99_ms(&self) -> f64 {
        self.percentile_ms(0.99)
    }

    /// The slowest batch in milliseconds.
    pub fn max_ms(&self) -> f64 {
        self.max.as_secs_f64() * 1000.0
    }
}

/// The image rows one band of the accumulator owns, with the buffers and bind groups behind them.
struct Band {
    /// The first image row of the band.
    first_row: u32,
    /// How many rows it owns: whole snapshot blocks.
    rows: u32,
    /// The accumulator the integrator adds into, one [`layout::GpuPixel`] per pixel of the band.
    accumulator: wgpu::Buffer,
    /// The per-pixel per-light sums of a mixed run (Y27): a sixteen-byte dummy when the mix is off.
    mix: wgpu::Buffer,
    /// The band's own uniform: its rows are its own, and one submit dispatches every band at once.
    uniform: wgpu::Buffer,
    /// Group zero of the software integrator for this band: that uniform and the frame's buffers.
    frame: wgpu::BindGroup,
    /// Group zero of the RT integrator: the same bindings without the software BVH nodes (Y85).
    rt_frame: Option<wgpu::BindGroup>,
    /// Group two of the RT integrator: the TLAS and combined table words (Y85).
    rt_acceleration: Option<wgpu::BindGroup>,
    /// Group one of the integrator: the accumulator it adds into and the light-mix buffer.
    tracing: wgpu::BindGroup,
    /// Group zero of the reduce pass: that buffer read, and the block it is averaged by.
    reading: wgpu::BindGroup,
}

/// One tile in a batched final-mode submission (Y79): the band and rectangle its dispatch covers.
#[derive(Clone, Copy)]
struct TileJob {
    band: usize,
    column: u32,
    row: u32,
    width: u32,
    height: u32,
}

/// The accumulators of one run: every band of the image, and the picture its checkpoints are made of.
struct Accumulators {
    /// The bands, in image order; they partition every row of the image exactly once.
    bands: Vec<Band>,
    /// One `vec4` per snapshot pixel: the block's summed radiance and its summed sample count.
    picture: wgpu::Buffer,
    /// Group one of the reduce pass: the picture every band writes its own rows of.
    picture_bind: wgpu::BindGroup,
    /// The picture's size and the block it averages.
    snapshot: SnapshotShape,
}

/// The geometry half of the scene cache: the BVH, its node buffer and the frame's extents.
///
/// Keyed by the geometry revision alone (Y67). A material or light edit keeps this value, so the
/// BVH is neither re-sorted nor re-uploaded; a camera turn changes none of the keys and pays nothing.
struct GeometryCache {
    revision: u64,
    /// The tree over the frame's triangles, kept so a material edit can replace its face records
    /// in place without re-sorting the triangles.
    tree: Bvh,
    /// The nodes as the shader reads them: one buffer, kept alive by the bind groups or by this slot.
    _nodes: wgpu::Buffer,
    face_count: u32,
    node_count: u32,
    bounds: Option<(DVec3, DVec3)>,
}

/// The material half of the scene cache: face records, emitters, packed tables and decor texels.
///
/// Keyed by the material revision (Y67). It rebuilds its buffers from the geometry cache's tree
/// when the material changes, without rebuilding the tree; the decor buffer is replaced only when
/// the packed pictures themselves changed.
struct MaterialCache {
    revision: u64,
    instanced: bool,
    instance_base: u32,
    instance_count: u32,
    _faces: wgpu::Buffer,
    _emitters: wgpu::Buffer,
    /// The static tables, shared-geometry instance records and decor texels/entries in one buffer:
    /// binding 3 carries both because the eight storage bindings per stage leave no ninth slot.
    _tables: wgpu::Buffer,
    decor_base: [u32; 4],
    emissive_flux: [f64; 3],
    /// The emitting faces' bounding sphere and summed flux weight for the light selector (Y90).
    emitter_bundle: [f32; 4],
    emitter_energy: f32,
    /// Whether any uploaded face may be transmissive (Y77), read by the shadow any-hit path.
    has_transmissive: bool,
}

/// The light half of the scene cache: the environment map, IES tables and portal tables.
///
/// Keyed by the light revision and the actual lighting and environment map the run uses, because
/// the render settings (studio, global light, HDRI) can move without a document revision (Y67).
struct LightCache {
    revision: u64,
    lighting: Lighting,
    map: Option<scene::EnvironmentMap>,
    fields: layout::TableFields,
    _scene_data: wgpu::Buffer,
}

/// The three scene caches borrowed together by one run (Y67).
struct FrameResources<'a> {
    geometry: &'a GeometryCache,
    material: &'a MaterialCache,
    light: &'a LightCache,
}

/// The shape a run's reusable buffers were built for (Y67).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RunKey {
    width: u32,
    height: u32,
    mix_channels: u32,
    reservoir: bool,
    photon_bytes: u64,
}

/// The per-run GPU buffers and bind groups, kept between runs of the same shape (Y67).
struct RunCache {
    key: RunKey,
    /// The scene-cache generation the band scene bind groups were built against.
    scene_version: u64,
    accumulators: Accumulators,
    photon_buffer: wgpu::Buffer,
    /// How many bytes this run's buffers hold, which decides whether it may stay pinned (Y74).
    bytes: u64,
}

/// Every input the traced samples depend on (Y74).
///
/// A resumable render continues a pinned accumulation only when this key is equal, so a change the
/// tracer reads — revisions, camera, framing, path settings, volume, photon map, reservoir or the
/// light-mix channels — starts again from sample zero. The post-only settings (exposure, the look,
/// the denoise strength and levels, the learned pass and the diagnostic AOVs) are deliberately
/// absent: they re-filter or re-tone the kept sums without changing what one sample is.
#[derive(Clone, Debug, PartialEq)]
struct TransportKey {
    geometry_revision: u64,
    material_revision: u64,
    light_revision: u64,
    camera: Camera,
    lighting: Lighting,
    environment_map: Option<scene::EnvironmentMap>,
    width: u32,
    height: u32,
    frame_width: u32,
    frame_height: u32,
    window: [u32; 4],
    bounces: u32,
    diffuse_bounces: u32,
    glossy_bounces: u32,
    transmission_bounces: u32,
    sample_clamp: f32,
    indirect_clamp: f32,
    spectral: bool,
    volume: crate::Volume,
    photon_map: bool,
    photon_count: u32,
    photon_resolution: u32,
    reservoir: bool,
    reservoir_lights: u32,
    mix_channels: u32,
    mix_ids: Vec<u64>,
    retire: bool,
    min_samples: u32,
}

/// The last full-resolution accumulation kept so a later render of the same transport inputs resumes
/// from the samples it already took (Y74).
struct PinnedRun {
    /// The transport inputs the kept samples were traced with.
    key: TransportKey,
    /// How many samples are already accumulated in `run`: the sample index a resume starts from.
    samples_taken: u32,
    /// The band accumulators, photon grid and bind groups of that accumulation.
    run: RunCache,
}

/// How one run's sample loop starts (Y74).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TracePlan {
    /// The first sample index to trace: zero for a fresh image, the kept count for a resumed one.
    start: u32,
    /// Whether the sample loop runs at all; false reuses the kept accumulation without a trace.
    trace: bool,
    /// Whether the photon pass runs first; a resumed run keeps the grid it already has.
    photons: bool,
    /// The sample count of the kept accumulation when no sample is traced.
    kept: u32,
}

impl TracePlan {
    /// The plan of a render that traces a fresh image from sample zero.
    const fn fresh() -> Self {
        Self { start: 0, trace: true, photons: true, kept: 0 }
    }
}

/// The phases measured inside one prepared run: the sample loop and the host/GPU filtering (Y82).
#[derive(Clone, Copy, Debug, Default)]
struct PhaseTiming {
    /// The GPU sample loop, zero when a resumed run only re-filtered kept sums.
    trace: Duration,
    /// Read-back, filters, learned pass and accumulation assembly.
    denoise: Duration,
}

/// Whether a run's accumulated buffers of `bytes` stay pinned for the next render (Y74).
///
/// A larger run still renders and answers its picture; its buffers are simply released when it
/// answers, so the next render at the same settings starts from sample zero rather than keeping a
/// second plate's worth of memory alive in the worker.
fn within_pinned_budget(bytes: u64) -> bool {
    bytes <= crate::MAX_PINNED_BYTES
}

/// The tracer's state on the device: its pipelines, the selective scene caches and one reusable
/// run cache.
/// The compiled hardware ray-query integrator beside the always-present software one (Y85).
///
/// Both pipelines run the same WGSL integrator; the RT variant replaces the traversal functions and
/// adds group 2 (the TLAS and the combined mapping/template/instance-key table). Keeping both lets a
/// user or a test switch backends on one tracer without recompiling and leaves the software BVH as
/// the fallback when the experimental pipeline cannot be created.
struct RtIntegrator {
    pipeline: wgpu::ComputePipeline,
    photon_pipeline: wgpu::ComputePipeline,
    /// Group 0 of the RT variant: the same frame bindings as the software scene layout except the
    /// BVH `nodes` buffer, which the RT traversal never reads (this keeps the stage at 8 storage
    /// bindings including the table buffer in group 2).
    scene_layout: wgpu::BindGroupLayout,
    /// Group 2: binding 0 is the TLAS, binding 1 the table words.
    layout: wgpu::BindGroupLayout,
}

/// The RT variant of `shader.wgsl`: the same integrator with `enable wgpu_ray_query;`, the
/// software traversal block replaced by `trace_rt.wgsl`, and the unused `nodes` binding removed so
/// the stage stays within the eight storage bindings when group 2 adds the table words (Y85).
pub(crate) fn rt_shader_source() -> String {
    const BEGIN: &str = "// Z3L_TRACE_SOFTWARE_BEGIN";
    const END: &str = "// Z3L_TRACE_SOFTWARE_END";
    const NODES: &str = "@group(0) @binding(2) var<storage, read> nodes: array<Node>;";
    let software = include_str!("shader.wgsl");
    let traversal = include_str!("trace_rt.wgsl");
    let Some(start) = software.find(BEGIN) else { return software.to_owned() };
    let Some(offset) = software[start..].find(END) else { return software.to_owned() };
    let end = start.saturating_add(offset);
    let mut source = String::with_capacity(software.len().saturating_add(traversal.len()));
    source.push_str("enable wgpu_ray_query;\n");
    source.push_str(&software[..start]);
    source.push_str(traversal);
    source.push_str(&software[end..]);
    source.replace(NODES, "// The RT variant omits the software BVH node buffer; group 2 carries the TLAS and tables.")
}

/// Compiles the hardware ray-query variant and its three-group layouts, or answers `None` when the
/// device, driver or validator refuses it, leaving the software BVH as the integrator (Y85).
fn build_rt_integrator(
    device: &wgpu::Device,
    image_layout: &wgpu::BindGroupLayout,
    cache: Option<&wgpu::PipelineCache>,
    phases: &mut pipeline_cache::BuildPhases,
) -> Option<RtIntegrator> {
    if !ray_query_supported(device.features()) {
        return None;
    }
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let built = {
        let storage = |read_only: bool| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render RT scene layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniform>() as u64),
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
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(false),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
            ],
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render RT acceleration layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::AccelerationStructure { vertex_return: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
            ],
        });
        let module = phases.timed_shader(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Z3L final render RT integrator"),
                source: wgpu::ShaderSource::Wgsl(rt_shader_source().into()),
            })
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render RT pipeline layout"),
            bind_group_layouts: &[Some(&scene_layout), Some(image_layout), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = phases.timed_pipeline(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Z3L final render RT pipeline"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache,
            })
        });
        let photon_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render RT photon pipeline layout"),
            bind_group_layouts: &[Some(&scene_layout), None, Some(&layout)],
            immediate_size: 0,
        });
        let photon_pipeline = phases.timed_pipeline(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Z3L final render RT photon pipeline"),
                layout: Some(&photon_layout),
                module: &module,
                entry_point: Some("photons"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache,
            })
        });
        Some(RtIntegrator { pipeline, photon_pipeline, scene_layout, layout })
    };
    let refusal = pollster::block_on(scope.pop());
    if refusal.is_some() {
        return None;
    }
    built
}

pub struct Tracer {
    pipeline: wgpu::ComputePipeline,
    photon_pipeline: wgpu::ComputePipeline,
    reduce: wgpu::ComputePipeline,
    denoise: denoise::GpuDenoise,
    scene_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    reduce_source_layout: wgpu::BindGroupLayout,
    reduce_output_layout: wgpu::BindGroupLayout,
    geometry: Option<GeometryCache>,
    material: Option<MaterialCache>,
    light: Option<LightCache>,
    run: Option<RunCache>,
    /// The accumulation a resumable full render left, kept apart from the drafts and previews that
    /// use `run` so another image size or sample plan cannot evict it (Y74).
    pinned: Option<PinnedRun>,
    /// The independent revisions the current scene caches were prepared for (Y67).
    revisions: Option<Revisions>,
    /// Incremented whenever a scene buffer bound by a run is replaced.
    scene_version: u64,
    builds: usize,
    material_builds: usize,
    light_builds: usize,
    run_builds: usize,
    bind_builds: usize,
    uploaded_bytes: u64,
    /// The batches of the last run, for probes and tests (Y65).
    last_batches: Mutex<BatchReport>,
    /// The sample count the last render resumed from, or `None` when it started from sample zero.
    last_resumed_from: Option<u32>,
    /// How many samples the last render traced in that call (Y74).
    last_samples_traced: u32,
    /// How long the last `prepare_revisions` took (Y82): the build phase of the next render.
    last_prepare: Duration,
    /// The phases of the last completed render (Y82).
    last_timing: RenderTiming,
    /// Whether the device the tracer borrows enabled hardware ray query (Y83).
    ray_query: bool,
    /// The compiled RT pipelines when the device and shader support them (Y85).
    rt_integrator: Option<RtIntegrator>,
    /// The tracing backend the next render uses; RT by default when the pipelines exist (Y85).
    backend: TraceBackend,
    /// The RT table offsets carried in the uniform for the current scene (Y85).
    rt_uniform: [u32; 4],
    /// The hardware-ray-tracing acceleration structures for the current geometry (Y84).
    rt: Option<rt::RtScene>,
    /// How many BLAS objects the RT scene built over the tracer's life (Y84).
    blas_builds: usize,
    /// How many TLAS rebuilds the RT scene made (Y84).
    tlas_builds: usize,
    /// How many mapping-table rebuilds the RT scene made (Y84).
    rt_mapping_builds: usize,
    /// The aligned byte stride between the dynamic-offset uniform slots of one band (Y79).
    uniform_stride: u64,
    /// The device pipeline cache the tracer's compute pipelines were created with (Y91).
    pipeline_cache: Option<wgpu::PipelineCache>,
    /// How long shader modules, pipelines and the whole construction took, and cache status (Y91).
    pipeline_timing: pipeline_cache::PipelineTiming,
}

impl Tracer {
    /// Compiles the integrator for `device`.
    ///
    /// The pipeline is created once for the life of the tracer, which is what makes a second image of
    /// the same session cheap: only the frame and the accumulator differ between renders. On a
    /// device that enables `Features::PIPELINE_CACHE` the tracer still makes an empty cache so
    /// [`Tracer::pipeline_cache_data`] can hand a blob to a later run; this constructor offers no
    /// stored blob and is the one callers that do not persist a cache use.
    pub fn new(device: &wgpu::Device) -> Result<Self, FinalError> {
        Self::new_with_pipeline_cache(device, None)
    }

    /// Compiles the integrator, offering `cached` as a stored pipeline-cache blob (Y91).
    ///
    /// `cached` must be the payload of this build's keyed envelope for this adapter; the shell
    /// checks the envelope before calling. An empty or rejected blob becomes a fresh cache
    /// (`fallback: true`), and if pipeline creation still reports a validation error the tracer is
    /// rebuilt without the cached blob so a foreign or broken cache can never block a render.
    pub fn new_with_pipeline_cache(device: &wgpu::Device, cached: Option<&[u8]>) -> Result<Self, FinalError> {
        match Self::build(device, cached) {
            Ok(tracer) => Ok(tracer),
            Err(error) if cached.is_some() => {
                let mut tracer = Self::build(device, None).map_err(|_| error.clone())?;
                tracer.pipeline_timing.fallback =
                    Some(format!("cached pipeline blob was rejected: {error}; rebuilt without cache"));
                Ok(tracer)
            }
            Err(error) => Err(error),
        }
    }

    fn build(device: &wgpu::Device, cached: Option<&[u8]>) -> Result<Self, FinalError> {
        let total_started = Instant::now();
        let mut phases = pipeline_cache::BuildPhases::default();
        // The pipeline cache is created before any pipeline and dropped on a refused blob. A
        // validation error raised while creating it is caught here and retried as a fresh cache.
        let mut cache_fallback = None;
        let pipeline_cache = match pipeline_cache::create(device, cached) {
            Some(cache) => {
                let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
                let refused = pollster::block_on(scope.pop());
                if let Some(error) = refused {
                    cache_fallback = Some(format!("pipeline cache creation was refused: {error}"));
                    drop(cache);
                    pipeline_cache::create(device, None)
                } else {
                    Some(cache)
                }
            }
            None => None,
        };
        let cache = pipeline_cache.as_ref();
        // A shader that does not compile is a sentence the shell shows, not a process that dies inside
        // the driver: the scope catches what creation would otherwise report as a panic.
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = phases.timed_shader(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Z3L final render integrator"),
                source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
            })
        });
        let storage = |read_only: bool| wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render scene layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Uniform>() as u64),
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
                    ty: storage(true),
                    count: None,
                },
                // The light tables: environment map, IES profiles and portal meshes, separate from
                // the material/decor buffer so material and light edits re-upload only their own
                // buffer (Y67). The eight storage bindings per stage are now all spent.
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
                // The world-space photon grid: fixed-point flux channels and a count per cell.
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(false),
                    count: None,
                },
                // The emitting faces and the alias table that samples one of them by power (Y18).
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
            ],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render accumulator layout"),
            entries: &[
                // One pixel's sums, its second moment and its guide: one buffer, one binding.
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(false),
                    count: None,
                },
                // The per-pixel per-light sums of a mixed render (Y27), beside the accumulator.
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(false),
                    count: None,
                },
            ],
        });
        // The reduce pass reads one band's accumulator and writes its rows of the snapshot picture:
        // two groups, because the source changes with the band and the picture does not.
        let reduce_source_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render reduce source layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: storage(true),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<layout::ReduceUniform>() as u64),
                    },
                    count: None,
                },
            ],
        });
        let reduce_output_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Z3L final render reduce picture layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: storage(false),
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render pipeline layout"),
            bind_group_layouts: &[Some(&scene_layout), Some(&image_layout)],
            immediate_size: 0,
        });
        let pipeline = phases.timed_pipeline(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Z3L final render pipeline"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache,
            })
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(FinalError::Device { reason: format!("the integrator does not compile: {error}") });
        }
        // The photon pass is the same module's second entry point, sharing the scene's bindings: one
        // dispatch emits every photon of a run into the world grid the gather reads (Y26).
        let photon_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render photon pipeline layout"),
            bind_group_layouts: &[Some(&scene_layout)],
            immediate_size: 0,
        });
        let photon_pipeline = phases.timed_pipeline(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Z3L final render photon pipeline"),
                layout: Some(&photon_layout),
                module: &shader,
                entry_point: Some("photons"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache,
            })
        });
        // The checkpoint's pass is its own module: one entry point that averages a band down to the
        // picture the shell shows, and no scene at all.
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let reduce_shader = phases.timed_shader(|| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Z3L final render reduce"),
                source: wgpu::ShaderSource::Wgsl(include_str!("reduce.wgsl").into()),
            })
        });
        let reduce_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Z3L final render reduce pipeline layout"),
            bind_group_layouts: &[Some(&reduce_source_layout), Some(&reduce_output_layout)],
            immediate_size: 0,
        });
        let reduce = phases.timed_pipeline(|| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("Z3L final render reduce pipeline"),
                layout: Some(&reduce_layout),
                module: &reduce_shader,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache,
            })
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(FinalError::Device { reason: format!("the checkpoint's pass does not compile: {error}") });
        }
        let gpu_denoise = denoise::GpuDenoise::new(device, cache, &mut phases)?;
        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(1);
        let uniform_size = std::mem::size_of::<Uniform>() as u64;
        let uniform_stride = uniform_size.div_ceil(alignment).saturating_mul(alignment);
        let rt_integrator = build_rt_integrator(device, &image_layout, cache, &mut phases);
        let cache_created = pipeline_cache.is_some();
        let backend = if rt_integrator.is_some() { TraceBackend::RayQuery } else { TraceBackend::Software };
        Ok(Self {
            pipeline,
            photon_pipeline,
            reduce,
            denoise: gpu_denoise,
            scene_layout,
            image_layout,
            reduce_source_layout,
            reduce_output_layout,
            geometry: None,
            material: None,
            light: None,
            run: None,
            pinned: None,
            revisions: None,
            scene_version: 0,
            builds: 0,
            material_builds: 0,
            light_builds: 0,
            run_builds: 0,
            bind_builds: 0,
            uploaded_bytes: 0,
            last_batches: Mutex::new(BatchReport::default()),
            last_resumed_from: None,
            last_samples_traced: 0,
            last_prepare: Duration::ZERO,
            last_timing: RenderTiming::default(),
            ray_query: ray_query_supported(device.features()),
            rt_integrator,
            backend,
            rt_uniform: [0; 4],
            rt: None,
            blas_builds: 0,
            tlas_builds: 0,
            rt_mapping_builds: 0,
            uniform_stride,
            pipeline_cache,
            pipeline_timing: pipeline_cache::PipelineTiming {
                shader_modules: phases.shader_modules,
                pipelines: phases.pipelines,
                total: total_started.elapsed(),
                cached_bytes_in: cached.map_or(0, <[u8]>::len),
                cache_created,
                fallback: cache_fallback,
            },
        })
    }

    /// Whether the borrowed device enabled hardware ray query (Y83).
    ///
    /// Since Y85 the integrator uses it when the RT pipelines compiled; `trace_backend` reports
    /// which path the next render takes and `rt_integrator_available` whether the RT shader exists.
    pub fn ray_query_enabled(&self) -> bool {
        self.ray_query
    }

    /// Whether the hardware ray-query integrator compiled for this device (Y85).
    pub fn rt_integrator_available(&self) -> bool {
        self.rt_integrator.is_some()
    }

    /// The device pipeline cache's current blob, or `None` when the device has no
    /// `PIPELINE_CACHE` feature or the driver returned no data (Y91).
    pub fn pipeline_cache_data(&self) -> Option<Vec<u8>> {
        self.pipeline_cache.as_ref().and_then(wgpu::PipelineCache::get_data)
    }

    /// The compile-phase durations and cache status of this tracer (Y91).
    pub fn pipeline_timing(&self) -> pipeline_cache::PipelineTiming {
        self.pipeline_timing.clone()
    }

    /// The tracing backend the next render takes: the hardware ray-query shader when it is
    /// available and selected, otherwise the software BVH (Y85).
    pub fn trace_backend(&self) -> TraceBackend {
        self.backend
    }

    /// Selects the tracing backend for A/B comparison (Y85). Selecting [`TraceBackend::RayQuery`]
    /// when the device has no compiled RT integrator is refused and leaves the current backend in
    /// place; the software BVH is always accepted.
    pub fn set_trace_backend(&mut self, backend: TraceBackend) -> bool {
        match backend {
            TraceBackend::Software => {
                self.backend = TraceBackend::Software;
                true
            }
            TraceBackend::RayQuery => {
                if self.rt_integrator.is_some() {
                    self.backend = TraceBackend::RayQuery;
                    true
                } else {
                    false
                }
            }
        }
    }

    /// How many BLAS objects the hardware-ray-tracing scene has built (Y84).
    pub fn blas_build_count(&self) -> usize {
        self.blas_builds
    }

    /// How many TLAS rebuilds the hardware-ray-tracing scene has made (Y84).
    pub fn tlas_build_count(&self) -> usize {
        self.tlas_builds
    }

    /// How many face-mapping table rebuilds the hardware-ray-tracing scene has made (Y84).
    pub fn rt_mapping_build_count(&self) -> usize {
        self.rt_mapping_builds
    }

    /// The hardware-ray-tracing scene of the current geometry, for probes and tests (Y84).
    #[cfg(test)]
    pub(crate) fn rt_scene(&self) -> Option<&rt::RtScene> {
        self.rt.as_ref()
    }

    /// Rebuilds whatever part of the RT scene its topology, vertex, transform and material keys say
    /// changed, returning the bytes uploaded into its GPU buffers (Y84).
    fn update_rt(&mut self, device: &wgpu::Device, tree: &Bvh, material: u64) -> Result<u64, FinalError> {
        if !self.ray_query || self.rt_integrator.is_none() {
            return Ok(0);
        }
        let scene = self.rt.get_or_insert_with(rt::RtScene::new);
        let update = scene.prepare(device, tree, material)?;
        self.rt_uniform = scene.layout();
        self.blas_builds = self.blas_builds.saturating_add(update.blas_builds);
        self.tlas_builds = self.tlas_builds.saturating_add(update.tlas_builds);
        self.rt_mapping_builds = self.rt_mapping_builds.saturating_add(update.mapping_builds);
        Ok(update.bytes)
    }

    /// How many times a frame's BVH was built, which is how a test sees the geometry cache.
    pub fn build_count(&self) -> usize {
        self.builds
    }

    /// How many times the material buffers were rebuilt (Y67).
    pub fn material_build_count(&self) -> usize {
        self.material_builds
    }

    /// How many times the light tables buffer was rebuilt (Y67).
    pub fn light_build_count(&self) -> usize {
        self.light_builds
    }

    /// How many times the per-run accumulators were allocated (Y67).
    pub fn run_build_count(&self) -> usize {
        self.run_builds
    }

    /// How many bind groups the run path created (Y67).
    pub fn bind_group_build_count(&self) -> usize {
        self.bind_builds
    }

    /// Total bytes copied into storage/upload buffers by preparation and run setup (Y67).
    pub fn uploaded_bytes(&self) -> u64 {
        self.uploaded_bytes
    }

    /// The geometry revision the uploaded frame belongs to, or `None` before the first upload.
    pub fn revision(&self) -> Option<u64> {
        self.geometry.as_ref().map(|geometry| geometry.revision)
    }

    /// The GPU batch timings of the last run (Y65), empty before the first render.
    pub fn last_batch_report(&self) -> BatchReport {
        self.last_batches.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// The sample count the last render continued from when it reused a pinned accumulation (Y74),
    /// or `None` when the last render started from sample zero.
    pub fn last_resumed_from(&self) -> Option<u32> {
        self.last_resumed_from
    }

    /// How many samples the last render traced in that call (Y74): the target when it started fresh,
    /// the difference when it resumed, and zero when it only re-filtered a kept accumulation.
    pub fn last_samples_traced(&self) -> u32 {
        self.last_samples_traced
    }

    /// The wall-clock phases of the last completed render (Y82): build, trace and denoise.
    pub fn last_timing(&self) -> RenderTiming {
        self.last_timing
    }

    /// Uploads `frame` for one revision shared by geometry, material and light (the older shape).
    pub fn prepare(&mut self, device: &wgpu::Device, frame: &SceneFrame, revision: u64) -> Result<bool, FinalError> {
        self.prepare_revisions(device, frame, Revisions::at(revision))
    }

    /// Uploads `frame` for independent geometry, material, light and camera revisions (Y67).
    ///
    /// Each cache answers only to its own revision: a material edit replaces the face, emitter,
    /// table and decor buffers over the same tree and never rebuilds the BVH; a light edit replaces
    /// only the light tables buffer in [`Self::render`]; a camera revision touches no upload at all.
    /// Returns whether any GPU scene buffer was written.
    pub fn prepare_revisions(
        &mut self,
        device: &wgpu::Device,
        frame: &SceneFrame,
        revisions: Revisions,
    ) -> Result<bool, FinalError> {
        let started = Instant::now();
        let geometry_changed = self.geometry.as_ref().is_none_or(|geometry| geometry.revision != revisions.geometry);
        if geometry_changed {
            let soup = faces_of(frame)?;
            let decors = layout::decors(&soup.decors);
            let tree = Bvh::from_soup(&soup);
            let (geometry, geometry_bytes) = Self::build_geometry(device, tree, revisions.geometry)?;
            let (material, material_bytes) = Self::build_material(device, &geometry.tree, decors, revisions.material)?;
            let rt_bytes = self.update_rt(device, &geometry.tree, revisions.material)?;
            self.geometry = Some(geometry);
            self.material = Some(material);
            self.builds = self.builds.saturating_add(1);
            self.material_builds = self.material_builds.saturating_add(1);
            self.uploaded_bytes = self
                .uploaded_bytes
                .saturating_add(geometry_bytes)
                .saturating_add(material_bytes)
                .saturating_add(rt_bytes);
            self.scene_version = self.scene_version.wrapping_add(1);
            self.revisions = Some(revisions);
            self.last_prepare = started.elapsed();
            return Ok(true);
        }
        let material_changed = self.material.as_ref().is_none_or(|material| material.revision != revisions.material);
        if material_changed {
            let soup = faces_of(frame)?;
            let decors = layout::decors(&soup.decors);
            let mut geometry = self.geometry.take().ok_or_else(|| FinalError::Device {
                reason: "the geometry cache disappeared under a material update".to_owned(),
            })?;
            let (geometry, material, bytes) = if geometry.tree.update_materials(&soup) {
                let (material, bytes) = Self::build_material(device, &geometry.tree, decors, revisions.material)?;
                (geometry, material, bytes)
            } else {
                // A caller declared only the material moved while the triangles changed; correctness
                // wins over the cache hint and the tree is rebuilt.
                let tree = Bvh::from_soup(&soup);
                let (geometry, geometry_bytes) = Self::build_geometry(device, tree, revisions.geometry)?;
                let (material, material_bytes) =
                    Self::build_material(device, &geometry.tree, decors, revisions.material)?;
                self.builds = self.builds.saturating_add(1);
                let rt_bytes = self.update_rt(device, &geometry.tree, revisions.material)?;
                (geometry, material, geometry_bytes.saturating_add(material_bytes).saturating_add(rt_bytes))
            };
            self.geometry = Some(geometry);
            self.material = Some(material);
            self.material_builds = self.material_builds.saturating_add(1);
            self.uploaded_bytes = self.uploaded_bytes.saturating_add(bytes);
            self.scene_version = self.scene_version.wrapping_add(1);
            self.revisions = Some(revisions);
            self.last_prepare = started.elapsed();
            return Ok(true);
        }
        // Camera-only (or light-only) revision movement: no scene buffer changes here; the light
        // tables are rebuilt in `render` only if the actual lighting or environment map moved.
        self.revisions = Some(revisions);
        self.last_prepare = started.elapsed();
        Ok(false)
    }

    /// Builds the geometry cache: BVH nodes buffer and extents.
    fn build_geometry(device: &wgpu::Device, tree: Bvh, revision: u64) -> Result<(GeometryCache, u64), FinalError> {
        let nodes = layout::nodes(&tree)?;
        let node_bytes = (nodes.len() as u64).saturating_mul(std::mem::size_of::<layout::GpuNode>() as u64);
        let node_buffer = storage_buffer(device, "Z3L final render nodes", &nodes);
        let Ok(face_count) = u32::try_from(tree.face_count()) else {
            return Err(FinalError::Device { reason: "the frame has more faces than the device can index".to_owned() });
        };
        let Ok(node_count) = u32::try_from(tree.node_count()) else {
            return Err(FinalError::Device { reason: "the tree has more nodes than the device can index".to_owned() });
        };
        let bounds = tree.nodes().first().map(|node| {
            let bounds = node.bounds();
            (bounds.min(), bounds.max())
        });
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(FinalError::Device { reason: format!("the frame does not fit the device: {error}") });
        }
        Ok((GeometryCache { revision, tree, _nodes: node_buffer, face_count, node_count, bounds }, node_bytes))
    }

    /// Builds the material cache over `tree`'s face order (Y67).
    fn build_material(
        device: &wgpu::Device,
        tree: &Bvh,
        decors: layout::DecorTable,
        revision: u64,
    ) -> Result<(MaterialCache, u64), FinalError> {
        let emitters = layout::emitters(tree)?;
        let faces = layout::faces(tree, &emitters.slots)?;
        let has_transmissive = faces.iter().any(|face| face.finish[3] > 0.0);
        let instances = layout::instances(tree, &emitters);
        let instanced = tree.is_instanced();
        let face_buffer = storage_buffer(device, "Z3L final render faces", &faces);
        let emitter_buffer = storage_buffer(device, "Z3L final render emitters", &emitters.table);
        // The two tables the shader transcribes rather than retypes — the sampler's direction
        // numbers and the conductors' measured energy completion — travel in one buffer (Y27); the
        // shared-geometry instances are appended after them so the bindings stay at eight (Y48).
        let mut tables_data = layout::tables();
        let instance_base = u32::try_from(tables_data.len()).unwrap_or(u32::MAX);
        let instance_count = if instanced { u32::try_from(instances.len()).unwrap_or(u32::MAX) } else { 0 };
        if instanced {
            tables_data.extend_from_slice(bytemuck::cast_slice(&instances));
        }
        // The decor texels ride after the static tables and instance records in the same buffer:
        // binding 3 serves both arrays, and their offsets in the uniform are shifted by this base.
        let decor_shift = u32::try_from(tables_data.len()).unwrap_or(u32::MAX);
        let decor_base = [decor_shift.saturating_add(decors.base), decors.count, 0, 0];
        let decor_start = usize::try_from(decors.base).unwrap_or(decors.data.len());
        let texels = decors.data.get(..decor_start).unwrap_or_default();
        tables_data.extend_from_slice(texels);
        let entries = decors.data.get(decor_start..).unwrap_or_default();
        for entry in entries.chunks(4) {
            let first = entry.first().copied().unwrap_or(0);
            let mut shifted = [first.saturating_add(decor_shift), 0, 0, 0];
            if let Some(rest) = entry.get(1..4) {
                shifted[1..4].copy_from_slice(rest);
            }
            tables_data.extend_from_slice(&shifted);
        }
        let tables_buffer = storage_buffer(device, "Z3L final render material data", &tables_data);
        let bytes = (faces.len() as u64)
            .saturating_mul(std::mem::size_of::<layout::GpuFace>() as u64)
            .saturating_add((emitters.table.len() as u64).saturating_mul(std::mem::size_of::<[u32; 8]>() as u64))
            .saturating_add((tables_data.len() as u64).saturating_mul(4));
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(FinalError::Device { reason: format!("the frame does not fit the device: {error}") });
        }
        Ok((
            MaterialCache {
                revision,
                instanced,
                instance_base,
                instance_count,
                _faces: face_buffer,
                _emitters: emitter_buffer,
                _tables: tables_buffer,
                decor_base,
                emissive_flux: emitters.flux,
                emitter_bundle: emitters.bundle,
                emitter_energy: emitters.energy,
                has_transmissive,
            },
            bytes.max(1),
        ))
    }

    /// Rebuilds the light tables buffer only when its revision or the actual lighting/map changed.
    fn ensure_light(
        &mut self,
        device: &wgpu::Device,
        lighting: &Lighting,
        map: Option<&scene::EnvironmentMap>,
        revision: u64,
    ) -> Result<(), FinalError> {
        let same = self.light.as_ref().is_some_and(|cached| {
            cached.revision == revision && cached.lighting == *lighting && cached.map.as_ref() == map
        });
        if same {
            return Ok(());
        }
        let (data, fields) = layout::scene_tables(lighting, map)?;
        let buffer = storage_buffer(device, "Z3L final render light data", &data);
        let bytes = (data.len() as u64).saturating_mul(4);
        self.uploaded_bytes = self.uploaded_bytes.saturating_add(bytes);
        self.light =
            Some(LightCache { revision, lighting: lighting.clone(), map: map.cloned(), fields, _scene_data: buffer });
        self.light_builds = self.light_builds.saturating_add(1);
        self.scene_version = self.scene_version.wrapping_add(1);
        Ok(())
    }

    /// Traces one image of the uploaded frame, one sample over the whole image at a time.
    ///
    /// The accumulators of every band live for the whole run, so a sample refines the picture a
    /// person is already looking at instead of finishing a strip nobody can see. Each sample is
    /// dispatched for every band in one compute pass with one submit and one fence per sample, and a
    /// cancel is honoured at the sample boundary; a checkpoint averages the accumulators down to a
    /// display-sized picture on the device and publishes it into `snapshots`, and the image itself is
    /// filtered once at the end — `denoise::LEVELS` à-trous passes over the guide of each band — so
    /// what comes back is the picture and, beside it, the raw sums a reference can be measured from.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        camera: Camera,
        lighting: &Lighting,
        request: Request,
        watch: Watch<'_>,
    ) -> Result<Accumulation, FinalError> {
        let render_started = Instant::now();
        if let Some(scene) = self.rt.as_mut() {
            scene.submit(device, queue)?;
        }
        let light_revision = self.revisions.map_or(0, |revisions| revisions.light);
        if self.geometry.is_none() || self.material.is_none() {
            return Err(FinalError::Device {
                reason: "no frame was uploaded: a final render prepares the frame before it traces".to_owned(),
            });
        }
        self.ensure_light(device, lighting, watch.environment_map, light_revision)?;
        let Some(geometry) = self.geometry.as_ref() else {
            return Err(FinalError::Device { reason: "no geometry cache was uploaded".to_owned() });
        };
        let Some(material) = self.material.as_ref() else {
            return Err(FinalError::Device { reason: "the frame has no uploaded material".to_owned() });
        };
        let Some(light) = self.light.as_ref() else {
            return Err(FinalError::Device { reason: "the light tables were not uploaded".to_owned() });
        };
        let scene = FrameResources { geometry, material, light };
        let Ok(capacity) = usize::try_from(request.pixels()) else {
            return Err(FinalError::ImageSize { width: request.width(), height: request.height() });
        };
        // The light mix is laid out before any buffer is allocated: its caps are named refusals.
        let mix_layout = layout::mix_layout(lighting, watch.light_ids, request.pixels(), watch.light_mix)?;
        // The direct-light reservoir's class shares and memory cap are settled before any buffer is
        // allocated too (Y29).
        let reservoir = layout::reservoir_setup(lighting, watch.reservoir, watch.reservoir_lights)?;
        if reservoir.active {
            layout::reservoir_memory(request.pixels())?;
        }
        let photons = if watch.photon_map {
            layout::photon_setup(
                scene.geometry.bounds,
                lighting,
                watch.environment_map,
                scene.material.emissive_flux,
                watch.photon_count,
                watch.photon_resolution,
            )?
        } else {
            layout::PhotonSetup::default()
        };
        let photon_bytes = if photons.cells[3] == 1 { u64::from(photons.total_words.max(1)) * 4 } else { 16 };
        let key = RunKey {
            width: request.width(),
            height: request.height(),
            mix_channels: mix_layout.channels,
            reservoir: reservoir.active,
            photon_bytes,
        };
        let transport = TransportKey {
            geometry_revision: scene.geometry.revision,
            material_revision: scene.material.revision,
            light_revision: scene.light.revision,
            camera,
            lighting: lighting.clone(),
            environment_map: watch.environment_map.cloned(),
            width: request.width(),
            height: request.height(),
            frame_width: request.frame_width(),
            frame_height: request.frame_height(),
            window: [request.window().x, request.window().y, request.window().width, request.window().height],
            bounces: watch.bounces,
            diffuse_bounces: watch.diffuse_bounces,
            glossy_bounces: watch.glossy_bounces,
            transmission_bounces: watch.transmission_bounces,
            sample_clamp: watch.sample_clamp,
            indirect_clamp: watch.indirect_clamp,
            spectral: watch.spectral,
            volume: watch.volume,
            photon_map: watch.photon_map,
            photon_count: watch.photon_count,
            photon_resolution: watch.photon_resolution,
            reservoir: watch.reservoir,
            reservoir_lights: watch.reservoir_lights,
            mix_channels: mix_layout.channels,
            mix_ids: mix_layout.light_ids().to_vec(),
            retire: watch.retire,
            min_samples: watch.min_samples,
        };
        self.last_resumed_from = None;
        self.last_samples_traced = 0;
        let tables = scene.light.fields;
        // A resumable render continues the pinned accumulation when every transport input matches
        // (Y74); every other run traces a fresh image from sample zero.
        if watch.resume {
            let reuse = self.pinned.as_ref().is_some_and(|pinned| pinned.key == transport && pinned.run.key == key);
            if reuse && let Some(mut pinned) = self.pinned.take() {
                let mut binds = 0usize;
                if pinned.run.scene_version != self.scene_version {
                    binds =
                        self.bind_scene_frames(device, &scene, &pinned.run.photon_buffer, &mut pinned.run.accumulators);
                    pinned.run.scene_version = self.scene_version;
                }
                self.bind_builds = self.bind_builds.saturating_add(binds);
                let taken = pinned.samples_taken;
                // A cancel that arrived before the resume starts is answered before any counter moves.
                if watch.progress.outdated() {
                    return Err(watch.progress.refusal());
                }
                self.last_resumed_from = Some(taken);
                let plan = if taken >= request.samples() {
                    // The request asks for no more samples than are already accumulated: reuse and
                    // re-filter the kept sums without a trace (Y74).
                    watch.progress.resume_from(request.samples());
                    TracePlan { start: taken, trace: false, photons: false, kept: taken }
                } else {
                    watch.progress.resume_from(taken);
                    TracePlan { start: taken, trace: true, photons: false, kept: taken }
                };
                let build = self.last_prepare.saturating_add(render_started.elapsed());
                let result = self.render_prepared(
                    device,
                    queue,
                    &scene,
                    &pinned.run.accumulators,
                    &pinned.run.photon_buffer,
                    capacity,
                    camera,
                    lighting,
                    request,
                    watch,
                    &photons,
                    tables,
                    mix_layout.clone(),
                    reservoir,
                    plan,
                );
                if plan.trace {
                    self.last_samples_traced = watch.progress.done().saturating_sub(taken);
                }
                match &result {
                    Ok(_) if !watch.progress.outdated() => {
                        if plan.trace {
                            pinned.samples_taken = watch.progress.done().max(taken);
                        }
                        pinned.run.scene_version = self.scene_version;
                        self.pinned = Some(pinned);
                    }
                    _ => {
                        // A cancelled or failed trace can leave the accumulator part-way through a
                        // sample: it is not a state the next run may continue from (Y74).
                    }
                }
                return match result {
                    Ok((accumulation, phases)) => {
                        self.last_timing = RenderTiming::new(build, phases.trace, phases.denoise);
                        Ok(accumulation)
                    }
                    Err(error) => Err(error),
                };
            }
            // A different transport input starts fresh from sample zero; release the old pin before
            // the new run allocates its buffers.
            self.pinned = None;
        }
        let mut run = self.run.take().filter(|run| run.key == key);
        let reused = run.is_some();
        let mut added_bytes = 0u64;
        let mut added_binds = 0usize;
        let mut added_runs = 0usize;
        if run.is_none() {
            let photon_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Z3L final render photon grid"),
                size: photon_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            added_bytes = added_bytes.saturating_add(photon_bytes);
            let (accumulators, bytes, binds) =
                self.accumulate(device, &scene, request, &photon_buffer, mix_layout.channels, reservoir.active)?;
            added_bytes = added_bytes.saturating_add(bytes);
            added_binds = added_binds.saturating_add(binds);
            added_runs = added_runs.saturating_add(1);
            run = Some(RunCache {
                key,
                scene_version: self.scene_version,
                accumulators,
                photon_buffer,
                bytes: added_bytes,
            });
        } else if let Some(existing) = run.as_mut()
            && existing.scene_version != self.scene_version
        {
            added_binds = added_binds.saturating_add(self.bind_scene_frames(
                device,
                &scene,
                &existing.photon_buffer,
                &mut existing.accumulators,
            ));
            existing.scene_version = self.scene_version;
        }
        self.uploaded_bytes = self.uploaded_bytes.saturating_add(added_bytes);
        self.bind_builds = self.bind_builds.saturating_add(added_binds);
        self.run_builds = self.run_builds.saturating_add(added_runs);
        let Some(mut run) = run else {
            return Err(FinalError::Device { reason: "the run cache was not built".to_owned() });
        };
        // A fresh start on a reused run cache must not read the reservoir records an earlier run
        // left in the half the shader uses as its previous sample (Y74): sample zero stores every
        // pixel's sums fresh, but only the reservoir path reads a neighbour's record from before.
        if reused && reservoir.active {
            let mut encoder = device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L final render run clear") });
            for band in &run.accumulators.bands {
                encoder.clear_buffer(&band.mix, 0, None);
            }
            queue.submit([encoder.finish()]);
        }
        let build = self.last_prepare.saturating_add(render_started.elapsed());
        let result = self.render_prepared(
            device,
            queue,
            &scene,
            &run.accumulators,
            &run.photon_buffer,
            capacity,
            camera,
            lighting,
            request,
            watch,
            &photons,
            tables,
            mix_layout,
            reservoir,
            TracePlan::fresh(),
        );
        self.last_samples_traced = watch.progress.done();
        if result.is_ok() {
            // A live photon grid holds atomic counts from the last run; a reused buffer is cleared
            // before its photon pass in `trace_batches`, so the cache stays sound.
            run.scene_version = self.scene_version;
        }
        if watch.resume {
            if result.is_ok() && !watch.progress.outdated() && within_pinned_budget(run.bytes) {
                let samples_taken = watch.progress.done().max(1);
                self.pinned = Some(PinnedRun { key: transport, samples_taken, run });
            }
            // Otherwise the accumulation cannot be kept: no pin, so the next resumable render
            // starts from sample zero.
        } else {
            self.run = Some(run);
        }
        match result {
            Ok((accumulation, phases)) => {
                self.last_timing = RenderTiming::new(build, phases.trace, phases.denoise);
                Ok(accumulation)
            }
            Err(error) => Err(error),
        }
    }

    /// Runs one prepared scene and run cache: trace the samples, then filter and read them back.
    #[allow(clippy::too_many_arguments)]
    fn render_prepared(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &FrameResources<'_>,
        accumulators: &Accumulators,
        photon_buffer: &wgpu::Buffer,
        capacity: usize,
        camera: Camera,
        lighting: &Lighting,
        request: Request,
        watch: Watch<'_>,
        photons: &layout::PhotonSetup,
        tables: layout::TableFields,
        mix_layout: layout::MixLayout,
        reservoir: layout::ReservoirSetup,
        plan: TracePlan,
    ) -> Result<(Accumulation, PhaseTiming), FinalError> {
        let trace = if plan.trace {
            let started = Instant::now();
            self.trace(
                device,
                queue,
                scene,
                accumulators,
                camera,
                lighting,
                tables,
                request,
                watch,
                photons,
                photon_buffer,
                mix_layout.clone(),
                reservoir,
                plan,
            )?;
            started.elapsed()
        } else {
            Duration::ZERO
        };
        let denoise_started = Instant::now();
        // A cancel that arrived on the last sample stops before any host filtering starts (Y43).
        if watch.progress.outdated() {
            return Err(watch.progress.refusal());
        }
        let levels = watch.denoise_levels;
        // The split direct/indirect filter runs for every ordinary render (Y41); a time budget keeps
        // the single-buffer picture beside it only so a diagnostic can compare the two at one
        // accumulation, and zero levels still returns the samples unchanged.
        let keep_single = watch.budget.is_some();
        let neural_pass = if watch.neural && levels > 0 {
            Some(crate::neural::NeuralPass::with_tile_and_cache(
                device,
                crate::neural::TILE_SIDE,
                self.pipeline_cache.as_ref(),
            )?)
        } else {
            None
        };
        let mut sums = vec![[0.0f32; 4]; capacity];
        let mut denoised = vec![[0.0f32; 3]; capacity];
        let mut wavelet = neural_pass.as_ref().map(|_| vec![[0.0f32; 3]; capacity]);
        let mut single = keep_single.then(|| vec![[0.0f32; 3]; capacity]);
        let mut aov_values: Vec<(Aov, Vec<[f32; 3]>)> = Vec::new();
        for &aov in watch.aovs {
            if !aov_values.iter().any(|(seen, _)| *seen == aov) {
                aov_values.push((aov, vec![[0.0f32; 3]; capacity]));
            }
        }
        let mut detail_samples = watch.keep_frames.then(|| vec![crate::denoise::Sample::default(); capacity]);
        let mut detail_guides = watch.keep_frames.then(|| vec![crate::denoise::Guide::default(); capacity]);
        let mix_on = mix_layout.channels > 0;
        let mut mix_channels =
            mix_on.then(|| vec![vec![[0.0f32; 3]; capacity]; usize::try_from(mix_layout.channels).unwrap_or(1)]);
        let mut mix_guides = mix_on.then(|| vec![crate::denoise::Guide::default(); capacity]);
        let mut mix_variances = mix_on.then(|| vec![[0.0f32; 3]; capacity]);
        let mut mix_counts = mix_on.then(|| vec![0u32; capacity]);
        for band in &accumulators.bands {
            if watch.progress.outdated() {
                return Err(watch.progress.refusal());
            }
            // The rows this band owns, and the pad the filter's widest tap reaches into. The pad rows
            // are read from the band beside it: they were traced once, for that band.
            let start = band.first_row.saturating_sub(pad_rows());
            let end = band.first_row.saturating_add(band.rows).saturating_add(pad_rows()).min(request.height());
            let rows = end.saturating_sub(start);
            let traced: Vec<layout::GpuPixel> =
                read_rows(device, queue, &accumulators.bands, request.width(), start, rows)?;
            if watch.progress.outdated() {
                return Err(watch.progress.refusal());
            }
            if let Some(mix_channels) = mix_channels.as_mut()
                && let (Some(guides), Some(variances), Some(counts)) =
                    (mix_guides.as_mut(), mix_variances.as_mut(), mix_counts.as_mut())
            {
                let channels = usize::try_from(mix_layout.channels).unwrap_or(0).max(1);
                let mix_rows = read_mix_rows(
                    device,
                    queue,
                    &accumulators.bands,
                    request.width(),
                    band.first_row,
                    band.rows,
                    channels,
                )?;
                let width = usize::try_from(request.width()).unwrap_or(0);
                let band_base = usize::try_from(band.first_row).unwrap_or(0).saturating_mul(width);
                let traced_base = usize::try_from(band.first_row - start).unwrap_or(0).saturating_mul(width);
                for row in 0..usize::try_from(band.rows).unwrap_or(0) {
                    if watch.progress.outdated() {
                        return Err(watch.progress.refusal());
                    }
                    for column in 0..width {
                        let full = band_base + row * width + column;
                        let local = traced_base + row * width + column;
                        let Some(pixel) = traced.get(local).copied() else { continue };
                        let count = pixel.sum[3];
                        let divisor = if count > 0.0 { count } else { 1.0 };
                        for channel in 0..channels {
                            let Some(sum) = mix_rows.get((row * width + column) * channels + channel) else { continue };
                            if let Some(target) = mix_channels.get_mut(channel).and_then(|pixels| pixels.get_mut(full))
                            {
                                *target = [sum[0] / divisor, sum[1] / divisor, sum[2] / divisor];
                            }
                        }
                        if let Some(slot) = guides.get_mut(full) {
                            *slot = pixel.guide();
                        }
                        if let Some(slot) = variances.get_mut(full) {
                            *slot = pixel.sample().variance;
                        }
                        if let Some(slot) = counts.get_mut(full) {
                            *slot = u32::try_from(count.max(0.0) as u64).unwrap_or(u32::MAX);
                        }
                    }
                }
            }
            let frame = denoise_frame(request.width(), rows, &traced)?;
            // An ordinary render filters the band on the device: the GPU prepare/median/gradient/
            // à-trous/combine passes replace the host filter before the learned pass sees the picture.
            // The budget diagnostic keeps the CPU filter because it asks for two pictures at once.
            let use_gpu_filter = levels > 0 && !keep_single;
            let gpu_plain = if use_gpu_filter {
                let picture = self.denoise.denoise_band(
                    device,
                    queue,
                    &accumulators.bands,
                    request.width(),
                    start,
                    rows,
                    band.first_row,
                    band.rows,
                    levels,
                )?;
                if watch.progress.outdated() {
                    return Err(watch.progress.refusal());
                }
                Some(picture)
            } else {
                None
            };
            let width = u64::from(request.width());
            let Ok(from) = usize::try_from(u64::from(band.first_row - start) * width) else { continue };
            let Ok(length) = usize::try_from(u64::from(band.rows) * width) else { continue };
            let Ok(into) = usize::try_from(u64::from(band.first_row) * width) else { continue };
            let to = from.saturating_add(length);
            if let Some(pixels) = traced.get(from..to) {
                for (aov, values) in &mut aov_values {
                    if let Some(destination) = values.get_mut(into..into.saturating_add(length)) {
                        for (slot, pixel) in destination.iter_mut().zip(pixels) {
                            *slot = aov_pixel(*aov, pixel);
                        }
                    }
                }
            }
            // Zero levels is the samples themselves and runs no filter; a render with any levels
            // filters direct and diffuse indirect light apart, the indirect one demodulated by
            // albedo and multiplied back after the filter (Y21, Y41).
            let combined = || -> Result<Vec<[f32; 3]>, FinalError> {
                let plain = frame
                    .denoise_with_progress(
                        crate::denoise::SIGMA_RADIANCE,
                        levels,
                        crate::denoise::SIGMA_VARIANCE,
                        watch.progress,
                    )
                    .ok_or_else(|| watch.progress.refusal())?;
                match &neural_pass {
                    Some(pass) => {
                        if watch.progress.outdated() {
                            return Err(watch.progress.refusal());
                        }
                        let prior = frame.denoise_learned();
                        let refined = pass.refine(device, queue, &frame, &prior)?;
                        if watch.progress.outdated() {
                            return Err(watch.progress.refusal());
                        }
                        Ok(refined)
                    }
                    None => Ok(plain),
                }
            };
            let gpu_split = if let Some(plain) = gpu_plain.as_ref() {
                let chosen = match &neural_pass {
                    Some(pass) => {
                        if watch.progress.outdated() {
                            return Err(watch.progress.refusal());
                        }
                        let refined = pass.refine(device, queue, &frame, plain)?;
                        if watch.progress.outdated() {
                            return Err(watch.progress.refusal());
                        }
                        refined
                    }
                    None => plain.clone(),
                };
                Some((plain.clone(), chosen))
            } else {
                None
            };
            let split_plain = if let Some(pair) = gpu_split {
                Some(pair)
            } else if levels > 0 {
                if watch.progress.outdated() {
                    return Err(watch.progress.refusal());
                }
                let direct = split_frame(request.width(), rows, &traced, true)?;
                let indirect = split_frame(request.width(), rows, &traced, false)?;
                let direct_plain = direct
                    .denoise_with_progress(
                        crate::denoise::SIGMA_RADIANCE,
                        levels,
                        crate::denoise::SIGMA_VARIANCE,
                        watch.progress,
                    )
                    .ok_or_else(|| watch.progress.refusal())?;
                if watch.progress.outdated() {
                    return Err(watch.progress.refusal());
                }
                let (demodulated, albedo) = indirect.demodulate();
                if watch.progress.outdated() {
                    return Err(watch.progress.refusal());
                }
                let indirect_plain = demodulated
                    .denoise_with_progress(
                        crate::denoise::DEMODULATED_SIGNAL_SIGMA,
                        levels,
                        crate::denoise::SIGMA_VARIANCE,
                        watch.progress,
                    )
                    .ok_or_else(|| watch.progress.refusal())?;
                if watch.progress.outdated() {
                    return Err(watch.progress.refusal());
                }
                let plain = direct_plain
                    .iter()
                    .zip(&indirect_plain)
                    .zip(&albedo)
                    .map(|((direct, indirect), albedo)| {
                        [
                            direct[0] + indirect[0] * albedo[0],
                            direct[1] + indirect[1] * albedo[1],
                            direct[2] + indirect[2] * albedo[2],
                        ]
                    })
                    .collect::<Vec<_>>();
                // The learned residual refines the filtered split picture itself, with the total
                // sample's own features and guide: one pass over the picture a person compares it to
                // (Y20, Y41).
                let chosen = match &neural_pass {
                    Some(pass) => {
                        if watch.progress.outdated() {
                            return Err(watch.progress.refusal());
                        }
                        let refined = pass.refine(device, queue, &frame, &plain)?;
                        if watch.progress.outdated() {
                            return Err(watch.progress.refusal());
                        }
                        refined
                    }
                    None => plain.clone(),
                };
                Some((plain, chosen))
            } else {
                None
            };
            if let Some(target) = wavelet.as_mut().and_then(|target| target.get_mut(into..into.saturating_add(length)))
                && let Some((plain, _)) = &split_plain
                && let Some(plain) = plain.get(from..to)
            {
                target.copy_from_slice(plain);
            }
            let chosen = match split_plain {
                Some((_, chosen)) => chosen,
                None => combined()?,
            };
            if let Some(single) = single.as_mut()
                && let Some(target) = single.get_mut(into..into.saturating_add(length))
                && let Some(raw) = combined()?.get(from..to)
            {
                target.copy_from_slice(raw);
            }
            if let (Some(target), Some(raw)) =
                (denoised.get_mut(into..into.saturating_add(length)), chosen.get(from..to))
            {
                target.copy_from_slice(raw);
                if let Some(sums) = sums.get_mut(into..into.saturating_add(length)) {
                    for (sum, pixel) in sums.iter_mut().zip(&traced[from..to]) {
                        *sum = pixel.sum;
                    }
                }
            }
            if let (Some(samples), Some(guides)) = (detail_samples.as_mut(), detail_guides.as_mut()) {
                for row in band.first_row..band.first_row.saturating_add(band.rows).min(start.saturating_add(rows)) {
                    let frame_row = row - start;
                    for column in 0..request.width() {
                        let Some(frame_sample) = frame.sample_at(column, frame_row).copied() else { continue };
                        let Some(frame_guide) = frame.guide_at(column, frame_row).copied() else { continue };
                        if let Ok(index) = usize::try_from(u64::from(row) * width + u64::from(column)) {
                            if let Some(slot) = samples.get_mut(index) {
                                *slot = frame_sample;
                            }
                            if let Some(slot) = guides.get_mut(index) {
                                *slot = frame_guide;
                            }
                        }
                    }
                }
            }
        }
        let taken = if plan.trace { watch.progress.done() } else { plan.kept }.max(1);
        let mix = match (mix_channels, mix_guides, mix_variances, mix_counts) {
            (Some(channels), Some(guides), Some(variances), Some(counts)) => {
                let mut images = Vec::with_capacity(channels.len());
                for values in &channels {
                    images.push(Image::from_linear(request.width(), request.height(), values)?);
                }
                Some(MixData {
                    ids: mix_layout.light_ids().to_vec(),
                    channels: images,
                    guides,
                    variances,
                    counts,
                    samples: taken,
                })
            }
            _ => None,
        };
        let mut aovs = Vec::with_capacity(aov_values.len());
        for (aov, values) in aov_values {
            // Normal components are signed; `from_signed` keeps them until the encoding maps them.
            aovs.push((aov, Image::from_signed(request.width(), request.height(), &values)?));
        }
        Ok((
            Accumulation {
                width: request.width(),
                height: request.height(),
                samples: taken,
                sums,
                denoised,
                single,
                wavelet,
                detail_samples,
                detail_guides,
                mix: mix.clone(),
                aovs,
            },
            PhaseTiming { trace, denoise: denoise_started.elapsed() },
        ))
    }

    /// Allocates one accumulator per band of the image and the picture its checkpoints are made of.
    ///
    /// Bands own whole blocks of the snapshot, so a snapshot pixel is averaged inside one band and
    /// never across two, and the reduce pass can run band by band into the same picture buffer. The
    /// accumulators are never re-created during a run: a second allocation would throw away the
    /// samples a checkpoint is made of.
    #[allow(clippy::too_many_arguments)]
    fn accumulate(
        &self,
        device: &wgpu::Device,
        scene: &FrameResources<'_>,
        request: Request,
        photons: &wgpu::Buffer,
        mix_channels: u32,
        reservoir: bool,
    ) -> Result<(Accumulators, u64, usize), FinalError> {
        let snapshot = SnapshotShape::of(request.width(), request.height());
        let width = request.width().max(1);
        let pixel_size = std::mem::size_of::<layout::GpuPixel>() as u64;
        // A band owns whole snapshot blocks, so the reduce pass can average it into the picture
        // without a block being split across two bands.
        let block_rows = MAX_STRIP_PIXELS / u64::from(width);
        let rows_per_band = block_rows.div_ceil(u64::from(snapshot.stride)) * u64::from(snapshot.stride);
        let rows_per_band = rows_per_band.max(u64::from(snapshot.stride)).min(u64::from(u32::MAX)) as u32;
        let mut bands = Vec::new();
        let mut bytes = 0u64;
        let mut binds = 0usize;
        let mut first_row = 0u32;
        while first_row < request.height() {
            let rows = rows_per_band.min(request.height() - first_row);
            let pixels = u64::from(width) * u64::from(rows);
            let accumulator = strip_buffer(device, pixels);
            bytes = bytes.saturating_add(pixel_size.saturating_mul(pixels).max(16));
            // The extra buffer carries the mix channels first and the reservoir records after them
            // (Y29); an off run binds a dummy and the shader reads neither.
            let mix_vec4 = pixels.saturating_mul(u64::from(mix_channels));
            let reservoir_vec4 =
                if reservoir { pixels.saturating_mul(u64::from(layout::RESERVOIR_VEC4_PER_PIXEL)) } else { 0 };
            let extra_vec4 = if reservoir {
                mix_vec4.saturating_add(reservoir_vec4).max(1)
            } else if mix_channels > 0 {
                mix_vec4.max(1)
            } else {
                1
            };
            let mix_bytes = extra_vec4.saturating_mul(16);
            let mix_size = if mix_bytes > 0 { mix_bytes } else { 16 };
            let mix = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Z3L final render light mix"),
                size: mix_size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            bytes = bytes.saturating_add(mix_size);
            let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let tracing = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Z3L final render accumulator"),
                layout: &self.image_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: accumulator.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: mix.as_entire_binding() },
                ],
            });
            binds = binds.saturating_add(1);
            let uniform_bytes = self.uniform_stride.saturating_mul(BATCH_TILES as u64);
            let band_uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Z3L final render band uniform"),
                size: uniform_bytes,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            bytes = bytes.saturating_add(uniform_bytes);
            let frame = self.scene_frame_bind_group(device, scene, photons, &band_uniform);
            binds = binds.saturating_add(1);
            let (rt_frame, rt_acceleration) = self.rt_bind_groups(device, scene, photons, &band_uniform);
            if rt_frame.is_some() {
                binds = binds.saturating_add(1);
            }
            if rt_acceleration.is_some() {
                binds = binds.saturating_add(1);
            }
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Z3L final render reduce uniform"),
                contents: bytemuck::bytes_of(&layout::ReduceUniform {
                    band: [width, rows, snapshot.stride, first_row],
                    picture: [snapshot.width, snapshot.height, 0, 0],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            bytes = bytes.saturating_add(std::mem::size_of::<layout::ReduceUniform>() as u64);
            let reading = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Z3L final render reduce source"),
                layout: &self.reduce_source_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: accumulator.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: uniform.as_entire_binding() },
                ],
            });
            binds = binds.saturating_add(1);
            if let Some(error) = pollster::block_on(scope.pop()) {
                return Err(FinalError::Device { reason: format!("the accumulator does not fit the device: {error}") });
            }
            bands.push(Band {
                first_row,
                rows,
                accumulator,
                mix,
                uniform: band_uniform,
                frame,
                rt_frame,
                rt_acceleration,
                tracing,
                reading,
            });
            first_row = first_row.saturating_add(rows.max(1));
        }
        let picture_size = std::mem::size_of::<[f32; 4]>() as u64 * snapshot.pixels().max(1);
        let picture = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Z3L final render snapshot"),
            size: picture_size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        bytes = bytes.saturating_add(picture_size);
        let picture_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Z3L final render reduce picture"),
            layout: &self.reduce_output_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: picture.as_entire_binding() }],
        });
        binds = binds.saturating_add(1);
        Ok((Accumulators { bands, picture, picture_bind, snapshot }, bytes, binds))
    }

    /// The scene bind group of one band: the three cached scene buffers, the light tables, the
    /// decor texels, the live photon grid and the band's uniform.
    fn scene_frame_bind_group(
        &self,
        device: &wgpu::Device,
        scene: &FrameResources<'_>,
        photons: &wgpu::Buffer,
        band_uniform: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Z3L final render band scene"),
            layout: &self.scene_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: band_uniform,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<Uniform>() as u64),
                    }),
                },
                wgpu::BindGroupEntry { binding: 1, resource: scene.material._faces.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: scene.geometry._nodes.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: scene.material._tables.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: scene.light._scene_data.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: photons.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: scene.material._emitters.as_entire_binding() },
            ],
        })
    }

    /// The two RT bind groups of one band when the device has a compiled RT integrator and a built
    /// scene: group 0 without the software node buffer and group 2 with the TLAS and table words
    /// (Y85). `None` on the software path.
    fn rt_bind_groups(
        &self,
        device: &wgpu::Device,
        scene: &FrameResources<'_>,
        photons: &wgpu::Buffer,
        band_uniform: &wgpu::Buffer,
    ) -> (Option<wgpu::BindGroup>, Option<wgpu::BindGroup>) {
        let Some(integrator) = self.rt_integrator.as_ref() else {
            return (None, None);
        };
        let Some(rt) = self.rt.as_ref() else {
            return (None, None);
        };
        let (Some(tlas), Some(tables)) = (rt.tlas(), rt.tables_buffer()) else {
            return (None, None);
        };
        let frame = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Z3L final render band RT scene"),
            layout: &integrator.scene_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: band_uniform,
                        offset: 0,
                        size: wgpu::BufferSize::new(std::mem::size_of::<Uniform>() as u64),
                    }),
                },
                wgpu::BindGroupEntry { binding: 1, resource: scene.material._faces.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: scene.material._tables.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: scene.light._scene_data.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: photons.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: scene.material._emitters.as_entire_binding() },
            ],
        });
        let acceleration = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Z3L final render RT acceleration"),
            layout: &integrator.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: tlas.as_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: tables.as_entire_binding() },
            ],
        });
        (Some(frame), Some(acceleration))
    }

    /// Recreates only the scene bind groups of a cached run when a scene buffer was replaced.
    fn bind_scene_frames(
        &self,
        device: &wgpu::Device,
        scene: &FrameResources<'_>,
        photons: &wgpu::Buffer,
        accumulators: &mut Accumulators,
    ) -> usize {
        let mut binds = 0usize;
        for band in &mut accumulators.bands {
            band.frame = self.scene_frame_bind_group(device, scene, photons, &band.uniform);
            binds = binds.saturating_add(1);
            let (rt_frame, rt_acceleration) = self.rt_bind_groups(device, scene, photons, &band.uniform);
            if rt_frame.is_some() {
                binds = binds.saturating_add(1);
            }
            if rt_acceleration.is_some() {
                binds = binds.saturating_add(1);
            }
            band.rt_frame = rt_frame;
            band.rt_acceleration = rt_acceleration;
        }
        binds
    }

    /// One sample over every band, until the request is satisfied or the person cancels.
    ///
    /// A sample is split into bounded tiles, each its own submit with in-flight one; the tile side
    /// adapts to the measured completion time (`BatchScheduler`) and cancellation is checked after
    /// every batch. The completed samples are the only ones progress announces, so a cancelled
    /// partial sample is never published as a whole one (Y65).
    #[allow(clippy::too_many_arguments)]
    fn trace(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &FrameResources<'_>,
        accumulators: &Accumulators,
        camera: Camera,
        lighting: &Lighting,
        tables: layout::TableFields,
        request: Request,
        watch: Watch<'_>,
        photons: &layout::PhotonSetup,
        photon_buffer: &wgpu::Buffer,
        mix: layout::MixLayout,
        reservoir: layout::ReservoirSetup,
        plan: TracePlan,
    ) -> Result<(), FinalError> {
        let mut report = BatchReport::default();
        let result = self.trace_batches(
            device,
            queue,
            scene,
            accumulators,
            camera,
            lighting,
            tables,
            request,
            watch,
            photons,
            photon_buffer,
            mix,
            reservoir,
            plan,
            &mut report,
        );
        *self.last_batches.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = report;
        result
    }

    /// The batch loop behind [`Self::trace`]; one tile is one submit and one per-submission wait.
    #[allow(clippy::too_many_arguments)]
    fn trace_batches(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &FrameResources<'_>,
        accumulators: &Accumulators,
        camera: Camera,
        lighting: &Lighting,
        tables: layout::TableFields,
        request: Request,
        watch: Watch<'_>,
        photons: &layout::PhotonSetup,
        photon_buffer: &wgpu::Buffer,
        mix: layout::MixLayout,
        reservoir: layout::ReservoirSetup,
        plan: TracePlan,
        report: &mut BatchReport,
    ) -> Result<(), FinalError> {
        let counts = (scene.geometry.face_count, scene.geometry.node_count);
        let rt = if self.backend == TraceBackend::RayQuery { self.rt_integrator.as_ref() } else { None };
        let quality = layout::Quality {
            bounces: watch.bounces,
            diffuse_bounces: watch.diffuse_bounces,
            glossy_bounces: watch.glossy_bounces,
            transmission_bounces: watch.transmission_bounces,
            sample_clamp: watch.sample_clamp,
            indirect_clamp: watch.indirect_clamp,
            photons: *photons,
            decor_base: scene.material.decor_base,
            tables,
            mix: mix.clone(),
            reservoir,
            reservoir_base: 0,
            spectral: watch.spectral,
            min_samples: watch.min_samples,
            retire: watch.retire,
            instanced: scene.material.instanced,
            instance_base: scene.material.instance_base,
            instance_count: scene.material.instance_count,
            tile: [0; 4],
            volume: watch.volume,
            has_transmissive: scene.material.has_transmissive,
            rt: self.rt_uniform,
            emitter_bundle: scene.material.emitter_bundle,
            emitter_energy: scene.material.emitter_energy,
        };
        if plan.photons
            && photons.cells[3] == 1
            && let Some(first) = accumulators.bands.first()
        {
            let mut first_quality = quality.clone();
            first_quality.reservoir_base = layout::reservoir_base(first.rows, request.width(), mix.channels);
            // The photon pass: one dispatch emits every photon into the world grid before the first
            // image sample, so all samples of the run gather the same frozen map.
            let uniform = layout::uniform_quality(
                camera,
                lighting,
                request,
                counts,
                (first.first_row, first.rows),
                0,
                first_quality,
            )?;
            queue.write_buffer(&first.uniform, 0, bytemuck::bytes_of(&uniform));
            let mut encoder = device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L final render photons") });
            encoder.clear_buffer(photon_buffer, 0, None);
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("Z3L final render photons"),
                    timestamp_writes: None,
                });
                if let Some(rt) = rt {
                    let (Some(frame), Some(acceleration)) = (first.rt_frame.as_ref(), first.rt_acceleration.as_ref())
                    else {
                        return Err(FinalError::Device {
                            reason: "the RT photon pass has no bound scene or acceleration group".to_owned(),
                        });
                    };
                    pass.set_pipeline(&rt.photon_pipeline);
                    pass.set_bind_group(0, frame, &[0]);
                    pass.set_bind_group(2, acceleration, &[]);
                } else {
                    pass.set_pipeline(&self.photon_pipeline);
                    pass.set_bind_group(0, &first.frame, &[0]);
                }
                pass.dispatch_workgroups(photons.count.div_ceil(64).max(1), 1, 1);
            }
            let submission = queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::Wait { submission_index: Some(submission), timeout: None }).map_err(
                |error| FinalError::Device { reason: format!("the device did not finish the photon pass: {error}") },
            )?;
        }
        let mut scheduler = BatchScheduler::new(watch.batch_target, watch.batch_tile);
        let mut checkpoints = Checkpoints::new(request.samples());
        let started = Instant::now();
        let batched = watch.batch_target >= FINAL_BATCH_TARGET;
        // Converged 8x8 block flags, computed once after MIN_SAMPLES: a zero block can never
        // become active again because a retired pixel never takes another sample.
        let mut block_flags: Option<Vec<(u32, Vec<u32>)>> = None;
        for sample in plan.start..request.samples() {
            if watch.progress.outdated() {
                return Err(watch.progress.refusal());
            }
            // One side per sample: the whole image is tiled with it across every band, and the
            // scheduler adapts only after the sample's tiles are known (Y70). Adapting per row
            // strip let a light strip grow the side and the next heavy strip overshoot.
            let side = scheduler.side();
            let mut tile_total = Duration::ZERO;
            let mut tile_count = 0u32;
            let mut tile_max = Duration::ZERO;
            if batched {
                // Final mode batches up to BATCH_TILES tiles into one command buffer and one
                // completion wait; each tile's uniform lives in its own aligned slice (Y79).
                if sample >= watch.min_samples && block_flags.is_none() {
                    let mut flags = Vec::with_capacity(accumulators.bands.len());
                    for band in &accumulators.bands {
                        let (blocks_x, words) = self.denoise.active_blocks(
                            device,
                            queue,
                            band,
                            request.width(),
                            watch.min_samples,
                            watch.retire,
                        )?;
                        flags.push((blocks_x, words));
                    }
                    block_flags = Some(flags);
                }
                let mut jobs: Vec<TileJob> = Vec::new();
                let width = request.width();
                for (band_index, band) in accumulators.bands.iter().enumerate() {
                    let grid = tile_grid(width, band.rows, side);
                    for row_index in 0..grid.rows {
                        let row = row_index.saturating_mul(grid.height);
                        let tile_height = grid.height.min(band.rows.saturating_sub(row)).max(1);
                        for column_index in 0..grid.columns {
                            let column = column_index.saturating_mul(grid.width);
                            let tile_width = grid.width.min(width.saturating_sub(column)).max(1);
                            let mut active = true;
                            if let Some(flags) = &block_flags
                                && let Some((blocks_x, words)) = flags.get(band_index)
                            {
                                let bx0 = column / 8;
                                let bx1 = (column + tile_width.saturating_sub(1)) / 8;
                                let by0 = row / 8;
                                let by1 = (row + tile_height.saturating_sub(1)) / 8;
                                active = false;
                                for by in by0..=by1 {
                                    for bx in bx0..=bx1 {
                                        let word = by.saturating_mul(*blocks_x).saturating_add(bx);
                                        if words.get(word as usize).copied().unwrap_or(1) != 0 {
                                            active = true;
                                        }
                                    }
                                }
                            }
                            if active {
                                jobs.push(TileJob {
                                    band: band_index,
                                    column,
                                    row,
                                    width: tile_width,
                                    height: tile_height,
                                });
                            }
                        }
                    }
                }
                for chunk in jobs.chunks(BATCH_TILES) {
                    if watch.progress.outdated() {
                        return Err(watch.progress.refusal());
                    }
                    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("Z3L final render tile batch"),
                    });
                    {
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some("Z3L final render tile batch"),
                            timestamp_writes: None,
                        });
                        for (slot, job) in chunk.iter().enumerate() {
                            let band = &accumulators.bands[job.band];
                            let mut band_quality = quality.clone();
                            band_quality.reservoir_base =
                                layout::reservoir_base(band.rows, request.width(), mix.channels);
                            band_quality.tile = [job.column, job.row, job.width, job.height];
                            let uniform = layout::uniform_quality(
                                camera,
                                lighting,
                                request,
                                counts,
                                (band.first_row, band.rows),
                                sample,
                                band_quality.clone(),
                            )?;
                            let offset = self.uniform_stride.saturating_mul(slot as u64);
                            let dynamic = u32::try_from(offset).unwrap_or(u32::MAX);
                            queue.write_buffer(&band.uniform, offset, bytemuck::bytes_of(&uniform));
                            if let Some(rt) = rt {
                                let (Some(frame), Some(acceleration)) =
                                    (band.rt_frame.as_ref(), band.rt_acceleration.as_ref())
                                else {
                                    return Err(FinalError::Device {
                                        reason: "the RT integrator has no bound scene or acceleration group".to_owned(),
                                    });
                                };
                                pass.set_pipeline(&rt.pipeline);
                                pass.set_bind_group(0, frame, &[dynamic]);
                                pass.set_bind_group(1, &band.tracing, &[]);
                                pass.set_bind_group(2, acceleration, &[]);
                            } else {
                                pass.set_pipeline(&self.pipeline);
                                pass.set_bind_group(0, &band.frame, &[dynamic]);
                                pass.set_bind_group(1, &band.tracing, &[]);
                            }
                            let workgroups = |extent: u32| extent.div_ceil(8).max(1);
                            pass.dispatch_workgroups(workgroups(job.width), workgroups(job.height), 1);
                        }
                    }
                    let batch_started = Instant::now();
                    let submission = queue.submit([encoder.finish()]);
                    wait_tile(device, submission, watch.progress)?;
                    let elapsed = batch_started.elapsed();
                    report.record(elapsed);
                    tile_total = tile_total.saturating_add(elapsed);
                    tile_count = tile_count.saturating_add(1);
                    tile_max = tile_max.max(elapsed);
                    if watch.progress.outdated() {
                        return Err(watch.progress.refusal());
                    }
                }
            } else {
                for band in &accumulators.bands {
                    let mut band_quality = quality.clone();
                    band_quality.reservoir_base = layout::reservoir_base(band.rows, request.width(), mix.channels);
                    let width = request.width();
                    // Balanced tile partition: no thin remainder strip whose low occupancy reads as
                    // "faster" or multiplies submissions (Y70).
                    let grid = tile_grid(width, band.rows, side);
                    for row_index in 0..grid.rows {
                        if watch.progress.outdated() {
                            return Err(watch.progress.refusal());
                        }
                        let row = row_index.saturating_mul(grid.height);
                        let tile_height = grid.height.min(band.rows.saturating_sub(row)).max(1);
                        for column_index in 0..grid.columns {
                            if watch.progress.outdated() {
                                return Err(watch.progress.refusal());
                            }
                            let column = column_index.saturating_mul(grid.width);
                            let tile_width = grid.width.min(width.saturating_sub(column)).max(1);
                            band_quality.tile = [column, row, tile_width, tile_height];
                            let uniform = layout::uniform_quality(
                                camera,
                                lighting,
                                request,
                                counts,
                                (band.first_row, band.rows),
                                sample,
                                band_quality.clone(),
                            )?;
                            // The previous tile's submission completed before this write, so no
                            // uniform write can race a live batch.
                            queue.write_buffer(&band.uniform, 0, bytemuck::bytes_of(&uniform));
                            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("Z3L final render sample tile"),
                            });
                            {
                                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                                    label: Some("Z3L final render sample tile"),
                                    timestamp_writes: None,
                                });
                                if let Some(rt) = rt {
                                    let (Some(frame), Some(acceleration)) =
                                        (band.rt_frame.as_ref(), band.rt_acceleration.as_ref())
                                    else {
                                        return Err(FinalError::Device {
                                            reason: "the RT integrator has no bound scene or acceleration group"
                                                .to_owned(),
                                        });
                                    };
                                    pass.set_pipeline(&rt.pipeline);
                                    pass.set_bind_group(0, frame, &[0]);
                                    pass.set_bind_group(1, &band.tracing, &[]);
                                    pass.set_bind_group(2, acceleration, &[]);
                                } else {
                                    pass.set_pipeline(&self.pipeline);
                                    pass.set_bind_group(0, &band.frame, &[0]);
                                    pass.set_bind_group(1, &band.tracing, &[]);
                                }
                                let workgroups = |extent: u32| extent.div_ceil(8).max(1);
                                pass.dispatch_workgroups(workgroups(tile_width), workgroups(tile_height), 1);
                            }
                            let batch_started = Instant::now();
                            let submission = queue.submit([encoder.finish()]);
                            wait_tile(device, submission, watch.progress)?;
                            let elapsed = batch_started.elapsed();
                            report.record(elapsed);
                            tile_total = tile_total.saturating_add(elapsed);
                            tile_count = tile_count.saturating_add(1);
                            tile_max = tile_max.max(elapsed);
                            // A cancel is honoured after every batch, not at a sample boundary (Y65).
                            if watch.progress.outdated() {
                                return Err(watch.progress.refusal());
                            }
                        }
                    }
                }
            }
            if tile_count > 0 {
                let tile_mean = tile_total / tile_count;
                scheduler.observe_sample(side as f32, tile_mean, tile_max);
            }
            watch.progress.advance();
            // A cancel that arrived during the sample stops here, before the checkpoint's reduce and
            // read-back pay for a picture nobody will use (Y43).
            if watch.progress.outdated() {
                return Err(watch.progress.refusal());
            }
            if !watch.snapshots.pending() && checkpoints.due(watch.progress.done(), watch.progress.total()) {
                self.publish(device, queue, accumulators, watch.progress.done(), watch.snapshots)?;
            }
            // A time budget stops the run after a whole sample, on the picture it has (Y21). After
            // at least one sample, so a budget shorter than one sample still draws something.
            if let Some(budget) = watch.budget
                && started.elapsed() >= budget
            {
                break;
            }
        }
        Ok(())
    }

    /// Averages the accumulators down to a display-sized picture and hands it over, or drops it when
    /// nobody has taken the previous one.
    ///
    /// The averaging is the device's (`gpu/reduce.wgsl`): only the snapshot buffer — a megapixel at
    /// worst — is read back, and the tone map that turns it into pixels is the shell's, so the
    /// exposure can be dragged over the last picture without a second render.
    fn publish(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        accumulators: &Accumulators,
        samples: u32,
        snapshots: &Snapshots,
    ) -> Result<(), FinalError> {
        let snapshot = accumulators.snapshot;
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L final render snapshot") });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Z3L final render snapshot"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.reduce);
            pass.set_bind_group(1, &accumulators.picture_bind, &[]);
            let workgroups = |extent: u32| extent.div_ceil(8).max(1);
            for band in &accumulators.bands {
                pass.set_bind_group(0, &band.reading, &[]);
                let rows = band.rows.div_ceil(snapshot.stride).max(1);
                pass.dispatch_workgroups(workgroups(snapshot.width), workgroups(rows), 1);
            }
        }
        queue.submit([encoder.finish()]);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| FinalError::Device { reason: format!("the device did not finish a snapshot: {error}") })?;
        let Ok(pixels) = usize::try_from(snapshot.pixels()) else {
            return Err(FinalError::ImageSize { width: snapshot.width, height: snapshot.height });
        };
        let sums: Vec<[f32; 4]> = read_back(device, queue, &accumulators.picture, 0, pixels)?;
        let image = Image::from_accumulation(snapshot.width, snapshot.height, &sums, samples.max(1))?;
        snapshots.publish(Snapshot { image, samples });
        Ok(())
    }
}

/// When a run publishes a picture: often enough to look alive, seldom enough to pay for nothing.
///
/// Two rules, because one is not enough: a plate publishes every [`SNAPSHOT_INTERVAL`] whatever its
/// sample count, and a draft that finishes in the interval still publishes [`MIN_CHECKPOINTS`] evenly
/// spaced pictures instead of none. Both are counted in samples and time the loop already has, so the
/// decision costs a subtraction.
struct Checkpoints {
    /// The sample interval that publishes however short the run is.
    every: u32,
    /// When the last picture was published.
    last: Instant,
    /// Whether the first sample's picture was already published (Y43).
    first: bool,
}

impl Checkpoints {
    /// The checkpoints of a run of `samples` samples.
    fn new(samples: u32) -> Self {
        Self { every: samples.div_ceil(MIN_CHECKPOINTS).max(1), last: Instant::now(), first: true }
    }

    /// Whether the picture after `done` samples is worth publishing.
    ///
    /// The first sample publishes at once, so a render shows its first picture as soon as one
    /// sample exists instead of waiting for the interval or the block (Y43). Never the last one:
    /// the finished image follows it, and two pictures of the same sample count would only teach
    /// a viewer that the number does not move.
    fn due(&mut self, done: u32, total: u32) -> bool {
        if done >= total {
            return false;
        }
        if !std::mem::take(&mut self.first)
            && !done.is_multiple_of(self.every)
            && self.last.elapsed() < SNAPSHOT_INTERVAL
        {
            return false;
        }
        self.last = Instant::now();
        true
    }
}

/// The empty light-id mapping the ordinary watch borrows (Y27).
static NO_LIGHT_IDS: crate::job::LightIds =
    crate::job::LightIds { key: None, suns: Vec::new(), points: Vec::new(), areas: Vec::new() };

/// What a surface watches while a run works: the counter it reads and the pictures it takes.
///
/// The two travel together because a run answers a surface in exactly two ways — how far it is, and
/// what it looks like — and because neither is a return value: a picture arrives many times during
/// one call, and the answer the call itself gives is the file.
#[derive(Clone, Copy, Debug)]
pub struct Watch<'a> {
    /// The run's cancel flag and its sample counter.
    pub progress: &'a Progress,
    /// The mailbox the run publishes its pictures into.
    pub snapshots: &'a Snapshots,
    /// Whether the learned pass refines the filtered picture (Y20).
    pub neural: bool,
    /// Whether the run keeps every pixel's sample and guide for a trainer or a measurement.
    pub keep_frames: bool,
    /// The time budget of a run, when it has one: positive seconds after which the run stops on the
    /// samples it has (Y21). None is a fixed sample count with the picture of before.
    pub budget: Option<Duration>,
    /// The fewest samples a pixel takes before early retirement, in samples (Y36); the default is
    /// [`crate::denoise::MIN_SAMPLES`], and a reference run sets it to the request's count so every
    /// pixel takes every sample and the stored reference is converged.
    pub min_samples: u32,
    /// Whether a pixel whose error bar converged may retire early (Y39); false traces every pixel
    /// to the full requested sample count for a measurement.
    pub retire: bool,
    /// The most light bounces one path takes (`crate::DEFAULT_BOUNCES` is the default).
    pub bounces: u32,
    /// The diffuse bounce limit (`crate::DEFAULT_DIFFUSE_BOUNCES`).
    pub diffuse_bounces: u32,
    /// The glossy bounce limit (`crate::DEFAULT_GLOSSY_BOUNCES`).
    pub glossy_bounces: u32,
    /// The transmission bounce limit (`crate::DEFAULT_TRANSMISSION_BOUNCES`).
    pub transmission_bounces: u32,
    /// The radiance ceiling of one sample, in linear units (`crate::MAX_SAMPLE_CLAMP` is off).
    pub sample_clamp: f32,
    /// The indirect radiance ceiling in linear units (`crate::MAX_SAMPLE_CLAMP` is off).
    pub indirect_clamp: f32,
    /// The recorded GPU load limit in percent (Y63); accepted for metadata/workspace
    /// compatibility, and the tracer runs continuously at full speed without any pause (Y64).
    pub gpu_load_limit: u32,
    /// The target wall time of one bounded GPU batch (Y65); [`DEFAULT_BATCH_TARGET`] is 8 ms and
    /// the scheduler adapts the tile side to it, with no pause between batches.
    pub batch_target: Duration,
    /// An experiment or test override of the first tile side in pixels; `None` starts at 64 and
    /// adapts. The scheduler still clamps it to [`MIN_TILE_SIDE`]..=[`MAX_TILE_SIDE`].
    pub batch_tile: Option<u32>,
    /// Whether the photon pass runs and the diffuse gather replaces the diffuse continuation (Y26).
    pub photon_map: bool,
    /// How many photons the pass emits when the map is on.
    pub photon_count: u32,
    /// How many cells the photon grid has along the frame's longest side.
    pub photon_resolution: u32,
    /// The loaded HDRI environment map lighting escape rays and direct light (Y32); absent keeps
    /// the frame's uniform environment.
    pub environment_map: Option<&'a scene::EnvironmentMap>,
    /// Whether the run keeps one radiance channel per scene light (Y27).
    pub light_mix: bool,
    /// Whether direct light reuses weighted reservoirs across neighbour pixels (Y29).
    pub reservoir: bool,
    /// How many fresh light candidates one reservoir vertex draws per sample (Y29).
    pub reservoir_lights: u32,
    /// Whether the transport samples one wavelength per path (Y35).
    pub spectral: bool,
    /// How many à-trous filter levels run (Y40); zero leaves the samples unchanged.
    pub denoise_levels: u32,
    /// The diagnostic channels kept as linear pictures beside the render (Y40).
    pub aovs: &'a [Aov],
    /// The caller's identity for each light the frame carries, for a mixed run (Y27).
    pub light_ids: &'a crate::job::LightIds,
    /// The global fog/haze volume (Y72); off by default.
    pub volume: crate::Volume,
    /// Whether this run may continue the tracer's pinned full-render accumulation and leave its own
    /// for the next render of the same transport inputs (Y74). Off is the one-shot render of before.
    pub resume: bool,
}

impl<'a> Watch<'a> {
    /// The ordinary watch: progress and pictures, no learned pass and no kept frames.
    pub fn new(progress: &'a Progress, snapshots: &'a Snapshots) -> Self {
        Self {
            progress,
            snapshots,
            neural: false,
            keep_frames: false,
            budget: None,
            min_samples: crate::denoise::MIN_SAMPLES,
            retire: true,
            bounces: crate::DEFAULT_BOUNCES,
            diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
            glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
            transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
            sample_clamp: crate::MAX_SAMPLE_CLAMP,
            indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
            gpu_load_limit: crate::MAX_GPU_LOAD_PERCENT,
            batch_target: DEFAULT_BATCH_TARGET,
            batch_tile: None,
            photon_map: false,
            photon_count: crate::DEFAULT_PHOTON_COUNT,
            photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION,
            environment_map: None,
            light_mix: false,
            reservoir: false,
            reservoir_lights: crate::DEFAULT_RESERVOIR_LIGHTS,
            spectral: false,
            denoise_levels: crate::denoise::LEVELS,
            aovs: &[],
            light_ids: &NO_LIGHT_IDS,
            volume: crate::Volume::default(),
            resume: false,
        }
    }

    /// The same watch with an HDRI environment map for the run (Y32).
    pub fn with_environment_map(mut self, map: Option<&'a scene::EnvironmentMap>) -> Self {
        self.environment_map = map;
        self
    }

    /// The same watch for a resumable run: one that reuses and keeps the pinned full render (Y74).
    pub fn with_resume(mut self, resume: bool) -> Self {
        self.resume = resume;
        self
    }
}

/// One picture of a run at the size a screen shows it: linear radiance per pixel, and the samples
/// behind it.
///
/// It carries radiance and not bytes on purpose: the file's curve is the shell's, so dragging the
/// exposure re-tones the picture it already has instead of paying for another run (Y6).
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    image: Image,
    samples: u32,
}

impl Snapshot {
    /// `image` as a snapshot of `samples`, averaged down to a display size when the image is larger.
    ///
    /// A block average is what a smaller picture of the same light is: the mean of the pixels, not the
    /// mean of the means, so a bright window in a block still counts as its area.
    pub fn of(image: &Image, samples: u32) -> Result<Self, FinalError> {
        let shape = SnapshotShape::of(image.width(), image.height());
        if shape.stride == 1 && shape.width == image.width() && shape.height == image.height() {
            return Ok(Self { image: image.clone(), samples });
        }
        let mut radiance = Vec::with_capacity(usize::try_from(shape.pixels()).unwrap_or(0));
        for row in 0..shape.height {
            let top = row * shape.stride;
            for column in 0..shape.width {
                let left = column * shape.stride;
                let mut sum = [0.0f64; 3];
                let mut count = 0.0f64;
                for y in top..top.saturating_add(shape.stride).min(image.height()) {
                    for x in left..left.saturating_add(shape.stride).min(image.width()) {
                        if let Some(pixel) = image.radiance_at(x, y) {
                            sum[0] += f64::from(pixel[0]);
                            sum[1] += f64::from(pixel[1]);
                            sum[2] += f64::from(pixel[2]);
                            count += 1.0;
                        }
                    }
                }
                let count = if count > 0.0 { count } else { 1.0 };
                radiance.push([(sum[0] / count) as f32, (sum[1] / count) as f32, (sum[2] / count) as f32]);
            }
        }
        Ok(Self { image: Image::from_linear(shape.width, shape.height, &radiance)?, samples })
    }

    /// The picture itself, as linear radiance the shell tone-maps.
    pub fn image(&self) -> &Image {
        &self.image
    }

    /// The picture's width in pixels.
    pub fn width(&self) -> u32 {
        self.image.width()
    }

    /// The picture's height in pixels.
    pub fn height(&self) -> u32 {
        self.image.height()
    }

    /// How many samples the picture is made of.
    pub fn samples(&self) -> u32 {
        self.samples
    }
}

/// The latest generation and scene revision a worker accepts (Y66).
///
/// Shared by the shell's persistent render worker and the run's [`Progress`] and [`Snapshots`]: a
/// newer request advances the generation, a scene edit advances the revision, and any run whose
/// tag no longer matches is stale — it stops at the next batch boundary and its snapshots are
/// refused before publication. A fresh token with no tag accepts generation zero at revision zero.
#[derive(Clone, Debug)]
pub struct Freshness {
    generation: std::sync::Arc<AtomicU64>,
    revision: std::sync::Arc<AtomicU64>,
}

impl Default for Freshness {
    fn default() -> Self {
        Self::new()
    }
}

impl Freshness {
    /// A token at generation zero and revision zero.
    pub fn new() -> Self {
        Self { generation: std::sync::Arc::new(AtomicU64::new(0)), revision: std::sync::Arc::new(AtomicU64::new(0)) }
    }

    /// Publishes an explicit `(generation, revision)` pair, monotonic in normal use.
    pub fn set(&self, generation: u64, revision: u64) {
        self.revision.store(revision, Ordering::SeqCst);
        self.generation.store(generation, Ordering::SeqCst);
    }

    /// Advances to the next generation for a request of `revision` and returns the new generation.
    pub fn advance(&self, revision: u64) -> u64 {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst).saturating_add(1);
        self.revision.store(revision, Ordering::SeqCst);
        generation
    }

    /// The newest generation.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// The newest scene revision.
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    /// Whether `(generation, revision)` is still the newest pair.
    pub fn current(&self, generation: u64, revision: u64) -> bool {
        self.generation() == generation && self.revision() == revision
    }
}

/// The one slot a run publishes its pictures into.
///
/// Bounded, not a queue: a picture nobody has taken is replaced by the next one, so a window that is
/// busy, hidden or slow loses pictures instead of growing memory behind a thread that renders faster
/// than the screen refreshes. The counters say what happened — how many were published and how many
/// were dropped unread — so the behaviour is a test and not a hope.
#[derive(Debug, Default)]
pub struct Snapshots {
    slot: Mutex<Option<Snapshot>>,
    published: AtomicU64,
    replaced: AtomicU64,
    rejected: AtomicU64,
    gate: Option<(u64, u64, Freshness)>,
}

impl Snapshots {
    /// A mailbox nobody has published into.
    pub fn new() -> Self {
        Self::default()
    }

    /// A mailbox that refuses pictures from a stale generation or scene revision (Y66).
    pub fn tagged(generation: u64, revision: u64, freshness: Freshness) -> Self {
        Self { gate: Some((generation, revision, freshness)), ..Self::default() }
    }

    /// Publishes `snapshot`, replacing one nobody has taken, unless its tag is stale (Y66).
    pub fn publish(&self, snapshot: Snapshot) {
        if let Some((generation, revision, freshness)) = &self.gate
            && !freshness.current(*generation, *revision)
        {
            self.rejected.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let mut slot = self.lock();
        if slot.replace(snapshot).is_some() {
            self.replaced.fetch_add(1, Ordering::Relaxed);
        }
        drop(slot);
        self.published.fetch_add(1, Ordering::Relaxed);
    }

    /// Takes the picture waiting, if there is one.
    pub fn take(&self) -> Option<Snapshot> {
        self.lock().take()
    }

    /// Whether a picture is waiting untaken: a worker skips a snapshot it would only replace, since
    /// the reader is behind and the picture it has is still the newest one anyone can show.
    pub fn pending(&self) -> bool {
        self.lock().is_some()
    }

    /// How many pictures were published, taken or not.
    pub fn published(&self) -> u64 {
        self.published.load(Ordering::Relaxed)
    }

    /// How many pictures were published while an unread one waited, and so never seen.
    pub fn replaced(&self) -> u64 {
        self.replaced.load(Ordering::Relaxed)
    }

    /// How many pictures were refused because their generation or revision was stale (Y66).
    pub fn rejected(&self) -> u64 {
        self.rejected.load(Ordering::Relaxed)
    }

    /// The slot, even when a thread that died inside a publish poisoned the lock: a lost picture is
    /// not a reason to lose the next one, and `AGENTS.md` §4.4 asks for a fallback, not a panic.
    fn lock(&self) -> MutexGuard<'_, Option<Snapshot>> {
        match self.slot.lock() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

/// One band's buffer: a [`layout::GpuPixel`] for every pixel it traces.
///
/// One buffer rather than three, because a compute shader has eight storage bindings in a stage and
/// the frame's own arrays take six of them; and one allocation, because a sample writes all four
/// `vec4`s of a pixel anyway. The device zeroes it: an accumulator that began at a previous run's
/// numbers would average two pictures together.
fn strip_buffer(device: &wgpu::Device, pixels: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Z3L final render band"),
        size: (std::mem::size_of::<layout::GpuPixel>() as u64).saturating_mul(pixels).max(16),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// The frame one band's pixels make: their means, their variance and the guide the filter reads.
///
/// The averaging and the filters are the host's (`crate::denoise`), which is where the tests measure
/// them; this function is the one place a band's rows become that frame.
pub(crate) fn denoise_frame(
    width: u32,
    height: u32,
    traced: &[layout::GpuPixel],
) -> Result<crate::denoise::Frame, FinalError> {
    let pixels: Vec<crate::denoise::Sample> = traced.iter().map(layout::GpuPixel::sample).collect();
    let guides: Vec<crate::denoise::Guide> = traced.iter().map(layout::GpuPixel::guide).collect();
    crate::denoise::Frame::new(width, height, pixels, guides)
}

/// One pixel's value for one diagnostic AOV channel (Y40), in the channel's natural linear units.
pub(crate) fn aov_pixel(aov: Aov, pixel: &layout::GpuPixel) -> [f32; 3] {
    match aov {
        Aov::Raw => pixel.sample().mean,
        Aov::Direct => pixel.direct_sample().mean,
        Aov::Indirect => pixel.indirect_sample().mean,
        Aov::Albedo => pixel.guide().albedo,
        Aov::Normal => pixel.guide().unit_normal(),
        Aov::Distance => {
            let distance = pixel.guide().distance;
            [distance, distance, distance]
        }
        Aov::Variance => pixel.sample().variance,
        Aov::Visibility => pixel.visibility_sample(),
    }
}

/// One band's direct or diffuse indirect part as a frame of its own (Y21).
pub(crate) fn split_frame(
    width: u32,
    height: u32,
    traced: &[layout::GpuPixel],
    direct: bool,
) -> Result<crate::denoise::Frame, FinalError> {
    let pixels: Vec<crate::denoise::Sample> =
        traced.iter().map(|pixel| if direct { pixel.direct_sample() } else { pixel.indirect_sample() }).collect();
    let guides: Vec<crate::denoise::Guide> = traced.iter().map(layout::GpuPixel::guide).collect();
    crate::denoise::Frame::new(width, height, pixels, guides)
}

impl std::fmt::Debug for Tracer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Tracer").field("revision", &self.revision()).field("builds", &self.builds).finish()
    }
}

/// Uploads `values` as one read-only storage buffer, with one spare element when there are none.
///
/// A zero-length buffer is not a legal binding, and an empty frame is a legal frame: one zeroed
/// element is uploaded instead and the shader's own counts keep it unreachable.
fn storage_buffer<T: bytemuck::Pod>(device: &wgpu::Device, label: &str, values: &[T]) -> wgpu::Buffer {
    let bytes = bytemuck::cast_slice(values);
    let contents = if bytes.is_empty() { vec![0u8; std::mem::size_of::<T>()] } else { bytes.to_vec() };
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: &contents,
        usage: wgpu::BufferUsages::STORAGE,
    })
}

/// Copies `rows` image rows of a band's light-mix buffer back to the host (Y27).
///
/// One pixel holds `channels` consecutive `vec4` sums, so a row is `width * channels` vectors
/// and each band's slice of the staging buffer is its own rows on that stride.
fn read_mix_rows(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bands: &[Band],
    width: u32,
    first_row: u32,
    rows: u32,
    channels: usize,
) -> Result<Vec<[f32; 4]>, FinalError> {
    let channels = channels.max(1) as u64;
    let bytes_per_row = u64::from(width).saturating_mul(channels).saturating_mul(16);
    let Some(pixels) = u64::from(width).checked_mul(u64::from(rows)).and_then(|p| p.checked_mul(channels)) else {
        return Err(FinalError::ImageSize { width, height: rows });
    };
    let Ok(elements) = usize::try_from(pixels) else {
        return Err(FinalError::ImageSize { width, height: rows });
    };
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Z3L final render light-mix read-back"),
        size: bytes_per_row.saturating_mul(u64::from(rows)).max(16),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("Z3L final render light-mix read-back"),
    });
    let end = first_row.saturating_add(rows);
    let mut copied = false;
    for band in bands {
        let start = band.first_row.max(first_row);
        let stop = band.first_row.saturating_add(band.rows).min(end);
        if stop <= start {
            continue;
        }
        let source = u64::from(start - band.first_row).saturating_mul(bytes_per_row);
        let destination = u64::from(start - first_row).saturating_mul(bytes_per_row);
        let size = u64::from(stop - start).saturating_mul(bytes_per_row);
        encoder.copy_buffer_to_buffer(&band.mix, source, &staging, destination, size);
        copied = true;
    }
    if copied {
        queue.submit([encoder.finish()]);
    }
    map_back::<[f32; 4]>(device, staging, elements)
}

/// Copies `rows` image rows starting at `first_row` out of the bands that hold them.
///
/// A band's filter reaches [`pad_rows`] rows past its own, and those rows belong to the neighbour: the
/// copy names each band's own overlap of the range, so what the filter reads is the image's rows and
/// not one band's. Nothing is traced twice for it — every row of the image has one accumulator.
fn read_rows<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bands: &[Band],
    width: u32,
    first_row: u32,
    rows: u32,
) -> Result<Vec<T>, FinalError> {
    let bytes_per_row = u64::from(width).saturating_mul(std::mem::size_of::<T>() as u64);
    let Ok(pixels) = usize::try_from(u64::from(width).saturating_mul(u64::from(rows))) else {
        return Err(FinalError::ImageSize { width, height: rows });
    };
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Z3L final render read-back"),
        size: bytes_per_row.saturating_mul(u64::from(rows)).max(16),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L final render read-back") });
    let end = first_row.saturating_add(rows);
    let mut copied = false;
    for band in bands {
        let start = band.first_row.max(first_row);
        let stop = band.first_row.saturating_add(band.rows).min(end);
        if stop <= start {
            continue;
        }
        let source = u64::from(start - band.first_row).saturating_mul(bytes_per_row);
        let destination = u64::from(start - first_row).saturating_mul(bytes_per_row);
        let size = u64::from(stop - start).saturating_mul(bytes_per_row);
        encoder.copy_buffer_to_buffer(&band.accumulator, source, &staging, destination, size);
        copied = true;
    }
    if copied {
        queue.submit([encoder.finish()]);
    }
    map_back::<T>(device, staging, pixels)
}

/// Copies one buffer's first `pixels` elements back to the host.
fn read_back<T: bytemuck::Pod>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    offset: u64,
    pixels: usize,
) -> Result<Vec<T>, FinalError> {
    let bytes = (std::mem::size_of::<T>() as u64).saturating_mul(pixels as u64).max(16);
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Z3L final render read-back"),
        size: bytes,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("Z3L final render read-back") });
    encoder.copy_buffer_to_buffer(source, offset, &staging, 0, bytes);
    queue.submit([encoder.finish()]);
    map_back::<T>(device, staging, pixels)
}

/// Maps a staged buffer and reads `pixels` elements of `T` out of it.
fn map_back<T: bytemuck::Pod>(
    device: &wgpu::Device,
    staging: wgpu::Buffer,
    pixels: usize,
) -> Result<Vec<T>, FinalError> {
    let slice = staging.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|error| FinalError::Device { reason: format!("the image could not be read back: {error}") })?;
    receiver
        .recv()
        .map_err(|_| FinalError::Device { reason: "the read-back never answered".to_owned() })?
        .map_err(|error| FinalError::Device { reason: format!("the image could not be mapped: {error}") })?;
    let mut values = Vec::with_capacity(pixels);
    {
        let mapped = slice
            .get_mapped_range()
            .map_err(|error| FinalError::Device { reason: format!("the image is not mapped: {error}") })?;
        let read: &[T] = bytemuck::try_cast_slice(&mapped)
            .map_err(|error| FinalError::Device { reason: format!("the accumulator is not readable: {error}") })?;
        values.extend_from_slice(&read[..read.len().min(pixels)]);
    }
    staging.unmap();
    Ok(values)
}

/// The run's cancel flag and its sample counter, which a surface reads while a render runs.
///
/// The values are atomics because a window reads them on its own thread: the surface polls
/// [`Progress::done`] between frames and sets [`Progress::cancel`] from a button, and neither waits
/// for the tracer to reach a checkpoint.
#[derive(Debug)]
pub struct Progress {
    total: u32,
    done: AtomicU32,
    cancelled: AtomicBool,
    generation: u64,
    revision: u64,
    freshness: Option<Freshness>,
}

impl Progress {
    /// A fresh run of `total` samples with no freshness tag (always current unless cancelled).
    pub fn new(total: u32) -> Self {
        Self {
            total,
            done: AtomicU32::new(0),
            cancelled: AtomicBool::new(false),
            generation: 0,
            revision: 0,
            freshness: None,
        }
    }

    /// A run of `total` samples tagged with its generation and scene revision (Y66).
    ///
    /// The tag stops the run at the next batch boundary once a newer request or scene revision
    /// advances `freshness`, and [`Self::stale`] lets the publisher refuse its snapshots.
    pub fn tagged(total: u32, generation: u64, revision: u64, freshness: Freshness) -> Self {
        Self {
            total,
            done: AtomicU32::new(0),
            cancelled: AtomicBool::new(false),
            generation,
            revision,
            freshness: Some(freshness),
        }
    }

    /// Whether a newer generation or scene revision superseded this run (Y66).
    pub fn stale(&self) -> bool {
        self.freshness.as_ref().is_some_and(|freshness| !freshness.current(self.generation, self.revision))
    }

    /// Whether the run should stop at a batch boundary: cancelled or superseded (Y66).
    pub fn outdated(&self) -> bool {
        self.cancelled() || self.stale()
    }

    /// How many samples the run takes.
    pub fn total(&self) -> u32 {
        self.total
    }

    /// How many samples have been traced.
    pub fn done(&self) -> u32 {
        self.done.load(Ordering::Relaxed)
    }

    /// How far the run is, as `0.0..=1.0`, which a progress bar draws.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.done().min(self.total) as f32 / self.total as f32
    }

    /// Whether the person asked the render to stop.
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Asks the render to stop at the next sample boundary.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Sets the samples already accumulated before a resumed run continues (Y74): a resumed run
    /// starts its progress at the kept count and its next advance lands on the next sample. A count
    /// past the run's total is clamped to the total, so a request at or below the kept count is a
    /// completed bar.
    pub fn resume_from(&self, done: u32) {
        self.done.store(done.min(self.total), Ordering::Relaxed);
    }

    /// One more sample is done.
    pub(crate) fn advance(&self) {
        let done = self.done().saturating_add(1).min(self.total);
        self.done.store(done, Ordering::Relaxed);
    }

    /// The refusal a cancelled run reports, in the samples it took and the samples it owed.
    pub(crate) fn refusal(&self) -> FinalError {
        FinalError::Cancelled { samples: self.done(), total: self.total }
    }
}

/// The linear radiance of one image: what the tracer summed, and what the filter made of it.
///
/// Both pictures travel because they answer two questions: the sums are the raw estimator, which a
/// reference is measured against and a test reads a single sample's value from, and `denoised` is the
/// picture the file is written of.
#[derive(Clone, Debug, PartialEq)]
pub struct Accumulation {
    width: u32,
    height: u32,
    samples: u32,
    sums: Vec<[f32; 4]>,
    denoised: Vec<[f32; 3]>,
    single: Option<Vec<[f32; 3]>>,
    wavelet: Option<Vec<[f32; 3]>>,
    detail_samples: Option<Vec<crate::denoise::Sample>>,
    detail_guides: Option<Vec<crate::denoise::Guide>>,
    mix: Option<MixData>,
    aovs: Vec<(Aov, Image)>,
}

/// The kept per-light radiance pictures of one mixed render (Y27): channel zero is the world,
/// `ids[i]` owns channel `i + 1`, and the guide, variance and sample count are the run's own so a
/// recombination can re-filter without tracing.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MixData {
    pub(crate) ids: Vec<u64>,
    pub(crate) channels: Vec<Image>,
    pub(crate) guides: Vec<crate::denoise::Guide>,
    pub(crate) variances: Vec<[f32; 3]>,
    pub(crate) counts: Vec<u32>,
    pub(crate) samples: u32,
}

impl Accumulation {
    /// Assembles one finished run from the parts the CPU backend computes (Y92).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parts(
        width: u32,
        height: u32,
        samples: u32,
        sums: Vec<[f32; 4]>,
        denoised: Vec<[f32; 3]>,
        single: Option<Vec<[f32; 3]>>,
        mix: Option<MixData>,
        aovs: Vec<(Aov, Image)>,
    ) -> Self {
        Self {
            width,
            height,
            samples,
            sums,
            denoised,
            single,
            wavelet: None,
            detail_samples: None,
            detail_guides: None,
            mix,
            aovs,
        }
    }

    /// The image the filter made, which is the picture a render writes.
    pub fn into_image(self) -> Result<Image, FinalError> {
        Image::from_linear(self.width, self.height, &self.denoised)
    }

    /// The image as the samples alone average to, before any filter touched it.
    ///
    /// A test comparing a render against a reference uses this one: the filter is what is being
    /// measured, so it must not be able to hide inside the reference.
    pub fn raw_image(&self) -> Result<Image, FinalError> {
        Image::from_accumulation(self.width, self.height, &self.sums, self.samples)
    }

    /// The raw sums, per pixel: three channels of radiance and the number of samples behind them.
    pub fn sums(&self) -> &[[f32; 4]] {
        &self.sums
    }

    /// The denoised radiance, per pixel, row-major from the top.
    pub fn denoised(&self) -> &[[f32; 3]] {
        &self.denoised
    }

    /// The single-buffer picture of the same accumulation when the run carried a time budget (Y21),
    /// so a test can compare the split and single filters at one sample count and one wall clock.
    /// The split filter is the default for every render since Y41; this diagnostic copy is kept only
    /// for a budget run.
    pub fn single(&self) -> Option<&[[f32; 3]]> {
        self.single.as_deref()
    }

    /// How many samples the run actually took: the request's count, or fewer when the budget ended it.
    pub fn samples_taken(&self) -> u32 {
        self.samples
    }

    /// The plain filtered picture beside the learned one, when the learned pass ran (Y20); since Y41
    /// it is the split direct/indirect picture the learned residual refines.
    pub fn wavelet(&self) -> Option<&[[f32; 3]]> {
        self.wavelet.as_deref()
    }

    /// Every pixel's sample and guide, when the run was asked to keep them (Y20 trainer and tests).
    pub fn detail(&self) -> Option<(&[crate::denoise::Sample], &[crate::denoise::Guide])> {
        match (self.detail_samples.as_deref(), self.detail_guides.as_deref()) {
            (Some(samples), Some(guides)) => Some((samples, guides)),
            _ => None,
        }
    }

    /// How many samples each pixel was offered, which is the most any of them took.
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// How many samples one pixel actually took, which is fewer than [`Accumulation::samples`] where
    /// the pixel converged and retired (`crate::denoise::MIN_SAMPLES`).
    pub fn sample_count(&self, x: u32, y: u32) -> Option<u32> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let at = usize::try_from(u64::from(y) * u64::from(self.width) + u64::from(x)).ok()?;
        self.sums.get(at).map(|sum| sum[3].max(0.0) as u32)
    }

    /// The image width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The image height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The diagnostic AOV pictures the run was asked for, in first-seen channel order (Y40).
    pub fn aovs(&self) -> &[(Aov, Image)] {
        &self.aovs
    }

    /// The kept per-light pictures, when the run carried a light mix (Y27).
    pub(crate) fn mix(&self) -> Option<&MixData> {
        self.mix.as_ref()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_light_exposure_in_the_shader_is_the_scenes_own() {
        // The viewport's shader and this one read one exposure constant, written twice because WGSL
        // cannot import a Rust value. A drift is a viewport and a final render that disagree about how
        // bright a lamp is, which is the defect this constant exists to close (U161).
        let source = include_str!("shader.wgsl");
        let line = source
            .lines()
            .find(|line| line.trim_start().starts_with("const LIGHT_EXPOSURE"))
            .expect("the shader names its exposure");
        let value: f32 = line
            .split('=')
            .nth(1)
            .and_then(|value| value.trim().trim_end_matches(';').trim().parse().ok())
            .expect("the exposure is a number");
        assert!((value - scene::LIGHT_EXPOSURE).abs() < f32::EPSILON, "{value} is not `scene::LIGHT_EXPOSURE`");
        // A rectangle emits from one side: its back is not an obstacle the camera or a path meets.
        assert!(source.contains("denominator >= 0.0"), "the face's back is refused by `intersect_area`");
    }

    /// One picture of a known colour, so a snapshot's own arithmetic is what is measured.
    fn picture(width: u32, height: u32, left: f32, right: f32) -> Image {
        let mut radiance = Vec::new();
        for _row in 0..height {
            for column in 0..width {
                let value = if column < width / 2 { left } else { right };
                radiance.push([value, value, value]);
            }
        }
        Image::from_linear(width, height, &radiance).expect("a picture of two values")
    }

    #[test]
    fn a_snapshot_is_the_whole_frame_averaged_down_to_a_display_size() {
        // An image wider than the snapshot's cap is averaged by blocks, never cropped or stretched.
        let wide = SnapshotShape::of(4096, 2048);
        assert_eq!((wide.stride, wide.width, wide.height), (2, 2048, 1024), "{wide:?}");
        let image = picture(4096, 2048, 0.25, 0.75);
        let snapshot = Snapshot::of(&image, 4).expect("the picture is a snapshot");
        assert_eq!((snapshot.width(), snapshot.height(), snapshot.samples()), (2048, 1024, 4));
        let middle = snapshot.image().radiance_at(256, 10).expect("a pixel of the middle of the left half");
        assert!((middle[0] - 0.25).abs() < 1e-6, "a block of one value averages to it: {middle:?}");
        let edge = snapshot.image().radiance_at(1024, 10).expect("the first pixel of the right half");
        assert!((edge[0] - 0.75).abs() < 1e-6, "the halves stay where they were: {edge:?}");

        // An image inside the cap is its own snapshot, pixel for pixel and without a copy of a copy.
        let small = picture(64, 32, 0.5, 0.5);
        let same = Snapshot::of(&small, 16).expect("a small picture is a snapshot");
        assert_eq!((same.width(), same.height()), (64, 32));
        assert_eq!(same.image(), &small, "a picture that already fits travels as it is");
    }

    #[test]
    fn the_checkpoint_shader_reads_the_accumulator_pitch_and_stays_inside_its_band() {
        // The reduce binding is a raw `array<vec4<f32>>`: one GpuPixel is size_of/16 vec4 words,
        // and the shader's constant and its out-of-band guard are what keep a checkpoint from
        // reading the wrong pixels or zeroing the next band's rows (Y54).
        let source = include_str!("reduce.wgsl");
        let vec4s = std::mem::size_of::<layout::GpuPixel>() / 16;
        assert_eq!(vec4s, 11, "GpuPixel is eleven vec4 words");
        assert!(
            source.contains(&format!("const PIXEL_VEC4: u32 = {vec4s}u;")),
            "the checkpoint shader's pixel pitch matches GpuPixel's {vec4s} vec4 words"
        );
        assert!(source.contains("id.y >= band_out_rows"), "extra reduce threads stop at the band's last row");
        let module = naga::front::wgsl::parse_str(source).expect("the checkpoint shader parses as WGSL");
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all())
            .validate(&module)
            .expect("the checkpoint shader validates");
    }

    #[test]
    fn the_batch_scheduler_starts_at_64_and_adapts_with_bounds_and_smoothing() {
        // Y70: the initial tile scales with the target (64 px at the 8 ms reference, 96 px at the
        // 16 ms Balanced default, 362 px at the 256 ms final target). A slow sample shrinks at once
        // at the target-scaled hard threshold and a fast one grows smoothly, all inside the 8 px
        // workgroup minimum and the 8192 px maximum.
        assert_eq!(DEFAULT_BATCH_TARGET, Duration::from_millis(16), "Balanced default is 16 ms");
        assert_eq!(INTERACTIVE_BATCH_TARGET, Duration::from_millis(8));
        assert_eq!(PROGRESSIVE_BATCH_TARGET, Duration::from_millis(16));
        assert_eq!(FINAL_BATCH_TARGET, Duration::from_millis(256));
        assert!(PROGRESSIVE_BATCH_TARGET <= Duration::from_millis(16), "Balanced budget is 16 ms");
        let scheduler = BatchScheduler::new(Duration::from_millis(8), None);
        assert_eq!(scheduler.side(), INITIAL_TILE_SIDE);
        assert_eq!(scheduler.target_ms, 8.0);
        let balanced = BatchScheduler::new(DEFAULT_BATCH_TARGET, None);
        assert_eq!(balanced.target_ms, 16.0, "the default balanced target is 16 ms");
        assert!(balanced.side() > INITIAL_TILE_SIDE, "a larger target starts with a larger tile: {}", balanced.side());
        let final_run = BatchScheduler::new(FINAL_BATCH_TARGET, None);
        assert!(final_run.side() > balanced.side(), "the final target starts larger still: {}", final_run.side());
        assert!(final_run.side() <= MAX_TILE_SIDE);
        assert_eq!(quantize_side(60.0), 64, "a tile side quantises to the 8 px workgroup");
        assert_eq!(quantize_side(1.0), MIN_TILE_SIDE);
        assert_eq!(MIN_TILE_SIDE, 48, "the practical floor is one 36-workgroup wave");
        assert_eq!(quantize_side(5000.0), 5000);
        assert_eq!(quantize_side(9000.0), MAX_TILE_SIDE);

        // A sample over the hard shrink threshold shrinks immediately instead of waiting for smoothing.
        let mut slow = BatchScheduler::new(Duration::from_millis(8), None);
        slow.observe_sample(64.0, Duration::from_millis(25), Duration::from_millis(25));
        assert!(slow.side() < INITIAL_TILE_SIDE, "a 25 ms sample shrinks the tile at once: {}", slow.side());

        // A sample well under target grows by one smoothed step, not by the full ratio.
        let mut fast = BatchScheduler::new(Duration::from_millis(8), None);
        fast.observe_sample(64.0, Duration::from_millis(1), Duration::from_millis(1));
        assert!(fast.side() > INITIAL_TILE_SIDE, "a 1 ms sample grows the tile: {}", fast.side());
        assert!(fast.side() < 96, "growth is smoothed, not a jump to the clamp: {}", fast.side());

        // Even a tiny strip at a huge target never leaves the bounds.
        let mut tiny = BatchScheduler::new(Duration::from_millis(8), Some(8));
        for _ in 0..100 {
            let side = tiny.side() as f32;
            tiny.observe_sample(side, Duration::from_micros(10), Duration::from_micros(10));
        }
        assert!(tiny.side() <= MAX_TILE_SIDE, "the side stops at the maximum: {}", tiny.side());
        let mut pinned = BatchScheduler::new(Duration::from_millis(4), None);
        for _ in 0..100 {
            let side = pinned.side();
            let took = Duration::from_millis(u64::from(side));
            pinned.observe_sample(side as f32, took, took);
        }
        assert_eq!(pinned.side(), MIN_TILE_SIDE, "a strip that keeps improving stops at the practical floor");

        // A shrink that does not improve the time finds the one-wave latency floor and restores the
        // previous side instead of shrinking all the way down (target 4 ms on a heavy scene).
        let mut plateau = BatchScheduler::new(Duration::from_millis(4), Some(64));
        plateau.observe_sample(64.0, Duration::from_millis(8), Duration::from_millis(8));
        let shrunk = plateau.side();
        assert!(shrunk < 64, "the first slow strip shrinks: {shrunk}");
        let before = plateau.side();
        plateau.observe_sample(before as f32, Duration::from_millis(8), Duration::from_millis(8));
        assert!(plateau.side() >= before, "a plateau stops the shrink and restores a usable side: {}", plateau.side());
        assert_eq!(BatchScheduler::new(Duration::from_millis(4), None).target_ms, 4.0);
        assert_eq!(BatchScheduler::new(Duration::from_millis(16), None).target_ms, 16.0);
        assert_eq!(BatchScheduler::new(Duration::from_millis(32), None).target_ms, 32.0);
    }

    #[test]
    fn the_balanced_tile_grid_covers_a_band_without_a_thin_remainder() {
        // Y70: ceil division on both axes turns a 1568 x 318 band cut at 256 px into seven 224 px
        // columns and two 159 px rows, covering the band exactly with no thin 62 px remainder.
        let grid = tile_grid(1568, 318, 256);
        assert_eq!((grid.columns, grid.width, grid.rows, grid.height), (7, 224, 2, 159));
        assert_eq!(grid.columns * grid.width, 1568, "columns cover the width exactly here");
        assert_eq!(grid.rows * grid.height, 318, "rows cover the band height exactly here");
        for (width, rows, side) in [(880, 568, 181), (131, 97, 48), (192, 144, 96), (1000, 301, 64), (7, 3, 8192)] {
            let grid = tile_grid(width, rows, side);
            assert!(grid.columns >= 1 && grid.rows >= 1);
            assert!(grid.width >= 1 && grid.height >= 1);
            let mut covered_width = 0u32;
            for _ in 0..grid.columns {
                let left = covered_width;
                let tile = grid.width.min(width.saturating_sub(left)).max(1);
                covered_width = covered_width.saturating_add(tile);
            }
            assert_eq!(covered_width, width.max(1), "tiles cover {width} px once");
            let mut covered_rows = 0u32;
            for _ in 0..grid.rows {
                let top = covered_rows;
                let tile = grid.height.min(rows.saturating_sub(top)).max(1);
                covered_rows = covered_rows.saturating_add(tile);
            }
            assert_eq!(covered_rows, rows.max(1), "tiles cover {rows} rows once");
            assert!(grid.width <= side.max(1), "a tile width never exceeds the side target");
            assert!(grid.height <= side.max(1), "a tile height never exceeds the side target");
        }
    }

    #[test]
    fn a_batch_report_keeps_its_percentiles_and_exact_maximum() {
        let mut report = BatchReport::default();
        for ms in 1..=100u64 {
            report.record(Duration::from_millis(ms));
        }
        assert_eq!(report.batches(), 100);
        assert_eq!(report.max(), Duration::from_millis(100));
        assert_eq!(report.max_ms(), 100.0);
        assert!((report.p50_ms() - 50.0).abs() < 1e-9, "p50 {}", report.p50_ms());
        assert!((report.p95_ms() - 95.0).abs() < 1e-9, "p95 {}", report.p95_ms());
        assert!((report.p99_ms() - 99.0).abs() < 1e-9, "p99 {}", report.p99_ms());
        assert!((report.mean_ms() - 50.5).abs() < 1e-9, "mean {}", report.mean_ms());
        assert_eq!(BatchReport::default().p95_ms(), 0.0);
    }

    #[test]
    fn the_sample_loop_is_tiled_with_in_flight_one_and_no_pause() {
        // Y65/Y70: the sample is split into bounded balanced tiles with one submit and a
        // per-submission wait each, no sleep/pause anywhere, cancellation checked after every
        // batch and inside the timed wait, and no readback inside the loop. Y64's continuous
        // full-speed path stays.
        let source = include_str!("mod.rs");
        let trace = &source[source.find("fn trace_batches(").expect("trace_batches exists")..];
        let loop_start = trace.find("for sample in plan.start..request.samples()").expect("the sample loop");
        let loop_end = trace[loop_start..].find("Ok(())").expect("the loop end") + loop_start;
        let loop_body = &trace[loop_start..loop_end];
        for forbidden in [
            "duty_pause",
            "sleep_unless_cancelled",
            "std::thread::sleep",
            "batch_rows_after",
            "read_back(",
            "map_back(",
        ] {
            assert!(!loop_body.contains(forbidden), "the sample loop must not contain `{forbidden}`");
        }
        assert!(loop_body.contains("let side = scheduler.side();"), "one side tiles the sample");
        assert!(loop_body.contains("let grid = tile_grid(width, band.rows, side);"), "the band is balanced tiled");
        assert!(loop_body.contains("queue.submit([encoder.finish()])"), "one tile is one submit");
        assert!(
            loop_body.contains("wait_tile(device, submission, watch.progress)?;"),
            "each batch waits through the cancelling tile wait"
        );
        let wait = &source[source.find("fn wait_tile(").expect("wait_tile exists")..];
        assert!(
            wait.contains(
                "PollType::Wait { submission_index: Some(submission.clone()), timeout: Some(CANCEL_POLL_SLICE) }"
            ),
            "the tile wait polls in slices so a cancel answers inside 50 ms"
        );
        assert!(wait.contains("Err(wgpu::PollError::Timeout)"), "a timeout polls the cancel flag again");
        assert!(wait.contains("progress.outdated()"), "the timed wait checks cancellation");
        assert!(loop_body.contains("scheduler.observe_sample("), "the sample timing feeds the adaptation");
        assert!(loop_body.contains("watch.progress.outdated()"), "cancellation is checked between batches");
        assert!(loop_body.contains("watch.progress.advance()"), "progress advances only after the sample");
        let shader = include_str!("shader.wgsl");
        assert!(shader.contains("let col = camera.tile.x + id.x;"), "the shader reads the tile column");
        assert!(shader.contains("let band_row = camera.tile.y + id.y;"), "the shader reads the tile row");
        assert!(
            shader.contains(
                "let full_row = u32(clamp(\n        floor(camera.window.y + (f32(camera.strip.x + band_row) + 0.5)"
            ),
            "the full-frame seed row includes the band and tile offsets"
        );
    }

    #[test]
    fn the_mailbox_keeps_one_unread_picture_and_counts_the_ones_it_lost() {
        // Bounded, not a queue: this is what keeps a render faster than the screen from growing
        // memory behind it, and the counter is how a test sees it without a wall clock.
        let mailbox = Snapshots::new();
        assert!(mailbox.take().is_none(), "an empty mailbox hands over nothing");
        assert!(!mailbox.pending(), "and holds nothing to skip for");
        for samples in 1..=3 {
            let image = picture(4, 4, 0.1 * samples as f32, 0.1);
            mailbox.publish(Snapshot::of(&image, samples).expect("a picture"));
        }
        assert_eq!(mailbox.published(), 3);
        assert_eq!(mailbox.replaced(), 2, "two pictures were published over one nobody had taken");
        assert!(mailbox.pending(), "an unread picture tells the worker not to publish another");
        let taken = mailbox.take().expect("the last picture is waiting");
        assert_eq!(taken.samples(), 3, "the newest picture replaces the old one");
        assert!(mailbox.take().is_none(), "taking it leaves the slot empty");
        assert!(!mailbox.pending(), "and the worker may publish again");
        assert_eq!(mailbox.replaced(), 2, "a taken picture is not a replaced one");
        assert_eq!(mailbox.published(), 3, "publishing counts them all");
    }

    #[test]
    fn a_stale_generation_or_revision_stops_progress_and_refuses_snapshots() {
        // Y66: the shell's latest-wins worker tags every run; a newer generation or scene revision
        // makes Progress outdated at the next batch boundary and Snapshots refuses stale pictures
        // before they can enter the mailbox.
        let freshness = Freshness::new();
        let generation = freshness.advance(7);
        let progress = Progress::tagged(4, generation, 7, freshness.clone());
        let snapshots = Snapshots::tagged(generation, 7, freshness.clone());
        assert!(!progress.outdated(), "a fresh tag is current");
        let image = picture(4, 4, 0.5, 0.5);
        snapshots.publish(Snapshot::of(&image, 1).expect("a snapshot"));
        assert!(snapshots.take().is_some(), "a current generation publishes normally");

        // A newer request advances the generation for the same scene revision.
        let next = freshness.advance(7);
        assert_ne!(next, generation);
        assert!(progress.stale(), "the old generation is stale");
        assert!(progress.outdated(), "stale stops the run at the next batch boundary");
        snapshots.publish(Snapshot::of(&image, 2).expect("a snapshot"));
        assert!(snapshots.take().is_none(), "a stale snapshot never enters the mailbox");
        assert_eq!(snapshots.rejected(), 1, "the refused snapshot is counted");

        // A scene revision change alone (same generation) is stale too.
        let revision_progress = Progress::tagged(4, next, 7, freshness.clone());
        let revision_snapshots = Snapshots::tagged(next, 7, freshness.clone());
        assert!(!revision_progress.stale());
        freshness.set(next, 8);
        assert!(revision_progress.stale(), "a scene edit marks the tagged run stale");
        revision_snapshots.publish(Snapshot::of(&image, 1).expect("a snapshot"));
        assert!(revision_snapshots.take().is_none(), "the old scene revision is refused");
        assert_eq!(revision_snapshots.rejected(), 1);
    }

    #[test]
    fn a_run_publishes_the_frame_often_and_never_twice_at_one_sample_count() {
        // Sixteen samples publish the first one at once so the picture appears as soon as there is
        // a sample (Y43), then at every second one, and never at the last: the finished image
        // follows it with the same count (Y6).
        let mut checkpoints = Checkpoints::new(16);
        let mut published = Vec::new();
        for done in 1..=16 {
            if checkpoints.due(done, 16) {
                published.push(done);
            }
        }
        assert_eq!(published, vec![1, 2, 4, 6, 8, 10, 12, 14], "a draft publishes its first sample at once");
        // A run shorter than the interval still publishes a handful, from the sample count alone.
        let mut short = Checkpoints::new(4);
        let several: Vec<u32> = (1..=4).filter(|done| short.due(*done, 4)).collect();
        assert!(several.len() >= 3, "{several:?}");
        // One sample has nothing to publish: the finished picture is the whole run.
        let mut single = Checkpoints::new(1);
        assert!(!single.due(1, 1), "the last sample is not a checkpoint");
    }

    #[test]
    fn a_resumed_progress_starts_at_the_kept_count_and_advances_to_the_target() {
        // Y74: the status strip reads the kept count at once, then one sample at a time; a request
        // at or below the kept count is already a full bar.
        let progress = Progress::new(64);
        assert_eq!(progress.done(), 0, "a fresh run starts at zero");
        progress.resume_from(32);
        assert_eq!(progress.done(), 32, "a resumed run starts at the kept sample count");
        assert!((progress.fraction() - 0.5).abs() < 1e-6);
        progress.advance();
        assert_eq!(progress.done(), 33, "the next completed sample lands on the next count");
        let below = Progress::new(16);
        below.resume_from(32);
        assert_eq!(below.done(), 16, "a target at or below the kept count is a completed bar");
        assert!((below.fraction() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn a_pinned_accumulation_is_bounded_by_the_pin_budget() {
        // Y74: keeping one full-render accumulation is capped; a larger run still answers its
        // picture but is not pinned, so the next render starts fresh from sample zero.
        assert!(within_pinned_budget(0));
        assert!(within_pinned_budget(crate::MAX_PINNED_BYTES));
        assert!(!within_pinned_budget(crate::MAX_PINNED_BYTES.saturating_add(1)));
        assert!(!within_pinned_budget(u64::MAX));
    }

    #[test]
    fn a_transport_fingerprint_changes_with_every_input_it_names() {
        // Y74: two renders resume only when every transport input matches; the post-only settings
        // are not fields of the fingerprint at all.
        let base = TransportKey {
            geometry_revision: 1,
            material_revision: 2,
            light_revision: 3,
            camera: Camera::default(),
            lighting: Lighting::default(),
            environment_map: None,
            width: 64,
            height: 48,
            frame_width: 64,
            frame_height: 48,
            window: [0, 0, 64, 48],
            bounces: 24,
            diffuse_bounces: 6,
            glossy_bounces: 8,
            transmission_bounces: 12,
            sample_clamp: 1.0e6,
            indirect_clamp: 10.0,
            spectral: false,
            volume: crate::Volume::default(),
            photon_map: false,
            photon_count: crate::DEFAULT_PHOTON_COUNT,
            photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION,
            reservoir: false,
            reservoir_lights: crate::DEFAULT_RESERVOIR_LIGHTS,
            mix_channels: 0,
            mix_ids: Vec::new(),
            retire: true,
            min_samples: crate::denoise::MIN_SAMPLES,
        };
        assert_eq!(base, base.clone(), "the same inputs are one fingerprint");
        let mutations: Vec<TransportKey> = vec![
            TransportKey { geometry_revision: 4, ..base.clone() },
            TransportKey { material_revision: 3, ..base.clone() },
            TransportKey { light_revision: 4, ..base.clone() },
            TransportKey { camera: Camera::new(DVec3::new(1.0, 2.0, 3.0), 900.0).expect("a camera"), ..base.clone() },
            TransportKey { bounces: 12, ..base.clone() },
            TransportKey { diffuse_bounces: 5, ..base.clone() },
            TransportKey { glossy_bounces: 7, ..base.clone() },
            TransportKey { transmission_bounces: 11, ..base.clone() },
            TransportKey { sample_clamp: 10.0, ..base.clone() },
            TransportKey { indirect_clamp: 5.0, ..base.clone() },
            TransportKey { spectral: true, ..base.clone() },
            TransportKey {
                volume: crate::Volume::new(true, 0.05, [1.0; 3], 1.0, 0.3).expect("a volume"),
                ..base.clone()
            },
            TransportKey { photon_map: true, ..base.clone() },
            TransportKey { photon_count: crate::DEFAULT_PHOTON_COUNT + 1, ..base.clone() },
            TransportKey { photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION + 1, ..base.clone() },
            TransportKey { reservoir: true, ..base.clone() },
            TransportKey { reservoir_lights: 2, ..base.clone() },
            TransportKey { mix_channels: 1, mix_ids: vec![7], ..base.clone() },
            TransportKey { retire: false, ..base.clone() },
            TransportKey { min_samples: crate::denoise::MIN_SAMPLES + 1, ..base.clone() },
        ];
        for (index, mutation) in mutations.iter().enumerate() {
            assert_ne!(&base, mutation, "mutation {index} left the transport fingerprint equal");
        }
        // Framing and the window are part of the fingerprint too.
        assert_ne!(base, TransportKey { width: 128, ..base.clone() });
        assert_ne!(base, TransportKey { height: 32, ..base.clone() });
        assert_ne!(base, TransportKey { frame_width: 128, ..base.clone() });
        assert_ne!(base, TransportKey { frame_height: 32, ..base.clone() });
        assert_ne!(base, TransportKey { window: [8, 0, 64, 48], ..base.clone() });
    }
}
