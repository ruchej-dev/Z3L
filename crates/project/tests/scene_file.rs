//! Acceptance tests for the scene file: its container, its golden file and atomic saving.
//!
//! One golden file carries the current schema: it is written by this build and must keep loading
//! after a change to the code. A file with any other schema number is a readable error, never a
//! migration — before the first release the format has no past (ADR 0096). Regenerate the golden
//! with `cargo test -p project --test make_golden -- --ignored`.

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use model::{
    Boolean, BooleanOp, BooleanTool, Constructive, Container as TreeContainer, CutoutDepth, EdgeBevel, EdgeId, EdgeRef,
    Geometry, Id, ItemId, LightKind, Mesh, MeshAsset, NodeQuery, Object, Path as ModelPath, Placement, Project,
    StructuralKind, ToolBody,
};
use project::{
    Container, DEFAULT_OVERLAY_LAP, FORMAT, FORMAT_VERSION, MAX_SCENE_BYTES, ReadStage, SceneFile, SceneFileError,
    SceneSettings,
};
use units::{Degrees, Length};

const GOLDEN: &[u8] = include_bytes!("golden/scene.z3l");

/// A unique directory under the system temporary directory, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos()).unwrap_or(0);
        let name = format!("scene-{tag}-{}-{nanos}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).expect("create the temporary directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An id that the golden scene uses.
fn id(value: u64) -> Id {
    Id::new(value).expect("a non-zero id")
}

/// The golden's container, parsed.
fn golden() -> Container {
    Container::parse(GOLDEN).expect("the golden is a scene container")
}

/// The golden's envelope, as the text a test can rewrite.
fn golden_envelope() -> String {
    String::from_utf8(golden().scene().to_vec()).expect("the envelope is UTF-8")
}

/// A container rebuilt around an edited envelope, carrying the golden's assets unchanged.
///
/// A test that changes one field of the envelope must not have to rebuild a mesh, so this is the one
/// helper the whole file shares.
fn rebuild(edit: impl FnOnce(String) -> String) -> Vec<u8> {
    let parsed = golden();
    let text = edit(golden_envelope());
    let mut rebuilt = Container::new(text.into_bytes());
    for (digest, blob) in parsed.assets() {
        rebuilt = rebuilt.with_asset(digest, blob.clone()).expect("a digest");
    }
    rebuilt.to_bytes().expect("a container")
}

/// A scene whose document is the body given, so a test names nothing but the body.
fn envelope_with(body: String) -> Vec<u8> {
    let text = format!("{{\"format\": \"{FORMAT}\", \"format_version\": {FORMAT_VERSION}, \"document\": {body}}}\n");
    Container::new(text.into_bytes()).to_bytes().expect("a container")
}

#[test]
fn the_golden_file_loads_at_the_current_schema_and_round_trips() {
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");
    assert_eq!(
        scene.document().schema_version(),
        Project::CURRENT_SCHEMA_VERSION,
        "the golden is written by this build"
    );

    let written = scene.to_bytes().expect("serialize");
    let again = SceneFile::parse(&written).expect("the rewritten scene loads");
    assert_eq!(again.document(), scene.document(), "the document survives a round trip");
    assert_eq!(again.extra(), scene.extra(), "the unknown section survives a round trip");
    assert_eq!(written, GOLDEN, "the golden is exactly what this build writes");
}

#[test]
fn a_scene_without_the_settings_answers_the_builds_factory_numbers() {
    // U124, ADR 0240: the factory's numbers are the scene's, not the workspace's, and a file written
    // before the section existed answers the default instead of making the caller guess.
    let bare = SceneFile::parse(GOLDEN).expect("the golden loads");
    assert_eq!(bare.settings().overlay_lap, DEFAULT_OVERLAY_LAP, "an absent section is the default");

    // A scene that carries its own number answers that one, both to a command and to its own save.
    let scene = SceneFile::new(bare.document().clone())
        .with_settings(SceneSettings {
            overlay_lap: Length::from_millimetres(20).expect("a lap"),
            ..SceneSettings::default()
        })
        .with_extra(bare.extra().clone());
    let bytes = scene.to_bytes().expect("a scene serializes");
    let again = SceneFile::parse(&bytes).expect("the scene reads back");
    assert_eq!(again.settings().overlay_lap, Length::from_millimetres(20).expect("a lap"), "the number rides back");
    assert_eq!(again.to_bytes().expect("a scene serializes"), bytes, "a save gives the same bytes");
}

#[test]
fn the_scene_carries_its_factory_panel_material_defaults() {
    // U225, ADR 0391: the board, edge band and render finish a new panel takes belong to the scene
    // and ride in its additively written settings section; an empty set writes no key, so the golden
    // scene keeps its bytes.
    let bare = SceneFile::parse(GOLDEN).expect("the golden loads");
    assert!(bare.settings().panel.is_empty(), "the golden selects no factory material");
    let defaults = model::PanelMaterialDefaults {
        board: Some(ItemId::new(1, 9).expect("board id")),
        edge: Some(ItemId::new(1, 101).expect("edge id")),
        finish: Some(model::MaterialRef::new(4).expect("finish id")),
    };
    let scene = SceneFile::new(bare.document().clone())
        .with_settings(SceneSettings { panel: defaults, ..bare.settings() })
        .with_extra(bare.extra().clone());
    let bytes = scene.to_bytes().expect("a scene serializes");
    let again = SceneFile::parse(&bytes).expect("the scene reads back");
    assert_eq!(again.settings().panel, defaults, "every factory default rides back");
    assert_eq!(again.to_bytes().expect("a scene serializes"), bytes);
}

#[test]
fn a_scene_carries_its_own_material_records_and_an_absent_section_stays_absent() {
    // U194: a scene may carry records that stand in front of the workshop library for that scene
    // alone. The section is additive, so a scene without one writes no section and the golden stays
    // the golden.
    let bare = SceneFile::parse(GOLDEN).expect("the golden loads");
    assert!(bare.materials().is_none(), "the golden names no scene-local material");
    assert_eq!(bare.to_bytes().expect("serializes"), GOLDEN, "no section is invented on save");

    let records = serde_json::json!([{ "id": 1, "name": "Scene oak", "base": { "colour": [0.5, 0.4, 0.3] } }]);
    let scene = SceneFile::new(bare.document().clone())
        .with_settings(bare.settings())
        .with_materials(records.clone())
        .with_extra(bare.extra().clone());
    let bytes = scene.to_bytes().expect("a scene serializes");
    let again = SceneFile::parse(&bytes).expect("the scene reads back");
    assert_eq!(again.materials(), Some(&records), "the records ride back");
    assert_eq!(again.to_bytes().expect("a scene serializes"), bytes, "a save gives the same bytes");
    assert!(!again.extra().contains_key("materials"), "the named section is not also an unknown one");
}

#[test]
fn a_settings_section_this_build_cannot_read_is_a_sentence() {
    // The section is denied unknown fields, so a misspelling is not silently ignored: a scene whose
    // lap nobody can read would build parts with one number and say they carry another.
    let text =
        rebuild(|text| text.replace("\"document\":", "\"settings\": { \"overlay_lapp\": 20000 },\n  \"document\":"));
    let refused = SceneFile::parse(&text).expect_err("a misspelt key is refused");
    assert!(matches!(refused, SceneFileError::Json(_)), "the envelope names the bad section: {refused}");
}

#[test]
fn the_golden_file_carries_every_node_kind() {
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");
    let document = scene.document();

    let panel = document.panel(id(2)).expect("the shelf loads");
    assert_eq!(panel.machining().len(), 2, "the shelf carries a cutout and a fastener row");
    let cutout = panel.machining().first().and_then(|record| record.cutout()).expect("the shelf's cutout");
    assert_eq!(
        cutout.depth(),
        CutoutDepth::Blind { depth: Length::from_millimetres(8).expect("a depth") },
        "the golden keeps a blind cutout, which the split rule never touches"
    );
    // A fastener row is the one record that places hardware and cuts nothing: it rides in the same
    // list, so a reader that knows only cuts still names the kind before it skips it.
    let row = panel.machining().get(1).and_then(|record| record.fastening()).expect("the shelf's fastener row");
    assert_eq!(row.fastener(), ItemId::new(21, 3).expect("the golden's fastener"));
    assert_eq!(panel.edge_banding().len(), 1, "the shelf carries one banding strip");
    assert_eq!(panel.bevels().len(), 1, "the shelf carries one end bevel");
    assert_eq!(
        panel.bevel_at(EdgeRef::Rect { edge: EdgeId::new(4).expect("edge") }).map(EdgeBevel::angle),
        Some(Degrees::from_millidegrees(45_000)),
        "the bevel angle survives the file"
    );
    assert_eq!(panel.nominal_size().length(), Length::from_millimetres(700).expect("length"));

    let top = document.object(id(3)).expect("the extrusion loads");
    let constructive = top.geometry().as_constructive().expect("a constructive payload");
    assert_eq!(constructive.contour().expect("the ring").segments().len(), 4);
    assert_eq!(constructive.height(), Some(Length::from_millimetres(18).expect("height")));
    assert!(constructive.holes().is_empty(), "a plain extrusion writes no hole and reads none back");

    let frame = document.object(id(14)).expect("the frame loads");
    let outline = frame.geometry().as_constructive().expect("a constructive payload");
    assert_eq!(outline.holes().len(), 1, "the outline of a frame keeps its opening");
    assert_eq!(
        outline.holes().first().expect("one hole").to_contour().expect("a ring").segments().len(),
        4,
        "the hole is a ring of its own, written and read as one"
    );
    assert!((outline.profile_region().expect("a region").area() - 70_400.0).abs() < 1.0e-6, "the frame's material");

    let sketch = document.object(id(4)).expect("the drawn path loads");
    let path = sketch.geometry().as_path().expect("a path payload");
    assert_eq!(path.entries().len(), 1, "the chain keeps its segment");
    assert!(!path.is_closed(), "the drawn chain is open");

    let union = document.object(id(10)).expect("the contour set loads");
    let contours = union.geometry().as_contours().expect("a contour-set payload");
    assert_eq!(contours.len(), 2, "the drawing keeps both rings");
    assert!(union.is_tool(), "the flag of an object travels in the file");

    let ball = document.object(id(5)).expect("the primitive loads");
    assert!(ball.geometry().as_primitive().is_some(), "a primitive stores its parameters");

    let profile = document.object(id(18)).expect("the profile member loads");
    let member = profile.geometry().as_profile().expect("a profile payload");
    assert!(!member.guide().is_straight(), "the bent guide survives the file");
    assert!(member.placement().mirror_x);
    assert_eq!(member.ends().start.trim, Length::from_millimetres(10).expect("a trim"));
    assert!(matches!(member.ends().end.cut, model::EndCut::Height { .. }), "the end cut survives");
    assert_eq!(member.orientation(), Degrees::from_millidegrees(15_000), "the tangent angle survives the file");

    let flame = document.object(id(19)).expect("the swept body loads");
    let swept = flame.geometry().as_constructive().expect("a constructive payload");
    let sweep = swept.sweep_feature().expect("a sweep base feature");
    assert_eq!(sweep.stations().len(), 2, "both guide stations survive the file");
    assert!(sweep.stations()[1].via.is_some(), "the arc via point survives the file");
    assert_eq!(sweep.stations()[1].scale, 600, "the station scale survives the file");
    assert_eq!(sweep.orientation(), Degrees::from_millidegrees(10_000), "the tangent angle survives the file");
    assert_eq!(sweep.ends().end, model::SweepEnd::Collapse, "the collapsed end survives the file");

    let lofted = document.object(id(20)).expect("the lofted body loads");
    let loft_body = lofted.geometry().as_constructive().expect("a constructive payload");
    let loft = loft_body.loft_feature().expect("a loft base feature");
    assert_eq!(loft.sections().len(), 2, "both sections survive the file");
    assert_eq!(loft.sections()[1].placement().translation().z, 100.0, "the section frame survives the file");
    assert_eq!(loft.sections()[1].path().segments().len(), 4, "the section contour keeps its segments");
    assert_eq!(loft.ends().end, model::SweepEnd::Collapse, "the collapsed loft end survives the file");

    // A baked mesh is one asset, and the golden carries two nodes that draw the same one (K7).
    let beam = document.object(id(16)).expect("the beam loads");
    let mirror = document.object(id(17)).expect("the mirrored beam loads");
    assert_eq!(
        beam.geometry().as_mesh().expect("a mesh payload"),
        mirror.geometry().as_mesh().expect("the same mesh payload"),
        "two nodes may carry one mesh"
    );

    let camera = document.camera(id(6)).expect("the camera loads");
    assert_eq!(document.active_camera(), Some(camera.id()), "the file names its active camera");
    let light = document.light(id(7)).expect("the light loads");
    assert_eq!(light.kind(), LightKind::Sun);

    let drawer = document.container(id(8)).expect("the component loads");
    assert!(drawer.is_component(), "a container with a class is a component");
    assert!(document.panel(id(9)).is_some(), "the component holds its panel");

    // A first-class array object survives the file with its record and children (N49).
    let array = document.node(id(25)).and_then(model::Node::as_array).expect("the array loads");
    assert_eq!(array.record().counts(), [2, 1, 1]);
    assert_eq!(array.record().source(), id(2));
    assert_eq!(array.record().mode(), model::ArrayMode::Linked);
    assert_eq!(array.children().len(), 2, "the source and its one member");
    assert_eq!(array.children()[0].id(), id(2), "the source comes first");
    assert!(document.panel(id(2)).is_some(), "the source panel loads under the array");
}

#[test]
fn two_nodes_with_one_mesh_store_it_once() {
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");
    let container = golden();
    assert_eq!(container.assets().len(), 1, "the golden's two beam nodes share one mesh asset");

    // The document holds a real mesh on both nodes: the reference is the file's form, never the
    // model's (K7).
    let beam = scene.document().object(id(16)).expect("the beam");
    let mirror = scene.document().object(id(17)).expect("the mirrored beam");
    let mesh = beam.geometry().as_mesh().expect("a mesh");
    assert_eq!(mesh.faces().len(), 6);
    assert_eq!(Some(mesh), mirror.geometry().as_mesh(), "both nodes carry the one mesh");
}

#[test]
fn a_step_that_froze_a_mesh_writes_that_mesh_and_reopens_with_it() {
    // A boolean's tool may be a baked mesh (W2), so the asset a step froze is the scene's to write
    // exactly as a mesh object's own payload is: a scene that dropped it would reopen as a body no
    // kernel can build (ADR 0197, ADR 0263, ADR 0266).
    let dir = TempDir::new("frozen-mesh");
    let target = dir.path().join("scene.z3l");
    let mm = Length::from_micrometres;
    let cutter = Mesh::new(
        vec![
            [mm(0), mm(0), mm(0)],
            [mm(10_000), mm(0), mm(0)],
            [mm(10_000), mm(10_000), mm(0)],
            [mm(0), mm(10_000), mm(0)],
        ],
        vec![vec![0, 1, 2, 3]],
    )
    .expect("a quad");
    let path = ModelPath::rectangle([Length::ZERO, Length::ZERO], [mm(100_000), mm(100_000)]).expect("a slab");
    let mut slab = Constructive::extrude(path, mm(18_000)).expect("a slab");
    let tool =
        BooleanTool::new("Hinge", ToolBody::Mesh(MeshAsset::new(cutter.clone())), Placement::IDENTITY).expect("a tool");
    slab.push_boolean(Boolean::new(BooleanOp::Difference, tool)).expect("a step");
    let root = TreeContainer::new(
        id(1),
        "Root",
        Placement::IDENTITY,
        vec![Object::new(id(2), "Slab", Placement::IDENTITY, Geometry::Constructive(slab)).into()],
    );
    let project = Project::new(root).expect("a valid project");

    SceneFile::new(project).write(&target).expect("write");
    let saved = Container::parse(&fs::read(&target).expect("read the saved file")).expect("a container");
    assert_eq!(saved.assets().len(), 1, "the mesh the step froze is written, and only once");

    let loaded = SceneFile::read(&target).expect("read");
    let body = loaded.document().object(id(2)).expect("the slab").geometry().as_constructive().expect("a body");
    let step = body.booleans().next().expect("one step");
    let ToolBody::Mesh(asset) = step.tool().body() else {
        panic!("the step froze a mesh: {:?}", step.tool().body());
    };
    assert_eq!(asset.as_mesh(), &cutter, "the tool comes back as the shape it was");

    // A container that dropped the step's asset is a readable refusal, never a body drawn empty.
    let text = String::from_utf8(saved.scene().to_vec()).expect("UTF-8");
    let without_assets = Container::new(text.into_bytes()).to_bytes().expect("a container");
    let refused = SceneFile::parse(&without_assets).expect_err("a missing mesh is refused");
    assert!(matches!(refused, SceneFileError::MissingAsset { .. }), "error was {refused}");
}

#[test]
fn a_mesh_the_container_does_not_carry_is_a_readable_refusal() {
    let parsed = golden();
    let text = String::from_utf8(parsed.scene().to_vec()).expect("UTF-8");
    let without_assets = Container::new(text.into_bytes()).to_bytes().expect("a container");
    let refused = SceneFile::parse(&without_assets).expect_err("a missing mesh is refused");
    assert!(matches!(refused, SceneFileError::MissingAsset { .. }), "error was {refused}");
    assert!(refused.to_string().contains("does not carry it"), "the sentence names the gap: {refused}");
}

#[test]
fn a_mesh_whose_bytes_moved_is_a_readable_refusal() {
    // The asset's name is the digest of its own bytes, so bytes that moved under a kept name are a
    // corrupt container and never a body drawn from something else (ADR 0263).
    let parsed = golden();
    let (digest, _) = parsed.assets().iter().next().expect("the golden carries one mesh");
    let mut rebuilt = Container::new(parsed.scene().to_vec());
    rebuilt = rebuilt.with_asset(digest, b"other bytes".to_vec()).expect("a digest");
    let bytes = rebuilt.to_bytes().expect("a container");
    let refused = SceneFile::parse(&bytes).expect_err("an altered mesh is refused");
    assert!(refused.to_string().contains("does not hash its own bytes"), "the sentence names the gap: {refused}");
}

#[test]
fn a_mesh_written_inline_is_not_a_layout_this_build_reads() {
    let parsed = golden();
    let (digest, _) = parsed.assets().iter().next().expect("the golden carries one mesh");
    let text = String::from_utf8(parsed.scene().to_vec()).expect("UTF-8");
    let inline = text.replace(&format!("\"asset\": \"{digest}\""), "\"positions\": [], \"faces\": []");
    assert_ne!(inline, text, "the fixture must carry the reference");
    let bytes = Container::new(inline.into_bytes()).to_bytes().expect("a container");
    let refused = SceneFile::parse(&bytes).expect_err("an inline mesh is refused");
    assert!(matches!(refused, SceneFileError::MeshWithoutAsset), "error was {refused}");
}

#[test]
fn a_truncated_or_foreign_container_is_a_readable_refusal() {
    let cut = GOLDEN.get(..GOLDEN.len().saturating_sub(1)).expect("the golden is longer than a byte");
    assert!(SceneFile::parse(cut).is_err(), "a scene cut short is refused");

    // The scene files of the builds before the container were JSON text, and they stop opening.
    let text = golden_envelope();
    let refused = SceneFile::parse(text.as_bytes()).expect_err("the old layout is refused");
    assert!(refused.to_string().contains("not a scene file"), "the sentence says what it is: {refused}");
}

#[test]
fn the_golden_file_preserves_an_unknown_top_level_section() {
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");
    assert!(scene.extra().contains_key("generator"), "an unknown top-level section is preserved");

    let written = scene.to_bytes().expect("serialize");
    let text = String::from_utf8(Container::parse(&written).expect("a container").scene().to_vec()).expect("UTF-8");
    assert!(text.contains("\"generator\""), "the unknown section is written back");
    let again = SceneFile::parse(&written).expect("the rewritten scene loads");
    assert_eq!(again.extra(), scene.extra());
}

#[test]
fn a_scene_saved_from_a_document_keeps_the_sections_it_was_loaded_with() {
    let loaded = SceneFile::parse(GOLDEN).expect("the golden loads");
    let saved = SceneFile::new(loaded.document().clone()).with_extra(loaded.extra().clone());

    assert_eq!(saved.extra(), loaded.extra());
    let written = saved.to_bytes().expect("serialize");
    let text = String::from_utf8(Container::parse(&written).expect("a container").scene().to_vec()).expect("UTF-8");
    assert!(text.contains("\"generator\""));
}

#[test]
fn an_unknown_field_inside_the_document_is_a_readable_error() {
    let bytes = rebuild(|text| text.replacen("\"revision\":", "\"future_field\": 1,\n    \"revision\":", 1));
    assert_ne!(bytes, GOLDEN, "the fixture must carry the revision line");
    let error = SceneFile::parse(&bytes).expect_err("an unknown document field must be rejected");
    assert!(error.to_string().contains("unknown field"), "error was {error}");
}

#[test]
fn a_newer_format_version_is_a_readable_error() {
    let bytes =
        rebuild(|text| text.replacen(&format!("\"format_version\": {FORMAT_VERSION}"), "\"format_version\": 3", 1));
    assert_ne!(bytes, GOLDEN);
    let error = SceneFile::parse(&bytes).expect_err("a newer envelope must be rejected");
    assert!(matches!(error, SceneFileError::UnsupportedFormatVersion { found: 3, .. }), "error was {error}");
}

#[test]
fn a_document_from_another_build_names_its_schema_before_its_fields() {
    // A file from an older layout fails inside the first field that moved, unless the schema is
    // read first: "invalid type: integer, expected a struct" says nothing a person can act on, and
    // the version is the one fact that does (ADR 0096).
    let current = Project::CURRENT_SCHEMA_VERSION;
    let bytes = rebuild(move |text| {
        text.replacen(&format!("\"schema_version\": {current}"), &format!("\"schema_version\": {}", current - 1), 1)
            .replacen("\"tool\": {", "\"tool\": 7, \"old\": {", 1)
    });
    let error = SceneFile::parse(&bytes).expect_err("another schema is refused");
    assert!(matches!(error, SceneFileError::UnsupportedSchemaVersion { .. }), "error was {error}");
    assert!(error.to_string().contains(&(current - 1).to_string()), "the error names the version found");
}

#[test]
fn an_empty_document_body_answers_with_its_schema_and_never_with_a_field() {
    // A body from another layout may name a field this build never had, so the number is the only
    // answer a person can act on; it is read before the tree is parsed at all (ADR 0096).
    let older = envelope_with(format!("{{\"schema_version\": {}}}", Project::CURRENT_SCHEMA_VERSION - 1));
    let error = SceneFile::parse(&older).expect_err("another schema is refused");
    assert!(matches!(error, SceneFileError::UnsupportedSchemaVersion { .. }), "error was {error}");
    assert!(error.to_string().contains(&(Project::CURRENT_SCHEMA_VERSION - 1).to_string()));
    assert!(!error.to_string().contains("missing field"), "the tree is not read: {error}");

    // The same empty body at the current number is a different answer: the layout is genuinely
    // broken, and the field that is missing is the one a person has to add.
    let current = envelope_with(format!("{{\"schema_version\": {}}}", Project::CURRENT_SCHEMA_VERSION));
    let error = SceneFile::parse(&current).expect_err("the body is empty");
    assert!(matches!(error, SceneFileError::Json(_)), "error was {error}");
    assert!(error.to_string().contains("missing field"), "error was {error}");
}

#[test]
fn any_other_document_schema_is_the_same_readable_error() {
    let current = Project::CURRENT_SCHEMA_VERSION;
    for other in [current + 1, current - 1] {
        let bytes = rebuild(move |text| {
            text.replacen(&format!("\"schema_version\": {current}"), &format!("\"schema_version\": {other}"), 1)
        });
        assert_ne!(bytes, GOLDEN, "the fixture must carry the schema line");
        let error = SceneFile::parse(&bytes).expect_err("another schema is refused");
        assert!(error.to_string().contains("unsupported schema version"), "error was {error}");
        assert!(error.to_string().contains(&other.to_string()), "the error names the number found");
    }
}

#[test]
fn a_missing_or_foreign_format_is_a_readable_error() {
    let bytes = rebuild(|text| text.replacen(&format!("\"format\": \"{FORMAT}\","), "", 1));
    assert_ne!(bytes, GOLDEN);
    assert!(matches!(SceneFile::parse(&bytes), Err(SceneFileError::MissingFormat)));

    let bytes = rebuild(|text| text.replacen(&format!("\"format\": \"{FORMAT}\""), "\"format\": \"another.app\"", 1));
    assert_ne!(bytes, GOLDEN);
    assert!(matches!(
        SceneFile::parse(&bytes),
        Err(SceneFileError::WrongFormat { found, expected }) if found == "another.app" && expected == FORMAT
    ));
}

#[test]
fn the_old_pivot_field_and_the_old_container_tags_are_unknown() {
    let bytes = rebuild(|text| text.replacen("\"pivot_local\"", "\"pivot\"", 1));
    assert_ne!(bytes, GOLDEN, "the fixture must carry a pivot");
    assert!(SceneFile::parse(&bytes).is_err(), "the old field name is not accepted");

    let bytes = rebuild(|text| text.replacen("\"container\": {", "\"assembly\": {", 1));
    assert_ne!(bytes, GOLDEN, "the fixture must carry a container");
    assert!(SceneFile::parse(&bytes).is_err(), "the old container tag is not accepted");
}

#[test]
fn saving_and_reading_a_file_round_trips_the_document() {
    let dir = TempDir::new("round-trip");
    let target = dir.path().join("scene.z3l");
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");

    scene.write(&target).expect("write");
    let loaded = SceneFile::read(&target).expect("read");

    assert_eq!(loaded.document(), scene.document());
    assert_eq!(loaded.extra(), scene.extra());
    assert!(!dir.path().join("scene.z3l.tmp").exists(), "the temporary file is renamed away");
}

#[test]
fn a_failed_write_leaves_the_previous_file_intact() {
    let dir = TempDir::new("atomic");
    let target = dir.path().join("scene.z3l");
    let original = SceneFile::parse(GOLDEN).expect("the golden loads");
    original.write(&target).expect("first write");
    let before = fs::read(&target).expect("read the saved file");

    // A directory on the temporary path makes the write fail after the target already exists.
    fs::create_dir(dir.path().join("scene.z3l.tmp")).expect("create the blocking directory");
    let mut replacement = original.document().clone();
    replacement.set_active_camera(None).expect("clear the camera");
    let error = SceneFile::new(replacement).write(&target).expect_err("the write must fail");

    assert!(matches!(error, SceneFileError::Write { .. }), "error was {error}");
    assert_eq!(fs::read(&target).expect("read the old file"), before);
}

#[test]
fn a_saved_file_holds_only_the_envelope_the_document_and_the_meshes() {
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");
    let bytes = scene.to_bytes().expect("serialize");
    let container = Container::parse(&bytes).expect("a container");
    let text = String::from_utf8(container.scene().to_vec()).expect("UTF-8");
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid JSON");
    let object = value.as_object().expect("the envelope is an object");
    let document =
        object.get("document").and_then(serde_json::Value::as_object).expect("the envelope carries the document");

    for forbidden in ["order", "orders", "catalogue", "undo", "redo", "selection", "viewport", "diagnostics"] {
        assert!(!document.contains_key(forbidden), "a scene file must not carry a `{forbidden}` section");
    }
    for key in object.keys() {
        assert!(
            matches!(key.as_str(), "format" | "format_version" | "document" | "settings" | "generator"),
            "unexpected top-level section `{key}`"
        );
    }
    // A mesh lives in the container as an asset and never as a payload inside the document.
    assert!(!text.contains("\"positions\""), "a baked mesh is not written inline");
    assert_eq!(container.assets().len(), 1, "one mesh, one asset");
}

#[test]
fn a_file_above_the_size_limit_is_rejected_before_it_is_read() {
    let dir = TempDir::new("too-large");
    let target = dir.path().join("scene.z3l");
    let file = fs::File::create(&target).expect("create");
    file.set_len(MAX_SCENE_BYTES + 1).expect("extend sparsely");

    let error = SceneFile::read(&target).expect_err("an oversized file must be rejected");
    assert!(matches!(error, SceneFileError::TooLarge { path: Some(_), .. }), "error was {error}");
}

#[test]
fn an_empty_scene_has_no_camera_or_light() {
    let mut document =
        Project::new(TreeContainer::new(id(1), "Root", Placement::IDENTITY, Vec::new())).expect("an empty scene");
    document.set_active_camera(None).expect("no camera");
    let scene = SceneFile::new(document);
    let bytes = scene.to_bytes().expect("serialize");
    let again = SceneFile::parse(&bytes).expect("reload");

    assert_eq!(again.document().active_camera(), None);
    assert!(again.document().query(&NodeQuery::any().with_kind(StructuralKind::Camera)).is_empty());
    assert!(again.document().query(&NodeQuery::any().with_kind(StructuralKind::Light)).is_empty());
    assert!(again.document().query(&NodeQuery::any().with_kind(StructuralKind::Object)).is_empty());
    assert!(again.document().root().children().is_empty(), "the empty scene holds no nodes");
}

#[test]
fn a_staged_read_reports_its_bytes_and_its_decoding_step() {
    // X156: a scene large enough to be read in chunks reports the bytes as they arrive and says when
    // decoding starts, so the opening surface can paint a determinate bar and then a spinner.
    let dir = TempDir::new("staged-read");
    let target = dir.path().join("scene.z3l");
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");
    scene.write(&target).expect("write");

    let mut stages = Vec::new();
    let loaded = SceneFile::read_reporting(&target, &mut |stage| stages.push(stage), &|| false)
        .expect("the golden reads through the staged door");
    assert_eq!(loaded.document(), scene.document());
    let total = fs::metadata(&target).expect("the written file").len();
    assert_eq!(
        stages.first(),
        Some(&ReadStage::Reading { bytes: 0, total: Some(total) }),
        "the read opens by naming the file's size"
    );
    let last_reading = stages.iter().rev().find_map(|stage| match stage {
        ReadStage::Reading { bytes, total } => Some((*bytes, *total)),
        ReadStage::Decoding => None,
    });
    assert_eq!(last_reading, Some((total, Some(total))), "the last reading row reaches the whole file");
    assert_eq!(stages.last(), Some(&ReadStage::Decoding), "decoding is named after the bytes are in memory");
}

#[test]
fn a_cancelled_read_stops_and_reports_cancelled() {
    // X156: cancelling an open must not wait for a file to be read; the reader stops at its next
    // chunk and answers a cancelled read that the shell ignores.
    let dir = TempDir::new("staged-cancel");
    let target = dir.path().join("scene.z3l");
    let scene = SceneFile::parse(GOLDEN).expect("the golden loads");
    scene.write(&target).expect("write");

    let error = SceneFile::read_reporting(&target, &mut |_| {}, &|| true).expect_err("a cancelled read stops");
    assert!(matches!(error, SceneFileError::Cancelled), "error was {error}");
}

#[test]
fn a_bent_panel_round_trips_through_the_scene_file() {
    let mm = Length::from_micrometres;
    let directory = TempDir::new("bent");
    let target = directory.path().join("bent.z3l");
    let form = model::BentForm::Wall {
        leg_a: mm(200_000),
        leg_b: mm(200_000),
        angle: Degrees::from_millidegrees(90_000),
        radius: mm(150_000),
        width: mm(500_000),
        symmetric: true,
        axis: model::BendAxis::Y,
        concave: false,
    };
    let mut panel =
        model::Panel::new(id(2), "Bent", form.nominal_size().expect("size"), None, mm(18_000), Placement::IDENTITY)
            .expect("bent panel");
    panel.apply_bend(form).expect("bend applied");
    panel.set_property(model::SYSTEM_CLASS, model::PropertyValue::class(model::ClassCode::BENT_PANEL)).expect("class");
    let root = TreeContainer::new(id(1), "Root", Placement::IDENTITY, vec![panel.into()]);
    let project = Project::new(root).expect("a valid project");
    SceneFile::new(project).write(&target).expect("write the scene");
    let loaded = SceneFile::read(&target).expect("read the scene");
    let bent = loaded.document().panel(id(2)).expect("the bent panel survives the file");
    assert_eq!(bent.bend(), Some(form), "the form survives the file");
    assert_eq!(bent.nominal_size(), form.nominal_size().expect("developed size"), "the developed size survives");
    assert_eq!(
        loaded.document().class(id(2)).and_then(model::ClassCode::slug),
        Some("bent-panel"),
        "the bent-panel class survives"
    );
}

#[test]
fn a_bent_panel_with_a_mismatched_size_is_refused_by_name() {
    let bytes = rebuild(|text| {
        let value: serde_json::Value = serde_json::from_str(&text).expect("the golden is JSON");
        let mut value = value;
        // Rewrite the panel's stored `bend` onto a panel whose nominal size is not the form's.
        let root = value.get_mut("document").and_then(|doc| doc.get_mut("root")).expect("root");
        let panel = root
            .get_mut("children")
            .and_then(|children| children.as_array_mut())
            .and_then(|children| {
                children.iter_mut().filter_map(|child| child.get_mut("panel")).find(|panel| panel.get("bend").is_some())
            })
            .expect("a panel in the fixture");
        panel["nominal_size"]["length"] = serde_json::json!(100_000);
        serde_json::to_string(&value).expect("rewrite")
    });
    let error = SceneFile::parse(&bytes).expect_err("a mismatched bend is refused");
    assert!(error.to_string().contains("bend"), "the refusal names the bend: {error}");
}
