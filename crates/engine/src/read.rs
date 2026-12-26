//! The read model: one question about the scene, and the answer a derivation already owns.
//!
//! A question is answered from the document and the catalogue and nothing else: no window, no second
//! definition of a number. Every answer reuses the derivation that already exists — `parts` is the
//! published `parts` table of the order package, `tree` reads the document's own node tree,
//! `box` and `bounds` are the container's authored envelope and [`Project::bounds_local`],
//! `diagnostics` is [`Session::panel_diagnostics`] and `niche` is [`Project::niche`] — so an answer
//! and the editor cannot disagree (`docs/domain/prototypes.md` §8).
//!
//! Nothing here writes: a question reads the session and leaves its revision, its history and its
//! dirty flag exactly where they were, which is what makes it safe to ask one in the middle of a
//! person's edit.
//!
//! The answer is one JSON value with the rows a caller reads. Lengths are whole micrometres, as the
//! document stores them, and a world coordinate is millimetres under a `_mm` key, because a
//! placement is a float at the geometry boundary. The report's envelope — which question, which file
//! and which revision it read — belongs to the door that prints it, because a path is the shell's
//! business and not the document's.
//!
//! Changes when: a question is added, or an answer's fields change.

use export::{DocumentMeta, ExportError, ExportOptions, OrderPackage, TableData};
use geom::{DVec2, DVec3, Segment};
use model::{
    Geometry, GeometryKind, Id, Leftover, NicheRefusal, Node, NodeEntry, NodeQuery, Panel, Project, Sight,
    StructuralKind,
};
use rayon::prelude::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::diagnostics::PanelDiagnostic;
use crate::session::Session;

/// Rows the `nodes` question returns when the filter names no limit.
pub const DEFAULT_NODE_LIMIT: u32 = 100;

/// Largest row limit the `nodes` question accepts.
pub const MAX_NODE_LIMIT: u32 = 1_000;

/// The world box a `nodes` filter keeps, in world millimetres (U191).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoundsFilter {
    /// The minimum corner on each world axis, in millimetres.
    pub min: [f64; 3],
    /// The maximum corner on each world axis, in millimetres.
    pub max: [f64; 3],
}

/// A sphere around a world point that a `nodes` filter keeps, in millimetres (U191).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NearFilter {
    /// The centre of the sphere, in world millimetres.
    pub at: [f64; 3],
    /// The radius around the point, in millimetres; zero keeps only nodes whose box holds the point.
    pub radius: f64,
}

/// The filter of the `nodes` question: which nodes the rows and the leftover summary cover.
///
/// A filter is one JSON object of named keys, and a key it does not read is refused rather than
/// ignored (`deny_unknown_fields`). An empty filter reads every node below the root. It is the
/// `filter` field of the `nodes` question rather than flat fields beside the tag, because the tag
/// itself is called `kind`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodeFilter {
    /// The structural kind a node must have: `panel`, `container`, `object`, `camera`, `light`,
    /// `instance` or `drilling`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<StructuralKind>,
    /// The object geometry kind a node must have: `path`, `asset`, `feature` or `primitive`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<GeometryKind>,
    /// The container whose subtree the rows must stand in; the container itself is part of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
    /// `true` keeps the panels and objects whose render material is missing; `false` keeps the ones
    /// that wear one; absent keeps every node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_material: Option<bool>,
    /// A substring of the node's name, compared without case (U182).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The node whose subtree the rows must stand in; the node itself is part of it (U191).
    ///
    /// Unlike `group`, any node may name a subtree: a panel's descendants (a drilling line, say)
    /// are included and the named node itself when it appears in the walk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<Id>,
    /// The world box the node's world bounds must overlap, in millimetres (U191).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_bounds: Option<BoundsFilter>,
    /// A world point and radius the node's world bounds must lie within (U191).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<NearFilter>,
    /// How many rows the answer carries, 1 to 1000; 100 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl NodeFilter {
    /// Whether the filter names nothing, so the answer reads every node.
    pub const fn is_empty(&self) -> bool {
        self.kind.is_none()
            && self.geometry.is_none()
            && self.group.is_none()
            && self.missing_material.is_none()
            && self.name.is_none()
            && self.under.is_none()
            && self.in_bounds.is_none()
            && self.near.is_none()
            && self.limit.is_none()
    }
}

/// Where a render material's record comes from in the merged catalog (U178).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaterialLibrary {
    /// The built-in standard library compiled into the program.
    Standard,
    /// The workshop's own `library.json` beside its settings file.
    Workspace,
    /// A connected external library folder.
    External,
    /// The scene's own material records, which stand in front of the libraries for that scene alone.
    Scene,
}

impl MaterialLibrary {
    /// Every library origin, in the order a refusal and a help text list them.
    pub const ALL: [Self; 4] = [Self::Standard, Self::Workspace, Self::External, Self::Scene];

    /// The word a report prints and a filter takes.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Workspace => "workspace",
            Self::External => "external",
            Self::Scene => "scene",
        }
    }

    /// Reads the word back, without case.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|origin| origin.word().eq_ignore_ascii_case(text))
    }
}

/// The filter of the `render_materials` question (U178): a library origin, a name substring and an
/// exact global id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderMaterialFilter {
    /// Keep only records of this library origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<MaterialLibrary>,
    /// Keep only records whose name contains this text, compared without case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Keep only the record with this global id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u32>,
}

impl RenderMaterialFilter {
    /// Whether the filter names nothing, so the answer lists every record.
    pub fn is_empty(&self) -> bool {
        self.library.is_none() && self.name.is_none() && self.id.is_none()
    }
}

/// The default rows one `materials` page carries, matching `nodes`' bounded default.
pub const DEFAULT_MATERIAL_LIMIT: u32 = 100;

/// The largest rows one `materials` page may carry.
pub const MAX_MATERIAL_LIMIT: u32 = 1_000;

/// The filter and page of the `materials` question (J54).
///
/// The catalogue can hold many records; the rows are narrowed by name/id text, kind/class, sheet
/// size and thickness and paged by `cursor`/`limit` so a chat turn cannot pull the whole library
/// into its context. The keys follow the row fields: `thickness` accepts millimetres for a small
/// value and micrometres for a large one, matching the wire's micrometre rows either way.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialFilter {
    /// Keep only rows whose id, name, kind, class or fields contain this text, without case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Keep only rows of this kind or class code (substring, without case).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Keep only boards whose sheet size matches this text, e.g. `2800` or `2800x2070` (mm).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// Keep only boards of this thickness; values up to 500 are millimetres, larger ones micrometres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<u32>,
    /// Zero-based row offset into the matching rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u32>,
    /// Maximum rows to return, 1 to 1000; 100 when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl MaterialFilter {
    /// Whether the filter names nothing, so every row matches.
    pub fn is_empty(&self) -> bool {
        self.text.is_none()
            && self.class.is_none()
            && self.sheet.is_none()
            && self.thickness.is_none()
            && self.cursor.is_none()
            && self.limit.is_none()
    }
}

/// Which parts of an evaluated frame a diagnostic picture shows (U179).
///
/// A selection names at most one node to isolate (`only`) and any number to omit (`hide`), each
/// with its whole subtree. The ids name nodes of the document the frame was built from; the frame
/// is filtered on its derived copy after evaluation, so nothing in the document changes and its
/// revision stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameSelection {
    /// Keep only this node and its descendants, when one is named.
    pub only: Option<Id>,
    /// Omit these nodes and their descendants.
    pub hide: Vec<Id>,
}

impl FrameSelection {
    /// Whether the selection names nothing, so the whole frame is drawn.
    pub fn is_empty(&self) -> bool {
        self.only.is_none() && self.hide.is_empty()
    }

    /// Checks that every named node is in the document, refusing an unknown id with a sentence
    /// naming the id and the field it came from.
    pub fn validate(&self, project: &Project) -> Result<(), String> {
        if let Some(only) = self.only
            && !project.contains_node(only)
        {
            return Err(format!("`only` names node {only}, which is not in this scene"));
        }
        for id in &self.hide {
            if !project.contains_node(*id) {
                return Err(format!("`hide` names node {id}, which is not in this scene"));
            }
        }
        Ok(())
    }

    /// Whether a drawable, line chain or envelope of `id` is shown under this selection.
    ///
    /// The parent walk is the document's own subtree rule: a container hides every node below it
    /// and isolating a container keeps its whole subtree.
    pub fn shows(&self, project: &Project, id: Id) -> bool {
        if let Some(only) = self.only
            && !project.is_in_subtree(id, only)
        {
            return false;
        }
        !self.hide.iter().any(|hidden| project.is_in_subtree(id, *hidden))
    }

    /// The world box of the isolated node, when the selection names one and it occupies a box.
    pub fn focus_bounds(&self, project: &Project) -> Option<(DVec3, DVec3)> {
        project.bounds_world(self.only?)
    }
}

/// One question about the scene, with the arguments it takes.
///
/// The selector is typed, so a question cannot carry an argument it does not read: a point belongs
/// to `niche` alone, a node to the two that narrow one, and a resource to the questions that take
/// neither. The name of a variant is the stable id
/// of the question on every door — the command line prints it, and the JSON wire form tags the
/// object with it — so [`Query::NAMES`] is the one list a refusal and a help text read.
///
/// The JSON form is one object per question, `{"kind": "tree", "node": 5}`, which is the shape a
/// tool schema describes (ADR 0185, ADR 0195).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum Query {
    /// Every node with its id, kind, name and children, from `node` down.
    ///
    /// The walk stops at the document's own nesting limit, so a tree that somehow holds more levels
    /// than the loader allows is cut short instead of exhausting the stack.
    Tree {
        /// The node the answer starts at; absent starts at the document root.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<Id>,
    },
    /// One row per node below the root: its geometry kind, vertex and face counts, bounds, material
    /// and render material, with the import leftovers the selection holds (U172).
    ///
    /// The rows are bounded by the filter's `limit` (100 by default), while `total` counts every
    /// match and `leftovers` counts the leftover classes over the same selection, so a large scene
    /// cannot fill a caller's context with every row.
    Nodes {
        /// Narrows the rows and the leftover summary; an empty filter reads every node.
        #[serde(default, skip_serializing_if = "NodeFilter::is_empty")]
        filter: NodeFilter,
    },
    /// One node in detail; `full` adds placement, world matrix, outline segments and a panel's
    /// banding, profiles, machining and materials (U191).
    Node {
        /// The node the report is about.
        node: Id,
        /// Whether the node's full detail is included.
        #[serde(default)]
        full: bool,
    },
    /// The box every product reserves, or the one `node` names.
    ///
    /// The box is authored data: its size is the product's own envelope (ADR 0097, ADR 0101) and
    /// its origin is where that envelope's minimum corner stands in the world.
    Box {
        /// The product the answer is about; absent answers for every product.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<Id>,
    },
    /// The box a node occupies, in its own frame and in the world.
    ///
    /// This is the measured box, not the authored envelope `box` reports: a panel's is its nominal
    /// rectangle times its thickness, a body's is its own geometry's bounds, and a container's — a
    /// product and the root included — is the union of the parts below it through their placements.
    /// A camera, a light and a container with no geometry hold no box and are refused.
    Bounds {
        /// The node whose box is answered.
        node: Id,
    },
    /// The cut list, as the order package's `parts` table prints it.
    Parts,
    /// Every panel problem the catalogue resolves, with a stable code.
    Diagnostics,
    /// Every record the workshop's catalogue carries, with the numbers a command needs to name it.
    ///
    /// A panel is made from a board and its edges from a band, and both are named by an `ItemId`:
    /// an id alone is half of what a caller needs, because the thickness a sheet comes in, the size
    /// it is bought in and the width a band adds are the record's, not the command's. The answer is
    /// the snapshot this session holds and never a file read, so a caller reads the catalogue the
    /// document was built against (ADR 0148).
    Materials {
        /// Narrows and pages the rows; an empty filter lists the catalogue from the start.
        #[serde(default, skip_serializing_if = "MaterialFilter::is_empty")]
        filter: MaterialFilter,
    },
    /// Every render material the workshop's merged library holds: its global id, name, library
    /// origin, read-only flag, base channels and compact decor and roughness summaries (U178).
    RenderMaterials {
        /// Narrows the listed records; an empty filter lists every record.
        #[serde(default, skip_serializing_if = "RenderMaterialFilter::is_empty")]
        filter: RenderMaterialFilter,
    },
    /// The empty space around a point, as the fill tool measures it.
    ///
    /// The point is world millimetres and comes from the caller, so a question about a node's own
    /// origin is the caller's `origin_world` and not a second argument here.
    Niche {
        /// The point the void is measured at, in world millimetres.
        at: [f64; 3],
    },
    /// Every drafting dimension with its derived and effective value, resolved anchors and any
    /// stale-anchor diagnostics; `dimension` narrows the answer to one record.
    Dimensions {
        /// One dimension to report; absent reports every dimension.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dimension: Option<Id>,
    },
    /// Every drafting annotation with its resolved anchor (for a leader note) and any stale-anchor
    /// diagnostics; `annotation` narrows the answer to one record.
    Annotations {
        /// One annotation to report; absent reports every annotation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        annotation: Option<Id>,
    },
}

impl Query {
    /// Every question's name, in the order a refusal and a help text list them.
    pub const NAMES: [&'static str; 12] = [
        "tree",
        "nodes",
        "node",
        "box",
        "bounds",
        "parts",
        "diagnostics",
        "niche",
        "materials",
        "render_materials",
        "dimensions",
        "annotations",
    ];

    /// The question's own name, as the JSON tag and the command line spell it.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Tree { .. } => "tree",
            Self::Nodes { .. } => "nodes",
            Self::Node { .. } => "node",
            Self::Box { .. } => "box",
            Self::Bounds { .. } => "bounds",
            Self::Parts => "parts",
            Self::Diagnostics => "diagnostics",
            Self::Niche { .. } => "niche",
            Self::Materials { .. } => "materials",
            Self::RenderMaterials { .. } => "render_materials",
            Self::Dimensions { .. } => "dimensions",
            Self::Annotations { .. } => "annotations",
        }
    }
}

/// Why a question has no answer: every variant prints one sentence the caller can act on.
#[derive(Debug, thiserror::Error)]
pub enum QueryError {
    /// No node holds the id the question named.
    #[error("no node has id {0}")]
    NoNode(Id),
    /// The node is not a product, so it reserves no box.
    #[error("node {0} is not a product; `box` reports the box a product reserves")]
    NotAProduct(Id),
    /// The node holds no geometry, so it occupies no box.
    #[error(
        "node {0} holds no geometry, so it occupies no box; `bounds` measures a panel, a body, a \
         product or a container with a part in it"
    )]
    NoGeometry(Id),
    /// The point stands outside every product, or the free space around it is not one cell.
    #[error("{}", no_niche_sentence(*at, *refusal))]
    NoNiche {
        /// The point the question measured, in world millimetres.
        at: [f64; 3],
        /// Why the cell could not be measured.
        refusal: NicheRefusal,
    },
    /// The order package the cut list comes from cannot be built.
    #[error(transparent)]
    Export(#[from] ExportError),
    /// The package publishes no `parts` table, which is a build the table registry did not make.
    #[error("the order package publishes no `parts` table")]
    NoPartsTable,
    /// The row limit of `nodes` is outside the accepted range.
    #[error("`limit` is 1 to {max} rows, got {limit}")]
    NodeLimit {
        /// The limit the filter asked for.
        limit: u32,
        /// The largest accepted limit.
        max: u32,
    },
    /// The `group` filter names a node that holds no group of nodes.
    #[error("node {0} is not a container, so no node stands in its group")]
    NotAGroup(Id),
    /// A `nodes` filter names a shape it cannot read.
    #[error("{0}")]
    Filter(String),
    /// No dimension holds the id the question named.
    #[error("no dimension has id {0}")]
    NoDimension(Id),
    /// No annotation holds the id the question named.
    #[error("no annotation has id {0}")]
    NoAnnotation(Id),
}

/// Answers one question, reading the session and writing nothing.
pub(crate) fn answer(session: &Session, query: Query) -> Result<Value, QueryError> {
    let project = session.project();
    match query {
        Query::Tree { node } => tree(project, node),
        Query::Nodes { filter } => nodes(session, &filter),
        Query::Node { node, full } => node_report(project, session, node, full),
        Query::Box { node } => box_report(project, node),
        Query::Bounds { node } => bounds_report(project, node),
        Query::Parts => parts(project, session),
        Query::Diagnostics => Ok(diagnostics(session)),
        Query::Niche { at } => niche(session, at),
        Query::Materials { filter } => Ok(materials(session, &filter)),
        Query::RenderMaterials { filter } => Ok(render_materials(session, &filter)),
        Query::Dimensions { dimension } => dimensions_report(project, dimension),
        Query::Annotations { annotation } => annotations_report(project, annotation),
    }
}

fn measurement_json(measurement: &model::DimensionMeasurement) -> Value {
    serde_json::to_value(measurement).unwrap_or(Value::Null)
}

fn resolved_anchor_json(resolved: model::ResolvedAnchor) -> Value {
    match resolved {
        model::ResolvedAnchor::Point(point) => json!({
            "kind": "point",
            "world_mm": point.world_mm,
        }),
        model::ResolvedAnchor::Edge(edge) => json!({
            "kind": "edge",
            "start_mm": edge.start_mm,
            "end_mm": edge.end_mm,
        }),
        model::ResolvedAnchor::Curve(curve) => {
            let center_mm = {
                let center = curve.curve.center;
                let local = DVec3::new(center[0].millimetres_f64(), center[1].millimetres_f64(), 0.0);
                let world = curve.placement.transform_point(local);
                [world.x, world.y, world.z]
            };
            json!({
                "kind": "curve",
                "center_mm": center_mm,
                "radius_mm": curve.curve.radius.millimetres_f64(),
                "start_angle_degrees": curve.curve.start_angle.degrees_f64(),
                "sweep_degrees": curve.curve.sweep.degrees_f64(),
            })
        }
    }
}

fn dimension_row(project: &Project, dimension: &model::Dimension) -> Value {
    let mut anchors = Vec::with_capacity(dimension.anchors().len());
    let mut stale = Vec::new();
    for (index, anchor) in dimension.anchors().iter().enumerate() {
        match project.resolve_anchor(anchor) {
            Ok(resolved) => anchors.push(json!({
                "anchor": serde_json::to_value(anchor).unwrap_or(Value::Null),
                "resolved": resolved_anchor_json(resolved),
            })),
            Err(error) => {
                let message = error.to_diagnostic();
                anchors.push(json!({
                    "anchor": serde_json::to_value(anchor).unwrap_or(Value::Null),
                    "stale": message,
                }));
                stale.push(json!({ "index": index, "message": message }));
            }
        }
    }
    let derived = project.measure_dimension(dimension);
    let effective = project.dimension_value(dimension);
    let mut row = json!({
        "id": dimension.id().get(),
        "kind": serde_json::to_value(dimension.kind()).unwrap_or(Value::Null),
        "kind_word": dimension.kind().word(),
        "anchors": anchors,
        "stale": stale,
        "style": serde_json::to_value(dimension.style()).unwrap_or(Value::Null),
        "placement": serde_json::to_value(dimension.placement()).unwrap_or(Value::Null),
        "height_mm": dimension.style().text_height.millimetres_f64(),
    });
    match derived {
        Ok(measurement) => insert(&mut row, "derived", measurement_json(&measurement)),
        Err(error) => insert(&mut row, "derived_error", json!(error.to_diagnostic())),
    }
    match effective {
        Ok(measurement) => insert(&mut row, "value", measurement_json(&measurement)),
        Err(error) => insert(&mut row, "value_error", json!(error.to_diagnostic())),
    }
    if let Some(value) = dimension.value_override() {
        insert(&mut row, "value_override", measurement_json(value));
    }
    row
}

fn dimensions_report(project: &Project, only: Option<Id>) -> Result<Value, QueryError> {
    if let Some(id) = only {
        let dimension = project.dimension(id).ok_or(QueryError::NoDimension(id))?;
        return Ok(json!({ "dimensions": [dimension_row(project, dimension)] }));
    }
    let rows: Vec<Value> = project.dimensions().iter().map(|dimension| dimension_row(project, dimension)).collect();
    Ok(json!({ "dimensions": rows }))
}

fn annotation_row(project: &Project, annotation: &model::Annotation) -> Value {
    let mut row = json!({
        "id": annotation.id().get(),
        "kind": serde_json::to_value(annotation.kind()).unwrap_or(Value::Null),
        "kind_word": annotation.kind().word(),
        "text": annotation.kind().text(),
        "position": annotation.position().iter().map(|value| value.micrometres()).collect::<Vec<_>>(),
        "position_mm": annotation.position().iter().map(|value| value.millimetres_f64()).collect::<Vec<_>>(),
        "style": serde_json::to_value(annotation.style()).unwrap_or(Value::Null),
    });
    if let model::AnnotationKind::LeaderNote { anchor, .. } = annotation.kind() {
        match project.resolve_anchor(anchor) {
            Ok(resolved) => insert(&mut row, "anchor", resolved_anchor_json(resolved)),
            Err(error) => insert(&mut row, "stale", json!({ "message": error.to_diagnostic() })),
        }
    }
    row
}

fn annotations_report(project: &Project, only: Option<Id>) -> Result<Value, QueryError> {
    if let Some(id) = only {
        let annotation = project.annotation(id).ok_or(QueryError::NoAnnotation(id))?;
        return Ok(json!({ "annotations": [annotation_row(project, annotation)] }));
    }
    let rows: Vec<Value> = project.annotations().iter().map(|annotation| annotation_row(project, annotation)).collect();
    Ok(json!({ "annotations": rows }))
}

/// The workshop's catalogue: one row per record, with the numbers a command needs.
///
/// A board answers its thickness and the sheet it is bought in, a band its thickness and the width
/// it covers on an edge, and every row answers the id a command passes and the kind it belongs to.
/// The rows are the session's snapshot in the catalogue's own order, so two reads of one session
/// answer the same list.
fn materials(session: &Session, filter: &MaterialFilter) -> Value {
    let directory = session.catalogue();
    let text = filter.text.as_deref().map(str::to_lowercase);
    let class = filter.class.as_deref().map(str::to_lowercase);
    let sheet_filter = filter.sheet.as_deref().map(str::to_lowercase);
    let mut rows = Vec::new();
    for item in directory.items() {
        let id = item.id();
        let kind_code = item.kind();
        let kind = kind_code.to_string();
        let kind_slug = directory.kinds().get(kind_code).map(|row| row.slug().as_str().to_owned()).unwrap_or_default();
        let kind_label = directory.kinds().get(kind_code).map(|row| row.label().to_owned()).unwrap_or_default();
        let class_text = item.class().map(|code| code.to_string());
        let mut row = json!({
            "id": id.to_string(),
            "name": item.name(),
            "kind": kind,
        });
        if !kind_slug.is_empty() {
            insert(&mut row, "kind_slug", json!(kind_slug));
        }
        if !kind_label.is_empty() {
            insert(&mut row, "kind_label", json!(kind_label));
        }
        if let Some(code) = &class_text {
            insert(&mut row, "class", json!(code));
        }
        let mut board = None;
        if let Some(view) = directory.board(id) {
            insert(&mut row, "thickness_um", json!(view.thickness.micrometres()));
            if let Some(sheet) = view.sheet {
                insert(
                    &mut row,
                    "sheet",
                    json!({
                        "length_um": sheet.length.micrometres(),
                        "width_um": sheet.width.micrometres(),
                    }),
                );
            }
            board = Some(view);
        }
        if let Some(band) = directory.banding(id) {
            insert(
                &mut row,
                "band",
                json!({
                    "thickness_um": band.thickness.micrometres(),
                    "width_um": band.width.micrometres(),
                }),
            );
        }
        if let Some(needle) = text.as_deref()
            && !row.to_string().to_lowercase().contains(needle)
        {
            continue;
        }
        if let Some(needle) = class.as_deref() {
            let haystack =
                format!("{kind} {kind_slug} {kind_label} {}", class_text.as_deref().unwrap_or_default()).to_lowercase();
            if !haystack.contains(needle) {
                continue;
            }
        }
        if let Some(needle) = sheet_filter.as_deref() {
            let Some(sheet) = board.as_ref().and_then(|view| view.sheet) else { continue };
            let length = sheet.length.micrometres() / 1_000;
            let width = sheet.width.micrometres() / 1_000;
            let combined = format!("{length}x{width}");
            let combined_spaced = format!("{length} x {width}");
            if !combined.contains(needle)
                && !combined_spaced.contains(needle)
                && !length.to_string().contains(needle)
                && !width.to_string().contains(needle)
            {
                continue;
            }
        }
        if let Some(thickness) = filter.thickness
            && let Some(view) = &board
        {
            let micrometres = view.thickness.micrometres();
            let matches = if thickness <= 500 {
                micrometres / 1_000 == i64::from(thickness)
            } else {
                micrometres == i64::from(thickness)
            };
            if !matches {
                continue;
            }
        } else if filter.thickness.is_some() && board.is_none() {
            continue;
        }
        rows.push(row);
    }
    let total = rows.len();
    let cursor = usize::try_from(filter.cursor.unwrap_or(0)).unwrap_or(usize::MAX).min(total);
    let limit = filter.limit.unwrap_or(DEFAULT_MATERIAL_LIMIT).clamp(1, MAX_MATERIAL_LIMIT) as usize;
    let page: Vec<Value> = rows.into_iter().skip(cursor).take(limit).collect();
    let returned = page.len();
    let next = cursor.saturating_add(returned);
    let truncated = returned < total.saturating_sub(cursor) || cursor > 0;
    let mut body = json!({
        "materials": page,
        "total": total,
        "offset": cursor,
        "limit": limit,
        "truncated": truncated,
    });
    if next < total {
        insert(&mut body, "next_cursor", json!(next));
        insert(
            &mut body,
            "note",
            json!(
                "showing a page of the catalogue; narrow it with `text`, `class`, `sheet` or `thickness` or pass `cursor` for the next page"
            ),
        );
    }
    body
}

/// The workshop's render materials: the merged `materials::Catalog` with each record's global id,
/// name, library origin, read-only flag, base channels and compact decor and roughness summaries.
///
/// The session's catalog snapshot is the one source: it already holds the embedded standard set and
/// the workshop's own library with external connections when the shell read them, so the read
/// question never opens a file and the command line, the window and the assistant cannot list two
/// different sets of records (U178).
fn render_materials(session: &Session, filter: &RenderMaterialFilter) -> Value {
    let catalog = session.materials();
    let needle = filter.name.as_ref().map(|name| name.to_lowercase());
    let rows: Vec<Value> = catalog
        .records()
        .filter_map(|material| {
            let id = material.id();
            let info = catalog.source_of(id)?;
            let origin = MaterialLibrary::parse(info.kind().word())?;
            if filter.library.is_some_and(|wanted| wanted != origin) {
                return None;
            }
            if filter.id.is_some_and(|wanted| wanted != id.get()) {
                return None;
            }
            if let Some(needle) = needle.as_deref()
                && !material.name().to_lowercase().contains(needle)
            {
                return None;
            }
            Some(render_material_row(material, info, origin, catalog.is_editable(id)))
        })
        .collect();
    json!({"materials": rows})
}

/// One render channel as a JSON number rounded to six decimals, so a clean 0.55 is not the
/// f32 widening `0.550000011920929`.
fn report_channel(value: f32) -> f64 {
    (f64::from(value) * 1_000_000.0).round() / 1_000_000.0
}

/// Three channels rounded through [`report_channel`].
fn report_channels(values: [f32; 3]) -> [f64; 3] {
    let [red, green, blue] = values;
    [report_channel(red), report_channel(green), report_channel(blue)]
}

/// One render material row: its identity and library, its base channels and compact decor and
/// roughness summaries, and its coat when one is composed over the base.
fn render_material_row(
    material: &materials::Material,
    info: &materials::LibraryInfo,
    origin: MaterialLibrary,
    editable: bool,
) -> Value {
    let mut row = json!({
        "id": material.id().get(),
        "name": material.name(),
        "kind": material.kind().word(),
        "library": origin.word(),
        "library_name": info.name(),
        "read_only": !editable,
    });
    if let Some(group) = material.group() {
        insert(&mut row, "group", json!(group));
    }
    if let Some(base) = material.base() {
        insert(
            &mut row,
            "base",
            json!({
                "colour": report_channels(base.colour()),
                "roughness": report_channel(base.roughness()),
                "metallic": report_channel(base.metallic()),
                "ior": report_channel(base.ior()),
                "transmission": report_channel(base.transmission()),
                "absorption": report_channels(base.absorption()),
                "specular": report_channel(base.specular()),
                "emission": report_channels(base.emission()),
                "emission_strength": report_channel(base.emission_strength()),
                "sheen": report_channel(base.sheen()),
                "sheen_roughness": report_channel(base.sheen_roughness()),
                "sheen_tint": report_channels(base.sheen_tint()),
                "bump": report_channel(base.bump()),
            }),
        );
        if let Some(decor) = base.decor() {
            let [offset_x, offset_y] = decor.offset();
            insert(
                &mut row,
                "decor",
                json!({
                    "picture": decor.picture(),
                    "width_um": decor.width().micrometres(),
                    "height_um": decor.height().micrometres(),
                    "offset_um": [offset_x.micrometres(), offset_y.micrometres()],
                    "direction": serde_json::to_value(decor.direction()).unwrap_or(Value::Null),
                    "projection": match decor.projection() {
                        materials::DecorProjection::Planar => "planar",
                        materials::DecorProjection::Box => "box",
                    },
                    "fibre": serde_json::to_value(decor.fibre()).unwrap_or(Value::Null),
                }),
            );
        }
        if let Some(normal) = base.normal_map() {
            insert(
                &mut row,
                "normal_map",
                json!({"picture": normal.picture(), "strength": report_channel(normal.strength())}),
            );
        }
        if let Some(noise) = base.roughness_noise() {
            insert(
                &mut row,
                "roughness_noise",
                json!({
                    "pattern": match noise.pattern() {
                        materials::RoughnessPattern::Fine => "fine",
                        materials::RoughnessPattern::Brushed => "brushed",
                        materials::RoughnessPattern::Grain => "grain",
                        materials::RoughnessPattern::Pores => "pores",
                        materials::RoughnessPattern::Cloud => "cloud",
                    },
                    "strength": report_channel(noise.strength()),
                    "scale_um": noise.scale().micrometres(),
                }),
            );
        }
    }
    if let Some(coat) = material.coat() {
        insert(
            &mut row,
            "coat",
            json!({"weight": report_channel(coat.weight()), "gloss": report_channel(coat.gloss()), "ior": report_channel(coat.ior()), "tint": report_channels(coat.tint())}),
        );
    }
    // The full written form carries the Light controls and the emboss descriptor; copy them whole
    // so a query reads back every channel a material edit can write (J34).
    if let Ok(wire) = materials::record_to_value(material) {
        if let Some(light) = wire.get("light") {
            insert(&mut row, "light", light.clone());
        }
        if let Some(emboss) = wire.get("emboss") {
            insert(&mut row, "emboss", emboss.clone());
        }
    }
    row
}

/// The node tree: the root with its subtree, or one node with its own.
fn tree(project: &Project, id: Option<Id>) -> Result<Value, QueryError> {
    let Some(id) = id else {
        let root = project.root();
        let mut value = json!({"id": root.id().get(), "kind": "container", "name": root.name()});
        let children: Vec<Value> = root.children().iter().map(|child| node_value(child, 0)).collect();
        insert(&mut value, "children", Value::Array(children));
        return Ok(value);
    };
    let node = project.node(id).ok_or(QueryError::NoNode(id))?;
    Ok(node_value(node, 0))
}

/// One node, its kind, its name and its subtree.
fn node_value(node: &Node, depth: u32) -> Value {
    let mut value = json!({"id": node.id().get(), "kind": kind(node), "name": node.name()});
    if depth < Project::MAX_ASSEMBLY_DEPTH
        && let Some(children) = node.children()
    {
        let children: Vec<Value> = children.iter().map(|child| node_value(child, depth.saturating_add(1))).collect();
        insert(&mut value, "children", Value::Array(children));
    }
    value
}

/// The node kind a report prints.
const fn kind(node: &Node) -> &'static str {
    match node {
        Node::Container(_) => "container",
        Node::Array(_) => "array",
        Node::Panel(_) => "panel",
        Node::Object(_) => "object",
        Node::Camera(_) => "camera",
        Node::Light(_) => "light",
        Node::Instance(_) => "instance",
        Node::Drilling(_) => "drilling",
    }
}

/// One row per node below the root, with the leftover summary of the same selection (U172).
///
/// The answer is an object: `nodes` holds the rows up to the limit, `total` counts every match,
/// `limit` echoes the limit that was read, and `leftovers` counts each leftover class over the
/// selection. The filter is applied to the whole walk, so a limit never changes `total` or the
/// leftover counts.
fn nodes(session: &Session, filter: &NodeFilter) -> Result<Value, QueryError> {
    let project = session.project();
    let limit = filter.limit.unwrap_or(DEFAULT_NODE_LIMIT);
    if limit == 0 || limit > MAX_NODE_LIMIT {
        return Err(QueryError::NodeLimit { limit, max: MAX_NODE_LIMIT });
    }
    let group = match filter.group {
        Some(id) => {
            if !project.contains_node(id) {
                return Err(QueryError::NoNode(id));
            }
            if project.container(id).is_none() {
                return Err(QueryError::NotAGroup(id));
            }
            Some(id)
        }
        None => None,
    };
    if let Some(id) = filter.under
        && !project.contains_node(id)
    {
        return Err(QueryError::NoNode(id));
    }
    if let Some(bounds) = &filter.in_bounds {
        if !bounds.min.iter().chain(&bounds.max).all(|value| value.is_finite()) {
            return Err(QueryError::Filter("`in_bounds` needs six finite coordinates".to_owned()));
        }
        if (0..3).any(|axis| bounds.min[axis] > bounds.max[axis]) {
            return Err(QueryError::Filter("`in_bounds` needs each minimum corner at or below its maximum".to_owned()));
        }
    }
    if let Some(near) = &filter.near
        && (!near.at.iter().all(|value| value.is_finite()) || !near.radius.is_finite() || near.radius < 0.0)
    {
        return Err(QueryError::Filter("`near` needs a finite point and a radius of zero or more".to_owned()));
    }
    let mut total = 0_u64;
    let mut counts = [0_u64; 5];
    let mut selected = Vec::new();
    for entry in project.node_entries() {
        if !node_matches(project, &entry, filter, group) {
            continue;
        }
        total = total.saturating_add(1);
        if let Some(leftover) = project.leftover(entry.id)
            && let Some(slot) = Leftover::ALL.iter().position(|class| *class == leftover)
            && let Some(count) = counts.get_mut(slot)
        {
            *count = count.saturating_add(1);
        }
        if u64::try_from(selected.len()).unwrap_or(u64::MAX) < u64::from(limit) {
            selected.push(entry);
        }
    }
    // Every row's derived counts are independent of its neighbours, so a report over many bodies
    // evaluates them in parallel; the collect keeps the document's own node order.
    let rows: Vec<Value> = selected.into_par_iter().map(|entry| node_row(project, &entry)).collect();
    let mut summary = Map::new();
    for (class, count) in Leftover::ALL.iter().zip(counts) {
        summary.insert(class.count_key().to_owned(), Value::from(count));
    }
    Ok(json!({
        "nodes": rows,
        "total": total,
        "limit": limit,
        "leftovers": Value::Object(summary),
    }))
}

/// Whether one node entry passes every named filter key.
fn node_matches(project: &Project, entry: &NodeEntry, filter: &NodeFilter, group: Option<Id>) -> bool {
    if let Some(kind) = filter.kind
        && entry.kind != kind
    {
        return false;
    }
    if let Some(geometry) = filter.geometry
        && project.geometry_kind(entry.id) != Some(geometry)
    {
        return false;
    }
    if let Some(root) = group
        && !project.is_in_subtree(entry.id, root)
    {
        return false;
    }
    if let Some(under) = filter.under
        && !project.is_in_subtree(entry.id, under)
    {
        return false;
    }
    if let Some(bounds) = &filter.in_bounds {
        let Some((min, max)) = project.bounds_world(entry.id) else {
            return false;
        };
        let meets = min.x <= bounds.max[0]
            && max.x >= bounds.min[0]
            && min.y <= bounds.max[1]
            && max.y >= bounds.min[1]
            && min.z <= bounds.max[2]
            && max.z >= bounds.min[2];
        if !meets {
            return false;
        }
    }
    if let Some(near) = &filter.near {
        let Some((min, max)) = project.bounds_world(entry.id) else {
            return false;
        };
        let at = DVec3::new(near.at[0], near.at[1], near.at[2]);
        let nearest = DVec3::new(at.x.clamp(min.x, max.x), at.y.clamp(min.y, max.y), at.z.clamp(min.z, max.z));
        if (at - nearest).length_squared() > near.radius * near.radius {
            return false;
        }
    }
    match filter.missing_material {
        Some(true) if !project.takes_render_material(entry.id) || project.node_render_material(entry.id).is_some() => {
            return false;
        }
        Some(false) if project.node_render_material(entry.id).is_none() => return false,
        Some(_) | None => {}
    }
    if let Some(needle) = filter.name.as_deref().map(|needle| needle.to_lowercase())
        && !needle.is_empty()
    {
        let name = project.node(entry.id).map(Node::name).unwrap_or_default();
        if !name.to_lowercase().contains(&needle) {
            return false;
        }
    }
    true
}

/// One node row: its own fields, its geometry and counts, its bounds and its materials.
///
/// A field a node does not have is left out rather than printed as a null: a container has no
/// geometry kind, a camera has no bounds, and a node with no material names none.
fn node_row(project: &Project, entry: &NodeEntry) -> Value {
    let name = project.node(entry.id).map(Node::name).unwrap_or_default();
    let mut row = json!({
        "id": entry.id.get(),
        "name": name,
        "kind": entry.kind.word(),
        "parent": entry.parent.get(),
    });
    if let Some(group) = entry.group {
        insert(&mut row, "group", Value::from(group.get()));
    }
    if let Some(object) = project.object(entry.id) {
        let geometry = object.geometry();
        insert(&mut row, "geometry", Value::from(geometry.kind().word()));
        if let Some((vertices, faces)) = mesh_counts(geometry) {
            insert(&mut row, "vertices", Value::from(vertices));
            insert(&mut row, "faces", Value::from(faces));
        }
    }
    if let Some((min, max)) = project.bounds_local(entry.id) {
        insert(&mut row, "local_min_mm", json!([min.x, min.y, min.z]));
        insert(&mut row, "local_max_mm", json!([max.x, max.y, max.z]));
        insert(&mut row, "local_size_mm", json!([max.x - min.x, max.y - min.y, max.z - min.z]));
        if let Some((world_min, world_max)) = project.bounds_world(entry.id) {
            insert(&mut row, "world_min_mm", json!([world_min.x, world_min.y, world_min.z]));
            insert(&mut row, "world_max_mm", json!([world_max.x, world_max.y, world_max.z]));
        }
    }
    if let Some(material) = project.node_material(entry.id) {
        insert(&mut row, "material", Value::from(material.to_string()));
    }
    if let Some(render) = project.node_render_material(entry.id) {
        insert(&mut row, "render_material", Value::from(render.get()));
    }
    if let Some(leftover) = project.leftover(entry.id) {
        insert(&mut row, "leftover", Value::from(leftover.word()));
    }
    row
}

/// One node in detail: its row, placement and world matrix, with the full panel detail when asked
/// (U191).
fn node_report(project: &Project, session: &Session, id: Id, full: bool) -> Result<Value, QueryError> {
    let root = project.root().id();
    let mut row = if id == root {
        json!({"id": root.get(), "name": project.root().name(), "kind": "container"})
    } else {
        let entry = project.node_entry(id).ok_or(QueryError::NoNode(id))?;
        node_row(project, &entry)
    };
    let placement = if id == root {
        project.root().placement()
    } else {
        project.node(id).map(Node::placement).ok_or(QueryError::NoNode(id))?
    };
    insert(&mut row, "placement", placement_json(placement));
    let world = project.world_placement(id).ok_or(QueryError::NoNode(id))?;
    insert(&mut row, "world_placement", placement_json(world));
    if let Some(matrix) = project.world_matrix(id) {
        insert(&mut row, "world_matrix", json!(matrix));
    }
    if full {
        full_node_details(project, session, id, &mut row);
    }
    Ok(row)
}

/// The translation and quaternion of one placement, as a script reads them.
fn placement_json(placement: model::Placement) -> Value {
    let translation = placement.translation();
    let rotation = placement.rotation();
    json!({
        "translation_mm": [translation.x, translation.y, translation.z],
        "rotation": [rotation.x, rotation.y, rotation.z, rotation.w],
    })
}

/// The `--full` detail of one node: properties, materials, and for a panel its ring, banding,
/// bevels, end profiles and machining (U191).
fn full_node_details(project: &Project, session: &Session, id: Id, row: &mut Value) {
    if let Some(properties) = project.properties(id) {
        insert(row, "properties", json_of(properties));
    }
    let mut materials = Map::new();
    if let Some(material) = project.node_material(id) {
        materials.insert("catalogue".to_owned(), Value::from(material.to_string()));
        if let Some(name) = session.catalogue().item(material).map(|item| item.name().to_owned()) {
            materials.insert("catalogue_name".to_owned(), Value::from(name));
        }
    }
    if let Some(panel) = project.panel(id) {
        if let Some(name) = panel.material_name() {
            materials.insert("material_name".to_owned(), Value::from(name));
        }
        if let Some(render) = panel.render_material() {
            materials.insert("render_material".to_owned(), Value::from(render.get()));
        }
        if let Some(finish) = panel.render_finish() {
            materials.insert("render_finish".to_owned(), Value::from(finish.get()));
        }
        insert(row, "materials", Value::Object(materials));
        insert(row, "panel", panel_summary(panel));
        insert(row, "outline", outline_json(project, id, panel));
        insert(row, "banding", banding_json(panel));
        insert(row, "bevels", json_of(&panel.bevels()));
        insert(row, "profiles", json_of(&panel.edge_profiles()));
        insert(row, "machining", json_of(&panel.machining()));
    } else {
        if let Some(render) = project.node_render_material(id) {
            materials.insert("render_material".to_owned(), Value::from(render.get()));
        }
        if let Some(object) = project.object(id)
            && let Some(finish) = object.render_finish()
        {
            materials.insert("render_finish".to_owned(), Value::from(finish.get()));
        }
        insert(row, "materials", Value::Object(materials));
        if let Some(sweep) = project
            .object(id)
            .and_then(|object| object.geometry().as_constructive())
            .and_then(model::Constructive::sweep_feature)
        {
            insert(row, "sweep", json_of(sweep));
        }
        if let Some(loft) = project
            .object(id)
            .and_then(|object| object.geometry().as_constructive())
            .and_then(model::Constructive::loft_feature)
        {
            insert(row, "loft", json_of(loft));
        }
    }
}

/// The authored numbers of one panel in the full node report.
fn panel_summary(panel: &Panel) -> Value {
    let size = panel.nominal_size();
    json!({
        "type": panel.kind().word(),
        "nominal_size_mm": [size.length().millimetres_f64(), size.width().millimetres_f64()],
        "thickness_mm": panel.last_known_thickness().millimetres_f64(),
        "is_contour": panel.is_contour(),
        "trims": json_of(&panel.trims()),
        "decor": panel.decor().map_or(Value::Null, |decor| json_of(&decor)),
        "decor_direction": panel.decor_direction().map_or(Value::Null, |direction| json_of(&direction)),
    })
}

/// One panel's outline segments with their local and world endpoints (U191).
fn outline_json(project: &Project, id: Id, panel: &Panel) -> Value {
    let Ok((ring, sources)) = panel.contour_with_sources() else {
        return json!({"segments": []});
    };
    let world = project.world_placement(id);
    let world_point = |point: DVec2| match world {
        Some(placement) => {
            let point = placement.transform_point(DVec3::new(point.x, point.y, 0.0));
            json!([point.x, point.y, point.z])
        }
        None => Value::Null,
    };
    let mut segments = Vec::with_capacity(ring.segments().len());
    for (seq, segment) in ring.segments().iter().enumerate() {
        let start = segment.start();
        let end = segment.end();
        let mut item = json!({
            "seq": seq,
            "source": sources.get(seq).map_or(Value::Null, json_of),
            "kind": match segment {
                Segment::Line(_) => "line",
                Segment::Arc(_) => "arc",
            },
            "length_mm": segment.length(),
            "from_local_mm": [start.x, start.y],
            "to_local_mm": [end.x, end.y],
            "from_world_mm": world_point(start),
            "to_world_mm": world_point(end),
        });
        if let Segment::Arc(arc) = segment {
            let center = arc.center();
            item["center_local_mm"] = json!([center.x, center.y]);
            item["center_world_mm"] = world_point(center);
            item["radius_mm"] = json!(arc.radius());
            item["start_angle_rad"] = json!(arc.start_angle());
            item["sweep_angle_rad"] = json!(arc.sweep_angle());
            item["start_angle_deg"] = json!(arc.start_angle().to_degrees());
            item["sweep_angle_deg"] = json!(arc.sweep_angle().to_degrees());
            item["clockwise"] = json!(arc.sweep_angle() < 0.0);
        }
        segments.push(item);
    }
    json!({"segments": segments})
}

/// One panel's banding strips, edges, corners and ring segments together (U191).
fn banding_json(panel: &Panel) -> Value {
    let mut rows = Vec::new();
    for band in panel.edge_banding() {
        rows.push(json!({
            "kind": "edge",
            "edge": band.edge().get(),
            "material": band.material().to_string(),
            "included_in_size": band.included_in_size(),
            "thickness_um": band.last_known_thickness().micrometres(),
            "width_um": band.last_known_width().micrometres(),
        }));
    }
    for band in panel.corner_banding() {
        rows.push(json!({
            "kind": "corner",
            "corner": band.corner().get(),
            "material": band.material().to_string(),
            "included_in_size": band.included_in_size(),
            "thickness_um": band.last_known_thickness().micrometres(),
            "width_um": band.last_known_width().micrometres(),
        }));
    }
    for band in panel.ring_banding() {
        rows.push(json!({
            "kind": "ring",
            "segment": band.segment().get(),
            "material": band.material().to_string(),
            "included_in_size": band.included_in_size(),
            "thickness_um": band.last_known_thickness().micrometres(),
            "width_um": band.last_known_width().micrometres(),
        }));
    }
    Value::Array(rows)
}

/// One value as JSON, with `null` for a value that cannot be written (none of the model's own
/// records fail, but a read must not panic on the impossible).
fn json_of<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// The vertex and face counts of an object's derived mesh, when it can be derived without a kernel.
///
/// A baked mesh answers its stored counts; a plain constructive body or primitive answers the mesh
/// the document derives from it. A body with a boolean step or an outline hole is built by the
/// geometry kernel, which a read does not hold, so its counts are left out rather than guessed.
fn mesh_counts(geometry: &Geometry) -> Option<(usize, usize)> {
    match geometry {
        Geometry::Mesh(asset) => {
            let mesh = asset.as_mesh();
            Some((mesh.positions().len(), mesh.faces().len()))
        }
        Geometry::Constructive(body) => {
            mesh::evaluate_constructive(body).ok().map(|mesh| (mesh.positions().len(), mesh.faces().len()))
        }
        Geometry::Primitive(primitive) => {
            mesh::evaluate_primitive(primitive).ok().map(|mesh| (mesh.positions().len(), mesh.faces().len()))
        }
        Geometry::Profile(member) => {
            mesh::evaluate_profile_member(member).ok().map(|mesh| (mesh.positions().len(), mesh.faces().len()))
        }
        Geometry::Path(_) | Geometry::Contours(_) => None,
    }
}

/// The box every product reserves, or the one `--id` names.
fn box_report(project: &Project, id: Option<Id>) -> Result<Value, QueryError> {
    let products: Vec<Id> = match id {
        Some(id) => {
            let named = project
                .container(id)
                .filter(|container| container.envelope().is_some())
                .ok_or(QueryError::NotAProduct(id))?;
            vec![named.id()]
        }
        None => project.products(),
    };
    let rows: Vec<Value> = products
        .into_iter()
        .filter_map(|product| {
            let container = project.container(product)?;
            let envelope = container.envelope()?;
            let origin =
                project.world_placement(product).map(|placement| placement.translation()).unwrap_or(DVec3::ZERO);
            Some(json!({
                "node_id": product.get(),
                "name": container.name(),
                "size_um": {
                    "x": envelope.x().micrometres(),
                    "y": envelope.y().micrometres(),
                    "z": envelope.z().micrometres(),
                },
                "origin_mm": [origin.x, origin.y, origin.z],
            }))
        })
        .collect();
    Ok(Value::Array(rows))
}

/// The box a node occupies, in its own frame and in the world.
///
/// Every key names the frame it is in: `local_*` is the node's own axes, where its box does not turn,
/// and `world_*` is the document's. The eight world corners are the local box through the node's
/// placement, so a turned node answers the box it really stands in, and `world_min_mm` and
/// `world_max_mm` are the tightest world box around them — the same box for a node that did not turn.
fn bounds_report(project: &Project, id: Id) -> Result<Value, QueryError> {
    let (kind, name) = if id == project.root().id() {
        ("container", project.root().name())
    } else {
        let node = project.node(id).ok_or(QueryError::NoNode(id))?;
        (kind(node), node.name())
    };
    let (min, max) = project.bounds_local(id).ok_or(QueryError::NoGeometry(id))?;
    let placement = project.world_placement(id).ok_or(QueryError::NoGeometry(id))?;
    let mut corners = Vec::with_capacity(8);
    let mut world_min = DVec3::splat(f64::INFINITY);
    let mut world_max = DVec3::splat(f64::NEG_INFINITY);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let corner = placement.transform_point(DVec3::new(x, y, z));
                world_min = world_min.min(corner);
                world_max = world_max.max(corner);
                corners.push(json!([corner.x, corner.y, corner.z]));
            }
        }
    }
    if !world_min.is_finite() || !world_max.is_finite() {
        return Err(QueryError::NoGeometry(id));
    }
    Ok(json!({
        "node_id": id.get(),
        "kind": kind,
        "name": name,
        "local_min_mm": [min.x, min.y, min.z],
        "local_max_mm": [max.x, max.y, max.z],
        "local_size_mm": [max.x - min.x, max.y - min.y, max.z - min.z],
        "world_min_mm": [world_min.x, world_min.y, world_min.z],
        "world_max_mm": [world_max.x, world_max.y, world_max.z],
        "world_corners_mm": corners,
    }))
}

/// The cut list, read from the one derivation the order package publishes.
fn parts(project: &Project, session: &Session) -> Result<Value, QueryError> {
    // The cut list asks for no price verdict and no timestamp: the age flag belongs to `export`, and
    // a package built for one table needs no clock of its own.
    let document = DocumentMeta { file: None, revision: project.revision().get(), hash: None };
    let options = ExportOptions { timestamp: None, document, order: None, price_max_age_days: None };
    let package = OrderPackage::build(project, session.catalogue(), options)?;
    let table = package.table("parts").ok_or(QueryError::NoPartsTable)?;
    Ok(rows_of(table))
}

/// Every panel's issues, with a stable code and the id the issue names.
fn diagnostics(session: &Session) -> Value {
    let project = session.project();
    let rows: Vec<Value> = project
        .query(&NodeQuery::any())
        .into_iter()
        .filter(|id| project.panel(*id).is_some())
        .map(|id| {
            let issues: Vec<Value> = session.panel_diagnostics(id).iter().map(issue).collect();
            let name = project.panel(id).map(|panel| panel.name().to_owned()).unwrap_or_default();
            json!({"node_id": id.get(), "name": name, "issues": issues})
        })
        .collect();
    Value::Array(rows)
}

/// One diagnostic as a code and, when it names something, that id.
fn issue(diagnostic: &PanelDiagnostic) -> Value {
    let mut value = json!({"code": diagnostic_code(diagnostic)});
    let named = match diagnostic {
        PanelDiagnostic::NonPositiveCore
        | PanelDiagnostic::InvalidOutline
        | PanelDiagnostic::CoreRemoved
        | PanelDiagnostic::CoreDisconnected => None,
        PanelDiagnostic::MissingMaterial { material } => Some(material.to_string()),
        PanelDiagnostic::ProfileNotBuildable { target } => Some(target.to_string()),
        PanelDiagnostic::MissingBandingMaterial { edge, .. } => Some(edge.get().to_string()),
        PanelDiagnostic::MissingCornerBandingMaterial { corner, .. } => Some(corner.get().to_string()),
        PanelDiagnostic::MissingRingBandingMaterial { segment, .. } => Some(segment.get().to_string()),
        PanelDiagnostic::MachiningOutsideCore { machining } => Some(machining.to_string()),
        PanelDiagnostic::BlindDepthNotLessThanThickness { machining, depth, thickness } => {
            insert(&mut value, "depth_um", Value::from(depth.micrometres()));
            insert(&mut value, "thickness_um", Value::from(thickness.micrometres()));
            Some(machining.to_string())
        }
        PanelDiagnostic::MissingCutter { machining, cutter, offset } => {
            insert(&mut value, "cutter", Value::from(cutter.to_string()));
            insert(&mut value, "offset_um", Value::from(offset.micrometres()));
            Some(machining.to_string())
        }
        PanelDiagnostic::MillingMissesOutline { machining, offset, radius } => {
            insert(&mut value, "offset_um", Value::from(offset.micrometres()));
            insert(&mut value, "radius_um", Value::from(radius.micrometres()));
            Some(machining.to_string())
        }
    };
    if let Some(named) = named {
        insert(&mut value, "ref", Value::from(named));
    }
    value
}

/// The stable code of one diagnostic.
///
/// The code is the answer's contract, so it is a fixed English word and not a translation; the
/// sentence a person reads stays in `ui::panel_card::diagnostic_message`. A new variant turns this
/// match into a compile error instead of printing a silent word.
const fn diagnostic_code(diagnostic: &PanelDiagnostic) -> &'static str {
    match diagnostic {
        PanelDiagnostic::MissingMaterial { .. } => "missing_material",
        PanelDiagnostic::MissingBandingMaterial { .. } => "missing_banding_material",
        PanelDiagnostic::MissingCornerBandingMaterial { .. } => "missing_corner_banding_material",
        PanelDiagnostic::MissingRingBandingMaterial { .. } => "missing_ring_banding_material",
        PanelDiagnostic::NonPositiveCore => "non_positive_core",
        PanelDiagnostic::InvalidOutline => "invalid_outline",
        PanelDiagnostic::MachiningOutsideCore { .. } => "machining_outside_core",
        PanelDiagnostic::CoreRemoved => "core_removed",
        PanelDiagnostic::CoreDisconnected => "core_disconnected",
        PanelDiagnostic::BlindDepthNotLessThanThickness { .. } => "blind_depth_not_less_than_thickness",
        PanelDiagnostic::MissingCutter { .. } => "missing_cutter",
        PanelDiagnostic::MillingMissesOutline { .. } => "milling_misses_outline",
        PanelDiagnostic::ProfileNotBuildable { .. } => "profile_not_buildable",
    }
}

/// The empty space around a point, as the fill tool measures it.
///
/// The sight passes everything — a question has no window and therefore no hidden set — and the
/// contact adapter is the session's own, so a splayed post or a plate with a hole bounds the cell
/// here exactly as it does in the window (ADR 0183, X92).
fn niche(session: &Session, at: [f64; 3]) -> Result<Value, QueryError> {
    let point = DVec3::new(at[0], at[1], at[2]);
    let no_niche = |refusal| QueryError::NoNiche { at, refusal };
    let cell = session.project().niche(point, Sight::none(), Some(session.contact())).map_err(no_niche)?;
    let planes: Vec<Value> = cell
        .planes
        .iter()
        .map(|plane| json!({"normal": [plane.normal.x, plane.normal.y, plane.normal.z], "offset_mm": plane.offset}))
        .collect();
    let corners: Vec<Value> = cell.corners.iter().map(|corner| json!([corner.x, corner.y, corner.z])).collect();
    Ok(json!({
        "product_id": cell.product.get(),
        "shape": shape_word(&cell.shape),
        "local_min_mm": [cell.local_min.x, cell.local_min.y, cell.local_min.z],
        "size_mm": [cell.size.x, cell.size.y, cell.size.z],
        "min_mm": [cell.min.x, cell.min.y, cell.min.z],
        "planes": planes,
        "corners_mm": corners,
    }))
}

/// The sentence a point with no niche is refused by.
///
/// One wording serves the query and `panel.fill`, so a caller reads the same sentence whichever door
/// measured the void (N37).
pub(crate) fn no_niche_sentence(at: [f64; 3], refusal: NicheRefusal) -> String {
    format!("no niche at [{}, {}, {}]: {}", at[0], at[1], at[2], refusal_word(refusal))
}

/// Why a point has no niche, in the answer's words.
pub(crate) const fn refusal_word(refusal: NicheRefusal) -> &'static str {
    match refusal {
        NicheRefusal::Outside => "the point is outside every product",
        NicheRefusal::Unrepresentable => "the free space is not one convex cell",
        NicheRefusal::Footprint => "the frame's footprint is not one convex ring",
    }
}

/// The niche's shape as the answer names it.
const fn shape_word(shape: &model::NicheShape) -> &'static str {
    match shape {
        model::NicheShape::Box => "box",
        model::NicheShape::Section(_) => "section",
        model::NicheShape::Sloped => "sloped",
    }
}

/// One table as an array of records, its columns naming each field.
fn rows_of(table: &TableData) -> Value {
    let columns = table.spec().columns;
    Value::Array(
        table
            .rows()
            .iter()
            .map(|row| {
                let mut record = Map::new();
                for (column, cell) in columns.iter().zip(row) {
                    record.insert(column.name.to_owned(), cell.json());
                }
                Value::Object(record)
            })
            .collect(),
    )
}

/// Adds one field to a report object, leaving a value that is not an object alone.
fn insert(value: &mut Value, key: &str, field: Value) {
    if let Some(object) = value.as_object_mut() {
        object.insert(key.to_owned(), field);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::sync::Arc;

    use geom::{DQuat, DVec3};
    use model::{
        Appearance, ClassCode, Constructive, Envelope, Geometry, ItemId, LightSpec, MaterialRef, Mesh, Path, Placement,
        Primitive, StructuralKind,
    };
    use testkit::{millimetres, sample_catalog, sample_project};
    use units::{Degrees, Length};

    use super::*;

    /// The fixture every answer is measured on: one product with a light inside it, a panel beside
    /// it, and the sample's own shelf and drawer.
    fn session() -> Session {
        let mut project = sample_project();
        let root = project.root().id();
        let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product beside the sample nodes");
        let size = model::PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        project.add_panel(root, "Side", size, None, millimetres(18), Placement::IDENTITY).expect("the side is added");
        let centre = Placement::new(DVec3::new(300.0, 280.0, 360.0), DQuat::IDENTITY).expect("a unit placement");
        project.add_light(product, "Key", centre, LightSpec::sun([1.0; 3], 1.0)).expect("the light is added");
        // The real contact adapter, so the niche of a splayed body is measured as the window does.
        Session::with_directory(project, sample_catalog()).with_contact(Arc::new(contact_parry::Parry))
    }

    /// The fixture with a 200 x 300 x 600 body inside the product, and the panel, the product and
    /// the body's ids.
    fn session_with_a_body(placement: Placement) -> (Session, Id, Id, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let envelope = Envelope::new(millimetres(600), millimetres(560), millimetres(720)).expect("a valid box");
        let product = project
            .add_product(root, "Cabinet", ClassCode::GENERAL_PRODUCT, envelope, Placement::IDENTITY)
            .expect("a product beside the sample nodes");
        let size = model::PanelNominalSize::new(millimetres(700), millimetres(500)).expect("a valid size");
        let panel = project
            .add_panel(root, "Side", size, None, millimetres(18), Placement::IDENTITY)
            .expect("the side is added");
        let base = model::Path::rectangle([millimetres(0), millimetres(0)], [millimetres(200), millimetres(300)])
            .expect("a rectangle");
        let body = model::Constructive::extrude(base, millimetres(600)).expect("an extrusion");
        let body = project
            .add_object(product, "Body", placement, model::Geometry::Constructive(body))
            .expect("a body inside the product");
        (Session::with_directory(project, sample_catalog()), panel, product, body)
    }

    /// Asserts one point of an answer, to the tolerance a quarter turn's cosine leaves behind.
    fn assert_point(value: &Value, expected: [f64; 3]) {
        let point = value.as_array().expect("a point is a list of numbers");
        assert_eq!(point.len(), 3, "a point is three numbers: {value}");
        for (index, expected) in expected.into_iter().enumerate() {
            let got = point.get(index).and_then(Value::as_f64).expect("a coordinate");
            assert!((got - expected).abs() < 1e-9, "coordinate {index} is {got}, not {expected}: {value}");
        }
    }

    #[test]
    fn a_bounds_answer_measures_a_body_a_panel_and_a_product() {
        let (session, panel, product, body) = session_with_a_body(Placement::IDENTITY);

        let answer = session.read(Query::Bounds { node: panel }).expect("the panel's box");
        assert_eq!(answer["kind"], "panel");
        assert_eq!(answer["name"], "Side");
        assert_eq!(answer["local_min_mm"], json!([0.0, 0.0, 0.0]));
        assert_eq!(answer["local_max_mm"], json!([700.0, 500.0, 18.0]));
        assert_eq!(answer["local_size_mm"], json!([700.0, 500.0, 18.0]));
        assert_eq!(answer["world_min_mm"], json!([0.0, 0.0, 0.0]), "an unturned part stands where its box says");

        let answer = session.read(Query::Bounds { node: body }).expect("the body's box");
        assert_eq!(answer["kind"], "object");
        assert_eq!(answer["name"], "Body");
        assert_eq!(answer["local_size_mm"], json!([200.0, 300.0, 600.0]), "a body answers its own geometry");

        // The measured box of a product is what it holds; the box it reserves is the envelope `box`
        // answers, and the two are different questions about one node.
        let answer = session.read(Query::Bounds { node: product }).expect("the product's box");
        assert_eq!(answer["kind"], "container");
        assert_eq!(answer["local_size_mm"], json!([200.0, 300.0, 600.0]), "the union of the parts below it");
        let reserved = session.read(Query::Box { node: Some(product) }).expect("the reserved box");
        assert_eq!(reserved[0]["size_um"]["x"], 600_000, "`box` still answers the authored envelope");
    }

    #[test]
    fn a_turned_node_answers_its_own_box_and_the_world_box_it_stands_in() {
        // A quarter turn about Z maps the body's own +X onto world +Y, so its 200-long side now runs
        // along Y and its near corner is no longer the minimum of the world box.
        let turned = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
        let placement = Placement::new(DVec3::new(100.0, 0.0, 0.0), turned).expect("a unit placement");
        let (session, _panel, _product, body) = session_with_a_body(placement);
        let answer = session.read(Query::Bounds { node: body }).expect("the turned body's box");
        assert_eq!(answer["local_min_mm"], json!([0.0, 0.0, 0.0]));
        assert_eq!(answer["local_max_mm"], json!([200.0, 300.0, 600.0]), "the own frame never turns with it");
        assert_point(&answer["world_min_mm"], [-200.0, 0.0, 0.0]);
        assert_point(&answer["world_max_mm"], [100.0, 200.0, 600.0]);
        let corners = answer["world_corners_mm"].as_array().expect("eight corners");
        assert_eq!(corners.len(), 8, "a box has eight corners");
        assert_point(&corners[0], [100.0, 0.0, 0.0]);
        assert_point(&corners[6], [-200.0, 200.0, 0.0]);
    }

    #[test]
    fn a_node_with_no_geometry_is_a_refusal_the_reader_can_act_on() {
        let session = session();
        let light = Id::new(7).expect("an id");
        let error = session.read(Query::Bounds { node: light }).expect_err("a light holds no geometry");
        let message = error.to_string();
        assert!(message.contains("node 7"), "the sentence names the node: {message}");
        assert!(message.contains("holds no geometry"), "{message}");
        assert!(message.contains("`bounds` measures"), "and says what `bounds` does read: {message}");

        // The fixture's product holds a light and nothing else.
        let product = Id::new(5).expect("an id");
        let error = session.read(Query::Bounds { node: product }).expect_err("the frame holds no geometry");
        assert!(error.to_string().contains("node 5"), "{error}");

        let missing = Id::new(9_999).expect("an id");
        let error = session.read(Query::Bounds { node: missing }).expect_err("no such node");
        assert!(error.to_string().contains("9999"), "{error}");
    }

    #[test]
    fn the_tree_answer_names_every_node_the_fixture_holds() {
        let session = session();
        let answer = session.read(Query::Tree { node: None }).expect("the tree is answered");
        assert_eq!(answer["id"], 1, "the answer starts at the document root");
        let children = answer["children"].as_array().expect("the root has children");
        let ids: Vec<u64> = children.iter().filter_map(|child| child["id"].as_u64()).collect();
        assert_eq!(ids, vec![2, 3, 5, 6], "the sample's shelf and drawer, the product and the panel: {ids:?}");
        let product = children.iter().find(|child| child["id"] == 5).expect("the product is listed");
        assert_eq!(product["kind"], "container");
        assert_eq!(product["name"], "Cabinet");
        let inside = product["children"].as_array().expect("the product holds the light");
        assert_eq!(inside.len(), 1);
        assert_eq!(inside[0]["kind"], "light");
    }

    #[test]
    fn a_tree_of_one_node_holds_that_subtree_only() {
        let session = session();
        let answer = session.read(Query::Tree { node: Id::new(5) }).expect("the subtree is answered");
        assert_eq!(answer["name"], "Cabinet");
        assert_eq!(answer["children"].as_array().map(Vec::len), Some(1));

        let missing = Id::new(9_999).expect("an id");
        let error = session.read(Query::Tree { node: Some(missing) }).expect_err("the id is not in the document");
        assert!(error.to_string().contains("9999"), "{error}");
    }

    #[test]
    fn the_box_answer_prints_the_reserved_box_of_a_product() {
        let session = session();
        let answer = session.read(Query::Box { node: None }).expect("the boxes are answered");
        let rows = answer.as_array().expect("one row per product");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["node_id"], 5);
        assert_eq!(rows[0]["size_um"]["x"], 600_000);
        assert_eq!(rows[0]["size_um"]["y"], 560_000);
        assert_eq!(rows[0]["size_um"]["z"], 720_000);
        assert_eq!(rows[0]["origin_mm"], json!([0.0, 0.0, 0.0]));

        let panel = Id::new(2).expect("an id");
        let error = session.read(Query::Box { node: Some(panel) }).expect_err("a panel reserves no box");
        assert!(error.to_string().contains("is not a product"), "{error}");
    }

    #[test]
    fn the_parts_answer_is_the_published_table() {
        let session = session();
        let answer = session.read(Query::Parts).expect("the cut list is answered");
        let rows = answer.as_array().expect("one row per part");
        let ids: Vec<u64> = rows.iter().filter_map(|row| row["node_id"].as_u64()).collect();
        assert_eq!(ids, vec![2, 4, 6], "the sample's shelf and front and the panel the fixture added: {ids:?}");
        assert!(rows.iter().all(|row| row.get("length_um").is_some() && row.get("product_id").is_some()));
    }

    #[test]
    fn the_diagnostics_answer_holds_no_issue_for_a_board_by_thickness() {
        // D8: a panel with no material is authored by its thickness, and the published code list no
        // longer carries `no_material`.
        let session = session();
        let answer = session.read(Query::Diagnostics).expect("the issues are answered");
        let rows = answer.as_array().expect("one row per panel");
        assert_eq!(rows.len(), 3, "one row per panel in the fixture");
        let issues: Vec<&Value> = rows.iter().flat_map(|row| row["issues"].as_array().into_iter().flatten()).collect();
        assert!(issues.is_empty(), "a board by thickness is no issue: {issues:?}");
        assert!(
            rows.iter().all(|row| row.get("node_id").is_some() && row.get("name").is_some()),
            "every panel is still named and numbered"
        );
    }

    #[test]
    fn a_niche_is_measured_at_the_point_it_names() {
        let session = session();
        let answer = session.read(Query::Niche { at: [300.0, 280.0, 360.0] }).expect("the void is answered");
        assert_eq!(answer["product_id"], 5);
        assert_eq!(answer["shape"], "box", "an empty product reserves a box");
        // The sample's own shelf stands under the void, so the free space starts at its top face.
        assert_eq!(answer["size_mm"], json!([600.0, 560.0, 702.0]));
        assert!(
            answer["planes"].as_array().is_some_and(|planes| planes.len() >= 6),
            "the envelope's six planes bound the void: {answer}"
        );
    }

    #[test]
    fn a_niche_outside_every_product_is_a_sentence() {
        let session = session();
        let error = session.read(Query::Niche { at: [5_000.0; 3] }).expect_err("the point is outside");
        let message = error.to_string();
        assert!(message.contains("5000"), "the sentence names the point: {message}");
        assert!(message.contains("outside every product"), "{message}");
    }

    #[test]
    fn the_catalogue_answers_the_numbers_a_command_cannot_guess() {
        // A panel names its board and its band by an id, and the numbers a caller needs to choose one
        // — the thickness a sheet comes in, the size it is bought in, the width a band covers — are
        // the record's. A model with no file system reads them here or guesses them (X131).
        let session = session();
        let before = session.project().revision();
        let answer =
            session.read(Query::Materials { filter: MaterialFilter::default() }).expect("the catalogue is answered");
        let rows = answer["materials"].as_array().expect("one row per record");
        assert_eq!(rows.len(), 2, "the sample carries one board and one band: {answer}");

        let board = rows.iter().find(|row| row.get("sheet").is_some()).expect("the board answers its sheet");
        assert!(board["id"].as_str().is_some_and(|id| id.contains('-')), "the id a command takes: {board}");
        assert!(board["name"].as_str().is_some_and(|name| !name.is_empty()));
        assert_eq!(board["thickness_um"], json!(testkit::sample_panel_thickness().micrometres()));
        assert_eq!(board["sheet"]["length_um"], json!(2_800_000), "the sheet it is bought in: {board}");

        let band = rows.iter().find(|row| row.get("band").is_some()).expect("a band answers its own numbers");
        assert_eq!(band["band"]["thickness_um"], json!(2_000));
        assert_eq!(band["band"]["width_um"], json!(22_000));

        // A read writes nothing, as every other question promises.
        assert_eq!(session.project().revision(), before);
    }

    #[test]
    fn the_materials_question_filters_by_text_class_sheet_and_thickness_and_pages() {
        let session = session();
        let read = |filter: MaterialFilter| session.read(Query::Materials { filter }).expect("the catalogue answers");
        let all = read(MaterialFilter::default());
        assert_eq!(all["total"], json!(2), "two rows in the sample catalogue: {all}");
        assert_eq!(all["materials"].as_array().map(Vec::len), Some(2));
        assert_eq!(all["truncated"], json!(false));

        let board = read(MaterialFilter { text: Some("chip".into()), ..MaterialFilter::default() });
        assert_eq!(board["materials"].as_array().map(Vec::len), Some(1), "the text filter narrows the rows: {board}");
        assert!(board["materials"][0]["name"].as_str().is_some_and(|name| name.contains("Chip")));

        let band = read(MaterialFilter { class: Some("band".into()), ..MaterialFilter::default() });
        assert_eq!(band["materials"].as_array().map(Vec::len), Some(1), "the class filter keeps the band: {band}");
        assert!(band["materials"][0]["band"].is_object());

        let sheet = read(MaterialFilter { sheet: Some("2800".into()), ..MaterialFilter::default() });
        assert_eq!(sheet["materials"].as_array().map(Vec::len), Some(1), "the sheet filter keeps the board: {sheet}");
        let thickness = testkit::sample_panel_thickness().micrometres() / 1_000;
        let thick = read(MaterialFilter { thickness: Some(thickness as u32), ..MaterialFilter::default() });
        assert_eq!(thick["materials"].as_array().map(Vec::len), Some(1), "thickness in millimetres matches: {thick}");
        let thick_um = read(MaterialFilter {
            thickness: Some(testkit::sample_panel_thickness().micrometres() as u32),
            ..MaterialFilter::default()
        });
        assert_eq!(thick_um["materials"].as_array().map(Vec::len), Some(1), "and micrometres match too: {thick_um}");

        let page = read(MaterialFilter { cursor: Some(1), limit: Some(1), ..MaterialFilter::default() });
        assert_eq!(page["materials"].as_array().map(Vec::len), Some(1), "one row per page: {page}");
        assert_eq!(page["offset"], json!(1));
        assert_eq!(page["total"], json!(2));
        assert_eq!(page["truncated"], json!(true), "a page before the end says it is truncated: {page}");
        let bad: Result<Query, _> = serde_json::from_value(json!({"kind": "materials", "filter": {"bogus": 1}}));
        assert!(bad.is_err(), "an unknown filter key is refused");
    }

    #[test]
    fn the_render_materials_question_lists_standard_and_workspace_records_with_channels() {
        let mm = testkit::millimetres;
        let decor = materials::Decor::mapped(
            "textures/oak.png",
            mm(600),
            mm(1_200),
            [mm(10), mm(20)],
            materials::Turns::ALONG,
            materials::DecorProjection::Planar,
        )
        .expect("a decor");
        let base = materials::Base::new([0.55, 0.38, 0.2], Some(decor), 0.42, 0.0, 1.5, 0.0, [0.0; 3])
            .expect("a base")
            .with_roughness_noise(materials::RoughnessPattern::Grain, 0.2, mm(8))
            .expect("a roughness noise");
        let record = materials::Material::of_base(materials::MaterialId::new(1).expect("id"), "EGGER Light Oak", base)
            .expect("a record");
        let store = materials::Store::at(testkit::scratch_dir("read-render-materials"));
        std::fs::create_dir_all(store.textures()).expect("the textures folder");
        testkit::write_png(&store.textures().join("oak.png"), 1, 1, &[200, 150, 100, 255]).expect("a picture");
        store.write(&materials::Library::new([record]).expect("one record")).expect("the library writes");
        let catalog = materials::Catalog::open(Some(&store)).expect("the workshop catalog opens");
        let session =
            Session::with_directory(testkit::sample_project(), testkit::sample_catalog()).with_materials(catalog);
        let before = session.project().revision();
        let answer = session
            .read(Query::RenderMaterials { filter: RenderMaterialFilter::default() })
            .expect("the render materials are listed");
        assert_eq!(session.project().revision(), before, "the read writes nothing");
        let rows = answer["materials"].as_array().expect("one row per record");

        let workspace = rows.iter().find(|row| row["id"] == 1).expect("the workspace record is listed");
        assert_eq!(workspace["name"], "EGGER Light Oak");
        assert_eq!(workspace["library"], "workspace");
        assert_eq!(workspace["library_name"], "Workspace");
        assert_eq!(workspace["read_only"], false);
        assert_eq!(workspace["base"]["colour"], json!([0.55, 0.38, 0.2]));
        assert_eq!(workspace["base"]["roughness"], 0.42);
        assert_eq!(workspace["base"]["metallic"], 0.0);
        assert_eq!(workspace["decor"]["picture"], "textures/oak.png");
        assert_eq!(workspace["decor"]["width_um"], 600_000);
        assert_eq!(workspace["decor"]["height_um"], 1_200_000);
        assert_eq!(workspace["decor"]["offset_um"], json!([10_000, 20_000]));
        assert_eq!(workspace["decor"]["direction"], "along_length");
        assert_eq!(workspace["decor"]["projection"], "planar");
        assert_eq!(workspace["roughness_noise"]["pattern"], "grain");
        assert_eq!(workspace["roughness_noise"]["strength"], 0.2);
        assert_eq!(workspace["roughness_noise"]["scale_um"], 8_000);

        let gold = rows.iter().find(|row| row["id"] == 1_000_001).expect("standard Gold is listed");
        assert_eq!(gold["name"], "Gold");
        assert_eq!(gold["library"], "standard");
        assert_eq!(gold["library_name"], "Standard");
        assert_eq!(gold["read_only"], false, "a standard record is editable as a workspace override");
        assert_eq!(gold["base"]["metallic"], 1.0);
        assert_eq!(gold["base"]["roughness"], 0.16);
        assert_eq!(gold["roughness_noise"]["pattern"], "brushed");
        assert!(gold.get("decor").is_none(), "Gold carries no picture");

        // Filters: name without case finds Gold, library excludes the other origins, id is exact.
        let by_name = session
            .read(Query::RenderMaterials {
                filter: RenderMaterialFilter { name: Some("gold".to_owned()), ..RenderMaterialFilter::default() },
            })
            .expect("the filtered list");
        let gold_rows = by_name["materials"].as_array().expect("rows");
        assert!(gold_rows.iter().any(|row| row["id"] == 1_000_001), "--name gold finds the standard Gold");
        assert!(gold_rows.iter().all(|row| row["id"] != 1), "and not the workspace record");

        let workspace_only = session
            .read(Query::RenderMaterials {
                filter: RenderMaterialFilter {
                    library: Some(MaterialLibrary::Workspace),
                    ..RenderMaterialFilter::default()
                },
            })
            .expect("the workspace list");
        let workspace_rows = workspace_only["materials"].as_array().expect("rows");
        assert_eq!(workspace_rows.len(), 1, "the library filter excludes the standard records");
        assert_eq!(workspace_rows[0]["id"], 1);

        let standard_only = session
            .read(Query::RenderMaterials {
                filter: RenderMaterialFilter {
                    library: Some(MaterialLibrary::Standard),
                    ..RenderMaterialFilter::default()
                },
            })
            .expect("the standard list");
        let standard_rows = standard_only["materials"].as_array().expect("rows");
        assert!(!standard_rows.is_empty());
        assert!(standard_rows.iter().all(|row| row["library"] == "standard" && row["id"] != 1));

        let by_id = session
            .read(Query::RenderMaterials {
                filter: RenderMaterialFilter { id: Some(1), ..RenderMaterialFilter::default() },
            })
            .expect("the id filter");
        let id_rows = by_id["materials"].as_array().expect("rows");
        assert_eq!(id_rows.len(), 1);
        assert_eq!(id_rows[0]["name"], "EGGER Light Oak");

        let error = serde_json::from_value::<Query>(json!({"kind": "render_materials", "filter": {"colour": "red"}}))
            .expect_err("an unknown filter key is refused");
        assert!(error.to_string().contains("colour"), "{error}");
    }

    #[test]
    fn a_frame_selection_keeps_or_hides_whole_subtrees_and_refuses_unknown_ids() {
        let project = sample_project();
        let root = project.root().id();
        let shelf = Id::new(2).expect("the shelf");
        let drawer = Id::new(3).expect("the drawer");
        let front = Id::new(4).expect("the front");
        let only = FrameSelection { only: Some(drawer), hide: Vec::new() };
        assert!(only.validate(&project).is_ok());
        assert!(only.shows(&project, drawer) && only.shows(&project, front), "only keeps the subtree");
        assert!(!only.shows(&project, shelf) && !only.shows(&project, root), "and nothing outside it");
        assert!(only.focus_bounds(&project).is_some(), "the isolated container answers its box");

        let hide = FrameSelection { only: None, hide: vec![drawer] };
        assert!(!hide.shows(&project, drawer) && !hide.shows(&project, front), "hide omits the subtree");
        assert!(hide.shows(&project, shelf), "a sibling stays");
        assert!(hide.focus_bounds(&project).is_none(), "hiding isolates nothing");

        let missing = Id::new(999).expect("an id");
        let error = FrameSelection { only: Some(missing), hide: Vec::new() }
            .validate(&project)
            .expect_err("an unknown only id is refused");
        assert!(error.contains("999") && error.contains("only"), "{error}");
        let error = FrameSelection { only: None, hide: vec![missing] }
            .validate(&project)
            .expect_err("an unknown hide id is refused");
        assert!(error.contains("999") && error.contains("hide"), "{error}");
    }

    #[test]
    fn every_question_has_one_name_and_the_wire_form_speaks_it() {
        // The name is the id of a question on every door, so the list a refusal prints and the tag
        // the JSON form carries come from the same ten variants.
        let questions = [
            Query::Tree { node: None },
            Query::Nodes { filter: NodeFilter::default() },
            Query::Node { node: Id::new(2).expect("an id"), full: false },
            Query::Box { node: None },
            Query::Bounds { node: Id::new(2).expect("an id") },
            Query::Parts,
            Query::Diagnostics,
            Query::Niche { at: [0.0; 3] },
            Query::Materials { filter: MaterialFilter::default() },
            Query::RenderMaterials { filter: RenderMaterialFilter::default() },
            Query::Dimensions { dimension: None },
            Query::Annotations { annotation: None },
        ];
        let names: Vec<&str> = questions.iter().map(|query| query.name()).collect();
        assert_eq!(names, Query::NAMES, "the list is the enum's own names, in the same order");

        let node = Id::new(5).expect("an id");
        let wire = json!({"kind": "tree", "node": node});
        assert_eq!(
            serde_json::from_value::<Query>(wire.clone()).expect("the wire form parses"),
            Query::Tree { node: Some(node) }
        );
        assert_eq!(serde_json::to_value(Query::Tree { node: Some(node) }).expect("it writes back"), wire);
        assert_eq!(
            serde_json::from_value::<Query>(json!({"kind": "niche", "at": [1.0, 2.0, 3.0]}))
                .expect("a point is a niche"),
            Query::Niche { at: [1.0, 2.0, 3.0] }
        );

        let error = serde_json::from_value::<Query>(json!({"kind": "boxes"})).expect_err("there is no such question");
        let message = error.to_string();
        assert!(message.contains("boxes"), "the refusal quotes the name: {message}");
        assert!(message.contains("tree"), "and lists the ten: {message}");

        let filter = NodeFilter {
            kind: Some(StructuralKind::Object),
            geometry: Some(GeometryKind::Asset),
            group: Some(node),
            missing_material: Some(true),
            name: Some("oak".to_owned()),
            under: Some(node),
            in_bounds: Some(BoundsFilter { min: [0.0, 0.0, 0.0], max: [100.0, 200.0, 300.0] }),
            near: Some(NearFilter { at: [10.0, 20.0, 30.0], radius: 50.0 }),
            limit: Some(10),
        };
        let wire = json!({
            "kind": "nodes",
            "filter": {
                "kind": "object",
                "geometry": "asset",
                "group": 5,
                "missing_material": true,
                "name": "oak",
                "under": 5,
                "in_bounds": {"min": [0.0, 0.0, 0.0], "max": [100.0, 200.0, 300.0]},
                "near": {"at": [10.0, 20.0, 30.0], "radius": 50.0},
                "limit": 10
            }
        });
        assert_eq!(
            serde_json::from_value::<Query>(wire.clone()).expect("the nodes filter parses"),
            Query::Nodes { filter: filter.clone() }
        );
        assert_eq!(serde_json::to_value(Query::Nodes { filter }).expect("it writes back"), wire);
        assert_eq!(
            serde_json::to_value(Query::Nodes { filter: NodeFilter::default() }).expect("an empty filter is left out"),
            json!({"kind": "nodes"})
        );

        let error = serde_json::from_value::<Query>(json!({"kind": "nodes", "filter": {"colour": "red"}}))
            .expect_err("an unknown filter key is refused");
        let message = error.to_string();
        assert!(message.contains("colour"), "the refusal names the key: {message}");
        assert!(message.contains("missing_material") && message.contains("geometry"), "{message}");

        // The schema a tool publishes names the same five kinds, so a model reads the selector the
        // parser enforces (ADR 0185, ADR 0195).
        let schema = serde_json::to_string(&schemars::schema_for!(Query)).expect("the schema is JSON");
        for name in Query::NAMES {
            assert!(schema.contains(&format!("\"{name}\"")), "the schema names `{name}`: {schema}");
        }
    }

    #[test]
    fn a_question_leaves_the_revision_and_the_history_untouched() {
        // The one rule of the read model: it reads. A question asked in the middle of a person's
        // edit must not add an undo entry, move the revision or mark the document dirty.
        let mut session = session();
        let product = Id::new(5).expect("an id");
        let rename = json!({"node": product, "name": "Case"});
        session.dispatch(crate::node_cmds::NODE_RENAME_ID, &rename).expect("the fixture is edited once");
        let before = session.project().revision();
        assert!(session.can_undo(), "the edit is one entry below the questions");

        for query in [
            Query::Tree { node: None },
            Query::Nodes { filter: NodeFilter::default() },
            Query::Box { node: None },
            Query::Bounds { node: Id::new(6).expect("an id") },
            Query::Parts,
            Query::Diagnostics,
            Query::Niche { at: [300.0, 280.0, 360.0] },
            Query::RenderMaterials { filter: RenderMaterialFilter::default() },
        ] {
            let name = query.name();
            session.read(query).expect("every question is answered");
            assert_eq!(session.project().revision(), before, "`{name}` moves no revision");
            assert!(session.can_undo(), "`{name}` adds no undo entry");
            assert!(!session.can_redo(), "`{name}` clears no history");
            assert!(session.is_dirty(), "`{name}` writes no revision");
        }
        session.undo().expect("the one edit is still the one entry");
        assert_eq!(
            session.project().container(product).map(model::Container::name),
            Some("Cabinet"),
            "undo restores the name, so no question touched the history"
        );
    }

    /// The nodes a test fixture names, so a row is asked for by id instead of by list order.
    struct NodesFixture {
        group: Id,
        nested: Id,
        mesh: Id,
        micro: Id,
        sheet: Id,
        path: Id,
        extrusion: Id,
        primitive: Id,
        empty: Id,
    }

    /// A scene holding one node of every geometry kind, one of every leftover class, a panel with a
    /// board and a render material, and an object that wears one.
    fn nodes_session() -> (Session, NodesFixture) {
        let p = millimetres;
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("the shelf");
        project
            .set_panel_material(panel, ItemId::new(1, 1).expect("a catalogue id"), p(18))
            .expect("the shelf names a board");
        project
            .set_node_material(panel, Some(Appearance::base_only(MaterialRef::new(9).expect("a render material"))))
            .expect("the shelf wears a material");
        let group = project.add_component(root, "Kitchen", Placement::IDENTITY).expect("a top-level group");
        let nested = project.add_component(group, "Nested", Placement::IDENTITY).expect("a nested group");
        let offset = Placement::new(DVec3::new(10.0, 20.0, 30.0), DQuat::IDENTITY).expect("a placement");
        let real = Mesh::cuboid([p(0); 3], [p(100), p(80), p(60)]).expect("a real box");
        let mesh = project.add_object(group, "Fridge", offset, Geometry::mesh(real)).expect("a real mesh");
        project
            .set_node_material(mesh, Some(Appearance::base_only(MaterialRef::new(7).expect("a render material"))))
            .expect("the mesh wears a material");
        let triangle = Mesh::new(vec![[p(0), p(0), p(0)], [p(3), p(0), p(0)], [p(0), p(2), p(0)]], vec![vec![0, 1, 2]])
            .expect("a micro triangle");
        let micro =
            project.add_object(group, "Shard", Placement::IDENTITY, Geometry::mesh(triangle)).expect("a micro mesh");
        let sheet = Mesh::cuboid([p(0); 3], [p(10), p(10), Length::from_micrometres(20)]).expect("a thin sheet");
        let thin =
            project.add_object(group, "Sheet", Placement::IDENTITY, Geometry::mesh(sheet)).expect("a flat sheet");
        let closed = Path::rectangle([p(0), p(0)], [p(100), p(50)]).expect("a closed rectangle");
        let path =
            project.add_object(nested, "Outline", Placement::IDENTITY, Geometry::Path(closed)).expect("a closed path");
        let squat = Constructive::extrude(Path::rectangle([p(0), p(0)], [p(100), p(50)]).expect("a rectangle"), p(1))
            .expect("a one-millimetre extrusion");
        let extrusion = project
            .add_object(nested, "Squat", Placement::IDENTITY, Geometry::Constructive(squat))
            .expect("a degenerate extrusion");
        let ball = Primitive::sphere(p(30), 16, 8).expect("a sphere");
        let primitive = project
            .add_object(group, "Ball", Placement::IDENTITY, Geometry::Primitive(ball))
            .expect("a parametric primitive");
        let empty = project.add_component(root, "Empty", Placement::IDENTITY).expect("an empty group");
        let session = Session::with_directory(project, sample_catalog());
        (session, NodesFixture { group, nested, mesh, micro, sheet: thin, path, extrusion, primitive, empty })
    }

    /// One row of a nodes answer by its node id.
    fn row_for(answer: &Value, id: Id) -> &Value {
        answer["nodes"].as_array().expect("the rows").iter().find(|row| row["id"] == id.get()).expect("the node row")
    }

    #[test]
    fn the_nodes_report_rows_every_geometry_kind_with_counts_bounds_and_materials() {
        let (session, ids) = nodes_session();
        let before = session.project().revision();
        let answer = session.read(Query::Nodes { filter: NodeFilter::default() }).expect("the node rows are answered");
        assert_eq!(session.project().revision(), before, "a read writes nothing");
        assert_eq!(answer["limit"], u64::from(DEFAULT_NODE_LIMIT));
        assert_eq!(answer["total"], 12);
        assert_eq!(answer["nodes"].as_array().map(Vec::len), Some(12));

        let mesh = row_for(&answer, ids.mesh);
        assert_eq!(mesh["kind"], "object");
        assert_eq!(mesh["name"], "Fridge");
        assert_eq!(mesh["parent"], ids.group.get());
        assert_eq!(mesh["group"], ids.group.get());
        assert_eq!(mesh["geometry"], "asset");
        assert_eq!(mesh["vertices"], 8);
        assert_eq!(mesh["faces"], 6);
        assert_eq!(mesh["local_min_mm"], json!([0.0, 0.0, 0.0]));
        assert_eq!(mesh["local_size_mm"], json!([100.0, 80.0, 60.0]));
        assert_eq!(mesh["world_min_mm"], json!([10.0, 20.0, 30.0]));
        assert_eq!(mesh["world_max_mm"], json!([110.0, 100.0, 90.0]));
        assert_eq!(mesh["render_material"], 7);
        assert!(mesh.get("material").is_none(), "an object names no catalogue board");
        assert!(mesh.get("leftover").is_none(), "a real mesh is no leftover");

        let panel = row_for(&answer, Id::new(2).expect("the shelf"));
        assert_eq!(panel["kind"], "panel");
        assert_eq!(panel["material"], "1-1");
        assert_eq!(panel["render_material"], 9);
        assert!(panel.get("geometry").is_none() && panel.get("vertices").is_none());
        assert!(panel.get("group").is_none(), "a leaf at the root stands in no group");
        assert_eq!(panel["local_size_mm"], json!([700.0, 500.0, 18.0]));

        let path = row_for(&answer, ids.path);
        assert_eq!(path["geometry"], "path");
        assert_eq!(path["leftover"], "closed_path");
        assert_eq!(path["parent"], ids.nested.get());
        assert_eq!(path["group"], ids.group.get());
        assert_eq!(path["local_size_mm"], json!([100.0, 50.0, 0.0]));

        let extrusion = row_for(&answer, ids.extrusion);
        assert_eq!(extrusion["geometry"], "feature");
        assert_eq!(extrusion["leftover"], "degenerate_extrusion");
        assert!(extrusion["vertices"].as_u64().is_some_and(|count| count > 0), "{extrusion}");
        assert!(extrusion["faces"].as_u64().is_some_and(|count| count > 0), "{extrusion}");

        let primitive = row_for(&answer, ids.primitive);
        assert_eq!(primitive["geometry"], "primitive");
        assert!(primitive.get("leftover").is_none());
        assert!(
            primitive["vertices"].as_u64().is_some_and(|count| count > 0),
            "a plain primitive derives a mesh: {primitive}"
        );

        assert_eq!(row_for(&answer, ids.micro)["leftover"], "mesh_under_5mm");
        assert_eq!(row_for(&answer, ids.sheet)["leftover"], "flat_fragment");
        let empty = row_for(&answer, ids.empty);
        assert_eq!(empty["kind"], "container");
        assert_eq!(empty["leftover"], "empty_container");
        assert_eq!(empty["group"], ids.empty.get(), "a top-level container is its own group");
        assert!(empty.get("local_size_mm").is_none(), "an empty container occupies nothing");

        assert_eq!(
            answer["leftovers"],
            json!({
                "closed_paths": 1,
                "meshes_under_5mm": 1,
                "flat_fragments": 1,
                "degenerate_extrusions": 1,
                "empty_containers": 1,
            }),
            "every garbage class is counted once: {answer}"
        );
    }

    #[test]
    fn the_nodes_filter_selects_by_kind_geometry_group_and_missing_material() {
        let (session, ids) = nodes_session();
        let ids_of = |answer: &Value| -> Vec<u64> {
            answer["nodes"].as_array().expect("the rows").iter().filter_map(|row| row["id"].as_u64()).collect()
        };
        let read = |filter: NodeFilter| session.read(Query::Nodes { filter }).expect("the nodes answer");

        let objects = read(NodeFilter { kind: Some(StructuralKind::Object), ..NodeFilter::default() });
        assert_eq!(ids_of(&objects), vec![10, 11, 7, 8, 9, 12], "the six objects in tree order");

        let assets = read(NodeFilter { geometry: Some(GeometryKind::Asset), ..NodeFilter::default() });
        assert_eq!(ids_of(&assets), vec![7, 8, 9], "three baked meshes");
        let features = read(NodeFilter { geometry: Some(GeometryKind::Feature), ..NodeFilter::default() });
        assert_eq!(ids_of(&features), vec![11]);
        let paths = read(NodeFilter { geometry: Some(GeometryKind::Path), ..NodeFilter::default() });
        assert_eq!(ids_of(&paths), vec![10]);
        let primitives = read(NodeFilter { geometry: Some(GeometryKind::Primitive), ..NodeFilter::default() });
        assert_eq!(ids_of(&primitives), vec![12]);

        let group = read(NodeFilter { group: Some(ids.group), ..NodeFilter::default() });
        assert_eq!(ids_of(&group), vec![5, 6, 10, 11, 7, 8, 9, 12], "the group and its whole subtree");
        let nested = read(NodeFilter { group: Some(ids.nested), ..NodeFilter::default() });
        assert_eq!(ids_of(&nested), vec![6, 10, 11]);

        let missing = read(NodeFilter { missing_material: Some(true), ..NodeFilter::default() });
        assert_eq!(
            ids_of(&missing),
            vec![4, 10, 11, 8, 9, 12],
            "the front and the objects without a render material; the shelf and the fridge wear one"
        );
        assert!(
            missing["nodes"]
                .as_array()
                .expect("the rows")
                .iter()
                .all(|row| row.get("render_material").is_none() && (row["kind"] == "panel" || row["kind"] == "object")),
            "only panels and objects can miss a render material"
        );
        let wearing = read(NodeFilter { missing_material: Some(false), ..NodeFilter::default() });
        assert_eq!(ids_of(&wearing), vec![2, 7]);
        let missing_panels = read(NodeFilter {
            kind: Some(StructuralKind::Panel),
            missing_material: Some(true),
            ..NodeFilter::default()
        });
        assert_eq!(ids_of(&missing_panels), vec![4]);

        let fridge = read(NodeFilter { name: Some("FRIDGE".to_owned()), ..NodeFilter::default() });
        assert_eq!(ids_of(&fridge), vec![7], "the name filter is a case-insensitive substring");
        let shard = read(NodeFilter { name: Some("shard".to_owned()), ..NodeFilter::default() });
        assert_eq!(ids_of(&shard), vec![8]);
        let none = read(NodeFilter { name: Some("nothing".to_owned()), ..NodeFilter::default() });
        assert!(ids_of(&none).is_empty());
        let named_meshes = read(NodeFilter {
            name: Some("fridge".to_owned()),
            geometry: Some(GeometryKind::Asset),
            ..NodeFilter::default()
        });
        assert_eq!(ids_of(&named_meshes), vec![7], "the name filter combines with the others");
    }

    #[test]
    fn the_nodes_filter_selects_by_subtree_world_box_and_near_point() {
        let (session, ids) = nodes_session();
        let ids_of = |answer: &Value| -> Vec<u64> {
            answer["nodes"].as_array().expect("the rows").iter().filter_map(|row| row["id"].as_u64()).collect()
        };
        let read = |filter: NodeFilter| session.read(Query::Nodes { filter }).expect("the nodes answer");

        let under = read(NodeFilter { under: Some(ids.group), ..NodeFilter::default() });
        assert_eq!(ids_of(&under), vec![5, 6, 10, 11, 7, 8, 9, 12], "under names the whole subtree");
        let under_leaf = read(NodeFilter { under: Some(ids.mesh), ..NodeFilter::default() });
        assert_eq!(ids_of(&under_leaf), vec![7], "under accepts a leaf as well as a container");

        let boxed = read(NodeFilter {
            geometry: Some(GeometryKind::Asset),
            in_bounds: Some(BoundsFilter { min: [5.0, 15.0, 25.0], max: [20.0, 40.0, 50.0] }),
            ..NodeFilter::default()
        });
        assert_eq!(ids_of(&boxed), vec![7], "the fridge's box meets the query box; the other meshes do not");
        let far = read(NodeFilter {
            in_bounds: Some(BoundsFilter { min: [900.0, 900.0, 900.0], max: [1000.0, 1000.0, 1000.0] }),
            ..NodeFilter::default()
        });
        assert!(ids_of(&far).is_empty(), "no node meets a box far from the scene");

        let near = read(NodeFilter {
            geometry: Some(GeometryKind::Asset),
            near: Some(NearFilter { at: [10.0, 20.0, 30.0], radius: 1.0 }),
            ..NodeFilter::default()
        });
        assert_eq!(ids_of(&near), vec![7], "the fridge's box stands 1 mm from the point; the others do not");
        let radius = read(NodeFilter {
            geometry: Some(GeometryKind::Asset),
            near: Some(NearFilter { at: [50.0, 50.0, 50.0], radius: 0.0 }),
            ..NodeFilter::default()
        });
        assert_eq!(ids_of(&radius), vec![7], "a zero radius keeps a box holding the point");
        let outside = read(NodeFilter {
            geometry: Some(GeometryKind::Asset),
            near: Some(NearFilter { at: [-100.0, 0.0, 0.0], radius: 50.0 }),
            ..NodeFilter::default()
        });
        assert!(ids_of(&outside).is_empty(), "a point far from every box keeps nothing");

        let missing = Id::new(9_999).expect("an id");
        let error = session
            .read(Query::Nodes { filter: NodeFilter { under: Some(missing), ..NodeFilter::default() } })
            .expect_err("an unknown under node is refused");
        assert!(error.to_string().contains("9999"), "{error}");
        let inverted = BoundsFilter { min: [10.0, 0.0, 0.0], max: [0.0, 10.0, 10.0] };
        let error = session
            .read(Query::Nodes { filter: NodeFilter { in_bounds: Some(inverted), ..NodeFilter::default() } })
            .expect_err("an inverted box is refused");
        assert!(error.to_string().contains("minimum"), "{error}");
        let error = session
            .read(Query::Nodes {
                filter: NodeFilter { near: Some(NearFilter { at: [0.0; 3], radius: -1.0 }), ..NodeFilter::default() },
            })
            .expect_err("a negative radius is refused");
        assert!(error.to_string().contains("radius"), "{error}");
    }

    #[test]
    fn one_node_in_full_carries_the_placement_matrix_outline_banding_profiles_machining_and_materials() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("the shelf");
        project
            .set_panel_material(panel, ItemId::new(1, 1).expect("a board"), millimetres(18))
            .expect("the board is named");
        project
            .set_node_material(panel, Some(Appearance::base_only(MaterialRef::new(9).expect("a render material"))))
            .expect("the render material is named");
        let top = model::EdgeRef::Rect { edge: model::RectEdge::Top.id() };
        project
            .set_edge_banding(
                panel,
                model::EdgeBanding::new(
                    model::RectEdge::Right.id(),
                    ItemId::new(1, 2).expect("a band"),
                    true,
                    millimetres(1),
                    millimetres(18),
                )
                .expect("a band"),
            )
            .expect("the band is set");
        let profile = model::EdgeProfile::roundover(top, millimetres(3)).expect("a profile");
        project.set_panel_profile(panel, profile).expect("the profile is set");
        let rect = model::PanelRect::new(millimetres(20), millimetres(20), millimetres(80), millimetres(50))
            .expect("a rectangle");
        let cutout = project
            .add_cutout(panel, model::CutoutShape::Rectangle(rect), model::CutoutDepth::Through, model::FaceSide::A)
            .expect("a cutout");
        let session = Session::with_directory(project, sample_catalog());

        let answer = session.read(Query::Node { node: panel, full: true }).expect("the node is answered");
        assert_eq!(answer["id"], 2);
        assert_eq!(answer["kind"], "panel");
        assert_eq!(answer["placement"]["translation_mm"], json!([0.0, 0.0, 0.0]));
        assert_eq!(answer["placement"]["rotation"], json!([0.0, 0.0, 0.0, 1.0]));
        let matrix = answer["world_matrix"].as_array().expect("a 4x4 matrix");
        assert_eq!(matrix.len(), 4);
        assert_eq!(answer["world_matrix"][0][0], 1.0);
        assert_eq!(answer["world_matrix"][3][3], 1.0);
        let segments = answer["outline"]["segments"].as_array().expect("the outline segments");
        assert_eq!(segments.len(), 4, "a plain rectangle is four segments");
        assert!(segments.iter().all(|segment| {
            segment["kind"] == "line"
                && segment["from_local_mm"].is_array()
                && segment["from_world_mm"].is_array()
                && segment["to_world_mm"].is_array()
        }));
        assert_eq!(answer["banding"].as_array().map(Vec::len), Some(1));
        assert_eq!(answer["banding"][0]["kind"], "edge");
        assert_eq!(answer["profiles"].as_array().map(Vec::len), Some(1));
        assert_eq!(answer["profiles"][0]["kind"]["kind"], "roundover");
        assert_eq!(answer["machining"].as_array().map(Vec::len), Some(1));
        assert_eq!(answer["machining"][0]["id"], cutout.get());
        assert_eq!(answer["materials"]["catalogue"], "1-1");
        assert_eq!(answer["materials"]["render_material"], 9);
        assert_eq!(answer["panel"]["nominal_size_mm"], json!([700.0, 500.0]));

        let plain = session.read(Query::Node { node: panel, full: false }).expect("the short node is answered");
        assert!(plain.get("outline").is_none(), "the short node carries its row, placement and matrix only");
        assert!(plain["world_matrix"].is_array());
        assert!(plain.get("profiles").is_none());

        let missing = Id::new(9_999).expect("an id");
        let error = session.read(Query::Node { node: missing, full: true }).expect_err("no such node");
        assert!(error.to_string().contains("9999"), "{error}");
    }

    #[test]
    fn the_nodes_answer_is_bounded_by_the_limit_and_counts_the_whole_selection() {
        let p = millimetres;
        let mut project = sample_project();
        let root = project.root().id();
        let group = project.add_component(root, "Big", Placement::IDENTITY).expect("a group");
        for index in 0..130 {
            let line = Path::polyline(vec![[p(0), p(0)], [p(100), p(0)]], false).expect("an open line");
            project
                .add_object(group, format!("Line {index}"), Placement::IDENTITY, Geometry::Path(line))
                .expect("a line object");
        }
        let session = Session::with_directory(project, sample_catalog());
        let answer = session.read(Query::Nodes { filter: NodeFilter::default() }).expect("the nodes answer");
        assert_eq!(
            answer["nodes"].as_array().map(Vec::len),
            Some(DEFAULT_NODE_LIMIT as usize),
            "the default limit bounds a large scene"
        );
        assert_eq!(answer["total"], 134, "three sample nodes, the group and 130 lines");
        assert_eq!(answer["limit"], u64::from(DEFAULT_NODE_LIMIT));

        let limited = session
            .read(Query::Nodes { filter: NodeFilter { limit: Some(5), ..NodeFilter::default() } })
            .expect("the nodes answer");
        assert_eq!(limited["nodes"].as_array().map(Vec::len), Some(5));
        assert_eq!(limited["total"], 134, "the limit never changes the total");

        let (session, _) = nodes_session();
        let limited = session
            .read(Query::Nodes { filter: NodeFilter { limit: Some(3), ..NodeFilter::default() } })
            .expect("the nodes answer");
        assert_eq!(limited["nodes"].as_array().map(Vec::len), Some(3));
        assert_eq!(limited["leftovers"]["closed_paths"], 1, "the summary covers the whole selection");
        assert_eq!(limited["leftovers"]["empty_containers"], 1);
    }

    #[test]
    fn the_nodes_filter_refuses_a_limit_or_group_it_cannot_read() {
        let (session, _) = nodes_session();
        for limit in [0, MAX_NODE_LIMIT.saturating_add(1)] {
            let error = session
                .read(Query::Nodes { filter: NodeFilter { limit: Some(limit), ..NodeFilter::default() } })
                .expect_err("the limit is out of range");
            let message = error.to_string();
            assert!(message.contains("limit"), "{message}");
            assert!(message.contains("1000"), "the sentence names the bound: {message}");
        }

        let missing = Id::new(9_999).expect("an id");
        let error = session
            .read(Query::Nodes { filter: NodeFilter { group: Some(missing), ..NodeFilter::default() } })
            .expect_err("an unknown group is refused");
        assert!(error.to_string().contains("9999"), "{error}");

        let panel = Id::new(2).expect("the shelf");
        let error = session
            .read(Query::Nodes { filter: NodeFilter { group: Some(panel), ..NodeFilter::default() } })
            .expect_err("a panel holds no group");
        let message = error.to_string();
        assert!(message.contains("2") && message.contains("not a container"), "{message}");
    }
    #[test]
    fn a_profile_member_is_reported_as_its_own_geometry_kind_with_its_measured_bounds() {
        let p = millimetres;
        let mut project = sample_project();
        let root = project.root().id();
        let member = model::ProfileMember::new(
            model::Path::rectangle([Length::ZERO, Length::ZERO], [p(40), p(20)]).expect("a section"),
            None,
            model::ProfileGuide::straight(p(600)).expect("a straight guide"),
            model::SectionPlacement::IDENTITY,
            model::ProfileEnds::NONE,
        )
        .expect("a profile member");
        let profile = project
            .add_object(root, "Plinth", Placement::IDENTITY, Geometry::Profile(member))
            .expect("add the profile");
        let session = Session::with_directory(project, sample_catalog());
        let before = session.project().revision();
        let answer = session
            .read(Query::Nodes {
                filter: NodeFilter { geometry: Some(GeometryKind::Profile), ..NodeFilter::default() },
            })
            .expect("the node rows are answered");
        assert_eq!(session.project().revision(), before, "a read writes nothing");
        assert_eq!(answer["total"], 1, "only the profile member matches the kind filter");
        let row = row_for(&answer, profile);
        assert_eq!(row["geometry"], "profile");
        assert_eq!(row["local_min_mm"], json!([0.0, 0.0, 0.0]));
        assert_eq!(row["local_size_mm"], json!([40.0, 20.0, 600.0]));
        assert_eq!(row["leftover"], Value::Null, "a profile member is no import leftover");

        let bounds = session.read(Query::Bounds { node: profile }).expect("the profile's bounds");
        assert_eq!(bounds["local_size_mm"], json!([40.0, 20.0, 600.0]));
    }

    #[test]
    fn a_swept_body_reports_its_measured_bounds_and_its_feature_in_the_full_node_report() {
        let p = millimetres;
        let mut project = sample_project();
        let root = project.root().id();
        let section = model::Path::rectangle([Length::ZERO, Length::ZERO], [p(20), p(10)]).expect("a section");
        let sweep = model::Sweep::new(
            vec![
                model::SweepStation::at([Length::ZERO, Length::ZERO, Length::ZERO]),
                model::SweepStation {
                    at: [Length::ZERO, Length::ZERO, p(120)],
                    via: None,
                    scale: 500,
                    twist: Degrees::from_millidegrees(30_000),
                },
            ],
            Degrees::from_millidegrees(15_000),
            model::SweepEnds::NONE,
        )
        .expect("a sweep");
        let body = model::Constructive::new(section, Vec::new(), vec![model::Feature::Sweep(sweep)]).expect("a body");
        let flame = project
            .add_object(root, "Flame", Placement::IDENTITY, Geometry::Constructive(body))
            .expect("add the swept body");
        let session = Session::with_directory(project, sample_catalog());
        let answer = session.read(Query::Node { node: flame, full: true }).expect("the node report");
        assert_eq!(answer["geometry"], "feature");
        let sweep = &answer["sweep"];
        assert_eq!(sweep["stations"].as_array().map(Vec::len), Some(2), "both stations are reported");
        assert_eq!(sweep["stations"][1]["scale"], 500);
        assert_eq!(sweep["orientation"], 15_000, "the angle is in millidegrees");
        assert_eq!(sweep["ends"]["end"], "cap");
        let bounds = session.read(Query::Bounds { node: flame }).expect("the swept bounds");
        let size = bounds["local_size_mm"].as_array().expect("three extents");
        assert_eq!(size.len(), 3);
        let height = size[2].as_f64().expect("a height");
        assert!((height - 120.0).abs() < 12.0, "the measured box follows the guide: {size:?}");
    }

    #[test]
    fn a_lofted_body_reports_its_measured_bounds_and_its_sections_in_the_full_node_report() {
        let p = millimetres;
        let mut project = sample_project();
        let root = project.root().id();
        let square =
            |size: i64| model::Path::rectangle([Length::ZERO, Length::ZERO], [p(size), p(size)]).expect("a square");
        let placed = Placement::new(geom::DVec3::new(0.0, 0.0, 100.0), geom::DQuat::IDENTITY).expect("a placement");
        let body = model::Constructive::loft(
            vec![model::LoftSection::new(square(20), Placement::IDENTITY), model::LoftSection::new(square(10), placed)],
            model::SweepEnds::NONE,
        )
        .expect("a loft body");
        let loft = project
            .add_object(root, "Loft", Placement::IDENTITY, Geometry::Constructive(body))
            .expect("add the lofted body");
        let session = Session::with_directory(project, sample_catalog());
        let answer = session.read(Query::Node { node: loft, full: true }).expect("the node report");
        assert_eq!(answer["geometry"], "feature");
        let stored = &answer["loft"];
        assert_eq!(stored["sections"].as_array().map(Vec::len), Some(2), "both sections are reported");
        assert_eq!(stored["ends"]["start"], "cap");
        let bounds = session.read(Query::Bounds { node: loft }).expect("the loft bounds");
        let size = bounds["local_size_mm"].as_array().expect("three extents");
        assert_eq!(size.len(), 3);
        let height = size[2].as_f64().expect("a height");
        assert!((height - 100.0).abs() < 1.0, "the measured box spans both sections: {size:?}");
    }
}
