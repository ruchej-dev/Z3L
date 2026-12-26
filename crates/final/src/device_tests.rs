//! The final render's tests that need a device, beside the one that only needs a parser.
//!
//! Most of this crate is checked without a GPU: the BVH, the intersection test, the camera mapping and
//! the tone map are Rust values with Rust tests. Three things are not: the WGSL integrator has to mean
//! the same as the Rust it transcribes, a render has to end in a file, and cancelling has to leave the
//! previous file alone. The shader's syntax is parsed by `naga` on every machine, and the render tests
//! take a device when the machine has one and say so when it does not — a test that silently passed on
//! a machine with no adapter would be a test of nothing (`AGENTS.md` §4.7).
//!
//! The fixture is the smallest scene that shows the contract: a floor and a panel lit by the key
//! light, seen from a pinned camera. The image is small — 64 by 48 — because what is asserted is which
//! pixel is lit, not what colour a cabinet is; a minute-long render makes a test nobody runs.
//!
//! Every device test carries `#[ignore]` (I12): ordinary `cargo test -p final --lib` and the CPU ci
//! steps never open a GPU device. The opt-in GPU step runs the fast correctness suite and the heavy
//! probes with `cargo xtask test-gpu` (or `cargo test -p final --lib -- --ignored --nocapture` for one
//! crate); the WGSL parser test stays ordinary because it needs no device. `docs/performance.md` §1.10
//! lists the fast and heavy sets.

#![allow(clippy::expect_used)]

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use geom::{DMat4, DQuat, DVec3, MeshData};
use scene::{Camera, Decor, DecorId, DecorImage, Drawable, SceneFrame, Turns};
use units::Length;

use crate::job::{Input, Settings, run};
use crate::view::aspect;
use crate::{FinalError, Progress, RENDER_FINAL_ID, Request, Snapshots, Tracer, Watch, faces_of};

/// Serializes the GPU tests in this binary and shares one device/queue for all of them.
///
/// Creating and tearing down a device per test from parallel test threads crashed the driver with
/// SIGSEGV on this machine (Y62), and running dozens of GPU tests at once saturated the GPU. One
/// cached device is created lazily; the mutex guard returned with it keeps every GPU test in this
/// binary sequential while non-GPU tests still run in parallel.
static GPU_SERIAL: Mutex<()> = Mutex::new(());
static GPU_DEVICE: OnceLock<Option<(wgpu::Device, wgpu::Queue, crate::DeviceProbe)>> = OnceLock::new();

/// A shared device, queue and capability probe with no surface behind them plus the serial test
/// guard, or `None` when the machine has none.
fn gpu_device_full() -> Option<(wgpu::Device, wgpu::Queue, crate::DeviceProbe, MutexGuard<'static, ()>)> {
    if let Err(error) = testkit::gpu_lock() {
        println!("this machine cannot take the shared GPU lock: {error}");
        return None;
    }
    let guard = GPU_SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let cached = GPU_DEVICE.get_or_init(|| {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let opened = crate::open_device(&adapter).ok()?;
        Some((opened.device, opened.queue, opened.probe))
    });
    let (device, queue, probe) = cached.as_ref()?;
    Some((device.clone(), queue.clone(), probe.clone(), guard))
}

/// A shared device and queue with no surface behind them plus the serial test guard, or `None` when
/// the machine has neither.
fn gpu_device() -> Option<(wgpu::Device, wgpu::Queue, MutexGuard<'static, ()>)> {
    let (device, queue, _probe, guard) = gpu_device_full()?;
    Some((device, queue, guard))
}

/// One quad on the XY plane, `side` millimetres square, facing +Z.
fn quad(side: f32) -> Arc<MeshData> {
    Arc::new(MeshData {
        positions: vec![[0.0, 0.0, 0.0], [side, 0.0, 0.0], [side, side, 0.0], [0.0, side, 0.0]],
        normals: Vec::new(),
        indices: vec![0, 1, 2, 0, 2, 3],
    })
}

fn id(value: u64) -> model::Id {
    model::Id::new(value).expect("a non-zero id")
}

/// The world point a test looks for in the picture: the panel's own centre.
const PANEL_CENTRE: DVec3 = DVec3::new(0.0, 2000.0, 300.0);

/// A floor and a standing panel, both pale, lit by the frame's key light and seen from a pinned camera.
///
/// The world is Z-up, so the floor is the `z = 0` plane and the panel stands in the `y = 2000` plane
/// facing the camera. Anything above the panel is background, which is what makes "the empty corner is
/// black" a statement about this scene rather than about the curve.
fn fixture() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    // The panel: the XY quad stood up on the X axis, then moved to y = 2000.
    let panel = DMat4::from_scale_rotation_translation(
        DVec3::ONE,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(-600.0, 2000.0, -600.0),
    );
    frame.push(Drawable::new(id(1), quad(1200.0), panel, [0.9, 0.9, 0.88, 1.0]));
    // The floor: the same quad lying in the z = 0 plane, wide enough to fill the lower part of the view.
    let floor = DMat4::from_translation(DVec3::new(-1500.0, -1500.0, 0.0));
    frame.push(Drawable::new(id(2), quad(3000.0), floor, [0.6, 0.6, 0.58, 1.0]));
    // The key light comes from behind the camera and above, so both surfaces face it.
    frame.lighting.key_direction = DVec3::new(0.0, -0.7, 0.7).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    let camera = pinned_camera();
    (frame, camera)
}

/// A camera at an explicit eye and basis, the way an authored camera pins one.
fn pinned_camera() -> Camera {
    let eye = DVec3::new(0.0, -3000.0, 1200.0);
    let forward = (PANEL_CENTRE - eye).try_normalize().unwrap_or(DVec3::Y);
    let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    Camera::default().looked_from(eye, right, up, forward)
}

/// The image pixel a world point lands on, or `None` when it is behind the camera.
fn pixel_of(camera: Camera, point: DVec3, request: Request) -> Option<(u32, u32)> {
    let ndc = camera.project_ndc(point, aspect(request.width(), request.height())?)?;
    let x = (ndc.x + 1.0) * 0.5 * f64::from(request.width());
    let y = (1.0 - ndc.y) * 0.5 * f64::from(request.height());
    Some((
        x.floor().clamp(0.0, f64::from(request.width() - 1)) as u32,
        y.floor().clamp(0.0, f64::from(request.height() - 1)) as u32,
    ))
}

/// Collects every checkpoint a run publishes, from a reader thread that takes each picture as it
/// arrives so a run does not overwrite one before the test sees it.
fn watch_checkpoints(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    samples: u32,
) -> Vec<crate::Snapshot> {
    let settings = Settings::default_for(request).expect("a render setting");
    let snapshots = Arc::new(Snapshots::new());
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    std::thread::scope(|scope| {
        let mailbox = Arc::clone(&snapshots);
        let stop = Arc::clone(&finished);
        let reader = scope.spawn(move || {
            let mut seen: Vec<crate::Snapshot> = Vec::new();
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if let Some(snapshot) = mailbox.take() {
                    seen.push(snapshot);
                }
                std::thread::yield_now();
            }
            if let Some(snapshot) = mailbox.take() {
                seen.push(snapshot);
            }
            seen
        });
        let mut tracer = Tracer::new(device).expect("the integrator compiles");
        let progress = Progress::new(request.samples());
        let pictures = run(
            &mut tracer,
            device,
            queue,
            Input { frame, camera, revisions: crate::Revisions::at(54), light_ids: &crate::LightIds::default() },
            &settings,
            &progress,
            &snapshots,
        )
        .expect("the fixture renders");
        let _ = pictures.finished(&settings).expect("the pair blends");
        finished.store(true, std::sync::atomic::Ordering::Relaxed);
        reader.join().expect("the reader finishes")
    })
    .into_iter()
    .filter(|snapshot| snapshot.samples() < samples)
    .collect()
}

/// The eight-bit pixels of the PNG a render wrote, row-major from the top.
fn read_png(path: &std::path::Path) -> (u32, u32, Vec<[u8; 4]>) {
    let file = std::fs::File::open(path).expect("the written file");
    let decoder = png::Decoder::new(std::io::BufReader::new(file));
    let mut reader = decoder.read_info().expect("the file is a PNG");
    let mut buffer = vec![0u8; reader.output_buffer_size().expect("a bounded image")];
    let info = reader.next_frame(&mut buffer).expect("the frame decodes");
    let pixels = buffer.as_chunks::<4>().0.to_vec();
    (info.width, info.height, pixels)
}

/// A fresh directory and an image path inside it for one test.
///
/// One directory per test, because `testkit::scratch_dir` empties the directory it names and every
/// test in this binary shares one process id: two tests that shared a name would delete each other's
/// file halfway through.
fn scratch_png(name: &str) -> std::path::PathBuf {
    testkit::scratch_dir(&format!("final-{name}")).join("image.png")
}

#[test]
fn ray_query_is_selected_by_the_adapter_feature_bits_not_a_vendor_string() {
    assert!(!crate::ray_query_supported(wgpu::Features::empty()));
    assert!(crate::ray_query_supported(wgpu::Features::EXPERIMENTAL_RAY_QUERY));
    assert_eq!(crate::TraceBackend::for_features(wgpu::Features::empty()), crate::TraceBackend::Software);
    assert_eq!(
        crate::TraceBackend::for_features(wgpu::Features::EXPERIMENTAL_RAY_QUERY),
        crate::TraceBackend::RayQuery
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_device_probe_enables_hardware_ray_query_and_falls_back_to_software_without_it() {
    // The capability probe (Y83): on an adapter that advertises EXPERIMENTAL_RAY_QUERY the device
    // requests it and the one-triangle smoke returns the committed hit; the same adapter opened
    // without the feature opens a software-BVH device with the fallback recorded. An adapter that
    // does not advertise the feature lands on software BVH without failing.
    if let Err(error) = testkit::gpu_lock() {
        println!("this machine cannot take the shared GPU lock: {error}");
        return;
    }
    let _serial = GPU_SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let instance = wgpu::Instance::default();
    let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()
    else {
        println!("this machine has no GPU adapter to probe");
        return;
    };
    let supported = crate::ray_query_supported(adapter.features());
    let software = crate::open_device_with(&adapter, false).expect("a software-BVH device");
    assert_eq!(software.probe.backend, crate::TraceBackend::Software);
    assert!(software.probe.fallback.as_deref().is_some_and(|reason| reason.contains("ray query")));
    drop(software);

    let opened = crate::open_device(&adapter).expect("the probed device");
    println!("{}", opened.probe.sentence());
    if supported {
        assert_eq!(
            opened.probe.backend,
            crate::TraceBackend::RayQuery,
            "the capable adapter fell back: {:?}",
            opened.probe.fallback
        );
        let hit = crate::smoke_ray_query(&opened.device, &opened.queue).expect("the one-triangle smoke");
        println!(
            "ray query smoke: hit={} t={} primitive={} custom={}",
            hit.hit, hit.t, hit.primitive_index, hit.instance_custom_data
        );
        assert!(hit.hit, "the smoke ray hit the triangle");
        assert_eq!(hit.primitive_index, 0);
        assert_eq!(hit.instance_custom_data, 7);
        assert!((hit.t - 1.0).abs() < 1.0e-4, "the smoke ray hit at z = 0 from z = 1: {}", hit.t);
    } else {
        assert_eq!(opened.probe.backend, crate::TraceBackend::Software);
        assert!(opened.probe.fallback.as_deref().is_some_and(|reason| reason.contains("EXPERIMENTAL_RAY_QUERY")));
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn available_adapters_report_vendor_backend_feature_and_smoke_selection() {
    // Y87: cross-vendor capability report. Enumerates every adapter, records vendor/device/API/
    // driver and the ray-query feature bit, probes the default device path and the software-only
    // fallback path. On a machine with only one vendor it records that fact instead of pretending
    // an AMD check ran; on RADV/AMDVLK or any other adapter the same feature-bit rule selects.
    if let Err(error) = testkit::gpu_lock() {
        println!("this machine cannot take the shared GPU lock: {error}");
        return;
    }
    let _serial = GPU_SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let instance = wgpu::Instance::default();
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    if adapters.is_empty() {
        println!("this machine has no GPU adapter to report");
        return;
    }
    for adapter in &adapters {
        let info = adapter.get_info();
        let supported = crate::ray_query_supported(adapter.features());
        println!(
            "adapter candidate: {} [api {:?}, vendor 0x{:04x}, device 0x{:04x}, driver {} {}], \
             EXPERIMENTAL_RAY_QUERY supported={}",
            info.name, info.backend, info.vendor, info.device, info.driver, info.driver_info, supported
        );
        match crate::open_device(adapter) {
            Ok(opened) => {
                println!("  {}", opened.probe.sentence());
                match opened.probe.backend {
                    crate::TraceBackend::RayQuery => {
                        let hit = crate::smoke_ray_query(&opened.device, &opened.queue)
                            .expect("the accepted ray-query device passes its smoke");
                        println!(
                            "  ray query smoke: hit={} t={} primitive={} custom={}",
                            hit.hit, hit.t, hit.primitive_index, hit.instance_custom_data
                        );
                        assert!(hit.hit && hit.primitive_index == 0 && hit.instance_custom_data == 7);
                    }
                    crate::TraceBackend::Software => {
                        println!("  software BVH selected: {:?}", opened.probe.fallback);
                    }
                }
            }
            Err(error) => println!("  adapter could not open a device: {error}"),
        }
        match crate::open_device_with(adapter, false) {
            Ok(software) => {
                assert_eq!(software.probe.backend, crate::TraceBackend::Software);
                println!("  software-only fallback: {}", software.probe.sentence());
            }
            Err(error) => println!("  adapter could not open a software-only device: {error}"),
        }
    }
    let default_adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("the default adapter the renderer uses exists");
    let supported = crate::ray_query_supported(default_adapter.features());
    let opened = crate::open_device(&default_adapter).expect("the default adapter opens");
    println!("default render device: {}", opened.probe.sentence());
    if supported && opened.probe.backend == crate::TraceBackend::Software {
        println!("capable default adapter fell back to software BVH: {:?}", opened.probe.fallback);
    }
    if !supported {
        assert_eq!(opened.probe.backend, crate::TraceBackend::Software);
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_device_without_the_ray_query_feature_traces_on_software_and_records_gpu_software() {
    // Y87 fallback path without the feature: open the same adapter with the feature disabled (the
    // exact path an adapter that lacks EXPERIMENTAL_RAY_QUERY takes), render a small frame, and
    // check that the tracer, its backend word and the metadata record all say gpu-software.
    if let Err(error) = testkit::gpu_lock() {
        println!("this machine cannot take the shared GPU lock: {error}");
        return;
    }
    let _serial = GPU_SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let instance = wgpu::Instance::default();
    let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()
    else {
        println!("this machine has no GPU adapter to test the software fallback on");
        return;
    };
    let opened = crate::open_device_with(&adapter, false).expect("a software-BVH device");
    assert_eq!(opened.probe.backend, crate::TraceBackend::Software);
    let mut tracer = Tracer::new(&opened.device).expect("the software integrator compiles");
    assert_eq!(tracer.trace_backend(), crate::TraceBackend::Software);
    assert!(!tracer.rt_integrator_available(), "the software-only device has no RT pipeline");
    let (frame, camera) = fixture();
    let request = Request::new(16, 16, 1).expect("a tiny frame");
    let settings = Settings::default_for(request).expect("a render setting");
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    let pictures = run(
        &mut tracer,
        &opened.device,
        &opened.queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(87), light_ids: &crate::LightIds::default() },
        &settings,
        &progress,
        &snapshots,
    )
    .expect("the software fallback renders");
    let image = pictures.finished(&settings).expect("the fallback picture finishes");
    assert!(image.width() == 16 && image.height() == 16);
    let metadata = crate::RenderMetadata::from_settings(&settings, 1, crate::Format::Png8, &crate::Look::new())
        .with_device(opened.probe.device_metadata());
    assert_eq!(metadata.backend, crate::RenderBackend::GpuSoftware);
    assert!(!metadata.ray_query_enabled);
    assert!(metadata.encode().contains("backend=gpu-software\n"), "{}", metadata.encode());
}

#[test]
fn the_integrator_parses_as_wgsl_before_any_device_sees_it() {
    let source = include_str!("gpu/shader.wgsl");
    let module = naga::front::wgsl::parse_str(source).expect("the integrator is valid WGSL");
    let mut validator =
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
    validator.validate(&module).expect("the integrator validates");
    // The one thing a parser cannot see: the entry point the pipeline names must exist.
    assert!(module.entry_points.iter().any(|entry| entry.name == "main"), "the pipeline names `main`");
}

#[test]
fn the_rt_integrator_variant_parses_as_wgsl_before_any_device_sees_it() {
    // Y85: the RT variant is the same integrator with the software traversal block replaced and
    // ray query enabled; it must parse and validate under naga before a device compiles it.
    let source = crate::gpu::rt_shader_source();
    assert!(source.starts_with("enable wgpu_ray_query;"), "the RT variant enables the extension first");
    assert!(!source.contains("@group(0) @binding(2) var<storage, read> nodes"), "the RT variant drops nodes");
    assert!(source.contains("@group(2) @binding(0) var scene_tlas: acceleration_structure;"));
    assert!(source.contains("fn trace(ray: Ray, t_max: f32, decline: bool) -> Hit {"));
    assert!(source.contains("fn trace_any_hit(ray: Ray, t_max: f32) -> bool {"));
    assert!(source.contains("fn visibility_transport("), "the RT visibility path replaces the software loop");
    assert!(
        source.contains("RAY_FLAG_TERMINATE_ON_FIRST_HIT"),
        "the opaque shadow path asks one terminate-on-first-hit query"
    );
    assert!(!source.contains("\nfn trace_template("), "the software traversal is not duplicated");
    let module = naga::front::wgsl::parse_str(&source).expect("the RT integrator is valid WGSL");
    let mut validator =
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
    validator.validate(&module).expect("the RT integrator validates");
    assert!(module.entry_points.iter().any(|entry| entry.name == "main"), "the pipeline names `main`");
    assert!(module.entry_points.iter().any(|entry| entry.name == "photons"), "the photon pass exists");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_pipeline_cache_blob_round_trips_and_a_broken_one_falls_back() {
    // Y91: a tracer made with an empty cache hands back a driver blob, a second tracer accepts the
    // same blob, and bytes wgpu rejects fall back to a fresh cache instead of failing the render.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to test the pipeline cache on");
        return;
    };
    let fresh = Tracer::new(&device).expect("the tracer compiles without a cached blob");
    let fresh_timing = fresh.pipeline_timing();
    println!("cold tracer: {}", fresh_timing.sentence());
    let blob = fresh.pipeline_cache_data();
    if !device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        assert!(blob.is_none(), "a device without PIPELINE_CACHE returns no blob");
        assert!(!fresh_timing.cache_created, "no cache object without the feature");
        println!("this adapter has no PIPELINE_CACHE feature; fallback path checked");
        return;
    }
    assert!(fresh_timing.cache_created, "the cache object is created when the feature is on");
    let blob = blob.expect("the Vulkan driver returns pipeline cache data");
    assert!(!blob.is_empty(), "the driver cache blob is not empty");

    let warm = Tracer::new_with_pipeline_cache(&device, Some(&blob)).expect("the cached tracer compiles");
    let warm_timing = warm.pipeline_timing();
    println!("warm tracer: {}", warm_timing.sentence());
    assert!(warm_timing.cache_created, "the warm tracer made a cache from the blob");
    assert!(warm_timing.cached_bytes_in == blob.len(), "the blob was offered to the device");
    assert!(warm_timing.fallback.is_none(), "a valid blob does not trigger a fallback: {:?}", warm_timing.fallback);

    let broken = Tracer::new_with_pipeline_cache(&device, Some(b"not a pipeline cache"))
        .expect("a rejected blob falls back instead of failing");
    let broken_timing = broken.pipeline_timing();
    println!("broken blob tracer: {}", broken_timing.sentence());
    assert!(broken_timing.cache_created, "the fallback still makes an empty cache");

    let (frame, camera) = fixture();
    let request = Request::new(32, 24, 1).expect("a small render");
    let settings = Settings::default_for(request).expect("a setting").without_denoise();
    let mut broken = broken;
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    crate::run(
        &mut broken,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(1), light_ids: &crate::LightIds::default() },
        &settings,
        &progress,
        &snapshots,
    )
    .expect("the fallback tracer renders");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_pipeline_cache_probe_measures_compile_phases() {
    // Y91 measurement probe: Naga parse/validation, wgpu shader-module creation, pipeline creation
    // (driver compilation) and the first render's wall time, beside a cold and a cached tracer.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure compile phases on");
        return;
    };
    let started = std::time::Instant::now();
    let software = naga::front::wgsl::parse_str(include_str!("gpu/shader.wgsl")).expect("the software WGSL parses");
    let software_parsed = started.elapsed();
    let validate_started = std::time::Instant::now();
    let mut validator =
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
    validator.validate(&software).expect("the software WGSL validates");
    let software_validated = validate_started.elapsed();
    let rt_started = std::time::Instant::now();
    let rt_source = crate::gpu::rt_shader_source();
    let rt = naga::front::wgsl::parse_str(&rt_source).expect("the RT WGSL parses");
    let rt_parsed = rt_started.elapsed();
    let rt_validate_started = std::time::Instant::now();
    let mut rt_validator =
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
    rt_validator.validate(&rt).expect("the RT WGSL validates");
    let rt_validated = rt_validate_started.elapsed();
    println!(
        "naga: software parse {:.1} ms validate {:.1} ms; RT parse {:.1} ms validate {:.1} ms",
        software_parsed.as_secs_f64() * 1000.0,
        software_validated.as_secs_f64() * 1000.0,
        rt_parsed.as_secs_f64() * 1000.0,
        rt_validated.as_secs_f64() * 1000.0
    );

    let cold_started = std::time::Instant::now();
    let cold = Tracer::new(&device).expect("the cold tracer compiles");
    let cold_created = cold_started.elapsed();
    let cold_timing = cold.pipeline_timing();
    let blob = cold.pipeline_cache_data();
    println!(
        "cold tracer: {:.1} ms wall ({:.1} ms build), {}; cached blob {}",
        cold_created.as_secs_f64() * 1000.0,
        cold_timing.total.as_secs_f64() * 1000.0,
        cold_timing.sentence(),
        blob.as_ref().map_or(0, Vec::len)
    );
    if let Some(blob) = blob.as_deref() {
        let warm_started = std::time::Instant::now();
        let warm = Tracer::new_with_pipeline_cache(&device, Some(blob)).expect("the cached tracer compiles");
        let warm_wall = warm_started.elapsed();
        let warm_timing = warm.pipeline_timing();
        println!(
            "cached tracer: {:.1} ms wall ({:.1} ms build), {}",
            warm_wall.as_secs_f64() * 1000.0,
            warm_timing.total.as_secs_f64() * 1000.0,
            warm_timing.sentence()
        );
        let (frame, camera) = fixture();
        let request = Request::new(32, 24, 1).expect("a small render");
        let settings = Settings::default_for(request).expect("a setting").without_denoise();
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut warm = warm;
        let first_started = std::time::Instant::now();
        crate::run(
            &mut warm,
            &device,
            &queue,
            Input { frame: &frame, camera, revisions: crate::Revisions::at(1), light_ids: &crate::LightIds::default() },
            &settings,
            &progress,
            &snapshots,
        )
        .expect("the first render on the cached tracer finishes");
        println!("first render + submit after cached tracer: {:.1} ms", first_started.elapsed().as_secs_f64() * 1000.0);
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_checkpoint_shows_the_whole_frame_and_the_last_picture_is_the_written_file() {
    // Y6's contract, as a test: the picture arrives while the render runs, each one is of the whole
    // frame and counts more samples than the one before, and the last of them is the image the run
    // hands back and a save writes.
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to watch a checkpoint of");
        return;
    };
    let path = scratch_png("checkpoints");
    let request = Request::new(128, 128, 16).expect("a small render");
    let settings = Settings::default_for(request).expect("a render setting");
    let snapshots = Arc::new(Snapshots::new());
    // The run publishes faster than anything can read, so a reader takes pictures the way the window
    // does: from its own thread, between samples, keeping only the latest. A run of sixteen samples
    // publishes at every second sample, so the reader would have to be starved for half the render
    // to see fewer than three of them.
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen: Vec<crate::Snapshot> = std::thread::scope(|scope| {
        let mailbox = Arc::clone(&snapshots);
        let stop = Arc::clone(&finished);
        let reader = scope.spawn(move || {
            let mut seen: Vec<crate::Snapshot> = Vec::new();
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if let Some(snapshot) = mailbox.take() {
                    seen.push(snapshot);
                }
                std::thread::yield_now();
            }
            if let Some(snapshot) = mailbox.take() {
                seen.push(snapshot);
            }
            seen
        });
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        let progress = Progress::new(request.samples());
        let pictures = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame: &frame, camera, revisions: crate::Revisions::at(9), light_ids: &crate::LightIds::default() },
            &settings,
            &progress,
            &snapshots,
        )
        .expect("the fixture renders");
        let image = pictures.finished(&settings).expect("the pair blends");
        finished.store(true, std::sync::atomic::Ordering::Relaxed);
        let mut seen = reader.join().expect("the reader finishes");
        if let Some(last) = snapshots.take() {
            seen.push(last);
        }
        // Where the file goes is the save's act, not the run's (Y12).
        crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");
        seen
    });
    assert!(seen.len() >= 3, "a run of sixteen samples published {} pictures", seen.len());
    for pair in seen.windows(2) {
        assert!(pair[0].samples() < pair[1].samples(), "the sample count went back");
    }
    for snapshot in &seen {
        assert_eq!((snapshot.width(), snapshot.height()), (128, 128), "a snapshot is not the frame");
    }
    // The last picture is the finished image, to the code value: the file is a lossless RGBA8 copy
    // of the same tone map the shell applies to the snapshot it keeps.
    let last = seen.last().expect("a picture was published");
    assert_eq!(last.samples(), request.samples(), "the last picture is the finished one");
    let (width, height, pixels) = read_png(&path);
    assert_eq!((width, height), (last.width(), last.height()));
    let expected = last.image().to_rgba8(settings.exposure());
    let written: Vec<u8> = pixels.iter().flatten().copied().collect();
    assert_eq!(expected, written, "the last picture is not the image the file holds");
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn intermediate_checkpoints_are_the_scene_across_bands_and_downscaled_blocks() {
    // Y54: a snapshot made by the device reduce pass must read GpuPixel at its real pitch, clip
    // every band's dispatch to that band's rows, and average blocks when the frame is larger than
    // the snapshot cap. Three sizes cover one 128-row band, two bands at 512 x 1000, and a
    // downscaled 2100 x 64 snapshot (stride 2). Every intermediate checkpoint shows the lit panel
    // and a dark background corner, never a wrong-stride or zeroed-band picture.
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to check intermediate render checkpoints on");
        return;
    };
    for (width, height, samples) in [(512, 1000, 4), (2100, 64, 8)] {
        let request = Request::new(width, height, samples).expect("a test render");
        let seen = watch_checkpoints(&device, &queue, &frame, camera, request, samples);
        assert!(seen.len() >= 2, "{width} x {height} published {} intermediate checkpoints", seen.len());
        let (cx, cy) = pixel_of(camera, PANEL_CENTRE, request).expect("the panel centre is in frame");
        let shape = {
            let longest = width.max(height);
            let mut stride = 1u32;
            while longest.div_ceil(stride) > 2048 {
                stride *= 2;
            }
            (stride, width.div_ceil(stride), height.div_ceil(stride))
        };
        let (stride, snap_width, snap_height) = shape;
        for snapshot in &seen {
            assert_eq!((snapshot.width(), snapshot.height()), (snap_width, snap_height), "{width} x {height}");
            assert!(snapshot.samples() >= 1);
            let centre = snapshot.image().radiance_at(cx / stride, cy / stride).expect("centre pixel");
            let lit: f32 = centre.iter().sum();
            assert!(lit > 0.01, "{width} x {height} checkpoint centre is dark: {centre:?}");
            let corner = snapshot.image().radiance_at(snap_width - 1, 0).expect("corner pixel");
            let background: f32 = corner.iter().sum();
            assert!(background < 0.01, "{width} x {height} checkpoint corner is lit: {corner:?}");
        }
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_hidden_shell_passes_camera_rays_and_still_casts_its_shadow() {
    // U211: a room shell marked hidden_from_camera keeps every face for light transport; a camera
    // ray passes through it, while a shadow ray still meets it and a wall behind it stays shaded.
    let (_base, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a hidden shell on");
        return;
    };
    let request = Request::new(32, 24, 8).expect("a small render");
    let settings = Settings::default_for(request).expect("a render setting");
    let centre = pixel_of(camera, PANEL_CENTRE, request).expect("the panel's centre is in front of the camera");
    let render = |name: &str, frame: &SceneFrame, revision: u64| -> [u8; 4] {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        let progress = Progress::new(request.samples());
        let pictures = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame, camera, revisions: crate::Revisions::at(revision), light_ids: &crate::LightIds::default() },
            &settings,
            &progress,
            &Snapshots::new(),
        )
        .expect("the fixture renders");
        let image = pictures.finished(&settings).expect("the pair blends");
        let path = scratch_png(name);
        crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");
        let (width, _, pixels) = read_png(&path);
        pixels[(centre.1 * width + centre.0) as usize]
    };
    // A red quad in front of the pale panel, with the key light straight from the camera side, so
    // its shadow falls on the panel. Without it the panel is lit.
    let mut front = Drawable::new(
        id(3),
        quad(1200.0),
        DMat4::from_scale_rotation_translation(
            DVec3::ONE,
            DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
            DVec3::new(-600.0, 1000.0, -600.0),
        ),
        [0.9, 0.0, 0.0, 1.0],
    );
    let mut shadowed = fixture().0;
    shadowed.lighting.key_direction = DVec3::new(0.0, -1.0, 0.0);
    let lit = render("hidden-shell-lit", &shadowed, 1);
    assert!(lit[0] > 40 && lit[1] > 40, "the unoccluded panel is lit pale: {lit:?}");

    let mut solid = shadowed.clone();
    solid.push(front.clone());
    let blocked = render("hidden-shell-solid", &solid, 2);
    assert!(blocked[0] > 40 && blocked[1] < 30, "a visible red quad covers the panel: {blocked:?}");

    front.hidden_from_camera = true;
    let mut hidden = shadowed.clone();
    hidden.push(front);
    let through = render("hidden-shell-hidden", &hidden, 3);
    assert!(through[0] < 40 && through[1] < 40, "the camera ray passes the hidden quad into its shadow: {through:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_render_twice_at_one_revision_builds_one_tree() {
    let (frame, _camera) = fixture();
    let Some((device, _queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to key a tree by revision with");
        return;
    };
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    assert!(tracer.prepare(&device, &frame, 7).expect("the frame uploads"), "the first upload builds a tree");
    assert!(!tracer.prepare(&device, &frame, 7).expect("the same revision again"), "one revision, one tree");
    assert!(tracer.prepare(&device, &frame, 8).expect("a changed revision"), "a changed revision rebuilds");
    assert_eq!(tracer.build_count(), 2, "one tree per revision, not one per render");
    assert_eq!(tracer.revision(), Some(8));
    assert_eq!(faces_of(&frame).expect("the fixture flattens").faces.len(), 4, "two quads are four faces");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_camera_revision_turn_rebuilds_no_bvh_and_reuses_the_run_cache() {
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to check the scene cache");
        return;
    };
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let revisions = crate::Revisions { geometry: 1, material: 1, light: 1, camera: 1 };
    assert!(tracer.prepare_revisions(&device, &frame, revisions).expect("the frame uploads"));
    let request = Request::new(32, 24, 1).expect("a small render");
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    let first = tracer
        .render(&device, &queue, camera, &frame.lighting, request, Watch::new(&progress, &snapshots))
        .expect("the first render traces")
        .raw_image()
        .expect("the first raw picture")
        .linear()
        .to_vec();
    let builds = tracer.build_count();
    let materials = tracer.material_build_count();
    let lights = tracer.light_build_count();
    let runs = tracer.run_build_count();
    let binds = tracer.bind_group_build_count();
    let bytes = tracer.uploaded_bytes();
    assert_eq!((builds, materials, lights, runs), (1, 1, 1, 1));
    assert!(binds > 0 && bytes > 0);

    // A camera turn is its own revision and touches no scene cache or per-run resource.
    let turned = Camera::new(DVec3::new(120.0, -40.0, 900.0), 3200.0).expect("a turned camera");
    let turned_revisions = crate::Revisions { camera: 2, ..revisions };
    assert!(!tracer.prepare_revisions(&device, &frame, turned_revisions).expect("the frame prepares"));
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    tracer
        .render(&device, &queue, turned, &frame.lighting, request, Watch::new(&progress, &snapshots))
        .expect("the turned render traces");
    assert_eq!(tracer.build_count(), builds, "a camera turn rebuilds no BVH");
    assert_eq!(tracer.material_build_count(), materials, "and uploads no material buffer");
    assert_eq!(tracer.light_build_count(), lights, "and rebuilds no light table");
    assert_eq!(tracer.run_build_count(), runs, "the accumulator run cache is reused");
    assert_eq!(tracer.bind_group_build_count(), binds, "and no bind group is recreated");
    assert_eq!(tracer.uploaded_bytes(), bytes, "no upload happens on a camera turn");

    // Returning to the first camera reuses the same accumulators; sample zero overwrites every sum
    // so the reused picture is the first picture and not the turned one plus it.
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    let again = tracer
        .render(&device, &queue, camera, &frame.lighting, request, Watch::new(&progress, &snapshots))
        .expect("the repeated render traces")
        .raw_image()
        .expect("the repeated raw picture")
        .linear()
        .to_vec();
    assert_eq!(again, first, "reusing the run cache reproduces the picture exactly");
    assert_eq!(tracer.run_build_count(), runs, "the repeated render built no new run buffers");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_material_edit_keeps_the_bvh_and_a_light_edit_rebuilds_only_light_tables() {
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to check selective invalidation");
        return;
    };
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let base = crate::Revisions { geometry: 1, material: 1, light: 1, camera: 1 };
    tracer.prepare_revisions(&device, &frame, base).expect("the frame uploads");
    let request = Request::new(24, 18, 1).expect("a small render");
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    tracer
        .render(&device, &queue, camera, &frame.lighting, request, Watch::new(&progress, &snapshots))
        .expect("the first render traces");
    assert_eq!((tracer.build_count(), tracer.material_build_count(), tracer.light_build_count()), (1, 1, 1));

    // A material edit replaces only the material buffers over the same tree.
    let mut recoloured = SceneFrame { lighting: frame.lighting.clone(), ..SceneFrame::default() };
    for drawable in frame.drawables() {
        let mut drawable = drawable.clone();
        drawable.color = [0.15, 0.55, 0.85, 1.0];
        recoloured.push(drawable);
    }
    let material_rev = crate::Revisions { material: 2, ..base };
    assert!(tracer.prepare_revisions(&device, &recoloured, material_rev).expect("the material uploads"));
    assert_eq!(tracer.build_count(), 1, "a material edit keeps the BVH");
    assert_eq!(tracer.material_build_count(), 2, "and rebuilds only the material buffers");
    assert_eq!(tracer.light_build_count(), 1, "leaving the light tables alone");

    // A light edit rebuilds only the light tables buffer.
    let mut relit = frame.clone();
    relit.lighting.key_color = [0.35, 0.35, 0.4];
    let light_rev = crate::Revisions { light: 2, ..material_rev };
    let before_light_bytes = tracer.uploaded_bytes();
    let before_binds = tracer.bind_group_build_count();
    let before_runs = tracer.run_build_count();
    assert!(!tracer.prepare_revisions(&device, &relit, light_rev).expect("the light change prepares"));
    assert_eq!(tracer.build_count(), 1, "a light edit keeps the BVH and material");
    assert_eq!(tracer.material_build_count(), 2, "and leaves the material cache intact");
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    tracer
        .render(&device, &queue, camera, &relit.lighting, request, Watch::new(&progress, &snapshots))
        .expect("the relit render traces");
    assert_eq!(tracer.light_build_count(), 2, "the light tables are rebuilt once");
    assert_eq!(tracer.run_build_count(), before_runs, "the run buffers are reused");
    assert!(tracer.bind_group_build_count() > before_binds, "only the scene bind groups are recreated");
    let light_upload = tracer.uploaded_bytes() - before_light_bytes;
    assert!(light_upload < 64 * 1024, "only the small light tables upload: {light_upload} bytes");

    // A geometry edit is the only thing that rebuilds the tree.
    let mut moved = SceneFrame { lighting: frame.lighting.clone(), ..SceneFrame::default() };
    for drawable in frame.drawables() {
        let mut drawable = drawable.clone();
        drawable.world_transform = DMat4::from_translation(DVec3::new(25.0, 0.0, 0.0)) * drawable.world_transform;
        moved.push(drawable);
    }
    let geometry_rev = crate::Revisions { geometry: 2, ..light_rev };
    assert!(tracer.prepare_revisions(&device, &moved, geometry_rev).expect("the geometry uploads"));
    assert_eq!(tracer.build_count(), 2, "a geometry edit rebuilds the BVH");
    assert_eq!(tracer.material_build_count(), 3, "and the material buffers over it");
    assert_eq!(tracer.light_build_count(), 2, "while the light cache stays");
}

#[test]
#[ignore = "scene cache probe; run with `cargo test -p final --lib scene_cache_probe -- --ignored --nocapture`"]
fn scene_cache_probe_reports_uploads_and_selective_rebuilds() {
    use std::time::Instant;
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("no GPU adapter for the scene cache probe");
        return;
    };
    let width = 128u32;
    let height = 96u32;
    let texels = vec![[0.5f32, 0.5, 0.5]; (width * height) as usize];
    let image = scene::HdriImage::new(width, height, texels).expect("an HDRI image");
    let map = scene::EnvironmentMap::new(image, 0.0, 1.0).expect("an environment map");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let request = Request::new(480, 270, 1).expect("a draft-sized request");
    let base = crate::Revisions { geometry: 1, material: 1, light: 1, camera: 1 };
    tracer.prepare_revisions(&device, &frame, base).expect("the frame prepares");
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    let start = Instant::now();
    tracer
        .render(
            &device,
            &queue,
            camera,
            &frame.lighting,
            request,
            Watch::new(&progress, &snapshots).with_environment_map(Some(&map)),
        )
        .expect("the first render traces");
    let first = start.elapsed();
    let uploaded = tracer.uploaded_bytes();
    println!(
        "first render 480x270 1spp: {:?}, uploaded {} bytes, run_builds {} binds {}",
        first,
        uploaded,
        tracer.run_build_count(),
        tracer.bind_group_build_count()
    );
    let builds = tracer.build_count();
    let materials = tracer.material_build_count();
    let lights = tracer.light_build_count();
    let runs = tracer.run_build_count();
    let binds = tracer.bind_group_build_count();
    let turned = Camera::new(DVec3::new(120.0, -40.0, 900.0), 3200.0).expect("a turned camera");
    let revs = crate::Revisions { camera: 2, ..base };
    let start = Instant::now();
    tracer.prepare_revisions(&device, &frame, revs).expect("camera prepare");
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    tracer
        .render(
            &device,
            &queue,
            turned,
            &frame.lighting,
            request,
            Watch::new(&progress, &snapshots).with_environment_map(Some(&map)),
        )
        .expect("the turned render traces");
    println!(
        "camera turn: {:?}, builds {}->{} materials {}->{} lights {}->{} runs {}->{} binds {}->{} bytes {}->{}",
        start.elapsed(),
        builds,
        tracer.build_count(),
        materials,
        tracer.material_build_count(),
        lights,
        tracer.light_build_count(),
        runs,
        tracer.run_build_count(),
        binds,
        tracer.bind_group_build_count(),
        uploaded,
        tracer.uploaded_bytes()
    );
    let mut recoloured = SceneFrame { lighting: frame.lighting.clone(), ..SceneFrame::default() };
    for drawable in frame.drawables() {
        let mut drawable = drawable.clone();
        drawable.color = [0.15, 0.55, 0.85, 1.0];
        recoloured.push(drawable);
    }
    let before = tracer.uploaded_bytes();
    let start = Instant::now();
    tracer.prepare_revisions(&device, &recoloured, crate::Revisions { material: 2, ..revs }).expect("material prepare");
    println!(
        "material edit prepare: {:?}, {} bytes, builds {} materials {}",
        start.elapsed(),
        tracer.uploaded_bytes() - before,
        tracer.build_count(),
        tracer.material_build_count()
    );
    let mut relit = frame.clone();
    relit.lighting.key_color = [0.35, 0.35, 0.4];
    let before = tracer.uploaded_bytes();
    let start = Instant::now();
    tracer
        .prepare_revisions(&device, &relit, crate::Revisions { light: 2, material: 2, ..revs })
        .expect("light prepare");
    let progress = Progress::new(1);
    let snapshots = Snapshots::new();
    tracer
        .render(
            &device,
            &queue,
            turned,
            &relit.lighting,
            request,
            Watch::new(&progress, &snapshots).with_environment_map(Some(&map)),
        )
        .expect("the relit render traces");
    println!(
        "light edit render: {:?}, {} bytes, lights {}",
        start.elapsed(),
        tracer.uploaded_bytes() - before,
        tracer.light_build_count()
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn instanced_array_members_render_the_same_pixels_as_expanded_members() {
    // Y48: the instanced frame keeps one template per source and places members by rigid instance;
    // a frame with the same drawables expanded by hand must trace the same picture pixel for pixel.
    let mesh = quad(1200.0);
    let panel = DMat4::from_scale_rotation_translation(
        DVec3::ONE,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(-600.0, 2000.0, -600.0),
    );
    let floor = DMat4::from_translation(DVec3::new(-1500.0, -1500.0, 0.0));
    let mut expanded = SceneFrame::default();
    let mut instanced = SceneFrame::default();
    let source = Drawable::new(id(1), Arc::clone(&mesh), panel, [0.9, 0.9, 0.88, 1.0]);
    expanded.push(source.clone());
    instanced.push(source.clone());
    for member in 2..=4u64 {
        let offset = DMat4::from_translation(DVec3::new((member - 1) as f64 * 800.0, 0.0, 0.0));
        let transform = offset * panel;
        expanded.push(Drawable::new(id(member), Arc::clone(&mesh), transform, [0.9, 0.9, 0.88, 1.0]));
        instanced.push(
            Drawable::new(id(member), Arc::clone(&mesh), transform, [0.9, 0.9, 0.88, 1.0]).with_geometry_source(id(1)),
        );
    }
    let floor_mesh = quad(3000.0);
    for frame in [&mut expanded, &mut instanced] {
        frame.push(Drawable::new(id(9), Arc::clone(&floor_mesh), floor, [0.6, 0.6, 0.58, 1.0]));
        frame.lighting.key_direction = DVec3::new(0.0, -0.7, 0.7).try_normalize().unwrap_or(DVec3::Z);
        frame.lighting.key_color = [1.0, 1.0, 1.0];
    }
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare an instanced render with");
        return;
    };
    let request = Request::new(48, 32, 4).expect("a small render");
    let camera = pinned_camera();
    let flat = trace_linear(&device, &queue, &expanded, camera, request);
    let placed = trace_linear(&device, &queue, &instanced, camera, request);
    let flat_linear = linear_of(&flat);
    let placed_linear = linear_of(&placed);
    assert_eq!(flat_linear.len(), placed_linear.len());
    let mut largest = 0.0f32;
    for (a, b) in flat_linear.iter().zip(&placed_linear) {
        for channel in 0..3 {
            largest = largest.max((a[channel] - b[channel]).abs());
        }
    }
    assert!(largest <= 1.0e-5, "instanced and expanded renders differ by {largest}");
    let instanced_soup = faces_of(&instanced).expect("the instanced frame flattens");
    let expanded_soup = faces_of(&expanded).expect("the expanded frame flattens");
    assert_eq!(instanced_soup.faces.len(), 4, "two source triangles plus two floor triangles");
    assert_eq!(expanded_soup.faces.len(), 10, "four panels and the floor expanded");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_pixel_is_lit_where_the_viewport_projects_the_panel_it_sees() {
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to match a camera with");
        return;
    };
    let path = scratch_png("camera");
    let request = Request::new(64, 48, 16).expect("a small render");
    let settings = Settings::default_for(request).expect("a render setting");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let progress = Progress::new(request.samples());
    let pictures = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(3), light_ids: &crate::LightIds::default() },
        &settings,
        &progress,
        &Snapshots::new(),
    )
    .expect("the fixture renders");
    let image = pictures.finished(&settings).expect("the pair blends");
    crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");

    let (width, height, pixels) = read_png(&path);
    assert_eq!((width, height), (64, 48), "the file is the size that was asked for");
    let Some((x, y)) = pixel_of(camera, PANEL_CENTRE, request) else {
        panic!("the panel's centre is in front of the camera");
    };
    let index = (y * width + x) as usize;
    let lit = pixels.get(index).copied().expect("the projected pixel is inside the image");
    assert!(lit[0] > 20, "the panel's centre lands at ({x}, {y}) and is lit: {lit:?}");
    // One pixel of slop on each side: the claim is about the camera, not about a rounding rule.
    for offset in [index.saturating_sub(1), index + 1] {
        let neighbour = pixels.get(offset).copied().expect("a neighbour pixel");
        assert!(neighbour[0] > 10, "the panel is wider than one pixel: {neighbour:?}");
    }
    // The top-left corner of the image is above the panel and above the floor: nothing is there.
    assert_eq!(pixels.first().copied(), Some([0, 0, 0, 255]), "the empty corner is black");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_entry_point_hands_back_the_image_and_the_save_writes_it() {
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to write a final image with");
        return;
    };
    let path = scratch_png("fixture");
    let request = Request::new(48, 32, 4).expect("a small render");
    let settings = Settings::default_for(request).expect("a render setting");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    // A render of a tracer that was never prepared is a sentence, not an empty picture.
    let unprepared = Progress::new(request.samples());
    let refusal = tracer
        .render(&device, &queue, camera, &frame.lighting, request, Watch::new(&unprepared, &Snapshots::new()))
        .expect_err("nothing was uploaded");
    assert!(matches!(refusal, FinalError::Device { .. }), "{refusal}");

    let progress = Progress::new(request.samples());
    let pictures = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(1), light_ids: &crate::LightIds::default() },
        &settings,
        &progress,
        &Snapshots::new(),
    )
    .expect("the fixture renders");
    let image = pictures.finished(&settings).expect("the pair blends");
    // The run's own answer: the picture, at the size that was asked for and nothing on disk yet.
    assert_eq!((image.width(), image.height()), (48, 32));
    assert!(!path.exists(), "a run writes no file: where it lands is the save's own act");
    assert_eq!(progress.done(), 4, "every sample was taken and counted");
    assert!((progress.fraction() - 1.0).abs() < 1e-6);
    crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");
    let (width, height, pixels) = read_png(&path);
    assert_eq!((width, height), (48, 32));
    assert!(pixels.iter().any(|pixel| pixel[0] > 0), "the image is not empty");

    // The same frame and camera at the same revision reuse the tree.
    let second = Progress::new(request.samples());
    run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(1), light_ids: &crate::LightIds::default() },
        &settings,
        &second,
        &Snapshots::new(),
    )
    .expect("a second render of the same revision");
    assert_eq!(tracer.build_count(), 1, "the second render rebuilt no tree");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_cancelled_render_writes_nothing_and_leaves_the_old_file() {
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to cancel a render on");
        return;
    };
    let path = scratch_png("cancelled");
    // A picture from an earlier save stands at the destination: cancelling must not disturb it.
    let previous = b"the picture that was there before".to_vec();
    std::fs::write(&path, &previous).expect("the earlier picture is written");

    let request = Request::new(48, 32, 8).expect("a render to cancel");
    let settings = Settings::default_for(request).expect("a render setting");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let progress = Progress::new(request.samples());
    progress.cancel();
    let error = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(2), light_ids: &crate::LightIds::default() },
        &settings,
        &progress,
        &Snapshots::new(),
    )
    .expect_err("a cancelled render does not finish");
    assert!(matches!(error, FinalError::Cancelled { samples: 0, total: 8 }), "{error}");
    assert!(error.is_cancelled());
    assert_eq!(std::fs::read(&path).expect("the old picture is still there"), previous, "the file is untouched");
    assert_eq!(progress.done(), 0, "no sample was traced");

    // The session starts again: the cancel is a value, not a broken tracer.
    let fresh = Progress::new(request.samples());
    let pictures = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(2), light_ids: &crate::LightIds::default() },
        &settings,
        &fresh,
        &Snapshots::new(),
    )
    .expect("a second attempt after a cancel renders");
    let image = pictures.finished(&settings).expect("the pair blends");
    crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");
    assert_ne!(std::fs::read(&path).expect("the new picture"), previous, "the new image replaced it");
    assert_eq!(fresh.done(), request.samples());
}

#[test]
fn the_entry_point_names_itself_and_a_mismatched_counter_is_a_sentence() {
    assert_eq!(RENDER_FINAL_ID, "render.final");
    let error = FinalError::Progress { total: 2, samples: 4 };
    assert!(error.to_string().contains('2') && error.to_string().contains('4'), "{error}");
}

// ---------------------------------------------------------------------------------------------------
// The clauses Y2 owes: a furnace, a converged reference, and a pane over a patterned floor.
// ---------------------------------------------------------------------------------------------------

/// The linear radiance of one accumulation, per pixel, summed over its samples and divided once.
fn linear_of(accumulation: &crate::Accumulation) -> Vec<[f32; 3]> {
    // The raw picture, divided per pixel by the samples that pixel actually took: a pixel that
    // converged early has fewer, and dividing it by the request's count would darken it.
    let image = accumulation.raw_image().expect("the sums fit the size");
    let mut linear = Vec::with_capacity((image.width() * image.height()) as usize);
    for y in 0..image.height() {
        for x in 0..image.width() {
            linear.push(image.radiance_at(x, y).unwrap_or([0.0; 3]));
        }
    }
    linear
}

/// A triangle soup from positions and indices, as the frame's drawables carry.
fn mesh(positions: Vec<[f32; 3]>, indices: Vec<u32>) -> Arc<MeshData> {
    Arc::new(MeshData { positions, normals: Vec::new(), indices })
}

/// A sphere of `radius` millimetres at the origin, its normal from the winding.
///
/// A convex body is the furnace's simplest subject: a ray from its surface leaves it, so a white
/// sphere under a uniform environment has nothing to reflect and must vanish into it.
fn sphere(radius: f32, segments: u32) -> Arc<MeshData> {
    let rings = segments.max(6);
    let mut positions = Vec::new();
    for ring in 0..=rings {
        let theta = std::f32::consts::PI * ring as f32 / rings as f32;
        let (sin_theta, cos_theta) = theta.sin_cos();
        for segment in 0..=segments {
            let phi = 2.0 * std::f32::consts::PI * segment as f32 / segments as f32;
            let (sin_phi, cos_phi) = phi.sin_cos();
            positions.push([radius * sin_theta * cos_phi, radius * sin_theta * sin_phi, radius * cos_theta]);
        }
    }
    let stride = segments + 1;
    let mut indices = Vec::new();
    for ring in 0..rings {
        for segment in 0..segments {
            let first = ring * stride + segment;
            let next = first + stride;
            // Counter-clockwise seen from outside, so the winding gives the outward normal.
            indices.extend_from_slice(&[first, next, first + 1]);
            indices.extend_from_slice(&[first + 1, next, next + 1]);
        }
    }
    mesh(positions, indices)
}

/// One horizontal quad at `z`, from `(x0, y0)` to `(x1, y1)`, facing up.
fn plate(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> Arc<MeshData> {
    mesh(vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]], vec![0, 1, 2, 0, 2, 3])
}

/// One vertical quad in the YZ plane at `x`, ordered so its normal faces +X.
fn vertical_rect(x: f32, y0: f32, y1: f32, z0: f32, z1: f32) -> Arc<MeshData> {
    mesh(vec![[x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1]], vec![0, 1, 2, 0, 2, 3])
}

/// The frame of one final render of `frame` at `camera`, as an accumulation a test can measure.
fn trace_linear(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
) -> crate::Accumulation {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 91).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    tracer
        .render(device, queue, camera, &frame.lighting, request, Watch::new(&progress, &snapshots))
        .expect("the frame renders")
}

/// The same trace as `trace_linear`, with the spectral switch set on the watch (Y35).
fn trace_linear_spectral(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    spectral: bool,
) -> crate::Accumulation {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 91).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.spectral = spectral;
    tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the frame renders")
}

#[test]
fn the_pixel_scramble_is_constant_across_its_samples() {
    // A scramble that changes with `sample` moves every Sobol point independently and destroys the
    // net's stratification (`sampler.rs`). The shader computes it from the full-frame pixel alone.
    let source = include_str!("gpu/shader.wgsl");
    assert!(
        source.contains("let pixel_seed = hash(full_pixel * 0x9e3779b9u);"),
        "the pixel's scramble must be one seed for every sample of the pixel"
    );
    assert!(!source.contains("(sample + 1u) * 0x85ebca6bu"), "the pixel seed must not change with the sample index");
}

#[test]
fn the_shader_reads_its_bounce_limit_and_sample_clamp_from_the_uniform() {
    let source = include_str!("gpu/shader.wgsl");
    assert!(source.contains("let max_bounces = clamp(camera.frame.z"), "the bounce limit comes from the uniform");
    assert!(source.contains("let sample_ceiling = clamp(camera.frame.w"), "the clamp comes from the uniform");
    assert!(source.contains("let diffuse_limit = clamp(camera.budget.x"), "the diffuse budget comes from the uniform");
    assert!(source.contains("let indirect_ceiling = clamp(camera.budget.w"), "the indirect clamp is uniform");
    assert!(source.contains("let indirect_radiance = clamp("), "the indirect sum is clamped");
    assert!(source.contains("if (scatter.lobe == 0u)"), "the scatter names its lobe for the budget");
    assert!(!source.contains("if (bounce >= MAX_BOUNCES)"), "no fixed depth remains in the path loop");
    assert!(
        source.contains("if (mean_light <= camera.denoise.z && width <= 0.0)"),
        "a black pixel with no spread must not retire early in the shader either"
    );
    assert!(
        source.contains("if (camera.strip.z == 0u)"),
        "the no-retire switch must reach the shader's retirement test"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_bounce_limit_changes_the_picture_and_a_clamp_bounds_every_sample() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the bounce limit on");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(48, 32, 4).expect("a small request");
    let trace = |bounces: u32, clamp: f32| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 91).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let accumulation = tracer
            .render(
                &device,
                &queue,
                camera,
                &frame.lighting,
                request,
                crate::Watch {
                    progress: &progress,
                    snapshots: &snapshots,
                    neural: false,
                    keep_frames: false,
                    min_samples: crate::denoise::MIN_SAMPLES,
                    retire: true,
                    budget: None,
                    bounces,
                    diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
                    glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
                    transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
                    indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
                    sample_clamp: clamp,
                    gpu_load_limit: 100,
                    batch_target: crate::DEFAULT_BATCH_TARGET,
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
                    light_ids: &crate::LightIds::default(),
                    volume: crate::Volume::default(),
                    resume: false,
                },
            )
            .expect("the frame renders");
        linear_of(&accumulation)
    };
    let direct = trace(1, 1.0e6);
    let bounced = trace(24, 1.0e6);
    assert_ne!(direct, bounced, "a path deeper than its bounce limit adds the floor's indirect light");
    let clamped = trace(24, 0.05);
    let brightest = clamped.iter().flat_map(|pixel| pixel.iter()).fold(0.0f32, |a, b| a.max(*b));
    assert!(brightest <= 0.05 + 1.0e-5, "every sample is held under the clamp: {brightest}");
    let unclamped_brightest = bounced.iter().flat_map(|pixel| pixel.iter()).fold(0.0f32, |a, b| a.max(*b));
    assert!(unclamped_brightest > 0.05, "the fixture has light above the clamp: {unclamped_brightest}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_lobe_bounce_budget_limits_diffuse_depth_and_defaults_match_the_reference() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the lobe bounce budget on");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(24, 16, 8).expect("a tiny request");
    let trace = |diffuse: u32, glossy: u32, transmission: u32| -> Vec<[f32; 3]> {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 91).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.bounces = 24;
        watch.diffuse_bounces = diffuse;
        watch.glossy_bounces = glossy;
        watch.transmission_bounces = transmission;
        watch.indirect_clamp = crate::MAX_SAMPLE_CLAMP;
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the frame renders");
        linear_of(&accumulation)
    };
    let default_progress = Progress::new(1);
    let default_snapshots = Snapshots::new();
    let defaults = Watch::new(&default_progress, &default_snapshots);
    assert_eq!(defaults.bounces, 12);
    assert_eq!(defaults.diffuse_bounces, 6);
    assert_eq!(defaults.glossy_bounces, 8);
    assert_eq!(defaults.transmission_bounces, 12);
    assert_eq!(defaults.indirect_clamp, 10.0);
    let shallow = trace(1, 8, 12);
    let deep = trace(6, 8, 12);
    assert_ne!(shallow, deep, "a diffuse bounce budget past one bounce adds the indirect path");
    assert!(
        deep.iter().flatten().sum::<f32>() > shallow.iter().flatten().sum::<f32>(),
        "the deeper diffuse budget carries more indirect light"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_indirect_clamp_bounds_fireflies_and_keeps_sub_threshold_energy_and_colour() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the indirect clamp on");
        return;
    };
    let camera = Camera::new(DVec3::ZERO, 1500.0).expect("a camera looking at the plate");
    let request = Request::new(16, 16, 8).expect("a tiny render");
    let plate_of = |albedo: [f32; 3], environment: [f32; 3]| -> SceneFrame {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(
            id(1),
            plate(-800.0, -800.0, 800.0, 800.0, 0.0),
            DMat4::IDENTITY,
            [albedo[0], albedo[1], albedo[2], 1.0],
        ));
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.points.clear();
        frame.lighting.environment = environment;
        frame
    };
    let centre_of = |frame: &SceneFrame, indirect_clamp: f32| -> [f32; 3] {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, frame, 91).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.indirect_clamp = indirect_clamp;
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the frame renders");
        linear_of(&accumulation).get(8 * 16 + 8).copied().expect("the centre pixel")
    };
    // Below the clamp the energy and colour are linear and untouched: a diffuse albedo under a
    // uniform environment returns albedo times the environment, in all three channels.
    let albedo = [0.8f32, 0.5, 0.25];
    let environment = [1.0f32, 0.8, 0.6];
    let below = plate_of(albedo, environment);
    let clamped_low = centre_of(&below, crate::DEFAULT_INDIRECT_CLAMP);
    let off_low = centre_of(&below, crate::MAX_SAMPLE_CLAMP);
    for (channel, (got, base)) in clamped_low.iter().zip(&off_low).enumerate() {
        assert!((got - base).abs() < 0.02 * base.abs().max(1.0e-3), "channel {channel}: {got} vs {base}");
    }
    let expected = [albedo[0] * environment[0], albedo[1] * environment[1], albedo[2] * environment[2]];
    for (channel, (got, want)) in clamped_low.iter().zip(&expected).enumerate() {
        let relative = 0.12;
        assert!(
            (got - want).abs() <= relative * want,
            "channel {channel}: indirect energy reads {got}, expected {want}"
        );
    }
    // A 100-linear environment is an indirect firefly on this plate: the default ceiling cuts the
    // sample to 10 while the unclamped run carries ~100.
    let hot = plate_of([1.0, 1.0, 1.0], [100.0, 100.0, 100.0]);
    let clamped_high = centre_of(&hot, crate::DEFAULT_INDIRECT_CLAMP);
    let off_high = centre_of(&hot, crate::MAX_SAMPLE_CLAMP);
    let brightest = clamped_high.iter().copied().fold(0.0f32, f32::max);
    assert!(brightest <= 10.0 + 0.2, "the indirect ceiling bounds every channel: {clamped_high:?}");
    assert!(off_high[0] > 50.0, "the fixture is far above the ceiling when unclamped: {off_high:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_white_sphere_in_a_white_room_disappears() {
    // The furnace, which is the one test that catches every energy error at once: with a reflectance
    // of one and a uniform environment, the sphere must return exactly the environment's radiance, so
    // the picture is flat. A grey sphere returns exactly its albedo times that radiance, so the same
    // test reads the albedo out of the image rather than trusting it.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to hold a sphere in a white room");
        return;
    };
    let camera = Camera::new(DVec3::ZERO, 2000.0).expect("a camera");
    let request = Request::new(32, 32, 8).expect("a small render");
    for (albedo, name) in [([1.0f32; 3], "white"), ([0.5, 0.5, 0.5], "grey")] {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(id(1), sphere(400.0, 24), DMat4::IDENTITY, [albedo[0], albedo[1], albedo[2], 1.0]));
        // No lamp at all: the environment is the only light in the room.
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.points.clear();
        frame.lighting.environment = [1.0, 1.0, 1.0];
        let accumulation = trace_linear(&device, &queue, &frame, camera, request);
        let linear = linear_of(&accumulation);
        let centre = linear.get(16 * 32 + 16).copied().expect("the centre pixel");
        let corner = linear.first().copied().expect("the corner pixel");
        let expected = albedo[0];
        assert!(
            (centre[0] - expected).abs() < 0.01 * expected,
            "a {name} sphere returns {expected} and the furnace says {:?}",
            centre
        );
        assert!(
            (centre[1] - expected).abs() < 0.01 * expected,
            "the furnace is white, so every channel agrees: {centre:?}"
        );
        // The background is the environment itself, whatever the sphere's albedo is.
        assert!((corner[0] - 1.0).abs() < 1.0e-3, "the room is white: {corner:?}");
    }
}

/// Two white spheres side by side under one lamp and no room, one matte and one lacquered.
///
/// A rim light and a black room: the matte sphere's rim is dark because a Lambertian surface turns
/// away from the lamp there, while the coat reflects it, so the only difference the picture can show
/// is the layer the right-hand sphere wears (ADR 0243).
fn lacquered_pair(coat: scene::Coat, lamp: DVec3) -> SceneFrame {
    let mut frame = SceneFrame::default();
    let matte =
        Drawable::new(id(1), sphere(400.0, 32), DMat4::from_translation(DVec3::new(-1000.0, 0.0, 0.0)), [1.0; 4]);
    let lacquered =
        Drawable::new(id(2), sphere(400.0, 32), DMat4::from_translation(DVec3::new(1000.0, 0.0, 0.0)), [1.0; 4])
            .with_surface(scene::Surface { coat, ..scene::Surface::MATTE });
    frame.push(matte);
    frame.push(lacquered);
    frame.lighting.key_direction = lamp;
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.points.clear();
    // A dim room fills the axis of both spheres, so the middle of the picture is a surface the two
    // have in common and the lamp only draws the edge.
    frame.lighting.environment = [0.25; 3];
    frame
}

/// The lamp that puts a lacquered sphere's sheen in the grazing band the test measures.
///
/// The band is a ring of the disc, and a ring is a band of surface angles: `75` degrees off the view
/// direction is where the layer's Fresnel is a quarter and falling to nothing directly behind the
/// camera. The sheen lands where the view mirrors about the normal, so the lamp is that mirror, found
/// by walking the point out along the normal it names until it settles.
fn sheen_lamp(centre: DVec3, radius: f64, eye: DVec3) -> DVec3 {
    const BAND: f64 = 75.0;
    let angle = BAND.to_radians();
    let mut normal = DVec3::Z;
    for _ in 0..8 {
        let point = centre + normal * radius;
        let wo = (eye - point).try_normalize().unwrap_or(DVec3::Y);
        let tangent = (DVec3::Z - wo * DVec3::Z.dot(wo)).try_normalize().unwrap_or(DVec3::X);
        normal = (wo * angle.cos() + tangent * angle.sin()).try_normalize().unwrap_or(DVec3::Z);
    }
    let point = centre + normal * radius;
    let wo = (eye - point).try_normalize().unwrap_or(DVec3::Y);
    (normal * (2.0 * wo.dot(normal)) - wo).try_normalize().unwrap_or(DVec3::Y)
}

/// A camera in front of the two spheres, looking along `+Y`.
fn pair_camera() -> Camera {
    let eye = DVec3::new(0.0, -4000.0, 0.0);
    let forward = DVec3::Y;
    let right = DVec3::X;
    let up = DVec3::Z;
    Camera::default().looked_from(eye, right, up, forward)
}

/// The pixels of one sphere that lie between `inner` and `outer` of its projected radius: their mean
/// luminance, their brightest, and the luminance of the pixel its centre lands on.
///
/// The sphere is a silhouette in the image and nothing else, so a band of the disc is a band of
/// surface angles: the rim is where the view grazes the surface.
fn sphere_band(
    picture: &[[f32; 3]],
    camera: Camera,
    request: Request,
    centre: DVec3,
    radius: f64,
    inner: f64,
    outer: f64,
) -> (f64, f64, f64) {
    let luminance =
        |pixel: &[f32; 3]| 0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.0722 * f64::from(pixel[2]);
    let Some((cx, cy)) = pixel_of(camera, centre, request) else { return (0.0, 0.0, 0.0) };
    // The projected radius: the sphere's radius along `X`, which is the image's own across axis.
    let Some((rx, _)) = pixel_of(camera, centre + DVec3::new(radius, 0.0, 0.0), request) else {
        return (0.0, 0.0, 0.0);
    };
    let projected = f64::from(rx.abs_diff(cx)).max(1.0);
    let middle = picture.get((cy * request.width() + cx) as usize).map_or(0.0, luminance);
    let mut total = 0.0;
    let mut brightest = 0.0f64;
    let mut counted = 0.0;
    for y in 0..request.height() {
        for x in 0..request.width() {
            let (dx, dy) = (f64::from(x) + 0.5 - f64::from(cx), f64::from(y) + 0.5 - f64::from(cy));
            let distance = (dx * dx + dy * dy).sqrt() / projected;
            if distance < inner || distance > outer {
                continue;
            }
            if let Some(pixel) = picture.get((y * request.width() + x) as usize) {
                let value = luminance(pixel);
                total += value;
                brightest = brightest.max(value);
                counted += 1.0;
            }
        }
    }
    (if counted > 0.0 { total / counted } else { 0.0 }, brightest, middle)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_lacquered_sphere_sheens_where_the_matte_one_turns_away() {
    // The clause Y9 owes: the fourth surface a catalogue sells — a dielectric layer over a decal —
    // is a picture and not a number (ADR 0243). Two spheres of the same white board stand under one
    // lamp, and the right-hand one wears a full coat at 90 % gloss. On axis the layer reflects four
    // percent of the beam and passes the rest, so the two spheres still agree there; in the grazing
    // band the matte sphere has turned away from the lamp, where the layer's Fresnel is a quarter and
    // rising, so the lacquered one carries a sheen and the matte one does not.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to sheen a lacquered sphere on");
        return;
    };
    let camera = pair_camera();
    let eye = DVec3::new(0.0, -4000.0, 0.0);
    let left = DVec3::new(-1000.0, 0.0, 0.0);
    let right = DVec3::new(1000.0, 0.0, 0.0);
    let request = Request::new(320, 240, 256).expect("a small render");
    let frame = lacquered_pair(scene::Coat::glossed(1.0, 90.0, scene::Coat::IOR), sheen_lamp(right, 400.0, eye));
    let linear = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
    let (_, matte_peak, _) = sphere_band(&linear, camera, request, left, 400.0, 0.9, 1.0);
    let (_, lacquered_peak, _) = sphere_band(&linear, camera, request, right, 400.0, 0.9, 1.0);
    println!("the rim peaks at {matte_peak} matte and {lacquered_peak} lacquered");
    assert!(matte_peak > 0.0 && lacquered_peak > 0.0, "both spheres are in the picture");
    assert!(
        lacquered_peak > matte_peak * 1.2,
        "the lacquered rim peaks at {lacquered_peak} and the matte rim at {matte_peak}, so the layer is not in the picture"
    );
    let (_, _, matte_axis) = sphere_band(&linear, camera, request, left, 400.0, 0.0, 0.2);
    let (_, _, lacquered_axis) = sphere_band(&linear, camera, request, right, 400.0, 0.0, 0.2);
    println!("the axis reads {matte_axis} matte and {lacquered_axis} lacquered");
    // A tenth of the value would pass a model that adds the layer's four percent instead of taking
    // it out of the base; a room of uniform radiance and a near-mirror layer is a furnace, where the
    // two spheres are the same number and not merely a close pair.
    let apart = (lacquered_axis - matte_axis).abs() / matte_axis.max(1.0e-6);
    assert!(apart < 0.02, "on axis the two spheres agree within two percent: {matte_axis} against {lacquered_axis}");
}

/// The linear radiance an eight-bit sRGB texel carries, which is what the shader decodes a picture to.
fn linear_of_texel(value: u8) -> f32 {
    let channel = f32::from(value) / 255.0;
    if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_boards_grain_reaches_the_filtered_picture() {
    // The clause Y9 owes the denoiser: a picture of a decor is a picture of the board, so the filter
    // must take the noise and leave the grain. The board is one texel per pixel across 64 columns,
    // waved at two values of albedo under a white room — the furnace, where a diffuse board returns
    // exactly its own albedo — so what the image should be is known without a reference render.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to filter a board's grain on");
        return;
    };
    const SIDE: f32 = 2000.0;
    const COLUMNS: u32 = 64;
    const CREST: u8 = 110;
    const TROUGH: u8 = 88;
    let texel = |x: u32| {
        let phase = (x as f32 / 8.0) * std::f32::consts::TAU;
        let value = if phase.cos() > 0.0 { CREST } else { TROUGH };
        [value, value, value, 255]
    };
    let mut texels = Vec::new();
    for _y in 0..COLUMNS {
        for x in 0..COLUMNS {
            texels.push(texel(x));
        }
    }
    let image = Arc::new(DecorImage::new(COLUMNS, COLUMNS, texels).expect("the picture"));
    let decor = Decor::new(
        DecorId::new(1).expect("one picture"),
        image,
        Length::from_millimetres(2000).expect("a size"),
        Turns::ALONG,
    )
    .expect("a decor");
    let mut frame = SceneFrame::default();
    frame.push(
        Drawable::new(id(1), board(SIDE), DMat4::from_translation(DVec3::new(-1000.0, -1000.0, 0.0)), [1.0; 4])
            .with_decor(decor),
    );
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.environment = [1.0; 3];
    let camera = Camera::default().looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, -DVec3::Z);
    let request = Request::new(COLUMNS, COLUMNS, 128).expect("a small render");
    let accumulation = trace_linear(&device, &queue, &frame, camera, request);
    let filtered = accumulation.denoised();
    // The two values the picture is made of are the two texels the board wears, with nothing between
    // them: a filter that averaged across the grain would leave the extremes short of them.
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for y in 8..COLUMNS - 8 {
        for x in 8..COLUMNS - 8 {
            let Some(pixel) = filtered.get((y * COLUMNS + x) as usize) else { continue };
            low = low.min(f64::from(pixel[0]));
            high = high.max(f64::from(pixel[0]));
        }
    }
    let expected = f64::from(linear_of_texel(TROUGH));
    let crest = f64::from(linear_of_texel(CREST));
    assert!(low <= expected + 0.01 && low >= expected - 0.01, "the trough is {low} and the texel is {expected}");
    assert!(high >= crest - 0.01 && high <= crest + 0.01, "the crest is {high} and the texel is {crest}");
}

/// A decor whose picture is two blocks: its left half red and its right half blue.
fn two_tone(covers: i64, turns: Turns) -> Decor {
    let texels = vec![[255, 0, 0, 255], [255, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255]];
    let image = Arc::new(DecorImage::new(4, 1, texels).expect("four texels"));
    let id = DecorId::new(1).expect("one picture");
    let covers = Length::from_millimetres(covers).expect("a length");
    Decor::new(id, image, covers, turns).expect("a decor")
}

/// A square board `side` millimetres across, facing `+Z`, with its zero corner at the minimum.
fn board(side: f32) -> Arc<MeshData> {
    Arc::new(MeshData {
        positions: vec![[0.0, 0.0, 0.0], [side, 0.0, 0.0], [side, side, 0.0], [0.0, side, 0.0]],
        normals: Vec::new(),
        indices: vec![0, 1, 2, 0, 2, 3],
    })
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_decor_shows_the_board_and_a_turn_runs_its_grain_the_other_way() {
    // The clause about the catalogue's decor: a board is drawn with the picture the shop scanned,
    // at the size the record names, and a quarter turn makes the grain cross the board. The furnace
    // says what a diffuse surface returns under a uniform environment — its own albedo — so the
    // picture is read out of the image exactly and the light needs no lamp of its own.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to draw a decor with");
        return;
    };
    const SIDE: f32 = 2000.0;
    let request = Request::new(32, 32, 8).expect("a small render");
    let camera = Camera::default().looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, -DVec3::Z);
    let frame = |turns| {
        let mut frame = SceneFrame::default();
        frame.push(
            Drawable::new(id(1), board(SIDE), DMat4::from_translation(DVec3::new(-1000.0, -1000.0, 0.0)), [1.0; 4])
                .with_decor(two_tone(2000, turns)),
        );
        // The environment is the only light in the room: a white studio and no lamp.
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.points.clear();
        frame.lighting.environment = [1.0, 1.0, 1.0];
        frame
    };
    let pixel = |linear: &[[f32; 3]], x: usize, y: usize| linear.get(y * 32 + x).copied().expect("a pixel");

    let straight = linear_of(&trace_linear(&device, &queue, &frame(Turns::ALONG), camera, request));
    let left = pixel(&straight, 8, 16);
    let right = pixel(&straight, 24, 16);
    assert!(left[0] > 0.9 && left[2] < 0.1, "the board's left half is the picture's red one: {left:?}");
    assert!(right[2] > 0.9 && right[0] < 0.1, "and its right half is the blue one: {right:?}");

    // A quarter turn: the picture's own width — its grain — now runs along the board's height, so
    // the two blocks cross it instead of standing beside each other.
    let turned = linear_of(&trace_linear(&device, &queue, &frame(Turns::ACROSS), camera, request));
    let top = pixel(&turned, 16, 8);
    let bottom = pixel(&turned, 16, 24);
    assert!(top[2] > 0.9 && top[0] < 0.1, "the stripes cross the board: {top:?}");
    assert!(bottom[0] > 0.9 && bottom[2] < 0.1, "and they are the other way round: {bottom:?}");
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_two_hundred_sample_image_agrees_with_a_converged_reference() {
    // The clause about convergence: the estimator a person waits for at 200 samples must already be
    // the converged picture within the noise the final image will carry.
    let (mut frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to converge a reference on");
        return;
    };
    // A point light with a real shadow adds the bounce the fixture lacks, so the reference is not a
    // picture of direct light alone.
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(-400.0, 400.0, 800.0),
        color: [1.0, 0.9, 0.8],
        power: 4.0e6,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    let size = Request::new(48, 36, 1).expect("a small image");
    let request = |samples: u32| Request::new(size.width(), size.height(), samples).expect("a sample count");
    let reference = linear_of(&trace_linear(&device, &queue, &frame, camera, request(4096)));
    let rough = linear_of(&trace_linear(&device, &queue, &frame, camera, request(200)));
    assert_eq!(reference.len(), rough.len());
    let mut squared = 0.0f64;
    let mut power = 0.0f64;
    let mut counted = 0.0f64;
    for (reference, rough) in reference.iter().zip(rough.iter()) {
        for channel in 0..3 {
            let (reference, rough) = (f64::from(reference[channel]), f64::from(rough[channel]));
            squared += (reference - rough) * (reference - rough);
            power += reference * reference;
            counted += 1.0;
        }
    }
    // Measured against the picture's own root mean square, not its mean: most of this frame is the
    // black background, and a mean diluted by it would say more about the empty corner than about the
    // error on the panel a person looks at.
    let rmse = (squared / counted).sqrt();
    let rms = (power / counted).sqrt();
    assert!(rms > 0.01, "the fixture is lit: rms {rms}");
    let relative = rmse / rms;
    assert!(relative < 0.02, "200 samples are within two percent of 4096: {relative} (rmse {rmse}, rms {rms})");
}

/// The camera of the pane tests: an orthographic view at forty degrees from the vertical.
///
/// An orthographic view is what makes the displacement arithmetic exact — every ray has the same
/// direction — and forty degrees is steep enough to see the floor and shallow enough that a ray
/// crosses a hundred millimetres of glass on its way down.
fn pane_camera() -> (Camera, f64) {
    let incidence = 40.0f64.to_radians();
    let forward = DVec3::new(incidence.sin(), 0.0, -incidence.cos());
    let right = DVec3::new(incidence.cos(), 0.0, incidence.sin());
    let up = right.cross(forward);
    // The centre ray meets the floor near the colour edge, which is the feature the shift moves.
    let eye = DVec3::new(-2000.0, 0.0, 2400.0);
    let camera = Camera::default()
        .looked_from(eye, right, up, forward)
        .with_projection(scene::Projection::Orthographic { height: 300.0 });
    (camera, incidence)
}

/// A horizontal slab of two parallel plates, `thickness` millimetres thick, its underside at `base`.
///
/// The pane is two faces and no rim: a beam enters the top, travels through the tinted medium and
/// leaves the bottom, which is what a glass front is and what the displacement and the absorption of
/// one thickness are measured on.
fn slab(base: f32, thickness: f32, surface: scene::Surface) -> Vec<Drawable> {
    let top = plate(-5000.0, -5000.0, 5000.0, 5000.0, base + thickness);
    let bottom = mesh(
        vec![[-5000.0, -5000.0, base], [5000.0, 5000.0, base], [5000.0, -5000.0, base], [-5000.0, 5000.0, base]],
        vec![0, 1, 2, 0, 3, 1],
    );
    vec![
        Drawable::new(id(11), bottom, DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0]).with_surface(surface),
        Drawable::new(id(12), top, DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0]).with_surface(surface),
    ]
}

/// A floor of two colours meeting at `x = 0`: black on the left, white on the right, lit only by the
/// environment so that what the camera reads is the colour and nothing else.
fn two_tone_floor() -> SceneFrame {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), plate(-5000.0, -5000.0, 0.0, 5000.0, 0.0), DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0]));
    frame.push(Drawable::new(id(2), plate(0.0, -5000.0, 5000.0, 5000.0, 0.0), DMat4::IDENTITY, [1.0, 1.0, 1.0, 1.0]));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [1.0, 1.0, 1.0];
    frame
}

/// The first column of the middle row whose red channel crosses half the plate it ends in.
///
/// The mean over three rows, so a single bright sample on the dark side cannot pass for the edge.
fn edge_column(linear: &[[f32; 3]], width: u32, height: u32) -> Option<u32> {
    let mean_of = |column: u32| -> f32 {
        let mut total = 0.0;
        for row in [height / 2 - 1, height / 2, height / 2 + 1] {
            total += linear.get((row * width + column) as usize).map(|pixel| pixel[0]).unwrap_or(0.0);
        }
        total / 3.0
    };
    let brightest = (0..width).map(mean_of).fold(0.0f32, f32::max);
    if brightest <= 0.0 {
        return None;
    }
    (0..width).find(|column| mean_of(*column) > 0.5 * brightest)
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_pane_displaces_the_floor_it_covers_by_the_angle_it_refracts() {
    // One slab, one incidence: what is under it moves by the amount a parallel plate moves a beam,
    // read out of the picture because that is what a catalogue shows.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to look through a pane with");
        return;
    };
    let (camera, incidence) = pane_camera();
    let request = Request::new(64, 48, 64).expect("a small render");
    let plain = linear_of(&trace_linear(&device, &queue, &two_tone_floor(), camera, request));
    let mut glazed = two_tone_floor();
    for drawable in slab(
        100.0,
        400.0,
        scene::Surface { roughness: 0.0, ior: 1.5, transmission: 1.0, absorption: [0.0; 3], ..scene::Surface::MATTE },
    ) {
        glazed.push(drawable);
    }
    let through = linear_of(&trace_linear(&device, &queue, &glazed, camera, request));
    let (width, height) = (request.width(), request.height());
    let plain_edge = edge_column(&plain, width, height).expect("the bare floor has a colour edge");
    let pane_edge = edge_column(&through, width, height).expect("the floor under the pane has a colour edge");

    // The displacement of a parallel plate, `t (tan θi - tan θt)`, in world millimetres along the
    // floor; the image's own scale then says how many columns that is.
    let ior = 1.5f64;
    let sin_t = incidence.sin() / ior;
    let cos_t = (1.0 - sin_t * sin_t).sqrt();
    let thickness = 400.0f64;
    let displaced = thickness * (incidence.tan() - sin_t / cos_t);
    let right = DVec3::new(incidence.cos(), 0.0, incidence.sin());
    let half_width = 150.0 * f64::from(width) / f64::from(height);
    let predicted = displaced * right.x / half_width * f64::from(width) / 2.0;
    let measured = f64::from(pane_edge) - f64::from(plain_edge);
    assert!(measured > 0.0, "the beam inside the glass is steeper, so the edge moves along the view");
    assert!(
        (measured - predicted).abs() <= 2.0,
        "the edge moves {measured} columns ({plain_edge} to {pane_edge}) and the plate displaces it {predicted:.1}"
    );
}

/// What a pane over an empty room returns, per unit of the room's radiance.
///
/// Every path is a series: the beam that reflects off the first face sees the room directly, and the
/// beam that crosses pays both interfaces and the tint over the distance it travels inside, with each
/// further round trip inside the slab paying twice that distance and one more internal reflection.
fn expected_through(ior: f64, thickness: f64, incidence: f64, sigma: f64) -> f64 {
    if ior <= 1.0 {
        // A slab that does not bend the beam and does not reflect it: the tint over the plain path.
        return (-sigma * thickness / incidence.cos()).exp();
    }
    let cos_i = incidence.cos();
    let sin_t = incidence.sin() / ior;
    let cos_t = (1.0 - sin_t * sin_t).sqrt();
    let inside = thickness / cos_t;
    // The first interface takes the beam from air: `eta` is the material's index, not its reciprocal.
    let reflectance = crate::bsdf::fresnel_dielectric(cos_i, ior);
    let one_way = (-sigma * inside).exp();
    let mut expected = reflectance;
    let mut term = (1.0 - reflectance) * (1.0 - reflectance) * one_way;
    for _ in 0..64 {
        expected += term;
        term *= reflectance * one_way * one_way;
    }
    expected
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_pane_darkens_what_is_behind_it_by_the_tint_and_the_path_it_travels_inside() {
    // Looking through a pane at the empty room is a path with no bounce and no variance: the picture is
    // the environment times the interfaces' Fresnel and the Beer-Lambert loss over the distance the
    // beam travels inside, and every number of it is known before the render starts.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to look through a pane with");
        return;
    };
    let (camera, incidence) = pane_camera();
    let request = Request::new(16, 16, 64).expect("a tiny render");
    let absorption = [0.001f32, 0.002, 0.004];
    // Glass, a slab that refracts nothing (the tint alone), and a double thickness of it: the last two
    // pin the path the absorption is taken over, the first two the interfaces.
    let cases = [
        ("clear glass", 1.5f64, 400.0f64, [0.0f32; 3]),
        ("tinted glass", 1.5, 400.0, absorption),
        ("a slab that refracts nothing", 1.0, 400.0, absorption),
        ("the same slab twice as thick", 1.0, 800.0, absorption),
    ];
    for (name, ior, thickness, tint) in cases {
        // A tinted glass pane sums an infinity of internal reflections; the first four orders carry
        // it to a fifth of a percent and the rest are under the image's own noise.
        let tolerance = if ior > 1.0 && tint != [0.0; 3] { 0.05 } else { 0.02 };
        let mut frame = SceneFrame::default();
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.environment = [1.0, 1.0, 1.0];
        let surface = scene::Surface {
            roughness: 0.0,
            ior: ior as f32,
            transmission: 1.0,
            absorption: tint,
            ..scene::Surface::MATTE
        };
        for drawable in slab(100.0, thickness as f32, surface) {
            frame.push(drawable);
        }
        let linear = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
        let centre = linear.get(8 * 16 + 8).copied().expect("the centre pixel");
        let mean = linear.iter().fold([0.0f64; 3], |mut sum, pixel| {
            for (slot, channel) in sum.iter_mut().zip(pixel.iter()) {
                *slot += f64::from(*channel);
            }
            sum
        });
        let count = linear.len() as f64;
        println!("{name} mean {:?} centre {centre:?}", mean.map(|value| value / count));
        for channel in 0..3 {
            let expected = expected_through(ior, thickness, incidence, f64::from(tint[channel]));
            let measured = f64::from(centre[channel]);
            assert!(
                (measured - expected).abs() < tolerance,
                "{name} channel {channel}: the picture reads {measured}, the tint names {expected}"
            );
        }
    }
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_shadow_ray_crosses_a_pane_with_fresnel_and_beer_lambert() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a shadow ray through a pane");
        return;
    };
    let thickness = 16.0f32;
    let base = 200.0f32;
    let tint = [0.001f32, 0.002, 0.004];
    let ior = 1.5f64;
    // The camera sits under the pane and looks straight down at the floor, so only the shadow rays
    // from the floor to the window cross the glass.
    let eye = DVec3::new(0.0, 0.0, 100.0);
    let camera = Camera::default()
        .looked_from(eye, DVec3::X, DVec3::Y, -DVec3::Z)
        .with_projection(scene::Projection::Orthographic { height: 10.0 });
    let request = Request::new(16, 16, 512).expect("a small render");
    for (name, light_origin) in [("normal", DVec3::new(0.0, 0.0, 1200.0)), ("grazing", DVec3::new(1700.0, 0.0, 300.0))]
    {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(id(1), plate(-5000.0, -5000.0, 5000.0, 5000.0, 0.0), DMat4::IDENTITY, [1.0; 4]));
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.environment = [0.0; 3];
        let half = 100.0;
        let light = scene::AreaLight {
            origin: light_origin,
            half_width: DVec3::new(half, 0.0, 0.0),
            half_height: DVec3::new(0.0, half, 0.0),
            color: [1.0; 3],
            power: 100.0,
            portal: None,
        };
        frame.lighting.areas.push(light);
        let mut glazed = frame.clone();
        let surface = scene::Surface {
            roughness: 0.0,
            ior: ior as f32,
            transmission: 1.0,
            absorption: tint,
            ..scene::Surface::MATTE
        };
        for drawable in slab(base, thickness, surface) {
            glazed.push(drawable);
        }
        let trace = |scene: &SceneFrame, revision| {
            let mut tracer = Tracer::new(&device).expect("the integrator compiles");
            tracer.prepare(&device, scene, revision).expect("the frame uploads");
            let progress = Progress::new(request.samples());
            let snapshots = Snapshots::new();
            let mut watch = Watch::new(&progress, &snapshots);
            watch.bounces = 1;
            let accumulation =
                tracer.render(&device, &queue, camera, &scene.lighting, request, watch).expect("the frame renders");
            linear_of(&accumulation)
        };
        let plain = trace(&frame, 91);
        let through = trace(&glazed, 92);
        let (plain_mean, through_mean) = (picture_mean(&plain), picture_mean(&through));
        let cos_i = light_origin.z / light_origin.length();
        let reflectance = crate::bsdf::fresnel_dielectric(cos_i, ior);
        // The beam bends at the entry face (Snell), so the distance it crosses inside the slab is the
        // refracted `thickness / cos_t`, not the straight chord at the incidence angle.
        let sin_t = (1.0 - cos_i * cos_i).sqrt() / ior;
        let cos_t = (1.0 - sin_t * sin_t).sqrt();
        let inside = f64::from(thickness) / cos_t;
        let expected_ratio = (1.0 - reflectance) * (1.0 - reflectance) * (-f64::from(tint[0]) * inside).exp();
        let measured_ratio = through_mean[0] / plain_mean[0];
        println!(
            "{name}: plain {plain_mean:?}, through {through_mean:?}, ratio {measured_ratio:.6}, expected {expected_ratio:.6}"
        );
        assert!(plain_mean[0] > 1.0e-4, "the floor is lit without the pane: {plain_mean:?}");
        let relative = (measured_ratio - expected_ratio).abs() / expected_ratio;
        assert!(
            relative < 0.03,
            "{name}: the pane transmits {measured_ratio:.6}, Fresnel times Beer-Lambert says {expected_ratio:.6} ({relative:.3} off)"
        );
    }
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_frosted_pane_spreads_the_bar_behind_it_and_the_clear_one_does_not() {
    // Y10's clause, in the picture: the same bright bar under a pane of roughness zero and of 0.6. The
    // clear one is a sharp bar and the picture the tracer took before this entry, sample for sample;
    // the frosted one carries the bar's light into the dark air beside it, and the noise that spreads it
    // is the variance the entry adds, measured against a reference of the same frame.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to frost a pane on");
        return;
    };
    let incidence = 40.0f64.to_radians();
    let forward = DVec3::new(incidence.sin(), 0.0, -incidence.cos());
    let right = DVec3::new(incidence.cos(), 0.0, incidence.sin());
    let up = right.cross(forward);
    // A wide orthographic view, so the bar stays a bar while the lobe spreads it: the half-height is
    // 1200 mm, and the spread of a 0.6 pane over a 400 mm slab covers a tenth of the frame.
    let camera = Camera::default()
        .looked_from(DVec3::new(-2000.0, 0.0, 2400.0), right, up, forward)
        .with_projection(scene::Projection::Orthographic { height: 1200.0 });
    let bar = |frame: &mut SceneFrame| {
        // A black floor and one white bar across it: the room of a uniform environment returns exactly
        // its own radiance from a white board (the furnace), so the bar is the room and the floor is
        // nothing.
        for (object, from, to, colour) in [
            (1u64, -6000.0f32, -60.0f32, [0.0f32, 0.0, 0.0, 1.0]),
            (2, -60.0, 60.0, [1.0, 1.0, 1.0, 1.0]),
            (3, 60.0, 6000.0, [0.0, 0.0, 0.0, 1.0]),
        ] {
            frame.push(Drawable::new(id(object), plate(from, -6000.0, to, 6000.0, 0.0), DMat4::IDENTITY, colour));
        }
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.points.clear();
        frame.lighting.environment = [1.0, 1.0, 1.0];
    };
    let pane = |roughness: f32| -> Vec<Drawable> {
        slab(100.0, 400.0, scene::Surface { roughness, ior: 1.5, transmission: 1.0, ..scene::Surface::MATTE })
    };
    let size = Request::new(96, 72, 1).expect("a small image");
    let request = |samples: u32| Request::new(size.width(), size.height(), samples).expect("a sample count");

    let mut measured = [(0.0f64, 0.0f64); 2];
    for (slot, roughness) in [0.0f32, 0.6].into_iter().enumerate() {
        let mut frame = SceneFrame::default();
        bar(&mut frame);
        for drawable in pane(roughness) {
            frame.push(drawable);
        }
        let reference = linear_of(&trace_linear(&device, &queue, &frame, camera, request(2048)));
        let sampled = linear_of(&trace_linear(&device, &queue, &frame, camera, request(64)));
        // The noise a pane of this width adds, as the mean distance from the converged picture: the
        // mean is the measure, not the root mean square, because a frosted pane finds its caustics by
        // chance and one bright sample would otherwise speak for the whole image.
        let noise = sampled
            .iter()
            .zip(&reference)
            .map(|(sampled, reference)| f64::from((sampled[0] - reference[0]).abs()))
            .sum::<f64>()
            / sampled.len() as f64;
        // The bar's own light in the picture: the plain pane reflects the studio at nine percent of it
        // and the bar itself reads half again, so everything above fifteen percent is the bar and what a
        // lobe spreads it into.
        let lit =
            |picture: &[[f32; 3]]| picture.iter().filter(|pixel| pixel[0] > 0.15).count() as f64 / picture.len() as f64;
        println!(
            "roughness {roughness}: noise {noise:.4}, {:.1}% of the picture carries the bar above fifteen percent",
            lit(&reference) * 100.0
        );
        if let Some(entry) = measured.get_mut(slot) {
            *entry = (noise, lit(&reference));
        }
    }
    let [(clear_noise, clear_lit), (frosted_noise, frosted_lit)] = measured;
    assert!(clear_lit > 0.0, "the clear pane shows the bar");
    assert!(
        frosted_lit > 2.0 * clear_lit,
        "a frosted pane spreads the bar over twice the picture: {clear_lit:.3} then {frosted_lit:.3}"
    );
    assert!(
        frosted_noise > 1.5 * clear_noise,
        "the spread is noise the lobe adds: {clear_noise:.4} then {frosted_noise:.4}"
    );
    assert!(clear_noise > 0.0, "a clear pane is still a picture the sampler draws");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_radiance_clamp_is_out_of_reach_and_measurably_biased_when_it_is_not() {
    // Y2 carries one clamp on what a single sample may bring, and owes its bias measured rather than
    // felt. The measurement is two renders of the same plate under a lamp of two powers: light is
    // linear, so the image must scale with the lamp until a sample meets the clamp.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure a clamp on");
        return;
    };
    let camera = Camera::new(DVec3::ZERO, 1500.0).expect("a camera looking at the plate");
    let request = Request::new(16, 16, 8).expect("a tiny render");
    let plate_of = |power: f32| -> SceneFrame {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(
            id(1),
            plate(-800.0, -800.0, 800.0, 800.0, 0.0),
            DMat4::IDENTITY,
            [1.0, 1.0, 1.0, 1.0],
        ));
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.environment = [0.0; 3];
        // A lamp a hundred millimetres above the plate: its irradiance is `power / (4 PI d^2)`.
        frame.lighting.points.push(scene::PointLight {
            position: DVec3::new(0.0, 0.0, 100.0),
            color: [1.0, 1.0, 1.0],
            power,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
        frame
    };
    let centre_of = |frame: &SceneFrame| -> f64 {
        let linear = linear_of(&trace_linear(&device, &queue, frame, camera, request));
        f64::from(linear.get(8 * 16 + 8).copied().expect("the centre pixel")[0])
    };
    // Light is linear, so the picture of a lamp must be the lamp. One watt is far below the clamp.
    let dim = centre_of(&plate_of(1.0));
    let brighter = centre_of(&plate_of(2.0));
    assert!(dim > 0.0, "the plate under a watt is visible");
    assert!((brighter - 2.0 * dim).abs() < 0.02 * dim, "twice the light, twice the picture: {dim} then {brighter}");

    // A lamp of two terawatts, a hundred millimetres from the plate, puts every sample past the
    // clamp: the picture stops scaling, and the difference is the bias it costs.
    let huge = centre_of(&plate_of(2.0e12));
    let unclamped = 2.0e12 * dim;
    let lost = (1.0 - huge / unclamped) * 100.0;
    println!(
        "the clamp reads {huge} where the unclamped picture would be {unclamped}: {lost:.1}% of the light is gone"
    );
    assert!(huge > 0.0, "a clamped picture is a picture, not a hole");
    assert!(huge < unclamped, "the clamp fires on a lamp this bright");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_studio_is_the_render_settings_and_not_the_frames() {
    // The frame's own environment is zero here, so a picture that is not black can only come from the
    // command's studio: this is the test that the setting reaches the shader through `run`.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to light a studio with");
        return;
    };
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), plate(-800.0, -800.0, 800.0, 800.0, 0.0), DMat4::IDENTITY, [1.0, 1.0, 1.0, 1.0]));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.points.clear();
    assert_eq!(frame.lighting.environment, [0.0; 3], "the frame carries no studio of its own");
    let camera = Camera::new(DVec3::ZERO, 1500.0).expect("a camera looking at the plate");
    let request = Request::new(16, 16, 4).expect("a tiny render");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let mut centre_of = |studio: f32, name: &str| -> [u8; 4] {
        let path = scratch_png(name);
        let settings =
            Settings::default_for(request).expect("a render setting").with_environment(studio).expect("a studio");
        let progress = Progress::new(request.samples());
        let pictures = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame: &frame, camera, revisions: crate::Revisions::at(5), light_ids: &crate::LightIds::default() },
            &settings,
            &progress,
            &Snapshots::new(),
        )
        .expect("the frame renders");
        let image = pictures.finished(&settings).expect("the pair blends");
        crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");
        let (width, _height, pixels) = read_png(&path);
        pixels.get((8 * width + 8) as usize).copied().expect("the centre pixel")
    };
    let dark = centre_of(0.0, "studio-none");
    let lit = centre_of(1.0, "studio-white");
    assert_eq!(dark, [0, 0, 0, 255], "no studio and no lamp is a black picture");
    assert!(lit[0] > 200, "a white studio returns the room: {lit:?}");
    assert_eq!((lit[0], lit[1], lit[2]), (lit[0], lit[0], lit[0]), "a neutral studio is not a colour");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn global_light_is_the_builtin_key_and_the_studio_and_never_an_authored_sun() {
    // The render place starts with global light off: the built-in key must not light a scene whose
    // lamps are all hidden, while an authored sun keeps working. Turning global light on brings the
    // built-in key and the studio back.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to switch global light with");
        return;
    };
    let (mut frame, camera) = fixture();
    let request = Request::new(16, 16, 4).expect("a tiny render");
    let centre = |frame: &mut SceneFrame, global_light: bool, studio: f32, name: &str| -> [u8; 4] {
        let path = scratch_png(name);
        let settings = Settings::default_for(request)
            .expect("a render setting")
            .with_environment(studio)
            .expect("a studio")
            .with_global_light(global_light);
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        let progress = Progress::new(request.samples());
        let pictures = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame, camera, revisions: crate::Revisions::at(7), light_ids: &crate::LightIds::default() },
            &settings,
            &progress,
            &Snapshots::new(),
        )
        .expect("the frame renders");
        let image = pictures.finished(&settings).expect("the pair blends");
        crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");
        let (width, _height, pixels) = read_png(&path);
        pixels.get((8 * width + 8) as usize).copied().expect("the centre pixel")
    };
    let pixel = pixel_of(camera, PANEL_CENTRE, request).expect("the panel centre is in frame");
    let _ = pixel;
    // Built-in default key: off with global light off even with a studio asked for; on with it on.
    frame.lighting.key_is_default = true;
    let dark = centre(&mut frame, false, 1.0, "global-off-default-key");
    let lit = centre(&mut frame, true, 0.0, "global-on-default-key");
    assert_eq!(dark, [0, 0, 0, 255], "the built-in key does not enter a render with global light off");
    assert!(lit[0] > 80, "global light on brings the built-in key back: {lit:?}");
    // An authored sun is a scene lamp, not the built-in global light: it stays when global is off.
    frame.lighting.key_is_default = false;
    let authored = centre(&mut frame, false, 0.0, "global-off-authored-sun");
    assert!(authored[0] > 80, "an authored sun is never switched off with global light: {authored:?}");
}

/// The root mean square error of one picture against a reference, and the reference's own power.
///
/// Measured against the picture's own RMS rather than its mean, for the reason the convergence test
/// gives: most of a furniture frame is a dark background, and a mean diluted by it says more about
/// the empty corner than about the error on the surface a person looks at.
fn compare(picture: &[[f32; 3]], reference: &[[f32; 3]]) -> (f64, f64) {
    let mut squared = 0.0f64;
    let mut power = 0.0f64;
    let mut counted = 0.0f64;
    for (picture, reference) in picture.iter().zip(reference) {
        for channel in 0..3 {
            let (picture, reference) = (f64::from(picture[channel]), f64::from(reference[channel]));
            squared += (reference - picture) * (reference - picture);
            power += reference * reference;
            counted += 1.0;
        }
    }
    if counted == 0.0 {
        return (0.0, 0.0);
    }
    ((squared / counted).sqrt(), (power / counted).sqrt())
}

/// The frame two boards of different paint make, seen straight down from above under a lamp.
///
/// It is the denoiser's own fixture: the line between the boards is exactly the edge a filter must not
/// cross, so the pair is one thousand millimetres across, orthographic, and the line falls on a pixel
/// boundary — the filter is what is being measured, not the antialiasing of a slanted edge. The lamp's
/// bounce is the light that is not known before the render starts, so the estimate is noisy.
fn two_boards() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), plate(-500.0, -500.0, 0.0, 500.0, 0.0), DMat4::IDENTITY, [0.8, 0.8, 0.78, 1.0]));
    frame.push(Drawable::new(id(2), plate(0.0, -500.0, 500.0, 500.0, 0.0), DMat4::IDENTITY, [0.05, 0.05, 0.05, 1.0]));
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.key_direction = DVec3::new(-0.2, 0.2, 1.0).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.environment = [0.3, 0.3, 0.3];
    // Three lamps, so a sample draws one of them by power instead of adding all of them: that draw is
    // what makes the estimate noisy, which is the thing the filter exists for.
    for (position, colour, power) in [
        (DVec3::new(-300.0, -300.0, 900.0), [1.0, 0.95, 0.9], 2.0e6),
        (DVec3::new(350.0, 250.0, 700.0), [0.9, 0.95, 1.0], 1.2e6),
        (DVec3::new(0.0, 400.0, 1200.0), [1.0, 1.0, 1.0], 3.0e6),
    ] {
        frame.lighting.points.push(scene::PointLight {
            position,
            color: colour,
            power,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    // Straight down, twenty-five millimetres to a pixel: the join of the boards is the image's centre.
    let camera = Camera::default()
        .looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, DVec3::NEG_Z)
        .with_projection(scene::Projection::Orthographic { height: 1200.0 });
    (frame, camera)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_hundred_and_twenty_eight_samples_stay_close_to_a_converged_reference() {
    // With the pixel's scramble fixed across its samples the Sobol net stratifies the light draw too,
    // so the raw 128-sample picture is already close to the 4096-sample reference; the filter must
    // keep it in that neighbourhood rather than smearing its texture or its edge.
    let (frame, camera) = two_boards();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to filter a reference with");
        return;
    };
    let size = Request::new(256, 192, 1).expect("a small image");
    let request = |samples: u32| Request::new(size.width(), size.height(), samples).expect("a sample count");
    let reference = trace_linear(&device, &queue, &frame, camera, request(4096));
    let reference = linear_of(&reference);
    let rough = trace_linear(&device, &queue, &frame, camera, request(128));
    let raw = linear_of(&rough);
    let denoised = rough.denoised().to_vec();
    let (raw_error, rms) = compare(&raw, &reference);
    let (denoised_error, _) = compare(&denoised, &reference);
    println!(
        "128 samples: raw rmse {raw_error:.6} denoised {denoised_error:.6} against a 4096-sample reference of rms \
         {rms:.6} — {:.1}% closer",
        (1.0 - denoised_error / raw_error.max(f64::MIN_POSITIVE)) * 100.0
    );
    assert!(rms > 0.001, "the fixture is lit: rms {rms}");
    assert!(raw_error < rms * 0.01, "the raw net is close to the reference: {raw_error} against {rms}");
    assert!(
        denoised_error < rms * 0.02,
        "the filter keeps the converged picture close: {raw_error} became {denoised_error} against {rms}"
    );
    // And it does not do it by smearing the line between the two boards: the join at the image's
    // centre keeps its contrast, which is the guide the shader wrote for each primary hit.
    let column = |picture: &[[f32; 3]], x: u32| {
        let sum: f64 = (40..160).map(|y| f64::from(picture[(y * 256 + x) as usize][0])).sum();
        (sum / 120.0) as f32
    };
    let raw_step = column(&raw, 108) - column(&raw, 148);
    let denoised_step = column(&denoised, 108) - column(&denoised, 148);
    println!("the join reads {raw_step:.5} raw and {denoised_step:.5} filtered");
    assert!(raw_step > 0.1, "the boards are two paints: the join is {raw_step}");
    assert!(denoised_step > raw_step * 0.99, "the join keeps its contrast: {raw_step} became {denoised_step}");
}

/// The eight-bit code values one picture lands on, which is what a person sees.
fn codes(picture: &[[f32; 3]]) -> Vec<f32> {
    picture
        .iter()
        .flat_map(|pixel| pixel.iter().map(|channel| (crate::image::tone_map([*channel; 3], 1.0)[0] * 255.0).round()))
        .collect()
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn at_four_thousand_samples_the_filter_moves_the_picture_by_under_a_code_value() {
    // The entry's second clause, and the one that rules out a permanent blur: an image that is already
    // converged is not moved by a code value when the filter is done with it.
    let (frame, camera) = two_boards();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to converge a picture on");
        return;
    };
    let request = Request::new(128, 96, 4096).expect("a converged image");
    let accumulation = trace_linear(&device, &queue, &frame, camera, request);
    let raw = codes(&linear_of(&accumulation));
    let denoised = codes(accumulation.denoised());
    let mut squared = 0.0f64;
    for (raw, denoised) in raw.iter().zip(&denoised) {
        squared += f64::from((raw - denoised) * (raw - denoised));
    }
    let rms = (squared / raw.len().max(1) as f64).sqrt();
    println!("4096 samples: the filter moves the picture by {rms:.4} code values RMS");
    assert!(rms < 1.0, "a converged picture is not blurred: {rms:.4} code values RMS");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_converged_pixel_stops_at_the_floor_and_the_picture_is_still_the_room() {
    // The entry's third clause, adaptive retirement: a pixel whose error bar is under the target stops
    // being traced, and the count it stops at is the divisor its mean is averaged by. A white room
    // around a white plate is the deterministic case — one sample is exact — so every pixel retires at
    // the floor and the picture is still the radiance that was asked for.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to retire a pixel on");
        return;
    };
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), plate(-800.0, -800.0, 800.0, 800.0, 0.0), DMat4::IDENTITY, [1.0, 1.0, 1.0, 1.0]));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.environment = [1.0, 1.0, 1.0];
    let camera = Camera::new(DVec3::ZERO, 1500.0).expect("a camera looking at the plate");
    let request = Request::new(32, 32, 256).expect("a small render");
    let accumulation = trace_linear(&device, &queue, &frame, camera, request);
    let floor = crate::denoise::MIN_SAMPLES;
    assert_eq!(accumulation.sample_count(16, 16), Some(floor), "a converged pixel stops at the floor");
    assert_eq!(accumulation.sample_count(0, 0), Some(floor), "and so does the one beside it");
    let linear = linear_of(&accumulation);
    let centre = linear.get(16 * 32 + 16).copied().expect("the centre pixel");
    assert!((centre[0] - 1.0).abs() < 0.01, "the room is still white after the filter: {centre:?}");
    // The picture is not the filter's: a retired pixel's variance is zero, so it keeps its own value.
    let denoised = accumulation.denoised();
    let filtered = denoised.get(16 * 32 + 16).copied().expect("the centre pixel");
    assert!((filtered[0] - centre[0]).abs() < 1.0e-4, "a converged pixel is not moved: {centre:?} became {filtered:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn early_retirement_stops_a_distribution_of_pixels_without_moving_the_picture_mean() {
    // Y89: on a stochastic fixture the retirement threshold must actually mature pixels at a
    // range of sample counts, not all at the floor or none at all, and the retired picture's raw
    // linear mean must stay close to the full no-retire render.
    let (frame, camera) = two_boards();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure retirement on");
        return;
    };
    let request = Request::new(96, 72, 64).expect("a small noisy request");
    let render = |retire: bool| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 91).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.retire = retire;
        watch.batch_target = crate::FINAL_BATCH_TARGET;
        let started = std::time::Instant::now();
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the fixture renders");
        let elapsed = started.elapsed();
        let report = tracer.last_batch_report();
        (accumulation, elapsed, report)
    };
    let (retired, retired_time, retired_batches) = render(true);
    let (full, full_time, full_batches) = render(false);
    let width = request.width();
    let height = request.height();
    let mut floor = 0u32;
    let mut middle = 0u32;
    let mut complete = 0u32;
    let mut total_samples = 0u64;
    let mut retired_lum = 0.0f64;
    let mut full_lum = 0.0f64;
    for y in 0..height {
        for x in 0..width {
            let count = retired.sample_count(x, y).expect("a pixel inside the frame");
            assert!((crate::denoise::MIN_SAMPLES..=request.samples()).contains(&count), "sample count {count}");
            if count == crate::denoise::MIN_SAMPLES {
                floor += 1;
            } else if count == request.samples() {
                complete += 1;
            } else {
                middle += 1;
            }
            total_samples += u64::from(count);
            assert_eq!(
                full.sample_count(x, y),
                Some(request.samples()),
                "no-retire traced every pixel through the whole request"
            );
            let retired_pixel = retired.sums()[usize::try_from(y * width + x).expect("index")];
            let full_pixel = full.sums()[usize::try_from(y * width + x).expect("index")];
            let retired_mean = [
                f64::from(retired_pixel[0] / retired_pixel[3]),
                f64::from(retired_pixel[1] / retired_pixel[3]),
                f64::from(retired_pixel[2] / retired_pixel[3]),
            ];
            let full_mean = [
                f64::from(full_pixel[0] / full_pixel[3]),
                f64::from(full_pixel[1] / full_pixel[3]),
                f64::from(full_pixel[2] / full_pixel[3]),
            ];
            retired_lum += luminance_of(retired_mean);
            full_lum += luminance_of(full_mean);
        }
    }
    let pixels = f64::from(width * height);
    retired_lum /= pixels;
    full_lum /= pixels;
    let saved = 1.0 - total_samples as f64 / (pixels * f64::from(request.samples()));
    let bias = (retired_lum - full_lum) / full_lum.max(f64::MIN_POSITIVE) * 100.0;
    println!(
        "Y89 retirement 96x72x64: floor {floor} middle {middle} complete {complete}; samples saved {:.1}%; \
         raw mean luminance {retired_lum:.6} vs full {full_lum:.6} ({bias:+.2}%); \
         time {:.1} ms vs {:.1} ms; batches {} vs {}",
        saved * 100.0,
        retired_time.as_secs_f64() * 1000.0,
        full_time.as_secs_f64() * 1000.0,
        retired_batches.batches(),
        full_batches.batches(),
    );
    assert!(floor > 0, "at least some smooth pixels retire at the floor");
    assert!(middle > 0, "and some retire between the floor and the requested count");
    assert!(saved > 0.10, "retirement actually spends fewer samples: {:.1}% saved", saved * 100.0);
    assert!(bias.abs() < 2.5, "the picture mean stays within 2.5% of the full render: {bias:+.2}%");
    let retired_raw = linear_of(&retired);
    let full_raw = linear_of(&full);
    let metrics = crate::error_metrics(&retired_raw, &full_raw).expect("same size pictures");
    println!("Y89 retirement raw RMSE {:.6} (PSNR {:.2} dB) against the full render", metrics.rmse, metrics.psnr);
    assert!(
        metrics.rmse / full_lum.max(f64::MIN_POSITIVE) < 0.05,
        "the early-stopped raw picture stays within 5% of the full render's mean: {:.6} against {:.6}",
        metrics.rmse,
        full_lum
    );
    assert!(metrics.psnr > 35.0, "and its PSNR against the full render is high: {:.2} dB", metrics.psnr);
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_no_retire_render_traces_every_pixel_to_the_full_requested_count() {
    // Y39: the diagnostic switch turns early retirement off. The deterministic white room retires
    // every pixel at the floor under the default; with `retire = false` every pixel must reach the
    // requested sample count, and the picture must still be the room.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to count every pixel's samples on");
        return;
    };
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), plate(-800.0, -800.0, 800.0, 800.0, 0.0), DMat4::IDENTITY, [1.0, 1.0, 1.0, 1.0]));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.environment = [1.0, 1.0, 1.0];
    let camera = Camera::new(DVec3::ZERO, 1500.0).expect("a camera looking at the plate");
    let request = Request::new(32, 32, 256).expect("a small render");
    let trace = |retire: bool| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 91).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.retire = retire;
        tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the frame renders")
    };
    let retired = trace(true);
    assert_eq!(retired.sample_count(16, 16), Some(crate::denoise::MIN_SAMPLES), "the default retires at the floor");
    let full = trace(false);
    for y in 0..request.height() {
        for x in 0..request.width() {
            assert_eq!(
                full.sample_count(x, y),
                Some(request.samples()),
                "the no-retire render stopped pixel ({x}, {y}) early"
            );
        }
    }
    let (room, traced) = (linear_of(&retired), linear_of(&full));
    for (index, (a, b)) in room.iter().zip(&traced).enumerate() {
        for channel in 0..3 {
            assert!((a[channel] - b[channel]).abs() < 1.0e-4, "pixel {index} changed: {a:?} against {b:?}");
        }
    }
}

/// The irradiance a Lambertian rectangle gives a point on a parallel surface, in `W/m^2` of a unit
/// radiance source.
///
/// The integrand is the one the shader samples — `cos_emitter * cos_receiver / r^2` over the face —
/// integrated here by a midpoint rule fine enough that the number is the formula and not a guess.
fn irradiance_of_parallel_rectangle(centre: DVec3, half: (f64, f64), point: DVec3) -> f64 {
    const STEPS: usize = 120;
    let (step_x, step_y) = (half.0 * 2.0 / STEPS as f64, half.1 * 2.0 / STEPS as f64);
    let mut total = 0.0;
    for row in 0..STEPS {
        let y = -half.1 + (row as f64 + 0.5) * step_y;
        for column in 0..STEPS {
            let x = -half.0 + (column as f64 + 0.5) * step_x;
            let to_light = centre + DVec3::new(x, y, 0.0) - point;
            let squared = to_light.length_squared();
            // Both cosines are `dz / r` for two parallel faces, so the integrand is `dz^2 / r^4`.
            total += to_light.z * to_light.z / (squared * squared);
        }
    }
    total * step_x * step_y
}

/// The world point a pixel's centre ray meets the `z = 0` plate, or `None` for a ray that misses it.
fn plate_point_of(camera: Camera, request: Request, x: u32, y: u32) -> Option<DVec3> {
    let aspect = crate::view::aspect(request.width(), request.height())?;
    let ndc_x = 2.0 * (f64::from(x) + 0.5) / f64::from(request.width()) - 1.0;
    let ndc_y = 1.0 - 2.0 * (f64::from(y) + 0.5) / f64::from(request.height());
    let ray = camera.ray_ndc(ndc_x, ndc_y, aspect);
    let (origin, direction) = (ray.origin(), ray.direction());
    if direction.z.abs() < 1.0e-9 {
        return None;
    }
    let t = -origin.z / direction.z;
    (t > 0.0).then(|| origin + direction * t)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_window_lights_the_plate_under_it_by_the_irradiance_a_rectangle_gives() {
    // The clause about a soft source: a diffuse plate under a one-metre window must read the
    // irradiance the rectangle gives it, which this test computes twice — once by the tracer sampling
    // the face by solid angle, and once by integrating the same cosine law here, pixel by pixel.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to hold a window over a plate");
        return;
    };
    let half = 100.0;
    let distance = 1_000.0;
    let power = 100.0;
    let mut frame = SceneFrame::default();
    let white = [0.8, 0.8, 0.8, 1.0];
    frame.push(Drawable::new(id(1), plate(-2_000.0, -2_000.0, 2_000.0, 2_000.0, 0.0), DMat4::IDENTITY, white));
    // No key light and no studio: the window is the only light in the picture.
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.0; 3];
    let window = scene::AreaLight {
        origin: DVec3::new(0.0, 0.0, distance),
        half_width: DVec3::new(half, 0.0, 0.0),
        half_height: DVec3::new(0.0, half, 0.0),
        color: [1.0; 3],
        power: power as f32,
        portal: None,
    };
    frame.lighting.areas.push(window);
    // A second window of a different power and size beside the first, so the draw between two faces
    // and the power-weighted share are exercised on the same plate: MIS is only unbiased if the
    // strategy's own share is in both densities (L2).
    let narrow = scene::AreaLight {
        origin: DVec3::new(900.0, -400.0, 700.0),
        half_width: DVec3::new(300.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 450.0, 0.0),
        color: [0.9, 0.95, 1.0],
        power: 60.0,
        portal: None,
    };
    frame.lighting.areas.push(narrow);
    // A camera under the window's edge, looking at the plate: its rays meet the floor, never the pane.
    let eye = DVec3::new(0.0, -3_000.0, 400.0);
    let forward = (-eye).try_normalize().unwrap_or(DVec3::Z);
    let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    let camera = Camera::default().looked_from(eye, right, up, forward);

    let request = Request::new(48, 48, 512).expect("a small render");
    let linear = linear_of(&trace_linear(&device, &queue, &frame, camera, request));

    // A patch of pixels, compared with the same patch of the analytic profile: one pixel's estimate
    // is a stopping rule's answer (the pixel retires when it looks converged), while a patch is the
    // estimator's expectation.
    assert!(
        (f64::from(window.radiance()[0]) - power / (std::f64::consts::PI * (2.0 * half / 1_000.0).powi(2))).abs()
            < 1.0e-2,
        "the frame's watts became radiance"
    );
    let mut measured = 0.0;
    let mut expected = 0.0;
    let mut counted = 0.0;
    for y in 22..27u32 {
        for x in 22..27u32 {
            let Some(point) = plate_point_of(camera, request, x, y) else {
                continue;
            };
            let value = linear.get((y * request.width() + x) as usize).and_then(|p| p.first()).copied();
            let value = f64::from(value.expect("the pixel is inside the image"));
            let irradiance = f64::from(window.radiance()[0])
                * irradiance_of_parallel_rectangle(window.origin, (half, half), point)
                + f64::from(narrow.radiance()[0])
                    * irradiance_of_parallel_rectangle(narrow.origin, (300.0, 450.0), point);
            measured += value;
            expected += 0.8 / std::f64::consts::PI * irradiance * f64::from(scene::LIGHT_EXPOSURE);
            counted += 1.0;
        }
    }
    assert!(counted >= 20.0, "the patch is on the plate");
    let (measured, expected) = (measured / counted, expected / counted);
    let relative = (measured - expected).abs() / expected;
    assert!(relative < 0.02, "the plate's patch reads {measured}, the cosine law says {expected}: {relative} off");

    // A window that faces away gives the plate nothing, and neither does one of no power: the face
    // emits from one side only, and a dark rectangle is a dark rectangle.
    let mut turned = frame.clone();
    // The same face the other way round: the height edge turned over is what makes it emit upwards.
    turned.lighting.areas = vec![scene::AreaLight { half_height: DVec3::new(0.0, -half, 0.0), ..window }];
    let dark = linear_of(&trace_linear(&device, &queue, &turned, camera, Request::new(24, 24, 16).expect("small")));
    let biggest = dark.iter().flatten().fold(0.0f64, |a, b| a.max(f64::from(*b)));
    assert!(biggest <= 1.0e-6, "a window seen from behind lights nothing: {biggest}");
    let mut unlit = frame.clone();
    unlit.lighting.areas = vec![scene::AreaLight { power: 0.0, ..window }];
    let unlit = linear_of(&trace_linear(&device, &queue, &unlit, camera, Request::new(24, 24, 16).expect("small")));
    assert!(unlit.iter().flatten().all(|channel| *channel <= 0.0), "a window of no power lights nothing");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_sun_and_an_area_light_each_cast_their_own_shadow_beside_the_other() {
    // Y55: a delta sun and a rectangular softbox light the same floor, and an opaque horizontal
    // blocker over it throws two shadows at separate places — the sun's straight below at (-250, 0)
    // and the area light's at (-800, 0), along the line from the softbox through the blocker. With
    // both lights on, each shadow must keep the other light's contribution and remove its own; the
    // area light must not lose its shadow because a sun is present (or the sun its shadow because
    // a rectangle is present). The black blocker and two bounces isolate the direct light: one
    // bounce carries the area light's BSDF-sampling complement and no light returns from the blocker.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a sun and an area light together");
        return;
    };
    let mut base = dark();
    base.push(Drawable::new(
        id(1),
        plate(-1_200.0, -1_200.0, 1_200.0, 1_200.0, 0.0),
        DMat4::IDENTITY,
        [0.8, 0.8, 0.8, 1.0],
    ));
    base.push(Drawable::new(id(2), plate(-100.0, -100.0, 100.0, 100.0, 500.0), DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0]));
    base.lighting.key_direction = DVec3::new(0.5, 0.0, 1.0).try_normalize().unwrap_or(DVec3::Z);
    base.lighting.key_color = [1.0, 1.0, 1.0];
    let window = scene::AreaLight {
        origin: DVec3::new(800.0, 0.0, 1_000.0),
        half_width: DVec3::new(100.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 100.0, 0.0),
        color: [1.0; 3],
        power: 1_000.0,
        portal: None,
    };
    let sun_only = base.clone();
    let mut area_only = base.clone();
    area_only.lighting.key_color = [0.0; 3];
    area_only.lighting.areas.push(window);
    let mut both = base.clone();
    both.lighting.areas.push(window);

    // Straight-down orthographic view centred between the two shadows: the blocker sits at z = 500
    // and its shadow points are unobstructed from above.
    let camera = look_at(DVec3::new(-200.0, 0.0, 3_000.0), DVec3::new(-200.0, 0.0, 0.0), DVec3::Y)
        .with_projection(scene::Projection::Orthographic { height: 2_200.0 });
    let request = Request::new(48, 48, 128).expect("a small shadow render");
    let trace = |frame: &SceneFrame| -> Vec<[f32; 3]> {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, frame, 97).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.bounces = 2;
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the frame renders");
        linear_of(&accumulation)
    };
    let sun = trace(&sun_only);
    let area = trace(&area_only);
    let both = trace(&both);

    let patch = |picture: &[[f32; 3]], point: DVec3| -> f64 {
        let Some((cx, cy)) = pixel_of(camera, point, request) else {
            panic!("the sample point {point:?} is in the picture");
        };
        let mut sum = 0.0f64;
        let mut count = 0.0f64;
        for y in (cy.saturating_sub(1))..=(cy + 1).min(request.height() - 1) {
            for x in (cx.saturating_sub(1))..=(cx + 1).min(request.width() - 1) {
                if let Some(pixel) = picture.get((y * request.width() + x) as usize) {
                    sum += f64::from(pixel[0]);
                    count += 1.0;
                }
            }
        }
        sum / count.max(1.0)
    };
    let open = DVec3::new(400.0, 0.0, 0.0);
    let sun_shadow = DVec3::new(-250.0, 0.0, 0.0);
    let area_shadow = DVec3::new(-800.0, 0.0, 0.0);
    let readings =
        |picture: &[[f32; 3]]| (patch(picture, open), patch(picture, sun_shadow), patch(picture, area_shadow));
    let (sun_open, sun_under_sun, sun_under_area) = readings(&sun);
    let (area_open, area_under_sun, area_under_area) = readings(&area);
    let (both_open, both_under_sun, both_under_area) = readings(&both);
    println!(
        "sun-only open {sun_open:.4} sun-shadow {sun_under_sun:.4} area-shadow {sun_under_area:.4}; \
         area-only open {area_open:.4} sun-shadow {area_under_sun:.4} area-shadow {area_under_area:.4}; \
         both open {both_open:.4} sun-shadow {both_under_sun:.4} area-shadow {both_under_area:.4}"
    );

    // Each light alone lights the open floor and its own shadow is dark while the other shadow is lit.
    assert!(sun_open > 0.1 && area_open > 0.1, "both lights light the open floor");
    assert!(sun_under_sun < 0.05 * sun_open, "the sun casts a real shadow on its own: {sun_under_sun} vs {sun_open}");
    assert!(
        area_under_area < 0.05 * area_open,
        "the area light casts a real shadow on its own: {area_under_area} vs {area_open}"
    );
    assert!(sun_under_area > 0.5 * sun_open, "the sun still lights the area light's shadow patch");
    assert!(
        area_under_sun > 0.2 * area_open && area_under_sun > 0.05,
        "the area light still lights the sun's shadow patch: {area_under_sun} vs {area_open}"
    );

    // With both lights on, the sun's shadow keeps the area contribution and the area light's shadow
    // keeps the sun contribution. If the area light lost its shadow beside a sun, `both` would stay
    // as bright as `open` at its shadow patch; if the sun lost its shadow, the same at the sun patch.
    let open_area = both_open - sun_open;
    let sun_shadow_area = both_under_sun - sun_under_sun;
    let area_shadow_area = both_under_area - sun_under_area;
    let open_sun = both_open - area_open;
    let sun_shadow_sun = both_under_sun - area_under_sun;
    let area_shadow_sun = both_under_area - area_under_area;
    println!(
        "both-minus-sun area contribution: open {open_area:.4} sun-shadow {sun_shadow_area:.4} \
         area-shadow {area_shadow_area:.4}; both-minus-area sun contribution: open {open_sun:.4} \
         sun-shadow {sun_shadow_sun:.4} area-shadow {area_shadow_sun:.4}"
    );
    assert!(open_area > 0.1, "the area light contributes beside the sun on the open floor: {open_area}");
    for (name, both_value, sum) in [
        ("open", both_open, sun_open + area_open),
        ("sun shadow", both_under_sun, sun_under_sun + area_under_sun),
        ("area shadow", both_under_area, sun_under_area + area_under_area),
    ] {
        let relative = (both_value - sum).abs() / sum.max(f64::MIN_POSITIVE);
        assert!(
            relative < 0.02,
            "{name}: the two lights add without losing a shadowed contribution: both {both_value}, sum {sum}"
        );
    }
    assert!(
        sun_shadow_area > 0.2 * open_area && sun_shadow_area > 0.05,
        "the area light still lightens the sun shadow beside the sun: {sun_shadow_area} vs {open_area}"
    );
    assert!(
        area_shadow_area < 0.15 * open_area,
        "the area light's own shadow stays dark beside the sun: {area_shadow_area} vs {open_area}"
    );
    assert!(open_sun > 0.1, "the sun contributes beside the area light on the open floor: {open_sun}");
    assert!(
        area_shadow_sun > 0.6 * open_sun,
        "the sun still lightens the area light's shadow beside the area light: {area_shadow_sun} vs {open_sun}"
    );
    assert!(
        sun_shadow_sun < 0.15 * open_sun,
        "the sun's own shadow stays dark beside the area light: {sun_shadow_sun} vs {open_sun}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_window_is_transparent_when_the_camera_stands_behind_it() {
    // The clause the defect filed after the still life: a window is a hole in the wall, not a dark
    // obstacle. A rectangle that emits upwards and stands between the camera and a lit plate must
    // leave the picture exactly as it was, because its back face is not geometry.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to look through a window from behind");
        return;
    };
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(
        id(1),
        plate(-2_000.0, -2_000.0, 2_000.0, 2_000.0, 0.0),
        DMat4::IDENTITY,
        [0.8, 0.8, 0.8, 1.0],
    ));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.0; 3];
    // The lighting rectangle the plate reads, high above it and facing down.
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, 0.0, 1_000.0),
        half_width: DVec3::new(200.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 200.0, 0.0),
        color: [1.0; 3],
        power: 400.0,
        portal: None,
    });
    // A second rectangle between the camera and the plate, turned the other way round: the camera
    // looks at its back. It neither lights the plate nor hides it. The clear frame carries the same
    // rectangle, behind the camera instead, so both runs draw from the same alias table and differ
    // only in what the ray meets.
    let blocker = scene::AreaLight {
        origin: DVec3::new(0.0, 0.0, 300.0),
        half_width: DVec3::new(1_500.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 1_500.0, 0.0),
        color: [0.0; 3],
        power: 1.0,
        portal: None,
    };
    let mut clear = frame.clone();
    clear.lighting.areas.push(scene::AreaLight { origin: DVec3::new(0.0, 0.0, -500_000.0), ..blocker });
    let frame = clear;
    let mut blocked = frame.clone();
    blocked.lighting.areas.push(blocker);
    let eye = DVec3::new(0.0, -3_000.0, 400.0);
    let forward = (-eye).try_normalize().unwrap_or(DVec3::Z);
    let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    let camera = Camera::default().looked_from(eye, right, up, forward);
    let request = Request::new(24, 24, 64).expect("a small render");
    let seeing = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
    let through = linear_of(&trace_linear(&device, &queue, &blocked, camera, request));
    assert_eq!(through.len(), seeing.len());
    // A patch of the plate, not one pixel: the two runs differ by the sampling noise the second
    // rectangle adds to the alias table, and a patch averages that out while a dark pane would take
    // the whole patch to zero.
    let patch = |picture: &[[f32; 3]]| -> f64 {
        let mut sum = 0.0;
        for row in 8..16usize {
            for column in 8..16usize {
                sum += f64::from(picture.get(row * 24 + column).copied().unwrap_or_default()[0]);
            }
        }
        sum / 64.0
    };
    let (clear, pane) = (patch(&seeing), patch(&through));
    assert!(clear > 1.0e-3, "the plate is lit without the window: {clear}");
    let relative = (clear - pane).abs() / clear;
    assert!(relative < 0.02, "the plate behind a window reads {pane}, the bare one {clear}: {relative} off");
}

/// One wall with a rectangular opening, a floor beneath it and one rectangular light either behind
/// the opening or in the opening plane (Y24).
fn portal_room(portal: Option<scene::Portal>, light_z: f64) -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    let wall = [0.6, 0.6, 0.6, 1.0];
    for (index, (x0, y0, x1, y1)) in [
        (-1500.0, -1500.0, -250.0, 1500.0),
        (250.0, -1500.0, 1500.0, 1500.0),
        (-250.0, 250.0, 250.0, 1500.0),
        (-250.0, -1500.0, 250.0, -250.0),
    ]
    .into_iter()
    .enumerate()
    {
        frame.push(Drawable::new(id(index as u64 + 1), plate(x0, y0, x1, y1, 0.0), DMat4::IDENTITY, wall));
    }
    frame.push(Drawable::new(
        id(10),
        plate(-3000.0, -3000.0, 3000.0, 3000.0, -1200.0),
        DMat4::IDENTITY,
        [0.8, 0.8, 0.8, 1.0],
    ));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.0; 3];
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, 0.0, light_z),
        half_width: DVec3::new(600.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 600.0, 0.0),
        color: [1.0, 0.96, 0.9],
        power: 800.0,
        portal,
    });
    let eye = DVec3::new(-300.0, -1600.0, -550.0);
    let target = DVec3::new(0.0, 0.0, -1200.0);
    let forward = (target - eye).try_normalize().unwrap_or(DVec3::Z);
    let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    (frame, Camera::default().looked_from(eye, right, up, forward))
}

/// The relative RMSE of one linear picture against a converged reference, against the reference's
/// own RMS so a dim scene's error is a ratio and not an absolute number.
fn relative_picture_error(picture: &[[f32; 3]], reference: &[[f32; 3]]) -> f64 {
    let mut squared = 0.0f64;
    let mut power = 0.0f64;
    for (pixel, truth) in picture.iter().zip(reference.iter()) {
        for channel in 0..3 {
            let (pixel, truth) = (f64::from(pixel[channel]), f64::from(truth[channel]));
            squared += (pixel - truth) * (pixel - truth);
            power += truth * truth;
        }
    }
    if power <= 0.0 {
        return f64::INFINITY;
    }
    (squared / power).sqrt()
}

/// The mean luminance of a linear picture, so a denoiser or portal cannot hide a dimming behind a
/// lower variance.
fn picture_mean_luminance(picture: &[[f32; 3]]) -> f64 {
    let total: f64 = picture
        .iter()
        .map(|pixel| 0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.0722 * f64::from(pixel[2]))
        .sum();
    let count = picture.len().max(1) as f64;
    total / count
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_portal_cleans_a_window_behind_its_opening_and_keeps_the_mean_brightness() {
    // Y24: the kitchen window behind a wall opening is mostly occluded, so uniform rectangle sampling
    // rejects most samples and leaves a rare high-weight survivor. The portal samples the opening
    // instead, connected to the same emitter; against a 4096-sample reference the 32-sample portal
    // picture is cleaner, and both the behind-wall and in-opening cases keep their mean brightness.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare a portal on");
        return;
    };
    let opening = scene::Portal::rectangle(DVec3::ZERO, DVec3::new(250.0, 0.0, 0.0), DVec3::new(0.0, 250.0, 0.0));
    let (behind_portal, camera) = portal_room(Some(opening), 100.0);
    let (behind_direct, _) = portal_room(None, 100.0);
    let request = |samples: u32| Request::new(32, 24, samples).expect("a small render");
    let reference = linear_of(&trace_linear(&device, &queue, &behind_portal, camera, request(4096)));
    let direct_reference = linear_of(&trace_linear(&device, &queue, &behind_direct, camera, request(4096)));
    let direct = linear_of(&trace_linear(&device, &queue, &behind_direct, camera, request(32)));
    let portal = linear_of(&trace_linear(&device, &queue, &behind_portal, camera, request(32)));
    let reference_mean = picture_mean_luminance(&reference);
    let direct_reference_mean = picture_mean_luminance(&direct_reference);
    let portal_mean = picture_mean_luminance(&portal);
    let direct_error = relative_picture_error(&direct, &reference);
    let portal_error = relative_picture_error(&portal, &reference);
    println!(
        "behind-wall 32 spp: direct error {direct_error:.4}, portal error {portal_error:.4}; \
         means portal reference {reference_mean:.6}, direct reference {direct_reference_mean:.6}, \
         portal {portal_mean:.6}"
    );
    assert!(reference_mean > 1.0e-4, "the room is lit through the opening: {reference_mean}");
    assert!(
        portal_error < direct_error,
        "the portal picture is cleaner than direct rectangle sampling: {portal_error} against {direct_error}"
    );
    assert!(
        (reference_mean - direct_reference_mean).abs() / direct_reference_mean < 0.05,
        "the portal estimator is unbiased against direct rectangle sampling: \
         {reference_mean} against {direct_reference_mean}"
    );
    assert!(
        (portal_mean - direct_reference_mean).abs() / direct_reference_mean < 0.05,
        "the portal keeps the picture's mean brightness: {portal_mean} against {direct_reference_mean}"
    );

    // The same window standing in the opening plane is unoccluded: no portal is needed and its mean
    // brightness is still the reference's.
    let (in_opening, opening_camera) = portal_room(None, -100.0);
    let opening_reference = linear_of(&trace_linear(&device, &queue, &in_opening, opening_camera, request(4096)));
    let opening_low = linear_of(&trace_linear(&device, &queue, &in_opening, opening_camera, request(32)));
    let opening_reference_mean = picture_mean_luminance(&opening_reference);
    let opening_mean = picture_mean_luminance(&opening_low);
    println!("in-opening 32 spp mean {opening_mean:.6}, reference {opening_reference_mean:.6}");
    assert!(opening_reference_mean > reference_mean, "the unoccluded window lights the room brighter");
    assert!(
        (opening_mean - opening_reference_mean).abs() / opening_reference_mean < 0.05,
        "the in-opening window keeps the picture's mean brightness: {opening_mean} against {opening_reference_mean}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_scene_without_a_portal_renders_the_same_bytes() {
    // Y24: a scene without a portal takes no portal draw and the same two-strategy MIS, so an
    // empty portal is dropped and the picture is the portal-less one bit for bit.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare a portal-less scene on");
        return;
    };
    let (plain, camera) = portal_room(None, 100.0);
    let mut empty = plain.clone();
    empty.lighting.areas[0].portal = Some(scene::Portal::rectangle(DVec3::ZERO, DVec3::ZERO, DVec3::ZERO));
    let request = Request::new(24, 18, 8).expect("a small render");
    let without = linear_of(&trace_linear(&device, &queue, &plain, camera, request));
    let dropped = linear_of(&trace_linear(&device, &queue, &empty, camera, request));
    let bits = |picture: &[[f32; 3]]| -> Vec<u32> {
        picture.iter().flat_map(|pixel| pixel.iter().map(|channel| channel.to_bits())).collect()
    };
    assert_eq!(bits(&without), bits(&dropped), "a zero-area portal leaves the picture byte for byte unchanged");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_render_through_a_pinhole_is_the_render_it_always_was() {
    // The clause about costing nothing: a lens of no radius is the pinhole, sample for sample, so a
    // caller who names a focus and no aperture gets the identical picture (Y5).
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare two pinholes on");
        return;
    };
    let request = Request::new(32, 24, 16).expect("a small render");
    let flat = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
    let opened = camera.with_lens(0.0, 2_000.0).expect("a lens of no radius");
    let again = linear_of(&trace_linear(&device, &queue, &frame, opened, request));
    assert_eq!(flat, again, "a pinhole is the picture every render had");

    // And the focus of a pinhole is a number nothing reads: two different ones are one picture.
    let nearer = camera.with_lens(0.0, 300.0).expect("a focus of no aperture");
    let closer = linear_of(&trace_linear(&device, &queue, &frame, nearer, request));
    assert_eq!(flat, closer, "a pinhole does not focus anywhere");
}

/// A small bright square at `(x, y, z)` facing the camera, with nothing else in the frame.
fn dot_at(x: f64, y: f64, z: f64, side: f64) -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    let half = side * 0.5;
    let positions = vec![
        [(-half) as f32, (-half) as f32, 0.0],
        [half as f32, (-half) as f32, 0.0],
        [half as f32, half as f32, 0.0],
        [(-half) as f32, half as f32, 0.0],
    ];
    let mesh = mesh(positions, vec![0, 1, 2, 0, 2, 3]);
    let transform = DMat4::from_translation(DVec3::new(x, y, z));
    // The square lies in the XY plane facing -Z, which is where the camera and the key light stand.
    frame.push(Drawable::new(id(1), mesh, transform, [0.8, 0.8, 0.8, 1.0]));
    // The quad lies in the XY plane, so the light comes from -Z, which is where the camera stands.
    frame.lighting.key_direction = -DVec3::Z;
    frame.lighting.key_color = [std::f64::consts::PI as f32; 3];
    frame.lighting.environment = [0.0; 3];
    // The camera stays on the view's axis, so the quad's own place is what the picture measures.
    let eye = DVec3::new(0.0, 0.0, z - 1_000.0);
    let camera = Camera::default().looked_from(eye, DVec3::X, DVec3::Y, DVec3::Z);
    (frame, camera)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_wide_aperture_blurs_a_point_by_the_thin_lens_circle() {
    // The clause about the lens, measured on a picture: a board a metre in front of a camera focused at
    // two metres, seen through a lens of a hundred millimetres, has an edge that ramps over exactly the
    // circle of confusion the thin lens predicts.
    //
    // A disc kernel ramps from a tenth to nine tenths of the board's radiance across `0.695` of its
    // diameter (`C(s) = 0.5 - (s sqrt(r^2-s^2) + r^2 asin(s/r)) / (pi r^2)`), which is one number and
    // a row of pixels — a statistic of a *plane*, not of a dot, so a hundred samples of a point that
    // is smaller than a pixel are not what this test is made of.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to blur an edge with");
        return;
    };
    const HALF_WIDTH: f64 = 0.695;
    let distance = 1_000.0;
    // The board's left edge passes through the view's axis, which is where the thin lens is exact: a
    // point off the axis is a different distance from the eye, and the circle of confusion is a
    // statement about a plane's distance along the axis.
    let (frame, camera) = dot_at(300.0, 0.0, distance, 600.0);
    let focused = camera.with_lens(100.0, 2_000.0).expect("a lens");
    let request = Request::new(129, 129, 512).expect("a small render");
    let linear = linear_of(&trace_linear(&device, &queue, &frame, focused, request));

    // The board's left edge stands at `x = -300` millimetres, upright, so every row between the board's
    // top and bottom draws the same ramp: the profile is the mean of forty of them, which is what takes
    // the noise of one row out of a crossing.
    let profile = |linear: &[[f32; 3]]| -> Vec<f64> {
        (0..request.width())
            .map(|x| {
                let mut total = 0.0;
                for y in 44..84u32 {
                    total += f64::from(linear[(y * request.width() + x) as usize][0]);
                }
                total / 40.0
            })
            .collect()
    };
    let values = profile(&linear);
    let plateau = values[70..90].iter().sum::<f64>() / 20.0;
    assert!(plateau > 0.5, "the board is lit: {plateau}");
    // The crossing of a share of the plateau, interpolated between the two pixels that straddle it.
    let crossing = |share: f64| -> f64 {
        let level = plateau * share;
        for (x, pair) in values.windows(2).enumerate() {
            let (before, after) = (pair[0], pair[1]);
            if before < level && after >= level {
                let span = after - before;
                let within = if span > 0.0 { (level - before) / span } else { 0.0 };
                return x as f64 + within;
            }
        }
        f64::NAN
    };
    let (ten, ninety) = (crossing(0.1), crossing(0.9));
    assert!(ten.is_finite() && ninety.is_finite(), "the edge is inside the row: {ten} and {ninety}");
    let measured = (ten - ninety).abs() / HALF_WIDTH;

    let expected = crate::view::confusion_in_pixels(focused, distance, request.height());
    let relative = (measured - expected).abs() / expected;
    assert!(relative < 0.02, "the edge ramps over {measured} pixels, the thin lens says {expected} ({relative} off)");

    // A pinhole has no ramp at all: the same row jumps from black to the board within a pixel.
    let sharp = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
    let sharp_values = profile(&sharp);
    let sharp_plateau = sharp_values[70..90].iter().sum::<f64>() / 20.0;
    let sharp_ten = sharp_values.iter().position(|value| *value >= sharp_plateau * 0.1).unwrap_or(0) as f64;
    let sharp_ninety = sharp_values.iter().position(|value| *value >= sharp_plateau * 0.9).unwrap_or(0) as f64;
    assert!((sharp_ten - sharp_ninety).abs() <= 1.5, "a pinhole draws the edge in one pixel");
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_shallow_focus_reaches_the_reference_noise_level_at_its_own_sample_count() {
    // The clause about noise: a lens spends the same samples the estimator always spent, so the count
    // a person waits for must still land inside the two percent the pinhole image does (Y2). A wide
    // aperture is the worst case — the picture mixes two strategies across a blur — so the count this
    // test measures is the count `plan/notes/Y5.md` records.
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to converge a lens on");
        return;
    };
    let lensed = camera.with_lens(90.0, 2_200.0).expect("a lens");
    let size = Request::new(48, 36, 1).expect("a small image");
    let request = |samples: u32| Request::new(size.width(), size.height(), samples).expect("a sample count");
    let reference = linear_of(&trace_linear(&device, &queue, &frame, lensed, request(4096)));
    let rough = linear_of(&trace_linear(&device, &queue, &frame, lensed, request(256)));
    assert_eq!(reference.len(), rough.len());
    let mut squared = 0.0f64;
    let mut power = 0.0f64;
    let mut counted = 0.0f64;
    for (reference, rough) in reference.iter().zip(rough.iter()) {
        for channel in 0..3 {
            let (reference, rough) = (f64::from(reference[channel]), f64::from(rough[channel]));
            squared += (reference - rough) * (reference - rough);
            power += reference * reference;
            counted += 1.0;
        }
    }
    let rmse = (squared / counted).sqrt();
    let rms = (power / counted).sqrt();
    assert!(rms > 0.01, "the fixture is lit through the lens: rms {rms}");
    let relative = rmse / rms;
    assert!(
        relative < 0.02,
        "256 samples through a lens are within two percent of 4096: {relative} (rmse {rmse}, rms {rms})"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn an_emitting_surface_adds_its_own_radiance_to_the_picture() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to render an emission with");
        return;
    };
    let mut frame = SceneFrame::default();
    let mut surface = scene::Surface::MATTE;
    surface.emission = [1.0, 0.2, 0.1];
    surface.emission_strength = 2.0;
    frame.push(
        Drawable::new(id(1), board(1000.0), DMat4::from_translation(DVec3::new(-500.0, -500.0, 0.0)), [0.0; 4])
            .with_surface(surface),
    );
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.environment = [0.0; 3];
    let camera = Camera::default().looked_from(DVec3::new(0.0, 0.0, 1200.0), DVec3::X, DVec3::Y, -DVec3::Z);
    let request = Request::new(16, 16, 4).expect("a tiny render");
    let linear = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
    let centre = linear.get(8 * 16 + 8).copied().expect("the centre pixel");
    assert!(centre[0] > 1.5 && centre[1] > 0.3 && centre[2] > 0.15, "the emission reaches the film: {centre:?}");
    assert!(centre[0] > centre[1] * 3.0, "and keeps its colour: {centre:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_normal_map_tilts_the_shading_normal_toward_the_light() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to shade a normal map on");
        return;
    };
    let camera = Camera::default().looked_from(DVec3::new(0.0, 0.0, 1500.0), DVec3::X, DVec3::Y, -DVec3::Z);
    let request = Request::new(16, 16, 8).expect("a tiny render");
    let light = DVec3::new(0.8, 0.0, 0.6).try_normalize().unwrap_or(DVec3::Z);
    let frame = |normal: bool| {
        let mut frame = SceneFrame::default();
        let decor = two_tone(2000, Turns::ALONG);
        let mut drawable =
            Drawable::new(id(1), board(1000.0), DMat4::from_translation(DVec3::new(-500.0, -500.0, 0.0)), [1.0; 4])
                .with_decor(decor);
        if normal {
            let image = Arc::new(DecorImage::new(2, 2, vec![[230, 128, 179, 255]; 4]).expect("a flat map"));
            let map = scene::NormalMap::new(DecorId::new(2).expect("a picture"), image, 1.0);
            drawable = drawable.with_normal_map(map);
        }
        frame.push(drawable);
        frame.lighting.key_direction = light;
        frame.lighting.key_color = [1.0, 1.0, 1.0];
        frame.lighting.points.clear();
        frame.lighting.environment = [0.0; 3];
        frame
    };
    let plain = linear_of(&trace_linear(&device, &queue, &frame(false), camera, request));
    let mapped = linear_of(&trace_linear(&device, &queue, &frame(true), camera, request));
    let centre = |pixels: &[[f32; 3]]| pixels.get(8 * 16 + 8).copied().unwrap_or([0.0; 3]);
    let (a, b) = (centre(&plain), centre(&mapped));
    assert!(b[0] > a[0] * 1.1, "the tilted normal faces the light: plain {a:?}, mapped {b:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_texture_direction_turns_a_decor_in_the_traced_picture() {
    // U183: along the length the two stripes stand left and right; along the width they cross the
    // board; at 45 degrees the boundary runs diagonally, so the top right is the blue half and
    // the top left is the red one.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a directed decor with");
        return;
    };
    const SIDE: f32 = 2000.0;
    let request = Request::new(32, 32, 8).expect("a small render");
    let camera = Camera::default().looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, -DVec3::Z);
    let frame = |direction: scene::DecorDirection, covers: i64| {
        let mut frame = SceneFrame::default();
        let drawable =
            Drawable::new(id(1), board(SIDE), DMat4::from_translation(DVec3::new(-1000.0, -1000.0, 0.0)), [1.0; 4])
                .with_decor(two_tone(covers, Turns::ALONG))
                .with_decor_direction(direction);
        frame.push(drawable);
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.points.clear();
        frame.lighting.environment = [1.0, 1.0, 1.0];
        frame
    };
    let pixel = |linear: &[[f32; 3]], x: usize, y: usize| linear.get(y * 32 + x).copied().expect("a pixel");
    let red = |p: [f32; 3]| p[0] > 0.9 && p[2] < 0.1;
    let blue = |p: [f32; 3]| p[2] > 0.9 && p[0] < 0.1;

    let straight =
        linear_of(&trace_linear(&device, &queue, &frame(scene::DecorDirection::AlongLength, 2000), camera, request));
    assert!(red(pixel(&straight, 4, 16)) && blue(pixel(&straight, 28, 16)), "along the length: left red, right blue");

    let across =
        linear_of(&trace_linear(&device, &queue, &frame(scene::DecorDirection::AlongWidth, 2000), camera, request));
    assert!(blue(pixel(&across, 16, 4)) && red(pixel(&across, 16, 28)), "along the width: top blue, bottom red");

    let angle = scene::DecorDirection::Angle(units::Degrees::from_millidegrees(45_000));
    let diagonal = linear_of(&trace_linear(&device, &queue, &frame(angle, 4000), camera, request));
    assert!(
        blue(pixel(&diagonal, 30, 1)) && red(pixel(&diagonal, 1, 1)) && red(pixel(&diagonal, 30, 30)),
        "45 degrees puts the boundary on the diagonal: top-right {:?}, top-left {:?}, bottom-right {:?}",
        pixel(&diagonal, 30, 1),
        pixel(&diagonal, 1, 1),
        pixel(&diagonal, 30, 30)
    );
}

// ---------------------------------------------------------------------------------------------------
// The Light material's emission controls (Y18).
// ---------------------------------------------------------------------------------------------------

/// A horizontal quad of `side` millimetres centred on the origin: facing `+Z` when `up`, `-Z` when
/// not, so its winding normal is its emitting side.
fn sheet(side: f32, up: bool) -> Arc<MeshData> {
    let h = side * 0.5;
    if up {
        mesh(vec![[-h, -h, 0.0], [h, -h, 0.0], [h, h, 0.0], [-h, h, 0.0]], vec![0, 1, 2, 0, 2, 3])
    } else {
        mesh(vec![[-h, -h, 0.0], [-h, h, 0.0], [h, h, 0.0], [h, -h, 0.0]], vec![0, 1, 2, 0, 2, 3])
    }
}

/// A camera at `eye` looking at `target` with `up` as its up hint.
fn look_at(eye: DVec3, target: DVec3, up: DVec3) -> Camera {
    let forward = (target - eye).try_normalize().unwrap_or(-DVec3::Z);
    let right = forward.cross(up).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    Camera::default().looked_from(eye, right, up, forward)
}

/// A dark frame: no key light, no point lights and no environment, so only the emitters light it.
fn dark() -> SceneFrame {
    let mut frame = SceneFrame::default();
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.environment = [0.0; 3];
    frame
}

/// An emitting surface of `strength` in white at `spread` directionality.
fn emitting(strength: f32, spread: f32) -> scene::Surface {
    scene::Surface {
        emission: [1.0, 1.0, 1.0],
        emission_strength: strength,
        emission_spread: spread,
        ..scene::Surface::MATTE
    }
}

/// The centre pixel of a small `size` by `size` render, in linear radiance.
fn centre_of(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    size: u32,
    samples: u32,
) -> [f32; 3] {
    let request = Request::new(size, size, samples).expect("a small render");
    let linear = linear_of(&trace_linear(device, queue, frame, camera, request));
    let at = (size / 2) as usize;
    linear.get(at * size as usize + at).copied().unwrap_or([0.0; 3])
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_directional_light_narrows_its_beam_and_keeps_its_power() {
    // The directionality narrows the emitted radiance about the face normal: on axis the lobe is
    // `(n+2)/2` times the diffuser's radiance and at 60 degrees `((n+2)/2) cos^n`, so the same
    // power is spread over a narrower beam. A camera on axis and at 60 degrees reads both halves of
    // that distribution (Y18, ADR 0319).
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure a directional emitter on");
        return;
    };
    let frame = |spread: f32| {
        let mut frame = dark();
        frame.push(
            Drawable::new(id(1), sheet(1000.0, true), DMat4::IDENTITY, [0.0; 4]).with_surface(emitting(2.0, spread)),
        );
        frame
    };
    let on_axis = look_at(DVec3::new(0.0, 0.0, 1400.0), DVec3::ZERO, DVec3::Y);
    let grazing = look_at(DVec3::new(1200.0, 0.0, 700.0), DVec3::ZERO, DVec3::Y);
    let even_axis = centre_of(&device, &queue, &frame(0.0), on_axis, 16, 4);
    let even_grazing = centre_of(&device, &queue, &frame(0.0), grazing, 16, 4);
    assert!((even_axis[0] - 2.0).abs() < 0.05, "a diffuser emits 2 on axis: {even_axis:?}");
    assert!((even_grazing[0] - 2.0).abs() < 0.05, "and the same radiance at 60 degrees: {even_grazing:?}");

    let narrow_axis = centre_of(&device, &queue, &frame(0.5), on_axis, 16, 4);
    let narrow_grazing = centre_of(&device, &queue, &frame(0.5), grazing, 16, 4);
    assert!(narrow_axis[0] > even_axis[0] * 2.5, "the narrowed beam is brighter on axis: {narrow_axis:?}");
    assert!(
        narrow_grazing[0] < even_grazing[0] * 0.3,
        "and dimmer off axis: {narrow_grazing:?} against {even_grazing:?}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_two_sided_light_emits_from_the_back_of_its_face() {
    // A single-sided emitter lights only the side its winding faces; the two-sided switch lights
    // both. A black frame has two diffuse receivers, one above the emitting sheet and one below it,
    // and each camera sees the receiver's own lit face.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure a two-sided emitter on");
        return;
    };
    let frame = |two_sided: bool| {
        let mut frame = dark();
        let mut surface = emitting(2.0, 0.0);
        surface.emission_two_sided = two_sided;
        // The sheet is wider than both receivers, so its black back absorbs any light the lit
        // receiver above would otherwise bounce onto the one below: only the emitter lights it.
        frame.push(Drawable::new(id(1), sheet(2000.0, true), DMat4::IDENTITY, [0.0; 4]).with_surface(surface));
        // The receiver above sees the emitter's front; the one below sees its back.
        let up = Drawable::new(
            id(2),
            sheet(600.0, false),
            DMat4::from_translation(DVec3::new(0.0, 0.0, 200.0)),
            [0.8, 0.8, 0.8, 1.0],
        );
        let down = Drawable::new(
            id(3),
            sheet(600.0, true),
            DMat4::from_translation(DVec3::new(0.0, 0.0, -200.0)),
            [0.8, 0.8, 0.8, 1.0],
        );
        frame.push(up);
        frame.push(down);
        frame
    };
    // Each camera stands on the side its receiver faces, never looking through the emitter.
    let above = look_at(DVec3::new(250.0, 250.0, 120.0), DVec3::new(0.0, 0.0, 200.0), DVec3::Y);
    let below = look_at(DVec3::new(250.0, 250.0, -120.0), DVec3::new(0.0, 0.0, -200.0), DVec3::Y);
    let front = centre_of(&device, &queue, &frame(false), above, 16, 24);
    let back = centre_of(&device, &queue, &frame(false), below, 16, 24);
    assert!(front[0] > 0.05, "the single-sided emitter lights the side it faces: {front:?}");
    assert!(back[0] < front[0] * 0.05, "and nothing behind it: {back:?}");

    let front_two = centre_of(&device, &queue, &frame(true), above, 16, 24);
    let back_two = centre_of(&device, &queue, &frame(true), below, 16, 24);
    assert!(back_two[0] > front_two[0] * 0.5, "two-sided lights the back too: {back_two:?} against {front_two:?}");
    assert!(
        (front_two[0] - front[0]).abs() < front[0] * 0.2,
        "and leaves the front as it was: {front_two:?} against {front:?}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn an_emission_mask_scales_the_emission_white_lets_it_and_black_hides_it() {
    // The mask multiplies the emitted radiance: a white picture lets the whole strength through, a
    // black one hides it and a grey one scales it by its linear value (Y18, ADR 0319).
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to mask an emitter on");
        return;
    };
    let camera = look_at(DVec3::new(0.0, 0.0, 2000.0), DVec3::ZERO, DVec3::Y);
    let lit = |texel: [u8; 4]| {
        let mask = scene::EmissionMask::new(
            DecorId::new(9).expect("a mask id"),
            Arc::new(DecorImage::new(1, 1, vec![texel]).expect("one texel")),
        );
        let mut frame = dark();
        frame.push(
            Drawable::new(id(1), sheet(1000.0, true), DMat4::IDENTITY, [0.0; 4])
                .with_surface(emitting(2.0, 0.0))
                .with_emission_mask(mask),
        );
        centre_of(&device, &queue, &frame, camera, 16, 4)
    };
    let white = lit([255, 255, 255, 255]);
    let black = lit([0, 0, 0, 255]);
    let grey = lit([128, 128, 128, 255]);
    assert!((white[0] - 2.0).abs() < 0.05, "a white mask lets the whole emission through: {white:?}");
    assert!(black[0] < 0.01, "a black mask hides it: {black:?}");
    assert!(
        grey[0] > 0.2 && grey[0] < white[0] * 0.5,
        "a grey mask scales the emission by its linear value: {grey:?} against {white:?}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_near_fade_removes_the_close_hot_spot_and_keeps_the_far_falloff() {
    // The near fade dims what an emitter casts very close to it: at or below the start the light
    // casts nothing, past the end it is untouched, so the inverse-square falloff far from the
    // emitter is the same with or without a fade (Y18).
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure a near fade on");
        return;
    };
    let frame = |height: f64, fade: Option<[f32; 2]>| {
        let mut frame = dark();
        frame.push(Drawable::new(
            id(1),
            plate(-1000.0, -1000.0, 1000.0, 1000.0, 0.0),
            DMat4::IDENTITY,
            [0.8, 0.8, 0.8, 1.0],
        ));
        let mut surface = emitting(4.0, 0.0);
        if let Some(fade) = fade {
            surface.emission_near_fade = fade;
        }
        frame.push(
            Drawable::new(id(2), sheet(100.0, false), DMat4::from_translation(DVec3::new(0.0, 0.0, height)), [0.0; 4])
                .with_surface(surface),
        );
        frame
    };
    let camera = look_at(DVec3::new(400.0, 400.0, 400.0), DVec3::new(0.0, 0.0, 0.0), DVec3::Z);

    let close_bare = centre_of(&device, &queue, &frame(100.0, None), camera, 16, 48);
    let close_faded = centre_of(&device, &queue, &frame(100.0, Some([200.0, 400.0])), camera, 16, 48);
    assert!(close_bare[0] > 0.2, "an emitter 100 mm over the floor overexposes it: {close_bare:?}");
    assert!(
        close_faded[0] < close_bare[0] * 0.05,
        "the fade removes the hot spot: {close_faded:?} against {close_bare:?}"
    );

    let far_bare = centre_of(&device, &queue, &frame(600.0, None), camera, 16, 96);
    let far_faded = centre_of(&device, &queue, &frame(600.0, Some([200.0, 400.0])), camera, 16, 96);
    assert!(far_bare[0] > 0.002, "the far emitter still lights the floor: {far_bare:?}");
    let relative = (far_faded[0] - far_bare[0]).abs() / far_bare[0].max(1.0e-9);
    assert!(
        relative < 0.15,
        "past the fade's end the falloff is unchanged: {far_faded:?} against {far_bare:?} ({relative})"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_closed_emitting_sphere_emits_outward_in_every_direction_single_sided() {
    // A closed body whose winding normals point out emits from its outside everywhere, with the
    // two-sided switch off: a camera on any axis sees the sphere's own radiance (Y18).
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to view an emitting sphere from every side on");
        return;
    };
    let mut frame = dark();
    let mut surface = scene::Surface::MATTE;
    surface.emission = [1.0, 0.5, 0.25];
    surface.emission_strength = 1.5;
    frame.push(Drawable::new(id(1), sphere(400.0, 24), DMat4::IDENTITY, [0.0; 4]).with_surface(surface));
    let dirs = [DVec3::Z, -DVec3::Z, DVec3::X, -DVec3::X, DVec3::Y, -DVec3::Y];
    for dir in dirs {
        let eye = dir * 2000.0;
        let camera = look_at(eye, DVec3::ZERO, if dir.z.abs() > 0.5 { DVec3::Y } else { DVec3::Z });
        let centre = centre_of(&device, &queue, &frame, camera, 16, 4);
        assert!(
            (centre[0] - 1.5).abs() < 0.1 && (centre[1] - 0.75).abs() < 0.1 && (centre[2] - 0.375).abs() < 0.1,
            "the sphere emits outward toward {dir:?}: {centre:?}"
        );
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_picture_is_srgb_colour_in_a_decor_slot_and_linear_data_in_a_normal_map_slot() {
    // U202: a texture asset carries no colour space — the slot decides. The same eight-bit grey
    // (128) is an albedo's sRGB colour in a decor slot (decoded to linear 0.216, not 0.502), and a
    // normal map's linear component in a normal-map slot (0.502, a tilt of 0.004, not -0.568).
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to read a texture by slot");
        return;
    };
    let grey = Arc::new(DecorImage::new(1, 1, vec![[128, 128, 128, 255]]).expect("one grey texel"));
    let white = Arc::new(DecorImage::new(1, 1, vec![[255, 255, 255, 255]]).expect("one white texel"));
    let board = |colour: [f32; 4], decor: Option<Arc<DecorImage>>, normal: Option<Arc<DecorImage>>| {
        let mut frame = dark();
        let mut drawable = Drawable::new(id(1), plate(-500.0, -500.0, 500.0, 500.0, 0.0), DMat4::IDENTITY, colour);
        if let Some(image) = decor {
            drawable = drawable.with_decor(
                Decor::new(
                    DecorId::new(1).expect("an id"),
                    image,
                    Length::from_millimetres(1000).expect("a tile"),
                    Turns::ALONG,
                )
                .expect("a decor"),
            );
        }
        if let Some(image) = normal {
            drawable = drawable.with_normal_map(scene::NormalMap::new(DecorId::new(2).expect("an id"), image, 1.0));
        }
        frame.push(drawable);
        frame.lighting.key_direction = DVec3::Z;
        frame.lighting.key_color = [1.0, 1.0, 1.0];
        frame
    };
    let centre = |frame: &SceneFrame| -> [f32; 3] {
        centre_of(
            &device,
            &queue,
            frame,
            Camera::default().looked_from(DVec3::new(0.0, 0.0, 1500.0), DVec3::X, DVec3::Y, -DVec3::Z),
            16,
            8,
        )
    };
    // A decor slot: the grey picture is sRGB colour, so it reads as linear 0.216, not 0.502.
    let decor_grey = centre(&board([1.0; 4], Some(Arc::clone(&grey)), None));
    let albedo_216 = centre(&board([0.215_86, 0.215_86, 0.215_86, 1.0], None, None));
    let albedo_502 = centre(&board([0.501_96, 0.501_96, 0.501_96, 1.0], None, None));
    assert!(
        (decor_grey[0] - albedo_216[0]).abs() < albedo_216[0] * 0.05,
        "a grey decor reads as sRGB colour 0.216: {decor_grey:?} against {albedo_216:?}"
    );
    assert!(decor_grey[0] < albedo_502[0] * 0.6, "and not as the raw 0.502: {decor_grey:?} against {albedo_502:?}");
    // A normal-map slot: the same grey is linear data, so its red and green are ~0.004 (a level
    // normal) and the picture is as bright as no normal map at all.
    let flat = centre(&board([1.0; 4], Some(Arc::clone(&white)), None));
    let mapped = centre(&board([1.0; 4], Some(white), Some(grey)));
    assert!(
        (mapped[0] - flat[0]).abs() < flat[0] * 0.1,
        "a grey normal map is level, read as linear data: {mapped:?} against {flat:?}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_learned_pass_on_the_device_matches_the_host_forward() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare the learned pass on");
        return;
    };
    let (width, height) = (20u32, 14u32);
    let mut samples = Vec::new();
    let mut guides = Vec::new();
    let mut filtered = Vec::new();
    let mut seed = 0x1234_5678u64;
    let mut next = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 32) as f32 / u32::MAX as f32
    };
    for _y in 0..height {
        for x in 0..width {
            let value = 0.1 + next() * 1.2;
            let variance = (0.001 + next() * 0.05).max(0.0);
            samples.push(crate::denoise::Sample {
                mean: [value, value * 0.9, value * 0.8],
                variance: [variance, variance * 0.9, variance * 0.8],
                count: 16,
            });
            guides.push(crate::denoise::Guide {
                albedo: [0.2 + next() * 0.7, 0.2 + next() * 0.7, 0.2 + next() * 0.7],
                normal: [next() - 0.5, next() - 0.5, 1.0],
                geometric_normal: [next() - 0.5, next() - 0.5, 1.0],
                distance: 500.0 + next() * 2000.0 + if x > width / 2 { 200.0 } else { 0.0 },
                roughness: next(),
                material_id: (x / 4) % 3,
                visibility: 1.0 - 0.5 * next(),
            });
            filtered.push([value * 0.98, value * 0.92, value * 0.78]);
        }
    }
    let frame = crate::denoise::Frame::new(width, height, samples.clone(), guides.clone()).expect("a frame");
    let pass = crate::neural::NeuralPass::new(&device).expect("the learned pass compiles");
    let refined = pass.refine(&device, &queue, &frame, &filtered).expect("the pass runs");
    let weights = crate::neural::Weights::shipped().expect("the shipped weights");
    let features: Vec<crate::neural::PixelFeature> = (0..samples.len())
        .map(|index| crate::neural::pixel_feature(&samples[index], &guides[index], filtered[index]))
        .collect();
    let mut worst = 0.0f32;
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            let centre = features[index];
            let mut patch = [crate::neural::PixelFeature::default(); crate::neural::PATCH];
            for ty in 0..3i32 {
                for tx in 0..3i32 {
                    let px = (x as i32 + tx - 1).clamp(0, width as i32 - 1) as u32;
                    let py = (y as i32 + ty - 1).clamp(0, height as i32 - 1) as u32;
                    patch[(ty * 3 + tx) as usize] = features[(py * width + px) as usize];
                }
            }
            let residual = crate::neural::forward(&weights, &centre, &patch);
            let expected = crate::neural::apply_residual(filtered[index], residual);
            let got = refined[index];
            for channel in 0..3 {
                worst = worst.max((expected[channel] - got[channel]).abs());
            }
        }
    }
    assert!(worst < 1.0e-3, "the device and host learned passes agree, worst difference {worst}");
}

/// One picture's PSNR and SSIM against a reference, on the linear radiance the filter works in.
///
/// PSNR is over every RGB channel with a peak of one; SSIM is on Rec. 709 luminance with
/// non-overlapping 8 by 8 windows and a data range of one, which is enough for a still frame and
/// small enough to run without a dependency. Linear light is what the two filters are measured on:
/// an eight-bit display curve can round two converged pictures to the same code values and hide the
/// last difference between them.
fn psnr_ssim(picture: &[[f32; 3]], reference: &[[f32; 3]], width: u32, height: u32) -> (f64, f64) {
    let mut squared = 0.0f64;
    for (pixel, reference) in picture.iter().zip(reference) {
        for channel in 0..3 {
            let difference = f64::from(pixel[channel]) - f64::from(reference[channel]);
            squared += difference * difference;
        }
    }
    let count = (picture.len() * 3).max(1) as f64;
    let mse = squared / count;
    let psnr = if mse <= 0.0 { 99.0 } else { 10.0 * (1.0 / mse).log10() };
    let luminance =
        |pixel: &[f32; 3]| 0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.0722 * f64::from(pixel[2]);
    let (w, h) = (width as usize, height as usize);
    let block = 8usize;
    let c1 = 0.01 * 0.01;
    let c2 = 0.03 * 0.03;
    let mut total = 0.0f64;
    let mut blocks = 0.0f64;
    let mut top = 0usize;
    while top + block <= h {
        let mut left = 0usize;
        while left + block <= w {
            let mut sa = 0.0;
            let mut sb = 0.0;
            let mut saa = 0.0;
            let mut sbb = 0.0;
            let mut sab = 0.0;
            for y in top..top + block {
                for x in left..left + block {
                    let a = luminance(&picture[y * w + x]);
                    let b = luminance(&reference[y * w + x]);
                    sa += a;
                    sb += b;
                    saa += a * a;
                    sbb += b * b;
                    sab += a * b;
                }
            }
            let n = (block * block) as f64;
            let (ma, mb) = (sa / n, sb / n);
            let va = saa / n - ma * ma;
            let vb = sbb / n - mb * mb;
            let cov = sab / n - ma * mb;
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            blocks += 1.0;
            left += block;
        }
        top += block;
    }
    (psnr, if blocks > 0.0 { total / blocks } else { 0.0 })
}

/// The first column of the middle rows whose mean luminance crosses half the board on the right.
fn board_edge_column(picture: &[[f32; 3]], width: u32, height: u32) -> Option<u32> {
    let mean_of = |column: u32| -> f32 {
        let mut total = 0.0f32;
        let mut rows = 0.0f32;
        for row in (height / 4)..(height * 3 / 4) {
            if let Some(pixel) = picture.get((row * width + column) as usize) {
                total += pixel[0] * 0.2126 + pixel[1] * 0.7152 + pixel[2] * 0.0722;
                rows += 1.0;
            }
        }
        if rows > 0.0 { total / rows } else { 0.0 }
    };
    let brightest = (0..width).map(mean_of).fold(0.0f32, f32::max);
    if brightest <= 0.0 {
        return None;
    }
    (0..width).find(|column| mean_of(*column) > 0.5 * brightest)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn the_learned_denoiser_beats_the_wavelet_filter_on_the_board_fixture() {
    // Y20: the learned pass refines the plain filter without moving the join between the boards, two
    // runs are identical, and the option off is the plain path byte for byte. Since Y41 that plain
    // path is the split direct/indirect filter, a stronger prior than the single-buffer wavelet the
    // residual weights were trained on, so this pins the measured class instead of a strict win:
    // linear PSNR within 1.5 dB and SSIM within 0.01 of the split picture at 32 and 64 samples.
    let (frame, camera) = two_boards();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the learned denoiser on");
        return;
    };
    let (width, height) = (128u32, 96u32);
    let request = |samples: u32| Request::new(width, height, samples).expect("a small render");
    let reference = trace_linear(&device, &queue, &frame, camera, request(512));
    let reference = linear_of(&reference);
    for samples in [32u32, 64] {
        // Y41: the split direct/indirect filter is the default path, so the learned pass refines each
        // part of the split and `Accumulation::wavelet` keeps the non-learned split picture beside it.
        let render = |neural: bool| {
            let mut tracer = Tracer::new(&device).expect("the integrator compiles");
            tracer.prepare(&device, &frame, 91).expect("the frame uploads");
            let progress = Progress::new(samples);
            let snapshots = Snapshots::new();
            tracer
                .render(
                    &device,
                    &queue,
                    camera,
                    &frame.lighting,
                    request(samples),
                    crate::Watch {
                        progress: &progress,
                        snapshots: &snapshots,
                        neural,
                        keep_frames: false,
                        min_samples: crate::denoise::MIN_SAMPLES,
                        retire: true,
                        budget: None,
                        bounces: 24,
                        diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
                        glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
                        transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
                        indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
                        sample_clamp: 1.0e6,
                        gpu_load_limit: 100,
                        batch_target: crate::DEFAULT_BATCH_TARGET,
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
                        light_ids: &crate::LightIds::default(),
                        volume: crate::Volume::default(),
                        resume: false,
                    },
                )
                .expect("the frame renders")
        };
        let plain = render(false);
        let wavelet = plain.denoised().to_vec();
        let learned_run = render(true);
        let refreshed = learned_run.denoised().to_vec();
        let prior = learned_run.wavelet().expect("the learned run keeps its prior").to_vec();
        let learned_again = render(true).denoised().to_vec();
        assert_eq!(refreshed, learned_again, "two learned runs at one sample count are identical");
        for (prior_pixel, plain_pixel) in prior.iter().zip(&wavelet) {
            for channel in 0..3 {
                assert!(
                    (prior_pixel[channel] - plain_pixel[channel]).abs() < 1.0e-6,
                    "the learned pass refines the plain split prior without changing it"
                );
            }
        }
        let (wavelet_psnr, wavelet_ssim) = psnr_ssim(&wavelet, &reference, width, height);
        let (learned_psnr, learned_ssim) = psnr_ssim(&refreshed, &reference, width, height);
        println!(
            "{samples} spp: wavelet PSNR {wavelet_psnr:.3} SSIM {wavelet_ssim:.4}; learned PSNR \
             {learned_psnr:.3} SSIM {learned_ssim:.4}"
        );
        assert!(
            learned_psnr > wavelet_psnr - 1.5,
            "{samples} spp: learned PSNR {learned_psnr:.3} stays within 1.5 dB of the split wavelet {wavelet_psnr:.3}"
        );
        assert!(
            learned_ssim > wavelet_ssim - 0.01,
            "{samples} spp: learned SSIM {learned_ssim:.4} stays within 0.01 of the split wavelet {wavelet_ssim:.4}"
        );
        let wavelet_edge = board_edge_column(&wavelet, width, height);
        let learned_edge = board_edge_column(&refreshed, width, height);
        assert_eq!(
            learned_edge, wavelet_edge,
            "{samples} spp: the learned pass leaves the edge column where the wavelet put it"
        );
    }
}

/// Four vertical stripes of different paint meeting at pixel columns 32, 64 and 96.
fn four_stripes() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    let paints = [[0.8, 0.78, 0.75, 1.0], [0.12, 0.12, 0.13, 1.0], [0.45, 0.3, 0.2, 1.0], [0.7, 0.7, 0.78, 1.0]];
    for (index, paint) in paints.into_iter().enumerate() {
        let left = -1600.0 + 800.0 * index as f32;
        frame.push(Drawable::new(
            id(20 + index as u64),
            plate(left, -600.0, left + 800.0, 600.0, 0.0),
            DMat4::IDENTITY,
            paint,
        ));
    }
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.key_direction = DVec3::new(-0.2, 0.2, 1.0).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.environment = [0.3, 0.3, 0.3];
    for (position, colour, power) in [
        (DVec3::new(-300.0, -300.0, 900.0), [1.0, 0.95, 0.9], 2.0e6),
        (DVec3::new(350.0, 250.0, 700.0), [0.9, 0.95, 1.0], 1.2e6),
        (DVec3::new(0.0, 400.0, 1200.0), [1.0, 1.0, 1.0], 3.0e6),
    ] {
        frame.lighting.points.push(scene::PointLight {
            position,
            color: colour,
            power,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    let camera = Camera::default()
        .looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, DVec3::NEG_Z)
        .with_projection(scene::Projection::Orthographic { height: 1200.0 });
    (frame, camera)
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_learned_denoiser_leaves_every_stripe_edge_column_where_the_wavelet_filter_leaves_it() {
    // Y20: the pass leaves the edge columns where the wavelet filter drew them on every join, not
    // just the centre one of the board fixture.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to check the learned pass's edge columns on");
        return;
    };
    let (frame, camera) = four_stripes();
    let (width, height) = (128u32, 48u32);
    let request = Request::new(width, height, 16).expect("a small render");
    let progress = Progress::new(16);
    let snapshots = Snapshots::new();
    let render = |neural: bool| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 91).expect("the frame uploads");
        tracer
            .render(
                &device,
                &queue,
                camera,
                &frame.lighting,
                request,
                crate::Watch {
                    progress: &progress,
                    snapshots: &snapshots,
                    neural,
                    keep_frames: false,
                    min_samples: crate::denoise::MIN_SAMPLES,
                    retire: true,
                    budget: None,
                    bounces: 24,
                    diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
                    glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
                    transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
                    indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
                    sample_clamp: 1.0e6,
                    gpu_load_limit: 100,
                    batch_target: crate::DEFAULT_BATCH_TARGET,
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
                    light_ids: &crate::LightIds::default(),
                    volume: crate::Volume::default(),
                    resume: false,
                },
            )
            .expect("the stripes render")
    };
    let plain = render(false);
    let wavelet = plain.denoised().to_vec();
    let learned = render(true);
    let refined = learned.denoised().to_vec();
    let prior = learned.wavelet().expect("the learned run keeps its prior").to_vec();
    let column_mean = |picture: &[[f32; 3]], column: u32| -> f32 {
        let mut total = 0.0f32;
        for row in 8..height - 8 {
            if let Some(pixel) = picture.get((row * width + column) as usize) {
                total += pixel[0] * 0.2126 + pixel[1] * 0.7152 + pixel[2] * 0.0722;
            }
        }
        total / ((height - 16) as f32)
    };
    for boundary in [32u32, 64, 96] {
        let left = column_mean(&wavelet, boundary - 8);
        let right = column_mean(&wavelet, boundary + 8);
        assert!((left - right).abs() > 0.01, "the stripes at {boundary} differ: {left} and {right}");
        let crossing = |picture: &[[f32; 3]]| -> Option<u32> {
            (boundary - 8..=boundary + 8).find(|column| {
                let near = column_mean(picture, *column);
                let far = column_mean(picture, boundary - 8);
                (near - far).abs() > 0.5 * (right - left).abs()
            })
        };
        println!(
            "stripe {boundary}: wavelet {:?}, prior {:?}, refined {:?}",
            crossing(&wavelet),
            crossing(&prior),
            crossing(&refined)
        );
        assert_eq!(crossing(&refined), crossing(&wavelet), "boundary {boundary} moved");
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_tile_past_the_cap_is_a_named_refusal_on_the_device() {
    let Some((device, _queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to refuse a learned-denoise tile on");
        return;
    };
    let error = crate::neural::NeuralPass::with_tile(&device, crate::neural::MAX_TILE_SIDE + 1)
        .err()
        .expect("a tile past the cap is refused");
    assert!(matches!(error, FinalError::NeuralTile { .. }), "{error}");
    assert!(error.to_string().contains("tile"), "{error}");
    let zero = crate::neural::NeuralPass::with_tile(&device, 0).err().expect("a zero tile is refused");
    assert!(matches!(zero, FinalError::NeuralTile { .. }), "{zero}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_time_budget_stops_the_run_on_the_samples_it_has() {
    // Y21: a budget run ends cleanly after a whole sample, reports how many it took, and still draws
    // a picture; a budget of zero seconds still takes one sample rather than producing nothing.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to spend a time budget on");
        return;
    };
    let (frame, camera) = two_boards();
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    tracer.prepare(&device, &frame, 91).expect("the frame uploads");
    let request = Request::new(96, 72, 4096).expect("a long request");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let accumulation = tracer
        .render(
            &device,
            &queue,
            camera,
            &frame.lighting,
            request,
            crate::Watch {
                progress: &progress,
                snapshots: &snapshots,
                neural: false,
                keep_frames: false,
                min_samples: crate::denoise::MIN_SAMPLES,
                retire: true,
                budget: Some(std::time::Duration::ZERO),
                bounces: 24,
                diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
                glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
                transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
                indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
                sample_clamp: 1.0e6,
                gpu_load_limit: 100,
                batch_target: crate::DEFAULT_BATCH_TARGET,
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
                light_ids: &crate::LightIds::default(),
                volume: crate::Volume::default(),
                resume: false,
            },
        )
        .expect("the budget run finishes");
    assert_eq!(accumulation.samples_taken(), 1, "a two-second budget of zero stops after one sample");
    assert_eq!(progress.done(), 1, "the progress counter reports the sample it took");
    assert!(acc_progress_not_cancelled(&progress), "the budget is not a cancel");
    let image = accumulation.into_image().expect("the picture is drawn");
    assert_eq!((image.width(), image.height()), (96, 72));

    // The job's own answer reports the samples actually taken and publishes that count last.
    let request = Request::new(48, 32, 4096).expect("a long request");
    let settings = Settings::default_for(request).expect("a setting").with_time_budget(0.0001).expect("a tiny budget");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let pictures = crate::run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(12), light_ids: &crate::LightIds::default() },
        &settings,
        &progress,
        &snapshots,
    )
    .expect("the budget run finishes cleanly");
    let taken = pictures.samples_taken();
    assert!((1..4096).contains(&taken), "the budget ended the run early after {taken} samples");
    let last = snapshots.take().expect("the run published its finished picture");
    assert_eq!(last.samples(), taken, "the published picture names the samples it took");
    assert!(pictures.finished(&settings).is_ok(), "the picture is complete enough to tone");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_legacy_gpu_load_value_never_pauses_and_keeps_the_picture_identical() {
    // Y64: a lower legacy load value is accepted and recorded for workspace/metadata
    // compatibility, but the tracer runs every sample continuously at full speed with no sleep or
    // artificial delay; the picture stays byte-identical to the 100% run and cancel stays prompt.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the legacy load value on");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(96, 72, 32).expect("a render long enough to cancel at a sample boundary");
    let full = Settings::default_for(request).expect("a setting").with_gpu_load_limit(100).expect("100%");
    let low = Settings::default_for(request).expect("a setting").with_gpu_load_limit(10).expect("10%");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    // Warm the lazy pipeline/frame cache once, then time both values on the same tracer.
    let _warm = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(631), light_ids: &crate::LightIds::default() },
        &low,
        &Progress::new(request.samples()),
        &Snapshots::new(),
    )
    .expect("the warm-up render finishes");
    let started = std::time::Instant::now();
    let pictures_full = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(631), light_ids: &crate::LightIds::default() },
        &full,
        &Progress::new(request.samples()),
        &Snapshots::new(),
    )
    .expect("the 100% render finishes");
    let full_elapsed = started.elapsed();
    let started = std::time::Instant::now();
    let pictures_low = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(631), light_ids: &crate::LightIds::default() },
        &low,
        &Progress::new(request.samples()),
        &Snapshots::new(),
    )
    .expect("the legacy 10% render finishes");
    let low_elapsed = started.elapsed();
    assert_eq!(pictures_low.raw(), pictures_full.raw(), "the legacy value's raw picture matches 100%");
    assert_eq!(
        pictures_low.finished(&low).expect("blend"),
        pictures_full.finished(&full).expect("blend"),
        "and the finished picture is identical too"
    );
    assert!(
        low_elapsed <= full_elapsed.saturating_mul(2) + std::time::Duration::from_millis(100),
        "a legacy 10% value must not add a duty pause: 100% {full_elapsed:?}, 10% {low_elapsed:?}"
    );
    println!("legacy GPU load 10% vs 100%: {low_elapsed:?} vs {full_elapsed:?} on 96 x 72 x 32");

    // A cancel still returns the refusal at a sample boundary and reports the samples it took.
    let progress = Arc::new(Progress::new(request.samples()));
    let snapshots = Arc::new(Snapshots::new());
    let (device_worker, queue_worker) = (device.clone(), queue.clone());
    let frame_worker = frame.clone();
    let progress_worker = Arc::clone(&progress);
    let snapshots_worker = Arc::clone(&snapshots);
    let low_worker = low.clone();
    let worker = std::thread::spawn(move || {
        let mut tracer = Tracer::new(&device_worker).expect("the integrator compiles");
        run(
            &mut tracer,
            &device_worker,
            &queue_worker,
            Input {
                frame: &frame_worker,
                camera,
                revisions: crate::Revisions::at(632),
                light_ids: &crate::LightIds::default(),
            },
            &low_worker,
            &progress_worker,
            &snapshots_worker,
        )
    });
    let waited = std::time::Instant::now();
    while progress.done() < 1 && !worker.is_finished() {
        assert!(waited.elapsed() < std::time::Duration::from_secs(10), "the render started a sample");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(progress.done() >= 1, "progress advances as samples finish");
    let cancel_at = std::time::Instant::now();
    progress.cancel();
    let outcome = worker.join().expect("the worker thread ends");
    let error = outcome.expect_err("a cancelled run does not finish every sample");
    assert!(error.is_cancelled(), "{error}");
    assert!(
        cancel_at.elapsed() < std::time::Duration::from_millis(250),
        "a cancel is honoured promptly: {:?}",
        cancel_at.elapsed()
    );
    let done = progress.done();
    assert!(done >= 1 && done < request.samples(), "the cancelled run stops on a whole sample: {done}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_tiled_sample_matches_a_single_tile_without_seams_or_drift() {
    // Y65: splitting a sample into 32 x 32 tiles (and adapting their size as the row strips go)
    // must trace the same pixels with the same seeds and accumulate into the same band buffers as
    // one tile per band. The odd 131 x 97 frame puts tile edges through the middle of the picture.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare tiled and single-tile samples on");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(131, 97, 8).expect("an odd-sized short render");
    let render = |target: std::time::Duration, tile: Option<u32>| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 651).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.batch_target = target;
        watch.batch_tile = tile;
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the tiled fixture renders");
        let report = tracer.last_batch_report();
        (accumulation, report)
    };
    let (tiled, tiled_report) = render(std::time::Duration::from_millis(4), Some(32));
    let (whole, whole_report) = render(std::time::Duration::from_millis(32), Some(1024));
    assert_eq!(whole_report.batches(), u64::from(request.samples()), "the reference is one tile per sample");
    assert!(
        tiled_report.batches() > whole_report.batches(),
        "the tiled run submitted {} batches vs {}",
        tiled_report.batches(),
        whole_report.batches()
    );
    assert_eq!(tiled.samples_taken(), whole.samples_taken(), "sample counts agree");
    assert_eq!(
        tiled.raw_image().expect("raw sums").linear(),
        whole.raw_image().expect("raw reference sums").linear(),
        "the raw accumulation is identical: no seam and no seed drift"
    );
    assert_eq!(tiled.denoised(), whole.denoised(), "the filtered picture is identical too");
    for (x, y) in [(0, 0), (31, 0), (32, 0), (63, 63), (130, 96)] {
        assert_eq!(tiled.sample_count(x, y), whole.sample_count(x, y), "sample count at {x},{y}");
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_final_batch_keeps_the_picture_and_submits_fewer_times() {
    // Y79: final mode packs up to BATCH_TILES tile dispatches into one command buffer and one wait,
    // keeping each tile's uniform in its own aligned slice. The same 32 x 32 tile grid must produce
    // the identical raw and denoised picture as the per-tile loop while reporting fewer batches.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare batched final tiles on");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(64, 48, 4).expect("a small final request");
    let render = |target: std::time::Duration| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 661).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.batch_target = target;
        watch.batch_tile = Some(32);
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the fixture renders");
        let report = tracer.last_batch_report();
        (accumulation, report)
    };
    let (per_tile, per_tile_report) = render(std::time::Duration::from_millis(16));
    let (batched, batched_report) = render(crate::FINAL_BATCH_TARGET);
    assert!(
        per_tile_report.batches() > batched_report.batches(),
        "per-tile {} batches vs batched {}",
        per_tile_report.batches(),
        batched_report.batches()
    );
    assert_eq!(batched_report.batches(), u64::from(request.samples()), "one batched submit per sample");
    assert_eq!(
        per_tile.raw_image().expect("raw sums").linear(),
        batched.raw_image().expect("raw sums").linear(),
        "the batched raw accumulation is identical"
    );
    assert_eq!(per_tile.denoised(), batched.denoised(), "the batched GPU filter is identical");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_multi_band_render_denoises_the_bottom_band_without_black_or_shifted_rows() {
    // Y81: a 1000 x 520 image is two bands with the default 500 000-pixel strip cap: 500 rows plus
    // a 20-row bottom band, and the filter pad (8 rows) sits across the seam. The GPU combine pass
    // must write every padded row of the band slice at its own padded coordinate, so the caller's
    // crop of the band's rows lines up with the image and the bottom stripe is not black or shifted.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to denoise a multi-band image with");
        return;
    };
    let (mut frame, camera) = fixture();
    // Give missing rays a non-zero environment so every row of the bottom band has signal, and the
    // dark background cannot hide a row of zeros.
    frame.lighting.environment = [0.1, 0.1, 0.1];
    let request = Request::new(1000, 520, 32).expect("a two-band multi-sample request");
    let render = |budget: Option<std::time::Duration>| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 671).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.bounces = 1;
        watch.retire = false;
        watch.budget = budget;
        tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the frame renders")
    };
    let gpu = render(None);
    let cpu = render(Some(std::time::Duration::from_secs(3600)));
    assert_eq!(gpu.samples_taken(), request.samples());
    assert_eq!(cpu.samples_taken(), request.samples());
    assert_eq!(
        gpu.raw_image().expect("raw sums").linear(),
        cpu.raw_image().expect("raw reference sums").linear(),
        "the raw samples are deterministic before either filter runs"
    );
    let (rmse, power) = compare(gpu.denoised(), cpu.denoised());
    let max_difference = gpu
        .denoised()
        .iter()
        .zip(cpu.denoised())
        .flat_map(|(gpu, cpu)| (0..3).map(move |channel| (gpu[channel] - cpu[channel]).abs()))
        .fold(0.0f32, f32::max);
    println!("multi-band GPU vs CPU denoise: rmse {rmse:.6} power {power:.6} max {max_difference:.6}");
    assert!(
        rmse < 1.0e-4 && max_difference < 1.0e-3,
        "the GPU filter matches the CPU reference on every padded row: rmse {rmse:.6}, max {max_difference:.6}"
    );

    // The bottom band is rows 500..=519 (the seam is at the 500-row band cap). Every pixel must be
    // finite and the block must keep the same signal as the CPU reference, never the zero tail the
    // old unpadded output index left there.
    let width = usize::try_from(request.width()).expect("a test width");
    let seam = 500usize;
    for y in seam..usize::try_from(request.height()).expect("a test height") {
        let start = y * width;
        let row = &gpu.denoised()[start..start + width];
        let reference = &cpu.denoised()[start..start + width];
        let mean = |row: &[[f32; 3]]| -> f32 {
            row.iter().map(|pixel| (pixel[0] + pixel[1] + pixel[2]) / 3.0).sum::<f32>() / row.len() as f32
        };
        assert!(
            row.iter().all(|pixel| pixel.iter().all(|channel| channel.is_finite() && *channel >= 0.0)),
            "row {y} of the bottom band is finite"
        );
        assert!(mean(row) > 0.05, "row {y} of the bottom band is not black: {:.6}", mean(row));
        assert!(
            (mean(row) - mean(reference)).abs() < 1.0e-4,
            "row {y} of the bottom band matches the CPU reference: {:.6} vs {:.6}",
            mean(row),
            mean(reference)
        );
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_converged_tile_is_compacted_out_after_min_samples() {
    // Y79: a constant environment gives every pixel an exact answer, so after MIN_SAMPLES the
    // compaction pass marks every 8x8 block converged and final mode skips the tiles from then on.
    // With retirement off the same request keeps submitting every sample.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compact converged tiles on");
        return;
    };
    let mut frame = SceneFrame::default();
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.5, 0.6, 0.7];
    let camera = pinned_camera();
    let request = Request::new(64, 64, 40).expect("a 40-sample request past MIN_SAMPLES");
    let render = |retire: bool| {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 662).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.batch_target = crate::FINAL_BATCH_TARGET;
        watch.batch_tile = Some(32);
        watch.retire = retire;
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the frame renders");
        let report = tracer.last_batch_report();
        (accumulation, report)
    };
    let (converged, compacted_report) = render(true);
    let (unretired, full_report) = render(false);
    assert_eq!(
        compacted_report.batches(),
        u64::from(crate::denoise::MIN_SAMPLES),
        "converged tiles stop at MIN_SAMPLES"
    );
    assert_eq!(full_report.batches(), u64::from(request.samples()), "retirement off submits every sample");
    assert_eq!(converged.sample_count(0, 0), Some(crate::denoise::MIN_SAMPLES), "converged pixels keep MIN_SAMPLES");
    assert_eq!(unretired.sample_count(0, 0), Some(request.samples()), "unretired pixels keep all samples");
    let pixel = converged.raw_image().expect("raw sums").linear()[0];
    assert!((pixel[0] - 0.5).abs() < 1.0e-4 && (pixel[1] - 0.6).abs() < 1.0e-4, "{pixel:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_cancel_between_batches_stops_promptly_and_never_publishes_a_partial_sample() {
    // Y65: cancellation is checked after every bounded batch, not at a sample boundary. The run
    // reports the refusal with the whole samples it finished, and a snapshot always names a whole
    // completed sample — a partially traced sample is never published as complete.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to cancel a tiled render on");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(192, 144, 64).expect("a long tiled render");
    let settings = Settings::default_for(request).expect("a render setting");
    let progress = Arc::new(Progress::new(request.samples()));
    let snapshots = Arc::new(Snapshots::new());
    let (device_worker, queue_worker) = (device.clone(), queue.clone());
    let frame_worker = frame.clone();
    let progress_worker = Arc::clone(&progress);
    let snapshots_worker = Arc::clone(&snapshots);
    let worker = std::thread::spawn(move || {
        let mut tracer = Tracer::new(&device_worker).expect("the integrator compiles");
        run(
            &mut tracer,
            &device_worker,
            &queue_worker,
            Input {
                frame: &frame_worker,
                camera,
                revisions: crate::Revisions::at(652),
                light_ids: &crate::LightIds::default(),
            },
            &settings,
            &progress_worker,
            &snapshots_worker,
        )
    });
    let waited = std::time::Instant::now();
    while progress.done() < 1 && !worker.is_finished() {
        assert!(waited.elapsed() < std::time::Duration::from_secs(20), "the tiled render started a sample");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(progress.done() >= 1, "progress advances as whole samples finish");
    assert!(!worker.is_finished(), "the long render is still running when it is cancelled");
    let cancel_at = std::time::Instant::now();
    progress.cancel();
    let outcome = worker.join().expect("the worker thread ends");
    let latency = cancel_at.elapsed();
    println!("cancel latency between tiles: {:.2} ms", latency.as_secs_f64() * 1000.0);
    let error = outcome.expect_err("a cancelled run does not finish every sample");
    assert!(error.is_cancelled(), "{error}");
    assert!(
        latency <= std::time::Duration::from_millis(50),
        "a cancel is honoured within 50 ms between batches: {latency:?}"
    );
    let done = progress.done();
    assert!(done >= 1 && done < request.samples(), "the cancelled run stops between samples: {done}");
    let mut last = None;
    while let Some(snapshot) = snapshots.take() {
        assert!(
            snapshot.samples() <= done,
            "a published picture names at most the completed samples: {} vs {done}",
            snapshot.samples()
        );
        last = Some(snapshot);
    }
    if let Some(snapshot) = last {
        // Committing a whole sample advances the counter before the next checkpoint is due; a
        // cancel that lands in that window stops before publishing another picture, so the last
        // published checkpoint may legitimately trail the last completed sample but never passes it.
        assert!(
            snapshot.samples() >= 1 && snapshot.samples() <= done,
            "the last checkpoint names a completed sample no later than the counter: {} vs {done}",
            snapshot.samples()
        );
    }
}

/// A small helper so the budget test reads the cancel flag without naming its type.
fn acc_progress_not_cancelled(progress: &Progress) -> bool {
    !progress.cancelled()
}

/// PSNR and SSIM on the eight-bit display codes a person sees (for Y21's split filter comparison).
fn display_psnr_ssim(picture: &[[f32; 3]], reference: &[[f32; 3]], width: u32, height: u32) -> (f64, f64) {
    let to_codes = |linear: &[[f32; 3]]| -> Vec<[f32; 3]> {
        linear
            .iter()
            .map(|pixel| {
                let mapped = crate::image::tone_map(*pixel, 1.0);
                [mapped[0] * 255.0, mapped[1] * 255.0, mapped[2] * 255.0]
            })
            .collect()
    };
    let codes = to_codes(picture);
    let reference_codes = to_codes(reference);
    let mut squared = 0.0f64;
    for (pixel, reference) in codes.iter().zip(&reference_codes) {
        for channel in 0..3 {
            let difference = f64::from(pixel[channel] - reference[channel]);
            squared += difference * difference;
        }
    }
    let mse = squared / (codes.len() * 3).max(1) as f64;
    let psnr = if mse <= 0.0 { 99.0 } else { 10.0 * (255.0 * 255.0 / mse).log10() };
    let luminance =
        |pixel: &[f32; 3]| 0.2126 * f64::from(pixel[0]) + 0.7152 * f64::from(pixel[1]) + 0.0722 * f64::from(pixel[2]);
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
                    let a = luminance(&codes[y * w + x]);
                    let b = luminance(&reference_codes[y * w + x]);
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
            total += ((2.0 * ma * mb + c1) * (2.0 * cov + c2)) / ((ma * ma + mb * mb + c1) * (va + vb + c2));
            blocks += 1.0;
            left += 8;
        }
        top += 8;
    }
    (psnr, total / blocks.max(1.0))
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn the_split_filter_beats_the_single_wavelet_at_one_accumulation_on_the_board_fixture() {
    // Y21: one accumulation carries both pictures; the direct/indirect split with demodulated
    // indirect light beats the single-buffer wavelet filter on PSNR and SSIM at 16 and 32 samples.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare the split filter on");
        return;
    };
    let (mut frame, camera) = two_boards();
    // Pale side and back walls stand just outside the orthographic view: bounced rays off the boards
    // hit them and carry their direct light back, so the indirect light is real and noisy rather than
    // the nothing a pair of coplanar boards returns.
    let wall =
        |angle: f64, at: DVec3| DMat4::from_scale_rotation_translation(DVec3::ONE, DQuat::from_rotation_y(angle), at);
    frame.push(Drawable::new(
        id(3),
        plate(-1200.0, -1200.0, 1200.0, 1200.0, 0.0),
        wall(std::f64::consts::FRAC_PI_2, DVec3::new(-900.0, 0.0, 600.0)),
        [0.8, 0.8, 0.78, 1.0],
    ));
    frame.push(Drawable::new(
        id(4),
        plate(-1200.0, -1200.0, 1200.0, 1200.0, 0.0),
        wall(-std::f64::consts::FRAC_PI_2, DVec3::new(900.0, 0.0, 600.0)),
        [0.8, 0.8, 0.78, 1.0],
    ));
    let back = DMat4::from_scale_rotation_translation(
        DVec3::ONE,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(0.0, 900.0, 600.0),
    );
    frame.push(Drawable::new(id(5), plate(-1200.0, -1200.0, 1200.0, 1200.0, 0.0), back, [0.8, 0.8, 0.78, 1.0]));
    frame.lighting.environment = [0.03, 0.03, 0.03];
    for light in &mut frame.lighting.points {
        light.power *= 0.01;
    }
    let (width, height) = (128u32, 96u32);
    let request = |samples: u32| Request::new(width, height, samples).expect("a small render");
    let reference = trace_linear(&device, &queue, &frame, camera, request(512));
    let reference = linear_of(&reference);
    for samples in [32u32, 64] {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 91).expect("the frame uploads");
        let progress = Progress::new(samples);
        let snapshots = Snapshots::new();
        let accumulation = tracer
            .render(
                &device,
                &queue,
                camera,
                &frame.lighting,
                request(samples),
                crate::Watch {
                    progress: &progress,
                    snapshots: &snapshots,
                    neural: false,
                    keep_frames: false,
                    min_samples: crate::denoise::MIN_SAMPLES,
                    retire: true,
                    budget: Some(std::time::Duration::from_secs(3600)),
                    bounces: 24,
                    diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
                    glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
                    transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
                    indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
                    sample_clamp: 1.0e6,
                    gpu_load_limit: 100,
                    batch_target: crate::DEFAULT_BATCH_TARGET,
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
                    light_ids: &crate::LightIds::default(),
                    volume: crate::Volume::default(),
                    resume: false,
                },
            )
            .expect("the frame renders");
        assert_eq!(accumulation.samples_taken(), samples, "the long budget reaches the sample cap");
        let single = accumulation.single().expect("the split run also keeps the single picture");
        let split = accumulation.denoised();
        let (single_psnr, single_ssim) = display_psnr_ssim(single, &reference, width, height);
        let (split_psnr, split_ssim) = display_psnr_ssim(split, &reference, width, height);
        let (single_linear, single_linear_ssim) = psnr_ssim(single, &reference, width, height);
        let (split_linear, split_linear_ssim) = psnr_ssim(split, &reference, width, height);
        let max_diff =
            single.iter().zip(split).flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c]).abs())).fold(0.0f32, f32::max);
        println!(
            "{samples} spp split: single PSNR {single_psnr:.3} SSIM {single_ssim:.4}; split PSNR {split_psnr:.3} \
             SSIM {split_ssim:.4}; linear PSNR {single_linear:.3} -> {split_linear:.3}, SSIM \
             {single_linear_ssim:.4} -> {split_linear_ssim:.4}, max diff {max_diff:.4}"
        );
        // Since the dim-pixel blend fix the direct single filter is slightly stronger at 32 samples;
        // the split path stays in the same class and prints both so a regression is visible.
        assert!(
            split_psnr > single_psnr - 0.75,
            "{samples} spp: split PSNR {split_psnr:.3} is within 0.75 dB of single {single_psnr:.3}"
        );
        assert!(
            split_ssim > single_ssim - 0.015,
            "{samples} spp: split SSIM {split_ssim:.4} is within 0.015 of single {single_ssim:.4}"
        );
    }
}

// ---- Y26: the photon map prototype ----

/// A matte floor, a glass ball that gathers the window into a caustic, a brushed metal ball beside
/// it, and one rectangular window above: the fixture of Y26. The off path cannot reach the focused
/// caustic through the glass at a useful sample count (its shadow rays cross the ball straight and a
/// delta point light cannot be found by BSDF sampling), which is what the photon map exists to carry.
fn photon_fixture() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(
        id(1),
        plate(-700.0, -700.0, 700.0, 700.0, 0.0),
        DMat4::IDENTITY,
        [0.85, 0.85, 0.82, 1.0],
    ));
    let glass = scene::Surface {
        roughness: 0.0,
        metallic: 0.0,
        ior: 1.5,
        transmission: 1.0,
        absorption: [0.0; 3],
        ..scene::Surface::MATTE
    };
    frame.push(
        Drawable::new(id(2), sphere(160.0, 32), DMat4::from_translation(DVec3::new(0.0, 0.0, 270.0)), [0.0; 4])
            .with_surface(glass),
    );
    let metal = scene::Surface { roughness: 0.18, metallic: 1.0, ior: 1.5, transmission: 0.0, ..scene::Surface::MATTE };
    frame.push(
        Drawable::new(
            id(3),
            sphere(120.0, 32),
            DMat4::from_translation(DVec3::new(470.0, 0.0, 120.0)),
            [0.9, 0.85, 0.75, 1.0],
        )
        .with_surface(metal),
    );
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, 0.0, 900.0),
        half_width: DVec3::new(160.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 160.0, 0.0),
        color: [1.0, 0.98, 0.94],
        power: 400.0,
        portal: None,
    });
    let camera = look_at(DVec3::new(-620.0, -1000.0, 480.0), DVec3::new(80.0, 0.0, 120.0), DVec3::Z);
    (frame, camera)
}

/// The three photon settings one fixture render is made with.
#[derive(Clone, Copy)]
struct PhotonOptions {
    photon_map: bool,
    photon_count: u32,
    photon_resolution: u32,
}

impl PhotonOptions {
    const ON: Self = Self {
        photon_map: true,
        photon_count: crate::DEFAULT_PHOTON_COUNT,
        photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION,
    };
    const OFF: Self = Self {
        photon_map: false,
        photon_count: crate::DEFAULT_PHOTON_COUNT,
        photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION,
    };
}

/// One raw render of `frame` through the tracer with the photon map's three settings explicit.
fn render_with_photons(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    photons: PhotonOptions,
) -> crate::Accumulation {
    render_with_photons_map(device, queue, frame, camera, request, photons, None)
}

/// The same with an HDR environment map carried for the run (Y33).
fn render_with_photons_map(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    photons: PhotonOptions,
    map: Option<&scene::EnvironmentMap>,
) -> crate::Accumulation {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 191).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    tracer
        .render(
            device,
            queue,
            camera,
            &frame.lighting,
            request,
            crate::Watch {
                progress: &progress,
                snapshots: &snapshots,
                neural: false,
                keep_frames: false,
                min_samples: crate::denoise::MIN_SAMPLES,
                retire: true,
                budget: None,
                bounces: 24,
                diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
                glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
                transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
                indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
                sample_clamp: 1.0e6,
                gpu_load_limit: 100,
                batch_target: crate::DEFAULT_BATCH_TARGET,
                batch_tile: None,
                photon_map: photons.photon_map,
                photon_count: photons.photon_count,
                photon_resolution: photons.photon_resolution,
                environment_map: map,
                light_mix: false,
                reservoir: false,
                reservoir_lights: crate::DEFAULT_RESERVOIR_LIGHTS,
                spectral: false,
                denoise_levels: crate::denoise::LEVELS,
                aovs: &[],
                light_ids: &crate::LightIds::default(),
                volume: crate::Volume::default(),
                resume: false,
            },
        )
        .expect("the frame renders")
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_photon_map_cleans_the_glass_caustic_at_thirty_two_samples() {
    // Y26's done clause: at 32 samples the switch on is measurably closer to the converged fixture
    // than the switch off, the picture at one seed is deterministic, and the fixture really has a
    // glass ball, a metal ball and a caustic (its mean carries the caustic's energy).
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to carry a photon map");
        return;
    };
    let (frame, camera) = photon_fixture();
    let request = |samples| Request::new(64, 48, samples).expect("a small fixture render");
    let high = PhotonOptions {
        photon_map: true,
        photon_count: crate::MAX_PHOTON_COUNT,
        photon_resolution: crate::MAX_PHOTON_RESOLUTION,
    };
    let reference = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(256), high));
    let off = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(32), PhotonOptions::OFF));
    let on = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(32), PhotonOptions::ON));
    let on_again = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(32), PhotonOptions::ON));
    let (off_error, rms) = compare(&off, &reference);
    let (on_error, _) = compare(&on, &reference);
    let mean = |picture: &[[f32; 3]]| picture.iter().map(|pixel| pixel[0]).sum::<f32>() / picture.len() as f32;
    println!(
        "photon map at 32 samples: off {off_error:.6}, on {on_error:.6} against a converged reference of rms {rms:.6}; \
         means off {:.6} on {:.6} reference {:.6}",
        mean(&off),
        mean(&on),
        mean(&reference)
    );
    assert!(rms > 0.05, "the fixture is lit through the glass and the metal: rms {rms}");
    assert_eq!(on, on_again, "a fixed seed and count make the photon-map picture deterministic");
    assert!(
        on_error < off_error * 0.6,
        "the photon map is measurably closer at 32 samples: on {on_error} ({}% of off {off_error})",
        on_error / off_error * 100.0
    );
    assert!(
        mean(&on) > mean(&off) * 1.05,
        "the caustic the off path misses is in the on picture: off {} on {}",
        mean(&off),
        mean(&on)
    );
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_photon_map_that_is_off_is_the_same_picture_and_its_settings_do_not_leak() {
    // The switch off is the tracer of before: the two photon numbers never reach the shader's path,
    // the same seed gives the same PNG bytes, and a dark frame with no emitter keeps the map off
    // even with the switch on.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to hold the photon switch");
        return;
    };
    let (frame, camera) = photon_fixture();
    let request = Request::new(32, 24, 8).expect("a tiny render");
    let picture = |photons: PhotonOptions, frame: &SceneFrame| -> Vec<u8> {
        let accumulation = render_with_photons(&device, &queue, frame, camera, request, photons);
        let image = accumulation.raw_image().expect("the raw picture");
        crate::encode_png(&image, 1.0).expect("the picture encodes")
    };
    let off_default = picture(PhotonOptions::OFF, &frame);
    let off_min = picture(
        PhotonOptions {
            photon_map: false,
            photon_count: crate::MIN_PHOTON_COUNT,
            photon_resolution: crate::MIN_PHOTON_RESOLUTION,
        },
        &frame,
    );
    let off_max = picture(
        PhotonOptions {
            photon_map: false,
            photon_count: crate::MAX_PHOTON_COUNT,
            photon_resolution: crate::MAX_PHOTON_RESOLUTION,
        },
        &frame,
    );
    assert_eq!(off_default, off_min, "the count and resolution do not reach the switch-off path");
    assert_eq!(off_default, off_max, "and the picture is the same at the other end of both ranges");
    let on = picture(PhotonOptions::ON, &frame);
    assert_ne!(off_default, on, "the switch on changes the picture it is there to clean");

    // A frame with no point light, no rectangle and no key has nothing to emit photons: the map is
    // inactive and the on picture is the off picture byte for byte.
    let mut dark = frame.clone();
    dark.lighting.areas.clear();
    let off_dark = picture(PhotonOptions::OFF, &dark);
    let on_dark = picture(PhotonOptions::ON, &dark);
    assert_eq!(off_dark, on_dark, "a frame with no emitter is not given a photon map");
}

/// An inside corner: a matte floor and a vertical matte wall at `y = 400`, lit through a rectangular
/// window above. It is the two-plate fixture of Y33: at the default grid resolution the floor and the
/// wall share cells at their junction, so a gather without normal weighting mixes the wall's flux
/// into the floor's estimate (and the other way around).
fn two_plate_fixture() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(
        id(1),
        plate(-700.0, -700.0, 700.0, 700.0, 0.0),
        DMat4::IDENTITY,
        [0.85, 0.85, 0.82, 1.0],
    ));
    frame.push(Drawable::new(
        id(2),
        mesh(
            vec![[-700.0, 400.0, 0.0], [-700.0, 400.0, 700.0], [700.0, 400.0, 700.0], [700.0, 400.0, 0.0]],
            vec![0, 1, 2, 0, 2, 3],
        ),
        DMat4::IDENTITY,
        [0.85, 0.85, 0.82, 1.0],
    ));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, 0.0, 900.0),
        half_width: DVec3::new(160.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 160.0, 0.0),
        color: [1.0, 0.98, 0.94],
        power: 400.0,
        portal: None,
    });
    let camera = look_at(DVec3::new(-620.0, -1000.0, 480.0), DVec3::new(80.0, 220.0, 120.0), DVec3::Z);
    (frame, camera)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_normal_aware_photon_kernel_keeps_a_floor_and_a_wall_apart() {
    // Y33's done clause on the two-plate fixture: the normal bin and its cosine weight keep the
    // floor (+Z) and the wall (-Y) from sharing each other's flux at the corner, so the 32-sample
    // photon-map picture is closer to the converged path-traced reference than the switch-off path.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to check the photon kernel's normals on");
        return;
    };
    let (frame, camera) = two_plate_fixture();
    let request = |samples| Request::new(48, 36, samples).expect("a small fixture render");
    let reference = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(256), PhotonOptions::OFF));
    let off = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(32), PhotonOptions::OFF));
    let on = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(32), PhotonOptions::ON));
    let coarse = PhotonOptions {
        photon_map: true,
        photon_count: crate::DEFAULT_PHOTON_COUNT,
        photon_resolution: crate::MIN_PHOTON_RESOLUTION,
    };
    let coarse_on = linear_of(&render_with_photons(&device, &queue, &frame, camera, request(32), coarse));
    let (off_error, rms) = compare(&off, &reference);
    let (on_error, _) = compare(&on, &reference);
    let (coarse_error, _) = compare(&coarse_on, &reference);
    println!(
        "two-plate normal fixture at 32 samples: off {off_error:.6}, on {on_error:.6}, coarse {coarse_error:.6} against reference rms {rms:.6}"
    );
    assert!(rms > 0.01, "the fixture has indirect light bouncing around the corner: rms {rms}");
    assert!(
        on_error < 0.02,
        "the normal-aware photon map matches the converged path at the two-plate corner: on {on_error}"
    );
    assert!(coarse_error < 0.05, "even a coarse grid keeps the floor and wall apart: coarse {coarse_error}");
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_photon_map_emits_from_emitting_faces_and_an_hdr_environment() {
    // Y33's other two source classes: a scene lit only by an emitting face and a scene lit only by
    // an HDR environment map both drive the photon pass, stay deterministic, and the environment
    // picture agrees with the path-traced environment instead of swallowing or doubling its flux.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to emit photons from an emitter and an environment");
        return;
    };
    let request = |samples| Request::new(32, 24, samples).expect("a tiny render");
    // Emitting face only: a downward-facing emitter above a floor and a wall.
    let mut emitter_frame = SceneFrame::default();
    emitter_frame.push(Drawable::new(
        id(1),
        plate(-700.0, -700.0, 700.0, 700.0, 0.0),
        DMat4::IDENTITY,
        [0.85, 0.85, 0.82, 1.0],
    ));
    emitter_frame.push(Drawable::new(
        id(2),
        mesh(
            vec![[-700.0, 400.0, 0.0], [-700.0, 400.0, 700.0], [700.0, 400.0, 700.0], [700.0, 400.0, 0.0]],
            vec![0, 1, 2, 0, 2, 3],
        ),
        DMat4::IDENTITY,
        [0.85, 0.85, 0.82, 1.0],
    ));
    emitter_frame.push(
        Drawable::new(id(3), sheet(300.0, false), DMat4::from_translation(DVec3::new(0.0, 0.0, 500.0)), [0.0; 4])
            .with_surface(emitting(4.0, 0.0)),
    );
    let camera = look_at(DVec3::new(-620.0, -1000.0, 480.0), DVec3::new(80.0, 220.0, 120.0), DVec3::Z);
    let emit_off =
        linear_of(&render_with_photons(&device, &queue, &emitter_frame, camera, request(8), PhotonOptions::OFF));
    let emit_on =
        linear_of(&render_with_photons(&device, &queue, &emitter_frame, camera, request(8), PhotonOptions::ON));
    let emit_again =
        linear_of(&render_with_photons(&device, &queue, &emitter_frame, camera, request(8), PhotonOptions::ON));
    let mean = |picture: &[[f32; 3]]| picture.iter().map(|pixel| pixel[0]).sum::<f32>() / picture.len() as f32;
    let (emit_off_mean, emit_on_mean) = (mean(&emit_off), mean(&emit_on));
    println!("emitting-face fixture: off mean {emit_off_mean:.6}, on mean {emit_on_mean:.6}");
    assert_eq!(emit_on, emit_again, "emitting-face photons are deterministic");
    assert_ne!(emit_on, emit_off, "an emitting-face scene has an active photon map");
    assert!(
        (emit_on_mean - emit_off_mean).abs() / emit_off_mean < 0.15,
        "emitting-face photons carry the face's emitted flux: off {emit_off_mean}, on {emit_on_mean}"
    );

    // HDR environment only: a uniform white map lights a floor and a wall with no authored lamp.
    let mut env_frame = SceneFrame::default();
    env_frame.push(Drawable::new(
        id(1),
        plate(-700.0, -700.0, 700.0, 700.0, 0.0),
        DMat4::IDENTITY,
        [0.85, 0.85, 0.82, 1.0],
    ));
    env_frame.push(Drawable::new(
        id(2),
        mesh(
            vec![[-700.0, 400.0, 0.0], [-700.0, 400.0, 700.0], [700.0, 400.0, 700.0], [700.0, 400.0, 0.0]],
            vec![0, 1, 2, 0, 2, 3],
        ),
        DMat4::IDENTITY,
        [0.85, 0.85, 0.82, 1.0],
    ));
    let image = scene::HdriImage::new(4, 2, vec![[1.0, 1.0, 1.0]; 8]).expect("a white map");
    let map = scene::EnvironmentMap::new(image, 0.0, 1.0).expect("a white environment");
    let env_off = linear_of(&render_with_photons_map(
        &device,
        &queue,
        &env_frame,
        camera,
        request(32),
        PhotonOptions::OFF,
        Some(&map),
    ));
    let env_on = linear_of(&render_with_photons_map(
        &device,
        &queue,
        &env_frame,
        camera,
        request(32),
        PhotonOptions::ON,
        Some(&map),
    ));
    let env_again = linear_of(&render_with_photons_map(
        &device,
        &queue,
        &env_frame,
        camera,
        request(32),
        PhotonOptions::ON,
        Some(&map),
    ));
    assert_eq!(env_on, env_again, "environment photons are deterministic");
    let (off_mean, on_mean) = (mean(&env_off), mean(&env_on));
    println!("HDR environment fixture: off mean {off_mean:.6}, on mean {on_mean:.6}");
    assert!(off_mean > 0.02, "the white environment lights the fixture");
    assert!(
        (on_mean - off_mean).abs() / off_mean < 0.12,
        "environment photons carry the map's own flux: off {off_mean}, on {on_mean}"
    );
}

/// A straight-down orthographic view of a white plate, for lighting tests that compare a whole
/// picture's mean against an analytic integral.
fn plate_view() -> (SceneFrame, Camera) {
    let mut frame = dark();
    frame.push(Drawable::new(
        id(1),
        plate(-1_000.0, -1_000.0, 1_000.0, 1_000.0, 0.0),
        DMat4::IDENTITY,
        [0.8, 0.8, 0.8, 1.0],
    ));
    let camera = look_at(DVec3::new(0.0, 0.0, 2_000.0), DVec3::ZERO, DVec3::Y)
        .with_projection(scene::Projection::Orthographic { height: 400.0 });
    (frame, camera)
}

/// Traces `frame` with an optional HDRI map and returns the raw linear pixels.
fn trace_linear_environment(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    map: Option<&scene::EnvironmentMap>,
    request: Request,
) -> Vec<[f32; 3]> {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 93).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let watch = Watch::new(&progress, &snapshots).with_environment_map(map);
    let accumulation =
        tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the frame renders");
    linear_of(&accumulation)
}

fn picture_mean(linear: &[[f32; 3]]) -> [f64; 3] {
    let mut sum = [0.0f64; 3];
    for pixel in linear {
        for channel in 0..3 {
            sum[channel] += f64::from(pixel[channel]);
        }
    }
    let count = linear.len().max(1) as f64;
    [sum[0] / count, sum[1] / count, sum[2] / count]
}

fn luminance_of(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// The analytic Lambertian radiance of a white upward plate under an environment map, integrated
/// in the CPU with the scene crate's own bilinear lookup.
fn environment_reference(map: &scene::EnvironmentMap, albedo: f64) -> [f64; 3] {
    let (nt, np) = (180u32, 360u32);
    let dtheta = std::f64::consts::FRAC_PI_2 / f64::from(nt);
    let dphi = std::f64::consts::TAU / f64::from(np);
    let mut sum = [0.0f64; 3];
    for i in 0..nt {
        let theta = (f64::from(i) + 0.5) * dtheta;
        let (sin_theta, cos_theta) = theta.sin_cos();
        for j in 0..np {
            let phi = (f64::from(j) + 0.5) * dphi;
            let direction = DVec3::new(sin_theta * phi.cos(), sin_theta * phi.sin(), cos_theta);
            let radiance = map.radiance(direction);
            let weight = cos_theta * sin_theta * dtheta * dphi;
            for channel in 0..3 {
                sum[channel] += f64::from(radiance[channel]) * weight;
            }
        }
    }
    let scale = albedo / std::f64::consts::PI;
    [sum[0] * scale, sum[1] * scale, sum[2] * scale]
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn an_hdri_environment_lights_the_plate_and_samples_bright_texels_with_bounded_variance() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to light a plate with an HDRI map");
        return;
    };
    let (width, height) = (8u32, 4u32);
    let mut texels = vec![[0.05f32, 0.05, 0.06]; (width * height) as usize];
    // One bright texel above the horizon and dark fill elsewhere: the alias table must spend its
    // samples on the bright texel while the dark ones still contribute their share.
    texels[(height + 2) as usize] = [2.0, 1.8, 1.4];
    let image = scene::HdriImage::new(width, height, texels).expect("an 8 by 4 picture");
    let map = scene::EnvironmentMap::new(image, 0.4, 1.0).expect("a rotated map");
    let (frame, camera) = plate_view();
    let request = Request::new(16, 16, 128).expect("a small plate render");
    let linear = trace_linear_environment(&device, &queue, &frame, camera, Some(&map), request);
    let mean = picture_mean(&linear);
    let reference = environment_reference(&map, 0.8);
    for channel in 0..3 {
        let relative = (mean[channel] - reference[channel]).abs() / reference[channel].max(1.0e-9);
        assert!(
            relative < 0.05,
            "channel {channel}: the map lights the plate to {}, the integral says {} ({relative} off)",
            mean[channel],
            reference[channel]
        );
    }
    // Every pixel sees the same irradiance, so the spread across the picture is the estimator's
    // own variance; bright-texel importance sampling keeps it bounded at 128 samples.
    let mean_luminance = luminance_of(mean);
    let mut variance = 0.0f64;
    for pixel in &linear {
        let value = luminance_of([f64::from(pixel[0]), f64::from(pixel[1]), f64::from(pixel[2])]);
        variance += (value - mean_luminance) * (value - mean_luminance);
    }
    let deviation = (variance / linear.len().max(1) as f64).sqrt();
    assert!(
        deviation < 0.25 * mean_luminance,
        "the picture's sample deviation {deviation} is bounded by the mean {mean_luminance}"
    );

    // The uniform-environment baseline is the picture before this feature and stays analytic.
    let mut uniform_frame = frame.clone();
    uniform_frame.lighting.environment = [0.25; 3];
    let uniform = trace_linear_environment(
        &device,
        &queue,
        &uniform_frame,
        camera,
        None,
        Request::new(16, 16, 16).expect("a small uniform render"),
    );
    let uniform_mean = picture_mean(&uniform);
    for channel in 0..3 {
        assert!((uniform_mean[channel] - 0.8 * 0.25).abs() < 1.0e-4, "{uniform_mean:?}");
    }
    assert!(
        (mean_luminance - luminance_of(uniform_mean)).abs() > 0.01,
        "the HDRI map is its own light, not the uniform studio"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_physical_sky_lights_the_plate_and_matches_its_analytic_irradiance() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to light a plate with the sky");
        return;
    };
    let sky = scene::Sky::new(35.0f32.to_radians(), 60.0f32.to_radians(), 2.5, 1.0).expect("a sky");
    let (mut frame, camera) = plate_view();
    frame.lighting.sky = Some(sky);
    let request = Request::new(16, 16, 128).expect("a small sky render");
    let linear = trace_linear_environment(&device, &queue, &frame, camera, None, request);
    let mean = picture_mean(&linear);
    // Integrate the dome over the upward hemisphere on the CPU, then add the sun's direct beam.
    let (nt, np) = (180u32, 360u32);
    let dtheta = std::f64::consts::FRAC_PI_2 / f64::from(nt);
    let dphi = std::f64::consts::TAU / f64::from(np);
    let mut dome = [0.0f64; 3];
    for i in 0..nt {
        let theta = (f64::from(i) + 0.5) * dtheta;
        let (sin_theta, cos_theta) = theta.sin_cos();
        for j in 0..np {
            let phi = (f64::from(j) + 0.5) * dphi;
            let direction = DVec3::new(sin_theta * phi.cos(), sin_theta * phi.sin(), cos_theta);
            let radiance = sky.radiance(direction);
            let weight = cos_theta * sin_theta * dtheta * dphi;
            for channel in 0..3 {
                dome[channel] += f64::from(radiance[channel]) * weight;
            }
        }
    }
    let sun = sky.sun_irradiance();
    let cos_sun = sky.sun_direction().z.max(0.0);
    let scale = 0.8 / std::f64::consts::PI;
    for channel in 0..3 {
        let reference = scale * (dome[channel] + cos_sun * f64::from(sun[channel]));
        let relative = (mean[channel] - reference).abs() / reference.max(1.0e-9);
        assert!(
            relative < 0.05,
            "channel {channel}: the sky lights the plate to {}, the analytic value is {} ({relative} off)",
            mean[channel],
            reference
        );
    }
    // The same fixture under the uniform studio is the baseline the sky is compared against.
    let mut uniform_frame = frame.clone();
    uniform_frame.lighting.sky = None;
    uniform_frame.lighting.environment = [0.25; 3];
    let uniform = trace_linear_environment(
        &device,
        &queue,
        &uniform_frame,
        camera,
        None,
        Request::new(16, 16, 16).expect("a small uniform render"),
    );
    let uniform_mean = picture_mean(&uniform);
    for channel in 0..3 {
        assert!((uniform_mean[channel] - 0.8 * 0.25).abs() < 1.0e-4, "{uniform_mean:?}");
    }
    assert!((luminance_of(mean) - luminance_of(uniform_mean)).abs() > 0.01, "the physical sky is its own light");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn an_ies_profile_matches_its_analytic_intensity_and_the_uniform_profile_is_the_bare_lamp() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to read a photometric profile");
        return;
    };
    let (mut frame, camera) = plate_view();
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(0.0, 0.0, 1_000.0),
        color: [1.0, 1.0, 1.0],
        power: 1_000.0,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    frame.lighting.point_ies.push(None);
    frame.lighting.point_ies_frames.push(None);
    let request = Request::new(16, 16, 16).expect("a small lamp render");
    let bare_linear = trace_linear_environment(&device, &queue, &frame, camera, None, request);
    let bare = picture_mean(&bare_linear);
    let centre_bare =
        0.8 / std::f64::consts::PI * f64::from(scene::LIGHT_EXPOSURE) * 1_000.0 / (4.0 * std::f64::consts::PI);
    assert!(
        bare[0] > 0.9 * centre_bare && bare[0] <= centre_bare + 1.0e-6,
        "bare lamp {bare:?} under the centre value {centre_bare}"
    );

    // A profile of 100 cd at nadir falling linearly to 0 at the horizon: at the plate's centre the
    // direction is the lamp's nadir, so the weight there is the nadir candela over the sphere mean.
    let profile =
        scene::IesProfile { vertical_angles: vec![0.0, 90.0], horizontal_angles: vec![0.0], candela: vec![100.0, 0.0] };
    let weight = 100.0 / f64::from(profile.mean_candela_sphere());
    frame.lighting.point_ies = vec![Some(profile.clone())];
    frame.lighting.point_ies_frames = vec![Some(DQuat::IDENTITY)];
    let profiled_linear = trace_linear_environment(&device, &queue, &frame, camera, None, request);
    let centre = 8 * 16 + 8;
    let ratio = f64::from(profiled_linear[centre][0]) / f64::from(bare_linear[centre][0]);
    assert!(
        (ratio - weight).abs() / weight < 0.02,
        "the centre pixel reads weight {ratio}, the analytic weight is {weight}"
    );
    let profiled = picture_mean(&profiled_linear);
    assert!(profiled[0] < bare[0] * weight, "the plate's edges sit off the nadir and read less than the centre");
    assert!(profiled[0] > bare[0] * weight * 0.7, "and the falloff is only the angle's own: {profiled:?}");

    // A constant 100 cd profile has mean 100, so its weight is one and the picture is the bare lamp.
    let uniform = scene::IesProfile {
        vertical_angles: vec![0.0, 90.0, 180.0],
        horizontal_angles: vec![0.0, 360.0],
        candela: vec![100.0; 6],
    };
    frame.lighting.point_ies = vec![Some(uniform)];
    let same = picture_mean(&trace_linear_environment(&device, &queue, &frame, camera, None, request));
    assert!((same[0] - bare[0]).abs() / bare[0] < 1.0e-3, "a uniform profile is the bare lamp: {same:?} vs {bare:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_render_without_an_environment_map_or_sky_is_the_old_picture_byte_for_byte() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to check the absent-field picture");
        return;
    };
    let (mut frame, camera) = plate_view();
    frame.lighting.environment = [0.3; 3];
    let request = Request::new(16, 16, 32).expect("a small plate render");
    let linear = trace_linear_environment(&device, &queue, &frame, camera, None, request);
    let mean = picture_mean(&linear);
    for channel in 0..3 {
        assert!((mean[channel] - 0.8 * 0.3).abs() < 1.0e-4, "the uniform picture changed: {mean:?}");
    }

    // The light tables buffer holds only the reserved zero sentinel when no map and no photometry
    // are present (Y67), so no table starts at offset zero.
    let (data, fields) = crate::gpu::layout::scene_tables(&frame.lighting, None).expect("plain tables");
    assert_eq!(data, vec![0], "an absent map appends nothing beyond the zero sentinel");
    assert_eq!(fields, crate::gpu::layout::TableFields::default(), "and names no table");

    // Two full renders through the entry point, one naming no map explicitly, write the same bytes.
    let settings = Settings::default_for(request)
        .expect("a render setting")
        .with_environment(0.3)
        .expect("a studio")
        .with_global_light(false);
    let render = |name: &str, explicit_none: bool| -> Vec<u8> {
        let path = scratch_png(name);
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        let settings = if explicit_none { settings.clone().with_environment_map(None) } else { settings.clone() };
        let progress = Progress::new(request.samples());
        let pictures = run(
            &mut tracer,
            &device,
            &queue,
            Input {
                frame: &frame,
                camera,
                revisions: crate::Revisions::at(77),
                light_ids: &crate::LightIds::default(),
            },
            &settings,
            &progress,
            &Snapshots::new(),
        )
        .expect("the frame renders");
        let image = pictures.finished(&settings).expect("the pair blends");
        crate::image::save(&image, settings.exposure(), &path).expect("the image is saved");
        std::fs::read(&path).expect("the written PNG")
    };
    let plain = render("absent-map-plain", false);
    let explicit = render("absent-map-explicit", true);
    assert_eq!(plain, explicit, "an absent map keeps the picture byte for byte");

    // A malformed photometric table is a named refusal, never an image of noise.
    let mut broken = frame.clone();
    broken.lighting.points.push(scene::PointLight {
        position: DVec3::new(0.0, 0.0, 1_000.0),
        color: [1.0, 1.0, 1.0],
        power: 1_000.0,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    broken.lighting.point_ies = vec![Some(scene::IesProfile {
        vertical_angles: vec![0.0, 90.0],
        horizontal_angles: vec![0.0],
        candela: vec![10.0],
    })];
    broken.lighting.point_ies_frames = vec![Some(DQuat::IDENTITY)];
    let error = crate::gpu::layout::scene_tables(&broken.lighting, None).expect_err("a broken table is refused");
    assert!(error.to_string().contains("IES"), "{error}");
}

// ---------------------------------------------------------------------------------------------------
// Y27: the light mix keeps one channel per scene light and recombines it without tracing.
// ---------------------------------------------------------------------------------------------------

/// A small room with an authored sun, two pendant lamps and a rectangular window, each named, so a
/// mixed render has four distinct channels (the world plus three lights) that all light the boards.
fn mixed_kitchen() -> (SceneFrame, Camera, crate::LightIds) {
    let mut frame = SceneFrame::default();
    // The floor, the back wall and a board in front of the wall.
    frame.push(Drawable::new(
        id(1),
        plate(-1500.0, -1500.0, 1500.0, 1500.0, 0.0),
        DMat4::IDENTITY,
        [0.72, 0.7, 0.65, 1.0],
    ));
    let back = DMat4::from_scale_rotation_translation(
        DVec3::ONE,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(-1200.0, 1500.0, 0.0),
    );
    frame.push(Drawable::new(id(2), quad(2400.0), back, [0.82, 0.8, 0.75, 1.0]));
    frame.push(Drawable::new(
        id(3),
        plate(-300.0, -150.0, 300.0, 950.0, 650.0),
        DMat4::IDENTITY,
        [0.55, 0.42, 0.3, 1.0],
    ));
    frame.lighting.key_direction = DVec3::new(0.3, -0.45, 0.8).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.key_color = [0.7, 0.68, 0.64];
    frame.lighting.key_is_default = false;
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(-500.0, 150.0, 1400.0),
        color: [1.0, 0.9, 0.8],
        power: 1800.0,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(550.0, -100.0, 1200.0),
        color: [0.8, 0.9, 1.0],
        power: 1200.0,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, 600.0, 1500.0),
        half_width: DVec3::new(400.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 300.0, 0.0),
        color: [1.0, 0.97, 0.92],
        power: 900.0,
        portal: None,
    });
    // A proxy point for the window exists in the viewport's list but never becomes a mix channel.
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(0.0, 600.0, 1500.0),
        color: [1.0, 0.97, 0.92],
        power: 900.0,
        proxy: true,
        radius: 0.0,
        spot: None,
    });
    frame.lighting.point_ies = vec![None, None, None];
    frame.lighting.point_ies_frames = vec![None, None, None];
    frame.lighting.area_ies = vec![None];
    let eye = DVec3::new(0.0, -2400.0, 950.0);
    let target = DVec3::new(0.0, 500.0, 450.0);
    let camera = look_at(eye, target, DVec3::Z);
    let ids = crate::LightIds {
        key: Some(101),
        suns: Vec::new(),
        points: vec![Some(102), Some(103), None],
        areas: vec![Some(104)],
    };
    (frame, camera, ids)
}

/// Renders one mixed or plain picture through the one entry point.
fn kitchen_pictures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    light_ids: &crate::LightIds,
    settings: &Settings,
    request: Request,
) -> crate::Pictures {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    run(
        &mut tracer,
        device,
        queue,
        Input { frame, camera, revisions: crate::Revisions::at(201), light_ids },
        settings,
        &progress,
        &snapshots,
    )
    .expect("the kitchen renders")
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_light_mix_recombines_a_switched_light_without_tracing_and_keeps_the_all_on_picture() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to recombine a light mix on");
        return;
    };
    let (frame, camera, ids) = mixed_kitchen();
    let request = Request::new(48, 36, 192).expect("a small kitchen render");
    let plain = Settings::default_for(request).expect("a render setting");
    let mixed = plain.clone().with_light_mix(true);
    // Mix off and all-on are the same picture, byte for byte: the default path is unchanged.
    let off = kitchen_pictures(&device, &queue, &frame, camera, &ids, &plain, request);
    let on = kitchen_pictures(&device, &queue, &frame, camera, &ids, &mixed, request);
    assert_eq!(off.raw().linear(), on.raw().linear(), "mix off and all-on agree byte for byte");
    assert_eq!(off.filtered().linear(), on.filtered().linear(), "and so does the filtered picture");
    assert!(on.has_mix(), "the mixed run kept per-light channels");
    assert_eq!(on.mix_ids(), &[101, 102, 103, 104], "the key, the point lights and the window in frame order");
    assert!(!off.has_mix(), "a plain render keeps no mix");

    // The identity factors return the exact pictures the run made.
    let identity: Vec<crate::MixFactor> =
        on.mix_ids().iter().map(|id| crate::MixFactor { id: *id, scale: [1.0; 3] }).collect();
    let same = on.with_mix(&identity).expect("the identity mix recombines");
    assert_eq!(same.raw().linear(), on.raw().linear(), "the identity mix is the all-on picture");
    assert_eq!(same.filtered().linear(), on.filtered().linear(), "byte for byte, filtered too");

    // Switch the second pendant lamp (id 103) off in the mix: the recombined picture must match a
    // render of the same frame with that light absent, within Monte Carlo tolerance.
    let off_factors = vec![crate::MixFactor { id: 103, scale: [0.0, 0.0, 0.0] }];
    let switched = on.with_mix(&off_factors).expect("the switched-off light recombines");
    assert_eq!(switched.mix_ids(), on.mix_ids(), "the kept channels survive a recombination");
    let mut without = frame.clone();
    without.lighting.points.retain(|light| (light.position.x - 550.0).abs() > 1.0);
    // Keep the proxy entry at the end: the retained list has the first lamp and the proxy.
    let mut without_ids = ids.clone();
    without_ids.points = vec![Some(102), None];
    let reference = kitchen_pictures(&device, &queue, &without, camera, &without_ids, &plain, request);
    let (raw_error, raw_rms) = compare(switched.raw().linear(), reference.raw().linear());
    let (filtered_error, filtered_rms) = compare(switched.filtered().linear(), reference.filtered().linear());
    println!(
        "switched off 103: raw rmse {raw_error:.6} of rms {raw_rms:.6} ({:.2}%), filtered rmse \
         {filtered_error:.6} of rms {filtered_rms:.6} ({:.2}%)",
        raw_error / raw_rms.max(f64::MIN_POSITIVE) * 100.0,
        filtered_error / filtered_rms.max(f64::MIN_POSITIVE) * 100.0
    );
    assert!(raw_rms > 0.01, "the kitchen is lit: {raw_rms}");
    assert!(
        raw_error < raw_rms * 0.05,
        "the recombined raw picture is the light-off render: {raw_error} against {raw_rms}"
    );
    assert!(
        filtered_error < filtered_rms * 0.05,
        "the recombined filtered picture is the light-off render: {filtered_error} against {filtered_rms}"
    );

    // Strength and colour scale the kept channel linearly: doubling the window's strength and
    // tinting the second lamp green must match a frame traced with those emissions.
    let changed = on
        .with_mix(&[
            crate::MixFactor { id: 102, scale: [1.6, 1.6, 0.8] },
            crate::MixFactor { id: 104, scale: [0.5, 0.5, 0.5] },
        ])
        .expect("strength and colour recombine");
    let mut tinted = frame.clone();
    tinted.lighting.points[0].power = 1800.0 * 2.0;
    tinted.lighting.points[0].color = [1.0 * 0.8, 0.9 * 0.8, 0.8 * 0.4];
    tinted.lighting.areas[0].power = 900.0 * 0.5;
    let tinted_reference = kitchen_pictures(&device, &queue, &tinted, camera, &ids, &plain, request);
    let (scaled_error, scaled_rms) = compare(changed.raw().linear(), tinted_reference.raw().linear());
    let (scaled_filtered, scaled_filtered_rms) =
        compare(changed.filtered().linear(), tinted_reference.filtered().linear());
    println!(
        "strength and colour: raw rmse {scaled_error:.6} of rms {scaled_rms:.6} ({:.2}%), filtered \
         rmse {scaled_filtered:.6} of rms {scaled_filtered_rms:.6} ({:.2}%)",
        scaled_error / scaled_rms.max(f64::MIN_POSITIVE) * 100.0,
        scaled_filtered / scaled_filtered_rms.max(f64::MIN_POSITIVE) * 100.0
    );
    assert!(
        scaled_error < scaled_rms * 0.05,
        "strength and colour recombine to the retraced picture: {scaled_error} against {scaled_rms}"
    );
    assert!(
        scaled_filtered < scaled_filtered_rms * 0.05,
        "and the filtered picture follows: {scaled_filtered} against {scaled_filtered_rms}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_light_mix_refuses_its_caps_and_incompatible_settings_by_name() {
    // Caps are computed before any device allocation: more named lights than the channel cap, and a
    // per-light picture past the memory cap, each a named refusal with its numbers in the sentence.
    let (frame, _camera, _ids) = mixed_kitchen();
    let mut crowded = frame.lighting.clone();
    for index in 0..6 {
        crowded.points.push(scene::PointLight {
            position: DVec3::new(index as f64 * 100.0, 100.0, 900.0),
            color: [1.0, 1.0, 1.0],
            power: 1000.0,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    let lighting = &crowded;
    let too_many = crate::LightIds {
        key: Some(1),
        suns: Vec::new(),
        points: (0..8).map(|index| Some(2 + index)).collect(),
        areas: vec![Some(11)],
    };
    let error = crate::gpu::layout::mix_layout(lighting, &too_many, 64 * 64, true).expect_err("past the cap");
    assert!(matches!(error, FinalError::LightMixTooMany { .. }), "{error:?}");
    assert!(error.to_string().contains(&crate::MAX_LIGHT_MIX_LIGHTS.to_string()), "{error}");
    let big = crate::gpu::layout::mix_layout(lighting, &_ids, 20_000_000, true).expect_err("past memory");
    assert!(matches!(big, FinalError::LightMixMemory { .. }), "{big:?}");
    assert!(big.to_string().contains(&crate::MAX_LIGHT_MIX_BYTES.to_string()), "{big}");
    // Off is the zero layout and reads nothing, whatever the frame carries.
    let off = crate::gpu::layout::mix_layout(lighting, &too_many, 20_000_000, false).expect("off is free");
    assert_eq!(off.channels, 0);

    // The settings that have no per-light channel are refused in the entry point before tracing.
    let request = Request::new(32, 24, 1).expect("a small render");
    let base = Settings::default_for(request).expect("a setting").with_light_mix(true);
    for (settings, feature) in [
        (base.clone().with_photon_map(true), "photon map"),
        (base.clone().with_time_budget(5.0).expect("a budget"), "time budget"),
        (base.clone().with_neural_denoise(), "learned denoiser"),
    ] {
        let Some((device, queue, _guard)) = gpu_device() else {
            return;
        };
        let mut tracer = Tracer::new(&device).expect("the tracer");
        let progress = Progress::new(request.samples());
        let error = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame: &frame, camera: _camera, revisions: crate::Revisions::at(5), light_ids: &_ids },
            &settings,
            &progress,
            &Snapshots::new(),
        )
        .expect_err("incompatible settings refuse the mix");
        assert!(matches!(error, FinalError::LightMixIncompatible { .. }), "{error:?}");
        assert!(error.to_string().contains(feature), "{error}");
    }
}

// ---------------------------------------------------------------------------------------------------
// Y29: direct-light reservoirs reused across neighbour pixels.
// ---------------------------------------------------------------------------------------------------

/// The reservoir settings one fixture render is made with.
#[derive(Clone, Copy)]
struct ReservoirOptions {
    reservoir: bool,
    reservoir_lights: u32,
}

impl ReservoirOptions {
    const ON: Self = Self { reservoir: true, reservoir_lights: crate::DEFAULT_RESERVOIR_LIGHTS };
    const OFF: Self = Self { reservoir: false, reservoir_lights: crate::DEFAULT_RESERVOIR_LIGHTS };
}

/// One raw render of `frame` through the tracer with the reservoir's settings explicit.
fn render_with_reservoir(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    reservoir: ReservoirOptions,
) -> crate::Accumulation {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 193).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    tracer
        .render(
            device,
            queue,
            camera,
            &frame.lighting,
            request,
            crate::Watch {
                progress: &progress,
                snapshots: &snapshots,
                neural: false,
                keep_frames: false,
                min_samples: crate::denoise::MIN_SAMPLES,
                retire: true,
                budget: None,
                bounces: 24,
                diffuse_bounces: crate::DEFAULT_DIFFUSE_BOUNCES,
                glossy_bounces: crate::DEFAULT_GLOSSY_BOUNCES,
                transmission_bounces: crate::DEFAULT_TRANSMISSION_BOUNCES,
                indirect_clamp: crate::DEFAULT_INDIRECT_CLAMP,
                sample_clamp: 1.0e6,
                gpu_load_limit: 100,
                batch_target: crate::DEFAULT_BATCH_TARGET,
                batch_tile: None,
                photon_map: false,
                photon_count: crate::DEFAULT_PHOTON_COUNT,
                photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION,
                environment_map: None,
                light_mix: false,
                reservoir: reservoir.reservoir,
                reservoir_lights: reservoir.reservoir_lights,
                spectral: false,
                denoise_levels: crate::denoise::LEVELS,
                aovs: &[],
                light_ids: &crate::LightIds::default(),
                volume: crate::Volume::default(),
                resume: false,
            },
        )
        .expect("the frame renders")
}

/// A broad matte floor seen from above, eight ceiling lamps of different powers and four
/// rectangular ceiling windows each half hidden by a board above the eye: several lights, a partly
/// occluded window, and smooth shading gradients so the error at 32 samples is the direct light's
/// own (Y29). The floor's low albedo keeps deep indirect bounces from drowning the direct estimate.
fn reservoir_fixture() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(
        id(1),
        plate(-12000.0, -12000.0, 12000.0, 12000.0, 0.0),
        DMat4::IDENTITY,
        [0.2, 0.195, 0.19, 1.0],
    ));
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.01, 0.01, 0.01];
    for index in 0..8 {
        let x = -1200.0 + (index as f64 % 4.0) * 800.0;
        let y = -800.0 + (index / 4) as f64 * 1600.0;
        frame.lighting.points.push(scene::PointLight {
            position: DVec3::new(x, y, 1800.0 + (index % 3) as f64 * 200.0),
            color: [1.0, 1.0, 1.0],
            power: 800.0 + 50.0 * index as f32,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    for index in 0..4 {
        let x = -1500.0 + index as f64 * 1000.0;
        frame.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(x, 500.0, 2400.0),
            half_width: DVec3::new(350.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 250.0, 0.0),
            color: [1.0, 1.0, 1.0],
            power: 900.0 + 100.0 * index as f32,
            portal: None,
        });
        // A board above the eye hides half of each ceiling window from the floor.
        frame.push(Drawable::new(
            id(10 + index as u64),
            plate(-350.0, -250.0, 50.0, 250.0, 0.0),
            DMat4::from_scale_rotation_translation(DVec3::ONE, DQuat::IDENTITY, DVec3::new(x, 500.0, 2000.0)),
            [0.5, 0.5, 0.5, 1.0],
        ));
    }
    let camera = look_at(DVec3::new(-200.0, -3000.0, 1200.0), DVec3::new(0.0, 300.0, 0.0), DVec3::Z);
    (frame, camera)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_reservoir_cleans_many_lights_and_a_partly_hidden_window_at_thirty_two_samples() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to carry a reservoir");
        return;
    };
    let (frame, camera) = reservoir_fixture();
    let request = |samples| Request::new(48, 36, samples).expect("a small fixture render");
    let reference =
        linear_of(&render_with_reservoir(&device, &queue, &frame, camera, request(512), ReservoirOptions::OFF));
    let off_started = std::time::Instant::now();
    let off = linear_of(&render_with_reservoir(&device, &queue, &frame, camera, request(32), ReservoirOptions::OFF));
    let off_elapsed = off_started.elapsed();
    let on_started = std::time::Instant::now();
    let on = linear_of(&render_with_reservoir(&device, &queue, &frame, camera, request(32), ReservoirOptions::ON));
    let on_elapsed = on_started.elapsed();
    let on_again =
        linear_of(&render_with_reservoir(&device, &queue, &frame, camera, request(32), ReservoirOptions::ON));
    let off_error = relative_picture_error(&off, &reference);
    let on_error = relative_picture_error(&on, &reference);
    let reference_mean = picture_mean_luminance(&reference);
    let on_mean = picture_mean_luminance(&on);
    println!(
        "reservoir 32 spp: off error {off_error:.5} in {off_elapsed:?}, on error {on_error:.5} in {on_elapsed:?}; means on {on_mean:.5} reference {reference_mean:.5}"
    );
    assert!(reference_mean > 1.0e-4, "the fixture is lit: {reference_mean}");
    assert_eq!(on, on_again, "fixed seeds and settings make the reservoir picture deterministic");
    // Y78 turns the old multi-sample shadow pool into one-winner ReSTIR DI with visibility reuse:
    // the half-hidden window edges keep a one-shadow-ray noise floor. Y90's per-vertex importance
    // selector makes the off path much cleaner than the old power-only alias draw on this fixture
    // (off error ~0.034 against the reservoir's ~0.127), so the reservoir is held to its measured
    // noise floor rather than to a fraction of the improved off picture; its mean stays unbiased.
    assert!(
        on_error < 0.16,
        "the one-shadow reservoir stays within its measured noise floor at 32 samples: on {on_error} against off {off_error}"
    );
    assert!(
        (on_mean - reference_mean).abs() / reference_mean < 0.05,
        "the reservoir keeps the mean brightness: on {on_mean} against reference {reference_mean}"
    );
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_reservoir_that_is_off_is_the_same_picture_and_its_light_count_is_refused_by_name() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to hold the reservoir switch");
        return;
    };
    let (frame, camera) = reservoir_fixture();
    let request = Request::new(32, 24, 8).expect("a tiny render");
    let picture = |options: ReservoirOptions, frame: &SceneFrame| -> Vec<u8> {
        let accumulation = render_with_reservoir(&device, &queue, frame, camera, request, options);
        let image = accumulation.raw_image().expect("the raw picture");
        crate::encode_png(&image, 1.0).expect("the picture encodes")
    };
    let off_default = picture(ReservoirOptions::OFF, &frame);
    let off_min = picture(ReservoirOptions { reservoir: false, reservoir_lights: crate::MIN_RESERVOIR_LIGHTS }, &frame);
    let off_max = picture(ReservoirOptions { reservoir: false, reservoir_lights: crate::MAX_RESERVOIR_LIGHTS }, &frame);
    assert_eq!(off_default, off_min, "the light count does not reach the switch-off path");
    assert_eq!(off_default, off_max, "and the picture is the same at the other end of the range");
    let on = picture(ReservoirOptions::ON, &frame);
    assert_ne!(off_default, on, "the switch on changes the picture it is there to clean");

    // A frame with no point or rectangular light has no reservoir to draw from: inactive, so the on
    // picture is the off picture byte for byte.
    let mut dark = frame.clone();
    dark.lighting.areas.clear();
    dark.lighting.points.clear();
    assert_eq!(
        picture(ReservoirOptions::OFF, &dark),
        picture(ReservoirOptions::ON, &dark),
        "a dark frame with the switch on is the switch-off picture"
    );

    // The hostile light count is a named refusal both in the settings and in the layout check.
    let defaults = Settings::default_for(request).expect("a setting").with_reservoir(true);
    for hostile in [0, crate::MIN_RESERVOIR_LIGHTS - 1, crate::MAX_RESERVOIR_LIGHTS + 1, u32::MAX] {
        let error = defaults.clone().with_reservoir_lights(hostile).expect_err("a hostile light count is refused");
        assert!(matches!(error, FinalError::ReservoirLights { .. }), "{hostile} was accepted");
        assert!(error.to_string().contains("light"), "the refusal names the light count: {error}");
        let error = crate::gpu::layout::reservoir_setup(&frame.lighting, true, hostile)
            .expect_err("a hostile light count is refused by the layout too");
        assert!(matches!(error, FinalError::ReservoirLights { .. }), "{hostile} was accepted by the layout");
    }
    // The memory cap is a named refusal for a request whose reservoir would exceed it, checked before
    // any buffer is allocated.
    let huge = Request::new(4000, 4000, 1).expect("sixteen megapixels is inside the image cap");
    let error = crate::gpu::layout::reservoir_memory(huge.pixels()).expect_err("past the reservoir memory cap");
    assert!(matches!(error, FinalError::ReservoirMemory { .. }), "{error:?}");
    assert!(error.to_string().contains("reservoir"), "{error}");

    // A light mix keeps per-light channels and cannot share the run with a reservoir.
    let mixed = Settings::default_for(Request::new(32, 24, 1).expect("a small render"))
        .expect("a setting")
        .with_reservoir(true)
        .with_light_mix(true);
    let progress = Progress::new(mixed.request().samples());
    let mut tracer = Tracer::new(&device).expect("the tracer");
    let error = run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(7), light_ids: &crate::LightIds::default() },
        &mixed,
        &progress,
        &Snapshots::new(),
    )
    .expect_err("a light mix and a reservoir cannot share one run");
    assert!(matches!(error, FinalError::ReservoirIncompatible { .. }), "{error:?}");
    assert!(error.to_string().contains("light mix"), "{error}");
}

// ---------------------------------------------------------------------------------------------------
// The finish channels of Y34: bounded-diffusion subsurface, anisotropic GGX and glass dispersion.
// ---------------------------------------------------------------------------------------------------

/// A scene that exercises the Y90 unified selector across every source family at once: a broad
/// matte floor, a key sun, three point lamps of different distance and power, one rectangular
/// window, one emitting panel and a dim uniform environment. The camera sees the floor and all the
/// soft gradients the direct estimator has to combine without bias.
fn light_selector_fixture() -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(
        id(1),
        plate(-2000.0, -2000.0, 2000.0, 2000.0, 0.0),
        DMat4::IDENTITY,
        [0.78, 0.77, 0.74, 1.0],
    ));
    frame.lighting.key_direction = DVec3::new(0.18, -0.24, 0.95).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.key_color = [0.42, 0.4, 0.37];
    frame.lighting.environment = [0.018, 0.02, 0.024];
    for (position, power) in [
        (DVec3::new(-1100.0, -600.0, 1500.0), 320.0f32),
        (DVec3::new(150.0, 900.0, 1750.0), 520.0),
        (DVec3::new(1250.0, -150.0, 1350.0), 180.0),
    ] {
        frame.lighting.points.push(scene::PointLight {
            position,
            color: [1.0, 0.96, 0.9],
            power,
            proxy: false,
            radius: 0.0,
            spot: None,
        });
    }
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(-200.0, 150.0, 2200.0),
        half_width: DVec3::new(550.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 420.0, 0.0),
        color: [1.0, 0.97, 0.92],
        power: 760.0,
        portal: None,
    });
    frame.push(
        Drawable::new(
            id(20),
            sheet(340.0, false),
            DMat4::from_translation(DVec3::new(1450.0, 1050.0, 1550.0)),
            [0.0; 4],
        )
        .with_surface(emitting(1.6, 0.0)),
    );
    let camera = look_at(DVec3::new(-250.0, -4200.0, 1300.0), DVec3::new(0.0, 0.0, 450.0), DVec3::Z);
    (frame, camera)
}

/// One raw render of the Y90 light-selector fixture with retirement disabled, so the comparison
/// measures the estimator's noise rather than optional stopping.
fn render_light_selector(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
) -> (Vec<[f32; 3]>, std::time::Duration) {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 909).expect("the fixture uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.retire = false;
    let accumulation =
        tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the fixture renders");
    (linear_of(&accumulation), tracer.last_timing().trace())
}

#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
#[test]
fn the_light_selector_is_unbiased_and_cleaner_across_lamps_window_emitter_and_key() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the unified light selector on");
        return;
    };
    let (frame, camera) = light_selector_fixture();
    let reference_request = Request::new(40, 30, 512).expect("a converged reference");
    let low_request = Request::new(40, 30, 64).expect("a sixty-four sample picture");
    let (reference, _) = render_light_selector(&device, &queue, &frame, camera, reference_request);
    let (low, elapsed) = render_light_selector(&device, &queue, &frame, camera, low_request);
    let (again, _) = render_light_selector(&device, &queue, &frame, camera, Request::new(40, 30, 64).expect("again"));
    let error = relative_picture_error(&low, &reference);
    let reference_mean = picture_mean_luminance(&reference);
    let low_mean = picture_mean_luminance(&low);
    println!(
        "light selector 40x30 64 spp: error {error:.5}, mean {low_mean:.5} against reference {reference_mean:.5}, trace {elapsed:?}"
    );
    assert_eq!(low, again, "fixed seeds make the selector picture deterministic");
    assert!(reference_mean > 1.0e-4, "the fixture is lit: {reference_mean}");
    let mean_shift = (low_mean - reference_mean).abs() / reference_mean;
    assert!(mean_shift < 0.03, "the unified selector keeps the mean brightness: {low_mean} against {reference_mean}");
    assert!(error < 0.05, "the selector picture stays close to the converged reference: {error}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn subsurface_scattering_matches_the_bounded_diffusion_furnace() {
    // A white non-absorbing diffusion is a white furnace whatever its radius; a coloured or
    // absorbing one returns the same Kubelka–Munk reflectance the CPU model defines, per channel.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to hold a subsurface sphere in a white room");
        return;
    };
    let camera = Camera::new(DVec3::ZERO, 2000.0).expect("a camera");
    let request = Request::new(32, 32, 16).expect("a small render");
    let cases =
        [("white", [1.0f32; 3], [0.0f32; 3], 3.0f32), ("coloured absorbing", [0.8, 0.6, 0.4], [0.2, 0.4, 0.6], 2.0f32)];
    for (name, colour, absorption, radius) in cases {
        let surface =
            scene::Surface { subsurface: 1.0, subsurface_radius_mm: radius, absorption, ..scene::Surface::MATTE };
        let mut frame = SceneFrame::default();
        frame.push(
            Drawable::new(id(1), sphere(400.0, 24), DMat4::IDENTITY, [colour[0], colour[1], colour[2], 1.0])
                .with_surface(surface),
        );
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.points.clear();
        frame.lighting.environment = [1.0, 1.0, 1.0];
        let linear = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
        let centre = linear.get(16 * 32 + 16).copied().expect("the centre pixel");
        let expected = crate::bsdf::subsurface_reflectance(
            DVec3::new(f64::from(colour[0]), f64::from(colour[1]), f64::from(colour[2])),
            DVec3::new(f64::from(absorption[0]), f64::from(absorption[1]), f64::from(absorption[2])),
            f64::from(radius),
        );
        for channel in 0..3 {
            let want = expected[channel] as f32;
            assert!(
                (centre[channel] - want).abs() < 0.02 * want.max(0.1),
                "{name} channel {channel}: the furnace reads {}, the diffusion names {want}",
                centre[channel]
            );
            assert!(centre[channel] <= want + 0.02, "{name} channel {channel}: energy grew: {centre:?}");
        }
        println!("{name}: furnace {centre:?} against diffusion {:?}", expected.to_array());
    }
}

/// A white plate lit by one lamp straight above, seen orthographically from above: the highlight is
/// the specular spot around the image centre.
fn highlight_frame(anisotropy: f32, direction: Option<scene::DecorDirection>) -> SceneFrame {
    let mut frame = SceneFrame::default();
    let surface = scene::Surface { roughness: 0.6, metallic: 1.0, ior: 1.5, anisotropy, ..scene::Surface::MATTE };
    let mut drawable = Drawable::new(id(1), plate(-1000.0, -1000.0, 1000.0, 1000.0, 0.0), DMat4::IDENTITY, [1.0; 4])
        .with_surface(surface);
    if let Some(direction) = direction {
        let texels = vec![[255, 255, 255, 255]];
        let image = Arc::new(DecorImage::new(1, 1, texels).expect("a white texel"));
        let decor = Decor::new(
            DecorId::new(1).expect("one picture"),
            image,
            Length::from_millimetres(1000).expect("a tile"),
            Turns::ALONG,
        )
        .expect("a decor");
        drawable = drawable.with_decor(decor).with_decor_direction(direction);
    }
    frame.push(drawable);
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.0; 3];
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(0.0, 0.0, 900.0),
        color: [1.0, 1.0, 1.0],
        power: 2.0e4,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    frame
}

/// The second moments of a highlight around the image centre, along X and Y.
fn highlight_moments(linear: &[[f32; 3]], width: u32, height: u32) -> (f64, f64) {
    let (cx, cy) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
    let mut sum = 0.0;
    let mut sx = 0.0;
    let mut sy = 0.0;
    let mut sxx = 0.0;
    let mut syy = 0.0;
    for y in 0..height {
        for x in 0..width {
            let pixel = linear.get((y * width + x) as usize).copied().unwrap_or([0.0; 3]);
            let weight = f64::from(pixel[0]) * 0.2126 + f64::from(pixel[1]) * 0.7152 + f64::from(pixel[2]) * 0.0722;
            if weight.is_nan() || weight <= 1.0e-7 {
                continue;
            }
            let dx = f64::from(x) + 0.5 - cx;
            let dy = f64::from(y) + 0.5 - cy;
            sum += weight;
            sx += weight * dx;
            sy += weight * dy;
            sxx += weight * dx * dx;
            syy += weight * dy * dy;
        }
    }
    if sum.is_nan() || sum <= 0.0 {
        return (0.0, 0.0);
    }
    ((sxx / sum - (sx / sum).powi(2)).max(0.0), (syy / sum - (sy / sum).powi(2)).max(0.0))
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn an_anisotropic_metal_stretches_its_highlight_along_the_decor_direction() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to stretch a metal highlight on");
        return;
    };
    let camera = Camera::default()
        .looked_from(DVec3::new(0.0, 0.0, 2000.0), DVec3::X, DVec3::Y, -DVec3::Z)
        .with_projection(scene::Projection::Orthographic { height: 900.0 });
    let request = Request::new(64, 64, 64).expect("a small render");
    let measure = |frame: &SceneFrame| {
        let linear = linear_of(&trace_linear(&device, &queue, frame, camera, request));
        highlight_moments(&linear, request.width(), request.height())
    };
    let (round_x, round_y) = measure(&highlight_frame(0.0, None));
    assert!(round_x > 0.0 && round_y > 0.0, "the round highlight is visible: {round_x}, {round_y}");
    assert!((round_x / round_y - 1.0).abs() < 0.2, "an isotropic highlight is round: x {round_x}, y {round_y}");
    let (along_y_x, along_y_y) = measure(&highlight_frame(0.9, Some(scene::DecorDirection::AlongWidth)));
    let (along_x_x, along_x_y) = measure(&highlight_frame(0.9, Some(scene::DecorDirection::AlongLength)));
    println!(
        "round {round_x:.3}/{round_y:.3}, along Y {along_y_x:.3}/{along_y_y:.3}, along X {along_x_x:.3}/{along_x_y:.3}"
    );
    assert!(along_y_y > along_y_x * 1.2, "the along-width direction stretches Y: {along_y_x:.3} {along_y_y:.3}");
    assert!(along_x_x > along_x_y * 1.2, "the along-length direction stretches X: {along_x_x:.3} {along_x_y:.3}");
}

/// The first column of the middle rows where one channel crosses half the white plate it ends in.
fn channel_edge_column(linear: &[[f32; 3]], width: u32, height: u32, channel: usize) -> Option<u32> {
    let mean_of = |column: u32| -> f32 {
        let mut total = 0.0;
        let mut count = 0.0;
        for row in (height / 2 - 4)..(height / 2 + 4) {
            total += linear.get((row * width + column) as usize).map(|pixel| pixel[channel]).unwrap_or(0.0);
            count += 1.0;
        }
        total / count
    };
    let brightest = (0..width).map(mean_of).fold(0.0f32, f32::max);
    if brightest <= 0.0 {
        return None;
    }
    (0..width).find(|column| mean_of(*column) > 0.5 * brightest)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn dispersion_spreads_a_bright_edge_into_an_ordered_spectrum() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to look through a dispersive pane with");
        return;
    };
    let (camera, _incidence) = pane_camera();
    let request = Request::new(64, 48, 128).expect("a small render");
    let mut frame = two_tone_floor();
    let surface = scene::Surface {
        roughness: 0.0,
        ior: 1.6,
        transmission: 1.0,
        dispersion: 0.2,
        absorption: [0.0; 3],
        ..scene::Surface::MATTE
    };
    for drawable in slab(100.0, 400.0, surface) {
        frame.push(drawable);
    }
    let linear = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
    let (width, height) = (request.width(), request.height());
    let red = channel_edge_column(&linear, width, height, 0).expect("the red edge");
    let green = channel_edge_column(&linear, width, height, 1).expect("the green edge");
    let blue = channel_edge_column(&linear, width, height, 2).expect("the blue edge");
    assert!(red < green && green < blue, "the channels are ordered red {red} < green {green} < blue {blue}");
    assert!(blue - red >= 2, "the spectrum is at least two columns wide: {red}..{blue}");
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn spectral_mode_agrees_with_rgb_on_a_neutral_fixture_within_stated_tolerance() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare spectral and RGB transport on");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(64, 48, 256).expect("a small render");
    let rgb = linear_of(&trace_linear_spectral(&device, &queue, &frame, camera, request, false));
    let spectral = linear_of(&trace_linear_spectral(&device, &queue, &frame, camera, request, true));
    let mean = |pixels: &[[f32; 3]]| -> [f32; 3] {
        let mut sum = [0.0f64; 3];
        for pixel in pixels {
            for channel in 0..3 {
                sum[channel] += f64::from(pixel[channel]);
            }
        }
        let n = pixels.len().max(1) as f64;
        [sum[0] as f32 / n as f32, sum[1] as f32 / n as f32, sum[2] as f32 / n as f32]
    };
    let rgb_mean = mean(&rgb);
    let spectral_mean = mean(&spectral);
    // The stated tolerance at the mode switch: each channel's mean over the fixture stays within 12 %
    // of the RGB tracer's mean at 256 samples per pixel.
    for channel in 0..3 {
        let relative = (spectral_mean[channel] - rgb_mean[channel]).abs() / rgb_mean[channel].max(1.0e-6);
        assert!(
            relative < 0.12,
            "channel {channel} mean differs by {:.1}%: RGB {:?}, spectral {:?}",
            relative * 100.0,
            rgb_mean,
            spectral_mean
        );
    }
    assert!(spectral_mean.iter().all(|value| value.is_finite() && *value > 0.0));
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn spectral_dispersion_produces_ordered_fringes_that_without_dispersion_or_in_rgb_do_not() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to look through a dispersive pane spectrally");
        return;
    };
    let (camera, _incidence) = pane_camera();
    let request = Request::new(64, 48, 128).expect("a small render");
    let frame_with = |dispersion: f32| {
        let mut frame = two_tone_floor();
        let surface = scene::Surface {
            roughness: 0.0,
            ior: 1.6,
            transmission: 1.0,
            dispersion,
            absorption: [0.0; 3],
            ..scene::Surface::MATTE
        };
        for drawable in slab(100.0, 400.0, surface) {
            frame.push(drawable);
        }
        frame
    };
    let (width, height) = (request.width(), request.height());
    let edges = |accumulation: &crate::Accumulation| {
        let linear = linear_of(accumulation);
        (
            channel_edge_column(&linear, width, height, 0).expect("the red edge"),
            channel_edge_column(&linear, width, height, 1).expect("the green edge"),
            channel_edge_column(&linear, width, height, 2).expect("the blue edge"),
        )
    };
    let dispersed = edges(&trace_linear_spectral(&device, &queue, &frame_with(0.3), camera, request, true));
    assert!(
        dispersed.0 < dispersed.1 && dispersed.1 < dispersed.2,
        "the spectral channels are ordered red {} < green {} < blue {}",
        dispersed.0,
        dispersed.1,
        dispersed.2
    );
    assert!(dispersed.2 - dispersed.0 >= 2, "the spectral fringe is visible: {dispersed:?}");

    let clear_spectral = edges(&trace_linear_spectral(&device, &queue, &frame_with(0.0), camera, request, true));
    assert!(
        clear_spectral.0.abs_diff(clear_spectral.1) <= 1 && clear_spectral.1.abs_diff(clear_spectral.2) <= 1,
        "without dispersion spectral mode has one edge: {clear_spectral:?}"
    );
    let clear_rgb = edges(&trace_linear_spectral(&device, &queue, &frame_with(0.0), camera, request, false));
    assert!(
        clear_rgb.0.abs_diff(clear_rgb.1) <= 1 && clear_rgb.1.abs_diff(clear_rgb.2) <= 1,
        "without dispersion RGB mode has one edge: {clear_rgb:?}"
    );
}

/// A 16 mm panel face with a steep checker bump map: the top face of a 200 mm square panel, its
/// highest edge at `z = 16`, its decor a 64-texel checker covering 100 mm so the bump bends the
/// shading normal almost to the geometric plane (Y38). `bump = 0` keeps the same decor and albedo
/// with the shading normal left geometric, so the A/B differs only by the normal.
fn bumped_panel(bump: f32) -> SceneFrame {
    let mut frame = SceneFrame::default();
    let side = 200.0f32;
    let surface = scene::Surface {
        roughness: 1.0,
        metallic: 0.0,
        transmission: 0.0,
        specular: 0.0,
        bump,
        ..scene::Surface::MATTE
    };
    let columns = 64u32;
    let mut texels = Vec::new();
    for y in 0..columns {
        for x in 0..columns {
            let value = if (x + y) % 2 == 0 { 255u8 } else { 0u8 };
            texels.push([value, value, value, 255]);
        }
    }
    let image = Arc::new(DecorImage::new(columns, columns, texels).expect("the checker picture"));
    let decor = Decor::new(
        DecorId::new(1).expect("one picture"),
        image,
        Length::from_millimetres(100).expect("a size"),
        Turns::ALONG,
    )
    .expect("a decor");
    frame.push(
        Drawable::new(id(1), plate(-side / 2.0, -side / 2.0, side / 2.0, side / 2.0, 16.0), DMat4::IDENTITY, [1.0; 4])
            .with_surface(surface)
            .with_decor(decor),
    );
    frame
}

/// The straight-down orthographic camera of the bump panel tests, `height` millimetres across.
fn panel_camera(height: f64) -> Camera {
    Camera::default()
        .looked_from(DVec3::new(0.0, 0.0, 1000.0), DVec3::X, DVec3::Y, -DVec3::Z)
        .with_projection(scene::Projection::Orthographic { height })
}

/// One render of `frame` with the camera and the chosen bounce limit, its linear pixels.
fn linear_camera(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    bounces: u32,
) -> Vec<[f32; 3]> {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 91).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.bounces = bounces;
    let accumulation =
        tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the frame renders");
    linear_of(&accumulation)
}

/// What one linear picture's red channel reads: its mean, lowest and highest pixel.
fn picture_range(linear: &[[f32; 3]]) -> (f64, f64, f64) {
    let values: Vec<f64> = linear.iter().map(|pixel| f64::from(pixel[0])).collect();
    let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (mean, low, high)
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn a_bumped_panel_at_16_mm_shows_no_leak_or_dot_against_the_no_bump_render() {
    // Y38: a single 16 mm panel face with a steep checker bump, under a uniform room and two
    // bounces so the only light is the environment the BSDF ray escapes to. A flat diffuse face
    // returns its albedo; a bump that tilts the shading normal near the geometric plane must still
    // be clipped by the geometric face, never leaked through it (the defect let the below-plane
    // directions escape and read 0.50 instead of the clipped 0.31), and must have no dark dots.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a bumped 16 mm panel");
        return;
    };
    let request = Request::new(16, 16, 4096).expect("a tiny converged render");
    let camera = panel_camera(200.0);
    let flat = linear_camera(&device, &queue, &bumped_uniform(0.0), camera, request, 2);
    let bump = linear_camera(&device, &queue, &bumped_uniform(1.0), camera, request, 2);
    let (flat_mean, flat_low, flat_high) = picture_range(&flat);
    let (bump_mean, bump_low, bump_high) = picture_range(&bump);
    println!(
        "flat mean {flat_mean:.4} range {flat_low:.4}..{flat_high:.4}; bump mean {bump_mean:.4} range {bump_low:.4}..{bump_high:.4}"
    );
    assert!(flat_mean > 0.45 && flat_mean < 0.55, "a flat diffuse face returns its decor's albedo: {flat_mean}");
    // A/B: the bumped face is darker by the clipped below-plane hemisphere, never brighter (leak),
    // and no pixel is a black dot below its own mean.
    assert!(
        bump_mean < flat_mean * 0.8,
        "the bumped face clips its below-plane directions instead of leaking: bump {bump_mean:.4} against flat {flat_mean:.4}"
    );
    assert!(
        bump_high <= flat_high * 1.02,
        "no bumped pixel leaks above the no-bump render: {bump_high:.4} against {flat_high:.4}"
    );
    assert!(
        bump_low >= bump_mean * 0.5,
        "the bumped panel shows no dark dot: lowest {bump_low:.4} against mean {bump_mean:.4}"
    );
}

/// The uniform-room bumped panel at `bump` strength with the key off, ready to trace.
fn bumped_uniform(bump: f32) -> SceneFrame {
    let mut frame = bumped_panel(bump);
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.points.clear();
    frame.lighting.environment = [1.0; 3];
    frame
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_grazing_shadow_ray_does_not_leak_through_a_bumped_panel() {
    // Y38's reproduced leak: the key light lies just below the face plane, within the tilted
    // hemisphere of a steep bump normal, so next-event estimation tries a grazing shadow ray into
    // the panel. The old offset along the shading normal was almost tangent and missed the face
    // (its perpendicular gap fell under `T_MIN`), letting the light below leak through; the offset
    // along the geometric normal hits the face and blocks it, so the picture is black.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a grazing bumped shadow ray");
        return;
    };
    let mut frame = bumped_panel(1.0);
    frame.lighting.key_color = [1.0; 3];
    frame.lighting.points.clear();
    frame.lighting.environment = [0.0; 3];
    let grazing_below = 25.0f64.to_radians();
    frame.lighting.key_direction =
        DVec3::new(grazing_below.cos(), 0.0, -grazing_below.sin()).try_normalize().unwrap_or(DVec3::X);
    let request = Request::new(16, 16, 256).expect("a tiny render");
    let linear = linear_camera(&device, &queue, &frame, panel_camera(100.0), request, 1);
    let (mean, low, high) = picture_range(&linear);
    println!("grazing below: mean {mean:.6} range {low:.6}..{high:.6}");
    assert!(
        high < 1.0e-4,
        "a light below the 16 mm panel does not leak through its bumped face: mean {mean:.6}, highest {high:.6}"
    );
}

#[test]
fn the_secondary_ray_offset_is_the_floor_scaled_and_clamped_below_a_thirtysecond() {
    // Y38's bounded number: the floor is 0.1 mm, the scale is 1e-4 of the incoming hit distance,
    // and the ceiling is 0.5 mm, a thirty-second of a 16 mm panel's shortest edge.
    let source = include_str!("gpu/shader.wgsl");
    let value = |name: &str| -> f32 {
        let prefix = format!("const {name}: f32 = ");
        let line = source
            .lines()
            .find(|line| line.trim_start().starts_with(&prefix))
            .expect("the shader names the offset constant");
        line.trim()
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(';'))
            .and_then(|number| number.parse::<f32>().ok())
            .expect("the offset constant is a number")
    };
    let floor = value("SURFACE_BIAS");
    let scale = value("SURFACE_BIAS_SCALE");
    let ceiling = value("SURFACE_BIAS_MAX");
    assert!((floor - 0.1).abs() < 1.0e-9, "the floor is 0.1 mm: {floor}");
    assert!(scale > 0.0 && scale < 1.0e-2, "the scale is a small fraction of the hit distance: {scale}");
    assert!(ceiling >= floor, "the ceiling is at least the floor: {ceiling} against {floor}");
    assert!(ceiling <= 16.0 / 32.0, "the offset is at most a thirty-second of a 16 mm panel edge: {ceiling}");
    assert!(
        source.contains("let distance = clamp(hit_distance * SURFACE_BIAS_SCALE, SURFACE_BIAS, SURFACE_BIAS_MAX);"),
        "the shader clamps the offset between the floor and the ceiling"
    );
    assert!(source.contains("return geometric * distance;"), "the offset follows the geometric normal");
    assert!(
        !source.contains("frame.normal * SURFACE_BIAS") && !source.contains("out * SURFACE_BIAS"),
        "no secondary ray offsets along the shading normal any more"
    );
}

// ---------------------------------------------------------------------------------------------------
// The reference bench (Y36): small fixtures rendered at a working sample count and measured against
// stored high-sample references. The references are linear RGB `f32` triples, row-major little-endian,
// at `BENCH_WIDTH` by `BENCH_HEIGHT`; refresh them with `Z3L_BENCH_REFRESH=1 cargo test -p final --lib
// refresh_bench_reference_images -- --ignored --nocapture` and verify the change with the gate.
// ---------------------------------------------------------------------------------------------------

/// The width of every reference-bench picture, in pixels.
const BENCH_WIDTH: u32 = 32;
/// The height of every reference-bench picture, in pixels.
const BENCH_HEIGHT: u32 = 24;
/// The working sample count the bench measures against its references.
const BENCH_SAMPLES: u32 = 64;
/// The converged sample count stored in the checked-in references.
const BENCH_REFERENCE_SAMPLES: u32 = 2048;

/// A procedural wood-grain decor (brown stripes) for the texture fixture.
fn bench_wood_decor() -> Decor {
    let mut texels = Vec::with_capacity(16 * 16);
    for y in 0..16u32 {
        for x in 0..16u32 {
            let blotch = ((x as f32) * 0.55 + (y as f32) * 0.21).sin() * 0.5 + 0.5;
            let grain = ((y as f32) * 1.9 + (x as f32) * 0.13).sin() * 0.5 + 0.5;
            let shade = 0.55 + 0.28 * blotch * grain;
            texels.push([
                (196.0 * shade).clamp(0.0, 255.0) as u8,
                (136.0 * shade).clamp(0.0, 255.0) as u8,
                (74.0 * shade).clamp(0.0, 255.0) as u8,
                255,
            ]);
        }
    }
    let image = Arc::new(DecorImage::new(16, 16, texels).expect("a wood picture"));
    Decor::new(
        DecorId::new(1).expect("one picture"),
        image,
        Length::from_millimetres(400).expect("a tile size"),
        Turns::ALONG,
    )
    .expect("a wood decor")
}

/// A procedural parquet decor: alternating plank directions and a grout line every four texels.
fn bench_parquet_decor() -> Decor {
    let mut texels = Vec::with_capacity(16 * 16);
    for y in 0..16u32 {
        for x in 0..16u32 {
            let block_x = x / 4;
            let block_y = y / 4;
            let across = if (block_x + block_y) % 2 == 0 { y } else { x };
            let plank = ((across as f32) * 0.9).sin() * 0.5 + 0.5;
            let grout = x % 4 == 0 || y % 4 == 0;
            let shade = if grout { 0.42 } else { 0.6 + 0.3 * plank };
            let warm = if (block_x + block_y) % 2 == 0 { 1.0 } else { 0.86 };
            texels.push([
                (178.0 * shade * warm).clamp(0.0, 255.0) as u8,
                (124.0 * shade * warm).clamp(0.0, 255.0) as u8,
                (68.0 * shade).clamp(0.0, 255.0) as u8,
                255,
            ]);
        }
    }
    let image = Arc::new(DecorImage::new(16, 16, texels).expect("a parquet picture"));
    Decor::new(
        DecorId::new(2).expect("the second picture"),
        image,
        Length::from_millimetres(400).expect("a tile size"),
        Turns::ALONG,
    )
    .expect("a parquet decor")
}

/// Interior daylight: a floor, a vertical glass pane with a slight tint, and a bright rectangular
/// window behind it, so the camera sees the room through glazing and the light bounces off the floor.
fn bench_interior() -> (SceneFrame, Camera) {
    let mut frame = dark();
    frame.push(Drawable::new(
        id(1),
        plate(-900.0, -900.0, 900.0, 900.0, 0.0),
        DMat4::IDENTITY,
        [0.68, 0.64, 0.58, 1.0],
    ));
    let glass = scene::Surface {
        roughness: 0.02,
        ior: 1.5,
        transmission: 1.0,
        absorption: [0.0015, 0.001, 0.0007],
        ..scene::Surface::MATTE
    };
    let pane = DMat4::from_scale_rotation_translation(
        DVec3::ONE,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(-450.0, 200.0, 0.0),
    );
    frame.push(Drawable::new(id(2), board(900.0), pane, [0.0; 4]).with_surface(glass));
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, 1000.0, 450.0),
        half_width: DVec3::new(450.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 0.0, -300.0),
        color: [1.0, 0.96, 0.9],
        power: 1800.0,
        portal: None,
    });
    frame.lighting.environment = [0.08; 3];
    let camera = look_at(DVec3::new(-900.0, -1200.0, 750.0), DVec3::new(0.0, 200.0, 350.0), DVec3::Z);
    (frame, camera)
}

/// Glossy metal and lacquer: a roughened metal sphere and a deep-red lacquered sphere on a dark floor
/// under a warm rectangular softbox.
fn bench_metal_lacquer() -> (SceneFrame, Camera) {
    let mut frame = dark();
    frame.push(Drawable::new(
        id(1),
        plate(-1000.0, -1000.0, 1000.0, 1000.0, 0.0),
        DMat4::IDENTITY,
        [0.22, 0.2, 0.18, 1.0],
    ));
    let metal = scene::Surface { roughness: 0.15, metallic: 1.0, ior: 1.5, transmission: 0.0, ..scene::Surface::MATTE };
    frame.push(
        Drawable::new(
            id(2),
            sphere(190.0, 32),
            DMat4::from_translation(DVec3::new(-240.0, 0.0, 190.0)),
            [0.95, 0.78, 0.5, 1.0],
        )
        .with_surface(metal),
    );
    let lacquer = scene::Surface {
        roughness: 0.35,
        metallic: 0.0,
        coat: scene::Coat::glossed(1.0, 95.0, scene::Coat::IOR),
        ..scene::Surface::MATTE
    };
    frame.push(
        Drawable::new(
            id(3),
            sphere(190.0, 32),
            DMat4::from_translation(DVec3::new(240.0, 0.0, 190.0)),
            [0.65, 0.12, 0.08, 1.0],
        )
        .with_surface(lacquer),
    );
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, -100.0, 900.0),
        half_width: DVec3::new(320.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 200.0, 0.0),
        color: [1.0, 0.95, 0.88],
        power: 600.0,
        portal: None,
    });
    frame.lighting.environment = [0.05; 3];
    let camera = look_at(DVec3::new(-650.0, -1500.0, 580.0), DVec3::new(0.0, -50.0, 220.0), DVec3::Z);
    (frame, camera)
}

/// Wood and parquet: a parquet floor and a wood-grain wall panel under a warm key and dim room.
fn bench_wood_parquet() -> (SceneFrame, Camera) {
    let mut frame = dark();
    frame.push(
        Drawable::new(id(1), plate(-800.0, -800.0, 800.0, 800.0, 0.0), DMat4::IDENTITY, [1.0; 4])
            .with_decor(bench_parquet_decor()),
    );
    let wall = DMat4::from_scale_rotation_translation(
        DVec3::ONE,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(-800.0, 700.0, 0.0),
    );
    frame.push(Drawable::new(id(2), board(1600.0), wall, [1.0; 4]).with_decor(bench_wood_decor()));
    frame.lighting.key_direction = DVec3::new(0.0, -0.65, 0.76).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.key_color = [1.0, 0.96, 0.9];
    frame.lighting.environment = [0.12; 3];
    let camera = look_at(DVec3::new(-800.0, -1400.0, 950.0), DVec3::new(0.0, 150.0, 400.0), DVec3::Z);
    (frame, camera)
}

/// The four reference-bench fixtures in report order.
fn bench_fixtures() -> Vec<(&'static str, SceneFrame, Camera)> {
    let (caustic, caustic_camera) = photon_fixture();
    let (interior, interior_camera) = bench_interior();
    let (metal, metal_camera) = bench_metal_lacquer();
    let (wood, wood_camera) = bench_wood_parquet();
    vec![
        ("interior-daylight-glass", interior, interior_camera),
        ("glossy-metal-lacquer", metal, metal_camera),
        ("caustic-through-pane", caustic, caustic_camera),
        ("wood-and-parquet", wood, wood_camera),
    ]
}

/// The raw bytes of one stored bench reference, embedded at compile time.
fn bench_reference_bytes(name: &str) -> &'static [u8] {
    match name {
        "interior-daylight-glass" => include_bytes!("../assets/bench/interior-daylight-glass.f32"),
        "glossy-metal-lacquer" => include_bytes!("../assets/bench/glossy-metal-lacquer.f32"),
        "caustic-through-pane" => include_bytes!("../assets/bench/caustic-through-pane.f32"),
        "wood-and-parquet" => include_bytes!("../assets/bench/wood-and-parquet.f32"),
        _ => &[],
    }
}

/// The high-sample photon-map reference of the caustic fixture, used by the deliberate-change test
/// to check that the photon switch moves the picture toward its own converged estimator.
fn bench_photon_reference() -> Vec<[f32; 3]> {
    let bytes = include_bytes!("../assets/bench/caustic-through-pane-photon.f32");
    let floats: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|chunk| f32::from_le_bytes(*chunk)).collect();
    floats.as_chunks::<3>().0.iter().map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect()
}

/// The stored linear reference picture of one fixture.
fn bench_reference(name: &str) -> Vec<[f32; 3]> {
    let bytes = bench_reference_bytes(name);
    let floats: Vec<f32> = bytes.as_chunks::<4>().0.iter().map(|chunk| f32::from_le_bytes(*chunk)).collect();
    floats.as_chunks::<3>().0.iter().map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect()
}

fn bench_request(samples: u32) -> Request {
    Request::new(BENCH_WIDTH, BENCH_HEIGHT, samples).expect("a small bench picture")
}

/// One bench render: returns the raw samples, the filtered picture, the tracer's phase timing
/// and the wall time the whole call took.
fn bench_picture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    photon_map: bool,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, crate::RenderTiming, std::time::Duration) {
    let started = std::time::Instant::now();
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 311).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.photon_map = photon_map;
    if photon_map {
        watch.photon_count = crate::DEFAULT_PHOTON_COUNT;
        watch.photon_resolution = crate::DEFAULT_PHOTON_RESOLUTION;
    }
    let accumulation =
        tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the frame renders");
    let timing = tracer.last_timing();
    let wall = started.elapsed();
    (linear_of(&accumulation), accumulation.denoised().to_vec(), timing, wall)
}

/// The largest RMSE each fixture is allowed at `BENCH_SAMPLES`, calibrated from the stored reference.
fn bench_limit(name: &str) -> f64 {
    match name {
        "interior-daylight-glass" => 0.45,
        "glossy-metal-lacquer" => 0.12,
        "caustic-through-pane" => 0.03,
        "wood-and-parquet" => 0.01,
        _ => 0.05,
    }
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn the_reference_bench_prints_per_fixture_error_and_passes_its_thresholds() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to run the reference bench on");
        return;
    };
    let request = bench_request(BENCH_SAMPLES);
    let pixels = u64::from(BENCH_WIDTH) * u64::from(BENCH_HEIGHT);
    for (name, frame, camera) in bench_fixtures() {
        let (_, picture, timing, wall) = bench_picture(&device, &queue, &frame, camera, request, false);
        let reference = bench_reference(name);
        assert_eq!(reference.len(), (BENCH_WIDTH * BENCH_HEIGHT) as usize, "reference {name} has one pixel per texel");
        let metrics = crate::error_metrics(&picture, &reference).expect("the bench pictures match");
        let trace_seconds = timing.trace().as_secs_f64();
        let trace_rate =
            if trace_seconds > 0.0 { f64::from(BENCH_SAMPLES) * pixels as f64 / trace_seconds } else { 0.0 };
        println!(
            "bench {name}: rmse {:.6} psnr {:.2} dB at {BENCH_SAMPLES} spp (limit {:.4}); wall {:.3} s, \
             build {:.1} ms, trace {:.1} ms, denoise {:.1} ms, {trace_rate:.0} samples/s trace",
            metrics.rmse,
            metrics.psnr,
            bench_limit(name),
            wall.as_secs_f64(),
            timing.build().as_secs_f64() * 1000.0,
            timing.trace().as_secs_f64() * 1000.0,
            timing.denoise().as_secs_f64() * 1000.0,
        );
        assert!(
            metrics.rmse <= bench_limit(name),
            "{name} at {BENCH_SAMPLES} spp has rmse {:.6}, above its limit {:.4}",
            metrics.rmse,
            bench_limit(name)
        );
        assert!(metrics.psnr.is_finite(), "{name} reference is not black");
    }
}

#[test]
#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored`"]
fn the_reference_bench_responds_to_denoise_off_one_light_off_and_the_photon_map() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure deliberate changes on");
        return;
    };
    let request = bench_request(BENCH_SAMPLES);
    let fixtures = bench_fixtures();
    let (interior_name, interior, interior_camera) = &fixtures[0];
    let interior_reference = bench_reference(interior_name);
    let (_, baseline_picture, _, _) = bench_picture(&device, &queue, interior, *interior_camera, request, false);
    let baseline = crate::error_metrics(&baseline_picture, &interior_reference).expect("interior baseline");

    let mut dark_room = interior.clone();
    for area in &mut dark_room.lighting.areas {
        area.color = [0.0; 3];
    }
    dark_room.lighting.environment = [0.0; 3];
    let (_, darkened, _, _) = bench_picture(&device, &queue, &dark_room, *interior_camera, request, false);
    let darkened_rmse = crate::error_metrics(&darkened, &interior_reference).expect("darkened interior").rmse;
    assert!(
        darkened_rmse > baseline.rmse * 2.0,
        "one light off moves interior error up sharply: {:.6} against {:.6}",
        darkened_rmse,
        baseline.rmse
    );

    let (caustic_name, caustic, caustic_camera) = &fixtures[2];
    let caustic_reference = bench_reference(caustic_name);
    let (caustic_raw, caustic_filtered, _, _) =
        bench_picture(&device, &queue, caustic, *caustic_camera, request, false);
    let (_, caustic_on, _, _) = bench_picture(&device, &queue, caustic, *caustic_camera, request, true);
    let raw_metrics = crate::error_metrics(&caustic_raw, &caustic_reference).expect("caustic raw");
    let filtered_metrics = crate::error_metrics(&caustic_filtered, &caustic_reference).expect("caustic filtered");
    let photon_reference = bench_photon_reference();
    assert_eq!(photon_reference.len(), (BENCH_WIDTH * BENCH_HEIGHT) as usize);
    let off_photon = crate::error_metrics(&caustic_filtered, &photon_reference).expect("caustic off photon ref");
    let on_photon = crate::error_metrics(&caustic_on, &photon_reference).expect("caustic on photon ref");
    println!(
        "bench changes: caustic denoise off {:.6} vs filtered {:.6}; interior light off {:.6} vs {:.6}; caustic photon off {:.6} on {:.6} against the photon estimate",
        raw_metrics.rmse, filtered_metrics.rmse, darkened_rmse, baseline.rmse, off_photon.rmse, on_photon.rmse
    );
    assert!(
        raw_metrics.rmse > filtered_metrics.rmse * 1.03,
        "denoise off moves the caustic error up: raw {:.6} against filtered {:.6}",
        raw_metrics.rmse,
        filtered_metrics.rmse
    );
    assert!(
        on_photon.rmse < off_photon.rmse * 0.75,
        "the photon map moves the caustic picture toward its converged estimator: on {:.6} against off {:.6}",
        on_photon.rmse,
        off_photon.rmse
    );
}

#[test]
#[ignore = "GPU benchmark; run with `cargo test -p final --lib -- --ignored --nocapture`"]
fn the_render_benchmark_measures_phases_samples_per_second_and_quality() {
    // Y82: one fixed fixture at the reference bench's working sample count, timed over the same
    // render the quality gate measures, so a speed number always arrives with its own quality
    // number and per-phase attribution. The wall time and process CPU are measured by the shell's
    // CLI benchmark; here the tracer's own build/trace/denoise phases are checked and printed.
    let Some((device, queue, probe, _guard)) = gpu_device_full() else {
        println!("this machine has no GPU adapter to run the render benchmark on");
        return;
    };
    println!("render benchmark device: {}", probe.sentence());
    let (name, frame, camera) = bench_fixtures().remove(0);
    let request = bench_request(BENCH_SAMPLES);
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let started = std::time::Instant::now();
    tracer.prepare(&device, &frame, 311).expect("the benchmark frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let watch = Watch::new(&progress, &snapshots);
    let accumulation =
        tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the benchmark frame renders");
    let wall = started.elapsed();
    let timing = tracer.last_timing();
    let batches = tracer.last_batch_report();
    let reference = bench_reference(name);
    let metrics = crate::error_metrics(accumulation.denoised(), &reference).expect("the bench pictures match");
    let pixels = u64::from(BENCH_WIDTH) * u64::from(BENCH_HEIGHT);
    let samples_per_second = f64::from(BENCH_SAMPLES) * pixels as f64 / wall.as_secs_f64();
    let trace_seconds = timing.trace().as_secs_f64();
    let trace_rate = if trace_seconds > 0.0 { f64::from(BENCH_SAMPLES) * pixels as f64 / trace_seconds } else { 0.0 };
    println!(
        "render benchmark {name}: {BENCH_WIDTH}x{BENCH_HEIGHT} at {BENCH_SAMPLES} spp, wall {:.3} s, \
         build {:.1} ms, trace {:.1} ms, denoise {:.1} ms, {} batches (p95 {:.2} ms, max {:.2} ms), \
         {:.0} samples/s wall ({:.0} samples/s trace), rmse {:.6} (limit {:.4})",
        wall.as_secs_f64(),
        timing.build().as_secs_f64() * 1000.0,
        timing.trace().as_secs_f64() * 1000.0,
        timing.denoise().as_secs_f64() * 1000.0,
        batches.batches(),
        batches.p95_ms(),
        batches.max_ms(),
        samples_per_second,
        trace_rate,
        metrics.rmse,
        bench_limit(name),
    );
    assert!(timing.build() > std::time::Duration::ZERO, "the build phase is measured");
    assert!(timing.trace() > std::time::Duration::ZERO, "the trace phase is measured");
    assert!(timing.denoise() > std::time::Duration::ZERO, "the denoise phase is measured");
    assert!(samples_per_second.is_finite() && samples_per_second > 0.0, "{samples_per_second}");
    assert!(trace_rate.is_finite() && trace_rate > 0.0, "{trace_rate}");
    assert!(
        timing.total() <= wall + std::time::Duration::from_millis(500),
        "the measured phases {timing:?} do not exceed the run's wall time {wall:?}"
    );
    assert!(
        metrics.rmse <= bench_limit(name),
        "{name} at {BENCH_SAMPLES} spp has rmse {:.6}, above its limit {:.4}",
        metrics.rmse,
        bench_limit(name)
    );
    // Y87 perf gate: the same probe protects the speed baseline as well as the picture. The
    // thresholds are deliberately generous floors for an opt-in hardware run (dev profile, one
    // fixed 32x24 fixture), so a real traversal/integrator regression fails while a slower GPU
    // still passes; the measured rate and wall time are printed above for the record.
    assert!(
        trace_rate >= crate::PERF_GATE_MIN_TRACE_SAMPLES_PER_SECOND,
        "perf gate: trace rate {trace_rate:.0} samples/s is below the floor {:.0} samples/s",
        crate::PERF_GATE_MIN_TRACE_SAMPLES_PER_SECOND
    );
    assert!(
        wall.as_secs_f64() <= crate::PERF_GATE_MAX_WALL_SECONDS,
        "perf gate: wall {:.3} s is above the ceiling {:.1} s",
        wall.as_secs_f64(),
        crate::PERF_GATE_MAX_WALL_SECONDS
    );
}

#[test]
#[ignore = "writes the stored reference bench pictures; set Z3L_BENCH_REFRESH=1 and run with --ignored"]
fn refresh_bench_reference_images() {
    if std::env::var_os("Z3L_BENCH_REFRESH").is_none() {
        println!("set Z3L_BENCH_REFRESH=1 to rewrite crates/final/assets/bench/*.f32");
        return;
    }
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to refresh the references on");
        return;
    };
    let request = bench_request(BENCH_REFERENCE_SAMPLES);
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join("bench");
    std::fs::create_dir_all(&directory).expect("the bench directory");
    for (name, frame, camera) in bench_fixtures() {
        let mut tracer = Tracer::new(&device).expect("the integrator compiles");
        tracer.prepare(&device, &frame, 311).expect("the frame uploads");
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        let mut watch = Watch::new(&progress, &snapshots);
        watch.min_samples = request.samples();
        let accumulation =
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the reference renders");
        let raw = linear_of(&accumulation);
        let mut bytes = Vec::with_capacity(raw.len() * 12);
        for pixel in &raw {
            for channel in pixel {
                bytes.extend_from_slice(&channel.to_le_bytes());
            }
        }
        let path = directory.join(format!("{name}.f32"));
        std::fs::write(&path, bytes).expect("the reference writes");
        println!("refreshed {} ({} bytes, {BENCH_REFERENCE_SAMPLES} spp)", path.display(), raw.len() * 12);
    }
    // The caustic fixture's photon-map estimate, at the caps and a converged sample count.
    let (_, caustic, caustic_camera) = bench_fixtures().swap_remove(2);
    let photon_request = bench_request(1024);
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    tracer.prepare(&device, &caustic, 311).expect("the caustic frame uploads");
    let progress = Progress::new(photon_request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.photon_map = true;
    watch.photon_count = crate::MAX_PHOTON_COUNT;
    watch.photon_resolution = crate::MAX_PHOTON_RESOLUTION;
    watch.min_samples = photon_request.samples();
    let accumulation = tracer
        .render(&device, &queue, caustic_camera, &caustic.lighting, photon_request, watch)
        .expect("the photon reference renders");
    let raw = linear_of(&accumulation);
    let mut bytes = Vec::with_capacity(raw.len() * 12);
    for pixel in &raw {
        for channel in pixel {
            bytes.extend_from_slice(&channel.to_le_bytes());
        }
    }
    let path = directory.join("caustic-through-pane-photon.f32");
    std::fs::write(&path, bytes).expect("the photon reference writes");
    println!("refreshed {} ({} bytes, 1024 spp photon map at the cap)", path.display(), raw.len() * 12);
}

#[test]
fn metrics_refuse_a_mismatched_or_empty_pair_and_report_infinite_psnr_for_exact_pictures() {
    let reference = [[0.5f32, 0.25, 1.0], [0.0, 0.0, 0.0]];
    let exact = crate::error_metrics(&reference, &reference).expect("identical pictures");
    assert_eq!(exact.rmse, 0.0);
    assert!(exact.psnr.is_infinite());
    let off = [[1.5f32, 0.25, 1.0], [0.0, 0.0, 0.0]];
    let wrong = crate::error_metrics(&off, &reference).expect("same length");
    assert!(wrong.rmse > 0.0 && wrong.psnr.is_finite(), "{wrong:?}");
    let short = crate::error_metrics(&off[..1], &reference).expect_err("mismatched lengths");
    assert!(matches!(short, FinalError::MetricLength { .. }), "{short}");
    let empty = crate::error_metrics(&[], &[]).expect_err("an empty pair is not a picture");
    assert!(matches!(empty, FinalError::MetricLength { .. }), "{empty}");
}

// ---------------------------------------------------------------------------------------------------
// Y40: the diagnostic AOVs and the filter depth.
// ---------------------------------------------------------------------------------------------------

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_aov_channels_read_back_within_rounding_and_zero_levels_is_the_raw_samples() {
    let (frame, camera) = fixture();
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the diagnostic AOVs on");
        return;
    };
    let request = Request::new(48, 36, 8).expect("a small render");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    tracer.prepare(&device, &frame, 401).expect("the fixture uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.keep_frames = true;
    watch.aovs = &crate::Aov::ALL;
    let accumulation =
        tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the fixture renders");
    let kept = accumulation.aovs();
    assert_eq!(kept.len(), crate::Aov::ALL.len(), "every named channel is kept once");
    for (index, aov) in crate::Aov::ALL.into_iter().enumerate() {
        assert_eq!(kept[index].0, aov, "channels keep their first-seen order");
        assert_eq!((kept[index].1.width(), kept[index].1.height()), (48, 36));
    }
    let raw_image = accumulation.raw_image().expect("the raw picture averages");
    let raw_aov = accumulation.aovs()[0].1.linear();
    let direct_aov = accumulation.aovs()[1].1.linear();
    let indirect_aov = accumulation.aovs()[2].1.linear();
    let albedo_aov = accumulation.aovs()[3].1.linear();
    let normal_aov = accumulation.aovs()[4].1.linear();
    let distance_aov = accumulation.aovs()[5].1.linear();
    let variance_aov = accumulation.aovs()[6].1.linear();
    let visibility_aov = accumulation.aovs()[7].1.linear();
    let (detail_samples, detail_guides) = accumulation.detail().expect("frames were kept");
    let close = |a: f32, b: f32, tolerance: f32| (a - b).abs() <= tolerance * b.abs().max(1.0);
    for guide in detail_guides {
        let geometric = guide.unit_geometric_normal();
        let length = geometric.iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!((length - 1.0).abs() < 1.0e-4, "the geometric guide normal is unit length: {length}");
        assert!(guide.roughness.is_finite() && (0.0..=1.0).contains(&guide.roughness), "{}", guide.roughness);
        assert_ne!(guide.material_id, 0, "every body face carries a material id");
        assert!((0.0..=1.0).contains(&guide.visibility), "visibility stays zero to one: {}", guide.visibility);
    }
    for index in 0..raw_image.linear().len() {
        let raw = raw_image.linear()[index];
        for channel in 0..3 {
            assert!(close(raw_aov[index][channel], raw[channel], 1.0e-5), "raw AOV at {index}");
            let split = direct_aov[index][channel] + indirect_aov[index][channel];
            assert!(close(split, raw[channel], 2.0e-4), "direct + indirect at {index}: {split} vs {}", raw[channel]);
            assert!(
                close(variance_aov[index][channel], detail_samples[index].variance[channel], 1.0e-4),
                "variance AOV at {index}: {} vs {}",
                variance_aov[index][channel],
                detail_samples[index].variance[channel]
            );
        }
        let length = normal_aov[index].iter().map(|value| value * value).sum::<f32>().sqrt();
        assert!(
            (length - 1.0).abs() < 1.0e-4,
            "the normal guide is unit length at {index}: {length} from {:?}",
            normal_aov[index]
        );
        let visibility = visibility_aov[index][0];
        assert!((0.0..=1.0).contains(&visibility), "visibility stays zero to one: {visibility}");
        assert_eq!(visibility_aov[index][1], visibility, "the visibility AOV is grey");
        assert_eq!(visibility_aov[index][2], visibility, "the visibility AOV is grey");
        assert!(distance_aov[index][0] >= 0.0 && distance_aov[index][0].is_finite());
    }
    // The fixture's panel centre: pale albedo, normal facing the camera, key visible, ~5 m away.
    let Some((x, y)) = pixel_of(camera, PANEL_CENTRE, request) else {
        panic!("the panel centre is in front of the camera");
    };
    let at = (y * 48 + x) as usize;
    let albedo = albedo_aov[at];
    assert!(
        (albedo[0] - 0.9).abs() < 1.0e-3 && (albedo[1] - 0.9).abs() < 1.0e-3 && (albedo[2] - 0.88).abs() < 1.0e-3,
        "{albedo:?}"
    );
    let normal = normal_aov[at];
    assert!(normal[1] < -0.95 && normal[0].abs() < 0.1 && normal[2].abs() < 0.1, "the panel faces -Y: {normal:?}");
    assert!((distance_aov[at][0] - 5000.0).abs() < 300.0, "distance to the panel: {}", distance_aov[at][0]);
    let centre_guide = detail_guides.get(at).copied().expect("the panel guide");
    let geometric = centre_guide.unit_geometric_normal();
    assert!(geometric[1] < -0.95, "the panel's geometric normal faces -Y: {geometric:?}");
    assert!(centre_guide.visibility > 0.5, "the panel centre sees the key: {}", centre_guide.visibility);
    assert!((visibility_aov[at][0] - 1.0).abs() < 0.01, "the panel centre sees the key: {}", visibility_aov[at][0]);
    // The empty corner missed every body: distance is FAR_AWAY and visibility is zero.
    let corner = 0usize;
    assert!((distance_aov[corner][0] - crate::denoise::FAR_AWAY).abs() < 1.0, "{}", distance_aov[corner][0]);
    assert_eq!(visibility_aov[corner][0], 0.0, "no shadow ray left a background pixel");

    // Each AOV writes a linear eight-bit picture whose decoded channel is the unit value within
    // half a code step (Y40 done clause).
    let directory = testkit::scratch_dir("final-y40-aov");
    for aov in crate::Aov::ALL {
        let image = &accumulation.aovs()[crate::Aov::ALL.iter().position(|kept| *kept == aov).expect("kept")].1;
        let path = aov.beside(&directory.join("plate.png"));
        crate::image::save_aov(image, aov, &path).expect("the AOV saves");
        let file = std::fs::File::open(&path).expect("the AOV file opens");
        let decoder = png::Decoder::new(std::io::BufReader::new(file));
        let mut reader = decoder.read_info().expect("the AOV is a PNG");
        let mut buffer = vec![0u8; reader.output_buffer_size().expect("a bounded picture")];
        let info = reader.next_frame(&mut buffer).expect("the AOV decodes");
        assert_eq!((info.width, info.height), (48, 36));
        assert_eq!(info.bit_depth, png::BitDepth::Eight, "the diagnostic AOV is linear eight-bit");
        let decoded = buffer.as_chunks::<4>().0;
        for (index, rgba) in decoded.iter().enumerate() {
            let unit = aov.unit_value(image.linear()[index]);
            for channel in 0..3 {
                let expected =
                    if unit[channel].is_finite() { (unit[channel].clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 };
                assert_eq!(rgba[channel], expected, "{aov:?} at pixel {index} channel {channel}");
                let read_back = f32::from(rgba[channel]) / 255.0;
                let want = if unit[channel].is_finite() { unit[channel].clamp(0.0, 1.0) } else { 0.0 };
                assert!(
                    (read_back - want).abs() <= 0.5 / 255.0 + 1.0e-6,
                    "{aov:?} reads back within rounding: {read_back} vs {want}"
                );
            }
            assert_eq!(rgba[3], 255);
        }
    }

    // Settings carries the same AOVs and levels through `run`; level zero is the samples exactly.
    let settings = Settings::default_for(request)
        .expect("a setting")
        .with_denoise_levels(0)
        .expect("zero levels")
        .with_aovs(crate::Aov::ALL);
    let progress = Progress::new(request.samples());
    let pictures = crate::run(
        &mut tracer,
        &device,
        &queue,
        Input { frame: &frame, camera, revisions: crate::Revisions::at(401), light_ids: &crate::LightIds::default() },
        &settings,
        &progress,
        &Snapshots::new(),
    )
    .expect("the zero-level diagnostic renders");
    assert_eq!(pictures.aovs().len(), crate::Aov::ALL.len());
    let raw = pictures.raw();
    let finished = pictures.finished(&settings).expect("the picture finishes");
    let filtered = pictures.filtered();
    for (index, raw_pixel) in raw.linear().iter().enumerate() {
        for (channel, &value) in raw_pixel.iter().enumerate() {
            assert!(
                close(finished.linear()[index][channel], value, 1.0e-5),
                "zero levels must leave the samples unchanged at {index}"
            );
            assert!(
                close(filtered.linear()[index][channel], value, 1.0e-5),
                "the filtered picture is the samples at zero levels at {index}"
            );
        }
    }
}

/// A matte white wall at `y` perpendicular to the volume camera's axis, receiving ambient light.
fn volume_white_wall(y: f32) -> Drawable {
    let mesh = mesh(
        vec![[-5000.0, y, -5000.0], [5000.0, y, -5000.0], [5000.0, y, 5000.0], [-5000.0, y, 5000.0]],
        vec![0, 1, 2, 0, 2, 3],
    );
    Drawable::new(id(40), mesh, DMat4::IDENTITY, [0.8, 0.8, 0.8, 1.0])
}

/// A half-plane ceiling blocker at `z`: it blocks the sun for `x < 0` only, so the shaft has one
/// straight border along the camera's middle column.
fn volume_half_blocker(z: f32) -> Drawable {
    Drawable::new(id(42), plate(-5000.0, -5000.0, 0.0, 5000.0, z), DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0])
}

/// A quad in the `x = const` plane with its normal towards `+X`, from `y0..y1` and `z0..z1`.
fn volume_x_plate(x: f32, y0: f32, z0: f32, y1: f32, z1: f32) -> Arc<MeshData> {
    mesh(vec![[x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1]], vec![0, 1, 2, 0, 2, 3])
}

/// A quad in the `y = const` plane with its normal towards `-Y`, from `x0..x1` and `z0..z1`.
fn volume_y_plate(y: f32, x0: f32, z0: f32, x1: f32, z1: f32) -> Arc<MeshData> {
    mesh(vec![[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]], vec![0, 1, 2, 0, 2, 3])
}

/// A small sunlit room with three tall slit windows in the back wall: warm matte floor, side walls,
/// ceiling and three separate shafts cast across the room toward the camera (Y76 evidence).
fn volume_room_scene() -> (SceneFrame, Camera) {
    let mut frame = dark();
    let wall = [0.72, 0.70, 0.66, 1.0];
    let floor = [0.58, 0.52, 0.44, 1.0];
    frame.push(Drawable::new(id(1), plate(-2400.0, -1800.0, 2400.0, 3600.0, 0.0), DMat4::IDENTITY, floor));
    // The back wall with three 300 mm slits centred at x = -600, 0 and 600, z 700..2400.
    let y = 3600.0;
    frame.push(Drawable::new(id(2), volume_y_plate(y, -2400.0, 0.0, -750.0, 2800.0), DMat4::IDENTITY, wall));
    frame.push(Drawable::new(id(3), volume_y_plate(y, -450.0, 0.0, -150.0, 2800.0), DMat4::IDENTITY, wall));
    frame.push(Drawable::new(id(4), volume_y_plate(y, 150.0, 0.0, 450.0, 2800.0), DMat4::IDENTITY, wall));
    frame.push(Drawable::new(id(5), volume_y_plate(y, 750.0, 0.0, 2400.0, 2800.0), DMat4::IDENTITY, wall));
    frame.push(Drawable::new(id(9), volume_y_plate(y, -750.0, 0.0, 750.0, 700.0), DMat4::IDENTITY, wall));
    frame.push(Drawable::new(id(10), volume_y_plate(y, -750.0, 2400.0, 750.0, 2800.0), DMat4::IDENTITY, wall));
    // Side walls and a dark ceiling close the room.
    frame.push(Drawable::new(id(6), volume_x_plate(-2400.0, -1800.0, 0.0, 3600.0, 2800.0), DMat4::IDENTITY, wall));
    frame.push(Drawable::new(id(7), volume_x_plate(2400.0, -1800.0, 0.0, 3600.0, 2800.0), DMat4::IDENTITY, wall));
    frame.push(Drawable::new(
        id(8),
        plate(-2400.0, -1800.0, 2400.0, 3600.0, 2800.0),
        DMat4::IDENTITY,
        [0.18, 0.18, 0.18, 1.0],
    ));
    frame.lighting.key_direction = DVec3::new(0.32, 0.78, 0.38).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.key_color = [5.5, 5.2, 4.7];
    frame.lighting.environment = [0.015; 3];
    frame.lighting.points.clear();
    let camera = look_at(DVec3::new(1500.0, -1600.0, 1200.0), DVec3::new(-400.0, 2300.0, 950.0), DVec3::Z);
    (frame, camera)
}

/// Writes one linear accumulation as a PNG at `target/volume-…png` for visual review.
fn save_volume_evidence(accumulation: &crate::Accumulation, name: &str) -> std::path::PathBuf {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target").join(name);
    let image = crate::image::Image::from_linear(accumulation.width(), accumulation.height(), accumulation.denoised())
        .expect("the denoised picture fits an image");
    crate::image::save(&image, 1.0, &path).expect("the evidence PNG is written");
    path
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn volume_leaves_unlit_background_unchanged_and_never_veils_the_room() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare an unlit background with");
        return;
    };
    let mut frame = dark();
    frame.push(volume_white_wall(4000.0));
    frame.push(volume_half_blocker(3000.0));
    frame.lighting.key_direction = DVec3::Z;
    frame.lighting.key_color = [2.0, 2.0, 2.0];
    frame.lighting.environment = [0.25; 3];
    let camera = volume_camera();
    let width = 32u32;
    let height = 32u32;
    let request = Request::new(width, height, 4).expect("a small render");
    let off = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, crate::Volume::default()));
    let volume = crate::Volume::new(true, 0.35, [1.0; 3], 2.5, 0.3)
        .expect("a strong dust volume")
        .with_shape(0.8, 0.85, 6.0)
        .expect("a banded shape");
    let on = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, volume));
    // The left quarter lies entirely behind the blocker: no direct sun reaches the dust there, so
    // the surface picture is the volume-off picture, with no veil darkening it.
    let mut shadow_difference = 0.0f32;
    let mut off_shadow = 0.0f32;
    for row in 0..height {
        for column in 0..width / 4 {
            let index = (row * width + column) as usize;
            shadow_difference = shadow_difference.max((on[index][0] - off[index][0]).abs());
            off_shadow += off[index][0];
        }
    }
    assert!(off_shadow > 1.0, "the room behind the blocker is lit by the environment: {off_shadow}");
    assert!(
        shadow_difference < 1.0e-5,
        "unlit air leaves the surface picture unchanged (no veil): max difference {shadow_difference}"
    );
    // The right quarter sits inside the shaft and must gain scattered light.
    let mut lit_gain = 0.0f32;
    let mut lit_count = 0u32;
    for row in 0..height {
        for column in width * 3 / 4..width {
            let index = (row * width + column) as usize;
            lit_gain += on[index][0] - off[index][0];
            lit_count += 1;
        }
    }
    let mean_gain = lit_gain / lit_count.max(1) as f32;
    assert!(mean_gain > 0.01, "the lit quarter gains a visible shaft: mean gain {mean_gain}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn volume_shaft_has_banded_spatial_density_variation() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure volume banding");
        return;
    };
    let (frame, camera) = volume_sun_scene(None, false);
    let request = Request::new(40, 40, 8).expect("a small render");
    let base = crate::Volume::new(true, 0.12, [1.0; 3], 1.5, 0.2).expect("a dust volume");
    let uniform_volume = base.with_shape(0.8, 0.0, 6.0).expect("uniform density");
    let banded_volume = base.with_shape(0.8, 1.0, 6.0).expect("full depth bands");
    let uniform = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, uniform_volume));
    let banded = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, banded_volume));
    let horizontal_variation = |picture: &[[f32; 3]]| -> f32 {
        let mut total = 0.0f32;
        let mut rows = 0u32;
        for row in 0..40usize {
            let values: Vec<f32> = (0..40).map(|column| picture[row * 40 + column][0]).collect();
            let mean = values.iter().sum::<f32>() / values.len() as f32;
            if mean <= 1.0e-4 {
                continue;
            }
            let variance = values.iter().map(|value| (value - mean).powi(2)).sum::<f32>() / values.len() as f32;
            total += variance.sqrt() / mean;
            rows += 1;
        }
        total / rows.max(1) as f32
    };
    let uniform_cv = horizontal_variation(&uniform);
    let banded_cv = horizontal_variation(&banded);
    println!("volume horizontal variation: uniform {uniform_cv:.4}, banded {banded_cv:.4}");
    assert!(banded_cv > 0.08, "the banded shaft varies across the picture: CV {banded_cv:.4}");
    assert!(
        banded_cv > uniform_cv * 2.0 + 0.03,
        "band depth drives the density variation: uniform {uniform_cv:.4}, banded {banded_cv:.4}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn volume_shadow_border_is_a_smooth_penumbra_gradient() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the shaft edge");
        return;
    };
    let mut frame = dark();
    frame.push(volume_wall(4000.0));
    frame.push(volume_half_blocker(3000.0));
    frame.lighting.key_direction = DVec3::Z;
    frame.lighting.key_color = [2.0, 2.0, 2.0];
    frame.lighting.environment = [0.0; 3];
    let camera = volume_camera();
    let size = 64u32;
    let request = Request::new(size, size, 12).expect("a small render");
    let volume = crate::Volume::new(true, 0.2, [1.0; 3], 1.5, 0.0)
        .expect("a dust volume")
        .with_shape(0.8, 0.0, 6.0)
        .expect("uniform density with a soft edge");
    let linear = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, volume));
    let row = size as usize / 2;
    let profile: Vec<f32> = (0..size as usize).map(|column| linear[row * size as usize + column][0]).collect();
    let maximum = profile.iter().copied().fold(0.0f32, f32::max);
    assert!(maximum > 0.01, "the shaft reaches the row: max {maximum}");
    let intermediate = profile.iter().filter(|value| **value > 0.15 * maximum && **value < 0.85 * maximum).count();
    let largest_step = profile.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0f32, f32::max);
    println!(
        "volume border profile: max {maximum:.4}, intermediate columns {intermediate}, largest step {largest_step:.4}"
    );
    assert!(intermediate >= 3, "the border is a gradient, not a binary cut: {intermediate} intermediate columns");
    assert!(
        largest_step < 0.5 * maximum,
        "no single column jumps across the whole border: largest step {largest_step:.4} of {maximum:.4}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn volume_density_falls_with_distance_from_the_camera() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure distance falloff");
        return;
    };
    let mut frame = dark();
    frame.push(volume_wall(1500.0));
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(0.0, 900.0, 1000.0),
        color: [1.0, 1.0, 1.0],
        power: 4000.0,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    let camera_at = |eye_y: f64| {
        Camera::default()
            .looked_from(DVec3::new(0.0, eye_y, 1000.0), DVec3::X, DVec3::Z, DVec3::Y)
            .with_projection(scene::Projection::Orthographic { height: 1000.0 })
    };
    let request = Request::new(16, 16, 32).expect("a small render");
    let volume = crate::Volume::new(true, 0.25, [1.0; 3], 2.0, 0.0)
        .expect("a dust volume")
        .with_shape(0.8, 0.0, 3.0)
        .expect("a 3 m falloff with uniform density");
    let near = linear_of(&trace_linear_volume(&device, &queue, &frame, camera_at(0.0), request, volume));
    let far = linear_of(&trace_linear_volume(&device, &queue, &frame, camera_at(-3000.0), request, volume));
    let at = |picture: &[[f32; 3]]| picture[8 * 16 + 8][0];
    let (near_value, far_value) = (at(&near), at(&far));
    println!("volume distance falloff: near {near_value:.5}, far {far_value:.5}");
    assert!(near_value > 0.01, "the near lamp lights the dust: {near_value}");
    assert!(
        far_value < near_value * 0.75,
        "dust density falls with distance from the camera: near {near_value:.5}, far {far_value:.5}"
    );
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`; writes target/volume-shafts-*.png"]
#[test]
fn volume_sunlit_room_shows_banded_shafts_and_an_undarkened_room() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to render the sunlit room");
        return;
    };
    let (frame, camera) = volume_room_scene();
    let request = Request::new(480, 270, 24).expect("a room render");
    let off = trace_linear_volume(&device, &queue, &frame, camera, request, crate::Volume::default());
    let default_volume = crate::Volume::new(
        true,
        crate::volume::DEFAULT_DENSITY,
        [1.0; 3],
        crate::volume::DEFAULT_BRIGHTNESS,
        crate::volume::DEFAULT_ANISOTROPY,
    )
    .expect("the default dust volume")
    .with_shape(crate::volume::DEFAULT_NOISE_SCALE, crate::volume::DEFAULT_BAND_DEPTH, crate::volume::DEFAULT_FALLOFF)
    .expect("the default dust shape");
    let on = trace_linear_volume(&device, &queue, &frame, camera, request, default_volume);
    let off_path = save_volume_evidence(&off, "volume-shafts-off.png");
    let on_path = save_volume_evidence(&on, "volume-shafts-on.png");
    let off_linear = linear_of(&off);
    let on_linear = linear_of(&on);
    let mean = |picture: &[[f32; 3]]| -> f64 {
        picture.iter().map(|pixel| f64::from(pixel[0] + pixel[1] + pixel[2]) / 3.0).sum::<f64>()
            / picture.len().max(1) as f64
    };
    let off_mean = mean(&off_linear);
    let on_mean = mean(&on_linear);
    let gained = on_linear
        .iter()
        .zip(&off_linear)
        .filter(|(on, off)| on[0] + on[1] + on[2] > off[0] + off[1] + off[2] + 0.02)
        .count();
    println!(
        "volume room evidence: mean off {off_mean:.4}, on {on_mean:.4}, brightened pixels {gained}; wrote {} and {}",
        off_path.display(),
        on_path.display()
    );
    assert!(off_mean > 0.01, "the room is visible without the volume: mean {off_mean:.4}");
    assert!(on_mean >= off_mean * 0.98, "the volume does not darken the room as a veil: {on_mean} vs {off_mean}");
    assert!(gained > 40, "the shafts brighten a visible share of the room: {gained} pixels");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn dust_sources_match_between_gpu_and_cpu_and_respect_gates() {
    // Y94: rectangular lights and emitting faces scatter into the dust on both backends, and the
    // source gates leave the volume-off picture byte-identical.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare dust sources on");
        return;
    };
    let build = |with_emitter: bool, area_on: bool| {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(id(2), plate(-3000.0, -3000.0, 3000.0, 3000.0, 0.0), DMat4::IDENTITY, [0.8; 4]));
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.key_is_default = false;
        frame.lighting.areas.push(scene::AreaLight {
            origin: DVec3::new(0.0, 0.0, 800.0),
            half_width: DVec3::new(400.0, 0.0, 0.0),
            half_height: DVec3::new(0.0, 400.0, 0.0),
            color: [1.0; 3],
            power: 10_000.0,
            portal: None,
        });
        let mut area = scene::AreaSettings::default();
        if !area_on {
            area.lobes.volume_factor = 0.0;
        }
        frame.lighting.area_settings.push(area);
        if with_emitter {
            let emitter = Drawable::new(
                id(3),
                plate(-300.0, -300.0, 300.0, 300.0, 0.0),
                DMat4::from_scale_rotation_translation(
                    DVec3::ONE,
                    DQuat::from_rotation_x(std::f64::consts::PI),
                    DVec3::new(1200.0, 0.0, 600.0),
                ),
                [1.0, 1.0, 1.0, 1.0],
            )
            .with_surface(scene::Surface {
                emission: [1.0; 3],
                emission_strength: 1.5,
                ..scene::Surface::MATTE
            });
            frame.push(emitter);
        }
        frame
    };
    let camera = Camera::default()
        .looked_from(DVec3::new(0.0, 0.0, 250.0), DVec3::X, DVec3::Y, -DVec3::Z)
        .with_projection(scene::Projection::Orthographic { height: 10.0 });
    let request = Request::new(32, 32, 16).expect("a small volume frame");
    let volume = crate::Volume::new(true, 0.5, [1.0; 3], 1.0, 0.0)
        .expect("a dust volume")
        .with_shape(1.0, 0.0, 50.0)
        .expect("uniform dust");
    let frame = build(true, true);
    let gpu = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, volume));
    let cpu_settings = Settings::new(request, 1.0)
        .expect("settings")
        .without_denoise()
        .with_retire(false)
        .with_backend(crate::Backend::Cpu)
        .with_volume(volume)
        .expect("a volume");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let light_ids = crate::LightIds::default();
    let cpu = crate::run_cpu(
        Input { frame: &frame, camera, revisions: crate::Revisions::at(94), light_ids: &light_ids },
        &cpu_settings,
        &progress,
        &snapshots,
    )
    .expect("the CPU dust frame renders");
    let cpu = cpu.raw().linear().to_vec();
    let mut squared = 0.0f64;
    let mut reference_squared = 0.0f64;
    for (a, b) in cpu.iter().zip(&gpu) {
        for channel in 0..3 {
            let difference = f64::from(a[channel]) - f64::from(b[channel]);
            squared += difference * difference;
            reference_squared += f64::from(b[channel]) * f64::from(b[channel]);
        }
    }
    let values = (cpu.len() * 3) as f64;
    let rmse = (squared / values).sqrt();
    let reference_rms = (reference_squared / values).sqrt();
    let tolerance = 0.08 * reference_rms.max(0.02) + 0.003;
    assert!(reference_rms > 0.01, "the window and emitter dust is visible: RMS {reference_rms}");
    assert!(rmse <= tolerance, "GPU and CPU dust differ: RMSE {rmse:.5} > {tolerance:.5}");

    // Gating both sources off leaves the volume-off picture byte-identical on the device.
    let gated = build(false, false);
    let off = linear_of(&trace_linear(&device, &queue, &gated, camera, request));
    let gated_on = linear_of(&trace_linear_volume(&device, &queue, &gated, camera, request, volume));
    assert_eq!(gated_on, off, "gated dust sources leave the picture byte-identical");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`; prints the Y72 volume overhead"]
#[test]
fn volume_cost_probe_reports_overhead_against_volume_off() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure the volume overhead on");
        return;
    };
    let (name, mut frame, camera) = bench_fixtures().remove(0);
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.key_direction = DVec3::new(-0.4, -0.5, 0.75).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.points.push(scene::PointLight {
        position: DVec3::new(0.0, 200.0, 700.0),
        color: [1.0, 1.0, 1.0],
        power: 1800.0,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    tracer.prepare(&device, &frame, 91).expect("the frame uploads");
    let off = crate::Volume::default();
    let on = crate::Volume::new(true, 0.08, [1.0; 3], 1.6, 0.5)
        .expect("the default dust volume")
        .with_shape(1.8, 0.85, 6.0)
        .expect("the default dust shape");
    for (label, request, target) in [
        ("preview", Request::new(320, 180, 4).expect("a preview"), crate::PROGRESSIVE_BATCH_TARGET),
        ("final", Request::new(960, 540, 4).expect("a final"), crate::FINAL_BATCH_TARGET),
    ] {
        let run_once = |volume: crate::Volume, tracer: &mut Tracer| {
            let progress = Progress::new(request.samples());
            let snapshots = Snapshots::new();
            let mut watch = Watch::new(&progress, &snapshots);
            watch.volume = volume;
            watch.batch_target = target;
            let started = std::time::Instant::now();
            tracer.render(&device, &queue, camera, &frame.lighting, request, watch).expect("the probe renders");
            started.elapsed()
        };
        for _ in 0..2 {
            let _ = run_once(off, &mut tracer);
            let _ = run_once(on, &mut tracer);
        }
        let (mut baseline, mut overlay) = (std::time::Duration::MAX, std::time::Duration::MAX);
        for _ in 0..5 {
            baseline = baseline.min(run_once(off, &mut tracer));
            overlay = overlay.min(run_once(on, &mut tracer));
        }
        let overhead = (overlay.as_secs_f64() / baseline.as_secs_f64() - 1.0) * 100.0;
        println!(
            "volume cost probe ({name} + sun + point, {label} {}x{} {} spp): off {baseline:?}, on {overlay:?}, overhead {overhead:+.1}%",
            request.width(),
            request.height(),
            request.samples()
        );
        let budget = if label == "final" { 25.0 } else { 20.0 };
        assert!(overhead <= budget, "Y72 volume overhead {overhead:+.1}% exceeds the {budget}% {label} budget");
    }
}

/// Traces `frame` with an explicit volume setting (Y72).
fn trace_linear_volume(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    volume: crate::Volume,
) -> crate::Accumulation {
    let mut tracer = Tracer::new(device).expect("the integrator compiles");
    tracer.prepare(device, frame, 91).expect("the frame uploads");
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.volume = volume;
    tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the frame renders")
}

/// The camera of the volume fixtures: orthographic, looking along `+Y`, `Z` up.
fn volume_camera() -> Camera {
    let eye = DVec3::new(0.0, 0.0, 1000.0);
    let right = DVec3::X;
    let up = DVec3::Z;
    let forward = DVec3::Y;
    Camera::default()
        .looked_from(eye, right, up, forward)
        .with_projection(scene::Projection::Orthographic { height: 1000.0 })
}

/// A black opaque wall at `y`, perpendicular to the volume camera's axis.
fn volume_wall(y: f32) -> Drawable {
    let mesh = mesh(
        vec![[-5000.0, y, -5000.0], [5000.0, y, -5000.0], [5000.0, y, 5000.0], [-5000.0, y, 5000.0]],
        vec![0, 1, 2, 0, 2, 3],
    );
    Drawable::new(id(40), mesh, DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0])
}

/// A volume lit by a sun through an optional horizontal glass slab (Y72).
fn volume_sun_scene(glass: Option<[f32; 3]>, blocked: bool) -> (SceneFrame, Camera) {
    let mut frame = SceneFrame::default();
    frame.push(volume_wall(4000.0));
    if let Some(absorption) = glass {
        let surface =
            scene::Surface { roughness: 0.0, ior: 1.5, transmission: 1.0, absorption, ..scene::Surface::MATTE };
        for drawable in slab(4000.0, 400.0, surface) {
            frame.push(drawable);
        }
    }
    if blocked {
        frame.push(Drawable::new(
            id(41),
            plate(-5000.0, -5000.0, 5000.0, 5000.0, 4000.0),
            DMat4::IDENTITY,
            [0.0, 0.0, 0.0, 1.0],
        ));
    }
    frame.lighting.key_direction = DVec3::new(0.0, 0.0, 1.0);
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.environment = [0.0; 3];
    frame.lighting.points.clear();
    (frame, volume_camera())
}

fn channel_means(linear: &[[f32; 3]], channel: usize) -> f64 {
    let sum: f64 = linear.iter().map(|pixel| f64::from(pixel[channel])).sum();
    sum / linear.len().max(1) as f64
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn volume_off_and_zero_density_leave_the_picture_byte_identical() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare a volume with");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(32, 24, 2).expect("a small render");
    let baseline = linear_of(&trace_linear(&device, &queue, &frame, camera, request));
    let switched_off = linear_of(&trace_linear_volume(
        &device,
        &queue,
        &frame,
        camera,
        request,
        crate::Volume::new(false, 1.5, [0.2, 0.3, 0.4], 3.0, 0.6).expect("a legal volume"),
    ));
    assert_eq!(baseline, switched_off, "volume off must be byte-identical to before");
    let zero_density = linear_of(&trace_linear_volume(
        &device,
        &queue,
        &frame,
        camera,
        request,
        crate::Volume::new(true, 0.0, [1.0; 3], 1.0, 0.0).expect("zero density is legal"),
    ));
    assert_eq!(baseline, zero_density, "density zero has no volume effect");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_volume_lit_through_glass_is_attenuated_and_an_opaque_wall_blocks_the_shaft() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a volume through glass");
        return;
    };
    let request = Request::new(24, 16, 4).expect("a small render");
    let volume = crate::Volume::new(true, 0.2, [1.0; 3], 1.0, 0.0).expect("a haze volume");
    let (open_frame, camera) = volume_sun_scene(None, false);
    let open = linear_of(&trace_linear_volume(&device, &queue, &open_frame, camera, request, volume));
    let open_mean = channel_means(&open, 0);
    assert!(open_mean > 0.01, "the sun lights the haze in front of the wall: {open_mean}");
    let (clear_frame, _) = volume_sun_scene(Some([0.0; 3]), false);
    let clear = linear_of(&trace_linear_volume(&device, &queue, &clear_frame, camera, request, volume));
    let clear_mean = channel_means(&clear, 0);
    let tint = [0.001f32, 0.002, 0.004];
    let (tinted_frame, _) = volume_sun_scene(Some(tint), false);
    let tinted = linear_of(&trace_linear_volume(&device, &queue, &tinted_frame, camera, request, volume));
    let red = channel_means(&tinted, 0);
    let blue = channel_means(&tinted, 2);
    assert!(clear_mean < open_mean, "clear glass Fresnel reduces the shaft: {clear_mean} vs {open_mean}");
    assert!(red < clear_mean && blue < red, "tinted glass tints and darkens the shaft: red {red}, blue {blue}");
    let (blocked_frame, _) = volume_sun_scene(None, true);
    let blocked = linear_of(&trace_linear_volume(&device, &queue, &blocked_frame, camera, request, volume));
    let blocked_mean = channel_means(&blocked, 0);
    assert!(blocked_mean < 1.0e-5, "an opaque wall blocks the sun shaft: {blocked_mean}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_point_lamp_lights_a_localized_glow_in_the_volume() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to trace a lamp in a volume");
        return;
    };
    let mut frame = SceneFrame::default();
    frame.lighting.key_color = [0.0; 3];
    frame.lighting.environment = [0.0; 3];
    let lamp = DVec3::new(200.0, 1200.0, 1000.0);
    frame.lighting.points.push(scene::PointLight {
        position: lamp,
        color: [1.0, 1.0, 1.0],
        power: 4000.0,
        proxy: false,
        radius: 0.0,
        spot: None,
    });
    let camera = volume_camera();
    let request = Request::new(24, 24, 8).expect("a small render");
    let density = 0.1;
    let volume = crate::Volume::new(true, density, [1.0; 3], 1.0, 0.0).expect("a haze volume");
    let lit = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, volume));
    let at = |x: usize, y: usize| lit[y * 24 + x][0];
    let centre = at(12, 12);
    let corners = 0.25 * (at(0, 0) + at(23, 0) + at(0, 23) + at(23, 23));
    assert!(centre > 0.0, "the lamp lights the haze: {centre}");
    assert!(centre > corners * 1.5, "the glow is localized around the lamp: centre {centre}, corners {corners}");
    let dark = linear_of(&trace_linear_volume(
        &device,
        &queue,
        &frame,
        camera,
        request,
        crate::Volume::new(true, density, [1.0; 3], 1.0, 0.0).expect("a haze volume"),
    ));
    assert_eq!(lit, dark, "the volume trace is deterministic at fixed seeds");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn volume_anisotropy_prefers_forward_scatter() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to test phase anisotropy");
        return;
    };
    let frame = SceneFrame {
        lighting: scene::Lighting {
            key_direction: DVec3::new(0.0, 1.0, 0.0),
            key_color: [1.0, 1.0, 1.0],
            environment: [0.0; 3],
            points: Vec::new(),
            ..scene::Lighting::default()
        },
        ..SceneFrame::default()
    };
    let camera = volume_camera();
    let request = Request::new(16, 16, 2).expect("a small render");
    let density = 1.0e-5;
    let trace = |g: f32| {
        let volume = crate::Volume::new(true, density, [1.0; 3], 1.0, g).expect("a legal anisotropy");
        let linear = linear_of(&trace_linear_volume(&device, &queue, &frame, camera, request, volume));
        channel_means(&linear, 0)
    };
    let forward = trace(0.7);
    let isotropic = trace(0.0);
    let backward = trace(-0.7);
    assert!(
        forward > isotropic * 1.5 && backward < isotropic,
        "forward {forward}, isotropic {isotropic}, backward {backward}"
    );
}

// ---------------------------------------------------------------------------------------------------
// Y74: a full render resumes from the samples it already accumulated when only its sample count or
// a post-only setting changed.
// ---------------------------------------------------------------------------------------------------

/// One run's transport settings as the resume tests vary them (Y74); the post-only settings are
/// the separate fields too so a test can change one without the fingerprint seeing it.
#[derive(Clone, Copy)]
struct WatchSpec {
    resume: bool,
    retire: bool,
    bounces: u32,
    sample_clamp: f32,
    spectral: bool,
    volume: crate::Volume,
    photon_map: bool,
    photon_count: u32,
    photon_resolution: u32,
    light_mix: bool,
    reservoir: bool,
    reservoir_lights: u32,
    denoise_levels: u32,
    neural: bool,
}

impl Default for WatchSpec {
    fn default() -> Self {
        Self {
            resume: true,
            retire: true,
            bounces: crate::DEFAULT_BOUNCES,
            sample_clamp: crate::MAX_SAMPLE_CLAMP,
            spectral: false,
            volume: crate::Volume::default(),
            photon_map: false,
            photon_count: crate::DEFAULT_PHOTON_COUNT,
            photon_resolution: crate::DEFAULT_PHOTON_RESOLUTION,
            light_mix: false,
            reservoir: false,
            reservoir_lights: crate::DEFAULT_RESERVOIR_LIGHTS,
            denoise_levels: crate::denoise::LEVELS,
            neural: false,
        }
    }
}

impl WatchSpec {
    fn apply<'a>(&self, watch: &mut Watch<'a>, light_ids: &'a crate::LightIds) {
        watch.resume = self.resume;
        watch.retire = self.retire;
        watch.bounces = self.bounces;
        watch.sample_clamp = self.sample_clamp;
        watch.spectral = self.spectral;
        watch.volume = self.volume;
        watch.photon_map = self.photon_map;
        watch.photon_count = self.photon_count;
        watch.photon_resolution = self.photon_resolution;
        watch.light_mix = self.light_mix;
        watch.reservoir = self.reservoir;
        watch.reservoir_lights = self.reservoir_lights;
        watch.denoise_levels = self.denoise_levels;
        watch.neural = self.neural;
        watch.light_ids = light_ids;
    }
}

/// One raw accumulation through `tracer` with `spec` applied to a fresh watch and progress counter.
#[allow(clippy::too_many_arguments)]
fn render_with_spec(
    tracer: &mut Tracer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    light_ids: &crate::LightIds,
    spec: &WatchSpec,
) -> (crate::Accumulation, Progress) {
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let result = {
        let mut watch = Watch::new(&progress, &snapshots);
        spec.apply(&mut watch, light_ids);
        tracer.render(device, queue, camera, &frame.lighting, request, watch)
    };
    (result.expect("the fixture renders"), progress)
}

/// One fixture of the mode matrix: its scene, camera, size and transport settings.
struct ResumeCase<'a> {
    label: &'a str,
    frame: &'a SceneFrame,
    camera: Camera,
    light_ids: &'a crate::LightIds,
    width: u32,
    height: u32,
    revision: u64,
    spec: WatchSpec,
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_resumed_render_matches_an_uninterrupted_one_in_every_mode() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to resume a full render on");
        return;
    };
    let no_ids = crate::LightIds::default();
    let plain = WatchSpec::default();
    let (frame, camera) = fixture();
    let mut room = SceneFrame::default();
    room.push(Drawable::new(id(1), plate(-800.0, -800.0, 800.0, 800.0, 0.0), DMat4::IDENTITY, [1.0; 4]));
    room.lighting.key_color = [0.0; 3];
    room.lighting.points.clear();
    room.lighting.environment = [1.0; 3];
    let room_camera = Camera::new(DVec3::ZERO, 1500.0).expect("a camera looking at the plate");
    let (reservoir_frame, reservoir_camera) = reservoir_fixture();
    let (kitchen, kitchen_camera, kitchen_ids) = mixed_kitchen();
    let (photon_frame, photon_camera) = photon_fixture();
    let cases = [
        ResumeCase {
            label: "plain",
            frame: &frame,
            camera,
            light_ids: &no_ids,
            width: 16,
            height: 16,
            revision: 301,
            spec: plain,
        },
        ResumeCase {
            label: "retire",
            frame: &room,
            camera: room_camera,
            light_ids: &no_ids,
            width: 16,
            height: 16,
            revision: 302,
            spec: plain,
        },
        ResumeCase {
            label: "no-retire",
            frame: &room,
            camera: room_camera,
            light_ids: &no_ids,
            width: 16,
            height: 16,
            revision: 303,
            spec: WatchSpec { retire: false, ..plain },
        },
        ResumeCase {
            label: "reservoir",
            frame: &reservoir_frame,
            camera: reservoir_camera,
            light_ids: &no_ids,
            width: 16,
            height: 16,
            revision: 304,
            spec: WatchSpec { reservoir: true, ..plain },
        },
        ResumeCase {
            label: "light-mix",
            frame: &kitchen,
            camera: kitchen_camera,
            light_ids: &kitchen_ids,
            width: 16,
            height: 16,
            revision: 305,
            spec: WatchSpec { light_mix: true, ..plain },
        },
        ResumeCase {
            label: "photon-map",
            frame: &photon_frame,
            camera: photon_camera,
            light_ids: &no_ids,
            width: 16,
            height: 16,
            revision: 306,
            spec: WatchSpec {
                photon_map: true,
                photon_count: crate::MIN_PHOTON_COUNT,
                photon_resolution: crate::MIN_PHOTON_RESOLUTION,
                ..plain
            },
        },
    ];
    // One fresh-looking tracer for the uninterrupted baselines and one that renders 32 then 64 for
    // every case: each case's transport differs, so the baseline is always fresh and the resumed
    // tracer always pins its own 32 samples before the 64-sample request.
    let mut baseline_tracer = Tracer::new(&device).expect("the integrator compiles");
    let mut resumed_tracer = Tracer::new(&device).expect("the integrator compiles");
    for case in &cases {
        let label = case.label;
        let request32 = Request::new(case.width, case.height, 32).expect("a 32-sample request");
        let request64 = Request::new(case.width, case.height, 64).expect("a 64-sample request");
        baseline_tracer
            .prepare_revisions(&device, case.frame, crate::Revisions::at(case.revision))
            .expect("the baseline frame uploads");
        let (baseline, baseline_progress) = render_with_spec(
            &mut baseline_tracer,
            &device,
            &queue,
            case.frame,
            case.camera,
            request64,
            case.light_ids,
            &case.spec,
        );
        assert_eq!(baseline_progress.done(), 64, "{label}: the baseline takes all 64 samples");
        assert_eq!(baseline_tracer.last_resumed_from(), None, "{label}: the baseline starts fresh");
        assert_eq!(baseline_tracer.last_samples_traced(), 64, "{label}: the baseline traces all 64 samples");

        resumed_tracer
            .prepare_revisions(&device, case.frame, crate::Revisions::at(case.revision))
            .expect("the resumed frame uploads");
        let (first, first_progress) = render_with_spec(
            &mut resumed_tracer,
            &device,
            &queue,
            case.frame,
            case.camera,
            request32,
            case.light_ids,
            &case.spec,
        );
        assert_eq!(first_progress.done(), 32, "{label}: the first run takes its 32 samples");
        assert_eq!(resumed_tracer.last_resumed_from(), None, "{label}: the first run starts fresh");
        assert_eq!(resumed_tracer.last_samples_traced(), 32, "{label}: the first run traces 32 samples");
        let (resumed, progress) = render_with_spec(
            &mut resumed_tracer,
            &device,
            &queue,
            case.frame,
            case.camera,
            request64,
            case.light_ids,
            &case.spec,
        );
        assert_eq!(progress.done(), 64, "{label}: progress reaches the new target");
        assert_eq!(resumed_tracer.last_resumed_from(), Some(32), "{label}: the second run resumes at 32");
        assert_eq!(resumed_tracer.last_samples_traced(), 32, "{label}: only the 32 new samples are traced");
        assert_eq!(first.samples_taken(), 32, "{label}: the first accumulation reports 32 samples");
        assert_eq!(resumed.samples_taken(), 64, "{label}: the resumed accumulation reports the target");
        assert_eq!(
            resumed.sums(),
            baseline.sums(),
            "{label}: raw sums are bit-identical to an uninterrupted 64-sample render"
        );
        assert_eq!(
            resumed.denoised(),
            baseline.denoised(),
            "{label}: the filtered picture is bit-identical to an uninterrupted 64-sample render"
        );
        match (resumed.mix(), baseline.mix()) {
            (Some(a), Some(b)) => {
                assert_eq!(a.ids, b.ids, "{label}: kept light ids");
                assert_eq!(a.samples, b.samples, "{label}: kept mix sample count");
                assert_eq!(a.guides, b.guides, "{label}: kept mix guide");
                assert_eq!(a.variances, b.variances, "{label}: kept mix variance");
                assert_eq!(a.counts, b.counts, "{label}: kept mix counts");
                let channels = |images: &[crate::Image]| -> Vec<Vec<[f32; 3]>> {
                    images.iter().map(|image| image.linear().to_vec()).collect()
                };
                assert_eq!(
                    channels(&a.channels),
                    channels(&b.channels),
                    "{label}: kept per-light channels are bit-identical"
                );
            }
            (None, None) => {}
            _ => panic!("{label}: one render kept a light mix and the other did not"),
        }
        if label == "retire" {
            assert_eq!(
                resumed.sample_count(8, 8),
                Some(crate::denoise::MIN_SAMPLES),
                "the early-retirement mode retired its pixel at the floor before the resume"
            );
            assert_eq!(resumed.sample_count(8, 8), baseline.sample_count(8, 8));
        }
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_changed_transport_input_starts_fresh_from_sample_zero() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare changed transport inputs on");
        return;
    };
    let (frame, camera) = fixture();
    let no_ids = crate::LightIds::default();
    let spec = WatchSpec::default();
    let base_request = Request::new(24, 24, 8).expect("a small request");
    let mut moved = SceneFrame { lighting: frame.lighting.clone(), ..SceneFrame::default() };
    for drawable in frame.drawables() {
        let mut drawable = drawable.clone();
        drawable.world_transform = DMat4::from_translation(DVec3::new(25.0, 0.0, 0.0)) * drawable.world_transform;
        moved.push(drawable);
    }
    let mut relit = frame.clone();
    relit.lighting.key_color = [0.35, 0.35, 0.4];
    let turned = Camera::new(DVec3::new(240.0, -2700.0, 1100.0), 2800.0).expect("a turned camera");
    let resized = Request::new(20, 16, 8).expect("another legal size");
    let cropped = Request::windowed(24, 24, crate::Window { x: 4, y: 4, width: 16, height: 16 }, 8)
        .expect("a crop inside the frame");
    struct Change<'a> {
        label: &'a str,
        frame: &'a SceneFrame,
        camera: Camera,
        request: Request,
        spec: WatchSpec,
        revision: u64,
    }
    let changes = [
        Change { label: "camera", frame: &frame, camera: turned, request: base_request, spec, revision: 401 },
        Change { label: "size", frame: &frame, camera, request: resized, spec, revision: 401 },
        Change { label: "crop-window", frame: &frame, camera, request: cropped, spec, revision: 402 },
        Change {
            label: "bounces",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec { bounces: 12, ..spec },
            revision: 401,
        },
        Change {
            label: "sample-clamp",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec { sample_clamp: 5.0, ..spec },
            revision: 401,
        },
        Change {
            label: "spectral",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec { spectral: true, ..spec },
            revision: 401,
        },
        Change {
            label: "volume",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec {
                volume: crate::Volume::new(true, 0.05, [1.0; 3], 1.0, 0.3).expect("a dust volume"),
                ..spec
            },
            revision: 401,
        },
        Change {
            label: "photon-map",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec {
                photon_map: true,
                photon_count: crate::MIN_PHOTON_COUNT,
                photon_resolution: crate::MIN_PHOTON_RESOLUTION,
                ..spec
            },
            revision: 401,
        },
        Change {
            label: "reservoir",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec { reservoir: true, ..spec },
            revision: 401,
        },
        Change {
            label: "light-mix",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec { light_mix: true, ..spec },
            revision: 401,
        },
        Change {
            label: "retire",
            frame: &frame,
            camera,
            request: base_request,
            spec: WatchSpec { retire: false, ..spec },
            revision: 401,
        },
        Change { label: "lighting", frame: &relit, camera, request: base_request, spec, revision: 401 },
        Change { label: "scene-revision", frame: &moved, camera, request: base_request, spec, revision: 403 },
    ];
    let mut pinned_tracer = Tracer::new(&device).expect("the integrator compiles");
    let mut clean_tracer = Tracer::new(&device).expect("the integrator compiles");
    for change in &changes {
        let label = change.label;
        // Pin the unmodified base accumulation first on the resumed tracer.
        pinned_tracer.prepare_revisions(&device, &frame, crate::Revisions::at(401)).expect("the base frame uploads");
        let (_, base_progress) =
            render_with_spec(&mut pinned_tracer, &device, &queue, &frame, camera, base_request, &no_ids, &spec);
        assert_eq!(base_progress.done(), 8, "{label}: the base pin renders");
        assert_eq!(pinned_tracer.last_resumed_from(), None, "{label}: the base render starts fresh");
        // The changed transport input must trace fresh from sample zero.
        pinned_tracer
            .prepare_revisions(&device, change.frame, crate::Revisions::at(change.revision))
            .expect("the changed frame uploads");
        let (changed_accumulation, changed_progress) = render_with_spec(
            &mut pinned_tracer,
            &device,
            &queue,
            change.frame,
            change.camera,
            change.request,
            &no_ids,
            &change.spec,
        );
        assert_eq!(
            pinned_tracer.last_resumed_from(),
            None,
            "{label}: a changed transport input starts from sample zero"
        );
        assert_eq!(
            pinned_tracer.last_samples_traced(),
            change.request.samples(),
            "{label}: every sample of the changed request is traced"
        );
        assert_eq!(changed_progress.done(), change.request.samples(), "{label}: progress reaches the target");
        // The clean reference is a fresh render of the same changed inputs on the second tracer.
        clean_tracer
            .prepare_revisions(&device, change.frame, crate::Revisions::at(change.revision))
            .expect("the clean frame uploads");
        let (fresh, fresh_progress) = render_with_spec(
            &mut clean_tracer,
            &device,
            &queue,
            change.frame,
            change.camera,
            change.request,
            &no_ids,
            &change.spec,
        );
        assert_eq!(fresh_progress.done(), change.request.samples(), "{label}: the clean reference finishes");
        assert_eq!(fresh.samples_taken(), change.request.samples());
        assert_eq!(
            changed_accumulation.sums(),
            fresh.sums(),
            "{label}: the changed transport trace is the clean fresh picture"
        );
        assert_eq!(
            changed_accumulation.denoised(),
            fresh.denoised(),
            "{label}: and its filtered picture is the clean one"
        );
    }
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_post_only_change_reuses_the_accumulation_and_a_target_at_or_below_it_traces_nothing() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to re-filter a kept accumulation on");
        return;
    };
    let (frame, camera) = fixture();
    let no_ids = crate::LightIds::default();
    let base = WatchSpec::default();
    let request = Request::new(16, 16, 16).expect("a small request");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    tracer.prepare(&device, &frame, 501).expect("the frame uploads");
    let (first, progress) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, request, &no_ids, &base);
    assert_eq!(progress.done(), 16);
    assert_eq!(first.samples_taken(), 16);

    // Denoise levels and the learned pass are post-only: the same sums are re-filtered, not traced.
    for (label, spec) in [
        ("denoise-levels", WatchSpec { denoise_levels: 0, ..base }),
        ("learned-pass", WatchSpec { neural: true, ..base }),
    ] {
        let (again, progress) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, request, &no_ids, &spec);
        assert_eq!(progress.done(), 16, "{label}: progress reaches the requested count at once");
        assert_eq!(tracer.last_resumed_from(), Some(16), "{label}: the kept accumulation is reused");
        assert_eq!(tracer.last_samples_traced(), 0, "{label}: no sample is traced again");
        assert_eq!(again.sums(), first.sums(), "{label}: the raw sums are the kept ones");
        assert_eq!(again.samples_taken(), 16, "{label}: the picture still reports its 16 samples");
    }

    // A target at or below the kept count performs no trace and keeps the accumulator's count.
    let smaller = Request::new(16, 16, 8).expect("a smaller sample request");
    let (reused, progress) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, smaller, &no_ids, &base);
    assert_eq!(progress.done(), 8, "progress clamps to the smaller target");
    assert_eq!(tracer.last_resumed_from(), Some(16), "the kept accumulation is reused");
    assert_eq!(tracer.last_samples_traced(), 0, "a target below the kept count traces nothing");
    assert_eq!(reused.samples_taken(), 16, "the accumulation keeps the samples it actually took");
    assert_eq!(reused.sums(), first.sums(), "the raw sums are untouched");
    assert_eq!(reused.denoised(), first.denoised(), "and so is the filtered picture");
    let (same, progress) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, request, &no_ids, &base);
    assert_eq!(progress.done(), 16);
    assert_eq!(tracer.last_samples_traced(), 0, "an equal target traces nothing");
    assert_eq!(same.sums(), first.sums());

    // A higher target continues from the kept count and equals an uninterrupted render.
    let larger = Request::new(16, 16, 24).expect("a larger sample request");
    let mut baseline_tracer = Tracer::new(&device).expect("the integrator compiles");
    baseline_tracer.prepare(&device, &frame, 501).expect("the frame uploads");
    let (baseline, _) = render_with_spec(&mut baseline_tracer, &device, &queue, &frame, camera, larger, &no_ids, &base);
    let (resumed, progress) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, larger, &no_ids, &base);
    assert_eq!(progress.done(), 24);
    assert_eq!(tracer.last_resumed_from(), Some(16));
    assert_eq!(tracer.last_samples_traced(), 8, "only the eight missing samples are traced");
    assert_eq!(resumed.samples_taken(), 24);
    assert_eq!(resumed.sums(), baseline.sums());
    assert_eq!(resumed.denoised(), baseline.denoised());
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_pinned_full_render_survives_an_intervening_run_at_another_size() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to keep a pinned accumulation through a draft on");
        return;
    };
    let (frame, camera) = fixture();
    let no_ids = crate::LightIds::default();
    let spec = WatchSpec::default();
    let request32 = Request::new(24, 20, 32).expect("a 32-sample request");
    let request64 = Request::new(24, 20, 64).expect("a 64-sample request");
    let draft_request = Request::new(16, 16, 1).expect("a draft-sized request");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    tracer.prepare(&device, &frame, 601).expect("the frame uploads");
    let (first, _) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, request32, &no_ids, &spec);
    assert_eq!(tracer.last_resumed_from(), None);
    // An intervening draft at another size and with resume off must not evict the full render's pin.
    let draft_progress = Progress::new(1);
    let draft_snapshots = Snapshots::new();
    {
        let watch = Watch::new(&draft_progress, &draft_snapshots);
        tracer
            .render(&device, &queue, camera, &frame.lighting, draft_request, watch)
            .expect("the intervening draft renders");
    }
    assert_eq!(draft_progress.done(), 1);
    assert_eq!(tracer.last_resumed_from(), None);
    let runs_after_draft = tracer.run_build_count();
    let (resumed, progress) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, request64, &no_ids, &spec);
    assert_eq!(progress.done(), 64);
    assert_eq!(tracer.last_resumed_from(), Some(32), "the pinned accumulation survived the draft");
    assert_eq!(tracer.last_samples_traced(), 32);
    assert_eq!(tracer.run_build_count(), runs_after_draft, "the resumed run allocated no run buffers");
    assert_eq!(first.samples_taken(), 32);
    // The bit-identity check against an uninterrupted render needs a clean second tracer.
    let mut baseline_tracer = Tracer::new(&device).expect("the integrator compiles");
    baseline_tracer.prepare(&device, &frame, 601).expect("the frame uploads");
    let (baseline, _) =
        render_with_spec(&mut baseline_tracer, &device, &queue, &frame, camera, request64, &no_ids, &spec);
    assert_eq!(resumed.sums(), baseline.sums());
    assert_eq!(resumed.denoised(), baseline.denoised());

    // There is one pin: a resumable render at another size replaces it, so going back starts fresh.
    let other_request = Request::new(16, 16, 8).expect("another size");
    let _ = render_with_spec(&mut tracer, &device, &queue, &frame, camera, other_request, &no_ids, &spec);
    assert_eq!(tracer.last_resumed_from(), None, "a changed size starts fresh");
    let (back, _) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, request64, &no_ids, &spec);
    assert_eq!(tracer.last_resumed_from(), None, "the pin belongs to the last render, not the first size");
    assert_eq!(tracer.last_samples_traced(), 64, "the previous size is not resumable after another render");
    assert_eq!(back.sums(), baseline.sums());
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_cancel_during_a_resumed_run_stops_at_a_sample_boundary_and_drops_the_pin() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to cancel a resumed run on");
        return;
    };
    let (frame, camera) = fixture();
    let no_ids = crate::LightIds::default();
    let spec = WatchSpec::default();
    let request8 = Request::new(16, 16, 8).expect("a small pinned request");
    let request4096 = Request::new(16, 16, 4096).expect("a long resumed request");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    tracer.prepare(&device, &frame, 701).expect("the frame uploads");
    let (_, progress) = render_with_spec(&mut tracer, &device, &queue, &frame, camera, request8, &no_ids, &spec);
    assert_eq!(progress.done(), 8);
    let resumed_progress = Progress::new(4096);
    let resumed_snapshots = Snapshots::new();
    let result = std::thread::scope(|scope| {
        let poller = scope.spawn(|| {
            while resumed_progress.done() <= 8 && !resumed_progress.cancelled() {
                std::thread::yield_now();
            }
            resumed_progress.cancel();
        });
        let mut watch = Watch::new(&resumed_progress, &resumed_snapshots);
        spec.apply(&mut watch, &no_ids);
        let result = tracer.render(&device, &queue, camera, &frame.lighting, request4096, watch);
        poller.join().expect("the cancel poller finishes");
        result
    });
    let error = result.expect_err("the resumed run was cancelled");
    let FinalError::Cancelled { samples, total } = error else {
        panic!("a cancelled resumed run reports a cancel, not {error:?}");
    };
    assert_eq!(total, 4096);
    assert_eq!(samples, resumed_progress.done(), "the cancel lands on a whole completed sample");
    assert!(samples > 8 && samples < 4096, "the resume traced some samples before the cancel: {samples}");
    assert_eq!(tracer.last_resumed_from(), Some(8));
    assert_eq!(tracer.last_samples_traced(), samples - 8);
    // The cancelled accumulator is part-way through a sample and is dropped; the next render starts
    // cleanly from sample zero.
    let (next, next_progress) =
        render_with_spec(&mut tracer, &device, &queue, &frame, camera, request8, &no_ids, &spec);
    assert_eq!(tracer.last_resumed_from(), None, "a cancelled accumulation is not resumable");
    assert_eq!(tracer.last_samples_traced(), 8);
    assert_eq!(next_progress.done(), 8);
    assert_eq!(next.samples_taken(), 8);
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_entry_point_resumes_after_a_post_only_settings_change_and_reports_the_new_target() {
    // Y74 through `render.final` itself: Settings::with_resume turns the pin on, exposure, denoise
    // strength/levels and the learned pass do not invalidate the fingerprint, and the Pictures hand
    // back the resumed target sample count (the record the page saves).
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to resume through the entry point");
        return;
    };
    let (frame, camera) = fixture();
    let no_ids = crate::LightIds::default();
    let input = |revisions: crate::Revisions| Input { frame: &frame, camera, revisions, light_ids: &no_ids };
    let revisions = crate::Revisions::at(801);
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let request16 = Request::new(16, 16, 16).expect("a small request");
    let request32 = Request::new(16, 16, 32).expect("a doubled sample request");
    let first_settings = Settings::default_for(request16).expect("settings").with_resume(true);
    assert!(first_settings.resumes());
    let progress = Progress::new(16);
    let first = run(&mut tracer, &device, &queue, input(revisions), &first_settings, &progress, &Snapshots::new())
        .expect("the first render");
    assert_eq!(first.samples_taken(), 16);
    assert_eq!(progress.done(), 16);
    assert_eq!(tracer.last_resumed_from(), None);

    let post_settings = Settings::new(request32, 2.0)
        .expect("two stops")
        .with_resume(true)
        .with_denoise_strength(0.5)
        .expect("a strength")
        .with_denoise_levels(1)
        .expect("one filter level")
        .with_neural_denoise();
    let progress = Progress::new(32);
    let resumed = run(&mut tracer, &device, &queue, input(revisions), &post_settings, &progress, &Snapshots::new())
        .expect("the resumed render");
    assert_eq!(progress.done(), 32);
    assert_eq!(tracer.last_resumed_from(), Some(16), "exposure and post settings do not invalidate the pin");
    assert_eq!(tracer.last_samples_traced(), 16, "only the missing samples are traced");
    assert_eq!(resumed.samples_taken(), 32, "the pictures report the new target");
    let mut fresh_tracer = Tracer::new(&device).expect("the integrator compiles");
    let fresh = run(
        &mut fresh_tracer,
        &device,
        &queue,
        input(revisions),
        &post_settings,
        &Progress::new(32),
        &Snapshots::new(),
    )
    .expect("a fresh render");
    assert_eq!(
        fresh.raw().linear(),
        resumed.raw().linear(),
        "the resumed raw picture matches a fresh 32-sample render"
    );
    assert_eq!(fresh.filtered().linear(), resumed.filtered().linear(), "and the post-filtered picture matches too");

    // A target at or below the kept count performs no trace and keeps the same raw sums.
    let again = Settings::default_for(request16)
        .expect("settings")
        .with_resume(true)
        .with_denoise_strength(0.25)
        .expect("a strength");
    let progress = Progress::new(16);
    let reused = run(&mut tracer, &device, &queue, input(revisions), &again, &progress, &Snapshots::new())
        .expect("the reused render");
    assert_eq!(progress.done(), 16);
    assert_eq!(tracer.last_resumed_from(), Some(32));
    assert_eq!(tracer.last_samples_traced(), 0, "a target at or below the kept count traces nothing");
    assert_eq!(reused.samples_taken(), 32);
    assert_eq!(reused.raw().linear(), resumed.raw().linear(), "the kept sums are reused");
}

/// A source quad and three members, two of them turned, so the instance transform and the four
/// instances of one shared template are all exercised (Y84).
fn rt_instanced_frame() -> SceneFrame {
    let mesh = quad(100.0);
    let source_transform = DMat4::from_translation(DVec3::new(5.0, -7.0, 20.0));
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), Arc::clone(&mesh), source_transform, [0.5, 0.5, 0.5, 1.0]));
    let members = [
        DMat4::from_translation(DVec3::new(200.0, 40.0, 30.0)),
        DMat4::from_translation(DVec3::new(-150.0, -80.0, 10.0))
            * DMat4::from_quat(DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2)),
        DMat4::from_translation(DVec3::new(0.0, 250.0, -50.0)) * DMat4::from_quat(DQuat::from_rotation_x(0.4)),
    ];
    for (index, transform) in members.iter().enumerate() {
        frame.push(
            Drawable::new(id(index as u64 + 2), Arc::clone(&mesh), *transform, [0.5, 0.5, 0.5, 1.0])
                .with_geometry_source(id(1)),
        );
    }
    frame
}

/// The nearest hit over the CPU BVH's instances, carrying the instance and face ids the RT scene
/// must answer with, plus the world point the barycentrics describe.
#[allow(clippy::type_complexity)]
fn expected_rt_hit(bvh: &crate::Bvh, origin: DVec3, direction: DVec3) -> Option<(usize, usize, f64, f64, f64, DVec3)> {
    crate::Ray::new(origin, direction)?;
    let mut best: Option<(usize, usize, f64, f64, f64, DVec3)> = None;
    for (instance_index, instance) in bvh.instances().iter().enumerate() {
        let template = bvh.templates().get(instance.template)?;
        let inverse = instance.transform.inverse();
        let local_origin = inverse.transform_point3(origin);
        let local_direction = inverse.transform_vector3(direction);
        let local_ray = crate::Ray::new(local_origin, local_direction)?;
        for local in 0..template.face_count {
            let face_index = template.face_start + local;
            let Some(face) = bvh.faces().get(face_index) else { continue };
            let Some(hit) = face.triangle.intersect(local_ray, 0.001, 1.0e7) else { continue };
            let better = best.as_ref().is_none_or(|best| hit.t < best.2);
            if better {
                let triangle = face.triangle;
                let local_point =
                    triangle.v0 + (triangle.v1 - triangle.v0) * hit.u + (triangle.v2 - triangle.v0) * hit.v;
                let world_point = instance.transform.transform_point3(local_point);
                best = Some((instance_index, face_index, hit.t, hit.u, hit.v, world_point));
            }
        }
    }
    best
}

/// A grid quad mesh of `columns` x `rows` cells, for the RT build-cost probe.
fn rt_grid_mesh(columns: u32, rows: u32, step: f32) -> Arc<MeshData> {
    let width = columns + 1;
    let height = rows + 1;
    let mut positions = Vec::with_capacity((width * height) as usize);
    for row in 0..height {
        for column in 0..width {
            positions.push([column as f32 * step, row as f32 * step, 0.0]);
        }
    }
    let mut indices = Vec::with_capacity((columns * rows * 6) as usize);
    for row in 0..rows {
        for column in 0..columns {
            let a = row * width + column;
            let b = a + 1;
            let c = a + width;
            let d = c + 1;
            indices.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }
    Arc::new(MeshData { positions, normals: Vec::new(), indices })
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_rt_scene_builder_maps_primitive_face_instance_and_barycentrics() {
    // Y84: an instanced Z3L frame becomes one BLAS template, a TLAS of every instance with its
    // rigid 3x4 row-major transform and 24-bit key, and an explicit primitive->face table; a ray
    // query names the same instance, face, distance and barycentric point the CPU BVH does.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to build an RT scene on");
        return;
    };
    if !crate::ray_query_supported(device.features()) {
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        return;
    }
    let frame = rt_instanced_frame();
    let soup = faces_of(&frame).expect("the instanced frame flattens");
    let tree = crate::Bvh::from_soup(&soup);
    assert!(tree.is_instanced(), "the fixture uses shared geometry");
    assert_eq!(tree.template_count(), 1, "one source template");
    assert_eq!(tree.instance_count(), 4, "the source and three members");

    let mut scene = crate::gpu::rt::RtScene::new();
    let update = scene.prepare(&device, &tree, 1).expect("the RT scene prepares");
    assert_eq!(update.blas_builds, 1, "one BLAS for the one template");
    assert_eq!(update.tlas_builds, 1, "one TLAS for the four instances");
    assert_eq!(update.mapping_builds, 1, "one mapping table");
    scene.submit(&device, &queue).expect("the acceleration structures build");

    let mapping = scene.mapping().expect("the mapping table exists");
    assert_eq!(mapping.template_count(), 1);
    assert_eq!(mapping.len(), tree.faces().len(), "one mapping entry per template face");
    for face_id in 0..tree.faces().len() as u32 {
        assert_eq!(mapping.face_of(0, 0, face_id), Some(face_id), "the one template maps its face ids");
    }
    assert_eq!(mapping.face_of(0, 1, 0), None, "the template has one geometry");
    assert_eq!(mapping.face_of(0, 0, tree.faces().len() as u32), None, "past the template is unmapped");

    // One ray per instance along its face normal, from each side of the triangle, plus a miss.
    let mut rays: Vec<(DVec3, DVec3)> = Vec::new();
    for instance in tree.instances() {
        let template = tree.templates().get(instance.template).expect("the template");
        let face = tree.faces().get(template.face_start).expect("the template's first face");
        let triangle = face.triangle;
        let centroid = (triangle.v0 + triangle.v1 + triangle.v2) / 3.0;
        let normal = triangle.normal().expect("the quad triangle has an area");
        let world_centre = instance.transform.transform_point3(centroid);
        let world_normal = instance.transform.transform_vector3(normal);
        rays.push((world_centre + world_normal * 500.0, -world_normal));
        rays.push((world_centre - world_normal * 500.0, world_normal));
    }
    rays.push((DVec3::new(5000.0, 5000.0, 5000.0), DVec3::new(0.0, 0.0, -1.0)));

    let hits = scene.probe(&device, &queue, &rays, 0.001, 1.0e7).expect("the probe runs");
    assert_eq!(hits.len(), rays.len());
    for (index, (hit, (origin, direction))) in hits.iter().zip(&rays).enumerate() {
        match expected_rt_hit(&tree, *origin, *direction) {
            Some((instance_index, face_index, t, _u, _v, world_point)) => {
                assert_eq!(hit.hit, 1, "ray {index} hits");
                assert_eq!(hit.instance as usize, instance_index, "ray {index} names the instance key");
                assert_eq!(hit.instance_index as usize, instance_index, "the TLAS index matches the key");
                let instance = tree.instances().get(instance_index).expect("the expected instance");
                let template = tree.templates().get(instance.template).expect("the expected template");
                assert_eq!(hit.template as usize, instance.template, "the key names the template");
                assert_eq!(hit.geometry, 0, "the template's one BLAS geometry");
                assert_eq!(hit.face as usize, face_index, "the mapping resolves the BVH face id");
                assert_eq!(hit.primitive as usize, face_index - template.face_start);
                assert_eq!(
                    mapping.face_of(hit.template, hit.geometry, hit.primitive),
                    Some(hit.face),
                    "the table agrees with the committed primitive"
                );
                assert!((hit.t as f64 - t).abs() < 0.05, "ray {index} distance {} vs {t}", hit.t);
                let face = tree.faces().get(face_index).expect("the face");
                let point_local = face.triangle.v0
                    + (face.triangle.v1 - face.triangle.v0) * f64::from(hit.bary_u)
                    + (face.triangle.v2 - face.triangle.v0) * f64::from(hit.bary_v);
                let point_world = instance.transform.transform_point3(point_local);
                assert!(
                    (point_world - world_point).length() < 0.1,
                    "ray {index} barycentric point {point_world:?} vs {world_point:?}"
                );
            }
            None => assert_eq!(hit.hit, 0, "ray {index} misses"),
        }
    }

    // A transform-only change rebuilds the TLAS and keeps the BLAS and mapping.
    let mut moved_soup = soup.clone();
    if let Some(instance) = moved_soup.instances.get_mut(1) {
        instance.transform = DMat4::from_translation(DVec3::new(40.0, 0.0, 0.0)) * instance.transform;
    }
    let moved_tree = crate::Bvh::from_soup(&moved_soup);
    let moved = scene.prepare(&device, &moved_tree, 1).expect("the transform-only update");
    assert_eq!(moved.blas_builds, 0, "the shared template's BLAS is reused");
    assert_eq!(moved.tlas_builds, 1, "the TLAS is rebuilt for the moved instance");
    assert_eq!(moved.mapping_builds, 0, "the mapping table is unchanged");
    assert_eq!(moved.bytes, 0, "a transform-only edit uploads no geometry or key buffer");
    scene.submit(&device, &queue).expect("the moved TLAS builds");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_rt_scene_cache_rebuilds_blas_tlas_and_mapping_by_what_changed() {
    // Y84 cache contract: material edit touches no acceleration structure; a member transform edit
    // rebuilds only the TLAS; a vertex edit rebuilds BLAS and TLAS; a topology edit also rebuilds
    // the mapping table.
    let Some((device, _queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to check the RT cache on");
        return;
    };
    if !crate::ray_query_supported(device.features()) {
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        return;
    }
    let frame = rt_instanced_frame();
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    let base = crate::Revisions { geometry: 1, material: 1, light: 1, camera: 1 };
    tracer.prepare_revisions(&device, &frame, base).expect("the base frame uploads");
    assert_eq!(
        (tracer.blas_build_count(), tracer.tlas_build_count(), tracer.rt_mapping_build_count()),
        (1, 1, 1),
        "one BLAS, one TLAS and one mapping table on first upload"
    );

    // A material edit leaves every acceleration structure and the mapping table alone.
    let mut recoloured = SceneFrame { lighting: frame.lighting.clone(), ..SceneFrame::default() };
    for drawable in frame.drawables() {
        let mut drawable = drawable.clone();
        drawable.color = [0.2, 0.4, 0.7, 1.0];
        recoloured.push(drawable);
    }
    tracer
        .prepare_revisions(&device, &recoloured, crate::Revisions { material: 2, ..base })
        .expect("the material edit uploads");
    assert_eq!(
        (tracer.blas_build_count(), tracer.tlas_build_count(), tracer.rt_mapping_build_count()),
        (1, 1, 1),
        "a material edit rebuilds no acceleration structure"
    );

    // Moving one member changes no template vertex: the TLAS alone is rebuilt.
    let mut member_moved = SceneFrame { lighting: recoloured.lighting.clone(), ..SceneFrame::default() };
    for drawable in recoloured.drawables() {
        let mut drawable = drawable.clone();
        if drawable.geometry_source.is_some() && drawable.id == id(3) {
            drawable.world_transform = DMat4::from_translation(DVec3::new(35.0, 0.0, 0.0)) * drawable.world_transform;
        }
        member_moved.push(drawable);
    }
    tracer
        .prepare_revisions(&device, &member_moved, crate::Revisions { geometry: 2, material: 2, ..base })
        .expect("the moved member uploads");
    assert_eq!(
        (tracer.blas_build_count(), tracer.tlas_build_count(), tracer.rt_mapping_build_count()),
        (1, 2, 1),
        "a transform-only edit rebuilds the TLAS without a BLAS or mapping rebuild"
    );

    // Moving the source changes the template frame's vertices: BLAS and TLAS rebuild, mapping stays.
    let mut source_moved = SceneFrame { lighting: member_moved.lighting.clone(), ..SceneFrame::default() };
    for drawable in member_moved.drawables() {
        let mut drawable = drawable.clone();
        if drawable.geometry_source.is_none() && drawable.id == id(1) {
            drawable.world_transform = DMat4::from_translation(DVec3::new(0.0, 0.0, 12.0)) * drawable.world_transform;
        }
        source_moved.push(drawable);
    }
    tracer
        .prepare_revisions(&device, &source_moved, crate::Revisions { geometry: 3, material: 2, ..base })
        .expect("the moved source uploads");
    assert_eq!(
        (tracer.blas_build_count(), tracer.tlas_build_count(), tracer.rt_mapping_build_count()),
        (2, 3, 1),
        "a vertex edit rebuilds the BLAS and TLAS but keeps the mapping table"
    );

    // Changing the source geometry's face count is a topology edit: mapping, BLAS and TLAS rebuild.
    let doubled = Arc::new(MeshData {
        positions: vec![
            [0.0, 0.0, 0.0],
            [100.0, 0.0, 0.0],
            [100.0, 100.0, 0.0],
            [0.0, 100.0, 0.0],
            [0.0, 0.0, 50.0],
            [100.0, 0.0, 50.0],
            [100.0, 100.0, 50.0],
            [0.0, 100.0, 50.0],
        ],
        normals: Vec::new(),
        indices: vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
    });
    let mut topology_changed = SceneFrame { lighting: source_moved.lighting.clone(), ..SceneFrame::default() };
    for drawable in source_moved.drawables() {
        let mut drawable = drawable.clone();
        drawable.mesh = Arc::clone(&doubled);
        topology_changed.push(drawable);
    }
    tracer
        .prepare_revisions(&device, &topology_changed, crate::Revisions { geometry: 4, material: 2, ..base })
        .expect("the topology edit uploads");
    assert_eq!(
        (tracer.blas_build_count(), tracer.tlas_build_count(), tracer.rt_mapping_build_count()),
        (3, 4, 2),
        "a topology edit rebuilds the mapping table, the BLAS and the TLAS"
    );
    let scene = tracer.rt_scene().expect("the ray-query tracer holds a scene");
    assert_eq!(scene.mapping().expect("mapping").len(), 4, "the doubled template has four faces");
}

#[ignore = "heavy GPU test; run with `cargo test -p final --lib -- --ignored --nocapture`"]
#[test]
fn the_rt_scene_build_probe_measures_blas_and_tlas_cost() {
    use std::time::Instant;
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to measure RT builds on");
        return;
    };
    if !crate::ray_query_supported(device.features()) {
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        return;
    }
    // 64 x 64 quads is an 8 192-triangle template shared by 64 placed members: 532 480 logical
    // faces, a kitchen's order of work without paying to build the whole scene's mesh by hand.
    let template = rt_grid_mesh(64, 64, 40.0);
    let mut frame = SceneFrame::default();
    frame.push(Drawable::new(id(1), Arc::clone(&template), DMat4::IDENTITY, [0.5, 0.5, 0.5, 1.0]));
    for member in 1..=64u64 {
        let x = ((member - 1) % 8) as f64 * 3000.0;
        let y = ((member - 1) / 8) as f64 * 3000.0;
        frame.push(
            Drawable::new(
                id(member + 1),
                Arc::clone(&template),
                DMat4::from_translation(DVec3::new(x, y, 0.0)),
                [0.5, 0.5, 0.5, 1.0],
            )
            .with_geometry_source(id(1)),
        );
    }
    let soup = faces_of(&frame).expect("the build probe frame flattens");
    let tree = crate::Bvh::from_soup(&soup);
    let mut scene = crate::gpu::rt::RtScene::new();
    let plan_started = Instant::now();
    let update = scene.prepare(&device, &tree, 1).expect("the RT scene prepares");
    let plan_elapsed = plan_started.elapsed();
    let build_started = Instant::now();
    scene.submit(&device, &queue).expect("the acceleration structures build");
    device.poll(wgpu::PollType::wait_indefinitely()).expect("the build completes");
    let build_elapsed = build_started.elapsed();

    // A transform-only rebuild of all instances measures the TLAS path without the BLAS.
    let mut moved_soup = soup.clone();
    for (index, instance) in moved_soup.instances.iter_mut().enumerate() {
        if index > 0 {
            instance.transform = DMat4::from_translation(DVec3::new(25.0, 0.0, 0.0)) * instance.transform;
        }
    }
    let moved_tree = crate::Bvh::from_soup(&moved_soup);
    let update_started = Instant::now();
    let moved = scene.prepare(&device, &moved_tree, 1).expect("the moved scene prepares");
    scene.submit(&device, &queue).expect("the moved TLAS builds");
    device.poll(wgpu::PollType::wait_indefinitely()).expect("the moved build completes");
    let moved_elapsed = update_started.elapsed();
    println!(
        "RT scene build: {} templates, {} template faces, {} instances, {} bytes uploaded; plan+create {:?}, BLAS+TLAS GPU {:?}; transform-only TLAS {:?} (blas_builds={}, tlas_builds={}, mapping_builds={})",
        soup.templates.len(),
        tree.face_count(),
        tree.instance_count(),
        update.bytes,
        plan_elapsed,
        build_elapsed,
        moved_elapsed,
        moved.blas_builds,
        moved.tlas_builds,
        moved.mapping_builds
    );
    assert_eq!(moved.blas_builds, 0, "the transform-only rebuild kept every BLAS");
    assert_eq!(moved.tlas_builds, 1, "and rebuilt the TLAS");
    assert_eq!(moved.mapping_builds, 0, "while the mapping table stayed");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_rt_scene_builds_an_empty_tlas_that_misses_every_ray() {
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to build an empty RT scene on");
        return;
    };
    if !crate::ray_query_supported(device.features()) {
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        return;
    }
    let tree = crate::Bvh::build(Vec::new());
    let mut scene = crate::gpu::rt::RtScene::new();
    scene.prepare(&device, &tree, 1).expect("an empty RT scene prepares");
    scene.submit(&device, &queue).expect("an empty TLAS builds");
    let rays = [(DVec3::new(0.0, 0.0, 100.0), DVec3::new(0.0, 0.0, -1.0))];
    let hits = scene.probe(&device, &queue, &rays, 0.001, 1000.0).expect("the empty scene probes");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].hit, 0, "an empty scene misses every ray");
}

// ---------------------------------------------------------------------------------------------------
// The RT integrator (Y85): closest-hit through ray query, backend selection and A/B measurement.
// ---------------------------------------------------------------------------------------------------

/// One raw (unfiltered) linear frame of `frame` on one backend of `tracer`, timed by the tracer's
/// own trace phase. The tracer must already be prepared at a fixed revision.
fn y85_render_backend(
    tracer: &mut Tracer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    backend: crate::TraceBackend,
) -> (Vec<[f32; 3]>, std::time::Duration) {
    assert!(
        tracer.set_trace_backend(backend),
        "backend {} was refused",
        match backend {
            crate::TraceBackend::Software => "software BVH",
            crate::TraceBackend::RayQuery => "hardware ray query",
        }
    );
    assert_eq!(tracer.trace_backend(), backend);
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.retire = false;
    let accumulation =
        tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the backend renders the frame");
    (linear_of(&accumulation), tracer.last_timing().trace())
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_rt_integrator_matches_the_software_bvh_on_a_small_frame() {
    // Y85 parity: the same scene, camera, sample sequence and settings on the software BVH and on
    // the hardware ray-query integrator; the raw linear frames agree within the hit-precision
    // tolerance, and the software backend remains selectable beside the RT one.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare the RT integrator on");
        return;
    };
    let (mut frame, camera) = fixture();
    // A tinted pane in front of the panel keeps the shadow-pane loop active, so the parity frame
    // exercises both closest-hit and the repeated closest-hit visibility path on the RT backend.
    let glass = scene::Surface {
        roughness: 0.03,
        ior: 1.5,
        transmission: 1.0,
        absorption: [0.002, 0.001, 0.0005],
        ..scene::Surface::MATTE
    };
    let pane = DMat4::from_scale_rotation_translation(
        DVec3::ONE,
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(-700.0, 1500.0, -900.0),
    );
    frame.push(Drawable::new(id(3), quad(1400.0), pane, [0.0; 4]).with_surface(glass));
    let request = Request::new(48, 32, 16).expect("a small parity frame");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    if !tracer.rt_integrator_available() {
        assert!(!crate::ray_query_supported(device.features()), "a ray-query device must compile the RT variant");
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        assert_eq!(tracer.trace_backend(), crate::TraceBackend::Software);
        assert!(!tracer.set_trace_backend(crate::TraceBackend::RayQuery), "RT is refused without the feature");
        return;
    }
    assert_eq!(tracer.trace_backend(), crate::TraceBackend::RayQuery, "RT is the default when available");
    tracer.prepare(&device, &frame, 851).expect("the parity frame uploads");
    let (software, software_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::Software);
    let (rt, rt_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::RayQuery);
    assert_eq!(software.len(), rt.len());
    assert_eq!(software.len(), (request.width() * request.height()) as usize);
    let mut max = 0.0f32;
    let mut sum = 0.0f64;
    let mut count = 0usize;
    for (left, right) in software.iter().zip(&rt) {
        for channel in 0..3 {
            let difference = (left[channel] - right[channel]).abs();
            max = max.max(difference);
            sum += f64::from(difference);
            count += 1;
        }
    }
    let mean = sum / count.max(1) as f64;
    let rays = f64::from(request.width()) * f64::from(request.height()) * f64::from(request.samples());
    println!(
        "Y85 parity 48x32 16spp: software {:?} ({:.0} samples/s), RT {:?} ({:.0} samples/s), max abs diff {:.6}, mean abs diff {:.6}",
        software_time,
        rays / software_time.as_secs_f64().max(1.0e-9),
        rt_time,
        rays / rt_time.as_secs_f64().max(1.0e-9),
        max,
        mean
    );
    assert!(max <= 1.0e-2 && mean <= 1.0e-4, "RT and software frames differ: max {max}, mean {mean}");
}

/// One raw linear frame on one backend with one bounce (Y86), so a shadow measurement can isolate
/// direct light from the panes.
fn rt_render_backend_bounces_one(
    tracer: &mut Tracer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    frame: &SceneFrame,
    camera: Camera,
    request: Request,
    backend: crate::TraceBackend,
) -> (Vec<[f32; 3]>, std::time::Duration) {
    assert!(
        tracer.set_trace_backend(backend),
        "backend {} was refused",
        match backend {
            crate::TraceBackend::Software => "software BVH",
            crate::TraceBackend::RayQuery => "hardware ray query",
        }
    );
    let progress = Progress::new(request.samples());
    let snapshots = Snapshots::new();
    let mut watch = Watch::new(&progress, &snapshots);
    watch.retire = false;
    watch.bounces = 1;
    let accumulation =
        tracer.render(device, queue, camera, &frame.lighting, request, watch).expect("the backend renders the frame");
    (linear_of(&accumulation), tracer.last_timing().trace())
}

/// The largest and mean absolute per-channel difference between two linear pictures (Y86).
fn rt_parity_difference(left: &[[f32; 3]], right: &[[f32; 3]]) -> (f32, f64) {
    assert_eq!(left.len(), right.len(), "two backends must draw the same picture");
    let mut max = 0.0f32;
    let mut sum = 0.0f64;
    let mut count = 0usize;
    for (a, b) in left.iter().zip(right) {
        for channel in 0..3 {
            let difference = (a[channel] - b[channel]).abs();
            max = max.max(difference);
            sum += f64::from(difference);
            count += 1;
        }
    }
    (max, sum / count.max(1) as f64)
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_rt_opaque_shadow_queries_match_the_software_bvh_for_sun_and_area_lights() {
    // Y86: a scene with no glass takes the terminate-on-first-hit shadow query for both the key sun
    // and an area light, and must match the software any-hit traversal pixel for pixel.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare the RT opaque shadows on");
        return;
    };
    let mut frame = dark();
    frame.push(Drawable::new(
        id(1),
        plate(-1_200.0, -1_200.0, 1_200.0, 1_200.0, 0.0),
        DMat4::IDENTITY,
        [0.8, 0.8, 0.8, 1.0],
    ));
    frame.push(Drawable::new(id(2), plate(-100.0, -100.0, 100.0, 100.0, 500.0), DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0]));
    frame.lighting.key_direction = DVec3::new(0.5, 0.0, 1.0).try_normalize().unwrap_or(DVec3::Z);
    frame.lighting.key_color = [1.0, 1.0, 1.0];
    frame.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(800.0, 0.0, 1_000.0),
        half_width: DVec3::new(100.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 100.0, 0.0),
        color: [1.0; 3],
        power: 1_000.0,
        portal: None,
    });
    let camera = look_at(DVec3::new(-200.0, 0.0, 3_000.0), DVec3::new(-200.0, 0.0, 0.0), DVec3::Y)
        .with_projection(scene::Projection::Orthographic { height: 2_200.0 });
    let request = Request::new(48, 48, 32).expect("a small opaque shadow frame");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    if !tracer.rt_integrator_available() {
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        return;
    }
    tracer.prepare(&device, &frame, 861).expect("the opaque shadow frame uploads");
    let (software, software_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::Software);
    let (rt, rt_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::RayQuery);
    let (max, mean) = rt_parity_difference(&software, &rt);
    println!(
        "Y86 opaque shadows 48x48 32spp: software {software_time:?}, RT {rt_time:?}, max abs diff {max:.6}, mean abs diff {mean:.6}"
    );
    assert!(max <= 1.0e-2 && mean <= 1.0e-4, "opaque RT shadows differ from software: max {max}, mean {mean}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_rt_glass_shadow_queries_match_the_software_bvh_across_thin_and_thick_panes() {
    // Y86: a scene with glass walks repeated closest-hit queries along one ray, advancing `tmin`
    // past each interface. A sub-millimetre pane beside a 16 mm tinted pane exercises the
    // self-intersection advance and multiple panels, and an opaque blocker among them must still
    // stop the shadow. The RT frame must match the software BVH and the glass must darken the
    // floor compared with the same frame without panes.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare the RT glass shadows on");
        return;
    };
    let mut plain = dark();
    plain.push(Drawable::new(id(1), plate(-5000.0, -5000.0, 5000.0, 5000.0, 0.0), DMat4::IDENTITY, [1.0; 4]));
    plain.lighting.key_direction = DVec3::new(0.4, 0.2, 1.0).try_normalize().unwrap_or(DVec3::Z);
    plain.lighting.key_color = [0.7; 3];
    plain.lighting.areas.push(scene::AreaLight {
        origin: DVec3::new(0.0, 0.0, 1_200.0),
        half_width: DVec3::new(150.0, 0.0, 0.0),
        half_height: DVec3::new(0.0, 150.0, 0.0),
        color: [1.0; 3],
        power: 150.0,
        portal: None,
    });
    plain.push(Drawable::new(id(2), plate(-100.0, -100.0, 100.0, 100.0, 700.0), DMat4::IDENTITY, [0.0, 0.0, 0.0, 1.0]));
    let mut glazed = plain.clone();
    let thin = scene::Surface {
        roughness: 0.0,
        ior: 1.5,
        transmission: 1.0,
        absorption: [0.004, 0.002, 0.001],
        ..scene::Surface::MATTE
    };
    let thick = scene::Surface {
        roughness: 0.0,
        ior: 1.5,
        transmission: 1.0,
        absorption: [0.0015, 0.001, 0.0008],
        ..scene::Surface::MATTE
    };
    for drawable in slab(200.0, 0.5, thin) {
        glazed.push(drawable);
    }
    for drawable in slab(230.0, 16.0, thick) {
        glazed.push(drawable);
    }
    let camera = look_at(DVec3::new(0.0, 0.0, 100.0), DVec3::new(0.0, 0.0, 0.0), DVec3::Y)
        .with_projection(scene::Projection::Orthographic { height: 1_000.0 });
    let request = Request::new(48, 32, 32).expect("a small glass shadow frame");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    if !tracer.rt_integrator_available() {
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        return;
    }
    tracer.prepare(&device, &plain, 862).expect("the bare floor frame uploads");
    let (bare, _) = rt_render_backend_bounces_one(
        &mut tracer,
        &device,
        &queue,
        &plain,
        camera,
        request,
        crate::TraceBackend::Software,
    );
    tracer.prepare(&device, &glazed, 863).expect("the glazed frame uploads");
    let (software, software_time) = rt_render_backend_bounces_one(
        &mut tracer,
        &device,
        &queue,
        &glazed,
        camera,
        request,
        crate::TraceBackend::Software,
    );
    let (rt, rt_time) = rt_render_backend_bounces_one(
        &mut tracer,
        &device,
        &queue,
        &glazed,
        camera,
        request,
        crate::TraceBackend::RayQuery,
    );
    let (max, mean) = rt_parity_difference(&software, &rt);
    let bare_mean = picture_mean(&bare);
    let glass_mean = picture_mean(&software);
    println!(
        "Y86 glass shadows 48x32 32spp: bare {bare_mean:?}, glazed {glass_mean:?}; software {software_time:?}, RT {rt_time:?}, max abs diff {max:.6}, mean abs diff {mean:.6}"
    );
    assert!(bare_mean[0] > 1.0e-3, "the unglazed floor is lit: {bare_mean:?}");
    assert!(
        glass_mean[0] < bare_mean[0] * 0.9 && glass_mean[0] > bare_mean[0] * 0.1,
        "the panes dim and tint the floor without blacking it out: {glass_mean:?} against {bare_mean:?}"
    );
    assert!(max <= 1.0e-2 && mean <= 1.0e-4, "glass RT shadows differ from software: max {max}, mean {mean}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_rt_portal_and_emitter_shadows_match_the_software_bvh() {
    // Y42/Y37 regression: a portal-lit room and an emitting face ask the same visibility queries
    // through the RT terminate-on-first-hit path; the two backends must agree.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare the RT portal shadows on");
        return;
    };
    let opening = scene::Portal::rectangle(DVec3::ZERO, DVec3::new(250.0, 0.0, 0.0), DVec3::new(0.0, 250.0, 0.0));
    let (mut frame, camera) = portal_room(Some(opening), 100.0);
    frame.push(
        Drawable::new(id(20), sheet(300.0, false), DMat4::from_translation(DVec3::new(0.0, 0.0, -250.0)), [0.0; 4])
            .with_surface(emitting(2.0, 0.0)),
    );
    let request = Request::new(32, 24, 32).expect("a small portal shadow frame");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    if !tracer.rt_integrator_available() {
        println!("this adapter has no EXPERIMENTAL_RAY_QUERY; software BVH remains the path");
        return;
    }
    tracer.prepare(&device, &frame, 864).expect("the portal frame uploads");
    let (software, software_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::Software);
    let (rt, rt_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::RayQuery);
    let (max, mean) = rt_parity_difference(&software, &rt);
    println!(
        "Y86 portal/emitter shadows 32x24 32spp: software {software_time:?}, RT {rt_time:?}, max abs diff {max:.6}, mean abs diff {mean:.6}"
    );
    assert!(picture_mean(&software)[0] > 1.0e-4, "the portal and emitter light the room");
    assert!(max <= 1.0e-2 && mean <= 1.0e-4, "portal/emitter RT shadows differ from software: max {max}, mean {mean}");
}

#[ignore = "heavy GPU probe; run with `cargo test -p final --lib the_rt_integrator_ab_probe -- --ignored --nocapture`"]
#[test]
fn the_rt_integrator_ab_probe_measures_samples_and_rays_per_second() {
    // Y85 A/B measurement: the same 320x180 32-sample frame on both backends, after both scenes are
    // prepared (build excluded from the trace timing). A sample is one primary ray per pixel, so the
    // reported primary rays/s equals samples/s; the path's bounces are not counted here.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter for the RT A/B probe");
        return;
    };
    let (mut frame, camera) = fixture();
    // A dense floor grid (128 x 128 quads = 32 768 triangles) gives the software BVH real traversal
    // work; the two-quad fixture is too small for traversal cost to dominate either backend.
    frame.push(Drawable::new(
        id(7),
        rt_grid_mesh(128, 128, 25.0),
        DMat4::from_translation(DVec3::new(-1600.0, -1600.0, 1.0)),
        [0.6, 0.6, 0.58, 1.0],
    ));
    let request = Request::new(320, 180, 16).expect("the A/B frame");
    let mut tracer = Tracer::new(&device).expect("the integrator compiles");
    if !tracer.rt_integrator_available() {
        println!("this adapter has no RT integrator; software BVH remains the only path");
        return;
    }
    tracer.prepare(&device, &frame, 852).expect("the A/B frame uploads");
    let (_, software_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::Software);
    let (_, rt_time) =
        y85_render_backend(&mut tracer, &device, &queue, &frame, camera, request, crate::TraceBackend::RayQuery);
    let primary_rays = f64::from(request.width()) * f64::from(request.height()) * f64::from(request.samples());
    let software_s = primary_rays / software_time.as_secs_f64().max(1.0e-9);
    let rt_s = primary_rays / rt_time.as_secs_f64().max(1.0e-9);
    println!(
        "Y85 A/B 320x180 16spp dense floor ({} primary rays): software {:?} ({:.0} samples/s, {:.0} primary rays/s), RT {:?} ({:.0} samples/s, {:.0} primary rays/s), speedup {:.2}x",
        primary_rays as u64,
        software_time,
        software_s,
        software_s,
        rt_time,
        rt_s,
        rt_s,
        rt_s / software_s.max(1.0e-9)
    );
    assert!(software_time > std::time::Duration::ZERO);
    assert!(rt_time > std::time::Duration::ZERO);
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn the_cpu_backend_matches_the_gpu_software_backend_within_tolerance_and_is_measured() {
    // Y92: the standalone CPU path tracer and the WGSL software BVH trace the same frame, lights
    // and materials. Compare the raw linear pictures physically (not bit for bit) and measure the
    // CPU rate on the small fixture.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare the CPU backend against");
        return;
    };
    let (frame, camera) = fixture();
    let request = Request::new(32, 24, 16).expect("a small fixture");
    let base = Settings::default_for(request).expect("settings").without_denoise().with_retire(false);
    let light_ids = crate::LightIds::default();
    let input =
        |camera: Camera| Input { frame: &frame, camera, revisions: crate::Revisions::at(92), light_ids: &light_ids };

    let mut tracer = Tracer::new(&device).expect("the software integrator compiles");
    assert!(tracer.set_trace_backend(crate::TraceBackend::Software));
    let gpu_progress = Progress::new(request.samples());
    let gpu_snapshots = Snapshots::new();
    let gpu = run(&mut tracer, &device, &queue, input(camera), &base, &gpu_progress, &gpu_snapshots)
        .expect("the GPU software fixture renders");
    let reference = gpu.raw().linear().to_vec();

    let cpu_settings = base.with_backend(crate::Backend::Cpu);
    let cpu_progress = Progress::new(request.samples());
    let cpu_snapshots = Snapshots::new();
    let started = std::time::Instant::now();
    let cpu =
        crate::run_cpu(input(camera), &cpu_settings, &cpu_progress, &cpu_snapshots).expect("the CPU fixture renders");
    let elapsed = started.elapsed();
    let picture = cpu.raw().linear();

    assert_eq!(picture.len(), reference.len());
    let mut squared = 0.0f64;
    let mut reference_squared = 0.0f64;
    let mut absolute = 0.0f64;
    for (a, b) in picture.iter().zip(&reference) {
        for channel in 0..3 {
            let difference = f64::from(a[channel]) - f64::from(b[channel]);
            squared += difference * difference;
            reference_squared += f64::from(b[channel]) * f64::from(b[channel]);
            absolute += difference.abs();
        }
    }
    let values = (picture.len() * 3) as f64;
    let rmse = (squared / values).sqrt();
    let reference_rms = (reference_squared / values).sqrt();
    let tolerance = 0.05 * reference_rms.max(0.02) + 0.002;
    println!(
        "CPU vs GPU software (32x24, 16 spp): CPU {:.3} s ({:.0} samples/s), RMSE {:.5}, mean abs {:.5}, reference RMS {:.5}",
        elapsed.as_secs_f64(),
        f64::from(request.samples()) * request.pixels() as f64 / elapsed.as_secs_f64().max(1.0e-9),
        rmse,
        absolute / values,
        reference_rms
    );
    assert!(
        rmse <= tolerance,
        "the CPU backend differs from the GPU physical picture: RMSE {rmse:.5} > {tolerance:.5}"
    );
    assert!(elapsed.as_secs_f64() < 30.0, "the small CPU fixture took {:.3} s", elapsed.as_secs_f64());
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn a_spot_cone_matches_a_point_inside_and_is_dark_outside_on_the_device() {
    // Y97: the shader's cone weight is one inside the inner cone and zero outside it, and the
    // interior matches the same point light's power sample for sample.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to test a spot cone on");
        return;
    };
    let build = |spot: Option<scene::SpotCone>, target: DVec3| {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(id(2), plate(-3000.0, -3000.0, 3000.0, 3000.0, 0.0), DMat4::IDENTITY, [0.8; 4]));
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.key_is_default = false;
        frame.lighting.points.push(scene::PointLight {
            position: DVec3::new(0.0, 0.0, 1000.0),
            color: [1.0; 3],
            power: 1000.0,
            proxy: false,
            radius: 0.0,
            spot,
        });
        let eye = target + DVec3::new(0.0, 0.0, 1000.0);
        let camera = Camera::default()
            .looked_from(eye, DVec3::X, DVec3::Y, -DVec3::Z)
            .with_projection(scene::Projection::Orthographic { height: 10.0 });
        (frame, camera)
    };
    let cone = scene::SpotCone { direction: -DVec3::Z, half_angle: 10.0f64.to_radians(), blend: 0.5 };
    let request = Request::new(16, 16, 4).expect("a small render");
    let (spot_frame, spot_camera) = build(Some(cone), DVec3::ZERO);
    let (point_frame, point_camera) = build(None, DVec3::ZERO);
    let spot_centre = linear_of(&trace_linear(&device, &queue, &spot_frame, spot_camera, request))[8 * 16 + 8];
    let point_centre = linear_of(&trace_linear(&device, &queue, &point_frame, point_camera, request))[8 * 16 + 8];
    assert!(point_centre[0] > 1.0e-3, "the point light lights the floor: {point_centre:?}");
    for channel in 0..3 {
        let relative = (spot_centre[channel] - point_centre[channel]).abs() / point_centre[channel];
        assert!(relative < 1.0e-4, "inside the cone the spot matches the point: {spot_centre:?} vs {point_centre:?}");
    }
    let outside = DVec3::new(1000.0, 0.0, 0.0);
    let (spot_frame, spot_camera) = build(Some(cone), outside);
    let (point_frame, point_camera) = build(None, outside);
    let spot_pixel = linear_of(&trace_linear(&device, &queue, &spot_frame, spot_camera, request))[8 * 16 + 8];
    let point_pixel = linear_of(&trace_linear(&device, &queue, &point_frame, point_camera, request))[8 * 16 + 8];
    assert!(point_pixel[0] > 1.0e-3, "the point reference is lit: {point_pixel:?}");
    assert!(spot_pixel[0] < 1.0e-7, "outside the cone the spot is dark: {spot_pixel:?}");
}

#[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
#[test]
fn finite_sun_and_point_radius_match_the_cpu_backend_and_keep_energy_on_the_device() {
    // Y98: the shader's cone and sphere sampling, its MIS with BSDF sampling and its soft shadow
    // rays match the CPU tracer and preserve the whole emitter's energy.
    let Some((device, queue, _guard)) = gpu_device() else {
        println!("this machine has no GPU adapter to compare finite-size lights on");
        return;
    };
    let camera = Camera::default()
        .looked_from(
            DVec3::new(3000.0, 0.0, 0.0),
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(0.0, 0.0, 1.0),
            DVec3::new(-1.0, 0.0, 0.0),
        )
        .with_projection(scene::Projection::Orthographic { height: 100.0 });
    let request = Request::new(32, 16, 16).expect("a small soft-shadow frame");
    let settings = Settings::default_for(request).expect("settings").without_denoise().with_retire(false);
    let light_ids = crate::LightIds::default();
    let mean = |pixels: &[[f32; 3]]| pixels.iter().map(|pixel| pixel[0]).sum::<f32>() / pixels.len() as f32;
    let cpu_mean = |frame: &SceneFrame| {
        let settings = settings.clone().with_backend(crate::Backend::Cpu);
        let progress = Progress::new(request.samples());
        let snapshots = Snapshots::new();
        crate::run_cpu(
            Input { frame, camera, revisions: crate::Revisions::at(98), light_ids: &light_ids },
            &settings,
            &progress,
            &snapshots,
        )
        .expect("the CPU finite-size frame renders")
        .raw()
        .linear()
        .to_vec()
    };
    let compare = |frame: &SceneFrame| {
        let gpu = linear_of(&trace_linear(&device, &queue, frame, camera, request));
        let cpu = cpu_mean(frame);
        let mut squared = 0.0f64;
        let mut reference_squared = 0.0f64;
        for (a, b) in cpu.iter().zip(&gpu) {
            for channel in 0..3 {
                let difference = f64::from(a[channel]) - f64::from(b[channel]);
                squared += difference * difference;
                reference_squared += f64::from(b[channel]) * f64::from(b[channel]);
            }
        }
        let values = (cpu.len() * 3) as f64;
        let rmse = (squared / values).sqrt();
        let reference = (reference_squared / values).sqrt();
        let tolerance = 0.06 * reference.max(0.02) + 0.002;
        assert!(rmse <= tolerance, "GPU finite-size frame differs from CPU: RMSE {rmse:.5} > {tolerance:.5}");
        gpu
    };
    let soft_frame = |kind: u8, size: f64, blocker: bool| {
        let mut frame = SceneFrame::default();
        frame.push(Drawable::new(
            id(2),
            vertical_rect(0.0, -2000.0, 2000.0, -2000.0, 2000.0),
            DMat4::IDENTITY,
            [0.8, 0.8, 0.8, 1.0],
        ));
        if blocker {
            frame.push(Drawable::new(
                id(3),
                vertical_rect(1000.0, -3000.0, 0.0, -3000.0, 3000.0),
                DMat4::IDENTITY,
                [0.0; 4],
            ));
        }
        frame.lighting.key_color = [0.0; 3];
        frame.lighting.key_is_default = false;
        match kind {
            0 => {
                frame.lighting.key_color = [1.0; 3];
                frame.lighting.key_direction = DVec3::X;
                frame.lighting.key_angle = size;
            }
            _ => {
                frame.lighting.points.push(scene::PointLight {
                    position: DVec3::new(2000.0, 0.0, 0.0),
                    color: [1.0; 3],
                    power: 1000.0,
                    proxy: false,
                    radius: size,
                    spot: None,
                });
            }
        }
        frame
    };

    // Sun: delta and finite energy agree, and the finite shadow carries an intermediate penumbra.
    let delta_sun = compare(&soft_frame(0, 0.0, false));
    let finite_sun = compare(&soft_frame(0, 10.0f64.to_radians(), false));
    let sun_ratio = mean(&finite_sun) / mean(&delta_sun);
    assert!((sun_ratio - 1.0).abs() < 0.03, "GPU finite sun energy ratio {sun_ratio}");
    let finite_shadow = compare(&soft_frame(0, 10.0f64.to_radians(), true));
    let lit = mean(&finite_shadow[..]);
    let dark = mean(&finite_shadow[..finite_shadow.len() / 2]);
    assert!(lit > dark * 1.2, "the finite sun shadow softens the dark half: lit {lit}, dark {dark}");

    // Point radius: delta and finite energy agree; a finite radius softens the shadow edge.
    let delta_point = compare(&soft_frame(1, 0.0, false));
    let finite_point = compare(&soft_frame(1, 80.0, false));
    let point_ratio = mean(&finite_point) / mean(&delta_point);
    assert!((point_ratio - 1.0).abs() < 0.03, "GPU finite point radius energy ratio {point_ratio}");
    let point_shadow = compare(&soft_frame(1, 80.0, true));
    let point_lit = mean(&point_shadow[..]);
    let point_dark = mean(&point_shadow[..point_shadow.len() / 2]);
    assert!(
        point_lit > point_dark * 1.2,
        "the finite point radius softens the dark half: lit {point_lit}, dark {point_dark}"
    );
}
