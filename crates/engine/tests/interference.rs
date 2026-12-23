//! U249 acceptance: one interference model on the contact/shape port, with non-blocking command
//! warnings and scene-wide findings carrying objects and world location.
#![allow(clippy::expect_used)]

use std::sync::Arc;

use catalog::{
    Catalogue, ContentHash, Kind, KindCode, KindRegistry, NomenclatureItem, PartPath, PartRef, Registries, Slug,
    Starter,
};
use engine::{CATALOGUE_INSERT_ID, CatalogueInsert, Code, Finding, PartRead, PartSource, Session, Severity};
use geom::Shape;
use model::{
    Bounds, ClassCode, Constructive, Container, CutoutDepth, CutoutShape, DrillingSpec, EdgeRef, FastenSpan, Fastening,
    Geometry, Groove, GrooveSpan, Id, ItemId, MachiningAnchor, MachiningParams, Mesh, Milling, PanelNominalSize,
    PanelRect, Placement, Primitive, Project, PropertyValue, RectEdge, SYSTEM_CLASS, ShapeProvider,
};
use units::Length;

fn mm(value: i64) -> Length {
    Length::from_millimetres(value).expect("mm")
}

fn id(value: u64) -> Id {
    Id::new(value).expect("id")
}

fn empty_project() -> Project {
    Project::new(Container::new(id(1), "Root", Placement::IDENTITY, Vec::new())).expect("project")
}

fn catalog() -> Catalogue {
    Starter::new()
        .board("chipboard", 1, "Board 18", "chipboard", mm(18))
        .decor("white")
        .currency(catalog::Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("catalogue")
}

fn size(length: i64, width: i64) -> PanelNominalSize {
    PanelNominalSize::new(mm(length), mm(width)).expect("size")
}

#[derive(Clone)]
struct TestShapes(Arc<std::sync::Mutex<kernel_truck::TruckKernel>>);

impl std::fmt::Debug for TestShapes {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("TestShapes")
    }
}

impl TestShapes {
    fn new() -> Self {
        Self(Arc::new(std::sync::Mutex::new(kernel_truck::TruckKernel::new())))
    }
}

impl ShapeProvider for TestShapes {
    fn handle(&self) -> Arc<dyn ShapeProvider> {
        Arc::new(self.clone())
    }

    fn panel_shape(&self, panel: &model::Panel) -> Option<Shape> {
        mesh::panel_shape(panel, &mut *self.0.lock().ok()?)
    }

    fn panel_shape_with(&self, panel: &model::Panel, cutters: &dyn Fn(ItemId) -> Option<Length>) -> Option<Shape> {
        mesh::panel_shape_with(panel, &mut *self.0.lock().ok()?, cutters)
    }

    fn constructive_shape(&self, constructive: &Constructive) -> Option<Shape> {
        mesh::constructive_shape(constructive, &mut *self.0.lock().ok()?)
    }
}

fn session_with(project: Project) -> Session {
    session_with_catalogue(project, catalog())
}

fn session_with_catalogue(project: Project, catalogue: Catalogue) -> Session {
    Session::with_directory(project, catalogue)
        .with_contact(Arc::new(contact_parry::Parry))
        .with_shapes(Arc::new(TestShapes::new()))
}

fn session_box_only(project: Project, catalogue: Catalogue) -> Session {
    Session::with_directory(project, catalogue).with_contact(Arc::new(contact_parry::Parry))
}

fn hardware_catalogue(item: ItemId, name: &str, path: &str, bounds: Option<Bounds>) -> Catalogue {
    let part = PartRef::new(PartPath::new(path).expect("path"), ContentHash::of_bytes(b"part-v1"), bounds);
    let record = NomenclatureItem::new(
        item,
        KindCode::new(1).expect("kind code"),
        name,
        Slug::new(format!("item-{}", item.serial())).expect("slug"),
        Default::default(),
    )
    .expect("record")
    .with_part(part);
    let kinds = KindRegistry::new([Kind::new(
        KindCode::new(1).expect("kind code"),
        Slug::new("hinge").expect("slug"),
        "Hinge",
        [],
        [],
        [],
    )
    .expect("kind")])
    .expect("kinds");
    Catalogue::new([record], Registries { kinds, ..Registries::default() }).expect("catalogue")
}

#[derive(Debug)]
struct PartMap {
    item: ItemId,
    document: Project,
    hash: ContentHash,
}

impl PartSource for PartMap {
    fn read(&self, item: ItemId, _part: &PartRef) -> PartRead {
        if item == self.item {
            PartRead::Document { document: Box::new(self.document.clone()), hash: self.hash.clone() }
        } else {
            PartRead::Missing
        }
    }
}

/// A part document holding one mesh box `half` millimetres from its centre, centred on its own origin.
fn box_part(half: i64) -> Project {
    let root = Container::new(id(1), "Part", Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).expect("part document");
    let root = project.root().id();
    let mesh = Mesh::cuboid([mm(-half), mm(-half), mm(-half)], [mm(half), mm(half), mm(half)]).expect("box");
    project.add_object(root, "Hinge body", Placement::IDENTITY, Geometry::mesh(mesh)).expect("object");
    project
}

fn findings_with_code(findings: &[Finding], code: Code) -> Vec<&Finding> {
    findings.iter().filter(|finding| finding.code == code).collect()
}

fn assert_location(finding: &Finding) {
    let location = finding.location.as_ref().expect("a geometric finding carries a location");
    assert!(location.depth_mm > 0.0, "depth is positive: {location:?}");
    assert!(!location.points_mm.is_empty(), "contact points are present: {location:?}");
    assert!(location.min_mm.iter().zip(location.max_mm.iter()).all(|(low, high)| high >= low));
}

#[test]
fn touching_panels_report_nothing_and_overlapping_panels_name_both_with_location() {
    let mut project = empty_project();
    let root = project.root().id();
    let touching = project.add_panel(root, "Left", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let beside = Placement::IDENTITY.with_translation(mm(600), Length::ZERO, Length::ZERO).expect("beside");
    let right = project.add_panel(root, "Right", size(600, 400), None, mm(18), beside).expect("panel");
    project
        .set_property(touching, SYSTEM_CLASS, PropertyValue::class("20.02".parse::<ClassCode>().expect("class")))
        .expect("class");
    project
        .set_property(right, SYSTEM_CLASS, PropertyValue::class("20.02".parse::<ClassCode>().expect("class")))
        .expect("class");
    let session = session_with(project);
    assert!(
        session.inspect().is_empty(),
        "a face touch is contact: {:?}",
        session.inspect().iter().map(|f| f.code.id()).collect::<Vec<_>>()
    );

    let mut project = empty_project();
    let root = project.root().id();
    let first = project.add_panel(root, "Left", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let overlap = Placement::IDENTITY.with_translation(mm(590), Length::ZERO, Length::ZERO).expect("overlap");
    let second = project.add_panel(root, "Right", size(600, 400), None, mm(18), overlap).expect("panel");
    project
        .set_property(first, SYSTEM_CLASS, PropertyValue::class("20.02".parse::<ClassCode>().expect("class")))
        .expect("class");
    project
        .set_property(second, SYSTEM_CLASS, PropertyValue::class("20.02".parse::<ClassCode>().expect("class")))
        .expect("class");
    let session = session_with(project);
    let findings = session.inspect();
    let overlap = findings_with_code(&findings, Code::BodyOverlap);
    assert_eq!(
        overlap.len(),
        1,
        "one pair, one finding: {:?}",
        findings.iter().map(|f| f.code.id()).collect::<Vec<_>>()
    );
    let finding = overlap[0];
    assert_eq!(finding.severity, Severity::Error);
    assert!(finding.nodes.contains(&first) && finding.nodes.contains(&second));
    assert!(finding.objects.iter().any(|object| object.name == "Left" && object.class.as_deref() == Some("20.02")));
    assert!(finding.objects.iter().any(|object| object.name == "Right" && object.kind == "panel"));
    assert_location(finding);
    let location = finding.location.as_ref().expect("location");
    assert!(!location.approximate, "the exact box shapes answer the overlap");
    assert!((location.depth_mm - 10.0).abs() < 1e-6, "the boards overlap by 10 mm: {location:?}");
    let wire = finding.wire();
    assert!(wire.get("objects").is_some() && wire.get("location").is_some());
    assert!(wire.get("nodes").is_some(), "existing keys stay");
}

#[test]
fn manual_resize_create_and_insert_land_with_a_warning_and_one_undo_entry() {
    let mut project = empty_project();
    let root = project.root().id();
    let first = project.add_panel(root, "Left", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let mut session = session_with(project);
    let creation = serde_json::json!({
        "parent": root,
        "name": "Right",
        "nominal_size": {"length": 600_000, "width": 400_000},
        "material": "1-1",
        "kind": "shelf",
        "placement": {"translation": [590.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
    });
    let outcome = session.dispatch("panel.create", &creation).expect("create lands over the neighbour");
    let second = outcome.created_id().expect("id");
    assert!(!outcome.warnings().is_empty(), "creation into an overlap warns");
    assert_eq!(session.project().parent_of(second), Some(root));
    assert!(outcome.warnings().iter().all(|warning| warning.severity == Severity::Warning));
    session.undo().expect("one undo removes the created panel");
    assert!(session.project().panel(second).is_none());

    // Resize the first panel into a panel standing beside it: the edit lands with a warning.
    let right = session
        .dispatch(
            "panel.create",
            &serde_json::json!({
                "parent": root,
                "name": "Beside",
                "nominal_size": {"length": 100_000, "width": 400_000},
                "material": "1-1",
                "kind": "shelf",
                "placement": {"translation": [500.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
            }),
        )
        .expect("create beside")
        .created_id()
        .expect("id");
    let _ = right;
    let resize = serde_json::json!({
        "panel": first,
        "nominal_size": {"length": 600_000, "width": 400_000},
    });
    // The first panel is already 600 long and touches the second at x = 500: shrink it first, then grow.
    session.dispatch("panel.resize", &resize).expect("resize");
    let grown = serde_json::json!({
        "panel": first,
        "nominal_size": {"length": 600_000, "width": 400_000},
    });
    let _ = grown;
    let shrink = serde_json::json!({
        "panel": first,
        "nominal_size": {"length": 450_000, "width": 400_000},
    });
    session.dispatch("panel.resize", &shrink).expect("shrink clear");
    let resize_out = serde_json::json!({
        "panel": first,
        "nominal_size": {"length": 560_000, "width": 400_000},
    });
    let outcome = session.dispatch("panel.resize", &resize_out).expect("resize into neighbour lands");
    assert!(!outcome.warnings().is_empty(), "resizing into the neighbour warns");
    assert_eq!(session.project().panel(first).expect("panel").nominal_size().length(), mm(560));

    // catalogue.insert of an unresolved instance with a recorded box over the panel warns and lands.
    let item = ItemId::new(1, 40).expect("item");
    let _ = session;
    let mut session = session_with_catalogue(
        session.project().clone(),
        hardware_catalogue(
            item,
            "Hinge",
            "parts/hinge.z3l",
            Some(Bounds::of_micrometres([-25_000, -25_000, -25_000], [25_000, 25_000, 25_000]).expect("bounds")),
        ),
    );
    let insert = CatalogueInsert {
        parent: root,
        item,
        placement: Placement::IDENTITY.with_translation(mm(25), mm(25), mm(20)).expect("place"),
        on_missing_model: engine::OnMissingModel::Phantom,
        name: Some("Hinge".to_owned()),
        contact_planes: None,
        contact_host: None,
    };
    let outcome =
        session.dispatch(CATALOGUE_INSERT_ID, &serde_json::to_value(insert).expect("json")).expect("insertion lands");
    assert!(!outcome.warnings().is_empty(), "the recorded box over the panel warns");
    assert!(outcome.warnings()[0].location.as_ref().is_some_and(|l| l.approximate));
}

#[test]
fn hardware_in_an_unmachined_panel_warns_and_a_declared_cutout_permits_it() {
    let item = ItemId::new(1, 60).expect("item");
    let hash = ContentHash::of_bytes(b"part-v1");
    let catalogue = hardware_catalogue(item, "Hinge", "parts/hinge.z3l", None);
    let source = Arc::new(PartMap { item, document: box_part(25), hash: hash.clone() });

    let mut project = empty_project();
    let root = project.root().id();
    let panel = project.add_panel(root, "Side", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let at = Placement::IDENTITY.with_translation(mm(300), mm(200), mm(9)).expect("place");
    let instance = project.add_instance(root, "Hinge", item, at, None).expect("instance");
    let session = session_with_catalogue(project, catalogue.clone()).with_parts(source.clone());
    let mut session = session;
    session.resolve_instances();
    let findings = session.inspect();
    let inside = findings_with_code(&findings, Code::HardwareInsidePanel);
    assert_eq!(
        inside.len(),
        1,
        "hardware in solid panel: {:?}",
        findings.iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
    );
    assert!(inside[0].nodes.contains(&panel) && inside[0].nodes.contains(&instance));
    assert!(inside[0].objects.iter().any(|object| object.kind == "instance"));
    assert_location(inside[0]);

    // The same body inside a declared through cutout of the panel is legal.
    let mut project = empty_project();
    let root = project.root().id();
    let panel = project.add_panel(root, "Worktop", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let rect = PanelRect::new(mm(200), mm(100), mm(200), mm(200)).expect("rect");
    project.add_cutout(panel, CutoutShape::Rectangle(rect), CutoutDepth::Through, model::FaceSide::A).expect("cutout");
    project.add_instance(root, "Sink", item, at, None).expect("instance");
    let mut session = session_with_catalogue(project, catalogue).with_parts(source);
    session.resolve_instances();
    let findings = session.inspect();
    assert!(
        findings_with_code(&findings, Code::HardwareInsidePanel).is_empty(),
        "a declared cutout permits the body: {:?}",
        findings.iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
    );
}

#[test]
fn a_hardware_body_inside_a_derived_bore_is_permitted() {
    let item = ItemId::new(1, 61).expect("item");
    let hash = ContentHash::of_bytes(b"part-v1");
    let catalogue = hardware_catalogue(item, "Screw", "parts/screw.z3l", None);
    let mut part = Project::new(Container::new(id(1), "Part", Placement::IDENTITY, Vec::new())).expect("part");
    let root = part.root().id();
    let mesh = Mesh::cuboid([mm(-3), mm(-3), mm(-3)], [mm(3), mm(3), mm(3)]).expect("cube");
    part.add_object(
        root,
        "Screw head",
        Placement::IDENTITY.with_translation(mm(300), mm(200), mm(9)).expect("place"),
        Geometry::mesh(mesh),
    )
    .expect("object");
    let bore = model::Bore::new(mm(8), model::BoreDepth::Through).expect("bore");
    let spec = model::DrillingSpec::new(None, Some(bore), mm(100), true).expect("spec");
    let line_place = Placement::IDENTITY.with_translation(mm(300), mm(200), mm(-20)).expect("place");
    part.add_drilling(root, "Bore", line_place, spec).expect("drilling");
    let source = Arc::new(PartMap { item, document: part, hash });

    let mut project = empty_project();
    let root = project.root().id();
    let _panel = project.add_panel(root, "Side", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    project.add_instance(root, "Screw", item, Placement::IDENTITY, None).expect("instance");
    let mut session = session_with_catalogue(project, catalogue).with_parts(source);
    session.resolve_instances();
    let findings = session.inspect();
    assert!(
        findings_with_code(&findings, Code::HardwareInsidePanel).is_empty(),
        "the derived bore permits the body: {:?}",
        findings.iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
    );
}

#[test]
fn two_overlapping_hardware_instances_are_a_hardware_overlap() {
    let item = ItemId::new(1, 62).expect("item");
    let hash = ContentHash::of_bytes(b"part-v1");
    let catalogue = hardware_catalogue(item, "Hinge", "parts/hinge.z3l", None);
    let source = Arc::new(PartMap { item, document: box_part(25), hash });
    let mut project = empty_project();
    let root = project.root().id();
    let at = Placement::IDENTITY.with_translation(mm(200), mm(200), mm(200)).expect("place");
    let first = project.add_instance(root, "Hinge A", item, at, None).expect("instance");
    let second = project.add_instance(root, "Hinge B", item, at, None).expect("instance");
    let mut session = session_with_catalogue(project, catalogue).with_parts(source);
    session.resolve_instances();
    let findings = session.inspect();
    let overlaps = findings_with_code(&findings, Code::HardwareOverlap);
    assert_eq!(
        overlaps.len(),
        1,
        "two hardware bodies collide: {:?}",
        findings.iter().map(|f| f.code.id()).collect::<Vec<_>>()
    );
    assert!(overlaps[0].nodes.contains(&first) && overlaps[0].nodes.contains(&second));
    assert_location(overlaps[0]);
}

#[test]
fn a_tool_marked_body_is_exempt_and_unresolved_geometry_is_marked_approximate() {
    let mut project = empty_project();
    let root = project.root().id();
    let _panel = project.add_panel(root, "Board", size(400, 300), None, mm(18), Placement::IDENTITY).expect("panel");
    let cutter = project
        .add_object(
            root,
            "Cutter",
            Placement::IDENTITY.with_translation(mm(200), mm(150), mm(9)).expect("place"),
            Geometry::mesh(Mesh::cuboid([mm(-20); 3], [mm(20); 3]).expect("cube")),
        )
        .expect("cutter");
    project.set_object_tool(cutter, true).expect("mark tool");
    let session = session_with(project);
    assert!(findings_with_code(&session.inspect(), Code::BodyOverlap).is_empty(), "a tool passes through a body");

    // An unresolved instance falls back to its recorded box and marks the location approximate.
    let item = ItemId::new(1, 63).expect("item");
    let catalogue = hardware_catalogue(
        item,
        "Missing hinge",
        "parts/missing.z3l",
        Some(Bounds::of_micrometres([-25_000; 3], [25_000; 3]).expect("bounds")),
    );
    let mut project = empty_project();
    let root = project.root().id();
    project.add_panel(root, "Board", size(400, 300), None, mm(18), Placement::IDENTITY).expect("panel");
    project
        .add_instance(
            root,
            "Ghost hinge",
            item,
            Placement::IDENTITY.with_translation(mm(100), mm(100), mm(9)).expect("place"),
            Some(Bounds::of_micrometres([-25_000; 3], [25_000; 3]).expect("bounds")),
        )
        .expect("instance");
    let session = session_with_catalogue(project, catalogue);
    let findings = session.inspect();
    let inside = findings_with_code(&findings, Code::HardwareInsidePanel);
    assert_eq!(inside.len(), 1, "the coarse box still warns");
    assert!(inside[0].location.as_ref().is_some_and(|location| location.approximate));
}

#[test]
fn convex_mesh_constructive_and_cutout_panel_shapes_are_measured_by_the_provider() {
    let mut project = empty_project();
    let root = project.root().id();
    let panel = project.add_panel(root, "Worktop", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let rect = PanelRect::new(mm(200), mm(100), mm(200), mm(200)).expect("rect");
    project.add_cutout(panel, CutoutShape::Rectangle(rect), CutoutDepth::Through, model::FaceSide::A).expect("cutout");
    // A ball through the cutout is legal; a ball over the solid part is an overlap.
    let ball = Primitive::sphere(mm(25), 24, 12).expect("ball");
    let through = project
        .add_object(
            root,
            "Ball through",
            Placement::IDENTITY.with_translation(mm(300), mm(200), mm(9)).expect("place"),
            Geometry::Primitive(ball.clone()),
        )
        .expect("ball");
    let session = session_with(project.clone());
    let findings = session.inspect();
    assert!(
        !findings.iter().any(|finding| finding.code == Code::BodyOverlap && finding.nodes.contains(&through)),
        "a ball through a cutout is no overlap: {:?}",
        findings.iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
    );

    // A constructive extrusion overlapping the solid part and a concave mesh cabinet both answer.
    let contour =
        model::Contour::from_polygon(vec![[mm(0), mm(0)], [mm(80), mm(0)], [mm(80), mm(80)], [mm(0), mm(80)]])
            .expect("ring");
    let solid = Constructive::extrude(contour.into(), mm(60)).expect("body");
    let body = project
        .add_object(
            root,
            "Body",
            Placement::IDENTITY.with_translation(mm(0), mm(0), mm(0)).expect("place"),
            Geometry::Constructive(solid),
        )
        .expect("body");
    let mesh = Mesh::cuboid([mm(-40), mm(-40), mm(-40)], [mm(40), mm(40), mm(40)]).expect("cube");
    let baked = project
        .add_object(
            root,
            "Baked",
            Placement::IDENTITY.with_translation(mm(40), mm(40), mm(9)).expect("place"),
            Geometry::mesh(mesh),
        )
        .expect("baked");
    let session = session_with(project);
    let findings = session.inspect();
    let codes: Vec<&str> = findings.iter().map(|finding| finding.code.id()).collect();
    assert!(
        findings.iter().any(|finding| finding.code == Code::BodyOverlap && finding.nodes.contains(&body)),
        "the constructive body overlaps the panel: {codes:?}"
    );
    assert!(
        findings.iter().any(|finding| finding.code == Code::BodyOverlap && finding.nodes.contains(&baked)),
        "the baked mesh body overlaps the panel: {codes:?}"
    );
}

#[test]
fn a_hardware_body_inside_a_declared_groove_or_milling_is_permitted_even_on_a_box_fallback() {
    let item = ItemId::new(1, 64).expect("item");
    let hash = ContentHash::of_bytes(b"part-v1");
    let catalogue = hardware_catalogue(item, "Pin", "parts/pin.z3l", None);
    let mesh = Mesh::cuboid([mm(-2); 3], [mm(2); 3]).expect("cube");

    let part = Project::new(Container::new(id(1), "Part", Placement::IDENTITY, Vec::new())).expect("part");

    // Groove along the bottom end: inward +Y 0..8, across thickness 5..9.
    let mut project = empty_project();
    let root_id = project.root().id();
    let panel = project.add_panel(root_id, "Side", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let groove = Groove::new(mm(4), mm(8), mm(5), GrooveSpan::Through);
    project
        .add_machining(
            panel,
            MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Bottom.id() }),
            MachiningParams::Groove(groove),
        )
        .expect("groove");
    let mut slot_part = part.clone();
    let slot_root = slot_part.root().id();
    slot_part
        .add_object(
            slot_root,
            "Pin",
            Placement::IDENTITY.with_translation(mm(300), mm(3), mm(7)).expect("place"),
            Geometry::mesh(mesh.clone()),
        )
        .expect("pin");
    let slot_source = Arc::new(PartMap { item, document: slot_part, hash: hash.clone() });
    project.add_instance(root_id, "Pin", item, Placement::IDENTITY, None).expect("instance");
    let session = session_box_only(project, catalogue.clone()).with_parts(slot_source);
    let findings = session.inspect();
    assert!(
        findings_with_code(&findings, Code::HardwareInsidePanel).is_empty(),
        "the declared groove permits the body even when the panel falls back to its box: {:?}",
        findings.iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
    );

    // Milling along the outline: a 20 mm cutter at offset 0 removes a 10 mm band in from the outline.
    let cutter = ItemId::new(1, 201).expect("cutter");
    let mill_catalogue = Starter::new()
        .board("chipboard", 1, "Board 18", "chipboard", mm(18))
        .decor("white")
        .router(201, "20 mm bit", mm(20), mm(20))
        .fastener(65, "Pin", mm(10), mm(4), "none")
        .part(PartRef::new(PartPath::new("parts/pin.z3l").expect("path"), hash.clone(), None))
        .currency(catalog::Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("catalogue");
    let milled_item = ItemId::new(1, 65).expect("item");
    let mut mill_project = empty_project();
    let mill_root = mill_project.root().id();
    let milled =
        mill_project.add_panel(mill_root, "Top", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    mill_project
        .add_machining(
            milled,
            MachiningAnchor::face(model::FaceSide::A),
            MachiningParams::Milling(Milling::new(cutter, Length::ZERO)),
        )
        .expect("milling");
    let mut mill_part = part;
    let mill_part_root = mill_part.root().id();
    mill_part
        .add_object(
            mill_part_root,
            "Pin",
            Placement::IDENTITY.with_translation(mm(4), mm(200), mm(9)).expect("place"),
            Geometry::mesh(mesh),
        )
        .expect("pin");
    let mill_source = Arc::new(PartMap { item: milled_item, document: mill_part, hash });
    mill_project.add_instance(mill_root, "Pin", milled_item, Placement::IDENTITY, None).expect("instance");
    let session = session_box_only(mill_project, mill_catalogue).with_parts(mill_source);
    let findings = session.inspect();
    assert!(
        findings_with_code(&findings, Code::HardwareInsidePanel).is_empty(),
        "the declared milling band permits the body: {:?}",
        findings.iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
    );
}

/// A starter directory with one fastener record and the rule its run is laid by.
fn fastener_catalogue(fastener: ItemId, hash: &ContentHash) -> Catalogue {
    use catalog::{AxisDomain, AxisKey, AxisType, RuleCell, RuleField, RuleOwner, RuleTable, RuleTableParts};
    let length = |value: i64| Length::from_micrometres(value * 1_000);
    let key = |text: &str| Slug::new(text).expect("slug");
    let mut cells = Vec::new();
    for thickness in [12, 14, 16, 18, 20, 22] {
        cells.push(RuleCell::new(
            [AxisKey::point(catalog::AxisValue::Length(length(thickness)))],
            [
                (
                    key("pattern"),
                    catalog::RuleValue::Positions(catalog::Pattern::new(
                        length(32),
                        length(37),
                        length(32),
                        catalog::PatternCount::Fit,
                    )),
                ),
                (key("min-wall"), catalog::RuleValue::Length(length(4))),
                (key("engagement"), catalog::RuleValue::Length(length(12))),
            ],
        ));
    }
    let table = RuleTable::new(RuleTableParts {
        id: key("side-panel-runs"),
        label: "A side panel row".to_owned(),
        family: catalog::RuleFamily::Fastener,
        rule: key("side-panel-runs"),
        owner: RuleOwner::Standard,
        axes: vec![catalog::RuleAxis::of(
            key("thickness"),
            AxisType::Length,
            AxisDomain::Steps {
                min: length(12).micrometres(),
                max: length(22).micrometres(),
                step: length(2).micrometres(),
            },
        )],
        fields: vec![
            RuleField::new(key("pattern"), catalog::FieldType::Positions, true),
            RuleField::new(key("min-wall"), catalog::FieldType::Length, true),
            RuleField::new(key("engagement"), catalog::FieldType::Length, true),
        ],
        cells,
    })
    .expect("table");
    let part = PartRef::new(PartPath::new("parts/dowel.z3l").expect("path"), hash.clone(), None);
    Starter::new()
        .board("chipboard", 1, "Board 18", "chipboard", mm(18))
        .decor("white")
        .fastener(fastener.serial(), "Dowel", mm(40), mm(8), "side-panel-runs")
        .part(part)
        .currency(catalog::Currency::new("RUB", 100).ok())
        .catalogue()
        .expect("catalogue")
        .with_rules([table])
        .expect("rules")
}

#[test]
fn two_fasteners_at_one_place_are_a_hardware_overlap() {
    let item = ItemId::new(1, 70).expect("item");
    let hash = ContentHash::of_bytes(b"part-v1");
    let catalogue = fastener_catalogue(item, &hash);
    let mut part = Project::new(Container::new(id(1), "Part", Placement::IDENTITY, Vec::new())).expect("part");
    let root = part.root().id();
    let mesh = Mesh::cuboid([mm(-6); 3], [mm(6); 3]).expect("cube");
    part.add_object(root, "Dowel body", Placement::IDENTITY, Geometry::mesh(mesh)).expect("object");
    let bore = model::Bore::new(mm(8), model::BoreDepth::Through).expect("bore");
    let spec = DrillingSpec::new(None, Some(bore), mm(50), true).expect("spec");
    part.add_drilling(root, "Line", Placement::IDENTITY, spec).expect("line");
    let source = Arc::new(PartMap { item, document: part, hash });

    let mut project = empty_project();
    let root = project.root().id();
    let first = project.add_panel(root, "Board A", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let second = project.add_panel(root, "Board B", size(600, 400), None, mm(18), Placement::IDENTITY).expect("panel");
    let anchor = MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Bottom.id() });
    for panel in [first, second] {
        project
            .add_machining(panel, anchor, MachiningParams::Fasten(Fastening::new(item, FastenSpan::Whole)))
            .expect("fastening row");
    }
    let mut session = session_with_catalogue(project, catalogue).with_parts(source);
    session.resolve_instances();
    let findings = session.inspect();
    let overlaps = findings_with_code(&findings, Code::HardwareOverlap);
    assert!(
        !overlaps.is_empty(),
        "two fasteners at one place collide: {:?}",
        findings.iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
    );
}

#[test]
fn a_hall_of_two_hundred_fifty_panels_is_broad_phased_and_reports_only_the_real_pair() {
    let mut project = empty_project();
    let root = project.root().id();
    for index in 0..250 {
        let at = Placement::IDENTITY.with_translation(mm(index * 700), Length::ZERO, Length::ZERO).expect("place");
        project.add_panel(root, format!("Board {index}"), size(600, 400), None, mm(18), at).expect("panel");
    }
    let extra = Placement::IDENTITY.with_translation(mm(10), Length::ZERO, Length::ZERO).expect("place");
    let extra_id = project.add_panel(root, "Overlap", size(600, 400), None, mm(18), extra).expect("panel");
    let session = session_box_only(project, catalog());
    let findings = session.inspect();
    let overlaps = findings_with_code(&findings, Code::BodyOverlap);
    assert_eq!(overlaps.len(), 1, "one neighbouring pair overlaps: {:?}", overlaps.len());
    assert!(overlaps[0].nodes.contains(&extra_id), "the extra board is named");
    assert_location(overlaps[0]);
}
