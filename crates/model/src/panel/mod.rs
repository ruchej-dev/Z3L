//! The flat panel: its outline, material, banding, machining and typed properties.
//!
//! The panel stores the outline and the fallbacks, not the resolved core; [`Panel::geometry`]
//! derives that. Its local frame is anchored at the outline's minimum corner. Commands in
//! `engine` reach the panel through the crate API and mutate it through the
//! crate-internal setters here.

use std::collections::HashSet;

use geom::{DVec3, Region, Segment, subtract_regions};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::Length;

mod banding;
mod bend;
mod classify;
mod contour;
mod geometry;
mod hole;
mod machining;
mod points;

pub use banding::{BandingSpec, CornerBanding, EdgeBanding, RingBanding};
pub use bend::{BendAxis, BendError, BendKind, BendShape, BentForm, MAX_BEND_MILLIDEGREES};
pub use classify::{RING_TOLERANCE_MM, classify_outline, role_of_plane};
pub use contour::{BakedOutline, ContourPath, PanelContourError, SegmentSource};
pub use geometry::{
    EntryFace, FaceSide, PanelDimensionError, PanelGeometry, PanelGeometryError, PanelNominalSize, PanelRect,
    PanelRectError, RectCorner, RectEdge,
};
pub use hole::{DerivedHoles, Drilling, Hole, HoleDiagnostic, HoleError, derive_holes};
pub use machining::{
    CoreViolation, Cutout, CutoutDepth, CutoutShape, EdgeRef, FastenEnd, FastenSpan, Fastening, Groove, GrooveSpan,
    MACHINING_DESCRIPTORS, Machining, MachiningAnchor, MachiningCapabilities, MachiningCategory, MachiningDescriptor,
    MachiningKind, MachiningParams, MachiningStage, Milling,
};
pub use points::{
    BentBoard, PointsBoard, PointsError, PointsPlane, PointsRing, bent_board_from_ends, board_from_three,
    ring_from_points,
};

pub(crate) use banding::validate_ring_banding;
pub(crate) use geometry::rects_overlap;
pub(crate) use machining::core_violation_of;

use crate::panel::banding::{normalize_band_order, validate_corner_banding};
use crate::panel::geometry::validate_dimension;
use crate::panel_features::{
    CornerFeature, EdgeBevel, EdgeBow, EdgeProfile, MAX_PANEL_PROFILES, PanelTrims, ProfileTarget,
    validate_contour_features,
};
use crate::{
    Appearance, Contour, ContourError, ContourSegmentError, ContourSegmentId, DecorDirection, DecorMapping, EdgeId, Id,
    ItemId, MachiningId, MaterialRef, PanelType, PivotLocal, Placement, ProjectError, Properties, PropertyError,
    PropertyValue, VertexId,
};

/// Where a panel's outline comes from: one source for the whole panel.
///
/// A panel is created either as the nominal rectangle or from a contour selected in the scene; the
/// variant never changes afterwards. The rectangle variant keeps its corner features and bows as
/// the parameters of a contour generator, while the contour variant keeps the finished ring. Both
/// produce one `geom::Region`, so no later stage branches on which variant a panel was created with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PanelOutline {
    /// The nominal rectangle, generated from its corner features and bowed edges.
    Rect {
        /// Corner radii and chamfers, at most one per nominal corner.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        corner_features: Vec<CornerFeature>,
        /// Signed bows, at most one per nominal edge.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        edge_bows: Vec<EdgeBow>,
    },
    /// A closed contour ring anchored at the panel-local zero corner.
    Contour {
        /// The ring of directed lines and arcs, counter-clockwise.
        contour: Contour,
    },
}

impl Default for PanelOutline {
    fn default() -> Self {
        Self::Rect { corner_features: Vec::new(), edge_bows: Vec::new() }
    }
}

impl PanelOutline {
    /// The corner treatments of a generated rectangle outline, empty for a stored ring.
    pub fn corner_features(&self) -> &[CornerFeature] {
        match self {
            Self::Rect { corner_features, .. } => corner_features,
            Self::Contour { .. } => &[],
        }
    }

    /// The bowed edges of a generated rectangle outline, empty for a stored ring.
    pub fn edge_bows(&self) -> &[EdgeBow] {
        match self {
            Self::Rect { edge_bows, .. } => edge_bows,
            Self::Contour { .. } => &[],
        }
    }

    /// Whether the rectangle generator carries any corner treatment or bow.
    pub fn has_contour_features(&self) -> bool {
        !self.corner_features().is_empty() || !self.edge_bows().is_empty()
    }

    /// The stored ring of a contour outline, or `None` when the outline is generated.
    pub const fn contour(&self) -> Option<&Contour> {
        match self {
            Self::Contour { contour } => Some(contour),
            Self::Rect { .. } => None,
        }
    }
}

/// A flat panel in the product tree.
///
/// The document stores the outline, the selected material and fallbacks, not the resolved core. The
/// core origin, core size, overall size and effective thickness are derived by [`Panel::geometry`]
/// from the panel, its edge banding and the catalogue value supplied by the caller. The panel-local
/// frame stays anchored at the outline's minimum corner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "PanelWire")]
pub struct Panel {
    id: Id,
    name: String,
    /// The standard type the board is: its stance stands the panel-local frame in the product (U139).
    kind: PanelType,
    nominal_size: PanelNominalSize,
    outline: PanelOutline,
    /// The bend operation applied to the finished flat developed body (ADR 0387).
    ///
    /// Absent on a straight panel; present on a bent panel, whose body is the same straight panel
    /// outline, material, banding and machining deformed around this form by the mesh stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bend: Option<BentForm>,
    material: Option<ItemId>,
    /// The render appearance every surface of this panel wears: a base and an optional finish,
    /// when the shop or the catalogue named one. The frame composes it and never reads the
    /// catalogue (Y7, O18).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    render_material: Option<Appearance>,
    /// Where this panel places that material's picture on itself (Y15).
    ///
    /// Absent means the record's own coverage and turn, which is what every board drew before the
    /// field existed; present, it overrides them for this board alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decor: Option<DecorMapping>,
    /// How this panel orients its material's picture: along its length, along its width or at an
    /// angle in its own plane (U183).
    ///
    /// Absent means the record's default direction when the record names one, and otherwise the
    /// quarter-turn mapping; present, it replaces the turns as one rotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decor_direction: Option<DecorDirection>,
    last_known_thickness: Length,
    placement: Placement,
    pivot_local: PivotLocal,
    machining: Vec<Machining>,
    edge_banding: Vec<EdgeBanding>,
    corner_banding: Vec<CornerBanding>,
    ring_banding: Vec<RingBanding>,
    /// Banded segments in application order; the last one is drawn on top.
    band_order: Vec<SegmentSource>,
    bevels: Vec<EdgeBevel>,
    /// End profiles keyed by outline edge, in application order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    edge_profiles: Option<Box<[EdgeProfile]>>,
    /// The end trims, one signed number per nominal edge (ADR 0240).
    ///
    /// The field is written on every panel, zeros included: it is one of the four numbers that
    /// describe a board, and a file that omits it would be a second layout to keep (ADR 0096).
    trims: PanelTrims,
    properties: Properties,
}

impl Panel {
    /// Largest accepted nominal panel length or width: 1000 m, the document ceiling.
    pub const MAX_LENGTH: Length = Length::from_micrometres(1_000_000_000);
    /// Largest accepted nominal panel width: 1000 m, the document ceiling.
    pub const MAX_WIDTH: Length = Length::from_micrometres(1_000_000_000);
    /// Largest accepted panel thickness: one metre.
    pub const MAX_THICKNESS: Length = Length::from_micrometres(1_000_000);
    /// Smallest accepted panel thickness: one micrometre, the document's own resolution.
    ///
    /// A board has to be something; the lower end is not a shop's number but the smallest positive
    /// [`Length`] an integer micrometre count can hold.
    pub const MIN_THICKNESS: Length = Length::from_micrometres(1);

    /// Creates a panel with a validated fallback thickness.
    ///
    /// Global id uniqueness and the catalogue lookup are checked later. A material id may be
    /// missing from the catalogue; the fallback thickness keeps the panel drawable.
    pub fn new(
        id: Id,
        name: impl Into<String>,
        nominal_size: PanelNominalSize,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Self, PanelDimensionError> {
        validate_dimension("thickness", last_known_thickness, Self::MAX_THICKNESS)?;
        Ok(Self {
            id,
            name: name.into(),
            kind: PanelType::Shelf,
            nominal_size,
            outline: PanelOutline::default(),
            bend: None,
            material,
            last_known_thickness,
            placement,
            pivot_local: PivotLocal::ZERO,
            machining: Vec::new(),
            edge_banding: Vec::new(),
            corner_banding: Vec::new(),
            ring_banding: Vec::new(),
            band_order: Vec::new(),
            bevels: Vec::new(),
            edge_profiles: None,
            trims: PanelTrims::ZERO,
            properties: Properties::new(),
            render_material: None,
            decor: None,
            decor_direction: None,
        })
    }

    /// Creates a panel whose outline is a contour ring.
    ///
    /// The ring must be anchored at the panel-local zero corner: its bounds start at `0, 0`. The
    /// nominal size is taken from those bounds, so the caller does not pass a separate size. A ring
    /// that is not anchored, or is larger than a panel may be, is an error the user can read.
    pub fn new_contour(
        id: Id,
        name: impl Into<String>,
        contour: Contour,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Self, PanelError> {
        validate_dimension("thickness", last_known_thickness, Self::MAX_THICKNESS)?;
        let nominal_size = contour_nominal_size(&contour)?;
        Ok(Self {
            id,
            name: name.into(),
            kind: PanelType::Shelf,
            nominal_size,
            outline: PanelOutline::Contour { contour },
            bend: None,
            material,
            last_known_thickness,
            placement,
            pivot_local: PivotLocal::ZERO,
            machining: Vec::new(),
            edge_banding: Vec::new(),
            corner_banding: Vec::new(),
            ring_banding: Vec::new(),
            band_order: Vec::new(),
            bevels: Vec::new(),
            edge_profiles: None,
            trims: PanelTrims::ZERO,
            properties: Properties::new(),
            render_material: None,
            decor: None,
            decor_direction: None,
        })
    }

    /// Where the outline comes from: the nominal rectangle or a contour ring.
    pub const fn outline(&self) -> &PanelOutline {
        &self.outline
    }

    /// Whether the outline is a contour ring rather than the nominal rectangle.
    pub const fn is_contour(&self) -> bool {
        matches!(self.outline, PanelOutline::Contour { .. })
    }

    /// The contour ring, when the panel was created from one.
    pub const fn outline_contour(&self) -> Option<&Contour> {
        match &self.outline {
            PanelOutline::Contour { contour } => Some(contour),
            PanelOutline::Rect { .. } => None,
        }
    }

    /// The same outline moved so its minimum corner is the panel-local zero.
    ///
    /// A contour selected in the scene sits somewhere in that object's frame; the panel frame is
    /// anchored at the outline's minimum corner (ADR 0009), so the ring is translated there before
    /// it becomes the outline. Segment ids travel with their curves, so a band named by a segment
    /// keeps its meaning.
    pub fn anchored_contour(contour: &Contour) -> Result<Contour, ContourError> {
        let (min, _) = contour.bounds_micrometres();
        let offset = [
            Length::from_micrometres(min[0].checked_neg().ok_or(ContourSegmentError::NonFinite)?),
            Length::from_micrometres(min[1].checked_neg().ok_or(ContourSegmentError::NonFinite)?),
        ];
        contour.translated(offset)
    }

    /// Checks that a ring can become a panel outline and returns the size it occupies.
    ///
    /// A ring must be anchored at the panel-local zero and span a usable panel size; this is the
    /// same check [`Panel::new_contour`] applies, exposed so a command can validate before it
    /// allocates an id.
    pub fn contour_size(contour: &Contour) -> Result<PanelNominalSize, PanelError> {
        contour_nominal_size(contour)
    }

    /// Banded segments in application order; the last one is drawn on top.
    pub fn band_order(&self) -> &[SegmentSource] {
        &self.band_order
    }

    pub(crate) fn add_band_source(&mut self, source: SegmentSource) {
        if !self.band_order.contains(&source) {
            self.band_order.push(source);
        }
    }

    pub(crate) fn remove_band_source(&mut self, source: SegmentSource) {
        self.band_order.retain(|existing| *existing != source);
    }

    /// The stable panel id.
    pub const fn id(&self) -> Id {
        self.id
    }

    /// Whether the panel is a saved cutaway wall (U175).
    ///
    /// The flag is the reserved `cutaway` property: the frame omits the panel when the active
    /// camera stands on its outer side — its local `+Z`, beyond its own box.
    pub fn cutaway(&self) -> bool {
        self.properties.cutaway()
    }

    /// The user-visible name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The standard type the board is born as: shelf, post or wall (U139).
    pub const fn kind(&self) -> PanelType {
        self.kind
    }

    /// Replaces the declared type; a caller that changes the build of a part sets the type the new
    /// build's class names in the same revision.
    pub(crate) fn set_kind(&mut self, kind: PanelType) {
        self.kind = kind;
    }

    /// The frame the panel's local geometry stands in, relative to the parent container.
    ///
    /// The stored placement carries the node origin and any turn the maker gave the part; the
    /// type's stance is composed after it, so a fresh post at identity reads 0/0/0 and still stands
    /// upright (U139).
    pub fn frame_placement(&self) -> Result<Placement, crate::PlacementError> {
        self.kind.frame_placement(self.placement)
    }

    /// The nominal panel length and width.
    ///
    /// For a contour panel this is the size of the ring's bounds, which start at the panel zero.
    pub const fn nominal_size(&self) -> PanelNominalSize {
        self.nominal_size
    }

    /// The bend operation applied to this panel's developed body, when it is bent.
    pub const fn bend(&self) -> Option<BentForm> {
        self.bend
    }

    /// Applies or replaces the bend operation on this panel.
    ///
    /// The developed size follows the form. A contour panel's outline fixes its bounds, so a form
    /// that changes those bounds is refused: its ring cannot be resized by a bend.
    pub fn apply_bend(&mut self, form: BentForm) -> Result<(), PanelError> {
        let nominal_size = form.nominal_size()?;
        if self.is_contour() {
            let contour = self.outline_contour().ok_or(PanelError::ContourWithBanding)?;
            let contour_size = contour_nominal_size(contour)?;
            if contour_size != nominal_size {
                return Err(PanelError::BendResizesContour { stored: contour_size, derived: nominal_size });
            }
        }
        self.nominal_size = nominal_size;
        self.bend = Some(form);
        Ok(())
    }

    /// Removes the bend operation, keeping the developed size as a straight panel.
    pub fn remove_bend(&mut self) -> Option<BentForm> {
        self.bend.take()
    }

    /// Replaces the bend field while reading a file, checking its size matches the stored one.
    fn restore_bend(&mut self, form: BentForm) -> Result<(), PanelError> {
        let nominal_size = form.nominal_size()?;
        if nominal_size != self.nominal_size {
            return Err(PanelError::BendSizeMismatch { stored: self.nominal_size, derived: nominal_size });
        }
        if self.is_contour()
            && let Some(contour) = self.outline_contour()
        {
            let contour_size = contour_nominal_size(contour)?;
            if contour_size != nominal_size {
                return Err(PanelError::BendResizesContour { stored: contour_size, derived: nominal_size });
            }
        }
        self.bend = Some(form);
        Ok(())
    }

    /// The selected panel material, if any.
    pub const fn material(&self) -> Option<ItemId> {
        self.material
    }

    /// The render appearance every surface of the panel wears: a base and an optional finish.
    pub const fn render_appearance(&self) -> Option<Appearance> {
        self.render_material
    }

    /// The base render material the panel wears, when one is assigned.
    ///
    /// It is one material for the whole board — both faces, the edges and anything cut through it —
    /// which is what a 3D object carries and what the frame paints (Y7, O18).
    pub const fn render_material(&self) -> Option<MaterialRef> {
        match self.render_material {
            Some(appearance) => Some(appearance.base()),
            None => None,
        }
    }

    /// The finish laid over the panel's base material, when the appearance names one.
    pub const fn render_finish(&self) -> Option<MaterialRef> {
        match self.render_material {
            Some(appearance) => appearance.finish(),
            None => None,
        }
    }

    /// Where this panel places its material's picture on itself, or `None` for the record's own
    /// numbers (Y15).
    pub const fn decor(&self) -> Option<DecorMapping> {
        self.decor
    }

    /// How this panel orients its material's picture, or `None` for the record's default (U183).
    pub const fn decor_direction(&self) -> Option<DecorDirection> {
        self.decor_direction
    }

    /// The fallback thickness used when the material is absent.
    pub const fn last_known_thickness(&self) -> Length {
        self.last_known_thickness
    }

    /// The board's own name, when the maker authored this panel by thickness (D8).
    ///
    /// It is the `material.name` property: absent on a panel that names a catalogue record, where the
    /// record itself is the name every surface prints.
    pub fn material_name(&self) -> Option<&str> {
        match self.properties.get(crate::SYSTEM_MATERIAL_NAME) {
            Some(PropertyValue::Text { value }) if !value.trim().is_empty() => Some(value.as_str()),
            _ => None,
        }
    }

    /// The placement relative to the parent frame, anchored at the nominal minimum corner.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// The panel's pivot offset, always zero: it is derived from the base-corner origin (ADR 0083).
    pub const fn pivot_local(&self) -> PivotLocal {
        self.pivot_local
    }

    /// The typed properties of this panel.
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

    /// Replaces the nominal size; the caller has already validated the machining against it.
    pub(crate) fn set_nominal_size(&mut self, nominal_size: PanelNominalSize) {
        self.nominal_size = nominal_size;
    }

    /// Replaces the outline; the size that goes with it is set separately.
    pub(crate) fn set_outline(&mut self, outline: PanelOutline) {
        self.outline = outline;
    }

    /// Replaces every edge and corner band with the ring records it moves to.
    ///
    /// This is the banding half of a rectangle-to-ring conversion (ADR 0061); the new records name
    /// segments of the ring that is stored in the same change, so the panel never holds a record
    /// without its segment.
    pub(crate) fn set_contour_banding(&mut self, banding: Vec<RingBanding>, order: Vec<SegmentSource>) {
        self.edge_banding.clear();
        self.corner_banding.clear();
        self.ring_banding = banding;
        self.band_order = order;
    }

    /// Replaces the selected material.
    pub(crate) fn set_material(&mut self, material: Option<ItemId>) {
        self.material = material;
    }

    /// Assigns or clears the render appearance every surface of the panel wears.
    pub(crate) fn set_render_material(&mut self, appearance: Option<Appearance>) {
        self.render_material = appearance;
    }

    /// Assigns or clears this panel's own placement of its material's picture.
    pub(crate) fn set_decor(&mut self, decor: Option<DecorMapping>) {
        self.decor = decor;
    }

    /// Assigns or clears how this panel orients its material's picture.
    pub(crate) fn set_decor_direction(&mut self, direction: Option<DecorDirection>) {
        self.decor_direction = direction;
    }

    /// Replaces the fallback thickness used when the catalogue has no entry.
    pub(crate) fn set_thickness(&mut self, thickness: Length) {
        self.last_known_thickness = thickness;
    }

    /// Replaces the placement relative to the parent container.
    pub(crate) fn set_placement(&mut self, placement: Placement) {
        self.placement = placement;
    }

    /// Replaces the stable id when a subtree is copied.
    pub(crate) fn set_node_id(&mut self, id: Id) {
        self.id = id;
    }

    /// Gives the machining records the ids a copy of this panel was allocated.
    ///
    /// The list and the ids are the same length; the caller allocates one id per record.
    pub(crate) fn reassign_machining_ids(&mut self, ids: &[Id]) {
        for (machining, id) in self.machining.iter_mut().zip(ids) {
            machining.set_id(MachiningId::from_id(*id));
        }
    }

    /// Appends a machining record; the caller has already validated it.
    pub(crate) fn push_machining(&mut self, machining: Machining) {
        self.machining.push(machining);
    }

    /// Machining owned by this panel, in nominal panel-local coordinates, in application order.
    pub fn machining(&self) -> &[Machining] {
        &self.machining
    }

    /// The position and record of one machining id.
    pub(crate) fn machining_at(&self, id: MachiningId) -> Option<(usize, &Machining)> {
        self.machining.iter().enumerate().find(|(_index, machining)| machining.id() == id)
    }

    /// The machining record with this id.
    pub fn machining_by_id(&self, id: MachiningId) -> Option<&Machining> {
        self.machining_at(id).map(|(_index, machining)| machining)
    }

    /// Replaces one record in place; the caller has already validated it.
    pub(crate) fn replace_machining_at(&mut self, index: usize, machining: Machining) -> Option<Machining> {
        let slot = self.machining.get_mut(index)?;
        Some(std::mem::replace(slot, machining))
    }

    /// Removes one record and closes the gap.
    pub(crate) fn remove_machining_at(&mut self, index: usize) -> Option<Machining> {
        if index >= self.machining.len() {
            return None;
        }
        Some(self.machining.remove(index))
    }

    /// Moves one record to a final index; the caller has already checked the index.
    pub(crate) fn move_machining_to(&mut self, from: usize, to: usize) -> bool {
        if from >= self.machining.len() || to >= self.machining.len() {
            return false;
        }
        if from == to {
            return true;
        }
        let machining = self.machining.remove(from);
        self.machining.insert(to, machining);
        true
    }

    /// Checks whether the through cutouts leave one connected core with positive area.
    ///
    /// `Some` means the cutouts would empty the core or split it into disconnected pieces, so a
    /// command must be rejected and a loaded panel must be reported as a problem panel. Blind
    /// cutouts are not part of the 2D union. The core is the resolved region, so a shaped outline
    /// and a stored contour ring are traced exactly like a rectangle. An error means the exact trace
    /// refused the input, for example when the cutouts hold more segments than one boolean may
    /// examine.
    pub fn core_violation(&self, geometry: &PanelGeometry) -> Result<Option<CoreViolation>, ProjectError> {
        core_violation_of(self, geometry, None, None)
    }

    /// Edge banding in application order.
    pub fn edge_banding(&self) -> &[EdgeBanding] {
        &self.edge_banding
    }

    /// Corner banding in application order.
    pub fn corner_banding(&self) -> &[CornerBanding] {
        &self.corner_banding
    }

    /// The corner banding record on a chamfer corner, if present.
    pub fn corner_banding_at(&self, corner: VertexId) -> Option<CornerBanding> {
        self.corner_banding.iter().find(|band| band.corner() == corner).cloned()
    }

    /// Ring banding records in application order, one per banded ring segment.
    pub fn ring_banding(&self) -> &[RingBanding] {
        &self.ring_banding
    }

    /// The ring banding record on one ring segment, if present.
    pub fn ring_banding_at(&self, segment: ContourSegmentId) -> Option<RingBanding> {
        self.ring_banding.iter().find(|band| band.segment() == segment).cloned()
    }

    /// Whether any edge, corner or ring segment is banded.
    pub fn has_banding(&self) -> bool {
        !self.edge_banding.is_empty() || !self.corner_banding.is_empty() || !self.ring_banding.is_empty()
    }

    /// Whether one outline edge carries a band.
    ///
    /// A beveled edge cannot: the band would follow the nominal edge and hang in the air, so the two
    /// records exclude each other on the same source.
    pub fn has_band_on(&self, source: EdgeRef) -> bool {
        match source {
            EdgeRef::Rect { edge } => self.edge_banding.iter().any(|band| band.edge() == edge),
            EdgeRef::Ring { segment } => self.ring_banding.iter().any(|band| band.segment() == segment),
        }
    }

    /// The four end trims, in outline-edge order: the workshop's «подрезка торца».
    ///
    /// A positive number cuts that end in, a negative one lets the board out past its size; a board
    /// that was never trimmed answers all zeros, which is an ordinary panel (ADR 0240).
    pub const fn trims(&self) -> PanelTrims {
        self.trims
    }

    /// Replaces the end trims; the caller has already moved the ends and checked the result.
    pub(crate) fn set_trims(&mut self, trims: PanelTrims) {
        self.trims = trims;
    }

    /// End bevels in application order, one per outline edge.
    pub fn bevels(&self) -> &[EdgeBevel] {
        &self.bevels
    }

    /// The bevel on one outline edge, if present.
    pub fn bevel_at(&self, source: EdgeRef) -> Option<EdgeBevel> {
        self.bevels.iter().copied().find(|bevel| bevel.source() == source)
    }

    /// Replaces the bevel on its source, keeping the list in application order.
    pub(crate) fn upsert_bevel(&mut self, bevel: EdgeBevel) {
        self.bevels.retain(|existing| existing.source() != bevel.source());
        self.bevels.push(bevel);
    }

    /// Removes the bevel on one source; returns whether it was there.
    pub(crate) fn remove_bevel(&mut self, source: EdgeRef) -> bool {
        let before = self.bevels.len();
        self.bevels.retain(|existing| existing.source() != source);
        self.bevels.len() != before
    }

    /// Replaces every bevel, used when a rectangle outline bakes into a ring.
    pub(crate) fn set_bevels(&mut self, bevels: Vec<EdgeBevel>) {
        self.bevels = bevels;
    }

    /// End profiles in application order, one per profiled outline edge.
    pub fn edge_profiles(&self) -> &[EdgeProfile] {
        self.edge_profiles.as_deref().unwrap_or(&[])
    }

    /// The end profile on one outline edge, if present.
    pub fn profile_at(&self, source: EdgeRef) -> Option<EdgeProfile> {
        self.profile_on(ProfileTarget::Edge { source })
    }

    /// The end profile on one target, if present.
    pub fn profile_on(&self, target: ProfileTarget) -> Option<EdgeProfile> {
        self.edge_profiles().iter().copied().find(|profile| profile.target() == target)
    }

    /// Whether an edge of the main contour is covered by a profile, either its own or a
    /// whole-contour treatment.
    pub fn profile_covers_edge(&self, source: EdgeRef) -> bool {
        self.profile_at(source).is_some() || self.profile_on(ProfileTarget::WholeContour).is_some()
    }

    /// Replaces the profile on its target, keeping the rest in application order.
    pub(crate) fn upsert_profile(&mut self, profile: EdgeProfile) {
        let mut profiles = self.edge_profiles.take().map(|stored| stored.into_vec()).unwrap_or_default();
        profiles.retain(|existing| existing.target() != profile.target());
        profiles.push(profile);
        self.edge_profiles = Some(profiles.into_boxed_slice());
    }

    /// Replaces every profile, used when a rectangle outline bakes into a ring.
    pub(crate) fn set_profiles(&mut self, profiles: Vec<EdgeProfile>) {
        self.edge_profiles = (!profiles.is_empty()).then(|| profiles.into_boxed_slice());
    }

    /// Removes the profile on one target; returns whether it was there.
    pub(crate) fn remove_profile(&mut self, target: ProfileTarget) -> bool {
        let Some(stored) = self.edge_profiles.take() else {
            return false;
        };
        let mut profiles = stored.into_vec();
        let before = profiles.len();
        profiles.retain(|existing| existing.target() != target);
        let removed = profiles.len() != before;
        if !profiles.is_empty() {
            self.edge_profiles = Some(profiles.into_boxed_slice());
        }
        removed
    }

    /// Clears every banding record and its order, used when a whole-contour profile trims them all.
    pub(crate) fn clear_all_banding(&mut self) {
        self.edge_banding.clear();
        self.corner_banding.clear();
        self.ring_banding.clear();
        self.band_order.clear();
    }

    /// Checks that every stored profile names a real target of this panel's own outline and that
    /// its section and span fit.
    pub(crate) fn validate_profiles(&self) -> Result<(), PanelError> {
        let profiles = self.edge_profiles();
        if profiles.len() > MAX_PANEL_PROFILES {
            return Err(PanelError::TooManyEdgeProfiles { found: profiles.len(), max: MAX_PANEL_PROFILES });
        }
        let ring = self.outline.contour();
        let segments = self.nominal_segments().ok();
        let mut seen = HashSet::new();
        let mut whole_contour = false;
        let mut main_edges = 0usize;
        for profile in profiles {
            let target = profile.target();
            if !seen.insert(target) {
                return Err(PanelError::DuplicateEdgeProfile { on: target });
            }
            let thickness = self.last_known_thickness;
            let Some(total) = profile.total_radius() else {
                return Err(PanelError::ProfileRadiusTooLarge { on: target, radius: profile.top_radius(), thickness });
            };
            if total > thickness {
                return Err(PanelError::ProfileRadiusTooLarge { on: target, radius: total, thickness });
            }
            match target {
                ProfileTarget::Edge { source } => match source {
                    EdgeRef::Rect { edge } => {
                        if ring.is_some() || !(1..=4).contains(&edge.get()) {
                            return Err(PanelError::UnsupportedEdgeProfile { on: target });
                        }
                    }
                    EdgeRef::Ring { segment } => {
                        let Some(ring) = ring else {
                            return Err(PanelError::UnsupportedEdgeProfile { on: target });
                        };
                        if ring.segment(segment).is_none() {
                            return Err(PanelError::UnsupportedEdgeProfile { on: target });
                        }
                    }
                },
                ProfileTarget::WholeContour => {
                    if profile.is_partial() {
                        return Err(PanelError::ProfileSpanOnWholeContour { on: target });
                    }
                }
                ProfileTarget::Cutout { machining } => {
                    let cutout = self.machining_by_id(machining).is_some_and(|entry| entry.cutout().is_some());
                    if !cutout {
                        return Err(PanelError::ProfileCutoutNotFound { machining });
                    }
                }
            }
            if let Some(source) = target.edge() {
                main_edges = main_edges.saturating_add(1);
                // A band on a profiled edge is trimmed away by evaluation rather than refused: a
                // worktop's banded ends take the postform profile and lose that band (X159).
                if self.bevel_at(source).is_some() {
                    return Err(PanelError::ProfileOnBeveledEdge { on: source });
                }
                if let (Some(segments), Some(edge_length)) = (
                    segments.as_ref(),
                    segments.as_ref().and_then(|segments| {
                        segments
                            .iter()
                            .find(|(_, source_of)| {
                                *source_of
                                    == match source {
                                        EdgeRef::Rect { edge } => SegmentSource::Edge(edge),
                                        EdgeRef::Ring { segment } => SegmentSource::Ring(segment),
                                    }
                            })
                            .map(|(segment, _)| Length::from_millimetres_f64(segment.length()))
                    }),
                ) {
                    let _ = segments;
                    let Some(edge_length) = edge_length else {
                        return Err(PanelError::ProfileSpanOutOfRange { on: target });
                    };
                    if profile.span_along(edge_length).is_err() {
                        return Err(PanelError::ProfileSpanOutOfRange { on: target });
                    }
                } else {
                    return Err(PanelError::ProfileSpanOutOfRange { on: target });
                }
            }
            if target == ProfileTarget::WholeContour {
                whole_contour = true;
            }
        }
        if whole_contour && main_edges > 0 {
            return Err(PanelError::ProfileOverlapsWholeContour { on: ProfileTarget::WholeContour });
        }
        if let Some(profile) = profiles.iter().find(|profile| profile.target() == ProfileTarget::WholeContour)
            && let Some(bevel) = self.bevels.first()
        {
            let _ = profile;
            return Err(PanelError::ProfileOnBeveledEdge { on: bevel.source() });
        }
        Ok(())
    }

    /// Checks that every stored bevel names a straight, unbanded edge of this panel's own outline.
    ///
    /// This is the record rule a loaded file must satisfy: an angle is validated by
    /// [`EdgeBevel::new`], and here the source must exist, be a line (an arc's end face is a ruled
    /// surface, not a plane) and carry no band.
    pub(crate) fn validate_bevels(&self) -> Result<(), PanelError> {
        let ring = self.outline.contour();
        let mut seen = HashSet::new();
        for bevel in &self.bevels {
            let source = bevel.source();
            if !seen.insert(source) {
                return Err(PanelError::DuplicateBevel { on: source });
            }
            match source {
                EdgeRef::Rect { edge } => {
                    if ring.is_some() || !(1..=4).contains(&edge.get()) {
                        return Err(PanelError::UnsupportedBevel { on: source });
                    }
                    if self.edge_bow(edge).is_some() {
                        return Err(PanelError::CurvedBevel { on: source });
                    }
                }
                EdgeRef::Ring { segment } => {
                    let Some(ring) = ring else {
                        return Err(PanelError::UnsupportedBevel { on: source });
                    };
                    let Some(stored) = ring.segment(segment) else {
                        return Err(PanelError::UnsupportedBevel { on: source });
                    };
                    if stored.is_arc() {
                        return Err(PanelError::CurvedBevel { on: source });
                    }
                }
            }
            if self.has_band_on(source) {
                return Err(PanelError::BandedBevel { on: source });
            }
            if self.profile_covers_edge(source) {
                return Err(PanelError::BevelOnProfiledEdge { on: source });
            }
        }
        Ok(())
    }

    /// Checks whether the bevels leave the far face as one positive piece.
    ///
    /// The body at height `z` is the core eroded by `z * tan(angle)` along every beveled edge, so
    /// the smallest face decides: the check erodes the core by every bevel's full setback and
    /// requires one piece with positive area. `Some` means the angles would empty the panel.
    ///
    /// `nominal_size` is the size `geometry` was resolved for, so a resize candidate is checked
    /// against the outline it would have and not the stored one.
    pub fn bevel_violation(
        &self,
        nominal_size: PanelNominalSize,
        geometry: &PanelGeometry,
    ) -> Result<Option<CoreViolation>, ProjectError> {
        if self.bevels.is_empty() {
            return Ok(None);
        }
        let segments = self.nominal_segments_for(nominal_size)?;
        let mut bands = Vec::with_capacity(self.bevels.len());
        for bevel in &self.bevels {
            let want = match bevel.source() {
                EdgeRef::Rect { edge } => SegmentSource::Edge(edge),
                EdgeRef::Ring { segment } => SegmentSource::Ring(segment),
            };
            let Some((Segment::Line(line), _)) = segments.iter().find(|(_, source)| *source == want) else {
                continue;
            };
            let Some(setback) = bevel.setback(geometry.thickness()) else {
                return Err(ProjectError::BevelRemovesBody { panel: self.id });
            };
            let distance = setback.millimetres_f64();
            if distance <= 0.0 {
                continue;
            }
            // The ring runs counter-clockwise, so the left normal points into the body.
            let inward = line.left_normal() * distance;
            let (start, end) = (line.start(), line.end());
            let points = vec![start, end, end + inward, start + inward];
            let band = Region::from_loops(points, Vec::new())
                .map_err(|_| ProjectError::BevelRemovesBody { panel: self.id })?;
            bands.push(band);
        }
        if bands.is_empty() {
            return Ok(None);
        }
        let remaining = subtract_regions(std::slice::from_ref(geometry.core_region()), &bands)?;
        if remaining.is_empty() {
            return Ok(Some(CoreViolation::Removed));
        }
        if remaining.len() > 1 {
            return Ok(Some(CoreViolation::Split));
        }
        if remaining.first().is_some_and(|region| region.area() <= 0.0) {
            return Ok(Some(CoreViolation::Removed));
        }
        Ok(None)
    }

    /// Corner treatments in application order.
    pub fn corner_features(&self) -> &[CornerFeature] {
        self.outline.corner_features()
    }

    /// Bowed edges in application order.
    pub fn edge_bows(&self) -> &[EdgeBow] {
        self.outline.edge_bows()
    }

    /// Whether the nominal outline is not a plain rectangle.
    pub fn has_contour_features(&self) -> bool {
        self.outline.has_contour_features()
    }

    /// Whether the panel has a shaped outline: a contour ring or a corner feature or a bow.
    pub fn has_shaped_outline(&self) -> bool {
        self.is_contour() || self.has_contour_features()
    }

    /// The corner treatment on a vertex, if present.
    pub fn corner_feature(&self, corner: VertexId) -> Option<CornerFeature> {
        self.corner_features().iter().copied().find(|feature| feature.corner() == corner)
    }

    /// The bow on an edge, if present.
    pub fn edge_bow(&self, edge: EdgeId) -> Option<EdgeBow> {
        self.edge_bows().iter().copied().find(|bow| bow.edge() == edge)
    }

    /// Resolves the geometry with the supplied panel thickness and fallback banding thicknesses.
    pub fn geometry(&self, thickness: Length) -> Result<PanelGeometry, PanelGeometryError> {
        self.geometry_for(self.nominal_size, thickness)
    }

    /// Resolves the geometry with a caller-provided banding thickness.
    ///
    /// The engine uses this to pass catalogue-resolved profiles without making the model read the
    /// catalogue. `band_thickness` is called once per banding path; a rectangular panel has one band
    /// per edge, while a tangent path counts once.
    pub fn geometry_with_banding<F>(
        &self,
        thickness: Length,
        band_thickness: F,
    ) -> Result<PanelGeometry, PanelGeometryError>
    where
        F: Fn(&BandingSpec) -> Length,
    {
        self.geometry_for_with(self.nominal_size, thickness, band_thickness)
    }

    /// Resolves the geometry for a different nominal size, used by a resize before mutation.
    ///
    /// Banding thickness comes from the stored fallbacks.
    pub fn geometry_for(
        &self,
        nominal_size: PanelNominalSize,
        thickness: Length,
    ) -> Result<PanelGeometry, PanelGeometryError> {
        self.geometry_for_with(nominal_size, thickness, |spec| spec.last_known_thickness())
    }

    /// Resolves geometry for a nominal size with a caller-provided banding thickness.
    ///
    /// The nominal outline is generated from the rectangle parameters or read from the stored ring,
    /// then offset once for included banding (the core) and once for non-included banding (the outer
    /// envelope). Both are kept as exact regions, so every later stage reads one representation.
    pub fn geometry_for_with<F>(
        &self,
        nominal_size: PanelNominalSize,
        thickness: Length,
        band_thickness: F,
    ) -> Result<PanelGeometry, PanelGeometryError>
    where
        F: Fn(&BandingSpec) -> Length,
    {
        validate_dimension("thickness", thickness, Panel::MAX_THICKNESS).map_err(PanelGeometryError::Dimension)?;
        for band in &self.edge_banding {
            if !(1..=4).contains(&band.edge().get()) {
                return Err(PanelGeometryError::UnsupportedEdge { edge: band.edge() });
            }
        }
        let core_contour =
            self.core_contour_for_with(nominal_size, &band_thickness).map_err(|_| PanelGeometryError::Contour)?;
        let overall_contour =
            self.outer_contour_for_with(nominal_size, &band_thickness).map_err(|_| PanelGeometryError::Contour)?;
        let core = Region::new(core_contour, Vec::new()).map_err(|_| PanelGeometryError::Contour)?;
        let overall = Region::new(overall_contour, Vec::new()).map_err(|_| PanelGeometryError::Contour)?;
        PanelGeometry::from_regions(core, overall, thickness)
    }

    /// Resolves geometry using the stored fallback thickness.
    pub fn geometry_with_fallbacks(&self) -> Result<PanelGeometry, PanelGeometryError> {
        self.geometry(self.last_known_thickness)
    }

    /// Moves the panel-local frame so its origin sits at `min`, keeping the world shape fixed.
    ///
    /// A contour edit can move the ring's minimum corner. The frame is anchored there (ADR 0009), so
    /// the ring is translated to zero, the placement moves by the inverse offset and the machining
    /// shifts with it. The pivot is derived from the frame: it is the base corner, always zero, so
    /// it is reset rather than shifted (ADR 0083). The world-space geometry and every machining
    /// point therefore do not move.
    pub(crate) fn move_frame_to(&mut self, min: [i64; 2]) -> Result<(), ProjectError> {
        if min == [0, 0] {
            // The frame did not move; the pivot is symbolic anyway, so make the invariant explicit.
            self.pivot_local = PivotLocal::ZERO;
            return Ok(());
        }
        let x = Length::from_micrometres(min[0]);
        let y = Length::from_micrometres(min[1]);
        let offset = DVec3::new(x.millimetres_f64(), y.millimetres_f64(), 0.0);
        let frame = self.frame_placement().map_err(|_| ProjectError::PanelOutlineFrame { panel: self.id })?;
        let translation = self.placement.translation() + frame.rotation() * offset;
        let placement = Placement::new(translation, self.placement.rotation())
            .map_err(|_| ProjectError::PanelOutlineFrame { panel: self.id })?;
        // Build the shifted machining beside the old one so a refusal leaves the panel untouched.
        let mut machining = self.machining.clone();
        let shift = [
            Length::ZERO.checked_sub(x).ok_or(ProjectError::PanelOutlineFrame { panel: self.id })?,
            Length::ZERO.checked_sub(y).ok_or(ProjectError::PanelOutlineFrame { panel: self.id })?,
        ];
        for entry in &mut machining {
            let Some(cutout) = entry.cutout_mut() else {
                continue;
            };
            let shape = match cutout.shape() {
                CutoutShape::Rectangle(rect) => {
                    let cut_x = rect.x().checked_sub(x).ok_or(ProjectError::PanelOutlineFrame { panel: self.id })?;
                    let cut_y = rect.y().checked_sub(y).ok_or(ProjectError::PanelOutlineFrame { panel: self.id })?;
                    CutoutShape::Rectangle(
                        PanelRect::new(cut_x, cut_y, rect.width(), rect.height())
                            .map_err(|_| ProjectError::PanelOutlineFrame { panel: self.id })?,
                    )
                }
                CutoutShape::Contour(contour) => CutoutShape::Contour(
                    contour.translated(shift).map_err(|_| ProjectError::PanelOutlineFrame { panel: self.id })?,
                ),
            };
            cutout.set_shape(shape);
        }
        self.placement = placement;
        self.pivot_local = PivotLocal::ZERO;
        self.machining = machining;
        Ok(())
    }

    pub(crate) fn upsert_corner_feature(&mut self, feature: CornerFeature) {
        let PanelOutline::Rect { corner_features, .. } = &mut self.outline else {
            return;
        };
        let corner = feature.corner();
        corner_features.retain(|existing| existing.corner() != corner);
        corner_features.push(feature);
    }

    pub(crate) fn remove_corner_feature(&mut self, corner: VertexId) -> bool {
        let PanelOutline::Rect { corner_features, .. } = &mut self.outline else {
            return false;
        };
        let before = corner_features.len();
        corner_features.retain(|existing| existing.corner() != corner);
        corner_features.len() != before
    }

    pub(crate) fn upsert_edge_bow(&mut self, bow: EdgeBow) {
        let PanelOutline::Rect { edge_bows, .. } = &mut self.outline else {
            return;
        };
        let edge = bow.edge();
        edge_bows.retain(|existing| existing.edge() != edge);
        edge_bows.push(bow);
    }

    pub(crate) fn remove_edge_bow(&mut self, edge: EdgeId) -> bool {
        let PanelOutline::Rect { edge_bows, .. } = &mut self.outline else {
            return false;
        };
        let before = edge_bows.len();
        edge_bows.retain(|existing| existing.edge() != edge);
        edge_bows.len() != before
    }

    pub(crate) fn upsert_corner_banding(&mut self, band: CornerBanding) {
        let corner = band.corner();
        self.corner_banding.retain(|existing| existing.corner() != corner);
        self.corner_banding.push(band);
    }

    pub(crate) fn remove_corner_banding(&mut self, corner: VertexId) -> bool {
        let before = self.corner_banding.len();
        self.corner_banding.retain(|existing| existing.corner() != corner);
        self.corner_banding.len() != before
    }

    pub(crate) fn remove_ring_banding(&mut self, segment: ContourSegmentId) -> bool {
        let before = self.ring_banding.len();
        self.ring_banding.retain(|existing| existing.segment() != segment);
        self.ring_banding.len() != before
    }
}

/// Why a serialized panel cannot be read as the current schema.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum PanelError {
    /// A stored dimension is not usable.
    #[error(transparent)]
    Dimension(#[from] PanelDimensionError),
    /// A stored bend does not describe an arc of the panel's developed length.
    #[error(transparent)]
    Bend(#[from] BendError),
    /// A panel stores a bend form whose developed size is not its stored size.
    #[error("bent panel stores size {stored:?}, but its bend form develops to {derived:?}")]
    BendSizeMismatch {
        /// The size the panel stores.
        stored: PanelNominalSize,
        /// The size the form derives.
        derived: PanelNominalSize,
    },
    /// A contour panel's ring bounds differ from the developed size a bend form would create.
    #[error("contour panel bounds are {stored:?}, but its bend form develops to {derived:?}")]
    BendResizesContour {
        /// The contour bounds.
        stored: PanelNominalSize,
        /// The size the form derives.
        derived: PanelNominalSize,
    },
    /// A corner feature was stored twice for the same corner.
    #[error("panel has duplicate corner feature on corner {corner}")]
    DuplicateCornerFeature {
        /// The duplicated corner.
        corner: VertexId,
    },
    /// An edge bow was stored twice for the same edge.
    #[error("panel has duplicate bow on edge {edge}")]
    DuplicateEdgeBow {
        /// The duplicated edge.
        edge: EdgeId,
    },
    /// A corner feature uses a corner outside the rectangular outline.
    #[error("panel corner feature uses unsupported corner {corner}")]
    UnsupportedCornerFeature {
        /// The rejected corner.
        corner: VertexId,
    },
    /// A bow uses an edge outside the rectangular outline.
    #[error("panel bow uses unsupported edge {edge}")]
    UnsupportedEdgeBow {
        /// The rejected edge.
        edge: EdgeId,
    },
    /// Corner banding was stored twice for the same corner.
    #[error("panel has duplicate corner banding on corner {corner}")]
    DuplicateCornerBanding {
        /// The duplicated corner.
        corner: VertexId,
    },
    /// Corner banding uses a corner outside the rectangular outline.
    #[error("panel corner banding uses unsupported corner {corner}")]
    UnsupportedCornerBanding {
        /// The rejected corner.
        corner: VertexId,
    },
    /// A contour outline does not start at the panel-local zero corner.
    #[error("panel contour starts at {start:?} micrometres, not at the panel zero corner")]
    ContourNotAnchored {
        /// The minimum corner of the ring, in micrometres.
        start: [i64; 2],
    },
    /// A contour outline is not a usable panel size.
    #[error("panel contour measures {length} by {width} micrometres, which is not a usable panel size")]
    ContourSize {
        /// The ring's extent along X, in micrometres.
        length: i64,
        /// The ring's extent along Y, in micrometres.
        width: i64,
    },
    /// A contour panel stores a nominal size that its ring does not have.
    #[error("panel contour bounds are {contour:?}, but the panel stores {stored:?}")]
    ContourSizeMismatch {
        /// The size the panel stores.
        stored: PanelNominalSize,
        /// The size of the ring's bounds.
        contour: PanelNominalSize,
    },
    /// A contour panel stored edge or corner banding, which belongs to a rectangle.
    #[error("a contour panel cannot carry edge or corner banding, only ring banding")]
    ContourWithBanding,
    /// A contour panel stored end trims, whose four nominal ends a ring does not have.
    #[error("a contour panel has no nominal ends, so it cannot carry end trims")]
    ContourWithTrims,
    /// A rectangular panel stored banding against contour ring segments.
    #[error("a rectangular panel cannot carry banding on a contour ring segment")]
    RectWithRingBanding,
    /// Two ring banding records name the same segment.
    #[error("panel has duplicate ring banding on segment {segment}")]
    DuplicateRingBanding {
        /// The duplicated ring segment.
        segment: ContourSegmentId,
    },
    /// A ring banding record names a segment the stored ring does not have.
    #[error("panel ring banding uses unsupported segment {segment}")]
    UnsupportedRingBanding {
        /// The rejected ring segment.
        segment: ContourSegmentId,
    },
    /// A stored machining record pairs an operation with an anchor it cannot use.
    #[error("machining {machining} cannot be anchored to {anchor:?}")]
    MachiningAnchorUnsupported {
        /// The record that cannot be anchored.
        machining: MachiningId,
        /// The rejected anchor.
        anchor: MachiningAnchor,
    },
    /// Two bevels name the same outline edge.
    #[error("panel has duplicate bevel on {on}")]
    DuplicateBevel {
        /// The duplicated outline edge.
        on: EdgeRef,
    },
    /// A bevel names an edge or ring segment this panel's outline does not have.
    #[error("panel bevel uses unsupported {on}")]
    UnsupportedBevel {
        /// The rejected outline edge.
        on: EdgeRef,
    },
    /// A bevel names a curved segment, whose end face is not a plane.
    #[error("panel bevel on {on} is refused: the segment is curved")]
    CurvedBevel {
        /// The rejected outline edge.
        on: EdgeRef,
    },
    /// A beveled edge also carries an edge band, which would follow the nominal edge.
    #[error("panel bevel on {on} is refused while the edge is banded")]
    BandedBevel {
        /// The outline edge that carries both records.
        on: EdgeRef,
    },
    /// Two end profiles name the same target.
    #[error("panel has duplicate end profile on {on}")]
    DuplicateEdgeProfile {
        /// The duplicated target.
        on: ProfileTarget,
    },
    /// An end profile names a target this panel's outline does not have, or one not yet evaluated.
    #[error("panel end profile uses unsupported {on}")]
    UnsupportedEdgeProfile {
        /// The rejected target.
        on: ProfileTarget,
    },
    /// An edge profile and a bevel name the same outline edge.
    #[error("panel end profile on {on} is refused while the edge is beveled")]
    ProfileOnBeveledEdge {
        /// The outline edge that carries both records.
        on: EdgeRef,
    },
    /// A bevel names an edge that already carries an end profile.
    #[error("panel bevel on {on} is refused while the edge carries an end profile")]
    BevelOnProfiledEdge {
        /// The outline edge that carries both records.
        on: EdgeRef,
    },
    /// A profile section is thicker than the panel.
    #[error("panel end profile on {on} has radius {radius} over the panel thickness {thickness}")]
    ProfileRadiusTooLarge {
        /// The target that carries the profile.
        on: ProfileTarget,
        /// The radii together.
        radius: Length,
        /// The panel thickness.
        thickness: Length,
    },
    /// A profile's partial span does not fit the edge it names.
    #[error("panel end profile on {on} does not fit its edge")]
    ProfileSpanOutOfRange {
        /// The target whose span is refused.
        on: ProfileTarget,
    },
    /// A whole-contour profile was given an offset or length.
    #[error("panel whole-contour profile on {on} cannot be partial")]
    ProfileSpanOnWholeContour {
        /// The whole-contour target.
        on: ProfileTarget,
    },
    /// A edge profile and a whole-contour profile cover the same main contour.
    #[error("panel end profile on {on} overlaps edge profiles")]
    ProfileOverlapsWholeContour {
        /// The whole-contour target.
        on: ProfileTarget,
    },
    /// A cutout profile names a machining record that is not a cutout.
    #[error("panel end profile names cutout {machining}, which is not a cutout")]
    ProfileCutoutNotFound {
        /// The missing or foreign machining id.
        machining: MachiningId,
    },
    /// A panel stores more end profiles than the cap allows.
    #[error("panel carries {found} end profiles; at most {max} are supported")]
    TooManyEdgeProfiles {
        /// How many records the panel stores.
        found: usize,
        /// The largest supported number.
        max: usize,
    },
}

/// Serialized form of [`Panel`]: the current layout, and nothing else.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PanelWire {
    id: Id,
    name: String,
    kind: PanelType,
    nominal_size: PanelNominalSize,
    #[serde(default)]
    outline: PanelOutline,
    #[serde(default)]
    bend: Option<BentForm>,
    #[serde(default)]
    material: Option<ItemId>,
    #[serde(default)]
    render_material: Option<Appearance>,
    #[serde(default)]
    decor: Option<DecorMapping>,
    #[serde(default)]
    decor_direction: Option<DecorDirection>,
    last_known_thickness: Length,
    placement: Placement,
    #[serde(default)]
    pivot_local: PivotLocal,
    #[serde(default)]
    machining: Vec<Machining>,
    #[serde(default)]
    edge_banding: Vec<EdgeBanding>,
    #[serde(default)]
    corner_banding: Vec<CornerBanding>,
    #[serde(default)]
    ring_banding: Vec<RingBanding>,
    #[serde(default)]
    band_order: Vec<SegmentSource>,
    #[serde(default)]
    bevels: Vec<EdgeBevel>,
    #[serde(default)]
    edge_profiles: Vec<EdgeProfile>,
    trims: PanelTrims,
    #[serde(default)]
    properties: Properties,
}

impl TryFrom<PanelWire> for Panel {
    type Error = PanelError;

    fn try_from(wire: PanelWire) -> Result<Self, Self::Error> {
        let outline = wire.outline;
        validate_contour_features(outline.corner_features(), outline.edge_bows())?;
        validate_corner_banding(&wire.corner_banding)?;
        match &outline {
            PanelOutline::Contour { contour } => {
                if !wire.edge_banding.is_empty() || !wire.corner_banding.is_empty() {
                    return Err(PanelError::ContourWithBanding);
                }
                if !wire.trims.is_zero() {
                    return Err(PanelError::ContourWithTrims);
                }
                validate_ring_banding(contour, &wire.ring_banding)?;
                let contour_size = contour_nominal_size(contour)?;
                if contour_size != wire.nominal_size {
                    return Err(PanelError::ContourSizeMismatch { stored: wire.nominal_size, contour: contour_size });
                }
            }
            PanelOutline::Rect { .. } => {
                if !wire.ring_banding.is_empty() {
                    return Err(PanelError::RectWithRingBanding);
                }
            }
        }
        let mut panel =
            Self::new(wire.id, wire.name, wire.nominal_size, wire.material, wire.last_known_thickness, wire.placement)?;
        panel.set_kind(wire.kind);
        validate_machining_records(&wire.machining)?;
        panel.outline = outline;
        panel.pivot_local = wire.pivot_local;
        panel.machining = wire.machining;
        panel.edge_banding = wire.edge_banding;
        panel.corner_banding = wire.corner_banding;
        panel.ring_banding = wire.ring_banding;
        panel.band_order =
            normalize_band_order(wire.band_order, &panel.edge_banding, &panel.corner_banding, &panel.ring_banding);
        panel.bevels = wire.bevels;
        panel.edge_profiles = (!wire.edge_profiles.is_empty()).then(|| wire.edge_profiles.into_boxed_slice());
        panel.validate_bevels()?;
        panel.validate_profiles()?;
        panel.trims = wire.trims;
        panel.properties = wire.properties;
        panel.render_material = wire.render_material;
        panel.decor = wire.decor;
        panel.decor_direction = wire.decor_direction;
        if let Some(form) = wire.bend {
            panel.restore_bend(form)?;
        }
        Ok(panel)
    }
}

/// Checks that every stored machining record accepts the anchor it carries.
///
/// The rule comes from the kind's descriptor, so a cutout cannot be stored on an edge and a later
/// edge operation is accepted without touching this function. A file that pairs an operation with a
/// foreign anchor is a readable error, not an operation the evaluator silently ignores.
fn validate_machining_records(machining: &[Machining]) -> Result<(), PanelError> {
    for entry in machining {
        if !entry.params().descriptor().capabilities().accepts_anchor(entry.anchor()) {
            return Err(PanelError::MachiningAnchorUnsupported { machining: entry.id(), anchor: entry.anchor() });
        }
    }
    Ok(())
}

/// The nominal size a contour ring occupies, refusing a ring that is not anchored at zero.
///
/// The ring is the outline of the panel, so its minimum corner is the panel-local zero and its
/// bounds are the nominal size. The constructor and the file reader both go through this check, so
/// a hand-edited file cannot anchor a panel somewhere else.
fn contour_nominal_size(contour: &Contour) -> Result<PanelNominalSize, PanelError> {
    let (min, max) = contour.bounds_micrometres();
    if min != [0, 0] {
        return Err(PanelError::ContourNotAnchored { start: min });
    }
    let length = max[0].checked_sub(min[0]).ok_or(PanelError::ContourSize { length: max[0], width: max[1] })?;
    let width = max[1].checked_sub(min[1]).ok_or(PanelError::ContourSize { length: max[0], width: max[1] })?;
    PanelNominalSize::new(Length::from_micrometres(length), Length::from_micrometres(width))
        .map_err(|_| PanelError::ContourSize { length, width })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    use geom::{DQuat, DVec3};

    use crate::fixtures::*;

    #[test]
    fn a_panel_created_from_a_contour_keeps_its_ring() {
        let contour = rectangle_contour(700, 500);
        let panel = Panel::new_contour(
            Id::new(2).expect("id"),
            "Shelf",
            contour.clone(),
            None,
            sample_thickness(),
            Placement::IDENTITY,
        )
        .expect("contour panel");

        assert!(panel.is_contour());
        assert_eq!(panel.outline_contour(), Some(&contour));
        assert_eq!(panel.nominal_size(), sample_nominal(), "the nominal size is the ring's bounds");
        assert!(!panel.has_contour_features(), "a ring is not shaped by corner features");
        assert!(!panel.has_banding());

        let geometry = panel.geometry_with_fallbacks().expect("contour geometry");
        assert_eq!(geometry.core_x(), Length::ZERO);
        assert_eq!(geometry.core_length(), millimetres(700));
        assert_eq!(geometry.overall_width(), millimetres(500));

        let text = serde_json::to_string(&panel).expect("serialize panel");
        assert!(text.contains("\"kind\":\"contour\""), "the ring is written as a contour outline: {text}");
        let decoded: Panel = serde_json::from_str(&text).expect("deserialize panel");
        assert_eq!(decoded, panel);
    }

    #[test]
    fn a_contour_panel_rejects_a_ring_that_does_not_start_at_zero() {
        let moved = Contour::from_polygon(vec![
            [millimetres(10), millimetres(10)],
            [millimetres(110), millimetres(10)],
            [millimetres(110), millimetres(60)],
            [millimetres(10), millimetres(60)],
        ])
        .expect("ring");

        assert_eq!(
            Panel::new_contour(Id::new(2).expect("id"), "Moved", moved, None, sample_thickness(), Placement::IDENTITY),
            Err(PanelError::ContourNotAnchored { start: [10_000, 10_000] })
        );
    }

    #[test]
    fn replacing_a_contour_outline_reanchors_the_frame_and_keeps_the_world_shape() {
        let contour = rectangle_contour(700, 500);
        let panel_id = Id::new(2).expect("id");
        let placement = Placement::new(DVec3::new(100.0, 20.0, 30.0), DQuat::from_rotation_z(0.25)).expect("placement");
        let panel = Panel::new_contour(panel_id, "Shelf", contour.clone(), None, sample_thickness(), placement)
            .expect("contour panel");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![panel.into()]);
        let mut project = Project::new(root).expect("valid project");
        let cutout_rect =
            PanelRect::new(millimetres(10), millimetres(10), millimetres(100), millimetres(50)).expect("rect");
        project
            .add_cutout(panel_id, CutoutShape::Rectangle(cutout_rect), CutoutDepth::Through, FaceSide::A)
            .expect("cutout");

        let before_world = project.world_placement(panel_id).expect("world placement");
        let before_cutout = cutout_world_corners(cutout_rect, before_world);

        // The user edits the ring in the panel's current frame: the ring grows past its old zero, so
        // its minimum corner lands at (-100, -50) and the panel must re-anchor there.
        let edited = ring(-100, -50, 800, 600);
        let input_points = edited.sampled_points(1_000.0).expect("sampled points");
        let input_world: Vec<DVec3> = input_points
            .iter()
            .map(|point| {
                before_world.transform_point(DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), 0.0))
            })
            .collect();
        let min = [-100.0, -50.0];
        let new_base = before_world.transform_point(DVec3::new(min[0], min[1], 0.0));
        project.set_panel_outline(panel_id, edited).expect("replace the outline");

        let panel = project.panel(panel_id).expect("panel");
        let ring = panel.outline_contour().expect("ring");
        assert_eq!(ring.bounds_micrometres().0, [0, 0], "the ring is anchored at the panel zero");
        assert_eq!(panel.nominal_size(), PanelNominalSize::new(millimetres(800), millimetres(600)).expect("new size"));
        assert!(panel.pivot_local().is_zero(), "a panel's pivot is derived and always its base corner");
        let after_world = project.world_placement(panel_id).expect("world placement");
        assert!(
            (after_world.translation() - new_base).length() < 1.0e-9,
            "the translation is the world position of the new base corner: {:?} vs {new_base:?}",
            after_world.translation()
        );
        assert!((after_world.rotation() - before_world.rotation()).length() < 1.0e-9, "the turn is untouched");
        let after_pivot = project.pivot_world(panel_id).expect("world pivot");
        assert!((after_pivot - new_base).length() < 1.0e-9, "the world pivot is the world base corner");
        let old_zero = after_world.transform_point(DVec3::new(100.0, 50.0, 0.0));
        assert!((old_zero - before_world.translation()).length() < 1.0e-9, "the old zero corner keeps its world place");

        // Every point the user drew keeps its world position after the re-anchoring.
        let after_points = ring.sampled_points(1_000.0).expect("sampled points");
        assert_eq!(input_world.len(), after_points.len());
        for expected_world in &input_world {
            let closest = after_points
                .iter()
                .map(|point| {
                    let world = after_world.transform_point(DVec3::new(
                        point[0].millimetres_f64(),
                        point[1].millimetres_f64(),
                        0.0,
                    ));
                    (*expected_world - world).length()
                })
                .fold(f64::INFINITY, f64::min);
            assert!(closest < 1.0e-6, "a world vertex moved by {closest} mm at {expected_world:?}");
        }
        let moved_rect = project.panel(panel_id).expect("panel").machining()[0].cutout().expect("cutout").shape();
        let CutoutShape::Rectangle(moved_rect) = moved_rect else {
            panic!("the cutout stayed a rectangle");
        };
        let after_cutout = cutout_world_corners(*moved_rect, after_world);
        for (before, after) in before_cutout.iter().zip(&after_cutout) {
            assert!((*before - *after).length() < 1.0e-6, "a machining point moved: {before:?} -> {after:?}");
        }
    }

    fn cutout_world_corners(rect: PanelRect, placement: Placement) -> Vec<DVec3> {
        let x = rect.x().millimetres_f64();
        let y = rect.y().millimetres_f64();
        let width = rect.width().millimetres_f64();
        let height = rect.height().millimetres_f64();
        [[x, y], [x + width, y], [x + width, y + height], [x, y + height]]
            .iter()
            .map(|point| placement.transform_point(DVec3::new(point[0], point[1], 0.0)))
            .collect()
    }

    #[test]
    fn a_rectangle_panel_never_takes_a_contour_outline() {
        let mut project = sample_project();
        let id = Id::new(2).expect("id");
        assert_eq!(
            project.set_panel_outline(id, rectangle_contour(100, 100)),
            Err(ProjectError::PanelNotContour { id })
        );
        assert_eq!(project.panel(id).expect("panel").outline(), &PanelOutline::default());
    }

    #[test]
    fn a_bad_outline_edit_leaves_the_panel_and_revision_alone() {
        let contour = rectangle_contour(700, 500);
        let panel_id = Id::new(2).expect("id");
        let panel =
            Panel::new_contour(panel_id, "Shelf", contour.clone(), None, sample_thickness(), Placement::IDENTITY)
                .expect("contour panel");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![panel.into()]);
        let mut project = Project::new(root).expect("valid project");
        let revision = project.revision();
        let too_long = Contour::from_polygon(vec![
            [millimetres(-600_000), millimetres(0)],
            [millimetres(600_000), millimetres(0)],
            [millimetres(600_000), millimetres(500)],
            [millimetres(-600_000), millimetres(500)],
        ])
        .expect("a ring inside the coordinate limit but wider than a panel");
        assert!(project.set_panel_outline(panel_id, too_long).is_err(), "a ring wider than a panel is refused");
        assert_eq!(project.revision(), revision);
        assert_eq!(project.panel(panel_id).expect("panel").outline_contour(), Some(&contour));
    }

    #[test]
    fn an_outline_edit_may_not_drop_a_banded_segment() {
        let contour = rectangle_contour(700, 500);
        let panel_id = Id::new(2).expect("id");
        let panel =
            Panel::new_contour(panel_id, "Shelf", contour.clone(), None, sample_thickness(), Placement::IDENTITY)
                .expect("contour panel");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![panel.into()]);
        let mut project = Project::new(root).expect("valid project");
        let segment = contour.id_at(0).expect("segment");
        let band =
            RingBanding::new(segment, sample_material(), false, millimetres(2), millimetres(20)).expect("ring band");
        project.set_ring_banding(panel_id, band).expect("band the ring");
        let (split, inserted) =
            contour.split_segment(segment, [millimetres(350), millimetres(0)]).expect("split the bottom edge");
        project.set_panel_outline(panel_id, split.clone()).expect("apply the split");
        let band =
            RingBanding::new(inserted, sample_material(), false, millimetres(2), millimetres(20)).expect("ring band");
        project.set_ring_banding(panel_id, band).expect("band the new segment");
        assert_eq!(
            project.set_panel_outline(panel_id, contour),
            Err(ProjectError::Panel(PanelError::UnsupportedRingBanding { segment: inserted }))
        );
        assert_eq!(project.panel(panel_id).expect("panel").outline_contour(), Some(&split));
        assert!(project.panel(panel_id).expect("panel").ring_banding_at(inserted).is_some());
    }

    #[test]
    fn a_contour_panel_refuses_a_foreign_size_and_rectangle_banding() {
        let panel = Panel::new_contour(
            Id::new(2).expect("id"),
            "Shelf",
            rectangle_contour(700, 500),
            None,
            sample_thickness(),
            Placement::IDENTITY,
        )
        .expect("contour panel");
        let text = serde_json::to_string(&panel).expect("serialize panel");
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");

        let mut sized = value.clone();
        sized["nominal_size"]["length"] = serde_json::json!(800_000);
        let error = serde_json::from_value::<Panel>(sized).expect_err("the size must match the ring");
        assert!(error.to_string().contains("contour bounds"), "error was {error}");

        let mut banded = value;
        banded["edge_banding"] = serde_json::json!([{
            "edge": 1,
            "material": "1-1",
            "included_in_size": true,
            "last_known_thickness": 2_000,
            "last_known_width": 20_000,
        }]);
        let error = serde_json::from_value::<Panel>(banded).expect_err("rectangle banding is not a ring");
        assert!(error.to_string().contains("contour panel cannot carry edge or corner banding"), "error was {error}");

        // A ring has no four nominal ends, so a stored trim is a number nothing reads: the file is
        // refused instead of loading a board that ignores one of its fields (N31, ADR 0240).
        let mut trimmed = serde_json::to_value(&panel).expect("json");
        trimmed["trims"] = serde_json::json!({ "bottom": 2_000, "right": 0, "top": 0, "left": 0 });
        let error = serde_json::from_value::<Panel>(trimmed).expect_err("a ring carries no trims");
        assert!(error.to_string().contains("cannot carry end trims"), "error was {error}");
    }

    #[test]
    fn a_panel_created_from_a_moved_scene_contour_is_anchored() {
        let moved = Contour::from_polygon(vec![
            [millimetres(10), millimetres(10)],
            [millimetres(110), millimetres(10)],
            [millimetres(110), millimetres(60)],
            [millimetres(10), millimetres(60)],
        ])
        .expect("ring");
        let source_id = Id::new(5).expect("id");
        let constructive = Constructive::extrude(moved.clone().into(), millimetres(18)).expect("constructive object");
        let source = Object::new(source_id, "Counter", Placement::IDENTITY, Geometry::Constructive(constructive));
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![source.into()]);
        let mut project = Project::new(root).expect("valid project");

        assert_eq!(project.object_contour(source_id).expect("source contour"), moved);
        project.validate_panel_contour(project.root().id(), source_id).expect("a valid ring");

        let panel_id = project
            .add_panel_contour(project.root().id(), "Top", &moved, None, sample_thickness(), Placement::IDENTITY)
            .expect("contour panel");
        let panel = project.panel(panel_id).expect("panel");
        let ring = panel.outline_contour().expect("ring");
        assert_eq!(ring.bounds_micrometres(), ([0, 0], [100_000, 50_000]));
        assert_eq!(panel.nominal_size(), PanelNominalSize::new(millimetres(100), millimetres(50)).expect("size"));
        assert_eq!(panel.placement().translation(), DVec3::new(10.0, 10.0, 0.0), "the base corner is the local zero");
        assert!(panel.pivot_local().is_zero(), "the local zero is the pivot");
        assert_eq!(
            project.pivot_world(panel_id).expect("world pivot"),
            DVec3::new(10.0, 10.0, 0.0),
            "the world pivot sits on the source contour's base corner"
        );
        assert_eq!(
            ring.entries().iter().map(|entry| entry.id()).collect::<Vec<_>>(),
            moved.entries().iter().map(|entry| entry.id()).collect::<Vec<_>>(),
            "segment ids travel with their curves"
        );
        let panel_world = project.world_placement(panel_id).expect("world placement");
        assert_eq!(
            panel_world.transform_point(DVec3::ZERO),
            DVec3::new(10.0, 10.0, 0.0),
            "the placement places the base corner, so no world point moved"
        );
        let source_world = project.world_placement(source_id).expect("source world");
        let source_points = moved.sampled_points(1_000.0).expect("source points");
        let panel_points = ring.sampled_points(1_000.0).expect("panel points");
        assert_eq!(source_points.len(), panel_points.len());
        for (source, panel) in source_points.iter().zip(&panel_points) {
            let world = |point: [Length; 2], placement: Placement| {
                placement.transform_point(DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), 0.0))
            };
            assert!(
                (world(*source, source_world) - world(*panel, panel_world)).length() < 1e-3,
                "{source:?} moved to {panel:?}"
            );
        }

        let mesh_id = project
            .add_object(project.root().id(), "Mesh", Placement::IDENTITY, Geometry::mesh(box_mesh()))
            .expect("mesh object");
        assert_eq!(
            project.validate_panel_contour(project.root().id(), mesh_id),
            Err(ProjectError::NotConstructiveObject { id: mesh_id })
        );
        let missing = Id::new(999).expect("id");
        assert_eq!(
            project.validate_panel_contour(project.root().id(), missing),
            Err(ProjectError::NodeNotFound { id: missing })
        );
        assert_eq!(
            project.validate_panel_contour(missing, source_id),
            Err(ProjectError::ContainerNotFound { id: missing })
        );
    }

    #[test]
    fn a_panel_file_without_an_outline_loads_as_a_rectangle() {
        let text = serde_json::to_string(&sample_panel(Id::new(2).expect("id"), "Shelf")).expect("serialize panel");
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(value["outline"], serde_json::json!({ "kind": "rect" }));
        value.as_object_mut().expect("panel object").remove("outline");

        let panel: Panel = serde_json::from_value(value).expect("a panel without an outline is a rectangle");
        assert!(!panel.is_contour());
        assert_eq!(panel.nominal_size(), sample_nominal());
        assert_eq!(panel.outline_contour(), None);
    }

    #[test]
    fn corner_features_and_bows_survive_a_project_round_trip() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let corner =
            CornerFeature::new(RectCorner::TopRight.id(), CornerFeatureKind::Radius { radius: millimetres(25) })
                .expect("corner feature");
        project.set_corner_feature(panel_id, corner).expect("set corner");
        project
            .set_edge_bow(panel_id, EdgeBow::new(RectEdge::Top.id(), millimetres(12)).expect("bow"))
            .expect("set bow");

        let panel = project.panel(panel_id).expect("panel");
        assert!(panel.has_contour_features());
        assert_eq!(panel.corner_feature(RectCorner::TopRight.id()), Some(corner));
        assert_eq!(panel.edge_bow(RectEdge::Top.id()).expect("bow").sagitta(), millimetres(12));

        let text = serde_json::to_string(&project).expect("serialize project");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize project");
        assert_eq!(decoded, project);

        let geometry = panel.geometry_with_fallbacks().expect("contour geometry");
        assert_eq!(geometry.core_length(), millimetres(700));
        assert_eq!(geometry.core_width(), millimetres(512));
        assert_eq!(geometry.overall_width(), millimetres(512));
    }

    #[test]
    fn shaping_keeps_banding_and_machining() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let corner = CornerFeature::new(
            RectCorner::BottomLeft.id(),
            CornerFeatureKind::Chamfer { incoming: millimetres(10), outgoing: millimetres(20) },
        )
        .expect("corner feature");

        project
            .add_cutout(
                panel_id,
                CutoutShape::Rectangle(sample_rect(10, 10, 100, 50)),
                CutoutDepth::Through,
                FaceSide::A,
            )
            .expect("cutout on the rectangular panel");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Bottom.id(), sample_material(), true, millimetres(2), millimetres(20))
                    .expect("banding"),
            )
            .expect("set banding");
        project.set_corner_feature(panel_id, corner).expect("shape a banded panel with machining");
        let panel = project.panel(panel_id).expect("panel");
        assert!(panel.has_contour_features());
        assert_eq!(panel.machining().len(), 1);
        assert!(panel.edge_banding().iter().any(|band| band.edge() == RectEdge::Bottom.id()));
        panel.geometry_with_fallbacks().expect("shaped geometry with machining");

        // Machining no longer depends on the outline kind: a shaped, banded panel takes a new
        // cutout through the same validation as a rectangle.
        let added = project
            .add_cutout(
                panel_id,
                CutoutShape::Rectangle(sample_rect(200, 200, 100, 50)),
                CutoutDepth::Through,
                FaceSide::A,
            )
            .expect("cutout on a shaped panel");
        let panel = project.panel(panel_id).expect("panel");
        assert_eq!(panel.machining().len(), 2);
        assert!(panel.machining().iter().any(|machining| machining.id() == added));
    }

    #[test]
    fn panels_load_without_machining() {
        let panel = sample_panel(Id::new(2).expect("id"), "Shelf");
        let mut value = serde_json::to_value(&panel).expect("serialize panel");
        value.as_object_mut().expect("panel is an object").remove("machining");
        let decoded: Panel = serde_json::from_value(value).expect("older panel without machining");
        assert_eq!(decoded, panel);
        assert!(decoded.machining().is_empty());
    }

    #[test]
    fn a_stored_bevel_must_name_one_straight_unbanded_edge() {
        let panel = sample_panel(Id::new(2).expect("id"), "Shelf");
        let value = serde_json::to_value(&panel).expect("serialize panel");
        let bevel = |edge: u32| serde_json::json!([{"source": {"kind": "rect", "edge": edge}, "angle": 45_000}]);

        // One record per source.
        let mut duplicate = value.clone();
        duplicate["bevels"] = serde_json::json!([
            {"source": {"kind": "rect", "edge": 1}, "angle": 45_000},
            {"source": {"kind": "rect", "edge": 1}, "angle": 30_000}
        ]);
        let error = serde_json::from_value::<Panel>(duplicate).expect_err("one bevel per edge");
        assert!(error.to_string().contains("duplicate bevel on edge 1"), "{error}");

        // The source must be an edge of the rectangular outline.
        let mut unsupported = value.clone();
        unsupported["bevels"] = bevel(5);
        let error = serde_json::from_value::<Panel>(unsupported).expect_err("edge 5 is not a rectangle edge");
        assert!(error.to_string().contains("unsupported edge 5"), "{error}");

        // A rectangular panel has no ring segment to name.
        let mut foreign = value.clone();
        foreign["bevels"] = serde_json::json!([{"source": {"kind": "ring", "segment": 1}, "angle": 45_000}]);
        let error = serde_json::from_value::<Panel>(foreign).expect_err("a rectangle has no ring segment");
        assert!(error.to_string().contains("unsupported ring segment 1"), "{error}");

        // A bevel and a band cannot share an edge.
        let mut banded = value.clone();
        banded["bevels"] = bevel(1);
        banded["edge_banding"] = serde_json::json!([{
            "edge": 1,
            "material": "1-1",
            "included_in_size": false,
            "last_known_thickness": 2_000,
            "last_known_width": 22_000,
        }]);
        let error = serde_json::from_value::<Panel>(banded).expect_err("a banded edge has no square face left");
        assert!(error.to_string().contains("while the edge is banded"), "{error}");

        // An angle past the cap is refused by the record's own constructor.
        let mut steep = value;
        steep["bevels"] = serde_json::json!([{"source": {"kind": "rect", "edge": 1}, "angle": 89_000}]);
        let error = serde_json::from_value::<Panel>(steep).expect_err("89 degrees is the cap");
        assert!(error.to_string().contains("too steep"), "{error}");
    }

    #[test]
    fn a_cutout_stored_on_an_edge_is_a_readable_error() {
        let panel = sample_panel(Id::new(2).expect("id"), "Shelf");
        let mut value = serde_json::to_value(&panel).expect("serialize panel");
        value["machining"] = serde_json::json!([{
            "id": 5,
            "anchor": {"kind": "edge", "edge": {"kind": "rect", "edge": 1}},
            "params": {
                "kind": "cutout",
                "shape": {"rectangle": {"x": 10_000, "y": 10_000, "width": 100_000, "height": 50_000}},
                "depth": "through"
            }
        }]);
        let error = serde_json::from_value::<Panel>(value).expect_err("a cutout cannot follow an edge");
        assert!(error.to_string().contains("cannot be anchored"), "{error}");
    }
    #[test]
    fn a_panels_texture_direction_round_trips_and_clearing_writes_no_field() {
        // U183: the direction is panel data and survives a save; a panel with no direction writes
        // no `decor_direction` key, so a scene without it loads as the record default.
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let mut panel = Panel::new(
            Id::new(2).expect("an id"),
            "Shelf",
            PanelNominalSize::new(mm(600), mm(400)).expect("a size"),
            None,
            mm(18),
            Placement::IDENTITY,
        )
        .expect("a panel");
        let direction = DecorDirection::angle(units::Degrees::from_millidegrees(30_500)).expect("30.5 degrees");
        panel.set_decor_direction(Some(direction));
        let text = serde_json::to_string(&panel).expect("the panel serializes");
        assert!(text.contains("\"decor_direction\":{\"angle\":30500}"), "{text}");
        let read: Panel = serde_json::from_str(&text).expect("the panel reads back");
        assert_eq!(read.decor_direction(), Some(direction));
        panel.set_decor_direction(None);
        let cleared = serde_json::to_string(&panel).expect("the panel serializes");
        assert!(!cleared.contains("decor_direction"), "a cleared direction writes no key: {cleared}");
        let read: Panel = serde_json::from_str(&cleared).expect("the cleared panel reads back");
        assert_eq!(read.decor_direction(), None);
        let bad = panel_text_with_direction("{\"angle\":360000}");
        assert!(serde_json::from_str::<Panel>(&bad).is_err(), "a full turn is refused by the file");
    }

    /// The serialized panel with one direction literal, for the wire refusal test.
    fn panel_text_with_direction(direction: &str) -> String {
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let panel = Panel::new(
            Id::new(2).expect("an id"),
            "Shelf",
            PanelNominalSize::new(mm(600), mm(400)).expect("a size"),
            None,
            mm(18),
            Placement::IDENTITY,
        )
        .expect("a panel");
        let text = serde_json::to_string(&panel).expect("the panel serializes");
        text.replacen('}', &format!(",\"decor_direction\":{direction}}}"), 1)
    }
    #[test]
    fn a_panel_with_more_profiles_than_the_cap_is_refused() {
        let panel = sample_panel(Id::new(2).expect("id"), "Shelf");
        let mut value = serde_json::to_value(&panel).expect("serialize panel");
        let mut profiles = Vec::new();
        for index in 0..=MAX_PANEL_PROFILES {
            profiles.push(serde_json::json!({
                "target": {"kind": "cutout", "machining": index as u64 + 10},
                "kind": {"kind": "roundover", "top_radius": 1000, "bottom_radius": 0}
            }));
        }
        value["edge_profiles"] = serde_json::Value::Array(profiles);
        let error = serde_json::from_value::<Panel>(value).expect_err("past the cap is refused");
        assert!(error.to_string().contains(&format!("at most {MAX_PANEL_PROFILES}")), "the count is refused: {error}");
    }
}
