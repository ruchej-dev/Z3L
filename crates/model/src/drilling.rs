//! A drilling segment: one hole a person places by hand, stored the way K3 draws it.
//!
//! K3 has no hole that stands alone. The maker draws a **segment** whose first point is the hole's
//! centre and sets the drilling's numbers on it, and the axis is the segment's direction; the card
//! holds two bores — a **main** one and a **response** one — and a bore whose length is left out
//! takes the crossed panel's own thickness (`docs/domain/k3-file.md` › Drilling as K3 authors it,
//! ADR 0272, ADR 0274). This module is the document's value for one such segment, and it stores
//! numbers and a frame only: the hole itself is derived (ADR 0150) and never written down.
//!
//! A [`DrillingSegment`] is a placed node. Its origin is the *position point* — the start both bores
//! are measured from, K3's «начало линейки сверловки» — and its local `+Z` is the axis, so the axis
//! needs no field of its own: a placement is the document's one way to store a rigid frame (ADR
//! 0024, ADR 0272). The bores are named by their **role**, as a shop names them: the **main** bore
//! (the `far` field of the file) runs forward along the line and takes the first panel the axis
//! meets, and the **response** bore (the `near` field) runs backwards from the same start into the
//! first panel behind it (ADR 0274). The arrow the maker draws is therefore the fact both the card
//! and the derivation read, and neither can disagree with it.
//!
//! When the numbers came from one of the workshop's blanks, the segment keeps the blank's label
//! beside them (O38): the numbers are what the shop drills, and the label is what a report can still
//! name after the standards lost the preset.
//!
//! Neither bore is required and both being absent is: a person drilling a single hole through a
//! board authors one bore, and one who passes a board without drilling it authors the far one
//! alone. A [`BoreDepth::Through`] states no number, because the depth of a bore the panel itself
//! bounds is that panel's thickness, and a 16 mm shelf and an 18 mm side on one axis must drill
//! their own depths.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::Length;

use crate::{BlankId, Id, PivotLocal, Placement, Properties, PropertyError, PropertyValue};

/// The widest bore a segment may name: 100 mm.
///
/// A shop's drills run to a few tens of millimetres; a bore wider than this is a cutout or a
/// hostile number, and the geometry derives its own refusal for a bore wider than the material it
/// crosses.
pub const MAX_BORE_DIAMETER: Length = Length::from_micrometres(100_000);

/// The longest line a segment may name: one metre.
///
/// A line is the bore's own length today — it is born as long as the main bore is deep — so the cap
/// is the bore's; a line that later carries a row of holes of its own gets its own number.
pub const MAX_LINE_LENGTH: Length = Length::from_micrometres(1_000_000);

/// The deepest bore a segment may name: one metre.
///
/// A blind bore longer than the material it crosses is refused where it is authored, naming both
/// numbers; this cap only keeps a file's number inside the document's own range.
pub const MAX_BORE_DEPTH: Length = Length::from_micrometres(1_000_000);

/// How far one bore travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BoreDepth {
    /// A blind bore: the distance the drill travels, measured from the material it enters.
    Blind(Length),
    /// The crossed panel's own thickness: the bore leaves the material it meets.
    ///
    /// The number is never stored, so one segment drilling a 16 mm shelf and an 18 mm side drills
    /// the depth each panel has, and the author types nothing (ADR 0272).
    Through,
}

impl BoreDepth {
    /// Whether the bore is bounded by the material it crosses rather than by a number.
    pub const fn is_through(self) -> bool {
        matches!(self, Self::Through)
    }

    /// The blind depth, or `None` for a through bore.
    pub const fn blind(self) -> Option<Length> {
        match self {
            Self::Blind(depth) => Some(depth),
            Self::Through => None,
        }
    }
}

/// Serialized form of [`Bore`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct BoreWire {
    diameter: Length,
    depth: BoreDepth,
}

/// One bore of a drilling segment: its diameter and how far it travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(try_from = "BoreWire")]
pub struct Bore {
    diameter: Length,
    depth: BoreDepth,
}

impl Bore {
    /// Validates a bore: a positive diameter no wider than [`MAX_BORE_DIAMETER`], and a positive
    /// blind depth no deeper than [`MAX_BORE_DEPTH`].
    pub fn new(diameter: Length, depth: BoreDepth) -> Result<Self, DrillingError> {
        if !diameter.is_positive() {
            return Err(DrillingError::NonPositiveDiameter { diameter });
        }
        if diameter.micrometres() > MAX_BORE_DIAMETER.micrometres() {
            return Err(DrillingError::DiameterTooLarge { diameter, max: MAX_BORE_DIAMETER });
        }
        if let Some(blind) = depth.blind() {
            if !blind.is_positive() {
                return Err(DrillingError::NonPositiveDepth { depth: blind });
            }
            if blind.micrometres() > MAX_BORE_DEPTH.micrometres() {
                return Err(DrillingError::DepthTooDeep { depth: blind, max: MAX_BORE_DEPTH });
            }
        }
        Ok(Self { diameter, depth })
    }

    /// A bore that leaves the material it crosses.
    pub fn through(diameter: Length) -> Result<Self, DrillingError> {
        Self::new(diameter, BoreDepth::Through)
    }

    /// The bore's diameter.
    pub const fn diameter(self) -> Length {
        self.diameter
    }

    /// How far the bore travels from the material it enters.
    pub const fn depth(self) -> BoreDepth {
        self.depth
    }
}

impl TryFrom<BoreWire> for Bore {
    type Error = DrillingError;

    fn try_from(wire: BoreWire) -> Result<Self, Self::Error> {
        Self::new(wire.diameter, wire.depth)
    }
}

/// Serialized form of [`DrillingSegment`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DrillingSegmentWire {
    id: Id,
    name: String,
    placement: Placement,
    #[serde(default)]
    pivot_local: PivotLocal,
    #[serde(default)]
    properties: Properties,
    /// The response bore: the panel the line starts in.
    #[serde(default)]
    near: Option<Bore>,
    /// The main bore: the first panel the axis meets ahead of the start.
    #[serde(default)]
    far: Option<Bore>,
    /// How long the line is drawn, in millimetres from the position point.
    length: Length,
    /// Whether the machining is applied: a line with this off exists and drills nothing.
    drilled: bool,
    #[serde(default)]
    blank: Option<BlankId>,
}

/// What a drilling line is authored with: the two bores it names, its own length and whether the
/// machining is applied.
///
/// The four travel together because they are one answer to "what does this line drill": a caller that
/// handed them as four parameters would reach the eighth argument the moment a fifth is needed
/// (AGENTS §1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrillingSpec {
    /// The response bore: the panel the line starts in.
    pub near: Option<Bore>,
    /// The main bore: the first panel the axis meets ahead of the start.
    pub far: Option<Bore>,
    /// How long the line is drawn.
    pub length: Length,
    /// Whether the machining is applied.
    pub drilled: bool,
}

impl DrillingSpec {
    /// Validates a line's numbers: one bore at least, and a length a segment can have.
    pub fn new(near: Option<Bore>, far: Option<Bore>, length: Length, drilled: bool) -> Result<Self, DrillingError> {
        if near.is_none() && far.is_none() {
            return Err(DrillingError::NoBore);
        }
        if !length.is_positive() || length.micrometres() > MAX_LINE_LENGTH.micrometres() {
            return Err(DrillingError::LineLength { length, max: MAX_LINE_LENGTH });
        }
        Ok(Self { near, far, length, drilled })
    }
}

/// One drilling a person authored: a placed frame whose local `+Z` is the axis, and the two bores on
/// it.
///
/// The segment is a leaf of the container tree and takes part in no boolean: nothing is cut or
/// unioned, so it never becomes a mesh and a tool table never sees it. What it does is derived — the
/// panels it crosses receive a [`crate::Hole`] each, through [`crate::derive_holes`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "DrillingSegmentWire")]
pub struct DrillingSegment {
    id: Id,
    name: String,
    placement: Placement,
    pivot_local: PivotLocal,
    properties: Properties,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    near: Option<Bore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    far: Option<Bore>,
    /// How long the line is drawn, in millimetres from the position point.
    ///
    /// The line is a segment the maker sees, so it has a length of its own; it is born as long as the
    /// main bore is deep, and the card keeps the two together by a button until a line carries more
    /// than one hole.
    length: Length,
    /// Whether the machining is applied.
    ///
    /// A drilling line exists without drilling anything: the maker draws the line, applies the
    /// drilling when the piece is settled and removes it again when it is revised, and the line stays
    /// through both. Off means the axis crosses the panels and no hole is derived (K3's «Удалить
    /// сверловку», which leaves the fastening standing).
    drilled: bool,
    /// The workshop blank the numbers were taken from, when they were.
    ///
    /// The reference is the factory's own label and it is kept after the profile loses the blank, so
    /// the card can still say what the hole was drilled by; the numbers are the ones the blank
    /// resolved, stored beside it, so a lost blank changes nothing in the workshop (O38).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blank: Option<BlankId>,
}

impl DrillingSegment {
    /// Creates a drilled segment with a zero pivot, its two bores and the line's own length.
    ///
    /// A segment that names no bore is refused: a line that drills nothing is authored through
    /// [`DrillingSegment::set_drilled`] on one that does, so a document never holds a line no card can
    /// describe.
    pub fn new(
        id: Id,
        name: impl Into<String>,
        placement: Placement,
        spec: DrillingSpec,
    ) -> Result<Self, DrillingError> {
        Ok(Self {
            id,
            name: name.into(),
            placement,
            pivot_local: PivotLocal::ZERO,
            properties: Properties::new(),
            near: spec.near,
            far: spec.far,
            length: spec.length,
            drilled: spec.drilled,
            blank: None,
        })
    }

    /// The stable node id.
    pub const fn id(&self) -> Id {
        self.id
    }

    /// The user-visible name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The placement relative to the parent frame: the origin is the position point and `+Z` is the
    /// axis.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// The manipulation pivot in the segment's own frame.
    pub const fn pivot_local(&self) -> PivotLocal {
        self.pivot_local
    }

    /// The **response** bore: the first panel behind the start receives it, when it is wanted.
    ///
    /// The card says «Ответное»: a confirmat's Ø7 sits in the face of the board the head stands on,
    /// and that board is the one behind the line's start.
    pub const fn near(&self) -> Option<Bore> {
        self.near
    }

    /// The **main** bore: the first panel the axis meets ahead of the start receives it.
    ///
    /// The card says «Основное»: a confirmat's Ø5 runs into the end of the panel being attached, which
    /// stands ahead of the line's start along its axis (K10, ADR 0272, ADR 0274).
    pub const fn far(&self) -> Option<Bore> {
        self.far
    }

    /// How long the line is drawn, in millimetres from the position point.
    pub const fn length(&self) -> Length {
        self.length
    }

    /// Whether the machining is applied: off means the line exists and drills nothing.
    pub const fn drilled(&self) -> bool {
        self.drilled
    }

    /// The workshop blank the numbers were taken from, when they were.
    pub fn blank(&self) -> Option<&BlankId> {
        self.blank.as_ref()
    }

    /// The typed properties of the node.
    pub const fn properties(&self) -> &Properties {
        &self.properties
    }

    /// The typed properties for mutation inside the crate.
    pub(crate) fn properties_mut(&mut self) -> &mut Properties {
        &mut self.properties
    }

    /// Stores one validated property.
    pub fn set_property(&mut self, key: &str, value: PropertyValue) -> Result<(), PropertyError> {
        self.properties.insert(key, value).map(|_| ())
    }

    /// Removes one property; returns whether it was present.
    pub fn clear_property(&mut self, key: &str) -> bool {
        self.properties.remove(key).is_some()
    }

    /// Replaces the user-visible name; the caller has already rejected a blank one.
    pub(crate) fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// Replaces the placement relative to the parent container.
    pub(crate) fn set_placement(&mut self, placement: Placement) {
        self.placement = placement;
    }

    /// Replaces the stored manipulation pivot.
    pub(crate) fn set_pivot(&mut self, pivot_local: PivotLocal) {
        self.pivot_local = pivot_local;
    }

    /// Replaces the stable id when a subtree is copied.
    pub(crate) fn set_node_id(&mut self, id: Id) {
        self.id = id;
    }

    /// Replaces both bores; a segment that would drill nothing is refused.
    pub(crate) fn set_bores(&mut self, near: Option<Bore>, far: Option<Bore>) -> Result<(), DrillingError> {
        if near.is_none() && far.is_none() {
            return Err(DrillingError::NoBore);
        }
        self.near = near;
        self.far = far;
        Ok(())
    }

    /// Replaces the line's own length; a length that is no segment is refused.
    pub(crate) fn set_length(&mut self, length: Length) -> Result<(), DrillingError> {
        if !length.is_positive() || length.micrometres() > MAX_LINE_LENGTH.micrometres() {
            return Err(DrillingError::LineLength { length, max: MAX_LINE_LENGTH });
        }
        self.length = length;
        Ok(())
    }

    /// Applies or removes the machining; the line and its numbers stay either way.
    pub(crate) fn set_drilled(&mut self, drilled: bool) {
        self.drilled = drilled;
    }

    /// Records the workshop blank the bores were taken from, or forgets the one they no longer are.
    pub(crate) fn set_blank(&mut self, blank: Option<BlankId>) {
        self.blank = blank;
    }
}

impl TryFrom<DrillingSegmentWire> for DrillingSegment {
    type Error = DrillingError;

    fn try_from(wire: DrillingSegmentWire) -> Result<Self, Self::Error> {
        if wire.near.is_none() && wire.far.is_none() {
            return Err(DrillingError::NoBore);
        }
        if !wire.length.is_positive() || wire.length.micrometres() > MAX_LINE_LENGTH.micrometres() {
            return Err(DrillingError::LineLength { length: wire.length, max: MAX_LINE_LENGTH });
        }
        Ok(Self {
            id: wire.id,
            name: wire.name,
            placement: wire.placement,
            pivot_local: wire.pivot_local,
            properties: wire.properties,
            near: wire.near,
            far: wire.far,
            length: wire.length,
            drilled: wire.drilled,
            blank: wire.blank,
        })
    }
}

/// Why a bore or a drilling segment is not usable.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum DrillingError {
    /// A bore's diameter is zero or negative.
    #[error("a bore's diameter must be positive, got {diameter:?}")]
    NonPositiveDiameter {
        /// The rejected diameter.
        diameter: Length,
    },
    /// A bore is wider than [`MAX_BORE_DIAMETER`].
    #[error("a bore's diameter must not exceed {max:?}, got {diameter:?}")]
    DiameterTooLarge {
        /// The rejected diameter.
        diameter: Length,
        /// The widest accepted diameter.
        max: Length,
    },
    /// A blind depth is zero or negative.
    #[error("a bore's depth must be positive, got {depth:?}")]
    NonPositiveDepth {
        /// The rejected depth.
        depth: Length,
    },
    /// A blind depth is longer than [`MAX_BORE_DEPTH`].
    #[error("a bore's depth must not exceed {max:?}, got {depth:?}")]
    DepthTooDeep {
        /// The rejected depth.
        depth: Length,
        /// The deepest accepted depth.
        max: Length,
    },
    /// A segment names neither bore, so it would drill nothing.
    #[error("a drilling segment needs at least one bore")]
    NoBore,
    /// The line's own length is zero, negative or longer than [`MAX_LINE_LENGTH`].
    #[error("a drilling line's length must be positive and at most {max:?}, got {length:?}")]
    LineLength {
        /// The rejected length.
        length: Length,
        /// The longest accepted line.
        max: Length,
    },
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn millimetres(value: i64) -> Length {
        Length::from_micrometres(value * 1_000)
    }

    fn id() -> Id {
        Id::new(7).expect("a node id")
    }

    fn segment(near: Option<Bore>, far: Option<Bore>) -> DrillingSegment {
        DrillingSegment::new(
            id(),
            "Drilling",
            Placement::IDENTITY,
            DrillingSpec::new(near, far, millimetres(30), true).expect("a line spec"),
        )
        .expect("a segment with a bore")
    }

    #[test]
    fn a_bore_states_its_diameter_and_a_blind_or_through_depth() {
        let blind = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(12))).expect("a blind bore");
        assert_eq!(blind.diameter(), millimetres(8));
        assert_eq!(blind.depth().blind(), Some(millimetres(12)));
        assert!(!blind.depth().is_through());

        let through = Bore::through(millimetres(5)).expect("a through bore");
        assert!(through.depth().is_through());
        assert_eq!(through.depth().blind(), None);
    }

    #[test]
    fn a_bore_refuses_a_zero_diameter_a_zero_depth_and_a_number_out_of_range() {
        assert!(matches!(
            Bore::new(Length::ZERO, BoreDepth::Blind(millimetres(5))),
            Err(DrillingError::NonPositiveDiameter { .. })
        ));
        assert!(matches!(
            Bore::new(millimetres(5), BoreDepth::Blind(Length::ZERO)),
            Err(DrillingError::NonPositiveDepth { .. })
        ));
        assert!(matches!(
            Bore::new(Length::from_micrometres(MAX_BORE_DIAMETER.micrometres() + 1), BoreDepth::Through),
            Err(DrillingError::DiameterTooLarge { .. })
        ));
        assert!(matches!(
            Bore::new(millimetres(5), BoreDepth::Blind(Length::from_micrometres(MAX_BORE_DEPTH.micrometres() + 1))),
            Err(DrillingError::DepthTooDeep { .. })
        ));
    }

    #[test]
    fn a_line_refuses_to_drill_nothing_and_to_be_no_segment() {
        // The numbers are validated where they are read, so a line that names no bore and one whose
        // length is not a segment are refused before a node exists.
        assert!(matches!(DrillingSpec::new(None, None, millimetres(30), true), Err(DrillingError::NoBore)));
        let bore = Bore::through(millimetres(5)).expect("a bore");
        assert!(matches!(
            DrillingSpec::new(Some(bore), None, Length::ZERO, true),
            Err(DrillingError::LineLength { .. })
        ));
        let too_long = Length::from_micrometres(MAX_LINE_LENGTH.micrometres() + 1);
        assert!(matches!(DrillingSpec::new(Some(bore), None, too_long, true), Err(DrillingError::LineLength { .. })));
    }

    #[test]
    fn one_bore_may_be_absent_and_the_other_still_drills() {
        let near = Bore::through(millimetres(5)).expect("a through bore");
        let far_only = segment(None, Some(near));
        assert!(far_only.near().is_none());
        assert_eq!(far_only.far(), Some(near));
        let near_only = segment(Some(near), None);
        assert_eq!(near_only.near(), Some(near));
        assert!(near_only.far().is_none());
    }

    #[test]
    fn a_segment_round_trips_through_json_with_both_bore_shapes() {
        let near = Bore::new(millimetres(8), BoreDepth::Blind(millimetres(12))).expect("a blind bore");
        let far = Bore::through(millimetres(5)).expect("a through bore");
        let original = segment(Some(near), Some(far));
        let json = serde_json::to_string(&original).expect("a segment serializes");
        let read: DrillingSegment = serde_json::from_str(&json).expect("a segment reads back");
        assert_eq!(read, original);
        assert!(json.contains("\"blind\""), "{json}");
        assert!(json.contains("\"through\""), "{json}");
    }

    /// The wire form of a segment with the given `near` and `far` fragments spliced in.
    fn wire(near: &str, far: &str) -> String {
        let placement = r#"{"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0,1.0]}"#;
        format!(
            r#"{{"id":1,"name":"Drilling","placement":{placement},"near":{near},"far":{far},"length":30000,"drilled":true}}"#
        )
    }

    #[test]
    fn a_file_naming_no_bore_is_refused() {
        let json = wire("null", "null");
        let error = serde_json::from_str::<DrillingSegment>(&json).expect_err("no bore is refused");
        assert!(error.to_string().contains("at least one bore"), "{error}");
    }

    #[test]
    fn a_segment_keeps_the_blank_it_was_drilled_by_through_the_file() {
        let near = Bore::through(millimetres(7)).expect("a through bore");
        let mut drilled_from_a_blank = segment(Some(near), None);
        drilled_from_a_blank.set_blank(Some(BlankId::new("Наколка")));
        let json = serde_json::to_string(&drilled_from_a_blank).expect("a segment serializes");
        assert!(json.contains("Наколка"), "the label is what the file carries: {json}");
        let read: DrillingSegment = serde_json::from_str(&json).expect("a segment reads back");
        assert_eq!(read.blank().map(BlankId::as_str), Some("Наколка"));

        let typed = serde_json::to_string(&segment(Some(near), None)).expect("a segment serializes");
        assert!(!typed.contains("blank"), "a hand-typed segment writes no blank key: {typed}");
    }

    #[test]
    fn a_file_carrying_a_zero_depth_or_an_unknown_field_is_refused() {
        let zero = wire(r#"{"diameter":5000,"depth":{"blind":0}}"#, "null");
        assert!(serde_json::from_str::<DrillingSegment>(&zero).is_err(), "a zero blind depth is refused");

        let unknown = wire(r#"{"diameter":5000,"depth":"through","radius":2000}"#, "null");
        assert!(serde_json::from_str::<DrillingSegment>(&unknown).is_err(), "an unknown bore field is refused");
    }
}
