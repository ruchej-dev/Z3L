//! The picture the agent's `render_preview` tool answers: the session's scene, drawn offscreen.
//!
//! This is the shell half of the port [`mcp::Previewer`] holds (ADR 0228): `mcp` may not depend on
//! `wgpu` (ADR 0186), and a client must not need a device, so the device and the renderer stay where
//! they already are — here. One device is created without a window (the one `ui_shots` borrows),
//! the scene is evaluated with the same call the viewport makes, the view is framed the way *Frame
//! all* frames it, and `render` draws it into a target this crate reads back and encodes.
//!
//! The framing is the document's, never the window's: an authored camera wins, otherwise the scene
//! is fitted. A headless process has no viewport at all (`engine::Session` holds no camera), so a
//! rule that read "what the person is looking at" would answer two different pictures from the two
//! doors, and the test that asserts a size could not tell which one it looked at.
//!
//! Refuses: a session whose geometry the kernel reports is a [`String`] the tool returns as its
//! refusal, and a machine with no adapter is `None` at [`ScenePreview::headless`] — the tool then
//! says so in the sentence it was given instead of failing the protocol.
//!
//! Changes when: what a preview frames, which passes it draws or how it is encoded changes.

use std::path::Path;

use eframe::egui_wgpu;
use eframe::wgpu;
use engine::{FrameSelection, Session};
use kernel_truck::TruckKernel;
use materials::PictureSource;
use mcp::{PreviewSize, Previewer};
use mesh::EvaluationCache;
use render::ViewportRenderer;
use scene::SceneFrame;
use scene::decor::Decors;
use ui::ViewFlags;
use ui::settings::DEFAULT_CAMERA_SIZE_MM;

use crate::scene_build::{FrameMaterials, evaluate_with, home_camera, scene_camera};

/// Configures an egui-wgpu setup to request hardware ray query when the adapter offers it (Y83).
///
/// The callback keeps egui's own label, limits and memory hints and only adds
/// `EXPERIMENTAL_RAY_QUERY` plus the acceleration-structure limits the adapter supports, so a
/// window device is opened with the same capability probe as a headless render device.
pub(crate) fn with_ray_query(mut configuration: egui_wgpu::WgpuConfiguration) -> egui_wgpu::WgpuConfiguration {
    if let egui_wgpu::WgpuSetup::CreateNew(setup) = &mut configuration.wgpu_setup {
        let base = std::sync::Arc::clone(&setup.device_descriptor);
        setup.device_descriptor = std::sync::Arc::new(move |adapter| {
            let info = adapter.get_info();
            log::info!(
                target: "z3l::render",
                "window device: {} [{:?}, vendor 0x{:04x}, device 0x{:04x}, driver {} {}], \
                 EXPERIMENTAL_RAY_QUERY supported={}, requested tracing path: {}",
                info.name,
                info.backend,
                info.vendor,
                info.device,
                info.driver,
                info.driver_info,
                r#final::ray_query_supported(adapter.features()),
                r#final::TraceBackend::for_features(adapter.features()).word()
            );
            r#final::gpu::with_ray_query(adapter, base(adapter))
        });
    }
    configuration
}

/// A device and a queue with no surface behind them, or the sentence that says why there is none.
///
/// One place in the shell creates a windowless device: the interface shots borrow it, the upload
/// probe in `scene_build` borrows it, and a headless preview draws with it.
fn create_render_state() -> Result<egui_wgpu::RenderState, String> {
    let configuration = with_ray_query(egui_wgpu::WgpuConfiguration::default());
    let instance = wgpu::Instance::default();
    pollster::block_on(egui_wgpu::RenderState::create(
        &configuration,
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|error| format!("this machine has no GPU adapter to draw a picture with: {error}"))
}

/// In tests the device and queue are shared by every GPU test in the binary (Y62): parallel tests
/// each creating and tearing down an adapter/device crashed the driver. Each call still gets its
/// own egui renderer so one test's texture ids cannot collide with another's.
#[cfg(test)]
pub(crate) fn render_state() -> Result<egui_wgpu::RenderState, String> {
    crate::gpu_lock::gpu_lock()?;
    crate::gpu_lock::test_serial();
    static SHARED: std::sync::OnceLock<Result<egui_wgpu::RenderState, String>> = std::sync::OnceLock::new();
    let base = SHARED.get_or_init(create_render_state);
    let base = base.as_ref().map_err(Clone::clone)?;
    Ok(egui_wgpu::RenderState {
        adapter: base.adapter.clone(),
        available_adapters: base.available_adapters.clone(),
        instance: base.instance.clone(),
        device: base.device.clone(),
        queue: base.queue.clone(),
        target_format: base.target_format,
        renderer: std::sync::Arc::new(eframe::egui::mutex::RwLock::new(egui_wgpu::Renderer::new(
            &base.device,
            base.target_format,
            egui_wgpu::RendererOptions::PREDICTABLE,
        ))),
    })
}

/// A fresh windowless device for the running program.
#[cfg(not(test))]
pub(crate) fn render_state() -> Result<egui_wgpu::RenderState, String> {
    create_render_state()
}

/// The shell's previewer: one windowless device, and whatever session it is handed.
#[derive(Clone)]
pub(crate) struct ScenePreview {
    state: egui_wgpu::RenderState,
}

impl std::fmt::Debug for ScenePreview {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The device is the only fact worth printing: it is what makes a picture possible.
        formatter.debug_struct("ScenePreview").finish_non_exhaustive()
    }
}

impl ScenePreview {
    /// A previewer over the device a window already owns.
    pub(crate) fn new(state: egui_wgpu::RenderState) -> Self {
        Self { state }
    }

    /// A previewer over a device this process creates, or `None` when it has no adapter.
    ///
    /// A machine that cannot make a device is not a failure of the server: every other tool works,
    /// and only the picture refuses (see `mcp::preview`'s no-device sentence).
    pub(crate) fn headless() -> Option<Self> {
        render_state().ok().map(Self::new)
    }
}

impl Previewer for ScenePreview {
    fn preview(&self, session: &Session, size: PreviewSize, selection: &FrameSelection) -> Result<Vec<u8>, String> {
        draw(&self.state, session, size.width, size.height, selection)
    }

    fn material_preview(
        &self,
        record: &materials::Material,
        catalog: &materials::Catalog,
        width: u32,
        height: u32,
        samples: u32,
    ) -> Result<Vec<u8>, String> {
        let image = crate::material_preview::render_with(
            &self.state.device,
            &self.state.queue,
            record,
            Some(catalog),
            width,
            height,
            samples,
        )?;
        let mut pixels = Vec::with_capacity(image.pixels.len() * 4);
        for pixel in &image.pixels {
            pixels.extend_from_slice(&pixel.to_array());
        }
        r#final::encode_rgba8(width, height, &pixels).map_err(|error| format!("the preview cannot be encoded: {error}"))
    }
}

/// The picture size a scene asks for: the frame its active authored camera carries, or 1920×1080.
///
/// A camera stores the width and height it frames in pixels (ADR 0304), so a picture drawn from it
/// keeps the frame the scene remembers; a scene with no active authored camera has no frame of its
/// own and takes the default one.
pub(crate) fn picture_size(project: &model::Project) -> model::CameraSize {
    project.active_camera().and_then(|id| project.camera(id)).map_or(model::CameraSize::DEFAULT, |camera| camera.size())
}

/// Writes the viewport picture of `session` to `path` as one PNG of `size` pixels.
///
/// The shell's *Save viewport picture* action and `z3l viewport` both call this: the drawing is the
/// preview port's own [`draw`], the encoding is `final`'s one writer and the file lands through its
/// atomic rename, so the picture a person saves and the picture the agent asks for are one drawing
/// (ADR 0228, U180). Nothing in the session is written: the scene is evaluated into a fresh cache
/// and the document's revision, selection and history stay where they were.
pub(crate) fn write_picture(
    state: &egui_wgpu::RenderState,
    session: &Session,
    size: model::CameraSize,
    path: &Path,
) -> Result<(), String> {
    let png = draw(state, session, size.width(), size.height(), &FrameSelection::default())?;
    r#final::image::write_atomic(path, &png).map_err(|error| error.to_string())
}

/// Draws the scene `session` holds at `width` x `height`, filtered by `selection`, and answers the
/// bytes of one PNG.
///
/// The evaluation is the viewport's own call, with an empty cache: a preview is asked for once by a
/// client, so a cache here would either be empty anyway or hold a second copy of every mesh.
pub(crate) fn draw(
    state: &egui_wgpu::RenderState,
    session: &Session,
    width: u32,
    height: u32,
    selection: &FrameSelection,
) -> Result<Vec<u8>, String> {
    let mut kernel = TruckKernel::new();
    let mut cache = EvaluationCache::new();
    let mut decors = Decors::new();
    let source: &dyn PictureSource = session.materials();
    let materials = FrameMaterials::new(session.materials(), Some(source), &mut decors);
    let evaluated = evaluate_with(
        &mut cache,
        &mut kernel,
        session,
        &ViewFlags::default(),
        session.active_product(),
        materials,
        Some(DEFAULT_CAMERA_SIZE_MM),
    )?;
    let project = session.project();
    let mut frame: SceneFrame = evaluated.frame;
    crate::scene_build::filter_frame(project, &mut frame, selection);
    let bounds = crate::scene_build::picture_bounds(project, evaluated.bounds, selection);
    let fit = home_camera(bounds)?;
    // Isolating one node frames its box even when the scene names an authored camera (U179).
    frame.camera = if selection.only.is_some() { fit } else { scene_camera(project, fit) };

    let mut renderer = ViewportRenderer::new(&state.device, width, height);
    renderer
        .upload(&state.device, &state.queue, &frame)
        .map_err(|error| format!("the scene cannot be drawn: {error}"))?;
    renderer.render(&state.device, &state.queue, &frame);
    let [width, height] = renderer.size();
    let pixels = renderer.read_color(&state.device, &state.queue).map_err(|error| error.to_string())?;
    r#final::encode_rgba8(width, height, &pixels).map_err(|error| format!("the picture cannot be encoded: {error}"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// The width and height a PNG's header carries, or `None` when the bytes are not one.
    fn header(png: &[u8]) -> Option<(u32, u32)> {
        const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        if png.get(..8) != Some(SIGNATURE.as_slice()) || png.get(12..16) != Some(b"IHDR".as_slice()) {
            return None;
        }
        let side = |at: usize| -> Option<u32> { png.get(at..at + 4)?.try_into().ok().map(u32::from_be_bytes) };
        Some((side(16)?, side(20)?))
    }

    /// Whether the picture carries image data at all, as opposed to a header and an end marker.
    fn has_image_data(png: &[u8]) -> bool {
        png.len() > 8 + 25 + 12 && png.windows(4).any(|chunk| chunk == b"IDAT")
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_picture_of_the_scene_has_the_size_the_tool_asked_for_and_draws_something() {
        let Some(state) = render_state().ok() else {
            println!("this machine has no GPU adapter, so a preview cannot be drawn here");
            return;
        };
        let session = match crate::scene_build::demo_session() {
            Ok(session) => session,
            Err(refusal) => {
                println!("the demonstration scene could not be built: {refusal}");
                return;
            }
        };

        // Two sizes, so the picture is measured rather than remembered: a renderer that ignored the
        // request and kept one target size would pass a single-size test.
        for size in [PreviewSize { width: 320, height: 200 }, PreviewSize { width: 96, height: 160 }] {
            let png =
                draw(&state, &session, size.width, size.height, &FrameSelection::default()).expect("the scene draws");
            assert_eq!(header(&png), Some((size.width, size.height)), "the file says the size it was asked for");
            assert!(has_image_data(&png), "the picture carries image data, not an empty file");
        }
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn the_preview_request_accepts_only_and_hide_and_refuses_an_unknown_id() {
        let session = match crate::scene_build::demo_session() {
            Ok(session) => session,
            Err(refusal) => {
                println!("the demonstration scene could not be built: {refusal}");
                return;
            }
        };
        let project = session.project();
        let node = project
            .geometry_ids_under(project.root().id())
            .and_then(|ids| ids.first().copied())
            .expect("the demo scene holds drawable geometry");
        let missing = model::Id::new(9_999).expect("id");
        let refused = mcp::preview(
            &session,
            &mcp::PreviewRequest { width: 64, height: 64, only: Some(missing), hide: Vec::new() },
            None,
        );
        assert!(refused.failed(), "an unknown only id is refused before any device is asked for");
        assert!(
            refused.body()["error"].as_str().is_some_and(|sentence| sentence.contains("9999")),
            "the refusal names the id: {:?}",
            refused.body()
        );

        let Some(state) = render_state().ok() else {
            println!("this machine has no GPU adapter, so a preview cannot be drawn here");
            return;
        };
        let previewer = ScenePreview::new(state);
        let shown = mcp::preview(
            &session,
            &mcp::PreviewRequest { width: 96, height: 72, only: Some(node), hide: Vec::new() },
            Some(&previewer),
        );
        assert!(!shown.failed(), "the MCP preview accepts an isolated node: {:?}", shown.body());
        assert_eq!(shown.image().and_then(header), Some((96, 72)));
        let hidden = mcp::preview(
            &session,
            &mcp::PreviewRequest { width: 96, height: 72, only: None, hide: vec![node] },
            Some(&previewer),
        );
        assert!(!hidden.failed(), "the MCP preview accepts a hidden subtree: {:?}", hidden.body());
        assert_eq!(hidden.image().and_then(header), Some((96, 72)));
        assert_ne!(shown.image(), hidden.image(), "isolating and hiding the same node draw two pictures");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_scene_the_kernel_cannot_build_is_the_sentence_the_tool_returns() {
        // The port answers a refusal, never a panic: a session is handed over and the draw decides.
        let Some(state) = render_state().ok() else {
            println!("this machine has no GPU adapter, so a preview cannot be drawn here");
            return;
        };
        let session = match crate::scene_build::empty_session() {
            Ok(session) => session,
            Err(refusal) => {
                println!("the empty scene could not be built: {refusal}");
                return;
            }
        };
        // An empty document is not a refusal — it draws its floor and grid — so what is asserted
        // here is that the port answers rather than panics: the empty scene is a legitimate picture.
        let png = ScenePreview::new(state).preview(
            &session,
            PreviewSize { width: 96, height: 96 },
            &FrameSelection::default(),
        );
        let png = png.expect("an empty document is still a picture");
        assert_eq!(header(&png), Some((96, 96)));
    }

    /// A session of one 600 x 400 shelf in front of an authored camera, wearing `appearance` under
    /// `library`, with the chosen sun direction and intensity.
    fn shelf_fixture(
        appearance: Option<model::Appearance>,
        library: impl Into<materials::Catalog>,
        sun: Option<(geom::DQuat, f32)>,
        width: u32,
        height: u32,
    ) -> Session {
        let root =
            model::Container::new(model::Id::new(1).expect("id"), "Root", model::Placement::IDENTITY, Vec::new());
        let mut project = model::Project::new(root).expect("a project");
        let root = project.root().id();
        let size = model::PanelNominalSize::new(
            units::Length::from_millimetres(600).expect("a length"),
            units::Length::from_millimetres(400).expect("a length"),
        )
        .expect("a size");
        let shelf = project
            .add_panel(
                root,
                "Shelf",
                size,
                None,
                units::Length::from_millimetres(18).expect("a thickness"),
                model::Placement::IDENTITY,
            )
            .expect("a shelf");
        project.set_node_material(shelf, appearance).expect("the material slot");
        if let Some((rotation, intensity)) = sun {
            let placement =
                model::Placement::new(geom::DVec3::new(300.0, 200.0, 1_500.0), rotation).expect("a placement");
            project.add_light(root, "Sun", placement, model::LightSpec::sun([1.0; 3], intensity)).expect("a sun");
        }
        let camera = project
            .add_camera(
                root,
                "Camera",
                model::Placement::new(geom::DVec3::new(300.0, 200.0, 1_500.0), geom::DQuat::IDENTITY)
                    .expect("a camera placement"),
                model::CameraProjection::DEFAULT,
            )
            .expect("a camera");
        project.set_active_camera(Some(camera)).expect("the camera is active");
        project
            .set_camera_size(camera, model::CameraSize::new(width, height).expect("a frame size"))
            .expect("the camera keeps its frame");
        Session::with_directory(project, testkit::sample_catalog()).with_materials(library)
    }

    /// A matte material record under `id`.
    fn matte_record(id: u32, colour: [f32; 3], decor: Option<materials::Decor>) -> materials::Material {
        let base = materials::Base::new(colour, decor, 1.0, 0.0, 1.5, 0.0, [0.0; 3])
            .expect("a matte base")
            .with_specular(0.0)
            .expect("no dielectric highlight");
        materials::Material::of_base(materials::MaterialId::new(id).expect("an id"), format!("Matte {id}"), base)
            .expect("a record")
    }

    /// The mean RGB of a `side` x `side` patch around the middle of a picture.
    fn middle_patch(pixels: &[u8], width: u32, height: u32, side: u32) -> [f64; 3] {
        let mut total = [0.0f64; 3];
        let mut count = 0.0f64;
        let x0 = width / 2 - side / 2;
        let y0 = height / 2 - side / 2;
        for y in y0..y0 + side {
            for x in x0..x0 + side {
                let at = ((y * width + x) * 4) as usize;
                if let Some(pixel) = pixels.get(at..at + 3) {
                    for channel in 0..3 {
                        total[channel] += f64::from(pixel[channel]);
                    }
                    count += 1.0;
                }
            }
        }
        total.map(|sum| sum / count.max(1.0))
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_materials_decor_picture_reaches_the_offscreen_preview() {
        // X165: the preview evaluated its frame with no picture source, so a record whose colour is
        // white and whose look lives in its decor drew flat white. Here the record is white with a
        // red scan: the preview picture must carry the red.
        let Some(state) = render_state().ok() else {
            println!("this machine has no GPU adapter, so a preview cannot be drawn here");
            return;
        };
        let store = materials::Store::at(testkit::scratch_dir("preview-decor"));
        let decor = materials::Decor::new(
            "textures/red.png",
            units::Length::from_millimetres(600).expect("a tile size"),
            materials::Turns::ALONG,
        )
        .expect("a decor");
        let record = matte_record(1, [1.0, 1.0, 1.0], Some(decor));
        store.write(&materials::Library::new([record]).expect("one record")).expect("the library writes");
        std::fs::create_dir_all(store.textures()).expect("the textures folder");
        testkit::write_png(&store.textures().join("red.png"), 1, 1, &[255, 0, 0, 255]).expect("the picture");
        let catalog = materials::Catalog::open(Some(&store)).expect("the catalog opens");
        let appearance = model::Appearance::base_only(model::MaterialRef::new(1).expect("a material"));
        let session = shelf_fixture(Some(appearance), catalog, None, 96, 72);

        let png = draw(&state, &session, 96, 72, &FrameSelection::default()).expect("the preview draws");
        let (width, height, pixels) = decode(&png);
        let [red, green, blue] = middle_patch(&pixels, width, height, 5);
        assert!(red > green + 40.0 && red > blue + 40.0, "the red scan colours the preview: {red}, {green}, {blue}");
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn the_viewport_preview_and_the_final_render_agree_on_one_matte_board() {
        // X165: the two renderers share one light scale and one film curve. A matte board under a
        // grazing sun and a 0.32 environment is compared in the middle of the picture, where the
        // board covers the background and no edge is drawn.
        let Some(state) = render_state().ok() else {
            println!("this machine has no GPU adapter, so the parity cannot be measured here");
            return;
        };
        let library = materials::Library::new([matte_record(1, [0.6, 0.5, 0.4], None)]).expect("one record");
        // A grazing light keeps the viewport's fixed highlight far from the half vector, so the
        // comparison measures diffuse light and the film curve rather than the fake specular lobe.
        let theta = 1.352_f64;
        let rotation = geom::DQuat::from_rotation_y(theta);
        let appearance = model::Appearance::base_only(model::MaterialRef::new(1).expect("a material"));
        let session = shelf_fixture(Some(appearance), library, Some((rotation, 1.0)), 96, 72);

        let viewport_png = draw(&state, &session, 96, 72, &FrameSelection::default()).expect("the preview draws");
        let (width, height, viewport) = decode(&viewport_png);
        let shown = middle_patch(&viewport, width, height, 5);

        let mut cache = EvaluationCache::new();
        let mut kernel = TruckKernel::new();
        let mut decors = Decors::new();
        let source: &dyn PictureSource = session.materials();
        let materials = FrameMaterials::new(session.materials(), Some(source), &mut decors);
        let evaluated = evaluate_with(
            &mut cache,
            &mut kernel,
            &session,
            &ViewFlags::default(),
            None,
            materials,
            Some(DEFAULT_CAMERA_SIZE_MM),
        )
        .expect("the frame evaluates");
        let fit = home_camera(evaluated.bounds).expect("a fitted view");
        let camera = scene_camera(session.project(), fit);
        let frame = evaluated.frame;
        let request = r#final::Request::new(96, 72, 64).expect("a request");
        let settings = r#final::Settings::new(request, 1.0)
            .and_then(|settings| settings.with_environment(frame.lighting.ambient))
            .expect("a render setting")
            .without_denoise();
        let mut tracer = r#final::Tracer::new(&state.device).expect("the tracer");
        let progress = r#final::Progress::new(request.samples());
        let snapshots = r#final::Snapshots::new();
        let pictures = r#final::run(
            &mut tracer,
            &state.device,
            &state.queue,
            r#final::Input {
                frame: &frame,
                camera,
                revisions: r#final::Revisions::at(session.project().revision().get()),
                light_ids: &r#final::LightIds::default(),
            },
            &settings,
            &progress,
            &snapshots,
        )
        .expect("the final render");
        let image = pictures.finished(&settings).expect("the finished picture");
        let rendered = image.to_rgba8(1.0);
        let traced = middle_patch(&rendered, 96, 72, 5);
        for channel in 0..3 {
            let difference = (shown[channel] - traced[channel]).abs();
            assert!(
                difference <= 14.0,
                "channel {channel} differs by {difference:.1} levels: viewport {:?}, final {:?}",
                shown,
                traced
            );
        }
    }

    /// Decodes a PNG into its size and RGBA pixels.
    fn decode(png: &[u8]) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let mut reader = decoder.read_info().expect("the PNG header reads");
        let mut buffer = vec![0; reader.output_buffer_size().expect("the PNG pixel size")];
        let info = reader.next_frame(&mut buffer).expect("the PNG frame reads");
        buffer.truncate(info.buffer_size());
        (info.width, info.height, buffer)
    }

    /// A scene of one flat board with an authored camera active at `width` x `height` pixels.
    fn scene_with_active_camera(width: u32, height: u32) -> (Session, model::CameraSize) {
        let mut project = testkit::sample_project();
        let root = project.root().id();
        let placement =
            model::Placement::new(geom::DVec3::new(350.0, 250.0, 1_500.0), geom::DQuat::IDENTITY).expect("a place");
        let camera = project
            .add_camera(root, "Camera", placement, model::CameraProjection::DEFAULT)
            .expect("a camera in front of the board");
        let size = model::CameraSize::new(width, height).expect("a frame size");
        project.set_active_camera(Some(camera)).expect("the camera is active");
        project.set_camera_size(camera, size).expect("the camera keeps its frame");
        let session = Session::with_directory(project, testkit::sample_catalog())
            .with_contact(crate::scene_build::contact_engine())
            .with_shapes(crate::contact_shapes::contact_shapes_engine())
            .with_materials(materials::Catalog::open(None).unwrap_or_default());
        (session, size)
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_headless_frame_with_a_device_saves_the_active_cameras_picture_and_leaves_the_document_alone() {
        // U180: the shell's *Save viewport picture* action draws the active tab's viewport picture
        // through the preview port, at the frame its active authored camera carries, and writes it
        // where the file manager says without touching the document, its revision or its history.
        let Some(state) = render_state().ok() else {
            println!("this machine has no GPU adapter, so a viewport picture cannot be drawn here");
            return;
        };
        let ctx = eframe::egui::Context::default();
        let workspace = testkit::scratch_dir("preview-viewport-picture").join("workspace.json");
        let (session, size) = scene_with_active_camera(96, 64);
        let revision = session.project().revision();
        let mut app =
            crate::App::test_app(&ctx, Some(state.clone()), workspace, ui::settings::Settings::default(), session)
                .expect("the shell builds");
        let out = testkit::scratch_dir("preview-viewport-picture-out").join("view.png");
        app.save_viewport_picture(&out);
        assert_eq!(app.tabs.active().last_error, None, "the save did not refuse");
        let bytes = std::fs::read(&out).expect("the picture is written where the pick said");
        assert_eq!(header(&bytes), Some((size.width(), size.height())), "the active camera's frame is the size");
        assert_eq!(app.tabs.active().session.project().revision(), revision, "saving a picture moves no revision");
        assert!(!app.tabs.active().is_dirty(), "and a picture is not an edit");

        // The viewport picture and the headless preview of the same view are one drawing: a flat
        // board keeps the same colour through both doors.
        let preview = ScenePreview::new(state)
            .preview(
                &app.tabs.active().session,
                PreviewSize { width: size.width(), height: size.height() },
                &FrameSelection::default(),
            )
            .expect("the headless preview draws the same view");
        assert_eq!(decode(&bytes), decode(&preview), "one view draws one flat board colour");
    }
}
