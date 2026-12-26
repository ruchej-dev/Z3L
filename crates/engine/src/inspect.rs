//! The inspector: the mistakes a rule can prove, found in one pass and explained by a model.
//!
//! A person can draw a carcass; a shelf four millimetres too wide, a rail through a door and a part
//! longer than the sheet are the mistakes that cost a workshop money, and a model that "looks" at the
//! scene cannot be trusted to see them (ADR 0191). This module is the rules: one code per mistake,
//! each
//! reading the derivation that already owns its answer — the product's authored envelope, the
//! contact port's own-surface overlap, the class registry, the panel banding and the catalogue's
//! stock sheet — so the report and the editor cannot disagree about a number.
//!
//! A finding is a report and never document data: it names the document ids it blames, says which
//! code and severity it is, carries one sentence and the commands a fix would dispatch. Nothing is
//! stored, nothing is written and the pass is safe in the middle of a person's edit. The model does
//! not compute a finding; it reads the list and explains what a person would see in the workshop
//! (ADR 0191, ADR 0193).
//!
//! The shop's own numbers come from [`WorkshopProfile`], never from a literal: a workshop with
//! another sheet or another gap changes one value and the rules follow. A rule that cannot name the
//! node it blames does not ship, and a rule with no honest fix carries an empty command list rather
//! than a guess.
//!
//! Changes when: a code is added, a rule's threshold moves into the profile, or a finding's sentence
//! changes.

use std::cmp::Ordering;

use catalog::Catalogue;
use geom::{Contact, DVec2, DVec3, Region};
use model::{
    ClassCode, EdgeRef, Envelope, Id, ItemId, Leftover, Nesting, Node, NodeQuery, Opening, Operation, PanelNominalSize,
    PanelOutline, Placement, Project, RectEdge, Sheet, StructuralKind, WorkshopProfile,
};
use serde::Serialize;
use serde_json::{Value, json};
use text::{Lang, Message};
use units::Length;

use crate::node_cmds::NodePlacementSet;
use crate::panel_cmds::{PanelEdgeBandingSet, PanelResize};

/// The document's own step, in millimetres: a length closer than this is the same length.
const TOLERANCE_MM: f64 = 1.0e-3;

/// The cosine above which two unit directions count as the same one.
const PARALLEL: f64 = 1.0e-6;

/// The distance within which two parallel face planes count as one, in millimetres (U174).
const COPLANAR_OFFSET_MM: f64 = 0.05;

/// The overlap area above which two coplanar faces are a finding, in square millimetres (U174).
const COPLANAR_MIN_AREA_MM2: f64 = 1.0;

/// The largest gap at which two fronts still form one row, in millimetres.
///
/// A pair of fronts shares an opening, and its gap is a few millimetres; two fronts half a metre
/// apart are two openings and are measured alone.
const ROW_GAP_MM: f64 = 50.0;

/// The numeric field of a rule, in the order the record lists the codes.
///
/// The id is the stable English identifier a client reads, and the order is the stable order of the
/// report: severity first, then this order (ADR 0191).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Code {
    /// A node's bounds leave the product's authored envelope.
    EnvelopeOut,
    /// Two bodies share volume.
    BodyOverlap,
    /// A hardware body crosses a panel outside any machining or bore the document declares.
    HardwareInsidePanel,
    /// Two hardware or fastener bodies share volume.
    HardwareOverlap,
    /// A shelf does not fit the opening between its uprights.
    ShelfFit,
    /// A hanging rail stands where the workshop does not hang it.
    RailPlace,
    /// A visible edge carries no banding, or a hidden one does.
    EdgeBand,
    /// A front is the wrong size for its opening, or a pair's gap is wrong.
    DoorGap,
    /// A part does not fit the sheet it is cut from.
    SheetFit,
    /// A run of fasteners does not fit the board it crosses: a bore leaves no wall, or the fastener
    /// is longer than the stack it goes through.
    FastenFit,
    /// A fastener joint names a panel the document no longer has. The joint is kept and says so,
    /// because a record a person can read is cheaper than a line that vanished with a board.
    ConnectionLost,
    /// Two joints are drilled into one panel's end: the fasteners of one land where the other's are.
    ConnectionStack,
    /// A joint measures the contact patch and the two panels do not touch, so its run places nothing.
    ConnectionPatch,
    /// The scene carries import leftovers: closed paths, micro meshes, flat fragments, degenerate
    /// extrusions or empty containers.
    ImportLeftover,
    /// Two panels have faces lying in one world plane and overlapping by more than the stated area.
    CoplanarFaces,
}

impl Code {
    /// Every code, in the report's stable order.
    pub const ALL: [Self; 15] = [
        Self::EnvelopeOut,
        Self::BodyOverlap,
        Self::HardwareInsidePanel,
        Self::HardwareOverlap,
        Self::ShelfFit,
        Self::RailPlace,
        Self::EdgeBand,
        Self::DoorGap,
        Self::SheetFit,
        Self::FastenFit,
        Self::ConnectionLost,
        Self::ConnectionStack,
        Self::ConnectionPatch,
        Self::ImportLeftover,
        Self::CoplanarFaces,
    ];

    /// The stable id a client and a fixture name.
    pub const fn id(self) -> &'static str {
        match self {
            Self::EnvelopeOut => "envelope_out",
            Self::BodyOverlap => "body_overlap",
            Self::HardwareInsidePanel => "hardware_inside_panel",
            Self::HardwareOverlap => "hardware_overlap",
            Self::ShelfFit => "shelf_fit",
            Self::RailPlace => "rail_place",
            Self::EdgeBand => "edge_band",
            Self::DoorGap => "door_gap",
            Self::SheetFit => "sheet_fit",
            Self::FastenFit => "fasten_fit",
            Self::ConnectionLost => "connection_lost",
            Self::ConnectionStack => "connection_stack",
            Self::ConnectionPatch => "connection_patch",
            Self::ImportLeftover => "import_leftover",
            Self::CoplanarFaces => "coplanar_faces",
        }
    }

    /// The order of the code inside one severity.
    const fn rank(self) -> u8 {
        match self {
            Self::EnvelopeOut => 0,
            Self::BodyOverlap => 1,
            Self::HardwareInsidePanel => 2,
            Self::HardwareOverlap => 3,
            Self::ShelfFit => 4,
            Self::RailPlace => 5,
            Self::EdgeBand => 6,
            Self::DoorGap => 7,
            Self::SheetFit => 8,
            Self::FastenFit => 9,
            Self::ConnectionLost => 10,
            Self::ConnectionStack => 11,
            Self::ConnectionPatch => 12,
            Self::ImportLeftover => 13,
            Self::CoplanarFaces => 14,
        }
    }
}

/// How much a finding matters: a mistake that must be repaired, one worth a look, or a fact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The piece is wrong and the workshop would refuse it.
    Error,
    /// The piece can be made and a person should look at it.
    Warning,
    /// A fact about the piece that is not a defect.
    Info,
}

impl Severity {
    /// The word a client and a sentence read.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }

    /// The order of the report: errors, then warnings, then facts.
    const fn rank(self) -> u8 {
        match self {
            Self::Error => 0,
            Self::Warning => 1,
            Self::Info => 2,
        }
    }
}

/// One command a fix would dispatch: the stable id and the parameters it takes.
///
/// The parameters are the command's own JSON, in the units its schema names, so a caller can run
/// the step unchanged or hand it to a person. A rule with no honest fix carries an empty list.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SuggestedCommand {
    /// The stable command id.
    pub command: String,
    /// The parameters the command's own schema describes.
    pub params: Value,
}

/// One object a geometric finding names, with the facts a person reads beside its id.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FindingObject {
    /// The document id the finding blames.
    pub id: Id,
    /// The object's name as the tree shows it.
    pub name: String,
    /// The class code as text, when the node has one.
    pub class: Option<String>,
    /// The kind of object, such as `panel`, `object`, `instance` or `fastener`.
    pub kind: String,
}

/// Where a geometric finding's pair overlaps, in world millimetres.
///
/// The box is the world box shared by the two bodies, the depth and normal come from the contact
/// port, and the points are its capped contact points. `approximate` says a coarse box fallback
/// answered instead of the bodies' own surfaces, so a reader knows the location is conservative.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FindingLocation {
    /// Minimum corner of the shared world box, in millimetres.
    pub min_mm: [f64; 3],
    /// Maximum corner of the shared world box, in millimetres.
    pub max_mm: [f64; 3],
    /// Centre of the shared world box, in millimetres.
    pub center_mm: [f64; 3],
    /// Overlap depth, in millimetres.
    pub depth_mm: f64,
    /// Contact normal of the first body, pointing towards the second.
    pub normal: [f64; 3],
    /// Capped world contact points, in millimetres.
    pub points_mm: Vec<[f64; 3]>,
    /// Whether a coarse box fallback supplied this reading.
    pub approximate: bool,
}

/// One mistake, as the inspector reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    /// The stable code.
    pub code: Code,
    /// How much it matters.
    pub severity: Severity,
    /// The document ids the finding blames, never a mesh index.
    pub nodes: Vec<Id>,
    /// The sentence's key; [`Self::text`] fills its numbers.
    pub message: Message,
    /// The numbers the sentence carries, already formatted.
    pub args: Vec<String>,
    /// The commands a fix would dispatch, in the order a person should run them.
    pub suggested_commands: Vec<SuggestedCommand>,
    /// The objects the finding names, with name, class and kind beside the ids.
    pub objects: Vec<FindingObject>,
    /// Where a geometric pair overlaps, when the finding carries a location.
    pub location: Option<FindingLocation>,
}

impl Finding {
    /// The sentence a person reads, in `lang`.
    pub fn text(&self, lang: Lang) -> String {
        self.message.with(lang, &self.args)
    }

    /// The JSON a client reads: the wire's own English, its stable words and the commands.
    pub fn wire(&self) -> Value {
        json!({
            "code": self.code.id(),
            "severity": self.severity.word(),
            "nodes": self.nodes.iter().map(|id| id.get()).collect::<Vec<_>>(),
            "objects": self.objects,
            "location": self.location,
            "text": self.text(Lang::En),
            "suggested_commands": self.suggested_commands,
        })
    }
}

/// Runs the rules over the document and returns the findings in the report's stable order.
///
/// The pass reads the project, the catalogue, the profile and the contact adapter and writes
/// nothing; a product with no authored envelope, or a node the document cannot measure, is skipped
/// rather than guessed at.
pub fn inspect(
    project: &Project,
    directory: &Catalogue,
    profile: &WorkshopProfile,
    contact: &dyn Contact,
    shapes: &dyn model::ShapeProvider,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for product in project.products() {
        let Some(container) = project.container(product) else {
            continue;
        };
        let Some(envelope) = container.envelope().cloned() else {
            continue;
        };
        let parts = parts_of(project, product);
        if parts.is_empty() {
            continue;
        }
        envelope_out(project, product, &envelope, &parts, &mut findings);
        shelf_fit(project, product, &parts, profile, &mut findings);
        rail_place(project, product, &envelope, &parts, profile, &mut findings);
        edge_band(project, product, &parts, &mut findings);
        door_gap(project, product, &envelope, &parts, profile, &mut findings);
        sheet_fit(project, directory, &parts, profile, &mut findings);
        fasten_fit(project, product, directory, &parts, &mut findings);
    }
    // The geometric pass is scene-wide: a panel, body, hardware instance or fastener pair can cross
    // a product boundary, and the contact/shape port measures the pair the same way the write does
    // (U249, ADR 0410). A product envelope and the trade rules above stay scoped to their parts.
    crate::interference::append_findings(
        project,
        directory,
        None,
        contact,
        shapes,
        crate::interference::SeverityMode::Inspect,
        None,
        &mut findings,
    );
    // A joint is a record of the document and not a part of a piece, so it is checked once for the
    // whole scene: the panel it names may sit in another product or in none (K13).
    connection_lost(project, &mut findings);
    connection_stack(project, &mut findings);
    connection_patch(project, &mut findings);
    // Import leftovers and coplanar faces are facts about the whole scene: a wall outside every
    // product shares a plane with a cabinet back just as readily, so the walk is not bounded by a
    // product's parts (U174).
    import_leftover(project, &mut findings);
    coplanar_faces(project, &mut findings);
    finish_findings(project, &mut findings);
    findings
}

/// Runs the same rules with the session's resolved instances and model lines available to the
/// geometric pass, so a hinge's part body and a fastener's bore are measured too.
pub fn inspect_with(
    project: &Project,
    directory: &Catalogue,
    profile: &WorkshopProfile,
    contact: &dyn Contact,
    shapes: &dyn model::ShapeProvider,
    resolve: Option<&crate::parts::Resolve>,
) -> Vec<Finding> {
    let mut findings = Vec::new();
    for product in project.products() {
        let Some(container) = project.container(product) else {
            continue;
        };
        let Some(envelope) = container.envelope().cloned() else {
            continue;
        };
        let parts = parts_of(project, product);
        if parts.is_empty() {
            continue;
        }
        envelope_out(project, product, &envelope, &parts, &mut findings);
        shelf_fit(project, product, &parts, profile, &mut findings);
        rail_place(project, product, &envelope, &parts, profile, &mut findings);
        edge_band(project, product, &parts, &mut findings);
        door_gap(project, product, &envelope, &parts, profile, &mut findings);
        sheet_fit(project, directory, &parts, profile, &mut findings);
        fasten_fit(project, product, directory, &parts, &mut findings);
    }
    crate::interference::append_findings(
        project,
        directory,
        resolve,
        contact,
        shapes,
        crate::interference::SeverityMode::Inspect,
        None,
        &mut findings,
    );
    connection_lost(project, &mut findings);
    connection_stack(project, &mut findings);
    connection_patch(project, &mut findings);
    import_leftover(project, &mut findings);
    coplanar_faces(project, &mut findings);
    finish_findings(project, &mut findings);
    findings
}

/// Fills object descriptors, sorts and deduplicates one finding list.
pub(crate) fn finish_findings(project: &Project, findings: &mut Vec<Finding>) {
    for finding in findings.iter_mut() {
        if finding.objects.is_empty() {
            finding.objects = finding
                .nodes
                .iter()
                .map(|id| {
                    let node = project.node(*id);
                    FindingObject {
                        id: *id,
                        name: node.map_or_else(|| format!("id {}", id.get()), |node| node.name().to_owned()),
                        class: project.class(*id).map(|class| class.to_string()),
                        kind: node
                            .map_or("node", |node| match node {
                                Node::Panel(_) => "panel",
                                Node::Object(_) => "object",
                                Node::Instance(_) => "instance",
                                Node::Drilling(_) => "drilling",
                                Node::Container(_) => "container",
                                Node::Array(_) => "array",
                                Node::Camera(_) => "camera",
                                Node::Light(_) => "light",
                            })
                            .to_owned(),
                    }
                })
                .collect();
        }
    }
    findings.sort_by(|first, second| {
        (first.severity.rank(), first.code.rank(), first.nodes.first().copied()).cmp(&(
            second.severity.rank(),
            second.code.rank(),
            second.nodes.first().copied(),
        ))
    });
    findings.dedup();
}

/// `fasten_fit`: a run of fasteners does not fit the board it crosses.
///
/// Two sentences share one code because they answer one question — does the run fit the stack it is
/// drilled into? — and both compute from the record's own rule table, never from a number in code
/// (`docs/domain/fasteners.md` §4, ADR 0260):
///
/// * **a bore leaves no wall**: the record's diameter plus the least wall the workshop allows on each
///   side, against the thickness of the board that carries it;
/// * **the fastener is longer than the stack**: the record's length against the host's thickness plus
///   the depth the workshop bites into the panel behind it — the owner's rule of 2026-12-05. The
///   mating panel is named when its box meets the edge, and when the bite is deeper than that panel
///   the panel's own thickness is what the length may reach.
///
/// A board the table has no cell for is silence: the workshop has not said what it drills there, and
/// silence is not "it fits".
fn fasten_fit(project: &Project, product: Id, directory: &Catalogue, parts: &[Id], out: &mut Vec<Finding>) {
    for id in parts {
        let Some(panel) = project.panel(*id) else {
            continue;
        };
        let thickness = panel
            .material()
            .and_then(|material| directory.board(material))
            .map_or_else(|| panel.last_known_thickness(), |board| board.thickness);
        for machining in panel.machining() {
            let Some(fastening) = machining.fastening() else {
                continue;
            };
            let record = fastening.fastener();
            let Some(item) = directory.item(record) else {
                continue;
            };
            // The article's numbers are the part's, never the holes: a record whose model carries the
            // line is measured by that line, and the catalogue's diameter and length would be a
            // second, wrong answer (O39, ADR 0272). The line is checked where it is placed, and its
            // bores are the model's.
            if item.part().is_some() {
                continue;
            }
            let (Some(diameter), Some(wall)) =
                (directory.length(item, catalog::DIAMETER_SLUG), directory.fastener_wall(record, thickness))
            else {
                continue;
            };
            let needed = diameter.millimetres_f64() + 2.0 * wall.millimetres_f64();
            if needed > thickness.millimetres_f64() + TOLERANCE_MM {
                push(
                    out,
                    Code::FastenFit,
                    Severity::Error,
                    vec![*id],
                    Message::FindingFastenBore,
                    vec![
                        item.name().to_owned(),
                        mm_text(diameter.millimetres_f64()),
                        node_name(project, *id),
                        mm_text(thickness.millimetres_f64()),
                        mm_text(wall.millimetres_f64()),
                        mm_text(needed),
                    ],
                    Vec::new(),
                );
            }
            // The length: the record's own reach against the stack the run goes through, which is the
            // host plus the depth the workshop bites into the panel behind it.
            let (Some(length), Some(bite)) =
                (directory.length(item, catalog::LENGTH_SLUG), directory.fastener_engagement(record, thickness))
            else {
                continue;
            };
            let behind = machining
                .anchor()
                .as_edge()
                .and_then(|edge| box_in(project, product, *id).map(|host| (edge, host)))
                .and_then(|(edge, host)| panel_behind(project, product, parts, *id, host, edge, fastening));
            let bite = match behind {
                Some((_, behind_thickness)) => bite.millimetres_f64().min(behind_thickness),
                None => bite.millimetres_f64(),
            };
            let stack = thickness.millimetres_f64() + bite;
            if length.millimetres_f64() > stack + TOLERANCE_MM {
                let mut nodes = vec![*id];
                nodes.extend(behind.map(|(id, _)| id));
                push(
                    out,
                    Code::FastenFit,
                    Severity::Error,
                    nodes,
                    Message::FindingFastenLength,
                    vec![
                        item.name().to_owned(),
                        mm_text(length.millimetres_f64()),
                        node_name(project, *id),
                        mm_text(stack),
                        mm_text(bite),
                    ],
                    Vec::new(),
                );
            }
        }
    }
}

/// The panel a run's edge is drilled into, and how thick it is along the edge's normal.
///
/// The run is anchored to one edge of the host, so the joining panel is the one whose box meets that
/// edge's plane over the stretch the run covers. Exactly one answer is the panel; none or several is
/// silence, because a director nobody found must not be turned into a number.
fn panel_behind(
    project: &Project,
    product: Id,
    parts: &[Id],
    host_id: Id,
    host: (DVec3, DVec3),
    edge: EdgeRef,
    fastening: &model::Fastening,
) -> Option<(Id, f64)> {
    let EdgeRef::Rect { edge: edge_id } = edge else {
        return None;
    };
    // Edge `i` joins vertex `i` to `i + 1` counter-clockwise from the zero corner, so the odd edges
    // run along the product's X at the near and far Y, and the even ones along Y at the far and near X.
    let (along, normal, plane) = match edge_id.get() {
        1 => (Axis::X, 1, host.0.y),
        3 => (Axis::X, 1, host.1.y),
        2 => (Axis::Y, 0, host.1.x),
        4 => (Axis::Y, 0, host.0.x),
        _ => return None,
    };
    let available = span(host, along);
    let (start, finish) = fastening.span().along(micrometres(available.1 - available.0)?)?;
    let low = available.0 + start.millimetres_f64();
    let high = available.0 + finish.millimetres_f64();
    let (axis, norm) = match along {
        Axis::X => (0, normal),
        Axis::Y => (1, normal),
    };
    let mut found: Option<(Id, f64)> = None;
    for id in parts {
        if *id == host_id {
            continue;
        }
        let Some(other) = box_in(project, product, *id) else {
            continue;
        };
        let touches = (other.0[norm] - plane).abs() <= TOLERANCE_MM || (other.1[norm] - plane).abs() <= TOLERANCE_MM;
        let runs = other.0[axis] < high && other.1[axis] > low;
        if !touches || !runs {
            continue;
        }
        if found.is_some() {
            // Two candidates are two directors: silence, never a pick.
            return None;
        }
        found = Some((*id, other.1[norm] - other.0[norm]));
    }
    found
}

/// One surface as a box in the product's own frame: the world box of the node, carried back.
fn box_in(project: &Project, product: Id, id: Id) -> Option<(DVec3, DVec3)> {
    let (min, max) = world_box(project, id)?;
    let inverse = project.world_placement(product)?.inverse().ok()?;
    aabb(corners(min, max).map(|corner| inverse.transform_point(corner)))
}

/// The world box a node occupies, measured by its own authored box.
///
/// A product is its envelope and every other node is the box the document keeps for it, so a turned
/// part is measured by its own corners and never by a second, looser box.
fn world_box(project: &Project, id: Id) -> Option<(DVec3, DVec3)> {
    if let Some(container) = project.container(id)
        && container.is_product()
    {
        let envelope = container.envelope()?;
        let max =
            DVec3::new(envelope.x().millimetres_f64(), envelope.y().millimetres_f64(), envelope.z().millimetres_f64());
        let world = project.world_placement(id)?;
        return aabb(corners(DVec3::ZERO, max).map(|corner| world.transform_point(corner)));
    }
    let (min, max) = project.bounds_local(id)?;
    let world = project.world_placement(id)?;
    aabb(corners(min, max).map(|corner| world.transform_point(corner)))
}

/// The eight corners of an axis-aligned box.
fn corners(min: DVec3, max: DVec3) -> impl Iterator<Item = DVec3> {
    let mut points = Vec::with_capacity(8);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                points.push(DVec3::new(x, y, z));
            }
        }
    }
    points.into_iter()
}

/// The tightest box around a set of points, or `None` when a point is not finite.
fn aabb(points: impl Iterator<Item = DVec3>) -> Option<(DVec3, DVec3)> {
    let mut low = DVec3::splat(f64::INFINITY);
    let mut high = DVec3::splat(f64::NEG_INFINITY);
    let mut seen = false;
    for point in points {
        if !point.is_finite() {
            return None;
        }
        low = low.min(point);
        high = high.max(point);
        seen = true;
    }
    (seen && low.is_finite() && high.is_finite()).then_some((low, high))
}

/// The parts of one product: every drawable leaf below it, with a nested product treated as one
/// shell rather than as its children.
fn parts_of(project: &Project, product: Id) -> Vec<Id> {
    fn walk(node: &Node, out: &mut Vec<Id>, depth: u32) {
        if depth > Project::MAX_ASSEMBLY_DEPTH {
            return;
        }
        match node {
            Node::Panel(panel) => out.push(panel.id()),
            Node::Object(object) => {
                if !object.is_tool() {
                    out.push(object.id());
                }
            }
            Node::Container(container) => {
                if container.is_product() {
                    out.push(container.id());
                } else {
                    for child in container.children() {
                        walk(child, out, depth.saturating_add(1));
                    }
                }
            }
            Node::Array(array) => {
                for child in array.children() {
                    walk(child, out, depth.saturating_add(1));
                }
            }
            // An instance is one part of the product and not its parts: what is inside it belongs
            // to the catalogue record and arrives with the resolve (O13).
            Node::Instance(instance) => out.push(instance.id()),
            // A drilling is a rule about a bore and not a part of the product.
            Node::Camera(_) | Node::Light(_) | Node::Drilling(_) => {}
        }
    }
    let mut parts = Vec::new();
    let Some(container) = project.container(product) else {
        return parts;
    };
    for child in container.children() {
        walk(child, &mut parts, 1);
    }
    parts
}

/// The name a sentence calls a node by: its own, or its id when it has none.
fn node_name(project: &Project, id: Id) -> String {
    project
        .node(id)
        .map(Node::name)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("#{id}"))
}

/// The traits of a node's class, or `None` for an unclassified one.
fn traits_of(project: &Project, id: Id) -> Option<model::TraitSet> {
    project.class(id).filter(|code| !code.is_unclassified())?.traits()
}

/// Whether a node's class is `code` or a variant under it.
fn is_a(project: &Project, id: Id, code: ClassCode) -> bool {
    project.class(id).is_some_and(|class| !class.is_unclassified() && class.is_ancestor_or_self(code))
}

/// Whether a node is a drawer front (`10.26` or `10.27`).
///
/// A drawer front closes its own drawer bay rather than the whole product opening, so `door_gap`
/// leaves its width to that bay and keeps the pairwise checks (X174).
fn is_drawer_front(project: &Project, id: Id) -> bool {
    is_a(project, id, ClassCode::DRAWER_FRONT_MADE) || is_a(project, id, ClassCode::DRAWER_FRONT_BOUGHT)
}

/// A number in millimetres, as a sentence writes it: whole when it is whole.
fn mm_text(value: f64) -> String {
    if !value.is_finite() || value.abs() > 1.0e12 {
        return "0".to_owned();
    }
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < f64::EPSILON {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded:.1}")
    }
}

/// A length as micrometres, clamped into the document's positive range.
fn micrometres(value: f64) -> Option<Length> {
    let round = (value * 1_000.0).round();
    if !round.is_finite() || round < 1.0 || round > 1.0e15 {
        return None;
    }
    Some(Length::from_micrometres(round as i64))
}

/// The shared length of two spans, zero when they only touch.
fn shared(first: (f64, f64), second: (f64, f64)) -> f64 {
    (first.1.min(second.1) - first.0.max(second.0)).max(0.0)
}

/// Whether two spans share more than the document's rounding.
fn overlaps(first: (f64, f64), second: (f64, f64)) -> bool {
    shared(first, second) > TOLERANCE_MM
}

/// The span of a box along one product axis.
fn span(box_: (DVec3, DVec3), axis: Axis) -> (f64, f64) {
    match axis {
        Axis::X => (box_.0.x, box_.1.x),
        Axis::Y => (box_.0.y, box_.1.y),
    }
}

/// A horizontal axis of the product's own frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    /// The product's width.
    X,
    /// The product's depth.
    Y,
}

/// The product axis a panel's own length runs along, or `None` for a length that is not horizontal.
fn length_axis(project: &Project, product: Id, id: Id) -> Option<Axis> {
    let world = project.world_placement(id)?;
    let inverse = project.world_placement(product)?.inverse().ok()?;
    let along = inverse.transform_vector(world.transform_vector(DVec3::X));
    if along.x.abs() >= along.y.abs() { Some(Axis::X) } else { Some(Axis::Y) }
}

/// Which dimension of a panel runs along a product axis, for a resize a fix proposes.
fn dimension_along(project: &Project, product: Id, id: Id) -> Option<crate::class_rules::Dimension> {
    let world = project.world_placement(id)?;
    let inverse = project.world_placement(product)?.inverse().ok()?;
    let length = inverse.transform_vector(world.transform_vector(DVec3::X));
    let width = inverse.transform_vector(world.transform_vector(DVec3::Y));
    if length.x.abs() >= width.x.abs() {
        Some(crate::class_rules::Dimension::Length)
    } else {
        Some(crate::class_rules::Dimension::Width)
    }
}

/// Pushes one finding with its sentence and its commands.
fn push(
    out: &mut Vec<Finding>,
    code: Code,
    severity: Severity,
    nodes: Vec<Id>,
    message: Message,
    args: Vec<String>,
    suggested_commands: Vec<SuggestedCommand>,
) {
    out.push(Finding { code, severity, nodes, message, args, suggested_commands, objects: Vec::new(), location: None });
}

/// The commands a typed step would dispatch, or an empty list when its parameters cannot be built.
fn suggest<T: Serialize>(command: &str, params: &T) -> Vec<SuggestedCommand> {
    match serde_json::to_value(params) {
        Ok(params) => vec![SuggestedCommand { command: command.to_owned(), params }],
        Err(_) => Vec::new(),
    }
}

/// `connection_lost`: a fastener joint names a panel the document no longer holds.
///
/// The record is kept on purpose (`docs/domain/fasteners.md` §5, §4.5): a board a person deleted is
/// not a reason to lose the joint that was drilled into it, so the finding says which panel is gone
/// and offers nothing to run — the person either puts the board back or removes the joint.
fn connection_lost(project: &Project, out: &mut Vec<Finding>) {
    for connection in project.connections() {
        let existing: Vec<Id> = connection
            .joints()
            .iter()
            .map(|joint| joint.panel())
            .filter(|panel| project.panel(*panel).is_some())
            .collect();
        for joint in connection.joints() {
            if project.panel(joint.panel()).is_some() {
                continue;
            }
            let mut nodes = existing.clone();
            nodes.push(joint.panel());
            push(
                out,
                Code::ConnectionLost,
                Severity::Error,
                nodes,
                Message::FindingConnectionLost,
                vec![connection.id().get().to_string(), joint.panel().get().to_string()],
                Vec::new(),
            );
        }
    }
}

/// `connection_stack`: two joints are drilled into one panel's end.
///
/// Two runs on one end is not a refusal — a shelf may be screwed and dowelled at once — but their
/// fasteners land where the other's are, so the report names both joints and the end they share.
/// The span is not measured: the two runs share an edge, and the rule re-derives the positions after
/// an edit, so naming the pair is what a person acts on.
fn connection_stack(project: &Project, out: &mut Vec<Finding>) {
    let mut seen: Vec<(Id, model::MachiningAnchor, Id)> = Vec::new();
    for connection in project.connections() {
        for joint in connection.hosts() {
            let key = (joint.panel(), joint.surface(), connection.id());
            if let Some((_, _, other)) =
                seen.iter().find(|(panel, surface, id)| *panel == key.0 && *surface == key.1 && *id != key.2)
            {
                push(
                    out,
                    Code::ConnectionStack,
                    Severity::Warning,
                    vec![joint.panel()],
                    Message::FindingConnectionStack,
                    vec![connection.id().get().to_string(), other.get().to_string(), node_name(project, joint.panel())],
                    Vec::new(),
                );
                continue;
            }
            seen.push(key);
        }
    }
}

/// `connection_patch`: a joint measures the contact patch and shares none with the panel it names.
///
/// K3's «Учитывать пятно контакта»: the line's length is the stretch where the two boards really
/// touch, and a board that touches nothing carries no fastener at all. The joint is kept and says so,
/// because a person who moved a shelf away needs to see why its fasteners disappeared
/// (`docs/domain/fasteners.md` §1, K13).
fn connection_patch(project: &Project, out: &mut Vec<Finding>) {
    for connection in project.connections() {
        if !connection.considers_patch() {
            continue;
        }
        for joint in connection.hosts() {
            if project.panel(joint.panel()).is_none() {
                continue;
            }
            if project.connection_interval(connection, joint).is_some() {
                continue;
            }
            push(
                out,
                Code::ConnectionPatch,
                Severity::Warning,
                vec![joint.panel()],
                Message::FindingConnectionPatch,
                vec![connection.id().get().to_string(), node_name(project, joint.panel())],
                Vec::new(),
            );
        }
    }
}

/// `import_leftover`: the scene still carries drawable garbage the importer left behind.
///
/// One finding summarizes the whole scene, counted once with the shared leftovers classification of
/// the read model (U172): each node is counted in the first class [`Project::leftover`] names, so
/// the numbers add up to the node count and the same thresholds serve the query and the inspector.
/// The rule edits nothing: the person or a model removes the nodes through the selector of U173.
fn import_leftover(project: &Project, out: &mut Vec<Finding>) {
    let mut nodes = Vec::new();
    let mut counts = [0_u64; 5];
    for entry in project.node_entries() {
        let Some(leftover) = project.leftover(entry.id) else {
            continue;
        };
        nodes.push(entry.id);
        if let Some(slot) = Leftover::ALL.iter().position(|class| *class == leftover)
            && let Some(count) = counts.get_mut(slot)
        {
            *count = count.saturating_add(1);
        }
    }
    let total: u64 = counts.iter().sum();
    if total == 0 {
        return;
    }
    let count = |class: Leftover| -> String {
        let slot = Leftover::ALL.iter().position(|entry| *entry == class).unwrap_or(0);
        counts.get(slot).copied().unwrap_or(0).to_string()
    };
    push(
        out,
        Code::ImportLeftover,
        Severity::Warning,
        nodes,
        Message::FindingImportLeftover,
        vec![
            total.to_string(),
            count(Leftover::ClosedPath),
            count(Leftover::SmallMesh),
            count(Leftover::FlatFragment),
            count(Leftover::DegenerateExtrusion),
            count(Leftover::EmptyContainer),
        ],
        Vec::new(),
    );
}

/// `coplanar_faces`: two panels show their broad faces in one world plane and overlap there.
///
/// Both boards occupy the same plane, so the renderer draws two surfaces in one place and the
/// picture breaks into noise. Only the two broad faces of a rectangular panel take part: a butt
/// joint's thin end face against a side panel's broad face is an ordinary contact and is not read,
/// and a contour panel's outline is no rectangle so it is skipped. Two faces count as one plane
/// when their directions agree within [`PARALLEL`] and their offsets within
/// [`COPLANAR_OFFSET_MM`]; they are a finding when their rectangles overlap by more than
/// [`COPLANAR_MIN_AREA_MM2`]. One finding names the pair, the dominant axis, the plane's
/// coordinate on it and the overlap area, and offers nothing to run: which board stays is the
/// person's decision.
fn coplanar_faces(project: &Project, out: &mut Vec<Finding>) {
    let ids = project.query(&NodeQuery::any().with_kind(StructuralKind::Panel));
    let mut panels: Vec<(Id, [Face; 2])> = Vec::new();
    for id in ids {
        if let Some(faces) = broad_faces(project, id) {
            panels.push((id, faces));
        }
    }
    for (index, (first, faces_a)) in panels.iter().enumerate() {
        for (second, faces_b) in panels.iter().skip(index.saturating_add(1)) {
            let mut best: Option<(f64, Face)> = None;
            for face_a in faces_a {
                for face_b in faces_b {
                    let Some(area) = face_overlap(face_a, face_b) else {
                        continue;
                    };
                    if best.is_none_or(|(largest, _)| area > largest) {
                        best = Some((area, *face_a));
                    }
                }
            }
            if let Some((area, face)) = best {
                let (axis, plane) = plane_word(&face);
                push(
                    out,
                    Code::CoplanarFaces,
                    Severity::Warning,
                    vec![*first, *second],
                    Message::FindingCoplanarFaces,
                    vec![
                        node_name(project, *first),
                        node_name(project, *second),
                        axis.to_owned(),
                        mm_text(plane),
                        mm_text(area),
                    ],
                    Vec::new(),
                );
            }
        }
    }
}

/// One broad face of a rectangular panel in world space.
#[derive(Clone, Copy, Debug)]
struct Face {
    /// The unit world normal of the face.
    normal: DVec3,
    /// The plane's offset along `normal`: every point of the face satisfies `normal · p = offset`.
    offset: f64,
    /// The four world corners of the face rectangle.
    corners: [DVec3; 4],
}

/// The two broad faces of a rectangular panel, in the document's world frame.
///
/// A contour panel has no rectangle to measure, so it answers `None` rather than a nominal box that
/// could report an overlap its outline does not have.
fn broad_faces(project: &Project, id: Id) -> Option<[Face; 2]> {
    let panel = project.panel(id)?;
    if panel.is_contour() {
        return None;
    }
    let world = project.world_placement(id)?;
    let size = panel.nominal_size();
    let length = size.length().millimetres_f64();
    let width = size.width().millimetres_f64();
    let thickness = panel.last_known_thickness().millimetres_f64();
    let normal = world.transform_vector(DVec3::Z);
    let offset = normal.dot(world.transform_point(DVec3::ZERO));
    let corners = |z: f64| {
        [
            world.transform_point(DVec3::new(0.0, 0.0, z)),
            world.transform_point(DVec3::new(length, 0.0, z)),
            world.transform_point(DVec3::new(length, width, z)),
            world.transform_point(DVec3::new(0.0, width, z)),
        ]
    };
    Some([
        Face { normal, offset, corners: corners(0.0) },
        Face { normal, offset: offset + thickness, corners: corners(thickness) },
    ])
}

/// The overlap area of two broad faces, when their planes agree and the area exceeds the threshold.
fn face_overlap(first: &Face, second: &Face) -> Option<f64> {
    let dot = first.normal.dot(second.normal);
    if dot.abs() < 1.0 - PARALLEL {
        return None;
    }
    let offset = if dot < 0.0 { -second.offset } else { second.offset };
    if (first.offset - offset).abs() > COPLANAR_OFFSET_MM {
        return None;
    }
    let normal = first.normal;
    let helper = if normal.z.abs() < 0.9 { DVec3::Z } else { DVec3::X };
    let along = normal.cross(helper).normalize_or_zero();
    if along.length_squared() < 0.5 {
        return None;
    }
    let across = normal.cross(along);
    let project = |corners: &[DVec3; 4]| -> Vec<(f64, f64)> {
        corners.iter().map(|corner| (corner.dot(along), corner.dot(across))).collect()
    };
    let area = polygon_overlap_area(&project(&first.corners), &project(&second.corners));
    (area > COPLANAR_MIN_AREA_MM2).then_some(area)
}

/// The axis a face plane's normal points along most and the plane's coordinate on it.
fn plane_word(face: &Face) -> (&'static str, f64) {
    let parts = [face.normal.x.abs(), face.normal.y.abs(), face.normal.z.abs()];
    let axis = if parts[0] >= parts[1] && parts[0] >= parts[2] {
        0
    } else if parts[1] >= parts[2] {
        1
    } else {
        2
    };
    let word = ["X", "Y", "Z"].get(axis).copied().unwrap_or("X");
    let sum: f64 = face.corners.iter().map(|corner| corner[axis]).sum();
    (word, sum / 4.0)
}

/// The area two convex polygons share, in the plane's own 2D coordinates.
fn polygon_overlap_area(first: &[(f64, f64)], second: &[(f64, f64)]) -> f64 {
    let mut subject = counter_clockwise(first);
    let clip = counter_clockwise(second);
    if subject.len() < 3 || clip.len() < 3 {
        return 0.0;
    }
    for index in 0..clip.len() {
        let Some(&start) = clip.get(index) else {
            continue;
        };
        let Some(&end) = clip.get((index.saturating_add(1)) % clip.len()) else {
            continue;
        };
        subject = clip_by_edge(&subject, start, end);
        if subject.len() < 3 {
            return 0.0;
        }
    }
    signed_area(&subject).abs()
}

/// The polygon with its winding made counter-clockwise, so a left-of-edge clip keeps its inside.
fn counter_clockwise(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut loop_ = points.to_vec();
    if signed_area(&loop_) < 0.0 {
        loop_.reverse();
    }
    loop_
}

/// The signed area of a closed polygon in the 2D plane.
fn signed_area(points: &[(f64, f64)]) -> f64 {
    let mut sum = 0.0;
    let count = points.len().max(1);
    for (index, point) in points.iter().enumerate() {
        if let Some(next) = points.get(index.saturating_add(1) % count) {
            sum += point.0 * next.1 - next.0 * point.1;
        }
    }
    sum * 0.5
}

/// Clips a convex polygon to the left side of the directed edge `start` to `end`.
fn clip_by_edge(subject: &[(f64, f64)], start: (f64, f64), end: (f64, f64)) -> Vec<(f64, f64)> {
    let mut out = Vec::with_capacity(subject.len().saturating_add(2));
    let side = |point: (f64, f64)| -> f64 {
        (end.0 - start.0) * (point.1 - start.1) - (end.1 - start.1) * (point.0 - start.0)
    };
    let count = subject.len().max(1);
    for (index, &current) in subject.iter().enumerate() {
        let Some(&previous) = subject.get(index.saturating_add(count).saturating_sub(1) % count) else {
            continue;
        };
        let (current_side, previous_side) = (side(current), side(previous));
        if current_side >= 0.0 {
            if previous_side < 0.0
                && let Some(point) = crossing(previous, current, previous_side, current_side)
            {
                out.push(point);
            }
            out.push(current);
        } else if previous_side >= 0.0
            && let Some(point) = crossing(previous, current, previous_side, current_side)
        {
            out.push(point);
        }
    }
    out
}

/// Where a segment crosses the clipping line, from the signed sides of its two ends.
fn crossing(previous: (f64, f64), current: (f64, f64), previous_side: f64, current_side: f64) -> Option<(f64, f64)> {
    let total = previous_side - current_side;
    if total.abs() < 1.0e-12 {
        return None;
    }
    let t = previous_side / total;
    Some((previous.0 + (current.0 - previous.0) * t, previous.1 + (current.1 - previous.1) * t))
}

/// `envelope_out`: a node's authored or measured box leaves the product's reserved space.
fn envelope_out(project: &Project, product: Id, envelope: &Envelope, parts: &[Id], out: &mut Vec<Finding>) {
    let width = envelope.x().millimetres_f64();
    let depth = envelope.y().millimetres_f64();
    let height = envelope.z().millimetres_f64();
    for id in parts {
        let Some((min, max)) = box_in(project, product, *id) else {
            continue;
        };
        let mut worst = 0.0;
        let mut side = "X";
        for corner in corners(min, max) {
            let inside = envelope.holds(DVec2::new(corner.x, corner.y));
            let (spill, word) = if inside {
                if corner.z > height { (corner.z - height, "+Z") } else { (-corner.z, "-Z") }
            } else if envelope.footprint().is_rectangle() {
                [(-corner.x, "-X"), (corner.x - width, "+X"), (-corner.y, "-Y"), (corner.y - depth, "+Y")]
                    .into_iter()
                    .max_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal))
                    .unwrap_or((0.0, "X"))
            } else {
                (footprint_distance(envelope, DVec2::new(corner.x, corner.y)), "XY")
            };
            if spill > worst {
                worst = spill;
                side = word;
            }
        }
        if worst > TOLERANCE_MM {
            push(
                out,
                Code::EnvelopeOut,
                Severity::Error,
                vec![*id],
                Message::FindingEnvelopeOut,
                vec![node_name(project, *id), mm_text(worst), side.to_owned()],
                Vec::new(),
            );
        }
    }
}

/// How far a point lies outside a product's base shape, in millimetres.
fn footprint_distance(envelope: &Envelope, point: DVec2) -> f64 {
    let Ok(ring) = envelope.footprint().outline(envelope.x(), envelope.y()) else {
        return 0.0;
    };
    Region::new(ring, Vec::new()).ok().map_or(0.0, |region| region.boundary_distance(point))
}

/// The nearest uprights on either side of a horizontal part, and the clear opening between them.
///
/// A part rests in an opening when an upright of the product meets it at the same height on each
/// side of its length; a load-bearing bottom, a top the uprights stand under and a part hanging in
/// the air have no such pair and answer `None`, which is what keeps the shelf rule to shelves.
fn opening_around(part: (DVec3, DVec3), axis: Axis, uprights: &[(DVec3, DVec3)]) -> Option<(f64, f64)> {
    let span_range = span(part, axis);
    let height = (part.0.z, part.1.z);
    let mut left: Option<f64> = None;
    let mut right: Option<f64> = None;
    for box_ in uprights {
        if !overlaps(height, (box_.0.z, box_.1.z)) {
            continue;
        }
        let other = span(*box_, axis);
        let other_centre = (other.0 + other.1) / 2.0;
        let part_centre = (span_range.0 + span_range.1) / 2.0;
        if other.1 <= span_range.0 + TOLERANCE_MM {
            left = Some(left.map_or(other.1, |current: f64| current.max(other.1)));
        } else if other.0 >= span_range.1 - TOLERANCE_MM {
            right = Some(right.map_or(other.0, |current: f64| current.min(other.0)));
        } else if other_centre <= part_centre {
            // A part that runs into its upright is still measured against it: the upright's inner
            // face bounds the opening even when the part has crossed it. The overlap itself is the
            // body rule's finding, so the same mistake is reported by both codes and not hidden.
            left = Some(left.map_or(other.1, |current: f64| current.max(other.1)));
        } else {
            right = Some(right.map_or(other.0, |current: f64| current.min(other.0)));
        }
    }
    match (left, right) {
        (Some(left), Some(right)) if right > left => Some((left, right)),
        _ => None,
    }
}

/// `shelf_fit`: a horizontal panel is the width of the opening it crosses, less its clearance.
///
/// The rule reads a shelf by geometry and not by a name: the class registry keeps a bottom, a top and
/// a shelf in one row (`10.11`), so what makes a shelf is an upright on each side at its own height
/// (ADR 0094, `docs/domain/classes.md` §6.4). A load-bearing bottom and an overlaid top have none.
///
/// Adjacent coplanar horizontals at one height in one opening are one shelf run, not three loose
/// boards: a split bottom of 1120/592/1120 fills a 2832 mm opening as one shelf (X174).
fn shelf_fit(project: &Project, product: Id, parts: &[Id], profile: &WorkshopProfile, out: &mut Vec<Finding>) {
    let gap = profile.shelf_gap.millimetres_f64();
    let loose = profile.shelf_loose.millimetres_f64();
    let horizontals: Vec<(Id, (DVec3, DVec3))> = parts
        .iter()
        .filter(|id| is_a(project, **id, ClassCode::HORIZONTAL_PANEL))
        .filter_map(|id| box_in(project, product, *id).map(|box_| (*id, box_)))
        .collect();
    let uprights: Vec<(DVec3, DVec3)> = parts
        .iter()
        .filter(|id| is_a(project, **id, ClassCode::VERTICAL_PANEL))
        .filter_map(|id| box_in(project, product, *id))
        .collect();
    struct Run {
        ids: Vec<Id>,
        axis: Axis,
        box_: (DVec3, DVec3),
        opening: (f64, f64),
    }
    let mut runs: Vec<Run> = Vec::new();
    for (id, part) in horizontals {
        let Some(axis) = length_axis(project, product, id) else {
            continue;
        };
        let Some(opening) = opening_around(part, axis, &uprights) else {
            continue;
        };
        let part_span = span(part, axis);
        let depth_axis = match axis {
            Axis::X => Axis::Y,
            Axis::Y => Axis::X,
        };
        let part_depth = span(part, depth_axis);
        let mut merged = false;
        for run in &mut runs {
            if run.axis != axis {
                continue;
            }
            let run_span = span(run.box_, axis);
            let run_depth = span(run.box_, depth_axis);
            let same_plane =
                (run.box_.0.z - part.0.z).abs() <= TOLERANCE_MM && (run.box_.1.z - part.1.z).abs() <= TOLERANCE_MM;
            let same_opening =
                (run.opening.0 - opening.0).abs() <= TOLERANCE_MM && (run.opening.1 - opening.1).abs() <= TOLERANCE_MM;
            let touches = part_span.0 <= run_span.1 + TOLERANCE_MM && part_span.1 >= run_span.0 - TOLERANCE_MM;
            let shares_depth = overlaps(part_depth, run_depth);
            if same_plane && same_opening && touches && shares_depth {
                run.ids.push(id);
                run.box_ = (run.box_.0.min(part.0), run.box_.1.max(part.1));
                merged = true;
                break;
            }
        }
        if !merged {
            runs.push(Run { ids: vec![id], axis, box_: part, opening });
        }
    }
    for run in &runs {
        let width = span(run.box_, run.axis);
        let opening = run.opening.1 - run.opening.0;
        let measured = width.1 - width.0;
        let target = opening - 2.0 * gap;
        let name = if run.ids.len() == 1 {
            node_name(project, run.ids[0])
        } else {
            run.ids.iter().map(|id| node_name(project, *id)).collect::<Vec<_>>().join(", ")
        };
        let suggestion = |target: f64| -> Vec<SuggestedCommand> {
            let [id] = run.ids.as_slice() else {
                return Vec::new();
            };
            let Some(panel) = project.panel(*id) else {
                return Vec::new();
            };
            let Some(dimension) = dimension_along(project, product, *id) else {
                return Vec::new();
            };
            let size = panel.nominal_size();
            let (length, width) = (size.length(), size.width());
            let (length, width) = match dimension {
                crate::class_rules::Dimension::Length => (micrometres(target), Some(width)),
                crate::class_rules::Dimension::Width => (Some(length), micrometres(target)),
                crate::class_rules::Dimension::Thickness => return Vec::new(),
            };
            let (Some(length), Some(width)) = (length, width) else {
                return Vec::new();
            };
            let Ok(nominal_size) = PanelNominalSize::new(length, width) else {
                return Vec::new();
            };
            suggest("panel.resize", &PanelResize { panel: *id, nominal_size })
        };
        if measured > opening + TOLERANCE_MM {
            push(
                out,
                Code::ShelfFit,
                Severity::Error,
                run.ids.clone(),
                Message::FindingShelfWide,
                vec![name, mm_text(measured - opening), mm_text(opening)],
                suggestion(target),
            );
        } else if target - measured > loose + TOLERANCE_MM {
            push(
                out,
                Code::ShelfFit,
                Severity::Warning,
                run.ids.clone(),
                Message::FindingShelfLoose,
                vec![name, mm_text(target - measured), mm_text(opening)],
                suggestion(target),
            );
        }
    }
}

/// `rail_place`: a hanging rail runs along the width, sits in its compartment and hangs where the
/// workshop hangs it.
fn rail_place(
    project: &Project,
    product: Id,
    envelope: &Envelope,
    parts: &[Id],
    profile: &WorkshopProfile,
    out: &mut Vec<Finding>,
) {
    let drop_wanted = profile.rail_drop.millimetres_f64();
    let drop_slack = profile.rail_tolerance.millimetres_f64();
    let clearance = profile.rail_clearance.millimetres_f64();
    let horizontals: Vec<(Id, (DVec3, DVec3))> = parts
        .iter()
        .filter(|id| is_a(project, **id, ClassCode::HORIZONTAL_PANEL))
        .filter_map(|id| box_in(project, product, *id).map(|box_| (*id, box_)))
        .collect();
    let uprights: Vec<(DVec3, DVec3)> = parts
        .iter()
        .filter(|id| is_a(project, **id, ClassCode::VERTICAL_PANEL))
        .filter_map(|id| box_in(project, product, *id))
        .collect();
    for id in parts.iter().filter(|id| is_a(project, **id, ClassCode::HANGING_RAIL)) {
        let Some(rail) = box_in(project, product, *id) else {
            continue;
        };
        let name = node_name(project, *id);
        let x_span = (rail.0.x, rail.1.x);
        let y_span = (rail.0.y, rail.1.y);
        let z_span = (rail.0.z, rail.1.z);
        let centre = (rail.0.z + rail.1.z) / 2.0;
        let along_x = (rail.1.x - rail.0.x) >= (rail.1.y - rail.0.y);
        let mut outside = !along_x;
        let mut left: Option<f64> = None;
        let mut right: Option<f64> = None;
        for box_ in &uprights {
            if !overlaps(z_span, (box_.0.z, box_.1.z)) {
                continue;
            }
            let upright_span = (box_.0.x, box_.1.x);
            if overlaps(x_span, upright_span) {
                outside = true;
            } else if upright_span.1 <= x_span.0 + TOLERANCE_MM {
                left = Some(left.map_or(upright_span.1, |current: f64| current.max(upright_span.1)));
            } else if upright_span.0 >= x_span.1 - TOLERANCE_MM {
                right = Some(right.map_or(upright_span.0, |current: f64| current.min(upright_span.0)));
            }
        }
        let compartment = match (left, right) {
            (Some(left), Some(right)) => (left, right),
            _ => (0.0, envelope.x().millimetres_f64()),
        };
        if x_span.0 < compartment.0 - TOLERANCE_MM || x_span.1 > compartment.1 + TOLERANCE_MM {
            outside = true;
        }
        let depth = envelope.y().millimetres_f64();
        if y_span.0 < -TOLERANCE_MM || y_span.1 > depth + TOLERANCE_MM {
            outside = true;
        }
        if outside {
            push(out, Code::RailPlace, Severity::Error, vec![*id], Message::FindingRailOutside, vec![name], Vec::new());
            continue;
        }
        let above = horizontals
            .iter()
            .filter(|(shelf, box_)| *shelf != *id && upper_overlap(rail, *box_))
            .min_by(|a, b| a.1.0.z.partial_cmp(&b.1.0.z).unwrap_or(Ordering::Equal));
        let top = above.map_or(envelope.z().millimetres_f64(), |(_, box_)| box_.0.z);
        let drop = top - centre;
        if (drop - drop_wanted).abs() > drop_slack + TOLERANCE_MM {
            push(
                out,
                Code::RailPlace,
                Severity::Warning,
                vec![*id],
                Message::FindingRailDrop,
                vec![name.clone(), mm_text(drop), mm_text(drop_wanted)],
                rail_fix(project, *id, top - drop_wanted - centre),
            );
        }
        for (shelf, box_) in &horizontals {
            if *shelf == *id || !overlaps(x_span, (box_.0.x, box_.1.x)) || !overlaps(y_span, (box_.0.y, box_.1.y)) {
                continue;
            }
            if box_.1.z <= z_span.0 + TOLERANCE_MM {
                let clear = z_span.0 - box_.1.z;
                if clear < clearance - TOLERANCE_MM {
                    push(
                        out,
                        Code::RailPlace,
                        Severity::Warning,
                        vec![*id, *shelf],
                        Message::FindingRailClearance,
                        vec![name.clone(), mm_text(clear), mm_text(clearance)],
                        Vec::new(),
                    );
                }
            }
        }
    }
}

/// Whether a horizontal part stands above the rail and shares its footprint.
fn upper_overlap(rail: (DVec3, DVec3), shelf: (DVec3, DVec3)) -> bool {
    shelf.0.z >= rail.1.z - TOLERANCE_MM
        && overlaps((rail.0.x, rail.1.x), (shelf.0.x, shelf.1.x))
        && overlaps((rail.0.y, rail.1.y), (shelf.0.y, shelf.1.y))
}

/// The placement that moves a rail by `delta` millimetres along the world's vertical.
fn rail_fix(project: &Project, id: Id, delta: f64) -> Vec<SuggestedCommand> {
    if !delta.is_finite() || delta.abs() <= TOLERANCE_MM {
        return Vec::new();
    }
    let (Some(parent), Some(node)) = (project.parent_of(id), project.node(id)) else {
        return Vec::new();
    };
    let Some(parent_world) = project.world_placement(parent) else {
        return Vec::new();
    };
    let local = parent_world.rotation().inverse() * DVec3::new(0.0, 0.0, delta);
    let placement = node.placement();
    let Ok(placement) = Placement::new(placement.translation() + local, placement.rotation()) else {
        return Vec::new();
    };
    suggest("node.placement.set", &NodePlacementSet { node: id, placement, unmeasured: false })
}

/// The outward direction of one edge of a rectangular panel, in the panel's own frame.
fn edge_normal(edge: RectEdge) -> DVec3 {
    match edge {
        RectEdge::Bottom => -DVec3::Y,
        RectEdge::Right => DVec3::X,
        RectEdge::Top => DVec3::Y,
        RectEdge::Left => -DVec3::X,
    }
}

/// `edge_band`: a maker sees the front end of every carcass board and every edge of a front.
fn edge_band(project: &Project, product: Id, parts: &[Id], out: &mut Vec<Finding>) {
    let Some(product_world) = project.world_placement(product) else {
        return;
    };
    let front = product_world.transform_vector(DVec3::Y);
    for id in parts {
        let Some(panel) = project.panel(*id) else {
            continue;
        };
        let Some(traits) = traits_of(project, *id) else {
            continue;
        };
        if !traits.operations().contains(Operation::EdgeBand) {
            continue;
        }
        if matches!(panel.outline(), PanelOutline::Contour { .. }) {
            continue;
        }
        let Some(world) = project.world_placement(*id) else {
            continue;
        };
        let closes = traits.opening() == Some(Opening::Closes);
        let banding = panel.edge_banding().first().map(|band| (band.material(), band.included_in_size()));
        for edge in RectEdge::ALL {
            let normal = world.transform_vector(edge_normal(edge));
            let visible = closes || normal.dot(front) > 1.0 - PARALLEL;
            let banded = panel.has_band_on(EdgeRef::Rect { edge: edge.id() });
            match (visible, banded) {
                (true, false) => {
                    let commands = banding.map_or_else(Vec::new, |(material, included_in_size)| {
                        suggest(
                            "panel.edge_banding.set",
                            &PanelEdgeBandingSet { panel: *id, edge: edge.id(), material, included_in_size },
                        )
                    });
                    push(
                        out,
                        Code::EdgeBand,
                        Severity::Warning,
                        vec![*id],
                        Message::FindingEdgeMissing,
                        vec![node_name(project, *id), edge.label().to_owned()],
                        commands,
                    );
                }
                (false, true) => push(
                    out,
                    Code::EdgeBand,
                    Severity::Info,
                    vec![*id],
                    Message::FindingEdgeHidden,
                    vec![node_name(project, *id), edge.label().to_owned()],
                    Vec::new(),
                ),
                _ => {}
            }
        }
    }
}

/// `door_gap`: the fronts of one opening share it, and the gap between them is the workshop's.
///
/// Drawer fronts (classes `10.26` and `10.27`) close their own drawer bay and are exempt from the
/// product-envelope width rule: a stack of four 552 mm drawer fronts in a 2860 mm product opening is
/// not four undersized doors (X174). Their pairwise gaps and overlaps are still checked.
fn door_gap(
    project: &Project,
    product: Id,
    envelope: &Envelope,
    parts: &[Id],
    profile: &WorkshopProfile,
    out: &mut Vec<Finding>,
) {
    let gap = profile.door_gap.millimetres_f64();
    let tolerance = profile.door_tolerance.millimetres_f64();
    let opening = envelope.x().millimetres_f64();
    let mut fronts: Vec<(Id, (DVec3, DVec3))> = parts
        .iter()
        .filter(|id| traits_of(project, **id).and_then(|traits| traits.opening()) == Some(Opening::Closes))
        .filter_map(|id| box_in(project, product, *id).map(|box_| (*id, box_)))
        .collect();
    fronts.sort_by(|first, second| first.1.0.x.partial_cmp(&second.1.0.x).unwrap_or(Ordering::Equal));
    let mut row: Vec<(Id, (DVec3, DVec3))> = Vec::new();
    for front in fronts {
        if let Some(last) = row.last() {
            let adjacent = overlaps((last.1.0.z, last.1.1.z), (front.1.0.z, front.1.1.z))
                && overlaps((last.1.0.y, last.1.1.y), (front.1.0.y, front.1.1.y))
                && front.1.0.x - last.1.1.x <= ROW_GAP_MM;
            if !adjacent {
                check_row(project, product, &row, row_opening(project, &row, opening), gap, tolerance, out);
                row.clear();
            }
        }
        row.push(front);
    }
    check_row(project, product, &row, row_opening(project, &row, opening), gap, tolerance, out);
    for (front, _) in parts
        .iter()
        .filter(|id| traits_of(project, **id).and_then(|traits| traits.opening()) == Some(Opening::Closes))
        .filter_map(|id| box_in(project, product, *id).map(|box_| (*id, box_)))
    {
        for side in parts.iter().filter(|id| is_a(project, **id, ClassCode::VERTICAL_PANEL)) {
            if project.parts_overlap(front, *side, None) {
                push(
                    out,
                    Code::DoorGap,
                    Severity::Error,
                    vec![front, *side],
                    Message::FindingDoorOverlap,
                    vec![node_name(project, front), node_name(project, *side)],
                    Vec::new(),
                );
            }
        }
    }
}

/// The opening one row of fronts closes, or `None` when the row is drawer fronts whose own bay the
/// product envelope does not describe.
fn row_opening(project: &Project, row: &[(Id, (DVec3, DVec3))], product_opening: f64) -> Option<f64> {
    if !row.is_empty() && row.iter().all(|(id, _)| is_drawer_front(project, *id)) {
        None
    } else {
        Some(product_opening)
    }
}

/// Checks one row of fronts against the opening it shares.
fn check_row(
    project: &Project,
    product: Id,
    row: &[(Id, (DVec3, DVec3))],
    opening: Option<f64>,
    gap: f64,
    tolerance: f64,
    out: &mut Vec<Finding>,
) {
    let Some(first) = row.first() else {
        return;
    };
    if row.len() == 1 {
        let Some(opening) = opening else {
            return;
        };
        let width = first.1.1.x - first.1.0.x;
        let wanted = opening - 2.0 * gap;
        if (width - wanted).abs() > tolerance + TOLERANCE_MM {
            push(
                out,
                Code::DoorGap,
                Severity::Warning,
                vec![first.0],
                Message::FindingDoorSize,
                vec![node_name(project, first.0), mm_text(width), mm_text(wanted)],
                resize_along(project, product, first.0, wanted),
            );
        }
        return;
    }
    for pair in row.windows(2) {
        let (Some(left), Some(right)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        let measured = right.1.0.x - left.1.1.x;
        if measured < -TOLERANCE_MM {
            push(
                out,
                Code::DoorGap,
                Severity::Error,
                vec![left.0, right.0],
                Message::FindingDoorOverlap,
                vec![node_name(project, left.0), node_name(project, right.0)],
                Vec::new(),
            );
        } else if (measured - gap).abs() > tolerance + TOLERANCE_MM {
            push(
                out,
                Code::DoorGap,
                Severity::Warning,
                vec![left.0, right.0],
                Message::FindingDoorGap,
                vec![node_name(project, left.0), node_name(project, right.0), mm_text(measured), mm_text(gap)],
                Vec::new(),
            );
        }
    }
    let Some(opening) = opening else {
        return;
    };
    let count = row.len() as f64;
    let wanted = (opening - (count - 1.0) * gap) / count;
    for (front, box_) in row {
        let width = box_.1.x - box_.0.x;
        if (width - wanted).abs() > tolerance + TOLERANCE_MM {
            push(
                out,
                Code::DoorGap,
                Severity::Warning,
                vec![*front],
                Message::FindingDoorSize,
                vec![node_name(project, *front), mm_text(width), mm_text(wanted)],
                resize_along(project, product, *front, wanted),
            );
        }
    }
}

/// A `panel.resize` that puts one dimension at `target` millimetres.
fn resize_along(project: &Project, product: Id, id: Id, target: f64) -> Vec<SuggestedCommand> {
    let Some(panel) = project.panel(id) else {
        return Vec::new();
    };
    let Some(dimension) = dimension_along(project, product, id) else {
        return Vec::new();
    };
    let size = panel.nominal_size();
    let (length, width) = match dimension {
        crate::class_rules::Dimension::Length => (micrometres(target), Some(size.width())),
        crate::class_rules::Dimension::Width => (Some(size.length()), micrometres(target)),
        crate::class_rules::Dimension::Thickness => return Vec::new(),
    };
    let (Some(length), Some(width)) = (length, width) else {
        return Vec::new();
    };
    let Ok(nominal_size) = PanelNominalSize::new(length, width) else {
        return Vec::new();
    };
    suggest("panel.resize", &PanelResize { panel: id, nominal_size })
}

/// Whether a part with nominal `length` x `width` fits `sheet` in one of the two turns a saw
/// allows.
///
/// The document stores no grain direction yet (ADR 0216), so both quarter turns are allowed; the
/// day grain is document data this rule reads it and drops the turn the grain forbids. This is the
/// one size rule `sheet_fit` and the Blueprint feasibility gate both read.
pub fn part_fits_sheet(length: Length, width: Length, sheet: Sheet) -> bool {
    let length = length.millimetres_f64();
    let width = width.millimetres_f64();
    let sheet_length = sheet.length.millimetres_f64();
    let sheet_width = sheet.width.millimetres_f64();
    (length <= sheet_length + TOLERANCE_MM && width <= sheet_width + TOLERANCE_MM)
        || (length <= sheet_width + TOLERANCE_MM && width <= sheet_length + TOLERANCE_MM)
}

/// The sheet a panel made from `material` is cut from: the catalogue board's own sheet when it
/// names one, otherwise the workshop profile's sheet.
pub fn sheet_for_board(catalogue: &Catalogue, material: Option<ItemId>, profile: &WorkshopProfile) -> Sheet {
    material
        .and_then(|id| catalogue.board(id))
        .and_then(|board| board.sheet)
        .map(|sheet| Sheet { length: sheet.length, width: sheet.width })
        .unwrap_or(profile.sheet)
}

/// A Blueprint material resolved to the sheet it is cut from and, when the catalogue knows a stock
/// overlay for that board, how many sheets are on hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialSheet {
    /// The resolved board, when the material named one the catalogue carries.
    pub material: Option<ItemId>,
    /// The sheet the part is cut from.
    pub sheet: Sheet,
    /// The largest stock count any overlay reports for the board, when one does.
    pub available: Option<u64>,
}

/// Resolves a Blueprint's free-form material reference (`1-2`, a board's name, slug or workshop
/// material text) to the catalogue board's sheet; an unknown name keeps the profile's fallback.
pub fn material_sheet(catalogue: &Catalogue, material: Option<&str>, profile: &WorkshopProfile) -> MaterialSheet {
    let Some(material) = material.map(str::trim).filter(|value| !value.is_empty()) else {
        return MaterialSheet { material: None, sheet: profile.sheet, available: None };
    };
    let id = material.parse::<ItemId>().ok().filter(|id| catalogue.board(*id).is_some()).or_else(|| {
        let wanted = material.to_lowercase();
        let boards: Vec<ItemId> =
            catalogue.boards().filter(|board| board.sheet.is_some()).map(|board| board.id).collect();
        boards
            .iter()
            .copied()
            .find(|id| {
                catalogue.item(*id).is_some_and(|item| {
                    item.name().to_lowercase() == wanted || item.slug().as_str().to_lowercase() == wanted
                })
            })
            .or_else(|| {
                boards.iter().copied().find(|id| {
                    catalogue
                        .item(*id)
                        .and_then(|item| catalogue.text(item, catalog::MATERIAL_SLUG))
                        .is_some_and(|text| text.to_lowercase() == wanted)
                })
            })
    });
    let Some(id) = id else {
        return MaterialSheet { material: None, sheet: profile.sheet, available: None };
    };
    let sheet = sheet_for_board(catalogue, Some(id), profile);
    let available = catalogue.stocks(id).map(catalog::OnHand::count).max();
    MaterialSheet { material: Some(id), sheet, available }
}

/// `sheet_fit`: a part cut from a sheet fits it in one of the two turns a saw allows, read through
/// the one [`part_fits_sheet`] rule and the catalogue's face material.
fn sheet_fit(
    project: &Project,
    directory: &Catalogue,
    parts: &[Id],
    profile: &WorkshopProfile,
    out: &mut Vec<Finding>,
) {
    for id in parts {
        let Some(panel) = project.panel(*id) else {
            continue;
        };
        let Some(traits) = traits_of(project, *id) else {
            continue;
        };
        if traits.nesting() != Nesting::Member {
            continue;
        }
        let sheet = sheet_for_board(directory, panel.material(), profile);
        let size = panel.nominal_size();
        let length = size.length();
        let width = size.width();
        if !part_fits_sheet(length, width, sheet) {
            push(
                out,
                Code::SheetFit,
                Severity::Error,
                vec![*id],
                Message::FindingSheet,
                vec![
                    node_name(project, *id),
                    mm_text(length.millimetres_f64()),
                    mm_text(width.millimetres_f64()),
                    mm_text(sheet.length.millimetres_f64()),
                    mm_text(sheet.width.millimetres_f64()),
                ],
                Vec::new(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Arc;

    use catalog::Catalogue;
    use geom::DQuat;
    use model::{
        Constructive, Container, EdgeBanding, FastenSpan, Fastening, Geometry, ItemId, MachiningAnchor,
        MachiningParams, Mesh, PanelNominalSize, Path, Placement, PropertyValue, SYSTEM_CLASS, WorkshopProfile,
    };
    use testkit::{
        sample_band_thickness, sample_band_width, sample_catalog, sample_edge_material_id, sample_material_id,
        sample_project,
    };
    use units::Length;

    use super::*;
    use crate::Session;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn flat(x: f64, y: f64, z: f64) -> Placement {
        Placement::new(DVec3::new(x, y, z), DQuat::IDENTITY).expect("a placement")
    }

    /// The post stance: the board's zero at the bottom, its thickness along the product's X.
    fn post(x: f64, y: f64, z: f64) -> Placement {
        Placement::new(DVec3::new(x, y, z), DQuat::from_rotation_y(-std::f64::consts::FRAC_PI_2))
            .expect("a post placement")
    }

    /// The wall stance: length up, width across the product's X, thickness along Y.
    fn wall(x: f64, y: f64, z: f64) -> Placement {
        Placement::new(DVec3::new(x, y, z), DQuat::from_xyzw(-0.5, -0.5, -0.5, 0.5)).expect("a wall placement")
    }

    fn size(length: i64, width: i64) -> PanelNominalSize {
        PanelNominalSize::new(mm(length), mm(width)).expect("a nominal size")
    }

    fn band(project: &mut Project, panel: Id, edge: RectEdge) {
        let banding =
            EdgeBanding::new(edge.id(), sample_edge_material_id(), true, sample_band_thickness(), sample_band_width())
                .expect("a banding");
        project.set_edge_banding(panel, banding).expect("the banding of one edge");
    }

    /// One clean cabinet: a bottom, two sides, a top, a back, a shelf and a pair of fronts.
    ///
    /// It is the scene every fixture starts from, so a finding in a test is the one thing the test
    /// changed and not a second mistake the scene carried all along.
    struct Cabinet {
        project: Project,
        product: Id,
        shelf: Id,
        left_front: Id,
    }

    impl Cabinet {
        fn clean() -> Self {
            let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
            let mut project = Project::new(root).expect("a project");
            let root = project.root().id();
            let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("an envelope");
            let product = project
                .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
                .expect("a product");
            let mut add = |name: &str,
                           length: i64,
                           width: i64,
                           thickness: i64,
                           class: ClassCode,
                           placement: Placement| {
                let id = project
                    .add_panel(product, name, size(length, width), Some(sample_material_id()), mm(thickness), placement)
                    .expect("a panel");
                project.set_property(id, SYSTEM_CLASS, PropertyValue::class(class)).expect("the class of a part");
                id
            };
            let bottom = add("Bottom", 600, 538, 18, ClassCode::HORIZONTAL_PANEL, flat(0.0, 4.0, 0.0));
            let left = add("Side left", 684, 538, 18, ClassCode::VERTICAL_PANEL, post(600.0, 4.0, 18.0));
            let right = add("Side right", 684, 538, 18, ClassCode::VERTICAL_PANEL, post(18.0, 4.0, 18.0));
            let top = add("Top", 600, 538, 18, ClassCode::HORIZONTAL_PANEL, flat(0.0, 4.0, 702.0));
            let _back = add("Back", 720, 600, 4, ClassCode::BACK_PANEL, wall(0.0, 0.0, 0.0));
            let shelf = add("Shelf", 564, 538, 18, ClassCode::HORIZONTAL_PANEL, flat(18.0, 4.0, 351.0));
            let door = "10.20".parse::<ClassCode>().expect("the hinged door row");
            let left_front = add("Front left", 684, 299, 18, door, wall(0.0, 542.0, 18.0));
            let right_front = add("Front right", 684, 299, 18, door, wall(301.0, 542.0, 18.0));
            for panel in [bottom, top, shelf, left, right] {
                band(&mut project, panel, RectEdge::Top);
            }
            for panel in [left_front, right_front] {
                for edge in RectEdge::ALL {
                    band(&mut project, panel, edge);
                }
            }
            Self { project, product, shelf, left_front }
        }

        fn add(
            &mut self,
            name: &str,
            length: i64,
            width: i64,
            thickness: i64,
            class: ClassCode,
            placement: Placement,
        ) -> Id {
            let id = self
                .project
                .add_panel(
                    self.product,
                    name,
                    size(length, width),
                    Some(sample_material_id()),
                    mm(thickness),
                    placement,
                )
                .expect("a panel");
            self.project.set_property(id, SYSTEM_CLASS, PropertyValue::class(class)).expect("the class");
            id
        }

        fn session(&self) -> Session {
            Session::with_directory(self.project.clone(), sample_catalog()).with_contact(Arc::new(contact_parry::Parry))
        }

        fn findings(&self) -> Vec<Finding> {
            self.session().inspect()
        }

        fn codes(&self) -> Vec<&'static str> {
            self.findings().iter().map(|finding| finding.code.id()).collect()
        }
    }

    /// A directory whose side-panel row answers a 12 mm board as well as an 18 mm one.
    ///
    /// The starter's own table stops at 16 mm, so a test that wants a bore to split a thin board
    /// names its own grid — which is the point: the number is the workshop's (ADR 0260).
    fn thin_board_catalogue() -> Catalogue {
        use catalog::{AxisDomain, AxisKey, AxisType, RuleCell, RuleField, RuleOwner, RuleTable, RuleTableParts};
        let length = |value: i64| Length::from_micrometres(value * 1_000);
        let key = |text: &str| catalog::Slug::new(text).expect("a slug");
        let mut cells = Vec::new();
        for thickness in [12, 14, 16, 18, 20, 22] {
            cells.push(RuleCell::new(
                [AxisKey::point(catalog::AxisValue::Length(length(thickness)))],
                [
                    (key("length"), catalog::RuleValue::Length(length(thickness + 2))),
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
            id: key("side-panel-pattern"),
            label: "A side panel row".to_owned(),
            family: catalog::RuleFamily::Fastener,
            rule: key("side-panel-pattern"),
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
                RuleField::new(key("length"), catalog::FieldType::Length, true),
                RuleField::new(key("pattern"), catalog::FieldType::Positions, true),
                RuleField::new(key("min-wall"), catalog::FieldType::Length, true),
                RuleField::new(key("engagement"), catalog::FieldType::Length, true),
            ],
            cells,
        })
        .expect("a complete table");
        catalog::Starter::new()
            .board("chipboard", 1, "Board 18", "chipboard", mm(18))
            .decor("white")
            .board("chipboard", 2, "Board 12", "chipboard", mm(12))
            .decor("white")
            .fastener(302, "Dowel 8 x 30", mm(30), mm(8), "side-panel-pattern")
            .fastener(303, "Dowel 8 x 45", mm(45), mm(8), "side-panel-pattern")
            .currency(catalog::Currency::new("RUB", 100).ok())
            .catalogue()
            .expect("the package builds")
            .with_rules([table])
            .expect("the table names the directory's own rule")
    }

    #[test]
    fn a_bore_that_leaves_no_wall_in_a_thin_board_is_an_error() {
        // A Ø7 confirmat and four millimetres of wall on each side need fifteen; a twelve-millimetre
        // board has twelve (O35, `docs/domain/fasteners.md` §4). The numbers come from the record and
        // from the workshop's own rule table, never from a constant in code.
        let mut project = sample_project();
        let root = project.root().id();
        let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("an envelope");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        let board = ItemId::new(1, 2).expect("the thin board");
        let side = project
            .add_panel(product, "Side", size(700, 500), Some(board), mm(12), post(600.0, 4.0, 18.0))
            .expect("a side");
        project.set_property(side, SYSTEM_CLASS, PropertyValue::class(ClassCode::VERTICAL_PANEL)).expect("a class");
        let record = ItemId::new(1, 302).expect("the confirmat");
        let anchor = MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Top.id() });
        project
            .add_machining(side, anchor, MachiningParams::Fasten(Fastening::new(record, FastenSpan::Whole)))
            .expect("a run along the side's edge");
        let session = Session::with_directory(project, thin_board_catalogue());
        let finding = session
            .inspect()
            .into_iter()
            .find(|finding| finding.code == Code::FastenFit)
            .expect("the bore would split the board");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.nodes, vec![side], "the panel that carries the bore is the one blamed");
        let text = finding.text(text::Lang::En);
        assert!(text.contains("Dowel 8 x 30") && text.contains("Side"), "{text}");
        assert!(text.contains("16") && text.contains("12"), "both numbers are in the sentence: {text}");
    }

    /// One panel with a run of `record` along its top edge, and the findings of that scene.
    fn findings_of_a_run(record: ItemId) -> Vec<Finding> {
        findings_of_a_run_with(record, thin_board_catalogue())
    }

    /// The same scene read through `catalogue`, so a test can give the record a model.
    fn findings_of_a_run_with(record: ItemId, catalogue: Catalogue) -> Vec<Finding> {
        let mut project = sample_project();
        let root = project.root().id();
        let envelope = Envelope::new(mm(600), mm(560), mm(720)).expect("an envelope");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        let board = ItemId::new(1, 1).expect("the 18 mm board");
        let side = project
            .add_panel(product, "Side", size(700, 500), Some(board), mm(18), post(600.0, 4.0, 18.0))
            .expect("a side");
        project.set_property(side, SYSTEM_CLASS, PropertyValue::class(ClassCode::VERTICAL_PANEL)).expect("a class");
        let anchor = MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Top.id() });
        project
            .add_machining(side, anchor, MachiningParams::Fasten(Fastening::new(record, FastenSpan::Whole)))
            .expect("a run along the side's edge");
        Session::with_directory(project, catalogue).inspect()
    }

    /// The thin-board directory with `record` carrying a part document, which `inspect` never reads.
    fn catalogue_with_a_model(record: ItemId) -> Catalogue {
        let base = thin_board_catalogue();
        let part = catalog::PartRef::new(
            catalog::PartPath::new("parts/confirmat-7x50.z3l").expect("a path"),
            catalog::ContentHash::new("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08")
                .expect("a digest"),
            None,
        );
        let items = base
            .items()
            .map(|item| if item.id() == record { item.clone().with_part(part.clone()) } else { item.clone() });
        let registries = catalog::Registries {
            kinds: base.kinds().clone(),
            properties: base.properties().clone(),
            families: base.families().clone(),
            systems: base.systems().clone(),
            sets: base.sets().clone(),
            units: base.units().clone(),
            folders: base.folders().clone(),
            axes: base.axes().clone(),
        };
        let rules: Vec<_> = base.rules().iter().cloned().collect();
        Catalogue::new(items, registries)
            .expect("the directory builds")
            .with_rules(rules)
            .expect("the directory's rules build")
    }

    #[test]
    fn a_fastener_with_a_model_is_not_measured_by_its_article_numbers() {
        // The owner's decision, 2026-12-07: the line in the model drills, and the article's
        // diameter and length are not its bores (O39, ADR 0272). A 45 mm dowel would fail the length
        // check without a model; with one, the catalogue has no second answer to give.
        let record = ItemId::new(1, 303).expect("the 45 mm dowel");
        let findings = findings_of_a_run_with(record, catalogue_with_a_model(record));
        assert!(
            !findings.iter().any(|finding| finding.code == Code::FastenFit),
            "the model's line owns the bores: {:?}",
            findings.iter().map(|finding| (finding.code.id(), finding.text(text::Lang::En))).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_fastener_longer_than_the_stack_it_crosses_is_an_error() {
        // The owner's rule, 2026-12-05: the stack a run reaches into is the host's thickness plus the
        // depth the workshop bites into the panel behind it — eighteen and twelve here. A 30 mm dowel
        // reaches exactly that far; a 45 mm one would go through and out the other side.
        let fits: Vec<&'static str> = findings_of_a_run(ItemId::new(1, 302).expect("the 30 mm dowel"))
            .iter()
            .filter(|finding| finding.code == Code::FastenFit)
            .map(|finding| finding.code.id())
            .collect();
        assert!(fits.is_empty(), "a dowel that stops inside the stack is not a FastenFit finding");
        let long = findings_of_a_run(ItemId::new(1, 303).expect("the 45 mm dowel"));
        assert!(
            long.iter().any(|finding| finding.code == Code::FastenFit),
            "the 45 mm dowel is longer than the stack: {:?}",
            long.iter().map(|finding| (finding.code.id(), finding.text(text::Lang::En))).collect::<Vec<_>>()
        );
        let finding = long.into_iter().find(|finding| finding.code == Code::FastenFit).expect("the finding");
        assert_eq!(finding.severity, Severity::Error);
        let text = finding.text(text::Lang::En);
        assert!(text.contains("Dowel 8 x 45") && text.contains("Side"), "it names the record and the panel: {text}");
        assert!(text.contains("30"), "and the stack it cannot fit: {text}");
    }

    /// A joint between the fixture's shelf and its front panel.
    fn joint_between(project: &mut Project, shelf: Id, front: Id, edge: u32) -> Id {
        project
            .add_connection(model::ConnectionDraft {
                fastener: ItemId::new(1, 302).expect("the dowel"),
                joints: vec![
                    model::Joint::new(
                        shelf,
                        MachiningAnchor::edge(EdgeRef::Rect { edge: model::EdgeId::new(edge).expect("an edge") }),
                    ),
                    model::Joint::new(front, MachiningAnchor::face(model::FaceSide::B)),
                ],
                span: FastenSpan::Whole,
                rule: None,
                plug: model::Plug::Auto,
                patch: false,
            })
            .expect("a joint")
    }

    #[test]
    fn a_joint_that_names_a_deleted_panel_is_kept_and_reported() {
        // §5: a dangling joint a person can read is cheaper than a line that vanished with a board.
        let mut project = sample_project();
        let shelf = Id::new(2).expect("the fixture's shelf");
        let front = Id::new(4).expect("the fixture's front");
        let joint = joint_between(&mut project, shelf, front, 2);
        project.remove_nodes(&[front]).expect("a deleted board");
        let session = Session::with_directory(project, sample_catalog());

        let findings = session.inspect();
        let lost: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::ConnectionLost).collect();
        assert_eq!(lost.len(), 1, "the missing panel is reported: {:?}", findings.len());
        assert_eq!(lost[0].severity, Severity::Error);
        let text = lost[0].text(text::Lang::En);
        assert!(text.contains(&joint.get().to_string()), "the joint names itself: {text}");
        assert!(text.contains(&front.get().to_string()), "and the panel it cannot find: {text}");
        assert!(session.project().connection(joint).is_some(), "the record is kept");
    }

    #[test]
    fn a_joint_that_measures_a_patch_the_panels_do_not_share_places_nothing_and_says_so() {
        use geom::{DQuat, DVec3};
        let mut project = sample_project();
        let root = project.root().id();
        let size = model::PanelNominalSize::new(mm(700), mm(500)).expect("a size");
        let shelf = project.add_panel(root, "Shelf", size, None, mm(18), Placement::IDENTITY).expect("a shelf");
        let standing = Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2))
            .expect("a standing board");
        let side = project.add_panel(root, "Side", size, None, mm(18), standing).expect("a side");
        let joint = project
            .add_connection(model::ConnectionDraft {
                fastener: ItemId::new(1, 302).expect("the dowel"),
                joints: vec![
                    model::Joint::new(
                        shelf,
                        MachiningAnchor::edge(EdgeRef::Rect { edge: model::EdgeId::new(1).expect("an edge") }),
                    ),
                    model::Joint::new(side, MachiningAnchor::face(model::FaceSide::B)),
                ],
                span: FastenSpan::Whole,
                rule: None,
                plug: model::Plug::Auto,
                patch: true,
            })
            .expect("a joint that measures the patch");

        let touching = Session::with_directory(project.clone(), sample_catalog()).inspect();
        assert!(
            !touching.iter().any(|finding| finding.code == Code::ConnectionPatch),
            "the two boards touch, so the patch is measured"
        );

        project
            .set_node_placement(side, Placement::new(DVec3::new(100.0, 60.0, 0.0), DQuat::IDENTITY).expect("moved"))
            .expect("the side steps away");
        let findings = Session::with_directory(project, sample_catalog()).inspect();
        let patch: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::ConnectionPatch).collect();
        assert_eq!(patch.len(), 1, "the empty patch is reported once");
        assert_eq!(patch[0].severity, Severity::Warning);
        let text = patch[0].text(text::Lang::En);
        assert!(
            text.contains(&joint.get().to_string()) && text.contains("Shelf"),
            "it names the joint and the board: {text}"
        );
    }

    #[test]
    fn two_joints_on_one_end_are_a_warning() {
        let mut project = sample_project();
        let shelf = Id::new(2).expect("the fixture's shelf");
        let front = Id::new(4).expect("the fixture's front");
        let first = joint_between(&mut project, shelf, front, 2);
        let second = joint_between(&mut project, shelf, front, 2);
        let session = Session::with_directory(project, sample_catalog());

        let findings = session.inspect();
        let stacks: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::ConnectionStack).collect();
        assert_eq!(stacks.len(), 1, "one pair, one finding");
        assert_eq!(stacks[0].severity, Severity::Warning);
        let text = stacks[0].text(text::Lang::En);
        assert!(text.contains(&first.get().to_string()) && text.contains(&second.get().to_string()), "{text}");
        assert!(stacks[0].nodes.contains(&shelf), "the end they share is named");
    }

    #[test]
    fn a_clean_cabinet_has_no_finding() {
        let cabinet = Cabinet::clean();
        assert!(
            cabinet.findings().is_empty(),
            "a clean piece reports nothing: {:?}",
            cabinet.findings().iter().map(|f| (f.code.id(), f.text(text::Lang::En))).collect::<Vec<_>>()
        );
        assert_eq!(cabinet.codes(), Vec::<&str>::new());
    }

    #[test]
    fn a_part_outside_the_envelope_is_an_error() {
        let mut cabinet = Cabinet::clean();
        let far = cabinet.add("Far shelf", 100, 100, 18, ClassCode::HORIZONTAL_PANEL, flat(900.0, 4.0, 100.0));
        let findings = cabinet.findings();
        assert!(
            findings.iter().any(|finding| finding.code == Code::EnvelopeOut && finding.nodes.contains(&far)),
            "the part beyond +X is the finding: {:?}",
            cabinet.codes()
        );
        assert_eq!(findings.iter().filter(|finding| finding.code == Code::EnvelopeOut).count(), 1);
    }

    #[test]
    fn two_parts_in_one_place_are_an_error() {
        let mut cabinet = Cabinet::clean();
        let copy = cabinet.add("Copy", 564, 538, 18, ClassCode::HORIZONTAL_PANEL, flat(18.0, 4.0, 351.0));
        let findings = cabinet.findings();
        let overlap = findings.iter().find(|finding| finding.code == Code::BodyOverlap).expect("the copy overlaps");
        assert!(overlap.nodes.contains(&copy) && overlap.nodes.contains(&cabinet.shelf));
        assert_eq!(overlap.severity, Severity::Error);
    }

    #[test]
    fn a_shelf_wider_than_its_opening_is_an_error_and_names_its_fix() {
        let mut cabinet = Cabinet::clean();
        cabinet.project.set_panel_nominal_size(cabinet.shelf, size(580, 538)).expect("a wider shelf");
        let finding = cabinet
            .findings()
            .into_iter()
            .find(|finding| finding.code == Code::ShelfFit)
            .expect("the shelf no longer fits");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.nodes, vec![cabinet.shelf]);
        let fix = finding.suggested_commands.first().expect("a resize is the fix");
        assert_eq!(fix.command, "panel.resize");
        assert_eq!(fix.params["nominal_size"]["length"], 560_000, "the opening less two clearances");
    }

    #[test]
    fn a_standards_file_moves_the_resize_a_finding_suggests() {
        // The file a workshop edits, as text (O2): a 3 mm shelf gap instead of the record's 2 mm.
        let text = format!(r#"{{"version": {}, "profile": {{"shelf_gap": 3000}}}}"#, model::STANDARDS_VERSION);
        let standards = model::Standards::read_json(&text).expect("a standards file this build reads");
        let mut cabinet = Cabinet::clean();
        cabinet.project.set_panel_nominal_size(cabinet.shelf, size(580, 538)).expect("a wider shelf");
        let mut session = cabinet.session();
        // The one line the shell owes the file (the rest of the shell is `Document::new`).
        session.set_profile(standards.profile);
        let finding = session
            .inspect()
            .into_iter()
            .find(|finding| finding.code == Code::ShelfFit)
            .expect("the shelf no longer fits");
        let fix = finding.suggested_commands.first().expect("a resize is the fix");
        assert_eq!(fix.command, "panel.resize");
        assert_eq!(
            fix.params["nominal_size"]["length"], 558_000,
            "the resize the inspector suggests carries the workshop's own gap, not the record's"
        );
    }

    #[test]
    fn a_loose_shelf_is_a_warning() {
        let mut cabinet = Cabinet::clean();
        cabinet.project.set_panel_nominal_size(cabinet.shelf, size(556, 538)).expect("a loose shelf");
        let finding = cabinet
            .findings()
            .into_iter()
            .find(|finding| finding.code == Code::ShelfFit)
            .expect("the loose shelf is reported");
        assert_eq!(finding.severity, Severity::Warning);
    }

    #[test]
    fn a_rail_below_the_top_is_a_warning_and_a_rail_at_the_drop_is_clean() {
        let mut cabinet = Cabinet::clean();
        let rail = ClassCode::HANGING_RAIL;
        let right = cabinet.add("Rail", 200, 100, 18, rail, flat(200.0, 200.0, 302.0));
        assert!(
            !cabinet.codes().contains(&"rail_place"),
            "a rail 40 mm under the shelf is where the workshop hangs it: {:?}",
            cabinet.codes()
        );
        cabinet.project.set_node_placement(right, flat(200.0, 200.0, 500.0)).expect("a rail hung too low");
        let finding = cabinet
            .findings()
            .into_iter()
            .find(|finding| finding.code == Code::RailPlace)
            .expect("the low rail is reported");
        assert_eq!(finding.severity, Severity::Warning);
        assert_eq!(finding.suggested_commands.first().map(|fix| fix.command.as_str()), Some("node.placement.set"));
    }

    #[test]
    fn a_visible_edge_without_banding_is_a_warning() {
        let mut cabinet = Cabinet::clean();
        cabinet.project.clear_edge_banding(cabinet.shelf, RectEdge::Top.id()).expect("no band");
        let finding = cabinet
            .findings()
            .into_iter()
            .find(|finding| finding.code == Code::EdgeBand && finding.severity == Severity::Warning)
            .expect("the unbanded front edge is reported");
        assert_eq!(finding.nodes, vec![cabinet.shelf]);
    }

    #[test]
    fn a_hidden_edge_that_carries_banding_is_info() {
        let mut cabinet = Cabinet::clean();
        band(&mut cabinet.project, cabinet.shelf, RectEdge::Bottom);
        let finding = cabinet
            .findings()
            .into_iter()
            .find(|finding| finding.code == Code::EdgeBand && finding.severity == Severity::Info)
            .expect("the banded hidden edge is reported");
        assert_eq!(finding.severity, Severity::Info);
    }

    #[test]
    fn a_pair_of_fronts_with_the_wrong_gap_is_a_warning() {
        let mut cabinet = Cabinet::clean();
        cabinet.project.set_panel_nominal_size(cabinet.left_front, size(684, 295)).expect("a narrow front");
        let findings = cabinet.findings();
        assert!(
            findings.iter().any(|finding| finding.code == Code::DoorGap && finding.severity == Severity::Warning),
            "the gap is no longer the workshop's: {:?}",
            cabinet.codes()
        );
    }

    #[test]
    fn a_front_through_a_side_is_an_error() {
        let mut cabinet = Cabinet::clean();
        cabinet
            .project
            .set_node_placement(cabinet.left_front, wall(0.0, 535.0, 18.0))
            .expect("a front pushed into the case");
        let findings = cabinet.findings();
        assert!(
            findings.iter().any(|finding| finding.code == Code::DoorGap && finding.severity == Severity::Error),
            "a front that runs onto a side is an error: {:?}",
            cabinet.codes()
        );
    }

    #[test]
    fn a_part_larger_than_the_sheet_is_an_error() {
        let mut cabinet = Cabinet::clean();
        let long = cabinet.add("Long", 3000, 100, 18, ClassCode::HORIZONTAL_PANEL, flat(0.0, 0.0, 0.0));
        let finding = cabinet
            .findings()
            .into_iter()
            .find(|finding| finding.code == Code::SheetFit)
            .expect("a part longer than the sheet is reported");
        assert_eq!(finding.nodes, vec![long]);
        assert!(finding.suggested_commands.is_empty(), "a shorter part is a decision, not a command");
    }

    #[test]
    fn material_sheet_reads_the_catalogue_board_sheet_and_on_hand_stock() {
        let catalogue = sample_catalog();
        let board = catalogue.boards().next().expect("the sample catalogue carries a board");
        let sheet = Sheet { length: mm(2_800), width: mm(2_070) };
        for material in ["Chipboard", "chipboard", &board.id.to_string()] {
            let resolved = material_sheet(&catalogue, Some(material), &WorkshopProfile::default());
            assert_eq!(resolved.material, Some(board.id), "{material}");
            assert_eq!(resolved.sheet, sheet, "{material}");
            assert_eq!(resolved.available, None, "the sample catalogue carries no stock overlay");
        }
        let source = catalog::ExternalSystemId::new("erp").expect("a source id");
        let date = catalog::Date::new(2026, 12, 24).expect("a date");
        let overlay = catalog::StockOverlay::new("erp-stock", source, date, [(board.id, 2)]).expect("a stock overlay");
        let stocked = catalogue.with_overlays([catalog::Overlay::Stock(overlay)]).expect("the overlay loads");
        let resolved = material_sheet(&stocked, Some("chipboard"), &WorkshopProfile::default());
        assert_eq!(resolved.available, Some(2), "the largest measured stock count is the available sheet count");
        assert!(part_fits_sheet(mm(1_120), mm(600), sheet), "a split bottom piece fits");
        assert!(!part_fits_sheet(mm(2_864), mm(600), sheet), "the unsplit 2864 mm bottom does not fit");
    }

    #[test]
    fn changing_one_profile_value_changes_only_that_rule() {
        let cabinet = Cabinet::clean();
        let mut session = cabinet.session();
        let defaults = session.inspect();
        assert!(defaults.is_empty(), "the default profile fits this piece");
        session.set_profile(WorkshopProfile { door_gap: mm(3), ..WorkshopProfile::default() });
        let changed = session.inspect();
        assert_eq!(
            changed.iter().map(|finding| finding.code).collect::<Vec<_>>(),
            vec![Code::DoorGap],
            "only the front rule reads the front gap"
        );
    }

    #[test]
    fn every_finding_names_a_node_and_the_report_orders_errors_before_warnings() {
        let mut cabinet = Cabinet::clean();
        cabinet.add("Far", 100, 100, 18, ClassCode::HORIZONTAL_PANEL, flat(900.0, 0.0, 0.0));
        cabinet.add("Long", 3000, 100, 18, ClassCode::HORIZONTAL_PANEL, flat(0.0, 0.0, 0.0));
        cabinet.project.clear_edge_banding(cabinet.shelf, RectEdge::Top.id()).expect("no band");
        cabinet.project.set_panel_nominal_size(cabinet.left_front, size(684, 295)).expect("a narrow front");
        let findings = cabinet.findings();
        assert!(!findings.is_empty());
        for finding in &findings {
            assert!(!finding.nodes.is_empty(), "{} names no node", finding.code.id());
        }
        let severities: Vec<Severity> = findings.iter().map(|finding| finding.severity).collect();
        let sorted = {
            let mut copy = severities.clone();
            copy.sort();
            copy
        };
        assert_eq!(severities, sorted, "errors first, then warnings, then facts");
        let codes: Vec<&str> = findings.iter().map(|finding| finding.code.id()).collect();
        let errors: Vec<&str> = findings
            .iter()
            .filter(|finding| finding.severity == Severity::Error)
            .map(|finding| finding.code.id())
            .collect();
        assert_eq!(&codes[..errors.len()], errors.as_slice(), "the errors hold the front of the list");
    }

    /// A project with only the root, so a test's own panels and objects are the only geometry.
    fn empty_project() -> Project {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        Project::new(root).expect("a project")
    }

    #[test]
    fn two_walls_in_one_plane_are_named_with_the_axis_the_plane_and_the_overlap() {
        let mut project = empty_project();
        let root = project.root().id();
        let wall_size = PanelNominalSize::new(mm(600), mm(400)).expect("a wall size");
        let first = project.add_panel(root, "Wall A", wall_size, None, mm(18), wall(0.0, 500.0, 0.0)).expect("a wall");
        let second = project.add_panel(root, "Wall B", wall_size, None, mm(18), wall(0.0, 500.0, 0.0)).expect("a wall");
        let session = Session::with_directory(project, sample_catalog());
        let findings = session.inspect();
        let coplanar: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::CoplanarFaces).collect();
        assert_eq!(
            coplanar.len(),
            1,
            "the pair is one finding, not one per coincident face: {:?}",
            findings.iter().map(|finding| finding.code.id()).collect::<Vec<_>>()
        );
        let finding = coplanar[0];
        assert_eq!(finding.severity, Severity::Warning);
        assert_eq!(finding.nodes, vec![first, second], "both ids are named");
        let text = finding.text(text::Lang::En);
        assert!(text.contains("Wall A") && text.contains("Wall B"), "{text}");
        assert!(text.contains("Y = 500"), "the axis and the plane are named: {text}");
        assert!(text.contains("240000"), "and the overlap area in square millimetres: {text}");
        assert!(finding.suggested_commands.is_empty(), "which board stays is the person's decision");
    }

    #[test]
    fn touching_shelves_in_one_plane_share_no_area_and_report_nothing() {
        let mut project = empty_project();
        let root = project.root().id();
        let shelf_size = PanelNominalSize::new(mm(600), mm(400)).expect("a shelf size");
        let _left = project.add_panel(root, "Left", shelf_size, None, mm(18), Placement::IDENTITY).expect("a shelf");
        let beside = Placement::new(DVec3::new(600.0, 0.0, 0.0), DQuat::IDENTITY).expect("beside it");
        let _right = project.add_panel(root, "Right", shelf_size, None, mm(18), beside).expect("a shelf");
        let findings = Session::with_directory(project, sample_catalog()).inspect();
        assert!(
            findings.is_empty(),
            "a pair touching along an edge shares no area: {:?}",
            findings.iter().map(|finding| (finding.code.id(), finding.text(text::Lang::En))).collect::<Vec<_>>()
        );
    }

    #[test]
    fn leftover_paths_and_micro_meshes_are_one_warning_counting_each_class_once() {
        let mut project = empty_project();
        let root = project.root().id();
        let closed = Path::rectangle([mm(0), mm(0)], [mm(100), mm(50)]).expect("a closed path");
        let path =
            project.add_object(root, "Outline", Placement::IDENTITY, Geometry::Path(closed)).expect("a closed path");
        let triangle =
            Mesh::new(vec![[mm(0), mm(0), mm(0)], [mm(3), mm(0), mm(0)], [mm(0), mm(2), mm(0)]], vec![vec![0, 1, 2]])
                .expect("a micro triangle");
        let micro =
            project.add_object(root, "Shard", Placement::IDENTITY, Geometry::mesh(triangle)).expect("a micro mesh");
        let sheet = Mesh::cuboid([mm(0); 3], [mm(10), mm(10), Length::from_micrometres(20)]).expect("a thin sheet");
        let flat =
            project.add_object(root, "Sheet", Placement::IDENTITY, Geometry::mesh(sheet)).expect("a flat fragment");
        let squat =
            Constructive::extrude(Path::rectangle([mm(0), mm(0)], [mm(100), mm(50)]).expect("a rectangle"), mm(1))
                .expect("a squat body");
        let body = project
            .add_object(root, "Squat", Placement::IDENTITY, Geometry::Constructive(squat))
            .expect("a degenerate extrusion");
        let empty = project.add_component(root, "Empty", Placement::IDENTITY).expect("an empty container");
        let session = Session::with_directory(project, sample_catalog());
        let findings = session.inspect();
        let leftovers: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::ImportLeftover).collect();
        assert_eq!(
            leftovers.len(),
            1,
            "the scene's leftovers are one finding, counted once: {:?}",
            findings.iter().map(|finding| finding.code.id()).collect::<Vec<_>>()
        );
        let finding = leftovers[0];
        assert_eq!(finding.severity, Severity::Warning);
        assert_eq!(finding.nodes, vec![path, micro, flat, body, empty], "every leftover is named in tree order");
        let text = finding.text(text::Lang::En);
        assert!(text.contains("5 import leftovers"), "{text}");
        assert!(text.contains("closed paths 1"), "{text}");
        assert!(text.contains("meshes under 5 mm 1"), "{text}");
        assert!(text.contains("flat fragments 1"), "{text}");
        assert!(text.contains("degenerate extrusions 1"), "{text}");
        assert!(text.contains("empty containers 1"), "{text}");
        assert!(finding.suggested_commands.is_empty(), "removing garbage is the person's decision");
    }

    #[test]
    fn a_split_bottom_spanning_one_opening_is_one_shelf_run() {
        // The 2026-12-24 wardrobe numbers: side walls 16 mm apart leave a 2832 mm opening, and the
        // bottom is split 1120/592/1120 inside it. The three pieces are one run and no warning.
        let mut project = empty_project();
        let root = project.root().id();
        let envelope = Envelope::new(mm(2964), mm(600), mm(2932)).expect("the wardrobe envelope");
        let product = project
            .add_product(root, "Wardrobe", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        let size = |length: i64, width: i64| PanelNominalSize::new(mm(length), mm(width)).expect("a size");
        let mut add = |name: &str, length: i64, width: i64, thickness: i64, class: ClassCode, at: Placement| {
            let id = project
                .add_panel(product, name, size(length, width), Some(sample_material_id()), mm(thickness), at)
                .expect("a panel");
            project.set_property(id, SYSTEM_CLASS, PropertyValue::class(class)).expect("the class");
            id
        };
        let _left = add("Side left", 2476, 560, 16, ClassCode::VERTICAL_PANEL, post(16.0, 4.0, 0.0));
        let _right = add("Side right", 2476, 560, 16, ClassCode::VERTICAL_PANEL, post(2864.0, 4.0, 0.0));
        add("Bottom left", 1120, 560, 16, ClassCode::HORIZONTAL_PANEL, flat(16.0, 4.0, 0.0));
        add("Bottom middle", 592, 560, 16, ClassCode::HORIZONTAL_PANEL, flat(1136.0, 4.0, 0.0));
        add("Bottom right", 1120, 560, 16, ClassCode::HORIZONTAL_PANEL, flat(1728.0, 4.0, 0.0));
        let findings = Session::with_directory(project, sample_catalog()).inspect();
        let shelf: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::ShelfFit).collect();
        assert!(
            shelf.is_empty(),
            "the split bottom fills its one opening as one run: {:?}",
            shelf.iter().map(|finding| (finding.severity, finding.text(text::Lang::En))).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_true_loose_split_shelf_still_warns_once_for_the_run() {
        let mut project = empty_project();
        let root = project.root().id();
        let envelope = Envelope::new(mm(2964), mm(600), mm(2932)).expect("the wardrobe envelope");
        let product = project
            .add_product(root, "Wardrobe", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        let size = |length: i64, width: i64| PanelNominalSize::new(mm(length), mm(width)).expect("a size");
        let mut add = |name: &str, length: i64, width: i64, thickness: i64, class: ClassCode, at: Placement| {
            let id = project
                .add_panel(product, name, size(length, width), Some(sample_material_id()), mm(thickness), at)
                .expect("a panel");
            project.set_property(id, SYSTEM_CLASS, PropertyValue::class(class)).expect("the class");
            id
        };
        let _left = add("Side left", 2476, 560, 16, ClassCode::VERTICAL_PANEL, post(16.0, 4.0, 0.0));
        let _right = add("Side right", 2476, 560, 16, ClassCode::VERTICAL_PANEL, post(2864.0, 4.0, 0.0));
        let first = add("Bottom left", 1000, 560, 16, ClassCode::HORIZONTAL_PANEL, flat(16.0, 4.0, 0.0));
        let middle = add("Bottom middle", 592, 560, 16, ClassCode::HORIZONTAL_PANEL, flat(1016.0, 4.0, 0.0));
        let last = add("Bottom right", 1000, 560, 16, ClassCode::HORIZONTAL_PANEL, flat(1608.0, 4.0, 0.0));
        let findings = Session::with_directory(project, sample_catalog()).inspect();
        let shelf: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::ShelfFit).collect();
        assert_eq!(shelf.len(), 1, "one loose run is one warning");
        assert_eq!(shelf[0].severity, Severity::Warning);
        assert_eq!(shelf[0].nodes, vec![first, middle, last], "the run names all three pieces");
    }

    #[test]
    fn drawer_fronts_are_not_measured_against_the_product_opening() {
        // Four 552 mm drawer fronts stacked in a 2860 mm product opening are a drawer bank, not
        // four undersized doors (X174).
        let mut project = empty_project();
        let root = project.root().id();
        let envelope = Envelope::new(mm(2860), mm(600), mm(2932)).expect("the product envelope");
        let product = project
            .add_product(root, "Drawer bank", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        let drawer = "10.26".parse::<ClassCode>().expect("drawer front class");
        for (index, name) in ["Drawer 1", "Drawer 2", "Drawer 3", "Drawer 4"].into_iter().enumerate() {
            let id = project
                .add_panel(
                    product,
                    name,
                    PanelNominalSize::new(mm(226), mm(552)).expect("a drawer front size"),
                    Some(sample_material_id()),
                    mm(18),
                    wall(1154.0, 542.0, 226.0 * index as f64),
                )
                .expect("a drawer front");
            project.set_property(id, SYSTEM_CLASS, PropertyValue::class(drawer)).expect("the class");
        }
        let findings = Session::with_directory(project, sample_catalog()).inspect();
        let doors: Vec<&Finding> = findings.iter().filter(|finding| finding.code == Code::DoorGap).collect();
        assert!(
            doors.is_empty(),
            "drawer fronts do not check the 2860 mm product opening: {:?}",
            doors.iter().map(|finding| finding.text(text::Lang::En)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_wrong_gap_between_side_by_side_drawer_fronts_still_warns() {
        let mut project = empty_project();
        let root = project.root().id();
        let envelope = Envelope::new(mm(2860), mm(600), mm(2932)).expect("the product envelope");
        let product = project
            .add_product(root, "Drawer bank", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product");
        let drawer = "10.26".parse::<ClassCode>().expect("drawer front class");
        for (name, x) in [("Left drawer", 1154.0), ("Right drawer", 1464.0)] {
            let id = project
                .add_panel(
                    product,
                    name,
                    PanelNominalSize::new(mm(226), mm(300)).expect("a drawer front size"),
                    Some(sample_material_id()),
                    mm(18),
                    wall(x, 542.0, 0.0),
                )
                .expect("a drawer front");
            project.set_property(id, SYSTEM_CLASS, PropertyValue::class(drawer)).expect("the class");
        }
        let findings = Session::with_directory(project, sample_catalog()).inspect();
        assert!(
            findings.iter().any(|finding| finding.code == Code::DoorGap && finding.severity == Severity::Warning),
            "a 10 mm gap between drawer fronts is still the workshop's warning: {:?}",
            findings.iter().map(|finding| (finding.code.id(), finding.text(text::Lang::En))).collect::<Vec<_>>()
        );
    }
}
