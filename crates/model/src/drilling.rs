//! A drilling segment: one hole a person places by hand, stored the way K3 draws it.
//!
//! K3 has no hole that stands alone. The maker draws a **segment** whose first point is the hole's
//! centre and sets the drilling's numbers on it, and the axis is the segment's direction; the card
//! holds two bores — one in the panel the axis reaches and one in the panel behind it — and a bore
//! whose length is left out takes the crossed panel's own thickness
//! (`docs/domain/k3-file.md` › Drilling as K3 authors it, ADR 0272). This module is the document's
//! value for one such segment, and it stores numbers and a frame only: the hole itself is derived
//! (ADR 0150) and never written down.
//!
//! A [`DrillingSegment`] is a placed node. Its origin is the *position point* — the mouth of the
//! first bore, K3's «начало линейки сверловки» — and its local `+Z` is the axis, so the axis needs
//! no field of its own: a placement is the document's one way to store a rigid frame (ADR 0024,
//! ADR 0272). The bores are named by where they land, never by the role a fastener gives them, so a
//! card cannot disagree with the geometry: the **near** bore belongs to the panel the axis enters
//! first, the **far** one to the panel it leaves that panel for.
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
    #[serde(default)]
    near: Option<Bore>,
    #[serde(default)]
    far: Option<Bore>,
    #[serde(default)]
    blank: Option<BlankId>,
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
    /// The workshop blank the numbers were taken from, when they were.
    ///
    /// The reference is the factory's own label and it is kept after the profile loses the blank, so
    /// the card can still say what the hole was drilled by; the numbers are the ones the blank
    /// resolved, stored beside it, so a lost blank changes nothing in the workshop (O38).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blank: Option<BlankId>,
}

impl DrillingSegment {
    /// Creates a segment with a zero pivot and the two bores it drills.
    ///
    /// A segment that drills nothing is refused: one of the bores must be there.
    pub fn new(
        id: Id,
        name: impl Into<String>,
        placement: Placement,
        near: Option<Bore>,
        far: Option<Bore>,
    ) -> Result<Self, DrillingError> {
        if near.is_none() && far.is_none() {
            return Err(DrillingError::NoBore);
        }
        Ok(Self {
            id,
            name: name.into(),
            placement,
            pivot_local: PivotLocal::ZERO,
            properties: Properties::new(),
            near,
            far,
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

    /// The bore the panel the axis enters first receives, when it is wanted.
    pub const fn near(&self) -> Option<Bore> {
        self.near
    }

    /// The bore the panel the axis leaves that panel for receives, when it is wanted.
    pub const fn far(&self) -> Option<Bore> {
        self.far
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
        Ok(Self {
            id: wire.id,
            name: wire.name,
            placement: wire.placement,
            pivot_local: wire.pivot_local,
            properties: wire.properties,
            near: wire.near,
            far: wire.far,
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
        DrillingSegment::new(id(), "Drilling", Placement::IDENTITY, near, far).expect("a segment with a bore")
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
    fn a_segment_refuses_to_drill_nothing() {
        assert!(matches!(
            DrillingSegment::new(id(), "None", Placement::IDENTITY, None, None),
            Err(DrillingError::NoBore)
        ));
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
        format!(r#"{{"id":1,"name":"Drilling","placement":{placement},"near":{near},"far":{far}}}"#)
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
