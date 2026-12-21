//! A node that places a catalogue item, and the coarse box it is drawn by when the item is gone.
//!
//! An instance stores what the document owns — its placement, pivot, typed properties and the
//! catalogue record it names — and nothing the record owns (ADR 0149). The geometry, the anchors,
//! the drilling objects and the items nested inside them come from the item's part document, are
//! derived on demand and cached by the record's version and the directory's revision; a changed
//! part therefore reaches every door without a rebuild, and `catalogue.detach` is the single act
//! that turns those contents into nodes this document owns.
//!
//! The one thing besides the reference that is stored is the box the instance was last measured at.
//! It is a fallback, written when the instance is made, exactly as a panel keeps
//! `last_known_thickness`: without it a scene whose directory went away has nothing to draw, and
//! the node would become invisible instead of a placeholder of the right size
//! (`docs/domain/document.md` §5.4).

use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::Length;

use crate::{
    Id, ItemId, MAX_CONTOUR_COORDINATE, Mesh, PivotLocal, Placement, Properties, PropertyError, PropertyValue,
};

/// The largest magnitude a bounds corner may name, on any axis.
///
/// The same limit the drawing coordinates obey, so a hostile file cannot make a placeholder box
/// that no frame can enclose.
pub const MAX_BOUNDS_COORDINATE: Length = MAX_CONTOUR_COORDINATE;

/// Serialized form of [`Bounds`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BoundsWire {
    min: [Length; 3],
    max: [Length; 3],
}

/// An axis-aligned box in integer micrometres, as two opposite corners.
///
/// The document's own box: `geom::Aabb` is the geometry boundary's, in floating-point millimetres,
/// and the two are not interchanged. A document stores a box only where a missing part must still
/// be seen, so it holds an authored fallback and never a resolved derivation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "BoundsWire")]
pub struct Bounds {
    min: [Length; 3],
    max: [Length; 3],
}

impl Bounds {
    /// Validates a box: every corner inside [`MAX_BOUNDS_COORDINATE`], and no axis turned inside out.
    ///
    /// A box whose minimum equals its maximum is a point and is legal; a flat part still has a size
    /// on two axes.
    pub fn new(min: [Length; 3], max: [Length; 3]) -> Result<Self, BoundsError> {
        for corner in min.into_iter().chain(max) {
            if corner.micrometres().abs() > MAX_BOUNDS_COORDINATE.micrometres() {
                return Err(BoundsError::OutOfRange { value: corner, max: MAX_BOUNDS_COORDINATE });
            }
        }
        for axis in 0..3 {
            let (low, high) = (min.get(axis).copied(), max.get(axis).copied());
            if let (Some(low), Some(high)) = (low, high)
                && low > high
            {
                return Err(BoundsError::Inverted { axis, min: low, max: high });
            }
        }
        Ok(Self { min, max })
    }

    /// The box around a mesh, as the mesh measures itself.
    pub fn of_mesh(mesh: &Mesh) -> Result<Self, BoundsError> {
        let (min, max) = mesh.bounds_micrometres();
        Self::of_micrometres(min, max)
    }

    /// The box from two corners in micrometres.
    pub fn of_micrometres(min: [i64; 3], max: [i64; 3]) -> Result<Self, BoundsError> {
        let corner = |values: [i64; 3]| values.map(Length::from_micrometres);
        Self::new(corner(min), corner(max))
    }

    /// The corner with the smallest coordinate on every axis.
    pub const fn min(self) -> [Length; 3] {
        self.min
    }

    /// The corner with the largest coordinate on every axis.
    pub const fn max(self) -> [Length; 3] {
        self.max
    }

    /// The smallest corner in millimetres, for a frame that works on the geometry boundary.
    pub fn min_mm(self) -> [f64; 3] {
        self.min.map(Length::millimetres_f64)
    }

    /// The largest corner in millimetres, for a frame that works on the geometry boundary.
    pub fn max_mm(self) -> [f64; 3] {
        self.max.map(Length::millimetres_f64)
    }

    /// The box's size on each axis.
    pub fn size(self) -> [Length; 3] {
        let mut size = [Length::ZERO; 3];
        for axis in 0..3 {
            if let (Some(low), Some(high), Some(slot)) = (self.min.get(axis), self.max.get(axis), size.get_mut(axis))
                && let Some(value) = high.micrometres().checked_sub(low.micrometres())
            {
                *slot = Length::from_micrometres(value);
            }
        }
        size
    }

    /// The box's eight corners, in the frame the box is written in.
    pub fn corners(self) -> [[Length; 3]; 8] {
        let mut corners = [[Length::ZERO; 3]; 8];
        for (index, corner) in corners.iter_mut().enumerate() {
            for axis in 0..3 {
                let pick_min = index & (1 << axis) == 0;
                if let (Some(unit), Some(min), Some(max)) =
                    (corner.get_mut(axis), self.min.get(axis), self.max.get(axis))
                {
                    *unit = if pick_min { *min } else { *max };
                }
            }
        }
        corners
    }
}

impl TryFrom<BoundsWire> for Bounds {
    type Error = BoundsError;

    fn try_from(wire: BoundsWire) -> Result<Self, Self::Error> {
        Self::new(wire.min, wire.max)
    }
}

/// Why a box could not describe anything.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum BoundsError {
    /// A corner lies past the coordinate limit.
    #[error("the bounds corner {value} is outside the {max} limit")]
    OutOfRange {
        /// The corner that was refused.
        value: Length,
        /// The largest accepted magnitude.
        max: Length,
    },
    /// One axis runs from its maximum to its minimum.
    #[error("the bounds' {axis} axis runs from {min} to {max}: a minimum must not exceed its maximum")]
    Inverted {
        /// The axis, `0` being x.
        axis: usize,
        /// The corner on that axis.
        min: Length,
        /// The corner it was compared against.
        max: Length,
    },
}

/// A node that places a catalogue item instead of owning its contents.
///
/// The instance is one object for picking, for the selection and for the gizmos; the parts inside it
/// belong to the item and cannot be renamed or deleted one by one. Its own fields are the ones the
/// document owns: the record's id, the placement and pivot in the parent frame, the typed properties
/// a person writes on it, and the box it was last measured at.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Instance {
    id: Id,
    name: String,
    placement: Placement,
    #[serde(default)]
    pivot_local: PivotLocal,
    #[serde(default)]
    properties: Properties,
    /// The catalogue record this node places.
    item: ItemId,
    /// Whether the model's lines of drilling drill the panels their axes cross (O39).
    ///
    /// K3's «устанавливать крепёж без сверловки»: the line lives in the model and this placement
    /// decides whether it drills, so the switch is a fact of this node and never of the record —
    /// two hinges of one record may be drilled differently on one door (ADR 0272).
    drill: bool,
    /// The box the instance was last measured at, kept so a scene whose record is gone still draws.
    ///
    /// Written when the instance is made, from the record's own recorded bounds; a resolve may
    /// refresh it. It is a fallback in the same sense as a panel's `last_known_thickness`, never the
    /// geometry itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_known_bounds: Option<Bounds>,
}

impl Instance {
    /// Creates an instance with a zero pivot and the record's recorded bounds, if it has any.
    pub fn new(id: Id, name: impl Into<String>, item: ItemId, placement: Placement, bounds: Option<Bounds>) -> Self {
        Self {
            id,
            name: name.into(),
            placement,
            pivot_local: PivotLocal::ZERO,
            properties: Properties::new(),
            item,
            drill: true,
            last_known_bounds: bounds,
        }
    }

    /// The stable node id.
    pub const fn id(&self) -> Id {
        self.id
    }

    /// The user-visible node name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The placement relative to the parent frame.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// The manipulation pivot in the instance's own frame.
    pub const fn pivot_local(&self) -> PivotLocal {
        self.pivot_local
    }

    /// The catalogue record the node places.
    pub const fn item(&self) -> ItemId {
        self.item
    }

    /// Points the instance at another record, in the same placement and with the same properties.
    pub(crate) fn set_item(&mut self, item: ItemId) {
        self.item = item;
    }

    /// Whether the model's lines of drilling drill the panels they cross (O39).
    ///
    /// Defaults to true, because a model whose line is there is the ordinary case; a placement turns
    /// it off to place the fastener «без сверловки» and leaves the line in the model untouched.
    pub const fn drill(&self) -> bool {
        self.drill
    }

    /// Sets whether the model's lines drill; the caller has already recorded the revision.
    pub(crate) fn set_drill(&mut self, drill: bool) {
        self.drill = drill;
    }

    /// The box the instance was last measured at, when it has one.
    pub const fn last_known_bounds(&self) -> Option<Bounds> {
        self.last_known_bounds
    }

    /// The typed properties of the node.
    pub const fn properties(&self) -> &Properties {
        &self.properties
    }

    /// The typed properties for mutation inside the crate.
    ///
    /// A copy of a subtree rewrites the document references inside its bags, which is the one place a
    /// property is changed without the validated setter: the value was valid where it came from
    /// (`Properties::remap_references`).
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

    /// Records the box a resolve measured, so the next scene without the record draws it.
    pub(crate) fn set_last_known_bounds(&mut self, bounds: Option<Bounds>) {
        self.last_known_bounds = bounds;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_orders_its_corners_and_measures_itself() {
        let bounds = Bounds::of_micrometres([-1000, 0, 500], [9000, 4000, 2500]).expect("a box");
        assert_eq!(bounds.min(), [-1000, 0, 500].map(Length::from_micrometres));
        assert_eq!(bounds.max(), [9000, 4000, 2500].map(Length::from_micrometres));
        assert_eq!(bounds.size(), [10_000, 4_000, 2_000].map(Length::from_micrometres));
        assert_eq!(bounds.min_mm(), [-1.0, 0.0, 0.5]);
        assert_eq!(bounds.max_mm(), [9.0, 4.0, 2.5]);
        let corners = bounds.corners();
        assert_eq!(corners.len(), 8);
        assert_eq!(corners[0], bounds.min());
        assert_eq!(corners[7], bounds.max());
    }

    #[test]
    fn a_point_is_a_legal_box_and_a_turned_axis_is_not() {
        let point = Bounds::of_micrometres([7, 7, 7], [7, 7, 7]).expect("a point is a box");
        assert_eq!(point.size(), [Length::ZERO; 3]);

        let turned = Bounds::of_micrometres([0, 0, 0], [10, -10, 10]);
        assert!(matches!(turned, Err(BoundsError::Inverted { axis: 1, .. })));

        let far = Bounds::of_micrometres([0, 0, 0], [MAX_BOUNDS_COORDINATE.micrometres() + 1, 0, 0]);
        assert!(matches!(far, Err(BoundsError::OutOfRange { .. })));
    }

    #[test]
    fn a_box_survives_the_file() {
        let bounds = Bounds::of_micrometres([0, 0, 0], [18_000, 40_000, 60_000]).expect("a box");
        let text = serde_json::to_string(&bounds).expect("serialize");
        let decoded: Bounds = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, bounds);

        let turned = r#"{"min":[0,0,0],"max":[0,-1,0]}"#;
        assert!(serde_json::from_str::<Bounds>(turned).is_err(), "a turned axis is refused on the way in");
    }

    #[test]
    fn an_instance_keeps_the_record_and_the_box_it_was_measured_at() {
        let item = ItemId::new(3, 12).expect("an item id");
        let bounds = Bounds::of_micrometres([0, 0, 0], [35_000, 60_000, 18_000]).expect("a box");
        let mut instance = Instance::new(Id::new(4).expect("id"), "Hinge", item, Placement::IDENTITY, Some(bounds));
        assert_eq!(instance.item(), item);
        assert_eq!(instance.last_known_bounds(), Some(bounds));
        assert!(instance.properties().iter().next().is_none());

        instance.set_last_known_bounds(None);
        assert_eq!(instance.last_known_bounds(), None);
        assert!(instance.drill(), "a placed model drills until the person says otherwise");
        instance.set_drill(false);
        assert!(!instance.drill());
    }

    #[test]
    fn an_instance_written_before_the_switch_moved_is_refused_and_one_with_it_loads() {
        // The switch is part of the current layout, so a node that does not state it is not one this
        // build reads (§4.5): the schema bump lets the old loader go, it does not default a switch.
        let item = ItemId::new(3, 12).expect("an item id");
        let mut instance = Instance::new(Id::new(4).expect("id"), "Hinge", item, Placement::IDENTITY, None);
        instance.set_drill(false);
        let text = serde_json::to_string(&instance).expect("serialize");
        assert!(text.contains("\"drill\":false"), "the file states the switch: {text}");
        let read: Instance = serde_json::from_str(&text).expect("read back");
        assert!(!read.drill());
        let without = text.replace(",\"drill\":false", "");
        assert!(serde_json::from_str::<Instance>(&without).is_err(), "a node that states no switch is refused");
    }
}
