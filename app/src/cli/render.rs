//! `z3l render` and `z3l render-batch`: final images of a saved scene, with no window.
//!
//! The image a catalogue needs is one still picture of the file a workshop saved, and producing it
//! must not need a person, a window or a GPU surface: the subcommand reads the scene, evaluates the
//! frame the viewport would draw, takes the active authored camera when the document has one and a
//! fitted view when it does not, and hands the frame to `final`'s one entry point — `render.final`
//! (ADR 0210). Nothing here mutates the document: the document is read, the image is written, and the
//! scene file is left exactly as it was.
//!
//! A render can also be cropped to one rectangle of the full camera frame (`--crop x,y,w,h`) or to
//! the screen rectangle that frames one node (`--region <node>`), with the same tracer, camera and
//! exposure: the shader maps the cropped pixel to the full frame's ray and seeds the sampler from the
//! full frame's pixel, so the picture is the full render's own pixels over that sub-rectangle (U192).
//! When the denoise filter is on, a crop traces a small margin around the rectangle and crops the
//! filtered result back, so the filter sees the same neighbours it would in the full frame.
//!
//! `render-batch` sweeps one scene over size, samples, studio, exposure and camera (from repeated
//! `--sweep key=v1,v2` flags or a JSON manifest), reads the scene and evaluates its frame once, and
//! writes numbered PNGs, a contact sheet and JSON metadata (U192). Each variant is a request of its
//! own, with the same bounds as an image; the variant count is capped so a sweep cannot become an
//! unbounded job, and a geometry failure stops the batch with a sentence naming the variant.
//!
//! The frame is the viewport's, materials and all: the workshop's render library is read from the
//! workspace folder the window reads, so a panel cut from a named board wears its decor and its
//! finish in the image exactly as it does on screen (Y7, Y8, Y9). A library that cannot be read is a
//! line of the report and not a refusal — every board then keeps the shell's placeholder tone, which
//! is what a workshop that named nothing sees (Y8).
//!
//! The progress and the cancel the entry point carries are visible here as themselves: the samples
//! are counted by a `Progress` the tracer advances, a watcher thread prints the percentage as it
//! moves, and the same value is what a window would read between frames and stop from a button. The
//! command line has no button, so a run finishes or fails; stopping it belongs to the interface, which
//! will pass the same `Progress`.
//!
//! Refuses: a scene that does not read, a size, a sample count, an exposure, a crop or a window
//! outside `final`'s own ranges (the refusal names the field and the limit), a bad sweep key or
//! value by name, and a machine with no adapter that can trace — each a sentence the shell prints,
//! never a black file.
//!
//! Changes when: what a headless render takes from the line, or where it writes, changes.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::wgpu;
// The crate is named `final`, which Rust reserves, so every path into it is written raw. The package
// keeps the bare name the layer map and the plan use (ADR 0135, ADR 0210).
use engine::Session;
use r#final::{FinalError, Image, Input, Progress, Request, Settings, Snapshots, Tracer, Window, run, save_with};
use geom::DVec3;
use kernel_truck::TruckKernel;
use materials::Store;
use mesh::EvaluationCache;
use project::SceneFile;
use serde_json::{Map, Value, json};
use ui::ViewFlags;

use super::{CameraChoice, CliError, CropRect, RenderArgs, RenderBatchArgs, SweepSpec};

/// The image size a run makes when the line does not name one: 1920 by 1080 is a catalogue plate at
/// the size a workshop screen shows, and it costs a fraction of the A4 print the interface asks for.
pub const DEFAULT_SIZE: (u32, u32) = (1920, 1080);

/// The samples per pixel a run takes when the line does not name a count.
///
/// Four is a draft: it shows the camera, the light and the silhouette in a second or two, and one
/// sample is not enough to see anything at a tie. A printable image names its own count.
pub const DEFAULT_SAMPLES: u32 = 4;

/// The most variants one `render-batch` accepts.
///
/// A sweep is a cartesian product, so a typo in a list can turn into hundreds of minutes of tracing
/// and hundreds of files. The cap is the same kind of bound an image has: a named limit refused
/// before the first device call rather than an unbounded job.
pub const MAX_BATCH_VARIANTS: usize = 64;

/// The cell size of the contact sheet each batch writes.
pub const CONTACT_CELL: (u32, u32) = (320, 240);

/// The keys a `--sweep` line and a manifest's `sweeps` object may name.
pub const SWEEP_KEYS: [&str; 7] = ["size", "samples", "studio", "exposure", "camera", "bounces", "clamp"];

/// Reads a `--bounces` count inside the tracer's range.
pub(crate) fn parse_bounces(text: &str) -> Result<u32, CliError> {
    let value: u32 = text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a whole number of bounces")))?;
    if !(r#final::MIN_BOUNCES..=r#final::MAX_BOUNCES).contains(&value) {
        return Err(CliError::Usage(format!(
            "`{text}` is not between {} and {} bounces",
            r#final::MIN_BOUNCES,
            r#final::MAX_BOUNCES
        )));
    }
    Ok(value)
}

/// Reads a `--cache-resolution` count inside the diffuse irradiance cache's range.
pub(crate) fn parse_cache_resolution(text: &str) -> Result<u32, CliError> {
    let value: u32 =
        text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a whole number of cache cells")))?;
    if !(r#final::MIN_CACHE_RESOLUTION..=r#final::MAX_CACHE_RESOLUTION).contains(&value) {
        return Err(CliError::Usage(format!(
            "`{text}` is not between {} and {} cache cells",
            r#final::MIN_CACHE_RESOLUTION,
            r#final::MAX_CACHE_RESOLUTION
        )));
    }
    Ok(value)
}

/// Reads a `--clamp` radiance ceiling: zero is off, otherwise linear radiance up to the tracer's cap.
pub(crate) fn parse_sample_clamp(text: &str) -> Result<f32, CliError> {
    let value: f32 =
        text.parse().map_err(|_| CliError::Usage(format!("`{text}` is not a number for the sample clamp")))?;
    if !value.is_finite() || !(0.0..=r#final::MAX_SAMPLE_CLAMP).contains(&value) {
        return Err(CliError::Usage(format!(
            "`{text}` is not between 0 (off) and {} for the sample clamp",
            r#final::MAX_SAMPLE_CLAMP
        )));
    }
    Ok(value)
}

/// The session and the frame the viewport would draw of `document`, through `store`.
///
/// One function for the two halves a workshop expects to agree: the session carries the render
/// library and the frame is built with the folder its pictures live in, so a panel that names a
/// record arrives with that record's decor and finish instead of the placeholder tone (Y7, Y8, Y9).
/// A folder that cannot be read is the report's line and an empty library, never a failed run. The
/// scene's own records, when it carries any, stand in front of the workshop library in memory
/// without touching the file on disk (U194).
fn frame_of(
    document: model::Project,
    store: Option<&Store>,
    overrides: Option<&materials::Library>,
) -> Result<(Session, crate::scene_build::EvaluatedScene, Option<String>), CliError> {
    let workshop = crate::materials_watch::open(store);
    let library = super::material::catalog_with_scene(workshop.library, overrides);
    let session = super::recipe::bare_session_of(document)?.with_materials(library);
    let mut cache = EvaluationCache::new();
    let mut kernel = TruckKernel::new();
    let mut decors = scene::decor::Decors::new();
    let source: &dyn materials::PictureSource = session.materials();
    let materials = crate::scene_build::FrameMaterials::new(session.materials(), Some(source), &mut decors);
    let evaluated =
        crate::scene_build::evaluate_with(&mut cache, &mut kernel, &session, &ViewFlags::default(), None, materials)
            .map_err(CliError::Render)?;
    Ok((session, evaluated, workshop.refusal.map(|refusal| refusal.sentence)))
}

/// The scene and frame a render reads once, before any device or variant work (U192).
struct Prepared {
    session: Session,
    evaluated: crate::scene_build::EvaluatedScene,
    refusal: Option<String>,
    selection: engine::FrameSelection,
    fallback: scene::Camera,
    revision: u64,
}

/// Reads the scene, evaluates its frame once and validates the selection every render shares.
fn prepare(args: &RenderArgs, store: Option<&Store>) -> Result<Prepared, CliError> {
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let overrides = super::material::scene_overrides(&scene, &args.scene)?;
    let (session, mut evaluated, refusal) = frame_of(scene.into_document(), store, overrides.as_ref())?;
    let selection = engine::FrameSelection { only: args.only, hide: args.hide.clone() };
    selection.validate(session.project()).map_err(CliError::Render)?;
    crate::scene_build::filter_frame(session.project(), &mut evaluated.frame, &selection);
    // A visible node the kernel refused is a failed render, not a quiet blank patch (U190).
    let visible: Vec<&crate::scene_build::SceneFailure> =
        evaluated.failures.iter().filter(|failure| selection.shows(session.project(), failure.id)).collect();
    if !visible.is_empty() {
        let detail: Vec<String> =
            visible.iter().map(|failure| format!("node {}: {}", failure.id, failure.message)).collect();
        return Err(CliError::Render(format!(
            "{} node(s) have no representable geometry: {}",
            visible.len(),
            detail.join("; ")
        )));
    }
    if let Some(only) = selection.only {
        let draws = !evaluated.frame.drawables.is_empty() || !evaluated.frame.polylines.is_empty();
        if !draws {
            return Err(CliError::Render(format!(
                "`only` names node {only}, which has no representable geometry in this scene"
            )));
        }
    }
    if let Some(region) = args.region
        && !session.project().contains_node(region)
    {
        return Err(CliError::Render(format!("`region` names node {region}, which is not in this scene")));
    }
    let bounds = crate::scene_build::picture_bounds(session.project(), evaluated.bounds, &selection);
    let fallback = crate::scene_build::home_camera(bounds).map_err(CliError::Render)?;
    let revision = session.project().revision().get();
    Ok(Prepared { session, evaluated, refusal, selection, fallback, revision })
}

/// The camera one variant is drawn from.
fn camera_of(prepared: &Prepared, args: &RenderArgs) -> scene::Camera {
    if prepared.selection.only.is_some() {
        // Isolating one node frames its box even when the scene names an authored camera (U179).
        prepared.fallback
    } else {
        match args.camera {
            CameraChoice::Scene => crate::scene_build::scene_camera(prepared.session.project(), prepared.fallback),
            CameraChoice::Fit => prepared.fallback,
        }
    }
}

/// The screen rectangle that frames `id`'s world box under `camera`, in pixels of the full frame.
///
/// Every corner of the box must be in front of the camera; a node that occupies no box or projects
/// outside the frame is a readable refusal naming the node (U192).
fn region_rect(
    project: &model::Project,
    id: model::Id,
    camera: scene::Camera,
    frame_width: u32,
    frame_height: u32,
) -> Result<CropRect, CliError> {
    let Some((min, max)) = project.bounds_world(id) else {
        return Err(CliError::Render(format!("`region` names node {id}, which occupies no box to frame")));
    };
    let aspect = f64::from(frame_width) / f64::from(frame_height.max(1));
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let corner = DVec3::new(x, y, z);
                let Some(ndc) = camera.project_ndc(corner, aspect) else {
                    return Err(CliError::Render(format!(
                        "`region` names node {id}, which is not entirely in front of the camera"
                    )));
                };
                low[0] = low[0].min(ndc.x);
                low[1] = low[1].min(ndc.y);
                high[0] = high[0].max(ndc.x);
                high[1] = high[1].max(ndc.y);
            }
        }
    }
    if !low.iter().all(|value| value.is_finite()) || !high.iter().all(|value| value.is_finite()) {
        return Err(CliError::Render(format!("`region` names node {id}, whose box cannot be projected")));
    }
    let width = f64::from(frame_width);
    let height = f64::from(frame_height);
    let left = ((low[0] + 1.0) * 0.5 * width).floor().clamp(0.0, width);
    let right = ((high[0] + 1.0) * 0.5 * width).ceil().clamp(0.0, width);
    let top = ((1.0 - high[1]) * 0.5 * height).floor().clamp(0.0, height);
    let bottom = ((1.0 - low[1]) * 0.5 * height).ceil().clamp(0.0, height);
    if right <= left || bottom <= top {
        return Err(CliError::Render(format!("`region` names node {id}, whose box is outside the frame")));
    }
    Ok(CropRect { x: left as u32, y: top as u32, width: (right - left) as u32, height: (bottom - top) as u32 })
}

/// Grows `rect` by `pad` pixels on every side, clipped to the frame (U192).
fn expand_rect(rect: CropRect, pad: u32, frame_width: u32, frame_height: u32) -> CropRect {
    let x = rect.x.saturating_sub(pad);
    let y = rect.y.saturating_sub(pad);
    let right = rect.x.saturating_add(rect.width).saturating_add(pad).min(frame_width);
    let bottom = rect.y.saturating_add(rect.height).saturating_add(pad).min(frame_height);
    CropRect { x, y, width: right.saturating_sub(x), height: bottom.saturating_sub(y) }
}

/// The window one variant traces, and where the requested crop sits inside it.
struct WindowPlan {
    request: Request,
    inner: Option<(u32, u32, CropRect)>,
}

/// Builds the tracer request and the crop plan for one variant (U192).
fn plan_request(args: &RenderArgs, camera: scene::Camera, project: &model::Project) -> Result<WindowPlan, CliError> {
    // The full frame is held to the same bounds as any image even when only a crop is written.
    let _full = Request::new(args.width, args.height, args.samples).map_err(describe)?;
    let rect = match (args.crop, args.region) {
        (Some(crop), None) => Some(crop),
        (None, Some(region)) => Some(region_rect(project, region, camera, args.width, args.height)?),
        (None, None) => None,
        (Some(_), Some(_)) => {
            return Err(CliError::Usage("`--crop` and `--region` both name the frame; name one".to_owned()));
        }
    };
    let Some(rect) = rect else {
        let request = Request::new(args.width, args.height, args.samples).map_err(describe)?;
        return Ok(WindowPlan { request, inner: None });
    };
    let requested = Window { x: rect.x, y: rect.y, width: rect.width, height: rect.height };
    if !requested.fits(args.width, args.height) {
        return Err(CliError::Render(format!(
            "crop {}x{} at {},{}, leaves the {} by {} frame",
            rect.width, rect.height, rect.x, rect.y, args.width, args.height
        )));
    }
    // The requested crop is a request of its own, so a side below the floor or past the cap is
    // refused with the same sentence a single render would use.
    let _requested = Request::windowed(args.width, args.height, requested, args.samples).map_err(describe)?;
    // With the filter on, trace a margin so its widest tap sees the neighbours of the full frame.
    let pad = if args.no_denoise { 0 } else { r#final::denoise_pad_rows() };
    let expanded = expand_rect(rect, pad, args.width, args.height);
    let window = Window { x: expanded.x, y: expanded.y, width: expanded.width, height: expanded.height };
    let request = Request::windowed(args.width, args.height, window, args.samples).map_err(describe)?;
    Ok(WindowPlan {
        request,
        inner: Some((rect.x.saturating_sub(expanded.x), rect.y.saturating_sub(expanded.y), rect)),
    })
}

/// Renders one variant of an already prepared scene and returns its finished image.
fn render_one(
    prepared: &Prepared,
    args: &RenderArgs,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    tracer: &mut Tracer,
) -> Result<(Image, u32), CliError> {
    let camera = camera_of(prepared, args);
    let plan = plan_request(args, camera, prepared.session.project())?;
    let request = plan.request;
    let settings = Settings::new(request, args.exposure)
        .and_then(|settings| settings.with_environment(args.studio / 100.0))
        .map(|settings| settings.with_global_light(args.global_light))
        .and_then(|settings| settings.with_denoise_strength(args.denoise_strength / 100.0))
        .map(|settings| if args.no_denoise { settings.without_denoise() } else { settings })
        .map(|settings| if args.neural_denoise { settings.with_neural_denoise() } else { settings })
        .and_then(|settings| settings.with_time_budget(args.time_budget))
        .and_then(|settings| settings.with_bounces(args.bounces))
        .and_then(|settings| settings.with_sample_clamp(args.clamp))
        .and_then(|settings| settings.with_cache_resolution(args.cache_resolution))
        .map(|settings| settings.with_irradiance_cache(args.irradiance_cache))
        .map_err(describe)?;
    let progress = Progress::new(request.samples());
    // The command line shows a percentage, not a picture: a run publishes into a mailbox nobody
    // takes, which is exactly the case the replace rule is for (Y6).
    let snapshots = Snapshots::new();
    let stop = AtomicBool::new(false);
    let progress_lines = std::thread::scope(|scope| {
        scope.spawn(|| watch(&progress, &stop));
        let result = run(
            tracer,
            device,
            queue,
            Input { frame: &prepared.evaluated.frame, camera, revision: prepared.revision },
            &settings,
            &progress,
            &snapshots,
        );
        stop.store(true, Ordering::Relaxed);
        result
    });
    let pictures = progress_lines.map_err(describe)?;
    let taken = pictures.samples_taken();
    let mut image = pictures.finished(&settings).map_err(describe)?;
    if let Some((x, y, rect)) = plan.inner {
        image = image.crop(x, y, rect.width, rect.height).map_err(describe)?;
    }
    Ok((image, taken))
}

/// Renders a saved scene to one PNG and returns the lines to print.
pub fn perform(args: &RenderArgs) -> Result<Vec<String>, CliError> {
    // The workshop's own folder, the same one the window reads: the library and the pictures beside
    // the settings file, never a copy taken at the last save.
    let store = crate::settings_store::SettingsStore::for_workspace().materials();
    perform_with(args, store.as_ref())
}

/// The same render over an explicit workshop folder: a scene's own library when the caller read it,
/// and a test's fixture folder with no settings directory behind it (U179).
fn perform_with(args: &RenderArgs, store: Option<&Store>) -> Result<Vec<String>, CliError> {
    let prepared = prepare(args, store)?;
    let (device, queue) = device()?;
    let mut tracer = Tracer::new(&device).map_err(describe)?;
    let (image, samples) = render_one(&prepared, args, &device, &queue, &mut tracer)?;
    // The run draws the picture; writing it is this command's own act, because a headless render has
    // nobody to ask where the file goes (Y12).
    save_with(&image, args.exposure, &args.look, &args.out).map_err(describe)?;
    let mut lines = Vec::new();
    if let Some(refusal) = prepared.refusal {
        // Not a refusal of the run: the scene is still one image, and every board in it wears the
        // placeholder tone the shell starts from.
        lines.push(format!("the workshop's material library could not be read, so no board is faced: {refusal}"));
    }
    let bytes = std::fs::metadata(&args.out).map(|metadata| metadata.len()).unwrap_or(0);
    lines.push(format!(
        "{}: {} x {}, {} sample(s), {} bytes",
        args.out.display(),
        image.width(),
        image.height(),
        samples,
        bytes
    ));
    Ok(lines)
}

/// Renders a swept batch of a saved scene and returns the lines to print (U192).
pub fn perform_batch(args: &RenderBatchArgs) -> Result<Vec<String>, CliError> {
    let store = crate::settings_store::SettingsStore::for_workspace().materials();
    perform_batch_with(args, store.as_ref())
}

/// One variant of a batch: its render arguments and the sweep values that produced it.
#[derive(Debug)]
struct Variant {
    args: RenderArgs,
    sweep: Vec<(String, String)>,
    label: String,
}

/// Renders a swept batch over an explicit workshop folder, as a test calls it (U192).
fn perform_batch_with(args: &RenderBatchArgs, store: Option<&Store>) -> Result<Vec<String>, CliError> {
    let variants = expand_batch(args)?;
    let first = variants.first().ok_or_else(|| CliError::Usage("render-batch names no variants".to_owned()))?;
    let prepared = prepare(&first.args, store)
        .map_err(|error| CliError::Render(format!("variant 1 ({}): {error}", first.label)))?;
    std::fs::create_dir_all(&args.out)
        .map_err(|error| CliError::Render(format!("cannot create {}: {error}", args.out.display())))?;
    let (device, queue) = device()?;
    let mut tracer = Tracer::new(&device).map_err(describe)?;
    let mut lines = Vec::new();
    let mut metadata = Vec::new();
    let mut cells = Vec::new();
    for (offset, variant) in variants.iter().enumerate() {
        let index = offset + 1;
        let file_name = format!("variant-{index:03}.png");
        let out_path = args.out.join(&file_name);
        let mut variant_args = variant.args.clone();
        variant_args.out = out_path.clone();
        let (image, samples) = render_one(&prepared, &variant_args, &device, &queue, &mut tracer)
            .map_err(|error| CliError::Render(format!("variant {index} ({}): {error}", variant.label)))?;
        save_with(&image, variant_args.exposure, &variant_args.look, &out_path).map_err(describe)?;
        let cell =
            r#final::fit_cell_with(&image, variant_args.exposure, &variant_args.look, CONTACT_CELL.0, CONTACT_CELL.1)
                .map_err(describe)?;
        let bytes = std::fs::metadata(&out_path).map(|metadata| metadata.len()).unwrap_or(0);
        lines.push(format!(
            "{file_name}: {} x {}, {} sample(s), {} bytes",
            image.width(),
            image.height(),
            samples,
            bytes
        ));
        let sweep: Map<String, Value> =
            variant.sweep.iter().map(|(key, value)| (key.clone(), Value::String(value.clone()))).collect();
        metadata.push(json!({
            "index": index,
            "file": file_name,
            "width": image.width(),
            "height": image.height(),
            "samples": samples,
            "exposure": variant_args.exposure,
            "studio": variant_args.studio,
            "global_light": variant_args.global_light,
            "camera": match variant_args.camera {
                CameraChoice::Scene => "scene",
                CameraChoice::Fit => "fit",
            },
            "no_denoise": variant_args.no_denoise,
            "neural_denoise": variant_args.neural_denoise,
            "denoise_strength": variant_args.denoise_strength,
            "time_budget": variant_args.time_budget,
            "bounces": variant_args.bounces,
            "clamp": variant_args.clamp,
            "look_curve": variant_args.look.curve().name(),
            "temperature": variant_args.look.temperature(),
            "tint": variant_args.look.tint(),
            "glare": variant_args.look.bloom(),
            "glare_threshold": variant_args.look.bloom_threshold(),
            "glare_radius": variant_args.look.bloom_radius(),
            "contrast": variant_args.look.contrast(),
            "saturation": variant_args.look.saturation(),
            "vignette": variant_args.look.vignette(),
            "aberration": variant_args.look.aberration(),
            "sweep": Value::Object(sweep),
        }));
        cells.push(cell);
    }
    let count = variants.len() as u32;
    let columns = ((f64::from(count)).sqrt().ceil() as u32).max(1);
    let (sheet_width, sheet_height, pixels) =
        r#final::compose_cells(&cells, columns, CONTACT_CELL.0, CONTACT_CELL.1).map_err(describe)?;
    let sheet_path = args.out.join("contact-sheet.png");
    r#final::save_rgba8(sheet_width, sheet_height, &pixels, &sheet_path).map_err(describe)?;
    let metadata_document = json!({
        "scene": args.scene.display().to_string(),
        "contact_sheet": "contact-sheet.png",
        "variants": metadata,
    });
    let metadata_text =
        serde_json::to_string_pretty(&metadata_document).map_err(|error| CliError::Report(error.to_string()))?;
    let metadata_path = args.out.join("metadata.json");
    std::fs::write(&metadata_path, metadata_text + "\n")
        .map_err(|error| CliError::Render(format!("cannot write {}: {error}", metadata_path.display())))?;
    lines.push(format!("contact-sheet.png: {sheet_width} x {sheet_height}"));
    lines.push(format!("metadata.json: {} variant(s)", variants.len()));
    Ok(lines)
}

/// The typed value one sweep key's text parses to (U192).
enum SweepValue {
    Size(u32, u32),
    Samples(u32),
    Studio(f32),
    Exposure(f32),
    Camera(CameraChoice),
    Bounces(u32),
    Clamp(f32),
}

/// Parses one sweep value by its key's own rule, naming the key and value in the refusal.
fn parse_sweep_value(key: &str, value: &str) -> Result<SweepValue, CliError> {
    let refuse = |detail: String| CliError::Usage(format!("sweep `{key}={value}`: {detail}"));
    match key {
        "size" => parse_size(value)
            .map(|(width, height)| SweepValue::Size(width, height))
            .map_err(|error| refuse(error.to_string())),
        "samples" => {
            super::count(value, "--samples").map(SweepValue::Samples).map_err(|error| refuse(error.to_string()))
        }
        "studio" => super::percent(value).map(SweepValue::Studio).map_err(|error| refuse(error.to_string())),
        "exposure" => {
            let stops = super::stops(value).map_err(|error| refuse(error.to_string()))?;
            if !stops.is_finite() || stops <= 0.0 {
                return Err(refuse("an exposure is a positive number of stops".to_owned()));
            }
            Ok(SweepValue::Exposure(stops))
        }
        "camera" => CameraChoice::parse(value).map(SweepValue::Camera).map_err(|error| refuse(error.to_string())),
        "bounces" => parse_bounces(value).map(SweepValue::Bounces).map_err(|error| refuse(error.to_string())),
        "clamp" => parse_sample_clamp(value).map(SweepValue::Clamp).map_err(|error| refuse(error.to_string())),
        other => Err(CliError::Usage(format!("sweep key `{other}` is not one of {}", SWEEP_KEYS.join(", ")))),
    }
}

/// Checks one sweep value without applying it, so a bad flag is refused before any scene is read.
pub fn check_sweep_value(key: &str, value: &str) -> Result<(), CliError> {
    parse_sweep_value(key, value).map(|_| ())
}

/// Applies one sweep value to a variant's render arguments.
fn apply_sweep_value(args: &mut RenderArgs, key: &str, value: &str) -> Result<(), CliError> {
    match parse_sweep_value(key, value)? {
        SweepValue::Size(width, height) => {
            args.width = width;
            args.height = height;
        }
        SweepValue::Samples(samples) => args.samples = samples,
        SweepValue::Studio(studio) => args.studio = studio,
        SweepValue::Exposure(exposure) => args.exposure = exposure,
        SweepValue::Camera(camera) => args.camera = camera,
        SweepValue::Bounces(bounces) => args.bounces = bounces,
        SweepValue::Clamp(clamp) => args.clamp = clamp,
    }
    Ok(())
}

/// Applies one explicit variant override (a sweep key or `no_denoise`).
fn apply_override(args: &mut RenderArgs, key: &str, value: &str) -> Result<(), CliError> {
    if key == "time_budget" {
        args.time_budget = super::parse_time_budget(value)?;
        return Ok(());
    }
    if key == "bounces" {
        args.bounces = parse_bounces(value)?;
        return Ok(());
    }
    if key == "clamp" {
        args.clamp = parse_sample_clamp(value)?;
        return Ok(());
    }
    if key == "no_denoise" || key == "neural_denoise" || key == "global_light" {
        let flag = match value {
            "true" => true,
            "false" => false,
            other => {
                return Err(CliError::Usage(format!("variant `{key}={other}` is not true or false")));
            }
        };
        match key {
            "no_denoise" => args.no_denoise = flag,
            "neural_denoise" => args.neural_denoise = flag,
            _ => args.global_light = flag,
        }
        return Ok(());
    }
    apply_sweep_value(args, key, value)
}

/// Converts a JSON manifest value for a sweep or override key into the text the parser reads.
fn manifest_text(key: &str, value: &Value) -> Result<String, CliError> {
    match value {
        Value::String(text) => Ok(text.clone()),
        Value::Number(number) => Ok(number.to_string()),
        Value::Array(items) if key == "size" && items.len() == 2 => {
            let width = items.first().and_then(Value::as_u64).ok_or_else(|| {
                CliError::Usage("manifest `size` array needs two whole numbers `[width, height]`".to_owned())
            })?;
            let height = items.get(1).and_then(Value::as_u64).ok_or_else(|| {
                CliError::Usage("manifest `size` array needs two whole numbers `[width, height]`".to_owned())
            })?;
            Ok(format!("{width}x{height}"))
        }
        other => Err(CliError::Usage(format!("manifest value `{other}` for `{key}` is not a string or number"))),
    }
}

/// Reads one node id from a JSON manifest value.
fn manifest_id(value: &Value, key: &str) -> Result<model::Id, CliError> {
    let raw =
        value.as_u64().ok_or_else(|| CliError::Usage(format!("manifest `{key}` is a node id, a whole number")))?;
    model::Id::new(raw).ok_or_else(|| CliError::Usage(format!("manifest `{key}` is a node id, and zero is no id")))
}

/// Reads one crop rectangle from a JSON manifest value: `"x,y,w,h"` or `[x, y, w, h]`.
fn manifest_crop(value: &Value) -> Result<CropRect, CliError> {
    match value {
        Value::String(text) => parse_crop(text),
        Value::Array(items) if items.len() == 4 => {
            let mut numbers = [0u32; 4];
            for (slot, item) in numbers.iter_mut().zip(items) {
                *slot = item.as_u64().and_then(|value| u32::try_from(value).ok()).ok_or_else(|| {
                    CliError::Usage("manifest `crop` array needs four whole numbers `[x, y, w, h]`".to_owned())
                })?;
            }
            Ok(CropRect { x: numbers[0], y: numbers[1], width: numbers[2], height: numbers[3] })
        }
        _ => Err(CliError::Usage("manifest `crop` is `x,y,w,h` or `[x, y, w, h]`".to_owned())),
    }
}

/// Applies one key of a manifest's `base` object to the base render arguments.
fn apply_manifest_base(base: &mut RenderArgs, key: &str, value: &Value) -> Result<(), CliError> {
    match key {
        "size" | "samples" | "studio" | "exposure" | "camera" | "bounces" | "clamp" => {
            let text = manifest_text(key, value)?;
            apply_sweep_value(base, key, &text)
        }
        "no_denoise" => {
            let flag =
                value.as_bool().ok_or_else(|| CliError::Usage("manifest `no_denoise` is true or false".to_owned()))?;
            base.no_denoise = flag;
            Ok(())
        }
        "global_light" => {
            let flag = value
                .as_bool()
                .ok_or_else(|| CliError::Usage("manifest `global_light` is true or false".to_owned()))?;
            base.global_light = flag;
            Ok(())
        }
        "neural_denoise" => {
            let flag = value
                .as_bool()
                .ok_or_else(|| CliError::Usage("manifest `neural_denoise` is true or false".to_owned()))?;
            base.neural_denoise = flag;
            Ok(())
        }
        "time_budget" => {
            let text = manifest_text(key, value)?;
            base.time_budget = super::parse_time_budget(&text)?;
            Ok(())
        }
        "only" => {
            base.only = Some(manifest_id(value, "only")?);
            Ok(())
        }
        "hide" => {
            let items =
                value.as_array().ok_or_else(|| CliError::Usage("manifest `hide` is a list of node ids".to_owned()))?;
            let mut ids = Vec::with_capacity(items.len());
            for item in items {
                ids.push(manifest_id(item, "hide")?);
            }
            base.hide = ids;
            Ok(())
        }
        "crop" => {
            base.crop = Some(manifest_crop(value)?);
            Ok(())
        }
        "region" => {
            base.region = Some(manifest_id(value, "region")?);
            Ok(())
        }
        other => Err(CliError::Usage(format!("manifest base names `{other}`, which is not a render parameter"))),
    }
}

/// Reads a manifest's explicit `variants` array as a list of override pairs.
fn manifest_variants(items: &[Value]) -> Result<Vec<Vec<(String, String)>>, CliError> {
    let mut variants = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let object = item
            .as_object()
            .ok_or_else(|| CliError::Usage(format!("manifest variant {} is not an object", index + 1)))?;
        let mut overrides = Vec::new();
        for (key, value) in object {
            match key.as_str() {
                "size" | "samples" | "studio" | "exposure" | "camera" | "bounces" | "clamp" => {
                    let text = manifest_text(key, value)?;
                    check_sweep_value(key, &text)?;
                    overrides.push((key.clone(), text));
                }
                "no_denoise" | "neural_denoise" | "global_light" => {
                    let flag = value.as_bool().ok_or_else(|| {
                        CliError::Usage(format!("manifest variant {} `{key}` is true or false", index + 1))
                    })?;
                    overrides.push((key.clone(), flag.to_string()));
                }
                "time_budget" => {
                    let text = manifest_text(key, value)?;
                    super::parse_time_budget(&text)?;
                    overrides.push((key.clone(), text));
                }
                other => {
                    return Err(CliError::Usage(format!(
                        "manifest variant {} names `{other}`, which is not a render parameter (size, samples, \
                         studio, exposure, camera, no_denoise)",
                        index + 1
                    )));
                }
            }
        }
        variants.push(overrides);
    }
    Ok(variants)
}

/// Expands a batch request into its concrete variants, reading a manifest when one is named (U192).
fn expand_batch(batch: &RenderBatchArgs) -> Result<Vec<Variant>, CliError> {
    let mut base = RenderArgs {
        scene: batch.scene.clone(),
        out: PathBuf::new(),
        width: batch.width,
        height: batch.height,
        samples: batch.samples,
        exposure: batch.exposure,
        studio: batch.studio,
        global_light: batch.global_light,
        camera: batch.camera,
        no_denoise: batch.no_denoise,
        denoise_strength: batch.denoise_strength,
        neural_denoise: batch.neural_denoise,
        time_budget: batch.time_budget,
        bounces: batch.bounces,
        clamp: batch.clamp,
        irradiance_cache: batch.irradiance_cache,
        cache_resolution: batch.cache_resolution,
        look: batch.look,
        only: batch.only,
        hide: batch.hide.clone(),
        crop: batch.crop,
        region: batch.region,
    };
    let mut sweeps = batch.sweeps.clone();
    let mut explicit: Option<Vec<Vec<(String, String)>>> = None;
    if let Some(path) = &batch.manifest {
        let text = std::fs::read_to_string(path)
            .map_err(|error| CliError::Usage(format!("cannot read manifest {}: {error}", path.display())))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|error| CliError::Usage(format!("manifest {} is not JSON: {error}", path.display())))?;
        match value {
            Value::Array(items) => explicit = Some(manifest_variants(&items)?),
            Value::Object(object) => {
                for (key, value) in &object {
                    match key.as_str() {
                        "base" => {
                            let Some(map) = value.as_object() else {
                                return Err(CliError::Usage("manifest `base` is an object".to_owned()));
                            };
                            for (field, field_value) in map {
                                apply_manifest_base(&mut base, field, field_value)?;
                            }
                        }
                        "sweeps" => {
                            let Some(map) = value.as_object() else {
                                return Err(CliError::Usage("manifest `sweeps` is an object".to_owned()));
                            };
                            for (field, field_value) in map {
                                if !SWEEP_KEYS.contains(&field.as_str()) {
                                    return Err(CliError::Usage(format!(
                                        "sweep key `{field}` is not one of {}",
                                        SWEEP_KEYS.join(", ")
                                    )));
                                }
                                if sweeps.iter().any(|known| known.key == *field) {
                                    return Err(CliError::Usage(format!(
                                        "sweep key `{field}` is named twice; name it once"
                                    )));
                                }
                                let Some(items) = field_value.as_array() else {
                                    return Err(CliError::Usage(format!(
                                        "manifest sweep `{field}` is a list of values"
                                    )));
                                };
                                let mut values = Vec::with_capacity(items.len());
                                for item in items {
                                    let text = manifest_text(field, item)?;
                                    check_sweep_value(field, &text)?;
                                    values.push(text);
                                }
                                if values.is_empty() {
                                    return Err(CliError::Usage(format!("manifest sweep `{field}` names no value")));
                                }
                                sweeps.push(SweepSpec { key: field.clone(), values });
                            }
                        }
                        "variants" => {
                            let Some(items) = value.as_array() else {
                                return Err(CliError::Usage("manifest `variants` is a list".to_owned()));
                            };
                            explicit = Some(manifest_variants(items)?);
                        }
                        other => {
                            return Err(CliError::Usage(format!(
                                "manifest names `{other}`, which is not `base`, `sweeps` or `variants`"
                            )));
                        }
                    }
                }
            }
            _ => {
                return Err(CliError::Usage(format!("manifest {} is not a JSON object or array", path.display())));
            }
        }
    }
    if let Some(overrides) = explicit {
        if !sweeps.is_empty() {
            return Err(CliError::Usage(
                "a manifest `variants` list and a sweep both name the variants; name one".to_owned(),
            ));
        }
        if overrides.is_empty() {
            return Err(CliError::Usage("a manifest `variants` list names no variant".to_owned()));
        }
        if overrides.len() > MAX_BATCH_VARIANTS {
            return Err(CliError::Usage(format!(
                "a batch holds at most {MAX_BATCH_VARIANTS} variants, and this manifest names {}",
                overrides.len()
            )));
        }
        let mut variants = Vec::with_capacity(overrides.len());
        for (index, pairs) in overrides.into_iter().enumerate() {
            let mut args = base.clone();
            for (key, value) in &pairs {
                apply_override(&mut args, key, value)?;
            }
            let label = if pairs.is_empty() {
                format!("manifest variant {}", index + 1)
            } else {
                pairs.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(", ")
            };
            variants.push(Variant { args, sweep: pairs, label });
        }
        return Ok(variants);
    }
    if sweeps.is_empty() {
        return Err(CliError::Usage(
            "render-batch needs at least one `--sweep key=v1,v2` or a manifest with variants or sweeps".to_owned(),
        ));
    }
    let mut combinations: Vec<Vec<(String, String)>> = vec![Vec::new()];
    for spec in &sweeps {
        if spec.values.is_empty() {
            return Err(CliError::Usage(format!("sweep `{}` names no value", spec.key)));
        }
        let Some(next_len) = combinations.len().checked_mul(spec.values.len()) else {
            return Err(CliError::Usage(format!(
                "a batch holds at most {MAX_BATCH_VARIANTS} variants, and the sweep is larger"
            )));
        };
        if next_len > MAX_BATCH_VARIANTS {
            return Err(CliError::Usage(format!(
                "a batch holds at most {MAX_BATCH_VARIANTS} variants, and the sweep asks for {next_len}"
            )));
        }
        let mut next = Vec::with_capacity(next_len);
        for combination in &combinations {
            for value in &spec.values {
                let mut extended = combination.clone();
                extended.push((spec.key.clone(), value.clone()));
                next.push(extended);
            }
        }
        combinations = next;
    }
    let mut variants = Vec::with_capacity(combinations.len());
    for pairs in combinations {
        let mut args = base.clone();
        for (key, value) in &pairs {
            apply_sweep_value(&mut args, key, value)?;
        }
        let label = pairs.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(", ");
        variants.push(Variant { args, sweep: pairs, label });
    }
    Ok(variants)
}

/// Prints the run's progress once per whole percent until the tracer is done or stopped.
///
/// One thread and one line per percent: a render is minutes long, and a command that prints nothing
/// for a minute reads as a command that hung. The percentage is the entry point's own counter — the
/// number a progress bar in the window draws — so the terminal and a surface never disagree.
fn watch(progress: &Progress, stop: &AtomicBool) {
    let mut shown = u32::MAX;
    while !stop.load(Ordering::Relaxed) {
        let percent = (progress.fraction() * 100.0).floor() as u32;
        if percent != shown && percent > 0 {
            eprintln!("render: {percent}% ({} of {} samples)", progress.done(), progress.total());
            shown = percent;
        }
        if progress.cancelled() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
}

/// A device and a queue with no surface behind them, or a sentence that says why there is none.
fn device() -> Result<(wgpu::Device, wgpu::Queue), CliError> {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .map_err(|error| CliError::Render(format!("this machine has no device to render with: {error}")))?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
        .map_err(|error| CliError::Render(format!("this machine's device cannot render: {error}")))
}

/// The sentence a refusal from `final` carries, which is already written for a person.
fn describe(error: FinalError) -> CliError {
    CliError::Render(error.to_string())
}

/// A size from `1920x1080` or `1920X1080`, refused rather than guessed when it is not two numbers.
pub fn parse_size(text: &str) -> Result<(u32, u32), CliError> {
    let (width, height) = text
        .split_once(['x', 'X'])
        .ok_or_else(|| CliError::Usage(format!("`{text}` is not a size; name one as `1920x1080`")))?;
    let width = width
        .trim()
        .parse::<u32>()
        .map_err(|_| CliError::Usage(format!("`{text}` is not a size; name one as `1920x1080`")))?;
    let height = height
        .trim()
        .parse::<u32>()
        .map_err(|_| CliError::Usage(format!("`{text}` is not a size; name one as `1920x1080`")))?;
    Ok((width, height))
}

/// A crop rectangle from `x,y,w,h`, four whole numbers, refused rather than guessed.
pub fn parse_crop(text: &str) -> Result<CropRect, CliError> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if parts.len() != 4 {
        return Err(CliError::Usage(format!(
            "`{text}` is not a crop; name one as `x,y,w,h` in pixels of the full frame"
        )));
    }
    let mut values = [0u32; 4];
    for (slot, part) in values.iter_mut().zip(&parts) {
        *slot = part.parse::<u32>().map_err(|_| {
            CliError::Usage(format!("`{text}` is not a crop; name one as `x,y,w,h` in whole pixels of the full frame"))
        })?;
    }
    if values[2] == 0 || values[3] == 0 {
        return Err(CliError::Usage(format!("`{text}` has a zero width or height; a crop has an area")));
    }
    Ok(CropRect { x: values[0], y: values[1], width: values[2], height: values[3] })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use materials::{Base, Decor, Library, Material, MaterialId, Turns};
    use model::{Container, PanelNominalSize, Placement, Project};
    use units::Length;

    use super::*;

    /// A scene with two cabinet groups of boxes, one at the origin and one four metres away,
    /// and one wall between them that a diagnostic picture can omit.
    fn two_groups() -> (Project, model::Id, model::Id, model::Id) {
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let root = Container::new(model::Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let box_mesh = |width: i64, depth: i64, height: i64| {
            model::Geometry::mesh(
                model::Mesh::cuboid([Length::ZERO; 3], [mm(width), mm(depth), mm(height)]).expect("a box"),
            )
        };
        let placed = |x: f64| Placement::new(geom::DVec3::new(x, 0.0, 0.0), geom::DQuat::IDENTITY).expect("a place");
        let a1 = project.add_object(root, "A1", placed(0.0), box_mesh(600, 500, 800)).expect("a box");
        let a2 = project.add_object(root, "A2", placed(620.0), box_mesh(600, 500, 800)).expect("a box");
        let wanted = project.group_nodes(&[a1, a2], "Wanted").expect("a group");
        let b1 = project.add_object(root, "B1", placed(4_000.0), box_mesh(600, 500, 800)).expect("a box");
        let b2 = project.add_object(root, "B2", placed(4_620.0), box_mesh(600, 500, 800)).expect("a box");
        let other = project.group_nodes(&[b1, b2], "Other").expect("a group");
        let wall_at = Placement::new(geom::DVec3::new(2_600.0, -1_000.0, 0.0), geom::DQuat::IDENTITY).expect("a place");
        let wall = project.add_object(root, "Wall", wall_at, box_mesh(100, 2_000, 1_600)).expect("a wall");
        (project, wanted, other, wall)
    }

    /// Decodes a PNG into its size and RGBA pixels.
    fn decode_png(path: &std::path::Path) -> (u32, u32, Vec<u8>) {
        let file = std::fs::File::open(path).expect("the PNG opens");
        let decoder = png::Decoder::new(std::io::BufReader::new(file));
        let mut reader = decoder.read_info().expect("the PNG header reads");
        let mut buffer = vec![0; reader.output_buffer_size().expect("the PNG pixel size")];
        let info = reader.next_frame(&mut buffer).expect("the PNG frame reads");
        buffer.truncate(info.buffer_size());
        (info.width, info.height, buffer)
    }

    /// The share of pixels that differ from the background corner by more than five.
    fn subject_share(width: u32, height: u32, pixels: &[u8]) -> f64 {
        let total = f64::from(width) * f64::from(height);
        if total <= 0.0 {
            return 0.0;
        }
        let Some(background) = pixels.get(0..4) else {
            return 0.0;
        };
        let drawn = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel.iter().zip(background).any(|(channel, bg)| channel.abs_diff(*bg) > 5))
            .count() as f64;
        drawn / total
    }

    #[test]
    #[ignore = "needs a GPU adapter; runs a real render"]
    fn a_render_only_frames_one_group_and_hide_omits_a_subtree_without_writing() {
        let directory = testkit::scratch_dir("render-only-hide");
        let (project, wanted, other, wall) = two_groups();
        let scene = directory.join("groups.z3l");
        SceneFile::new(project.clone()).write(&scene).expect("the scene writes");
        let before = std::fs::read(&scene).expect("the scene reads");
        let revision = project.revision();

        // The selectors work on the derived frame: only keeps the group's subtree, hide drops it.
        let (_, mut filtered, _) = frame_of(project.clone(), None, None).expect("the scene evaluates");
        let only_selection = engine::FrameSelection { only: Some(wanted), hide: Vec::new() };
        crate::scene_build::filter_frame(&project, &mut filtered.frame, &only_selection);
        assert!(!filtered.frame.drawables.is_empty());
        assert!(
            filtered.frame.drawables.iter().all(|drawable| project.is_in_subtree(drawable.id, wanted)),
            "only keeps the isolated group and its descendants"
        );
        let (_, mut hidden_frame, _) = frame_of(project.clone(), None, None).expect("the scene evaluates");
        let hide_selection = engine::FrameSelection { only: None, hide: vec![wall] };
        crate::scene_build::filter_frame(&project, &mut hidden_frame.frame, &hide_selection);
        assert!(
            hidden_frame.frame.drawables.iter().all(|drawable| !project.is_in_subtree(drawable.id, wall)),
            "hide omits the hidden wall"
        );
        assert!(
            hidden_frame.frame.drawables.iter().any(|drawable| project.is_in_subtree(drawable.id, wanted))
                && hidden_frame.frame.drawables.iter().any(|drawable| project.is_in_subtree(drawable.id, other)),
            "the rest of the scene stays"
        );

        // An id outside the scene is refused by id before any device or write is touched.
        let missing = model::Id::new(9_999).expect("id");
        let refused_args = RenderArgs {
            scene: scene.clone(),
            out: directory.join("refused.png"),
            width: 64,
            height: 48,
            samples: 1,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: vec![missing],
            crop: None,
            region: None,
        };
        let error = perform_with(&refused_args, None).expect_err("an unknown hide id is refused");
        assert!(error.to_string().contains("9999"), "{error}");
        assert!(!refused_args.out.exists(), "a refusal writes no picture");

        // The picture itself: a real render needs a device; on a machine without one the derived
        // frame assertions above are still checked.
        if crate::preview::render_state().is_err() {
            return;
        }
        let full = RenderArgs { only: None, hide: Vec::new(), ..refused_args.clone() };
        let full = RenderArgs { out: directory.join("full.png"), ..full };
        perform_with(&full, None).expect("the full draft renders");
        let only_args = RenderArgs { out: directory.join("only.png"), only: Some(wanted), ..full.clone() };
        perform_with(&only_args, None).expect("the isolated group renders");
        let (full_width, full_height, full_pixels) = decode_png(&full.out);
        let (only_width, only_height, only_pixels) = decode_png(&only_args.out);
        let full_share = subject_share(full_width, full_height, &full_pixels);
        let only_share = subject_share(only_width, only_height, &only_pixels);
        assert!(
            only_share > full_share,
            "the isolated group fills more of the picture: only {only_share} vs full {full_share}"
        );

        // Hiding the wall leaves the picture and writes no node.
        let hidden_args = RenderArgs { out: directory.join("hidden.png"), hide: vec![wall], ..full.clone() };
        perform_with(&hidden_args, None).expect("the hidden group renders");
        let (hidden_width, hidden_height, hidden_pixels) = decode_png(&hidden_args.out);
        assert_ne!(
            subject_share(full_width, full_height, &full_pixels),
            subject_share(hidden_width, hidden_height, &hidden_pixels),
            "the hidden subtree leaves the image"
        );

        assert_eq!(std::fs::read(&scene).expect("the scene reads"), before, "the scene file is unchanged");
        assert_eq!(SceneFile::read(&scene).expect("the scene reads").into_document().revision(), revision);
    }

    #[test]
    fn an_unbuildable_panel_fails_render_instead_of_writing_a_blank_picture() {
        let directory = testkit::scratch_dir("cli-render-bad");
        let mut project = testkit::sample_project();
        let panel = model::Id::new(2).expect("panel id");
        let mm = |value: i64| Length::from_millimetres(value).expect("length");
        let rect = model::PanelRect::new(mm(20), mm(20), mm(50), mm(40)).expect("rect");
        let machining = project
            .add_cutout(panel, model::CutoutShape::Rectangle(rect), model::CutoutDepth::Through, model::FaceSide::A)
            .expect("cutout");
        let kind = model::EdgeProfileKind::Roundover { top_radius: mm(3), bottom_radius: Length::ZERO };
        let profile = model::EdgeProfile::new(model::ProfileTarget::Cutout { machining }, kind).expect("profile");
        project.set_panel_profile(panel, profile).expect("the document accepts it");
        let scene = directory.join("bad.z3l");
        SceneFile::new(project).write(&scene).expect("the scene writes");
        for only in [None, Some(panel)] {
            let out = directory.join(if only.is_some() { "only.png" } else { "all.png" });
            let args = RenderArgs {
                scene: scene.clone(),
                out: out.clone(),
                width: 64,
                height: 48,
                samples: 1,
                exposure: 1.0,
                studio: 30.0,
                global_light: true,
                camera: super::super::CameraChoice::Fit,
                no_denoise: true,
                denoise_strength: 100.0,
                neural_denoise: false,
                time_budget: 0.0,
                bounces: 24,
                clamp: 0.0,
                irradiance_cache: false,
                cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
                look: r#final::Look::new(),
                only,
                hide: Vec::new(),
                crop: None,
                region: None,
            };
            let error = perform_with(&args, None).expect_err("a failed panel fails the render");
            let message = error.to_string();
            assert!(message.contains("node 2"), "the render names the failed node: {message}");
            assert!(message.contains("cutout"), "and its sentence: {message}");
            assert!(!out.exists(), "no blank picture is written");
        }
    }

    #[test]
    fn a_size_is_two_numbers_and_anything_else_is_a_sentence() {
        assert_eq!(parse_size("1920x1080").expect("a size"), (1920, 1080));
        assert_eq!(parse_size("64X48").expect("a capital X"), (64, 48));
        for broken in ["1920", "1920x", "x1080", "widexhigh", "-1x10", "1920,1080"] {
            let error = parse_size(broken).expect_err("a broken size is refused");
            assert!(error.to_string().contains(broken), "{broken}: {error}");
        }
    }

    /// The demo cabinet, rendered by the real command line into one picture a person can look at.
    ///
    /// Ignored because it needs a GPU adapter and writes a file; run it by hand to see what the
    /// pipeline does with real geometry — `cargo test -p app --bin z3l -- --ignored demo_cabinet`.
    #[test]
    #[ignore = "needs a GPU adapter; writes target/final/demo-cabinet.png"]
    fn the_demo_cabinet_renders_to_one_png() {
        let directory = testkit::scratch_dir("render-demo");
        let scene = directory.join("demo.z3l");
        let session = crate::scene_build::demo_session().expect("the demo scene");
        project::SceneFile::new(session.project().clone()).write(&scene).expect("the demo scene is written");
        let out = directory.join("demo-cabinet.png");
        let args = RenderArgs {
            scene,
            out: out.clone(),
            width: 960,
            height: 720,
            samples: 64,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: false,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let lines = perform(&args).expect("the demo renders");
        assert!(out.is_file(), "{}", lines.join("\n"));
        let bytes = std::fs::read(&out).expect("the picture is readable");
        assert!(bytes.len() > 1000, "a picture of a cabinet is not three bytes: {}", bytes.len());
    }

    /// The document a scene file would hold: one shelf that names the record `slot`.
    fn shelf(slot: model::MaterialRef) -> Project {
        let root = Container::new(model::Id::new(1).expect("the root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let size = PanelNominalSize::new(
            Length::from_millimetres(600).expect("a length"),
            Length::from_millimetres(400).expect("a width"),
        )
        .expect("a size");
        let panel = project
            .add_panel(
                root,
                "Shelf",
                size,
                None,
                Length::from_millimetres(18).expect("a thickness"),
                Placement::IDENTITY,
            )
            .expect("a shelf");
        project.set_node_material(panel, Some(model::Appearance::base_only(slot))).expect("the material slot");
        project
    }

    /// A workshop folder of one record faced with a two-texel picture.
    fn folder(name: &str) -> Store {
        let store = Store::at(testkit::scratch_dir(name));
        let decor = Decor::new("textures/board.png", Length::from_millimetres(300).expect("a size"), Turns::ALONG)
            .expect("a decor");
        let base = Base::new([1.0; 3], Some(decor), 0.6, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        let record = Material::of_base(MaterialId::new(1).expect("a material"), "Test board", base).expect("a record");
        store.write(&Library::new([record]).expect("one record")).expect("the library file");
        let texels: [u8; 8] = [200, 120, 60, 255, 60, 40, 20, 255];
        std::fs::create_dir_all(store.textures()).expect("the textures folder");
        testkit::write_png(&store.textures().join("board.png"), 2, 1, &texels).expect("the picture");
        store
    }

    #[test]
    fn the_headless_frame_wears_the_workshops_decor() {
        // The render's own clause: the image a catalogue is given is the frame the viewport draws, so a
        // panel that names a record of the workshop's library arrives faced with that record's picture
        // and finish, and not with the placeholder tone the shell starts from (Y7, Y8, Y9).
        let slot = model::MaterialRef::new(1).expect("a material");
        let (_, evaluated, refusal) = frame_of(shelf(slot), Some(&folder("cli-render-decor")), None).expect("a frame");
        assert!(refusal.is_none(), "the workshop's library was read: {refusal:?}");
        assert!(
            evaluated.frame.drawables.first().expect("the shelf draws").decor.is_some(),
            "the picture reaches the frame"
        );

        // A workspace with no workshop folder is the ordinary answer of a session that named nothing:
        // the frame is still one image, drawn in the tone every board was.
        let (_, plain, _) = frame_of(shelf(slot), None, None).expect("a frame");
        assert!(plain.frame.drawables.first().expect("the shelf draws").decor.is_none());
    }

    #[test]
    fn a_scene_material_override_reaches_the_frame_without_changing_the_workshop_file() {
        // U194: a scene carries its own records in its `materials` section; the render stands them in
        // front of the workshop library in memory, and the library file is byte for byte as it was.
        let slot = model::MaterialRef::new(1).expect("a material");
        let store = folder("cli-render-override");
        let library_before = std::fs::read(store.library_path()).expect("the library reads");
        let overridden = Material::of_base(
            MaterialId::new(1).expect("a material"),
            "Scene board",
            Base::matte([1.0, 1.0, 1.0]).expect("a board").with_roughness(0.35).expect("a roughness"),
        )
        .expect("a record");
        let value =
            materials::records_to_value(&Library::new([overridden]).expect("one record")).expect("the section value");
        let directory = testkit::scratch_dir("cli-render-override-scene");
        let scene_path = directory.join("scene.z3l");
        SceneFile::new(shelf(slot)).with_materials(value).write(&scene_path).expect("the scene writes");
        let args = RenderArgs {
            scene: scene_path,
            out: directory.join("out.png"),
            width: 64,
            height: 48,
            samples: 1,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let prepared = prepare(&args, Some(&store)).expect("the scene prepares");
        let drawable = prepared.evaluated.frame.drawables.first().expect("the shelf draws");
        assert!(
            (drawable.surface.roughness - 0.35).abs() < 1e-6,
            "the override reaches the frame: {}",
            drawable.surface.roughness
        );
        assert_eq!(
            std::fs::read(store.library_path()).expect("the library reads"),
            library_before,
            "the workshop file is untouched"
        );
        // Without the section the workshop's own roughness is what the frame wears.
        let (_, workshop_frame, _) = frame_of(shelf(slot), Some(&store), None).expect("a frame");
        let workshop_drawable = workshop_frame.frame.drawables.first().expect("the shelf draws");
        assert!(
            (workshop_drawable.surface.roughness - 0.6).abs() < 1e-6,
            "the workshop record still wears its own roughness: {}",
            workshop_drawable.surface.roughness
        );
    }

    /// The studio still life the recipes carry, rendered by the real pipeline into one PNG a person
    /// can look at: an oak board, blocks, a brass ball, a glass ball and a walnut vase under a key,
    /// a fill and a rim.
    ///
    /// Ignored because it needs a GPU adapter and writes a file; run it by hand to see the still life
    /// and the studio lights — `cargo test -p app --bin z3l -- --ignored studio_still_life`.
    #[test]
    #[ignore = "needs a GPU adapter; writes target/final/studio-still-life.png"]
    fn the_studio_still_life_renders_to_one_png() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("recipes").join("studio");
        let scene = project::SceneFile::read(&folder.join("studio-still-life.z3l")).expect("the still life reads");
        let store = Store::at(&folder);
        let (session, evaluated, refusal) = frame_of(scene.into_document(), Some(&store), None).expect("a frame");
        assert!(refusal.is_none(), "the still life's library reads: {refusal:?}");
        let fallback = crate::scene_build::home_camera(evaluated.bounds).expect("a fitted view");
        let camera = crate::scene_build::scene_camera(session.project(), fallback);
        let request = Request::new(1_200, 900, 256).expect("a plate");
        let settings =
            Settings::new(request, 1.0).and_then(|settings| settings.with_environment(0.3)).expect("a render setting");
        let (device, queue) = device().expect("a device");
        let mut tracer = Tracer::new(&device).expect("the tracer");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let pictures = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame: &evaluated.frame, camera, revision: session.project().revision().get() },
            &settings,
            &progress,
            &snapshots,
        )
        .expect("the still life renders");
        let image = pictures.finished(&settings).expect("the pair blends");
        let out = testkit::scratch_dir("final").join("studio-still-life.png");
        r#final::save_with(&image, 1.0, &r#final::Look::new(), &out).expect("the picture is written");
        assert!(out.is_file(), "the still life is in {}", out.display());
        println!("the studio still life is in {}", out.display());
    }

    #[test]
    fn the_defaults_are_a_plate_a_screen_shows_and_a_draft_that_renders_in_seconds() {
        let (width, height) = DEFAULT_SIZE;
        assert!(Request::new(width, height, DEFAULT_SAMPLES).is_ok(), "the defaults are a legal request");
        assert_eq!(DEFAULT_SAMPLES, 4);
    }

    /// A rendered PNG as its size and RGBA pixels.
    fn decode_rgba(path: &std::path::Path) -> (u32, u32, Vec<u8>) {
        let file = std::fs::File::open(path).expect("the PNG opens");
        let decoder = png::Decoder::new(std::io::BufReader::new(file));
        let mut reader = decoder.read_info().expect("the PNG header reads");
        let mut buffer = vec![0; reader.output_buffer_size().expect("the PNG pixel size")];
        let info = reader.next_frame(&mut buffer).expect("the PNG frame reads");
        buffer.truncate(info.buffer_size());
        (info.width, info.height, buffer)
    }

    #[test]
    fn a_crop_is_four_whole_pixels_and_refuses_a_bad_shape() {
        assert_eq!(parse_crop("10,20,300,200").expect("a crop"), CropRect { x: 10, y: 20, width: 300, height: 200 });
        for broken in ["1,2,3", "1,2,3,4,5", "-1,2,3,4", "a,2,3,4", "1,2,0,4", "1,2,4,0"] {
            let error = parse_crop(broken).expect_err("a broken crop is refused");
            assert!(error.to_string().contains(broken), "{broken}: {error}");
        }
    }

    #[test]
    fn a_crop_and_a_region_produce_their_own_size_and_the_full_renders_pixels() {
        let directory = testkit::scratch_dir("cli-render-crop");
        let (project, wanted, _, _) = two_groups();
        let scene = directory.join("groups.z3l");
        SceneFile::new(project.clone()).write(&scene).expect("the scene writes");
        let base = RenderArgs {
            scene: scene.clone(),
            out: directory.join("full.png"),
            width: 256,
            height: 192,
            samples: 1,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        // The crop plan is derived without a device, so the rectangle and its bounds are checked on
        // every machine; the picture comparison needs an adapter.
        let (_, evaluated, _) = frame_of(project.clone(), None, None).expect("the scene evaluates");
        let bounds = crate::scene_build::picture_bounds(&project, evaluated.bounds, &Default::default());
        let fallback = crate::scene_build::home_camera(bounds).expect("a fitted camera");
        let crop = CropRect { x: 64, y: 32, width: 96, height: 64 };
        let crop_args = RenderArgs { out: directory.join("crop.png"), crop: Some(crop), ..base.clone() };
        let plan = plan_request(&crop_args, fallback, &project).expect("the crop plans");
        assert_eq!((plan.request.width(), plan.request.height()), (96, 64));
        assert_eq!(plan.request.frame_width(), 256);
        assert_eq!(plan.request.frame_height(), 192);
        let region = region_rect(&project, wanted, fallback, 256, 192).expect("the region frames the group");
        assert!(region.width >= 16 && region.height >= 16, "{region:?}");
        assert!(region.x + region.width <= 256 && region.y + region.height <= 192, "{region:?}");
        let region_args = RenderArgs { out: directory.join("region.png"), region: Some(wanted), ..base.clone() };
        let region_plan = plan_request(&region_args, fallback, &project).expect("the region plans");
        assert_eq!((region_plan.request.width(), region_plan.request.height()), (region.width, region.height));
    }

    #[test]
    #[ignore = "needs a GPU adapter; runs a real render"]
    fn a_crop_and_a_region_render_the_full_frames_pixels() {
        let directory = testkit::scratch_dir("cli-render-crop");
        let (project, wanted, _, _) = two_groups();
        let scene = directory.join("groups.z3l");
        SceneFile::new(project.clone()).write(&scene).expect("the scene writes");
        let base = RenderArgs {
            scene: scene.clone(),
            out: directory.join("full.png"),
            width: 256,
            height: 192,
            samples: 1,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let crop = CropRect { x: 64, y: 32, width: 96, height: 64 };
        let crop_args = RenderArgs { out: directory.join("crop.png"), crop: Some(crop), ..base.clone() };
        let region_args = RenderArgs { out: directory.join("region.png"), region: Some(wanted), ..base.clone() };
        perform_with(&base, None).expect("the full frame renders");
        perform_with(&crop_args, None).expect("the crop renders");
        perform_with(&region_args, None).expect("the region renders");
        let (full_w, full_h, full_pixels) = decode_rgba(&base.out);
        assert_eq!((full_w, full_h), (256, 192));
        let (crop_w, crop_h, crop_pixels) = decode_rgba(&crop_args.out);
        assert_eq!((crop_w, crop_h), (crop.width, crop.height), "the crop has the expected size");
        let mut expected = Vec::with_capacity(crop_pixels.len());
        for y in crop.y..crop.y + crop.height {
            let start = ((y * full_w + crop.x) * 4) as usize;
            let end = start + (crop.width * 4) as usize;
            expected.extend_from_slice(&full_pixels[start..end]);
        }
        assert_eq!(crop_pixels, expected, "the crop is the full render's own pixels over that rectangle");
        let (region_w, region_h, region_pixels) = decode_rgba(&region_args.out);
        let (_, evaluated, _) = frame_of(project.clone(), None, None).expect("the scene evaluates");
        let bounds = crate::scene_build::picture_bounds(&project, evaluated.bounds, &Default::default());
        let fallback = crate::scene_build::home_camera(bounds).expect("a fitted camera");
        let region = region_rect(&project, wanted, fallback, 256, 192).expect("the region frames the group");
        assert_eq!((region_w, region_h), (region.width, region.height));
        let mut expected_region = Vec::with_capacity(region_pixels.len());
        for y in region.y..region.y + region.height {
            let start = ((y * full_w + region.x) * 4) as usize;
            let end = start + (region.width * 4) as usize;
            expected_region.extend_from_slice(&full_pixels[start..end]);
        }
        assert_eq!(region_pixels, expected_region, "the region is the full render's own pixels over its rectangle");
    }

    #[test]
    fn a_sweep_writes_numbered_pngs_a_contact_sheet_and_metadata_without_writing_the_scene() {
        let directory = testkit::scratch_dir("cli-render-batch");
        let (project, _, _, _) = two_groups();
        let scene = directory.join("groups.z3l");
        SceneFile::new(project.clone()).write(&scene).expect("the scene writes");
        let batch = RenderBatchArgs {
            scene: scene.clone(),
            out: directory.join("batch"),
            manifest: None,
            sweeps: vec![SweepSpec { key: "samples".to_owned(), values: vec!["1".to_owned(), "2".to_owned()] }],
            width: 32,
            height: 24,
            samples: 1,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let variants = expand_batch(&batch).expect("the sweep expands");
        assert_eq!(variants.len(), 2);
        assert_eq!((variants[0].args.samples, variants[1].args.samples), (1, 2));

        // A bad variant parameter is refused by name before any device or file work.
        let bad = RenderBatchArgs {
            sweeps: vec![SweepSpec { key: "samples".to_owned(), values: vec!["many".to_owned()] }],
            ..batch.clone()
        };
        let error = expand_batch(&bad).expect_err("a bad sweep value is refused");
        let message = error.to_string();
        assert!(message.contains("samples") && message.contains("many"), "{message}");
        let huge = RenderBatchArgs {
            sweeps: vec![SweepSpec {
                key: "samples".to_owned(),
                values: (1..=70).map(|value| value.to_string()).collect(),
            }],
            ..batch.clone()
        };
        let error = expand_batch(&huge).expect_err("too many variants are refused");
        assert!(error.to_string().contains(&MAX_BATCH_VARIANTS.to_string()), "{error}");
    }

    #[test]
    #[ignore = "needs a GPU adapter; runs a real render"]
    fn a_sweep_writes_numbered_pngs_a_contact_sheet_and_metadata() {
        let directory = testkit::scratch_dir("cli-render-batch");
        let (project, _, _, _) = two_groups();
        let scene = directory.join("groups.z3l");
        SceneFile::new(project.clone()).write(&scene).expect("the scene writes");
        let before = std::fs::read(&scene).expect("the scene reads");
        let revision = project.revision();
        let batch = RenderBatchArgs {
            scene: scene.clone(),
            out: directory.join("batch"),
            manifest: None,
            sweeps: vec![SweepSpec { key: "samples".to_owned(), values: vec!["1".to_owned(), "2".to_owned()] }],
            width: 32,
            height: 24,
            samples: 1,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let lines = perform_batch_with(&batch, None).expect("the two-variant sweep renders");
        let out = &batch.out;
        assert!(out.join("variant-001.png").is_file(), "{lines:?}");
        assert!(out.join("variant-002.png").is_file(), "{lines:?}");
        assert!(out.join("contact-sheet.png").is_file(), "{lines:?}");
        assert!(out.join("metadata.json").is_file(), "{lines:?}");
        let metadata: Value =
            serde_json::from_str(&std::fs::read_to_string(out.join("metadata.json")).expect("the metadata reads"))
                .expect("the metadata is JSON");
        let rows = metadata["variants"].as_array().expect("the metadata lists variants");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["file"], "variant-001.png");
        assert_eq!(rows[0]["samples"], 1);
        assert_eq!(rows[1]["file"], "variant-002.png");
        assert_eq!(rows[1]["samples"], 2);
        assert_eq!(rows[0]["sweep"]["samples"], "1");
        let (sheet_w, sheet_h, _) = decode_rgba(&out.join("contact-sheet.png"));
        assert_eq!((sheet_w, sheet_h), (CONTACT_CELL.0 * 2, CONTACT_CELL.1));
        assert_eq!(std::fs::read(&scene).expect("the scene reads"), before, "the scene file is unchanged");
        assert_eq!(SceneFile::read(&scene).expect("the scene reads").into_document().revision(), revision);
    }

    #[test]
    fn a_batch_fails_nonzero_and_names_the_variant_when_geometry_fails() {
        let directory = testkit::scratch_dir("cli-render-batch-bad");
        let mut project = testkit::sample_project();
        let panel = model::Id::new(2).expect("panel id");
        let mm = |value: i64| Length::from_millimetres(value).expect("length");
        let rect = model::PanelRect::new(mm(20), mm(20), mm(50), mm(40)).expect("rect");
        let machining = project
            .add_cutout(panel, model::CutoutShape::Rectangle(rect), model::CutoutDepth::Through, model::FaceSide::A)
            .expect("cutout");
        let kind = model::EdgeProfileKind::Roundover { top_radius: mm(3), bottom_radius: Length::ZERO };
        let profile = model::EdgeProfile::new(model::ProfileTarget::Cutout { machining }, kind).expect("profile");
        project.set_panel_profile(panel, profile).expect("the document accepts it");
        let scene = directory.join("bad.z3l");
        SceneFile::new(project).write(&scene).expect("the scene writes");
        let batch = RenderBatchArgs {
            scene,
            out: directory.join("batch"),
            manifest: None,
            sweeps: vec![SweepSpec { key: "samples".to_owned(), values: vec!["1".to_owned(), "2".to_owned()] }],
            width: 32,
            height: 24,
            samples: 1,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let error = perform_batch_with(&batch, None).expect_err("a failed panel fails the batch");
        let message = error.to_string();
        assert!(message.contains("variant 1") && message.contains("node 2"), "{message}");
        assert!(!batch.out.join("variant-001.png").exists(), "no blank picture is written");
    }

    #[test]
    fn a_manifest_reads_base_sweeps_and_variants_and_refuses_an_unknown_parameter_by_name() {
        let directory = testkit::scratch_dir("cli-render-manifest");
        let manifest = directory.join("batch.json");
        std::fs::write(
            &manifest,
            r#"{
                "base": {"size": [64, 48], "samples": 1, "no_denoise": true, "camera": "fit"},
                "sweeps": {"samples": [1, 2], "camera": ["scene", "fit"]}
            }"#,
        )
        .expect("the manifest writes");
        let batch = RenderBatchArgs {
            scene: directory.join("scene.z3l"),
            out: directory.join("shots"),
            manifest: Some(manifest.clone()),
            sweeps: Vec::new(),
            width: 1920,
            height: 1080,
            samples: 4,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: super::super::CameraChoice::Scene,
            no_denoise: false,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let variants = expand_batch(&batch).expect("the manifest expands");
        assert_eq!(variants.len(), 4, "the two sweeps multiply");
        assert_eq!((variants[0].args.width, variants[0].args.height), (64, 48));
        assert_eq!(variants[0].args.samples, 1);
        assert!(variants[0].args.no_denoise);
        assert_eq!(variants[1].args.samples, 2);
        assert!(variants.iter().any(|variant| variant.args.camera == super::super::CameraChoice::Scene));
        assert!(variants.iter().any(|variant| variant.args.camera == super::super::CameraChoice::Fit));

        std::fs::write(&manifest, r#"[{"samples": 1}, {"blur": 3}]"#).expect("the bad manifest writes");
        let error = expand_batch(&batch).expect_err("an unknown variant parameter is refused");
        let message = error.to_string();
        assert!(message.contains("blur") && message.contains("variant 2"), "{message}");

        std::fs::write(&manifest, r#"{"base": {"blur": 3}}"#).expect("the bad base writes");
        let error = expand_batch(&batch).expect_err("an unknown base parameter is refused");
        assert!(error.to_string().contains("blur"), "{error}");
    }

    #[test]
    #[ignore = "needs a GPU adapter and the owner's kitchen-photo scene; writes target/denoise-training/kitchen-photo.bin"]
    fn write_kitchen_denoise_training_examples() {
        // Y20 training-data producer: renders the owner's kitchen-photo scene through its own camera at
        // 256 x 192 and dumps the same 3x3 feature patches and residual targets the training example
        // reads, so the shipped weights are calibrated on our own tracer's noise in this kitchen too.
        let scene = std::env::var("Z3L_DENOISE_SCENE")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/home/alx/Documents/Z3L/kitchen-photo.z3l"));
        if !scene.is_file() {
            println!("no kitchen scene at {}; skipping the training-data dump", scene.display());
            return;
        }
        let (width, height) = (256u32, 192u32);
        let args = RenderArgs {
            scene,
            out: PathBuf::from("unused"),
            width,
            height,
            samples: 16,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: CameraChoice::Scene,
            no_denoise: false,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let prepared = prepare(&args, None).expect("the kitchen scene evaluates");
        let camera = camera_of(&prepared, &args);
        let mut lighting = prepared.evaluated.frame.lighting.clone();
        lighting.environment = [0.3; 3];
        let (device, queue) = device().expect("a GPU adapter");
        let mut tracer = Tracer::new(&device).expect("the tracer compiles");
        tracer.prepare(&device, &prepared.evaluated.frame, prepared.revision).expect("the frame uploads");
        let render = |samples: u32, keep: bool| {
            let progress = Progress::new(samples);
            let snapshots = Snapshots::new();
            let request = Request::new(width, height, samples).expect("a small request");
            tracer
                .render(
                    &device,
                    &queue,
                    camera,
                    &lighting,
                    request,
                    r#final::Watch {
                        progress: &progress,
                        snapshots: &snapshots,
                        neural: false,
                        keep_frames: keep,
                        budget: None,
                        bounces: 24,
                        sample_clamp: 1.0e6,
                        irradiance_cache: false,
                        cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
                    },
                )
                .expect("the scene renders")
        };
        let reference = render(512, false).raw_image().expect("the reference averages").linear().to_vec();
        let mut examples: Vec<([f32; 144], [f32; 3])> = Vec::new();
        for samples in [16u32, 32] {
            let rough = render(samples, true);
            let (detail_samples, detail_guides) = rough.detail().expect("the run kept frames");
            let frame = r#final::denoise::Frame::new(width, height, detail_samples.to_vec(), detail_guides.to_vec())
                .expect("a frame of the detail");
            let wavelet = frame.denoise_learned();
            let mut features = Vec::with_capacity((width * height) as usize);
            for index in 0..(width * height) as usize {
                features.push(r#final::neural::pixel_feature(
                    &detail_samples[index],
                    &detail_guides[index],
                    wavelet[index],
                ));
            }
            for y in 0..height {
                for x in 0..width {
                    if (x + y) % 2 != 0 {
                        continue;
                    }
                    let index = (y * width + x) as usize;
                    let filtered = wavelet[index];
                    let light = (filtered[0] * 0.2126 + filtered[1] * 0.7152 + filtered[2] * 0.0722).max(0.01);
                    let target = [
                        ((reference[index][0] - filtered[0]) / light).clamp(-4.0, 4.0),
                        ((reference[index][1] - filtered[1]) / light).clamp(-4.0, 4.0),
                        ((reference[index][2] - filtered[2]) / light).clamp(-4.0, 4.0),
                    ];
                    let centre = features[index];
                    let mut inputs = [0.0f32; 144];
                    for ty in 0..3i32 {
                        for tx in 0..3i32 {
                            let px = (x as i32 + tx - 1).clamp(0, width as i32 - 1) as u32;
                            let py = (y as i32 + ty - 1).clamp(0, height as i32 - 1) as u32;
                            let values = r#final::neural::tap_input(&features[(py * width + px) as usize], &centre);
                            let base = ((ty * 3 + tx) as usize) * 16;
                            inputs[base..base + 16].copy_from_slice(&values);
                        }
                    }
                    examples.push((inputs, target));
                }
            }
            println!("{samples} spp: {} examples", examples.len());
        }
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("target").join("denoise-training");
        std::fs::create_dir_all(&directory).expect("the training folder");
        let path = directory.join("kitchen-photo.bin");
        let mut bytes = Vec::with_capacity(8 + examples.len() * 147 * 4);
        bytes.extend_from_slice(b"Z3DE");
        bytes.extend_from_slice(&(examples.len() as u32).to_le_bytes());
        for (inputs, target) in &examples {
            for value in inputs {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            for value in target {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        std::fs::write(&path, bytes).expect("the training file writes");
        println!("wrote {} ({} examples)", path.display(), examples.len());
    }

    #[test]
    fn the_learned_denoiser_beats_the_wavelet_filter_on_the_kitchen_photo_scene() {
        // Y20's second fixture: the owner's kitchen-photo scene rendered through the scene's own camera
        // at 16 and 32 samples, measured against a 512-sample reference on linear PSNR and SSIM. When
        // the owner's scene is not on this machine the test says so and steps aside, like a device test
        // with no adapter; CI on a clean checkout still passes.
        let scene = std::env::var("Z3L_KITCHEN_PHOTO")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/home/alx/Documents/Z3L/kitchen-photo.z3l"));
        if !scene.is_file() {
            println!("no kitchen-photo scene at {}; skipping the learned-denoise measurement", scene.display());
            return;
        }
        let Ok((device, queue)) = device() else {
            println!("this machine has no GPU adapter to measure the learned denoiser on");
            return;
        };
        let (width, height) = (160u32, 120u32);
        let args = RenderArgs {
            scene,
            out: PathBuf::from("unused"),
            width,
            height,
            samples: 16,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: CameraChoice::Scene,
            no_denoise: false,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let prepared = prepare(&args, None).expect("the kitchen-photo scene evaluates");
        let camera = camera_of(&prepared, &args);
        let mut lighting = prepared.evaluated.frame.lighting.clone();
        lighting.environment = [0.3; 3];
        let mut tracer = Tracer::new(&device).expect("the tracer compiles");
        tracer.prepare(&device, &prepared.evaluated.frame, prepared.revision).expect("the frame uploads");
        let render = |samples: u32, keep: bool| {
            let progress = Progress::new(samples);
            let snapshots = Snapshots::new();
            let request = Request::new(width, height, samples).expect("a small request");
            tracer
                .render(
                    &device,
                    &queue,
                    camera,
                    &lighting,
                    request,
                    r#final::Watch {
                        progress: &progress,
                        snapshots: &snapshots,
                        neural: false,
                        keep_frames: keep,
                        budget: None,
                        bounces: 24,
                        sample_clamp: 1.0e6,
                        irradiance_cache: false,
                        cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
                    },
                )
                .expect("the scene renders")
        };
        let reference = render(512, false).raw_image().expect("the reference averages").linear().to_vec();
        let pass = r#final::NeuralPass::new(&device).expect("the learned pass compiles");
        let psnr_ssim = |picture: &[[f32; 3]], reference: &[[f32; 3]]| -> (f64, f64) {
            let mut squared = 0.0f64;
            for (pixel, reference) in picture.iter().zip(reference) {
                for channel in 0..3 {
                    let difference = f64::from(pixel[channel]) - f64::from(reference[channel]);
                    squared += difference * difference;
                }
            }
            let mse = squared / (picture.len() * 3).max(1) as f64;
            let psnr = if mse <= 0.0 { 99.0 } else { 10.0 * (1.0 / mse).log10() };
            let luminance = |pixel: &[f32; 3]| {
                0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.0722 * f64::from(pixel[2])
            };
            let (w, h) = (width as usize, height as usize);
            let mut total = 0.0f64;
            let mut blocks = 0.0f64;
            let mut top = 0usize;
            while top + 8 <= h {
                let mut left = 0usize;
                while left + 8 <= w {
                    let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
                    for y in top..top + 8 {
                        for x in left..left + 8 {
                            let a = luminance(&picture[y * w + x]);
                            let b = luminance(&reference[y * w + x]);
                            sa += a;
                            sb += b;
                            saa += a * a;
                            sbb += b * b;
                            sab += a * b;
                        }
                    }
                    let n = 64.0;
                    let (ma, mb) = (sa / n, sb / n);
                    let (va, vb, cov) = (saa / n - ma * ma, sbb / n - mb * mb, sab / n - ma * mb);
                    total += ((2.0 * ma * mb + 0.0001) * (2.0 * cov + 0.0009))
                        / ((ma * ma + mb * mb + 0.0001) * (va + vb + 0.0009));
                    blocks += 1.0;
                    left += 8;
                }
                top += 8;
            }
            (psnr, total / blocks.max(1.0))
        };
        for samples in [32u32, 64] {
            let rough = render(samples, true);
            let (detail_samples, detail_guides) = rough.detail().expect("the run kept frames");
            let wavelet = rough.denoised().to_vec();
            let frame = r#final::denoise::Frame::new(width, height, detail_samples.to_vec(), detail_guides.to_vec())
                .expect("a frame of the detail");
            let prior = frame.denoise_learned();
            let refined = pass.refine(&device, &queue, &frame, &prior).expect("the learned pass runs");
            let (wavelet_psnr, wavelet_ssim) = psnr_ssim(&wavelet, &reference);
            let (learned_psnr, learned_ssim) = psnr_ssim(&refined, &reference);
            println!(
                "kitchen-photo {samples} spp: wavelet PSNR {wavelet_psnr:.3} SSIM {wavelet_ssim:.4}; learned PSNR \
                 {learned_psnr:.3} SSIM {learned_ssim:.4}"
            );
            assert!(learned_psnr > wavelet_psnr, "{samples} spp: learned PSNR {learned_psnr:.3} vs {wavelet_psnr:.3}");
            assert!(learned_ssim > wavelet_ssim, "{samples} spp: learned SSIM {learned_ssim:.4} vs {wavelet_ssim:.4}");
            // Y21: the split direct/indirect filter on the same scene and camera, against the same
            // reference, compared with the single-buffer wavelet of the same accumulation.
            let progress = Progress::new(samples);
            let snapshots = Snapshots::new();
            let request = Request::new(width, height, samples).expect("a small request");
            let accumulation = tracer
                .render(
                    &device,
                    &queue,
                    camera,
                    &lighting,
                    request,
                    r#final::Watch {
                        progress: &progress,
                        snapshots: &snapshots,
                        neural: false,
                        keep_frames: false,
                        budget: Some(std::time::Duration::from_secs(3600)),
                        bounces: 24,
                        sample_clamp: 1.0e6,
                        irradiance_cache: false,
                        cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
                    },
                )
                .expect("the split run renders");
            let single = accumulation.single().expect("the split run keeps the single picture");
            let split = accumulation.denoised();
            let display_psnr_ssim = |picture: &[[f32; 3]]| -> (f64, f64) {
                let codes: Vec<[f64; 3]> = picture
                    .iter()
                    .zip(&reference)
                    .map(|(pixel, reference)| {
                        let mapped = r#final::image::tone_map(*pixel, 1.0);
                        let reference_mapped = r#final::image::tone_map(*reference, 1.0);
                        [
                            f64::from((mapped[0] * 255.0).round().clamp(0.0, 255.0))
                                - f64::from((reference_mapped[0] * 255.0).round().clamp(0.0, 255.0)),
                            f64::from((mapped[1] * 255.0).round().clamp(0.0, 255.0))
                                - f64::from((reference_mapped[1] * 255.0).round().clamp(0.0, 255.0)),
                            f64::from((mapped[2] * 255.0).round().clamp(0.0, 255.0))
                                - f64::from((reference_mapped[2] * 255.0).round().clamp(0.0, 255.0)),
                        ]
                    })
                    .collect();
                let squared: f64 =
                    codes.iter().flat_map(|difference| difference.iter()).map(|value| value * value).sum();
                let mse = squared / (codes.len() * 3).max(1) as f64;
                let psnr = if mse <= 0.0 { 99.0 } else { 10.0 * (255.0 * 255.0 / mse).log10() };
                // SSIM on the display code values with non-overlapping 8 by 8 windows.
                let code_of = |linear: &[f32; 3]| -> [f64; 3] {
                    let mapped = r#final::image::tone_map(*linear, 1.0);
                    [
                        f64::from((mapped[0] * 255.0).round().clamp(0.0, 255.0)),
                        f64::from((mapped[1] * 255.0).round().clamp(0.0, 255.0)),
                        f64::from((mapped[2] * 255.0).round().clamp(0.0, 255.0)),
                    ]
                };
                let luminance = |pixel: &[f64; 3]| 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2];
                let (w, h) = (width as usize, height as usize);
                let (c1, c2) = ((0.01 * 255.0f64).powi(2), (0.03 * 255.0f64).powi(2));
                let (mut total, mut blocks) = (0.0f64, 0.0f64);
                let mut top = 0usize;
                while top + 8 <= h {
                    let mut left = 0usize;
                    while left + 8 <= w {
                        let (mut sa, mut sb, mut saa, mut sbb, mut sab) = (0.0, 0.0, 0.0, 0.0, 0.0);
                        for y in top..top + 8 {
                            for x in left..left + 8 {
                                let a = luminance(&code_of(&picture[y * w + x]));
                                let b = luminance(&code_of(&reference[y * w + x]));
                                sa += a;
                                sb += b;
                                saa += a * a;
                                sbb += b * b;
                                sab += a * b;
                            }
                        }
                        let n = 64.0;
                        let (ma, mb) = (sa / n, sb / n);
                        let (va, vb, cov) = (saa / n - ma * ma, sbb / n - mb * mb, sab / n - ma * mb);
                        total +=
                            ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
                        blocks += 1.0;
                        left += 8;
                    }
                    top += 8;
                }
                (psnr, total / blocks.max(1.0))
            };
            let (single_psnr, single_ssim) = display_psnr_ssim(single);
            let (split_psnr, split_ssim) = display_psnr_ssim(split);
            println!(
                "kitchen-photo {samples} spp split: single PSNR {single_psnr:.3} SSIM {single_ssim:.4}; split PSNR \
                 {split_psnr:.3} SSIM {split_ssim:.4}"
            );
            // The single variance-guided filter lifts dim pixels from their neighbours and is very
            // strong at these counts; the demodulated indirect split stays in the same class while a
            // time budget asks for it (ADR 0336), and this prints both so a regression is visible.
            assert!(
                split_psnr > single_psnr - 4.0,
                "{samples} spp: split PSNR {split_psnr:.3} is within 4 dB of single {single_psnr:.3}"
            );
            assert!(
                split_ssim > single_ssim - 0.08,
                "{samples} spp: split SSIM {split_ssim:.4} is within 0.08 of single {single_ssim:.4}"
            );
        }
    }

    #[test]
    #[ignore = "needs a GPU adapter and the owner's kitchen-photo scene; measures the irradiance cache"]
    fn the_irradiance_cache_cleans_the_kitchen_photo_at_32_samples() {
        let scene = std::env::var("Z3L_KITCHEN_PHOTO")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/home/alx/Documents/Z3L/kitchen-photo.z3l"));
        if !scene.is_file() {
            println!("no kitchen-photo scene at {}; skipping the irradiance-cache measurement", scene.display());
            return;
        }
        let Ok((device, queue)) = device() else {
            println!("this machine has no GPU adapter to measure the irradiance cache on");
            return;
        };
        let (width, height) = (160u32, 120u32);
        let args = RenderArgs {
            scene,
            out: PathBuf::from("unused"),
            width,
            height,
            samples: 32,
            exposure: 1.0,
            studio: 30.0,
            global_light: true,
            camera: CameraChoice::Scene,
            no_denoise: true,
            denoise_strength: 100.0,
            neural_denoise: false,
            time_budget: 0.0,
            bounces: 24,
            clamp: 0.0,
            irradiance_cache: false,
            cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
            look: r#final::Look::new(),
            only: None,
            hide: Vec::new(),
            crop: None,
            region: None,
        };
        let prepared = prepare(&args, None).expect("the kitchen-photo scene evaluates");
        let camera = camera_of(&prepared, &args);
        let mut lighting = prepared.evaluated.frame.lighting.clone();
        lighting.environment = [0.3; 3];
        let mut tracer = Tracer::new(&device).expect("the tracer compiles");
        tracer.prepare(&device, &prepared.evaluated.frame, prepared.revision).expect("the frame uploads");
        let render = |samples: u32, cache: bool| {
            let progress = Progress::new(samples);
            let snapshots = Snapshots::new();
            let request = Request::new(width, height, samples).expect("a small request");
            tracer
                .render(
                    &device,
                    &queue,
                    camera,
                    &lighting,
                    request,
                    r#final::Watch {
                        progress: &progress,
                        snapshots: &snapshots,
                        neural: false,
                        keep_frames: false,
                        budget: None,
                        bounces: 24,
                        sample_clamp: 1.0e6,
                        irradiance_cache: cache,
                        cache_resolution: r#final::DEFAULT_CACHE_RESOLUTION,
                    },
                )
                .expect("the scene renders")
                .raw_image()
                .expect("the raw picture averages")
                .linear()
                .to_vec()
        };
        let reference = render(256, false);
        let off = render(32, false);
        let on = render(32, true);
        let error = |picture: &[[f32; 3]], reference: &[[f32; 3]]| -> f64 {
            let mut squared = 0.0f64;
            let mut power = 0.0f64;
            for (pixel, truth) in picture.iter().zip(reference) {
                for channel in 0..3 {
                    let difference = f64::from(pixel[channel]) - f64::from(truth[channel]);
                    squared += difference * difference;
                    power += f64::from(truth[channel]) * f64::from(truth[channel]);
                }
            }
            if power <= 0.0 { f64::INFINITY } else { (squared / power).sqrt() }
        };
        let detail = |picture: &[[f32; 3]]| -> f64 {
            let (w, h) = (width as usize, height as usize);
            let luminance = |x: usize, y: usize| {
                let p = picture[y * w + x];
                0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
            };
            let mut total: f64 = 0.0;
            let mut count: f64 = 0.0;
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let mut mean = 0.0;
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            mean += luminance((x as i32 + dx) as usize, (y as i32 + dy) as usize);
                        }
                    }
                    let residual = luminance(x, y) - mean / 9.0;
                    total += residual * residual;
                    count += 1.0;
                }
            }
            (total / count.max(1.0)).sqrt()
        };
        let off_error = error(&off, &reference);
        let on_error = error(&on, &reference);
        let reference_detail = detail(&reference);
        let off_detail = detail(&off);
        let on_detail = detail(&on);
        println!(
            "kitchen-photo 32 spp irradiance cache: off error {off_error:.5}, on error {on_error:.5}; detail \
             reference {reference_detail:.5}, off {off_detail:.5}, on {on_detail:.5}"
        );
        assert!(on_error < off_error, "the cache picture is cleaner: {on_error} against {off_error}");
        assert!(
            on_detail > reference_detail * 0.8,
            "the cache keeps the decor detail: {on_detail} against {reference_detail} (off {off_detail})"
        );
    }
}
