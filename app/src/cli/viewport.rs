//! `z3l viewport`: the picture the viewport draws of a saved scene, with no window.
//!
//! The viewport's look — the same drawing the assistant's `render_preview` tool answers and the
//! shell's *Save viewport picture* row writes — is the fast raster picture of the scene, not the
//! path tracer's converged plate (`z3l render`). It evaluates the saved scene as the viewport does,
//! frames it by the active authored camera when the document has one and fits it otherwise, and
//! takes the picture size from that camera's frame when the line names no `--size` (U180, ADR 0228).
//!
//! Nothing here mutates the document: the scene file is read, the picture is written through the
//! shell's preview port and `final`'s one PNG writer, and the file on disk is left as it was.
//!
//! Refuses: a scene that does not read, a size outside the camera frame's bounds (16 to 8192 pixels
//! a side and at most 16 megapixels, the refusal naming the value) and a machine with no adapter to
//! draw with — each a sentence, never an empty or black file.
//!
//! Changes when: what a headless viewport picture takes from the line, or where it writes, changes.

use materials::Store;
use project::SceneFile;

use super::{CliError, ViewportArgs};

/// Draws the viewport picture of a saved scene to one PNG and returns the lines to print.
pub fn perform(args: &ViewportArgs) -> Result<Vec<String>, CliError> {
    // The workshop's own folder, the same one the window reads: a board the scene faces arrives with
    // its decor instead of the placeholder tone (Y7, Y8, Y9).
    let store = crate::settings_store::SettingsStore::for_workspace().materials();
    let state = crate::preview::render_state().map_err(CliError::Viewport)?;
    perform_with(args, store.as_ref(), &state)
}

/// The same picture over an explicit workshop folder and an explicit device, so a test never reads
/// the developer's own settings folder — the seam `z3l render` keeps (U179).
fn perform_with(
    args: &ViewportArgs,
    store: Option<&Store>,
    state: &eframe::egui_wgpu::RenderState,
) -> Result<Vec<String>, CliError> {
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let overrides = super::material::scene_overrides(&scene, &args.scene)?;
    let workshop = crate::materials_watch::open(store);
    let library = super::material::catalog_with_scene(workshop.library, overrides.as_ref());
    let session = super::recipe::bare_session_of(scene.into_document())?.with_materials(library);
    let size = args.size.unwrap_or_else(|| crate::preview::picture_size(session.project()));
    crate::preview::write_picture(state, &session, size, &args.out).map_err(CliError::Viewport)?;
    let mut lines = Vec::new();
    if let Some(refusal) = workshop.refusal {
        lines.push(format!(
            "the workshop's material library could not be read, so no board is faced: {}",
            refusal.sentence
        ));
    }
    let bytes = std::fs::metadata(&args.out).map(|metadata| metadata.len()).unwrap_or(0);
    lines.push(format!("{}: {} x {}, {} bytes", args.out.display(), size.width(), size.height(), bytes));
    Ok(lines)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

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

    /// A saved scene of one flat board with an authored camera active at `width` x `height` pixels.
    fn camera_scene(name: &str, width: u32, height: u32) -> (std::path::PathBuf, std::path::PathBuf) {
        let directory = testkit::scratch_dir(name);
        let mut project = testkit::sample_project();
        let root = project.root().id();
        let placement =
            model::Placement::new(geom::DVec3::new(350.0, 250.0, 1_500.0), geom::DQuat::IDENTITY).expect("a place");
        let camera = project
            .add_camera(root, "Camera", placement, model::CameraProjection::DEFAULT)
            .expect("a camera in front of the board");
        project.set_active_camera(Some(camera)).expect("the camera is active");
        project
            .set_camera_size(camera, model::CameraSize::new(width, height).expect("a frame size"))
            .expect("the camera keeps its frame");
        let scene = directory.join("board.z3l");
        SceneFile::new(project).write(&scene).expect("the scene writes");
        (scene, directory.join("view.png"))
    }

    #[ignore = "needs a GPU adapter; opt-in via `cargo xtask test-gpu`"]
    #[test]
    fn a_viewport_picture_writes_the_requested_or_camera_size_and_never_moves_the_scene() {
        let (scene, out) = camera_scene("cli-viewport-size", 320, 200);
        let before = std::fs::read(&scene).expect("the scene reads");
        let revision = SceneFile::read(&scene).expect("the scene reads").into_document().revision();

        let Ok(state) = crate::preview::render_state() else {
            println!("this machine has no GPU adapter, so the viewport picture cannot be drawn here");
            return;
        };

        // No `--size`: the active authored camera's frame is the picture size.
        let args = ViewportArgs { scene: scene.clone(), out: out.clone(), size: None };
        perform_with(&args, None, &state).expect("the picture draws");
        let (width, height, _) = decode_png(&out);
        assert_eq!((width, height), (320, 200), "the active camera's frame is the picture's");

        // `--size` names another frame and the picture follows it.
        let asked = model::CameraSize::new(128, 96).expect("a frame size");
        let args = ViewportArgs { scene: scene.clone(), out: out.clone(), size: Some(asked) };
        perform_with(&args, None, &state).expect("the overridden picture draws");
        let (width, height, _) = decode_png(&out);
        assert_eq!((width, height), (128, 96), "`--size` overrides the camera's frame");

        assert_eq!(
            std::fs::read(&scene).expect("the scene reads"),
            before,
            "the scene file is byte for byte as it was"
        );
        assert_eq!(SceneFile::read(&scene).expect("the scene reads").into_document().revision(), revision);
    }
}
