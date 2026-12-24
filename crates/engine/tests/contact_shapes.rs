//! H4 acceptance at the contact port: a panel with a through cutout is measured by its real face, so
//! a ball passes through the opening, stops on its rim, and a sink seated in a worktop cutout is
//! legal where a solid worktop refuses it.
#![allow(clippy::expect_used)]

use std::sync::{Arc, Mutex};

use geom::Shape;
use model::{
    ClassCode, Constructive, Container, CutoutDepth, CutoutShape, Geometry, Id, MoveAxes, MoveAxis, MoveSettings,
    Panel, PanelNominalSize, PanelRect, Placement, Primitive, Project, ShapeProvider,
};
use units::Length;

#[derive(Clone)]
struct TestShapes(Arc<Mutex<kernel_truck::TruckKernel>>);

impl std::fmt::Debug for TestShapes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TestShapes")
    }
}

impl TestShapes {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(kernel_truck::TruckKernel::new())))
    }
}

impl ShapeProvider for TestShapes {
    fn handle(&self) -> Arc<dyn ShapeProvider> {
        Arc::new(self.clone())
    }

    fn panel_shape(&self, panel: &Panel) -> Option<Shape> {
        mesh::panel_shape(panel, &mut *self.0.lock().ok()?)
    }

    fn panel_shape_with(&self, panel: &Panel, cutters: &dyn Fn(model::ItemId) -> Option<Length>) -> Option<Shape> {
        mesh::panel_shape_with(panel, &mut *self.0.lock().ok()?, cutters)
    }

    fn constructive_shape(&self, constructive: &Constructive) -> Option<Shape> {
        mesh::constructive_shape(constructive, &mut *self.0.lock().ok()?)
    }
}

fn mm(value: i64) -> Length {
    Length::from_millimetres(value).expect("mm")
}

fn id(value: u64) -> Id {
    Id::new(value).expect("id")
}

fn project() -> Project {
    let root = Container::new(id(1), "Root", Placement::IDENTITY, Vec::new());
    Project::new(root).expect("project")
}

fn worktop(project: &mut Project, cutout: bool) -> Id {
    let size = PanelNominalSize::new(mm(700), mm(500)).expect("size");
    let root = project.root().id();
    let panel = project.add_panel(root, "Worktop", size, None, mm(18), Placement::IDENTITY).expect("worktop");
    if cutout {
        let rect = PanelRect::new(mm(250), mm(150), mm(200), mm(200)).expect("rect");
        project
            .add_cutout(panel, CutoutShape::Rectangle(rect), CutoutDepth::Through, model::FaceSide::A)
            .expect("cutout");
    }
    panel
}

fn sink(project: &mut Project, at_z: i64) -> Id {
    let root = project.root().id();
    let mesh = model::Mesh::cuboid([mm(-80), mm(-80), mm(-40)], [mm(80), mm(80), mm(40)]).expect("sink body");
    let placement = Placement::IDENTITY.with_translation(mm(350), mm(250), mm(at_z)).expect("place");
    let id = project.add_object(root, "Sink", placement, Geometry::mesh(mesh)).expect("sink");
    project
        .set_property(
            id,
            model::SYSTEM_CLASS,
            model::PropertyValue::class("60.01".parse::<ClassCode>().expect("sink class")),
        )
        .expect("class");
    id
}

fn sink_landed() -> Placement {
    Placement::IDENTITY.with_translation(mm(350), mm(250), mm(18)).expect("place")
}

#[test]
fn a_panel_cutout_lets_a_ball_through_and_stops_it_on_the_rim() {
    let mut project = project();
    let panel = worktop(&mut project, true);
    let root = project.root().id();
    let ball = project
        .add_object(
            root,
            "Ball",
            Placement::IDENTITY.with_translation(mm(350), mm(250), mm(100)).expect("place"),
            Geometry::Primitive(Primitive::sphere(mm(25), 24, 12).expect("ball")),
        )
        .expect("ball");
    let shapes = TestShapes::new();
    let settings = MoveSettings { axes: MoveAxes::Every, snaps: None, floor: false, measured: true };
    let rule = project.move_rule_with(&[ball], settings, Some(&contact_parry::Parry), Some(&shapes)).expect("a rule");
    // A destination inside the slab: the ball drops through the 200 mm opening and meets no face.
    let through = rule.limit(MoveAxis::Z, -80.0);
    assert_eq!(through.contact.map(|stop| stop.node()), None, "the ball drops through the cutout");
    assert_eq!(through.distance_mm, -80.0);
    let _ = panel;
    // Moved over the rim, the same ball stops on the panel's top face: its centre is 25 mm above the
    // board at contact, so from z = 100 it travels 57 mm down.
    let over_rim = Placement::IDENTITY.with_translation(mm(265), mm(250), mm(100)).expect("place");
    project.set_node_placement(ball, over_rim).expect("move beside the opening");
    let rule = project.move_rule_with(&[ball], settings, Some(&contact_parry::Parry), Some(&shapes)).expect("a rule");
    let blocked = rule.limit(MoveAxis::Z, -80.0);
    assert!(blocked.contact.and_then(model::Stop::node).is_some(), "the rim stops the ball");
    assert!(blocked.distance_mm > -65.0 && blocked.distance_mm < -60.0, "it stops on the rim: {}", blocked.distance_mm);
}

#[test]
fn a_sink_seated_in_a_cutout_worktop_is_legal_and_a_solid_worktop_refuses_it() {
    let shapes = TestShapes::new();
    let mut cut = project();
    let _cut_panel = worktop(&mut cut, true);
    let cut_sink = sink(&mut cut, 100);
    assert!(
        cut.resting_conflict_with(&[(cut_sink, sink_landed())], Some(&contact_parry::Parry), Some(&shapes)).is_none(),
        "a sink in a cutout worktop is legal"
    );

    let mut solid = project();
    let _solid_panel = worktop(&mut solid, false);
    let solid_sink = sink(&mut solid, 100);
    assert!(
        solid
            .resting_conflict_with(&[(solid_sink, sink_landed())], Some(&contact_parry::Parry), Some(&shapes))
            .is_some(),
        "a solid worktop refuses the sink"
    );
}
