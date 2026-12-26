//! Regenerates the one checked-in golden file from the current serializer.
//!
//! The golden is the compatibility contract of the scene file: it is written by this build, it must
//! keep loading as the schema moves, and a schema bump regenerates it instead of leaving a second
//! file behind (ADR 0096). Run it deliberately, then review the diff:
//!
//! ```sh
//! cargo test -p project --test make_golden -- --ignored
//! ```
//!
//! Nothing in the normal test run touches the source tree, because the test is ignored by default.

#![allow(clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;

use model::{
    BendAxis, BentForm, Bounds, CameraLens, CameraNode, CameraProjection, ClassCode, Constructive, Container,
    CornerFeatureKind, CutoutDepth, CutoutShape, EdgeBanding, EdgeBevel, EdgeId, EdgeRef, Envelope, FaceSide, Feature,
    Footprint, Geometry, Id, ItemId, LightNode, LightSize, LightSpec, LoftSection, MaterialRef, Object, Panel,
    PanelNominalSize, PanelRect, Path, Placement, Primitive, ProfileGuide, ProfileMember, Project, SectionPlacement,
};
use project::SceneFile;
use serde_json::Value;
use units::{Degrees, Length};

fn millimetres(value: i64) -> Length {
    Length::from_millimetres(value).expect("whole millimetres fit a length")
}

fn id(value: u64) -> Id {
    Id::new(value).expect("a non-zero id")
}

/// The fixture every property of the current layout is checked against.
fn scene() -> SceneFile {
    let shelf = Panel::new(
        id(2),
        "Shelf",
        PanelNominalSize::new(millimetres(700), millimetres(500)).expect("size"),
        None,
        millimetres(18),
        Placement::IDENTITY,
    )
    .expect("the shelf is valid");
    let front = Panel::new(
        id(9),
        "Front",
        PanelNominalSize::new(millimetres(600), millimetres(140)).expect("size"),
        None,
        millimetres(18),
        Placement::IDENTITY,
    )
    .expect("the front is valid");

    let closed = Path::polyline(
        vec![
            [Length::ZERO, Length::ZERO],
            [millimetres(600), Length::ZERO],
            [millimetres(600), millimetres(400)],
            [Length::ZERO, millimetres(400)],
        ],
        true,
    )
    .expect("a closed ring");
    let constructive = Constructive::extrude(closed.clone(), millimetres(18)).expect("an extrusion");
    // A body whose outline carries a hole: the frame between two nested rings is one body, so the
    // golden carries the `holes` key and the round trip keeps the opening open (G5).
    let framing = Path::rectangle([millimetres(60), millimetres(60)], [millimetres(480), millimetres(280)])
        .expect("an outer ring");
    let opening = Path::rectangle([millimetres(160), millimetres(120)], [millimetres(380), millimetres(220)])
        .expect("a hole ring");
    let frame = Constructive::extrude_profile(framing, vec![opening], millimetres(18)).expect("a frame");
    let cutter_ring = Path::rectangle([millimetres(200), millimetres(100)], [millimetres(80), millimetres(80)])
        .expect("a cutting ring");
    let cutter = Constructive::extrude(cutter_ring, millimetres(40)).expect("a cutting body");
    let drawn = Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(120), millimetres(40)]], false)
        .expect("an open path");
    // A contour boolean that leaves several pieces stores them as one drawing: the golden carries
    // the ring set, so a file written by this build is a file the next build loads.
    let second_ring =
        Path::rectangle([millimetres(200), Length::ZERO], [millimetres(320), millimetres(80)]).expect("a second ring");
    let contours = model::Contours::new(vec![closed.clone(), second_ring]).expect("a drawing of two rings");

    let mut drawer = Container::new(id(8), "Drawer", Placement::IDENTITY, vec![front.into()]);
    drawer.set_component_marker(true).expect("the drawer is a component");
    let root = Container::new(
        id(1),
        "Root",
        Placement::IDENTITY,
        vec![
            shelf.into(),
            Object::new(id(3), "Top", Placement::IDENTITY, Geometry::Constructive(constructive.clone())).into(),
            // A body whose outline carries a hole stands beside a plain extrusion, so the golden
            // writes the `holes` key on one node and none on the other (G5).
            Object::new(id(14), "Frame", Placement::IDENTITY, Geometry::Constructive(frame)).into(),
            // A body that is the tool of a boolean step: the step names it and the golden carries the
            // reference, so a file written by this build is a file the next build loads.
            Object::new(id(11), "Cutter", Placement::IDENTITY, Geometry::Constructive(cutter)).into(),
            Object::new(id(4), "Sketch", Placement::IDENTITY, Geometry::Path(drawn)).into(),
            Object::new(id(10), "Union", Placement::IDENTITY, Geometry::Contours(contours)).into(),
            // A baked mesh is written as an asset the container owns, so the golden carries one and
            // two nodes that share it: the entry is stored once and both bodies draw it (K7).
            Object::new(
                id(16),
                "Beam",
                Placement::IDENTITY,
                Geometry::mesh(
                    model::Mesh::cuboid(
                        [Length::ZERO, Length::ZERO, Length::ZERO],
                        [millimetres(40), millimetres(20), millimetres(120)],
                    )
                    .expect("a beam"),
                ),
            )
            .into(),
            Object::new(
                id(17),
                "Beam mirror",
                Placement::IDENTITY,
                Geometry::mesh(
                    model::Mesh::cuboid(
                        [Length::ZERO, Length::ZERO, Length::ZERO],
                        [millimetres(40), millimetres(20), millimetres(120)],
                    )
                    .expect("the same beam"),
                ),
            )
            .into(),
            Object::new(
                id(5),
                "Ball",
                Placement::IDENTITY,
                Geometry::Primitive(Primitive::sphere(millimetres(50), 32, 16).expect("a sphere")),
            )
            .into(),
            // A profile linear member carries its section, guide, section placement and end cuts, so
            // a swept profile round-trips in the scene file (N42, ADR 0349).
            Object::new(
                id(18),
                "Plinth",
                Placement::IDENTITY,
                Geometry::Profile({
                    let mut member = ProfileMember::new(
                        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(40), millimetres(20)])
                            .expect("a section"),
                        None,
                        ProfileGuide::bent(millimetres(200), millimetres(100), millimetres(50)).expect("a bent guide"),
                        SectionPlacement {
                            mirror_x: true,
                            turn: Degrees::from_millidegrees(45_000),
                            offset_x: millimetres(2),
                            ..SectionPlacement::IDENTITY
                        },
                        model::ProfileEnds {
                            start: model::EndTreatment {
                                trim: millimetres(10),
                                cut: model::EndCut::Width { angle: Degrees::from_millidegrees(30_000) },
                            },
                            end: model::EndTreatment {
                                trim: Length::ZERO,
                                cut: model::EndCut::Height { angle: Degrees::from_millidegrees(-15_000) },
                            },
                        },
                    )
                    .expect("a profile member");
                    member.set_orientation(Degrees::from_millidegrees(15_000)).expect("a tilted section plane");
                    member
                }),
            )
            .into(),
            // A swept constructive body carries its guide stations, tangent orientation, end
            // closures and section contour, so a sweep round-trips in the scene file (F1, ADR 0353).
            Object::new(
                id(19),
                "Flame",
                Placement::IDENTITY,
                Geometry::Constructive(
                    Constructive::new(
                        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(12), millimetres(8)])
                            .expect("a section"),
                        Vec::new(),
                        vec![Feature::Sweep(
                            model::Sweep::new(
                                vec![
                                    model::SweepStation::at([Length::ZERO, Length::ZERO, Length::ZERO]),
                                    model::SweepStation {
                                        at: [millimetres(4), Length::ZERO, millimetres(90)],
                                        via: Some([millimetres(2), Length::ZERO, millimetres(40)]),
                                        scale: 600,
                                        twist: Degrees::from_millidegrees(45_000),
                                    },
                                ],
                                Degrees::from_millidegrees(10_000),
                                model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse },
                            )
                            .expect("a sweep"),
                        )],
                    )
                    .expect("a swept body"),
                ),
            )
            .into(),
            // A lofted constructive body carries its ordered placed sections and end closures, so a
            // loft round-trips in the scene file (F2, ADR 0360).
            Object::new(
                id(20),
                "Loft",
                Placement::IDENTITY,
                Geometry::Constructive(
                    Constructive::loft(
                        vec![
                            LoftSection::new(
                                Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(20), millimetres(20)])
                                    .expect("a section"),
                                Placement::IDENTITY,
                            ),
                            LoftSection::new(
                                Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(10), millimetres(10)])
                                    .expect("a section"),
                                Placement::new(geom::DVec3::new(0.0, 0.0, 100.0), geom::DQuat::IDENTITY)
                                    .expect("a placed section"),
                            ),
                        ],
                        model::SweepEnds { start: model::SweepEnd::Cap, end: model::SweepEnd::Collapse },
                    )
                    .expect("a lofted body"),
                ),
            )
            .into(),
            // A camera carries its lens, and a scene with a lensed camera renders that picture from
            // every door (Y11, ADR 0249).
            CameraNode::new(id(6), "Presentation", Placement::IDENTITY, CameraProjection::DEFAULT)
                .expect("a camera")
                .with_lens(CameraLens::new(millimetres(45), millimetres(2_000)).expect("a lens"))
                .expect("a lensed camera")
                .into(),
            LightNode::new(id(7), "Key", Placement::IDENTITY, LightSpec::sun([1.0, 0.95, 0.9], 2.0))
                .expect("a light")
                .into(),
            // A rectangular emitter is the one light whose wire carries a face (L2, ADR 0247).
            LightNode::new(
                id(13),
                "Window",
                Placement::IDENTITY,
                LightSpec::area(
                    [1.0, 1.0, 0.98],
                    40.0,
                    LightSize::new(millimetres(1200), millimetres(1400)).expect("a window"),
                ),
            )
            .expect("a window")
            .into(),
            {
                let form = BentForm::Arc {
                    chord: millimetres(600),
                    sagitta: millimetres(80),
                    width: millimetres(400),
                    shift: Length::ZERO,
                    axis: BendAxis::Y,
                    concave: false,
                };
                let mut panel = model::Panel::new(
                    id(21),
                    "Bent",
                    form.nominal_size().expect("developed size"),
                    None,
                    millimetres(18),
                    Placement::IDENTITY,
                )
                .expect("a bent panel");
                panel.apply_bend(form).expect("bend applied");
                panel
                    .set_property(model::SYSTEM_CLASS, model::PropertyValue::class(ClassCode::BENT_PANEL))
                    .expect("class");
                panel.into()
            },
            drawer.into(),
            // An instance of a catalogue record stores the record and the box it was measured at and
            // nothing the record owns: the golden carries the reference and the fallback, and the
            // parts inside it stay in the item's part document (ADR 0149).
            model::Instance::new(
                id(15),
                "Hinge",
                ItemId::new(2, 7).expect("a record"),
                Placement::IDENTITY,
                Some(Bounds::of_micrometres([0, 0, 0], [35_000, 60_000, 18_000]).expect("the recorded box")),
            )
            .into(),
        ],
    );
    let mut project = Project::new(root).expect("the scene is valid");
    // The render material a surface wears is written beside the geometry and never a resolved
    // colour, so a file names the record and a library edit reaches it (Y7).
    project
        .set_node_material(id(2), Some(model::Appearance::base_only(MaterialRef::new(1).expect("a non-zero material"))))
        .expect("the shelf wears a material");
    project
        .set_node_material(id(5), Some(model::Appearance::base_only(MaterialRef::new(2).expect("a non-zero material"))))
        .expect("the ball wears a material");
    // Where a node places its material's picture is the node's own: the golden carries one board
    // that says how much of it the grain covers and which way it runs, and every other node says
    // nothing and keeps the record's numbers (Y15).
    project
        .set_node_decor(
            id(2),
            Some(
                model::DecorMapping::new(millimetres(300), [millimetres(-40), millimetres(15)], model::Turns::ACROSS)
                    .expect("a mapping"),
            ),
        )
        .expect("the shelf places the picture");
    project
        .set_edge_banding(
            id(2),
            EdgeBanding::new(
                EdgeId::new(1).expect("edge"),
                ItemId::new(1, 1).expect("material"),
                false,
                millimetres(2),
                millimetres(22),
            )
            .expect("banding"),
        )
        .expect("banding on the shelf");
    project
        .add_cutout(
            id(2),
            CutoutShape::Rectangle(
                PanelRect::new(millimetres(50), millimetres(60), millimetres(200), millimetres(90)).expect("a cutout"),
            ),
            CutoutDepth::Blind { depth: millimetres(8) },
            FaceSide::A,
        )
        .expect("a cutout on the shelf");
    // A fastener row is hardware on an end and removes nothing: the widest panel record the layout
    // stores, so the golden proves the one kind that compiles to no cut.
    project
        .add_machining(
            id(2),
            model::MachiningAnchor::edge(EdgeRef::Rect { edge: EdgeId::new(1).expect("edge") }),
            model::MachiningParams::Fasten(model::Fastening::new(
                ItemId::new(21, 3).expect("a fastener"),
                model::FastenSpan::Bounded {
                    from: model::FastenEnd::Start,
                    inset: millimetres(37),
                    length: millimetres(200),
                },
            )),
        )
        .expect("a fastener row on the shelf");
    project
        .set_panel_bevel(
            id(2),
            EdgeBevel::new(EdgeRef::Rect { edge: EdgeId::new(4).expect("edge") }, Degrees::from_millidegrees(45_000))
                .expect("a 45 degree end bevel"),
        )
        .expect("bevel on the shelf");
    // A person's catalogue choice is a property of its own kind and not a document reference: the
    // record lives in the directory and outlives the scene (ADR 0148, 0184).
    project
        .set_property(id(2), "plug.confirmat", model::PropertyValue::item(ItemId::new(712, 34).expect("a record")))
        .expect("the shelf names the plug a person chose");
    project.set_active_camera(Some(id(6))).expect("an active camera");
    // An object marked as a tool survives the boolean it took part in, and the flag travels in the
    // file: the golden carries one marked object so the field is exercised both ways.
    project.set_object_tool(id(10), true).expect("the union is a tool");
    // A boolean step freezes the cutter's shape and spends the source: the golden carries the step
    // and the source removed, so a file written by this build is a file the next build loads.
    let cutter = project.object(id(11)).expect("the cutter").geometry().as_constructive().expect("a body").clone();
    let step =
        model::BooleanTool::new("Cutter", model::ToolBody::Constructive(cutter), Placement::IDENTITY).expect("a tool");
    project
        .apply_boolean(id(3), model::Boolean::new(model::BooleanOp::Difference, step), Some(id(11)))
        .expect("the top is cut by the cutter");
    // A primitive is a solid body in both directions, so the golden carries both: the ball is cut by
    // a drawn block, and the top is cut by a ball (ADR 0197).
    let block_ring = Path::rectangle([millimetres(-40), millimetres(-40)], [millimetres(40), millimetres(40)])
        .expect("a block ring");
    let block = Constructive::extrude(block_ring, millimetres(40)).expect("a block");
    let block_cutter =
        model::BooleanTool::new("Block", model::ToolBody::Constructive(block), Placement::IDENTITY).expect("a block");
    project
        .apply_boolean(id(5), model::Boolean::new(model::BooleanOp::Difference, block_cutter), None)
        .expect("the ball is cut by a block");
    let ball_cutter = model::BooleanTool::new(
        "Ball cutter",
        model::ToolBody::Primitive(Primitive::sphere(millimetres(20), 24, 12).expect("a ball")),
        Placement::IDENTITY,
    )
    .expect("a ball");
    project
        .apply_boolean(id(3), model::Boolean::new(model::BooleanOp::Difference, ball_cutter), None)
        .expect("the top is cut by a ball");
    // A product reserves a footprint, not only three sides: one corner is cut by a chamfer of two
    // unequal setbacks, so the golden carries the corner rule as offsets and never as an angle
    // (ADR 0159).
    let footprint = Footprint::cut([
        None,
        Some(CornerFeatureKind::Chamfer { incoming: millimetres(120), outgoing: millimetres(70) }),
        None,
        None,
    ]);
    let envelope = Envelope::with_footprint(millimetres(700), millimetres(600), millimetres(900), footprint)
        .expect("a corner cabinet reserves a valid footprint");
    project
        .add_product(id(1), "Corner cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
        .expect("a product at the root");
    // A first-class array object carries its typed record and its source plus repeated member as
    // real children, so the golden proves the node kind and its record round-trip (N49).
    project
        .create_array(id(2), [2, 1, 1], [millimetres(800), Length::ZERO, Length::ZERO], model::ArrayMode::Linked)
        .expect("an array around the shelf");

    // Drafting records round-trip with the document: a dimension anchored to a node and a free
    // point, a text annotation and a leader note with a node anchor (Z1, ADR 0427).
    project
        .add_dimension(model::DimensionDraft {
            kind: model::DimensionKind::Linear {
                orientation: model::LinearOrientation::Horizontal,
                arrangement: model::LinearArrangement::Single,
            },
            anchors: vec![
                model::Anchor::NodePoint { node: id(2), local: [Length::ZERO, Length::ZERO, Length::ZERO] },
                model::Anchor::Free { point: [millimetres(700), Length::ZERO, Length::ZERO] },
            ],
            style: model::DimensionStyle::default(),
            placement: model::DimensionPlacement::default(),
            value_override: None,
        })
        .expect("a drafting dimension");
    project
        .add_annotation(model::AnnotationDraft {
            kind: model::AnnotationKind::Text { text: "Shelf 18 mm".to_owned(), multiline: false },
            style: model::AnnotationStyle::default(),
            position: [Length::ZERO, Length::ZERO, millimetres(100)],
        })
        .expect("a text annotation");
    project
        .add_annotation(model::AnnotationDraft {
            kind: model::AnnotationKind::LeaderNote {
                text: "Edge banded".to_owned(),
                anchor: model::Anchor::NodePoint { node: id(2), local: [Length::ZERO, Length::ZERO, Length::ZERO] },
            },
            style: model::AnnotationStyle::default(),
            position: [millimetres(50), millimetres(50), millimetres(100)],
        })
        .expect("a leader note");

    let mut extra = BTreeMap::new();
    extra.insert("generator".to_owned(), Value::String("z3l golden".to_owned()));
    SceneFile::new(project).with_extra(extra)
}

#[test]
#[ignore = "writes the checked-in golden; run it deliberately when the schema changes"]
fn regenerate_the_golden_file() {
    let bytes = scene().to_bytes().expect("the scene serializes");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/scene.z3l");
    fs::write(&path, bytes).expect("write the golden file");
}
