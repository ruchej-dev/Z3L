//! `z3l render`: one final image of a saved scene, with no window.
//!
//! The image a catalogue needs is one still picture of the file a workshop saved, and producing it
//! must not need a person, a window or a GPU surface: the subcommand reads the scene, evaluates the
//! frame the viewport would draw, takes the active authored camera when the document has one and a
//! fitted view when it does not, and hands the frame to `final`'s one entry point — `render.final`
//! (ADR 0210). Nothing here mutates the document: the document is read, the image is written, and the
//! scene file is left exactly as it was.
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
//! Refuses: a scene that does not read, a size, a sample count or an exposure outside `final`'s own
//! ranges (the refusal names the field and the limit), and a machine with no adapter that can trace —
//! each a sentence the shell prints, never a black file.
//!
//! Changes when: what a headless render takes from the line, or where it writes, changes.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::wgpu;
// The crate is named `final`, which Rust reserves, so every path into it is written raw. The package
// keeps the bare name the layer map and the plan use (ADR 0135, ADR 0210).
use engine::Session;
use r#final::{FinalError, Input, Progress, Request, Settings, Snapshots, Tracer, run, save};
use kernel_truck::TruckKernel;
use materials::Store;
use mesh::EvaluationCache;
use project::SceneFile;
use ui::ViewFlags;

use super::{CliError, RenderArgs};

/// The image size a run makes when the line does not name one: 1920 by 1080 is a catalogue plate at
/// the size a workshop screen shows, and it costs a fraction of the A4 print the interface asks for.
pub const DEFAULT_SIZE: (u32, u32) = (1920, 1080);

/// The samples per pixel a run takes when the line does not name a count.
///
/// Four is a draft: it shows the camera, the light and the silhouette in a second or two, and one
/// sample is not enough to see anything at a tie. A printable image names its own count.
pub const DEFAULT_SAMPLES: u32 = 4;

/// The session and the frame the viewport would draw of `document`, through `store`.
///
/// One function for the two halves a workshop expects to agree: the session carries the render
/// library and the frame is built with the folder its pictures live in, so a panel that names a
/// record arrives with that record's decor and finish instead of the placeholder tone (Y7, Y8, Y9).
/// A folder that cannot be read is the report's line and an empty library, never a failed run.
fn frame_of(
    document: model::Project,
    store: Option<&Store>,
) -> Result<(Session, crate::scene_build::EvaluatedScene, Option<String>), CliError> {
    let workshop = crate::materials_watch::open(store);
    let session = super::recipe::bare_session_of(document)?.with_materials(workshop.library);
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
    let scene = SceneFile::read(&args.scene).map_err(CliError::Scene)?;
    let (session, mut evaluated, refusal) = frame_of(scene.into_document(), store)?;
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
    let bounds = crate::scene_build::picture_bounds(session.project(), evaluated.bounds, &selection);
    let fallback = crate::scene_build::home_camera(bounds).map_err(CliError::Render)?;
    let camera = if selection.only.is_some() {
        // Isolating one node frames its box even when the scene names an authored camera (U179).
        fallback
    } else {
        match args.camera {
            super::CameraChoice::Scene => crate::scene_build::scene_camera(session.project(), fallback),
            super::CameraChoice::Fit => fallback,
        }
    };
    let revision = session.project().revision().get();
    let request = Request::new(args.width, args.height, args.samples).map_err(describe)?;
    let settings = Settings::new(request, args.exposure)
        .and_then(|settings| settings.with_environment(args.studio / 100.0))
        .map(|settings| if args.no_denoise { settings.without_denoise() } else { settings })
        .map_err(describe)?;
    let (device, queue) = device()?;
    let mut tracer = Tracer::new(&device).map_err(describe)?;
    let progress = Progress::new(request.samples());
    // The command line shows a percentage, not a picture: a run publishes into a mailbox nobody
    // takes, which is exactly the case the replace rule is for (Y6).
    let snapshots = Snapshots::new();
    let stop = AtomicBool::new(false);
    let progress_lines = std::thread::scope(|scope| {
        scope.spawn(|| watch(&progress, &stop));
        let result = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame: &evaluated.frame, camera, revision },
            &settings,
            &progress,
            &snapshots,
        );
        stop.store(true, Ordering::Relaxed);
        result
    });
    let image = progress_lines.map_err(describe)?;
    // The run draws the picture; writing it is this command's own act, because a headless render has
    // nobody to ask where the file goes (Y12).
    save(&image, args.exposure, &args.out).map_err(describe)?;
    let mut lines = Vec::new();
    if let Some(refusal) = refusal {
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
        request.samples(),
        bytes
    ));
    Ok(lines)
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
    fn a_render_only_frames_one_group_and_hide_omits_a_subtree_without_writing() {
        let directory = testkit::scratch_dir("render-only-hide");
        let (project, wanted, other, wall) = two_groups();
        let scene = directory.join("groups.z3l");
        SceneFile::new(project.clone()).write(&scene).expect("the scene writes");
        let before = std::fs::read(&scene).expect("the scene reads");
        let revision = project.revision();

        // The selectors work on the derived frame: only keeps the group's subtree, hide drops it.
        let (_, mut filtered, _) = frame_of(project.clone(), None).expect("the scene evaluates");
        let only_selection = engine::FrameSelection { only: Some(wanted), hide: Vec::new() };
        crate::scene_build::filter_frame(&project, &mut filtered.frame, &only_selection);
        assert!(!filtered.frame.drawables.is_empty());
        assert!(
            filtered.frame.drawables.iter().all(|drawable| project.is_in_subtree(drawable.id, wanted)),
            "only keeps the isolated group and its descendants"
        );
        let (_, mut hidden_frame, _) = frame_of(project.clone(), None).expect("the scene evaluates");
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
            camera: super::super::CameraChoice::Fit,
            no_denoise: true,
            only: None,
            hide: vec![missing],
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
                camera: super::super::CameraChoice::Fit,
                no_denoise: true,
                only,
                hide: Vec::new(),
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
            camera: super::super::CameraChoice::Fit,
            no_denoise: false,
            only: None,
            hide: Vec::new(),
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
        let (_, evaluated, refusal) = frame_of(shelf(slot), Some(&folder("cli-render-decor"))).expect("a frame");
        assert!(refusal.is_none(), "the workshop's library was read: {refusal:?}");
        assert!(
            evaluated.frame.drawables.first().expect("the shelf draws").decor.is_some(),
            "the picture reaches the frame"
        );

        // A workspace with no workshop folder is the ordinary answer of a session that named nothing:
        // the frame is still one image, drawn in the tone every board was.
        let (_, plain, _) = frame_of(shelf(slot), None).expect("a frame");
        assert!(plain.frame.drawables.first().expect("the shelf draws").decor.is_none());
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
        let (session, evaluated, refusal) = frame_of(scene.into_document(), Some(&store)).expect("a frame");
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
        let image = run(
            &mut tracer,
            &device,
            &queue,
            Input { frame: &evaluated.frame, camera, revision: session.project().revision().get() },
            &settings,
            &progress,
            &snapshots,
        )
        .expect("the still life renders");
        let out = testkit::scratch_dir("final").join("studio-still-life.png");
        save(&image, 1.0, &out).expect("the picture is written");
        assert!(out.is_file(), "the still life is in {}", out.display());
        println!("the studio still life is in {}", out.display());
    }

    #[test]
    fn the_defaults_are_a_plate_a_screen_shows_and_a_draft_that_renders_in_seconds() {
        let (width, height) = DEFAULT_SIZE;
        assert!(Request::new(width, height, DEFAULT_SAMPLES).is_ok(), "the defaults are a legal request");
        assert_eq!(DEFAULT_SAMPLES, 4);
    }
}
