//! H4 acceptance at the command layer: a mounted cutline cuts its host in the same undo entry as the
//! attach, slide, turn and detach, and the manual cut-by-contour command writes one cutout or refuses
//! by name.
#![allow(clippy::expect_used)]

use engine::{PANEL_CUTOUT_CUT_ID, PanelCutoutCut, Session, node_cmds};
use model::{
    ContactPlane, ContactPlaneId, Container, CutoutDepth, CutoutShape, FaceSide, Geometry, Id, Mesh, Path, Placement,
    Project, PropertyValue, SYSTEM_CLASS,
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
    let pid = ContactPlaneId::new(1).expect("plane id");
    let plane =
        ContactPlane::with_parts(pid, [Length::ZERO; 3], -geom::DVec3::Z, None, Some(cutline)).expect("contact plane");
    project.add_contact_plane(sink, plane).expect("plane");
    let target = ContactPlane::new(pid, [mm(400), mm(300), mm(18)], geom::DVec3::Z).expect("target plane");
    project.add_contact_plane(panel, target).expect("panel target plane");
    (project, panel, sink)
}

#[test]
fn the_derived_cutout_follows_attach_slide_turn_and_detach_each_in_one_undo_entry() {
    let (project, panel, sink) = project();
    let mut session = Session::new(project);
    let place = serde_json::json!({
        "node": sink,
        "plane": 1,
        "host": panel,
        "target_plane": 1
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
fn two_target_planes_on_one_host_keep_their_cutouts_distinct_through_removal_and_undo() {
    let mut project = Project::new(Container::new(id(1), "Root", Placement::IDENTITY, Vec::new())).expect("project");
    let root = project.root().id();
    let size = model::PanelNominalSize::new(mm(800), mm(600)).expect("size");
    let panel = project.add_panel(root, "Worktop", size, None, mm(18), Placement::IDENTITY).expect("worktop");
    project.set_property(panel, SYSTEM_CLASS, PropertyValue::class("20.01".parse().expect("class"))).expect("class");
    let pid = ContactPlaneId::new(1).expect("plane id");
    for value in [1u32, 2u32] {
        let target_id = ContactPlaneId::new(value).expect("target id");
        let x = if value == 1 { 200 } else { 600 };
        project
            .add_contact_plane(
                panel,
                ContactPlane::new(target_id, [mm(x), mm(300), mm(18)], geom::DVec3::Z).expect("target plane"),
            )
            .expect("target plane");
    }
    let box_mesh = || Mesh::cuboid([Length::ZERO; 3], [mm(100), mm(100), mm(100)]).expect("box");
    let first =
        project.add_object(root, "Sink One", Placement::IDENTITY, Geometry::mesh(box_mesh())).expect("first sink");
    let second =
        project.add_object(root, "Sink Two", Placement::IDENTITY, Geometry::mesh(box_mesh())).expect("second sink");
    for (sink, x) in [(first, 200), (second, 600)] {
        project.set_property(sink, SYSTEM_CLASS, PropertyValue::class("60.01".parse().expect("class"))).expect("class");
        let cutline = Path::rectangle([mm(-50), mm(-50)], [mm(50), mm(50)]).expect("cutline");
        project
            .add_contact_plane(
                sink,
                ContactPlane::with_parts(pid, [Length::ZERO; 3], -geom::DVec3::Z, None, Some(cutline))
                    .expect("sink plane"),
            )
            .expect("sink plane");
        let _ = x;
    }
    project
        .attach_contact(
            first,
            pid,
            panel,
            ContactPlaneId::new(1).expect("first target"),
            [Length::ZERO; 2],
            units::Degrees::from_millidegrees(0),
        )
        .expect("attach first");
    project
        .attach_contact(
            second,
            pid,
            panel,
            ContactPlaneId::new(2).expect("second target"),
            [Length::ZERO; 2],
            units::Degrees::from_millidegrees(0),
        )
        .expect("attach second");
    assert_eq!(project.panel(panel).expect("panel").machining().len(), 2);
    let mut session = Session::new(project);
    // Removing one target plane detaches its item and removes its cutout, leaving the other pair.
    let request = serde_json::json!({ "node": panel, "plane": 1 });
    session.dispatch(node_cmds::NODE_CONTACT_PLANE_REMOVE_ID, &request).expect("remove first target plane");
    assert!(session.project().contact_host(first).is_none(), "the first binding detaches");
    assert_eq!(session.project().panel(panel).expect("panel").machining().len(), 1, "only its cutout goes");
    assert_eq!(
        session.project().contact_host(second).map(|binding| binding.target_plane().get()),
        Some(2),
        "the second binding stays on its own target plane"
    );
    session.undo().expect("one undo restores the target plane, binding and cutout");
    assert_eq!(session.project().panel(panel).expect("panel").machining().len(), 2);
    assert_eq!(session.project().contact_host(first).map(|binding| binding.target_plane().get()), Some(1));
    // Deleting the host detaches both items and removes both cutouts with the host in one revision.
    session.dispatch(engine::node_cmds::NODE_DELETE_ID, &serde_json::json!({ "node": panel })).expect("delete host");
    assert!(session.project().contact_host(first).is_none());
    assert!(session.project().contact_host(second).is_none());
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
