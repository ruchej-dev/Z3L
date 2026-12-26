//! Drafting annotations: dimension and text entities that present the model without changing it.
//!
//! A dimension is a document record with stable id, one of the CAD dimension kinds and a list of
//! geometry anchors. An annotation is a text note or a leader note. Both share the document's id
//! space with nodes, connections and machining records, are serialized in the scene file, and are
//! edited only through commands (ADR 0427). Measuring and drawing an annotation never mutates the
//! geometry it names: the anchors are read through the node placements, so a moved or edited part
//! updates its associative dimensions by itself.
//!
//! The presentation derivation at the end of this module is the shared groundwork for a drawing
//! surface: it turns one dimension or annotation into thin drafting lines and a text label following
//! the GOST/ISO grammar (extension gap and overshoot, arrow or tick terminators, text above the
//! line, radius leader angled, diameter through the centre). The viewport bridge converts those
//! marks into its own scene primitives; no GPU type enters the document.

use geom::DVec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::contour::MAX_CONTOUR_COORDINATE;
use crate::panel::{Panel, PanelOutline};
use crate::{ContourSegment, EdgeRef, Geometry, Id, Node, Placement, Project};

/// Largest number of anchors one dimension record may carry.
pub const MAX_DIMENSION_ANCHORS: usize = 64;
/// Largest number of characters a single annotation text may hold.
pub const MAX_ANNOTATION_TEXT_CHARS: usize = 4_096;
/// Largest accepted text height of a drafting label: one metre.
pub const MAX_TEXT_HEIGHT: Length = Length::from_micrometres(1_000_000);
/// Largest accepted decimal precision of a dimension value.
pub const MAX_DIMENSION_PRECISION: u8 = 6;
/// Default dimension line offset from the measured edge: ten millimetres.
pub const DEFAULT_DIMENSION_OFFSET: Length = Length::from_micrometres(10_000);
/// Default radius/diameter leader or angular start angle: 45 degrees.
pub const DEFAULT_LEADER_ANGLE: Degrees = Degrees::from_millidegrees(45_000);
/// Default drafting text height: 2.5 millimetres.
pub const DEFAULT_TEXT_HEIGHT: Length = Length::from_micrometres(2_500);
/// Extension line gap at the measured contour, in millimetres.
pub const EXTENSION_GAP_MM: f64 = 1.5;
/// Extension line overshoot past the dimension line, in millimetres.
pub const EXTENSION_OVERSHOOT_MM: f64 = 3.0;

/// Which world direction a linear dimension measures along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinearOrientation {
    /// The horizontal world X extent.
    Horizontal,
    /// The vertical world Y extent.
    Vertical,
    /// The straight distance between the two anchors.
    Aligned,
}

/// How a linear dimension arranges several measured anchors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LinearArrangement {
    /// One size between two anchors.
    Single,
    /// Several sizes stacked from one shared base anchor, largest outermost.
    Baseline,
    /// Consecutive sizes sharing extension lines, end to end.
    Chain,
}

/// The CAD dimension kind of a dimension record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DimensionKind {
    /// A linear size: horizontal, vertical or aligned, single, from base or chained.
    Linear {
        /// Which direction the size measures along.
        orientation: LinearOrientation,
        /// How the anchors are arranged.
        arrangement: LinearArrangement,
    },
    /// The angle between two rays meeting at a vertex, in degrees.
    Angular,
    /// The radius of one circular arc or circle.
    Radius,
    /// The diameter of one circle or circular arc.
    Diameter,
    /// The arc length of one circular arc or circle.
    ArcLength,
    /// An ordinate size from a datum to one point along a world axis.
    Ordinate {
        /// Which direction the ordinate measures along.
        orientation: LinearOrientation,
    },
}

impl DimensionKind {
    /// The stable word a report prints.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Linear { .. } => "linear",
            Self::Angular => "angular",
            Self::Radius => "radius",
            Self::Diameter => "diameter",
            Self::ArcLength => "arc_length",
            Self::Ordinate { .. } => "ordinate",
        }
    }
}

/// A geometry anchor a dimension or leader note measures.
///
/// An anchor that names a node is associative: its world position is resolved through the node's
/// current world placement on every read. When the node or the named vertex, edge or curve vanishes
/// the anchor reports a readable stale reason in the query instead of failing the document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Anchor {
    /// A fixed point in the document frame, in micrometres.
    Free {
        /// Document-space point in micrometres.
        point: [Length; 3],
    },
    /// A point in one node's local frame.
    NodePoint {
        /// The node the point belongs to.
        node: Id,
        /// The point in the node's local frame, in micrometres.
        local: [Length; 3],
    },
    /// A vertex of one node's own geometry, by zero-based index.
    NodeVertex {
        /// The node the vertex belongs to.
        node: Id,
        /// Zero-based vertex index.
        vertex: u32,
    },
    /// One straight or contour edge of a panel outline.
    NodeEdge {
        /// The panel node the edge belongs to.
        node: Id,
        /// The outline edge or ring segment.
        edge: EdgeRef,
    },
    /// One circular arc or full circle of a node's outline or path geometry.
    NodeCurve {
        /// The node the curve belongs to.
        node: Id,
        /// Zero-based index among the node's derived analytic curves.
        curve: u32,
    },
}

impl Anchor {
    /// The node this anchor reads, when it is associative.
    pub const fn node(&self) -> Option<Id> {
        match self {
            Self::Free { .. } => None,
            Self::NodePoint { node, .. }
            | Self::NodeVertex { node, .. }
            | Self::NodeEdge { node, .. }
            | Self::NodeCurve { node, .. } => Some(*node),
        }
    }
}

/// A unit a dimension value is formatted in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DimensionUnit {
    /// Millimetres, the document's unit.
    Millimetres,
    /// Centimetres, one hundredth of a metre.
    Centimetres,
}

/// The terminator grammar of a dimension line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DimensionTerminators {
    /// Filled arrowheads at the ends of the dimension line.
    Arrows,
    /// Forty-five-degree architectural ticks.
    Ticks,
}

/// How a dimension value and its line are presented.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionStyle {
    /// Height of the value text.
    pub text_height: Length,
    /// Decimal places of the formatted value, 0 to 6.
    pub precision: u8,
    /// Unit of the formatted value.
    pub unit: DimensionUnit,
    /// Whether the value is a reference size written in parentheses.
    #[serde(default)]
    pub reference: bool,
    /// Arrowhead or tick terminators.
    pub terminators: DimensionTerminators,
}

impl Default for DimensionStyle {
    fn default() -> Self {
        Self {
            text_height: DEFAULT_TEXT_HEIGHT,
            precision: 0,
            unit: DimensionUnit::Millimetres,
            reference: false,
            terminators: DimensionTerminators::Arrows,
        }
    }
}

/// Where a dimension line and its value sit relative to the measured geometry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionPlacement {
    /// Distance of the dimension line from the measured edge, signed.
    #[serde(default = "default_dimension_offset")]
    pub offset: Length,
    /// Slide of the value text along the dimension line from its midpoint.
    #[serde(default)]
    pub text_offset: Length,
    /// Angle of a radius/diameter leader from the world X axis.
    #[serde(default = "default_leader_angle")]
    pub leader_angle: Degrees,
}

fn default_dimension_offset() -> Length {
    DEFAULT_DIMENSION_OFFSET
}

fn default_leader_angle() -> Degrees {
    DEFAULT_LEADER_ANGLE
}

impl Default for DimensionPlacement {
    fn default() -> Self {
        Self { offset: DEFAULT_DIMENSION_OFFSET, text_offset: Length::ZERO, leader_angle: DEFAULT_LEADER_ANGLE }
    }
}

/// A measured value derived from anchors, or the overridden value a person typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "unit", rename_all = "snake_case")]
pub enum DimensionMeasurement {
    /// One or more linear sizes: one per measured segment, in micrometres.
    Length {
        /// The sizes in micrometres.
        values: Vec<Length>,
    },
    /// One angular size in millidegrees.
    Degrees {
        /// The angle in millidegrees.
        value: Degrees,
    },
}

impl DimensionMeasurement {
    /// The linear sizes, when this is a length measurement.
    pub fn lengths(&self) -> Option<&[Length]> {
        match self {
            Self::Length { values } => Some(values),
            Self::Degrees { .. } => None,
        }
    }

    /// The angle, when this is an angular measurement.
    pub const fn degrees(&self) -> Option<Degrees> {
        match self {
            Self::Length { .. } => None,
            Self::Degrees { value } => Some(*value),
        }
    }
}

/// A dimension record anchored to document or node geometry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Dimension {
    id: Id,
    kind: DimensionKind,
    anchors: Vec<Anchor>,
    #[serde(default)]
    style: DimensionStyle,
    #[serde(default)]
    placement: DimensionPlacement,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value_override: Option<DimensionMeasurement>,
}

impl Dimension {
    /// Builds a dimension from already validated parts.
    pub fn new(
        id: Id,
        kind: DimensionKind,
        anchors: Vec<Anchor>,
        style: DimensionStyle,
        placement: DimensionPlacement,
        value_override: Option<DimensionMeasurement>,
    ) -> Self {
        Self { id, kind, anchors, style, placement, value_override }
    }

    /// The stable dimension id.
    pub const fn id(&self) -> Id {
        self.id
    }

    /// The dimension kind.
    pub const fn kind(&self) -> DimensionKind {
        self.kind
    }

    /// The geometry anchors, in order.
    pub fn anchors(&self) -> &[Anchor] {
        &self.anchors
    }

    /// The value and line style.
    pub const fn style(&self) -> &DimensionStyle {
        &self.style
    }

    /// The line placement.
    pub const fn placement(&self) -> &DimensionPlacement {
        &self.placement
    }

    /// The value a person overrode, if any.
    pub const fn value_override(&self) -> Option<&DimensionMeasurement> {
        self.value_override.as_ref()
    }

    /// Validates the structural contract that does not need the document: anchor count and kinds,
    /// style bounds and the override shape. Resolution of node anchors happens on the document.
    pub fn validate(&self) -> Result<(), DraftingError> {
        validate_id(self.id)?;
        if self.anchors.len() > MAX_DIMENSION_ANCHORS {
            return Err(DraftingError::TooManyAnchors { count: self.anchors.len(), max: MAX_DIMENSION_ANCHORS });
        }
        validate_style(&self.style)?;
        validate_placement(&self.placement)?;
        for anchor in &self.anchors {
            validate_anchor_shape(anchor)?;
        }
        let expected = expected_shape(self.kind, &self.anchors)?;
        if let Some(value) = &self.value_override {
            validate_override(&expected, value)?;
        }
        Ok(())
    }
}

/// The text alignment of an annotation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    /// The text starts at its position.
    #[default]
    Left,
    /// The text centres on its position.
    Center,
    /// The text ends at its position.
    Right,
}

/// How an annotation is presented.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationStyle {
    /// Height of one text line.
    pub text_height: Length,
    /// Text rotation in millidegrees.
    #[serde(default)]
    pub rotation: Degrees,
    /// Horizontal alignment around the anchor position.
    pub align: TextAlign,
    /// Optional wrap width of a multiline paragraph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap_width: Option<Length>,
}

impl Default for AnnotationStyle {
    fn default() -> Self {
        Self { text_height: DEFAULT_TEXT_HEIGHT, rotation: Degrees::ZERO, align: TextAlign::Left, wrap_width: None }
    }
}

/// The body of a drafting annotation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationKind {
    /// A single-line or multiline text note.
    Text {
        /// The note's text.
        text: String,
        /// Whether newlines and wrapping make it a paragraph.
        #[serde(default)]
        multiline: bool,
    },
    /// A text note with a leader arrow anchored to geometry or a point.
    LeaderNote {
        /// The note's text.
        text: String,
        /// The geometry or point the leader arrow touches.
        anchor: Anchor,
    },
}

impl AnnotationKind {
    /// The stable word a report prints.
    pub const fn word(&self) -> &'static str {
        match self {
            Self::Text { .. } => "text",
            Self::LeaderNote { .. } => "leader_note",
        }
    }

    /// The note text in both variants.
    pub fn text(&self) -> &str {
        match self {
            Self::Text { text, .. } | Self::LeaderNote { text, .. } => text,
        }
    }
}

/// A drafting text or leader note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    id: Id,
    kind: AnnotationKind,
    #[serde(default)]
    style: AnnotationStyle,
    position: [Length; 3],
}

impl Annotation {
    /// Builds an annotation from already validated parts.
    pub fn new(id: Id, kind: AnnotationKind, style: AnnotationStyle, position: [Length; 3]) -> Self {
        Self { id, kind, style, position }
    }

    /// The stable annotation id.
    pub const fn id(&self) -> Id {
        self.id
    }

    /// The annotation kind and text.
    pub const fn kind(&self) -> &AnnotationKind {
        &self.kind
    }

    /// The presentation style.
    pub const fn style(&self) -> &AnnotationStyle {
        &self.style
    }

    /// The text anchor position in the document frame, in micrometres.
    pub const fn position(&self) -> [Length; 3] {
        self.position
    }

    /// Validates the annotation's own shape, bounds and text.
    pub fn validate(&self) -> Result<(), DraftingError> {
        validate_id(self.id)?;
        validate_annotation_style(&self.style)?;
        validate_coordinate(self.position, "annotation position")?;
        match &self.kind {
            AnnotationKind::Text { text, .. } => validate_text(text, "annotation text"),
            AnnotationKind::LeaderNote { text, anchor } => {
                validate_text(text, "leader note text")?;
                validate_anchor_shape(anchor)
            }
        }
    }
}

/// The parts of a new or replacement dimension.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DimensionDraft {
    /// The dimension kind.
    pub kind: DimensionKind,
    /// The geometry anchors, in order.
    pub anchors: Vec<Anchor>,
    /// The value and line style.
    #[serde(default)]
    pub style: DimensionStyle,
    /// The line placement.
    #[serde(default)]
    pub placement: DimensionPlacement,
    /// Optional typed value override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_override: Option<DimensionMeasurement>,
}

/// The parts of a new or replacement annotation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationDraft {
    /// The annotation kind and text.
    pub kind: AnnotationKind,
    /// The presentation style.
    #[serde(default)]
    pub style: AnnotationStyle,
    /// The text anchor position in the document frame, in micrometres.
    pub position: [Length; 3],
}

/// Why a dimension or annotation cannot be created, edited, loaded or measured.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DraftingError {
    /// An entity id was zero.
    #[error("drafting entity id must be non-zero")]
    ZeroId,
    /// A dimension or annotation names a node that does not exist.
    #[error("anchor names node {node}, which is not in the document")]
    NodeNotFound {
        /// The missing node id.
        node: Id,
    },
    /// A node has no such vertex.
    #[error("node {node} has no vertex {vertex}; it has {count} vertices")]
    VertexOutOfRange {
        /// The node the anchor names.
        node: Id,
        /// The requested zero-based vertex index.
        vertex: u32,
        /// How many vertices the node has.
        count: u32,
    },
    /// A node has no such edge.
    #[error("node {node} has no edge {edge}")]
    EdgeNotFound {
        /// The node the anchor names.
        node: Id,
        /// The edge description written by the anchor.
        edge: String,
    },
    /// A node has no such analytic curve.
    #[error("node {node} has no curve {curve}; it has {count} curves")]
    CurveOutOfRange {
        /// The node the anchor names.
        node: Id,
        /// The requested zero-based curve index.
        curve: u32,
        /// How many curves the node has.
        count: u32,
    },
    /// An anchor kind does not fit the dimension kind it is used by.
    #[error("anchor {index} is of kind {anchor} and cannot be used for {dimension}")]
    AnchorKindMismatch {
        /// Position of the bad anchor.
        index: usize,
        /// The anchor kind's word.
        anchor: &'static str,
        /// The dimension kind's word.
        dimension: &'static str,
    },
    /// The dimension kind expects another number of anchors.
    #[error("{dimension} needs {expected}; got {found}")]
    AnchorCount {
        /// The dimension kind's word.
        dimension: &'static str,
        /// The accepted count rule.
        expected: &'static str,
        /// The anchors supplied.
        found: usize,
    },
    /// Too many anchors on one dimension.
    #[error("a dimension carries at most {max} anchors, got {count}")]
    TooManyAnchors {
        /// The count supplied.
        count: usize,
        /// The accepted maximum.
        max: usize,
    },
    /// A text height is not positive or exceeds the accepted maximum.
    #[error("{field} must be between 1 micrometre and {max} micrometres, got {found} micrometres")]
    TextHeight {
        /// The field name.
        field: &'static str,
        /// The invalid height in micrometres.
        found: i64,
        /// The accepted maximum in micrometres.
        max: i64,
    },
    /// A coordinate is outside the document range.
    #[error("{field} is outside the accepted ±{max} micrometre coordinate range")]
    CoordinateOutOfRange {
        /// The field name.
        field: &'static str,
        /// The accepted absolute maximum in micrometres.
        max: i64,
    },
    /// The decimal precision is above the accepted maximum.
    #[error("dimension precision must be 0 to {max} decimals, got {found}")]
    Precision {
        /// The requested precision.
        found: u8,
        /// The accepted maximum.
        max: u8,
    },
    /// An annotation text is blank or too long.
    #[error("{field} must be 1 to {max} characters, got {found}")]
    TextLength {
        /// The field name.
        field: &'static str,
        /// The supplied character count.
        found: usize,
        /// The accepted maximum.
        max: usize,
    },
    /// An override value does not match the dimension kind or segment count.
    #[error("value override does not fit {dimension}: {reason}")]
    Override {
        /// The dimension kind's word.
        dimension: &'static str,
        /// The readable reason.
        reason: String,
    },
    /// Two anchors coincide where a direction or angle is required.
    #[error("{what} is degenerate: the anchors coincide so no direction can be measured")]
    Degenerate {
        /// Which measurement was degenerate.
        what: &'static str,
    },
    /// A measured value cannot be represented in document units.
    #[error("the measured value is outside the document range")]
    MeasuredOutOfRange,
    /// The requested id is not a dimension.
    #[error("dimension {0} not found")]
    DimensionNotFound(Id),
    /// The requested id is not an annotation.
    #[error("annotation {0} not found")]
    AnnotationNotFound(Id),
}

fn validate_id(id: Id) -> Result<(), DraftingError> {
    if id.get() == 0 { Err(DraftingError::ZeroId) } else { Ok(()) }
}

fn validate_coordinate(point: [Length; 3], field: &'static str) -> Result<(), DraftingError> {
    let max = MAX_CONTOUR_COORDINATE.micrometres();
    if point.iter().any(|value| value.micrometres().abs() > max) {
        Err(DraftingError::CoordinateOutOfRange { field, max })
    } else {
        Ok(())
    }
}

fn validate_anchor_shape(anchor: &Anchor) -> Result<(), DraftingError> {
    match anchor {
        Anchor::Free { point } => validate_coordinate(*point, "anchor point"),
        Anchor::NodePoint { node, local } => {
            validate_id(*node)?;
            validate_coordinate(*local, "anchor local point")
        }
        Anchor::NodeVertex { node, .. } | Anchor::NodeEdge { node, .. } | Anchor::NodeCurve { node, .. } => {
            validate_id(*node)
        }
    }
}

fn validate_style(style: &DimensionStyle) -> Result<(), DraftingError> {
    validate_text_height(style.text_height, "dimension text height")?;
    if style.precision > MAX_DIMENSION_PRECISION {
        return Err(DraftingError::Precision { found: style.precision, max: MAX_DIMENSION_PRECISION });
    }
    Ok(())
}

fn validate_annotation_style(style: &AnnotationStyle) -> Result<(), DraftingError> {
    validate_text_height(style.text_height, "annotation text height")?;
    if let Some(width) = style.wrap_width
        && (!width.is_positive() || width > MAX_TEXT_HEIGHT)
    {
        return Err(DraftingError::TextHeight {
            field: "annotation wrap width",
            found: width.micrometres(),
            max: MAX_TEXT_HEIGHT.micrometres(),
        });
    }
    Ok(())
}

fn validate_text_height(height: Length, field: &'static str) -> Result<(), DraftingError> {
    if !height.is_positive() || height > MAX_TEXT_HEIGHT {
        return Err(DraftingError::TextHeight {
            field,
            found: height.micrometres(),
            max: MAX_TEXT_HEIGHT.micrometres(),
        });
    }
    Ok(())
}

fn validate_placement(placement: &DimensionPlacement) -> Result<(), DraftingError> {
    validate_coordinate([placement.offset, placement.text_offset, Length::ZERO], "dimension placement")
}

fn validate_text(text: &str, field: &'static str) -> Result<(), DraftingError> {
    let chars = text.chars().count();
    if chars == 0 || chars > MAX_ANNOTATION_TEXT_CHARS || text.trim().is_empty() {
        return Err(DraftingError::TextLength { field, found: chars, max: MAX_ANNOTATION_TEXT_CHARS });
    }
    Ok(())
}

/// The expected measurement shape of a dimension kind and anchor list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Lengths(usize),
    Degrees,
}

fn expected_shape(kind: DimensionKind, anchors: &[Anchor]) -> Result<Shape, DraftingError> {
    let dimension = kind.word();
    match kind {
        DimensionKind::Linear { arrangement, .. } => {
            let count = anchors.len();
            if count == 0 {
                return Err(DraftingError::AnchorCount { dimension, expected: "two point anchors", found: count });
            }
            match arrangement {
                LinearArrangement::Single => {
                    if count == 2 {
                        for (index, anchor) in anchors.iter().enumerate() {
                            require_point(anchor, index, dimension)?;
                        }
                        Ok(Shape::Lengths(1))
                    } else if count == 1 && matches!(anchors.first(), Some(Anchor::NodeEdge { .. })) {
                        Ok(Shape::Lengths(1))
                    } else {
                        Err(DraftingError::AnchorCount {
                            dimension,
                            expected: "two point anchors, or one edge anchor",
                            found: count,
                        })
                    }
                }
                LinearArrangement::Baseline | LinearArrangement::Chain => {
                    if count < 2 {
                        return Err(DraftingError::AnchorCount {
                            dimension,
                            expected: "at least two point anchors",
                            found: count,
                        });
                    }
                    for (index, anchor) in anchors.iter().enumerate() {
                        require_point(anchor, index, dimension)?;
                    }
                    Ok(Shape::Lengths(count - 1))
                }
            }
        }
        DimensionKind::Angular => {
            if anchors.len() != 3 {
                return Err(DraftingError::AnchorCount {
                    dimension,
                    expected: "three point anchors",
                    found: anchors.len(),
                });
            }
            for (index, anchor) in anchors.iter().enumerate() {
                require_point(anchor, index, dimension)?;
            }
            Ok(Shape::Degrees)
        }
        DimensionKind::Ordinate { .. } => {
            if anchors.len() != 2 {
                return Err(DraftingError::AnchorCount {
                    dimension,
                    expected: "two point anchors",
                    found: anchors.len(),
                });
            }
            for (index, anchor) in anchors.iter().enumerate() {
                require_point(anchor, index, dimension)?;
            }
            Ok(Shape::Lengths(1))
        }
        DimensionKind::Radius | DimensionKind::Diameter | DimensionKind::ArcLength => {
            if anchors.len() != 1 {
                return Err(DraftingError::AnchorCount {
                    dimension,
                    expected: "one curve anchor",
                    found: anchors.len(),
                });
            }
            match anchors.first() {
                Some(Anchor::NodeCurve { .. }) => Ok(Shape::Lengths(1)),
                Some(anchor) => {
                    Err(DraftingError::AnchorKindMismatch { index: 0, anchor: anchor_kind(anchor), dimension })
                }
                None => Err(DraftingError::AnchorCount { dimension, expected: "one curve anchor", found: 0 }),
            }
        }
    }
}

fn require_point(anchor: &Anchor, index: usize, dimension: &'static str) -> Result<(), DraftingError> {
    match anchor {
        Anchor::Free { .. } | Anchor::NodePoint { .. } | Anchor::NodeVertex { .. } => Ok(()),
        Anchor::NodeEdge { .. } | Anchor::NodeCurve { .. } => {
            Err(DraftingError::AnchorKindMismatch { index, anchor: anchor_kind(anchor), dimension })
        }
    }
}

fn validate_override(shape: &Shape, value: &DimensionMeasurement) -> Result<(), DraftingError> {
    match (shape, value) {
        (Shape::Degrees, DimensionMeasurement::Degrees { .. }) => Ok(()),
        (Shape::Degrees, DimensionMeasurement::Length { .. }) => {
            Err(DraftingError::Override { dimension: "angular", reason: "expected degrees".to_owned() })
        }
        (Shape::Lengths(expected), DimensionMeasurement::Length { values }) => {
            if values.len() == *expected {
                Ok(())
            } else {
                Err(DraftingError::Override {
                    dimension: "dimension",
                    reason: format!("expected {expected} values, got {}", values.len()),
                })
            }
        }
        (Shape::Lengths(_), DimensionMeasurement::Degrees { .. }) => {
            Err(DraftingError::Override { dimension: "dimension", reason: "expected lengths".to_owned() })
        }
    }
}

const fn anchor_kind(anchor: &Anchor) -> &'static str {
    match anchor {
        Anchor::Free { .. } => "free",
        Anchor::NodePoint { .. } => "node_point",
        Anchor::NodeVertex { .. } => "node_vertex",
        Anchor::NodeEdge { .. } => "node_edge",
        Anchor::NodeCurve { .. } => "node_curve",
    }
}

/// A resolved point anchor in the document frame, in millimetres at the geometry boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedPoint {
    /// World position in millimetres.
    pub world_mm: [f64; 3],
}

/// A resolved linear anchor's two endpoints in world millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedEdge {
    /// Start point in world millimetres.
    pub start_mm: [f64; 3],
    /// End point in world millimetres.
    pub end_mm: [f64; 3],
}

/// One analytic circle or arc of a node, in its local XY plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalCurve {
    /// Centre in node-local micrometres, on the local XY plane.
    pub center: [Length; 2],
    /// Radius in micrometres.
    pub radius: Length,
    /// Start angle in millidegrees.
    pub start_angle: Degrees,
    /// Signed sweep in millidegrees; a full circle is ±360°.
    pub sweep: Degrees,
}

/// A resolved curve anchor: the local curve and the node's world placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResolvedCurve {
    /// The curve in the node's local XY plane.
    pub curve: LocalCurve,
    /// The node's world placement.
    pub placement: Placement,
}

/// The result of resolving one anchor against the document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResolvedAnchor {
    /// A point anchor.
    Point(ResolvedPoint),
    /// An edge anchor.
    Edge(ResolvedEdge),
    /// A curve anchor.
    Curve(ResolvedCurve),
}

impl ResolvedAnchor {
    /// The point, when this anchor resolves to a point.
    pub const fn as_point(self) -> Option<ResolvedPoint> {
        match self {
            Self::Point(point) => Some(point),
            Self::Edge(_) | Self::Curve(_) => None,
        }
    }

    /// The edge, when this anchor resolves to an edge.
    pub const fn as_edge(self) -> Option<ResolvedEdge> {
        match self {
            Self::Edge(edge) => Some(edge),
            Self::Point(_) | Self::Curve(_) => None,
        }
    }

    /// The curve, when this anchor resolves to a curve.
    pub const fn as_curve(self) -> Option<ResolvedCurve> {
        match self {
            Self::Curve(curve) => Some(curve),
            Self::Point(_) | Self::Edge(_) => None,
        }
    }
}

/// One dimension line ready for a drawing surface: thin segments and the value label.
#[derive(Clone, Debug, PartialEq)]
pub struct DraftingMark {
    /// The entity's stable id.
    pub id: Id,
    /// Thin straight segments (witness lines, dimension line and terminators) in world millimetres.
    pub lines: Vec<DraftingSegment>,
    /// Text labels to draw above their line.
    pub texts: Vec<DraftingText>,
    /// Editable placement grips in world millimetres.
    pub handles: Vec<DraftingHandle>,
}

/// One drafting line segment in world millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DraftingSegment {
    /// Start point in world millimetres.
    pub start: [f64; 3],
    /// End point in world millimetres.
    pub end: [f64; 3],
}

/// One drafting text label at a world position.
#[derive(Clone, Debug, PartialEq)]
pub struct DraftingText {
    /// Text anchor in world millimetres.
    pub position: [f64; 3],
    /// The formatted value or note text.
    pub text: String,
    /// Text height in millimetres.
    pub height_mm: f64,
    /// Text rotation in radians.
    pub rotation: f64,
    /// Horizontal alignment at the anchor.
    pub align: TextAlign,
}

/// Which editable placement grip a drafting handle names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftingHandleKind {
    /// The dimension line itself: dragging along [`DraftingHandle::direction`] changes the offset.
    Offset,
    /// The value text: dragging along [`DraftingHandle::direction`] slides the text.
    Text,
}

/// One placement grip of a dimension in world millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DraftingHandle {
    /// What the grip edits.
    pub kind: DraftingHandleKind,
    /// The world position of the grip.
    pub position: [f64; 3],
    /// The unit direction one millimetre of drag measures along.
    pub direction: [f64; 3],
    /// How the placement number scales to the grip's own line, e.g. a baseline rank.
    pub scale: f64,
}

impl Project {
    /// Resolves one geometry anchor against the current document state.
    pub fn resolve_anchor(&self, anchor: &Anchor) -> Result<ResolvedAnchor, DraftingError> {
        match anchor {
            Anchor::Free { point } => {
                validate_coordinate(*point, "anchor point")?;
                Ok(ResolvedAnchor::Point(ResolvedPoint { world_mm: lengths_to_mm(*point) }))
            }
            Anchor::NodePoint { node, local } => {
                let placement = self.node_world(*node)?;
                validate_coordinate(*local, "anchor local point")?;
                Ok(ResolvedAnchor::Point(ResolvedPoint { world_mm: point_world(placement, lengths_to_mm(*local)) }))
            }
            Anchor::NodeVertex { node, vertex } => {
                let node_ref = self.node(*node).ok_or(DraftingError::NodeNotFound { node: *node })?;
                let local = node_vertices(node_ref)?;
                let index = usize::try_from(*vertex).map_err(|_| DraftingError::VertexOutOfRange {
                    node: *node,
                    vertex: *vertex,
                    count: u32::try_from(local.len()).unwrap_or(u32::MAX),
                })?;
                let point = local.get(index).ok_or_else(|| DraftingError::VertexOutOfRange {
                    node: *node,
                    vertex: *vertex,
                    count: u32::try_from(local.len()).unwrap_or(u32::MAX),
                })?;
                let placement = self.node_world(*node)?;
                Ok(ResolvedAnchor::Point(ResolvedPoint { world_mm: point_world(placement, lengths_to_mm(*point)) }))
            }
            Anchor::NodeEdge { node, edge } => {
                let node_ref = self.node(*node).ok_or(DraftingError::NodeNotFound { node: *node })?;
                let Node::Panel(panel) = node_ref else {
                    return Err(DraftingError::EdgeNotFound { node: *node, edge: edge.to_string() });
                };
                let placement = self.node_world(*node)?;
                let (start, end) = panel_edge_local(panel, *edge)?;
                Ok(ResolvedAnchor::Edge(ResolvedEdge {
                    start_mm: point_world(placement, lengths_to_mm(start)),
                    end_mm: point_world(placement, lengths_to_mm(end)),
                }))
            }
            Anchor::NodeCurve { node, curve } => {
                let node_ref = self.node(*node).ok_or(DraftingError::NodeNotFound { node: *node })?;
                let curves = node_curves(node_ref);
                let index = usize::try_from(*curve).map_err(|_| DraftingError::CurveOutOfRange {
                    node: *node,
                    curve: *curve,
                    count: u32::try_from(curves.len()).unwrap_or(u32::MAX),
                })?;
                let local = *curves.get(index).ok_or_else(|| DraftingError::CurveOutOfRange {
                    node: *node,
                    curve: *curve,
                    count: u32::try_from(curves.len()).unwrap_or(u32::MAX),
                })?;
                Ok(ResolvedAnchor::Curve(ResolvedCurve { curve: local, placement: self.node_world(*node)? }))
            }
        }
    }

    fn node_world(&self, node: Id) -> Result<Placement, DraftingError> {
        self.world_placement(node).ok_or(DraftingError::NodeNotFound { node })
    }

    /// The derived measurement of one dimension from its anchors.
    pub fn measure_dimension(&self, dimension: &Dimension) -> Result<DimensionMeasurement, DraftingError> {
        dimension.validate()?;
        match dimension.kind() {
            DimensionKind::Linear { orientation, arrangement } => {
                let anchors = dimension.anchors();
                if matches!(anchors, [Anchor::NodeEdge { .. }]) && arrangement == LinearArrangement::Single {
                    let resolved = self.resolve_anchor(&anchors[0])?;
                    let edge = resolved.as_edge().ok_or(DraftingError::AnchorKindMismatch {
                        index: 0,
                        anchor: "edge",
                        dimension: "linear",
                    })?;
                    let value = linear_value(orientation, edge.start_mm, edge.end_mm)?;
                    return Ok(DimensionMeasurement::Length { values: vec![value] });
                }
                let points = self.resolve_points(anchors)?;
                let mut values = Vec::new();
                match arrangement {
                    LinearArrangement::Single => {
                        let (Some(start), Some(end)) = (points.first(), points.get(1)) else {
                            return Err(DraftingError::AnchorCount {
                                dimension: "linear",
                                expected: "two point anchors",
                                found: points.len(),
                            });
                        };
                        values.push(linear_value(orientation, *start, *end)?);
                    }
                    LinearArrangement::Baseline => {
                        let Some(base) = points.first() else {
                            return Err(DraftingError::AnchorCount {
                                dimension: "linear",
                                expected: "at least two point anchors",
                                found: 0,
                            });
                        };
                        for point in points.iter().skip(1) {
                            values.push(linear_value(orientation, *base, *point)?);
                        }
                    }
                    LinearArrangement::Chain => {
                        for pair in points.windows(2) {
                            if let [start, end] = pair {
                                values.push(linear_value(orientation, *start, *end)?);
                            }
                        }
                    }
                }
                Ok(DimensionMeasurement::Length { values })
            }
            DimensionKind::Ordinate { orientation } => {
                let anchors = dimension.anchors();
                let first = self.resolve_anchor(anchors.first().ok_or(DraftingError::AnchorCount {
                    dimension: "ordinate",
                    expected: "two point anchors",
                    found: 0,
                })?)?;
                let second = self.resolve_anchor(anchors.get(1).ok_or(DraftingError::AnchorCount {
                    dimension: "ordinate",
                    expected: "two point anchors",
                    found: 1,
                })?)?;
                let start = first.as_point().ok_or(DraftingError::AnchorKindMismatch {
                    index: 0,
                    anchor: "edge",
                    dimension: "ordinate",
                })?;
                let end = second.as_point().ok_or(DraftingError::AnchorKindMismatch {
                    index: 1,
                    anchor: "edge",
                    dimension: "ordinate",
                })?;
                Ok(DimensionMeasurement::Length {
                    values: vec![linear_value(orientation, start.world_mm, end.world_mm)?],
                })
            }
            DimensionKind::Angular => {
                let points = self.resolve_points(dimension.anchors())?;
                let (Some(vertex), Some(ray_a), Some(ray_b)) = (points.first(), points.get(1), points.get(2)) else {
                    return Err(DraftingError::AnchorCount {
                        dimension: "angular",
                        expected: "three point anchors",
                        found: points.len(),
                    });
                };
                let a = subtract(*ray_a, *vertex);
                let b = subtract(*ray_b, *vertex);
                let angle = angle_degrees(a, b)?;
                Ok(DimensionMeasurement::Degrees { value: angle })
            }
            DimensionKind::Radius | DimensionKind::Diameter | DimensionKind::ArcLength => {
                let anchors = dimension.anchors();
                let Some(anchor) = anchors.first() else {
                    return Err(DraftingError::AnchorCount {
                        dimension: dimension.kind().word(),
                        expected: "one curve anchor",
                        found: 0,
                    });
                };
                let curve = self.resolve_anchor(anchor)?.as_curve().ok_or(DraftingError::AnchorKindMismatch {
                    index: 0,
                    anchor: "point",
                    dimension: dimension.kind().word(),
                })?;
                let value = match dimension.kind() {
                    DimensionKind::Radius => curve.curve.radius,
                    DimensionKind::Diameter => {
                        let doubled =
                            curve.curve.radius.micrometres().checked_mul(2).ok_or(DraftingError::MeasuredOutOfRange)?;
                        Length::from_micrometres(doubled)
                    }
                    DimensionKind::ArcLength => arc_length(curve.curve)?,
                    _ => Length::ZERO,
                };
                Ok(DimensionMeasurement::Length { values: vec![value] })
            }
        }
    }

    /// The value a dimension displays: the override when present, else the derived measurement.
    pub fn dimension_value(&self, dimension: &Dimension) -> Result<DimensionMeasurement, DraftingError> {
        if let Some(value) = dimension.value_override() {
            dimension.validate()?;
            Ok(value.clone())
        } else {
            self.measure_dimension(dimension)
        }
    }

    /// Resolves a list of point anchors to world millimetres.
    fn resolve_points(&self, anchors: &[Anchor]) -> Result<Vec<[f64; 3]>, DraftingError> {
        let mut points = Vec::with_capacity(anchors.len());
        for anchor in anchors {
            let resolved = self.resolve_anchor(anchor)?;
            let point = resolved.as_point().ok_or(DraftingError::AnchorKindMismatch {
                index: points.len(),
                anchor: anchor_kind(anchor),
                dimension: "dimension",
            })?;
            points.push(point.world_mm);
        }
        Ok(points)
    }

    /// The analytic curves of one node, in its local XY plane.
    ///
    /// The list is the one a `NodeCurve` anchor indexes; it is empty for a node with none.
    pub fn node_curves(&self, node: Id) -> Result<Vec<LocalCurve>, DraftingError> {
        let node_ref = self.node(node).ok_or(DraftingError::NodeNotFound { node })?;
        Ok(node_curves(node_ref))
    }

    /// The editable placement grips of one dimension in world millimetres.
    ///
    /// Linear dimensions carry a grip on each dimension line and on its value text; other kinds
    /// keep their placement in the card and have no drag grip.
    pub fn dimension_handles(&self, dimension: &Dimension) -> Result<Vec<DraftingHandle>, DraftingError> {
        dimension.validate()?;
        let DimensionKind::Linear { orientation, arrangement } = dimension.kind() else {
            return Ok(Vec::new());
        };
        let anchors = dimension.anchors();
        let points = if matches!(anchors, [Anchor::NodeEdge { .. }]) && arrangement == LinearArrangement::Single {
            let edge = self.resolve_anchor(&anchors[0])?.as_edge().ok_or(DraftingError::AnchorKindMismatch {
                index: 0,
                anchor: "edge",
                dimension: "linear",
            })?;
            vec![edge.start_mm, edge.end_mm]
        } else {
            self.resolve_points(anchors)?
        };
        if points.len() < 2 {
            return Ok(Vec::new());
        }
        let (dir, normal) = orientation_axes(orientation, &points);
        let raw = dimension.placement().offset.millimetres_f64();
        let base_offset = if raw.abs() < 1e-6 { DEFAULT_DIMENSION_OFFSET.millimetres_f64() } else { raw };
        let height = dimension.style().text_height.millimetres_f64();
        let text_offset = dimension.placement().text_offset.millimetres_f64();
        let mut handles = Vec::new();
        let mut push_pair = |start: [f64; 3], end: [f64; 3], offset: f64, rank_scale: f64| {
            let start_line = add(start, scale(normal, offset));
            let end_line = add(start_line, scale(dir, dot(subtract(end, start), dir)));
            let mid = midpoint(start_line, end_line);
            handles.push(DraftingHandle {
                kind: DraftingHandleKind::Offset,
                position: mid,
                direction: normal,
                scale: rank_scale,
            });
            handles.push(DraftingHandle {
                kind: DraftingHandleKind::Text,
                position: add(mid, add(scale(normal, height * 0.8), scale(dir, text_offset))),
                direction: dir,
                scale: 1.0,
            });
        };
        match arrangement {
            LinearArrangement::Single => {
                if let [start, end] = points.as_slice() {
                    push_pair(*start, *end, base_offset, 1.0);
                }
            }
            LinearArrangement::Baseline => {
                if let Some(base) = points.first().copied() {
                    let mut pairs: Vec<(f64, [f64; 3])> =
                        points.iter().skip(1).map(|point| (dot(subtract(*point, base), dir).abs(), *point)).collect();
                    pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                    for (rank, (_size, point)) in pairs.into_iter().enumerate() {
                        let scale_rank = rank as f64 + 1.0;
                        push_pair(base, point, base_offset * scale_rank, scale_rank);
                    }
                }
            }
            LinearArrangement::Chain => {
                for pair in points.windows(2) {
                    if let [start, end] = pair {
                        push_pair(*start, *end, base_offset, 1.0);
                    }
                }
            }
        }
        Ok(handles)
    }

    /// Builds the drawing-group presentation of one dimension in world millimetres.
    ///
    /// This is the shared drafting grammar: extension lines start [`EXTENSION_GAP_MM`] from the
    /// measured point and overshoot the dimension line by [`EXTENSION_OVERSHOOT_MM`]; the value sits
    /// above its dimension line; radius and diameter leaders run at the placement's angle and the
    /// diameter passes through the centre.
    pub fn dimension_presentation(&self, dimension: &Dimension) -> Result<DraftingMark, DraftingError> {
        let measurement = self.dimension_value(dimension)?;
        let style = dimension.style();
        let placement = dimension.placement();
        let mut lines = Vec::new();
        let mut texts = Vec::new();
        let height_mm = style.text_height.millimetres_f64();
        match dimension.kind() {
            DimensionKind::Linear { orientation, arrangement } => {
                let anchors = dimension.anchors();
                if matches!(anchors, [Anchor::NodeEdge { .. }]) && arrangement == LinearArrangement::Single {
                    let resolved = self.resolve_anchor(&anchors[0])?;
                    let edge = resolved.as_edge().ok_or(DraftingError::AnchorKindMismatch {
                        index: 0,
                        anchor: "edge",
                        dimension: "linear",
                    })?;
                    let label = format_measurement(&measurement, style, dimension.kind());
                    linear_presentation(
                        &mut lines,
                        &mut texts,
                        orientation,
                        &[edge.start_mm, edge.end_mm],
                        LinearArrangement::Single,
                        placement,
                        height_mm,
                        &label,
                    );
                } else {
                    let points = self.resolve_points(anchors)?;
                    let labels = format_measurement_parts(&measurement, style, dimension.kind());
                    linear_presentation_many(
                        &mut lines,
                        &mut texts,
                        orientation,
                        &points,
                        arrangement,
                        placement,
                        height_mm,
                        &labels,
                    );
                }
            }
            DimensionKind::Ordinate { orientation } => {
                let points = self.resolve_points(dimension.anchors())?;
                let label = format_measurement(&measurement, style, dimension.kind());
                if let [start, end] = points.as_slice() {
                    linear_presentation(
                        &mut lines,
                        &mut texts,
                        orientation,
                        &[*start, *end],
                        LinearArrangement::Single,
                        placement,
                        height_mm,
                        &label,
                    );
                }
            }
            DimensionKind::Angular => {
                let points = self.resolve_points(dimension.anchors())?;
                let label = format_measurement(&measurement, style, dimension.kind());
                if let [vertex, ray_a, ray_b] = points.as_slice() {
                    angular_presentation(
                        &mut lines, &mut texts, *vertex, *ray_a, *ray_b, placement, height_mm, &label,
                    )?;
                }
            }
            DimensionKind::Radius | DimensionKind::Diameter => {
                let anchors = dimension.anchors();
                let Some(anchor) = anchors.first() else {
                    return Err(DraftingError::AnchorCount {
                        dimension: dimension.kind().word(),
                        expected: "one curve anchor",
                        found: 0,
                    });
                };
                let curve = self.resolve_anchor(anchor)?.as_curve().ok_or(DraftingError::AnchorKindMismatch {
                    index: 0,
                    anchor: "point",
                    dimension: dimension.kind().word(),
                })?;
                let label = format_measurement(&measurement, style, dimension.kind());
                let is_diameter = dimension.kind() == DimensionKind::Diameter;
                curve_leader_presentation(&mut lines, &mut texts, curve, placement, height_mm, &label, is_diameter);
            }
            DimensionKind::ArcLength => {
                let anchors = dimension.anchors();
                let Some(anchor) = anchors.first() else {
                    return Err(DraftingError::AnchorCount {
                        dimension: "arc_length",
                        expected: "one curve anchor",
                        found: 0,
                    });
                };
                let curve = self.resolve_anchor(anchor)?.as_curve().ok_or(DraftingError::AnchorKindMismatch {
                    index: 0,
                    anchor: "point",
                    dimension: "arc_length",
                })?;
                let label = format_measurement(&measurement, style, dimension.kind());
                arc_presentation(&mut lines, &mut texts, curve, height_mm, &label);
            }
        }
        let handles = self.dimension_handles(dimension).unwrap_or_default();
        Ok(DraftingMark { id: dimension.id(), lines, texts, handles })
    }

    /// Builds the drawing presentation of one annotation in world millimetres.
    pub fn annotation_presentation(&self, annotation: &Annotation) -> Result<DraftingMark, DraftingError> {
        annotation.validate()?;
        let height_mm = annotation.style().text_height.millimetres_f64();
        let rotation = annotation.style().rotation.radians_f64();
        let position = lengths_to_mm(annotation.position());
        let mut lines = Vec::new();
        let mut texts = Vec::new();
        match annotation.kind() {
            AnnotationKind::Text { text, .. } => {
                texts.push(DraftingText {
                    position,
                    text: wrap_text(text, annotation.style()),
                    height_mm,
                    rotation,
                    align: annotation.style().align,
                });
            }
            AnnotationKind::LeaderNote { text, anchor } => {
                let resolved = self.resolve_anchor(anchor)?;
                let target = resolved
                    .as_point()
                    .map(|point| point.world_mm)
                    .or_else(|| resolved.as_edge().map(|edge| midpoint(edge.start_mm, edge.end_mm)))
                    .or_else(|| {
                        resolved.as_curve().map(|curve| {
                            let world = curve_center_world(curve);
                            let angle = curve.curve.start_angle.radians_f64() + curve.curve.sweep.radians_f64() * 0.5;
                            let radius = curve.curve.radius.millimetres_f64();
                            let dir = curve_direction(curve, angle);
                            add(world, scale(dir, radius))
                        })
                    })
                    .ok_or(DraftingError::Degenerate { what: "leader note anchor" })?;
                // The leader runs from the text block's near edge to the anchor with a small gap.
                let delta = subtract(target, position);
                let length = norm(delta);
                if length > 1e-9 {
                    let dir = scale(delta, 1.0 / length);
                    let near = add(target, scale(dir, -EXTENSION_OVERSHOOT_MM));
                    lines.push(DraftingSegment { start: position, end: near });
                    arrow_head(&mut lines, target, dir, height_mm * 0.5, height_mm);
                }
                texts.push(DraftingText {
                    position,
                    text: wrap_text(text, annotation.style()),
                    height_mm,
                    rotation,
                    align: annotation.style().align,
                });
            }
        }
        Ok(DraftingMark { id: annotation.id(), lines, texts, handles: Vec::new() })
    }
}

fn wrap_text(text: &str, style: &AnnotationStyle) -> String {
    let Some(width_mm) = style.wrap_width.map(Length::millimetres_f64) else {
        return text.to_owned();
    };
    if width_mm <= 0.0 {
        return text.to_owned();
    }
    // A simple deterministic wrap at the style's own text height: a character is about half a
    // height wide, so the count follows the text height and not a font metric.
    let per_line = ((width_mm / (style.text_height.millimetres_f64() * 0.55)).floor() as usize).max(1);
    let mut out = String::new();
    for (line_index, source) in text.lines().enumerate() {
        if line_index > 0 {
            out.push('\n');
        }
        let mut count = 0_usize;
        for ch in source.chars() {
            if count >= per_line {
                out.push('\n');
                count = 0;
            }
            out.push(ch);
            count += 1;
        }
    }
    out
}

/// Formats one dimension value following the style (unit, precision, reference parentheses).
pub fn format_measurement(measurement: &DimensionMeasurement, style: &DimensionStyle, kind: DimensionKind) -> String {
    let parts = format_measurement_parts(measurement, style, kind);
    parts.into_iter().next().unwrap_or_default()
}

fn format_measurement_parts(
    measurement: &DimensionMeasurement,
    style: &DimensionStyle,
    kind: DimensionKind,
) -> Vec<String> {
    let prefix = match kind {
        DimensionKind::Radius => "R",
        DimensionKind::Diameter => "Ø",
        _ => "",
    };
    match measurement {
        DimensionMeasurement::Length { values } => values
            .iter()
            .map(|value| {
                let number = format_length(*value, style.unit, style.precision);
                let body = format!("{prefix}{number}");
                if style.reference { format!("({body})") } else { body }
            })
            .collect(),
        DimensionMeasurement::Degrees { value } => {
            let number = format!("{:.prec$}", value.degrees_f64(), prec = usize::from(style.precision));
            let body = format!("{number}°");
            vec![if style.reference { format!("({body})") } else { body }]
        }
    }
}

fn format_length(value: Length, unit: DimensionUnit, precision: u8) -> String {
    let scaled = match unit {
        DimensionUnit::Millimetres => value.millimetres_f64(),
        DimensionUnit::Centimetres => value.millimetres_f64() / 10.0,
    };
    format!("{scaled:.prec$}", prec = usize::from(precision))
}

fn lengths_to_mm(point: [Length; 3]) -> [f64; 3] {
    [point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64()]
}

fn point_world(placement: Placement, point_mm: [f64; 3]) -> [f64; 3] {
    let world = placement.transform_point(DVec3::new(point_mm[0], point_mm[1], point_mm[2]));
    [world.x, world.y, world.z]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f64; 3], factor: f64) -> [f64; 3] {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn midpoint(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    scale(add(a, b), 0.5)
}

fn length_from_mm(value_mm: f64) -> Result<Length, DraftingError> {
    let value = Length::from_millimetres_f64(value_mm).ok_or(DraftingError::MeasuredOutOfRange)?;
    if value.micrometres().abs() > MAX_CONTOUR_COORDINATE.micrometres() {
        Err(DraftingError::MeasuredOutOfRange)
    } else {
        Ok(value)
    }
}

fn length_from_mm_abs(value_mm: f64) -> Result<Length, DraftingError> {
    length_from_mm(value_mm.abs())
}

fn linear_value(orientation: LinearOrientation, start: [f64; 3], end: [f64; 3]) -> Result<Length, DraftingError> {
    let delta = subtract(end, start);
    let measured = match orientation {
        LinearOrientation::Horizontal => delta[0].abs(),
        LinearOrientation::Vertical => delta[1].abs(),
        LinearOrientation::Aligned => norm(delta),
    };
    match orientation {
        LinearOrientation::Horizontal => length_from_mm_abs(measured),
        LinearOrientation::Vertical => length_from_mm_abs(measured),
        LinearOrientation::Aligned => length_from_mm_abs(measured),
    }
}

fn angle_degrees(a: [f64; 3], b: [f64; 3]) -> Result<Degrees, DraftingError> {
    let lengths = norm(a) * norm(b);
    if lengths <= 1e-12 {
        return Err(DraftingError::Degenerate { what: "angular dimension" });
    }
    let cosine = (dot(a, b) / lengths).clamp(-1.0, 1.0);
    Degrees::from_radians(cosine.acos()).ok_or(DraftingError::MeasuredOutOfRange)
}

fn arc_length(curve: LocalCurve) -> Result<Length, DraftingError> {
    let radius = curve.radius.millimetres_f64();
    let sweep = curve.sweep.radians_f64().abs();
    length_from_mm_abs(radius * sweep)
}

fn node_vertices(node: &Node) -> Result<Vec<[Length; 3]>, DraftingError> {
    let mut points = Vec::new();
    match node {
        Node::Panel(panel) => match panel.outline() {
            PanelOutline::Contour { contour } => {
                for segment in contour.segments() {
                    let start = segment.start().map_err(|_| DraftingError::MeasuredOutOfRange)?;
                    points.push([start[0], start[1], Length::ZERO]);
                }
            }
            PanelOutline::Rect { .. } => {
                let size = panel.nominal_size();
                let (l, w) = (size.length(), size.width());
                let zero = Length::ZERO;
                points.extend_from_slice(&[[zero, zero, zero], [l, zero, zero], [l, w, zero], [zero, w, zero]]);
            }
        },
        Node::Object(object) => match object.geometry() {
            Geometry::Mesh(asset) => {
                points.extend_from_slice(asset.as_mesh().positions());
            }
            Geometry::Path(path) => {
                collect_path_vertices(path, &mut points);
            }
            Geometry::Contours(contours) => {
                for ring in contours.paths() {
                    collect_path_vertices(ring, &mut points);
                }
            }
            Geometry::Constructive(constructive) => {
                collect_path_vertices(constructive.path(), &mut points);
                for hole in constructive.holes() {
                    collect_path_vertices(hole, &mut points);
                }
            }
            Geometry::Primitive(_) | Geometry::Profile(_) => {}
        },
        Node::Container(_)
        | Node::Array(_)
        | Node::Camera(_)
        | Node::Light(_)
        | Node::Instance(_)
        | Node::Drilling(_) => {}
    }
    Ok(points)
}

fn collect_path_vertices(path: &crate::Path, out: &mut Vec<[Length; 3]>) {
    let mut last_end = None;
    for segment in path.segments() {
        if let Ok(start) = segment.start() {
            let point = [start[0], start[1], Length::ZERO];
            if out.last().is_none_or(|last| *last != point) {
                out.push(point);
            }
        }
        if let Ok(end) = segment.end() {
            last_end = Some([end[0], end[1], Length::ZERO]);
        }
    }
    if let Some(end) = last_end
        && out.last().is_none_or(|last| *last != end)
    {
        out.push(end);
    }
}

fn panel_edge_local(panel: &Panel, edge: EdgeRef) -> Result<([Length; 3], [Length; 3]), DraftingError> {
    let id = panel.id();
    match edge {
        EdgeRef::Rect { edge } => {
            let size = panel.nominal_size();
            let (l, w) = (size.length(), size.width());
            let zero = Length::ZERO;
            let (start, end) = match edge.get() {
                1 => ([zero, zero], [l, zero]),
                2 => ([l, zero], [l, w]),
                3 => ([l, w], [zero, w]),
                4 => ([zero, w], [zero, zero]),
                _ => return Err(DraftingError::EdgeNotFound { node: id, edge: edge.to_string() }),
            };
            Ok(([start[0], start[1], zero], [end[0], end[1], zero]))
        }
        EdgeRef::Ring { segment } => {
            let PanelOutline::Contour { contour } = panel.outline() else {
                return Err(DraftingError::EdgeNotFound { node: id, edge: format!("ring segment {segment}") });
            };
            let Some(found) = contour.segment(segment) else {
                return Err(DraftingError::EdgeNotFound { node: id, edge: format!("ring segment {segment}") });
            };
            let start = found.start().map_err(|_| DraftingError::MeasuredOutOfRange)?;
            let end = found.end().map_err(|_| DraftingError::MeasuredOutOfRange)?;
            Ok(([start[0], start[1], Length::ZERO], [end[0], end[1], Length::ZERO]))
        }
    }
}

fn node_curves(node: &Node) -> Vec<LocalCurve> {
    let mut curves = Vec::new();
    match node {
        Node::Panel(panel) => {
            if let PanelOutline::Contour { contour } = panel.outline() {
                push_contour_curves(contour, &mut curves);
            }
            for machining in panel.machining() {
                if let Some(cutout) = machining.cutout()
                    && let crate::CutoutShape::Contour(contour) = cutout.shape()
                {
                    push_contour_curves(contour, &mut curves);
                }
            }
        }
        Node::Object(object) => match object.geometry() {
            Geometry::Path(path) => push_path_curves(path, &mut curves),
            Geometry::Contours(contours) => {
                for ring in contours.paths() {
                    push_path_curves(ring, &mut curves);
                }
            }
            Geometry::Constructive(constructive) => {
                push_path_curves(constructive.path(), &mut curves);
                for hole in constructive.holes() {
                    push_path_curves(hole, &mut curves);
                }
            }
            Geometry::Mesh(_) | Geometry::Primitive(_) | Geometry::Profile(_) => {}
        },
        Node::Container(_)
        | Node::Array(_)
        | Node::Camera(_)
        | Node::Light(_)
        | Node::Instance(_)
        | Node::Drilling(_) => {}
    }
    curves
}

fn push_path_curves(path: &crate::Path, out: &mut Vec<LocalCurve>) {
    if path.shape() == Some(crate::PathShape::Circle) {
        for segment in path.segments() {
            if let ContourSegment::Arc { center, radius, .. } = segment {
                out.push(LocalCurve {
                    center,
                    radius,
                    start_angle: Degrees::ZERO,
                    sweep: Degrees::from_millidegrees(360_000),
                });
                return;
            }
        }
    }
    for segment in path.segments() {
        if let ContourSegment::Arc { center, radius, start_angle, sweep } = segment {
            out.push(LocalCurve { center, radius, start_angle, sweep });
        }
    }
}

fn push_contour_curves(contour: &crate::Contour, out: &mut Vec<LocalCurve>) {
    for segment in contour.segments() {
        if let ContourSegment::Arc { center, radius, start_angle, sweep } = segment {
            out.push(LocalCurve { center, radius, start_angle, sweep });
        }
    }
}

fn line_direction(points: &[[f64; 3]]) -> [f64; 3] {
    // Use the first non-degenerate pair in the XY plane, falling back to world X.
    for pair in points.windows(2) {
        if let [a, b] = pair {
            let delta = subtract(*b, *a);
            let planar = [delta[0], delta[1], 0.0];
            let length = norm(planar);
            if length > 1e-9 {
                return [planar[0] / length, planar[1] / length, 0.0];
            }
            let straight = [delta[0], delta[1], delta[2]];
            let length = norm(straight);
            if length > 1e-9 {
                return [straight[0] / length, straight[1] / length, straight[2] / length];
            }
        }
    }
    [1.0, 0.0, 0.0]
}

fn orientation_axes(orientation: LinearOrientation, points: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    match orientation {
        LinearOrientation::Horizontal => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        LinearOrientation::Vertical => ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
        LinearOrientation::Aligned => {
            let dir = line_direction(points);
            let normal = [dir[1], -dir[0], dir[2]];
            let length = norm(normal);
            let normal = if length > 1e-9 { scale(normal, 1.0 / length) } else { [0.0, 1.0, 0.0] };
            (dir, normal)
        }
    }
}

#[allow(clippy::too_many_arguments, reason = "one drafting arrangement carries its axes, style and label")]
fn linear_presentation(
    lines: &mut Vec<DraftingSegment>,
    texts: &mut Vec<DraftingText>,
    orientation: LinearOrientation,
    points: &[[f64; 3]],
    arrangement: LinearArrangement,
    placement: &DimensionPlacement,
    height_mm: f64,
    label: &str,
) {
    linear_presentation_many(
        lines,
        texts,
        orientation,
        points,
        arrangement,
        placement,
        height_mm,
        std::slice::from_ref(&label.to_owned()),
    );
}

#[allow(clippy::too_many_arguments, reason = "one drafting arrangement carries its points, style and label")]
fn linear_presentation_many(
    lines: &mut Vec<DraftingSegment>,
    texts: &mut Vec<DraftingText>,
    orientation: LinearOrientation,
    points: &[[f64; 3]],
    arrangement: LinearArrangement,
    placement: &DimensionPlacement,
    height_mm: f64,
    labels: &[String],
) {
    if points.len() < 2 && arrangement == LinearArrangement::Single {
        return;
    }
    let (dir, normal) = orientation_axes(orientation, points);
    let base_offset = placement.offset.millimetres_f64();
    let offset = if base_offset.abs() < 1e-6 { DEFAULT_DIMENSION_OFFSET.millimetres_f64() } else { base_offset };
    match arrangement {
        LinearArrangement::Single => {
            if let [start, end] = points
                && let Some(label) = labels.first()
            {
                wire_pair(lines, texts, *start, *end, dir, normal, offset, placement, height_mm, label);
            }
        }
        LinearArrangement::Baseline => {
            let Some(base) = points.first().copied() else {
                return;
            };
            let mut pairs: Vec<(f64, [f64; 3], &String)> = points
                .iter()
                .skip(1)
                .zip(labels.iter())
                .map(|(point, label)| {
                    let delta = subtract(*point, base);
                    let size = dot(delta, dir).abs();
                    (size, *point, label)
                })
                .collect();
            pairs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            for (rank, (_size, point, label)) in pairs.into_iter().enumerate() {
                let rank_offset = offset * (rank as f64 + 1.0);
                wire_pair(lines, texts, base, point, dir, normal, rank_offset, placement, height_mm, label);
            }
        }
        LinearArrangement::Chain => {
            for (index, pair) in points.windows(2).enumerate() {
                if let [start, end] = pair
                    && let Some(label) = labels.get(index)
                {
                    wire_pair(lines, texts, *start, *end, dir, normal, offset, placement, height_mm, label);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments, reason = "one dimension line with its plane axes and style")]
fn wire_pair(
    lines: &mut Vec<DraftingSegment>,
    texts: &mut Vec<DraftingText>,
    start: [f64; 3],
    end: [f64; 3],
    dir: [f64; 3],
    normal: [f64; 3],
    offset: f64,
    placement: &DimensionPlacement,
    height_mm: f64,
    label: &str,
) {
    let sign = if offset >= 0.0 { 1.0 } else { -1.0 };
    let start_line = add(start, scale(normal, offset));
    // The dimension line runs parallel to the measured direction, so an axis-aligned size between
    // two points whose other coordinate differs keeps a level line and its witness runs to it.
    let end_line = add(start_line, scale(dir, dot(subtract(end, start), dir)));
    // Each witness leaves its own measured point towards the line: a gap from the contour and an
    // overshoot past the dimension line, in the direction of the side it stands on.
    let start_sign = sign;
    let end_side = dot(subtract(end_line, end), normal);
    let end_sign = if end_side < -1e-9 {
        -1.0
    } else if end_side > 1e-9 {
        1.0
    } else {
        start_sign
    };
    lines.push(DraftingSegment {
        start: add(start, scale(normal, start_sign * EXTENSION_GAP_MM)),
        end: add(start_line, scale(normal, start_sign * EXTENSION_OVERSHOOT_MM)),
    });
    lines.push(DraftingSegment {
        start: add(end, scale(normal, end_sign * EXTENSION_GAP_MM)),
        end: add(end_line, scale(normal, end_sign * EXTENSION_OVERSHOOT_MM)),
    });
    lines.push(DraftingSegment { start: start_line, end: end_line });
    terminator(lines, start_line, dir, height_mm);
    terminator(lines, end_line, scale(dir, -1.0), height_mm);
    let mid = midpoint(start_line, end_line);
    let text_position =
        add(mid, add(scale(normal, height_mm * 0.8), scale(dir, placement.text_offset.millimetres_f64())));
    let rotation = readable_rotation(dir);
    texts.push(DraftingText {
        position: text_position,
        text: label.to_owned(),
        height_mm,
        rotation,
        align: TextAlign::Center,
    });
}

fn terminator(lines: &mut Vec<DraftingSegment>, tip: [f64; 3], inward: [f64; 3], height_mm: f64) {
    arrow_head(lines, tip, inward, height_mm * 0.25, height_mm * 0.8);
}

fn arrow_head(lines: &mut Vec<DraftingSegment>, tip: [f64; 3], inward: [f64; 3], half_width: f64, length: f64) {
    let back = add(tip, scale(inward, length));
    let side = [inward[1], -inward[0], 0.0];
    let side_length = norm(side);
    let side = if side_length > 1e-9 { scale(side, half_width / side_length) } else { [0.0, half_width, 0.0] };
    lines.push(DraftingSegment { start: tip, end: add(back, side) });
    lines.push(DraftingSegment { start: tip, end: add(back, scale(side, -1.0)) });
}

fn readable_rotation(dir: [f64; 3]) -> f64 {
    let mut angle = dir[1].atan2(dir[0]);
    if angle > std::f64::consts::FRAC_PI_2 || angle < -std::f64::consts::FRAC_PI_2 {
        angle += std::f64::consts::PI;
    }
    angle
}

#[allow(clippy::too_many_arguments, reason = "an angular dimension carries its vertex, two rays, style and label")]
fn angular_presentation(
    lines: &mut Vec<DraftingSegment>,
    texts: &mut Vec<DraftingText>,
    vertex: [f64; 3],
    ray_a: [f64; 3],
    ray_b: [f64; 3],
    placement: &DimensionPlacement,
    height_mm: f64,
    label: &str,
) -> Result<(), DraftingError> {
    let a = subtract(ray_a, vertex);
    let b = subtract(ray_b, vertex);
    if norm(a) <= 1e-9 || norm(b) <= 1e-9 {
        return Err(DraftingError::Degenerate { what: "angular dimension" });
    }
    let a_angle = a[1].atan2(a[0]);
    let b_angle = b[1].atan2(b[0]);
    let mut sweep = b_angle - a_angle;
    while sweep <= -std::f64::consts::PI {
        sweep += std::f64::consts::TAU;
    }
    while sweep > std::f64::consts::PI {
        sweep -= std::f64::consts::TAU;
    }
    let radius = placement.offset.millimetres_f64().abs().max(DEFAULT_DIMENSION_OFFSET.millimetres_f64());
    let steps = 24_usize;
    let mut previous = None;
    for step in 0..=steps {
        let t = step as f64 / steps as f64;
        let angle = a_angle + sweep * t;
        let point = add(vertex, [angle.cos() * radius, angle.sin() * radius, 0.0]);
        if let Some(last) = previous {
            lines.push(DraftingSegment { start: last, end: point });
        }
        previous = Some(point);
    }
    // Terminators point along the arc at the two ray ends.
    let start_dir = [-a_angle.sin(), a_angle.cos(), 0.0];
    let end_dir = [(-(a_angle + sweep)).sin(), (a_angle + sweep).cos(), 0.0];
    let start_point = add(vertex, [a_angle.cos() * radius, a_angle.sin() * radius, 0.0]);
    let end_angle = a_angle + sweep;
    let end_point = add(vertex, [end_angle.cos() * radius, end_angle.sin() * radius, 0.0]);
    arrow_head(
        lines,
        start_point,
        if sweep >= 0.0 { start_dir } else { scale(start_dir, -1.0) },
        height_mm * 0.25,
        height_mm * 0.8,
    );
    arrow_head(
        lines,
        end_point,
        if sweep >= 0.0 { scale(end_dir, -1.0) } else { end_dir },
        height_mm * 0.25,
        height_mm * 0.8,
    );
    // The rays run from the vertex to just beyond the arc so the angular size reads off them.
    let a_point = add(vertex, [a_angle.cos() * (radius + height_mm), a_angle.sin() * (radius + height_mm), 0.0]);
    let b_point = add(vertex, [end_angle.cos() * (radius + height_mm), end_angle.sin() * (radius + height_mm), 0.0]);
    lines.push(DraftingSegment { start: vertex, end: a_point });
    lines.push(DraftingSegment { start: vertex, end: b_point });
    let mid_angle = a_angle + sweep * 0.5;
    let text_position =
        add(vertex, [mid_angle.cos() * (radius + height_mm), mid_angle.sin() * (radius + height_mm), 0.0]);
    texts.push(DraftingText {
        position: text_position,
        text: label.to_owned(),
        height_mm,
        rotation: readable_rotation([mid_angle.cos(), mid_angle.sin(), 0.0]),
        align: TextAlign::Center,
    });
    Ok(())
}

fn curve_center_world(curve: ResolvedCurve) -> [f64; 3] {
    let center = curve.curve.center;
    point_world(curve.placement, [center[0].millimetres_f64(), center[1].millimetres_f64(), 0.0])
}

fn curve_basis(curve: ResolvedCurve) -> ([f64; 3], [f64; 3]) {
    let placement = curve.placement;
    let x = placement.transform_vector(DVec3::X);
    let y = placement.transform_vector(DVec3::Y);
    ([x.x, x.y, x.z], [y.x, y.y, y.z])
}

fn curve_direction(curve: ResolvedCurve, angle: f64) -> [f64; 3] {
    let (x, y) = curve_basis(curve);
    let direction = add(scale(x, angle.cos()), scale(y, angle.sin()));
    let length = norm(direction);
    if length > 1e-9 { scale(direction, 1.0 / length) } else { x }
}

fn local_angle_degrees(placement: &DimensionPlacement) -> f64 {
    placement.leader_angle.radians_f64()
}

fn curve_leader_presentation(
    lines: &mut Vec<DraftingSegment>,
    texts: &mut Vec<DraftingText>,
    curve: ResolvedCurve,
    placement: &DimensionPlacement,
    height_mm: f64,
    label: &str,
    is_diameter: bool,
) {
    let center = curve_center_world(curve);
    let radius = curve.curve.radius.millimetres_f64();
    let angle = local_angle_degrees(placement);
    let dir = curve_direction(curve, angle);
    let (x, y) = curve_basis(curve);
    let perpendicular = add(scale(x, -angle.sin()), scale(y, angle.cos()));
    if is_diameter {
        let start = add(center, scale(dir, -radius));
        let end = add(center, scale(dir, radius));
        lines.push(DraftingSegment { start, end });
        arrow_head(lines, start, dir, height_mm * 0.25, height_mm * 0.8);
        arrow_head(lines, end, scale(dir, -1.0), height_mm * 0.25, height_mm * 0.8);
        let text_position = add(center, scale(perpendicular, height_mm * 0.8));
        texts.push(DraftingText {
            position: text_position,
            text: label.to_owned(),
            height_mm,
            rotation: readable_rotation(dir),
            align: TextAlign::Center,
        });
    } else {
        let end = add(center, scale(dir, radius));
        lines.push(DraftingSegment { start: center, end });
        arrow_head(lines, end, dir, height_mm * 0.25, height_mm * 0.8);
        // A thin cross marks the centre of a radius.
        let cross = height_mm * 0.35;
        lines.push(DraftingSegment { start: add(center, scale(x, -cross)), end: add(center, scale(x, cross)) });
        lines.push(DraftingSegment { start: add(center, scale(y, -cross)), end: add(center, scale(y, cross)) });
        let text_position = add(midpoint(center, end), scale(perpendicular, height_mm * 0.8));
        texts.push(DraftingText {
            position: text_position,
            text: label.to_owned(),
            height_mm,
            rotation: readable_rotation(dir),
            align: TextAlign::Center,
        });
    }
}

fn arc_presentation(
    lines: &mut Vec<DraftingSegment>,
    texts: &mut Vec<DraftingText>,
    curve: ResolvedCurve,
    height_mm: f64,
    label: &str,
) {
    let center = curve_center_world(curve);
    let radius = curve.curve.radius.millimetres_f64();
    let start = curve.curve.start_angle.radians_f64();
    let sweep = curve.curve.sweep.radians_f64();
    let steps = ((sweep.abs() / std::f64::consts::TAU * 64.0).ceil() as usize).clamp(4, 96);
    let mut previous = None;
    for step in 0..=steps {
        let angle = start + sweep * (step as f64 / steps as f64);
        let point = add(center, scale(curve_direction(curve, angle), radius));
        if let Some(last) = previous {
            lines.push(DraftingSegment { start: last, end: point });
        }
        previous = Some(point);
    }
    let middle = start + sweep * 0.5;
    let position = add(center, scale(curve_direction(curve, middle), radius + height_mm * 0.8));
    texts.push(DraftingText {
        position,
        text: label.to_owned(),
        height_mm,
        rotation: readable_rotation(curve_direction(curve, middle)),
        align: TextAlign::Center,
    });
}

impl DraftingError {
    /// A short readable diagnostic for a stale anchor in a query report.
    pub fn to_diagnostic(&self) -> String {
        self.to_string()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::{Container, Path, PathShape, Placement, Project};
    use geom::{DQuat, DVec3};

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn project() -> (Project, Id) {
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let id = project
            .add_object(
                Id::new(1).expect("root"),
                "Sketch",
                Placement::IDENTITY,
                Geometry::Path(
                    Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(100), Length::ZERO]], false)
                        .expect("a path"),
                ),
            )
            .expect("the object");
        (project, id)
    }

    fn dimension(kind: DimensionKind, anchors: Vec<Anchor>) -> Dimension {
        Dimension::new(
            Id::new(100).expect("id"),
            kind,
            anchors,
            DimensionStyle::default(),
            DimensionPlacement::default(),
            None,
        )
    }

    #[test]
    fn validation_refuses_bad_anchor_counts_and_styles() {
        let free = |x: i64| Anchor::Free { point: [millimetres(x), Length::ZERO, Length::ZERO] };
        let linear = dimension(
            DimensionKind::Linear {
                orientation: LinearOrientation::Horizontal,
                arrangement: LinearArrangement::Single,
            },
            vec![free(0)],
        );
        assert!(matches!(linear.validate(), Err(DraftingError::AnchorCount { .. })));

        let angular = dimension(DimensionKind::Angular, vec![free(0), free(10)]);
        assert!(matches!(angular.validate(), Err(DraftingError::AnchorCount { .. })));

        let mut bad_style = dimension(
            DimensionKind::Linear {
                orientation: LinearOrientation::Horizontal,
                arrangement: LinearArrangement::Single,
            },
            vec![free(0), free(10)],
        );
        bad_style.style.precision = 9;
        assert!(matches!(bad_style.validate(), Err(DraftingError::Precision { .. })));
        bad_style.style.precision = 2;
        bad_style.style.text_height = Length::ZERO;
        assert!(matches!(bad_style.validate(), Err(DraftingError::TextHeight { .. })));
    }

    #[test]
    fn associative_linear_dimension_follows_a_moved_node_without_mutating_it() {
        let (mut project, object) = project();
        let dimension = dimension(
            DimensionKind::Linear {
                orientation: LinearOrientation::Horizontal,
                arrangement: LinearArrangement::Single,
            },
            vec![Anchor::NodeVertex { node: object, vertex: 0 }, Anchor::NodeVertex { node: object, vertex: 1 }],
        );
        let id = project
            .add_dimension(DimensionDraft {
                kind: dimension.kind(),
                anchors: dimension.anchors().to_vec(),
                style: dimension.style().clone(),
                placement: dimension.placement().clone(),
                value_override: None,
            })
            .expect("create");
        let before = project.measure_dimension(project.dimension(id).expect("the dimension")).expect("measured");
        assert_eq!(before.lengths(), Some(&[millimetres(100)][..]));
        let before_object = project.world_placement(object).expect("world");
        let moved = Placement::new(DVec3::new(25.0, 0.0, 0.0), DQuat::IDENTITY).expect("moved");
        project.set_node_placement(object, moved).expect("move");
        assert_ne!(project.world_placement(object).expect("world"), before_object);
        // The object's own content is unchanged; only its placement moved.
        let after = project.measure_dimension(project.dimension(id).expect("the dimension")).expect("measured");
        assert_eq!(after.lengths(), Some(&[millimetres(100)][..]), "a rigid move keeps the size");
        let node = project.node(object).expect("node");
        let Geometry::Path(path) = node.as_object().expect("object").geometry() else {
            panic!("the object stays a path");
        };
        assert_eq!(path.segments().count(), 1, "the measured geometry is untouched");
    }

    #[test]
    fn a_moved_vertex_dimension_reports_stale_after_the_node_is_deleted() {
        let (mut project, object) = project();
        let id = project
            .add_dimension(DimensionDraft {
                kind: DimensionKind::Linear {
                    orientation: LinearOrientation::Aligned,
                    arrangement: LinearArrangement::Single,
                },
                anchors: vec![
                    Anchor::NodeVertex { node: object, vertex: 1 },
                    Anchor::Free { point: [Length::ZERO; 3] },
                ],
                style: DimensionStyle::default(),
                placement: DimensionPlacement::default(),
                value_override: None,
            })
            .expect("create");
        project.remove_node(object).expect("delete");
        let dimension = project.dimension(id).expect("the record stays");
        let error = project.measure_dimension(dimension).expect_err("the anchor is stale");
        assert!(matches!(error, DraftingError::NodeNotFound { .. }));
        assert!(error.to_diagnostic().contains("not in the document"));
    }

    #[test]
    fn radius_and_diameter_measure_a_path_circle_and_presentation_uses_the_leader_rule() {
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let circle = Path::circle([millimetres(40), millimetres(40)], millimetres(20)).expect("circle");
        assert_eq!(circle.shape(), Some(PathShape::Circle));
        let object = project
            .add_object(Id::new(1).expect("root"), "Circle", Placement::IDENTITY, Geometry::Path(circle))
            .expect("object");
        let radius = Dimension::new(
            Id::new(200).expect("id"),
            DimensionKind::Radius,
            vec![Anchor::NodeCurve { node: object, curve: 0 }],
            DimensionStyle::default(),
            DimensionPlacement::default(),
            None,
        );
        let id = project
            .add_dimension(DimensionDraft {
                kind: radius.kind(),
                anchors: radius.anchors().to_vec(),
                style: radius.style().clone(),
                placement: radius.placement().clone(),
                value_override: None,
            })
            .expect("create radius");
        let radius = project.dimension(id).expect("radius");
        assert_eq!(project.measure_dimension(radius).expect("measure").lengths(), Some(&[millimetres(20)][..]));
        let mark = project.dimension_presentation(radius).expect("presentation");
        assert!(!mark.lines.is_empty());
        assert_eq!(mark.texts[0].text, "R20");
        // A radius leader is angled and has a centre cross.
        let text_rotation = mark.texts[0].rotation;
        assert!((text_rotation - std::f64::consts::FRAC_PI_4).abs() < 1e-6);
        assert_eq!(mark.lines.len(), 5, "leader, arrow pair and centre cross pair");
    }

    #[test]
    fn text_and_leader_annotations_validate_and_present() {
        let (project, object) = project();
        let text = Annotation::new(
            Id::new(300).expect("id"),
            AnnotationKind::Text { text: "Shelf 18 mm".to_owned(), multiline: false },
            AnnotationStyle::default(),
            [millimetres(10), millimetres(20), Length::ZERO],
        );
        text.validate().expect("valid text");
        let mark = project.annotation_presentation(&text).expect("present");
        assert_eq!(mark.texts[0].text, "Shelf 18 mm");
        assert!(mark.lines.is_empty());

        let leader = Annotation::new(
            Id::new(301).expect("id"),
            AnnotationKind::LeaderNote {
                text: "Edge banded".to_owned(),
                anchor: Anchor::NodePoint { node: object, local: [Length::ZERO; 3] },
            },
            AnnotationStyle { align: TextAlign::Right, ..AnnotationStyle::default() },
            [millimetres(20), millimetres(10), Length::ZERO],
        );
        leader.validate().expect("valid leader");
        let mark = project.annotation_presentation(&leader).expect("present");
        assert_eq!(mark.texts[0].align, TextAlign::Right);
        assert_eq!(mark.lines.len(), 3, "leader line and two arrow strokes");

        let blank = Annotation::new(
            Id::new(302).expect("id"),
            AnnotationKind::Text { text: "   ".to_owned(), multiline: false },
            AnnotationStyle::default(),
            [Length::ZERO; 3],
        );
        assert!(matches!(blank.validate(), Err(DraftingError::TextLength { .. })));
    }

    #[test]
    fn a_level_linear_dimension_keeps_its_witness_grammar_and_placement_grips() {
        let (mut project, _) = project();
        let id = project
            .add_dimension(DimensionDraft {
                kind: DimensionKind::Linear {
                    orientation: LinearOrientation::Horizontal,
                    arrangement: LinearArrangement::Single,
                },
                anchors: vec![
                    Anchor::Free { point: [Length::ZERO, Length::ZERO, Length::ZERO] },
                    Anchor::Free { point: [millimetres(100), millimetres(50), Length::ZERO] },
                ],
                style: DimensionStyle { text_height: millimetres(3), ..DimensionStyle::default() },
                placement: DimensionPlacement {
                    offset: millimetres(20),
                    text_offset: millimetres(10),
                    ..DimensionPlacement::default()
                },
                value_override: None,
            })
            .expect("create dimension");
        let dimension = project.dimension(id).expect("the dimension");
        let mark = project.dimension_presentation(dimension).expect("presentation");
        assert_eq!(mark.texts.len(), 1);
        assert_eq!(mark.texts[0].text, "100", "horizontal measures dx only");
        assert!((mark.texts[0].position[1] - (20.0 + 2.4)).abs() < 1e-6, "text sits above the line");
        assert!((mark.texts[0].position[0] - 60.0).abs() < 1e-6, "text slides by its offset");
        // The dimension line is the third segment: level at the placement offset, parallel to X,
        // with one witness from each measured point and the 1.5 mm gap / 3 mm overshoot at both.
        let dim_line = mark.lines[2];
        assert!((dim_line.start[1] - 20.0).abs() < 1e-6 && (dim_line.end[1] - 20.0).abs() < 1e-6);
        assert!((dim_line.start[0] - 0.0).abs() < 1e-6 && (dim_line.end[0] - 100.0).abs() < 1e-6);
        let start_witness = mark.lines[0];
        assert!((start_witness.start[1] - 1.5).abs() < 1e-6, "the gap stays off the contour");
        assert!((start_witness.end[1] - 23.0).abs() < 1e-6, "the overshoot passes the line");
        let end_witness = mark.lines[1];
        assert!((end_witness.start[1] - 48.5).abs() < 1e-6, "a witness crosses towards its line");
        assert!((end_witness.end[1] - 17.0).abs() < 1e-6);
        // One grip on the line and one on the value text, both carrying the drag direction.
        assert_eq!(mark.handles.len(), 2);
        assert_eq!(mark.handles[0].kind, DraftingHandleKind::Offset);
        assert!((mark.handles[0].position[1] - 20.0).abs() < 1e-6);
        assert_eq!(mark.handles[1].kind, DraftingHandleKind::Text);
    }

    #[test]
    fn formatting_follows_unit_precision_and_reference_parentheses() {
        let measurement = DimensionMeasurement::Length { values: vec![millimetres(125)] };
        let style = DimensionStyle {
            precision: 1,
            unit: DimensionUnit::Centimetres,
            reference: true,
            ..DimensionStyle::default()
        };
        let linear = DimensionKind::Linear {
            orientation: LinearOrientation::Horizontal,
            arrangement: LinearArrangement::Single,
        };
        assert_eq!(format_measurement(&measurement, &style, linear), "(12.5)");
        let angle = DimensionMeasurement::Degrees { value: Degrees::from_millidegrees(32_500) };
        assert_eq!(
            format_measurement(
                &angle,
                &DimensionStyle { precision: 1, ..DimensionStyle::default() },
                DimensionKind::Angular
            ),
            "32.5°"
        );
    }
}
