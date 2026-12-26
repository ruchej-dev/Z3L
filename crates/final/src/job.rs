//! The one entry point of a final render: `render.final`.
//!
//! A document command is not the right shape for this work. Everything in `engine`'s registry writes
//! the document and lands in one undo entry (`AGENTS.md` §4.1), while a render writes a file, takes
//! minutes and must be cancellable — so `render.final` is one function this crate owns, driven by the
//! shell, with a [`Progress`] the window can read and stop. What makes it a command in the sense the
//! product uses is narrower and truer: one id, one typed request, one result and one sentence when it
//! refuses, reachable from the UI, the CLI or the assistant without a second code path.
//!
//! The order of the steps is the contract a person sees: the frame is uploaded (or reused), every
//! sample is traced — whole frames at a time, each checkpoint publishing a display-sized picture into
//! the mailbox a surface reads (Y6) — and the bands are filtered (`crate::denoise`). The finished
//! image is the return value: a run draws a picture, and writing it to a file is the save's own act
//! (`crate::image::save`, Y12). A cancel at any sample therefore leaves every file exactly as it was,
//! and the session is back to idle the moment the refusal arrives.
//!
//! Refuses: a request or an exposure outside its range, a progress counter that belongs to another
//! render, and every refusal the tracer makes. Nothing here panics on a driver that gives up.
//!
//! Changes when: what one render takes as input, or what it hands back, changes.

use std::sync::Arc;
use std::time::Duration;

use geom::DVec3;
use scene::{Camera, SceneFrame};

use crate::gpu::{Progress, Snapshot, Snapshots, Tracer, Watch};
use crate::image::{Aov, Image};
use crate::{FinalError, Request};

/// The caller's stable identity for each light the frame carries (Y27).
///
/// `scene` carries lights positionally and no document ids, and the shell is the one that knows
/// which node each entry came from; it hands that mapping in here as plain numbers, so the kept
/// per-light channels come back keyed by the same numbers and the crate never reads a document.
/// Entries are aligned with the frame's own lighting tables: `points[i]` names `lighting.points[i]`
/// (a proxy or a dead lamp is `None`), `areas[i]` names `lighting.areas[i]`, and `key` names the
/// authored sun that became the key light when there is one. An un-named light still lights the
/// picture and its contribution stays in the world channel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LightIds {
    /// The authored sun that is the frame's key light, if one is named.
    pub key: Option<u64>,
    /// One optional id per additional authored sun beyond the key (`Y99`).
    pub suns: Vec<Option<u64>>,
    /// One optional id per entry of the frame's point-light table.
    pub points: Vec<Option<u64>>,
    /// One optional id per entry of the frame's rectangular-light table.
    pub areas: Vec<Option<u64>>,
}

/// One scene light's factor in a kept light mix (Y27): its channel is scaled per linear channel.
///
/// `[1, 1, 1]` is the light as it was traced and `[0, 0, 0]` switches it off; the factors are
/// linear in the light's emitted radiance, so strength and colour recompose without a trace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixFactor {
    /// The caller's id for the light, as it was passed in [`LightIds`].
    pub id: u64,
    /// The linear RGB scale applied to this light's kept channel.
    pub scale: [f32; 3],
}

/// The stable id of a final render, which a surface, a shortcut and the assistant all name.
///
/// It is not a document command: it writes a file and leaves the document alone, so the engine's
/// registry does not carry it and no undo entry answers for it (`AGENTS.md` §4.1).
pub const RENDER_FINAL_ID: &str = "render.final";

/// Which tracing backend a render asks for (Y92).
///
/// [`Backend::Auto`] is the default and keeps the existing device-probe behaviour: hardware ray
/// query when the adapter and the compiled RT shader allow it, the software BVH otherwise. The
/// explicit backends let a caller compare paths or render on a machine with no GPU at all:
/// [`Backend::Cpu`] is the standalone CPU path tracer that never opens a device, `GpuSoftware`
/// and `GpuRt` select the WGSL software BVH or the hardware ray-query integrator respectively.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    /// Pick the GPU path automatically from the device's capabilities.
    #[default]
    Auto,
    /// The standalone CPU path tracer, with no device or window required.
    Cpu,
    /// The WGSL software BVH on a GPU.
    GpuSoftware,
    /// The hardware ray-query integrator on a GPU.
    GpuRt,
}

impl Backend {
    /// The word a command line or a report prints.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::GpuSoftware => "gpu-software",
            Self::GpuRt => "gpu-rt",
        }
    }

    /// Parses one backend word; `gpu` is accepted as an alias for `auto`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "auto" | "gpu" => Some(Self::Auto),
            "cpu" => Some(Self::Cpu),
            "gpu-software" => Some(Self::GpuSoftware),
            "gpu-rt" => Some(Self::GpuRt),
            _ => None,
        }
    }

    /// Whether this choice renders without a GPU device.
    pub const fn is_cpu(self) -> bool {
        matches!(self, Self::Cpu)
    }

    /// The backend word recorded in the picture metadata, when the choice fixes it.
    pub const fn render_backend(self) -> Option<crate::RenderBackend> {
        match self {
            Self::Auto => None,
            Self::Cpu => Some(crate::RenderBackend::Cpu),
            Self::GpuSoftware => Some(crate::RenderBackend::GpuSoftware),
            Self::GpuRt => Some(crate::RenderBackend::GpuRt),
        }
    }
}

/// What one render was asked for: the image, the exposure and the studio.
///
/// There is no destination here: a run draws a picture and the save writes it, so a person can look
/// at a plate before deciding where it goes (Y12). The environment is the render's, not the
/// document's: a final image is made by a person who chose a studio for it, and the scene's own
/// lights are the workshops'. It stays a setting of this command until a document object claims it
/// (`plan/notes/Y2.md`, ADR 0213). The lens is not here: it is the camera's own and travels with it
/// (Y11, ADR 0249), so a saved scene renders the same picture from every door.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    request: Request,
    exposure: f32,
    environment: f32,
    /// Whether the built-in default key and the studio environment may enter the render.
    global_light: bool,
    denoise: bool,
    denoise_strength: f32,
    neural: bool,
    time_budget: f32,
    bounces: u32,
    diffuse_bounces: u32,
    glossy_bounces: u32,
    transmission_bounces: u32,
    sample_clamp: f32,
    indirect_clamp: f32,
    /// The recorded GPU load value in percent (Y63); kept for metadata/workspace compatibility.
    /// The tracer never pauses and runs at full speed regardless of this value (Y64).
    gpu_load_limit: u32,
    photon_map: bool,
    photon_count: u32,
    photon_resolution: u32,
    /// Whether the run keeps one radiance channel per scene light (Y27); off by default.
    light_mix: bool,
    /// Whether direct light reuses weighted reservoirs across neighbour pixels (Y29); off by default.
    reservoir: bool,
    /// How many fresh light candidates one reservoir vertex draws per sample (Y29).
    reservoir_lights: u32,
    /// The loaded HDRI environment map the shell decoded from the document's path (Y32).
    environment_map: Option<scene::EnvironmentMap>,
    /// Whether the transport samples one wavelength per path and converts through CIE XYZ (Y35).
    spectral: bool,
    /// Whether a converged pixel may retire before the requested sample count (Y39); on by default.
    retire: bool,
    /// How many à-trous filter levels run (Y40); zero leaves the samples unchanged.
    denoise_levels: u32,
    /// The diagnostic channels written beside the finished picture (Y40); empty by default.
    aovs: Vec<Aov>,
    /// The target wall time of one bounded GPU batch (Y70); an explicit final render defaults to
    /// [`crate::FINAL_BATCH_TARGET`], and a preview sets its own interactive/progressive target.
    batch_target: Duration,
    /// The global fog/haze volume (Y72); off by default so every existing picture is unchanged.
    volume: crate::Volume,
    /// Whether this render may continue the tracer's pinned full-render accumulation when only the
    /// sample count or post-only settings changed, and leave its own for the next render (Y74). Off
    /// is the one-shot render of before.
    resume: bool,
    /// The tracing backend this render asks for (Y92); auto keeps the device probe.
    backend: Backend,
}

impl Settings {
    /// A render of `request` at `exposure`.
    ///
    /// The exposure is a photographic stop applied before the filmic curve, so a scene that is lit for
    /// a workshop and a scene that is lit for a catalogue share one curve and differ by a number. A
    /// value that is not finite or not positive is refused here rather than producing a black or a
    /// white image nobody asked for.
    pub fn new(request: Request, exposure: f32) -> Result<Self, FinalError> {
        if !exposure.is_finite() || exposure <= 0.0 {
            return Err(FinalError::Exposure { exposure });
        }
        Ok(Self {
            request,
            exposure,
            environment: 0.0,
            global_light: true,
            denoise: true,
            denoise_strength: 1.0,
            neural: false,
            time_budget: 0.0,
            bounces: crate::DEFAULT_BOUNCES,
            diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
            glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
            transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
            sample_clamp: 0.0,
            indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
            gpu_load_limit: crate::DEFAULT_GPU_LOAD_PERCENT,
            photon_map: false,
            photon_count: crate::DEFAULT_PHOTON_COUNT,
            photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION,
            light_mix: false,
            reservoir: false,
            reservoir_lights: crate::DEFAULT_RESERVOIR_LIGHTS,
            environment_map: None,
            spectral: false,
            retire: true,
            denoise_levels: crate::denoise::LEVELS,
            aovs: Vec::new(),
            batch_target: crate::FINAL_BATCH_TARGET,
            volume: crate::Volume::default(),
            resume: false,
            backend: Backend::Auto,
        })
    }

    /// The same render with the noise left in: the samples' own average and no filter over it.
    ///
    /// The filter is what a picture at the sample counts a workshop waits for needs (`crate::denoise`),
    /// and it is also what softens a surface's own texture: a board's grain is finer than the noise and
    /// a filter that cannot tell them apart smooths both. A print that pays for the samples can ask for
    /// the samples alone, and a caller measuring the filter needs the picture without it.
    pub fn without_denoise(mut self) -> Self {
        self.denoise = false;
        self
    }

    /// Whether the finished image is filtered.
    pub fn denoises(&self) -> bool {
        self.denoise
    }

    /// The same render with the learned pass refining the filtered picture (Y20).
    ///
    /// The learned pass takes the à-trous filter's picture and the guide and variance the tracer
    /// already kept and returns a refined linear picture; the à-trous filter stays as the fallback
    /// when this is off, which is the default. No effect while [`Settings::without_denoise`] holds.
    pub fn with_neural_denoise(mut self) -> Self {
        self.neural = true;
        self
    }

    /// Whether the learned pass refines the filtered picture.
    pub fn neural_denoise(&self) -> bool {
        self.neural
    }

    /// The same render with a time budget in seconds (Y21): zero is no limit.
    ///
    /// A run with a positive budget spends samples until the budget is gone and finishes on the
    /// samples it took, reporting that count; the direct and diffuse indirect light are then
    /// filtered apart (`Watch::budget`). A number that is not finite or outside zero to
    /// [`crate::MAX_TIME_BUDGET_SECONDS`] is refused here by name.
    pub fn with_time_budget(mut self, seconds: f32) -> Result<Self, FinalError> {
        if !seconds.is_finite() || !(0.0..=crate::MAX_TIME_BUDGET_SECONDS).contains(&seconds) {
            return Err(FinalError::TimeBudget { seconds, max: crate::MAX_TIME_BUDGET_SECONDS });
        }
        self.time_budget = seconds;
        Ok(self)
    }

    /// The time budget in seconds; zero is no limit.
    pub fn time_budget(&self) -> f32 {
        self.time_budget
    }

    /// The same render with a maximum number of light bounces per path (Y88).
    ///
    /// One counts only the surface the camera meets; the default is the reference profile's 12
    /// total bounces. A number outside [`crate::MIN_BOUNCES`] to [`crate::MAX_BOUNCES`] is refused
    /// by name.
    pub fn with_bounces(mut self, bounces: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_BOUNCES..=crate::MAX_BOUNCES).contains(&bounces) {
            return Err(FinalError::Bounces { bounces, min: crate::MIN_BOUNCES, max: crate::MAX_BOUNCES });
        }
        self.bounces = bounces;
        Ok(self)
    }

    /// The most light bounces one path takes.
    pub fn bounces(&self) -> u32 {
        self.bounces
    }

    /// The same render with a diffuse bounce limit (Y88).
    ///
    /// A diffuse scatter past this count ends the path; default 6 matches the reference profile.
    pub fn with_diffuse_bounces(mut self, bounces: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_BOUNCES..=crate::MAX_BOUNCES).contains(&bounces) {
            return Err(FinalError::Bounces { bounces, min: crate::MIN_BOUNCES, max: crate::MAX_BOUNCES });
        }
        self.diffuse_bounces = bounces;
        Ok(self)
    }

    /// The most diffuse bounces one path takes.
    pub fn diffuse_bounces(&self) -> u32 {
        self.diffuse_bounces
    }

    /// The same render with a glossy bounce limit (Y88).
    pub fn with_glossy_bounces(mut self, bounces: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_BOUNCES..=crate::MAX_BOUNCES).contains(&bounces) {
            return Err(FinalError::Bounces { bounces, min: crate::MIN_BOUNCES, max: crate::MAX_BOUNCES });
        }
        self.glossy_bounces = bounces;
        Ok(self)
    }

    /// The most glossy bounces one path takes.
    pub fn glossy_bounces(&self) -> u32 {
        self.glossy_bounces
    }

    /// The same render with a transmission bounce limit (Y88).
    pub fn with_transmission_bounces(mut self, bounces: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_BOUNCES..=crate::MAX_BOUNCES).contains(&bounces) {
            return Err(FinalError::Bounces { bounces, min: crate::MIN_BOUNCES, max: crate::MAX_BOUNCES });
        }
        self.transmission_bounces = bounces;
        Ok(self)
    }

    /// The most transmission bounces one path takes.
    pub fn transmission_bounces(&self) -> u32 {
        self.transmission_bounces
    }

    /// The same render with a ceiling on one sample's radiance; zero leaves the tracer's own clamp.
    ///
    /// A lower ceiling tames fireflies from small bright reflections at the cost of darkening a
    /// genuine very bright sample. The number is linear radiance, not a display code; out of the
    /// accepted range, or not a number, is refused by name.
    pub fn with_sample_clamp(mut self, sample_clamp: f32) -> Result<Self, FinalError> {
        if !sample_clamp.is_finite() || !(0.0..=crate::MAX_SAMPLE_CLAMP).contains(&sample_clamp) {
            return Err(FinalError::SampleClamp { value: sample_clamp, max: crate::MAX_SAMPLE_CLAMP });
        }
        self.sample_clamp = sample_clamp;
        Ok(self)
    }

    /// The requested sample clamp; zero means off.
    pub fn sample_clamp(&self) -> f32 {
        self.sample_clamp
    }

    /// The clamp the shader receives: the requested ceiling, or the tracer's own when zero.
    pub fn effective_sample_clamp(&self) -> f32 {
        if self.sample_clamp > 0.0 { self.sample_clamp } else { crate::MAX_SAMPLE_CLAMP }
    }

    /// The same render with a ceiling on one sample's indirect radiance (Y88); zero leaves only the
    /// tracer's total ceiling, [crate::DEFAULT_INDIRECT_CLAMP] is the reference firefly clamp.
    pub fn with_indirect_clamp(mut self, indirect_clamp: f32) -> Result<Self, FinalError> {
        if !indirect_clamp.is_finite() || !(0.0..=crate::MAX_SAMPLE_CLAMP).contains(&indirect_clamp) {
            return Err(FinalError::IndirectClamp { value: indirect_clamp, max: crate::MAX_SAMPLE_CLAMP });
        }
        self.indirect_clamp = indirect_clamp;
        Ok(self)
    }

    /// The requested indirect clamp; zero means off.
    pub fn indirect_clamp(&self) -> f32 {
        self.indirect_clamp
    }

    /// The indirect clamp the shader receives: the requested ceiling, or the tracer's own when zero.
    pub fn effective_indirect_clamp(&self) -> f32 {
        if self.indirect_clamp > 0.0 { self.indirect_clamp } else { crate::MAX_SAMPLE_CLAMP }
    }

    /// The same render with a legacy GPU load value recorded, in percent (Y63/Y64).
    ///
    /// The value is kept for metadata/workspace compatibility (a lower value recorded by an older
    /// build still loads), but it adds no pause: the run is continuous and full speed always. A
    /// value outside [`crate::MIN_GPU_LOAD_PERCENT`] to [`crate::MAX_GPU_LOAD_PERCENT`] is refused
    /// by name.
    pub fn with_gpu_load_limit(mut self, percent: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_GPU_LOAD_PERCENT..=crate::MAX_GPU_LOAD_PERCENT).contains(&percent) {
            return Err(FinalError::GpuLoadLimit {
                percent,
                min: crate::MIN_GPU_LOAD_PERCENT,
                max: crate::MAX_GPU_LOAD_PERCENT,
            });
        }
        self.gpu_load_limit = percent;
        Ok(self)
    }

    /// The recorded GPU load value in percent; the default is 100 (Y64), and no value pauses.
    pub fn gpu_load_limit(&self) -> u32 {
        self.gpu_load_limit
    }

    /// The same render with a target wall time for one bounded GPU batch (Y70).
    pub fn with_batch_target(mut self, target: Duration) -> Self {
        self.batch_target = target;
        self
    }

    /// The same render with the global fog/haze volume (Y72).
    ///
    /// The volume is validated by name and kept as a render setting only; off is the default and
    /// leaves the path tracer of before byte for byte. A spectral render refuses it because the
    /// RGB single-scattering volume has no wavelength channel.
    pub fn with_volume(mut self, volume: crate::Volume) -> Result<Self, FinalError> {
        volume.validate()?;
        self.volume = volume;
        Ok(self)
    }

    /// The global volume this render uses.
    pub fn volume(&self) -> &crate::Volume {
        &self.volume
    }

    /// The same render allowed to continue and keep the tracer's pinned full-render accumulation
    /// (Y74): when only the sample count or a post-only setting changes, the next render of these
    /// transport inputs resumes from the samples already taken instead of starting from sample zero.
    /// Off is the one-shot render of before, and drafts/previews keep it off so they never evict the
    /// full render's kept accumulation.
    pub fn with_resume(mut self, resume: bool) -> Self {
        self.resume = resume;
        self
    }

    /// Whether this render participates in the tracer's pinned accumulation (Y74).
    pub fn resumes(&self) -> bool {
        self.resume
    }

    /// The target wall time of one GPU batch.
    pub fn batch_target(&self) -> Duration {
        self.batch_target
    }

    /// The same render with the photon map switched on or off (Y26).
    ///
    /// Off is the path tracer of before byte for byte; on adds a photon pass before the image
    /// samples and gathers its diffuse estimate at every diffuse surface, so glass caustics and
    /// glossy paths are carried by photons instead of rare path draws. The switch is off by default.
    pub fn with_photon_map(mut self, photon_map: bool) -> Self {
        self.photon_map = photon_map;
        self
    }

    /// Whether the photon map runs for this render.
    pub fn photon_map(&self) -> bool {
        self.photon_map
    }

    /// The same render with a photon count between the cap's two ends.
    ///
    /// The count bounds the photon pass work; a number outside
    /// [`crate::MIN_PHOTON_COUNT`] to [`crate::MAX_PHOTON_COUNT`] is refused by name.
    pub fn with_photon_count(mut self, count: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_PHOTON_COUNT..=crate::MAX_PHOTON_COUNT).contains(&count) {
            return Err(FinalError::PhotonCount { count, min: crate::MIN_PHOTON_COUNT, max: crate::MAX_PHOTON_COUNT });
        }
        self.photon_count = count;
        Ok(self)
    }

    /// How many photons the pass emits.
    pub fn photon_count(&self) -> u32 {
        self.photon_count
    }

    /// The same render with a photon grid resolution between the cap's two ends.
    ///
    /// The resolution is the cells along the frame's longest side, so the grid memory is bounded by
    /// its cube (512 KB at 32); a number outside [`crate::MIN_PHOTON_RESOLUTION`] to
    /// [`crate::MAX_PHOTON_RESOLUTION`] is refused by name.
    pub fn with_photon_resolution(mut self, resolution: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_PHOTON_RESOLUTION..=crate::MAX_PHOTON_RESOLUTION).contains(&resolution) {
            return Err(FinalError::PhotonResolution {
                resolution,
                min: crate::MIN_PHOTON_RESOLUTION,
                max: crate::MAX_PHOTON_RESOLUTION,
            });
        }
        self.photon_resolution = resolution;
        Ok(self)
    }

    /// How many cells the photon grid has along the frame's longest side.
    pub fn photon_resolution(&self) -> u32 {
        self.photon_resolution
    }

    /// The same render keeping one radiance channel per scene light (Y27), off by default.
    ///
    /// On, the run keeps each named scene light's contribution beside the world channel so the
    /// shell can switch, dim or tint a light and re-filter the kept pictures without tracing
    /// again; off is the single accumulator of before, byte for byte. The mix is opt-in per render:
    /// it never touches the document's lights. Photon map, time budget and the learned denoiser
    /// are refused with it by name, because their picture has no per-light channel.
    pub fn with_light_mix(mut self, light_mix: bool) -> Self {
        self.light_mix = light_mix;
        self
    }

    /// Whether this render keeps one channel per scene light.
    pub fn light_mix(&self) -> bool {
        self.light_mix
    }

    /// The same render reusing weighted light-sample reservoirs across neighbour pixels (Y29).
    ///
    /// Off is the path tracer of before byte for byte; on, the primary and the first secondary
    /// vertex draw fresh light samples and merge their neighbours' reservoirs from the previous
    /// sample, with the same source-pdf multiple importance weights the old light draws use. The
    /// switch is off by default and never touches the document.
    pub fn with_reservoir(mut self, reservoir: bool) -> Self {
        self.reservoir = reservoir;
        self
    }

    /// Whether this render reuses direct-light reservoirs.
    pub fn reservoir(&self) -> bool {
        self.reservoir
    }

    /// The same render in spectral transport mode (Y35): one wavelength per path, converted through
    /// CIE 1931 XYZ to linear sRGB, with glass absorption and dispersion evaluated at that
    /// wavelength. Off by default, which keeps the RGB tracer byte for byte.
    pub fn with_spectral(mut self, spectral: bool) -> Self {
        self.spectral = spectral;
        self
    }

    /// Whether this render samples one wavelength per path.
    pub fn spectral(&self) -> bool {
        self.spectral
    }

    /// The same render with early retirement switched on or off (Y39).
    ///
    /// On is the default tracer: a pixel whose error bar falls under the wider retirement bound
    /// stops taking samples before the request is exhausted. Off is the diagnostic switch — every
    /// pixel is traced to the full requested sample count even when it already looks converged, so
    /// an experiment can measure what early retirement cost a picture. It changes no other setting
    /// and never touches the document.
    pub fn with_retire(mut self, retire: bool) -> Self {
        self.retire = retire;
        self
    }

    /// Whether a pixel whose error bar converged may stop before the requested sample count.
    pub fn retires(&self) -> bool {
        self.retire
    }

    /// The same render with `levels` à-trous filter levels (Y40), zero to [`crate::denoise::MAX_LEVELS`].
    ///
    /// Zero returns the samples' own average unchanged and skips the firefly guard as well as the
    /// kernel, so a diagnostic picture at zero levels is the raw estimator exactly. A level count
    /// outside zero to the crate's fixed three is refused by name.
    pub fn with_denoise_levels(mut self, levels: u32) -> Result<Self, FinalError> {
        let max = crate::denoise::MAX_LEVELS;
        if !(0..=max).contains(&levels) {
            return Err(FinalError::DenoiseLevels { levels, min: 0, max });
        }
        self.denoise_levels = levels;
        Ok(self)
    }

    /// How many à-trous filter levels this render runs.
    pub fn denoise_levels(&self) -> u32 {
        self.denoise_levels
    }

    /// The same render with diagnostic linear AOV pictures beside the finished image (Y40).
    ///
    /// A repeated channel is kept once in first-seen order. The pictures are data the caller writes;
    /// they are not a document type and not an interface surface.
    pub fn with_aovs(mut self, aovs: impl IntoIterator<Item = Aov>) -> Self {
        for aov in aovs {
            if !self.aovs.contains(&aov) {
                self.aovs.push(aov);
            }
        }
        self
    }

    /// The same render with one diagnostic linear AOV picture beside the finished image (Y40).
    pub fn with_aov(self, aov: Aov) -> Self {
        self.with_aovs([aov])
    }

    /// The diagnostic channels this render keeps, in first-seen order.
    pub fn aovs(&self) -> &[Aov] {
        &self.aovs
    }

    /// The same render with `lights` fresh light candidates drawn per reservoir vertex per sample.
    ///
    /// A number outside [`crate::MIN_RESERVOIR_LIGHTS`] to [`crate::MAX_RESERVOIR_LIGHTS`] is
    /// refused by name: a hostile count could cost one shadow ray per candidate per vertex.
    pub fn with_reservoir_lights(mut self, lights: u32) -> Result<Self, FinalError> {
        if !(crate::MIN_RESERVOIR_LIGHTS..=crate::MAX_RESERVOIR_LIGHTS).contains(&lights) {
            return Err(FinalError::ReservoirLights {
                count: lights,
                min: crate::MIN_RESERVOIR_LIGHTS,
                max: crate::MAX_RESERVOIR_LIGHTS,
            });
        }
        self.reservoir_lights = lights;
        Ok(self)
    }

    /// How many fresh light candidates one reservoir vertex draws per sample.
    pub fn reservoir_lights(&self) -> u32 {
        self.reservoir_lights
    }

    /// The same render with a share of the filter's picture between zero and one (Y23).
    ///
    /// The blend is `raw + (filtered - raw) * strength`, so zero is the samples as they averaged,
    /// one is the filter's own picture and a midpoint is the share the page asked for. A value that
    /// is not finite or outside zero to one is refused here by name instead of producing a picture
    /// nobody asked for. The number has no effect while [`Settings::without_denoise`] holds.
    pub fn with_denoise_strength(mut self, strength: f32) -> Result<Self, FinalError> {
        if !strength.is_finite() || !(0.0..=1.0).contains(&strength) {
            return Err(FinalError::DenoiseStrength { strength });
        }
        self.denoise_strength = strength;
        Ok(self)
    }

    /// How much of the filter's picture is blended into the samples, in zero to one.
    pub fn denoise_strength(&self) -> f32 {
        self.denoise_strength
    }

    /// A render at one stop, which is what a surface starts with.
    pub fn default_for(request: Request) -> Result<Self, FinalError> {
        Self::new(request, 1.0)
    }

    /// The same render in a studio of `environment` linear radiance, which is what a ray sees where
    /// the frame has no geometry.
    ///
    /// The value is one number for a neutral room, not a colour: a tinted studio is a decision no
    /// catalogue image has needed yet. Zero is no studio at all, so a render that asks for nothing
    /// keeps the black background every frame had before the final render could see one.
    pub fn with_environment(mut self, environment: f32) -> Result<Self, FinalError> {
        if !environment.is_finite() || environment < 0.0 {
            return Err(FinalError::Environment { value: environment });
        }
        self.environment = environment;
        Ok(self)
    }

    /// The radiance of the studio behind the scene, in linear RGB.
    pub fn environment(&self) -> [f32; 3] {
        [self.environment; 3]
    }

    /// The same render with a loaded HDRI environment map (Y32), or without one.
    ///
    /// The map is the shell's decoded picture from the document's environment; it replaces the
    /// uniform studio where a ray escapes. A render without a map is the picture it always was.
    pub fn with_environment_map(mut self, map: Option<scene::EnvironmentMap>) -> Self {
        self.environment_map = map;
        self
    }

    /// The loaded HDRI environment map, when the shell decoded one for this render.
    pub fn environment_map(&self) -> Option<&scene::EnvironmentMap> {
        self.environment_map.as_ref()
    }

    /// The same render with the built-in global light kept or left out.
    ///
    /// The built-in global light is the default key of a frame that has no authored sun and the
    /// studio environment; an authored sun, point light or area light is never touched. Off, a
    /// scene whose lights are all hidden renders black (or only what emitting surfaces give); on,
    /// the frame's own key and the studio fill the room as before. Default is on for the low-level
    /// crate, while the shell starts with it off so a scene's own lamps are the whole lighting.
    pub fn with_global_light(mut self, global_light: bool) -> Self {
        self.global_light = global_light;
        self
    }

    /// Whether the built-in default key and the studio environment are in this render.
    pub fn global_light(&self) -> bool {
        self.global_light
    }

    /// The same render on `backend` (Y92). Auto keeps the device probe's choice.
    pub fn with_backend(mut self, backend: Backend) -> Self {
        self.backend = backend;
        self
    }

    /// The tracing backend this render asks for.
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// The image size and sample count.
    pub fn request(&self) -> Request {
        self.request
    }

    /// The exposure stops applied before the filmic curve.
    pub fn exposure(&self) -> f32 {
        self.exposure
    }
}

/// The wall-clock phases of one render, measured by the tracer (Y82).
///
/// The phases partition the tracer's own work: `build` is the scene upload and BVH build
/// (`prepare_revisions` plus light tables, and the future acceleration-structure build), `trace` is
/// the GPU sample loop, and `denoise` is the read-back, filter and learned pass. The whole command
/// also measures wall and process CPU time around the entry point; a benchmark prints both beside
/// these phases so a change can be attributed to the phase that moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenderTiming {
    build: Duration,
    trace: Duration,
    denoise: Duration,
}

impl RenderTiming {
    /// One render's phases, each measured by the tracer.
    pub const fn new(build: Duration, trace: Duration, denoise: Duration) -> Self {
        Self { build, trace, denoise }
    }

    /// The scene upload and tree build, including the light tables.
    pub const fn build(&self) -> Duration {
        self.build
    }

    /// The GPU sample loop: tracing, photon pass and checkpoints.
    pub const fn trace(&self) -> Duration {
        self.trace
    }

    /// The read-back, à-trous/learned filtering and accumulation assembly.
    pub const fn denoise(&self) -> Duration {
        self.denoise
    }

    /// The sum of the three measured phases.
    pub fn total(&self) -> Duration {
        self.build.saturating_add(self.trace).saturating_add(self.denoise)
    }
}

/// The independent revisions the tracer's caches are keyed by (Y67).
///
/// One value keeps geometry, materials, lights and the camera apart, so an edit that moves one
/// invalidates only its cache: a camera turn touches no GPU buffer, a material edit keeps the BVH,
/// and a light edit replaces only the light tables. A caller that has only one document counter
/// uses [`Revisions::at`], which moves all four together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revisions {
    /// Geometry revision: BVH, nodes and the frame's extents.
    pub geometry: u64,
    /// Material revision: face records, emitters, tables and decor texels.
    pub material: u64,
    /// Light revision: environment map, photometry and portal tables.
    pub light: u64,
    /// Camera revision: never invalidates a GPU scene resource, only carries its own clock.
    pub camera: u64,
}

impl Revisions {
    /// All four revisions at one document counter.
    pub const fn at(revision: u64) -> Self {
        Self { geometry: revision, material: revision, light: revision, camera: revision }
    }
}

/// What a render traces: the frame, the view it is seen from and the revisions its cache is keyed by.
///
/// One value rather than several parameters, so the call site reads as the same sentence a person
/// says — "this frame, from this camera, at these revisions" — and a later input has a home.
pub struct Input<'a> {
    /// The frame the viewport shows, whose triangles, lights and colours are the render's input.
    pub frame: &'a SceneFrame,
    /// The session's camera: a final render is the view a person was looking at.
    pub camera: Camera,
    /// The independent cache revisions for geometry, material, light and camera (Y67).
    pub revisions: Revisions,
    /// The caller's identity for each light of the frame, for a mixed render (Y27).
    pub light_ids: &'a LightIds,
}

/// Renders `input` and hands the finished image back, or refuses and draws nothing.
///
/// The revision keys the tracer's BVH cache, so a second image of an unchanged document costs one
/// traverse per sample and no build. `progress` must belong to this request's sample count, because
/// it is the number the surface shows and the count the cancel is judged against. `snapshots` is the
/// mailbox the run publishes its checkpoints into — a place nobody listens to is a place that
/// publishes and drops — and the finished image is published into it too, so the picture a surface
/// keeps is the picture the caller may save.
/// Refuses settings that cannot share one run, naming the feature that has no channel for the other.
fn check_combinations(settings: &Settings) -> Result<(), FinalError> {
    if settings.reservoir && settings.light_mix {
        return Err(FinalError::ReservoirIncompatible { feature: "a light mix" });
    }
    if settings.spectral {
        let refused = if settings.volume.enabled() {
            Some("a volume")
        } else if settings.photon_map {
            Some("the photon map")
        } else if settings.light_mix {
            Some("a light mix")
        } else if settings.reservoir {
            Some("a direct-light reservoir")
        } else if settings.neural && settings.denoise {
            Some("the learned denoiser")
        } else {
            None
        };
        if let Some(feature) = refused {
            return Err(FinalError::SpectralIncompatible { feature });
        }
    }
    if settings.light_mix {
        let refused = if settings.photon_map {
            Some("the photon map")
        } else if settings.time_budget > 0.0 {
            Some("a time budget")
        } else if settings.neural && settings.denoise {
            Some("the learned denoiser")
        } else {
            None
        };
        if let Some(feature) = refused {
            return Err(FinalError::LightMixIncompatible { feature });
        }
    }
    Ok(())
}

pub fn run(
    tracer: &mut Tracer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    input: Input<'_>,
    settings: &Settings,
    progress: &Progress,
    snapshots: &Snapshots,
) -> Result<Pictures, FinalError> {
    let request = settings.request;
    if progress.total() != request.samples() {
        return Err(FinalError::Progress { total: progress.total(), samples: request.samples() });
    }
    let Input { frame, camera, revisions, light_ids } = input;
    check_combinations(settings)?;
    tracer.prepare_revisions(device, frame, revisions)?;
    // The frame's lights are the scene's; the studio is this render's, so it is written over the
    // frame's own value on the copy the tracer reads and never into the frame a viewport shares.
    let mut lighting = frame.lighting.clone();
    if settings.global_light {
        lighting.environment = settings.environment();
    } else {
        if lighting.key_is_default {
            lighting.key_color = [0.0; 3];
        }
        lighting.environment = [0.0; 3];
    }
    let neural = settings.neural && settings.denoise && settings.denoise_levels > 0;
    let budget = if settings.time_budget > 0.0 { Some(Duration::from_secs_f32(settings.time_budget)) } else { None };
    let accumulation = tracer.render(
        device,
        queue,
        camera,
        &lighting,
        request,
        Watch {
            progress,
            snapshots,
            neural,
            keep_frames: false,
            budget,
            min_samples: crate::denoise::MIN_SAMPLES,
            bounces: settings.bounces,
            diffuse_bounces: settings.diffuse_bounces,
            glossy_bounces: settings.glossy_bounces,
            transmission_bounces: settings.transmission_bounces,
            sample_clamp: settings.effective_sample_clamp(),
            indirect_clamp: settings.effective_indirect_clamp(),
            gpu_load_limit: settings.gpu_load_limit,
            batch_target: settings.batch_target,
            batch_tile: None,
            photon_map: settings.photon_map,
            photon_count: settings.photon_count,
            photon_resolution: settings.photon_resolution,
            environment_map: settings.environment_map(),
            light_mix: settings.light_mix,
            reservoir: settings.reservoir,
            reservoir_lights: settings.reservoir_lights,
            spectral: settings.spectral,
            retire: settings.retire,
            // The filter's levels are the filter's work: with the filter off the samples are the
            // picture (`Pictures::finished` returns raw), so skip its host passes entirely (Y43).
            denoise_levels: if settings.denoise { settings.denoise_levels } else { 0 },
            aovs: settings.aovs(),
            light_ids,
            volume: settings.volume,
            resume: settings.resumes(),
        },
    )?;
    if progress.outdated() {
        return Err(FinalError::Cancelled { samples: progress.done(), total: progress.total() });
    }
    // Both linear pictures of the one accumulation travel back: the shell keeps them so ticking
    // Denoise or moving its strength re-blends the kept picture without tracing a sample again (Y23).
    let taken = accumulation.samples_taken();
    let mix = accumulation.mix().cloned();
    let aovs = accumulation.aovs().to_vec();
    let raw = accumulation.raw_image()?;
    let filtered = accumulation.into_image()?;
    let kept_mix = mix.map(|mix| KeptMix {
        ids: mix.ids,
        channels: mix.channels,
        guides: mix.guides,
        variances: mix.variances,
        counts: mix.counts,
        total_raw: raw.clone(),
        total_filtered: filtered.clone(),
    });
    let pictures = Pictures { raw, filtered, samples_taken: taken, mix: kept_mix.map(Arc::new), crop: None, aovs };
    let image = pictures.finished(settings)?;
    // The finished picture is published as the run's last checkpoint: a surface that keeps the
    // newest snapshot keeps the image the caller is handed, not a picture beside it (Y6).
    snapshots.publish(Snapshot::of(&image, taken)?);
    Ok(pictures)
}

/// Renders `input` on the standalone CPU path tracer (Y92), with no `wgpu::Device`.
///
/// This is the same entry point as [`run`] for a caller that selected [`Backend::Cpu`]: the
/// settings, progress counter, snapshots and refusal vocabulary are shared, so a CPU render
/// publishes checkpoints, honours cancel and a time budget and returns the same [`Pictures`] pair.
pub fn run_cpu(
    input: Input<'_>,
    settings: &Settings,
    progress: &Progress,
    snapshots: &Snapshots,
) -> Result<Pictures, FinalError> {
    let request = settings.request;
    if progress.total() != request.samples() {
        return Err(FinalError::Progress { total: progress.total(), samples: request.samples() });
    }
    let Input { frame, camera, revisions, light_ids } = input;
    check_combinations(settings)?;
    let mut lighting = frame.lighting.clone();
    if settings.global_light {
        lighting.environment = settings.environment();
    } else {
        if lighting.key_is_default {
            lighting.key_color = [0.0; 3];
        }
        lighting.environment = [0.0; 3];
    }
    let accumulation =
        crate::cpu::render(frame, camera, revisions, &lighting, light_ids, request, settings, progress, snapshots)?;
    if progress.outdated() {
        return Err(FinalError::Cancelled { samples: progress.done(), total: progress.total() });
    }
    let taken = accumulation.samples_taken();
    let mix = accumulation.mix().cloned();
    let aovs = accumulation.aovs().to_vec();
    let raw = accumulation.raw_image()?;
    let filtered = accumulation.into_image()?;
    let kept_mix = mix.map(|mix| KeptMix {
        ids: mix.ids,
        channels: mix.channels,
        guides: mix.guides,
        variances: mix.variances,
        counts: mix.counts,
        total_raw: raw.clone(),
        total_filtered: filtered.clone(),
    });
    let pictures = Pictures { raw, filtered, samples_taken: taken, mix: kept_mix.map(Arc::new), crop: None, aovs };
    let image = pictures.finished(settings)?;
    snapshots.publish(Snapshot::of(&image, taken)?);
    Ok(pictures)
}

/// The two linear pictures one finished render yields: the samples as they averaged, and the
/// filter's picture of them (Y23), beside the kept per-light channels when the run had a light mix
/// (Y27).
///
/// Both are kept by size together, so a caller cannot blend two pictures that do not belong to one
/// render, and both are full resolution: a save writes the blend the page shows now and the shell
/// keeps the pair across a Denoise tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Pictures {
    raw: Image,
    filtered: Image,
    samples_taken: u32,
    mix: Option<Arc<KeptMix>>,
    /// The sub-rectangle of the traced window these pictures output, when a crop or region was
    /// rendered (Y28); every recombination crops its result to the same rectangle.
    crop: Option<[u32; 4]>,
    /// The diagnostic linear AOV pictures kept beside this render (Y40).
    aovs: Vec<(Aov, Image)>,
}

/// The per-light linear pictures of one mixed run, kept so the shell can recombine and re-filter
/// them without tracing (Y27).
#[derive(Clone, Debug, PartialEq)]
struct KeptMix {
    /// The caller's light ids, one per channel after the world.
    ids: Vec<u64>,
    /// Channel zero is the world, `ids[i]` owns channel `i + 1`.
    channels: Vec<Image>,
    /// What the primary ray met at each pixel.
    guides: Vec<crate::denoise::Guide>,
    /// The run's own per-pixel variance of the all-on picture.
    variances: Vec<[f32; 3]>,
    /// How many samples each pixel took.
    counts: Vec<u32>,
    /// The all-on raw picture the kept variance belongs to.
    total_raw: Image,
    /// The all-on filtered picture, returned exactly when every factor is the identity.
    total_filtered: Image,
}

impl Pictures {
    /// One render's pair of pictures and the samples it actually took, refused when their sizes differ.
    pub fn new(raw: Image, filtered: Image, samples_taken: u32) -> Result<Self, FinalError> {
        if (raw.width(), raw.height()) != (filtered.width(), filtered.height()) {
            return Err(FinalError::MismatchedPictures {
                width: raw.width(),
                height: raw.height(),
                other_width: filtered.width(),
                other_height: filtered.height(),
            });
        }
        Ok(Self { raw, filtered, samples_taken, mix: None, crop: None, aovs: Vec::new() })
    }

    /// The same pictures cut to the rectangle `(x, y, width, height)` of the traced window (Y28).
    ///
    /// A crop or region render traces a padded window so the filter sees full-frame neighbours,
    /// then hands back only the requested rectangle; the crop is remembered so a later light-mix
    /// recombination crops its result to the same rectangle. A rectangle outside the picture or
    /// with a zero side is refused by name.
    pub fn cropped(&self, x: u32, y: u32, width: u32, height: u32) -> Result<Self, FinalError> {
        let (image_width, image_height) = (self.raw.width(), self.raw.height());
        let fits = width > 0
            && height > 0
            && x.checked_add(width).is_some_and(|right| right <= image_width)
            && y.checked_add(height).is_some_and(|bottom| bottom <= image_height);
        if !fits {
            return Err(FinalError::CropOutsideImage { x, y, width, height, image_width, image_height });
        }
        let mut aovs = Vec::with_capacity(self.aovs.len());
        for (aov, image) in &self.aovs {
            aovs.push((*aov, image.crop(x, y, width, height)?));
        }
        Ok(Self {
            raw: self.raw.crop(x, y, width, height)?,
            filtered: self.filtered.crop(x, y, width, height)?,
            samples_taken: self.samples_taken,
            mix: self.mix.clone(),
            crop: Some([x, y, width, height]),
            aovs,
        })
    }

    /// Whether this render kept one channel per scene light.
    pub fn has_mix(&self) -> bool {
        self.mix.is_some()
    }

    /// The ids of the scene lights the kept mix has a channel for, in channel order.
    pub fn mix_ids(&self) -> &[u64] {
        self.mix.as_ref().map(|mix| mix.ids.as_slice()).unwrap_or(&[])
    }

    /// The same pictures with the light mix `factors` applied: world plus each kept light scaled
    /// per linear channel, then re-filtered with the run's own guide without tracing a sample.
    ///
    /// A factor for a light the mix does not hold has no channel and is ignored; a light with no
    /// factor keeps `[1, 1, 1]`. All factors `[1, 1, 1]` return these exact pictures, so the all-on
    /// mixed render stays byte-identical to the render without the mix. The re-filter's variance
    /// is the kept all-on variance scaled by the recombined mean's share of the all-on mean per
    /// channel: the mean is exact and the variance only guides the filter's blend, which the tests
    /// measure against a render done with the light off.
    pub fn with_mix(&self, factors: &[MixFactor]) -> Result<Self, FinalError> {
        let Some(kept) = self.mix.as_ref() else {
            return Err(FinalError::LightMixMissing);
        };
        let mix = kept.as_ref();
        for factor in factors {
            for value in factor.scale {
                if !value.is_finite() || value < 0.0 {
                    return Err(FinalError::MixScale { value });
                }
            }
        }
        let mut scales = vec![[1.0f32; 3]; mix.channels.len().max(1)];
        for factor in factors {
            if let Some(index) = mix.ids.iter().position(|id| *id == factor.id)
                && let Some(slot) = scales.get_mut(index + 1)
            {
                *slot = factor.scale;
            }
        }
        let crop = |image: Image| -> Result<Image, FinalError> {
            match self.crop {
                Some([x, y, width, height]) => image.crop(x, y, width, height),
                None => Ok(image),
            }
        };
        if scales.iter().all(|scale| *scale == [1.0, 1.0, 1.0]) {
            return Ok(Self {
                raw: crop(mix.total_raw.clone())?,
                filtered: crop(mix.total_filtered.clone())?,
                samples_taken: self.samples_taken,
                mix: Some(Arc::clone(kept)),
                crop: self.crop,
                aovs: self.aovs.clone(),
            });
        }
        let width = self.raw.width();
        let height = self.raw.height();
        let count = usize::try_from(u64::from(width) * u64::from(height))
            .map_err(|_| FinalError::ImageSize { width, height })?;
        let mut radiance = vec![[0.0f32; 3]; count];
        for (index, pixel) in radiance.iter_mut().enumerate() {
            let mut sum = [0.0f32; 3];
            for (channel, image) in mix.channels.iter().enumerate() {
                let Some(value) = image.linear().get(index).copied() else { continue };
                let scale = scales.get(channel).copied().unwrap_or([1.0; 3]);
                sum[0] += value[0] * scale[0];
                sum[1] += value[1] * scale[1];
                sum[2] += value[2] * scale[2];
            }
            *pixel = sum;
        }
        let mut samples = Vec::with_capacity(count);
        for (index, mean) in radiance.iter().enumerate() {
            let all_on = mix.total_raw.linear().get(index).copied().unwrap_or([0.0; 3]);
            let kept = mix.variances.get(index).copied().unwrap_or([0.0; 3]);
            let variance = std::array::from_fn(|channel| {
                let ratio = if all_on[channel] > 0.0 { mean[channel] / all_on[channel] } else { 0.0 };
                let value = kept[channel] * ratio * ratio;
                if value.is_finite() { value.max(0.0) } else { 0.0 }
            });
            samples.push(crate::denoise::Sample {
                mean: *mean,
                variance,
                count: mix.counts.get(index).copied().unwrap_or(0),
            });
        }
        let frame = crate::denoise::Frame::new(width, height, samples, mix.guides.clone())?;
        let filtered = frame.denoise();
        let raw = Image::from_linear(width, height, &radiance)?;
        let filtered = Image::from_linear(width, height, &filtered)?;
        Ok(Self {
            raw: crop(raw)?,
            filtered: crop(filtered)?,
            samples_taken: self.samples_taken,
            mix: Some(Arc::clone(kept)),
            crop: self.crop,
            aovs: self.aovs.clone(),
        })
    }

    /// The diagnostic linear AOV pictures of this render, in first-seen channel order (Y40).
    pub fn aovs(&self) -> &[(Aov, Image)] {
        &self.aovs
    }

    /// One diagnostic linear AOV picture, or `None` when this render did not keep that channel.
    pub fn aov(&self, aov: Aov) -> Option<&Image> {
        self.aovs.iter().find(|(kept, _)| *kept == aov).map(|(_, image)| image)
    }

    /// How many samples the run took: the request's count, or fewer when the time budget ended it.
    pub fn samples_taken(&self) -> u32 {
        self.samples_taken
    }

    /// The samples as they averaged, before any filter touched them.
    pub fn raw(&self) -> &Image {
        &self.raw
    }

    /// The filter's picture of those samples.
    pub fn filtered(&self) -> &Image {
        &self.filtered
    }

    /// The blend of the pair at `strength` in zero to one: zero is the raw samples, one the filter.
    pub fn blend(&self, strength: f32) -> Result<Image, FinalError> {
        crate::image::blend(&self.raw, &self.filtered, strength)
    }

    /// The picture `settings` ask for: the raw samples when the filter is off, else the blend at the
    /// settings' strength.
    pub fn finished(&self, settings: &Settings) -> Result<Image, FinalError> {
        if settings.denoise { self.blend(settings.denoise_strength) } else { Ok(self.raw.clone()) }
    }
}

/// The camera a final render starts from, so a caller does not have to remember the default distance.
///
/// A surface hands over the session camera; this exists for the CLI and for the tests, and it is the
/// same [`Camera::new`] the viewport uses, which is what keeps the image the view the viewport shows.
pub fn camera_looking_at(target: DVec3, distance: f64) -> Result<Camera, FinalError> {
    Camera::new(target, distance).map_err(|error| FinalError::Device { reason: error.to_string() })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn an_exposure_is_a_finite_positive_number_of_stops() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let settings = Settings::new(request, 2.0).expect("two stops is a setting");
        assert_eq!(settings.exposure(), 2.0);
        assert_eq!(settings.request(), request);
        for hostile in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let error = Settings::new(request, hostile).expect_err("a broken exposure is refused");
            assert!(matches!(error, FinalError::Exposure { .. }), "{hostile} was accepted");
        }
        // One stop is what a surface starts with, and no studio at all.
        let defaults = Settings::default_for(request).expect("one stop");
        assert_eq!(defaults.exposure(), 1.0);
        assert_eq!(defaults.environment(), [0.0; 3], "a render that names no studio is black");
        assert!(defaults.global_light(), "the low-level default keeps the frame's own key");
        let bare = Settings::default_for(request).expect("one stop").with_global_light(false);
        assert!(!bare.global_light(), "the shell turns the built-in global light off");
        assert_eq!(bare.exposure(), defaults.exposure(), "the switch touches no other setting");
    }

    #[test]
    fn bounces_and_clamps_are_validated_and_default_to_the_reference_profile() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert_eq!(defaults.bounces(), 12, "Y88: the reference 12 total bounces");
        assert_eq!(defaults.diffuse_bounces(), 6, "Y88: 6 diffuse bounces");
        assert_eq!(defaults.glossy_bounces(), 8, "Y88: 8 glossy bounces");
        assert_eq!(defaults.transmission_bounces(), 12, "Y88: 12 transmission bounces");
        assert_eq!(defaults.sample_clamp(), 0.0, "the total sample clamp starts off");
        assert_eq!(defaults.effective_sample_clamp(), crate::MAX_SAMPLE_CLAMP);
        assert_eq!(defaults.indirect_clamp(), 10.0, "Y88: the reference indirect clamp");
        assert_eq!(defaults.effective_indirect_clamp(), 10.0);
        let shallow = defaults.clone().with_bounces(crate::MIN_BOUNCES).expect("one bounce");
        assert_eq!(shallow.bounces(), crate::MIN_BOUNCES);
        let six = defaults.clone().with_diffuse_bounces(6).expect("six diffuse");
        assert_eq!(six.diffuse_bounces(), 6);
        let eight = defaults.clone().with_glossy_bounces(8).expect("eight glossy");
        assert_eq!(eight.glossy_bounces(), 8);
        let twelve = defaults.clone().with_transmission_bounces(12).expect("twelve transmission");
        assert_eq!(twelve.transmission_bounces(), 12);
        for hostile in [0, crate::MAX_BOUNCES + 1] {
            for error in [
                defaults.clone().with_bounces(hostile).expect_err("total out of range"),
                defaults.clone().with_diffuse_bounces(hostile).expect_err("diffuse out of range"),
                defaults.clone().with_glossy_bounces(hostile).expect_err("glossy out of range"),
                defaults.clone().with_transmission_bounces(hostile).expect_err("transmission out of range"),
            ] {
                assert!(matches!(error, FinalError::Bounces { .. }), "{hostile} was accepted");
                assert!(error.to_string().contains("bounce"), "the sentence names the field: {error}");
            }
        }
        let clamped = defaults.clone().with_sample_clamp(12.5).expect("a ceiling");
        assert_eq!(clamped.sample_clamp(), 12.5);
        assert_eq!(clamped.effective_sample_clamp(), 12.5);
        assert_eq!(clamped.bounces(), defaults.bounces(), "the clamp touches no bounce count");
        for hostile in [-1.0, crate::MAX_SAMPLE_CLAMP + 1.0, f32::NAN, f32::INFINITY] {
            let error = defaults.clone().with_sample_clamp(hostile).expect_err("a hostile clamp");
            assert!(matches!(error, FinalError::SampleClamp { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("clamp"), "the sentence names the field: {error}");
        }
        let indirect = defaults.clone().with_indirect_clamp(12.5).expect("an indirect ceiling");
        assert_eq!(indirect.indirect_clamp(), 12.5);
        assert_eq!(indirect.effective_indirect_clamp(), 12.5);
        let none = defaults.clone().with_indirect_clamp(0.0).expect("off");
        assert_eq!(none.effective_indirect_clamp(), crate::MAX_SAMPLE_CLAMP);
        for hostile in [-1.0, crate::MAX_SAMPLE_CLAMP + 1.0, f32::NAN, f32::INFINITY] {
            let error = defaults.clone().with_indirect_clamp(hostile).expect_err("a hostile indirect clamp");
            assert!(matches!(error, FinalError::IndirectClamp { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("indirect clamp"), "the sentence names the field: {error}");
        }
    }

    #[test]
    fn a_studio_is_one_finite_radiance_and_a_hostile_one_is_refused() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let lit = Settings::default_for(request).expect("a setting").with_environment(1.0).expect("a white studio");
        assert_eq!(lit.environment(), [1.0; 3], "a neutral studio, not a colour");
        assert_eq!(lit.exposure(), 1.0, "the studio does not touch the exposure");
        for hostile in [-1.0, f32::NAN, f32::INFINITY] {
            let error = Settings::default_for(request)
                .expect("a setting")
                .with_environment(hostile)
                .expect_err("a broken studio is refused");
            assert!(matches!(error, FinalError::Environment { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("studio"), "the sentence names the field: {error}");
        }
    }

    #[test]
    fn a_denoise_strength_is_a_validated_share_between_zero_and_one() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert!(defaults.denoises(), "the filter starts on");
        assert_eq!(defaults.denoise_strength(), 1.0, "and asks for the whole filtered picture");
        for good in [0.0, 0.5, 1.0] {
            let settings = defaults.clone().with_denoise_strength(good).expect("a share");
            assert_eq!(settings.denoise_strength(), good);
        }
        for hostile in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            let error = defaults.clone().with_denoise_strength(hostile).expect_err("a hostile strength is refused");
            assert!(matches!(error, FinalError::DenoiseStrength { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("denoise"), "the sentence names the field: {error}");
        }
        let raw = Image::from_linear(1, 1, &[[0.2, 0.2, 0.2]]).expect("a raw picture");
        let filtered = Image::from_linear(1, 1, &[[0.6, 0.6, 0.6]]).expect("a filtered picture");
        let pictures = Pictures::new(raw.clone(), filtered.clone(), 4).expect("one size");
        let off = Settings::default_for(request)
            .expect("a setting")
            .with_denoise_strength(0.5)
            .expect("a share")
            .without_denoise();
        assert_eq!(
            pictures.finished(&off).expect("the raw picture"),
            raw,
            "off is the samples whatever the strength says"
        );
        let half = Settings::default_for(request).expect("a setting").with_denoise_strength(0.5).expect("a share");
        let blended = pictures.finished(&half).expect("half").radiance_at(0, 0).expect("a pixel");
        assert!(blended.iter().all(|channel| (channel - 0.4).abs() < 1.0e-6), "{blended:?}");
        let whole = Settings::default_for(request).expect("a setting");
        assert_eq!(pictures.finished(&whole).expect("the filtered picture"), filtered, "the default is the filter");
    }

    #[test]
    fn early_retirement_is_on_by_default_and_its_switch_turns_it_off() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert!(defaults.retires(), "a pixel may retire early by default (Y39)");
        let full = defaults.clone().with_retire(false);
        assert!(!full.retires(), "the switch traces every pixel to the requested count");
        assert_eq!(full.exposure(), defaults.exposure(), "and touches no other setting");
        assert!(full.with_retire(true).retires(), "and switches back on");
    }

    #[test]
    fn the_learned_pass_is_an_option_that_starts_off() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert!(!defaults.neural_denoise(), "a render starts on the wavelet filter alone (Y20)");
        assert!(defaults.clone().with_neural_denoise().neural_denoise(), "the option turns the learned pass on");
        assert!(!defaults.without_denoise().neural_denoise(), "the filter off is the samples alone");
    }

    #[test]
    fn a_time_budget_is_zero_or_a_bounded_number_of_seconds() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert_eq!(defaults.time_budget(), 0.0, "a render starts with no time limit");
        let timed = defaults.clone().with_time_budget(12.5).expect("a budget");
        assert_eq!(timed.time_budget(), 12.5);
        assert_eq!(
            defaults.clone().with_time_budget(crate::MAX_TIME_BUDGET_SECONDS).expect("the cap").time_budget(),
            crate::MAX_TIME_BUDGET_SECONDS
        );
        for hostile in [-1.0, f32::NAN, f32::INFINITY, crate::MAX_TIME_BUDGET_SECONDS + 1.0] {
            let error = defaults.clone().with_time_budget(hostile).expect_err("a hostile budget is refused");
            assert!(matches!(error, FinalError::TimeBudget { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("budget"), "the sentence names the field: {error}");
        }
    }

    #[test]
    fn a_photon_map_is_off_by_default_and_its_count_and_resolution_are_bounded() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert!(!defaults.photon_map(), "the photon map starts off");
        assert_eq!(defaults.photon_count(), crate::DEFAULT_PHOTON_COUNT);
        assert_eq!(defaults.photon_resolution(), crate::DEFAULT_PHOTON_RESOLUTION);
        let lit = defaults.clone().with_photon_map(true);
        assert!(lit.photon_map(), "the switch turns it on");
        assert_eq!(lit.exposure(), defaults.exposure(), "and touches no other setting");
        for (count, expected) in
            [(crate::MIN_PHOTON_COUNT, crate::MIN_PHOTON_COUNT), (crate::MAX_PHOTON_COUNT, crate::MAX_PHOTON_COUNT)]
        {
            assert_eq!(lit.clone().with_photon_count(count).expect("an in-range count").photon_count(), expected);
        }
        for hostile in [crate::MIN_PHOTON_COUNT - 1, crate::MAX_PHOTON_COUNT + 1] {
            let error = lit.clone().with_photon_count(hostile).expect_err("a count out of range is refused");
            assert!(matches!(error, FinalError::PhotonCount { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("photon"), "the sentence names the field: {error}");
        }
        for good in [crate::MIN_PHOTON_RESOLUTION, crate::MAX_PHOTON_RESOLUTION] {
            let resolution = lit.clone().with_photon_resolution(good).expect("an in-range resolution");
            assert_eq!(resolution.photon_resolution(), good);
        }
        for hostile in [0, crate::MIN_PHOTON_RESOLUTION - 1, crate::MAX_PHOTON_RESOLUTION + 1, u32::MAX] {
            let error = lit.clone().with_photon_resolution(hostile).expect_err("a resolution out of range is refused");
            assert!(matches!(error, FinalError::PhotonResolution { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("grid"), "the sentence names the field: {error}");
        }
    }

    #[test]
    fn a_reservoir_is_off_by_default_and_its_light_count_is_bounded() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert!(!defaults.reservoir(), "the reservoir starts off");
        assert_eq!(defaults.reservoir_lights(), crate::DEFAULT_RESERVOIR_LIGHTS);
        let on = defaults.clone().with_reservoir(true);
        assert!(on.reservoir(), "the switch turns it on");
        assert_eq!(on.exposure(), defaults.exposure(), "and touches no other setting");
        for good in [crate::MIN_RESERVOIR_LIGHTS, crate::MAX_RESERVOIR_LIGHTS] {
            assert_eq!(on.clone().with_reservoir_lights(good).expect("an in-range count").reservoir_lights(), good);
        }
        for hostile in [0, crate::MIN_RESERVOIR_LIGHTS - 1, crate::MAX_RESERVOIR_LIGHTS + 1, u32::MAX] {
            let error = on.clone().with_reservoir_lights(hostile).expect_err("a count out of range is refused");
            assert!(matches!(error, FinalError::ReservoirLights { .. }), "{hostile} was accepted");
            assert!(error.to_string().contains("light"), "the sentence names the field: {error}");
        }
        let memory = FinalError::ReservoirMemory { bytes: 2_000_000_000, max: crate::MAX_RESERVOIR_BYTES };
        assert!(memory.to_string().contains("reservoir"), "the memory refusal names the reservoir: {memory}");
    }

    #[test]
    fn a_progress_counter_from_another_request_is_refused_before_a_sample_is_traced() {
        // The refusal is checked first, so this test needs no device: the mismatch is a sentence
        // about the two counts, not a render that shows the wrong percentage.
        let refusal = |total| FinalError::Progress { total, samples: 8 };
        assert!(refusal(4).to_string().contains('4'), "the sentence names the counter");
        assert!(refusal(4).to_string().contains('8'), "and the request");
        assert!(!refusal(4).is_cancelled());
    }

    #[test]
    fn a_gpu_load_limit_is_bounded_and_defaults_to_100_percent() {
        // Y64: the legacy field still validates 10..=100 for workspace/metadata compatibility and
        // defaults to 100% (full speed); no value slows the run.
        let request = Request::new(64, 48, 4).expect("a request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert_eq!(defaults.gpu_load_limit(), crate::DEFAULT_GPU_LOAD_PERCENT);
        assert_eq!(defaults.gpu_load_limit(), 100);
        let full = defaults.clone().with_gpu_load_limit(100).expect("100% is full speed");
        assert_eq!(full.gpu_load_limit(), 100);
        let low = defaults.clone().with_gpu_load_limit(crate::MIN_GPU_LOAD_PERCENT).expect("the floor");
        assert_eq!(low.gpu_load_limit(), 10);
        for hostile in [0, 9, 101, u32::MAX] {
            let error = defaults.clone().with_gpu_load_limit(hostile).expect_err("a hostile limit is refused");
            assert!(matches!(error, FinalError::GpuLoadLimit { percent, min: 10, max: 100 } if percent == hostile));
        }
    }

    #[test]
    fn a_final_render_defaults_to_the_final_batch_target_and_accepts_a_mode_override() {
        // Y70: an explicit final render uses the larger final target to restore full throughput,
        // while the preview paths override it with the interactive or progressive target.
        let request = Request::new(64, 48, 4).expect("a request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert_eq!(defaults.batch_target(), crate::FINAL_BATCH_TARGET);
        assert_eq!(defaults.batch_target(), Duration::from_millis(256));
        let interactive = defaults.clone().with_batch_target(crate::INTERACTIVE_BATCH_TARGET);
        assert_eq!(interactive.batch_target(), Duration::from_millis(8));
        let progressive = defaults.clone().with_batch_target(crate::PROGRESSIVE_BATCH_TARGET);
        assert_eq!(progressive.batch_target(), Duration::from_millis(16));
        assert!(progressive.batch_target() <= Duration::from_millis(16), "Balanced p95 budget is 16 ms");
    }

    #[test]
    fn a_volume_is_off_by_default_validated_by_name_and_refused_with_spectral() {
        let request = Request::new(32, 32, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("defaults");
        assert!(!defaults.volume().enabled(), "the volume starts off");
        assert_eq!(defaults.volume(), &crate::Volume::default());
        let volume = crate::Volume::new(true, 0.2, [0.8, 0.9, 1.0], 1.5, 0.3).expect("a legal volume");
        let on = defaults.clone().with_volume(volume).expect("the volume is accepted");
        assert!(on.volume().enabled());
        let bad = crate::Volume::new(false, -1.0, [1.0; 3], 1.0, 0.0).expect_err("negative density is refused");
        assert!(matches!(bad, FinalError::Volume { field: "density", .. }), "{bad}");
        assert!(bad.to_string().contains("density"), "the sentence names the field: {bad}");
        let spectral = defaults.clone().with_spectral(true);
        let both = spectral.clone().with_volume(volume).expect("the pair is built for the refusal");
        let error = check_combinations(&both).expect_err("a spectral path has no RGB volume");
        assert!(matches!(error, FinalError::SpectralIncompatible { .. }), "{error}");
        assert!(error.to_string().contains("volume"), "{error}");
        assert!(check_combinations(&on).is_ok(), "volume alone is legal");
    }

    #[test]
    fn spectral_mode_is_off_by_default_and_refused_beside_switches_it_cannot_carry() {
        let request = Request::new(32, 32, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("defaults");
        assert!(!defaults.spectral(), "the RGB tracer is the default");
        let spectral = defaults.clone().with_spectral(true);
        assert!(spectral.spectral());
        check_combinations(&spectral).expect("spectral alone is legal");

        let photons = defaults.clone().with_spectral(true).with_photon_map(true);
        let error = check_combinations(&photons).expect_err("the photon map has no wavelength");
        assert!(matches!(error, FinalError::SpectralIncompatible { .. }), "{error}");
        assert!(error.to_string().contains("spectral") && error.to_string().contains("photon"), "{error}");

        let mix = defaults.clone().with_spectral(true).with_light_mix(true);
        let error = check_combinations(&mix).expect_err("the light mix has no wavelength");
        assert!(error.to_string().contains("light mix"), "{error}");

        let reservoir = defaults.clone().with_spectral(true).with_reservoir(true);
        let error = check_combinations(&reservoir).expect_err("the reservoir has no wavelength");
        assert!(error.to_string().contains("reservoir"), "{error}");

        let neural = defaults.clone().with_spectral(true).with_neural_denoise();
        let error = check_combinations(&neural).expect_err("the learned denoiser has no wavelength");
        assert!(error.to_string().contains("learned denoiser"), "{error}");

        let timed = spectral.clone().with_time_budget(2.0).expect("a budget");
        check_combinations(&timed).expect("a budget still carries a spectral path");
    }
    #[test]
    fn denoise_levels_are_bounded_and_aovs_keep_their_first_order_without_duplicates() {
        let request = Request::new(64, 64, 1).expect("a small request");
        let defaults = Settings::default_for(request).expect("a setting");
        assert_eq!(defaults.denoise_levels(), crate::denoise::LEVELS);
        assert_eq!(defaults.denoise_levels(), 2, "two levels is the measured default (Y41)");
        assert!(defaults.aovs().is_empty(), "no diagnostic picture is kept by default");
        for levels in 0..=crate::denoise::MAX_LEVELS {
            let settings = defaults.clone().with_denoise_levels(levels).expect("an in-range level count");
            assert_eq!(settings.denoise_levels(), levels);
            assert_eq!(settings.request(), request, "the level count touches no other setting");
        }
        for hostile in [crate::denoise::MAX_LEVELS + 1, u32::MAX] {
            let error = defaults.clone().with_denoise_levels(hostile).expect_err("a level count past three is refused");
            assert!(matches!(error, FinalError::DenoiseLevels { levels, max: 3, .. } if levels == hostile), "{error}");
            assert!(error.to_string().contains("denoise levels"), "{error}");
        }
        let settings = defaults
            .clone()
            .with_aovs([crate::Aov::Direct, crate::Aov::Raw, crate::Aov::Direct])
            .with_aov(crate::Aov::Visibility);
        assert_eq!(settings.aovs(), &[crate::Aov::Direct, crate::Aov::Raw, crate::Aov::Visibility]);
    }
}
