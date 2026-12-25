//! A Basis-Mebelshchik hardware document converted into our own part document.
//!
//! A catalogue record's part document is our scene file, not the supplier's container
//! (`docs/domain/nomenclature.md` §8): the foreign format is read by `crates/import`, planned into
//! the nodes our model knows, and written back as a scene file the editor, the part reader and
//! `project::parse_part` all agree on. Nothing foreign is copied into a package.
//!
//! The conversion follows the same plan the editor's import applies, but it writes straight into a
//! fresh [`Project`] without a session, a selection or a window: a hardware set is thousands of
//! documents and each one is a small piece of furniture.

use std::path::Path;

use geom::{DQuat, DVec3};
use import::plan::{Planned, PlannedEdge, PlannedKind, PlannedMachining, PlannedSolid, StepShape};
use model::{
    Boolean, BooleanTool, ClassCode, Constructive, ContourSegmentId, Cutout, CutoutDepth, CutoutShape, DrillingSpec,
    EdgeBevel, EdgeRef, FaceSide, FrameAnchor, Geometry, Id, MachiningAnchor, MachiningParams, Mesh, MeshAsset,
    Path as ModelPath, Placement, Primitive, PrimitiveShape, Project, SYSTEM_CLASS, ToolBody,
};
use units::Length;

/// Converts one read Basis document into the bytes of our part scene file.
///
/// `fallback` names the root when the document states no name of its own (the file stem, as the
/// editor's import names it). A document that plans nothing still becomes a valid empty root
/// document, so a record with a supplied model never points at a file that cannot be read.
pub(crate) fn convert_basis_part(document: &import::basis::Document, fallback: &str) -> Result<Vec<u8>, String> {
    let plan = document.plan().map_err(|error| error.to_string())?;
    let root_name = document.header().name().split('\r').next().unwrap_or("").trim();
    let root_name = if root_name.is_empty() { fallback } else { root_name };
    let root_id = Id::new(1).ok_or_else(|| "a document id cannot be zero".to_owned())?;
    let root = model::Container::new(root_id, root_name, Placement::IDENTITY, Vec::new());
    let mut project = Project::new(root).map_err(|error| error.to_string())?;
    let root = project.root().id();
    let mut ids: Vec<Option<Id>> = vec![None; plan.nodes().len()];
    for (index, node) in plan.nodes().iter().enumerate() {
        let parent = node.parent.and_then(|parent| ids.get(parent).copied().flatten()).unwrap_or(root);
        let name = node.resolved_name(fallback);
        let id = create_node(&mut project, parent, name, node)?;
        if let Some(id) = id
            && let Some(class) = node.class
            && !matches!(node.kind, PlannedKind::Product { .. })
        {
            project
                .set_property(id, SYSTEM_CLASS, model::PropertyValue::class(class))
                .map_err(|error| error.to_string())?;
        }
        if let Some(slot) = ids.get_mut(index) {
            *slot = id;
        }
    }
    project::check_part(&project, Path::new("part.z3l")).map_err(|error| error.to_string())?;
    project::SceneFile::new(project).to_bytes().map_err(|error| error.to_string())
}

/// Creates one planned node directly in the project.
fn create_node(project: &mut Project, parent: Id, name: String, node: &Planned) -> Result<Option<Id>, String> {
    let id = match &node.kind {
        PlannedKind::Product { envelope } => {
            let class = node.class.unwrap_or(ClassCode::GENERAL_PRODUCT);
            project
                .add_product(parent, name, class, envelope.clone(), node.placement)
                .map_err(|error| error.to_string())?
        }
        PlannedKind::Component => {
            project.add_component(parent, name, node.placement).map_err(|error| error.to_string())?
        }
        PlannedKind::Body { mesh, .. } => project
            .add_object(parent, name, node.placement, Geometry::mesh(mesh.clone()))
            .map_err(|error| error.to_string())?,
        PlannedKind::Primitive { solid } => create_primitive(project, parent, name, node.placement, *solid)?,
        PlannedKind::Panel { outline, size, thickness, holes, machining, decor_direction, bend, .. } => {
            let panel = match outline {
                Some(outline) => project
                    .add_panel_with_outline(parent, name, *size, outline.clone(), &[], None, *thickness, node.placement)
                    .map_err(|error| error.to_string())?,
                None => project
                    .add_panel(parent, name, *size, None, *thickness, node.placement)
                    .map_err(|error| error.to_string())?,
            };
            if let Some(bend) = bend {
                project.set_panel_bend(panel, *bend).map_err(|error| error.to_string())?;
            }
            for hole in holes {
                project
                    .add_machining(
                        panel,
                        MachiningAnchor::Face { side: FaceSide::A },
                        MachiningParams::Cutout(Cutout::new(CutoutShape::Contour(hole.clone()), CutoutDepth::Through)),
                    )
                    .map_err(|error| error.to_string())?;
            }
            for operation in machining {
                add_machining(project, panel, operation)?;
            }
            if let Some(direction) = decor_direction {
                project.set_node_decor_direction(panel, Some(*direction)).map_err(|error| error.to_string())?;
            }
            panel
        }
        PlannedKind::Drilling { spec, drill_mode, .. } => {
            let id = project
                .add_drilling(parent, name, node.placement, copy_spec(spec))
                .map_err(|error| error.to_string())?;
            if let Some(mode) = drill_mode {
                project
                    .set_property(id, "basis.drill_mode", model::PropertyValue::Integer { value: *mode })
                    .map_err(|error| error.to_string())?;
            }
            id
        }
        PlannedKind::Guide { from, to } => {
            let Some((path, placement)) = guide_path(*from, *to) else {
                return Ok(None);
            };
            project.add_object(parent, name, placement, Geometry::Path(path)).map_err(|error| error.to_string())?
        }
        PlannedKind::Constructive { profile, steps, .. } => {
            let body = constructive(profile, steps)?;
            project
                .add_object(parent, name, node.placement, Geometry::Constructive(body))
                .map_err(|error| error.to_string())?
        }
        PlannedKind::Profile { member } => project
            .add_object(parent, name, node.placement, Geometry::Profile(member.clone()))
            .map_err(|error| error.to_string())?,
    };
    Ok(Some(id))
}

/// The drilling spec copied into the document's own value.
fn copy_spec(spec: &DrillingSpec) -> DrillingSpec {
    DrillingSpec { near: spec.near, far: spec.far, length: spec.length, drilled: spec.drilled }
}

/// Creates a measured primitive: a cuboid is the constructive box a maker draws, a ball or a cone
/// keeps its parameters.
fn create_primitive(
    project: &mut Project,
    parent: Id,
    name: String,
    placement: Placement,
    solid: PlannedSolid,
) -> Result<Id, String> {
    match solid {
        PlannedSolid::Cuboid { width, depth, height } => {
            let path = ModelPath::rectangle([Length::ZERO, Length::ZERO], [width, depth])
                .map_err(|error| error.to_string())?;
            let rebased = model::rebase_origin_at(path, placement, FrameAnchor::CreationOrigin)
                .map_err(|error| error.to_string())?;
            let body = Constructive::extrude(rebased.content, height).map_err(|error| error.to_string())?;
            project
                .add_object(parent, name, rebased.placement, Geometry::Constructive(body))
                .map_err(|error| error.to_string())
        }
        PlannedSolid::Sphere { radius } => {
            let sphere = model::Sphere::new(radius, model::DEFAULT_SEGMENTS, model::DEFAULT_BANDS)
                .map_err(|error| error.to_string())?;
            add_primitive(project, parent, name, placement, PrimitiveShape::Sphere(sphere))
        }
        PlannedSolid::Cone { base_radius, top_radius, height } => {
            let cone = model::Cone::new(base_radius, top_radius, height, model::DEFAULT_SEGMENTS)
                .map_err(|error| error.to_string())?;
            add_primitive(project, parent, name, placement, PrimitiveShape::Cone(cone))
        }
    }
}

fn add_primitive(
    project: &mut Project,
    parent: Id,
    name: String,
    placement: Placement,
    shape: PrimitiveShape,
) -> Result<Id, String> {
    let primitive = Primitive::from_shape(shape);
    project.add_object(parent, name, placement, Geometry::Primitive(primitive)).map_err(|error| error.to_string())
}

/// Adds one planned machining operation to a panel.
fn add_machining(project: &mut Project, panel: Id, operation: &PlannedMachining) -> Result<(), String> {
    use PlannedMachining::{EndBevel, EndGroove, FaceChannel};
    match operation {
        EndGroove { edge, width, depth, offset, span } => {
            let Some(edge) = edge_ref(*edge) else { return Ok(()) };
            project
                .add_machining(
                    panel,
                    MachiningAnchor::edge(edge),
                    MachiningParams::Groove(model::Groove::new(*width, *depth, *offset, *span)),
                )
                .map_err(|error| error.to_string())?;
        }
        FaceChannel { ring, depth, side } => {
            project
                .add_machining(
                    panel,
                    MachiningAnchor::face(*side),
                    MachiningParams::Cutout(Cutout::new(
                        CutoutShape::Contour(ring.clone()),
                        CutoutDepth::Blind { depth: *depth },
                    )),
                )
                .map_err(|error| error.to_string())?;
        }
        EndBevel { edge, angle } => {
            let Some(edge) = edge_ref(*edge) else { return Ok(()) };
            let bevel = EdgeBevel::new(edge, *angle).map_err(|error| error.to_string())?;
            project.set_panel_bevel(panel, bevel).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

/// The end an imported operation names, as the document names it.
fn edge_ref(edge: PlannedEdge) -> Option<EdgeRef> {
    match edge {
        PlannedEdge::End(edge) => Some(EdgeRef::Rect { edge }),
        PlannedEdge::Segment(position) => {
            let id = u32::try_from(position).ok()?.checked_add(1)?;
            Some(EdgeRef::Ring { segment: ContourSegmentId::new(id)? })
        }
    }
}

/// Builds a constructive body from the profile and the steps the file states.
fn constructive(profile: &import::plan::Swept, steps: &[import::plan::Step]) -> Result<Constructive, String> {
    let swept = |path: &model::Contour, holes: &[model::Contour], height: Length| -> Result<Constructive, String> {
        Constructive::extrude_profile(path.clone().into(), holes.iter().cloned().map(ModelPath::from).collect(), height)
            .map_err(|error| error.to_string())
    };
    let mut body = swept(&profile.path, &profile.holes, profile.height)?;
    for step in steps {
        let shape = match &step.shape {
            StepShape::Swept(sweep) => ToolBody::Constructive(swept(&sweep.path, &sweep.holes, sweep.height)?),
            StepShape::Mesh(mesh) => {
                let mesh =
                    Mesh::new(mesh.positions().to_vec(), mesh.faces().to_vec()).map_err(|error| error.to_string())?;
                ToolBody::Mesh(MeshAsset::new(mesh))
            }
        };
        let tool = BooleanTool::new(step.name.clone(), shape, step.placement).map_err(|error| error.to_string())?;
        body.push_boolean(Boolean::new(step.op, tool)).map_err(|error| error.to_string())?;
    }
    Ok(body)
}

/// A guide line as an open path object, the way the editor's import creates one.
fn guide_path(from: [f64; 3], to: [f64; 3]) -> Option<(ModelPath, Placement)> {
    let from = DVec3::new(from[0], from[1], from[2]);
    let to = DVec3::new(to[0], to[1], to[2]);
    let direction = to - from;
    let length = direction.length();
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let rotation = DQuat::from_rotation_arc(DVec3::X, direction.normalize());
    let placement = Placement::new(from, rotation).ok()?;
    let before = Length::from_micrometres((length * 1_000.0).round() as i64);
    let path = ModelPath::polyline(vec![[Length::ZERO, Length::ZERO], [before, Length::ZERO]], false).ok()?;
    Some((path, placement))
}
