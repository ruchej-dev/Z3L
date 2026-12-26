//! Why a project cannot be loaded, constructed or mutated.
//!
//! Every failure is a readable error naming the node, panel or field that caused it. A hostile file
//! and a rejected command go through the same type, so the UI and the loader report the same reason.

use thiserror::Error;

use crate::*;

/// Why a project cannot be loaded, constructed or mutated.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ProjectError {
    /// The file was written by a newer or otherwise unsupported schema.
    ///
    /// The number is carried as the file spells it, because the number is a sentence a person reads
    /// and not a key: a value that is not a whole number names itself, and an absent one reads as
    /// `missing` instead of a type error.
    #[error("unsupported schema version {found}; this build supports {supported}")]
    UnsupportedSchemaVersion {
        /// The version found in the document, or the word saying there is none.
        found: String,
        /// The version supported by this build.
        supported: u32,
    },
    /// The root of a loaded document carries a pivot offset, but the root defines the world frame.
    #[error("the root's pivot must be zero, found {found:?}")]
    RootPivotNotZero {
        /// The offset found in the file.
        found: PivotLocal,
    },
    /// Two nodes in the tree use the same id.
    #[error("duplicate document id {0}")]
    DuplicateId(Id),
    /// A geometry payload is invalid.
    #[error("invalid geometry: {0}")]
    InvalidGeometry(#[from] MeshError),
    /// A constructive contour or feature list is invalid.
    #[error("invalid constructive geometry: {0}")]
    InvalidConstructive(#[from] ConstructiveError),
    /// A primitive shape or its parameters are invalid.
    #[error("invalid primitive geometry: {0}")]
    InvalidPrimitive(#[from] PrimitiveError),
    /// A profile member's section, guide or ends are invalid.
    #[error("invalid profile member geometry: {0}")]
    InvalidProfileMember(#[from] MemberError),
    /// A contact plane, host binding or contact placement is invalid.
    #[error("invalid contact placement: {0}")]
    Contact(#[from] crate::ContactError),
    /// A dimension or annotation is invalid.
    #[error("invalid drafting record: {0}")]
    Drafting(#[from] crate::DraftingError),
    /// An array record or array operation is invalid.
    #[error("invalid array: {0}")]
    Array(#[from] crate::ArrayError),
    /// A plinth's run, kind or entity is invalid.
    #[error("invalid plinth construction: {0}")]
    InvalidPlinth(#[from] PlinthError),
    /// An authored camera could not be built.
    #[error(transparent)]
    Camera(#[from] CameraError),
    /// An authored light could not be built.
    #[error(transparent)]
    Light(#[from] LightError),
    /// The lighting environment record is malformed.
    #[error(transparent)]
    Environment(#[from] EnvironmentError),
    /// A light's photometric profile is malformed.
    #[error(transparent)]
    Ies(#[from] IesError),
    /// The requested node is not an authored camera.
    #[error("camera {id} not found")]
    CameraNotFound {
        /// The missing camera id.
        id: Id,
    },
    /// The requested node is not an authored light.
    #[error("light {id} not found")]
    LightNotFound {
        /// The missing light id.
        id: Id,
    },
    /// The node tree is nested more deeply than the supported limit.
    #[error("container nesting exceeds {max} levels")]
    TooDeep {
        /// The maximum supported depth.
        max: u32,
    },
    /// The requested parent container is not in the tree.
    #[error("container {id} not found")]
    ContainerNotFound {
        /// The missing container id.
        id: Id,
    },
    /// The node is not a bent panel.
    #[error("panel {id} has no bend to remove")]
    NoBendOnPanel {
        /// The node that is not bent.
        id: Id,
    },
    /// A bent panel's size follows its bend form.
    #[error("bent panel {id} derives its size from its bend form; edit the bend")]
    BendDefinesSize {
        /// The bent panel that was resized.
        id: Id,
    },
    /// The requested panel is not in the tree.
    #[error("panel {id} not found")]
    PanelNotFound {
        /// The missing panel id.
        id: Id,
    },
    /// A thickness a maker typed is outside the two ends a board can have.
    ///
    /// The sentence names both ends, because a number the person cannot use is a boundary they have
    /// to be told, not a rule they have to guess.
    #[error("panel {panel} thickness {thickness} is outside the board's {min}..={max}")]
    PanelThicknessOutOfRange {
        /// The panel whose thickness was refused.
        panel: Id,
        /// The number the caller asked for.
        thickness: Length,
        /// The smallest thickness a board may have.
        min: Length,
        /// The largest thickness a board may have.
        max: Length,
    },
    /// Detaching was asked of a node that is not an instance of a catalogue item.
    #[error("node {id} is not an instance of a catalogue item, so it has no record to detach")]
    NotAnInstance {
        /// The node that carries no catalogue link.
        id: Id,
    },
    /// An edit was asked of a node that is not a drilling segment.
    #[error("node {id} is not a drilling segment")]
    NotADrilling {
        /// The node that carries no drilling.
        id: Id,
    },
    /// A drilling segment's bores are not usable.
    #[error(transparent)]
    Drilling(#[from] DrillingError),
    /// A fastener joint names surfaces the document cannot hold.
    #[error(transparent)]
    Connection(#[from] ConnectionError),
    /// The requested fastener joint is not in the document.
    #[error("fastener joint {id} not found")]
    ConnectionNotFound {
        /// The missing connection id.
        id: Id,
    },
    /// A row that is not a fastener line was asked to become a joint.
    #[error("machining {machining} of panel {panel} is not a fastener line on an end")]
    NotAFastenerLine {
        /// The panel the row belongs to.
        panel: Id,
        /// The row that is not a fastener line.
        machining: crate::MachiningId,
    },
    /// The board a fastener line would stand against shares no face with the line's end.
    ///
    /// A joint names the surface the second board contributes, and that surface is the face whose
    /// plane the host's end lies in. Two boards that do not meet have no such face, so the row keeps
    /// its line and the person picks the board again rather than the document naming a guess.
    #[error("board {second} meets no face of the end of panel {panel}")]
    JointFaceNotFound {
        /// The board whose end carries the line.
        panel: Id,
        /// The board the line was asked to stand against.
        second: Id,
    },
    /// A drilling's crossing with a panel cannot be derived.
    ///
    /// The reason travels as its sentence: a hole error carries a length rather than an id, and the
    /// project error is comparable, so the value it compares is the document's node and the text.
    #[error("node {node} cannot derive its drilling: {reason}")]
    DrillingDerivation {
        /// The panel or the segment the derivation failed on.
        node: Id,
        /// The reason, as the derivation phrased it.
        reason: String,
    },
    /// The requested node is not in the tree, or it is the root container.
    #[error("node {id} not found below the root")]
    NodeNotFound {
        /// The missing node id.
        id: Id,
    },
    /// The node draws no surface, so it has no material to assign.
    #[error("node {id} draws no surface, so it has no material")]
    NodeHasNoMaterial {
        /// The node that was asked.
        id: Id,
    },
    /// A finish was named without a base, and a coat has nothing to be seen through.
    #[error("node {id} names material {finish} as a finish with no base material")]
    FinishWithoutBase {
        /// The node whose appearance was asked.
        id: Id,
        /// The finish material it named without a base.
        finish: MaterialRef,
    },
    /// The node draws no surface, so it has no picture to place.
    #[error("node {id} draws no surface, so it has no decor to place")]
    NodeHasNoDecor {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a panel, so it has no material texture direction.
    #[error("node {id} is not a panel, so it carries no texture direction")]
    NodeHasNoTextureDirection {
        /// The node that was asked.
        id: Id,
    },
    /// The root container cannot be deleted, moved, grouped, ungrouped or dissolved.
    #[error("root container {id} cannot be changed this way")]
    RootImmutable {
        /// The root container id.
        id: Id,
    },
    /// A container carries a product envelope but its class is not a product.
    #[error("container {node} carries a product envelope but its class is not a product")]
    EnvelopeWithoutProductClass {
        /// The container that carries the box.
        node: Id,
    },
    /// A container has a product class but stores no envelope.
    #[error("container {node} has a product class but no product envelope")]
    ProductClassWithoutEnvelope {
        /// The container that lacks the box.
        node: Id,
    },
    /// The requested node is not a product.
    #[error("node {id} is not a product")]
    NotAProduct {
        /// The node that was asked.
        id: Id,
    },
    /// The requested class does not play the product role.
    #[error("class {class} is not a product class")]
    NotAProductClass {
        /// The rejected class.
        class: ClassCode,
    },
    /// A product would become a descendant of another product.
    #[error("product {product} cannot sit inside another product")]
    ProductInsideProduct {
        /// The product that would be nested.
        product: Id,
    },
    /// The root container cannot be a product.
    #[error("the root container {id} cannot be a product")]
    RootIsAProduct {
        /// The root container id.
        id: Id,
    },
    /// Ungrouping was requested for a node that is not an ordinary container.
    ///
    /// A panel is an atomic leaf; a component has its own identity and is
    /// converted to a group before `node.ungroup` will flatten it.
    #[error("node {id} is not an ordinary container and cannot be ungrouped")]
    NotAnOrdinaryContainer {
        /// The node that is not an ordinary container.
        id: Id,
    },
    /// Ungrouping was requested for a furniture component.
    #[error("node {id} is a furniture component and cannot be ungrouped; convert it to a group first")]
    NotAComponent {
        /// The component that was not flattened.
        id: Id,
    },
    /// A property batch contained no changes.
    #[error("no property changes were given")]
    NoPropertyChanges,
    /// The same node and property are listed twice in one batch.
    #[error("property `{key}` on node {node} is changed more than once")]
    DuplicateProperty {
        /// The node with the repeated change.
        node: Id,
        /// The repeated property key.
        key: String,
    },
    /// The requested property is not stored on the node.
    #[error("node {node} has no property `{key}`")]
    PropertyNotFound {
        /// The node that was asked.
        node: Id,
        /// The missing property key.
        key: String,
    },
    /// A property key or value violates the document property rules.
    #[error(transparent)]
    Property(#[from] PropertyError),
    /// Grouping needs nodes that share one parent container.
    #[error("nodes selected for grouping do not share one parent container")]
    NodesNotSiblings,
    /// The same node was listed more than once.
    #[error("node {id} is selected more than once")]
    DuplicateNode {
        /// The repeated node id.
        id: Id,
    },
    /// A placement batch contained no entries.
    #[error("no node placements were given")]
    NoPlacements,
    /// A removal batch named nothing the tree holds below the root.
    #[error("no nodes were given to remove")]
    NoNodes,
    /// A vertex batch contained no entries.
    #[error("no mesh vertex moves were given")]
    NoVertexMoves,
    /// The same mesh vertex is moved more than once in one batch.
    #[error("vertex {vertex} of object {object} is moved more than once")]
    DuplicateVertex {
        /// The object whose vertex was repeated.
        object: Id,
        /// The repeated vertex index.
        vertex: u32,
    },
    /// The node is not a mesh object, so it has no editable vertices.
    #[error("node {id} is not a mesh object")]
    NotAMeshObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a solid body, so no boolean step can be appended to it.
    #[error("node {id} is not a solid body")]
    NotASolidBody {
        /// The rejected node.
        id: Id,
    },
    /// The node is not a constructive object, so it has no contour or feature history.
    #[error("node {id} is not a constructive object")]
    NotConstructiveObject {
        /// The node that was asked.
        id: Id,
    },
    /// A boolean was asked to consume the very body it was applied to.
    #[error("object {id} cannot be cut with itself")]
    BooleanToolIsTheTarget {
        /// The body that was both target and cutter.
        id: Id,
    },
    /// The cutter a boolean step was built from is not a constructive body.
    #[error("node {id} is not a constructive body, so it cannot cut anything")]
    BooleanToolNotABody {
        /// The node the command was handed as a cutter.
        id: Id,
    },
    /// The feature index is outside the history, or names the extrusion a body cannot lose.
    #[error("object {id} has no boolean step {index}")]
    NoSuchBoolean {
        /// The body whose features were asked for.
        id: Id,
        /// The rejected feature index.
        index: usize,
    },
    /// The node is not a parametric primitive, so it has no primitive parameters.
    #[error("node {id} is not a primitive object")]
    NotAPrimitiveObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a profile linear member, so it has no profile parameters.
    #[error("node {id} is not a profile member")]
    NotAProfileObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a swept body, so it has no sweep parameters.
    #[error("node {id} is not a sweep body")]
    NotASweepObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a lofted body, so it has no loft parameters.
    #[error("node {id} is not a loft body")]
    NotALoftObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node has no derived payload, so there is nothing to collapse to a mesh.
    #[error("node {id} has no derived geometry to collapse")]
    NotDerivedObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a path object, so it has no flat drawing to replace.
    #[error("node {id} is not a path object")]
    NotAPathObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a contour-set object, so it has no set of rings.
    #[error("node {id} is not a contour set")]
    NotAContoursObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a free-form geometry object, so it carries no object attribute.
    #[error("node {id} is not a geometry object")]
    NotAnObject {
        /// The node that was asked.
        id: Id,
    },
    /// The node is not a contour panel, so it has no outline ring to replace.
    #[error("panel {id} is not a contour panel")]
    PanelNotContour {
        /// The panel that was asked.
        id: Id,
    },
    /// The panel stores a ring, which has no four nominal ends to trim.
    #[error("panel {id} is a contour panel, so it has no four ends to trim")]
    PanelTrimNeedsRectangle {
        /// The panel that was asked.
        id: Id,
    },
    /// An end trim is outside the band a panel end may carry.
    #[error("panel {panel} cannot carry that end trim: {source}")]
    TrimRefused {
        /// The panel whose end was asked for.
        panel: Id,
        /// Why the number is not one an end takes.
        #[source]
        source: crate::TrimError,
    },
    /// A contour edit moves the panel frame beyond what the placement can represent.
    #[error("the frame of panel {panel} cannot follow its new outline")]
    PanelOutlineFrame {
        /// The panel whose frame could not move.
        panel: Id,
    },
    /// A panel's pivot is derived from its base corner, so it cannot be authored.
    #[error("panel {panel} is anchored at its base corner, so its pivot is derived and cannot be set")]
    PanelPivotIsDerived {
        /// The panel whose pivot was asked for.
        panel: Id,
    },
    /// A new node's content cannot be anchored at the frame its creation asks for.
    #[error("node {id} cannot be anchored at its creation frame")]
    CreationFrame {
        /// The node whose frame could not be chosen.
        id: Id,
    },
    /// A node cannot re-base its origin with the requested strategy.
    #[error("node {id} cannot re-base its origin with that strategy")]
    OriginRebase {
        /// The node whose origin was asked to move.
        id: Id,
    },
    /// Grouping needs at least two nodes.
    #[error("grouping needs at least {minimum} nodes, got {found}")]
    TooFewNodes {
        /// The smallest accepted selection.
        minimum: u32,
        /// The number of nodes supplied.
        found: usize,
    },
    /// A reparent batch named no node.
    #[error("no nodes were given to move")]
    NoNodesToReparent,
    /// A node cannot be moved into itself or into one of its descendants.
    #[error("node {node} cannot be moved into itself or its descendant {parent}")]
    ReparentIntoDescendant {
        /// The node being moved.
        node: Id,
        /// The target container, which is `node` or hangs below it.
        parent: Id,
    },
    /// A placement could not be composed while a container was ungrouped.
    #[error("container {id} has a placement that cannot be composed with a child")]
    PlacementCompose {
        /// The container whose placement could not be applied.
        id: Id,
    },
    /// A stored panel dimension is not usable.
    #[error(transparent)]
    PanelDimension(#[from] PanelDimensionError),
    /// The panel cannot be resolved into core, overall and thickness.
    #[error(transparent)]
    PanelGeometry(#[from] PanelGeometryError),
    /// The panel's nominal contour cannot be built or grouped.
    #[error(transparent)]
    PanelContour(#[from] PanelContourError),
    /// A panel's stored fields or outline cannot be read as a panel.
    #[error(transparent)]
    Panel(#[from] PanelError),
    /// A document contour is not valid.
    #[error(transparent)]
    Contour(#[from] ContourError),
    /// A planar region cannot be built or combined.
    #[error(transparent)]
    Region(#[from] geom::RegionError),
    /// Edge banding refers to an edge outside the rectangular v1 outline.
    #[error("edge banding on panel {panel} uses unsupported edge {edge}")]
    UnsupportedEdgeBanding {
        /// The panel that owns the banding.
        panel: Id,
        /// The rejected edge.
        edge: EdgeId,
    },
    /// A tangent path ended up partially banded or with differing specs.
    #[error("panel {panel} has incompatible banding along one tangent path")]
    IncompatiblePathBanding {
        /// The panel whose path is inconsistent.
        panel: Id,
    },
    /// Two banding records cover the same edge.
    #[error("panel {panel} has duplicate edge banding on edge {edge}")]
    DuplicateEdgeBanding {
        /// The panel that owns the banding.
        panel: Id,
        /// The duplicated edge.
        edge: EdgeId,
    },
    /// The requested edge has no banding to clear.
    #[error("panel {panel} has no edge banding on edge {edge}")]
    EdgeBandingNotFound {
        /// The panel that owns the banding.
        panel: Id,
        /// The edge that was requested.
        edge: EdgeId,
    },
    /// The requested ring segment has no banding to clear.
    #[error("panel {panel} has no ring banding on segment {segment}")]
    RingBandingNotFound {
        /// The panel that owns the banding.
        panel: Id,
        /// The ring segment that was requested.
        segment: ContourSegmentId,
    },
    /// The requested corner has no treatment to clear.
    #[error("panel {panel} has no corner feature on corner {corner}")]
    CornerFeatureNotFound {
        /// The panel that owns the feature.
        panel: Id,
        /// The corner that was requested.
        corner: VertexId,
    },
    /// The requested corner has no banding to clear.
    #[error("panel {panel} has no corner banding on corner {corner}")]
    CornerBandingNotFound {
        /// The panel that owns the banding.
        panel: Id,
        /// The corner that was requested.
        corner: VertexId,
    },
    /// Corner banding uses a corner outside the rectangular outline.
    #[error("panel {panel} uses unsupported corner {corner}")]
    UnsupportedCornerBanding {
        /// The panel that owns the banding.
        panel: Id,
        /// The rejected corner.
        corner: VertexId,
    },
    /// The requested edge has no bow to clear.
    #[error("panel {panel} has no bow on edge {edge}")]
    EdgeBowNotFound {
        /// The panel that owns the bow.
        panel: Id,
        /// The edge that was requested.
        edge: EdgeId,
    },
    /// The requested outline edge has no bevel to clear.
    #[error("panel {panel} has no bevel on {on}")]
    BevelNotFound {
        /// The panel that owns the bevel.
        panel: Id,
        /// The outline edge that was requested.
        on: EdgeRef,
    },
    /// A bevel on an edge that already carries a band.
    #[error("panel {panel} cannot bevel {on}: the edge is banded and the band would follow the nominal edge")]
    BevelOnBandedEdge {
        /// The panel that owns both records.
        panel: Id,
        /// The outline edge that is banded.
        on: EdgeRef,
    },
    /// A band on an edge that is already beveled.
    #[error("panel {panel} cannot band {on}: the edge is beveled, so the band has no square face to cover")]
    BandOnBeveledEdge {
        /// The panel that owns both records.
        panel: Id,
        /// The outline edge that is beveled.
        on: EdgeRef,
    },
    /// The bevels leave no material at the far face of the panel.
    #[error("bevels on panel {panel} would remove the far face; reduce the angle")]
    BevelRemovesBody {
        /// The panel whose body the bevels would consume.
        panel: Id,
    },
    /// The requested target has no end profile to clear.
    #[error("panel {panel} has no end profile on {on}")]
    ProfileNotFound {
        /// The panel that owns the profile.
        panel: Id,
        /// The target that was requested.
        on: ProfileTarget,
    },
    /// An end profile on an edge that already carries a bevel.
    #[error("panel {panel} cannot profile {on}: the edge is beveled")]
    ProfileOnBeveledEdge {
        /// The panel that owns both records.
        panel: Id,
        /// The outline edge that is beveled.
        on: EdgeRef,
    },
    /// An end profile's radii together are larger than the panel thickness.
    #[error("panel {panel} end profile on {on} has radii totalling {radius} over the panel thickness {thickness}")]
    ProfileRadiusTooLarge {
        /// The panel that owns the profile.
        panel: Id,
        /// The target that was profiled.
        on: ProfileTarget,
        /// The radii together, or the offending radius.
        radius: Length,
        /// The panel thickness the limit is derived from.
        thickness: Length,
    },
    /// An end profile targets a cutout contour, which this build records but cannot cut yet.
    #[error("panel {panel} cannot profile {on}: end profiles on cutout contours are not supported yet")]
    ProfileCutoutUnsupported {
        /// The panel that owns the profile.
        panel: Id,
        /// The cutout target that was refused.
        on: ProfileTarget,
    },
    /// A bevel on an edge that already carries an end profile.
    #[error("panel {panel} cannot bevel {on}: the edge carries an end profile")]
    BevelOnProfiledEdge {
        /// The panel that owns both records.
        panel: Id,
        /// The outline edge that is profiled.
        on: EdgeRef,
    },
    /// A band on an edge that already carries an end profile.
    #[error("panel {panel} cannot band {on}: the edge carries an end profile")]
    BandOnProfiledEdge {
        /// The panel that owns both records.
        panel: Id,
        /// The outline edge that is profiled.
        on: EdgeRef,
    },
    /// The panel's bend record does not describe an arc of its developed length.
    #[error("panel {panel}: {error}")]
    Bend {
        /// The panel that owns the bend.
        panel: Id,
        /// Why the bend is impossible.
        error: BendError,
    },
    /// A banding batch would leave a panel's core non-positive.
    #[error("panel {panel} would lose its core with banding on {segment}")]
    BandingEmptiesCore {
        /// The panel whose core the banding would consume.
        panel: Id,
        /// The edge, corner or ring segment whose band empties the core.
        segment: SegmentSource,
    },
    /// A through cutout does not reach the core, or a blind cutout is not fully inside it.
    #[error("cutout on panel {panel} lies outside the core")]
    CutoutOutsidePanel {
        /// The panel that owns the cutout.
        panel: Id,
    },
    /// A blind cutout depth is zero, negative or not shallower than the panel.
    #[error("blind cutout depth {depth} on panel {panel} must be positive and less than thickness {thickness}")]
    CutoutDepthInvalid {
        /// The panel that owns the cutout.
        panel: Id,
        /// The rejected depth.
        depth: Length,
        /// The current panel thickness.
        thickness: Length,
    },
    /// A blind cutout overlaps another cutout on the same panel.
    #[error("cutout on panel {panel} overlaps cutout {other}")]
    CutoutOverlap {
        /// The panel that owns the cutouts.
        panel: Id,
        /// The other machining record in the conflicting pair.
        other: MachiningId,
    },
    /// The through cutouts would remove the whole core.
    #[error("cutouts on panel {panel} would remove the whole core")]
    CutoutRemovesCore {
        /// The panel that owns the cutouts.
        panel: Id,
    },
    /// The through cutouts would split the remaining core into disconnected pieces.
    #[error("cutout on panel {panel} would split the core into disconnected pieces")]
    CutoutSplitsCore {
        /// The panel that owns the cutouts.
        panel: Id,
    },
    /// A cut-by-contour request carries a chain that is not a closed valid contour.
    #[error("the cutout contour is not a closed valid contour: {0}")]
    CutoutPath(#[from] crate::PathError),
    /// A panel has no machining record with this id.
    #[error("panel {panel} has no machining {machining}")]
    MachiningNotFound {
        /// The panel that was requested.
        panel: Id,
        /// The missing machining id.
        machining: MachiningId,
    },
    /// A groove is cut into a ring segment, which needs a cutter following an arc.
    #[error("groove on panel {panel} cannot follow {edge}")]
    GrooveEdgeUnsupported {
        /// The panel that owns the groove.
        panel: Id,
        /// The end the record names.
        edge: EdgeRef,
    },
    /// A groove's width, depth or offset is not a usable number.
    #[error("groove on panel {panel} needs a positive width and depth and a non-negative offset ({field})")]
    GrooveInvalid {
        /// The panel that owns the groove.
        panel: Id,
        /// The number that is not usable.
        field: &'static str,
    },
    /// A groove is wider than the material it is cut into, or starts past face A.
    #[error(
        "groove on panel {panel} is {width} wide at {offset} from face B, which does not fit thickness {thickness}"
    )]
    GrooveTooWide {
        /// The panel that owns the groove.
        panel: Id,
        /// The rejected width.
        width: Length,
        /// Where the slot's near side sits from face B.
        offset: Length,
        /// The current panel thickness.
        thickness: Length,
    },
    /// A groove reaches past the opposite side of the panel.
    #[error("groove on panel {panel} is {depth} deep and the panel is {available} across")]
    GrooveTooDeep {
        /// The panel that owns the groove.
        panel: Id,
        /// The rejected depth.
        depth: Length,
        /// The distance from the end to the opposite side.
        available: Length,
    },
    /// A bounded groove does not end inside its edge.
    #[error("groove on panel {panel} runs {length} along an edge that is {available} long")]
    GrooveSpanInvalid {
        /// The panel that owns the groove.
        panel: Id,
        /// The rejected run length.
        length: Length,
        /// The length of the edge the slot follows.
        available: Length,
    },
    /// A milling offset is negative, so the cutter's axis would run outside the outline.
    #[error("milling on panel {panel} runs at offset {offset}, which is outside the outline")]
    MillingOffsetInvalid {
        /// The panel that owns the milling.
        panel: Id,
        /// The rejected offset.
        offset: Length,
    },
    /// A fastener row runs along a ring segment, which has no straight length to measure.
    #[error("fastener row on panel {panel} cannot follow {edge}")]
    FastenEdgeUnsupported {
        /// The panel that owns the row.
        panel: Id,
        /// The end the record names.
        edge: EdgeRef,
    },
    /// A fastener row's span does not fit the end it names.
    #[error("fastener row on panel {panel} does not fit its end, which is {available} long")]
    FastenSpanInvalid {
        /// The panel that owns the row.
        panel: Id,
        /// The length of the end the row runs along.
        available: Length,
    },
    /// The operation the record describes cannot act from this anchor.
    #[error("machining on panel {panel} cannot be anchored to {anchor:?}")]
    MachiningAnchorUnsupported {
        /// The panel that owns the record.
        panel: Id,
        /// The rejected anchor.
        anchor: MachiningAnchor,
    },
    /// A machining record cannot move to that position in the list.
    #[error("machining {machining} on panel {panel} cannot move to index {index}; the list holds {len}")]
    MachiningIndexOutOfRange {
        /// The panel that owns the record.
        panel: Id,
        /// The record that was requested.
        machining: MachiningId,
        /// The requested final index.
        index: usize,
        /// The current number of records.
        len: usize,
    },
    /// The next id would collide with an id already used by the tree.
    #[error("next document id {next} must be greater than the largest used id {max}")]
    NextIdNotAfterMax {
        /// The allocator position from the document.
        next: Id,
        /// The largest id found in the tree.
        max: u64,
    },
    /// Every document id has been used.
    #[error("document id space exhausted")]
    IdSpaceExhausted,
    /// Every document revision has been used.
    #[error("document revision space exhausted")]
    RevisionExhausted,
}
