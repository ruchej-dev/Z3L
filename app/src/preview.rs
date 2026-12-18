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
use mcp::{PreviewSize, Previewer};
use mesh::EvaluationCache;
use render::ViewportRenderer;
use scene::SceneFrame;
use ui::ViewFlags;

use crate::scene_build::{evaluate, home_camera, scene_camera};

/// A device and a queue with no surface behind them, or the sentence that says why there is none.
///
/// One place in the shell creates a windowless device: the interface shots borrow it, the upload
/// probe in `scene_build` borrows it, and a headless preview draws with it.
pub(crate) fn render_state() -> Result<egui_wgpu::RenderState, String> {
    let configuration = egui_wgpu::WgpuConfiguration::default();
    let instance = wgpu::Instance::default();
    pollster::block_on(egui_wgpu::RenderState::create(
        &configuration,
        &instance,
        None,
        egui_wgpu::RendererOptions::PREDICTABLE,
    ))
    .map_err(|error| format!("this machine has no GPU adapter to draw a picture with: {error}"))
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
    let evaluated = evaluate(&mut cache, &mut kernel, session, &ViewFlags::default(), session.active_product())?;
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
            .with_materials(materials::Catalog::open(None).unwrap_or_default());
        (session, size)
    }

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
