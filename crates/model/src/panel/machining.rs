//! Machining operations on a panel and the core trace that decides whether they are legal.
//!
//! A panel owns one ordered list of [`Machining`] records. Each record has a stable id, an anchor
//! that says which face or edge it acts on, and tagged parameters that say what it does. Most kinds
//! remove material and the document stores the operation, never the removed solid; a fastener row
//! removes nothing and places hardware instead, which is why its kind declares that it compiles to
//! no effect. A through cutout may not empty or split the remaining core; the trace subtracts the
//! exact union of every through cutout from the core region, so a rectangle and a contour ring take
//! the same part in it.

use geom::{DVec2, Rect, Region, RegionError, subtract_regions};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    Contour, ContourSegmentId, EdgeId, FaceSide, ItemId, Length, MachiningId, Panel, PanelGeometry, PanelRect,
    ProjectError, panel::geometry::DEFAULT_CUTOUT_RECT,
};

/// One machining operation owned by a panel.
///
/// The record is the unit the card lists, the diagnostics name and the commands edit. Its id is
/// stable for the life of the panel, its anchor says where it acts, and its parameters say what it
/// does. The list order is the order the operations apply in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Machining {
    id: MachiningId,
    anchor: MachiningAnchor,
    params: MachiningParams,
}

impl Machining {
    /// Builds a machining record the caller has already validated.
    pub const fn new(id: MachiningId, anchor: MachiningAnchor, params: MachiningParams) -> Self {
        Self { id, anchor, params }
    }

    /// The stable machining id.
    pub const fn id(&self) -> MachiningId {
        self.id
    }

    /// Points the record at the id its panel was copied to.
    ///
    /// Machining ids share the document id space and are scanned for uniqueness with node ids, so a
    /// copy of a panel takes fresh ones (`tree::assign_new_ids`).
    pub(crate) fn set_id(&mut self, id: MachiningId) {
        self.id = id;
    }

    /// The face or edge this operation is anchored to.
    pub const fn anchor(&self) -> MachiningAnchor {
        self.anchor
    }

    /// The operation parameters.
    pub const fn params(&self) -> &MachiningParams {
        &self.params
    }

    /// The cutout parameters, when this record is a cutout.
    pub fn cutout(&self) -> Option<&Cutout> {
        match &self.params {
            MachiningParams::Cutout(cutout) => Some(cutout),
            MachiningParams::Groove(_) | MachiningParams::Milling(_) | MachiningParams::Fasten(_) => None,
        }
    }

    /// The cutout parameters for an edit in place.
    pub(crate) fn cutout_mut(&mut self) -> Option<&mut Cutout> {
        match &mut self.params {
            MachiningParams::Cutout(cutout) => Some(cutout),
            MachiningParams::Groove(_) | MachiningParams::Milling(_) | MachiningParams::Fasten(_) => None,
        }
    }

    /// The groove parameters, when this record is a groove.
    pub fn groove(&self) -> Option<&Groove> {
        match &self.params {
            MachiningParams::Groove(groove) => Some(groove),
            MachiningParams::Cutout(_) | MachiningParams::Milling(_) | MachiningParams::Fasten(_) => None,
        }
    }

    /// The milling parameters, when this record is a milling.
    pub fn milling(&self) -> Option<&Milling> {
        match &self.params {
            MachiningParams::Milling(milling) => Some(milling),
            MachiningParams::Cutout(_) | MachiningParams::Groove(_) | MachiningParams::Fasten(_) => None,
        }
    }

    /// The fastener row parameters, when this record is a row of fasteners.
    pub fn fastening(&self) -> Option<&Fastening> {
        match &self.params {
            MachiningParams::Fasten(fastening) => Some(fastening),
            MachiningParams::Cutout(_) | MachiningParams::Groove(_) | MachiningParams::Milling(_) => None,
        }
    }
}

/// Where a machining operation acts on the panel.
///
/// A face anchor names the large face the operation enters from; an edge anchor names one edge of
/// the outline. Every operation declares which anchors it accepts, so a loaded file cannot pair a
/// cutout with an edge or an edge groove with a face.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MachiningAnchor {
    /// The operation acts through one large face.
    Face {
        /// The face it enters from.
        side: FaceSide,
    },
    /// The operation follows one edge of the outline.
    Edge {
        /// The outline edge or ring segment it follows.
        edge: EdgeRef,
    },
}

impl MachiningAnchor {
    /// An anchor on a large face.
    pub const fn face(side: FaceSide) -> Self {
        Self::Face { side }
    }

    /// An anchor on an outline edge.
    pub const fn edge(edge: EdgeRef) -> Self {
        Self::Edge { edge }
    }

    /// The face side, when this anchor is a face.
    pub const fn as_face(self) -> Option<FaceSide> {
        match self {
            Self::Face { side } => Some(side),
            Self::Edge { .. } => None,
        }
    }

    /// The edge, when this anchor is an edge.
    pub const fn as_edge(self) -> Option<EdgeRef> {
        match self {
            Self::Face { .. } => None,
            Self::Edge { edge } => Some(edge),
        }
    }
}

/// A reference to one edge of a panel outline.
///
/// A rectangular or shaped outline names a straight edge by its stable [`EdgeId`]; a contour panel
/// names one ring segment by its stable [`ContourSegmentId`]. The reference is a topology reference:
/// it travels with the outline edit and never carries coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EdgeRef {
    /// A straight edge of the nominal rectangle, ids 1..4.
    Rect {
        /// The edge id.
        edge: EdgeId,
    },
    /// One segment of a stored contour outline.
    Ring {
        /// The ring segment id.
        segment: ContourSegmentId,
    },
}

impl std::fmt::Display for EdgeRef {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rect { edge } => write!(formatter, "edge {edge}"),
            Self::Ring { segment } => write!(formatter, "ring segment {segment}"),
        }
    }
}

/// The typed parameters of a machining operation.
///
/// The variant is the operation kind; it is tagged in the file, so a newer file with an operation
/// this build does not know is a readable load error rather than a reinterpretation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MachiningParams {
    /// A volume removed from the panel.
    Cutout(Cutout),
    /// A slot cut into one end of the panel, along an outline edge.
    Groove(Groove),
    /// A cutter following the panel's outline, removing a band of material.
    Milling(Milling),
    /// A row of fasteners along one end of the panel: hardware placed, no material removed.
    Fasten(Fastening),
}

impl MachiningParams {
    /// The kind of operation this value describes.
    pub const fn kind(&self) -> MachiningKind {
        match self {
            Self::Cutout(_) => MachiningKind::Cutout,
            Self::Groove(_) => MachiningKind::Groove,
            Self::Milling(_) => MachiningKind::Milling,
            Self::Fasten(_) => MachiningKind::Fasten,
        }
    }

    /// The static descriptor of this operation kind.
    pub const fn descriptor(&self) -> &'static MachiningDescriptor {
        self.kind().descriptor()
    }
}

/// The kind of a machining operation.
///
/// The kind is a value, not a rule: the behaviour of a kind lives in its [`MachiningDescriptor`] and
/// in the compiler that consumes the typed parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachiningKind {
    /// A volume removed through or into a face.
    Cutout,
    /// A slot cut into one end of the panel, along an outline edge.
    Groove,
    /// A cutter following the panel's outline, removing a band of material.
    Milling,
    /// A row of fasteners along one end of the panel, placed rather than cut.
    Fasten,
}

impl MachiningKind {
    /// Every kind this build understands, in the order the add menu lists them.
    pub const ALL: &'static [MachiningKind] = &[Self::Cutout, Self::Groove, Self::Milling, Self::Fasten];

    /// The stable name of the kind; it is also the tag the file writes.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Cutout => "cutout",
            Self::Groove => "groove",
            Self::Milling => "milling",
            Self::Fasten => "fasten",
        }
    }

    /// The user-facing name of the kind, shown in the add menu and the operation header.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cutout => "Cutout",
            Self::Groove => "Groove",
            Self::Milling => "Milling",
            Self::Fasten => "Fastener line",
        }
    }

    /// The static descriptor of this kind.
    pub const fn descriptor(self) -> &'static MachiningDescriptor {
        match self {
            Self::Cutout => &CUTOUT_DESCRIPTOR,
            Self::Groove => &GROOVE_DESCRIPTOR,
            Self::Milling => &MILLING_DESCRIPTOR,
            Self::Fasten => &FASTEN_DESCRIPTOR,
        }
    }
}

/// How the panel card groups operation kinds in its add menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachiningCategory {
    /// A volume removed from the panel.
    Cut,
    /// A slot cut into the panel's material.
    Slot,
    /// A pass along an outline with a cutter.
    Mill,
    /// Hardware placed on the panel, which removes nothing.
    Fasten,
}

impl MachiningCategory {
    /// The user-facing name of the category, used as the add-menu group heading.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cut => "Cut",
            Self::Slot => "Slot",
            Self::Mill => "Mill",
            Self::Fasten => "Fasten",
        }
    }
}

/// When an operation applies to the panel body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachiningStage {
    /// Changes the planar core region before the body is extruded.
    Shape,
    /// Adds or removes a tool body after the base extrusion.
    Post,
    /// Deforms the finished body; reserved for the deferred bend.
    Deform,
}

/// What an operation kind accepts as input.
///
/// The flags are the rule the load path, the add command and the card share: an operation that
/// declares no edge anchor cannot be stored on one, and the card shows controls only for a depth
/// mode the kind offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MachiningCapabilities {
    face: bool,
    edge: bool,
    through: bool,
    blind: bool,
}

impl MachiningCapabilities {
    /// A face operation that cuts through the panel or to a blind depth.
    pub const FACE_CUT: Self = Self { face: true, edge: false, through: true, blind: true };

    /// An operation along one outline edge that stops at a depth.
    pub const EDGE_SLOT: Self = Self { face: false, edge: true, through: false, blind: true };

    /// An operation from one large face that removes the full thickness.
    pub const FACE_THROUGH: Self = Self { face: true, edge: false, through: true, blind: false };

    /// An operation along one outline edge that removes nothing: it places hardware there.
    pub const EDGE_FIX: Self = Self { face: false, edge: true, through: false, blind: false };

    /// Whether the kind accepts this anchor.
    pub const fn accepts_anchor(self, anchor: MachiningAnchor) -> bool {
        match anchor {
            MachiningAnchor::Face { .. } => self.face,
            MachiningAnchor::Edge { .. } => self.edge,
        }
    }

    /// Whether the kind accepts this depth mode.
    pub const fn accepts_depth(self, depth: CutoutDepth) -> bool {
        match depth {
            CutoutDepth::Through => self.through,
            CutoutDepth::Blind { .. } => self.blind,
        }
    }

    /// Whether the kind can enter through a large face.
    pub const fn face(self) -> bool {
        self.face
    }

    /// Whether the kind can follow an outline edge.
    pub const fn edge(self) -> bool {
        self.edge
    }

    /// Whether the kind can remove the full thickness.
    pub const fn through(self) -> bool {
        self.through
    }

    /// Whether the kind can stop at a depth.
    pub const fn blind(self) -> bool {
        self.blind
    }
}

/// The static description of one machining kind.
///
/// The table is the one list the card builds its add menu from and the one place the load path reads
/// an operation's rules. It is not document data and is never serialized: the file stores the kind
/// tag, and this build maps it back to a descriptor.
#[derive(Clone, Copy, Debug)]
pub struct MachiningDescriptor {
    kind: MachiningKind,
    category: MachiningCategory,
    stage: MachiningStage,
    capabilities: MachiningCapabilities,
    default: fn() -> MachiningParams,
}

impl MachiningDescriptor {
    /// Builds one table row.
    pub const fn new(
        kind: MachiningKind,
        category: MachiningCategory,
        stage: MachiningStage,
        capabilities: MachiningCapabilities,
        default: fn() -> MachiningParams,
    ) -> Self {
        Self { kind, category, stage, capabilities, default }
    }

    /// The kind this row describes.
    pub const fn kind(self) -> MachiningKind {
        self.kind
    }

    /// The add-menu group of the kind.
    pub const fn category(self) -> MachiningCategory {
        self.category
    }

    /// The stage the operation applies in.
    pub const fn stage(self) -> MachiningStage {
        self.stage
    }

    /// What the kind accepts as input.
    pub const fn capabilities(self) -> MachiningCapabilities {
        self.capabilities
    }

    /// The parameters a new operation of this kind starts with.
    pub fn default_params(self) -> MachiningParams {
        (self.default)()
    }
}

/// The cutout row of the descriptor table.
const CUTOUT_DESCRIPTOR: MachiningDescriptor = MachiningDescriptor::new(
    MachiningKind::Cutout,
    MachiningCategory::Cut,
    MachiningStage::Post,
    MachiningCapabilities::FACE_CUT,
    default_cutout,
);

/// The groove row of the descriptor table.
const GROOVE_DESCRIPTOR: MachiningDescriptor = MachiningDescriptor::new(
    MachiningKind::Groove,
    MachiningCategory::Slot,
    MachiningStage::Post,
    MachiningCapabilities::EDGE_SLOT,
    default_groove,
);

/// The milling row of the descriptor table.
const MILLING_DESCRIPTOR: MachiningDescriptor = MachiningDescriptor::new(
    MachiningKind::Milling,
    MachiningCategory::Mill,
    MachiningStage::Shape,
    MachiningCapabilities::FACE_THROUGH,
    default_milling,
);

/// The fastener row of the descriptor table.
///
/// The stage is `Post` and the compiler answers no effect: a row removes nothing, and what it places
/// is resolved from the fastener's own part document, not cut into the panel (ADR 0150).
const FASTEN_DESCRIPTOR: MachiningDescriptor = MachiningDescriptor::new(
    MachiningKind::Fasten,
    MachiningCategory::Fasten,
    MachiningStage::Post,
    MachiningCapabilities::EDGE_FIX,
    default_fasten,
);

/// Every machining kind this build understands, in add-menu order.
///
/// The table and [`MachiningKind::ALL`] name the same kinds; a unit test keeps them in step.
pub const MACHINING_DESCRIPTORS: &[MachiningDescriptor] =
    &[CUTOUT_DESCRIPTOR, GROOVE_DESCRIPTOR, MILLING_DESCRIPTOR, FASTEN_DESCRIPTOR];

/// The starting parameters of a new cutout: a through cutout in the panel's zero corner.
///
/// The value is a placeholder the user edits; the add command validates it against the actual panel,
/// so a panel too small for it rejects the command instead of storing an operation that cannot be
/// built.
fn default_cutout() -> MachiningParams {
    MachiningParams::Cutout(Cutout::new(CutoutShape::Rectangle(DEFAULT_CUTOUT_RECT), CutoutDepth::Through))
}

/// The starting numbers of a new groove: the 4 mm kerf a 4 mm back sheet sits in, 8 mm deep.
///
/// The offset is where the slot sits across the thickness, and seven millimetres from face B is
/// about the middle of an 18 mm board. The value is a placeholder: the add command measures it
/// against the panel it lands on and refuses a board that cannot hold it.
fn default_groove() -> MachiningParams {
    MachiningParams::Groove(Groove::new(
        Length::from_micrometres(4_000),
        Length::from_micrometres(8_000),
        Length::from_micrometres(7_000),
        GrooveSpan::Through,
    ))
}

/// The starting numbers of a new milling: the pass runs on the outline with the first record.
///
/// The catalogue may not carry that record: a milling whose cutter has left the park is a diagnostic
/// that names it, never a guess at the radius, and the card's picker replaces the number with a real
/// cutter before anything is cut. A zero offset is the pass that shapes the edge itself; an offset
/// inside the outline is a pass that cuts a band out of the face.
fn default_milling() -> MachiningParams {
    MachiningParams::Milling(Milling::new(ItemId::FIRST, Length::ZERO))
}

/// The starting numbers of a fastener row: the whole end, and the first record the shop has.
///
/// Like a milling's cutter, the record may be absent from the directory: the panel then reports a
/// diagnostic that names it and draws no fastener, and the card's picker replaces the placeholder
/// with a real record before anything is screwed on. The whole end is the row a maker means when
/// they have not said otherwise.
fn default_fasten() -> MachiningParams {
    MachiningParams::Fasten(Fastening::new(ItemId::FIRST, FastenSpan::Whole))
}

/// A cutout in a panel.
///
/// Coordinates are nominal panel-local: `(0, 0)` is the minimum corner of the nominal rectangle,
/// with `+X` along the length and `+Y` along the width. The core origin and included edge banding
/// never move the panel frame. The entry face comes from the record's [`MachiningAnchor`]: a blind
/// cutout removes material from that face up to its depth, while a through cutout removes the full
/// thickness.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cutout {
    shape: CutoutShape,
    depth: CutoutDepth,
}

impl Cutout {
    /// Creates cutout parameters.
    pub const fn new(shape: CutoutShape, depth: CutoutDepth) -> Self {
        Self { shape, depth }
    }

    /// The cutout outline in nominal panel-local coordinates.
    pub const fn shape(&self) -> &CutoutShape {
        &self.shape
    }

    /// Replaces the shape; the caller has already validated it against the panel.
    pub(crate) fn set_shape(&mut self, shape: CutoutShape) {
        self.shape = shape;
    }

    /// How deep the cutout goes.
    pub const fn depth(&self) -> CutoutDepth {
        self.depth
    }
}

/// The outline of a cutout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CutoutShape {
    /// A rectangle whose minimum corner is at `rect.x`, `rect.y` from the nominal panel zero.
    Rectangle(PanelRect),
    /// A closed ring of directed lines and arcs in nominal panel-local coordinates.
    ///
    /// A through ring is subtracted from the core exactly like a rectangle, so it may touch or cross
    /// the core boundary and open a notch; the core trace decides whether the remaining material is
    /// still one positive component. A blind ring may touch the edge.
    Contour(Contour),
}

impl CutoutShape {
    /// The exact region this shape removes, in nominal panel-local coordinates.
    ///
    /// The region keeps a ring's lines and arcs, so the core trace, the fit rules and the cutout
    /// overlap rule all read the same geometry without sampling.
    pub fn region(&self) -> Result<Region, ProjectError> {
        match self {
            Self::Rectangle(rect) => {
                let min = DVec2::new(rect.x().millimetres_f64(), rect.y().millimetres_f64());
                let max = DVec2::new(min.x + rect.width().millimetres_f64(), min.y + rect.height().millimetres_f64());
                Ok(Region::from_rect(Rect::new(min, max).map_err(RegionError::from)?)?)
            }
            Self::Contour(contour) => Ok(Region::new(contour.to_geometry()?, Vec::new())?),
        }
    }
}

/// How much material a cutout removes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CutoutDepth {
    /// Removes the full panel thickness.
    Through,
    /// Removes material from the entry face by `depth`.
    Blind {
        /// Depth measured from the entry face.
        depth: Length,
    },
}

/// A slot cut into one end of the panel, along one outline edge.
///
/// The workshop's «паз»: the 4 mm kerf a back sheet sits in is the commonest operation on a cabinet's
/// side, and it opens at the end face, so it follows an edge rather than a face. The width is
/// measured across the panel's thickness, the depth inwards from the end, and the offset from face
/// B. No cutter is stored: a slot is cut by a blade whose kerf is that width or by a router in
/// passes, and the park chooses between them, so the same document reaches a second machine without
/// its geometry changing (`docs/domain/technology.md` §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Groove {
    width: Length,
    depth: Length,
    offset: Length,
    span: GrooveSpan,
}

impl Groove {
    /// Creates groove parameters; the caller has already measured them against the panel.
    pub const fn new(width: Length, depth: Length, offset: Length, span: GrooveSpan) -> Self {
        Self { width, depth, offset, span }
    }

    /// The slot's width, measured across the panel's thickness.
    pub const fn width(self) -> Length {
        self.width
    }

    /// How far the slot reaches in from the end face.
    pub const fn depth(self) -> Length {
        self.depth
    }

    /// How far the slot's near side sits from face B.
    pub const fn offset(self) -> Length {
        self.offset
    }

    /// How much of the edge the slot runs along.
    pub const fn span(self) -> GrooveSpan {
        self.span
    }
}

/// How much of an edge a groove runs along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GrooveSpan {
    /// From the edge's start to its end.
    Through,
    /// From the edge's start for `length`; the rest of the end stands.
    Bounded {
        /// How far the slot runs.
        length: Length,
    },
}

/// A cutter following the panel's outline, removing the band it sweeps through the whole thickness.
///
/// The one operation that names its tool, because the cutter's radius *is* the radius the part's
/// corners come back with: a 2 mm cutter leaves 2 mm at every corner of the shape it makes. The
/// record keeps the offset the tool's axis runs at from the outline; the radius comes from the
/// catalogue, and a cutter that has left it is a diagnostic, never a guessed size.
///
/// The pass is through the panel, which is what a workshop asks of a cutter on a contour: the part is
/// shaped out of the board and the band it removes goes to waste. A pass that stops at a depth — a
/// rebate along the edge — would remove a band that leaves a ring of material on both sides of it,
/// which this kernel cannot subtract yet, so the record stores no depth and a shallower pass is a
/// later kind (`plan/debt.md` `[panel]`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Milling {
    cutter: ItemId,
    offset: Length,
}

impl Milling {
    /// Creates milling parameters; the caller has already checked its numbers.
    pub const fn new(cutter: ItemId, offset: Length) -> Self {
        Self { cutter, offset }
    }

    /// The catalogue record of the cutter, whose radius the cut is made with.
    pub const fn cutter(self) -> ItemId {
        self.cutter
    }

    /// How far inside the outline the cutter's axis runs.
    pub const fn offset(self) -> Length {
        self.offset
    }
}

/// A row of fasteners along one end of the panel: the line a shop drills dowels or confirmats along.
///
/// The row is not a list of holes. It is a fastener record and a stretch of one end, and everything
/// else follows: the positions from the span and the rule the fastener's own record carries, the
/// bores from the fastener's part document (ADR 0150, `docs/domain/technology.md` §3, §5). A row
/// whose fastener was replaced is therefore drilled where the new one goes, without the panel being
/// edited, and a row's holes are never stored.
///
/// The shape is a workshop's own, taken from the program whose behaviour our domain follows: an
/// element of the outline, a shift from one of its ends, how far the row runs, and the type of the
/// fastener (`TFix`: an element, `BegX`, `Length`, and the fastener's id). A free row across a face
/// is not this record: it names no element of the outline, and the outline is what an edge anchor is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fastening {
    fastener: ItemId,
    span: FastenSpan,
}

impl Fastening {
    /// Creates a fastener row; the caller has already measured it against the panel.
    pub const fn new(fastener: ItemId, span: FastenSpan) -> Self {
        Self { fastener, span }
    }

    /// The catalogue record of the fastener the row is made of.
    pub const fn fastener(self) -> ItemId {
        self.fastener
    }

    /// How much of the end the row runs along.
    pub const fn span(self) -> FastenSpan {
        self.span
    }
}

/// How much of an end a fastener row runs along.
///
/// The three shapes are the three a workshop names: the whole end, a length starting somewhere after
/// one of its ends, and a run that starts somewhere and stops a clearance short of the other end.
/// A margin before the end is a fitter's habit — a dowel in the last millimetre of a board splits
/// it — so the row carries it rather than the edge shrinking.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FastenSpan {
    /// From the edge's start to its end.
    Whole,
    /// From `inset` after `from` for `length`; the rest of the end stands free.
    Bounded {
        /// The end the row is measured from.
        from: FastenEnd,
        /// How far from that end the first fastener of the row may sit.
        inset: Length,
        /// How far the row runs from there.
        length: Length,
    },
    /// From `inset` after `from` up to `clearance` before the other end.
    Cleared {
        /// The end the row is measured from.
        from: FastenEnd,
        /// How far from that end the row starts.
        inset: Length,
        /// How far the row keeps from the other end.
        clearance: Length,
    },
}

/// The end of an edge a fastener row is measured from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FastenEnd {
    /// The edge's own start: vertex `i` for the edge that joins vertex `i` to `i + 1`.
    Start,
    /// The edge's far end.
    Finish,
}

impl FastenSpan {
    /// The stretch of an edge `available` long, as the distance of each of its ends from the start.
    ///
    /// `None` is a row that cannot be laid on that edge: an inset behind the start, a length that is
    /// not positive, or a run that reaches past the far end. The numbers are what the card shows and
    /// what the fastener's pattern is asked for, so one function answers both.
    pub fn along(self, available: Length) -> Option<(Length, Length)> {
        let (start, finish) = match self {
            Self::Whole => (Length::ZERO, available),
            Self::Bounded { from, inset, length } => {
                if inset.is_negative() || !length.is_positive() {
                    return None;
                }
                let far = inset.checked_add(length)?;
                if far > available {
                    return None;
                }
                match from {
                    FastenEnd::Start => (inset, far),
                    FastenEnd::Finish => (available.checked_sub(far)?, available.checked_sub(inset)?),
                }
            }
            Self::Cleared { from, inset, clearance } => {
                if inset.is_negative() || clearance.is_negative() {
                    return None;
                }
                // The row reaches from `inset` off one end to `clearance` off the other, so the two
                // margins must leave a stretch between them.
                let high = available.checked_sub(inset)?;
                if clearance >= high {
                    return None;
                }
                match from {
                    FastenEnd::Start => (inset, available.checked_sub(clearance)?),
                    FastenEnd::Finish => (clearance, high),
                }
            }
        };
        Some((start, finish))
    }
}

/// Why the through cutouts of a panel do not leave a usable core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreViolation {
    /// The through cutouts remove the whole core.
    Removed,
    /// The remaining core is split into disconnected material pieces.
    Split,
}

/// The core minus the union of the through cutouts, traced into material regions.
///
/// The core is the resolved region itself, so a rectangle, a shaped outline and a contour ring take
/// the same path: a through cutout that touches or crosses the boundary opens a notch, and the
/// remaining material must be one positive component. `extra` is a candidate cutout a command is
/// about to add, and `exclude` names the record an update replaces so it is not counted twice.
pub(crate) fn core_violation_of(
    panel: &Panel,
    geometry: &PanelGeometry,
    extra: Option<&Region>,
    exclude: Option<MachiningId>,
) -> Result<Option<CoreViolation>, ProjectError> {
    let mut cuts = Vec::new();
    for machining in panel.machining() {
        if exclude == Some(machining.id()) {
            continue;
        }
        let Some(cutout) = machining.cutout() else {
            continue;
        };
        if matches!(cutout.depth(), CutoutDepth::Through) {
            cuts.push(cutout.shape().region()?);
        }
    }
    if let Some(extra) = extra {
        cuts.push(extra.clone());
    }
    if cuts.is_empty() {
        return Ok(None);
    }
    let remaining = subtract_regions(std::slice::from_ref(geometry.core_region()), &cuts)?;
    if remaining.is_empty() {
        Ok(Some(CoreViolation::Removed))
    } else if remaining.len() > 1 {
        Ok(Some(CoreViolation::Split))
    } else if remaining.first().is_some_and(|region| region.area() <= 0.0) {
        Ok(Some(CoreViolation::Removed))
    } else {
        Ok(None)
    }
}

impl<'de> Deserialize<'de> for Machining {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            id: MachiningId,
            anchor: MachiningAnchor,
            params: MachiningParams,
        }

        let wire = Wire::deserialize(deserializer)?;
        Ok(Self { id: wire.id, anchor: wire.anchor, params: wire.params })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    use crate::fixtures::*;

    fn record(id: u64, anchor: MachiningAnchor, params: MachiningParams) -> Machining {
        Machining::new(MachiningId::new(id).expect("machining id"), anchor, params)
    }

    fn cutout_record(id: u64, shape: CutoutShape, depth: CutoutDepth, entry: FaceSide) -> Machining {
        record(id, MachiningAnchor::face(entry), MachiningParams::Cutout(Cutout::new(shape, depth)))
    }

    #[test]
    fn every_machining_kind_has_one_descriptor_row() {
        assert_eq!(MACHINING_DESCRIPTORS.len(), MachiningKind::ALL.len());
        for kind in MachiningKind::ALL {
            let descriptor = kind.descriptor();
            assert_eq!(descriptor.kind(), *kind);
            assert_eq!(MACHINING_DESCRIPTORS.iter().filter(|row| row.kind() == *kind).count(), 1);
        }
    }

    #[test]
    fn every_kind_and_category_has_a_user_facing_label() {
        for kind in MachiningKind::ALL {
            assert!(!kind.label().trim().is_empty(), "kind {} has no label", kind.id());
            assert!(
                !kind.descriptor().category().label().trim().is_empty(),
                "the category of kind {} has no label",
                kind.id()
            );
        }
    }

    #[test]
    fn the_cutout_descriptor_declares_its_category_stage_and_capabilities() {
        let descriptor = MachiningKind::Cutout.descriptor();
        assert_eq!(descriptor.category(), MachiningCategory::Cut);
        assert_eq!(descriptor.stage(), MachiningStage::Post);
        let capabilities = descriptor.capabilities();
        assert!(capabilities.face());
        assert!(!capabilities.edge());
        assert!(capabilities.through());
        assert!(capabilities.blind());
        assert!(capabilities.accepts_anchor(MachiningAnchor::face(FaceSide::A)));
        assert!(
            !capabilities.accepts_anchor(MachiningAnchor::edge(EdgeRef::Rect { edge: crate::RectEdge::Bottom.id() }))
        );
    }

    #[test]
    fn the_params_kind_matches_the_tag_the_file_writes() {
        let params = MachiningParams::Cutout(Cutout::new(
            CutoutShape::Rectangle(sample_rect(10, 10, 100, 50)),
            CutoutDepth::Through,
        ));
        let text = serde_json::to_string(&params).expect("serialize params");
        assert!(text.contains(&format!("\"kind\":\"{}\"", params.kind().id())), "{text}");
        assert_eq!(params.descriptor().kind(), params.kind());
    }

    #[test]
    fn the_default_cutout_is_a_through_face_operation_the_table_describes() {
        let params = MachiningKind::Cutout.descriptor().default_params();
        assert_eq!(params.kind(), MachiningKind::Cutout);
        assert!(params.descriptor().capabilities().accepts_anchor(MachiningAnchor::face(FaceSide::A)));
        let MachiningParams::Cutout(cutout) = &params else { panic!("a new cutout is a cutout") };
        assert_eq!(cutout.depth(), CutoutDepth::Through);
        let CutoutShape::Rectangle(rect) = cutout.shape() else {
            panic!("a new cutout starts as a rectangle");
        };
        assert!(rect.width().is_positive() && rect.height().is_positive());
        assert!(params.descriptor().capabilities().accepts_depth(cutout.depth()));
    }

    #[test]
    fn a_groove_round_trips_with_its_numbers() {
        let params = MachiningParams::Groove(Groove::new(
            millimetres(4),
            millimetres(8),
            millimetres(7),
            GrooveSpan::Bounded { length: millimetres(300) },
        ));
        let text = serde_json::to_string(&params).expect("serialize a groove");
        assert!(text.contains("\"kind\":\"groove\""), "{text}");
        assert!(!text.contains("\"cutter\""), "a groove stores no tool (Q2 A): {text}");
        assert!(!text.contains("\"tool\""), "a groove stores no tool (Q2 A): {text}");
        let decoded: MachiningParams = serde_json::from_str(&text).expect("deserialize a groove");
        assert_eq!(decoded, params);
        let MachiningParams::Groove(groove) = decoded else { panic!("a groove decodes as a groove") };
        assert_eq!(groove.width(), millimetres(4));
        assert_eq!(groove.depth(), millimetres(8));
        assert_eq!(groove.offset(), millimetres(7));
        assert_eq!(groove.span(), GrooveSpan::Bounded { length: millimetres(300) });
    }

    #[test]
    fn a_milling_round_trips_with_its_cutter() {
        let cutter = ItemId::new(2, 7).expect("a cutter");
        let params = MachiningParams::Milling(Milling::new(cutter, millimetres(1)));
        let text = serde_json::to_string(&params).expect("serialize a milling");
        assert!(text.contains("\"kind\":\"milling\""), "{text}");
        assert!(text.contains("\"cutter\""), "the tool is written: {text}");
        assert!(!text.contains("\"depth\""), "a milling is a through pass: {text}");
        let decoded: MachiningParams = serde_json::from_str(&text).expect("deserialize a milling");
        assert_eq!(decoded, params);
        let MachiningParams::Milling(milling) = decoded else { panic!("a milling decodes as a milling") };
        assert_eq!(milling.cutter(), cutter);
        assert_eq!(milling.offset(), millimetres(1));
    }

    #[test]
    fn a_fastener_row_round_trips_with_its_record_and_its_stretch() {
        let fastener = ItemId::new(21, 3).expect("a fastener");
        let span = FastenSpan::Bounded { from: FastenEnd::Start, inset: millimetres(37), length: millimetres(200) };
        let params = MachiningParams::Fasten(Fastening::new(fastener, span));
        let text = serde_json::to_string(&params).expect("serialize a fastener row");
        assert!(text.contains("\"kind\":\"fasten\""), "{text}");
        assert!(text.contains("\"bounded\""), "the stretch is written: {text}");
        let decoded: MachiningParams = serde_json::from_str(&text).expect("deserialize a fastener row");
        assert_eq!(decoded, params);
        let MachiningParams::Fasten(row) = decoded else { panic!("a fastener row decodes as one") };
        assert_eq!(row.fastener(), fastener);
        assert_eq!(row.span(), span);
        assert_eq!(params.kind().id(), "fasten");
    }

    #[test]
    fn a_fastener_row_knows_which_stretch_of_an_end_it_covers() {
        // A 700 mm end, a row 37 mm in from the start for 200 mm: the two ends of the row.
        let available = millimetres(700);
        assert_eq!(FastenSpan::Whole.along(available), Some((Length::ZERO, available)));
        assert_eq!(
            FastenSpan::Bounded { from: FastenEnd::Start, inset: millimetres(37), length: millimetres(200) }
                .along(available),
            Some((millimetres(37), millimetres(237)))
        );
        // The same row measured from the far end keeps its length and mirrors its margins.
        assert_eq!(
            FastenSpan::Bounded { from: FastenEnd::Finish, inset: millimetres(37), length: millimetres(200) }
                .along(available),
            Some((millimetres(463), millimetres(663)))
        );
        // A row that runs between two margins.
        assert_eq!(
            FastenSpan::Cleared { from: FastenEnd::Start, inset: millimetres(50), clearance: millimetres(50) }
                .along(available),
            Some((millimetres(50), millimetres(650)))
        );
        assert_eq!(
            FastenSpan::Cleared { from: FastenEnd::Finish, inset: millimetres(50), clearance: millimetres(50) }
                .along(available),
            Some((millimetres(50), millimetres(650)))
        );
        // A row that cannot lie on the end answers nothing at all.
        let too_long =
            FastenSpan::Bounded { from: FastenEnd::Start, inset: millimetres(600), length: millimetres(200) };
        assert_eq!(too_long.along(available), None);
        let backwards = FastenSpan::Bounded { from: FastenEnd::Start, inset: millimetres(-1), length: millimetres(10) };
        assert_eq!(backwards.along(available), None);
        let empty = FastenSpan::Bounded { from: FastenEnd::Start, inset: Length::ZERO, length: Length::ZERO };
        assert_eq!(empty.along(available), None);
        let squeezed =
            FastenSpan::Cleared { from: FastenEnd::Start, inset: millimetres(400), clearance: millimetres(400) };
        assert_eq!(squeezed.along(available), None);
    }

    #[test]
    fn the_fasten_descriptor_places_hardware_on_an_edge_and_removes_nothing() {
        let descriptor = MachiningKind::Fasten.descriptor();
        assert_eq!(descriptor.category(), MachiningCategory::Fasten);
        assert_eq!(descriptor.stage(), MachiningStage::Post);
        let capabilities = descriptor.capabilities();
        assert!(capabilities.edge() && !capabilities.face(), "a row runs along an end");
        assert!(!capabilities.through() && !capabilities.blind(), "a row cuts nothing");
        let default = descriptor.default_params();
        assert_eq!(default.kind(), MachiningKind::Fasten);
        let MachiningParams::Fasten(row) = default else { panic!("a new fastener row is one") };
        assert_eq!(row.span(), FastenSpan::Whole, "a row starts as the whole end");
    }

    #[test]
    fn the_groove_and_the_milling_take_their_own_anchors() {
        let groove = MachiningKind::Groove.descriptor().capabilities();
        assert!(groove.edge() && !groove.face(), "a groove opens at an end");
        assert!(!groove.through() && groove.blind(), "a groove stops inside the material");
        let milling = MachiningKind::Milling.descriptor().capabilities();
        assert!(milling.face() && !milling.edge(), "a milling enters through a face");
        assert!(milling.through() && !milling.blind(), "a milling cuts the part out, so it is through");
    }

    #[test]
    fn shaped_panel_with_machining_resizes() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Rectangle(sample_rect(10, 10, 100, 50));
        project.add_cutout(panel_id, shape, CutoutDepth::Through, FaceSide::A).expect("add cutout");
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(RectCorner::BottomLeft.id(), CornerFeatureKind::Radius { radius: millimetres(8) })
                    .expect("radius"),
            )
            .expect("shape the panel");
        let bigger = PanelNominalSize::new(millimetres(900), millimetres(600)).expect("valid size");
        project.set_panel_nominal_size(panel_id, bigger).expect("resize a shaped panel with machining");
        let panel = project.panel(panel_id).expect("panel");
        assert_eq!(panel.nominal_size(), bigger);
        assert!(panel.geometry_with_fallbacks().is_ok());
    }

    #[test]
    fn shaped_panel_with_machining_resolves_geometry() {
        let mut panel = sample_panel(Id::new(2).expect("id"), "Shaped");
        panel.upsert_corner_feature(
            CornerFeature::new(RectCorner::BottomLeft.id(), CornerFeatureKind::Radius { radius: millimetres(8) })
                .expect("radius"),
        );
        panel.push_machining(cutout_record(
            5,
            CutoutShape::Rectangle(sample_rect(10, 10, 100, 50)),
            CutoutDepth::Through,
            FaceSide::A,
        ));
        let geometry = panel.geometry_with_fallbacks().expect("shaped geometry with machining");
        assert!(geometry.core_length().is_positive());
        assert!(geometry.core_width().is_positive());
    }

    #[test]
    fn a_record_round_trips_with_id_anchor_and_params() {
        let machining = cutout_record(
            5,
            CutoutShape::Rectangle(sample_rect(10, 10, 100, 50)),
            CutoutDepth::Blind { depth: millimetres(8) },
            FaceSide::B,
        );
        let text = serde_json::to_string(&machining).expect("serialize machining");
        assert!(text.contains("\"kind\":\"cutout\""), "the parameters are tagged: {text}");
        assert!(text.contains("\"kind\":\"face\""), "the anchor is tagged: {text}");
        let decoded: Machining = serde_json::from_str(&text).expect("deserialize machining");
        assert_eq!(decoded, machining);
        assert_eq!(decoded.id(), MachiningId::new(5).expect("id"));
        assert_eq!(decoded.anchor().as_face(), Some(FaceSide::B));
    }

    fn panel_with_ring(shape: Contour) -> Panel {
        let mut panel = sample_panel(Id::new(2).expect("id"), "Ring cut");
        panel.push_machining(cutout_record(5, CutoutShape::Contour(shape), CutoutDepth::Through, FaceSide::A));
        panel
    }

    #[test]
    fn a_through_ring_inside_the_core_keeps_one_component() {
        let panel = panel_with_ring(ring(100, 100, 100, 60));
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        assert_eq!(panel.core_violation(&geometry), Ok(None));
    }

    #[test]
    fn a_through_ring_across_the_core_splits_it() {
        let panel = panel_with_ring(ring(-10, 200, 720, 60));
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        assert_eq!(panel.core_violation(&geometry), Ok(Some(CoreViolation::Split)));
    }

    #[test]
    fn a_through_ring_that_covers_the_core_removes_it() {
        let panel = panel_with_ring(ring(-10, -10, 720, 520));
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        assert_eq!(panel.core_violation(&geometry), Ok(Some(CoreViolation::Removed)));
    }
}
