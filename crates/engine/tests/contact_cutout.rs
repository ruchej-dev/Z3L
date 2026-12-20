//! H4 acceptance at the command layer: a mounted cutline cuts its host in the same undo entry as the
//! attach, slide, turn and detach, and the manual cut-by-contour command writes one cutout or refuses
//! by name.
#![allow(clippy::expect_used)]

use engine::{PANEL_CUTOUT_CUT_ID, PanelCutoutCut, Session, node_cmds};
use model::{
    ContactPlane, Container, CutoutDepth, CutoutShape, FaceSide, Geometry, Id, Mesh, Path, Placement, Project,
    PropertyValue, SYSTEM_CLASS,
};
use units::Length;

fn mm(value: i64) -> Length {
    Length::from_millimetres(value).expect("mm")
}

fn id(value: u64) -> Id {
    Id::new(value).expect("id")
}

fn project() -> (Project, Id, Id) {
    let root = Container::new(id(1), "Root", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("project");
    let root_id = project.root().id();
    let size = model::PanelNominalSize::new(mm(800), mm(600)).expect("size");
    let panel = project.add_panel(root_id, "Worktop", size, None, mm(18), Placement::IDENTITY).expect("worktop");
    project.set_property(panel, SYSTEM_CLASS, PropertyValue::class("20.01".parse().expect("class"))).expect("class");
    let box_ = Mesh::cuboid([Length::ZERO; 3], [mm(100), mm(100), mm(100)]).expect("box");
    let sink = project.add_object(root_id, "Sink", Placement::IDENTITY, Geometry::mesh(box_)).expect("sink");
    project.set_property(sink, SYSTEM_CLASS, PropertyValue::class("60.01".parse().expect("class"))).expect("class");
    let cutline = Path::rectangle([mm(-50), mm(-50)], [mm(50), mm(50)]).expect("cutline");
    let plane =
        ContactPlane::with_parts([Length::ZERO; 3], -geom::DVec3::Z, None, Some(cutline)).expect("contact plane");
    project.set_contact_plane(sink, Some(plane)).expect("plane");
    (project, panel, sink)
}

#[test]
fn the_derived_cutout_follows_attach_slide_turn_and_detach_each_in_one_undo_entry() {
    let (project, panel, sink) = project();
    let mut session = Session::new(project);
    let place = serde_json::json!({
        "node": sink,
        "host": panel,
        "point": [400_000, 300_000, 18_000],
        "normal": [0.0, 0.0, 1.0]
    });
    session.dispatch(node_cmds::NODE_CONTACT_PLACE_ID, &place).expect("place the sink");
    assert_eq!(session.project().panel(panel).expect("panel").machining().len(), 1);
    let link = session.project().contact_cutout(sink).expect("derived cutout link");
    assert_eq!(link.host(), panel);
    session.undo().expect("one undo removes the attach and its cutout");
    assert!(session.project().panel(panel).expect("panel").machining().is_empty());
    assert!(session.project().contact_host(sink).is_none());
    session.redo().expect("redo restores both");

    // Slide the sink: the cutout follows in one undo entry.
    let sliding = Placement::IDENTITY.with_translation(mm(450), mm(300), mm(18)).expect("slid");
    let params = serde_json::json!({ "node": sink, "placement": sliding });
    session.dispatch(engine::node_cmds::NODE_PLACEMENT_SET_ID, &params).expect("slide the sink");
    let contour = session.project().panel(panel).expect("panel").machining()[0].cutout().expect("cutout").shape();
    let CutoutShape::Contour(ring) = contour else { panic!("a contour") };
    assert_eq!(ring.bounds_micrometres(), ([400_000, 250_000], [500_000, 350_000]));
    session.undo().expect("one undo restores the slide and the cutout");
    let contour = session.project().panel(panel).expect("panel").machining()[0].cutout().expect("cutout").shape();
    let CutoutShape::Contour(ring) = contour else { panic!("a contour") };
    assert_eq!(ring.bounds_micrometres(), ([350_000, 250_000], [450_000, 350_000]));

    // Turn the sink: the square cutout turns with it, in one entry.
    let turned =
        Placement::new(geom::DVec3::new(400.0, 300.0, 18.0), geom::DQuat::from_rotation_z(std::f64::consts::FRAC_PI_4))
            .expect("turned");
    let params = serde_json::json!({ "node": sink, "placement": turned });
    session.dispatch(engine::node_cmds::NODE_PLACEMENT_SET_ID, &params).expect("turn the sink");
    let ring = match session.project().panel(panel).expect("panel").machining()[0].cutout().expect("cutout").shape() {
        CutoutShape::Contour(ring) => ring,
        CutoutShape::Rectangle(_) => panic!("a contour"),
    };
    let (low, high) = ring.bounds_micrometres();
    assert!((low[0] - 329_290).abs() <= 2_000 && (high[0] - 470_710).abs() <= 2_000, "{low:?}..{high:?}");

    // Detach removes the cutout and keeps the sink where it stands, in one entry.
    let before = session.project().world_placement(sink).expect("world");
    session.dispatch(node_cmds::NODE_CONTACT_DETACH_ID, &serde_json::json!({ "node": sink })).expect("detach");
    assert!(session.project().panel(panel).expect("panel").machining().is_empty());
    assert!(session.project().contact_cutout(sink).is_none());
    assert_eq!(session.project().world_placement(sink).expect("world"), before);
    session.undo().expect("one undo brings the cutout and binding back");
    assert_eq!(session.project().panel(panel).expect("panel").machining().len(), 1);
    assert_eq!(session.project().contact_cutout(sink).map(|link| link.host()), Some(panel));
}

#[test]
fn the_manual_cut_by_contour_command_creates_one_cutout_and_refuses_by_name() {
    let (project, panel, _sink) = project();
    let mut session = Session::new(project);
    let contour = Path::rectangle([mm(100), mm(100)], [mm(300), mm(250)]).expect("manual contour");
    let request = PanelCutoutCut { panel, contour: contour.clone(), depth: CutoutDepth::Through, face: FaceSide::A };
    let params = serde_json::to_value(&request).expect("params");
    session.dispatch(PANEL_CUTOUT_CUT_ID, &params).expect("cut the panel");
    assert_eq!(session.project().panel(panel).expect("panel").machining().len(), 1);
    session.undo().expect("one undo removes the cutout");
    assert!(session.project().panel(panel).expect("panel").machining().is_empty());

    // An outside contour is refused with the panel named, and nothing is written.
    let outside = PanelCutoutCut {
        panel,
        contour: Path::rectangle([mm(900), mm(100)], [mm(1000), mm(200)]).expect("outside"),
        depth: CutoutDepth::Through,
        face: FaceSide::A,
    };
    let error = session
        .dispatch(PANEL_CUTOUT_CUT_ID, &serde_json::to_value(&outside).expect("params"))
        .expect_err("outside contour");
    assert!(
        matches!(error, engine::CommandError::Model(model::ProjectError::CutoutOutsidePanel { panel: host }) if host == panel)
    );
    assert!(session.project().panel(panel).expect("panel").machining().is_empty());

    // An open contour is a named path refusal.
    let open = PanelCutoutCut {
        panel,
        contour: Path::polyline(vec![[mm(0), mm(0)], [mm(50), mm(0)]], false).expect("open"),
        depth: CutoutDepth::Through,
        face: FaceSide::A,
    };
    let error =
        session.dispatch(PANEL_CUTOUT_CUT_ID, &serde_json::to_value(&open).expect("params")).expect_err("open contour");
    assert!(matches!(error, engine::CommandError::Model(model::ProjectError::CutoutPath(_))));

    // An overlapping manual contour is a named overlap refusal.
    session.dispatch(PANEL_CUTOUT_CUT_ID, &params).expect("first cutout");
    let overlapping = Path::rectangle([mm(120), mm(120)], [mm(220), mm(220)]).expect("overlap");
    let request =
        PanelCutoutCut { panel, contour: overlapping, depth: CutoutDepth::Blind { depth: mm(8) }, face: FaceSide::A };
    let error =
        session.dispatch(PANEL_CUTOUT_CUT_ID, &serde_json::to_value(&request).expect("params")).expect_err("overlap");
    assert!(matches!(error, engine::CommandError::Model(model::ProjectError::CutoutOverlap { .. })));
}
