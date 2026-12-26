//! The geometric interference pass: panels, bodies, hardware instances and fasteners measured by the
//! same contact/shape port the editor's move rule uses, with no second collision engine (U249).
//!
//! One pass builds the placed bodies, broad-phases their world boxes, asks the contact port for each
//! candidate pair's penetration and location detail, and turns a real overlap into a finding. A
//! pair that merely touches shares no depth beyond the document's rounding and is silent. A hardware
//! body inside a panel is silent when a declared cutout, groove, milling, derived bore or contact
//! cutline removes that volume; a tool-marked body passes through everything. A body whose own
//! surface could not be built falls back to its world box and the finding's location carries
//! `approximate: true`.
//!
//! Changes when: a new body kind is measured, the allowance rule changes, or a finding code is added.

use std::collections::HashSet;

use catalog::Catalogue;
use geom::{Contact, ContactDetail, DVec2, DVec3, MAX_CONTACT_POINTS, Pose, Segment, Shape, Shared};
use model::{
    ClassCode, CutoutDepth, CutoutShape, DrillingAt, FaceSide, Geometry, GrooveSpan, Hole, Id, ItemId, MachiningParams,
    Node, NodeQuery, Panel, PanelGeometry, Placement, Project, SegmentSource, ShapeProvider,
};
use text::Message;
use units::Length;

use crate::inspect::{Code, Finding, FindingLocation, FindingObject, Severity, finish_findings};
use crate::parts::{FasteningPart, MAX_PART_DEPTH, Resolve};

/// The document's own rounding, in millimetres: a pair sunk no deeper is contact.
const CONTACT_MM: f64 = 0.001;

/// Slack on declared machining when testing whether a contact point lies inside it, in millimetres.
const ALLOW_TOLERANCE_MM: f64 = 0.05;

/// The severity a finding list is being built for: the scene inspection (errors) or a command
/// outcome (non-blocking warnings).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeverityMode {
    /// The inspector reports a real impossible build as an error.
    Inspect,
    /// A manual edit lands and reports what it caused as a warning.
    Warning,
}

impl SeverityMode {
    const fn severity(self) -> Severity {
        match self {
            Self::Inspect => Severity::Error,
            Self::Warning => Severity::Warning,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Panel,
    Object,
    Hardware,
    Fastener,
    Shell,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Node(Id),
    Instance(Id),
    Fastener(Id, usize),
}

struct Body {
    owner: Id,
    group: Group,
    role: Role,
    name: String,
    class: Option<String>,
    kind: &'static str,
    box_: (DVec3, DVec3),
    solid: Option<Shared>,
    approximate: bool,
    is_tool: bool,
    coarse_unreliable: bool,
    panel_rules: Option<PanelRules>,
}

struct PanelRules {
    holes: Vec<Hole>,
    geometry: Option<PanelGeometry>,
}

fn class_text(class: Option<ClassCode>) -> Option<String> {
    class.filter(|code| *code != ClassCode::UNCLASSIFIED).map(|code| code.to_string())
}

fn world_corners(world: Placement, min: DVec3, max: DVec3) -> [(DVec3, DVec3); 1] {
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let point = world.transform_point(DVec3::new(x, y, z));
                if point.is_finite() {
                    low = low.min(point);
                    high = high.max(point);
                }
            }
        }
    }
    [(low, high)]
}

fn world_box(world: Placement, min: DVec3, max: DVec3) -> Option<(DVec3, DVec3)> {
    let [(low, high)] = world_corners(world, min, max);
    (low.is_finite() && high.is_finite() && (0..3).all(|axis| high[axis] >= low[axis])).then_some((low, high))
}

fn box_shape(min: DVec3, max: DVec3) -> Option<Shape> {
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    let mut points = Vec::with_capacity(8);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                points.push(DVec3::new(x, y, z));
            }
        }
    }
    Shape::convex(points).ok()
}

fn boxes_share(a: (DVec3, DVec3), b: (DVec3, DVec3)) -> bool {
    (0..3).all(|axis| a.1[axis].min(b.1[axis]) - a.0[axis].max(b.0[axis]) > CONTACT_MM)
}

fn box_detail(a: (DVec3, DVec3), b: (DVec3, DVec3)) -> Option<ContactDetail> {
    let bounds_min = a.0.max(b.0);
    let bounds_max = a.1.min(b.1);
    let mut least = f64::INFINITY;
    let mut normal = DVec3::X;
    for axis in 0..3 {
        let depth = bounds_max[axis] - bounds_min[axis];
        if !depth.is_finite() || depth <= CONTACT_MM {
            return None;
        }
        if depth < least {
            least = depth;
            let way = if b.0[axis] + b.1[axis] >= a.0[axis] + a.1[axis] { 1.0 } else { -1.0 };
            normal = match axis {
                0 => DVec3::new(way, 0.0, 0.0),
                1 => DVec3::new(0.0, way, 0.0),
                _ => DVec3::new(0.0, 0.0, way),
            };
        }
    }
    if !least.is_finite() || least <= CONTACT_MM {
        return None;
    }
    let center = (bounds_min + bounds_max) / 2.0;
    Some(ContactDetail { bounds_min, bounds_max, center, depth_mm: least, normal, points: vec![center] })
}

fn pair_detail(a: &Body, b: &Body) -> Option<(ContactDetail, bool)> {
    match (a.solid.as_ref(), b.solid.as_ref()) {
        (Some(sa), Some(sb)) => {
            if let Some(detail) = sa.contact_detail(&**sb) {
                return (detail.depth_mm > CONTACT_MM).then_some((detail, a.approximate || b.approximate));
            }
            let detail = sa.penetration(&**sb).and_then(|penetration| {
                let mut detail = box_detail(a.box_, b.box_)?;
                detail.depth_mm = penetration.depth_mm;
                detail.normal = penetration.normal;
                Some(detail)
            })?;
            (detail.depth_mm > CONTACT_MM).then_some((detail, a.approximate || b.approximate))
        }
        _ => {
            let detail = box_detail(a.box_, b.box_)?;
            Some((detail, true))
        }
    }
}

fn approximate_for_panel(panel: &Panel, shape: &Option<Shape>) -> bool {
    let plain = !panel.is_contour()
        && !panel.has_contour_features()
        && panel.machining().is_empty()
        && panel.bevels().is_empty()
        && panel.edge_profiles().is_empty()
        && panel.bend().is_none()
        && panel.trims() == model::PanelTrims::ZERO
        && !panel.has_banding();
    !plain && !matches!(shape, Some(Shape::Mesh { .. }))
}

fn approximate_for_geometry(geometry: &Geometry, shape: &Option<Shape>) -> bool {
    match geometry {
        Geometry::Constructive(_) => !matches!(shape, Some(Shape::Mesh { .. })),
        Geometry::Mesh(asset) => {
            let mesh = asset.as_mesh();
            let positions = mesh.positions().len();
            let triangles: usize = mesh.faces().iter().map(|face| face.len().saturating_sub(2)).sum();
            positions > geom::MAX_MESH_VERTICES || triangles > geom::MAX_MESH_TRIANGLES
        }
        Geometry::Primitive(_) => shape.is_none(),
        Geometry::Path(_) | Geometry::Contours(_) | Geometry::Profile(_) => true,
    }
}

fn prepare_shape(contact: &dyn Contact, shape: Option<Shape>, world: Placement) -> Option<Shared> {
    let shape = shape?;
    contact.prepare(&shape, Pose::new(world.translation(), world.rotation()))
}

fn panel_rules(project: &Project, catalogue: &Catalogue, panel_id: Id, lines: &[DrillingAt]) -> Option<PanelRules> {
    let panel = project.panel(panel_id)?;
    let thickness = panel
        .material()
        .and_then(|material| catalogue.board(material))
        .map_or_else(|| panel.last_known_thickness(), |board| board.thickness);
    let geometry = panel.geometry(thickness).or_else(|_| panel.geometry_with_fallbacks()).ok();
    let holes = geometry
        .as_ref()
        .and_then(|geometry| project.holes_with(panel_id, geometry, lines).ok())
        .map(|derived| derived.holes().to_vec())
        .unwrap_or_default();
    Some(PanelRules { holes, geometry })
}

#[allow(clippy::too_many_arguments)]
fn add_node_body(
    bodies: &mut Vec<Body>,
    project: &Project,
    catalogue: &Catalogue,
    owner: Id,
    id: Id,
    role: Role,
    group: Group,
    name: String,
    class: Option<ClassCode>,
    kind: &'static str,
    world: Placement,
    contact: &dyn Contact,
    shapes: &dyn ShapeProvider,
    cutters: &dyn Fn(ItemId) -> Option<Length>,
    lines: &[DrillingAt],
    allow_rules: bool,
) {
    let Some((local_min, local_max)) = project.bounds_local(id) else {
        return;
    };
    let Some(box_) = world_box(world, local_min, local_max) else {
        return;
    };
    let shape = model::shape_of_node_with_cutters(project, id, Some(shapes), cutters);
    let (approximate, is_tool, rules, coarse_unreliable) = if let Some(panel) = project.panel(id) {
        let approximate = approximate_for_panel(panel, &shape);
        let rules = allow_rules.then(|| panel_rules(project, catalogue, id, lines)).flatten();
        (approximate, false, rules, false)
    } else if let Some(object) = project.object(id) {
        if matches!(object.geometry(), Geometry::Path(_) | Geometry::Contours(_)) {
            return;
        }
        let approximate = approximate_for_geometry(object.geometry(), &shape);
        let unreliable =
            matches!(object.geometry(), Geometry::Constructive(_)) && !matches!(shape, Some(Shape::Mesh { .. }));
        (approximate, object.is_tool(), None, unreliable)
    } else {
        return;
    };
    let solid = prepare_shape(contact, shape, world);
    bodies.push(Body {
        owner,
        group,
        role,
        name,
        class: class_text(class),
        kind,
        box_,
        solid,
        approximate,
        is_tool,
        coarse_unreliable,
        panel_rules: rules,
    });
}

#[allow(clippy::too_many_arguments)]
fn collect_part_bodies(
    bodies: &mut Vec<Body>,
    document: &Project,
    children: &[Node],
    parent_world: Placement,
    owner: Id,
    group: Group,
    role: Role,
    prefix: &str,
    class: Option<ClassCode>,
    depth: u32,
    chain: &[ItemId],
    resolve: &Resolve,
    catalogue: &Catalogue,
    contact: &dyn Contact,
    shapes: &dyn ShapeProvider,
    cutters: &dyn Fn(ItemId) -> Option<Length>,
) {
    if usize::try_from(depth).unwrap_or(usize::MAX) > MAX_PART_DEPTH || depth > Project::MAX_ASSEMBLY_DEPTH {
        return;
    }
    for child in children {
        let Ok(world) = Placement::compose(parent_world, child.placement()) else {
            continue;
        };
        match child {
            Node::Panel(panel) => {
                let name = format!("{prefix} / {}", panel.name());
                add_node_body(
                    bodies,
                    document,
                    catalogue,
                    owner,
                    panel.id(),
                    role,
                    group,
                    name,
                    class.or_else(|| document.class(panel.id())),
                    if role == Role::Fastener { "fastener" } else { "instance" },
                    world,
                    contact,
                    shapes,
                    cutters,
                    &[],
                    false,
                );
            }
            Node::Object(object) => {
                if matches!(object.geometry(), Geometry::Path(_) | Geometry::Contours(_)) {
                    continue;
                }
                let name = format!("{prefix} / {}", object.name());
                add_node_body(
                    bodies,
                    document,
                    catalogue,
                    owner,
                    object.id(),
                    role,
                    group,
                    name,
                    class.or_else(|| document.class(object.id())),
                    if role == Role::Fastener { "fastener" } else { "instance" },
                    world,
                    contact,
                    shapes,
                    cutters,
                    &[],
                    false,
                );
            }
            Node::Container(container) => {
                collect_part_bodies(
                    bodies,
                    document,
                    container.children(),
                    world,
                    owner,
                    group,
                    role,
                    prefix,
                    class,
                    depth.saturating_add(1),
                    chain,
                    resolve,
                    catalogue,
                    contact,
                    shapes,
                    cutters,
                );
            }
            Node::Array(array) => {
                collect_part_bodies(
                    bodies,
                    document,
                    array.children(),
                    world,
                    owner,
                    group,
                    role,
                    prefix,
                    class,
                    depth.saturating_add(1),
                    chain,
                    resolve,
                    catalogue,
                    contact,
                    shapes,
                    cutters,
                );
            }
            Node::Instance(instance) => {
                let item = instance.item();
                if chain.contains(&item) {
                    continue;
                }
                let Some(nested) = resolve.document_of(item) else {
                    continue;
                };
                let Some(root_world) = Placement::compose(world, nested.root().placement()).ok() else {
                    continue;
                };
                let mut next_chain = chain.to_vec();
                next_chain.push(item);
                let nested_prefix = format!("{prefix} / {}", instance.name());
                collect_part_bodies(
                    bodies,
                    nested,
                    nested.root().children(),
                    root_world,
                    owner,
                    group,
                    role,
                    &nested_prefix,
                    class,
                    depth.saturating_add(1),
                    &next_chain,
                    resolve,
                    catalogue,
                    contact,
                    shapes,
                    cutters,
                );
            }
            Node::Camera(_) | Node::Light(_) | Node::Drilling(_) => {}
        }
    }
}

fn collect_bodies(
    project: &Project,
    catalogue: &Catalogue,
    resolve: Option<&Resolve>,
    contact: &dyn Contact,
    shapes: &dyn ShapeProvider,
    cutters: &dyn Fn(ItemId) -> Option<Length>,
) -> Vec<Body> {
    let lines: Vec<DrillingAt> = resolve
        .map(|resolve| {
            let mut lines = Vec::with_capacity(resolve.lines().len().saturating_add(resolve.fastening().len()));
            lines.extend_from_slice(resolve.lines());
            lines.extend_from_slice(resolve.fastening());
            lines
        })
        .unwrap_or_default();
    let mut bodies = Vec::new();
    let ids = project.query(&NodeQuery::any());
    for id in ids {
        if let Some(panel) = project.panel(id) {
            let Some(world) = project.world_placement(id) else {
                continue;
            };
            add_node_body(
                &mut bodies,
                project,
                catalogue,
                id,
                id,
                Role::Panel,
                Group::Node(id),
                panel.name().to_owned(),
                project.class(id),
                "panel",
                world,
                contact,
                shapes,
                cutters,
                &lines,
                true,
            );
        } else if let Some(object) = project.object(id) {
            if matches!(object.geometry(), Geometry::Path(_) | Geometry::Contours(_)) {
                continue;
            }
            let Some(world) = project.world_placement(id) else {
                continue;
            };
            add_node_body(
                &mut bodies,
                project,
                catalogue,
                id,
                id,
                Role::Object,
                Group::Node(id),
                object.name().to_owned(),
                project.class(id),
                "object",
                world,
                contact,
                shapes,
                cutters,
                &lines,
                false,
            );
        } else if let Some(instance) = project.instance(id) {
            let Some(world) = project.world_placement(id) else {
                continue;
            };
            let owner_class = project.class(id);
            let resolved_doc = resolve.and_then(|resolve| resolve.document(id));
            if let Some(document) = resolved_doc {
                let root_world = Placement::compose(world, document.root().placement()).unwrap_or(world);
                collect_part_bodies(
                    &mut bodies,
                    document,
                    document.root().children(),
                    root_world,
                    id,
                    Group::Instance(id),
                    Role::Hardware,
                    instance.name(),
                    owner_class,
                    1,
                    &[instance.item()],
                    resolve.unwrap_or(&Resolve::default()),
                    catalogue,
                    contact,
                    shapes,
                    cutters,
                );
            } else if let Some(bounds) = instance.last_known_bounds() {
                let min = DVec3::from_array(bounds.min_mm());
                let max = DVec3::from_array(bounds.max_mm());
                if let Some(box_) = world_box(world, min, max) {
                    let shape = box_shape(min, max);
                    let solid = prepare_shape(contact, shape, world);
                    bodies.push(Body {
                        owner: id,
                        group: Group::Instance(id),
                        role: Role::Hardware,
                        name: instance.name().to_owned(),
                        class: class_text(owner_class),
                        kind: "instance",
                        box_,
                        solid,
                        approximate: true,
                        is_tool: false,
                        coarse_unreliable: false,
                        panel_rules: None,
                    });
                }
            }
        }
    }
    for product in project.products() {
        let Some(container) = project.container(product) else { continue };
        let Some(envelope) = container.envelope() else { continue };
        let Some(world) = project.world_placement(product) else { continue };
        let min = DVec3::ZERO;
        let max =
            DVec3::new(envelope.x().millimetres_f64(), envelope.y().millimetres_f64(), envelope.z().millimetres_f64());
        let Some(box_) = world_box(world, min, max) else { continue };
        let shape = box_shape(min, max);
        let solid = prepare_shape(contact, shape, world);
        bodies.push(Body {
            owner: product,
            group: Group::Node(product),
            role: Role::Shell,
            name: container.name().to_owned(),
            class: class_text(project.class(product)),
            kind: "product",
            box_,
            solid,
            approximate: false,
            is_tool: false,
            coarse_unreliable: false,
            panel_rules: None,
        });
    }
    if let Some(resolve) = resolve {
        for (index, part) in resolve.fastening_parts().iter().enumerate() {
            add_fastening_body(&mut bodies, project, catalogue, resolve, *part, index, contact, shapes, cutters);
        }
    }
    bodies
}

#[allow(clippy::too_many_arguments)]
fn add_fastening_body(
    bodies: &mut Vec<Body>,
    project: &Project,
    catalogue: &Catalogue,
    resolve: &Resolve,
    part: FasteningPart,
    index: usize,
    contact: &dyn Contact,
    shapes: &dyn ShapeProvider,
    cutters: &dyn Fn(ItemId) -> Option<Length>,
) {
    let owner = part.source();
    let owner_name = project
        .node(owner)
        .map(|node| node.name().to_owned())
        .or_else(|| project.connection(owner).map(|connection| format!("connection {}", connection.id().get())))
        .unwrap_or_else(|| format!("id {}", owner.get()));
    let item_name = catalogue.item(part.item()).map_or_else(|| part.item().to_string(), |item| item.name().to_owned());
    let prefix = format!("{owner_name} / {item_name}");
    let class = project.class(owner);
    let Some(document) = resolve.document_of(part.item()) else {
        return;
    };
    let Some(root_world) = Placement::compose(part.world(), document.root().placement()).ok() else {
        return;
    };
    collect_part_bodies(
        bodies,
        document,
        document.root().children(),
        root_world,
        owner,
        Group::Fastener(owner, index),
        Role::Fastener,
        &prefix,
        class,
        1,
        &[part.item()],
        resolve,
        catalogue,
        contact,
        shapes,
        cutters,
    );
}

fn detail_location(detail: &ContactDetail, approximate: bool) -> FindingLocation {
    let mut points: Vec<[f64; 3]> =
        detail.points.iter().take(MAX_CONTACT_POINTS).map(|point| point.to_array()).collect();
    if points.is_empty() {
        points.push(detail.center.to_array());
    }
    FindingLocation {
        min_mm: detail.bounds_min.to_array(),
        max_mm: detail.bounds_max.to_array(),
        center_mm: detail.center.to_array(),
        depth_mm: detail.depth_mm,
        normal: detail.normal.to_array(),
        points_mm: points,
        approximate,
    }
}

fn body_object(body: &Body) -> FindingObject {
    FindingObject { id: body.owner, name: body.name.clone(), class: body.class.clone(), kind: body.kind.to_owned() }
}

fn hole_allows(hole: &Hole, local: DVec3, tolerance: f64) -> bool {
    let entry = DVec3::new(
        hole.entry()[0].millimetres_f64(),
        hole.entry()[1].millimetres_f64(),
        hole.entry()[2].millimetres_f64(),
    );
    let direction = hole.direction();
    if !entry.is_finite() || !direction.is_finite() || direction.length_squared() <= f64::EPSILON {
        return false;
    }
    let delta = local - entry;
    let along = delta.dot(direction);
    let depth = hole.depth().millimetres_f64();
    if along < -tolerance || (!hole.is_through() && along > depth + tolerance) {
        return false;
    }
    let radial = (delta - direction * along).length();
    radial <= hole.diameter().millimetres_f64() / 2.0 + tolerance
}

fn panel_allows_point(
    project: &Project,
    panel_id: Id,
    rules: &PanelRules,
    local: DVec3,
    cutters: &dyn Fn(ItemId) -> Option<Length>,
) -> bool {
    let Some(panel) = project.panel(panel_id) else {
        return false;
    };
    let thickness = rules.geometry.as_ref().map_or_else(
        || panel.last_known_thickness().millimetres_f64(),
        |geometry| geometry.thickness().millimetres_f64(),
    );
    let tol = ALLOW_TOLERANCE_MM;
    if rules.holes.iter().any(|hole| hole_allows(hole, local, tol)) {
        return true;
    }
    let xy = DVec2::new(local.x, local.y);
    for machining in panel.machining() {
        match machining.params() {
            MachiningParams::Cutout(cutout) => {
                let inside_xy = match cutout.shape() {
                    CutoutShape::Rectangle(rect) => {
                        local.x >= rect.x().millimetres_f64() - tol
                            && local.x <= rect.x().millimetres_f64() + rect.width().millimetres_f64() + tol
                            && local.y >= rect.y().millimetres_f64() - tol
                            && local.y <= rect.y().millimetres_f64() + rect.height().millimetres_f64() + tol
                    }
                    CutoutShape::Contour(_) => cutout.shape().region().ok().is_some_and(|region| region.contains(xy)),
                };
                if !inside_xy {
                    continue;
                }
                let (z_low, z_high) = match cutout.depth() {
                    CutoutDepth::Through => (-tol, thickness + tol),
                    CutoutDepth::Blind { depth } => {
                        let depth = depth.millimetres_f64();
                        match machining.anchor().as_face().unwrap_or(FaceSide::A) {
                            FaceSide::A => (thickness - depth - tol, thickness + tol),
                            FaceSide::B => (-tol, depth + tol),
                        }
                    }
                };
                if local.z >= z_low && local.z <= z_high {
                    return true;
                }
            }
            MachiningParams::Groove(groove) => {
                let Some(edge) = machining.anchor().as_edge() else {
                    continue;
                };
                let want = match edge {
                    model::EdgeRef::Rect { edge } => SegmentSource::Edge(edge),
                    model::EdgeRef::Ring { segment } => SegmentSource::Ring(segment),
                };
                let Ok(segments) = panel.nominal_segments() else {
                    continue;
                };
                let Some((Segment::Line(line), _)) = segments.iter().find(|(_, source)| *source == want) else {
                    continue;
                };
                let start = line.start();
                let direction = line.direction();
                let inward = line.left_normal();
                let length = (line.end() - start).length();
                let span = match groove.span() {
                    GrooveSpan::Through => length,
                    GrooveSpan::Bounded { length: run } => run.millimetres_f64().min(length),
                };
                let relative = DVec2::new(local.x - start.x, local.y - start.y);
                let along = relative.dot(direction);
                let into = relative.dot(inward);
                let depth = groove.depth().millimetres_f64();
                let offset = groove.offset().millimetres_f64();
                let width = groove.width().millimetres_f64();
                if along >= -tol
                    && along <= span + tol
                    && into >= -tol
                    && into <= depth + tol
                    && local.z >= offset - tol
                    && local.z <= offset + width + tol
                {
                    return true;
                }
            }
            MachiningParams::Milling(milling) => {
                let Some(radius) = cutters(milling.cutter()) else {
                    continue;
                };
                let Some(geometry) = rules.geometry.as_ref() else {
                    continue;
                };
                let offset = milling.offset().millimetres_f64();
                let radius = radius.millimetres_f64();
                if offset - radius > 0.0 || radius <= 0.0 {
                    continue;
                }
                let core = geometry.core_region();
                let Ok(inner) = core.outer().offset_rounded(offset + radius) else {
                    continue;
                };
                let Ok(inner) = geom::Region::new(inner, Vec::new()) else {
                    continue;
                };
                if core.contains(xy) && !inner.contains(xy) && local.z >= -tol && local.z <= thickness + tol {
                    return true;
                }
            }
            MachiningParams::Fasten(_) => {}
        }
    }
    false
}

fn panel_allows_detail(
    project: &Project,
    panel_id: Id,
    rules: &PanelRules,
    detail: &ContactDetail,
    cutters: &dyn Fn(ItemId) -> Option<Length>,
) -> bool {
    let Some(world) = project.world_placement(panel_id) else {
        return false;
    };
    let Ok(inverse) = world.inverse() else {
        return false;
    };
    let mut points: Vec<DVec3> = detail.points.iter().copied().take(MAX_CONTACT_POINTS).collect();
    if points.is_empty() {
        points.push(detail.center);
    }
    points.push(detail.center);
    points.into_iter().all(|point| {
        let local = inverse.transform_point(point);
        local.is_finite() && panel_allows_point(project, panel_id, rules, local, cutters)
    })
}

fn box_inside(inner: (DVec3, DVec3), outer: (DVec3, DVec3)) -> bool {
    (0..3).all(|axis| inner.0[axis] >= outer.0[axis] - CONTACT_MM && inner.1[axis] <= outer.1[axis] + CONTACT_MM)
}

fn shell_nested(a: (DVec3, DVec3), b: (DVec3, DVec3)) -> bool {
    let a_in_b = box_inside(a, b);
    let b_in_a = box_inside(b, a);
    (a_in_b && !b_in_a) || (b_in_a && !a_in_b)
}

fn pair_kind(a: &Body, b: &Body) -> (Code, Message, bool) {
    let hardware_like = |role: Role| matches!(role, Role::Hardware | Role::Fastener);
    match (a.role, b.role) {
        (Role::Panel, Role::Hardware | Role::Fastener) => {
            (Code::HardwareInsidePanel, Message::FindingHardwareInsidePanel, true)
        }
        (Role::Hardware | Role::Fastener, Role::Panel) => {
            (Code::HardwareInsidePanel, Message::FindingHardwareInsidePanel, true)
        }
        (Role::Hardware | Role::Fastener, Role::Hardware | Role::Fastener) if hardware_like(a.role) => {
            (Code::HardwareOverlap, Message::FindingHardwareOverlap, false)
        }
        (Role::Shell, Role::Shell) => (Code::BodyOverlap, Message::FindingBodyOverlap, false),
        _ => (Code::BodyOverlap, Message::FindingBodyOverlap, false),
    }
}

/// Appends the interference findings to `out`, optionally limited to pairs touching `filter` ids.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_findings(
    project: &Project,
    catalogue: &Catalogue,
    resolve: Option<&Resolve>,
    contact: &dyn Contact,
    shapes: &dyn ShapeProvider,
    mode: SeverityMode,
    filter: Option<&HashSet<Id>>,
    out: &mut Vec<Finding>,
) {
    let cutters = |item: ItemId| catalogue.tool(item).and_then(|tool| tool.radius());
    let bodies = collect_bodies(project, catalogue, resolve, contact, shapes, &cutters);
    let mut seen: HashSet<(u8, Id, Id, i64)> = HashSet::new();
    // A sweep on the world X span is the broad phase: only boxes that share X reach the Y/Z test
    // and the contact port, so a hall of two hundred boards costs its ordered neighborhood.
    let mut order: Vec<usize> = (0..bodies.len()).collect();
    order.sort_by(|left, right| {
        let a = bodies.get(*left).map_or(f64::INFINITY, |body| body.box_.0.x);
        let b = bodies.get(*right).map_or(f64::INFINITY, |body| body.box_.0.x);
        a.total_cmp(&b).then_with(|| left.cmp(right))
    });
    for first_at in 0..order.len() {
        let Some(first) = order.get(first_at).copied() else { continue };
        let Some(a) = bodies.get(first) else { continue };
        for second_at in first_at.saturating_add(1)..order.len() {
            let Some(second) = order.get(second_at).copied() else { continue };
            let Some(b) = bodies.get(second) else { continue };
            if b.box_.0.x >= a.box_.1.x {
                break;
            }
            if a.group == b.group || a.is_tool || b.is_tool || a.coarse_unreliable || b.coarse_unreliable {
                continue;
            }
            if (a.role == Role::Shell) != (b.role == Role::Shell) {
                continue;
            }
            if a.role == Role::Shell && shell_nested(a.box_, b.box_) {
                continue;
            }
            if let Some(filter) = filter
                && !filter.contains(&a.owner)
                && !filter.contains(&b.owner)
            {
                continue;
            }
            if !boxes_share(a.box_, b.box_) {
                continue;
            }
            let Some((detail, approximate)) = pair_detail(a, b) else {
                continue;
            };
            let (code, message, panel_rule) = pair_kind(a, b);
            if panel_rule {
                let (panel, other) = match (a.role, b.role) {
                    (Role::Panel, _) => (a, b),
                    (_, Role::Panel) => (b, a),
                    _ => (a, b),
                };
                if let Some(rules) = panel.panel_rules.as_ref()
                    && panel_allows_detail(project, panel.owner, rules, &detail, &cutters)
                {
                    continue;
                }
                let _ = other;
            }
            let (nodes, args, objects) = if code == Code::HardwareInsidePanel {
                let (panel, hardware) = match (a.role, b.role) {
                    (Role::Panel, _) => (a, b),
                    _ => (b, a),
                };
                (
                    vec![panel.owner, hardware.owner],
                    vec![hardware.name.clone(), panel.name.clone()],
                    vec![body_object(panel), body_object(hardware)],
                )
            } else {
                (vec![a.owner, b.owner], vec![a.name.clone(), b.name.clone()], vec![body_object(a), body_object(b)])
            };
            let rounded = (detail.center.x * 1000.0) as i64;
            if !seen.insert((code as u8, nodes[0], nodes[1], rounded)) {
                continue;
            }
            let actual_message = if approximate { Message::FindingApproximateOverlap } else { message };
            out.push(Finding {
                code,
                severity: mode.severity(),
                nodes,
                message: actual_message,
                args,
                suggested_commands: Vec::new(),
                objects,
                location: Some(detail_location(&detail, approximate)),
            });
        }
    }
}

/// The warnings one manual edit produced on the given changed ids.
pub(crate) fn command_warnings(
    project: &Project,
    catalogue: &Catalogue,
    resolve: Option<&Resolve>,
    contact: &dyn Contact,
    shapes: &dyn ShapeProvider,
    changed: &HashSet<Id>,
) -> Vec<Finding> {
    if changed.is_empty() {
        return Vec::new();
    }
    let mut findings = Vec::new();
    append_findings(project, catalogue, resolve, contact, shapes, SeverityMode::Warning, Some(changed), &mut findings);
    finish_findings(project, &mut findings);
    findings
}
