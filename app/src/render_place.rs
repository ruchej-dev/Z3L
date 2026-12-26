//! The render place's shell half: the worker that traces the image, the pictures it publishes, and
//! what the page shows meanwhile.
//!
//! The page (`ui::render_page`) owns the numbers and the drawing; this module owns the run, the
//! picture and the save. A final render takes minutes, so one persistent worker thread per place
//! serves every Interactive, Progressive and Final request (Y66) and never touches the frame path:
//! the page polls the run's own counter between frames, the Cancel button sets the run's own flag,
//! and the finished value is taken at the frame boundary like a directory or a file-manager answer
//! (`docs/domain/nomenclature.md` §13, ADR 0182). Nothing here touches a
//! document: the frame is a clone of the one the viewport draws, and the file the place writes is one
//! PNG, written when the person asks for it and not when the run ends (Y12, ADR 0210).
//!
//! The picture is the place's surface (Y6, ADR 0250): the tracer publishes snapshots into a mailbox
//! of one, this module tones the newest into a texture egui draws and hands the page its
//! [`Picture`], and the last one stays there after the run, after a cancel and across documents. A
//! snapshot is linear radiance, so the exposure the page edits re-tones the picture it already has
//! instead of asking for another run — the curve is the one the file is written with.
//!
//! A run hands the full-resolution image back and the place keeps it, beside the display-sized
//! snapshot: saving therefore writes the picture that was drawn, at the exposure showing now, and
//! never traces a second time (Y12).
//!
//! The place is not a modal: it keeps its numbers, its picture and its image while the person goes
//! back to the tree and opens it again, because a render is a place in the work, not a question about
//! the document in front.
//!
//! Refuses: a run started while another is in flight (the page disables the button, and a second
//! start is ignored here as well), a machine with no adapter — that sentence lands in the page's own
//! status row instead of a process that dies — and a save with no finished picture or a file that
//! cannot be written, which is a sentence on the page and leaves the image held.
//!
//! Changes when: what a run needs from the shell, what the page shows while it runs, or where a save
//! lands, changes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui_wgpu;
use eframe::wgpu;
use r#final::{
    Curve, Freshness, Image, Input, Look as Grade, Progress, RenderMetadata, Settings as RenderSettings, Snapshot,
    Snapshots, Tracer,
};

use ui::render_page::{
    Bounds, CameraChoice, FrameRect, FrameStamp, LookCurve, PerformanceMode, Picture, PictureFrame, PictureMode,
    PictureView, RenderInputs, Run, Saved, SceneTrace, Settings, Stage,
};

/// What a worker hands back: its result and, when it still holds one, the tracer to reuse.
type RunOutcome = (Result<r#final::Pictures, String>, Option<Tracer>);

/// What kind of work a persistent render worker is doing (Y66).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkKind {
    /// The cheap 320–480 px / 1-sample picture that follows a moving camera (Y68).
    Interactive,
    /// The 480–960 px accumulating picture after 600–1000 ms of stillness (Y66, Y68).
    Progressive,
    /// The explicit full-quality Render action.
    Final,
}

/// How the render place's live preview currently stands (Y66).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewMode {
    /// The full Render place before its explicit first render.
    Idle,
    /// Opening or moving: saved preview or cheap Interactive Preview.
    Interactive,
    /// Stillness lasted past the progressive delay: Progressive Preview.
    Progressive,
    /// An explicit Final Render was asked for.
    Final,
}

/// One job's completion slot, filled by the persistent worker or a test stand-in.
#[derive(Debug, Default)]
struct JobSlot {
    outcome: Mutex<Option<RunOutcome>>,
    ready: Condvar,
    finished: AtomicBool,
}

impl JobSlot {
    fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn complete(&self, outcome: RunOutcome) {
        let mut slot = lock_mutex(&self.outcome);
        if slot.is_none() {
            *slot = Some(outcome);
        }
        drop(slot);
        self.finished.store(true, Ordering::SeqCst);
        self.ready.notify_all();
    }

    fn is_finished(&self) -> bool {
        self.finished.load(Ordering::SeqCst)
    }

    fn join(&self) -> Result<RunOutcome, ()> {
        let mut slot = lock_mutex(&self.outcome);
        while slot.is_none() && !self.is_finished() {
            slot = match self.ready.wait(slot) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
        slot.take().ok_or(())
    }
}

fn lock_mutex<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// One run's shell handle: the counter the page reads, the mailbox of pictures and the slot that
/// receives its answer from the persistent worker (Y66).
#[derive(Debug)]
struct Job {
    progress: Arc<Progress>,
    /// The mailbox this run publishes its checkpoints into, of one.
    snapshots: Arc<Snapshots>,
    /// The persistent worker's or test stand-in's answer slot.
    thread: Arc<JobSlot>,
    /// The work this job asked the worker for (Y66).
    kind: WorkKind,
    /// The size the run was asked for, which the page keeps editing while it runs.
    width: u32,
    /// The height the run was asked for.
    height: u32,
    /// The samples it owes.
    total: u32,
    /// When it started, which is what the status row's clock counts from.
    started: Instant,
    /// The crop inside the traced window, when the run renders a crop or region (Y28).
    inner: Option<[u32; 4]>,
    /// Which rectangle of the render frame this run's output covers (Y44).
    frame: PictureFrame,
    /// The record this run's saved picture carries; samples and size are filled when it finishes (Y47).
    metadata: RenderMetadata,
    /// The pre-render inputs this run was started with, kept so a later change marks it stale (Y59).
    inputs: RenderInputs,
}

/// One queued request before the worker starts it (Y66).
struct Tagged<T> {
    generation: u64,
    revision: u64,
    kind: WorkKind,
    progress: Arc<Progress>,
    payload: T,
}

/// What `LatestWins::enqueue` did with a request.
enum Enqueued<T> {
    Accepted { replaced: Option<Tagged<T>> },
    Refused(Tagged<T>),
}

/// The latest-wins queue of one persistent worker: one pending request (the newest), one running
/// request, and no accumulation of stale work (Y66).
struct LatestWins<T> {
    pending: Option<Tagged<T>>,
    current: Option<(u64, WorkKind, Arc<Progress>)>,
    stopped: bool,
}

impl<T> Default for LatestWins<T> {
    fn default() -> Self {
        Self { pending: None, current: None, stopped: false }
    }
}

impl<T> LatestWins<T> {
    /// Submits `new`: a newer generation replaces the pending request and cancels the running one;
    /// an automatic progressive preview is refused while an explicit final render is current or
    /// pending, so a steady camera never starves Final Render and Final Render never starves motion.
    fn enqueue(&mut self, new: Tagged<T>) -> Enqueued<T> {
        if self.stopped {
            return Enqueued::Refused(new);
        }
        let final_busy = matches!(&self.current, Some((_, WorkKind::Final, _)))
            || matches!(&self.pending, Some(pending) if pending.kind == WorkKind::Final);
        if new.kind == WorkKind::Progressive && final_busy {
            return Enqueued::Refused(new);
        }
        let mut replaced = None;
        if let Some(pending) = self.pending.take() {
            if pending.generation > new.generation {
                self.pending = Some(pending);
                return Enqueued::Refused(new);
            }
            pending.progress.cancel();
            replaced = Some(pending);
        }
        if let Some((generation, _, progress)) = &self.current
            && *generation < new.generation
        {
            progress.cancel();
        }
        self.pending = Some(new);
        Enqueued::Accepted { replaced }
    }

    /// Takes the newest pending request when nothing is running, marking it current.
    fn take_next(&mut self) -> Option<Tagged<T>> {
        if self.current.is_some() {
            return None;
        }
        let request = self.pending.take()?;
        self.current = Some((request.generation, request.kind, Arc::clone(&request.progress)));
        Some(request)
    }

    /// Marks the running generation finished, if it still is the running one.
    fn finish(&mut self, generation: u64) {
        if matches!(&self.current, Some((current, _, _)) if *current == generation) {
            self.current = None;
        }
    }

    /// Stops the worker, returning the pending request and cancelling the running one.
    fn stop(&mut self) -> Option<Tagged<T>> {
        self.stopped = true;
        if let Some((_, _, progress)) = &self.current {
            progress.cancel();
        }
        let pending = self.pending.take();
        if let Some(pending) = &pending {
            pending.progress.cancel();
        }
        pending
    }

    fn stopped(&self) -> bool {
        self.stopped
    }
}

/// The worker thread's one request: the frozen scene, settings and worker-owned mailboxes (Y66).
struct WorkRequest {
    frame: Arc<scene::SceneFrame>,
    camera: scene::Camera,
    revisions: r#final::Revisions,
    light_ids: r#final::LightIds,
    settings: RenderSettings,
    snapshots: Arc<Snapshots>,
    slot: Arc<JobSlot>,
    ctx: egui::Context,
}

/// One preview request's inputs, grouped so the preview start stays one readable value (Y66).
struct PreviewStart<'a> {
    kind: WorkKind,
    ctx: &'a egui::Context,
    render_state: Option<&'a egui_wgpu::RenderState>,
    frame: Arc<scene::SceneFrame>,
    camera: scene::Camera,
    revision: u64,
}

/// The deterministic device facts of the window device for the render record (Y87).
fn device_metadata(render_state: &egui_wgpu::RenderState) -> r#final::DeviceMetadata {
    let supported = r#final::ray_query_supported(render_state.adapter.features());
    let enabled = r#final::ray_query_supported(render_state.device.features());
    r#final::DeviceMetadata {
        backend: if enabled { r#final::RenderBackend::GpuRt } else { r#final::RenderBackend::GpuSoftware },
        adapter: r#final::AdapterMetadata::from_info(&render_state.adapter.get_info()),
        ray_query_supported: supported,
        ray_query_enabled: enabled,
    }
}

/// State shared between the render place and its one persistent worker thread (Y66).
struct WorkerShared {
    queue: Mutex<LatestWins<WorkRequest>>,
    wake: Condvar,
    freshness: Freshness,
    tracer_ready: AtomicBool,
    tracer_builds: AtomicU64,
    /// The compiled tracer's tracing backend: 0 software BVH, 1 hardware ray query (Y87).
    backend: AtomicU8,
}

impl WorkerShared {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            queue: Mutex::new(LatestWins::default()),
            wake: Condvar::new(),
            freshness: Freshness::new(),
            tracer_ready: AtomicBool::new(false),
            tracer_builds: AtomicU64::new(0),
            backend: AtomicU8::new(0),
        })
    }

    fn set_backend(&self, backend: r#final::TraceBackend) {
        let code = match backend {
            r#final::TraceBackend::Software => 0,
            r#final::TraceBackend::RayQuery => 1,
        };
        self.backend.store(code, Ordering::SeqCst);
    }

    fn backend(&self) -> r#final::RenderBackend {
        match self.backend.load(Ordering::SeqCst) {
            1 => r#final::RenderBackend::GpuRt,
            _ => r#final::RenderBackend::GpuSoftware,
        }
    }

    fn begin(&self, kind: WorkKind, revision: u64) -> Option<(u64, Freshness)> {
        let queue = lock_mutex(&self.queue);
        let final_busy = matches!(&queue.current, Some((_, WorkKind::Final, _)))
            || matches!(&queue.pending, Some(pending) if pending.kind == WorkKind::Final);
        if kind == WorkKind::Progressive && final_busy {
            return None;
        }
        let generation = self.freshness.advance(revision);
        Some((generation, self.freshness.clone()))
    }

    fn final_busy(&self) -> bool {
        let queue = lock_mutex(&self.queue);
        matches!(&queue.current, Some((_, WorkKind::Final, _)))
            || matches!(&queue.pending, Some(pending) if pending.kind == WorkKind::Final)
    }

    fn submit(&self, tagged: Tagged<WorkRequest>) {
        let mut queue = lock_mutex(&self.queue);
        match queue.enqueue(tagged) {
            Enqueued::Accepted { replaced } => {
                drop(queue);
                if let Some(old) = replaced {
                    old.payload.slot.complete((Err("superseded by a newer render".to_owned()), None));
                }
            }
            Enqueued::Refused(refused) => {
                drop(queue);
                refused.progress.cancel();
                refused.payload.slot.complete((Err("the request was superseded before it started".to_owned()), None));
            }
        }
        self.wake.notify_all();
    }

    fn finish(&self, generation: u64) {
        let mut queue = lock_mutex(&self.queue);
        queue.finish(generation);
    }
}

/// The one persistent render worker of a place: it owns the tracer and outlives every request
/// (Y66), so movement and settles never recreate the thread.
struct RenderWorker {
    shared: Arc<WorkerShared>,
    thread: Option<JoinHandle<()>>,
}

impl RenderWorker {
    fn stop(&mut self) {
        let pending = {
            let mut queue = lock_mutex(&self.shared.queue);
            queue.stop()
        };
        if let Some(pending) = pending {
            pending.progress.cancel();
            pending.payload.slot.complete((Err("the render worker stopped".to_owned()), None));
        }
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Spawns the one persistent worker thread that owns `warm` or builds one `Tracer` lazily (Y66).
fn spawn_worker(
    device: wgpu::Device,
    queue: wgpu::Queue,
    shared: Arc<WorkerShared>,
    warm: Option<Tracer>,
    warming: Option<JoinHandle<Option<Tracer>>>,
    cache: Option<crate::pipeline_cache::PipelineCacheStore>,
) -> std::io::Result<JoinHandle<()>> {
    std::thread::Builder::new().name("z3l-final-worker".to_owned()).spawn(move || {
        let mut tracer = warm;
        let mut warming = warming;
        if let Some(created) = &tracer {
            shared.set_backend(created.trace_backend());
        }
        loop {
            let request = {
                let mut inner = lock_mutex(&shared.queue);
                loop {
                    if let Some(request) = inner.take_next() {
                        break Some(request);
                    }
                    if inner.stopped() {
                        break None;
                    }
                    inner = match shared.wake.wait(inner) {
                        Ok(guard) => guard,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                }
            };
            let Some(request) = request else { break };
            if !shared.freshness.current(request.generation, request.revision) || request.progress.cancelled() {
                request.progress.cancel();
                shared.finish(request.generation);
                request.payload.slot.complete((Err("superseded by a newer render".to_owned()), None));
                request.payload.ctx.request_repaint();
                continue;
            }
            if tracer.is_none()
                && let Some(thread) = warming.take()
                && let Ok(Some(warmed)) = thread.join()
            {
                tracer = Some(warmed);
            }
            if tracer.is_none() {
                let built = match &cache {
                    Some(store) => store.tracer(&device),
                    None => Tracer::new(&device),
                };
                match built {
                    Ok(created) => {
                        if let Some(store) = &cache
                            && let Err(error) = store.save(&created)
                        {
                            log::warn!(target: "z3l::render", "pipeline cache was not saved: {error}");
                        }
                        tracer = Some(created);
                    }
                    Err(error) => {
                        shared.finish(request.generation);
                        request.payload.slot.complete((Err(error.to_string()), None));
                        request.payload.ctx.request_repaint();
                        continue;
                    }
                }
            }
            if let Some(created) = &tracer {
                shared.tracer_ready.store(true, Ordering::SeqCst);
                shared.tracer_builds.store(created.build_count() as u64, Ordering::SeqCst);
                shared.set_backend(created.trace_backend());
            }
            let result = match tracer.as_mut() {
                Some(created) => r#final::run(
                    created,
                    &device,
                    &queue,
                    Input {
                        frame: request.payload.frame.as_ref(),
                        camera: request.payload.camera,
                        revisions: request.payload.revisions,
                        light_ids: &request.payload.light_ids,
                    },
                    &request.payload.settings,
                    &request.progress,
                    &request.payload.snapshots,
                )
                .map_err(|error| error.to_string()),
                None => Err("no tracer was created".to_owned()),
            };
            if let Some(created) = &tracer {
                shared.tracer_builds.store(created.build_count() as u64, Ordering::SeqCst);
                if let Some(store) = &cache
                    && let Err(error) = store.save(created)
                {
                    log::warn!(target: "z3l::render", "pipeline cache was not saved: {error}");
                }
            }
            shared.finish(request.generation);
            let current =
                shared.freshness.current(request.generation, request.revision) && !request.progress.cancelled();
            let outcome = if current { (result, None) } else { (Err("superseded by a newer render".to_owned()), None) };
            request.payload.slot.complete(outcome);
            request.payload.ctx.request_repaint();
        }
    })
}

/// The picture the place shows: the last snapshot's radiance and the texture it is toned into.
///
/// The radiance is kept, not the bytes: the exposure is the page's and the curve is the file's, so a
/// person who drags the exposure sees the last picture again instead of waiting for another run.
struct Shown {
    image: Image,
    texture: wgpu::Texture,
    id: egui::TextureId,
    /// The texture's size in pixels, which is the picture's own and the aspect it keeps.
    size: [u32; 2],
    /// The exposure the texture was last toned with.
    exposure: f32,
    /// The Denoise look the picture was last blended with (Y23).
    noise: NoiseLook,
    /// The grade the texture was last toned with (Y22).
    grade: Grade,
    /// Where these pixels sit inside the render frame (Y44).
    frame: PictureFrame,
}

/// How the kept pair is blended into the shown picture (Y23): whether Denoise is ticked, and how
/// much of the filter's picture it asks for, in zero to one.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NoiseLook {
    denoise: bool,
    strength: f32,
}

impl NoiseLook {
    /// The share of the filter's picture to mix in: zero while Denoise is off.
    fn blend(self) -> f32 {
        if self.denoise { self.strength } else { 0.0 }
    }
}

/// The two linear pictures of one finished run: full resolution for a save, and the display size
/// the place shows, so a Denoise tick or a strength change re-blends the kept pair without tracing
/// a sample again (Y23).
struct Kept {
    pictures: r#final::Pictures,
    display_raw: Image,
    display_filtered: Image,
    /// Whether this run traced the filtered pair (Denoise was on); a raw render has no denoised
    /// pixels to re-blend until Render runs again with Denoise on (Y60).
    filtered_available: bool,
    /// Where the picture's pixels sit inside the render frame (Y44).
    frame: PictureFrame,
    /// The run's render record, updated with the saved exposure, look and denoise blend (Y47).
    metadata: RenderMetadata,
}

/// One scene light's kept-mix state (Y27): whether it contributes, its strength as a multiplier
/// of the light as traced, its chosen linear colour and the light's own colour it is differenced
/// from to make the per-channel scale.
#[derive(Clone, Debug, PartialEq)]
struct MixLightState {
    id: u64,
    on: bool,
    strength: f32,
    colour: [f32; 3],
    base: [f32; 3],
}

/// The kept light mix of the last mixed render (Y27): the shell state the Scene lights card edits
/// without touching the document or the session's light visibility.
#[derive(Clone, Debug, PartialEq)]
struct MixState {
    lights: Vec<MixLightState>,
}

impl MixState {
    /// The mix a finished mixed render starts with: every named light on, at its own colour and
    /// strength, so the all-on picture stays the picture the run returned.
    fn new(ids: &[u64], bases: &[(u64, [f32; 3])]) -> Self {
        let lights = ids
            .iter()
            .map(|id| {
                let base = bases.iter().find(|(known, _)| known == id).map_or([1.0; 3], |(_, colour)| *colour);
                let finite = |value: f32| if value.is_finite() { value.clamp(0.0, 1.0) } else { 1.0 };
                let base = base.map(finite);
                MixLightState { id: *id, on: true, strength: 1.0, colour: base, base }
            })
            .collect();
        Self { lights }
    }

    /// The factors a recombination takes: identity while every light is untouched, so the all-on
    /// mixed render stays the exact picture the run returned.
    fn factors(&self) -> Vec<r#final::MixFactor> {
        self.lights
            .iter()
            .map(|light| {
                let mut scale = [0.0f32; 3];
                if light.on {
                    for ((slot, chosen), base) in scale.iter_mut().zip(light.colour.iter()).zip(light.base.iter()) {
                        let ratio = if (chosen - base).abs() <= f32::EPSILON {
                            1.0
                        } else if *base > 0.001 {
                            chosen / base
                        } else {
                            // A channel the lamp did not emit has no traced contribution to scale;
                            // a fresh trace is needed to add it.
                            0.0
                        };
                        *slot = light.strength * ratio;
                    }
                }
                r#final::MixFactor { id: light.id, scale }
            })
            .collect()
    }
}

/// One edit of a light's row in the kept mix (Y27), carried from the page action to the place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MixEdit {
    /// Switch one light on or off in the kept picture.
    Switch {
        /// The light node's id.
        id: model::Id,
        /// Whether it contributes.
        on: bool,
    },
    /// Set one light's strength in percent of the light as traced.
    Strength {
        /// The light node's id.
        id: model::Id,
        /// The strength in percent, clamped to the card's range.
        percent: f32,
    },
    /// Set one light's colour in linear RGB.
    Colour {
        /// The light node's id.
        id: model::Id,
        /// The chosen linear colour.
        colour: [f32; 3],
    },
}

/// The adaptive long sides of the two preview kinds, in pixels (Y68).
///
/// Interactive stays inside 320–480 px and Progressive inside 480–960 px; Final never reads this
/// state and keeps the page's full requested resolution and samples. Each completed preview
/// adjusts its own kind against the mode's preview budget, so a slow scene settles smaller and a
/// fast scene grows back without touching the final picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreviewScale {
    /// The interactive preview's long side in pixels.
    interactive: u32,
    /// The progressive preview's long side in pixels.
    progressive: u32,
}

impl PreviewScale {
    /// The starting sides for a performance mode.
    const fn for_mode(mode: PerformanceMode) -> Self {
        match mode {
            PerformanceMode::Interactive => {
                Self { interactive: INTERACTIVE_MIN_LONG_SIDE, progressive: PROGRESSIVE_MIN_LONG_SIDE }
            }
            PerformanceMode::Balanced => Self { interactive: DRAFT_LONG_SIDE, progressive: PROGRESSIVE_LONG_SIDE },
            PerformanceMode::Maximum => {
                Self { interactive: INTERACTIVE_MAX_LONG_SIDE, progressive: PROGRESSIVE_MAX_LONG_SIDE }
            }
        }
    }

    /// The current long side for `kind`; Final keeps no preview side.
    const fn long_side(self, kind: WorkKind) -> u32 {
        match kind {
            WorkKind::Interactive => self.interactive,
            WorkKind::Progressive => self.progressive,
            WorkKind::Final => DRAFT_LONG_SIDE,
        }
    }

    /// Resets both sides to the mode's starting point when the workspace mode changes.
    fn reset(&mut self, mode: PerformanceMode) {
        *self = Self::for_mode(mode);
    }

    /// Adapts the completed preview's long side within its kind's bounds from measured elapsed time.
    fn observe(&mut self, kind: WorkKind, elapsed: Duration, samples: u32, mode: PerformanceMode) {
        let budget = preview_budget(mode);
        match kind {
            WorkKind::Interactive => {
                self.interactive = adapt_preview_side(
                    self.interactive,
                    elapsed,
                    samples,
                    budget,
                    INTERACTIVE_MIN_LONG_SIDE,
                    INTERACTIVE_MAX_LONG_SIDE,
                );
            }
            WorkKind::Progressive => {
                self.progressive = adapt_preview_side(
                    self.progressive,
                    elapsed,
                    samples,
                    budget,
                    PROGRESSIVE_MIN_LONG_SIDE,
                    PROGRESSIVE_MAX_LONG_SIDE,
                );
            }
            WorkKind::Final => {}
        }
    }
}

/// Which render place a shell action acts on: the full Render place, or one viewport leaf's live
/// render pane (U219).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RenderSlot {
    /// The tab's full Render place opened from the Render menu.
    Place,
    /// One viewport leaf's live render pane.
    Pane(crate::view_layout::PaneKey),
}

/// The preview limits a fast camera-view overlay asks for (Y69).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OverlayLimits {
    /// The largest long side the overlay preview may take, in physical pixels of the frame.
    pub long_side: u32,
    /// The chosen sample count the progressive preview accumulates toward.
    pub samples: u32,
    /// The chosen time budget in seconds, when one is set; the preview still caps at Y68's own budget.
    pub budget_seconds: Option<f32>,
}

/// The render place: its numbers, its run, its picture and the image it keeps for a save.
pub(crate) struct RenderPlace {
    /// The size, the samples, the exposure and the studio, as the person left them.
    settings: Settings,
    /// Where the last finished run got to.
    finished: Stage,
    /// The full render in flight, if there is one.
    job: Option<Job>,
    /// The short draft preview of a camera being moved, if one is in flight (U167).
    draft: Option<Job>,
    /// The last finished picture, which outlives the run that made it.
    shown: Option<Shown>,
    /// The latest draft preview, kept apart from [`Self::shown`] so the finished plate stays
    /// untouched underneath and returns the moment the camera is reset or the draft is cancelled.
    preview: Option<Shown>,
    /// Whether the picture on the page is the draft preview rather than the finished picture.
    preview_active: bool,
    /// Both pictures of the last finished run at full resolution, which a save blends and writes
    /// (Y12, Y23).
    kept: Option<Kept>,
    /// Where the last save of that image landed, or why it could not (Y12).
    saved: Option<Saved>,
    /// The render's own camera, when a gesture in the place detached it from the scene's own.
    ///
    /// It is view state of this place and never document data: the scene's camera stays what the
    /// document says, and a reset returns to it (U163).
    free_camera: Option<scene::Camera>,
    /// The document projection the free camera last copied, so a later document projection change
    /// reaches it without overwriting the wheel zoom the person added on top of it (Y58).
    synced_projection: Option<scene::Projection>,
    /// The scene camera the render is from, when the person chose one in the place; `None` follows
    /// the document's active camera and falls back to the viewport's own view (U167).
    camera_choice: Option<CameraChoice>,
    /// The chosen authored camera's film frame, when the render is from one: its aspect shapes the
    /// render request so the picture covers the camera's passepartout instead of the window (Y61).
    camera_frame: Option<model::CameraSize>,
    /// The chosen authored camera's physical look profile, when it carries one (U241).
    camera_look: Option<model::CameraLook>,
    /// Whether a picture gesture inspects the frozen image or moves the render's own camera (U167).
    mode: PictureMode,
    /// The picture viewer's zoom and pan, view state of this place (U167).
    view: PictureView,
    /// When the settled camera asks for a full redraw, if it does: a drag asks at once and the
    /// wheel waits a moment so a run of notches is one render instead of one per notch.
    pending: Option<Instant>,
    /// When the next camera draft asks to start, if it does: one draft at a time, and a move
    /// during a running draft leaves a new one due as soon as it answers (U167).
    draft_due: Option<Instant>,
    /// Whether the camera moved again while a draft was in flight.
    draft_pending: bool,
    /// A warmed tracer waiting for the persistent worker's first run (Y43).
    tracer: Option<Tracer>,
    /// A tracer being compiled on a background thread for the first run (Y43).
    warming: Option<JoinHandle<Option<Tracer>>>,
    /// The place's one persistent render worker, created on first use and reused across every
    /// draft, progressive preview and final render (Y66).
    worker: Option<RenderWorker>,
    /// The scene path and environment the loaded map was decoded from, so camera moves do not
    /// re-read an HDRI from disk every draft (Y43).
    environment_key: Option<(Option<PathBuf>, model::Environment)>,
    /// The HDRI environment map loaded from the document's path for the next run (Y32).
    environment_map: Option<scene::EnvironmentMap>,
    /// The kept light mix of the last mixed render and its per-light overrides (Y27).
    mix: Option<MixState>,
    /// The scene light node ids aligned with the frame lighting, for the next mixed run (Y27).
    light_ids: r#final::LightIds,
    /// The traced-window plan the shell computed for the next run, or the reason it refused (Y28).
    pending_plan: Option<Result<crate::render_plan::WindowPlan, String>>,
    /// The camera and frame identity the shell computed for the next run (Y59).
    pending_trace: Option<SceneTrace>,
    /// The independent cache revisions the shell computed for the next ask (Y67).
    pending_revisions: Option<r#final::Revisions>,
    /// Each scene light's own linear colour by node id, for turning a chosen colour into a scale (Y27).
    light_bases: Vec<(u64, [f32; 3])>,
    /// Whether a full run has ever been started here, so a live pane starts its first picture once
    /// when the leaf becomes a render pane (U219).
    started: bool,
    /// Whether this live pane's compact view switcher has its layout menu open (U233).
    view_menu_open: bool,
    /// Whether this place is a live render pane rather than the full Render place (Y64): a pane
    /// previews with cheap drafts on camera moves and starts a full run only when asked, so moving
    /// the camera never restarts a heavy full-render on every settle.
    live_pane: bool,
    /// The preview state machine: Interactive on movement, Progressive after stillness, Final for
    /// the explicit full run (Y66).
    preview_mode: PreviewMode,
    /// The adaptive long side of each preview kind (Y68); Final never reads it.
    preview_scale: PreviewScale,
    /// When the camera last moved or settled, so 600–1000 ms of stillness can promote the preview
    /// to Progressive Preview (Y66).
    still_since: Option<Instant>,
    /// The fast camera-view overlay's preview limits (Y69); `None` for the Render place and live panes.
    overlay_limits: Option<OverlayLimits>,
}

impl Drop for RenderPlace {
    fn drop(&mut self) {
        // The persistent worker owns the tracer and the device handles: stop it first, then a
        // background warm-up still compiling, so no detached thread outlives the window (Y43, Y66).
        if let Some(mut worker) = self.worker.take() {
            worker.stop();
        }
        if let Some(thread) = self.warming.take() {
            let _ = thread.join();
        }
    }
}

impl RenderPlace {
    /// A place that has never rendered, with the draft preset and no image.
    pub(crate) fn new() -> Self {
        Self {
            settings: Settings::draft(),
            finished: Stage::Idle,
            job: None,
            draft: None,
            shown: None,
            preview: None,
            preview_active: false,
            kept: None,
            saved: None,
            free_camera: None,
            synced_projection: None,
            camera_choice: None,
            camera_frame: None,
            camera_look: None,
            mode: PictureMode::View,
            view: PictureView::default(),
            pending: None,
            draft_due: None,
            draft_pending: false,
            tracer: None,
            warming: None,
            worker: None,
            environment_key: None,
            environment_map: None,
            mix: None,
            light_ids: r#final::LightIds::default(),
            pending_plan: None,
            pending_trace: None,
            pending_revisions: None,
            light_bases: Vec::new(),
            started: false,
            view_menu_open: false,
            live_pane: false,
            preview_mode: PreviewMode::Idle,
            preview_scale: PreviewScale::for_mode(PerformanceMode::Balanced),
            still_since: None,
            overlay_limits: None,
        }
    }

    /// A live render pane's place: Camera mode, cheap drafts on its own, full render only when the
    /// person presses Render (Y64).
    pub(crate) fn live_pane() -> Self {
        let mut place = Self::new();
        place.mode = PictureMode::Camera;
        place.live_pane = true;
        place.preview_mode = PreviewMode::Interactive;
        place.still_since = Some(Instant::now());
        place
    }

    /// The fast camera-view overlay's own place (Y69): a live-pane preview worker with its own
    /// pictures, never touching the Render place's kept picture, save or light mix.
    pub(crate) fn overlay() -> Self {
        let mut place = Self::live_pane();
        place.started = false;
        place.still_since = None;
        place
    }

    /// The current Render settings, read-only, for the overlay to copy before its own run (Y69).
    pub(crate) fn settings_snapshot(&self) -> Settings {
        self.settings.clone()
    }

    /// The current Render settings by reference, for the overlay's per-frame out-of-date check.
    pub(crate) fn settings_ref(&self) -> &Settings {
        &self.settings
    }

    /// The current Render settings for the shell's workspace sync (Y94).
    pub(crate) fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    /// Installs the copied Render settings and preview limits before an overlay run (Y69).
    pub(crate) fn prepare_overlay(&mut self, settings: Settings, limits: OverlayLimits) {
        self.mode = PictureMode::Camera;
        self.live_pane = true;
        self.overlay_limits = Some(limits);
        self.settings = settings;
        self.preview_scale.reset(self.settings.performance);
        self.preview_mode = PreviewMode::Interactive;
        self.still_since = Some(Instant::now());
        self.pending = None;
        self.draft_due = None;
        self.draft_pending = false;
        self.saved = None;
        self.mix = None;
        self.kept = None;
        self.finished = Stage::Idle;
    }

    /// Starts the first interactive draft of an overlay run (Y69).
    pub(crate) fn start_overlay_draft(
        &mut self,
        ctx: &eframe::egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        frame: impl Into<Arc<scene::SceneFrame>>,
        camera: scene::Camera,
        revision: u64,
    ) -> Result<(), String> {
        self.start_draft(ctx, render_state, frame, camera, revision)
    }

    /// Starts the progressive accumulation of an overlay run (Y69).
    pub(crate) fn start_overlay_progressive(
        &mut self,
        ctx: &eframe::egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        frame: impl Into<Arc<scene::SceneFrame>>,
        camera: scene::Camera,
        revision: u64,
    ) -> Result<(), String> {
        self.start_progressive(ctx, render_state, frame, camera, revision)
    }

    /// Whether an overlay preview is currently tracing (Y69).
    pub(crate) fn overlay_is_running(&self) -> bool {
        self.draft.is_some()
    }

    /// The overlay preview's current or last run, for its progress and status row (Y69).
    pub(crate) fn overlay_run(&self) -> Option<Run> {
        self.draft.as_ref().map(Self::run_of).or_else(|| self.finished.run().cloned())
    }

    /// Takes the due Progressive Preview of an overlay when it still has samples to accumulate
    /// toward the chosen quality sample count (Y69).
    pub(crate) fn take_due_overlay_progressive(&mut self, now: Instant) -> bool {
        let target = self.overlay_limits.map_or(PROGRESSIVE_SAMPLES, |limits| limits.samples.max(1));
        if target <= 1 || self.finished.run().is_some_and(|run| run.done >= target) {
            self.still_since = None;
            return false;
        }
        self.take_due_progressive(now)
    }

    /// Stops an overlay's still-preview timer when it became out of date or was superseded (Y69).
    pub(crate) fn stop_overlay_waiting(&mut self) {
        self.still_since = None;
    }

    /// Stops an overlay's in-flight run while keeping its last picture, for an out-of-date mark
    /// (Y69).
    pub(crate) fn cancel_overlay_run(&mut self) {
        if let Some(job) = &self.job {
            job.progress.cancel();
        }
        if let Some(draft) = &self.draft {
            draft.progress.cancel();
        }
        self.job = None;
        self.draft = None;
        self.draft_due = None;
        self.draft_pending = false;
        self.pending = None;
        self.still_since = None;
    }

    /// Cancels and drops an overlay run and its pictures, keeping the persistent worker alive for
    /// the next overlay (Y69). No document, settings or Render place state is touched.
    pub(crate) fn clear_overlay(&mut self, state: Option<&egui_wgpu::RenderState>) {
        if let Some(job) = &self.job {
            job.progress.cancel();
        }
        if let Some(draft) = &self.draft {
            draft.progress.cancel();
        }
        self.job = None;
        self.draft = None;
        for slot in [&mut self.shown, &mut self.preview] {
            if let Some(shown) = slot.take()
                && let Some(state) = state
            {
                state.renderer.write().free_texture(&shown.id);
            }
        }
        self.preview_active = false;
        self.finished = Stage::Idle;
        self.saved = None;
        self.mix = None;
        self.kept = None;
        self.draft_due = None;
        self.draft_pending = false;
        self.pending = None;
        self.still_since = None;
        self.preview_mode = PreviewMode::Interactive;
        self.started = false;
        self.overlay_limits = None;
    }

    /// Whether this pane's compact view switcher has its layout menu open (U233).
    pub(crate) fn view_menu_open(&mut self) -> &mut bool {
        &mut self.view_menu_open
    }

    /// Stores the node ids aligned with the frame's lighting before a mixed run (Y27).
    pub(crate) fn set_light_ids(&mut self, ids: r#final::LightIds) {
        self.light_ids = ids;
    }

    /// Stores each scene light's own linear colour, for the kept mix's colour rows (Y27).
    pub(crate) fn set_light_bases(&mut self, bases: Vec<(u64, [f32; 3])>) {
        self.light_bases = bases;
    }

    /// Remembers the chosen authored camera's film frame, or clears it for the viewport's own view
    /// (Y61). The shell sets this before planning and starting a run, so the request aspect matches
    /// the camera's passepartout in the full place and a live pane alike.
    pub(crate) fn set_camera_frame(&mut self, frame: Option<model::CameraSize>) {
        self.camera_frame = frame;
    }

    /// Sets the chosen camera's physical look profile (U241); returns whether it changed.
    pub(crate) fn set_camera_look(&mut self, look: Option<model::CameraLook>) -> bool {
        let changed = self.camera_look != look;
        self.camera_look = look;
        changed
    }

    /// Sets the read-only display label of the chosen camera's look (U241).
    pub(crate) fn set_camera_look_label(&mut self, label: Option<String>) {
        self.settings.camera_look = label;
    }

    /// The settings a run actually uses: an authored camera's film aspect fits the requested size
    /// (Y61), and the mode without a camera keeps the window's own shape.
    fn framed_settings(&self) -> Settings {
        let mut settings = self.settings.clone();
        settings.fit_to_camera(self.camera_frame);
        settings
    }

    /// Brings the place's own numbers onto the chosen camera's film aspect before a run (Y61).
    fn normalize_camera_frame(&mut self) {
        if let Some(frame) = self.camera_frame {
            let mut settings = self.settings.clone();
            settings.fit_to_camera(Some(frame));
            self.settings.width = settings.width;
            self.settings.height = settings.height;
            self.settings.crop_width = self.settings.crop_width.min(settings.width);
            self.settings.crop_height = self.settings.crop_height.min(settings.height);
            self.settings.crop_x = self.settings.crop_x.min(settings.width.saturating_sub(1));
            self.settings.crop_y = self.settings.crop_y.min(settings.height.saturating_sub(1));
        }
    }

    /// The traced-window plan these settings, the chosen camera and the scene ask for (Y28).
    ///
    /// The shell resolves a region node against the document here; a rectangle out of the frame,
    /// with a side below the tracer's floor or a region node with no box is a readable refusal.
    pub(crate) fn plan(
        &self,
        camera: scene::Camera,
        project: Option<&model::Project>,
    ) -> Result<crate::render_plan::WindowPlan, String> {
        let settings = self.framed_settings();
        crate::render_plan::from_settings(&settings, camera, project)
    }

    /// The frame-pixel rectangle the chosen region node projects to, when Region is the area
    /// (Y44): the page draws it as the viewport frame while the camera or node changes.
    pub(crate) fn region_frame(&self, camera: scene::Camera, project: Option<&model::Project>) -> Option<FrameRect> {
        if self.settings.area != ui::render_page::RenderArea::Region {
            return None;
        }
        let id = self.settings.region?;
        let project = project?;
        let settings = self.framed_settings();
        let rect =
            crate::render_plan::region_rect(project, id, camera, settings.width.max(1), settings.height.max(1)).ok()?;
        Some(FrameRect { x: rect.x, y: rect.y, width: rect.width, height: rect.height })
    }

    /// Hands the next start the plan the shell computed with the scene in hand (Y28).
    pub(crate) fn set_plan(&mut self, plan: Result<crate::render_plan::WindowPlan, String>) {
        self.pending_plan = Some(plan);
    }

    /// Hands the next full run the camera and frame identity the shell computed now (Y59).
    pub(crate) fn set_revisions(&mut self, revisions: r#final::Revisions) {
        self.pending_revisions = Some(revisions);
    }

    pub(crate) fn set_trace(&mut self, trace: SceneTrace) {
        self.pending_trace = Some(trace);
    }

    /// The kept-mix row of one scene light, when the place holds a mixed picture for it (Y27).
    pub(crate) fn mix_option(&self, id: model::Id) -> Option<ui::render_page::MixOption> {
        self.mix.as_ref()?.lights.iter().find(|light| light.id == id.get()).map(|light| ui::render_page::MixOption {
            on: light.on,
            strength: light.strength * 100.0,
            colour: light.colour,
        })
    }

    /// Applies one edit to the kept light mix and recombines the kept linear pictures without
    /// tracing a sample (Y27). Returns whether the picture changed.
    pub(crate) fn edit_mix(&mut self, render_state: Option<&eframe::egui_wgpu::RenderState>, edit: MixEdit) -> bool {
        let Some(mix) = self.mix.as_mut() else {
            return false;
        };
        let edit_id = match edit {
            MixEdit::Switch { id, .. } | MixEdit::Strength { id, .. } | MixEdit::Colour { id, .. } => id,
        };
        let Some(light) = mix.lights.iter_mut().find(|light| light.id == edit_id.get()) else {
            return false;
        };
        match edit {
            MixEdit::Switch { on, .. } => light.on = on,
            MixEdit::Strength { percent, .. } => {
                if percent.is_finite() {
                    light.strength = (percent / 100.0).clamp(0.0, ui::render_page::MAX_MIX_STRENGTH_PERCENT / 100.0);
                }
            }
            MixEdit::Colour { colour, .. } => {
                for (slot, chosen) in light.colour.iter_mut().zip(colour.iter()) {
                    if chosen.is_finite() {
                        *slot = chosen.clamp(0.0, 1.0);
                    }
                }
            }
        }
        self.recombine(render_state)
    }

    /// Recombines the kept per-light pictures with the current mix and re-filters them, updating
    /// the shown and saved picture without starting a run (Y27).
    fn recombine(&mut self, render_state: Option<&eframe::egui_wgpu::RenderState>) -> bool {
        let Some(mix) = self.mix.as_ref() else {
            return false;
        };
        let Some(kept) = self.kept.as_ref() else {
            return false;
        };
        let factors = mix.factors();
        let Ok(pictures) = kept.pictures.with_mix(&factors) else {
            return false;
        };
        let Ok(raw) = Snapshot::of(pictures.raw(), pictures.samples_taken()) else {
            return false;
        };
        let Ok(filtered) = Snapshot::of(pictures.filtered(), pictures.samples_taken()) else {
            return false;
        };
        let (display_raw, display_filtered) = (raw.image().clone(), filtered.image().clone());
        let frame = kept.frame;
        let metadata = kept.metadata.clone();
        let filtered_available = kept.filtered_available;
        self.kept = Some(Kept { pictures, display_raw, display_filtered, filtered_available, frame, metadata });
        self.saved = None;
        if let Some(state) = render_state {
            self.show_finished(state);
        }
        true
    }

    /// Stores the decoded HDRI map the document asks for before a run starts (Y32).
    #[cfg(test)]
    pub(crate) fn set_environment_map(&mut self, map: Option<scene::EnvironmentMap>) {
        self.environment_map = map;
    }

    /// Loads and caches the scene's HDRI map when its path or environment setting changed (Y43).
    ///
    /// A camera move asks for another draft with the same document, so the decoded map is reused
    /// instead of reading and parsing the HDR picture on every pointer frame.
    pub(crate) fn prepare_environment(
        &mut self,
        scene_path: Option<&Path>,
        environment: &model::Environment,
    ) -> Result<(), String> {
        let key = (scene_path.map(Path::to_path_buf), environment.clone());
        if self.environment_key.as_ref() == Some(&key) {
            return Ok(());
        }
        let map = crate::environment_load::load_environment_map(scene_path, environment)?;
        self.environment_map = map;
        self.environment_key = Some(key);
        Ok(())
    }

    /// Compiles the tracer on a background thread so the first render does not pay the driver's
    /// shader compilation when it starts (Y43).
    pub(crate) fn warm(&mut self, render_state: Option<&egui_wgpu::RenderState>) {
        if self.has_tracer() || self.warming.is_some() {
            return;
        }
        let Some(state) = render_state else {
            return;
        };
        let device = state.device.clone();
        let queue = state.queue.clone();
        let cache = crate::pipeline_cache::PipelineCacheStore::for_adapter(&state.adapter.get_info());
        let Ok(thread) = std::thread::Builder::new().name("z3l-final-warm".to_owned()).spawn(move || {
            let tracer = match &cache {
                Some(store) => store.tracer(&device),
                None => r#final::Tracer::new(&device),
            }
            .ok();
            let mut tracer = tracer?;
            // Pipeline creation alone is not the whole driver cost: the first dispatch compiles the
            // shader programs on some drivers. Trace one 16 x 16 pixel sample of an empty frame on
            // the background thread, so the first render finds both pipelines ready (Y43).
            let request = r#final::Request::new(r#final::MIN_SIDE, r#final::MIN_SIDE, 1).ok()?;
            let settings = r#final::Settings::new(request, 1.0).ok()?.without_denoise();
            let progress = r#final::Progress::new(1);
            let snapshots = r#final::Snapshots::new();
            let light_ids = r#final::LightIds::default();
            if let Ok(camera) = scene::Camera::new(geom::DVec3::ZERO, 1_000.0) {
                let frame = scene::SceneFrame::default();
                let _ = r#final::run(
                    &mut tracer,
                    &device,
                    &queue,
                    r#final::Input {
                        frame: &frame,
                        camera,
                        revisions: r#final::Revisions::at(0),
                        light_ids: &light_ids,
                    },
                    &settings,
                    &progress,
                    &snapshots,
                );
            }
            if let Some(store) = &cache
                && let Err(error) = store.save(&tracer)
            {
                log::warn!(target: "z3l::render", "pipeline cache was not saved: {error}");
            }
            Some(tracer)
        }) else {
            return;
        };
        self.warming = Some(thread);
    }

    /// Whether the place holds a free camera of its own, detached from the scene's.
    pub(crate) fn is_free_camera(&self) -> bool {
        self.free_camera.is_some()
    }

    /// The camera the selector shows: the chosen one when it still exists, else the document's
    /// active camera, else the viewport's own view.
    pub(crate) fn effective_camera_choice(
        &self,
        active: Option<model::Id>,
        has_camera: impl Fn(model::Id) -> bool,
    ) -> CameraChoice {
        match self.camera_choice {
            Some(CameraChoice::View) => CameraChoice::View,
            Some(CameraChoice::Camera(id)) if has_camera(id) => CameraChoice::Camera(id),
            _ => active.map(CameraChoice::Camera).unwrap_or(CameraChoice::View),
        }
    }

    /// Chooses the scene camera the render is from, without touching the document's active camera.
    ///
    /// Picking a camera ends a free orbit (the chosen camera is where the picture stands from now
    /// on) and asks for a redraw of the held picture; a place that has never rendered only remembers
    /// the choice until Render is pressed.
    pub(crate) fn set_camera_choice(&mut self, choice: CameraChoice) {
        let changed = self.camera_choice != Some(choice);
        self.camera_choice = Some(choice);
        let was_free = self.free_camera.take().is_some();
        if was_free {
            self.synced_projection = None;
        }
        if !changed && !was_free {
            return;
        }
        self.draft_due = None;
        self.draft_pending = false;
        if let Some(draft) = &self.draft {
            draft.progress.cancel();
        }
        if let Some(job) = &self.job {
            job.progress.cancel();
        }
        if self.shown.is_some() {
            self.preview_active = false;
        }
        if self.live_pane {
            self.pending = None;
            self.request_draft();
        } else {
            self.schedule(Duration::ZERO);
        }
    }

    /// What a picture gesture does now: inspect the picture, or move the camera.
    pub(crate) fn mode(&self) -> PictureMode {
        self.mode
    }

    /// Switches what a picture gesture does.
    ///
    /// Leaving camera mode drops any draft request and stops the draft that is running; the last
    /// finished picture is shown again at once. The camera itself stays where the person left it,
    /// so switching to View to inspect the last picture and back to Camera keeps the framing.
    pub(crate) fn set_mode(&mut self, mode: PictureMode) {
        if self.mode == mode {
            return;
        }
        if mode != PictureMode::Region {
            self.view.clear_region_drag(&mut self.settings);
        }
        self.mode = mode;
        if mode != PictureMode::Camera {
            self.draft_due = None;
            self.draft_pending = false;
            self.still_since = None;
            if let Some(draft) = &self.draft {
                draft.progress.cancel();
            }
            if self.shown.is_some() {
                self.preview_active = false;
            }
        } else if self.live_pane {
            self.preview_mode = PreviewMode::Interactive;
            self.still_since = Some(Instant::now());
        }
    }

    /// Resets the picture size to the chosen camera's own frame, keeping the sample count and the
    /// look; the numbers remain the person's to edit afterwards (U167).
    pub(crate) fn use_camera_size(&mut self, size: model::CameraSize) {
        self.settings.width = size.width();
        self.settings.height = size.height();
        self.settings.auto_size = false;
        self.camera_frame = Some(size);
        self.settings.clamp(Self::bounds());
    }

    /// Whether the picture on screen is a draft preview of a moving camera.
    pub(crate) fn is_draft_shown(&self) -> bool {
        self.preview_active && self.preview.is_some()
    }

    /// Whether a warmed tracer is held by the place or its persistent worker (Y43, Y66).
    pub(crate) fn has_tracer(&self) -> bool {
        self.tracer.is_some()
            || self.worker.as_ref().is_some_and(|worker| worker.shared.tracer_ready.load(Ordering::SeqCst))
    }

    /// Whether the background warm-up handed a tracer to the place, for a shot test (Y43).
    #[cfg(test)]
    pub(crate) fn is_tracer_ready(&self) -> bool {
        self.has_tracer()
    }

    /// How many times the persistent worker built its tracer cache, for a reuse test (Y43, Y66).
    #[cfg(test)]
    pub(crate) fn tracer_builds(&self) -> Option<u64> {
        self.worker.as_ref().map(|worker| worker.shared.tracer_builds.load(Ordering::SeqCst))
    }

    /// The preview state machine's current state (Y66).
    #[cfg(test)]
    pub(crate) fn preview_mode(&self) -> PreviewMode {
        self.preview_mode
    }

    /// Whether a still live pane is waiting out the progressive delay (Y66).
    pub(crate) fn waiting_for_progressive(&self) -> bool {
        self.live_pane
            && self.mode == PictureMode::Camera
            && self.preview_mode == PreviewMode::Interactive
            && self.still_since.is_some()
            && self.draft.is_none()
            && self.job.is_none()
            && !self.has_pending_draft()
    }

    /// The persistent worker's thread id, for a no-restart test (Y66).
    #[cfg(test)]
    pub(crate) fn worker_thread_id(&self) -> Option<std::thread::ThreadId> {
        self.worker.as_ref().and_then(|worker| worker.thread.as_ref()).map(JoinHandle::thread).map(|thread| thread.id())
    }

    /// The camera a run would use: the place's free one when it has one, the scene's own otherwise.
    ///
    /// A free orbit keeps the turn, pan and zoom the person gave it, while its lens stays the
    /// document camera's and a document projection change is carried onto it without discarding the
    /// wheel zoom: lowering the focus distance, changing the f-stop or switching projection in the
    /// camera card reaches the next render even after the picture was orbited or zoomed (U232, Y58).
    pub(crate) fn camera_for(&self, document: scene::Camera) -> scene::Camera {
        let Some(mut camera) = self.free_camera else {
            return document;
        };
        let synced = self.synced_projection.unwrap_or_else(|| document.projection());
        camera = camera.with_document_projection(document.projection(), synced);
        if let Ok(lensed) = camera.with_lens(document.aperture(), document.focus()) {
            camera = lensed;
        }
        camera
    }

    /// Brings the free camera up to the document's projection and lens before a gesture changes it,
    /// preserving the wheel zoom relative to the projection it was synced from.
    fn sync_free_camera(&mut self, document: scene::Camera) {
        let Some(camera) = self.free_camera.as_mut() else {
            return;
        };
        let synced = self.synced_projection.replace(document.projection()).unwrap_or(document.projection());
        *camera = camera.with_document_projection(document.projection(), synced);
        if let Ok(lensed) = camera.with_lens(document.aperture(), document.focus()) {
            *camera = lensed;
        }
    }

    /// Detaches the place's camera from the scene's, starting from the camera the scene shows.
    ///
    /// An authored camera is pinned to an explicit basis and refuses orbit, pan and zoom; the free
    /// copy is an orbit camera around the same target with the same eye, projection and lens, so the
    /// first drag turns the picture from where the authored camera stood instead of jumping.
    fn ensure_free(&mut self, document: scene::Camera) {
        if self.free_camera.is_some() {
            return;
        }
        let target = document.target();
        let offset = document.eye() - target;
        let distance = offset.length();
        let Some(distance) = distance.is_finite().then_some(distance).filter(|distance| *distance > 0.0) else {
            return;
        };
        let Ok(mut camera) = scene::Camera::new(target, distance) else {
            return;
        };
        camera.look_from(offset);
        let mut camera = camera.with_projection(document.projection());
        if let Ok(lensed) = camera.with_lens(document.aperture(), document.focus()) {
            camera = lensed;
        }
        self.free_camera = Some(camera);
        self.synced_projection = Some(document.projection());
    }

    /// Turns the free camera: `dx` and `dy` are the drag in screen points.
    pub(crate) fn orbit(&mut self, document: scene::Camera, dx: f32, dy: f32) {
        self.ensure_free(document);
        self.sync_free_camera(document);
        if let Some(camera) = self.free_camera.as_mut() {
            camera.orbit(-f64::from(dx) * ORBIT_RADIANS_PER_POINT, -f64::from(dy) * ORBIT_RADIANS_PER_POINT);
        }
        self.request_draft();
    }

    /// Slides the free camera across the picture.
    pub(crate) fn pan(&mut self, document: scene::Camera, dx: f32, dy: f32, height: f32) {
        self.ensure_free(document);
        self.sync_free_camera(document);
        if let Some(camera) = self.free_camera.as_mut() {
            camera.pan_pixels(f64::from(dx), f64::from(dy), f64::from(height));
        }
        self.request_draft();
    }

    /// Scales the free camera by the wheel: positive points bring the scene closer.
    pub(crate) fn zoom(&mut self, document: scene::Camera, points: f32) {
        self.ensure_free(document);
        self.sync_free_camera(document);
        if let Some(camera) = self.free_camera.as_mut() {
            camera.zoom_render((-f64::from(points) * ZOOM_PER_SCROLL_POINT).exp());
        }
        self.request_draft();
    }

    /// Drops the free camera and returns to the scene's own, redrawing if a picture is held.
    pub(crate) fn reset_camera(&mut self) {
        if self.free_camera.take().is_some() {
            self.synced_projection = None;
            self.draft_due = None;
            self.draft_pending = false;
            if let Some(draft) = &self.draft {
                draft.progress.cancel();
            }
            if self.shown.is_some() {
                self.preview_active = false;
            }
            if self.live_pane {
                self.pending = None;
                self.request_draft();
            } else {
                self.schedule(Duration::ZERO);
            }
        }
    }

    /// A drag ended: redraw from the settled camera after the interactive debounce (Y43).
    ///
    /// A live pane never schedules the heavy settle on its own (Y64): its cheap draft already shows
    /// the camera, and the full render waits for the person to press Render.
    pub(crate) fn settle_camera(&mut self) {
        if self.live_pane {
            self.still_since = Some(Instant::now());
        } else if self.free_camera.is_some() {
            self.schedule(FULL_REDRAW_DELAY);
        }
    }

    /// The wheel moved: redraw once the notches have paused for the same debounce (Y43), except in
    /// a live pane where the cheap draft stays the automatic preview (Y64) and stillness starts the
    /// progressive preview timer (Y66).
    pub(crate) fn settle_zoom(&mut self) {
        if self.live_pane {
            self.still_since = Some(Instant::now());
        } else if self.free_camera.is_some() {
            self.schedule(FULL_REDRAW_DELAY);
        }
    }

    /// Whether a redraw the camera asked for is still waiting.
    pub(crate) fn has_pending_re_render(&self) -> bool {
        self.pending.is_some()
    }

    /// Whether a draft preview of the moving camera is due or owed.
    pub(crate) fn has_pending_draft(&self) -> bool {
        self.draft_due.is_some() || self.draft_pending
    }

    /// Takes the due full-quality redraw, once the debounce has passed and no worker still holds
    /// the tracer (Y43).
    ///
    /// A draft or full run still finishing is cancelled and waited for, so the new run takes the
    /// tracer it hands back instead of compiling a second pipeline; the pending redraw stays due
    /// and the frame loop asks for the next frame.
    pub(crate) fn take_due_re_render(&mut self, now: Instant) -> bool {
        match self.pending {
            Some(at) if now >= at => {
                if let Some(job) = &self.job {
                    job.progress.cancel();
                    return false;
                }
                if let Some(draft) = &self.draft {
                    draft.progress.cancel();
                    return false;
                }
                self.pending = None;
                self.draft_due = None;
                self.draft_pending = false;
                true
            }
            _ => false,
        }
    }

    /// Takes the due cheap interactive draft start, if the place is in camera mode and no worker
    /// holds the tracer (Y43).
    pub(crate) fn take_due_draft(&mut self, now: Instant) -> bool {
        if self.mode != PictureMode::Camera {
            self.draft_due = None;
            return false;
        }
        match self.draft_due {
            Some(at) if now >= at && self.draft.is_none() && self.job.is_none() => {
                self.draft_due = None;
                true
            }
            _ => false,
        }
    }

    /// Takes the due Progressive Preview after 600–1000 ms of stillness in a live pane (Y66).
    ///
    /// Movement resets `still_since` and returns the state to Interactive; a running or pending
    /// explicit Final Render is never superseded by this automatic promotion.
    pub(crate) fn take_due_progressive(&mut self, now: Instant) -> bool {
        if !self.live_pane
            || self.mode != PictureMode::Camera
            || self.preview_mode != PreviewMode::Interactive
            || self.draft.is_some()
            || self.job.is_some()
            || self.has_pending_draft()
            || !self.started
        {
            return false;
        }
        let Some(since) = self.still_since else { return false };
        if now.saturating_duration_since(since) < PROGRESSIVE_DELAY {
            return false;
        }
        if self.worker.as_ref().is_some_and(|worker| worker.shared.final_busy()) {
            return false;
        }
        self.still_since = None;
        self.preview_mode = PreviewMode::Progressive;
        true
    }

    /// Asks for a draft preview after the camera moved, cancelling an old full run and any settled
    /// redraw still waiting; the shell starts the draft at the next frame boundary.
    fn request_draft(&mut self) {
        if self.mode != PictureMode::Camera {
            return;
        }
        self.pending = None;
        self.preview_mode = PreviewMode::Interactive;
        self.still_since = Some(Instant::now());
        if let Some(job) = &self.job {
            job.progress.cancel();
        }
        if let Some(draft) = &self.draft {
            if draft.kind == WorkKind::Progressive {
                // A medium progressive preview must not delay the cheap interactive picture after
                // new movement: cancel it at its batch boundary and queue the latest draft (Y66).
                draft.progress.cancel();
            }
            // The camera moved again while a draft traced the old one: let it finish and publish
            // its checkpoints instead of cancelling it on every event, and coalesce all moves into
            // one pending flag. The next draft starts with the latest camera when the worker hands
            // the tracer back, so a continuous gesture never starves the picture or queues jobs
            // (Y54, Y57).
            self.draft_pending = true;
        } else {
            self.draft_due = Some(Instant::now());
        }
    }

    /// Schedules a full redraw from the settled camera, cancelling a run of the old camera if one is
    /// live. The draft preview is left running and stays on screen until the full run replaces it.
    fn schedule(&mut self, delay: Duration) {
        if self.live_pane {
            // A live pane's automatic preview is its cheap draft; a heavy full redraw is never
            // scheduled behind the camera, only started by the explicit Render action (Y64).
            self.pending = None;
            return;
        }
        if self.kept.is_none() && self.job.is_none() {
            return;
        }
        self.pending = Some(Instant::now() + delay);
        if let Some(job) = &self.job {
            job.progress.cancel();
        }
    }

    /// Applies the workspace preview performance mode to this place (Y68).
    ///
    /// The mode changes the adaptive preview budget and resets the two preview scales; it never
    /// touches the final picture's requested resolution, samples or quality.
    pub(crate) fn set_performance(&mut self, mode: PerformanceMode) {
        if self.settings.performance == mode {
            return;
        }
        self.settings.performance = mode;
        self.preview_scale.reset(mode);
    }

    /// The workspace preview performance mode this place holds (Y68).
    pub(crate) fn performance(&self) -> PerformanceMode {
        self.settings.performance
    }

    /// The limits the page keeps its numbers inside, read from the tracer's own constants.
    pub(crate) fn bounds() -> Bounds {
        Bounds {
            min_side: r#final::MIN_SIDE,
            max_side: r#final::MAX_SIDE,
            min_samples: r#final::MIN_SAMPLES,
            max_samples: r#final::MAX_SAMPLES,
            max_pixels: r#final::MAX_PIXELS,
            min_bounces: r#final::MIN_BOUNCES,
            max_bounces: r#final::MAX_BOUNCES,
            max_clamp: r#final::MAX_SAMPLE_CLAMP,
        }
    }

    /// The page's borrowed parts in one split borrow: the numbers it edits, whether the place holds an
    /// image to save, and what the last save did.
    ///
    /// One method rather than three, because a page draws all of them in one expression and a shell
    /// cannot borrow the same place twice (Y12).
    pub(crate) fn page_parts(&mut self) -> (&mut Settings, bool, Option<&Saved>, &mut PictureView) {
        (&mut self.settings, self.kept.is_some(), self.saved.as_ref(), &mut self.view)
    }

    /// Whether the kept picture carries a filtered pair that Denoise can blend live (Y60).
    pub(crate) fn denoise_available(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.filtered_available)
    }

    /// Resets every post-render adjustment and kept light-mix row without tracing or editing the
    /// document (Y60). With a device the shown picture is re-toned immediately.
    pub(crate) fn reset_adjustments(&mut self, render_state: Option<&egui_wgpu::RenderState>) -> bool {
        self.settings.reset_adjustments();
        if let Some(mix) = self.mix.as_mut() {
            for light in &mut mix.lights {
                light.on = true;
                light.strength = 1.0;
                light.colour = light.base;
            }
        }
        let Some(state) = render_state else { return false };
        if self.mix.is_some() {
            self.recombine(Some(state))
        } else if self.kept.is_some() {
            self.show_finished(state)
        } else {
            false
        }
    }

    /// The Denoise look the page's settings ask for, with the strength kept inside zero to one.
    fn noise_look(&self) -> NoiseLook {
        let strength = self.settings.denoise_strength;
        let strength = if strength.is_finite() { strength.clamp(0.0, 100.0) / 100.0 } else { 1.0 };
        NoiseLook { denoise: self.settings.denoise, strength }
    }

    /// The grade the page's settings ask for, every number kept inside its bound (Y22).
    fn grade(&self) -> Grade {
        let s = &self.settings;
        let mut grade = Grade::new().with_curve(match s.look_curve {
            LookCurve::Filmic => Curve::Filmic,
            LookCurve::Agx => Curve::Agx,
        });
        grade = grade.with_temperature(s.temperature).unwrap_or(grade);
        grade = grade.with_tint(s.tint).unwrap_or(grade);
        grade = grade.with_bloom(s.glare).unwrap_or(grade);
        grade = grade.with_bloom_threshold(s.glare_threshold).unwrap_or(grade);
        grade = grade.with_bloom_radius(s.glare_radius).unwrap_or(grade);
        grade = grade.with_contrast(s.contrast).unwrap_or(grade);
        grade = grade.with_saturation(s.saturation).unwrap_or(grade);
        grade = grade.with_vignette(s.vignette).unwrap_or(grade);
        grade = grade.with_aberration(s.aberration).unwrap_or(grade);
        crate::scene_build::apply_camera_look(grade, self.camera_look.as_ref())
    }

    /// The render settings every run shares: exposure, studio, and the Denoise switch and strength
    /// the page shows now, with no learned pass or time budget.
    fn base_settings(&self, request: r#final::Request) -> Result<RenderSettings, String> {
        let volume = r#final::Volume::new(
            self.settings.volume_enabled,
            self.settings.volume_density,
            self.settings.volume_color,
            self.settings.volume_brightness / 100.0,
            self.settings.volume_anisotropy / 100.0,
        )
        .and_then(|volume| {
            volume
                .with_shape(
                    self.settings.volume_noise_scale,
                    self.settings.volume_band_depth / 100.0,
                    self.settings.volume_falloff,
                )
                .map(|volume| volume.with_sources(self.settings.volume_emitters, self.settings.volume_environment))
        })
        .map_err(|error| error.to_string())?;
        RenderSettings::new(request, self.settings.exposure)
            .and_then(|settings| settings.with_environment(self.settings.studio / 100.0))
            .map(|settings| settings.with_environment_map(self.environment_map.clone()))
            .map(|settings| settings.with_global_light(self.settings.global_light))
            .map(|settings| settings.with_light_mix(self.settings.light_mix))
            .and_then(|settings| settings.with_volume(volume))
            .and_then(|settings| settings.with_denoise_strength(self.noise_look().strength))
            .and_then(|settings| settings.with_bounces(self.settings.bounces))
            .and_then(|settings| settings.with_sample_clamp(self.settings.sample_clamp))
            .map(|settings| if self.settings.denoise { settings } else { settings.without_denoise() })
            .map_err(|error| error.to_string())
    }

    /// The render's own settings for `request`: exposure, studio, the Denoise switch and strength,
    /// the learned pass and the time budget the page shows now.
    fn render_settings(&self, request: r#final::Request) -> Result<RenderSettings, String> {
        self.base_settings(request)
            .map(|settings| if self.settings.neural { settings.with_neural_denoise() } else { settings })
            .map(|settings| settings.with_resume(true))
            .and_then(|settings| {
                settings.with_time_budget(self.settings.budget_seconds as f32).map_err(|error| error.to_string())
            })
    }

    /// The settings a camera draft preview runs with: the page's exposure, studio and wavelet
    /// Denoise, never the learned pass or the time budget. A draft is turned while the person moves
    /// the camera, so it stays the few hundred milliseconds it is for and never pays for the
    /// expensive final-render passes the page keeps for the plate (Y20, Y21).
    fn draft_settings(&self, request: r#final::Request) -> Result<RenderSettings, String> {
        self.base_settings(request)?
            .with_light_mix(false)
            .with_time_budget(0.0)
            // An interactive pass is raw samples: the split à-trous filter on the host was the
            // draft's whole cost, and it settles on the full run rather than on every camera move
            // (Y43).
            .map(RenderSettings::without_denoise)
            .map_err(|error| error.to_string())
    }

    /// The settings a preview of `kind` runs with: the draft's cheap raw trace plus, for
    /// Progressive Preview, a bounded wall-clock GPU budget (Y68). Interactive is one sample; the
    /// explicit Final Render never uses this path and keeps its own full settings.
    /// The long side a preview of `kind` asks for, capped by an overlay's frame size (Y69).
    fn preview_long_side(&self, kind: WorkKind) -> u32 {
        let band_side = self.preview_scale.long_side(kind);
        match self.overlay_limits {
            Some(limits) if kind != WorkKind::Final => {
                band_side.min(limits.long_side.clamp(r#final::MIN_SIDE, r#final::MAX_SIDE))
            }
            _ => band_side,
        }
    }

    /// The samples a preview of `kind` asks for: an overlay uses its chosen quality count for the
    /// progressive accumulation (Y69).
    fn preview_sample_count(&self, kind: WorkKind) -> u32 {
        match (kind, self.overlay_limits) {
            (WorkKind::Progressive, Some(limits)) => limits.samples.clamp(r#final::MIN_SAMPLES, r#final::MAX_SAMPLES),
            _ => preview_samples(kind),
        }
    }

    /// The time budget a progressive overlay preview runs under (Y69): the chosen budget when set,
    /// otherwise the existing Y68 preview budget.
    fn overlay_progressive_budget(&self) -> f32 {
        self.overlay_limits.and_then(|limits| limits.budget_seconds).unwrap_or(PROGRESSIVE_TIME_BUDGET_SECONDS)
    }

    fn preview_settings(&self, kind: WorkKind, request: r#final::Request) -> Result<RenderSettings, String> {
        let settings = self.draft_settings(request)?;
        match kind {
            WorkKind::Progressive => {
                settings.with_time_budget(self.overlay_progressive_budget()).map_err(|error| error.to_string())
            }
            WorkKind::Interactive | WorkKind::Final => Ok(settings),
        }
    }

    /// The full-resolution picture the look asks for, blended from the kept pair (Y23).
    fn finished_image(&self) -> Option<Result<Image, String>> {
        let kept = self.kept.as_ref()?;
        Some(kept.pictures.blend(self.noise_look().blend()).map_err(|error| error.to_string()))
    }

    /// The picture the page draws: the draft preview while the camera is moving, else the last
    /// finished picture.
    pub(crate) fn picture(&self) -> Option<Picture> {
        let shown =
            if self.preview_active { self.preview.as_ref().or(self.shown.as_ref()) } else { self.shown.as_ref() };
        shown.map(|shown| Picture {
            texture: shown.id,
            width: shown.size[0],
            height: shown.size[1],
            frame: shown.frame,
        })
    }

    /// Where the place stands this frame: the run's own counter while it moves, else what the last
    /// run left.
    pub(crate) fn stage(&mut self) -> Stage {
        match &self.job {
            Some(job) => Stage::Running(Self::run_of(job)),
            None => self.finished.clone(),
        }
    }

    /// Whether a run is in flight, which the shell asks before it repaints for the next frame.
    pub(crate) fn is_running(&self) -> bool {
        self.job.is_some()
    }

    /// Whether a live pane should start its first render on its own (U219).
    pub(crate) fn needs_first_render(&self) -> bool {
        !self.started
    }

    /// Where the image goes, for the file manager's answer to land in.
    ///
    /// The save is the second act of a render (Y12): the run drew a picture and this writes it, so a
    /// plate can be looked at before a name is chosen and one image can be written twice. A write that
    /// fails keeps the image and says why, which is what makes a second press possible. Returns
    /// whether the place changed, which is what asks for a repaint.
    pub(crate) fn save(&mut self, path: std::path::PathBuf) -> bool {
        let exposure = self.settings.exposure;
        let grade = self.grade();
        let format = match self.settings.save_format {
            ui::render_page::SaveFormat::Png => r#final::Format::Png8,
            ui::render_page::SaveFormat::Png16 => r#final::Format::Png16,
            ui::render_page::SaveFormat::Tiff16 => r#final::Format::Tiff16,
        };
        let path = path_with_format(path, self.settings.save_format);
        let Some(image) = self.finished_image() else {
            self.saved = Some(Saved::Refused("there is no finished picture to save yet".to_owned()));
            return true;
        };
        self.saved = Some(match image {
            Ok(image) => match self.save_metadata(&image) {
                Some(mut metadata) => {
                    metadata.format = format;
                    match r#final::save_with_format_metadata(&image, exposure, &grade, format, &metadata, &path) {
                        Ok(()) => {
                            self.settings.save_path = path.display().to_string();
                            Saved::Written(path)
                        }
                        Err(reason) => Saved::Refused(reason.to_string()),
                    }
                }
                None => Saved::Refused("there is no finished picture to save yet".to_owned()),
            },
            Err(reason) => Saved::Refused(reason),
        });
        true
    }

    /// Stores the path the Save section's field names, or the file manager chose (U219).
    pub(crate) fn set_save_path(&mut self, path: impl Into<String>) {
        self.settings.save_path = path.into();
    }

    /// Stores the HDRI map path the environment picker chose, selecting the HDRI mode and keeping
    /// the draft dirty until the person presses Apply (U219).
    pub(crate) fn set_environment_path(&mut self, path: impl Into<String>) {
        self.settings.environment.mode = ui::render_page::EnvironmentMode::Hdri;
        self.settings.environment.path = path.into();
        self.settings.environment.touch();
        self.settings.environment_error = None;
    }

    /// The folder Open folder opens: the saved file's folder, or the typed path's folder (U219).
    pub(crate) fn save_folder(&self) -> Option<std::path::PathBuf> {
        let path = match &self.saved {
            Some(Saved::Written(path)) => path.clone(),
            _ if !self.settings.save_path.trim().is_empty() => std::path::PathBuf::from(&self.settings.save_path),
            _ => return None,
        };
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(std::path::Path::to_path_buf)
            .or_else(|| if path.is_file() { None } else { Some(path) })
    }

    /// The render record for the picture `image` that a save writes now: the run's own settings plus
    /// the exposure, look and denoise blend the page has moved since (Y47).
    fn save_metadata(&self, image: &Image) -> Option<RenderMetadata> {
        let kept = self.kept.as_ref()?;
        let mut metadata = kept.metadata.clone();
        metadata.format = r#final::Format::Png8;
        metadata.width = image.width();
        metadata.height = image.height();
        metadata.samples = kept.pictures.samples_taken();
        let look = self.grade();
        let noise = self.noise_look();
        Some(
            metadata
                .with_exposure(self.settings.exposure)
                .with_look(&look)
                .with_denoise_applied(noise.denoise, noise.blend()),
        )
    }

    /// Reports a refusal the place made before a thread was started, so the page prints it.
    pub(crate) fn failed(&mut self, reason: impl Into<String>) {
        self.finished = Stage::Failed(reason.into());
    }

    /// Stops the run in flight at its next sample or batch; the page keeps drawing until it answers.
    pub(crate) fn cancel(&mut self) {
        if let Some(job) = &self.job {
            job.progress.cancel();
        }
        if let Some(draft) = &self.draft {
            draft.progress.cancel();
        }
        if self.live_pane && self.preview_mode == PreviewMode::Final {
            self.preview_mode = PreviewMode::Interactive;
            self.still_since = Some(Instant::now());
        }
    }

    /// Takes the finished runs' answers and the pictures they published, and re-tones the pictures
    /// when the exposure moved. Returns whether the place changed, which is what asks for a repaint.
    ///
    /// The order matters: a finished thread is joined first, because the finished image is published
    /// just before it ends, and the mailbox is drained after — a picture taken before the join would
    /// leave the finished one waiting for the next frame. A final run that finishes replaces the
    /// draft preview with its own denoised picture; a draft at the filter's end is kept only while it
    /// is still current, and the last finished picture stays underneath it all the while.
    pub(crate) fn poll(&mut self, ctx: &eframe::egui::Context, render_state: Option<&egui_wgpu::RenderState>) -> bool {
        let mut changed = false;
        // A finished background warm-up keeps its tracer for the next run when no worker owns it
        // yet (Y43, Y66).
        if self.worker.is_none()
            && self.warming.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(thread) = self.warming.take()
            && let Ok(Some(tracer)) = thread.join()
            && self.tracer.is_none()
        {
            self.tracer = Some(tracer);
        }
        if let Some(state) = render_state {
            changed |= self.take_finished_draft(Some(state));
            changed |= self.take_finished(Some(state));
            changed |= self.take_running_snapshots(state);
            changed |= self.retone(state);
        } else {
            changed |= self.take_finished_draft(None);
            changed |= self.take_finished(None);
        }
        if self.draft_due.is_some_and(|at| at <= Instant::now()) {
            // The next draft is due now: start it on the next frame instead of waiting out the
            // progress poll interval, so a continuous gesture keeps refreshing the picture (Y57).
            ctx.request_repaint();
        } else if self.draft.is_some()
            || self.job.is_some()
            || self.has_pending_draft()
            || self.pending.is_some()
            || self.waiting_for_progressive()
        {
            // Y64: draft previews refresh at 10–15 Hz, progress/final preview at 5–10 Hz; new
            // snapshots and finished answers still return changed for one immediate notification.
            // Y66: a still pane also wakes for its Progressive Preview promotion.
            let interval = if self.draft.is_some() || self.has_pending_draft() {
                Duration::from_millis(80)
            } else {
                Duration::from_millis(100)
            };
            ctx.request_repaint_after(interval);
        }
        changed
    }

    /// Joins a finished draft preview, discarding its result unless it is still current, and asks
    /// for another draft when the camera moved while it ran.
    fn take_finished_draft(&mut self, state: Option<&egui_wgpu::RenderState>) -> bool {
        let Some(job) = &self.draft else { return false };
        if !job.thread.is_finished() {
            return false;
        }
        let Some(job) = self.draft.take() else { return false };
        let outdated = job.progress.outdated();
        let kind = job.kind;
        let frame = job.frame;
        let elapsed = job.started.elapsed();
        let done = job.progress.done().max(1);
        let answer = job.thread.join();
        let mut changed = false;
        if !outdated
            && !matches!(answer, Ok((Err(ref reason), _)) if reason.contains("superseded"))
            && let Some(snapshot) = job.snapshots.take()
            && let Some(state) = state
        {
            self.preview_scale.observe(kind, elapsed, done, self.settings.performance);
            changed |= self.show_preview(&snapshot, state, frame);
            if self.live_pane {
                let run = Run {
                    width: snapshot.width(),
                    height: snapshot.height(),
                    done: snapshot.samples(),
                    total: job.total,
                    elapsed: job.started.elapsed(),
                    estimate: None,
                    inputs: job.inputs.clone(),
                };
                self.finished = Stage::Done(run);
                self.preview_mode =
                    if kind == WorkKind::Progressive { PreviewMode::Progressive } else { PreviewMode::Interactive };
            }
        }
        if self.live_pane && !outdated && !job.progress.cancelled() && !job.progress.stale() {
            match &answer {
                Ok((Err(reason), _)) if !reason.contains("superseded") => {
                    self.finished = Stage::Failed(reason.clone());
                    changed = true;
                }
                Err(_) => {
                    self.finished = Stage::Failed("the render thread stopped without an answer".to_owned());
                    changed = true;
                }
                _ => {}
            }
        }
        if self.draft_pending && self.mode == PictureMode::Camera {
            self.draft_pending = false;
            self.draft_due = Some(Instant::now());
        }
        changed
    }

    /// Takes the finished full run's answer and shows its last picture, and returns whether the
    /// place changed.
    fn take_finished(&mut self, state: Option<&egui_wgpu::RenderState>) -> bool {
        let Some(job) = &self.job else { return false };
        if !job.thread.is_finished() {
            return false;
        }
        let Some(job) = self.job.take() else { return false };
        let cancelled = Self::run_of(&job);
        let frame = job.frame;
        let mut job_metadata = job.metadata;
        let was_cancelled = job.progress.cancelled();
        let superseded = job.progress.stale();
        let mut changed = false;
        match job.thread.join() {
            Ok((pictures, _)) => {
                match pictures {
                    Ok(pictures) => {
                        // A crop or region run traced its padded window for the filter; the output
                        // image is the requested rectangle, and the crop stays with the kept pair so
                        // a light-mix recombination cuts to the same rectangle (Y28).
                        let pictures = match job.inner {
                            Some([x, y, width, height]) => match pictures.cropped(x, y, width, height) {
                                Ok(pictures) => pictures,
                                Err(error) => {
                                    self.finished = Stage::Failed(error.to_string());
                                    return true;
                                }
                            },
                            None => pictures,
                        };
                        let run = Run {
                            width: pictures.raw().width(),
                            height: pictures.raw().height(),
                            done: pictures.samples_taken(),
                            total: job.total,
                            elapsed: job.started.elapsed(),
                            estimate: None,
                            inputs: job.inputs.clone(),
                        };
                        // Both linear pictures of the run are kept, so ticking Denoise or moving its
                        // strength re-blends the shown picture and the next save without tracing again, and
                        // a path from an earlier save describes an earlier picture (Y12, Y23).
                        let display = Snapshot::of(pictures.raw(), job.total)
                            .map(|snapshot| snapshot.image().clone())
                            .and_then(|raw_display| {
                                let filtered_display = Snapshot::of(pictures.filtered(), job.total)?.image().clone();
                                Ok((raw_display, filtered_display))
                            });
                        match display {
                            Ok((display_raw, display_filtered)) => {
                                // A mixed run starts a fresh kept mix; a plain run clears the old
                                // one so the Scene lights rows return to the scene's own lamps (Y27).
                                self.mix =
                                    pictures.has_mix().then(|| MixState::new(pictures.mix_ids(), &self.light_bases));
                                let filtered_available = job_metadata.denoise;
                                job_metadata.samples = pictures.samples_taken();
                                job_metadata.width = pictures.raw().width();
                                job_metadata.height = pictures.raw().height();
                                if let Some(backend) = self.worker.as_ref().map(|worker| worker.shared.backend()) {
                                    job_metadata.backend = backend;
                                }
                                self.kept = Some(Kept {
                                    pictures,
                                    display_raw,
                                    display_filtered,
                                    filtered_available,
                                    frame,
                                    metadata: job_metadata,
                                });
                                self.saved = None;
                                self.finished = Stage::Done(run);
                                if self.live_pane {
                                    self.preview_mode = PreviewMode::Final;
                                }
                                if let Some(state) = state {
                                    changed |= self.show_finished(state);
                                }
                                self.preview_active = false;
                                let _ = job.snapshots.take();
                            }
                            Err(error) => {
                                self.finished = Stage::Failed(error.to_string());
                            }
                        }
                    }
                    Err(reason) => {
                        if superseded && !was_cancelled {
                            // A newer generation or scene revision superseded this final run; the
                            // newer request owns the picture, so do not publish a stale failure.
                        } else {
                            self.finished =
                                if was_cancelled { Stage::Cancelled(cancelled) } else { Stage::Failed(reason) };
                        }
                        if !was_cancelled && self.shown.is_some() {
                            self.preview_active = false;
                        }
                        if self.live_pane && self.preview_mode == PreviewMode::Final {
                            self.preview_mode = PreviewMode::Interactive;
                            self.still_since = Some(Instant::now());
                        }
                    }
                }
            }
            Err(_) => {
                self.finished = Stage::Failed("the render thread stopped without an answer".to_owned());
                if self.shown.is_some() {
                    self.preview_active = false;
                }
            }
        }
        changed
    }

    /// Drains the running runs' mailboxes so the picture area shows progressive intermediate results
    /// (Y51): a full run's snapshots update the shown picture as they arrive (including a later run
    /// over a previous kept picture), and a draft run's snapshots update the camera preview. A
    /// cancelled run publishes nothing further, so Cancel stops the updates; the finished denoised
    /// picture replaces the last intermediate picture when the worker joins (Y52).
    fn take_running_snapshots(&mut self, state: &egui_wgpu::RenderState) -> bool {
        let mut changed = false;
        let draft = self
            .draft
            .as_ref()
            .filter(|job| !job.progress.outdated() && job.inner.is_none())
            .and_then(|job| job.snapshots.take().map(|snapshot| (snapshot, job.frame)));
        if let Some((snapshot, frame)) = draft {
            changed |= self.show_preview(&snapshot, state, frame);
        }
        let full = self
            .job
            .as_ref()
            .filter(|job| !job.progress.outdated() && job.inner.is_none())
            .and_then(|job| job.snapshots.take().map(|snapshot| (snapshot, job.frame)));
        if let Some((snapshot, frame)) = full
            && self.show(&snapshot, state, frame)
        {
            // The full run's first clean checkpoint replaces the cheap draft preview; until this
            // picture arrives the draft stays visible instead of blanking the room (Y54).
            self.preview_active = false;
            changed = true;
        }
        changed
    }

    /// What a run has taken so far: the numbers the status row prints while it moves.
    fn run_of(job: &Job) -> Run {
        let done = job.progress.done();
        let elapsed = job.started.elapsed();
        Run {
            width: job.width,
            height: job.height,
            done,
            total: job.total,
            elapsed,
            estimate: remaining(elapsed, done, job.total),
            inputs: job.inputs.clone(),
        }
    }

    /// Puts `snapshot` on the finished picture and returns whether the screen changed.
    fn show(&mut self, snapshot: &Snapshot, state: &egui_wgpu::RenderState, frame: PictureFrame) -> bool {
        let exposure = self.settings.exposure;
        let noise = self.noise_look();
        let grade = self.grade();
        put_picture(&mut self.shown, snapshot.image(), state, exposure, noise, grade, frame)
    }

    /// Puts the finished picture the current look asks for on the page, blended from the kept pair.
    fn show_finished(&mut self, state: &egui_wgpu::RenderState) -> bool {
        let (exposure, noise, grade) = (self.settings.exposure, self.noise_look(), self.grade());
        let Some(kept) = self.kept.as_ref() else { return false };
        let frame = kept.frame;
        let Ok(image) = r#final::blend(&kept.display_raw, &kept.display_filtered, noise.blend()) else {
            return false;
        };
        put_picture(&mut self.shown, &image, state, exposure, noise, grade, frame)
    }

    /// Puts `snapshot` on the draft preview and makes it the picture the page shows.
    fn show_preview(&mut self, snapshot: &Snapshot, state: &egui_wgpu::RenderState, frame: PictureFrame) -> bool {
        let (exposure, noise, grade) = (self.settings.exposure, self.noise_look(), self.grade());
        let changed = put_picture(&mut self.preview, snapshot.image(), state, exposure, noise, grade, frame);
        if changed {
            self.preview_active = true;
        }
        changed
    }

    /// Tones the pictures the place already has with the exposure the page now shows, and re-blends
    /// the finished picture when the Denoise look moved.
    ///
    /// This is what makes the exposure and the Denoise switch and strength live controls of the last
    /// image: no sample is traced, no file is written, and the picture the person looks at is the
    /// picture the next Save writes (Y6, Y23).
    fn retone(&mut self, state: &egui_wgpu::RenderState) -> bool {
        let exposure = self.settings.exposure;
        let noise = self.noise_look();
        let grade = self.grade();
        let mut changed = false;
        if let Some(shown) = self.shown.as_mut() {
            let exposure_changed = (shown.exposure - exposure).abs() > f32::EPSILON;
            let noise_changed = shown.noise != noise;
            let grade_changed = shown.grade != grade;
            if noise_changed {
                if let Some(kept) = self.kept.as_ref()
                    && let Ok(image) = r#final::blend(&kept.display_raw, &kept.display_filtered, noise.blend())
                {
                    shown.image = image;
                    shown.noise = noise;
                } else if self.kept.is_none() {
                    shown.noise = noise;
                }
            }
            if grade_changed {
                shown.grade = grade;
            }
            if exposure_changed || noise_changed || grade_changed {
                shown.exposure = exposure;
                write_picture(state, shown);
                changed = true;
            }
        }
        if let Some(shown) = self.preview.as_mut()
            && ((shown.exposure - exposure).abs() > f32::EPSILON || shown.grade != grade)
        {
            shown.exposure = exposure;
            shown.grade = grade;
            write_picture(state, shown);
            changed = true;
        }
        changed
    }

    /// Hands the textures back to the window's renderer, so a replaced picture leaves none behind.
    #[cfg(test)]
    pub(crate) fn release(&mut self, state: &egui_wgpu::RenderState) {
        for slot in [&mut self.shown, &mut self.preview] {
            if let Some(shown) = slot.take() {
                state.renderer.write().free_texture(&shown.id);
            }
        }
    }

    /// Creates the place's one persistent worker on first use, handing it any warmed tracer so
    /// drafts, progressive previews and final renders share the compiled pipelines and BVH (Y66).
    fn ensure_worker(&mut self, render_state: &egui_wgpu::RenderState) -> Result<&RenderWorker, String> {
        if self.worker.is_none() {
            let shared = WorkerShared::new();
            let warm = self.tracer.take();
            let warming = if warm.is_none() { self.warming.take() } else { None };
            let cache = crate::pipeline_cache::PipelineCacheStore::for_adapter(&render_state.adapter.get_info());
            let thread = spawn_worker(
                render_state.device.clone(),
                render_state.queue.clone(),
                Arc::clone(&shared),
                warm,
                warming,
                cache,
            )
            .map_err(|error| format!("the render worker could not be started: {error}"))?;
            self.worker = Some(RenderWorker { shared, thread: Some(thread) });
        }
        self.worker.as_ref().ok_or_else(|| "the render worker is unavailable".to_owned())
    }

    /// Starts a full run over `frame`, from `camera`, at `revision` as an explicit Final Render.
    ///
    /// The frame is cloned into the persistent worker: the person may keep editing while the image
    /// is drawn, and a render of a document that changed under it would be an image nobody asked
    /// for. The device is the window's own, borrowed for the run (ADR 0210). No file is named here:
    /// a run draws a picture and where it lands is the save's own act (Y12).
    pub(crate) fn start(
        &mut self,
        ctx: &eframe::egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        frame: impl Into<Arc<scene::SceneFrame>>,
        camera: scene::Camera,
        revision: u64,
    ) -> Result<(), String> {
        let frame = frame.into();
        if self.job.is_some() {
            return Err("a render is already running".to_owned());
        }
        self.started = true;
        self.pending = None;
        self.draft_due = None;
        self.draft_pending = false;
        self.still_since = None;
        if let Some(draft) = &self.draft {
            draft.progress.cancel();
        }
        // A running full render shows its own progressive pictures; the camera draft stays on
        // screen until the first full checkpoint replaces it, so starting the run never blanks the
        // picture (Y51, Y52, Y54). A place with no draft keeps whatever finished plate it holds.
        self.preview_active = self.preview_active && self.preview.is_some();
        let Some(render_state) = render_state else {
            return Err("this machine has no device to render with".to_owned());
        };
        self.normalize_camera_frame();
        let plan = match self.pending_plan.take() {
            Some(plan) => plan,
            None => self.plan(camera, None),
        }?;
        let request = plan.request;
        let (output_width, output_height) = plan.output_size();
        let inner = plan.inner.map(|(x, y, rect)| [x, y, rect.width, rect.height]);
        let picture_frame = match plan.inner {
            Some((_, _, rect)) => PictureFrame {
                x: rect.x,
                y: rect.y,
                width: rect.width,
                height: rect.height,
                frame_width: request.frame_width(),
                frame_height: request.frame_height(),
            },
            None => PictureFrame::full(request.frame_width(), request.frame_height()),
        };
        // The page speaks percent of a white room and the render speaks linear radiance: the one
        // place the two vocabularies meet is here.
        let settings = self.render_settings(request)?;
        let area = match self.settings.area {
            ui::render_page::RenderArea::Full => "full",
            ui::render_page::RenderArea::Crop => "crop",
            ui::render_page::RenderArea::Region => "region",
        };
        let region =
            (self.settings.area == ui::render_page::RenderArea::Region).then_some(self.settings.region).flatten();
        let camera_kind = if self.free_camera.is_some() {
            "free"
        } else {
            match self.camera_choice {
                Some(CameraChoice::Camera(_)) => "scene",
                Some(CameraChoice::View) => "view",
                None => "scene",
            }
        };
        let environment = self
            .environment_key
            .as_ref()
            .map(|(_, environment)| environment.clone())
            .unwrap_or(model::Environment::None);
        let device = device_metadata(render_state);
        let metadata = crate::cli::render::metadata_of(crate::cli::render::MetadataRequest {
            settings: &settings,
            samples_taken: request.samples(),
            format: r#final::Format::Png8,
            look: &self.grade(),
            camera,
            camera_kind,
            environment: &environment,
            plan: &plan,
            area,
            region,
            revision,
            device,
        });
        let trace = self
            .pending_trace
            .take()
            .unwrap_or(SceneTrace { camera, frame: FrameStamp { revision, ..FrameStamp::default() } });
        let inputs = RenderInputs::of(&self.settings, trace, &environment);
        let light_ids = self.light_ids.clone();
        let revisions = self.pending_revisions.take().unwrap_or_else(|| r#final::Revisions::at(revision));
        let worker = self.ensure_worker(render_state)?;
        let Some((generation, freshness)) = worker.shared.begin(WorkKind::Final, revision) else {
            return Err("the render worker refused the request".to_owned());
        };
        let progress = Arc::new(Progress::tagged(request.samples(), generation, revision, freshness.clone()));
        let snapshots = Arc::new(Snapshots::tagged(generation, revision, freshness));
        let slot = JobSlot::new();
        worker.shared.submit(Tagged {
            generation,
            revision,
            kind: WorkKind::Final,
            progress: Arc::clone(&progress),
            payload: WorkRequest {
                frame: Arc::clone(&frame),
                camera,
                revisions,
                light_ids,
                settings,
                snapshots: Arc::clone(&snapshots),
                slot: Arc::clone(&slot),
                ctx: ctx.clone(),
            },
        });
        self.finished = Stage::Idle;
        self.saved = None;
        self.preview_mode = PreviewMode::Final;
        self.job = Some(Job {
            progress,
            snapshots,
            thread: slot,
            kind: WorkKind::Final,
            width: output_width,
            height: output_height,
            total: request.samples(),
            started: Instant::now(),
            inner,
            frame: picture_frame,
            metadata,
            inputs,
        });
        Ok(())
    }

    /// Starts a short preview of a moving camera at the adaptive side and sample count (Y43, Y66, Y68).
    fn start_preview(&mut self, setup: PreviewStart<'_>) -> Result<(), String> {
        let PreviewStart { kind, ctx, render_state, frame, camera, revision } = setup;
        // Whether the first preview starts or has no device, the pane does not ask again every
        // frame; `start` already marks the same flag for a full run (U219, Y64).
        self.started = true;
        if self.mode != PictureMode::Camera {
            return Ok(());
        }
        if self.draft.is_some() {
            self.draft_pending = true;
            return Ok(());
        }
        let Some(render_state) = render_state else {
            if kind == WorkKind::Progressive {
                self.preview_mode = PreviewMode::Interactive;
                self.still_since = Some(Instant::now());
            }
            return Err("this machine has no device to preview with".to_owned());
        };
        if kind == WorkKind::Progressive && self.worker.as_ref().is_some_and(|worker| worker.shared.final_busy()) {
            self.preview_mode = PreviewMode::Interactive;
            self.still_since = Some(Instant::now());
            return Ok(());
        }
        self.normalize_camera_frame();
        let long_side = self.preview_long_side(kind);
        let samples = self.preview_sample_count(kind);
        let (width, height) = draft_size_for(self.settings.width, self.settings.height, long_side);
        let picture_frame = PictureFrame::full(self.settings.width.max(1), self.settings.height.max(1));
        let request = r#final::Request::new(width, height, samples).map_err(|error| error.to_string())?;
        let settings = self
            .preview_settings(kind, request)?
            .with_batch_target(preview_batch_target(kind, self.settings.performance));
        let metadata =
            RenderMetadata::from_settings(&settings, request.samples(), r#final::Format::Png8, &self.grade());
        let revisions = self.pending_revisions.take().unwrap_or_else(|| r#final::Revisions::at(revision));
        let worker = match self.ensure_worker(render_state) {
            Ok(worker) => worker,
            Err(error) => {
                if kind == WorkKind::Progressive {
                    self.preview_mode = PreviewMode::Interactive;
                    self.still_since = Some(Instant::now());
                }
                return Err(error);
            }
        };
        let Some((generation, freshness)) = worker.shared.begin(kind, revision) else {
            if kind == WorkKind::Progressive {
                self.preview_mode = PreviewMode::Interactive;
                self.still_since = Some(Instant::now());
            }
            return Ok(());
        };
        let progress = Arc::new(Progress::tagged(request.samples(), generation, revision, freshness.clone()));
        let snapshots = Arc::new(Snapshots::tagged(generation, revision, freshness));
        let slot = JobSlot::new();
        worker.shared.submit(Tagged {
            generation,
            revision,
            kind,
            progress: Arc::clone(&progress),
            payload: WorkRequest {
                frame,
                camera,
                revisions,
                light_ids: r#final::LightIds::default(),
                settings,
                snapshots: Arc::clone(&snapshots),
                slot: Arc::clone(&slot),
                ctx: ctx.clone(),
            },
        });
        if kind == WorkKind::Progressive {
            self.preview_mode = PreviewMode::Progressive;
        } else {
            self.preview_mode = PreviewMode::Interactive;
        }
        self.draft = Some(Job {
            progress,
            snapshots,
            thread: slot,
            kind,
            width: request.width(),
            height: request.height(),
            total: request.samples(),
            started: Instant::now(),
            inner: None,
            frame: picture_frame,
            metadata,
            inputs: RenderInputs::of(
                &self.settings,
                SceneTrace { camera, frame: FrameStamp { revision, ..FrameStamp::default() } },
                &model::Environment::None,
            ),
        });
        Ok(())
    }

    /// Starts the short draft preview of a moving camera, at the adaptive interactive side (Y68).
    ///
    /// The draft keeps the final picture's aspect and exposure but asks for a tiny image and a few
    /// samples, so a person turning the camera sees where the room and the light went before the
    /// full plate lands (U167). It never replaces the finished image the place keeps for Save.
    pub(crate) fn start_draft(
        &mut self,
        ctx: &eframe::egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        frame: impl Into<Arc<scene::SceneFrame>>,
        camera: scene::Camera,
        revision: u64,
    ) -> Result<(), String> {
        self.start_preview(PreviewStart {
            kind: WorkKind::Interactive,
            ctx,
            render_state,
            frame: frame.into(),
            camera,
            revision,
        })
    }

    /// Starts the Progressive Preview after stillness in a live pane: adaptive 480–960 px,
    /// accumulating raw samples within its bounded time budget (Y66, Y68).
    pub(crate) fn start_progressive(
        &mut self,
        ctx: &eframe::egui::Context,
        render_state: Option<&egui_wgpu::RenderState>,
        frame: impl Into<Arc<scene::SceneFrame>>,
        camera: scene::Camera,
        revision: u64,
    ) -> Result<(), String> {
        self.start_preview(PreviewStart {
            kind: WorkKind::Progressive,
            ctx,
            render_state,
            frame: frame.into(),
            camera,
            revision,
        })
    }

    /// The overlay preview's effective long side, sample count and progressive time budget (Y69).
    #[cfg(test)]
    fn overlay_preview_plan(&self, kind: WorkKind) -> (u32, u32, f32) {
        (self.preview_long_side(kind), self.preview_sample_count(kind), self.overlay_progressive_budget())
    }

    /// Waits for the run in flight to answer and takes its last picture, which a headless test does
    /// instead of drawing frames.
    #[cfg(test)]
    pub(crate) fn wait(&mut self, ctx: &eframe::egui::Context, render_state: Option<&egui_wgpu::RenderState>) {
        // A test has no frames to wait for: the run's own end is the wait, and one poll takes the
        // answer and the finished picture together.
        while self.job.as_ref().is_some_and(|job| !job.thread.is_finished())
            || self.draft.as_ref().is_some_and(|job| !job.thread.is_finished())
        {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.poll(ctx, render_state);
    }
}

/// Gives the chosen path the extension the selected image format writes (U219): PNG keeps `.png`
/// and TIFF becomes `.tif`; a path with the right extension is left exactly as the person typed it.
fn path_with_format(path: std::path::PathBuf, format: ui::render_page::SaveFormat) -> std::path::PathBuf {
    let wanted = format.extension();
    let matches = path.extension().and_then(|extension| extension.to_str()).is_some_and(|extension| {
        let lower = extension.to_ascii_lowercase();
        lower == wanted || (wanted == "tif" && lower == "tiff")
    });
    if matches { path } else { path.with_extension(wanted) }
}

/// The largest long side of an interactive camera draft, in pixels (Y43); its adaptive range is
/// 320–480 px (Y68).
const DRAFT_LONG_SIDE: u32 = 480;

/// The smallest long side of an adaptive interactive preview, in pixels (Y68).
const INTERACTIVE_MIN_LONG_SIDE: u32 = 320;

/// The largest long side of an adaptive interactive preview, in pixels (Y68).
const INTERACTIVE_MAX_LONG_SIDE: u32 = 480;

/// The samples an interactive camera draft takes: one sample at 320–480 px with the cheap raw
/// pass keeps a moving camera responsive while shapes and lit sides stay readable (Y68).
const DRAFT_SAMPLES: u32 = 1;

/// The pixel size of a preview at `long_side` with the final image's aspect.
fn draft_size_for(width: u32, height: u32, long_side: u32) -> (u32, u32) {
    let width = width.max(r#final::MIN_SIDE);
    let height = height.max(r#final::MIN_SIDE);
    let longest = width.max(height);
    if longest <= long_side {
        return (width, height);
    }
    let scale = long_side as f64 / f64::from(longest);
    let scaled =
        |side: u32| -> u32 { ((f64::from(side) * scale).round() as u32).clamp(r#final::MIN_SIDE, r#final::MAX_SIDE) };
    (scaled(width), scaled(height))
}

/// Orbit sensitivity in radians per screen point, the viewport's own.
const ORBIT_RADIANS_PER_POINT: f64 = 0.008;

/// Zoom sensitivity per scroll point, the viewport's fine share.
const ZOOM_PER_SCROLL_POINT: f64 = 0.004;

/// How long the interactive picture holds before a settled camera redraws the full quality picture
/// (Y43, Y54): long enough that the last pointer samples land in one camera, short enough that
/// letting go settles at once rather than a second later.
const FULL_REDRAW_DELAY: Duration = Duration::from_millis(300);

/// How long a live pane stays still before Interactive Preview promotes to Progressive Preview
/// (Y66): 800 ms is inside the 600–1000 ms band, short enough to feel responsive and long enough
/// that a paused hand does not start extra work mid-gesture.
const PROGRESSIVE_DELAY: Duration = Duration::from_millis(800);

/// The balanced starting long side of a Progressive Preview, in pixels (Y66, Y68): inside the
/// adaptive 480–960 px range.
const PROGRESSIVE_LONG_SIDE: u32 = 640;

/// The smallest long side of an adaptive Progressive Preview, in pixels (Y68).
const PROGRESSIVE_MIN_LONG_SIDE: u32 = 480;

/// The largest long side of an adaptive Progressive Preview, in pixels (Y68).
const PROGRESSIVE_MAX_LONG_SIDE: u32 = 960;

/// The samples one Progressive Preview may accumulate while the camera stays still (Y66, Y68):
/// more than the 1-sample interactive draft so the still frame cleans up, far fewer than an
/// explicit final render.
const PROGRESSIVE_SAMPLES: u32 = 16;

/// The bounded wall-clock GPU budget of one Progressive Preview, in seconds (Y68): the run stops
/// on the last whole sample before this budget is exceeded and keeps the accumulated picture.
const PROGRESSIVE_TIME_BUDGET_SECONDS: f32 = 2.0;

/// The preview budget of a performance mode, in milliseconds per preview sample (Y68): the old
/// 15/10/2 FPS targets from the research note, expressed as the wall time one preview may take
/// before its adaptive resolution shrinks.
const fn preview_budget(mode: PerformanceMode) -> Duration {
    match mode {
        PerformanceMode::Interactive => Duration::from_millis(66),
        PerformanceMode::Balanced => Duration::from_millis(100),
        PerformanceMode::Maximum => Duration::from_millis(500),
    }
}

/// Adapts one preview kind's long side inside `min..=max` from the measured per-sample time.
///
/// A sample within 0.75–1.5× of the mode's budget leaves the resolution unchanged (a dead band
/// keeps it from oscillating); faster grows and slower shrinks by the square root of the time
/// ratio, quantised to the 8 px workgroup and clamped to the kind's band (Y68).
fn adapt_preview_side(current: u32, elapsed: Duration, samples: u32, budget: Duration, min: u32, max: u32) -> u32 {
    let current = current.clamp(min, max);
    let samples = samples.max(1);
    let per_sample_ms = elapsed.as_secs_f64() * 1000.0 / f64::from(samples);
    let budget_ms = budget.as_secs_f64() * 1000.0;
    if !per_sample_ms.is_finite() || per_sample_ms <= 0.0 || !budget_ms.is_finite() || budget_ms <= 0.0 {
        return current;
    }
    let ratio = per_sample_ms / budget_ms;
    if (0.75..=1.5).contains(&ratio) {
        return current;
    }
    let factor = (1.0 / ratio).clamp(0.25, 4.0).sqrt();
    let wanted = (f64::from(current) * factor).round().clamp(f64::from(min), f64::from(max)) as u32;
    let quantised = min.saturating_add(wanted.saturating_sub(min).div_ceil(8).saturating_mul(8));
    quantised.clamp(min, max)
}

/// The samples a preview of `kind` asks for: one interactive sample, or the Progressive Preview's
/// bounded accumulation cap (Y68).
const fn preview_samples(kind: WorkKind) -> u32 {
    match kind {
        WorkKind::Interactive => DRAFT_SAMPLES,
        WorkKind::Progressive => PROGRESSIVE_SAMPLES,
        WorkKind::Final => 1,
    }
}

/// The GPU batch target of one preview kind under the performance mode (Y68, Y70): Y70's mode
/// targets are preserved — Interactive 8 ms, Progressive/Balanced 16 ms, Final 256 ms — while the
/// performance mode selects the preview policy: Interactive mode keeps every preview at the 8 ms
/// interactive band, Balanced keeps the mode-kind targets (8 ms interactive / 16 ms progressive),
/// and Maximum uses the 256 ms throughput band for previews. Final Render always uses its own
/// 256 ms final target and full quality regardless of this mode.
const fn preview_batch_target(kind: WorkKind, mode: PerformanceMode) -> Duration {
    match (kind, mode) {
        (WorkKind::Final, _) => r#final::FINAL_BATCH_TARGET,
        (_, PerformanceMode::Maximum) => r#final::FINAL_BATCH_TARGET,
        (_, PerformanceMode::Interactive) => r#final::INTERACTIVE_BATCH_TARGET,
        (WorkKind::Interactive, PerformanceMode::Balanced) => r#final::INTERACTIVE_BATCH_TARGET,
        (WorkKind::Progressive, PerformanceMode::Balanced) => r#final::PROGRESSIVE_BATCH_TARGET,
    }
}

/// The longest estimate the status row prints: a day.
///
/// Longer than that is a number no person acts on — a run that would take a week is answered by
/// stopping it — and a clock that big is a computation that overflowed rather than an estimate.
const LONGEST_ESTIMATE: Duration = Duration::from_secs(24 * 60 * 60);

/// How much longer a run of `total` samples needs, from the samples it has taken and the time it
/// spent on them; `None` before the first sample, because a duration with no sample behind it is a
/// guess, and `None` for an estimate past [`LONGEST_ESTIMATE`], which is not one either.
fn remaining(elapsed: Duration, done: u32, total: u32) -> Option<Duration> {
    if done == 0 || done >= total {
        return None;
    }
    let left = f64::from(total - done) / f64::from(done);
    let seconds = elapsed.as_secs_f64() * left;
    // A clock that cannot be printed is no estimate: a hostile duration becomes `None`, never a panic
    // (`AGENTS.md` §4.4).
    if !seconds.is_finite() || seconds > LONGEST_ESTIMATE.as_secs_f64() {
        return None;
    }
    Duration::try_from_secs_f64(seconds.max(0.0)).ok()
}

/// The texture a picture of this size is drawn through.
///
/// `Rgba8Unorm` is the format `register_native_texture` takes: the transfer function has already run
/// on the host (`Image::to_rgba8`), so the texture carries display values and the interface samples
/// them as they are — the same contract the viewport's own target has.
fn picture_texture(state: &egui_wgpu::RenderState, width: u32, height: u32) -> wgpu::Texture {
    state.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Z3L render place picture"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Puts `snapshot` into `slot`, reusing the texture when the size is unchanged, and returns whether
/// the slot now holds a picture.
#[allow(clippy::too_many_arguments)]
fn put_picture(
    slot: &mut Option<Shown>,
    image: &Image,
    state: &egui_wgpu::RenderState,
    exposure: f32,
    noise: NoiseLook,
    grade: Grade,
    frame: PictureFrame,
) -> bool {
    let size = [image.width(), image.height()];
    if size[0] == 0 || size[1] == 0 {
        return false;
    }
    if slot.as_ref().is_none_or(|shown| shown.size != size) {
        if let Some(old) = slot.take() {
            state.renderer.write().free_texture(&old.id);
        }
        let texture = picture_texture(state, size[0], size[1]);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let id = state.renderer.write().register_native_texture(&state.device, &view, wgpu::FilterMode::Linear);
        *slot = Some(Shown { image: image.clone(), texture, id, size, exposure, noise, grade, frame });
    } else if let Some(shown) = slot.as_mut() {
        shown.image = image.clone();
        shown.exposure = exposure;
        shown.noise = noise;
        shown.grade = grade;
        shown.frame = frame;
    }
    if let Some(shown) = slot.as_ref() {
        write_picture(state, shown);
    }
    true
}

/// Writes `shown`'s radiance into its texture, through the curve the file is written with.
fn write_picture(state: &egui_wgpu::RenderState, shown: &Shown) {
    let [width, height] = shown.size;
    let pixels = shown.image.to_rgba8_with(shown.exposure, &shown.grade);
    state.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &shown.texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &pixels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: Some(height) },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// A test stand-in for the persistent worker's completion slot (Y66).
    fn test_thread(f: impl FnOnce() -> RunOutcome + Send + 'static) -> Arc<JobSlot> {
        let slot = JobSlot::new();
        let answer = Arc::clone(&slot);
        let _ = std::thread::Builder::new().name("z3l-test-job".to_owned()).spawn(move || {
            let outcome = f();
            answer.complete(outcome);
        });
        slot
    }

    /// A completion slot already answered (Y66).
    fn ready_thread(outcome: RunOutcome) -> Arc<JobSlot> {
        let slot = JobSlot::new();
        slot.complete(outcome);
        slot
    }

    impl RenderPlace {
        /// Installs a running placeholder job that stays alive until cancelled, so tests of the
        /// poll/repaint and live-pane paths need no GPU or real trace (Y64).
        pub(crate) fn hold_test_job(&mut self) {
            let progress = Arc::new(Progress::new(100));
            let snapshots = Arc::new(Snapshots::new());
            let worker = Arc::clone(&progress);
            let thread = test_thread(move || {
                while !worker.cancelled() {
                    std::thread::sleep(Duration::from_millis(2));
                }
                (Err("the test render was cancelled".to_owned()), None)
            });
            self.job = Some(Job {
                progress,
                snapshots,
                thread,
                kind: WorkKind::Final,
                width: 8,
                height: 8,
                total: 100,
                started: Instant::now(),
                inner: None,
                frame: PictureFrame::full(8, 8),
                metadata: test_metadata(),
                inputs: test_inputs(),
            });
        }
    }

    impl RenderPlace {
        /// Installs a running placeholder draft that stays alive until cancelled, for timer tests.
        pub(crate) fn hold_test_draft(&mut self) {
            let progress = Arc::new(Progress::new(4));
            let snapshots = Arc::new(Snapshots::new());
            let worker = Arc::clone(&progress);
            let thread = test_thread(move || {
                while !worker.cancelled() {
                    std::thread::sleep(Duration::from_millis(2));
                }
                (Err("the test draft was cancelled".to_owned()), None)
            });
            self.draft = Some(Job {
                progress,
                snapshots,
                thread,
                kind: WorkKind::Interactive,
                width: 8,
                height: 8,
                total: 4,
                started: Instant::now(),
                inner: None,
                frame: PictureFrame::full(8, 8),
                metadata: test_metadata(),
                inputs: test_inputs(),
            });
        }
    }

    #[test]
    fn a_running_render_polls_at_the_progress_and_draft_cadence_not_full_rate() {
        // Y64: progress/final preview at 5–10 Hz (100 ms timer) and live draft at 10–15 Hz
        // (80 ms timer); new snapshots/finished runs still notify immediately by returning changed.
        let delays = Arc::new(std::sync::Mutex::new(Vec::<Duration>::new()));
        let sink = Arc::clone(&delays);
        let ctx = eframe::egui::Context::default();
        ctx.set_request_repaint_callback(move |info| {
            sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(info.delay);
        });
        let mut place = RenderPlace::live_pane();
        place.hold_test_job();
        assert!(!place.poll(&ctx, None), "a running job is not a change");
        {
            let seen = delays.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            assert!(seen.contains(&Duration::from_millis(100)), "the full-run poll timer is 100 ms: {seen:?}");
            assert!(seen.iter().all(|delay| !delay.is_zero()), "no immediate repaint is requested: {seen:?}");
        }
        place.cancel();
        place.wait(&ctx, None);
        delays.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        place.hold_test_draft();
        assert!(!place.poll(&ctx, None), "a running draft is not a change");
        {
            let seen = delays.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            assert!(seen.contains(&Duration::from_millis(80)), "the draft poll timer is 80 ms: {seen:?}");
            assert!(seen.iter().all(|delay| !delay.is_zero()), "draft polling requests no immediate repaint: {seen:?}");
        }
        if let Some(draft) = &place.draft {
            draft.progress.cancel();
        }
        while place.draft.as_ref().is_some_and(|draft| !draft.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        place.poll(&ctx, None);
    }

    #[test]
    fn a_live_pane_keeps_a_light_draft_and_never_schedules_a_settled_full_run() {
        // Y64: in a live pane a camera move cancels a running heavy full render and asks only for
        // the cheap draft; the settle never schedules another full run, so repeated moves and
        // settles cannot recreate the z3l-final-render worker.
        let mut place = RenderPlace::live_pane();
        hold(&mut place);
        let pinned = scene::Camera::new(geom::DVec3::ZERO, 2_000.0).expect("a camera");
        place.orbit(pinned, 20.0, 5.0);
        assert!(place.has_pending_draft(), "the camera move asks for the light draft");
        place.settle_camera();
        place.settle_zoom();
        assert!(!place.has_pending_re_render(), "the live pane's settle schedules no heavy redraw");
        assert!(!place.take_due_re_render(Instant::now() + Duration::from_secs(10)));

        // A heavy full run started explicitly is cancelled at a camera move, and the repeated
        // settle events that follow still schedule no replacement heavy run.
        place.hold_test_job();
        assert!(place.is_running());
        place.orbit(place.camera_for(pinned), 4.0, 2.0);
        assert!(
            place.job.as_ref().is_some_and(|job| job.progress.cancelled()),
            "the camera move cancels the running full run"
        );
        for _ in 0..5 {
            place.settle_camera();
            place.settle_zoom();
            assert!(!place.has_pending_re_render(), "no settle restarts the heavy full run");
        }
        assert!(place.has_pending_draft(), "only the light draft is waiting for the worker to answer");
        assert!(!place.take_due_draft(Instant::now()), "the cancelled worker still holds the tracer");
        let ctx = eframe::egui::Context::default();
        place.cancel();
        place.wait(&ctx, None);
        assert!(!place.is_running(), "the cancelled full job is joined, not restarted");
        assert!(place.take_due_draft(Instant::now()), "the light draft is due once the tracer returns");
    }

    #[test]
    fn a_live_pane_first_preview_uses_the_draft_path_and_marks_the_pane_started() {
        // Y64: the live pane opens in Camera mode; its automatic first picture is the cheap draft
        // (the main loop calls start_draft_on), and a start attempt consumes the first flag once
        // even on a machine with no adapter, so no heavy run is auto-started or retried forever.
        let mut place = RenderPlace::live_pane();
        assert!(place.needs_first_render(), "a fresh pane asks for its first preview once");
        assert_eq!(place.mode(), PictureMode::Camera);
        let (frame, camera) = fixture();
        let ctx = eframe::egui::Context::default();
        let error = place.start_draft(&ctx, None, frame, camera, 1).expect_err("no device refuses a preview");
        assert!(error.contains("device"), "{error}");
        assert!(!place.needs_first_render(), "the first preview attempt is consumed once");
        assert!(!place.is_running(), "the draft path starts no heavy full render");
    }

    #[test]
    fn a_due_draft_and_a_due_full_redraw_wait_for_the_worker_holding_the_tracer() {
        // Y43: one tracer travels between workers; neither the due draft nor the due full redraw
        // starts a second compile while another worker still holds it.
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;
        place.draft_due = Some(Instant::now());
        let image = Image::new(8, 8).expect("a small image");
        let pictures = r#final::Pictures::new(image.clone(), image.clone(), 1).expect("one size");
        let pictures_again = pictures.clone();
        let progress = Arc::new(Progress::new(1));
        let snapshots = Arc::new(Snapshots::new());
        let thread = ready_thread((Ok(pictures), None));
        place.job = Some(Job {
            progress,
            snapshots,
            thread,
            kind: WorkKind::Final,
            width: 8,
            height: 8,
            total: 1,
            started: Instant::now(),
            inner: None,
            frame: PictureFrame::full(8, 8),
            metadata: test_metadata(),
            inputs: test_inputs(),
        });
        let due = Instant::now() + Duration::from_secs(1);
        assert!(place.has_pending_draft());
        assert!(!place.take_due_draft(due), "the draft waits for the running job to hand back the tracer");
        assert!(place.has_pending_draft(), "the due draft stays pending");
        while place.job.as_ref().is_some_and(|job| !job.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = place.take_finished(None);
        assert!(place.job.is_none());
        assert!(place.take_due_draft(due), "once the job is joined the due draft starts");

        // A full redraw due while a draft is running cancels that draft and waits for it to
        // release the tracer before it starts.
        let mut place = RenderPlace::new();
        let pinned = scene::Camera::new(geom::DVec3::ZERO, 2_000.0).expect("a camera");
        hold(&mut place);
        place.orbit(pinned, 20.0, 5.0);
        let settled = Instant::now();
        place.settle_camera();
        let progress = Arc::new(Progress::new(1));
        let snapshots = Arc::new(Snapshots::new());
        let thread = ready_thread((Ok(pictures_again), None));
        place.draft = Some(Job {
            progress,
            snapshots,
            thread,
            kind: WorkKind::Interactive,
            width: 8,
            height: 8,
            total: 1,
            started: Instant::now(),
            inner: None,
            frame: PictureFrame::full(8, 8),
            metadata: test_metadata(),
            inputs: test_inputs(),
        });
        let due = settled + FULL_REDRAW_DELAY + Duration::from_millis(1);
        assert!(place.has_pending_re_render());
        assert!(!place.take_due_re_render(due), "the full redraw waits for the draft to release the tracer");
        assert!(place.draft.as_ref().is_some_and(|draft| draft.progress.cancelled()), "the draft is cancelled");
        assert!(place.has_pending_re_render(), "and the redraw stays due");
        while place.draft.as_ref().is_some_and(|draft| !draft.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let ctx = eframe::egui::Context::default();
        place.poll(&ctx, None);
        assert!(place.draft.is_none());
        assert!(place.take_due_re_render(due), "once the draft is joined the full redraw is taken");
        assert!(!place.has_pending_re_render());
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_warm_tracer_is_stored_and_used_by_the_first_draft() {
        // Y43: the first render starts with the tracer compiled on the background warm thread; the
        // worker joins a warm-up still in flight and hands the tracer back for the next run.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to warm the final tracer on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;
        place.settings.width = 64;
        place.settings.height = 48;
        place.warm(Some(&state));
        assert!(place.warming.is_some(), "the warm-up starts on a background thread");
        place.start_draft(&ctx, Some(&state), frame, camera, 1).expect("the draft starts");
        assert!(place.warming.is_none(), "the worker took the warm-up handle");
        while place.draft.as_ref().is_some_and(|job| !job.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        place.poll(&ctx, Some(&state));
        assert!(place.has_tracer(), "the persistent worker kept the warmed tracer for the next run");
        assert!(place.picture().is_some(), "and published its interactive picture");
        place.release(&state);
    }

    #[test]
    fn starting_a_full_run_only_keeps_a_preview_that_really_exists() {
        // Y54: a real draft stays visible until the full run's first clean checkpoint replaces it;
        // a stale preview flag with no picture behind it is dropped instead of claiming a picture.
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.preview_active = true;
        let error = place.start(&ctx, None, frame, camera, 1).expect_err("no device refuses the thread");
        assert!(error.contains("device"), "{error}");
        assert!(!place.preview_active, "a preview flag without a picture is cleared");
    }

    #[test]
    fn save_writes_the_chosen_format_and_keeps_the_path_and_environment_picker_draft() {
        // U219: the Save section's format selects PNG, PNG16 or TIFF16, and the extension follows
        // the chosen format while the last path is kept for the field; the environment picker
        // stores its path in the draft without applying it.
        let directory = testkit::scratch_dir("render-save-format");
        let mut place = RenderPlace::new();
        hold(&mut place);
        place.settings.save_format = ui::render_page::SaveFormat::Png16;
        let png = directory.join("plate.png");
        assert!(place.save(png.clone()));
        assert!(png.is_file(), "the PNG16 file is written");
        assert_eq!(place.settings.save_path, png.display().to_string());
        place.settings.save_format = ui::render_page::SaveFormat::Tiff16;
        assert!(place.save(png.clone()));
        let tiff = directory.join("plate.tif");
        assert!(tiff.is_file(), "the TIFF16 file takes the .tif extension");
        assert!(matches!(place.saved.as_ref(), Some(Saved::Written(path)) if *path == tiff));
        place.set_environment_path("studio.hdr");
        assert_eq!(place.settings.environment.mode, ui::render_page::EnvironmentMode::Hdri);
        assert_eq!(place.settings.environment.path, "studio.hdr");
        place.settings.environment.sync(&model::Environment::None);
        assert_eq!(place.settings.environment.path, "studio.hdr", "a picker choice survives the document sync");
    }

    #[test]
    fn the_environment_map_is_cached_until_its_path_or_setting_moves() {
        // Y43: a camera move repeats the draft with the same scene and environment; it must not
        // read and parse the HDRI picture again on every pointer frame.
        let directory = testkit::scratch_dir("render-environment-cache");
        let scene = directory.join("room.z3l");
        let hdr = directory.join("studio.hdr");
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        bytes.extend_from_slice(&[128, 0, 0, 129, 0, 128, 0, 128]);
        std::fs::write(&hdr, &bytes).expect("a small HDRI");
        let environment =
            model::Environment::hdri("studio.hdr", units::Degrees::ZERO, 1.0).expect("the environment setting");
        let mut place = RenderPlace::new();
        place.prepare_environment(Some(&scene), &environment).expect("the map loads once");
        assert!(place.environment_map.is_some());
        std::fs::remove_file(&hdr).expect("the map leaves the disk");
        place
            .prepare_environment(Some(&scene), &environment)
            .expect("the cached map is reused without reading the disk");
        let turned = model::Environment::hdri("studio.hdr", units::Degrees::from_millidegrees(90_000), 1.0)
            .expect("a turned environment");
        assert!(place.prepare_environment(Some(&scene), &turned).is_err(), "a changed setting asks for the file again");
    }

    #[test]
    fn global_light_starts_off_and_reaches_the_render_settings() {
        let mut place = RenderPlace::new();
        assert!(!place.settings.global_light, "global light is off out of the box");
        let request = r#final::Request::new(64, 64, 1).expect("a request");
        assert!(!place.render_settings(request).expect("a setting").global_light());
        place.settings.global_light = true;
        assert!(place.render_settings(request).expect("a setting").global_light());
        assert!(place.draft_settings(request).expect("a draft setting").global_light());
    }

    #[test]
    fn the_volume_starts_off_and_reaches_preview_and_final_settings() {
        let mut place = RenderPlace::new();
        assert!(!place.settings.volume_enabled, "the volume is off out of the box");
        let request = r#final::Request::new(64, 64, 1).expect("a request");
        assert!(!place.render_settings(request).expect("a setting").volume().enabled());
        place.settings.volume_enabled = true;
        place.settings.volume_density = 0.25;
        place.settings.volume_color = [0.8, 0.9, 1.0];
        place.settings.volume_brightness = 150.0;
        place.settings.volume_anisotropy = 30.0;
        place.settings.volume_noise_scale = 1.25;
        place.settings.volume_band_depth = 60.0;
        place.settings.volume_falloff = 9.0;
        place.settings.volume_emitters = false;
        place.settings.volume_environment = false;
        let full = place.render_settings(request).expect("a setting");
        assert!(full.volume().enabled());
        assert_eq!(full.volume().density(), 0.25);
        assert_eq!(full.volume().color(), [0.8, 0.9, 1.0]);
        assert_eq!(full.volume().brightness(), 1.5);
        assert_eq!(full.volume().anisotropy(), 0.3);
        assert_eq!(full.volume().noise_scale(), 1.25);
        assert_eq!(full.volume().band_depth(), 0.6);
        assert_eq!(full.volume().falloff(), 9.0);
        assert!(!full.volume().emitters() && !full.volume().environment(), "the world gates reach the tracer");
        assert!(place.draft_settings(request).expect("a draft setting").volume().enabled());
        assert!(place.preview_settings(WorkKind::Interactive, request).expect("a preview setting").volume().enabled());
        assert!(place.preview_settings(WorkKind::Progressive, request).expect("a preview setting").volume().enabled());
    }

    #[test]
    fn bounces_and_sample_clamp_reach_the_render_and_draft_settings() {
        let mut place = RenderPlace::new();
        let request = r#final::Request::new(48, 32, 8).expect("a request");
        let draft = place.render_settings(request).expect("a setting");
        assert_eq!(draft.bounces(), r#final::DEFAULT_BOUNCES);
        assert_eq!(draft.sample_clamp(), 0.0);
        assert_eq!(draft.effective_sample_clamp(), r#final::MAX_SAMPLE_CLAMP);
        place.settings.bounces = 6;
        place.settings.sample_clamp = 25.0;
        let full = place.render_settings(request).expect("a setting");
        assert_eq!(full.bounces(), 6);
        assert_eq!(full.effective_sample_clamp(), 25.0);
        let draft = place.draft_settings(request).expect("a draft setting");
        assert_eq!(draft.bounces(), 6, "a camera draft uses the chosen depth too");
        assert_eq!(draft.effective_sample_clamp(), 25.0);
    }

    #[test]
    fn a_place_starts_with_the_draft_and_nothing_to_save() {
        let mut place = RenderPlace::new();
        assert!(!place.is_running());
        assert_eq!(place.stage(), Stage::Idle);
        let bounds = RenderPlace::bounds();
        assert_eq!(bounds.min_side, r#final::MIN_SIDE);
        assert_eq!(bounds.max_pixels, r#final::MAX_PIXELS);
        assert!(bounds.max_side >= 2480, "A4 at 300 dpi fits the cap");
        assert!(place.picture().is_none(), "a place that has not drawn anything shows no picture");
        assert!(place.kept.is_none(), "and holds no image to save");
        assert!(place.saved.as_ref().is_none(), "nothing was saved yet");
        // A save before a run is not a run: it is a sentence and the place stays as it was.
        let path = testkit::scratch_dir("render-place-nothing").join("plate.png");
        assert!(place.save(path.clone()), "a refused save asks for a repaint");
        match place.saved.as_ref() {
            Some(Saved::Refused(reason)) => assert!(reason.contains("picture"), "{reason}"),
            other => panic!("a save with no image answered {other:?}"),
        }
        assert!(!path.exists(), "nothing was written");
        assert!(!place.is_running(), "and the refusal is not a thread");
    }

    /// A floor and a standing panel, both pale, lit by the frame's key light: a picture with light
    /// in it, which is what an exposure can act on.
    fn fixture() -> (scene::SceneFrame, scene::Camera) {
        use std::sync::Arc;

        let quad = |side: f64| {
            Arc::new(geom::MeshData {
                positions: vec![
                    [0.0, 0.0, 0.0],
                    [side as f32, 0.0, 0.0],
                    [side as f32, side as f32, 0.0],
                    [0.0, side as f32, 0.0],
                ],
                normals: Vec::new(),
                indices: vec![0, 1, 2, 0, 2, 3],
            })
        };
        let mut frame = scene::SceneFrame::default();
        // The panel: the XY quad stood up on the X axis, then moved to y = 2000.
        let panel = geom::DMat4::from_scale_rotation_translation(
            geom::DVec3::ONE,
            geom::DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            geom::DVec3::new(-600.0, 2000.0, -600.0),
        );
        frame.push(scene::Drawable::new(
            model::Id::new(1).expect("a non-zero id"),
            quad(1200.0),
            panel,
            [0.9, 0.9, 0.88, 1.0],
        ));
        // The floor: the same quad lying in the z = 0 plane.
        let floor = geom::DMat4::from_translation(geom::DVec3::new(-1500.0, -1500.0, 0.0));
        frame.push(scene::Drawable::new(
            model::Id::new(2).expect("a non-zero id"),
            quad(3000.0),
            floor,
            [0.6, 0.6, 0.58, 1.0],
        ));
        frame.lighting.key_direction = geom::DVec3::new(0.0, -0.7, 0.7).try_normalize().unwrap_or(geom::DVec3::Z);
        frame.lighting.key_color = [1.0, 1.0, 1.0];
        // The fixture's key stands for an authored sun, so it is not the built-in global light and
        // the place's default global-light-off leaves it in the picture.
        frame.lighting.key_is_default = false;
        let camera = scene::Camera::new(geom::DVec3::new(0.0, 2000.0, 300.0), 3000.0).expect("a camera");
        (frame, camera)
    }

    /// A minimal valid render record for the tests that hold a job or a picture without tracing one.
    fn test_metadata() -> RenderMetadata {
        let request = r#final::Request::new(16, 16, 1).expect("a request");
        let settings = RenderSettings::new(request, 1.0).expect("settings");
        RenderMetadata::from_settings(&settings, 1, r#final::Format::Png8, &Grade::new())
    }

    /// The default pre-render inputs for a test job.
    fn test_inputs() -> RenderInputs {
        RenderInputs::of(&Settings::draft(), SceneTrace::default(), &model::Environment::None)
    }

    /// Holds a small finished pair in `place`, as a run would, for a test of the place's own state.
    fn hold(place: &mut RenderPlace) {
        let image = Image::new(8, 8).expect("a small image");
        place.kept = Some(Kept {
            pictures: r#final::Pictures::new(image.clone(), image.clone(), 1).expect("one size"),
            display_raw: image.clone(),
            display_filtered: image,
            filtered_available: true,
            frame: PictureFrame::full(8, 8),
            metadata: test_metadata(),
        });
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_render_draws_its_image_and_the_place_saves_it_when_asked() {
        // The whole path through the shell's half: a run on its own thread over the frame the
        // viewport draws, no file at all, the picture the page draws, and then a save that writes the
        // image the run kept. A machine with no adapter says so instead of failing, like every device
        // test in this tree (`AGENTS.md` §4.7).
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to render a place's image with");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        let directory = testkit::scratch_dir("render-place");
        let path = directory.join("plate.png");
        place.settings.width = 48;
        place.settings.height = 32;
        place.settings.samples = 2;
        place.start(&ctx, Some(&state), frame, camera, 1).expect("the run starts");
        assert!(place.is_running(), "the run is in flight");
        place.wait(&ctx, Some(&state));
        assert!(!place.is_running());
        match place.stage() {
            Stage::Done(run) => assert_eq!((run.width, run.height, run.done), (48, 32, 2)),
            other => panic!("the run reported {other:?}"),
        }
        assert!(!path.exists(), "a run with no destination named writes no file");
        let (_, has_image, saved, _) = place.page_parts();
        assert!(has_image, "the run's image is kept for a save");
        assert!(saved.is_none(), "a run is not a save");
        // The picture the page draws is the run's, at the picture's own size, and it is the kept image.
        let picture = place.picture().expect("the finished picture is on the page");
        assert_eq!((picture.width, picture.height), (48, 32));

        // The save writes that image, at the exposure the page shows, and a second save another file.
        place.settings.exposure = 2.0;
        assert!(place.save(path.clone()), "the save asks for a repaint");
        assert_eq!(place.saved.as_ref(), Some(&Saved::Written(path.clone())), "the row names the file");
        let bytes = std::fs::read(&path).expect("the image is on disk");
        assert!(bytes.len() > 100, "a PNG is not empty: {}", bytes.len());
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "the file is a PNG");
        let kept = place.finished_image().expect("the place keeps the finished pair").expect("the pair blends");
        let grade = place.grade();
        let metadata = place.save_metadata(&kept).expect("the save has a render record");
        assert_eq!(
            bytes,
            r#final::image::encode_png_with_metadata(&kept, place.settings.exposure, &grade, &metadata)
                .expect("the kept image encodes"),
            "the file is the kept image, toned with the exposure the page shows, with its metadata"
        );
        let embedded = r#final::read_image_metadata(&path).expect("reads").expect("the saved PNG carries its record");
        assert_eq!(embedded, metadata, "the file carries the record the place built");
        assert_eq!((embedded.width, embedded.height, embedded.samples), (48, 32, 2));
        assert_eq!(embedded.exposure, 2.0, "the record says the exposure the file was toned at");
        assert_eq!(embedded.app_version, crate::build_info::VERSION);
        assert_eq!(embedded.camera.kind, "scene");
        assert_eq!((embedded.area.as_str(), embedded.crop), ("full", None));
        let second = directory.join("second.png");
        place.settings.exposure = 4.0;
        assert!(place.save(second.clone()));
        assert_eq!(place.saved.as_ref(), Some(&Saved::Written(second.clone())), "the row moved to the new file");
        assert_ne!(
            std::fs::read(&path).expect("the first file"),
            std::fs::read(&second).expect("the second file"),
            "the same image at another exposure is another picture"
        );
        // A file that cannot be written is a sentence and the image is still there to save.
        let broken = directory.join("no-such-folder").join("plate.png");
        assert!(place.save(broken));
        match place.saved.as_ref() {
            Some(Saved::Refused(reason)) => assert!(reason.contains("plate.png"), "{reason}"),
            other => panic!("a failed save answered {other:?}"),
        }
        assert!(place.kept.is_some(), "a failed save keeps the image");

        // The exposure is a live control of the last picture: the same radiance, toned again with
        // the curve the file is written with, and no second run behind it (Y6).
        let shown = place.shown.as_ref().expect("the place keeps the picture's radiance");
        // The picture has light in it, which is what an exposure is a control of.
        let brightest = (0..32)
            .flat_map(|y| (0..48).map(move |x| (x, y)))
            .filter_map(|(x, y)| shown.image.radiance_at(x, y))
            .map(|pixel| pixel[0])
            .fold(0.0f32, f32::max);
        assert!(brightest > 0.05, "the fixture renders a lit picture: {brightest}");
        assert_ne!(shown.image.to_rgba8(1.0), shown.image.to_rgba8(4.0), "an exposure changes the pixels");
        place.settings.exposure = 4.0;
        let before = place.saved.clone();
        assert!(place.poll(&ctx, Some(&state)), "the exposure re-toned the picture");
        assert_eq!(place.picture(), Some(picture), "the same texture, toned again");
        assert_eq!(place.saved.as_ref(), before.as_ref(), "a re-tone is not a save and does not move its row");
        assert!(!place.is_running(), "a re-tone is not a run");
        assert!(!place.poll(&ctx, Some(&state)), "and the same exposure is not a second tone");
        place.release(&state);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_cancelled_run_keeps_the_picture_it_had_and_leaves_nothing_to_save() {
        // Cancelling is a thing a person does after looking at the picture: the place keeps the last
        // one it published, and a cancelled run keeps no image, so a save after it is the sentence
        // that there is nothing to write and not a file nobody asked for (Y6, Y12).
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to cancel a render on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        let path = testkit::scratch_dir("render-place-cancel").join("plate.png");
        place.settings.width = 48;
        place.settings.height = 32;
        place.settings.samples = 512;
        place.start(&ctx, Some(&state), frame, camera, 1).expect("the run starts");
        // The first checkpoint arrives within a sample or two of a small image; the loop is bounded so
        // a machine that cannot publish at all fails on the assertion rather than hanging.
        let mut waited = 0;
        // A busy machine or a GPU held by another fixture in this binary can take a minute to
        // compile the pipeline and publish the first checkpoint; the bound only keeps a broken run
        // from hanging the suite, not a performance limit (Y38 observed the 20 s bound fail while
        // the learned-denoiser fixture held the device for 70 s).
        while place.picture().is_none() && waited < 120_000 {
            place.poll(&ctx, Some(&state));
            std::thread::sleep(Duration::from_millis(2));
            waited += 1;
        }
        let shown = place.picture().expect("the run published a picture before the cancel");
        place.cancel();
        place.wait(&ctx, Some(&state));
        assert!(matches!(place.stage(), Stage::Cancelled(_)), "the run reports a cancel: {:?}", place.stage());
        assert_eq!(place.picture(), Some(shown), "the picture the cancel interrupted stays on the page");
        assert!(place.kept.is_none(), "a cancelled run keeps no image to save");
        assert!(place.save(path.clone()), "the save says there is nothing to write");
        assert!(matches!(place.saved.as_ref(), Some(Saved::Refused(_))));
        assert!(!path.exists(), "a cancelled run writes no file");
        place.release(&state);
    }

    #[test]
    fn camera_mode_plans_the_camera_field_not_the_window_aspect() {
        // Y61: Camera 1's 4500 x 3000 frame is 3:2; a 16:9 window or preset must not stretch the
        // render to 16:9, and the rendered ray frame matches the passepartout field.
        let size = model::CameraSize::new(4_500, 3_000).expect("Camera 1's frame");
        let camera = scene::Camera::new(geom::DVec3::ZERO, 2_000.0)
            .expect("a camera")
            .with_projection(scene::Projection::Perspective { fov_y: 0.8 });
        let mut place = RenderPlace::new();
        place.set_camera_frame(Some(size));
        place.settings.auto_size = false;
        place.settings.width = 1_568;
        place.settings.height = 863;
        place.settings.samples = 1;
        let plan = place.plan(camera, None).expect("the plan builds");
        assert_eq!(plan.output_size(), (1_293, 862), "the largest exact 3:2 frame inside the window room");
        assert_eq!(
            plan.request.frame_width() * size.height(),
            plan.request.frame_height() * size.width(),
            "the request keeps the camera's exact film aspect"
        );
        let passepartout = crate::scene_gizmo::camera_render_frame(
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1_568.0, 863.0)),
            size,
        )
        .expect("the camera frame exists");
        let field_aspect = f64::from(passepartout.width() / passepartout.height());
        let render_aspect = f64::from(plan.request.frame_width()) / f64::from(plan.request.frame_height().max(1));
        assert!((field_aspect - render_aspect).abs() < 1.0e-6, "the render frame matches the passepartout");
        let field_ray = camera.ray_ndc(1.0, 1.0, field_aspect);
        let render_ray = camera.ray_ndc(1.0, 1.0, render_aspect);
        assert!(
            field_ray.direction().distance(render_ray.direction()) < 1.0e-9,
            "the corner ray is the one the passepartout outlines"
        );

        // Manual sizes and presets keep the camera field too: 1920 x 1080 becomes 1620 x 1080.
        place.settings.width = 1_920;
        place.settings.height = 1_080;
        assert_eq!(place.plan(camera, None).expect("the manual plan").output_size(), (1_620, 1_080));
        place.settings.apply_for_camera(ui::render_page::Preset::Print, Some(size));
        let printed = place.plan(camera, None).expect("the preset plan");
        assert_eq!(printed.output_size(), (2_478, 1_652));
        assert_eq!(
            printed.output_size().0 * size.height(),
            printed.output_size().1 * size.width(),
            "the preset keeps the camera's aspect"
        );
        // Camera size is the camera's own frame; Draft is the same field at the room's scale.
        place.use_camera_size(size);
        assert_eq!(place.plan(camera, None).expect("the camera-size plan").output_size(), (4_500, 3_000));
        place.set_camera_frame(None);
        place.settings.auto_size = false;
        place.settings.width = 1_568;
        place.settings.height = 863;
        assert_eq!(
            place.plan(camera, None).expect("the view plan").output_size(),
            (1_568, 863),
            "the viewport view still follows the window aspect"
        );
    }

    #[test]
    fn a_run_without_a_device_is_a_sentence_not_a_thread() {
        let ctx = eframe::egui::Context::default();
        let mut place = RenderPlace::new();
        let frame = scene::SceneFrame::default();
        let camera = scene::Camera::new(geom::DVec3::ZERO, 1000.0).expect("a camera");
        let refused = place.start(&ctx, None, frame.clone(), camera, 1).expect_err("no device");
        assert!(refused.contains("device"), "{refused}");
        assert!(!place.is_running());
        // The refusal leaves no numbering behind: the next start is not half of this one.
        let refused = place.start(&ctx, None, frame, camera, 1).expect_err("no device");
        assert!(refused.contains("device"), "{refused}");
        assert!(!place.take_finished(None), "nothing finished, nothing to take");
    }

    #[test]
    fn choosing_a_camera_and_resetting_to_its_size_change_the_place_not_the_document() {
        // U167: the selector names a scene camera by its id, falls back to the document's active
        // camera when that node is gone, and drops a free orbit so the chosen camera is what renders.
        use ui::render_page::CameraChoice;

        let mut place = RenderPlace::new();
        let active = model::Id::new(2).expect("an id");
        let other = model::Id::new(5).expect("an id");
        let exists = |id| id == active || id == other;
        assert_eq!(place.effective_camera_choice(Some(active), exists), CameraChoice::Camera(active));
        assert_eq!(place.effective_camera_choice(None, exists), CameraChoice::View);
        place.set_camera_choice(CameraChoice::Camera(other));
        assert_eq!(place.effective_camera_choice(Some(active), exists), CameraChoice::Camera(other));
        let missing = model::Id::new(99).expect("an id");
        place.set_camera_choice(CameraChoice::Camera(missing));
        assert_eq!(
            place.effective_camera_choice(Some(active), exists),
            CameraChoice::Camera(active),
            "a deleted camera falls back to the scene's active one"
        );

        // A held picture redraws from the chosen camera, and a free orbit is dropped by the choice.
        hold(&mut place);
        let pinned = scene::Camera::new(geom::DVec3::ZERO, 2_000.0).expect("a camera");
        place.orbit(pinned, 20.0, 5.0);
        assert!(place.is_free_camera());
        place.set_camera_choice(CameraChoice::Camera(other));
        assert!(!place.is_free_camera(), "choosing a camera returns from the free orbit");
        assert!(place.has_pending_re_render(), "and asks for a picture from it");
        assert!(place.take_due_re_render(Instant::now()));

        // The camera's frame becomes the picture size, samples and look unchanged.
        place.settings.samples = 48;
        place.settings.exposure = 2.0;
        let size = model::CameraSize::new(2560, 1440).expect("a frame");
        place.use_camera_size(size);
        assert_eq!((place.settings.width, place.settings.height), (2560, 1440));
        assert!(!place.settings.auto_size);
        assert_eq!(place.settings.samples, 48, "the size reset keeps the sample count");
        assert_eq!(place.settings.exposure, 2.0, "and the look");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn the_denoise_tick_and_strength_reblend_the_kept_picture_without_another_run() {
        // Y23: one run keeps both linear pictures; after it finishes the tick and the strength
        // rebuild the shown picture and the next saved PNG from the kept pair, with no new run and
        // no new sample.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to re-blend a finished picture on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        let directory = testkit::scratch_dir("render-place-look");
        place.settings.width = 48;
        place.settings.height = 32;
        place.settings.samples = 32;
        place.start(&ctx, Some(&state), frame, camera, 1).expect("the run starts");
        place.wait(&ctx, Some(&state));
        assert!(!place.is_running());
        let kept = place.kept.as_ref().expect("the run keeps both linear pictures");
        let raw = kept.pictures.raw().clone();
        let filtered = kept.pictures.filtered().clone();
        assert_ne!(raw, filtered, "the 32-sample fixture is at the filter's floor and the filter moves it");
        let exposure = place.settings.exposure;
        let shown_filtered = place.shown.as_ref().expect("the finished picture is shown").image.clone();
        assert_eq!(shown_filtered, Snapshot::of(&filtered, 32).expect("a snapshot").image().clone());

        // Off is the raw samples: the shown picture and the next saved file both move, and no run
        // starts behind it.
        place.settings.denoise = false;
        assert!(place.poll(&ctx, Some(&state)), "the tick re-toned the picture");
        assert!(!place.is_running(), "a Denoise tick traces no sample");
        assert!(matches!(place.stage(), Stage::Done(_)), "the finished run stays finished");
        assert_ne!(place.shown.as_ref().expect("shown").image, shown_filtered, "the shown picture changed");
        let off_path = directory.join("off.png");
        assert!(place.save(off_path.clone()));
        let off_metadata = place.save_metadata(&raw).expect("the raw record");
        assert_eq!(
            std::fs::read(&off_path).expect("the saved file"),
            r#final::image::encode_png_with_metadata(&raw, exposure, &Grade::new(), &off_metadata)
                .expect("the raw picture encodes"),
            "off saves the samples themselves"
        );
        let off_record = r#final::read_image_metadata(&off_path).expect("reads").expect("record");
        assert!(!off_record.denoise && off_record.denoise_strength == 0.0, "the record says the filter was off");

        // On at 100 percent is the filtered picture; the midpoint is the exact blend of the pair.
        place.settings.denoise = true;
        place.settings.denoise_strength = 100.0;
        assert!(place.poll(&ctx, Some(&state)), "the tick re-toned the picture again");
        assert!(!place.is_running());
        let on_path = directory.join("on.png");
        assert!(place.save(on_path.clone()));
        let on_metadata = place.save_metadata(&filtered).expect("the filtered record");
        assert_eq!(
            std::fs::read(&on_path).expect("the saved file"),
            r#final::image::encode_png_with_metadata(&filtered, exposure, &Grade::new(), &on_metadata)
                .expect("the filtered picture encodes"),
            "on at 100 percent saves the filtered picture"
        );
        let on_record = r#final::read_image_metadata(&on_path).expect("reads").expect("record");
        assert!(on_record.denoise && on_record.denoise_strength == 1.0, "the record says the filter was full");
        place.settings.denoise_strength = 50.0;
        assert!(place.poll(&ctx, Some(&state)), "the strength re-toned the picture");
        assert!(!place.is_running(), "a strength change traces no sample");
        let half = r#final::blend(&raw, &filtered, 0.5).expect("the midpoint blend");
        let half_path = directory.join("half.png");
        assert!(place.save(half_path.clone()));
        let half_metadata = place.save_metadata(&half).expect("the midpoint record");
        assert_eq!(
            std::fs::read(&half_path).expect("the saved file"),
            r#final::image::encode_png_with_metadata(&half, exposure, &Grade::new(), &half_metadata)
                .expect("the midpoint encodes"),
            "the midpoint saves exactly the blend of the pair"
        );
        let half_record = r#final::read_image_metadata(&half_path).expect("reads").expect("record");
        assert!(half_record.denoise && (half_record.denoise_strength - 0.5).abs() < f32::EPSILON);
        assert_ne!(place.shown.as_ref().expect("shown").image, shown_filtered, "the midpoint is its own picture");
        assert!(!place.poll(&ctx, Some(&state)), "an unchanged look is not a second tone");
        place.release(&state);
    }

    #[test]
    fn the_time_budget_is_a_setting_of_the_next_run_and_starts_at_no_limit() {
        // Y21: zero is no limit; a number of seconds reaches the tracer's render settings.
        let mut place = RenderPlace::new();
        assert_eq!(place.settings.budget_seconds, 0, "the place opens with no time limit");
        let request = r#final::Request::new(64, 64, 1).expect("a small request");
        assert_eq!(place.render_settings(request).expect("the settings build").time_budget(), 0.0);
        place.settings.budget_seconds = 12;
        assert_eq!(place.render_settings(request).expect("the settings build").time_budget(), 12.0);
        place.settings.budget_seconds = 99_999;
        place.settings.clamp(RenderPlace::bounds());
        assert_eq!(place.settings.budget_seconds, ui::render_page::MAX_TIME_BUDGET_SECONDS);
    }

    #[test]
    fn performance_modes_replace_gpu_load_and_never_change_the_final_render() {
        // Y68: the workspace performance mode is carried as view state and changes only preview
        // policy; an explicit Final Render keeps the same full resolution, samples, quality and
        // 256 ms final batch target under every mode.
        let mut place = RenderPlace::new();
        assert_eq!(place.performance(), PerformanceMode::Balanced, "a fresh place opens Balanced");
        let request = r#final::Request::new(1920, 1080, 64).expect("a request");
        let baseline = place.render_settings(request).expect("final settings");
        assert_eq!(baseline.batch_target(), r#final::FINAL_BATCH_TARGET, "final uses the 256 ms target");
        assert_eq!(baseline.batch_target(), Duration::from_millis(256));
        for mode in PerformanceMode::ALL {
            place.set_performance(mode);
            assert_eq!(place.performance(), mode);
            let apples = place.render_settings(request).expect("final settings");
            assert_eq!(apples.batch_target(), baseline.batch_target(), "Final target stays 256 ms");
            assert_eq!(apples.bounces(), baseline.bounces());
            assert_eq!(apples.request().width(), request.width());
            assert_eq!(apples.request().height(), request.height());
            assert_eq!(apples.request().samples(), request.samples());
            assert_eq!(apples.gpu_load_limit(), 100, "the legacy GPU load value never pauses a run");
        }
        // The same final picture and metadata come out of every mode: the mode is not in the
        // final request at all.
        let mode_max = {
            place.set_performance(PerformanceMode::Maximum);
            place.render_settings(request).expect("final settings")
        };
        assert_eq!(mode_max.request(), baseline.request());
        assert_eq!(mode_max.batch_target(), baseline.batch_target());
    }

    #[test]
    fn preview_performance_modes_map_to_y70_targets_and_adaptive_resolution_bands() {
        // Y68/Y70: Interactive mode uses 8 ms preview batches; Balanced (default) keeps 8 ms
        // Interactive / 16 ms Progressive; Maximum uses the 256 ms throughput band for previews.
        // Final always stays 256 ms independent of the mode.
        assert_eq!(preview_batch_target(WorkKind::Interactive, PerformanceMode::Interactive), Duration::from_millis(8));
        assert_eq!(preview_batch_target(WorkKind::Progressive, PerformanceMode::Interactive), Duration::from_millis(8));
        assert_eq!(preview_batch_target(WorkKind::Interactive, PerformanceMode::Balanced), Duration::from_millis(8));
        assert_eq!(preview_batch_target(WorkKind::Progressive, PerformanceMode::Balanced), Duration::from_millis(16));
        assert_eq!(preview_batch_target(WorkKind::Interactive, PerformanceMode::Maximum), Duration::from_millis(256));
        assert_eq!(preview_batch_target(WorkKind::Progressive, PerformanceMode::Maximum), Duration::from_millis(256));
        for mode in PerformanceMode::ALL {
            assert_eq!(preview_batch_target(WorkKind::Final, mode), r#final::FINAL_BATCH_TARGET);
            let scale = PreviewScale::for_mode(mode);
            assert!(
                (INTERACTIVE_MIN_LONG_SIDE..=INTERACTIVE_MAX_LONG_SIDE)
                    .contains(&scale.long_side(WorkKind::Interactive))
            );
            assert!(
                (PROGRESSIVE_MIN_LONG_SIDE..=PROGRESSIVE_MAX_LONG_SIDE)
                    .contains(&scale.long_side(WorkKind::Progressive))
            );
        }
        assert_eq!(preview_samples(WorkKind::Interactive), 1, "Interactive Preview is one sample");
        assert_eq!(preview_samples(WorkKind::Progressive), 16, "Progressive Preview accumulates bounded samples");
        let place = RenderPlace::new();
        let request = r#final::Request::new(640, 360, 16).expect("a progressive request");
        let progressive = place.preview_settings(WorkKind::Progressive, request).expect("preview settings");
        assert_eq!(progressive.time_budget(), PROGRESSIVE_TIME_BUDGET_SECONDS);
        assert!(progressive.time_budget() > 0.0 && progressive.time_budget() <= 5.0, "bounded GPU budget");
        let interactive = place.preview_settings(WorkKind::Interactive, request).expect("preview settings");
        assert_eq!(interactive.time_budget(), 0.0, "one-sample interactive preview needs no budget split");
    }

    #[test]
    fn adaptive_preview_resolution_stays_inside_its_band_and_shrinks_or_grows_with_measured_time() {
        // Y68: Interactive stays 320–480 px and Progressive 480–960 px; a slow sample shrinks the
        // preview, a fast one grows it, and a sample near budget stays put (no oscillation).
        let budget = Duration::from_millis(100);
        assert_eq!(adapt_preview_side(400, Duration::from_millis(400), 1, budget, 320, 480), 320);
        assert_eq!(adapt_preview_side(400, Duration::from_millis(25), 1, budget, 320, 480), 480);
        assert_eq!(adapt_preview_side(400, Duration::from_millis(100), 1, budget, 320, 480), 400);
        assert_eq!(adapt_preview_side(640, Duration::from_millis(400), 1, budget, 480, 960), 480);
        assert_eq!(adapt_preview_side(640, Duration::from_millis(25), 1, budget, 480, 960), 960);
        assert_eq!(
            adapt_preview_side(640, Duration::from_millis(800), 1, budget, 480, 960),
            480,
            "clamped to its floor"
        );
        assert_eq!(
            adapt_preview_side(640, Duration::from_millis(1), 1, budget, 480, 960),
            960,
            "clamped to its ceiling"
        );
        let mut scale = PreviewScale::for_mode(PerformanceMode::Balanced);
        scale.observe(WorkKind::Interactive, Duration::from_millis(800), 1, PerformanceMode::Balanced);
        assert!(scale.long_side(WorkKind::Interactive) < DRAFT_LONG_SIDE, "a slow interactive sample shrinks");
        assert!(scale.long_side(WorkKind::Interactive) >= INTERACTIVE_MIN_LONG_SIDE);
        scale.observe(WorkKind::Progressive, Duration::from_millis(4_000), 16, PerformanceMode::Balanced);
        assert!(scale.long_side(WorkKind::Progressive) < PROGRESSIVE_LONG_SIDE, "slow per-sample progressive shrinks");
        assert!(scale.long_side(WorkKind::Progressive) >= PROGRESSIVE_MIN_LONG_SIDE);
        // Changing mode resets the adaptive scale to the new mode's starting point.
        let mut place = RenderPlace::new();
        place.set_performance(PerformanceMode::Interactive);
        assert_eq!(place.preview_scale.long_side(WorkKind::Interactive), INTERACTIVE_MIN_LONG_SIDE);
        assert_eq!(place.preview_scale.long_side(WorkKind::Progressive), PROGRESSIVE_MIN_LONG_SIDE);
        place.set_performance(PerformanceMode::Maximum);
        assert_eq!(place.preview_scale.long_side(WorkKind::Interactive), INTERACTIVE_MAX_LONG_SIDE);
        assert_eq!(place.preview_scale.long_side(WorkKind::Progressive), PROGRESSIVE_MAX_LONG_SIDE);
    }

    #[test]
    fn the_learned_denoise_switch_is_off_by_default_and_reaches_the_render_settings() {
        // Y20: the learned pass is an option of the next run, off unless the page ticked it.
        let mut place = RenderPlace::new();
        assert!(!place.settings.neural, "the place opens with the learned filter off");
        let request = r#final::Request::new(64, 64, 1).expect("a small request");
        assert!(!place.render_settings(request).expect("the settings build").neural_denoise());
        place.settings.neural = true;
        assert!(
            place.render_settings(request).expect("the settings build").neural_denoise(),
            "the switch reaches the tracer's render settings"
        );
        place.settings.denoise = false;
        assert!(
            !place.render_settings(request).expect("the settings build").neural_denoise()
                || !place.render_settings(request).expect("the settings build").denoises(),
            "the filter off still asks for the raw samples"
        );
    }

    #[test]
    fn a_camera_draft_keeps_the_page_look_but_skips_the_host_filter_and_final_passes() {
        // The draft preview is the camera's quick look while the pointer moves (Y20, Y21, Y43):
        // exposure and studio follow the page, but the host filter, the learned pass and the
        // time budget are final render work and never slow an interactive move.
        let mut place = RenderPlace::new();
        let request = r#final::Request::new(360, 245, 4).expect("a draft request");
        place.settings.exposure = 2.0;
        place.settings.studio = 40.0;
        place.settings.denoise_strength = 60.0;
        place.settings.neural = true;
        place.settings.budget_seconds = 30;
        let full = place.render_settings(request).expect("the full settings build");
        assert!(full.neural_denoise(), "the full render honours the learned switch");
        assert!(full.denoises(), "and the host filter");
        assert_eq!(full.time_budget(), 30.0, "and the time budget");
        let draft = place.draft_settings(request).expect("the draft settings build");
        assert_eq!(draft.exposure(), 2.0, "the draft keeps the exposure");
        assert_eq!(draft.environment(), [0.4; 3], "and the studio");
        assert!(!draft.denoises(), "the interactive pass is raw samples: no host filter");
        assert_eq!(draft.denoise_strength(), 0.6, "the strength stays available to the look");
        assert!(!draft.neural_denoise(), "a draft never pays for the learned pass");
        assert_eq!(draft.time_budget(), 0.0, "nor for the split direct/indirect budget path");
        // The same hold with Denoise off keeps the raw samples in both.
        place.settings.denoise = false;
        let draft = place.draft_settings(request).expect("the draft settings build");
        assert!(!draft.denoises());
        assert!(!draft.neural_denoise());
        assert_eq!(draft.time_budget(), 0.0);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_finished_draft_hands_its_tracer_back_for_the_next_camera_move() {
        // U167: a camera move must not rebuild the shader and the frame's BVH on every draft. The
        // draft hands its tracer back when it finishes and the next move takes that one instead.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to reuse a draft tracer on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;
        place.settings.width = 64;
        place.settings.height = 48;
        place.start_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("the first draft starts");
        while place.draft.as_ref().is_some_and(|job| !job.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        place.poll(&ctx, Some(&state));
        assert!(place.has_tracer(), "the finished draft keeps its tracer in the persistent worker");
        let builds = place.tracer_builds();
        assert_eq!(builds, Some(1), "one tracer was built for the first draft");
        place.start_draft(&ctx, Some(&state), frame, camera, 1).expect("the second draft starts");
        while place.draft.as_ref().is_some_and(|job| !job.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        place.poll(&ctx, Some(&state));
        assert_eq!(place.tracer_builds(), builds, "the second draft reused the same worker tracer");
        place.release(&state);
    }

    #[test]
    fn the_grade_applies_the_camera_look_and_the_label_is_read_only() {
        let mut place = RenderPlace::new();
        let base = place.grade();
        assert_eq!(base, Grade::new(), "no camera look is the neutral grade");
        let look = model::look_preset("warm-print").expect("a profile").look().expect("a look");
        assert!(place.set_camera_look(Some(look.clone())));
        assert!(!place.set_camera_look(Some(look.clone())), "an unchanged look does not ask for a repaint");
        let grade = place.grade();
        assert_eq!(grade.color_matrix(), look.matrix());
        assert_eq!(grade.tone_curve(), look.tone());
        assert_eq!(grade.transmission(), look.transmission());
        assert_eq!(grade.grain(), (look.grain().luminance(), look.grain().chroma(), look.grain().size()));
        place.set_camera_look_label(crate::scene_build::camera_look_label(Some(&look), text::Lang::En));
        assert_eq!(place.settings.camera_look.as_deref(), Some("Warm print"));
        place.settings.reset_adjustments();
        assert_eq!(
            place.settings.camera_look.as_deref(),
            Some("Warm print"),
            "reset adjustments keeps the camera look"
        );
        assert!(place.set_camera_look(None));
        assert_eq!(place.grade(), Grade::new(), "clearing the look returns the identity grade");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_camera_look_renders_a_different_plate_and_records_its_channels() {
        // U241 GPU A/B: the same scene and camera with and without a look profile differs in the
        // toned picture, while the linear radiance and the optics stay the same; metadata records
        // the effective channels and the saved bytes match the graded picture.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter for the camera-look A/B render");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        let directory = testkit::scratch_dir("render-place-camera-look");
        place.settings.width = 64;
        place.settings.height = 48;
        place.settings.samples = 1;
        place.start(&ctx, Some(&state), frame, camera, 1).expect("the run starts");
        place.wait(&ctx, Some(&state));
        let plain_path = directory.join("plain.png");
        assert!(place.save(plain_path.clone()));
        let before = place.shown.as_ref().expect("shown").image.clone();
        let look = model::look_preset("warm-print").expect("a profile").look().expect("a look");
        place.set_camera_look(Some(look.clone()));
        assert!(place.poll(&ctx, Some(&state)), "the camera look re-tones the kept picture");
        assert_eq!(place.shown.as_ref().expect("shown").image, before, "the linear radiance did not change");
        let looked_path = directory.join("looked.png");
        assert!(place.save(looked_path.clone()));
        let plain = std::fs::read(&plain_path).expect("the plain plate");
        let looked = std::fs::read(&looked_path).expect("the looked plate");
        assert_ne!(plain, looked, "the look visibly changes the plate");
        let record = r#final::read_image_metadata(&looked_path).expect("reads").expect("record");
        assert_eq!(record.look_matrix, look.matrix());
        assert_eq!(record.look_tone, look.tone());
        assert_eq!(record.look_transmission, look.transmission());
        assert_eq!(record.look_grain_luminance, look.grain().luminance());
        place.release(&state);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_look_change_retones_the_kept_picture_without_another_run() {
        // Y22: the kept linear snapshot is re-toned by the grade on the next poll; no sample is
        // traced, the saved PNG and the shown picture agree, and the neutral default is today's.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to re-tone a finished picture on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        let directory = testkit::scratch_dir("render-place-grade");
        place.settings.width = 48;
        place.settings.height = 32;
        place.settings.samples = 2;
        place.start(&ctx, Some(&state), frame, camera, 1).expect("the run starts");
        place.wait(&ctx, Some(&state));
        assert!(!place.is_running());
        let kept = place.kept.as_ref().expect("the run keeps the picture").pictures.filtered().clone();
        let exposure = place.settings.exposure;
        let neutral_path = directory.join("neutral.png");
        assert!(place.save(neutral_path.clone()));
        let neutral_metadata = place.save_metadata(&kept).expect("the neutral record");
        assert_eq!(
            std::fs::read(&neutral_path).expect("the saved file"),
            r#final::image::encode_png_with_metadata(&kept, exposure, &Grade::new(), &neutral_metadata)
                .expect("the neutral picture encodes"),
            "the defaults reproduce today's picture byte for byte, record included"
        );
        let before = place.shown.as_ref().expect("shown").image.clone();
        place.settings.look_curve = LookCurve::Agx;
        place.settings.saturation = 140.0;
        place.settings.temperature = 8500.0;
        assert!(place.poll(&ctx, Some(&state)), "the look re-toned the picture");
        assert!(!place.is_running(), "a look change traces no sample");
        assert!(matches!(place.stage(), Stage::Done(_)), "the finished run stays finished");
        assert_eq!(place.shown.as_ref().expect("shown").image, before, "the linear radiance did not change");
        let grade = place.grade();
        assert_ne!(grade, Grade::new(), "the grade moved off neutral");
        let graded_path = directory.join("graded.png");
        assert!(place.save(graded_path.clone()));
        let saved = std::fs::read(&graded_path).expect("the graded file");
        let graded_metadata = place.save_metadata(&kept).expect("the graded record");
        assert_eq!(
            saved,
            r#final::image::encode_png_with_metadata(&kept, exposure, &grade, &graded_metadata)
                .expect("the graded picture encodes"),
            "the saved PNG is the kept picture toned with the look and its record"
        );
        assert_eq!(
            r#final::read_image_metadata(&graded_path).expect("reads").expect("record").look_curve,
            "agx",
            "the record says the look the file was toned with"
        );
        assert_ne!(saved, std::fs::read(&neutral_path).expect("the neutral file"));
        // The displayed snapshot applies the same grade to the same picture the file is written of.
        let shown = place.shown.as_ref().expect("shown");
        assert_eq!(shown.grade, grade, "the shown texture carries the grade");
        assert_eq!(
            shown.image.to_rgba8_with(shown.exposure, &shown.grade),
            kept.to_rgba8_with(exposure, &grade),
            "the displayed pixels and the saved PNG agree at the same settings"
        );
        assert!(!place.poll(&ctx, Some(&state)), "an unchanged look is not a second tone");
        place.release(&state);
    }

    #[test]
    fn the_page_and_the_final_crate_agree_on_every_look_bound() {
        use ui::render_page as page;
        assert_eq!(page::MIN_TEMPERATURE, r#final::look::MIN_TEMPERATURE);
        assert_eq!(page::MAX_TEMPERATURE, r#final::look::MAX_TEMPERATURE);
        assert_eq!(page::NEUTRAL_TEMPERATURE, r#final::look::NEUTRAL_TEMPERATURE);
        assert_eq!(page::MAX_TINT, r#final::look::MAX_TINT);
        assert_eq!(page::MAX_GLARE_THRESHOLD, r#final::look::MAX_BLOOM_THRESHOLD);
        assert_eq!(page::MIN_GLARE_RADIUS, r#final::look::MIN_BLOOM_RADIUS);
        assert_eq!(page::MAX_GLARE_RADIUS, r#final::look::MAX_BLOOM_RADIUS);
        assert_eq!(page::MAX_GLARE_PERCENT, r#final::look::MAX_BLOOM_PERCENT);
        assert_eq!(page::MIN_CONTRAST_PERCENT, r#final::look::MIN_CONTRAST_PERCENT);
        assert_eq!(page::MAX_CONTRAST_PERCENT, r#final::look::MAX_CONTRAST_PERCENT);
        assert_eq!(page::MAX_SATURATION_PERCENT, r#final::look::MAX_SATURATION_PERCENT);
        assert_eq!(page::MAX_VIGNETTE_PERCENT, r#final::look::MAX_VIGNETTE_PERCENT);
        assert_eq!(page::MAX_ABERRATION_PERCENT, r#final::look::MAX_ABERRATION_PERCENT);
        assert_eq!(page::MAX_TIME_BUDGET_SECONDS as f32, r#final::MAX_TIME_BUDGET_SECONDS);
    }

    #[test]
    fn a_finished_run_reports_the_samples_it_took_even_when_the_budget_ends_it_early() {
        // Y21: take_finished reads the pictures' sample count into the done reading, so a run a time
        // budget ended early says how many samples it took instead of claiming its cap.
        let mut place = RenderPlace::new();
        let image = Image::new(8, 8).expect("a small image");
        let pictures = r#final::Pictures::new(image.clone(), image, 3).expect("one size");
        let progress = Arc::new(Progress::new(512));
        let snapshots = Arc::new(Snapshots::new());
        let thread = ready_thread((Ok(pictures), None));
        place.job = Some(Job {
            progress,
            snapshots,
            thread,
            kind: WorkKind::Final,
            width: 8,
            height: 8,
            total: 512,
            started: Instant::now(),
            inner: None,
            frame: PictureFrame::full(8, 8),
            metadata: test_metadata(),
            inputs: test_inputs(),
        });
        while place.job.as_ref().is_some_and(|job| !job.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = place.take_finished(None);
        match place.stage() {
            Stage::Done(run) => {
                assert_eq!(run.done, 3, "the status row reports the samples actually taken");
                assert_eq!(run.total, 512, "against the cap the request named");
            }
            other => panic!("the finish reported {other:?}"),
        }
        assert!(place.kept.is_some(), "the picture is kept for a save");
        assert!(!place.is_running());
    }

    #[test]
    fn an_estimate_needs_a_sample_behind_it() {
        assert_eq!(remaining(Duration::from_secs(4), 0, 64), None, "no sample, no estimate");
        assert_eq!(remaining(Duration::from_secs(4), 64, 64), None, "a finished run needs no time");
        assert_eq!(remaining(Duration::from_secs(4), 16, 64), Some(Duration::from_secs(12)));
        assert_eq!(remaining(Duration::MAX, 1, 2), None, "a clock that cannot be printed is no estimate");
        assert_eq!(
            remaining(Duration::from_secs(4), 1, 1_000_000),
            None,
            "a week of rendering is not an estimate a person acts on"
        );
    }

    #[test]
    fn a_gesture_detaches_the_camera_and_a_settled_one_asks_for_a_redraw() {
        use geom::DVec3;

        let mut place = RenderPlace::new();
        let pinned = scene::Camera::new(DVec3::ZERO, 2_000.0).expect("a camera").looked_from(
            DVec3::new(0.0, -2_000.0, 800.0),
            DVec3::X,
            DVec3::Z,
            DVec3::Y,
        );
        assert!(!place.is_free_camera(), "a fresh place follows the scene's camera");
        assert_eq!(place.camera_for(pinned), pinned, "and renders through it");

        // A fresh place has no picture to redraw: turning it detaches the camera and asks for nothing.
        place.orbit(pinned, 20.0, 5.0);
        assert!(place.is_free_camera(), "the gesture detaches a free camera");
        let turned = place.camera_for(pinned);
        assert_ne!(turned.eye(), pinned.eye(), "the free camera turned about the same target");
        assert_eq!(turned.aperture(), pinned.aperture(), "and kept the lens");
        // A later lens edit in the camera card reaches the free camera too: the next render
        // follows the document's focus instead of keeping the lens the orbit started with (U232).
        let lensed = pinned.with_lens(30.0, 500.0).expect("a new lens");
        let updated = place.camera_for(lensed);
        assert_eq!((updated.aperture(), updated.focus()), (30.0, 500.0), "the free camera follows the lens");
        assert_eq!(updated.eye(), turned.eye(), "without losing its own orientation");
        place.settle_camera();
        assert!(!place.has_pending_re_render(), "nothing to redraw before the first run");

        // Once the place holds a picture, a settled gesture asks for a redraw of the new camera
        // about a second later: the cheap interactive picture holds while the hand may still move
        // (Y43), and the full redraw is taken once when due.
        hold(&mut place);
        let settled = Instant::now();
        place.settle_camera();
        assert!(place.has_pending_re_render());
        assert!(!place.take_due_re_render(settled), "the debounce holds the full redraw");
        assert!(!place.take_due_re_render(settled + FULL_REDRAW_DELAY / 2), "still inside the settle debounce");
        assert!(
            place.take_due_re_render(settled + FULL_REDRAW_DELAY + Duration::from_millis(1)),
            "a settled drag is due after the debounce"
        );
        assert!(!place.has_pending_re_render(), "and is taken once");

        // The wheel waits the same debounce, so a run of notches is one render rather than one per
        // notch.
        let zoomed = Instant::now();
        place.zoom(pinned, 10.0);
        place.settle_zoom();
        assert!(place.has_pending_re_render());
        assert!(!place.take_due_re_render(zoomed), "the wheel waits for its notches to pause");
        assert!(
            place.take_due_re_render(zoomed + FULL_REDRAW_DELAY + Duration::from_millis(1)),
            "the wheel's full redraw is due after the debounce"
        );

        // Reset drops the free camera and asks for the scene's own picture again.
        place.reset_camera();
        assert!(!place.is_free_camera());
        assert_eq!(place.camera_for(pinned), pinned);
    }

    #[test]
    fn the_wheel_zoom_changes_the_render_camera_and_survives_document_projection_and_lens_sync() {
        // Y58: a wheel zoom on the free render camera changes fov/ortho height, camera_for keeps it
        // across repeated calls, document lens and projection edits still arrive, and settle asks
        // for the debounced redraw of the held picture.
        use scene::Projection;

        let base_fov = 45_f64.to_radians();
        let base_doc = scene::Camera::new(geom::DVec3::ZERO, 2_000.0)
            .expect("a camera")
            .with_projection(Projection::Perspective { fov_y: base_fov })
            .with_lens(20.0, 1_200.0)
            .expect("a lens");
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;

        // A positive wheel notch brings the scene closer: the free fov narrows and camera_for
        // reports that fov instead of restoring the document projection (the Y58 regression).
        place.zoom(base_doc, 30.0);
        let zoomed = place.camera_for(base_doc);
        let zoomed_fov = match zoomed.projection() {
            Projection::Perspective { fov_y } => fov_y,
            other => panic!("expected perspective, got {other:?}"),
        };
        let expected_factor = (-(30.0 * ZOOM_PER_SCROLL_POINT)).exp();
        let expected_fov = 2.0 * ((base_fov * 0.5).tan() * expected_factor).atan();
        assert!((zoomed_fov - expected_fov).abs() < 1.0e-9, "{zoomed_fov} vs {expected_fov}");
        assert!(zoomed_fov < base_fov, "the wheel narrowed the fov");
        assert_eq!(place.camera_for(base_doc).projection(), zoomed.projection(), "a second camera_for keeps it");

        // The document lens still reaches the free camera, without touching the manual zoom.
        let lensed_doc = base_doc.with_lens(35.0, 700.0).expect("a new lens");
        let lensed = place.camera_for(lensed_doc);
        assert_eq!((lensed.aperture(), lensed.focus()), (35.0, 700.0), "the document lens follows");
        assert_eq!(lensed.projection(), zoomed.projection(), "and does not overwrite the wheel zoom");

        // A document projection change is applied while preserving the manual zoom ratio.
        let new_doc_fov = 60_f64.to_radians();
        let widened_doc = lensed_doc.with_projection(Projection::Perspective { fov_y: new_doc_fov });
        let followed = place.camera_for(widened_doc);
        let followed_fov = match followed.projection() {
            Projection::Perspective { fov_y } => fov_y,
            other => panic!("expected perspective, got {other:?}"),
        };
        let ratio_before = (zoomed_fov * 0.5).tan() / (base_fov * 0.5).tan();
        let ratio_after = (followed_fov * 0.5).tan() / (new_doc_fov * 0.5).tan();
        assert!((ratio_before - ratio_after).abs() < 1.0e-9, "{ratio_before} vs {ratio_after}");
        assert!(followed_fov > zoomed_fov && followed_fov < new_doc_fov, "it followed the wider document fov");

        // A later wheel notch still works after the document projection change.
        place.zoom(widened_doc, 10.0);
        let further_fov = match place.camera_for(widened_doc).projection() {
            Projection::Perspective { fov_y } => fov_y,
            other => panic!("expected perspective, got {other:?}"),
        };
        assert!(further_fov < followed_fov, "the wheel still zooms after the document sync: {further_fov}");

        // The orthographic height follows the same rules.
        let ortho_doc = base_doc.with_projection(Projection::Orthographic { height: 1_200.0 });
        let mut ortho_place = RenderPlace::new();
        ortho_place.mode = PictureMode::Camera;
        ortho_place.zoom(ortho_doc, 30.0);
        let ortho_height = match ortho_place.camera_for(ortho_doc).projection() {
            Projection::Orthographic { height } => height,
            other => panic!("expected orthographic, got {other:?}"),
        };
        assert!((ortho_height - 1_200.0 * expected_factor).abs() < 1.0e-9);
        assert!(ortho_height < 1_200.0, "the wheel lowered the ortho height");
        let taller_doc = ortho_doc.with_projection(Projection::Orthographic { height: 2_400.0 });
        let followed_height = match ortho_place.camera_for(taller_doc).projection() {
            Projection::Orthographic { height } => height,
            other => panic!("expected orthographic, got {other:?}"),
        };
        assert!((followed_height - 2_400.0 * expected_factor).abs() < 1.0e-9);

        // Settling the wheel on a held picture asks for one debounced full redraw.
        hold(&mut ortho_place);
        ortho_place.zoom(taller_doc, 5.0);
        let settled = Instant::now();
        ortho_place.settle_zoom();
        assert!(ortho_place.has_pending_re_render(), "the wheel asks for a redraw once it pauses");
        assert!(!ortho_place.take_due_re_render(settled), "the debounce holds it");
        assert!(
            ortho_place.take_due_re_render(settled + FULL_REDRAW_DELAY + Duration::from_millis(1)),
            "the settled wheel redraw is due after the debounce"
        );
    }

    #[test]
    fn a_wheel_zoom_reaches_the_camera_recorded_for_the_render() {
        // Y58: the camera_for result is the one the shell plans and records for the render, so a
        // wheel zoom changes the camera the worker traces from, not only the free camera state.
        use scene::Projection;

        let base_fov = 45_f64.to_radians();
        let doc = scene::Camera::new(geom::DVec3::ZERO, 2_000.0)
            .expect("a camera")
            .with_projection(Projection::Perspective { fov_y: base_fov });
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;
        place.zoom(doc, 35.0);
        let zoomed = place.camera_for(doc);
        let expected_fov = match zoomed.projection() {
            Projection::Perspective { fov_y } => fov_y.to_degrees(),
            other => panic!("expected perspective, got {other:?}"),
        };
        assert!(expected_fov < base_fov.to_degrees() - 0.1, "the wheel changed the camera fov");
        let plan = place.plan(zoomed, None).expect("the render plan");
        let request = r#final::Request::new(32, 24, 1).expect("a request");
        let settings = RenderSettings::new(request, 1.0).expect("settings");
        let metadata = crate::cli::render::metadata_of(crate::cli::render::MetadataRequest {
            settings: &settings,
            samples_taken: 1,
            format: r#final::Format::Png8,
            look: &Grade::new(),
            camera: zoomed,
            camera_kind: "free",
            environment: &model::Environment::None,
            plan: &plan,
            area: "full",
            region: None,
            revision: 1,
            device: r#final::DeviceMetadata::default(),
        });
        let recorded = metadata.camera.fov_y_deg.expect("a perspective fov was recorded");
        assert!((recorded - expected_fov).abs() < 1.0e-9, "{recorded} vs {expected_fov}");
        assert!(recorded < base_fov.to_degrees(), "the render record carries the wheel zoom");
    }

    #[test]
    fn a_loaded_environment_map_reaches_the_render_settings_and_no_map_keeps_them_bare() {
        let mut place = RenderPlace::new();
        let request = r#final::Request::new(32, 32, 1).expect("a small request");
        assert!(place.render_settings(request).expect("the settings").environment_map().is_none());
        let image = scene::HdriImage::new(1, 1, vec![[1.0, 1.0, 1.0]]).expect("a texel");
        let map = scene::EnvironmentMap::new(image, 0.0, 1.0).expect("a map");
        place.set_environment_map(Some(map.clone()));
        let settings = place.render_settings(request).expect("the settings");
        assert_eq!(settings.environment_map(), Some(&map), "the map reaches the tracer's render settings");
        place.set_environment_map(None);
        assert!(place.render_settings(request).expect("the settings").environment_map().is_none());
    }
    #[test]
    fn a_camera_burst_coalesces_into_one_pending_draft_without_cancelling_the_running_one() {
        // Y57: a stream of orbit and wheel events must not cancel the draft in flight on every
        // event (Y54's starvation); it coalesces into one pending flag and the next draft starts
        // with the latest camera only after the worker returns the tracer.
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;
        let progress = Arc::new(Progress::new(4));
        let snapshots = Arc::new(Snapshots::new());
        let thread = ready_thread((Err("stopped".to_owned()), None));
        place.draft = Some(Job {
            progress: Arc::clone(&progress),
            snapshots,
            thread,
            kind: WorkKind::Interactive,
            width: 8,
            height: 8,
            total: 4,
            started: Instant::now(),
            inner: None,
            frame: PictureFrame::full(8, 8),
            metadata: test_metadata(),
            inputs: test_inputs(),
        });
        let pinned = scene::Camera::new(geom::DVec3::ZERO, 2_000.0).expect("a camera");
        for step in 0..200 {
            if step % 2 == 0 {
                place.orbit(pinned, 1.0, 0.5);
            } else {
                place.zoom(pinned, 0.25);
                place.settle_zoom();
            }
            assert!(!progress.cancelled(), "the running draft keeps its samples through the burst");
            assert!(place.has_pending_draft(), "the latest camera is owed as one pending draft");
            assert!(!place.take_due_draft(Instant::now()), "no second draft starts while one holds the tracer");
        }
        assert_eq!(place.draft.as_ref().map(|job| Arc::as_ptr(&job.progress)), Some(Arc::as_ptr(&progress)));
        // Once the worker finishes, exactly one fresh draft is due with the latest camera.
        while place.draft.as_ref().is_some_and(|job| !job.thread.is_finished()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let ctx = eframe::egui::Context::default();
        place.poll(&ctx, None);
        assert!(place.draft.is_none());
        assert!(place.has_pending_draft(), "the coalesced draft is due after the worker returns");
        assert!(place.take_due_draft(Instant::now()), "and starts once");
        assert!(!place.has_pending_draft(), "with no queued second job");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_camera_orbit_keeps_a_picture_through_every_draft_and_the_settled_full_run() {
        // Y54: while the hand orbits, the previous good preview stays on screen through cancelled
        // drafts and each new draft replaces it; starting the settled full render keeps the draft
        // until the first full checkpoint replaces it, so no poll leaves the picture empty.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to keep a live render continuous on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;
        place.settings.width = 160;
        place.settings.height = 120;
        place.settings.samples = 16;
        place.settings.auto_size = false;
        place.settings.denoise = true;
        let deadline = Duration::from_secs(10);
        // First draft: wait until the page shows a draft preview.
        place.start_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("the first draft starts");
        let start = Instant::now();
        while !place.is_draft_shown() && start.elapsed() < deadline {
            place.poll(&ctx, Some(&state));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(place.is_draft_shown(), "the first draft shows a preview");
        assert!(place.picture().is_some(), "the first draft is a picture");
        // Simulate a continuous orbit: each move cancels the draft in flight, keeps the preview
        // visible, and starts the next draft from the returned tracer.
        for step in 0..3 {
            let camera_now = place.camera_for(camera);
            place.orbit(camera_now, 6.0 + step as f32, 3.0);
            assert!(place.picture().is_some(), "the preview stays visible while the old draft cancels");
            let start = Instant::now();
            while !place.take_due_draft(Instant::now()) && start.elapsed() < deadline {
                place.poll(&ctx, Some(&state));
                assert!(place.picture().is_some(), "no poll blanks the picture while waiting for the tracer");
                std::thread::sleep(Duration::from_millis(1));
            }
            let turned = place.camera_for(camera);
            place.start_draft(&ctx, Some(&state), frame.clone(), turned, 1).expect("the next draft starts");
            assert!(place.picture().is_some(), "the previous preview holds as the next draft starts");
            let start = Instant::now();
            while place.is_running() || place.draft.is_some() {
                if start.elapsed() > deadline {
                    break;
                }
                place.poll(&ctx, Some(&state));
                assert!(place.picture().is_some(), "the picture stays present throughout a draft");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(place.picture().is_some(), "the draft left a picture");
        }
        // Let go: the full redraw starts after the short debounce and keeps a picture throughout.
        place.settle_camera();
        assert!(!place.take_due_re_render(Instant::now()), "the full redraw is debounced");
        let start = Instant::now();
        while !place.take_due_re_render(Instant::now()) && start.elapsed() < deadline {
            place.poll(&ctx, Some(&state));
            std::thread::sleep(Duration::from_millis(1));
        }
        let camera_now = place.camera_for(camera);
        let plan = place.plan(camera_now, None).expect("the settled plan");
        place.set_plan(Ok(plan));
        place.start(&ctx, Some(&state), frame, camera_now, 1).expect("the settled full render starts");
        assert!(place.picture().is_some(), "the draft stays visible when the full render starts");
        let start = Instant::now();
        while place.is_running() || place.job.is_some() {
            if start.elapsed() > deadline {
                break;
            }
            place.poll(&ctx, Some(&state));
            assert!(place.picture().is_some(), "the full run never blanks the picture");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(!place.is_running(), "the full run settled");
        assert!(place.picture().is_some(), "the settled render is shown");
        assert!(!place.preview_active, "the full render replaced the draft preview");
        place.release(&state);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_continuous_orbit_and_wheel_burst_publishes_drafts_during_motion() {
        // Y57: issue a continuous stream of orbit and wheel moves without waiting for any draft to
        // finish. The running draft must not be cancelled, its snapshots must reach the preview
        // during motion, and successive drafts must start with the latest camera with no queue.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to keep a live render moving on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.mode = PictureMode::Camera;
        place.settings.width = 160;
        place.settings.height = 120;
        place.settings.samples = 16;
        place.settings.auto_size = false;
        let deadline = Duration::from_secs(10);
        // Get a first preview so the picture is present before the burst starts.
        place.start_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("the first draft starts");
        let start = Instant::now();
        while !place.is_draft_shown() && start.elapsed() < deadline {
            place.poll(&ctx, Some(&state));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(place.is_draft_shown(), "the first draft shows a preview");

        let mut drafts_started = 0usize;
        let mut last_preview = place.preview.as_ref().map(|shown| shown.image.clone());
        let mut preview_changes_during_motion = 0usize;
        let mut cancelled_during_motion = false;
        let burst = Instant::now();
        while burst.elapsed() < Duration::from_secs(5) && (drafts_started < 3 || preview_changes_during_motion < 2) {
            // Every iteration is a camera move event, never a wait for a draft to finish.
            let camera_now = place.camera_for(camera);
            place.orbit(camera_now, 2.0, 0.75);
            let camera_now = place.camera_for(camera);
            place.zoom(camera_now, 0.25);
            place.settle_zoom();
            if place.take_due_draft(Instant::now()) {
                let camera_now = place.camera_for(camera);
                place.start_draft(&ctx, Some(&state), frame.clone(), camera_now, 1).expect("the next draft starts");
                drafts_started += 1;
            }
            if let Some(draft) = &place.draft {
                cancelled_during_motion |= draft.progress.cancelled();
            }
            place.poll(&ctx, Some(&state));
            assert!(place.picture().is_some(), "the picture stays visible through the continuous burst");
            if let Some(shown) = &place.preview
                && last_preview.as_ref() != Some(&shown.image)
            {
                preview_changes_during_motion += 1;
                last_preview = Some(shown.image.clone());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        println!(
            "continuous burst: {} drafts started, {} preview updates in {:.1} ms",
            drafts_started,
            preview_changes_during_motion,
            burst.elapsed().as_secs_f64() * 1000.0
        );
        assert!(!cancelled_during_motion, "no draft in the burst was cancelled or starved");
        assert!(drafts_started >= 2, "successive drafts ran while the camera kept moving");
        assert!(preview_changes_during_motion >= 1, "an intermediate draft reached the preview during motion");
        // Let go: the settled full redraw becomes due and replaces the draft cleanly.
        place.settle_camera();
        let start = Instant::now();
        while !place.take_due_re_render(Instant::now()) && start.elapsed() < deadline {
            place.poll(&ctx, Some(&state));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(place.picture().is_some(), "the settled redraw starts without blanking the picture");
        if let Some(job) = place.draft.take() {
            let _ = job.thread.join();
        }
        if let Some(job) = place.job.take() {
            job.progress.cancel();
            let _ = job.thread.join();
        }
        place.release(&state);
    }

    #[test]
    #[ignore = "performance measurement: needs a GPU adapter; prints and asserts the Y43 budgets"]
    fn interactive_and_first_render_timings_meet_the_budget() {
        use std::time::Instant;
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to measure a live render on");
            return;
        };
        let session = crate::scene_build::demo_session().expect("the demo session builds");
        let ctx = eframe::egui::Context::default();
        let workspace = testkit::scratch_dir("render-live-timing").join("settings.json");
        let mut app =
            crate::App::test_app(&ctx, Some(state.clone()), workspace, ui::settings::Settings::default(), session)
                .expect("the app builds");
        let (frame, camera, revision, warm_wait) = {
            let document = app.tabs.active_mut();
            document.render_open = true;
            // The document opened with a background warm-up; the real window gives it the workshop's
            // usual pause before Render/F12, so wait for it as that pause would.
            let waited = Instant::now();
            while !document.render_place.has_tracer() && waited.elapsed() < Duration::from_secs(10) {
                document.render_place.poll(&ctx, Some(&state));
                std::thread::sleep(Duration::from_millis(1));
            }
            let warm = waited.elapsed();
            let frame = document.render_frame().expect("the render frame evaluates");
            let camera = document.camera();
            let revision = document.session.project().revision().get();
            {
                let (settings, _, _, _) = document.render_place.page_parts();
                settings.width = 880;
                settings.height = 600;
                settings.samples = 8;
                settings.auto_size = false;
                settings.denoise = true;
                settings.global_light = true;
                settings.studio = 30.0;
            }
            (frame, camera, revision, warm)
        };
        println!("background warm: {:.1} ms", warm_wait.as_secs_f64() * 1000.0);
        assert!(warm_wait <= Duration::from_secs(3), "the warm-up finishes in the background: {warm_wait:?}");

        // First full render: from spáwn to the first picture published after sample one.
        let started = Instant::now();
        let plan = app.tabs.active_mut().render_place.plan(camera, None).expect("plan");
        let document = app.tabs.active_mut();
        document.render_place.set_plan(Ok(plan));
        document.render_place.start(&ctx, Some(&state), frame.clone(), camera, revision).expect("full starts");
        let mut first_picture = None;
        while document.render_place.is_running() && started.elapsed() < Duration::from_secs(30) {
            document.render_place.poll(&ctx, Some(&state));
            if first_picture.is_none() && document.render_place.picture().is_some() {
                first_picture = Some(started.elapsed());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        document.render_place.wait(&ctx, Some(&state));
        let first_picture = first_picture.expect("the first render publishes a picture");
        println!(
            "first 880 x 600 render: first picture {:.1} ms, done {:.1} ms",
            first_picture.as_secs_f64() * 1000.0,
            started.elapsed().as_secs_f64() * 1000.0
        );
        assert!(
            first_picture <= Duration::from_millis(150),
            "the first render picture is within 150 ms: {first_picture:?}"
        );

        // Interactive draft preview after a camera move, best of three.
        let mut best_draft = Duration::MAX;
        for _ in 0..3 {
            let document = app.tabs.active_mut();
            document.render_place.set_mode(ui::render_page::PictureMode::Camera);
            document.render_place.orbit(camera, 8.0, 4.0);
            let started = Instant::now();
            document
                .render_place
                .start_draft(&ctx, Some(&state), frame.clone(), camera, revision)
                .expect("draft starts");
            while document.render_place.draft.is_some() && started.elapsed() < Duration::from_secs(5) {
                document.render_place.poll(&ctx, Some(&state));
                std::thread::sleep(Duration::from_millis(1));
            }
            best_draft = best_draft.min(started.elapsed());
        }
        println!("interactive draft latency: {:.1} ms", best_draft.as_secs_f64() * 1000.0);
        assert!(
            best_draft <= Duration::from_millis(100),
            "the interactive draft answers within 100 ms: {best_draft:?}"
        );

        // A camera move during a running full render cancels it and brings the draft preview.
        {
            let document = app.tabs.active_mut();
            document.render_place.set_mode(ui::render_page::PictureMode::View);
            {
                let (settings, _, _, _) = document.render_place.page_parts();
                settings.samples = 64;
            }
            let plan = document.render_place.plan(camera, None).expect("plan");
            document.render_place.set_plan(Ok(plan));
            document.render_place.start(&ctx, Some(&state), frame.clone(), camera, revision).expect("full starts");
        }
        std::thread::sleep(Duration::from_millis(80));
        assert!(app.tabs.active().render_place.is_running(), "the long render is in flight");
        let started = Instant::now();
        {
            let document = app.tabs.active_mut();
            document.render_place.set_mode(ui::render_page::PictureMode::Camera);
            document.render_place.orbit(camera, 12.0, 6.0);
        }
        let mut during_full = None;
        while started.elapsed() < Duration::from_secs(3) {
            let frame_now = app.tabs.active_mut().render_frame().expect("the frame stays cached");
            let document = app.tabs.active_mut();
            let now = Instant::now();
            if document.render_place.take_due_draft(now) {
                let camera_now = document.render_place.camera_for(document.camera());
                document
                    .render_place
                    .start_draft(&ctx, Some(&state), frame_now, camera_now, revision)
                    .expect("the draft starts once the cancelled run hands back its tracer");
            }
            document.render_place.poll(&ctx, Some(&state));
            if document.render_place.is_draft_shown() {
                during_full = Some(started.elapsed());
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let during_full = during_full.expect("an interactive preview follows a camera move during a render");
        println!("preview after moving during a full render: {:.1} ms", during_full.as_secs_f64() * 1000.0);
        assert!(
            during_full <= Duration::from_millis(250),
            "cancelling the full render and showing a preview answers within 250 ms: {during_full:?}"
        );
        app.tabs.active_mut().render_place.cancel();
        app.tabs.active_mut().render_place.wait(&ctx, Some(&state));

        // UI frames stay short while a draft is running and while a full render is running.
        let measure_frames = |app: &mut crate::App| -> Duration {
            let mut worst = Duration::ZERO;
            for index in 0..6 {
                let started = Instant::now();
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 840.0))),
                    events: Vec::new(),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    app.frame(ui);
                });
                let elapsed = started.elapsed();
                output.textures_delta.clear();
                if index > 0 {
                    worst = worst.max(elapsed);
                }
            }
            worst
        };
        app.tabs.active_mut().render_place.set_mode(ui::render_page::PictureMode::Camera);
        app.tabs.active_mut().render_place.orbit(camera, 8.0, 4.0);
        app.tabs
            .active_mut()
            .render_place
            .start_draft(&ctx, Some(&state), frame.clone(), camera, revision)
            .expect("draft starts");
        let draft_frame = measure_frames(&mut app);
        app.tabs.active_mut().render_place.cancel();
        app.tabs.active_mut().render_place.wait(&ctx, Some(&state));
        {
            let document = app.tabs.active_mut();
            let (settings, _, _, _) = document.render_place.page_parts();
            settings.samples = 64;
            let plan = document.render_place.plan(camera, None).expect("plan");
            document.render_place.set_plan(Ok(plan));
            document.render_place.start(&ctx, Some(&state), frame.clone(), camera, revision).expect("full starts");
        }
        let full_frame = measure_frames(&mut app);
        app.tabs.active_mut().render_place.cancel();
        app.tabs.active_mut().render_place.wait(&ctx, Some(&state));
        println!(
            "worst UI frame: during draft {:.1} ms, during full render {:.1} ms",
            draft_frame.as_secs_f64() * 1000.0,
            full_frame.as_secs_f64() * 1000.0
        );
        assert!(draft_frame <= Duration::from_millis(33), "draft UI frame within 33 ms: {draft_frame:?}");
        assert!(full_frame <= Duration::from_millis(33), "render UI frame within 33 ms: {full_frame:?}");
        app.tabs.active_mut().render_place.release(&state);
        app.tabs.active_mut().release_target();
        drop(app);
    }

    /// A room lit by an authored key and two named point lights, for a mixed render (Y27).
    fn mixed_fixture() -> (scene::SceneFrame, scene::Camera, r#final::LightIds, Vec<(u64, [f32; 3])>) {
        let (mut frame, camera) = fixture();
        frame.lighting.key_color = [0.7, 0.68, 0.64];
        frame.lighting.key_is_default = false;
        let first_colour = [1.0, 0.9, 0.8];
        let second_colour = [0.8, 0.9, 1.0];
        frame.lighting.points.push(scene::PointLight {
            position: geom::DVec3::new(-400.0, 1200.0, 900.0),
            color: first_colour,
            power: 800.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        frame.lighting.points.push(scene::PointLight {
            position: geom::DVec3::new(500.0, 1100.0, 800.0),
            color: second_colour,
            power: 600.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        let ids = r#final::LightIds {
            key: Some(101),
            suns: Vec::new(),
            points: vec![Some(102), Some(103)],
            areas: Vec::new(),
        };
        let bases = vec![(101, [1.0, 1.0, 1.0]), (102, first_colour), (103, second_colour)];
        (frame, camera, ids, bases)
    }

    /// Relative RMSE of one linear picture against another, against the reference's own power.
    fn picture_error(picture: &Image, reference: &Image) -> f64 {
        let mut squared = 0.0f64;
        let mut power = 0.0f64;
        for (pixel, truth) in picture.linear().iter().zip(reference.linear()) {
            for channel in 0..3 {
                let (pixel, truth) = (f64::from(pixel[channel]), f64::from(truth[channel]));
                squared += (truth - pixel) * (truth - pixel);
                power += truth * truth;
            }
        }
        if power <= 0.0 { f64::INFINITY } else { (squared / power).sqrt() }
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn the_light_mix_recombines_a_switched_light_without_a_new_run_and_keeps_the_scene_alone() {
        // Y27: the Shell keeps the per-light channels of one mixed run; a Scene lights row then
        // switches or scales a light in the kept picture, with no second trace, no job and no
        // document or visibility change.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to mix a finished picture on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera, ids, bases) = mixed_fixture();
        let mut place = RenderPlace::new();
        place.settings.width = 32;
        place.settings.height = 24;
        place.settings.samples = 96;
        place.settings.light_mix = true;
        place.set_light_ids(ids.clone());
        place.set_light_bases(bases.clone());
        place.start(&ctx, Some(&state), frame.clone(), camera, 1).expect("the run starts");
        place.wait(&ctx, Some(&state));
        assert!(matches!(place.stage(), Stage::Done(_)), "the mixed run finished");
        let builds = place.tracer_builds();
        let kept = place.kept.as_ref().expect("the place keeps the picture");
        assert!(kept.pictures.has_mix(), "the run kept per-light channels");
        assert_eq!(kept.pictures.mix_ids(), &[101, 102, 103], "the key and both lamps");
        assert!(
            place.render_settings(r#final::Request::new(32, 24, 96).expect("a request")).expect("settings").light_mix(),
            "the Light mix tick reaches the next run's settings"
        );
        let lamp = model::Id::new(103).expect("a light id");
        let row = place.mix_option(lamp).expect("the lamp has a kept-mix row");
        assert!(row.on && (row.strength - 100.0).abs() < 1e-6, "the row starts as traced");
        let shown_before = place.shown.as_ref().expect("shown").image.clone();

        // Switch the second lamp off in the mix: the picture recomposes at once, with no run.
        assert!(place.edit_mix(Some(&state), MixEdit::Switch { id: lamp, on: false }), "the mix recomposed");
        assert!(!place.is_running(), "a mix switch starts no run");
        assert!(place.job.is_none(), "and no worker thread");
        assert!(!place.take_due_re_render(Instant::now()), "and asks for no redraw");
        assert_eq!(place.tracer_builds(), builds, "no second trace tree");
        assert!(matches!(place.stage(), Stage::Done(_)), "the finished stage stays finished");
        assert!(!place.mix_option(lamp).expect("row").on, "the row follows the mix");
        assert_ne!(place.shown.as_ref().expect("shown").image, shown_before, "the shown picture moved");
        assert!(place.saved.is_none(), "an earlier save describes an earlier picture");
        place.settings.denoise = true;
        let _ = place.poll(&ctx, Some(&state));
        assert!(!place.is_running());

        // The recombined picture matches a render done with that light removed from the frame.
        let mut without = frame.clone();
        without.lighting.points.truncate(1);
        let mut reference = RenderPlace::new();
        reference.settings.width = 32;
        reference.settings.height = 24;
        reference.settings.samples = 96;
        reference.start(&ctx, Some(&state), without, camera, 1).expect("the reference starts");
        reference.wait(&ctx, Some(&state));
        let switched = &place.kept.as_ref().expect("kept").pictures;
        let target = &reference.kept.as_ref().expect("kept reference").pictures;
        let error = picture_error(switched.raw(), target.raw());
        println!("the switched-off mix raw picture is {:.2}% off the light-off render", error * 100.0);
        assert!(error < 0.05, "the switched-off mix is the light-off render: {error}");

        // Strength and colour edits recombine the same kept channels, still with no run.
        let first = model::Id::new(102).expect("a light id");
        assert!(place.edit_mix(Some(&state), MixEdit::Strength { id: first, percent: 150.0 }));
        assert_eq!(place.mix_option(first).expect("row").strength, 150.0);
        assert!(place.edit_mix(Some(&state), MixEdit::Colour { id: first, colour: [1.0, 0.5, 0.2] }));
        assert_eq!(place.mix_option(first).expect("row").colour, [1.0, 0.5, 0.2]);
        assert!(!place.is_running(), "strength and colour trace nothing");
        assert_eq!(place.tracer_builds(), builds);

        // Switching the lamp back on returns the all-on picture byte for byte: the kept all-on pair
        // is what the identity mix hands back.
        assert!(place.edit_mix(Some(&state), MixEdit::Switch { id: lamp, on: true }));
        assert!(place.edit_mix(Some(&state), MixEdit::Strength { id: first, percent: 100.0 }));
        assert!(place.edit_mix(
            Some(&state),
            MixEdit::Colour {
                id: first,
                colour: bases.iter().find(|(id, _)| *id == 102).map_or([1.0; 3], |(_, c)| *c)
            }
        ));
        let back_on = &place.kept.as_ref().expect("kept").pictures;
        let after = kitchen_placeholder(&ctx, &state, &frame, camera, &ids, &bases);
        assert_eq!(back_on.raw(), &after.raw, "all lights back on is the all-on raw picture byte for byte");
        assert_eq!(back_on.filtered(), &after.filtered, "and the all-on filtered picture");
        place.release(&state);
        reference.release(&state);
    }

    /// One plain mixed render of `frame`, for comparing the all-on picture a recombination returns.
    struct AllOn {
        raw: Image,
        filtered: Image,
    }

    fn kitchen_placeholder(
        ctx: &eframe::egui::Context,
        state: &egui_wgpu::RenderState,
        frame: &scene::SceneFrame,
        camera: scene::Camera,
        ids: &r#final::LightIds,
        bases: &[(u64, [f32; 3])],
    ) -> AllOn {
        let mut place = RenderPlace::new();
        place.settings.width = 32;
        place.settings.height = 24;
        place.settings.samples = 96;
        place.settings.light_mix = true;
        place.set_light_ids(ids.clone());
        place.set_light_bases(bases.to_vec());
        place.start(ctx, Some(state), frame.clone(), camera, 1).expect("the all-on run starts");
        place.wait(ctx, Some(state));
        let kept = place.kept.as_ref().expect("the all-on picture is kept");
        AllOn { raw: kept.pictures.raw().clone(), filtered: kept.pictures.filtered().clone() }
    }
    #[test]
    fn the_render_place_plan_carries_a_crop_and_a_region() {
        // Y28: the shell's plan turns the page's area settings into the one tracer request: the
        // camera frame stays the chosen size, the output is the rectangle, and the request is
        // padded for the filter. A rectangle outside the frame is a sentence with its numbers.
        let (frame, camera) = fixture();
        let _ = frame;
        let mut place = RenderPlace::new();
        {
            let (settings, _, _, _) = place.page_parts();
            settings.width = 64;
            settings.height = 48;
            settings.samples = 4;
            settings.auto_size = false;
            settings.denoise = true;
            settings.area = ui::render_page::RenderArea::Crop;
            settings.crop_x = 16;
            settings.crop_y = 16;
            settings.crop_width = 24;
            settings.crop_height = 16;
        }
        let plan = place.plan(camera, None).expect("the crop plans");
        assert_eq!(plan.output_size(), (24, 16), "the output image is the rectangle's size");
        assert_eq!((plan.request.frame_width(), plan.request.frame_height()), (64, 48), "the camera frame is whole");
        let window = plan.request.window();
        let pad = r#final::denoise_pad_rows();
        assert_eq!(
            (window.x, window.y, window.width, window.height),
            (16 - pad, 16 - pad, 24 + 2 * pad, 16 + 2 * pad),
            "the traced window is the rectangle with its filter margin"
        );
        assert_eq!((plan.request.width(), plan.request.height()), (window.width, window.height));
        assert!(plan.inner.is_some());

        // Without the filter there is no margin: the request is the rectangle itself.
        place.settings.denoise = false;
        let bare = place.plan(camera, None).expect("the unfiltered crop plans");
        assert_eq!(
            (bare.request.window().x, bare.request.window().y, bare.request.width(), bare.request.height()),
            (16, 16, 24, 16)
        );

        // A rectangle leaving the frame is refused with a sentence naming the numbers.
        place.settings.crop_x = 50;
        let error = place.plan(camera, None).expect_err("a crop outside the frame is refused");
        assert!(error.contains("24") && error.contains("50") && error.contains("64"), "{error}");
        assert!(error.contains("frame"), "{error}");

        // A region frames the chosen node's projected world box with the same plan.
        let project = testkit::sample_project();
        let region = project
            .query(&model::NodeQuery::any())
            .into_iter()
            .find(|id| *id != project.root().id() && project.bounds_world(*id).is_some())
            .expect("the sample project has a node with a box");
        let (min, max) = project.bounds_world(region).expect("a box");
        let centre = (min + max) * 0.5;
        let radius = (max - min).length().max(100.0);
        let camera = scene::Camera::new(centre, radius * 2.5 + 500.0).expect("a fitting camera");
        {
            let (settings, _, _, _) = place.page_parts();
            settings.width = 256;
            settings.height = 192;
            settings.area = ui::render_page::RenderArea::Region;
            settings.region = Some(region);
            settings.denoise = true;
        }
        let plan = place.plan(camera, Some(&project)).expect("the region plans");
        let rect = crate::render_plan::region_rect(&project, region, camera, 256, 192).expect("the region rect");
        assert_eq!(plan.output_size(), (rect.width, rect.height), "the output is the node's region");
        assert!(plan.request.window().width >= rect.width);
        assert_eq!(
            place.region_frame(camera, Some(&project)),
            Some(ui::render_page::FrameRect { x: rect.x, y: rect.y, width: rect.width, height: rect.height }),
            "the shell hands the page the same projected rectangle the plan frames (Y44)"
        );
        // A region with no node chosen is a sentence, not the whole frame by accident.
        place.settings.region = None;
        let error = place.plan(camera, Some(&project)).expect_err("a region needs a node");
        assert!(error.contains("node"), "{error}");
        assert_eq!(place.region_frame(camera, Some(&project)), None, "and no frame is drawn for it");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_crop_render_outputs_the_rectangle_and_matches_the_full_render_pixels() {
        // Y28: the Render place renders the same request the CLI builds for a crop; the output is
        // the rectangle's own pixels, and with the filter on the padded margin makes them the full
        // render's pixels over that rectangle.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to render a crop on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let render = |place: &mut RenderPlace| {
            place.settings.width = 64;
            place.settings.height = 48;
            place.settings.samples = 4;
            place.settings.auto_size = false;
            place.settings.denoise = true;
            let plan = place.plan(camera, None).expect("the plan");
            place.set_plan(Ok(plan));
            place.start(&ctx, Some(&state), frame.clone(), camera, 1).expect("the run starts");
            place.wait(&ctx, Some(&state));
        };
        let mut full = RenderPlace::new();
        full.settings.area = ui::render_page::RenderArea::Full;
        render(&mut full);
        let full_raw = full.kept.as_ref().expect("the full picture").pictures.raw().clone();
        let full_filtered = full.kept.as_ref().expect("the full picture").pictures.filtered().clone();
        assert_eq!((full_raw.width(), full_raw.height()), (64, 48));

        let (crop_x, crop_y, crop_width, crop_height) = (16, 16, 24, 16);
        let mut cropped = RenderPlace::new();
        {
            let (settings, _, _, _) = cropped.page_parts();
            settings.area = ui::render_page::RenderArea::Crop;
            settings.crop_x = crop_x;
            settings.crop_y = crop_y;
            settings.crop_width = crop_width;
            settings.crop_height = crop_height;
        }
        render(&mut cropped);
        match cropped.stage() {
            Stage::Done(run) => assert_eq!((run.width, run.height, run.done), (24, 16, 4)),
            other => panic!("the crop run reported {other:?}"),
        }
        let picture = cropped.kept.as_ref().expect("the crop picture").pictures.clone();
        assert_eq!((picture.raw().width(), picture.raw().height()), (24, 16), "the output image is the crop");
        let raw = picture.raw();
        let filtered = picture.filtered();
        for y in 0..crop_height {
            for x in 0..crop_width {
                let expected = full_raw.radiance_at(crop_x + x, crop_y + y).expect("the full pixel");
                assert_eq!(
                    raw.radiance_at(x, y).expect("the crop pixel"),
                    expected,
                    "the raw crop pixel ({x},{y}) is the full render's own"
                );
                let expected_filtered =
                    full_filtered.radiance_at(crop_x + x, crop_y + y).expect("the full filtered pixel");
                assert_eq!(
                    filtered.radiance_at(x, y).expect("the crop filtered pixel"),
                    expected_filtered,
                    "the filtered crop pixel ({x},{y}) is the full render's own"
                );
            }
        }
        assert_eq!(
            cropped.picture().map(|picture| (picture.width, picture.height)),
            Some((24, 16)),
            "the page draws the crop at the rectangle's own size"
        );
        assert_eq!(
            cropped.picture().map(|picture| picture.frame),
            Some(ui::render_page::PictureFrame {
                x: 16,
                y: 16,
                width: 24,
                height: 16,
                frame_width: 64,
                frame_height: 48,
            }),
            "and reports the frame rectangle those pixels cover (Y44)"
        );
        full.release(&state);
        cropped.release(&state);
    }
    #[test]
    fn the_latest_wins_queue_never_accumulates_and_never_starves_final_or_draft() {
        // Y66: one pending slot, newest generation wins; a new request cancels the running one,
        // an old pending request is returned cancelled, a progressive preview is refused while a
        // final render is current or pending, and movement after a final still runs.
        fn tagged(generation: u64, kind: WorkKind, progress: &Arc<Progress>) -> Tagged<u32> {
            Tagged { generation, revision: 1, kind, progress: Arc::clone(progress), payload: generation as u32 }
        }
        let mut queue: LatestWins<u32> = LatestWins::default();
        let p1 = Arc::new(Progress::new(1));
        assert!(matches!(queue.enqueue(tagged(1, WorkKind::Interactive, &p1)), Enqueued::Accepted { replaced: None }));
        let first = queue.take_next().expect("the first request runs");
        assert_eq!(first.generation, 1);
        assert!(queue.take_next().is_none(), "only one request runs at a time");

        let p2 = Arc::new(Progress::new(1));
        let p3 = Arc::new(Progress::new(1));
        assert!(matches!(queue.enqueue(tagged(2, WorkKind::Interactive, &p2)), Enqueued::Accepted { replaced: None }));
        assert!(p1.cancelled(), "a newer generation cancels the running one at its next batch boundary");
        match queue.enqueue(tagged(3, WorkKind::Interactive, &p3)) {
            Enqueued::Accepted { replaced: Some(old) } => {
                assert_eq!(old.generation, 2, "only the newest pending request survives");
                assert!(p2.cancelled(), "the replaced pending request is cancelled");
            }
            other => panic!("expected a replaced pending request, got {}", matches!(other, Enqueued::Accepted { .. })),
        }
        queue.finish(1);
        let third = queue.take_next().expect("the newest pending request runs next");
        assert_eq!(third.generation, 3, "no stale accumulation: generation 3 runs, not 2");

        // Explicit Final is current: an automatic Progressive request is refused, not queued over it.
        queue.finish(3);
        let final_p = Arc::new(Progress::new(1));
        assert!(matches!(queue.enqueue(tagged(4, WorkKind::Final, &final_p)), Enqueued::Accepted { .. }));
        let final_req = queue.take_next().expect("the final request runs");
        assert_eq!(final_req.generation, 4);
        let prog_p = Arc::new(Progress::new(1));
        match queue.enqueue(tagged(5, WorkKind::Progressive, &prog_p)) {
            Enqueued::Refused(request) => assert_eq!(request.generation, 5),
            _ => panic!("Progressive must not supersede an explicit Final render"),
        }
        assert!(!final_p.cancelled(), "the final render keeps running while the camera stays still");

        // New movement after the explicit Final is a newer Interactive request: it supersedes it.
        let move_p = Arc::new(Progress::new(1));
        assert!(matches!(queue.enqueue(tagged(6, WorkKind::Interactive, &move_p)), Enqueued::Accepted { .. }));
        assert!(final_p.cancelled(), "movement supersedes the Final render instead of being starved by it");
        queue.finish(4);
        let moved = queue.take_next().expect("the interactive request runs");
        assert_eq!(moved.generation, 6);

        // Stop clears the pending slot and cancels the running request.
        queue.finish(6);
        let pending_p = Arc::new(Progress::new(1));
        queue.enqueue(tagged(7, WorkKind::Interactive, &pending_p));
        let stopped = queue.stop().expect("the pending request is handed back on stop");
        assert_eq!(stopped.generation, 7);
        assert!(pending_p.cancelled());
        assert!(queue.stopped());
    }

    #[ignore = "GPU tests paused (owner, 2026-12-25)"]
    #[test]
    fn a_preview_request_uses_the_adaptive_band_and_progressive_accumulates_samples() {
        // Y68: one Sample for Interactive Preview inside 320–480 px, the Progressive Preview
        // inside 480–960 px with its bounded time budget, and the final request never uses the
        // preview scale.
        assert_eq!(draft_size_for(1920, 1080, INTERACTIVE_MIN_LONG_SIDE), (320, 180));
        assert_eq!(draft_size_for(1920, 1080, INTERACTIVE_MAX_LONG_SIDE), (480, 270));
        assert_eq!(draft_size_for(1920, 1080, PROGRESSIVE_MIN_LONG_SIDE), (480, 270));
        assert_eq!(draft_size_for(1920, 1080, PROGRESSIVE_MAX_LONG_SIDE), (960, 540));
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to check preview requests on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::live_pane();
        place.settings.width = 1920;
        place.settings.height = 1080;
        place.settings.auto_size = false;
        place.set_performance(PerformanceMode::Interactive);
        place.start_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("draft starts");
        {
            let job = place.draft.as_ref().expect("a draft job");
            assert_eq!((job.width, job.height, job.total), (320, 180, 1), "Interactive is 320 px and one sample");
        }
        place.cancel();
        place.wait(&ctx, Some(&state));

        place.set_performance(PerformanceMode::Balanced);
        place.start_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("draft starts");
        {
            let job = place.draft.as_ref().expect("a draft job");
            assert_eq!(
                (job.width, job.height, job.total),
                (480, 270, 1),
                "Balanced interactive is 480 px and one sample"
            );
        }
        place.cancel();
        place.wait(&ctx, Some(&state));

        place.set_performance(PerformanceMode::Maximum);
        place.start_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("draft starts");
        {
            let job = place.draft.as_ref().expect("a draft job");
            assert_eq!((job.width, job.height, job.total), (480, 270, 1));
        }
        place.cancel();
        place.wait(&ctx, Some(&state));

        place.set_performance(PerformanceMode::Maximum);
        place.start_progressive(&ctx, Some(&state), frame.clone(), camera, 1).expect("progressive starts");
        {
            let job = place.draft.as_ref().expect("a progressive job");
            assert_eq!(
                (job.width, job.height, job.total),
                (960, 540, 16),
                "Progressive is up to 960 px and accumulates bounded samples"
            );
        }
        place.cancel();
        place.wait(&ctx, Some(&state));
    }

    #[ignore = "GPU tests paused (owner, 2026-12-25)"]
    #[test]
    fn a_still_progressive_preview_accumulates_samples_while_the_camera_stays_still() {
        // Y68: a Progressive Preview publishes intermediate checkpoints as samples accumulate
        // and finishes within its bounded sample/time budget without replacing the final image.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to measure progressive accumulation on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::live_pane();
        place.settings.width = 320;
        place.settings.height = 180;
        place.settings.auto_size = false;
        place.set_performance(PerformanceMode::Balanced);
        place.start_progressive(&ctx, Some(&state), frame, camera, 1).expect("progressive starts");
        assert_eq!(place.draft.as_ref().map(|job| job.total), Some(16));
        let mut saw_running = false;
        let mut progressed = false;
        let mut max_done = 0u32;
        let started = Instant::now();
        while place.draft.is_some() && started.elapsed() < Duration::from_secs(10) {
            place.poll(&ctx, Some(&state));
            if let Some(job) = &place.draft {
                saw_running = true;
                max_done = max_done.max(job.progress.done());
                if job.progress.done() >= 1 {
                    progressed = true;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        place.poll(&ctx, Some(&state));
        println!(
            "progressive preview finished in {:.1} ms, max observed done {max_done}",
            started.elapsed().as_secs_f64() * 1000.0
        );
        assert!(place.draft.is_none(), "the progressive preview finishes within its bounded budget");
        assert!(saw_running || progressed || place.is_draft_shown(), "the progressive job ran and published");
        assert!(place.picture().is_some(), "the accumulated preview picture is shown");
        match place.stage() {
            Stage::Done(run) => {
                println!(
                    "progressive preview picture {} x {}, done {}, total {}",
                    run.width, run.height, run.done, run.total
                );
                assert!(run.done >= 1 && run.done <= 16, "the bounded budget kept 1..=16 samples: {}", run.done);
                assert!(run.width <= 640 && run.height <= 360, "the preview stays within the progressive band");
            }
            other => panic!("a progressive preview finished as {other:?}"),
        }
    }

    #[ignore = "GPU tests paused (owner, 2026-12-25)"]
    #[test]
    fn an_explicit_final_render_is_identical_under_every_performance_mode() {
        // Y68: the performance mode changes preview policy only; Final Render keeps the exact
        // requested resolution, samples and full-quality picture under Interactive/Balanced/Maximum.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to compare final renders across modes on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.settings.width = 48;
        place.settings.height = 32;
        place.settings.samples = 4;
        place.settings.auto_size = false;
        place.settings.denoise = false;
        let mut pictures = Vec::new();
        for mode in PerformanceMode::ALL {
            place.set_performance(mode);
            place.start(&ctx, Some(&state), frame.clone(), camera, 1).expect("final starts");
            place.wait(&ctx, Some(&state));
            let kept = place.kept.as_ref().expect("the final picture is kept");
            assert_eq!((kept.pictures.raw().width(), kept.pictures.raw().height()), (48, 32));
            assert_eq!(kept.pictures.samples_taken(), 4, "the full sample count is kept");
            pictures.push((kept.pictures.raw().clone(), kept.pictures.filtered().clone()));
        }
        assert_eq!(pictures[0], pictures[1], "Balanced and Interactive draw the same final picture");
        assert_eq!(pictures[0], pictures[2], "Maximum does not degrade the final picture");
        place.release(&state);
    }

    #[test]
    fn preview_modes_use_the_interactive_and_progressive_batch_targets() {
        // Y70/Y68: under the default Balanced performance mode camera drafts stay in the 8 ms
        // interactive band and Progressive Preview uses the 16 ms Balanced band; both p95
        // budgets stay inside 16 ms.
        assert_eq!(
            preview_batch_target(WorkKind::Interactive, PerformanceMode::Balanced),
            r#final::INTERACTIVE_BATCH_TARGET
        );
        assert_eq!(
            preview_batch_target(WorkKind::Progressive, PerformanceMode::Balanced),
            r#final::PROGRESSIVE_BATCH_TARGET
        );
        assert_eq!(preview_batch_target(WorkKind::Interactive, PerformanceMode::Balanced), Duration::from_millis(8));
        assert_eq!(preview_batch_target(WorkKind::Progressive, PerformanceMode::Balanced), Duration::from_millis(16));
        assert!(preview_batch_target(WorkKind::Progressive, PerformanceMode::Balanced) <= Duration::from_millis(16));
        assert_eq!(r#final::DEFAULT_BATCH_TARGET, r#final::PROGRESSIVE_BATCH_TARGET);
    }

    #[test]
    fn a_still_live_pane_promotes_to_progressive_and_new_movement_returns_interactive() {
        // Y66: opening a pane is Interactive Preview; after 800 ms of stillness (inside the
        // 600–1000 ms band) it promotes to Progressive Preview; a new movement returns Interactive.
        let mut place = RenderPlace::live_pane();
        place.started = true;
        assert_eq!(place.preview_mode(), PreviewMode::Interactive, "a pane opens in Interactive Preview");
        let start = Instant::now();
        place.still_since = Some(start);
        assert!(!place.take_due_progressive(start + Duration::from_millis(600)), "still interactive at 600 ms");
        assert!(!place.take_due_progressive(start + Duration::from_millis(799)), "not yet at 799 ms");
        assert!(place.take_due_progressive(start + PROGRESSIVE_DELAY), "promotes at the 800 ms delay");
        assert_eq!(place.preview_mode(), PreviewMode::Progressive, "Progressive Preview after stillness");

        let pinned = scene::Camera::new(geom::DVec3::ZERO, 2_000.0).expect("a camera");
        place.orbit(pinned, 4.0, 2.0);
        assert_eq!(place.preview_mode(), PreviewMode::Interactive, "movement returns to Interactive Preview");
        assert!(!place.take_due_progressive(start + Duration::from_secs(5)), "a pending draft blocks promotion");
        place.draft_due = None;
        let moved_at = Instant::now();
        assert!(place.take_due_progressive(moved_at + PROGRESSIVE_DELAY), "stillness promotes again");
        assert_eq!(place.preview_mode(), PreviewMode::Progressive);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn the_persistent_worker_outlives_draft_progressive_and_final_without_a_restart_storm() {
        // Y66: one persistent worker thread serves Interactive, Progressive and Final requests in
        // the same place; the thread id and the tracer build count do not change between them.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to measure the persistent render worker on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::live_pane();
        place.settings.width = 32;
        place.settings.height = 24;
        place.settings.samples = 1;
        place.settings.auto_size = false;
        place.start_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("draft starts");
        while place.draft.is_some() {
            place.poll(&ctx, Some(&state));
            std::thread::sleep(Duration::from_millis(1));
        }
        let thread_id = place.worker_thread_id().expect("the persistent worker exists");
        let builds = place.tracer_builds().expect("the worker tracks its tracer");
        place.start_progressive(&ctx, Some(&state), frame.clone(), camera, 1).expect("progressive starts");
        while place.draft.is_some() {
            place.poll(&ctx, Some(&state));
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(place.worker_thread_id(), Some(thread_id), "Progressive reuses the same worker thread");
        assert_eq!(place.tracer_builds(), Some(builds), "Progressive reuses the same tracer");
        place.start(&ctx, Some(&state), frame, camera, 1).expect("final starts");
        place.wait(&ctx, Some(&state));
        assert_eq!(place.worker_thread_id(), Some(thread_id), "Final reuses the same worker thread");
        assert_eq!(place.tracer_builds(), Some(builds), "Final reuses the same tracer");
        assert!(!place.stage().is_running(), "the final run finished on that worker");
        place.release(&state);
    }
    #[test]
    fn reset_adjustments_returns_neutral_values_and_kept_mix_without_tracing() {
        let mut place = RenderPlace::new();
        hold(&mut place);
        place.settings.exposure = 2.0;
        place.settings.look_curve = LookCurve::Agx;
        place.settings.temperature = 9000.0;
        place.settings.tint = 20.0;
        place.settings.contrast = 130.0;
        place.settings.denoise = false;
        place.settings.denoise_strength = 25.0;
        place.mix = Some(MixState {
            lights: vec![MixLightState {
                id: 7,
                on: false,
                strength: 2.5,
                colour: [0.2, 0.3, 0.4],
                base: [1.0, 0.9, 0.8],
            }],
        });
        assert!(place.denoise_available(), "hold keeps a filtered pair");
        assert!(!place.reset_adjustments(None), "no device means no immediate texture rewrite");
        assert_eq!(place.settings.exposure, 1.0);
        assert!(place.settings.look_is_neutral());
        assert!(place.settings.denoise);
        assert_eq!(place.settings.denoise_strength, 100.0);
        let light = &place.mix.as_ref().expect("the kept mix stays until another run").lights[0];
        assert!(light.on && (light.strength - 1.0).abs() < f32::EPSILON);
        assert_eq!(light.colour, light.base);
        assert!(place.kept.as_ref().expect("kept").filtered_available);
    }

    #[test]
    fn overlay_preview_respects_frame_cap_chosen_samples_and_budget() {
        // Y69: the overlay follows the chosen quality samples and time budget through the preview
        // pipeline, caps its side to the on-screen frame, and keeps interactive at one sample.
        let mut place = RenderPlace::overlay();
        let mut settings = Settings::draft();
        settings.width = 1920;
        settings.height = 1080;
        settings.samples = 8;
        settings.budget_seconds = 0;
        settings.performance = PerformanceMode::Balanced;
        place.prepare_overlay(settings.clone(), OverlayLimits { long_side: 320, samples: 8, budget_seconds: None });
        assert_eq!(place.overlay_preview_plan(WorkKind::Interactive), (320, 1, PROGRESSIVE_TIME_BUDGET_SECONDS));
        assert_eq!(place.overlay_preview_plan(WorkKind::Progressive), (320, 8, PROGRESSIVE_TIME_BUDGET_SECONDS));
        // A large frame lets the adaptive band win over the frame cap.
        place.prepare_overlay(
            settings.clone(),
            OverlayLimits { long_side: 1280, samples: 32, budget_seconds: Some(5.0) },
        );
        assert_eq!(place.overlay_preview_plan(WorkKind::Progressive), (PROGRESSIVE_LONG_SIDE, 32, 5.0));
        // A tiny frame still respects the tracer's floor.
        place.prepare_overlay(settings, OverlayLimits { long_side: 1, samples: 4096, budget_seconds: Some(0.5) });
        let (side, samples, budget) = place.overlay_preview_plan(WorkKind::Progressive);
        assert_eq!(side, r#final::MIN_SIDE, "the cap clamps to the tracer's minimum side");
        assert_eq!(samples, 4096, "a chosen sample count reaches the progressive request");
        assert_eq!(budget, 0.5, "a chosen time budget reaches the preview settings");
    }

    #[test]
    fn clearing_an_overlay_cancels_and_drops_its_run_and_picture_state() {
        // Y69: Cancel/Clear/auto-clear drop the overlay's run and picture but keep the persistent
        // worker, so the next overlay does not rebuild the tracer.
        let mut place = RenderPlace::overlay();
        place.prepare_overlay(Settings::draft(), OverlayLimits { long_side: 480, samples: 8, budget_seconds: None });
        place.hold_test_draft();
        assert!(place.overlay_is_running());
        place.clear_overlay(None);
        assert!(!place.overlay_is_running());
        assert!(place.overlay_run().is_none(), "no stale progress is left behind");
        assert!(place.picture().is_none());
        assert_eq!(place.stage(), Stage::Idle);
    }

    #[test]
    fn an_overlay_only_promotes_progressive_when_it_has_samples_to_accumulate() {
        let mut place = RenderPlace::overlay();
        place.prepare_overlay(Settings::draft(), OverlayLimits { long_side: 480, samples: 8, budget_seconds: None });
        place.mode = PictureMode::Camera;
        place.live_pane = true;
        place.started = true;
        place.preview_mode = PreviewMode::Interactive;
        place.still_since = Some(Instant::now());
        let due = Instant::now() + Duration::from_millis(900);
        assert!(place.take_due_overlay_progressive(due), "a chosen 8 samples promotes to progressive");
        place.preview_mode = PreviewMode::Interactive;
        place.still_since = Some(Instant::now());
        place.overlay_limits = Some(OverlayLimits { long_side: 480, samples: 1, budget_seconds: None });
        assert!(!place.take_due_overlay_progressive(due), "one chosen sample needs no progressive run");
        assert!(place.still_since.is_none(), "and stops the still-preview timer");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn an_overlay_preview_caps_its_resolution_and_accumulates_to_the_chosen_samples() {
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to run an overlay preview");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::overlay();
        let mut settings = Settings::draft();
        settings.width = 1920;
        settings.height = 1080;
        settings.samples = 4;
        settings.bounces = 8;
        settings.auto_size = false;
        settings.denoise = false;
        settings.global_light = false;
        place.prepare_overlay(settings, OverlayLimits { long_side: 320, samples: 4, budget_seconds: Some(5.0) });
        place.start_overlay_draft(&ctx, Some(&state), frame.clone(), camera, 1).expect("the overlay draft starts");
        place.wait(&ctx, Some(&state));
        let draft = place.overlay_run().expect("the overlay draft finished");
        assert_eq!(draft.done, 1, "the draft is one sample");
        let picture = place.picture().expect("the draft published a picture");
        assert_eq!(picture.width.max(picture.height), 320, "the frame cap limits the preview long side");
        assert_eq!(
            u64::from(picture.width) * 1080,
            u64::from(picture.height) * 1920,
            "the overlay preview keeps the camera film aspect"
        );
        let due = Instant::now() + Duration::from_millis(900);
        assert!(place.take_due_overlay_progressive(due), "the still overlay promotes to progressive");
        place.start_overlay_progressive(&ctx, Some(&state), frame, camera, 1).expect("the overlay progressive starts");
        place.wait(&ctx, Some(&state));
        let run = place.overlay_run().expect("the progressive preview finished");
        assert_eq!(run.total, 4, "it accumulates toward the chosen sample count");
        assert!((1..=4).contains(&run.done), "and reports the samples it took: {}", run.done);
        assert_eq!(
            place.picture().expect("progressive picture").width.max(place.picture().expect("picture").height),
            320
        );
        place.clear_overlay(Some(&state));
        assert!(place.picture().is_none(), "clearing hands the overlay picture texture back");
        assert_eq!(place.stage(), Stage::Idle);
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn fast_overlay_timing_probe_reports_first_picture_done_cancel_and_ui_frame() {
        use std::time::Instant;
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to measure the fast overlay on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let workspace = testkit::scratch_dir("overlay-timing").join("settings.json");
        let mut session = engine::Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let root = session.project().root().id();
        let target = [testkit::millimetres(450), testkit::millimetres(100), testkit::millimetres(400)];
        let create = serde_json::to_value(engine::CameraCreate {
            parent: root,
            name: "Camera".to_owned(),
            placement: model::Placement::new(geom::DVec3::new(450.0, 900.0, 1000.0), geom::DQuat::IDENTITY)
                .expect("a placement"),
            projection: model::CameraProjection::DEFAULT,
            look_at: Some(target),
        })
        .expect("camera params");
        let camera = session
            .dispatch(engine::scene_cmds::CAMERA_CREATE_ID, &create)
            .expect("camera created")
            .created_id()
            .expect("a camera id");
        session
            .dispatch(
                engine::scene_cmds::SCENE_ACTIVE_CAMERA_SET_ID,
                &serde_json::to_value(engine::scene_cmds::SceneActiveCameraSet { camera: Some(camera) })
                    .expect("active camera params"),
            )
            .expect("camera active");
        let mut app =
            crate::App::test_app(&ctx, Some(state.clone()), workspace, ui::settings::Settings::default(), session)
                .expect("the app builds");
        {
            let document = app.tabs.active_mut();
            let active = document.layout.active();
            document
                .layout
                .leaf_mut(active)
                .expect("the active leaf exists")
                .set_camera_mode(crate::view_layout::CameraMode::Authored(camera));
            let (render, _, _, _) = document.render_place.page_parts();
            render.samples = 8;
            render.bounces = 8;
            render.denoise = false;
            render.global_light = true;
            render.studio = 40.0;
            let waited = Instant::now();
            while !document.render_overlay.place().has_tracer() && waited.elapsed() < Duration::from_secs(10) {
                document.render_overlay.place_mut().poll(&ctx, Some(&state));
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 840.0));
        let frame_once = |app: &mut crate::App, ctx: &egui::Context| -> Duration {
            let started = Instant::now();
            let mut output = ctx.run_ui(
                egui::RawInput { screen_rect: Some(screen), events: Vec::new(), ..Default::default() },
                |ui| {
                    let _ = app.frame(ui);
                },
            );
            output.textures_delta.clear();
            started.elapsed()
        };
        let _ = frame_once(&mut app, &ctx);
        let started = Instant::now();
        app.tabs.active_mut().start_render_overlay(&ctx, Some(&state), ui::TransformMode::Select, None);
        let mut first = None;
        let mut worst_ui = Duration::ZERO;
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut done_at = None;
        while Instant::now() < deadline {
            worst_ui = worst_ui.max(frame_once(&mut app, &ctx));
            let document = app.tabs.active();
            if first.is_none() && document.render_overlay.place().picture().is_some() {
                first = Some(started.elapsed());
            }
            if let Some(run) = document.render_overlay.place().overlay_run()
                && !document.render_overlay.place().overlay_is_running()
                && run.done >= 8
            {
                done_at = Some(started.elapsed());
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let first = first.expect("the overlay publishes a first picture");
        let done = done_at.expect("the overlay reaches 8 samples");
        // Clear/Cancel control cost: the UI action cancels and drops the overlay state immediately;
        // the worker stops at its existing batch boundary (Y65/Y70 cancel budget).
        app.tabs.active_mut().start_render_overlay(&ctx, Some(&state), ui::TransformMode::Select, None);
        let cancel_started = Instant::now();
        app.tabs.active_mut().clear_render_overlay_with(Some(&state));
        let cancel = cancel_started.elapsed();
        println!(
            "fast overlay: first picture {:.1} ms, done {:.1} ms, cancel/clear {:.2} ms, worst UI frame {:.2} ms",
            first.as_secs_f64() * 1000.0,
            done.as_secs_f64() * 1000.0,
            cancel.as_secs_f64() * 1000.0,
            worst_ui.as_secs_f64() * 1000.0
        );
        assert!(first <= Duration::from_millis(150), "the first overlay picture is within 150 ms: {first:?}");
        assert!(worst_ui <= Duration::from_millis(33), "the overlay UI frame stays under 33 ms: {worst_ui:?}");
        app.tabs.active_mut().release_target();
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_raw_render_reports_denoise_unavailable_and_a_denoised_rerun_restores_it() {
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to check the denoise kept pair on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.settings.width = 48;
        place.settings.height = 32;
        place.settings.samples = 4;
        place.settings.auto_size = false;
        place.settings.denoise = false;
        place.start(&ctx, Some(&state), frame.clone(), camera, 1).expect("raw run starts");
        place.wait(&ctx, Some(&state));
        assert!(!place.is_running());
        assert!(!place.denoise_available(), "a raw render keeps no filtered copy to blend");
        place.settings.denoise = true;
        place.start(&ctx, Some(&state), frame, camera, 1).expect("denoised run starts");
        place.wait(&ctx, Some(&state));
        assert!(place.denoise_available(), "rendering again with Denoise on keeps the filtered pair");
        place.release(&state);
    }

    #[test]
    fn a_full_render_resumes_from_a_kept_accumulation_and_a_draft_does_not() {
        // Y74: only an explicit full render (and a live pane's explicit Render) may continue and keep
        // the tracer's pinned accumulation; interactive drafts, progressive previews and the overlay's
        // previews never evict it.
        let place = RenderPlace::new();
        let request = r#final::Request::new(16, 16, 8).expect("a small request");
        assert!(place.render_settings(request).expect("full settings").resumes());
        assert!(!place.draft_settings(request).expect("draft settings").resumes());
        assert!(!place.preview_settings(WorkKind::Interactive, request).expect("interactive settings").resumes());
        assert!(!place.preview_settings(WorkKind::Progressive, request).expect("progressive settings").resumes());
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn changing_samples_up_continues_the_full_render_to_the_new_target() {
        // Y74 through the place: rendering to 16 samples and pressing Render again at 32 continues
        // the full render (the resumed picture is bit-identical to a fresh 32-sample render), and the
        // status/metadata report the new target.
        let Ok(state) = crate::ui_shots::render_state() else {
            println!("this machine has no GPU adapter to resume a place's full render on");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let (frame, camera) = fixture();
        let mut place = RenderPlace::new();
        place.settings.width = 24;
        place.settings.height = 20;
        place.settings.samples = 16;
        place.settings.auto_size = false;
        place.start(&ctx, Some(&state), frame.clone(), camera, 1).expect("the first run starts");
        place.wait(&ctx, Some(&state));
        match place.stage() {
            Stage::Done(run) => assert_eq!((run.done, run.total), (16, 16)),
            other => panic!("the first render finished as {other:?}"),
        }
        assert_eq!(place.kept.as_ref().expect("the first picture is kept").metadata.samples, 16);

        place.settings.samples = 32;
        place.start(&ctx, Some(&state), frame.clone(), camera, 1).expect("the resumed run starts");
        place.wait(&ctx, Some(&state));
        match place.stage() {
            Stage::Done(run) => assert_eq!((run.done, run.total), (32, 32), "the progress reaches the new target"),
            other => panic!("the resumed render finished as {other:?}"),
        }
        let kept = place.kept.as_ref().expect("the resumed picture is kept");
        assert_eq!(kept.metadata.samples, 32, "the saved record reports the samples actually taken");
        assert_eq!(kept.metadata.samples_requested, 32, "and the target that was asked for");
        let resumed_raw = kept.pictures.raw().clone();
        let resumed_filtered = kept.pictures.filtered().clone();

        // A second place with its own worker and tracer has no pinned accumulation: its fresh
        // 32-sample render is the reference the resumed pair must equal bit for bit.
        let mut fresh = RenderPlace::new();
        fresh.settings = place.settings.clone();
        fresh.settings.samples = 32;
        fresh.start(&ctx, Some(&state), frame, camera, 1).expect("the fresh run starts");
        fresh.wait(&ctx, Some(&state));
        let reference = fresh.kept.as_ref().expect("the fresh picture is kept");
        assert_eq!(
            reference.pictures.raw().linear(),
            resumed_raw.linear(),
            "the resumed raw picture equals a fresh 32-sample render"
        );
        assert_eq!(
            reference.pictures.filtered().linear(),
            resumed_filtered.linear(),
            "and so does the filtered picture"
        );
        assert_eq!((reference.metadata.samples, reference.metadata.samples_requested), (32, 32));
        place.release(&state);
        fresh.release(&state);
    }
}
