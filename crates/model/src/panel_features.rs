//! Contour features on a rectangular panel: corner treatments, bowed edges and end bevels.
//!
//! A feature is document data. It describes the nominal outline and the ends cut from it, not the
//! resolved core or the banding solid. Coordinates and distances are in panel-local millimetres once
//! the geometry layer converts them; this module stores validated integer lengths and angles.

use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::{EdgeId, EdgeRef, MachiningId, Panel, PanelDimensionError, PanelError, VertexId};

/// A corner treatment applied to a nominal rectangle corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CornerFeatureKind {
    /// A circular arc tangent to the two edges that meet at the corner.
    Radius {
        /// Radius of the corner arc.
        radius: Length,
    },
    /// A straight cut across the corner.
    ///
    /// `incoming` is the setback along the edge that ends at the corner; `outgoing` is the setback
    /// along the edge that starts there. Different setbacks give a non-45-degree chamfer.
    Chamfer {
        /// Setback along the edge that ends at the corner.
        incoming: Length,
        /// Setback along the edge that starts at the corner.
        outgoing: Length,
    },
}

impl CornerFeatureKind {
    /// Validates the dimensions of the feature.
    pub fn validate(self) -> Result<(), PanelDimensionError> {
        match self {
            Self::Radius { radius } => validate_feature_dimension("corner_radius", radius),
            Self::Chamfer { incoming, outgoing } => {
                validate_feature_dimension("chamfer_incoming", incoming)?;
                validate_feature_dimension("chamfer_outgoing", outgoing)
            }
        }
    }
}

/// One corner treatment addressed by a stable outline vertex id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "CornerFeatureWire")]
pub struct CornerFeature {
    corner: VertexId,
    feature: CornerFeatureKind,
}

impl CornerFeature {
    /// Creates a corner feature with validated dimensions.
    pub fn new(corner: VertexId, feature: CornerFeatureKind) -> Result<Self, PanelDimensionError> {
        feature.validate()?;
        Ok(Self { corner, feature })
    }

    /// The nominal outline corner this feature applies to.
    pub const fn corner(self) -> VertexId {
        self.corner
    }

    /// The kind and dimensions of the treatment.
    pub const fn feature(self) -> CornerFeatureKind {
        self.feature
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CornerFeatureWire {
    corner: VertexId,
    feature: CornerFeatureKind,
}

impl TryFrom<CornerFeatureWire> for CornerFeature {
    type Error = PanelDimensionError;

    fn try_from(wire: CornerFeatureWire) -> Result<Self, Self::Error> {
        Self::new(wire.corner, wire.feature)
    }
}

/// A signed bow on one nominal edge.
///
/// A positive sagitta bows outward from the panel, a negative sagitta bows inward. The magnitude is
/// limited to half the clear edge length by the contour builder; the schema only rejects zero and
/// absurdly large values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "EdgeBowWire")]
pub struct EdgeBow {
    edge: EdgeId,
    sagitta: Length,
}

impl EdgeBow {
    /// Creates a bow with a non-zero, bounded sagitta.
    pub fn new(edge: EdgeId, sagitta: Length) -> Result<Self, PanelDimensionError> {
        if sagitta.is_zero() {
            return Err(PanelDimensionError::NonPositive { field: "bow_sagitta", value: sagitta });
        }
        let magnitude = if sagitta.is_negative() {
            let micrometres = sagitta.micrometres().checked_neg().ok_or(PanelDimensionError::TooLarge {
                field: "bow_sagitta",
                value: sagitta,
                max: Panel::MAX_LENGTH,
            })?;
            Length::from_micrometres(micrometres)
        } else {
            sagitta
        };
        validate_feature_dimension("bow_sagitta", magnitude)?;
        Ok(Self { edge, sagitta })
    }

    /// The edge this bow replaces.
    pub const fn edge(self) -> EdgeId {
        self.edge
    }

    /// The signed sagitta: positive outward, negative inward.
    pub const fn sagitta(self) -> Length {
        self.sagitta
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EdgeBowWire {
    edge: EdgeId,
    sagitta: Length,
}

impl TryFrom<EdgeBowWire> for EdgeBow {
    type Error = PanelDimensionError;

    fn try_from(wire: EdgeBowWire) -> Result<Self, Self::Error> {
        Self::new(wire.edge, wire.sagitta)
    }
}

/// The steepest end bevel this build accepts: one degree short of a square cut turned inside out.
///
/// At ninety degrees the far face's edge would run to infinity, so the cap keeps the setback
/// finite and the record meaningful. The command also refuses an angle whose setback would leave no
/// material at the far face; this constant is only the value the schema can represent.
pub const MAX_BEVEL_ANGLE: Degrees = Degrees::from_millidegrees(89_000);

/// Why an angle is not a usable end bevel.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum BevelError {
    /// The angle is zero or negative: the end stays square.
    #[error("a bevel angle must be positive; {angle} leaves the end square")]
    NotPositive {
        /// The rejected angle.
        angle: Degrees,
    },
    /// The angle is at or past the cap, where the far face has no edge left.
    #[error("a bevel angle of {angle} is too steep; it must stay below {max}")]
    TooSteep {
        /// The rejected angle.
        angle: Degrees,
        /// The steepest accepted angle.
        max: Degrees,
    },
}

/// One end bevel: a signed angle about the line of one outline edge.
///
/// The outline is the edge on face `B` (`z = 0`). The end face tilts across the thickness, so face
/// `A`'s edge is set back by `thickness * tan(angle)` towards the middle of the panel. A positive
/// angle removes material and the body never grows past its outline, which keeps the nominal size
/// its stock size; a negative angle is refused rather than unioned on (N12 chooses the reference
/// face).
///
/// The value is a topology reference plus an angle, never a plane: one angle through the edge line
/// determines the plane exactly, and the edge line supplies the rest of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "EdgeBevelWire")]
pub struct EdgeBevel {
    source: EdgeRef,
    angle: Degrees,
}

impl EdgeBevel {
    /// Creates a bevel on one outline edge with an angle inside the accepted band.
    pub fn new(source: EdgeRef, angle: Degrees) -> Result<Self, BevelError> {
        if angle <= Degrees::ZERO {
            return Err(BevelError::NotPositive { angle });
        }
        if angle >= MAX_BEVEL_ANGLE {
            return Err(BevelError::TooSteep { angle, max: MAX_BEVEL_ANGLE });
        }
        Ok(Self { source, angle })
    }

    /// The outline edge this bevel belongs to.
    pub const fn source(self) -> EdgeRef {
        self.source
    }

    /// The angle the end face tilts across the panel thickness.
    pub const fn angle(self) -> Degrees {
        self.angle
    }

    /// The same validated angle on another edge, used when a rectangle outline bakes into a ring.
    pub(crate) const fn on_source(self, source: EdgeRef) -> Self {
        Self { source, angle: self.angle }
    }

    /// How far face `A`'s edge is set back from the outline, in micrometres.
    ///
    /// Returns `None` when the product does not fit a [`Length`]; the cap on the angle keeps that
    /// out of reach for a panel-sized thickness, and the caller still reports it instead of
    /// assuming.
    pub fn setback(self, thickness: Length) -> Option<Length> {
        let millimetres = thickness.millimetres_f64() * self.angle.radians_f64().tan();
        if !millimetres.is_finite() {
            return None;
        }
        let micrometres = (millimetres * 1_000.0).round();
        if !(0.0..=i64::MAX as f64).contains(&micrometres) {
            return None;
        }
        Some(Length::from_micrometres(micrometres as i64))
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EdgeBevelWire {
    source: EdgeRef,
    angle: Degrees,
}

impl TryFrom<EdgeBevelWire> for EdgeBevel {
    type Error = BevelError;

    fn try_from(wire: EdgeBevelWire) -> Result<Self, Self::Error> {
        Self::new(wire.source, wire.angle)
    }
}

/// The largest number of profile records one panel may carry.
///
/// A rectangle has four outline edges; a contour ring can have many segments and may carry one
/// treatment per segment or one whole-contour treatment. The cap is a hostile-file bound, not a
/// geometric rule: each target is checked to exist and to be unique separately.
pub const MAX_PANEL_PROFILES: usize = 512;

/// The scale of a thickness-shift coefficient: one whole is ten thousand parts.
///
/// K3 stores the coefficient as a fraction of the panel thickness (`0.5` is the middle). The
/// document keeps whole ten-thousandths so the value is exact and stays an integer domain number;
/// floating point exists only where the geometry is evaluated.
pub const SHIFT_ONE: i32 = 10_000;

/// A thickness-shift coefficient in ten-thousandths of the panel thickness, `0..=1`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, JsonSchema)]
#[schemars(with = "i32")]
pub struct ThicknessShift(i32);

impl ThicknessShift {
    /// No shift: the treatment band sits at face `A` (`z = thickness`).
    pub const ZERO: Self = Self(0);

    /// Half the thickness: the treatment band is centred.
    pub const HALF: Self = Self(SHIFT_ONE / 2);

    /// The full thickness: the treatment band sits at face `B` (`z = 0`).
    pub const ONE: Self = Self(SHIFT_ONE);

    /// Builds a coefficient from whole ten-thousandths, `0..=10_000`.
    pub fn from_parts(parts: i32) -> Result<Self, PanelDimensionError> {
        if !(0..=SHIFT_ONE).contains(&parts) {
            return Err(PanelDimensionError::CoefficientOutOfRange {
                field: "profile_shift",
                value: parts,
                min: 0,
                max: SHIFT_ONE,
            });
        }
        Ok(Self(parts))
    }

    /// The coefficient in whole ten-thousandths.
    pub const fn parts(self) -> i32 {
        self.0
    }

    /// The coefficient as a fraction of the thickness, at the geometry boundary.
    pub fn fraction(self) -> f64 {
        f64::from(self.0) / f64::from(SHIFT_ONE)
    }
}

impl serde::Serialize for ThicknessShift {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i32(self.0)
    }
}

impl<'de> serde::Deserialize<'de> for ThicknessShift {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let parts = i32::deserialize(deserializer)?;
        Self::from_parts(parts).map_err(serde::de::Error::custom)
    }
}

/// The finish section a K3 end treatment is included in.
///
/// K3 numbers the sections 1..=12: the four ends, the two faces, the four corners and the two
/// additions. The document keeps the section as a typed reference so a K3 import and an export
/// state the same word; this build draws no finishes yet, so the record only carries it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FinishSection {
    /// Side E, the end at `Y+` (K3 section 1).
    EdgeE,
    /// Side D, the end at `Y-` (2).
    EdgeD,
    /// Side C, the end at `X+` (3).
    EdgeC,
    /// Side B, the end at `X-` (4).
    EdgeB,
    /// Large face A, `Z+` (5).
    FaceA,
    /// Large face F, `Z-` (6).
    FaceF,
    /// Corner 1 (7).
    Corner1,
    /// Corner 2 (8).
    Corner2,
    /// Corner 3 (9).
    Corner3,
    /// Corner 4 (10).
    Corner4,
    /// Addition 1 (11).
    Addition1,
    /// Addition 2 (12).
    Addition2,
}

impl FinishSection {
    /// Every section, in K3's own order.
    pub const ALL: &'static [Self] = &[
        Self::EdgeE,
        Self::EdgeD,
        Self::EdgeC,
        Self::EdgeB,
        Self::FaceA,
        Self::FaceF,
        Self::Corner1,
        Self::Corner2,
        Self::Corner3,
        Self::Corner4,
        Self::Addition1,
        Self::Addition2,
    ];

    /// The section a K3 number names, or `None` for a number outside `1..=12`.
    pub const fn from_k3_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::EdgeE),
            2 => Some(Self::EdgeD),
            3 => Some(Self::EdgeC),
            4 => Some(Self::EdgeB),
            5 => Some(Self::FaceA),
            6 => Some(Self::FaceF),
            7 => Some(Self::Corner1),
            8 => Some(Self::Corner2),
            9 => Some(Self::Corner3),
            10 => Some(Self::Corner4),
            11 => Some(Self::Addition1),
            12 => Some(Self::Addition2),
            _ => None,
        }
    }

    /// The stable English spelling of the section, matching its serialized tag.
    pub const fn slug(self) -> &'static str {
        match self {
            Self::EdgeE => "edge_e",
            Self::EdgeD => "edge_d",
            Self::EdgeC => "edge_c",
            Self::EdgeB => "edge_b",
            Self::FaceA => "face_a",
            Self::FaceF => "face_f",
            Self::Corner1 => "corner1",
            Self::Corner2 => "corner2",
            Self::Corner3 => "corner3",
            Self::Corner4 => "corner4",
            Self::Addition1 => "addition1",
            Self::Addition2 => "addition2",
        }
    }

    /// The K3 number of the section.
    pub const fn k3_code(self) -> u8 {
        match self {
            Self::EdgeE => 1,
            Self::EdgeD => 2,
            Self::EdgeC => 3,
            Self::EdgeB => 4,
            Self::FaceA => 5,
            Self::FaceF => 6,
            Self::Corner1 => 7,
            Self::Corner2 => 8,
            Self::Corner3 => 9,
            Self::Corner4 => 10,
            Self::Addition1 => 11,
            Self::Addition2 => 12,
        }
    }
}

/// What a profile is attached to: one outline edge, the whole main contour or a cutout contour.
///
/// K3 attaches an end treatment to the main contour (`contour 1`), an insert contour (`> 1`, our
/// cutout) and one end or the whole contour of that target. An outgrowth target the document does
/// not model is refused before a record is made, never stored as a foreign number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProfileTarget {
    /// One outline edge or ring segment.
    Edge {
        /// The outline edge the profile follows.
        source: EdgeRef,
    },
    /// The whole main contour of the panel.
    WholeContour,
    /// The whole contour of one cutout (K3's insert contour).
    Cutout {
        /// The cutout machining record whose contour is profiled.
        machining: MachiningId,
    },
}

impl ProfileTarget {
    /// The outline edge this target names, when it names one edge.
    pub const fn edge(self) -> Option<EdgeRef> {
        match self {
            Self::Edge { source } => Some(source),
            Self::WholeContour | Self::Cutout { .. } => None,
        }
    }

    /// The cutout this target names, when it names one.
    pub const fn cutout(self) -> Option<MachiningId> {
        match self {
            Self::Cutout { machining } => Some(machining),
            Self::Edge { .. } | Self::WholeContour => None,
        }
    }
}

impl std::fmt::Display for ProfileTarget {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Edge { source } => source.fmt(formatter),
            Self::WholeContour => formatter.write_str("the whole contour"),
            Self::Cutout { machining } => write!(formatter, "cutout {machining}"),
        }
    }
}

/// The section cut across one outline edge, across the panel thickness.
///
/// An end profile removes material from the edge's cross-section without changing the nominal
/// rectangle or its outline; the body keeps the same length, width and thickness. A roundover has a
/// top radius on the face `A` side of its band and a bottom radius on the face `B` side; either may
/// be zero, at least one is positive, and their sum is at most the panel thickness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EdgeProfileKind {
    /// Circular arcs on the face-`A` and face-`B` corners of the treatment band.
    Roundover {
        /// Radius of the arc at the face `A` end of the band, in document length units.
        top_radius: Length,
        /// Radius of the arc at the face `B` end of the band, in document length units.
        bottom_radius: Length,
    },
}

impl EdgeProfileKind {
    /// Checks the dimensions the record itself owns; the thickness limit is a project rule.
    pub fn validate(self) -> Result<(), PanelDimensionError> {
        match self {
            Self::Roundover { top_radius, bottom_radius } => {
                validate_optional_dimension("profile_top_radius", top_radius)?;
                validate_optional_dimension("profile_bottom_radius", bottom_radius)?;
                if top_radius.is_zero() && bottom_radius.is_zero() {
                    return Err(PanelDimensionError::NonPositive { field: "profile_radius", value: Length::ZERO });
                }
                Ok(())
            }
        }
    }

    /// The radius at the face `A` end of the band.
    pub const fn top_radius(self) -> Length {
        match self {
            Self::Roundover { top_radius, .. } => top_radius,
        }
    }

    /// The radius at the face `B` end of the band.
    pub const fn bottom_radius(self) -> Length {
        match self {
            Self::Roundover { bottom_radius, .. } => bottom_radius,
        }
    }

    /// Both radii together, or `None` when their sum does not fit a length.
    pub fn total_radius(self) -> Option<Length> {
        match self {
            Self::Roundover { top_radius, bottom_radius } => top_radius.checked_add(bottom_radius),
        }
    }
}

/// One end profile: the K3 end treatment record, attached to an edge, the whole contour or a cutout.
///
/// The record carries the full K3 roundover section: the face-`A` and face-`B` radii, the thickness
/// shift coefficient, a signed start offset and length along the edge (zero length reaches the end;
/// a negative offset or length measures from the end), an optional finish section and the target
/// contour. The nominal outline, size and thickness never change. A record on a contour ring or a
/// cutout round-trips and is exported; the evaluator cuts the main contour of a rectangle and ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "EdgeProfileWire")]
pub struct EdgeProfile {
    target: ProfileTarget,
    kind: EdgeProfileKind,
    shift: ThicknessShift,
    offset: Length,
    length: Length,
    finish: Option<FinishSection>,
}

impl EdgeProfile {
    /// Creates a profile on one target with the record's own dimensions checked.
    pub fn new(target: ProfileTarget, kind: EdgeProfileKind) -> Result<Self, PanelDimensionError> {
        kind.validate()?;
        let shift = canonical_shift(kind, ThicknessShift::ZERO);
        Ok(Self { target, kind, shift, offset: Length::ZERO, length: Length::ZERO, finish: None })
    }

    /// Creates a face-`A` roundover of `radius` on one outline edge.
    pub fn roundover(source: EdgeRef, radius: Length) -> Result<Self, PanelDimensionError> {
        Self::new(
            ProfileTarget::Edge { source },
            EdgeProfileKind::Roundover { top_radius: radius, bottom_radius: Length::ZERO },
        )
    }

    /// Creates a postform roundover with `top` at face `A` and `bottom` at face `B`.
    pub fn postform(
        target: ProfileTarget,
        top: Length,
        bottom: Length,
        shift: ThicknessShift,
    ) -> Result<Self, PanelDimensionError> {
        let kind = EdgeProfileKind::Roundover { top_radius: top, bottom_radius: bottom };
        let mut profile = Self::new(target, kind)?;
        profile.shift = canonical_shift(kind, shift);
        Ok(profile)
    }

    /// The same record with its start offset and length along the edge replaced.
    pub fn with_span(mut self, offset: Length, length: Length) -> Result<Self, PanelDimensionError> {
        validate_span_dimension("profile_offset", offset)?;
        validate_span_dimension("profile_length", length)?;
        self.offset = offset;
        self.length = length;
        Ok(self)
    }

    /// The same record included in `finish`.
    pub const fn with_finish(mut self, finish: FinishSection) -> Self {
        self.finish = Some(finish);
        self
    }

    /// The same validated record on another edge target, used when a rectangle bakes into a ring.
    pub(crate) fn on_source(self, source: EdgeRef) -> Self {
        Self { target: ProfileTarget::Edge { source }, ..self }
    }

    /// The same record with its finish section cleared.
    pub const fn without_finish(mut self) -> Self {
        self.finish = None;
        self
    }

    /// The same record with its thickness shift coefficient replaced.
    ///
    /// A single-radius record always sits on its own face: a bottom-only radius on face `B`
    /// (`shift = ONE`) and a top-only radius on face `A` (`shift = ZERO`). The coefficient is
    /// therefore normalized here, so a command, the UI and an older file cannot store an
    /// inconsistent combination that builds its band on the wrong face (X176, owner Q1). A record
    /// with both radii keeps the requested shift.
    pub fn with_shift(mut self, shift: ThicknessShift) -> Self {
        self.shift = canonical_shift(self.kind, shift);
        self
    }

    /// What the profile is attached to.
    pub const fn target(self) -> ProfileTarget {
        self.target
    }

    /// The outline edge this profile follows, when its target is one edge.
    pub const fn source(self) -> Option<EdgeRef> {
        self.target.edge()
    }

    /// The kind and dimensions of the profile.
    pub const fn kind(self) -> EdgeProfileKind {
        self.kind
    }

    /// The radius at the face `A` end of the band.
    pub const fn top_radius(self) -> Length {
        self.kind.top_radius()
    }

    /// The radius at the face `B` end of the band.
    pub const fn bottom_radius(self) -> Length {
        self.kind.bottom_radius()
    }

    /// Both radii together, or `None` when their sum does not fit a length.
    pub fn total_radius(self) -> Option<Length> {
        self.kind.total_radius()
    }

    /// The thickness-shift coefficient.
    pub const fn shift(self) -> ThicknessShift {
        self.shift
    }

    /// The signed start offset along the edge; negative measures from the end.
    pub const fn offset(self) -> Length {
        self.offset
    }

    /// The signed treatment length; zero reaches the end, negative measures from the end.
    pub const fn length(self) -> Length {
        self.length
    }

    /// The finish section the treatment is included in, when it names one.
    pub const fn finish(self) -> Option<FinishSection> {
        self.finish
    }

    /// Whether the treatment covers only part of its edge.
    pub const fn is_partial(self) -> bool {
        !self.offset.is_zero() || !self.length.is_zero()
    }

    /// The treatment span along an edge of `edge_length` as `[start, end]`, in document lengths.
    ///
    /// K3's convention: a negative offset starts that far from the end, a zero length runs to the
    /// edge's end, and a negative length ends that far before the end. A span that leaves the edge,
    /// collapses to nothing or reverses is refused.
    pub fn span_along(self, edge_length: Length) -> Result<(Length, Length), ProfileSpanError> {
        let edge = i128::from(edge_length.micrometres());
        if edge <= 0 {
            return Err(ProfileSpanError::Empty { edge: edge_length });
        }
        let offset = i128::from(self.offset.micrometres());
        let length = i128::from(self.length.micrometres());
        let start = if offset >= 0 { offset } else { edge + offset };
        let end = if length == 0 {
            edge
        } else if length > 0 {
            start.checked_add(length).ok_or(ProfileSpanError::OutOfRange { edge: edge_length })?
        } else {
            edge.checked_add(length).ok_or(ProfileSpanError::OutOfRange { edge: edge_length })?
        };
        if start < 0 || end > edge || end <= start {
            return Err(ProfileSpanError::OutOfRange { edge: edge_length });
        }
        let to_length = |value: i128| -> Result<Length, ProfileSpanError> {
            let value = i64::try_from(value).map_err(|_| ProfileSpanError::OutOfRange { edge: edge_length })?;
            Ok(Length::from_micrometres(value))
        };
        Ok((to_length(start)?, to_length(end)?))
    }
}

/// The thickness shift a profile's radii allow.
///
/// A bottom-only radius rounds face `B`, a top-only radius face `A`; when both radii are present
/// the band sits where the requested shift puts it. Normalizing at the record boundary keeps every
/// path (UI, command, import and an older file) from storing a band on the wrong face.
fn canonical_shift(kind: EdgeProfileKind, shift: ThicknessShift) -> ThicknessShift {
    let top = !kind.top_radius().is_zero();
    let bottom = !kind.bottom_radius().is_zero();
    match (top, bottom) {
        (true, false) => ThicknessShift::ZERO,
        (false, true) => ThicknessShift::ONE,
        _ => shift,
    }
}

/// Why a profile's partial span does not fit its edge.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum ProfileSpanError {
    /// The edge has no length to profile.
    #[error("edge of length {edge} has nothing to profile")]
    Empty {
        /// The edge length.
        edge: Length,
    },
    /// The requested span leaves the edge, is empty or runs backwards.
    #[error("profile span does not fit an edge of {edge}")]
    OutOfRange {
        /// The edge length the span was measured against.
        edge: Length,
    },
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct EdgeProfileWire {
    target: ProfileTarget,
    kind: EdgeProfileKind,
    #[serde(default)]
    shift: ThicknessShift,
    #[serde(default)]
    offset: Length,
    #[serde(default)]
    length: Length,
    #[serde(default)]
    finish: Option<FinishSection>,
}

impl TryFrom<EdgeProfileWire> for EdgeProfile {
    type Error = PanelDimensionError;

    fn try_from(wire: EdgeProfileWire) -> Result<Self, Self::Error> {
        let mut profile = Self::new(wire.target, wire.kind)?.with_shift(wire.shift);
        profile.offset = wire.offset;
        profile.length = wire.length;
        validate_span_dimension("profile_offset", wire.offset)?;
        validate_span_dimension("profile_length", wire.length)?;
        profile.finish = wire.finish;
        Ok(profile)
    }
}

/// Largest trim one end of a panel may carry, either way: one metre, the document's ceiling.
///
/// A trim is signed, so the cap is on its magnitude; the panel's own size check refuses a trim that
/// would leave no board.
pub const MAX_TRIM: Length = Length::from_micrometres(1_000_000);

/// Why a trim is not a number an end of a board may carry.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
pub enum TrimError {
    /// The trim lies outside the band a document length can hold.
    #[error("an end trim of {trim} is outside the {max} a panel end takes")]
    TooLarge {
        /// The rejected trim.
        trim: Length,
        /// The largest accepted magnitude.
        max: Length,
    },
}

/// The four end trims of a panel outline: the workshop's «подрезка торца».
///
/// One signed number per nominal edge, in the edge numbering the card and `EdgeId` already use:
/// edge 1 the end at zero width, 2 the end at the full length, 3 the end at the full width and 4 the
/// end at zero length. A **positive** trim cuts that end in, a **negative** one lets the board out
/// past its size — which is how an overlay front gets its lap over the frame (ADR 0240).
///
/// The number belongs to the end and never accumulates: a command moves the end by the difference
/// between the number asked and the number stored, so typing the same number twice moves nothing and
/// the first number puts the end back where it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "PanelTrimsWire")]
pub struct PanelTrims {
    bottom: Length,
    right: Length,
    top: Length,
    left: Length,
}

impl PanelTrims {
    /// No end trimmed: the board is the size it says it is.
    pub const ZERO: Self = Self { bottom: Length::ZERO, right: Length::ZERO, top: Length::ZERO, left: Length::ZERO };

    /// The four trims in edge order, edge 1 first.
    pub fn new(bottom: Length, right: Length, top: Length, left: Length) -> Result<Self, TrimError> {
        let trims = Self { bottom, right, top, left };
        trims.validate()?;
        Ok(trims)
    }

    /// The trim on one outline edge, or zero for an edge a nominal outline does not have.
    pub const fn get(self, edge: EdgeId) -> Length {
        match edge.get() {
            1 => self.bottom,
            2 => self.right,
            3 => self.top,
            4 => self.left,
            _ => Length::ZERO,
        }
    }

    /// The same trims with one end replaced.
    pub fn with(self, edge: EdgeId, trim: Length) -> Result<Self, TrimError> {
        let mut trims = self;
        match edge.get() {
            1 => trims.bottom = trim,
            2 => trims.right = trim,
            3 => trims.top = trim,
            4 => trims.left = trim,
            _ => {
                return Err(TrimError::TooLarge { trim, max: MAX_TRIM });
            }
        }
        trims.validate()?;
        Ok(trims)
    }

    /// Whether every end is untrimmed, which is what an ordinary board answers.
    pub const fn is_zero(&self) -> bool {
        self.bottom.is_zero() && self.right.is_zero() && self.top.is_zero() && self.left.is_zero()
    }

    /// The four trims in edge order, edge 1 first.
    pub const fn as_array(self) -> [Length; 4] {
        [self.bottom, self.right, self.top, self.left]
    }

    fn validate(self) -> Result<(), TrimError> {
        for trim in [self.bottom, self.right, self.top, self.left] {
            let magnitude = trim.micrometres().checked_abs().ok_or(TrimError::TooLarge { trim, max: MAX_TRIM })?;
            if magnitude > MAX_TRIM.micrometres() {
                return Err(TrimError::TooLarge { trim, max: MAX_TRIM });
            }
        }
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PanelTrimsWire {
    bottom: Length,
    right: Length,
    top: Length,
    left: Length,
}

impl TryFrom<PanelTrimsWire> for PanelTrims {
    type Error = TrimError;

    fn try_from(wire: PanelTrimsWire) -> Result<Self, Self::Error> {
        Self::new(wire.bottom, wire.right, wire.top, wire.left)
    }
}

fn validate_feature_dimension(field: &'static str, value: Length) -> Result<(), PanelDimensionError> {
    if !value.is_positive() {
        return Err(PanelDimensionError::NonPositive { field, value });
    }
    if value > Panel::MAX_LENGTH {
        return Err(PanelDimensionError::TooLarge { field, value, max: Panel::MAX_LENGTH });
    }
    Ok(())
}

fn validate_optional_dimension(field: &'static str, value: Length) -> Result<(), PanelDimensionError> {
    if value.is_zero() {
        return Ok(());
    }
    validate_feature_dimension(field, value)
}

fn validate_span_dimension(field: &'static str, value: Length) -> Result<(), PanelDimensionError> {
    let magnitude = value.micrometres().unsigned_abs();
    let max = Panel::MAX_LENGTH.micrometres().unsigned_abs();
    if magnitude > max {
        return Err(PanelDimensionError::TooLarge { field, value, max: Panel::MAX_LENGTH });
    }
    Ok(())
}

pub(crate) fn validate_contour_features(features: &[CornerFeature], bows: &[EdgeBow]) -> Result<(), PanelError> {
    let mut corners = HashSet::new();
    for feature in features {
        let corner = feature.corner();
        if !(1..=4).contains(&corner.get()) {
            return Err(PanelError::UnsupportedCornerFeature { corner });
        }
        if !corners.insert(corner.get()) {
            return Err(PanelError::DuplicateCornerFeature { corner });
        }
    }
    let mut edges = HashSet::new();
    for bow in bows {
        let edge = bow.edge();
        if !(1..=4).contains(&edge.get()) {
            return Err(PanelError::UnsupportedEdgeBow { edge });
        }
        if !edges.insert(edge.get()) {
            return Err(PanelError::DuplicateEdgeBow { edge });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use crate::testing::millimetres;

    use super::*;
    use crate::panel::PanelWire;
    use crate::{RectCorner, RectEdge};
    use serde_json::json;

    #[test]
    fn corner_features_round_trip_and_validate() {
        let radius =
            CornerFeature::new(RectCorner::BottomRight.id(), CornerFeatureKind::Radius { radius: millimetres(12) })
                .expect("radius");
        let text = serde_json::to_string(&radius).expect("serialize");
        assert_eq!(serde_json::from_str::<CornerFeature>(&text).expect("deserialize"), radius);

        let chamfer = CornerFeature::new(
            RectCorner::TopLeft.id(),
            CornerFeatureKind::Chamfer { incoming: millimetres(8), outgoing: millimetres(15) },
        )
        .expect("chamfer");
        assert_eq!(
            chamfer.feature(),
            CornerFeatureKind::Chamfer { incoming: millimetres(8), outgoing: millimetres(15) }
        );

        assert!(matches!(
            CornerFeature::new(RectCorner::BottomLeft.id(), CornerFeatureKind::Radius { radius: Length::ZERO }),
            Err(PanelDimensionError::NonPositive { field: "corner_radius", .. })
        ));
        assert!(matches!(
            CornerFeature::new(
                RectCorner::BottomLeft.id(),
                CornerFeatureKind::Chamfer { incoming: Length::ZERO, outgoing: millimetres(10) }
            ),
            Err(PanelDimensionError::NonPositive { field: "chamfer_incoming", .. })
        ));
    }

    #[test]
    fn feature_json_rejects_unknown_fields_and_zero_lengths() {
        let unknown = json!({
            "corner": 1,
            "feature": {"kind": "radius", "radius": 10, "extra": 1}
        });
        assert!(serde_json::from_value::<CornerFeature>(unknown).is_err());

        let zero = json!({
            "corner": 1,
            "feature": {"kind": "radius", "radius": 0}
        });
        assert!(serde_json::from_value::<CornerFeature>(zero).is_err());
    }

    #[test]
    fn bows_round_trip_with_both_signs() {
        let outward = EdgeBow::new(RectEdge::Bottom.id(), millimetres(6)).expect("outward bow");
        let inward = EdgeBow::new(RectEdge::Right.id(), millimetres(-4)).expect("inward bow");
        assert_eq!(outward.sagitta(), millimetres(6));
        assert_eq!(inward.sagitta(), millimetres(-4));

        for bow in [outward, inward] {
            let text = serde_json::to_string(&bow).expect("serialize");
            assert_eq!(serde_json::from_str::<EdgeBow>(&text).expect("deserialize"), bow);
        }

        assert!(matches!(
            EdgeBow::new(RectEdge::Left.id(), Length::ZERO),
            Err(PanelDimensionError::NonPositive { field: "bow_sagitta", .. })
        ));
        assert!(serde_json::from_value::<EdgeBow>(json!({"edge": 1, "sagitta": 0})).is_err());
        assert!(serde_json::from_value::<EdgeBow>(json!({"edge": 1, "sagitta": 10, "extra": 1})).is_err());
    }

    #[test]
    fn an_end_bevel_carries_a_bounded_angle_and_round_trips() {
        let source = EdgeRef::Rect { edge: RectEdge::Right.id() };
        let bevel = EdgeBevel::new(source, Degrees::from_millidegrees(45_000)).expect("a 45 degree bevel");
        assert_eq!(bevel.source(), source);
        assert_eq!(bevel.angle(), Degrees::from_millidegrees(45_000));

        let text = serde_json::to_string(&bevel).expect("serialize");
        assert_eq!(serde_json::from_str::<EdgeBevel>(&text).expect("deserialize"), bevel);
        assert!(text.contains("\"angle\":45000"), "the angle is millidegrees: {text}");

        // The setback is the thickness times the tangent, rounded to the micrometre.
        assert_eq!(bevel.setback(millimetres(18)), Some(millimetres(18)));
        let shallow = EdgeBevel::new(source, Degrees::from_millidegrees(26_565)).expect("a shallow bevel");
        assert_eq!(shallow.setback(millimetres(20)), Some(millimetres(10)));

        for refused in [Degrees::ZERO, Degrees::from_millidegrees(-10_000)] {
            assert_eq!(EdgeBevel::new(source, refused), Err(BevelError::NotPositive { angle: refused }));
        }
        for steep in [MAX_BEVEL_ANGLE, Degrees::from_millidegrees(90_000)] {
            assert_eq!(EdgeBevel::new(source, steep), Err(BevelError::TooSteep { angle: steep, max: MAX_BEVEL_ANGLE }));
        }
        assert!(EdgeBevel::new(source, Degrees::from_millidegrees(88_999)).is_ok(), "just under the cap");

        assert!(
            serde_json::from_value::<EdgeBevel>(json!({
                "source": {"kind": "rect", "edge": 1},
                "angle": 89_000
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<EdgeBevel>(json!({
                "source": {"kind": "rect", "edge": 1},
                "angle": 45_000,
                "extra": 1
            }))
            .is_err()
        );
    }

    #[test]
    fn panel_load_rejects_duplicate_and_out_of_range_contour_features() {
        let base = |corner_features: serde_json::Value, edge_bows: serde_json::Value| {
            serde_json::json!({
                "id": 2,
                "name": "Panel",
                "kind": "shelf",
                "nominal_size": {"length": 700000, "width": 500000},
                "placement": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0]},
                "last_known_thickness": 18000,
                "outline": {"kind": "rect", "corner_features": corner_features, "edge_bows": edge_bows},
                "trims": {"bottom": 0, "right": 0, "top": 0, "left": 0},
            })
        };

        let duplicate = base(
            serde_json::json!([
                {"corner": 1, "feature": {"kind": "radius", "radius": 10000}},
                {"corner": 1, "feature": {"kind": "chamfer", "incoming": 10000, "outgoing": 20000}}
            ]),
            serde_json::json!([]),
        );
        let duplicate: PanelWire = serde_json::from_value(duplicate).expect("panel wire");
        assert_eq!(
            Panel::try_from(duplicate),
            Err(PanelError::DuplicateCornerFeature { corner: RectCorner::BottomLeft.id() })
        );

        let unsupported = base(
            serde_json::json!([{"corner": 5, "feature": {"kind": "radius", "radius": 10000}}]),
            serde_json::json!([]),
        );
        let unsupported: PanelWire = serde_json::from_value(unsupported).expect("panel wire");
        assert_eq!(
            Panel::try_from(unsupported),
            Err(PanelError::UnsupportedCornerFeature { corner: VertexId::new(5).expect("corner") })
        );

        let bad_bow = base(
            serde_json::json!([]),
            serde_json::json!([{"edge": 1, "sagitta": 1000}, {"edge": 1, "sagitta": 2000}]),
        );
        let bad_bow: PanelWire = serde_json::from_value(bad_bow).expect("panel wire");
        assert_eq!(Panel::try_from(bad_bow), Err(PanelError::DuplicateEdgeBow { edge: RectEdge::Bottom.id() }));
    }
    #[test]
    fn an_edge_profile_round_trips_and_requires_a_positive_radius() {
        use crate::FinishSection;
        let source = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let profile = EdgeProfile::roundover(source, millimetres(3)).expect("a positive roundover");
        assert_eq!(profile.source(), Some(source));
        assert_eq!(profile.top_radius(), millimetres(3));
        assert_eq!(profile.bottom_radius(), Length::ZERO);
        let text = serde_json::to_string(&profile).expect("serializes");
        assert_eq!(serde_json::from_str::<EdgeProfile>(&text).expect("deserializes"), profile);
        assert!(EdgeProfile::roundover(source, Length::ZERO).is_err());
        let postform = EdgeProfile::postform(
            crate::ProfileTarget::Edge { source },
            millimetres(6),
            millimetres(2),
            ThicknessShift::from_parts(2_500).expect("a quarter shift"),
        )
        .expect("a postform")
        .with_span(millimetres(-20), millimetres(-10))
        .expect("a span")
        .with_finish(FinishSection::FaceA);
        assert_eq!(postform.top_radius(), millimetres(6));
        assert_eq!(postform.bottom_radius(), millimetres(2));
        assert_eq!(postform.shift().parts(), 2_500);
        assert_eq!(postform.offset(), millimetres(-20));
        assert_eq!(postform.length(), millimetres(-10));
        assert_eq!(postform.finish(), Some(FinishSection::FaceA));
        let text = serde_json::to_string(&postform).expect("serializes");
        assert_eq!(serde_json::from_str::<EdgeProfile>(&text).expect("deserializes"), postform);
        assert_eq!(FinishSection::FaceA.k3_code(), 5);
        assert_eq!(FinishSection::from_k3_code(5), Some(FinishSection::FaceA));
        assert_eq!(FinishSection::from_k3_code(0), None);
        assert!(
            serde_json::from_str::<EdgeProfile>(
                r#"{"target":{"kind":"edge","source":{"kind":"rect","edge":1}},"kind":{"kind":"roundover","top_radius":0,"bottom_radius":0}}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<EdgeProfile>(
                r#"{"target":{"kind":"edge","source":{"kind":"rect","edge":1}},"kind":{"kind":"roundover","top_radius":1000,"bottom_radius":0},"shift":10001}"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<EdgeProfile>(
                r#"{"target":{"kind":"edge","source":{"kind":"rect","edge":1}},"kind":{"kind":"bullnose","radius":1000}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn a_single_radius_profile_normalizes_its_shift_to_its_own_face() {
        let target = crate::ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } };
        for requested in [ThicknessShift::ZERO, ThicknessShift::HALF, ThicknessShift::ONE] {
            let bottom = EdgeProfile::postform(target, Length::ZERO, millimetres(3), requested).expect("bottom");
            assert_eq!(bottom.shift(), ThicknessShift::ONE, "a bottom-only radius sits on face B");
            let top = EdgeProfile::postform(target, millimetres(3), Length::ZERO, requested).expect("top");
            assert_eq!(top.shift(), ThicknessShift::ZERO, "a top-only radius sits on face A");
        }
        let both =
            EdgeProfile::postform(target, millimetres(3), millimetres(2), ThicknessShift::HALF).expect("both radii");
        assert_eq!(both.shift(), ThicknessShift::HALF, "both radii keep the chosen shift");
        let healed: EdgeProfile = serde_json::from_str(
            r#"{"target":{"kind":"edge","source":{"kind":"rect","edge":1}},"kind":{"kind":"roundover","top_radius":0,"bottom_radius":3000},"shift":0}"#,
        )
        .expect("an older bottom-only record deserializes");
        assert_eq!(healed.shift(), ThicknessShift::ONE, "an older inconsistent record heals to face B");
    }
}
