//! Regenerates the two scenes the recipes start from, in this build's file format.
//!
//! A scene is a binary container whose layout moves with the schema, so the fixtures the MCP
//! scenarios serve are written by this build and never edited by hand (ADR 0096: before `1.0` a bump
//! deletes the old loader, so a fixture of an older schema is a file nobody can read).
//!
//! ```sh
//! cargo test -p app --test make_scenes -- --ignored
//! ```
//!
//! `empty-scene.z3l` is the bare document; `wardrobe-start.z3l` is the same document with the product
//! frame id 2 already made, because a recipe cannot create its own product (J17).

#![allow(clippy::expect_used)]

use std::path::{Path, PathBuf};

use geom::{DMat3, DQuat, DVec3};
use materials::{Base, Library, Material, MaterialId};
use model::{
    ClassCode, Constructive, Container, Contour, Envelope, Geometry, Id, LightSize, LightSpec, MaterialRef, NodeQuery,
    PanelNominalSize, Placement, Primitive, Project, StructuralKind,
};
use project::SceneFile;
use units::Length;

/// A node id: the document's own space, and one is the root.
fn id(value: u64) -> Id {
    Id::new(value).expect("a non-zero node id")
}

/// One whole millimetre.
fn mm(value: i64) -> Length {
    Length::from_micrometres(value.saturating_mul(1_000))
}

/// A scene file of this build, written where the recipes read it.
fn path(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("recipes").join(file)
}

/// The empty document every recipe starts from.
fn empty() -> Project {
    Project::new(Container::new(id(1), "Scene", Placement::IDENTITY, Vec::new())).expect("a document")
}

#[test]
#[ignore = "writes the checked-in scenes; run it deliberately and review the diff"]
fn regenerate_the_recipe_scenes() {
    SceneFile::new(empty()).write(&path("empty-scene.z3l")).expect("the empty scene is written");

    // The wardrobe's frame: 800 wide, 460 deep, 2200 high, at the document's own origin (J13).
    let mut project = empty();
    let root = project.root().id();
    let envelope = Envelope::new(mm(800), mm(460), mm(2_200)).expect("a valid box");
    let frame = project
        .add_product(root, "Распашной шкаф", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
        .expect("the product frame");
    assert_eq!(frame, id(2), "the recipe names the frame as node 2");
    SceneFile::new(project).write(&path("wardrobe-start.z3l")).expect("the wardrobe's start is written");
}

#[test]
fn the_recipe_scenes_read_back_in_this_build_s_format() {
    for file in ["empty-scene.z3l", "wardrobe-start.z3l"] {
        let scene = SceneFile::read(&path(file)).unwrap_or_else(|error| panic!("{file}: {error}"));
        assert_eq!(
            scene.document().schema_version(),
            Project::CURRENT_SCHEMA_VERSION,
            "{file} is written in the format this build reads"
        );
    }
    let scene = SceneFile::read(&path("wardrobe-start.z3l")).expect("the wardrobe's start reads");
    let project = scene.document();
    assert!(project.is_container(id(2)), "the frame is a container the recipe can create parts in");
    assert!(project.product_of(id(2)).is_some(), "and it is a product");
}

/// A placement at `eye` whose local `-Z` points at `target`, which is how a camera and a rectangular
/// light are aimed: both emit or look along their own `-Z` (ADR 0247).
fn aimed(eye: DVec3, target: DVec3) -> Placement {
    let forward = (target - eye).try_normalize().unwrap_or(DVec3::Y);
    let right = forward.cross(DVec3::Z).try_normalize().unwrap_or(DVec3::X);
    let up = right.cross(forward).try_normalize().unwrap_or(DVec3::Z);
    let rotation = DQuat::from_mat3(&DMat3::from_cols(right, up, -forward)).normalize();
    Placement::new(eye, rotation).expect("a finite placement")
}

/// The render material a node wears: a record of the workshop's library, not a catalogue item.
fn appearance(id: u32) -> model::Appearance {
    model::Appearance::base_only(MaterialRef::new(id).expect("a non-zero material"))
}

/// A block: a square contour from the node's origin, extruded to the same side.
fn block(side: Length) -> Constructive {
    let contour = Contour::from_polygon(vec![
        [Length::ZERO, Length::ZERO],
        [side, Length::ZERO],
        [side, side],
        [Length::ZERO, side],
    ])
    .expect("a square contour");
    Constructive::extrude(contour.into(), side).expect("a square block")
}

/// The studio still life: a 1400 x 800 x 40 oak board carrying blocks, a brass ball, a glass ball and
/// a walnut vase, seen by an authored camera under a key softbox, a fill and a rim.
///
/// The scene is written with the workshop's render library beside it (`studio/library.json`), so the
/// records it names are read from `materials` and not from the catalogue: a board is oak because its
/// node names the oak record, exactly as the editor's own material slot does (Y7).
fn studio_still_life() -> Project {
    let mut project =
        Project::new(Container::new(id(1), "Studio still life", Placement::IDENTITY, Vec::new())).expect("a document");
    let root = project.root().id();

    // A neutral studio floor under the still life, so the board casts a shadow and the softboxes have
    // something to reflect in: 3200 x 2400 x 20, its top at z = 0.
    let floor_size = PanelNominalSize::new(mm(2_400), mm(1_800)).expect("a floor size");
    let floor = project
        .add_panel(
            root,
            "Studio floor",
            floor_size,
            None,
            mm(20),
            Placement::new(DVec3::new(-500.0, -500.0, -20.0), DQuat::IDENTITY).expect("a floor placement"),
        )
        .expect("the floor");
    project.set_node_material(floor, Some(appearance(8))).expect("the studio record");

    // The board: 1400 x 800 x 40, its base corner at the document origin and its top at z = 40.
    let board_size = PanelNominalSize::new(mm(1_400), mm(800)).expect("a board size");
    let board = project.add_panel(root, "Oak board", board_size, None, mm(40), Placement::IDENTITY).expect("the board");
    project.set_node_material(board, Some(appearance(1))).expect("the oak record");

    // Three blocks of different sizes and colours, standing on the board.
    let blocks = [
        ("Red block", 300, DVec3::new(220.0, 120.0, 40.0), 2),
        ("Blue block", 220, DVec3::new(600.0, 90.0, 40.0), 3),
        ("White block", 180, DVec3::new(980.0, 160.0, 40.0), 4),
    ];
    for (name, side, at, material) in blocks {
        let placement = Placement::new(at, DQuat::IDENTITY).expect("a placement");
        let object =
            project.add_object(root, name, placement, Geometry::Constructive(block(mm(side)))).expect("a block");
        project.set_node_material(object, Some(appearance(material))).expect("a block's record");
    }

    // A brass ball and a glass ball, each resting on the board: a sphere is centred on its zero.
    let brass = project
        .add_object(
            root,
            "Brass ball",
            Placement::new(DVec3::new(360.0, 520.0, 190.0), DQuat::IDENTITY).expect("a placement"),
            Geometry::Primitive(Primitive::sphere(mm(150), 64, 32).expect("a ball")),
        )
        .expect("the brass ball");
    project.set_node_material(brass, Some(appearance(5))).expect("the brass record");
    let glass = project
        .add_object(
            root,
            "Glass ball",
            Placement::new(DVec3::new(760.0, 620.0, 160.0), DQuat::IDENTITY).expect("a placement"),
            Geometry::Primitive(Primitive::sphere(mm(120), 64, 32).expect("a ball")),
        )
        .expect("the glass ball");
    project.set_node_material(glass, Some(appearance(6))).expect("the glass record");

    // A small vase: a truncated cone on the board, in walnut.
    let vase = project
        .add_object(
            root,
            "Walnut vase",
            Placement::new(DVec3::new(1_020.0, 540.0, 40.0), DQuat::IDENTITY).expect("a placement"),
            Geometry::Primitive(Primitive::cone(mm(110), mm(70), mm(280), 48).expect("a vase")),
        )
        .expect("the vase");
    project.set_node_material(vase, Some(appearance(7))).expect("the walnut record");

    // The camera: a still life seen from the front and a little above the board.
    let eye = DVec3::new(700.0, -1_220.0, 820.0);
    let camera = project
        .add_camera(root, "Still life", aimed(eye, DVec3::new(700.0, 400.0, 220.0)), model::CameraProjection::DEFAULT)
        .expect("the camera");
    // The still life is seen through this camera: a scene without an active one is rendered from the
    // fitted view, which frames the lights and the floor as well as the board. Its lens is shallow
    // enough that the two balls at slightly different depths read differently: focus sits on the
    // glass ball (sphere 2), while the brass ball in front of it drifts out of the focal plane (U232).
    let lens = model::CameraLens::with_sensor_height(mm(120), mm(1_900), mm(24)).expect("the still life lens");
    project.set_camera_lens(camera, lens).expect("the camera's lens");
    project.set_active_camera(Some(camera)).expect("the active camera");

    // Three studio sources: a large key softbox from the left, a fill from the right and a rim
    // behind the objects. Each is a rectangle aimed at the board, so it lights the side it faces.
    let key = LightSize::new(mm(1_200), mm(800)).expect("a key face");
    let key_light = project
        .add_light(
            root,
            "Key softbox",
            aimed(DVec3::new(-3_200.0, -2_600.0, 3_000.0), DVec3::new(700.0, 400.0, 200.0)),
            LightSpec::area([1.0, 0.97, 0.92], 11_000.0, key),
        )
        .expect("the key light");
    let _ = key_light;
    let fill = LightSize::new(mm(900), mm(600)).expect("a fill face");
    project
        .add_light(
            root,
            "Fill softbox",
            aimed(DVec3::new(3_200.0, -2_600.0, 2_200.0), DVec3::new(700.0, 400.0, 200.0)),
            LightSpec::area([0.85, 0.92, 1.0], 4_000.0, fill),
        )
        .expect("the fill light");
    let rim = LightSize::new(mm(600), mm(900)).expect("a rim face");
    project
        .add_light(
            root,
            "Rim softbox",
            aimed(DVec3::new(3_000.0, 2_600.0, 2_400.0), DVec3::new(700.0, 400.0, 250.0)),
            LightSpec::area([1.0, 0.88, 0.75], 5_000.0, rim),
        )
        .expect("the rim light");

    project.validate().expect("a valid still life");
    project
}

/// The workshop's render library, with the records the still life names.
fn studio_library() -> Library {
    let base = |colour: [f32; 3], roughness: f32, metallic: f32, ior: f32, transmission: f32| {
        Base::new(colour, None, roughness, metallic, ior, transmission, [0.0; 3]).expect("a record's surface")
    };
    let records = [
        Material::of_base(MaterialId::new(1).expect("id"), "Oak", base([0.55, 0.36, 0.19], 0.55, 0.0, 1.5, 0.0))
            .expect("oak"),
        Material::of_base(
            MaterialId::new(2).expect("id"),
            "Red lacquer",
            base([0.72, 0.08, 0.05], 0.25, 0.0, 1.5, 0.0),
        )
        .expect("a red block"),
        Material::of_base(
            MaterialId::new(3).expect("id"),
            "Blue lacquer",
            base([0.08, 0.22, 0.62], 0.3, 0.0, 1.5, 0.0),
        )
        .expect("a blue block"),
        Material::of_base(MaterialId::new(4).expect("id"), "Matte white", base([0.85, 0.85, 0.82], 0.7, 0.0, 1.5, 0.0))
            .expect("a white block"),
        Material::of_base(MaterialId::new(5).expect("id"), "Brass", base([0.95, 0.78, 0.45], 0.18, 1.0, 2.5, 0.0))
            .expect("brass"),
        Material::of_base(
            MaterialId::new(6).expect("id"),
            "Glass",
            Base::new([0.92, 0.96, 0.95], None, 0.02, 0.0, 1.5, 1.0, [0.0015, 0.0004, 0.0004]).expect("glass"),
        )
        .expect("glass"),
        Material::of_base(MaterialId::new(7).expect("id"), "Walnut", base([0.30, 0.19, 0.11], 0.5, 0.0, 1.5, 0.0))
            .expect("walnut"),
        Material::of_base(MaterialId::new(8).expect("id"), "Studio grey", base([0.22, 0.22, 0.21], 0.9, 0.0, 1.5, 0.0))
            .expect("the floor"),
    ];
    Library::new(records).expect("distinct records")
}

#[test]
#[ignore = "writes the checked-in still life and its library; run it deliberately and review the diff"]
fn regenerate_the_studio_still_life() {
    let folder = path("studio");
    std::fs::create_dir_all(&folder).expect("the studio folder");
    SceneFile::new(studio_still_life()).write(&folder.join("studio-still-life.z3l")).expect("the scene");
    materials::Store::at(&folder).write(&studio_library()).expect("the library");
}

#[test]
fn the_studio_still_life_reads_back_with_the_records_it_names() {
    let folder = path("studio");
    let scene = SceneFile::read(&folder.join("studio-still-life.z3l")).expect("the still life reads");
    let project = scene.document();
    assert!(project.validate().is_ok(), "the document is valid");
    let board_id = project
        .query(&NodeQuery::any().with_kind(StructuralKind::Panel))
        .into_iter()
        .find(|id| project.panel(*id).is_some_and(|panel| panel.name() == "Oak board"))
        .expect("the board draws");
    let board = project.panel(board_id).expect("the board");
    assert_eq!(board.nominal_size().length(), mm(1_400));
    assert_eq!(board.nominal_size().width(), mm(800));
    assert_eq!(board.last_known_thickness(), mm(40));
    assert_eq!(project.query(&NodeQuery::any().with_kind(StructuralKind::Light)).len(), 3, "a key, a fill and a rim");
    assert_eq!(project.query(&NodeQuery::any().with_kind(StructuralKind::Camera)).len(), 1, "an authored camera");
    let library = materials::Store::at(&folder).read().expect("the library reads");
    for record in [1, 2, 3, 4, 5, 6, 7, 8] {
        assert!(
            library.get(MaterialId::new(record).expect("id")).is_some(),
            "the scene names a record the library holds: {record}"
        );
    }
}
