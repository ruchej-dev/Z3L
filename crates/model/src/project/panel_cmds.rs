//! Commands that change a panel: size, outline, material, banding, corner features and cutouts.
//!
//! Every command validates a cloned candidate before it touches the tree, so a rejected edit leaves
//! the document, its revision and the id counter exactly as they were.

use crate::contour::{MAX_SELF_INTERSECTION_PAIRS, SELF_INTERSECTION_TOLERANCE_MICROMETRES, SegBounds, segments_touch};
use crate::panel::{core_violation_of, rects_overlap, validate_ring_banding};
use crate::tree::Parents;
use geom::Region;

use super::scan_tree;
use crate::*;

/// Trims the banding a profile covers, in the same revision the profile is written.
fn trim_profile_band(panel: &mut Panel, target: ProfileTarget) -> Result<(), ProjectError> {
    match target {
        ProfileTarget::Edge { source: EdgeRef::Rect { edge } } => {
            if panel.has_band_on(EdgeRef::Rect { edge }) {
                panel.clear_edge_banding_path(edge)?;
                panel.remove_band_source(SegmentSource::Edge(edge));
            }
        }
        ProfileTarget::Edge { source: EdgeRef::Ring { segment } } => {
            if panel.has_band_on(EdgeRef::Ring { segment }) {
                let removed = panel.remove_ring_banding(segment);
                if removed {
                    panel.remove_band_source(SegmentSource::Ring(segment));
                }
            }
        }
        ProfileTarget::WholeContour => panel.clear_all_banding(),
        ProfileTarget::Cutout { .. } => {}
    }
    Ok(())
}

/// One panel and the banding records a bulk write sets on it (`panel.edge_banding.set_many`).
///
/// Every record replaces the one on its own segment. The engine builds one entry per matched
/// panel, and [`Project::set_panel_banding_many`] validates every entry before writing any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelBandingSet {
    /// The panel that receives the records.
    pub panel: Id,
    /// Edge-banding records to set, each replacing the record on its edge.
    pub edges: Vec<EdgeBanding>,
    /// Corner-banding records to set, each needing a corner feature on its corner.
    pub corners: Vec<CornerBanding>,
    /// Ring-banding records to set, each needing a segment of the stored contour ring.
    pub rings: Vec<RingBanding>,
}

impl PanelBandingSet {
    /// Whether the entry sets no record at all.
    pub fn is_empty(&self) -> bool {
        self.edges.is_empty() && self.corners.is_empty() && self.rings.is_empty()
    }
}

/// Checks that a band may share its segment with the bevel and profile records already stored.
fn validate_band_placement(panel: &Panel, id: Id, on: EdgeRef) -> Result<(), ProjectError> {
    if panel.bevel_at(on).is_some() {
        return Err(ProjectError::BandOnBeveledEdge { panel: id, on });
    }
    if panel.profile_covers_edge(on) {
        return Err(ProjectError::BandOnProfiledEdge { panel: id, on });
    }
    Ok(())
}

impl Project {
    /// Checks whether a panel can take a new nominal size without invalidating its machining.
    pub fn validate_panel_resize(&self, id: Id, nominal_size: PanelNominalSize) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let geometry = panel.geometry_for(nominal_size, panel.last_known_thickness())?;
        validate_panel_machining(panel, &geometry)?;
        if panel.bevel_violation(nominal_size, &geometry)?.is_some() {
            return Err(ProjectError::BevelRemovesBody { panel: id });
        }
        if panel.bend().is_some() {
            return Err(ProjectError::BendDefinesSize { id });
        }
        Ok(())
    }

    /// Adds a straight panel with a bend operation applied in one revision.
    ///
    /// The developed size follows the form; the panel is born with class `10.16` bent-panel so the
    /// order package counts it as the shop-made bent part K3 names.
    #[allow(clippy::too_many_arguments)]
    pub fn add_panel_with_bend(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        form: BentForm,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let nominal_size = form.nominal_size().map_err(|error| ProjectError::Bend { panel: parent, error })?;
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let mut panel = Panel::new(id, name, nominal_size, material, last_known_thickness, placement)?;
        panel.apply_bend(form).map_err(|error| match error {
            PanelError::Bend(error) => ProjectError::Bend { panel: id, error },
            other => ProjectError::Panel(other),
        })?;
        if let Some(class) = ClassCode::from_code(101_600) {
            panel.set_property(SYSTEM_CLASS, PropertyValue::class(class))?;
        }
        if self.attach(parent, None, Node::Panel(panel)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }

    /// Checks a panel's new bend form against the document's limits.
    pub fn validate_panel_bend(&self, id: Id, form: BentForm) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        form.shape().map_err(|error| ProjectError::Bend { panel: id, error })?;
        let mut candidate = panel.clone();
        candidate.apply_bend(form).map_err(|error| match error {
            PanelError::Bend(error) => ProjectError::Bend { panel: id, error },
            other => ProjectError::Panel(other),
        })?;
        validate_panel_banding(&candidate)?;
        let geometry = candidate.geometry_with_fallbacks()?;
        validate_panel_machining(&candidate, &geometry)?;
        Ok(())
    }

    /// Applies or replaces a panel's bend operation and bumps the revision once.
    ///
    /// The panel keeps its outline, material, banding, machining and properties; its developed size
    /// follows the form and its class becomes the bent-panel class `10.16` in the same revision.
    pub fn set_panel_bend(&mut self, id: Id, form: BentForm) -> Result<Revision, ProjectError> {
        self.validate_panel_bend(id, form)?;
        let next_revision = self.next_revision()?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.apply_bend(form).map_err(|error| match error {
            PanelError::Bend(error) => ProjectError::Bend { panel: id, error },
            other => ProjectError::Panel(other),
        })?;
        if let Some(class) = ClassCode::from_code(101_600) {
            let _ = panel.set_property(SYSTEM_CLASS, PropertyValue::class(class));
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes a panel's bend operation and bumps the revision once.
    ///
    /// The developed panel stays as a straight board of the same size; a class that only named the
    /// bent panel is cleared with it.
    pub fn clear_panel_bend(&mut self, id: Id) -> Result<Revision, ProjectError> {
        if self.panel(id).is_none() {
            return Err(ProjectError::PanelNotFound { id });
        }
        if self.panel(id).and_then(Panel::bend).is_none() {
            return Err(ProjectError::NoBendOnPanel { id });
        }
        let next_revision = self.next_revision()?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.remove_bend();
        if let Some(class) = ClassCode::from_code(101_600)
            && panel.properties().get(SYSTEM_CLASS) == Some(&PropertyValue::class(class))
        {
            panel.clear_property(SYSTEM_CLASS);
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces a panel's nominal size and bumps the revision once.
    ///
    /// Existing machining is not moved or scaled. A cutout that would fall outside the new core or
    /// a blind cutout that would become deeper than the new thickness rejects the resize. The
    /// material, fallback thickness and edge banding are preserved.
    pub fn set_panel_nominal_size(&mut self, id: Id, nominal_size: PanelNominalSize) -> Result<Revision, ProjectError> {
        self.validate_panel_resize(id, nominal_size)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.set_nominal_size(nominal_size);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether a panel can carry these end trims.
    ///
    /// A trim cuts the material at the end it names or lets it out past the frame, and the frame —
    /// the panel's nominal rectangle and its origin — never moves (ADR 0240). So the check is that
    /// the board still resolves: the material has a positive size, the machining still lies inside
    /// it, and the end bevels still leave material at the far face.
    pub fn validate_panel_trims(&self, id: Id, trims: PanelTrims) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if !trims.is_zero() && panel.is_contour() {
            return Err(ProjectError::PanelTrimNeedsRectangle { id });
        }
        let mut candidate = panel.clone();
        candidate.set_trims(trims);
        candidate.nominal_contour()?;
        let geometry = candidate.geometry_for(candidate.nominal_size(), candidate.last_known_thickness())?;
        validate_panel_machining(&candidate, &geometry)?;
        if candidate.bevel_violation(candidate.nominal_size(), &geometry)?.is_some() {
            return Err(ProjectError::BevelRemovesBody { panel: id });
        }
        Ok(())
    }

    /// Checks whether one end of a rectangle panel can move to `trim`.
    pub fn validate_panel_trim(&self, id: Id, edge: EdgeId, trim: Length) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if panel.is_contour() {
            return Err(ProjectError::PanelTrimNeedsRectangle { id });
        }
        let trims = panel.trims().with(edge, trim).map_err(|source| ProjectError::TrimRefused { panel: id, source })?;
        self.validate_panel_trims(id, trims)
    }

    /// Writes one end's trim, and bumps the revision once.
    ///
    /// The number belongs to the end and never accumulates: a command stores the number it is given,
    /// so the same number twice moves nothing and the first one puts the end back. The origin, the
    /// nominal size and the placement are untouched — a command that changes the board through its
    /// parameters never moves the frame — and the material is derived from the frame and the trims
    /// whenever the panel is resolved (ADR 0240).
    pub fn set_panel_trim(&mut self, id: Id, edge: EdgeId, trim: Length) -> Result<Revision, ProjectError> {
        self.validate_panel_trim(id, edge, trim)?;
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let trims = panel.trims().with(edge, trim).map_err(|source| ProjectError::TrimRefused { panel: id, source })?;
        self.set_panel_trims(id, trims)
    }

    /// Writes the end trims a plan measured, for a board whose frame already stands where it should.
    ///
    /// A fill measures the frame, the placement and the trims together, so the part is born with a
    /// record that describes it; this writes that record in the same revision as the creation
    /// (ADR 0240).
    pub fn set_panel_trims(&mut self, id: Id, trims: PanelTrims) -> Result<Revision, ProjectError> {
        self.validate_panel_trims(id, trims)?;
        let next_revision = self.next_revision()?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.set_trims(trims);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether a ring can replace a contour panel's outline.
    ///
    /// The ring is first moved to the panel-local zero corner, exactly as
    /// [`Panel::anchored_contour`] does for a new panel, and its bounds must form a usable panel
    /// size. Every ring banding record must still name a segment the ring has: an edit that drops a
    /// banded segment is refused instead of silently dropping the band.
    pub fn validate_panel_outline(&self, id: Id, contour: &Contour) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if !panel.is_contour() {
            return Err(ProjectError::PanelNotContour { id });
        }
        let anchored = Panel::anchored_contour(contour)?;
        Panel::contour_size(&anchored)?;
        validate_ring_banding(&anchored, panel.ring_banding())?;
        let mut candidate = panel.clone();
        candidate.set_outline(PanelOutline::Contour { contour: anchored });
        candidate.validate_bevels()?;
        candidate.validate_profiles()?;
        Ok(())
    }

    /// Replaces a contour panel's outline and bumps the revision once.
    ///
    /// The new ring is anchored at the panel-local zero corner (ADR 0009). When the edit moves the
    /// minimum corner, the panel placement (the origin) and machining shift by the same offset so
    /// the world-space shape and every feature stay where the user drew them; the pivot is derived
    /// and stays zero (ADR 0083, ADR 0088). A rectangle panel never converts;
    /// [`Project::validate_panel_outline`] rejects it before anything changes.
    pub fn set_panel_outline(&mut self, id: Id, contour: Contour) -> Result<Revision, ProjectError> {
        self.validate_panel_outline(id, &contour)?;
        let (min, _) = contour.bounds_micrometres();
        let anchored = Panel::anchored_contour(&contour)?;
        let nominal_size = Panel::contour_size(&anchored)?;
        let next_revision = self.next_revision()?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.move_frame_to(min)?;
        panel.set_nominal_size(nominal_size);
        panel.set_outline(PanelOutline::Contour { contour: anchored });
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces a panel's shape — outline, nominal size and end bevels — in one revision.
    ///
    /// The candidate is validated the way a creation validates one (`add_panel_with_outline`): its
    /// outline draws a nominal contour, every bevel names an edge of that outline, no bevel eats the
    /// body, and the machining the panel already carries still lies inside the new core. The outline
    /// is stored in the panel's own frame, so a caller anchors a ring and states the size its bounds
    /// measure; the nominal size is the one the caller measured.
    ///
    /// The placement is not this method's: a caller that also moves the part writes it in the same
    /// command and settles the revision, so one operation is one number (ADR 0234).
    pub fn set_panel_shape(
        &mut self,
        id: Id,
        nominal_size: PanelNominalSize,
        outline: PanelOutline,
        bevels: &[EdgeBevel],
        trims: PanelTrims,
    ) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let mut candidate = panel.clone();
        candidate.set_nominal_size(nominal_size);
        candidate.set_outline(outline);
        candidate.nominal_contour()?;
        if candidate.is_contour() && !trims.is_zero() {
            return Err(ProjectError::PanelTrimNeedsRectangle { id });
        }
        candidate.set_bevels(bevels.to_vec());
        // The trims are the plan's own answer, not a second move of the ends: the size above already
        // holds the board they describe.
        candidate.set_trims(trims);
        candidate.validate_bevels()?;
        candidate.validate_profiles()?;
        let geometry = candidate.geometry_for(nominal_size, candidate.last_known_thickness())?;
        validate_panel_machining(&candidate, &geometry)?;
        if !bevels.is_empty() && candidate.bevel_violation(nominal_size, &geometry)?.is_some() {
            return Err(ProjectError::BevelRemovesBody { panel: id });
        }
        let next_revision = self.next_revision()?;
        let Some((_depth, slot)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        *slot = candidate;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether a rectangle panel's outline can bake into a contour ring.
    ///
    /// The conversion is one-way: the corner features and bows become curve segments, every edge
    /// and corner band moves onto the ring segment it covered (ADR 0061), and the resulting ring
    /// must still resolve to a panel geometry. A panel that already stores a ring is refused; so is
    /// a corner band whose corner has no segment.
    pub fn validate_panel_contour_conversion(&self, id: Id) -> Result<(), ProjectError> {
        self.converted_panel(id).map(|_| ())
    }

    /// Replaces a rectangle panel's outline with the ring it draws, in one revision and one undo.
    ///
    /// The ring is anchored at the panel-local zero corner like any contour panel (ADR 0009), so an
    /// outward bow that extended the outline moves the frame; the placement (the origin) and
    /// machining follow by the same offset so the world-space shape stays fixed, and the derived
    /// pivot stays zero (ADR 0083, ADR 0088). The corner and bow parameters are gone, but undo
    /// restores the rectangle with its features.
    pub fn convert_panel_to_contour(&mut self, id: Id) -> Result<Revision, ProjectError> {
        let candidate = self.converted_panel(id)?;
        let next_revision = self.next_revision()?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        *panel = candidate;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Builds and validates the ring panel a rectangle bakes into, without touching the tree.
    fn converted_panel(&self, id: Id) -> Result<Panel, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let baked = panel.to_contour_ring()?;
        let (min, _) = baked.contour().bounds_micrometres();
        let anchored = Panel::anchored_contour(baked.contour())?;
        let nominal_size = Panel::contour_size(&anchored)?;
        let mut candidate = panel.clone();
        candidate.move_frame_to(min)?;
        candidate.set_nominal_size(nominal_size);
        candidate.set_outline(PanelOutline::Contour { contour: anchored });
        // A ring has no four nominal ends: the trims are already in the ring the bake drew, so the
        // numbers that made it are dropped instead of stored against an outline that never reads
        // them (N31, ADR 0240).
        candidate.set_trims(PanelTrims::ZERO);
        candidate.set_contour_banding(baked.banding().to_vec(), baked.order().to_vec());
        candidate.set_bevels(baked.bevels().to_vec());
        candidate.set_profiles(baked.profiles().to_vec());
        candidate.validate_profiles()?;
        candidate.geometry_with_fallbacks()?;
        Ok(candidate)
    }

    /// Renames a panel and bumps the revision once.
    ///
    /// The name is user-visible text; callers validate that it is not blank before calling this
    /// method. The panel id and every other property stay unchanged.
    pub fn rename_panel(&mut self, id: Id, name: impl Into<String>) -> Result<Revision, ProjectError> {
        if self.panel(id).is_none() {
            return Err(ProjectError::PanelNotFound { id });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.set_name(name);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Sets the panel material and refreshes its fallback thickness.
    ///
    /// A material or catalogue change may invalidate machining; that is a diagnostic, not a
    /// command error. Only a non-positive resulting core rejects the change. A board's own typed
    /// name belongs to the thickness it was authored with, so naming a record clears it (D8).
    pub fn set_panel_material(
        &mut self,
        id: Id,
        material: ItemId,
        thickness: Length,
    ) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        panel.geometry_for(panel.nominal_size(), thickness)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.set_material(Some(material));
        panel.set_thickness(thickness);
        panel.clear_property(crate::SYSTEM_MATERIAL_NAME);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether a panel can take a thickness the maker typed.
    ///
    /// The number has two ends — the smallest positive length and the panel's ceiling — and the
    /// refusal names both. The machining is not re-validated here: a thinner board may hide a blind
    /// cutout, which is the diagnostics' finding, the same rule a material change follows.
    pub fn validate_panel_thickness(&self, id: Id, thickness: Length) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if thickness < Panel::MIN_THICKNESS || thickness > Panel::MAX_THICKNESS {
            return Err(ProjectError::PanelThicknessOutOfRange {
                panel: id,
                thickness,
                min: Panel::MIN_THICKNESS,
                max: Panel::MAX_THICKNESS,
            });
        }
        panel.geometry_for(panel.nominal_size(), thickness)?;
        Ok(())
    }

    /// Writes a thickness the maker typed and clears the catalogue material in the same revision.
    ///
    /// A panel carries one truth about its third side: either a record's thickness or its own. The
    /// name is stored as the `material.name` text property — trimmed, an empty one removing it — so
    /// the board's name travels with the document and no schema field moves (D8, ADR 0096).
    pub fn set_panel_thickness(
        &mut self,
        id: Id,
        thickness: Length,
        name: Option<&str>,
    ) -> Result<Revision, ProjectError> {
        self.validate_panel_thickness(id, thickness)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.set_material(None);
        panel.set_thickness(thickness);
        match name.map(str::trim).filter(|name| !name.is_empty()) {
            Some(name) => panel.set_property(crate::SYSTEM_MATERIAL_NAME, PropertyValue::text(name))?,
            None => {
                panel.clear_property(crate::SYSTEM_MATERIAL_NAME);
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether a banding can be placed without making the core non-positive.
    pub fn validate_edge_banding(&self, id: Id, band: EdgeBanding) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let on = EdgeRef::Rect { edge: band.edge() };
        validate_band_placement(panel, id, on)?;
        let mut candidate = panel.clone();
        candidate.apply_edge_banding(band)?;
        candidate.geometry_with_fallbacks()?;
        Ok(())
    }

    /// Adds or replaces banding on one edge segment and moves it to the end of the order.
    pub fn set_edge_banding(&mut self, id: Id, band: EdgeBanding) -> Result<Revision, ProjectError> {
        self.validate_edge_banding(id, band.clone())?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        let edge = band.edge();
        panel.apply_edge_banding(band)?;
        panel.add_band_source(SegmentSource::Edge(edge));
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes banding from one edge segment and bumps the revision once.
    pub fn clear_edge_banding(&mut self, id: Id, edge: EdgeId) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if !panel.edge_banding().iter().any(|band| band.edge() == edge) {
            return Err(ProjectError::EdgeBandingNotFound { panel: id, edge });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.clear_edge_banding_path(edge)?;
        panel.remove_band_source(SegmentSource::Edge(edge));
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Validates a corner-banding record without changing the document.
    ///
    /// A banding belongs to a segment, so the corner must currently have a chamfer or radius.
    pub fn validate_corner_banding(&self, id: Id, band: CornerBanding) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let corner = band.corner();
        if !(1..=4).contains(&corner.get()) {
            return Err(ProjectError::UnsupportedCornerBanding { panel: id, corner });
        }
        if panel.corner_feature(corner).is_none() {
            return Err(ProjectError::CornerFeatureNotFound { panel: id, corner });
        }
        let mut candidate = panel.clone();
        candidate.upsert_corner_banding(band);
        candidate.geometry_with_fallbacks()?;
        Ok(())
    }

    /// Adds or replaces corner banding and moves it to the end of the order.
    pub fn set_corner_banding(&mut self, id: Id, band: CornerBanding) -> Result<Revision, ProjectError> {
        self.validate_corner_banding(id, band.clone())?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        let corner = band.corner();
        panel.upsert_corner_banding(band);
        panel.add_band_source(SegmentSource::Corner(corner));
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes banding from a corner segment and bumps the revision once.
    pub fn clear_corner_banding(&mut self, id: Id, corner: VertexId) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if panel.corner_banding_at(corner).is_none() {
            return Err(ProjectError::CornerBandingNotFound { panel: id, corner });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.remove_corner_banding(corner);
        panel.remove_band_source(SegmentSource::Corner(corner));
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether a corner treatment can be applied without invalidating the panel.
    ///
    /// Banding does not block a geometry change: edge records stay on their edges and a corner
    /// record stays while its corner segment exists.
    pub fn validate_corner_feature(&self, id: Id, feature: CornerFeature) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let mut candidate = panel.clone();
        candidate.upsert_corner_feature(feature);
        candidate.geometry_with_fallbacks()?;
        Ok(())
    }

    /// Adds or replaces a corner treatment and bumps the revision once.
    pub fn set_corner_feature(&mut self, id: Id, feature: CornerFeature) -> Result<Revision, ProjectError> {
        self.validate_corner_feature(id, feature)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.upsert_corner_feature(feature);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes a corner treatment and bumps the revision once.
    ///
    /// The corner banding belongs to the corner segment, so it is removed together with the
    /// treatment; adjacent edge banding is untouched.
    pub fn clear_corner_feature(&mut self, id: Id, corner: VertexId) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if panel.corner_feature(corner).is_none() {
            return Err(ProjectError::CornerFeatureNotFound { panel: id, corner });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.remove_corner_banding(corner);
        panel.remove_band_source(SegmentSource::Corner(corner));
        panel.remove_corner_feature(corner);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether a bowed edge can be applied without invalidating the panel.
    ///
    /// Banding does not block a geometry change; existing edge-banding records stay on their edges.
    pub fn validate_edge_bow(&self, id: Id, bow: EdgeBow) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let mut candidate = panel.clone();
        candidate.upsert_edge_bow(bow);
        candidate.geometry_with_fallbacks()?;
        Ok(())
    }

    /// Adds or replaces a bowed edge and bumps the revision once.
    pub fn set_edge_bow(&mut self, id: Id, bow: EdgeBow) -> Result<Revision, ProjectError> {
        self.validate_edge_bow(id, bow)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.upsert_edge_bow(bow);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes a bowed edge and bumps the revision once.
    pub fn clear_edge_bow(&mut self, id: Id, edge: EdgeId) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if panel.edge_bow(edge).is_none() {
            return Err(ProjectError::EdgeBowNotFound { panel: id, edge });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.remove_edge_bow(edge);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether one end bevel can be applied without invalidating the panel.
    ///
    /// The candidate keeps the record, so the source rule (a straight, unbanded edge of this
    /// panel's own outline) and the body rule (the far face stays one positive piece) are the same
    /// checks the loader and the evaluator rely on. Nothing is written here.
    pub fn validate_panel_bevel(&self, id: Id, bevel: EdgeBevel) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let on = bevel.source();
        if panel.bevel_at(on).is_none() && panel.has_band_on(on) {
            return Err(ProjectError::BevelOnBandedEdge { panel: id, on });
        }
        if panel.profile_covers_edge(on) {
            return Err(ProjectError::BevelOnProfiledEdge { panel: id, on });
        }
        let mut candidate = panel.clone();
        candidate.upsert_bevel(bevel);
        candidate.validate_bevels()?;
        candidate.validate_profiles()?;
        let geometry = candidate.geometry_with_fallbacks()?;
        if candidate.bevel_violation(candidate.nominal_size(), &geometry)?.is_some() {
            return Err(ProjectError::BevelRemovesBody { panel: id });
        }
        Ok(())
    }

    /// Adds or replaces the bevel on one outline edge and bumps the revision once.
    pub fn set_panel_bevel(&mut self, id: Id, bevel: EdgeBevel) -> Result<Revision, ProjectError> {
        self.validate_panel_bevel(id, bevel)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.upsert_bevel(bevel);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes the bevel on one outline edge and bumps the revision once.
    pub fn clear_panel_bevel(&mut self, id: Id, on: EdgeRef) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if panel.bevel_at(on).is_none() {
            return Err(ProjectError::BevelNotFound { panel: id, on });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.remove_bevel(on);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether an end profile can be applied without invalidating the panel.
    ///
    /// The profile names a real target of the outline; its radii together must fit the resolved
    /// panel thickness; a band on a profiled edge is trimmed rather than refused (X159). A cutout
    /// contour is refused until `param` builds its geometry (X177, owner Q5).
    pub fn validate_panel_profile(&self, id: Id, profile: EdgeProfile) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let target = profile.target();
        if target.cutout().is_some() {
            return Err(ProjectError::ProfileCutoutUnsupported { panel: id, on: target });
        }
        if let Some(on) = target.edge()
            && panel.bevel_at(on).is_some()
        {
            return Err(ProjectError::ProfileOnBeveledEdge { panel: id, on });
        }
        let mut candidate = panel.clone();
        // Setting a profile on a banded edge trims that band: the command writes the profile and
        // drops the band from the same edge in one revision (X159).
        trim_profile_band(&mut candidate, target)?;
        candidate.upsert_profile(profile);
        if let Err(error) = candidate.validate_profiles() {
            if let PanelError::ProfileRadiusTooLarge { on, radius, thickness } = error {
                return Err(ProjectError::ProfileRadiusTooLarge { panel: id, on, radius, thickness });
            }
            return Err(ProjectError::Panel(error));
        }
        let geometry = candidate.geometry_with_fallbacks()?;
        let thickness = geometry.thickness();
        let radius = profile.total_radius().ok_or(ProjectError::ProfileRadiusTooLarge {
            panel: id,
            on: target,
            radius: profile.top_radius(),
            thickness,
        })?;
        if radius > thickness {
            return Err(ProjectError::ProfileRadiusTooLarge { panel: id, on: target, radius, thickness });
        }
        Ok(())
    }

    /// Adds or replaces the end profile on one target and bumps the revision once.
    pub fn set_panel_profile(&mut self, id: Id, profile: EdgeProfile) -> Result<Revision, ProjectError> {
        self.validate_panel_profile(id, profile)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        trim_profile_band(panel, profile.target())?;
        panel.upsert_profile(profile);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes the end profile on one target and bumps the revision once.
    pub fn clear_panel_profile(&mut self, id: Id, target: ProfileTarget) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if panel.profile_on(target).is_none() {
            return Err(ProjectError::ProfileNotFound { panel: id, on: target });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.remove_profile(target);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks whether ring banding can be set without invalidating the panel.
    pub fn validate_ring_banding(&self, id: Id, band: RingBanding) -> Result<(), ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let on = EdgeRef::Ring { segment: band.segment() };
        validate_band_placement(panel, id, on)?;
        let mut candidate = panel.clone();
        candidate.apply_ring_banding(band)?;
        candidate.geometry_with_fallbacks()?;
        Ok(())
    }

    /// Adds or replaces banding on one ring segment and moves it to the end of the order.
    pub fn set_ring_banding(&mut self, id: Id, band: RingBanding) -> Result<Revision, ProjectError> {
        self.validate_ring_banding(id, band.clone())?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        let segment = band.segment();
        panel.apply_ring_banding(band)?;
        panel.add_band_source(SegmentSource::Ring(segment));
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes banding from one ring segment and bumps the revision once.
    pub fn clear_ring_banding(&mut self, id: Id, segment: ContourSegmentId) -> Result<Revision, ProjectError> {
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        if panel.ring_banding_at(segment).is_none() {
            return Err(ProjectError::RingBandingNotFound { panel: id, segment });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.remove_ring_banding(segment);
        panel.remove_band_source(SegmentSource::Ring(segment));
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks a bulk banding write without changing the document.
    ///
    /// Every record is validated against its panel with all of that panel's records applied at
    /// once, because banding thicknesses that are included in the size add up: four bands that are
    /// each fine alone may empty the core together. A refusal names the panel and the segment,
    /// corner or ring segment that failed.
    pub fn validate_panel_banding_many(&self, batches: &[PanelBandingSet]) -> Result<(), ProjectError> {
        let mut seen = HashSet::new();
        for batch in batches {
            if !seen.insert(batch.panel) {
                return Err(ProjectError::DuplicateNode { id: batch.panel });
            }
            self.validate_panel_banding_set(batch)?;
        }
        Ok(())
    }

    /// Sets edge, corner and ring banding on many panels in one revision.
    ///
    /// Every entry is validated before any record is written, so a band that a segment cannot
    /// take (a beveled or profiled edge, a corner without its feature, a ring segment outside the
    /// ring) or one that would leave a panel's core non-positive refuses the whole call and leaves
    /// the document, its revision and its history unchanged. One call bumps the revision once, so
    /// a whole matched panel set is one undo entry.
    pub fn set_panel_banding_many(&mut self, batches: &[PanelBandingSet]) -> Result<Revision, ProjectError> {
        if batches.is_empty() {
            return Ok(self.revision);
        }
        self.validate_panel_banding_many(batches)?;
        let next_revision = self.next_revision()?;
        for batch in batches {
            let Some((_depth, panel)) = self.panel_mut(batch.panel) else {
                return Err(ProjectError::PanelNotFound { id: batch.panel });
            };
            for band in &batch.edges {
                let edge = band.edge();
                panel.apply_edge_banding(band.clone())?;
                panel.add_band_source(SegmentSource::Edge(edge));
            }
            for band in &batch.corners {
                let corner = band.corner();
                panel.upsert_corner_banding(band.clone());
                panel.add_band_source(SegmentSource::Corner(corner));
            }
            for band in &batch.rings {
                let segment = band.segment();
                panel.apply_ring_banding(band.clone())?;
                panel.add_band_source(SegmentSource::Ring(segment));
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    fn validate_panel_banding_set(&self, batch: &PanelBandingSet) -> Result<(), ProjectError> {
        let id = batch.panel;
        let panel = self.panel(id).ok_or(ProjectError::PanelNotFound { id })?;
        let mut candidate = panel.clone();
        for band in &batch.edges {
            validate_band_placement(panel, id, EdgeRef::Rect { edge: band.edge() })?;
            candidate.apply_edge_banding(band.clone())?;
        }
        for band in &batch.corners {
            let corner = band.corner();
            if !(1..=4).contains(&corner.get()) {
                return Err(ProjectError::UnsupportedCornerBanding { panel: id, corner });
            }
            if panel.corner_feature(corner).is_none() {
                return Err(ProjectError::CornerFeatureNotFound { panel: id, corner });
            }
            candidate.upsert_corner_banding(band.clone());
        }
        for band in &batch.rings {
            validate_band_placement(panel, id, EdgeRef::Ring { segment: band.segment() })?;
            candidate.apply_ring_banding(band.clone())?;
        }
        if let Some(error) = banded_core_error(&candidate) {
            return Err(banding_geometry_refusal(panel, batch, error));
        }
        Ok(())
    }

    /// Cuts a panel by a closed contour in one face-anchored cutout record and bumps the revision
    /// once (H4, ADR 0365).
    ///
    /// The path is in nominal panel-local coordinates, the same frame a cutout stores. An open or
    /// self-crossing chain is a named [`ProjectError::CutoutPath`], a cutout that reaches no material
    /// or leaves the core a [`ProjectError::CutoutOutsidePanel`], and a cutout that overlaps an
    /// existing one a [`ProjectError::CutoutOverlap`]; the same validation runs as `panel.machining.add`.
    pub fn cut_panel_by_contour(
        &mut self,
        panel: Id,
        anchor: MachiningAnchor,
        depth: CutoutDepth,
        contour: &Path,
    ) -> Result<MachiningId, ProjectError> {
        let ring = contour.to_contour()?;
        self.add_machining(panel, anchor, MachiningParams::Cutout(Cutout::new(CutoutShape::Contour(ring), depth)))
    }

    /// Checks a cutout a mounted contact cutline would write on `panel` without changing the
    /// document. `existing` is the derived record a slide or turn updates, excluded from the
    /// overlap and core checks (H4, ADR 0365).
    pub(crate) fn validate_derived_cutout(
        &self,
        panel: Id,
        existing: Option<MachiningId>,
        anchor: MachiningAnchor,
        params: &MachiningParams,
    ) -> Result<(), ProjectError> {
        let panel_node = self.panel(panel).ok_or(ProjectError::PanelNotFound { id: panel })?;
        match existing.filter(|id| panel_node.machining_by_id(*id).is_some()) {
            Some(id) => self.validate_machining_update(panel, id, anchor, params),
            None => self.validate_machining(panel, anchor, params),
        }
    }

    /// Writes a validated derived cutout on a host panel without bumping the revision, so the
    /// enclosing attach, slide, turn or detach spends one undo entry.
    pub(crate) fn write_derived_cutout(
        &mut self,
        panel: Id,
        existing: Option<MachiningId>,
        id: Id,
        anchor: MachiningAnchor,
        params: MachiningParams,
    ) -> Result<MachiningId, ProjectError> {
        let has_existing =
            existing.is_some_and(|id| self.panel(panel).is_some_and(|p| p.machining_by_id(id).is_some()));
        let Some((_depth, panel_node)) = self.panel_mut(panel) else {
            return Err(ProjectError::PanelNotFound { id: panel });
        };
        if let Some(existing) = existing.filter(|_| has_existing)
            && let Some((index, _)) = panel_node.machining_at(existing)
        {
            panel_node.replace_machining_at(index, Machining::new(existing, anchor, params));
            return Ok(existing);
        }
        let machining = MachiningId::from_id(id);
        panel_node.push_machining(Machining::new(machining, anchor, params));
        Ok(machining)
    }

    /// Removes a derived cutout record from its host panel without bumping the revision; a missing
    /// panel or record is a no-op, because the enclosing command is already taking the link away.
    pub(crate) fn remove_derived_cutout(&mut self, panel: Id, machining: MachiningId) {
        let Some((_depth, panel_node)) = self.panel_mut(panel) else {
            return;
        };
        if let Some((index, _)) = panel_node.machining_at(machining) {
            panel_node.remove_machining_at(index);
        }
    }

    /// Adds a face-anchored cutout and bumps the revision once.
    ///
    /// This is the one-operation shorthand over [`Project::add_machining`]: it builds
    /// [`MachiningParams::Cutout`] and a face anchor from the entry side. The same validation runs,
    /// so the shorthand cannot accept a cutout the generic command would reject.
    pub fn add_cutout(
        &mut self,
        panel: Id,
        shape: CutoutShape,
        depth: CutoutDepth,
        entry: FaceSide,
    ) -> Result<MachiningId, ProjectError> {
        self.add_machining(panel, MachiningAnchor::face(entry), MachiningParams::Cutout(Cutout::new(shape, depth)))
    }

    /// Checks whether one machining record can be added to a panel without changing the document.
    pub fn validate_machining(
        &self,
        panel: Id,
        anchor: MachiningAnchor,
        params: &MachiningParams,
    ) -> Result<(), ProjectError> {
        let panel = self.panel(panel).ok_or(ProjectError::PanelNotFound { id: panel })?;
        validate_machining_entry(panel, anchor, params, None)
    }

    /// Adds a machining record to a panel and bumps the revision once.
    ///
    /// The record id is allocated from the document; callers must not invent one. A cutout outside
    /// the panel, a blind cutout that is not shallower than the thickness, or an overlap with an
    /// existing cutout is rejected before any id is consumed.
    pub fn add_machining(
        &mut self,
        panel: Id,
        anchor: MachiningAnchor,
        params: MachiningParams,
    ) -> Result<MachiningId, ProjectError> {
        self.validate_machining(panel, anchor, &params)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let id = self.allocate_id()?;
        let Some((_depth, panel_node)) = self.panel_mut(panel) else {
            return Err(ProjectError::PanelNotFound { id: panel });
        };
        let machining = MachiningId::from_id(id);
        panel_node.push_machining(Machining::new(machining, anchor, params));
        self.revision = next_revision;
        Ok(machining)
    }

    /// Checks whether replacing one machining record is valid without changing the document.
    pub fn validate_machining_update(
        &self,
        panel: Id,
        machining: MachiningId,
        anchor: MachiningAnchor,
        params: &MachiningParams,
    ) -> Result<(), ProjectError> {
        let panel_node = self.panel(panel).ok_or(ProjectError::PanelNotFound { id: panel })?;
        if panel_node.machining_at(machining).is_none() {
            return Err(ProjectError::MachiningNotFound { panel, machining });
        }
        validate_machining_entry(panel_node, anchor, params, Some(machining))
    }

    /// Replaces one machining record in place and bumps the revision once.
    ///
    /// The id and the position in the list are kept, so an edit never reorders the pipeline. The
    /// new anchor and parameters are validated as a whole before anything changes.
    pub fn update_machining(
        &mut self,
        panel: Id,
        machining: MachiningId,
        anchor: MachiningAnchor,
        params: MachiningParams,
    ) -> Result<Revision, ProjectError> {
        self.validate_machining_update(panel, machining, anchor, &params)?;
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel_node)) = self.panel_mut(panel) else {
            return Err(ProjectError::PanelNotFound { id: panel });
        };
        let Some((index, _existing)) = panel_node.machining_at(machining) else {
            return Err(ProjectError::MachiningNotFound { panel, machining });
        };
        panel_node.replace_machining_at(index, Machining::new(machining, anchor, params));
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes one machining record and bumps the revision once.
    ///
    /// Removing an operation cannot invalidate the remaining ones: their geometry and the core
    /// trace only lose a subtraction.
    pub fn remove_machining(&mut self, panel: Id, machining: MachiningId) -> Result<Revision, ProjectError> {
        let panel_node = self.panel(panel).ok_or(ProjectError::PanelNotFound { id: panel })?;
        let Some((index, _existing)) = panel_node.machining_at(machining) else {
            return Err(ProjectError::MachiningNotFound { panel, machining });
        };
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel_node)) = self.panel_mut(panel) else {
            return Err(ProjectError::PanelNotFound { id: panel });
        };
        panel_node.remove_machining_at(index);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Moves one machining record to a final list index and bumps the revision once.
    ///
    /// The index is the position after the move, in `0..len`. Ids never change, so a caller can
    /// keep referring to the record.
    pub fn move_machining(
        &mut self,
        panel: Id,
        machining: MachiningId,
        index: usize,
    ) -> Result<Revision, ProjectError> {
        let panel_node = self.panel(panel).ok_or(ProjectError::PanelNotFound { id: panel })?;
        let len = panel_node.machining().len();
        let Some((from, _existing)) = panel_node.machining_at(machining) else {
            return Err(ProjectError::MachiningNotFound { panel, machining });
        };
        if index >= len {
            return Err(ProjectError::MachiningIndexOutOfRange { panel, machining, index, len });
        }
        let next_revision = self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)?;
        let Some((_depth, panel_node)) = self.panel_mut(panel) else {
            return Err(ProjectError::PanelNotFound { id: panel });
        };
        panel_node.move_machining_to(from, index);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks the schema version, nesting depth, global id uniqueness and the id allocator.
    pub fn validate(&self) -> Result<(), ProjectError> {
        if self.schema_version != Self::CURRENT_SCHEMA_VERSION {
            return Err(ProjectError::UnsupportedSchemaVersion {
                found: self.schema_version.to_string(),
                supported: Self::CURRENT_SCHEMA_VERSION,
            });
        }

        // The tree is validated on a fresh index and the document's own is compared with it: a
        // command that moved a node without saying so would make every lookup answer about a tree
        // that no longer exists, and that has to fail a test rather than a person (K19).
        let mut parents = Parents::default();
        let max_id = scan_tree(&self.root, &mut parents)?;
        debug_assert!(parents == self.parents, "the document's node index does not match its tree");
        if self.next_id.get() <= max_id {
            return Err(ProjectError::NextIdNotAfterMax { next: self.next_id, max: max_id });
        }
        Ok(())
    }

    /// Replaces the panel's declared standard type and bumps the revision once (U139).
    pub fn set_panel_kind(&mut self, id: Id, kind: PanelType) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        let Some((_depth, panel)) = self.panel_mut(id) else {
            return Err(ProjectError::PanelNotFound { id });
        };
        panel.set_kind(kind);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Adds a panel to an existing container and bumps the revision once.
    ///
    /// Panels may live in any container, whether an ordinary group or a furniture component; a
    /// group is only organisational. The panel id is allocated from the document; callers must not
    /// invent one.
    pub fn add_panel(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        nominal_size: PanelNominalSize,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Id, ProjectError> {
        self.add_panel_of_kind(parent, name, nominal_size, material, last_known_thickness, placement, PanelType::Shelf)
    }

    /// Adds a panel of a declared standard type; the stored placement is the node's own frame and
    /// the type's stance is composed after it (U139).
    #[allow(clippy::too_many_arguments)]
    pub fn add_panel_of_kind(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        nominal_size: PanelNominalSize,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
        kind: PanelType,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let mut panel = Panel::new(id, name, nominal_size, material, last_known_thickness, placement)?;
        panel.set_kind(kind);
        if self.attach(parent, None, Node::Panel(panel)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }

    /// Adds a panel with the outline a tool measured, in one revision.
    ///
    /// A stored ring is rebased exactly as [`Project::add_panel_contour`] does it, so the panel's
    /// zero corner stays the ring's base corner. A rectangle outline keeps its nominal size and may
    /// carry corner treatments; the generator that will draw it runs here, so a cut that consumes a
    /// whole edge is refused before the panel enters the tree rather than on the first frame. The
    /// end bevels a shaped fill measured travel in the same call, so the part is born finished and
    /// one click stays one revision and one undo entry (ADR 0107, ADR 0108). One call is one
    /// revision, which is what makes a fill click one undo entry.
    #[allow(clippy::too_many_arguments)]
    pub fn add_panel_with_outline(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        nominal_size: PanelNominalSize,
        outline: PanelOutline,
        bevels: &[EdgeBevel],
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Id, ProjectError> {
        self.add_panel_with_outline_of_kind(
            parent,
            name,
            nominal_size,
            outline,
            bevels,
            material,
            last_known_thickness,
            placement,
            PanelType::Shelf,
        )
    }

    /// Adds a panel with the outline a tool measured, in one revision, of a declared type (U139).
    #[allow(clippy::too_many_arguments)]
    pub fn add_panel_with_outline_of_kind(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        nominal_size: PanelNominalSize,
        outline: PanelOutline,
        bevels: &[EdgeBevel],
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
        kind: PanelType,
    ) -> Result<Id, ProjectError> {
        let outline = match outline {
            PanelOutline::Contour { contour } => {
                return self.add_panel_contour_with_bevels_of_kind(
                    parent,
                    name,
                    &contour,
                    bevels,
                    material,
                    last_known_thickness,
                    placement,
                    kind,
                );
            }
            outline => outline,
        };
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let mut panel = Panel::new(id, name, nominal_size, material, last_known_thickness, placement)?;
        panel.set_kind(kind);
        panel.set_outline(outline);
        panel.nominal_contour()?;
        panel.set_bevels(bevels.to_vec());
        panel.validate_bevels()?;
        if !bevels.is_empty() {
            let geometry = panel.geometry_with_fallbacks()?;
            if panel.bevel_violation(panel.nominal_size(), &geometry)?.is_some() {
                return Err(ProjectError::BevelRemovesBody { panel: id });
            }
        }
        if self.attach(parent, None, Node::Panel(panel)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }

    /// Adds a panel whose outline is a contour ring selected in the scene.
    ///
    /// The ring is rebased so its bounds base corner is the panel-local zero (ADR 0083): the ring
    /// moves by that corner and the placement becomes the parent-frame position of the corner, so
    /// no world point moves and the pivot starts at zero. A ring that already starts at zero is
    /// unchanged apart from rounding. The panel is created in one revision with the ring as its
    /// outline, so a rectangle panel never converts into a contour panel and the reverse is
    /// impossible too.
    pub fn add_panel_contour(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        contour: &Contour,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Id, ProjectError> {
        self.add_panel_contour_with_bevels(parent, name, contour, &[], material, last_known_thickness, placement)
    }

    /// Adds a contour panel of a declared standard type, in one revision (U139).
    #[allow(clippy::too_many_arguments)]
    pub fn add_panel_contour_of_kind(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        contour: &Contour,
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
        kind: PanelType,
    ) -> Result<Id, ProjectError> {
        self.add_panel_contour_with_bevels_of_kind(
            parent,
            name,
            contour,
            &[],
            material,
            last_known_thickness,
            placement,
            kind,
        )
    }

    /// Adds a contour panel with the end bevels a shaped fill measured, in one revision.
    ///
    /// The bevels name ring segments of the contour it is born with, so the record and the outline
    /// cannot disagree: both are validated against the candidate panel before it enters the tree.
    #[allow(clippy::too_many_arguments)]
    pub fn add_panel_contour_with_bevels(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        contour: &Contour,
        bevels: &[EdgeBevel],
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
    ) -> Result<Id, ProjectError> {
        self.add_panel_contour_with_bevels_of_kind(
            parent,
            name,
            contour,
            bevels,
            material,
            last_known_thickness,
            placement,
            PanelType::Shelf,
        )
    }

    /// Adds a contour panel with the end bevels a shaped fill measured, in one revision, of a
    /// declared standard type (U139).
    #[allow(clippy::too_many_arguments)]
    pub fn add_panel_contour_with_bevels_of_kind(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        contour: &Contour,
        bevels: &[EdgeBevel],
        material: Option<ItemId>,
        last_known_thickness: Length,
        placement: Placement,
        kind: PanelType,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        // The ring is in the panel-local frame, so the anchor's shift turns by the effective frame
        // the type's stance gives the stored placement (U139).
        let frame = kind.frame_placement(placement).map_err(|_| ProjectError::CreationFrame { id })?;
        let rebased = rebase_origin_at(contour.clone(), frame, FrameAnchor::BASE_CORNER)
            .map_err(|_| ProjectError::CreationFrame { id })?;
        let stored = kind.stored_placement(rebased.placement).map_err(|_| ProjectError::CreationFrame { id })?;
        let mut panel = Panel::new_contour(id, name, rebased.content, material, last_known_thickness, stored)?;
        panel.set_kind(kind);
        panel.set_bevels(bevels.to_vec());
        panel.validate_bevels()?;
        if !bevels.is_empty() {
            let geometry = panel.geometry_with_fallbacks()?;
            if panel.bevel_violation(panel.nominal_size(), &geometry)?.is_some() {
                return Err(ProjectError::BevelRemovesBody { panel: id });
            }
        }
        if self.attach(parent, None, Node::Panel(panel)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }
}

/// Validates edge banding on a panel.
pub(super) fn validate_panel_banding(panel: &Panel) -> Result<(), ProjectError> {
    let mut seen = HashSet::new();
    for band in panel.edge_banding() {
        if !matches!(band.edge().get(), 1..=4) {
            return Err(ProjectError::UnsupportedEdgeBanding { panel: panel.id(), edge: band.edge() });
        }
        if !seen.insert(band.edge().get()) {
            return Err(ProjectError::DuplicateEdgeBanding { panel: panel.id(), edge: band.edge() });
        }
    }
    Ok(())
}

/// The geometry error of a panel whose bands are applied, when the core is gone.
///
/// Opposing included bands that meet do not always make the offset contour error: the offset
/// lines cross and the joined polygon can come out inverted with positive bounds, so the core's
/// signed area is checked too (a valid core of the counter-clockwise outline stays positive).
fn banded_core_error(panel: &Panel) -> Option<PanelGeometryError> {
    if let Err(error) = panel.geometry_with_fallbacks() {
        return Some(error);
    }
    let core = panel.core_contour_for_with(panel.nominal_size(), |spec| spec.last_known_thickness());
    match core {
        Ok(contour) if contour.signed_area().is_some_and(|area| area > 0.0) => None,
        Ok(_) | Err(_) => Some(PanelGeometryError::Contour),
    }
}

/// Names the record that left a panel without a positive core, replaying the batch one record at
/// a time only after the whole batch already failed its core check.
fn banding_geometry_refusal(panel: &Panel, batch: &PanelBandingSet, error: PanelGeometryError) -> ProjectError {
    let id = panel.id();
    let mut candidate = panel.clone();
    for band in &batch.edges {
        let segment = SegmentSource::Edge(band.edge());
        if let Err(apply_error) = candidate.apply_edge_banding(band.clone()) {
            return ProjectError::from(apply_error);
        }
        if let Some(error) = banded_core_error(&candidate) {
            return named_banding_refusal(id, segment, error);
        }
    }
    for band in &batch.corners {
        let segment = SegmentSource::Corner(band.corner());
        candidate.upsert_corner_banding(band.clone());
        if let Some(error) = banded_core_error(&candidate) {
            return named_banding_refusal(id, segment, error);
        }
    }
    for band in &batch.rings {
        let segment = SegmentSource::Ring(band.segment());
        if let Err(apply_error) = candidate.apply_ring_banding(band.clone()) {
            return ProjectError::from(apply_error);
        }
        if let Some(error) = banded_core_error(&candidate) {
            return named_banding_refusal(id, segment, error);
        }
    }
    ProjectError::PanelGeometry(error)
}

/// A core that is gone names the segment whose band crossed it; any other geometry error passes on.
fn named_banding_refusal(panel: Id, segment: SegmentSource, error: PanelGeometryError) -> ProjectError {
    match error {
        PanelGeometryError::NonPositive { .. } | PanelGeometryError::Contour => {
            ProjectError::BandingEmptiesCore { panel, segment }
        }
        other => ProjectError::PanelGeometry(other),
    }
}

fn validate_panel_machining(panel: &Panel, geometry: &PanelGeometry) -> Result<(), ProjectError> {
    for machining in panel.machining() {
        match machining.params() {
            MachiningParams::Cutout(cutout) => {
                validate_cutout_geometry(panel.id(), geometry, cutout.shape(), cutout.depth())?;
            }
            MachiningParams::Groove(groove) => {
                let anchor = machining.anchor();
                let edge =
                    anchor.as_edge().ok_or(ProjectError::MachiningAnchorUnsupported { panel: panel.id(), anchor })?;
                validate_groove_geometry(panel, geometry, edge, groove)?;
            }
            MachiningParams::Milling(milling) => validate_milling_geometry(panel.id(), geometry, milling)?,
            MachiningParams::Fasten(fastening) => {
                let anchor = machining.anchor();
                let edge =
                    anchor.as_edge().ok_or(ProjectError::MachiningAnchorUnsupported { panel: panel.id(), anchor })?;
                validate_fasten_geometry(panel.id(), geometry, edge, fastening)?;
            }
        }
    }
    validate_cutout_overlaps(panel.id(), panel.machining())?;
    validate_core(panel, geometry, None, None)
}

fn validate_machining_entry(
    panel: &Panel,
    anchor: MachiningAnchor,
    params: &MachiningParams,
    exclude: Option<MachiningId>,
) -> Result<(), ProjectError> {
    let geometry = panel.geometry_with_fallbacks()?;
    if !params.descriptor().capabilities().accepts_anchor(anchor) {
        return Err(ProjectError::MachiningAnchorUnsupported { panel: panel.id(), anchor });
    }
    match params {
        MachiningParams::Cutout(cutout) => {
            validate_cutout_geometry(panel.id(), &geometry, cutout.shape(), cutout.depth())?;
            for machining in panel.machining() {
                if exclude == Some(machining.id()) {
                    continue;
                }
                let Some(existing) = machining.cutout() else {
                    continue;
                };
                let both_through =
                    matches!(cutout.depth(), CutoutDepth::Through) && matches!(existing.depth(), CutoutDepth::Through);
                if !both_through && cutout_shapes_overlap(cutout.shape(), existing.shape())? {
                    return Err(ProjectError::CutoutOverlap { panel: panel.id(), other: machining.id() });
                }
            }
            let candidate = match cutout.depth() {
                CutoutDepth::Through => Some(cutout.shape().region()?),
                CutoutDepth::Blind { .. } => None,
            };
            validate_core(panel, &geometry, candidate.as_ref(), exclude)
        }
        MachiningParams::Groove(groove) => {
            let edge =
                anchor.as_edge().ok_or(ProjectError::MachiningAnchorUnsupported { panel: panel.id(), anchor })?;
            validate_groove_geometry(panel, &geometry, edge, groove)
        }
        MachiningParams::Milling(milling) => validate_milling_geometry(panel.id(), &geometry, milling),
        MachiningParams::Fasten(fastening) => {
            let edge =
                anchor.as_edge().ok_or(ProjectError::MachiningAnchorUnsupported { panel: panel.id(), anchor })?;
            validate_fasten_geometry(panel.id(), &geometry, edge, fastening)
        }
    }
}

/// Checks a groove against the end it is cut into.
///
/// A slot opens at the end face, so its depth is measured across the panel and must stop short of
/// the opposite side, its width plus its offset has to fit the thickness, and a bounded run has to
/// end inside its edge. The end is a straight stretch of the outline: one of a rectangle's four
/// edges, or a straight segment of a contour ring — which is what an imported board has, so a panel
/// that is a ring can carry a groove on any of its straight segments. An arc segment is refused with
/// a sentence rather than a quietly straight slot, because the cutter would have to follow the arc.
fn validate_groove_geometry(
    panel: &Panel,
    geometry: &PanelGeometry,
    edge: EdgeRef,
    groove: &Groove,
) -> Result<(), ProjectError> {
    let id = panel.id();
    if !groove.width().is_positive() {
        return Err(ProjectError::GrooveInvalid { panel: id, field: "width" });
    }
    if !groove.depth().is_positive() {
        return Err(ProjectError::GrooveInvalid { panel: id, field: "depth" });
    }
    if groove.offset().is_negative() {
        return Err(ProjectError::GrooveInvalid { panel: id, field: "offset" });
    }
    let thickness = geometry.thickness();
    let fits = groove.offset().checked_add(groove.width()).is_some_and(|near| near <= thickness);
    if !fits {
        return Err(ProjectError::GrooveTooWide {
            panel: id,
            width: groove.width(),
            offset: groove.offset(),
            thickness,
        });
    }
    // The depth is measured across the panel and the span along the edge, so which of the two sizes
    // is which follows from the edge: the bottom and top edges run along X, a ring segment carries
    // its own length and its own inward side.
    let (across, along) = match edge {
        EdgeRef::Rect { edge: end } => match end.get() {
            1 | 3 => (geometry.core_width(), geometry.core_length()),
            2 | 4 => (geometry.core_length(), geometry.core_width()),
            _ => return Err(ProjectError::GrooveEdgeUnsupported { panel: id, edge }),
        },
        EdgeRef::Ring { segment } => ring_end_extent(panel, segment)?,
    };
    if groove.depth() >= across {
        return Err(ProjectError::GrooveTooDeep { panel: id, depth: groove.depth(), available: across });
    }
    if let GrooveSpan::Bounded { length } = groove.span()
        && (!length.is_positive() || length > along)
    {
        return Err(ProjectError::GrooveSpanInvalid { panel: id, length, available: along });
    }
    Ok(())
}

/// How far a groove may reach in from one segment of a contour ring, and how long that segment is.
///
/// The extent is measured from the segment's own line towards the middle of the panel: the stored
/// ring travels counter-clockwise, so its left normal points inwards (ADR 0072), and the widest
/// distance any nominal segment's end stands on that side is the material the slot has to stop
/// short of. A segment that is an arc answers nothing, because its line is not a line.
fn ring_end_extent(panel: &Panel, segment: ContourSegmentId) -> Result<(Length, Length), ProjectError> {
    let id = panel.id();
    let edge = EdgeRef::Ring { segment };
    let segments = panel.nominal_segments().map_err(|_| ProjectError::GrooveEdgeUnsupported { panel: id, edge })?;
    let Some((geom::Segment::Line(line), _)) =
        segments.iter().find(|(_, source)| *source == SegmentSource::Ring(segment))
    else {
        return Err(ProjectError::GrooveEdgeUnsupported { panel: id, edge });
    };
    let start = line.start();
    let direction = line.end() - start;
    let along = direction.length();
    if !along.is_finite() || along <= 0.0 {
        return Err(ProjectError::GrooveEdgeUnsupported { panel: id, edge });
    }
    let inward = line.left_normal();
    let mut across = 0.0_f64;
    for (segment, _) in &segments {
        for point in [segment.start(), segment.end()] {
            let offset = (point - start).dot(inward);
            if offset.is_finite() {
                across = across.max(offset);
            }
        }
    }
    let Some(across) = Length::from_millimetres_f64(across) else {
        return Err(ProjectError::GrooveEdgeUnsupported { panel: id, edge });
    };
    let Some(along) = Length::from_millimetres_f64(along) else {
        return Err(ProjectError::GrooveEdgeUnsupported { panel: id, edge });
    };
    Ok((across, along))
}

/// Checks a milling's offset against the panel it follows.
///
/// The cutter's radius is not here: it comes from the catalogue, and a record whose cutter has left
/// the park — or whose offset runs further inside the outline than its own radius — is a diagnostic
/// that names it, never a guessed size or a quietly narrowed pass.
fn validate_milling_geometry(panel: Id, _geometry: &PanelGeometry, milling: &Milling) -> Result<(), ProjectError> {
    if milling.offset().is_negative() {
        return Err(ProjectError::MillingOffsetInvalid { panel, offset: milling.offset() });
    }
    Ok(())
}

/// Checks a fastener row against the end it is drilled into.
///
/// A row is a stretch of a straight edge: its inset and its run have to stay inside the end, and a
/// ring segment is refused with a sentence rather than a quietly straight run, exactly as a groove
/// is (the segment has no straight length to measure a row along). Which of the panel's sizes the
/// end runs along follows from the edge, as it does for a groove.
fn validate_fasten_geometry(
    panel: Id,
    geometry: &PanelGeometry,
    edge: EdgeRef,
    fastening: &Fastening,
) -> Result<(), ProjectError> {
    let EdgeRef::Rect { edge: id } = edge else {
        return Err(ProjectError::FastenEdgeUnsupported { panel, edge });
    };
    // The row runs along the end, so its length is the panel size that end follows: the bottom and
    // top edges run along X, the two sides along Y.
    let along = match id.get() {
        1 | 3 => geometry.core_length(),
        2 | 4 => geometry.core_width(),
        _ => return Err(ProjectError::FastenEdgeUnsupported { panel, edge }),
    };
    if fastening.span().along(along).is_none() {
        return Err(ProjectError::FastenSpanInvalid { panel, available: along });
    }
    Ok(())
}

fn validate_cutout_geometry(
    panel: Id,
    geometry: &PanelGeometry,
    shape: &CutoutShape,
    depth: CutoutDepth,
) -> Result<(), ProjectError> {
    let region = shape.region()?;
    match depth {
        CutoutDepth::Through => {
            if !geometry.cutout_reaches_core(&region)? {
                return Err(ProjectError::CutoutOutsidePanel { panel });
            }
        }
        CutoutDepth::Blind { depth } => {
            if !geometry.cutout_fits_core(&region)? {
                return Err(ProjectError::CutoutOutsidePanel { panel });
            }
            let thickness = geometry.thickness();
            if !depth.is_positive() || depth >= thickness {
                return Err(ProjectError::CutoutDepthInvalid { panel, depth, thickness });
            }
        }
    }
    Ok(())
}

fn validate_cutout_overlaps(panel: Id, machining: &[Machining]) -> Result<(), ProjectError> {
    let cutouts: Vec<(MachiningId, &Cutout)> =
        machining.iter().filter_map(|machining| machining.cutout().map(|cutout| (machining.id(), cutout))).collect();
    for (index, (_id, cutout)) in cutouts.iter().enumerate() {
        for (other_id, other) in &cutouts[..index] {
            let both_through =
                matches!(cutout.depth(), CutoutDepth::Through) && matches!(other.depth(), CutoutDepth::Through);
            if !both_through && cutout_shapes_overlap(cutout.shape(), other.shape())? {
                return Err(ProjectError::CutoutOverlap { panel, other: *other_id });
            }
        }
    }
    Ok(())
}

fn validate_core(
    panel: &Panel,
    geometry: &PanelGeometry,
    extra: Option<&Region>,
    exclude: Option<MachiningId>,
) -> Result<(), ProjectError> {
    match core_violation_of(panel, geometry, extra, exclude)? {
        Some(CoreViolation::Removed) => Err(ProjectError::CutoutRemovesCore { panel: panel.id() }),
        Some(CoreViolation::Split) => Err(ProjectError::CutoutSplitsCore { panel: panel.id() }),
        None => Ok(()),
    }
}

/// Whether two cutout outlines share area.
///
/// A rectangle pair uses the exact rectangle test. A contour takes part as a chord polygon sampled
/// at the self-intersection resolution, so a contour against a rectangle or another contour is
/// decided by edge contact and vertex containment. The chord-pair budget keeps a hostile pair from
/// buying unbounded work.
fn cutout_shapes_overlap(first: &CutoutShape, second: &CutoutShape) -> Result<bool, ProjectError> {
    if let (CutoutShape::Rectangle(a), CutoutShape::Rectangle(b)) = (first, second) {
        return Ok(rects_overlap(*a, *b));
    }
    let first = cutout_polygon(first)?;
    let second = cutout_polygon(second)?;
    polygons_overlap(&first, &second)
}

/// The outline as a closed chord polygon in whole micrometres.
fn cutout_polygon(shape: &CutoutShape) -> Result<Vec<[i64; 2]>, ProjectError> {
    match shape {
        CutoutShape::Rectangle(rect) => Ok(rect_polygon(*rect)),
        CutoutShape::Contour(contour) => {
            let points = contour.sampled_points(SELF_INTERSECTION_TOLERANCE_MICROMETRES)?;
            Ok(points.into_iter().map(|point| [point[0].micrometres(), point[1].micrometres()]).collect())
        }
    }
}

fn rect_polygon(rect: PanelRect) -> Vec<[i64; 2]> {
    let x0 = rect.x().micrometres();
    let y0 = rect.y().micrometres();
    let x1 = x0.saturating_add(rect.width().micrometres());
    let y1 = y0.saturating_add(rect.height().micrometres());
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn polygons_overlap(first: &[[i64; 2]], second: &[[i64; 2]]) -> Result<bool, ProjectError> {
    let first_count = first.len();
    let second_count = second.len();
    if first_count < 3 || second_count < 3 {
        return Ok(false);
    }
    if !SegBounds::of(first).overlaps(SegBounds::of(second)) {
        return Ok(false);
    }
    if first_count.saturating_mul(second_count) > MAX_SELF_INTERSECTION_PAIRS {
        return Err(ContourError::SamplingTooDetailed { max: MAX_SELF_INTERSECTION_PAIRS }.into());
    }
    for index in 0..first_count {
        let (Some(a), Some(b)) = (first.get(index), first.get((index + 1) % first_count)) else {
            continue;
        };
        for other in 0..second_count {
            let (Some(c), Some(d)) = (second.get(other), second.get((other + 1) % second_count)) else {
                continue;
            };
            if segments_touch(*a, *b, *c, *d) {
                return Ok(true);
            }
        }
    }
    Ok(first.iter().any(|point| point_in_polygon(*point, second))
        || second.iter().any(|point| point_in_polygon(*point, first)))
}

/// Whether a point lies inside a chord polygon, by the even-odd rule.
///
/// A point on the boundary is decided by the edge test the caller runs first; here only a point
/// strictly inside toggles the parity.
fn point_in_polygon(point: [i64; 2], polygon: &[[i64; 2]]) -> bool {
    let count = polygon.len();
    if count < 3 {
        return false;
    }
    let mut inside = false;
    for index in 0..count {
        let (Some(current), Some(previous)) = (polygon.get(index), polygon.get((index + count - 1) % count)) else {
            continue;
        };
        let (a, b) = (*previous, *current);
        if (a[1] > point[1]) == (b[1] > point[1]) {
            continue;
        }
        let dx = i128::from(b[0]) - i128::from(a[0]);
        let dy = i128::from(b[1]) - i128::from(a[1]);
        let cross = dx * (i128::from(point[1]) - i128::from(a[1])) - (i128::from(point[0]) - i128::from(a[0])) * dy;
        if (cross > 0) == (dy > 0) {
            inside = !inside;
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use crate::fixtures::*;
    use crate::*;

    use geom::{DQuat, DVec3};

    /// A panel in the sample project, ready to take a groove or a milling.
    fn panel_to_machine() -> (Project, Id) {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(root, "Side", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        (project, panel)
    }

    /// The bottom edge of a panel: the end a back sheet's slot is cut into.
    fn bottom_edge() -> EdgeRef {
        EdgeRef::Rect { edge: EdgeId::new(1).expect("edge 1") }
    }

    fn a_groove(width: i64, depth: i64, offset: i64) -> MachiningParams {
        MachiningParams::Groove(Groove::new(
            millimetres(width),
            millimetres(depth),
            millimetres(offset),
            GrooveSpan::Through,
        ))
    }

    #[test]
    fn a_groove_lands_on_an_edge_and_is_one_machining_record() {
        let (mut project, panel) = panel_to_machine();
        let groove =
            project.add_machining(panel, MachiningAnchor::edge(bottom_edge()), a_groove(4, 8, 7)).expect("a groove");
        let (_, record) = project.panel(panel).expect("panel").machining_at(groove).expect("the record");
        assert_eq!(record.groove().expect("a groove").width(), millimetres(4));
        assert!(record.cutout().is_none() && record.milling().is_none());
    }

    #[test]
    fn a_groove_wider_than_the_board_is_refused_with_the_numbers() {
        let (mut project, panel) = panel_to_machine();
        // 4 mm of slot at 16 mm from face B does not fit an 18 mm board.
        let error = project
            .add_machining(panel, MachiningAnchor::edge(bottom_edge()), a_groove(4, 8, 16))
            .expect_err("the slot does not fit the thickness");
        assert!(
            matches!(error, ProjectError::GrooveTooWide { width, offset, thickness, .. }
                if width == millimetres(4) && offset == millimetres(16) && thickness == millimetres(18)),
            "{error:?}"
        );
    }

    #[test]
    fn a_groove_deeper_than_the_board_is_refused() {
        let (mut project, panel) = panel_to_machine();
        // The bottom edge runs along X, so the depth is measured across the 500 mm width.
        let error = project
            .add_machining(panel, MachiningAnchor::edge(bottom_edge()), a_groove(4, 500, 7))
            .expect_err("the slot reaches the far side");
        assert!(
            matches!(error, ProjectError::GrooveTooDeep { depth, available, .. }
            if depth == millimetres(500) && available == millimetres(500)),
            "{error:?}"
        );
    }

    #[test]
    fn a_groove_lands_on_a_face_or_on_an_arc_and_is_refused_there() {
        let (mut project, panel) = panel_to_machine();
        let on_a_face = project
            .add_machining(panel, MachiningAnchor::face(FaceSide::A), a_groove(4, 8, 7))
            .expect_err("a groove opens at an end");
        assert!(matches!(on_a_face, ProjectError::MachiningAnchorUnsupported { .. }), "{on_a_face:?}");
        // A ring panel's straight segments take a groove (I6); an arc has no line to cut along.
        let size = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("a size");
        project
            .set_panel_shape(panel, size, PanelOutline::Contour { contour: rounded_ring() }, &[], PanelTrims::ZERO)
            .expect("a rounded ring");
        let arc = project
            .panel(panel)
            .expect("the panel")
            .outline_contour()
            .expect("a ring")
            .entries()
            .get(1)
            .map(|entry| entry.id())
            .expect("the arc is the second segment");
        let error = project
            .add_machining(panel, MachiningAnchor::edge(EdgeRef::Ring { segment: arc }), a_groove(4, 8, 7))
            .expect_err("an arc has no straight end");
        assert!(matches!(error, ProjectError::GrooveEdgeUnsupported { .. }), "{error:?}");
    }

    #[test]
    fn a_groove_follows_a_straight_segment_of_a_contour_panel() {
        // A board imported from another program is a ring, so the ends a slot opens at are ring
        // segments: a straight one is measured inwards from its own line, exactly as a rectangle's
        // edge is, and the depth has to stop short of the material on that side (I6).
        let (mut project, panel) = panel_to_machine();
        project.convert_panel_to_contour(panel).expect("a ring");
        let bottom = project
            .panel(panel)
            .expect("the panel")
            .outline_contour()
            .expect("a ring")
            .entries()
            .first()
            .map(|entry| entry.id())
            .expect("the first segment");
        let groove = project
            .add_machining(panel, MachiningAnchor::edge(EdgeRef::Ring { segment: bottom }), a_groove(4, 8, 7))
            .expect("a groove on a straight ring segment");
        let (_, record) = project.panel(panel).expect("the panel").machining_at(groove).expect("the record");
        assert_eq!(record.groove().expect("a groove").width(), millimetres(4));

        // The 500 mm side is the material behind that end, so a slot 500 deep reaches the far side.
        let error = project
            .add_machining(panel, MachiningAnchor::edge(EdgeRef::Ring { segment: bottom }), a_groove(4, 500, 7))
            .expect_err("the slot reaches the far side");
        assert!(
            matches!(error, ProjectError::GrooveTooDeep { available, .. } if available == millimetres(500)),
            "{error:?}"
        );
    }

    #[test]
    fn a_bounded_groove_ends_inside_its_edge() {
        let (mut project, panel) = panel_to_machine();
        let too_long = MachiningParams::Groove(Groove::new(
            millimetres(4),
            millimetres(8),
            millimetres(7),
            GrooveSpan::Bounded { length: millimetres(701) },
        ));
        let error = project
            .add_machining(panel, MachiningAnchor::edge(bottom_edge()), too_long)
            .expect_err("the run is longer than the edge");
        assert!(
            matches!(error, ProjectError::GrooveSpanInvalid { length, available, .. }
            if length == millimetres(701) && available == millimetres(700)),
            "{error:?}"
        );
    }

    #[test]
    fn a_fastener_row_is_one_record_on_an_end_and_survives_a_round_trip() {
        let (mut project, panel) = panel_to_machine();
        let fastener = ItemId::new(21, 3).expect("a fastener");
        let row = MachiningParams::Fasten(Fastening::new(
            fastener,
            FastenSpan::Bounded { from: FastenEnd::Start, inset: millimetres(37), length: millimetres(200) },
        ));
        let record = project.add_machining(panel, MachiningAnchor::edge(bottom_edge()), row).expect("a row");
        let (_, stored) = project.panel(panel).expect("panel").machining_at(record).expect("the record");
        let fastening = stored.fastening().expect("a fastener row");
        assert_eq!(fastening.fastener(), fastener);
        // The row is hardware, not a cut: it is in the list and it changes nothing else about the part.
        assert!(stored.cutout().is_none() && stored.groove().is_none() && stored.milling().is_none());
    }

    #[test]
    fn a_fastener_row_beyond_its_end_or_on_a_ring_is_refused() {
        let (mut project, panel) = panel_to_machine();
        let fastener = ItemId::new(21, 3).expect("a fastener");
        // The bottom edge runs the panel's 700 mm length, so a row that starts at 600 and runs 200
        // reaches past the far corner.
        let too_long = MachiningParams::Fasten(Fastening::new(
            fastener,
            FastenSpan::Bounded { from: FastenEnd::Start, inset: millimetres(600), length: millimetres(200) },
        ));
        let error = project
            .add_machining(panel, MachiningAnchor::edge(bottom_edge()), too_long)
            .expect_err("the row reaches past the end");
        assert!(
            matches!(error, ProjectError::FastenSpanInvalid { available, .. } if available == millimetres(700)),
            "{error:?}"
        );

        // A ring segment has no straight length to measure a row along, as it has none for a groove.
        let on_a_ring = MachiningAnchor::edge(EdgeRef::Ring { segment: ContourSegmentId::new(1).expect("segment 1") });
        let whole = MachiningParams::Fasten(Fastening::new(fastener, FastenSpan::Whole));
        let error = project.add_machining(panel, on_a_ring, whole).expect_err("an arc has no straight end");
        assert!(matches!(error, ProjectError::FastenEdgeUnsupported { .. }), "{error:?}");

        // A row belongs to an end: a face anchor is refused by the kind itself.
        let on_a_face = MachiningParams::Fasten(Fastening::new(fastener, FastenSpan::Whole));
        let error = project
            .add_machining(panel, MachiningAnchor::face(FaceSide::A), on_a_face)
            .expect_err("a row runs along an end");
        assert!(matches!(error, ProjectError::MachiningAnchorUnsupported { .. }), "{error:?}");
    }

    #[test]
    fn a_milling_names_its_cutter_and_runs_on_the_outline() {
        let (mut project, panel) = panel_to_machine();
        let cutter = ItemId::new(3, 1).expect("a cutter");
        let params = MachiningParams::Milling(Milling::new(cutter, millimetres(1)));
        let record = project.add_machining(panel, MachiningAnchor::face(FaceSide::A), params).expect("a milling");
        let (_, stored) = project.panel(panel).expect("panel").machining_at(record).expect("the record");
        let milling = stored.milling().expect("a milling");
        assert_eq!((milling.cutter(), milling.offset()), (cutter, millimetres(1)));

        // A negative offset would put the axis outside the board, which is not a pass at all.
        let outside = MachiningParams::Milling(Milling::new(cutter, Length::from_micrometres(-1)));
        let error = project
            .add_machining(panel, MachiningAnchor::face(FaceSide::A), outside)
            .expect_err("the axis runs outside the outline");
        assert!(matches!(error, ProjectError::MillingOffsetInvalid { .. }), "{error:?}");
    }

    #[test]
    fn a_panel_takes_a_new_shape_in_one_revision() {
        // The one write a build change needs (U123): outline, nominal size and bevels in a single
        // number, validated the way a creation validates a candidate.
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(root, "Shelf", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        let before = project.revision();
        let length = Length::from_millimetres(600).expect("a length");
        let width = Length::from_millimetres(300).expect("a width");
        let narrow = PanelNominalSize::new(length, width).expect("a size");

        let revision = project
            .set_panel_shape(panel, narrow, PanelOutline::default(), &[], PanelTrims::ZERO)
            .expect("the shape is written");
        assert_eq!(revision, before.checked_next().expect("revision"), "one revision");
        assert_eq!(project.panel(panel).expect("panel").nominal_size(), narrow);

        // A bevel naming a ring segment the outline does not have is refused, and the panel keeps
        // its shape.
        let wide = PanelNominalSize::new(length, sample_nominal().width()).expect("a size");
        let bevel = EdgeBevel::new(
            EdgeRef::Ring { segment: ContourSegmentId::new(7).expect("a segment id") },
            units::Degrees::from_millidegrees(45_000),
        )
        .expect("a 45 degree bevel");
        let refusal = project.set_panel_shape(
            panel,
            wide,
            PanelOutline::default(),
            std::slice::from_ref(&bevel),
            PanelTrims::ZERO,
        );
        assert!(refusal.is_err(), "a rectangle panel has no ring segment 7");
        assert_eq!(project.panel(panel).expect("panel").nominal_size(), narrow, "a refusal changes nothing");
        assert_eq!(project.revision(), before.checked_next().expect("revision"), "and moves no number");
    }

    #[test]
    fn an_end_trim_cuts_the_material_and_never_moves_the_frame() {
        // A trim is the workshop's «подрезка торца» (U124, ADR 0240): positive cuts the end in,
        // negative lets the board out. The nominal rectangle is the panel's frame — the handle its
        // position is controlled by — so a trim changes the material and leaves the origin, the
        // nominal size and the placement exactly where they were.
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(root, "Front", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        let size = sample_nominal();
        let placed = project.panel(panel).expect("the panel").placement();

        // The far end (edge 2) is cut in by 10 mm: the board shortens from that end alone.
        project.set_panel_trim(panel, RectEdge::Right.id(), millimetres(10)).expect("the far end is cut in");
        let trimmed = project.panel(panel).expect("the panel");
        assert_eq!(trimmed.nominal_size(), size, "the nominal frame is where it was");
        assert_eq!(trimmed.placement(), placed, "and so is the origin");
        let geometry = trimmed.geometry_with_fallbacks().expect("the board resolves");
        assert_eq!(
            geometry.core_length(),
            size.length().checked_sub(millimetres(10)).expect("a length"),
            "the material is a trim shorter"
        );
        assert_eq!(geometry.core_width(), size.width(), "the other pair is untouched");
        assert!(geometry.core_x().is_zero(), "the cut end is the far one, so the core still starts at the frame");

        // The near end (edge 4) is cut in too: the frame stays and the material's start moves in.
        project.set_panel_trim(panel, RectEdge::Left.id(), millimetres(10)).expect("the near end is cut in");
        let trimmed = project.panel(panel).expect("the panel");
        assert_eq!(trimmed.nominal_size(), size, "the frame is still the frame");
        assert_eq!(trimmed.placement(), placed, "and the origin never moved");
        let geometry = trimmed.geometry_with_fallbacks().expect("the board resolves");
        assert_eq!(
            geometry.core_length(),
            size.length().checked_sub(millimetres(20)).expect("a length"),
            "both cut ends shorten the board"
        );
        assert_eq!(geometry.core_x(), millimetres(10), "and the material starts a trim inside the frame");

        // A negative number is the lap: the material runs past the frame on that end alone.
        project.set_panel_trim(panel, RectEdge::Top.id(), millimetres(-14)).expect("the end is let out");
        let trimmed = project.panel(panel).expect("the panel");
        assert_eq!(trimmed.nominal_size(), size, "the frame did not change");
        assert_eq!(trimmed.placement(), placed, "nor did the origin");
        let geometry = trimmed.geometry_with_fallbacks().expect("the board resolves");
        assert_eq!(
            geometry.core_width(),
            size.width().checked_add(millimetres(14)).expect("a width"),
            "the material laps 14 mm past the frame"
        );
    }

    #[test]
    fn a_trimmed_board_answers_the_size_and_the_ring_the_two_numbers_name() {
        // The task's own case (N31): a 700 x 500 frame cut 2 mm in at one end and let 14 mm out at
        // the opposite one is a 700 x 512 board, and the ring the outline generator draws is that
        // rectangle, 2 mm inside the frame at the cut end. One derivation answers both, so the
        // card, the exporter and the mesh cannot tell three stories about one board (ADR 0240).
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(root, "Front", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        let frame = sample_nominal();
        project.set_panel_trim(panel, RectEdge::Bottom.id(), millimetres(2)).expect("a cut end");
        project.set_panel_trim(panel, RectEdge::Top.id(), millimetres(-14)).expect("a lap at the other");
        let panel = project.panel(panel).expect("the panel");
        assert_eq!(panel.nominal_size(), frame, "the frame is where it was");

        let made = panel.manufactured_size().expect("the board resolves");
        assert_eq!(made.length(), frame.length(), "the length is untouched");
        assert_eq!(made.width(), frame.width().checked_add(millimetres(12)).expect("a width"));

        let (ring, sources) = panel.contour_with_sources().expect("the ring");
        assert_eq!(sources.len(), 4, "a rectangle draws four segments");
        let (low, high) = ring.bounds().expect("the ring has bounds");
        assert!((low.y - 2.0).abs() < 1.0e-6, "the cut end sits 2 mm inside the frame: {low:?}");
        assert!(
            (high.y - frame.width().millimetres_f64() - 14.0).abs() < 1.0e-6,
            "and the lap runs 14 mm past it: {high:?}"
        );
        assert!(low.x.abs() < 1.0e-6 && (high.x - frame.length().millimetres_f64()).abs() < 1.0e-6);
        assert!(
            (high.y - low.y - made.width().millimetres_f64()).abs() < 1.0e-6,
            "the ring spans the size the board answers"
        );

        // A board with no trim is the frame to the micrometre, so an ordinary panel is unaffected.
        let id = panel.id();
        project.set_panel_trim(id, RectEdge::Bottom.id(), Length::ZERO).expect("the cut end is put back");
        project.set_panel_trim(id, RectEdge::Top.id(), Length::ZERO).expect("and the lap");
        let plain = project.panel(id).expect("the panel");
        assert_eq!(plain.manufactured_size().expect("the board resolves"), frame, "an untrimmed board is its frame");
    }

    #[test]
    fn a_trim_does_not_accumulate_and_the_first_number_puts_the_end_back() {
        // The number belongs to the end: the same number twice moves nothing, and the number the end
        // had puts the material back exactly — the defect a delta-shaped field would have.
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(root, "Front", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        let before = project.revision();
        project.set_panel_trim(panel, RectEdge::Bottom.id(), millimetres(-14)).expect("a lap");
        let lapped = project.panel(panel).expect("the panel").geometry_with_fallbacks().expect("geometry").core_width();
        assert_eq!(project.revision(), before.checked_next().expect("revision"), "one revision");
        project.set_panel_trim(panel, RectEdge::Bottom.id(), millimetres(-14)).expect("the same number");
        let again = project.panel(panel).expect("the panel").geometry_with_fallbacks().expect("geometry").core_width();
        assert_eq!(again, lapped, "the same number moves nothing");
        project.set_panel_trim(panel, RectEdge::Bottom.id(), Length::ZERO).expect("the end is put back");
        let back = project.panel(panel).expect("the panel");
        assert!(back.trims().is_zero(), "no end carries a trim");
        assert_eq!(back.nominal_size(), sample_nominal(), "the frame is the size it always was");
        let geometry = back.geometry_with_fallbacks().expect("the board resolves");
        assert_eq!(geometry.core_width(), sample_nominal().width(), "and so is the material");
        assert!(geometry.core_y().is_zero(), "the material starts at the frame's corner again");
    }

    #[test]
    fn a_trim_that_leaves_no_board_or_a_ring_is_refused_and_writes_nothing() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(root, "Front", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        let before = project.revision();
        // Two opposite ends that cut more than the board between them ask for a negative side.
        let refused = project.set_panel_trim(panel, RectEdge::Right.id(), millimetres(2_000));
        assert!(refused.is_err(), "a trim past the board is refused");
        assert_eq!(project.revision(), before, "a refusal moves no number");
        assert!(project.panel(panel).expect("the panel").trims().is_zero(), "and writes no record");

        // A ring has no four nominal ends, so the number has nothing to name.
        let contour = Contour::from_polygon(
            [
                [Length::ZERO, Length::ZERO],
                [millimetres(300), Length::ZERO],
                [millimetres(300), millimetres(200)],
                [Length::ZERO, millimetres(200)],
            ]
            .to_vec(),
        )
        .expect("a ring");
        let ringed = project
            .add_panel_contour(root, "Ring", &contour, None, sample_thickness(), Placement::IDENTITY)
            .expect("a contour panel");
        let refused = project.set_panel_trim(ringed, RectEdge::Right.id(), millimetres(10));
        assert!(
            matches!(refused, Err(ProjectError::PanelTrimNeedsRectangle { .. })),
            "a ring is refused by name: {refused:?}"
        );
    }

    #[test]
    fn a_new_panel_is_anchored_at_its_base_corner_in_a_nested_turned_parent() {
        let mut project = sample_project();
        let root = project.root().id();
        let parent_placement =
            Placement::new(DVec3::new(-320.0, 150.0, 700.0), DQuat::from_rotation_z(0.7)).expect("parent");
        let parent = project.add_component(root, "Frame", parent_placement).expect("container");

        let at_origin = project
            .add_panel(parent, "Back", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("panel at the parent origin");
        let panel = project.panel(at_origin).expect("panel");
        assert_eq!(panel.placement().translation(), DVec3::ZERO, "a new panel is at the parent origin");
        assert!(panel.pivot_local().is_zero(), "the base corner is the pivot");
        assert_eq!(
            project.pivot_world(at_origin).expect("world pivot"),
            parent_placement.translation(),
            "a zero local pivot is the parent origin"
        );

        let placement =
            Placement::new(DVec3::new(50.0, 20.0, 30.0), DQuat::from_rotation_z(-0.4)).expect("panel placement");
        let turned = project
            .add_panel(parent, "Top", sample_nominal(), None, sample_thickness(), placement)
            .expect("turned panel");
        let world = project.world_placement(turned).expect("world placement");
        let expected = Placement::compose(parent_placement, placement).expect("expected world");
        assert!(world.same_transform(expected));
        assert_eq!(
            project.pivot_world(turned).expect("world pivot"),
            world.transform_point(DVec3::ZERO),
            "a turned placement turns about the base corner, not the bounds centre"
        );
        assert_eq!(project.pivot_local(turned), Some(PivotLocal::ZERO));
    }

    #[test]
    fn clearing_an_unbanded_edge_is_rejected() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(RectCorner::TopRight.id(), CornerFeatureKind::Radius { radius: millimetres(20) })
                    .expect("radius"),
            )
            .expect("corner feature");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Right.id(), sample_material(), false, millimetres(2), millimetres(22))
                    .expect("band"),
            )
            .expect("apply band");
        assert_eq!(
            project.clear_edge_banding(panel_id, RectEdge::Top.id()),
            Err(ProjectError::EdgeBandingNotFound { panel: panel_id, edge: RectEdge::Top.id() })
        );
        assert_eq!(project.panel(panel_id).expect("panel").edge_banding().len(), 1);
    }

    #[test]
    fn project_resizes_panels_and_reports_missing_ids() {
        let mut project = sample_project();
        let panel_id = Id::new(4).expect("id");
        let nominal = PanelNominalSize::new(millimetres(900), millimetres(600)).expect("valid size");
        let placement = Placement::new(DVec3::new(100.0, 20.0, 30.0), DQuat::from_rotation_z(0.25)).expect("placement");
        project.set_node_placement(panel_id, placement).expect("place the panel");
        let revision = project.revision();

        let resized = project.set_panel_nominal_size(panel_id, nominal).expect("resize panel");
        assert_eq!(resized.get(), revision.get() + 1);
        assert_eq!(project.revision(), resized);
        let panel = project.panel(panel_id).expect("panel exists");
        assert_eq!(panel.nominal_size(), nominal);
        assert_eq!(panel.placement(), placement, "a resize keeps the base corner, so the translation stays");
        assert_eq!(panel.pivot_local(), PivotLocal::ZERO, "a panel's pivot is derived and stays at its base corner");

        let missing = Id::new(999).expect("id");
        assert_eq!(project.set_panel_nominal_size(missing, nominal), Err(ProjectError::PanelNotFound { id: missing }));
        assert_eq!(project.revision(), resized);
    }

    #[test]
    fn a_vertex_edit_never_reaches_a_panel() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let revision = project.revision();
        let target = [millimetres(1), millimetres(1), millimetres(1)];

        assert_eq!(
            project.move_mesh_vertices(panel_id, &[(0, target)]),
            Err(ProjectError::NotAMeshObject { id: panel_id })
        );
        assert_eq!(project.revision(), revision);
    }

    #[test]
    fn project_adds_cutouts_and_allocates_ids() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Rectangle(sample_rect(10, 10, 100, 50));

        let cutout_id =
            project.add_cutout(panel_id, shape.clone(), CutoutDepth::Through, FaceSide::A).expect("add cutout");
        assert_eq!(cutout_id.get(), 5);
        assert_eq!(project.next_id().get(), 6);
        assert_eq!(project.revision().get(), 1);
        let panel = project.panel(panel_id).expect("panel exists");
        assert_eq!(panel.machining().len(), 1);
        let machining = &panel.machining()[0];
        assert_eq!(machining.id(), cutout_id);
        assert_eq!(machining.anchor().as_face(), Some(FaceSide::A));
        let cutout = machining.cutout().expect("a cutout record");
        assert_eq!(cutout.shape(), &shape);
        assert_eq!(cutout.depth(), CutoutDepth::Through);
        assert!(project.validate().is_ok());

        let text = serde_json::to_string(&project).expect("serialize project");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize project");
        assert_eq!(decoded, project);
    }

    #[test]
    fn cutouts_reject_invalid_depth_bounds_and_overlap_without_side_effects() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Rectangle(sample_rect(10, 10, 100, 50));
        let next_id = project.next_id();
        let revision = project.revision();

        assert_eq!(
            project.add_cutout(panel_id, shape.clone(), CutoutDepth::Blind { depth: Length::ZERO }, FaceSide::A),
            Err(ProjectError::CutoutDepthInvalid { panel: panel_id, depth: Length::ZERO, thickness: millimetres(18) })
        );
        assert_eq!(
            project.add_cutout(panel_id, shape.clone(), CutoutDepth::Blind { depth: millimetres(18) }, FaceSide::A),
            Err(ProjectError::CutoutDepthInvalid {
                panel: panel_id,
                depth: millimetres(18),
                thickness: millimetres(18)
            })
        );
        let outside = CutoutShape::Rectangle(sample_rect(750, 10, 100, 50));
        assert_eq!(
            project.add_cutout(panel_id, outside, CutoutDepth::Through, FaceSide::A),
            Err(ProjectError::CutoutOutsidePanel { panel: panel_id })
        );
        assert_eq!(project.next_id(), next_id);
        assert_eq!(project.revision(), revision);

        let first = project
            .add_cutout(panel_id, shape, CutoutDepth::Blind { depth: millimetres(8) }, FaceSide::B)
            .expect("first cutout");
        assert_eq!(first.get(), 5);
        assert_eq!(project.next_id().get(), 6);
        assert_eq!(project.revision().get(), 1);

        let overlapping = CutoutShape::Rectangle(sample_rect(50, 20, 100, 50));
        assert_eq!(
            project.add_cutout(panel_id, overlapping, CutoutDepth::Through, FaceSide::A),
            Err(ProjectError::CutoutOverlap { panel: panel_id, other: first })
        );
        assert_eq!(project.next_id().get(), 6);
        assert_eq!(project.revision().get(), 1);
        assert_eq!(project.panel(panel_id).expect("panel exists").machining().len(), 1);
    }

    #[test]
    fn overlapping_through_cutouts_and_boundary_notches_are_accepted() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let first = CutoutShape::Rectangle(sample_rect(100, 100, 100, 50));
        let second = CutoutShape::Rectangle(sample_rect(150, 120, 100, 50));
        // The 700 mm core ends at x = 700, so this cutout opens a notch in the right edge.
        let notch = CutoutShape::Rectangle(sample_rect(650, 10, 100, 50));

        project.add_cutout(panel_id, first, CutoutDepth::Through, FaceSide::A).expect("first through cutout");
        project.add_cutout(panel_id, second, CutoutDepth::Through, FaceSide::A).expect("overlapping through cutout");
        project.add_cutout(panel_id, notch, CutoutDepth::Through, FaceSide::A).expect("boundary notch");

        let panel = project.panel(panel_id).expect("panel");
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        assert_eq!(panel.core_violation(&geometry), Ok(None));
        assert_eq!(panel.machining().len(), 3);
    }

    #[test]
    fn cutouts_that_split_or_empty_the_core_are_rejected() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let strip = CutoutShape::Rectangle(sample_rect(0, 200, 700, 50));
        assert_eq!(
            project.add_cutout(panel_id, strip, CutoutDepth::Through, FaceSide::A),
            Err(ProjectError::CutoutSplitsCore { panel: panel_id })
        );

        let whole = CutoutShape::Rectangle(sample_rect(0, 0, 700, 500));
        assert_eq!(
            project.add_cutout(panel_id, whole, CutoutDepth::Through, FaceSide::A),
            Err(ProjectError::CutoutRemovesCore { panel: panel_id })
        );
        assert!(project.panel(panel_id).expect("panel").machining().is_empty());
    }

    #[test]
    fn panel_resize_validates_existing_cutouts() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Rectangle(sample_rect(600, 10, 50, 50));
        project.add_cutout(panel_id, shape, CutoutDepth::Through, FaceSide::A).expect("add cutout");

        let smaller = PanelNominalSize::new(millimetres(500), millimetres(500)).expect("valid size");
        assert_eq!(
            project.validate_panel_resize(panel_id, smaller),
            Err(ProjectError::CutoutOutsidePanel { panel: panel_id })
        );
        assert_eq!(
            project.set_panel_nominal_size(panel_id, smaller),
            Err(ProjectError::CutoutOutsidePanel { panel: panel_id })
        );
        assert_eq!(project.panel(panel_id).expect("panel exists").nominal_size(), sample_nominal());
        assert_eq!(project.revision().get(), 1);

        let blind_rect = CutoutShape::Rectangle(sample_rect(10, 10, 50, 50));
        let other_panel = Id::new(4).expect("id");
        project
            .add_cutout(other_panel, blind_rect, CutoutDepth::Blind { depth: millimetres(8) }, FaceSide::A)
            .expect("blind cutout");
        let material = ItemId::new(1, 1).expect("material id");
        let revision = project.set_panel_material(other_panel, material, millimetres(5)).expect("material change");
        assert_eq!(revision.get(), 3);
        let panel = project.panel(other_panel).expect("panel exists");
        assert_eq!(panel.material(), Some(material));
        assert_eq!(panel.last_known_thickness(), millimetres(5));
        assert_eq!(panel.geometry(millimetres(5)).expect("resolved geometry").thickness(), millimetres(5));
    }

    #[test]
    fn cutout_ids_participate_in_next_id_validation() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Rectangle(sample_rect(10, 10, 100, 50));
        let cutout_id =
            project.add_cutout(panel_id, shape.clone(), CutoutDepth::Through, FaceSide::A).expect("add cutout");
        let text = serde_json::to_string(&project).expect("serialize project");
        let invalid = text.replacen("\"next_id\":6", &format!("\"next_id\":{}", cutout_id.get()), 1);
        let error = serde_json::from_str::<Project>(&invalid).expect_err("next id must exceed cutout id");
        assert!(error.to_string().contains("must be greater"), "error was {error}");
    }

    #[test]
    fn cutout_coordinates_are_nominal_and_do_not_move_with_the_core() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let material = ItemId::new(1, 99).expect("material id");
        for edge in [1, 4] {
            let band =
                EdgeBanding::new(EdgeId::new(edge).expect("edge id"), material, true, millimetres(2), millimetres(22))
                    .expect("valid banding");
            project.set_edge_banding(panel_id, band).expect("set banding");
        }
        let geometry = project.panel(panel_id).expect("panel").geometry_with_fallbacks().expect("geometry");
        assert_eq!(geometry.core_x(), millimetres(2));
        assert_eq!(geometry.core_y(), millimetres(2));

        let shape = CutoutShape::Rectangle(sample_rect(10, 10, 20, 20));
        project.add_cutout(panel_id, shape.clone(), CutoutDepth::Through, FaceSide::A).expect("add cutout");
        let panel = project.panel(panel_id).expect("panel");
        let cutout = panel.machining()[0].cutout().expect("a cutout record");
        assert_eq!(cutout.shape(), &shape);

        // Nominal coordinates: the 2 mm included bands put the core origin at (2, 2), so this
        // cutout lies entirely in the band and would remove no core material.
        let under_the_band = CutoutShape::Rectangle(sample_rect(0, 0, 1, 1));
        assert_eq!(
            project.add_cutout(panel_id, under_the_band, CutoutDepth::Through, FaceSide::A),
            Err(ProjectError::CutoutOutsidePanel { panel: panel_id })
        );
    }

    #[test]
    fn contour_cutout_is_stored_and_round_trips() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let shape = CutoutShape::Contour(ring(100, 100, 100, 60));
        let cutout_id =
            project.add_cutout(panel_id, shape.clone(), CutoutDepth::Through, FaceSide::A).expect("add contour cutout");
        let panel = project.panel(panel_id).expect("panel");
        let machining = &panel.machining()[0];
        assert_eq!(machining.id(), cutout_id);
        let cutout = machining.cutout().expect("a cutout record");
        assert_eq!(cutout.shape(), &shape);
        assert_eq!(cutout.depth(), CutoutDepth::Through);

        let text = serde_json::to_string(&project).expect("serialize project");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize project");
        assert_eq!(decoded, project);
        let panel = decoded.panel(panel_id).expect("reloaded panel");
        let cutout = panel.machining()[0].cutout().expect("a reloaded cutout record");
        assert_eq!(cutout.shape(), &shape);
    }

    #[test]
    fn through_contour_cutout_may_open_a_notch_and_blind_stays_inside() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");

        // A through ring is traced against the core exactly, so it may touch or cross the boundary
        // and open a notch; the core trace decides whether the remaining material is still one
        // positive component.
        for shape in [ring(-10, 100, 120, 60), ring(0, 100, 100, 60), ring(690, 100, 20, 60)] {
            project
                .add_cutout(panel_id, CutoutShape::Contour(shape), CutoutDepth::Through, FaceSide::A)
                .expect("through ring that opens a notch");
        }

        // A through ring that misses the core removes nothing and is rejected.
        let next_id = project.next_id();
        let revision = project.revision();
        assert_eq!(
            project.add_cutout(
                panel_id,
                CutoutShape::Contour(ring(-200, 100, 100, 60)),
                CutoutDepth::Through,
                FaceSide::A
            ),
            Err(ProjectError::CutoutOutsidePanel { panel: panel_id })
        );
        assert_eq!(project.next_id(), next_id);
        assert_eq!(project.revision(), revision);

        // A blind ring may open at the edge like a blind rectangle, but it may not cross it.
        project
            .add_cutout(
                panel_id,
                CutoutShape::Contour(ring(0, 300, 100, 60)),
                CutoutDepth::Blind { depth: millimetres(8) },
                FaceSide::A,
            )
            .expect("blind contour cutout at the edge");
        assert_eq!(
            project.add_cutout(
                panel_id,
                CutoutShape::Contour(ring(-10, 300, 100, 60)),
                CutoutDepth::Blind { depth: millimetres(8) },
                FaceSide::B,
            ),
            Err(ProjectError::CutoutOutsidePanel { panel: panel_id })
        );
    }

    #[test]
    fn contour_cutout_overlap_follows_the_ring_not_its_bounds() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let blind = CutoutDepth::Blind { depth: millimetres(8) };
        project
            .add_cutout(panel_id, CutoutShape::Rectangle(sample_rect(100, 100, 50, 50)), blind, FaceSide::A)
            .expect("rect cutout");

        let overlapping = CutoutShape::Contour(ring(120, 120, 100, 60));
        assert_eq!(
            project.add_cutout(panel_id, overlapping, blind, FaceSide::A),
            Err(ProjectError::CutoutOverlap { panel: panel_id, other: MachiningId::new(5).expect("id") })
        );

        // A C-shaped ring around the rectangle's bounding box leaves the notch free.
        let c_shape = Contour::from_polygon(vec![
            [millimetres(50), millimetres(50)],
            [millimetres(250), millimetres(50)],
            [millimetres(250), millimetres(90)],
            [millimetres(90), millimetres(90)],
            [millimetres(90), millimetres(210)],
            [millimetres(250), millimetres(210)],
            [millimetres(250), millimetres(250)],
            [millimetres(50), millimetres(250)],
        ])
        .expect("C-shaped ring");
        project
            .add_cutout(panel_id, CutoutShape::Contour(c_shape), blind, FaceSide::A)
            .expect("a ring that surrounds the bounds but not the rectangle");

        // Two contours are compared the same way: a crossing ring is an overlap, a nested one is
        // not (a through pair may overlap, so use blind here).
        let crossing = CutoutShape::Contour(ring(200, 220, 100, 60));
        assert!(matches!(
            project.add_cutout(panel_id, crossing, blind, FaceSide::A),
            Err(ProjectError::CutoutOverlap { panel, .. }) if panel == panel_id
        ));
        let nested = CutoutShape::Contour(ring(160, 120, 20, 20));
        project.add_cutout(panel_id, nested, blind, FaceSide::A).expect("a ring inside the C notch");
    }

    #[test]
    fn contour_cutout_is_refused_when_a_resize_moves_the_core() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        project
            .add_cutout(
                panel_id,
                CutoutShape::Contour(ring(100, 100, 100, 60)),
                CutoutDepth::Blind { depth: millimetres(8) },
                FaceSide::A,
            )
            .expect("contour cutout");
        let small = PanelNominalSize::new(millimetres(150), millimetres(500)).expect("small size");
        assert_eq!(
            project.validate_panel_resize(panel_id, small),
            Err(ProjectError::CutoutOutsidePanel { panel: panel_id })
        );
    }

    #[test]
    fn machining_records_add_update_move_and_remove_in_one_ordered_list() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let first = project
            .add_machining(
                panel_id,
                MachiningAnchor::face(FaceSide::A),
                MachiningParams::Cutout(Cutout::new(
                    CutoutShape::Rectangle(sample_rect(10, 10, 100, 50)),
                    CutoutDepth::Through,
                )),
            )
            .expect("first record");
        let second = project
            .add_cutout(
                panel_id,
                CutoutShape::Rectangle(sample_rect(200, 200, 100, 50)),
                CutoutDepth::Blind { depth: millimetres(8) },
                FaceSide::B,
            )
            .expect("second record");
        assert_eq!(project.revision().get(), 2);

        let changed = CutoutShape::Rectangle(sample_rect(20, 20, 80, 40));
        let revision = project
            .update_machining(
                panel_id,
                first,
                MachiningAnchor::face(FaceSide::B),
                MachiningParams::Cutout(Cutout::new(changed.clone(), CutoutDepth::Blind { depth: millimetres(5) })),
            )
            .expect("update record");
        assert_eq!(revision.get(), 3);
        let panel = project.panel(panel_id).expect("panel");
        assert_eq!(panel.machining().iter().map(|entry| entry.id()).collect::<Vec<_>>(), vec![first, second]);
        let updated = panel.machining_by_id(first).expect("updated record");
        assert_eq!(updated.anchor().as_face(), Some(FaceSide::B));
        assert_eq!(updated.cutout().expect("cutout").shape(), &changed);
        assert_eq!(updated.cutout().expect("cutout").depth(), CutoutDepth::Blind { depth: millimetres(5) });

        let revision = project.move_machining(panel_id, second, 0).expect("move record");
        assert_eq!(revision.get(), 4);
        let panel = project.panel(panel_id).expect("panel");
        assert_eq!(panel.machining().iter().map(|entry| entry.id()).collect::<Vec<_>>(), vec![second, first]);

        let revision = project.remove_machining(panel_id, first).expect("remove record");
        assert_eq!(revision.get(), 5);
        let panel = project.panel(panel_id).expect("panel");
        assert_eq!(panel.machining().len(), 1);
        assert_eq!(panel.machining()[0].id(), second);
        assert!(project.validate().is_ok());
    }

    #[test]
    fn machining_commands_reject_bad_anchors_ids_and_indices_without_side_effects() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let anchor = MachiningAnchor::edge(EdgeRef::Rect { edge: RectEdge::Bottom.id() });
        let shape = CutoutShape::Rectangle(sample_rect(10, 10, 100, 50));
        let next_id = project.next_id();
        let revision = project.revision();
        assert_eq!(
            project.add_machining(
                panel_id,
                anchor,
                MachiningParams::Cutout(Cutout::new(shape.clone(), CutoutDepth::Through)),
            ),
            Err(ProjectError::MachiningAnchorUnsupported { panel: panel_id, anchor })
        );
        assert_eq!(project.next_id(), next_id);
        assert_eq!(project.revision(), revision);

        let missing = MachiningId::new(99).expect("id");
        let params = MachiningParams::Cutout(Cutout::new(shape.clone(), CutoutDepth::Through));
        assert_eq!(
            project.update_machining(panel_id, missing, MachiningAnchor::face(FaceSide::A), params.clone()),
            Err(ProjectError::MachiningNotFound { panel: panel_id, machining: missing })
        );
        assert_eq!(
            project.remove_machining(panel_id, missing),
            Err(ProjectError::MachiningNotFound { panel: panel_id, machining: missing })
        );
        assert_eq!(
            project.move_machining(panel_id, missing, 0),
            Err(ProjectError::MachiningNotFound { panel: panel_id, machining: missing })
        );

        let record = project.add_cutout(panel_id, shape, CutoutDepth::Through, FaceSide::A).expect("record");
        assert_eq!(
            project.move_machining(panel_id, record, 1),
            Err(ProjectError::MachiningIndexOutOfRange { panel: panel_id, machining: record, index: 1, len: 1 })
        );
        assert_eq!(project.panel(panel_id).expect("panel").machining().len(), 1);
    }

    #[test]
    fn a_machining_update_validates_the_replaced_record() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let blind = CutoutDepth::Blind { depth: millimetres(8) };
        project
            .add_cutout(panel_id, CutoutShape::Rectangle(sample_rect(10, 10, 100, 50)), blind, FaceSide::A)
            .expect("first cutout");
        let second = project
            .add_cutout(panel_id, CutoutShape::Rectangle(sample_rect(200, 200, 100, 50)), blind, FaceSide::A)
            .expect("second cutout");
        let revision = project.revision();

        // Moving the second cutout onto the first would overlap it; an update replaces the old
        // geometry, so the check reads the candidate list, not the old record.
        assert_eq!(
            project.update_machining(
                panel_id,
                second,
                MachiningAnchor::face(FaceSide::A),
                MachiningParams::Cutout(Cutout::new(CutoutShape::Rectangle(sample_rect(20, 20, 100, 50)), blind,)),
            ),
            Err(ProjectError::CutoutOverlap { panel: panel_id, other: MachiningId::new(5).expect("id") })
        );
        assert_eq!(project.revision(), revision);
        let panel = project.panel(panel_id).expect("panel");
        let unchanged = panel.machining_by_id(second).expect("second cutout");
        assert_eq!(
            unchanged.cutout().expect("cutout").shape(),
            &CutoutShape::Rectangle(sample_rect(200, 200, 100, 50))
        );
    }

    #[test]
    fn converting_a_rectangle_bakes_one_ring_in_one_revision() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        let corner = RectCorner::TopRight.id();
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(corner, CornerFeatureKind::Radius { radius: millimetres(40) }).expect("radius"),
            )
            .expect("corner");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Right.id(), sample_material(), false, millimetres(2), millimetres(22))
                    .expect("band"),
            )
            .expect("edge band");
        project
            .set_corner_banding(
                panel_id,
                CornerBanding::new(corner, sample_material(), false, millimetres(2), millimetres(22))
                    .expect("corner band"),
            )
            .expect("corner band");

        let revision = project.revision();
        let next = project.convert_panel_to_contour(panel_id).expect("convert");
        assert_eq!(next, revision.checked_next().expect("revision"));
        assert_eq!(project.revision(), next);

        let panel = project.panel(panel_id).expect("panel");
        assert!(panel.is_contour());
        assert_eq!(panel.nominal_size(), sample_nominal());
        assert_eq!(panel.outline_contour().expect("ring").bounds_micrometres(), ([0, 0], [700_000, 500_000]));
        assert!(panel.edge_banding().is_empty());
        assert!(panel.corner_banding().is_empty());
        assert_eq!(panel.ring_banding().len(), 2);
        assert_eq!(panel.band_order().len(), 2);
        let ring = panel.outline_contour().expect("ring");
        for band in panel.ring_banding() {
            assert!(ring.segment(band.segment()).is_some(), "band {band:?} names a missing ring segment");
        }
        assert!(panel.geometry_with_fallbacks().is_ok());

        let stored = project.revision();
        assert_eq!(
            project.convert_panel_to_contour(panel_id),
            Err(ProjectError::PanelContour(PanelContourError::AlreadyContour))
        );
        assert_eq!(project.revision(), stored, "a refused conversion changes nothing");
    }

    #[test]
    fn a_resize_keeps_the_end_trims_and_a_ring_refuses_them() {
        // A resize writes the nominal size and nothing else: the trims are what the shop does to the
        // board, so they stay put and the material follows the new frame (N31, ADR 0240).
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(root, "Front", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        project.set_panel_trim(panel, RectEdge::Bottom.id(), millimetres(2)).expect("a cut end");
        project.set_panel_trim(panel, RectEdge::Top.id(), millimetres(-14)).expect("a lap");
        let wider = PanelNominalSize::new(millimetres(700), millimetres(600)).expect("a size");
        project.set_panel_nominal_size(panel, wider).expect("a resize");
        let resized = project.panel(panel).expect("the panel");
        assert_eq!(resized.trims().get(RectEdge::Bottom.id()), millimetres(2), "the cut end stays");
        assert_eq!(resized.trims().get(RectEdge::Top.id()), millimetres(-14), "and so does the lap");
        assert_eq!(
            resized.manufactured_size().expect("the board").width(),
            millimetres(612),
            "the board grows with the frame it is cut from"
        );

        // A ring has no four nominal ends, so a shape write that names one is refused by name rather
        // than storing a number the ring never reads.
        let ring = Contour::from_polygon(
            [
                [Length::ZERO, Length::ZERO],
                [millimetres(300), Length::ZERO],
                [millimetres(300), millimetres(200)],
                [Length::ZERO, millimetres(200)],
            ]
            .to_vec(),
        )
        .expect("a ring");
        let framed = project
            .add_panel(root, "Ring", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("a panel");
        let refused = project.set_panel_shape(
            framed,
            PanelNominalSize::new(millimetres(300), millimetres(200)).expect("a size"),
            PanelOutline::Contour { contour: ring },
            &[],
            PanelTrims::new(Length::ZERO, Length::ZERO, Length::ZERO, millimetres(5)).expect("a trim"),
        );
        assert!(
            matches!(refused, Err(ProjectError::PanelTrimNeedsRectangle { .. })),
            "a ring refuses the number by name: {refused:?}"
        );
        assert_eq!(project.panel(framed).expect("the panel").nominal_size(), sample_nominal(), "nothing was written");
    }

    #[test]
    fn converting_a_trimmed_board_bakes_the_board_and_drops_the_numbers() {
        // The trims are read by the rectangle generator, so the bake already drew them into the
        // ring: the panel that comes out is the board, the numbers that made it are gone, and the
        // world points the person cut stay exactly where they were (N31, ADR 0240).
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        project.set_panel_trim(panel_id, RectEdge::Bottom.id(), millimetres(2)).expect("a cut end");
        project.set_panel_trim(panel_id, RectEdge::Top.id(), millimetres(-14)).expect("a lap");
        let board = project.panel(panel_id).expect("panel").manufactured_size().expect("the board");
        let placed = project.panel(panel_id).expect("panel").placement();

        project.convert_panel_to_contour(panel_id).expect("convert");
        let panel = project.panel(panel_id).expect("panel");
        assert!(panel.is_contour(), "the board is a ring now");
        assert!(panel.trims().is_zero(), "a ring has no four ends to trim");
        assert_eq!(panel.nominal_size(), board, "the frame is the board the shop cuts");
        assert_eq!(panel.outline_contour().expect("ring").bounds_micrometres(), ([0, 0], [700_000, 512_000]));
        assert_eq!(panel.placement().translation().x, placed.translation().x, "the frame stays at its X");
        assert_eq!(
            panel.placement().translation().y,
            placed.translation().y + 2.0,
            "and follows the ring to keep the world points still"
        );
    }

    #[test]
    fn an_outward_bow_moves_the_frame_without_moving_the_world_shape() {
        let mut project = sample_project();
        let panel_id = Id::new(2).expect("id");
        project
            .set_edge_bow(panel_id, EdgeBow::new(RectEdge::Bottom.id(), millimetres(10)).expect("bow"))
            .expect("bow");
        let before =
            project.panel(panel_id).expect("panel").nominal_contour().expect("outline").bounds().expect("bounds");
        assert!((before.0.y + 10.0).abs() < 1e-9, "outward bow lowers the bottom: {before:?}");

        project.convert_panel_to_contour(panel_id).expect("convert");
        let panel = project.panel(panel_id).expect("panel");
        let (min, max) = panel.outline_contour().expect("ring").bounds_micrometres();
        assert_eq!(min, [0, 0]);
        assert_eq!(max, [700_000, 510_000]);
        let translation = panel.placement().translation();
        assert!(translation.x.abs() < 1e-9, "the frame does not move horizontally: {}", translation.x);
        assert!((translation.y + 10.0).abs() < 1e-9, "the frame moves with the anchored ring: {}", translation.y);
        let world_min_y = min[1] as f64 / 1000.0 + translation.y;
        let world_max_y = max[1] as f64 / 1000.0 + translation.y;
        assert!((world_min_y - before.0.y).abs() < 1e-9, "world bottom {world_min_y}");
        assert!((world_max_y - before.1.y).abs() < 1e-9, "world top {world_max_y}");
    }

    /// A bevel about one rectangle edge, at `millidegrees`.
    fn bevel(edge: RectEdge, millidegrees: i64) -> EdgeBevel {
        EdgeBevel::new(EdgeRef::Rect { edge: edge.id() }, units::Degrees::from_millidegrees(millidegrees))
            .expect("a bevel")
    }

    /// A 100 x 50 mm panel, the worked example of the bevel tests.
    fn small_panel(project: &mut Project) -> Id {
        let root = project.root().id();
        let nominal = PanelNominalSize::new(millimetres(100), millimetres(50)).expect("size");
        project.add_panel(root, "End", nominal, None, sample_thickness(), Placement::IDENTITY).expect("panel")
    }

    /// A panel cut from a catalogue record, so a thickness has something to displace.
    fn panelled_by_material(project: &mut Project) -> Id {
        let root = project.root().id();
        project
            .add_panel(root, "Side", sample_nominal(), Some(sample_material()), sample_thickness(), Placement::IDENTITY)
            .expect("a panel")
    }

    #[test]
    fn a_typed_thickness_replaces_the_record_and_keeps_the_name() {
        // D8: the material is never kept beside a thickness the maker typed, the number is the
        // board's, and its name is the `material.name` property, so no schema field moves.
        let mut project = sample_project();
        let id = panelled_by_material(&mut project);
        let revision = project.revision();

        let next = project.set_panel_thickness(id, millimetres(15), Some("  Birch  ")).expect("the thickness lands");
        assert_eq!(next.get(), revision.get() + 1, "one revision for the whole change");
        let panel = project.panel(id).expect("the panel");
        assert_eq!(panel.material(), None, "the record is not kept beside the typed number");
        assert_eq!(panel.last_known_thickness(), millimetres(15));
        assert_eq!(panel.material_name(), Some("Birch"), "the name is stored trimmed");
        assert_eq!(
            panel.geometry_with_fallbacks().expect("geometry").thickness(),
            millimetres(15),
            "the resolved board is the number the maker typed"
        );

        project.set_panel_thickness(id, millimetres(15), Some("   ")).expect("an empty name is allowed");
        assert_eq!(project.panel(id).expect("the panel").material_name(), None, "nothing is stored for blank text");
    }

    #[test]
    fn a_thickness_outside_the_boards_two_ends_is_refused_with_both() {
        let mut project = sample_project();
        let id = panelled_by_material(&mut project);
        let revision = project.revision();
        for thickness in [Length::ZERO, millimetres(2_000)] {
            let error = project.set_panel_thickness(id, thickness, None).expect_err("not a board");
            assert!(
                matches!(error, ProjectError::PanelThicknessOutOfRange { thickness: asked, min, max, .. }
                    if asked == thickness && min == Panel::MIN_THICKNESS && max == Panel::MAX_THICKNESS),
                "{error:?}"
            );
            let sentence = error.to_string();
            assert!(sentence.contains(&Panel::MIN_THICKNESS.to_string()), "{sentence}");
            assert!(sentence.contains(&Panel::MAX_THICKNESS.to_string()), "{sentence}");
        }
        assert_eq!(project.revision(), revision, "a refusal writes nothing");
        let panel = project.panel(id).expect("the panel");
        assert_eq!(panel.material(), Some(sample_material()), "and the record stays");
        assert_eq!(panel.last_known_thickness(), sample_thickness());
    }

    #[test]
    fn naming_a_record_again_clears_the_typed_name() {
        let mut project = sample_project();
        let id = panelled_by_material(&mut project);
        project.set_panel_thickness(id, millimetres(15), Some("Birch")).expect("the thickness lands");
        project.set_panel_material(id, sample_material(), sample_thickness()).expect("the record lands");
        let panel = project.panel(id).expect("the panel");
        assert_eq!(panel.material(), Some(sample_material()));
        assert_eq!(panel.last_known_thickness(), sample_thickness(), "the record's own thickness returns");
        assert_eq!(panel.material_name(), None, "the typed name belongs to the thickness it was typed for");
    }

    /// A ring whose second segment is a quarter arc at the bottom-right corner.
    fn rounded_ring() -> Contour {
        Contour::new(vec![
            ContourSegment::line([millimetres(0), millimetres(0)], [millimetres(90), millimetres(0)]).expect("line"),
            ContourSegment::arc(
                [millimetres(90), millimetres(10)],
                millimetres(10),
                units::Degrees::from_millidegrees(-90_000),
                units::Degrees::from_millidegrees(90_000),
            )
            .expect("quarter arc"),
            ContourSegment::line([millimetres(100), millimetres(10)], [millimetres(100), millimetres(50)])
                .expect("line"),
            ContourSegment::line([millimetres(100), millimetres(50)], [millimetres(0), millimetres(50)]).expect("line"),
            ContourSegment::line([millimetres(0), millimetres(50)], [millimetres(0), millimetres(0)]).expect("line"),
        ])
        .expect("a rounded ring")
    }

    #[test]
    fn a_panel_end_takes_a_bevel_and_one_clear_removes_it() {
        let mut project = sample_project();
        let id = small_panel(&mut project);
        let revision = project.revision();

        let bottom = bevel(RectEdge::Bottom, 45_000);
        project.set_panel_bevel(id, bottom).expect("set the bevel");
        assert_eq!(project.revision(), revision.checked_next().expect("revision"));
        let panel = project.panel(id).expect("panel");
        assert_eq!(panel.bevel_at(bottom.source()), Some(bottom));
        assert_eq!(panel.bevels(), &[bottom]);
        assert_eq!(panel.nominal_size(), PanelNominalSize::new(millimetres(100), millimetres(50)).expect("size"));

        // A second bevel on another edge accumulates instead of replacing the first.
        let top = bevel(RectEdge::Top, 30_000);
        project.set_panel_bevel(id, top).expect("set the second bevel");
        let panel = project.panel(id).expect("panel");
        let stored: Vec<EdgeRef> = panel.bevels().iter().map(|bevel| bevel.source()).collect();
        assert_eq!(stored, vec![bottom.source(), top.source()]);

        // Re-applying a source replaces its angle instead of adding a second record.
        let again = bevel(RectEdge::Bottom, 20_000);
        project.set_panel_bevel(id, again).expect("change the angle");
        let panel = project.panel(id).expect("panel");
        assert_eq!(panel.bevels().len(), 2, "one record per source");
        assert_eq!(panel.bevel_at(bottom.source()), Some(again));

        project.clear_panel_bevel(id, bottom.source()).expect("clear the first bevel");
        let panel = project.panel(id).expect("panel");
        assert_eq!(panel.bevel_at(bottom.source()), None);
        assert_eq!(panel.bevel_at(top.source()), Some(top));
        assert_eq!(
            project.clear_panel_bevel(id, bottom.source()),
            Err(ProjectError::BevelNotFound { panel: id, on: bottom.source() })
        );
    }

    #[test]
    fn a_bevel_and_a_band_exclude_each_other_on_one_edge() {
        let mut project = sample_project();
        let id = small_panel(&mut project);
        let revision = project.revision();

        project
            .set_edge_banding(
                id,
                EdgeBanding::new(RectEdge::Bottom.id(), sample_material(), false, millimetres(2), millimetres(22))
                    .expect("band"),
            )
            .expect("band the bottom edge");
        let banded = bevel(RectEdge::Bottom, 45_000);
        assert_eq!(
            project.validate_panel_bevel(id, banded),
            Err(ProjectError::BevelOnBandedEdge { panel: id, on: banded.source() })
        );
        assert_eq!(project.panel(id).expect("panel").bevels(), &[]);

        // The other direction: an edge that carries a bevel cannot take a band.
        let left = bevel(RectEdge::Left, 45_000);
        project.set_panel_bevel(id, left).expect("bevel an unbanded edge");
        let band = EdgeBanding::new(RectEdge::Left.id(), sample_material(), false, millimetres(2), millimetres(22))
            .expect("band");
        assert_eq!(
            project.validate_edge_banding(id, band.clone()),
            Err(ProjectError::BandOnBeveledEdge { panel: id, on: left.source() })
        );
        assert!(project.set_edge_banding(id, band).is_err());

        // A steep angle on a narrow panel would take the whole far face.
        let steep = bevel(RectEdge::Top, 75_000);
        assert_eq!(project.validate_panel_bevel(id, steep), Err(ProjectError::BevelRemovesBody { panel: id }));

        // A bowed edge has no straight outline segment to tilt an end face about.
        project
            .set_edge_bow(id, EdgeBow::new(RectEdge::Right.id(), millimetres(4)).expect("bow"))
            .expect("bow the right edge");
        let curved = bevel(RectEdge::Right, 45_000);
        assert_eq!(
            project.validate_panel_bevel(id, curved),
            Err(ProjectError::Panel(PanelError::CurvedBevel { on: curved.source() }))
        );

        assert_eq!(project.panel(id).expect("panel").bevels(), &[left]);
        let next = revision.checked_next().expect("revision");
        assert_eq!(project.revision(), next.checked_next().and_then(|two| two.checked_next()).expect("three"));
    }

    #[test]
    fn a_ring_segment_takes_a_bevel_and_an_arc_is_refused() {
        let panel_id = Id::new(5).expect("id");
        let ring = rounded_ring();
        let panel = Panel::new_contour(panel_id, "Rounded", ring, None, sample_thickness(), Placement::IDENTITY)
            .expect("contour panel");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![panel.into()]);
        let mut project = Project::new(root).expect("valid project");

        let line = EdgeRef::Ring { segment: segment_id(1) };
        let turn = EdgeBevel::new(line, units::Degrees::from_millidegrees(20_000)).expect("a bevel");
        project.set_panel_bevel(panel_id, turn).expect("bevel a straight ring segment");
        assert_eq!(project.panel(panel_id).expect("panel").bevel_at(line), Some(turn));

        // The quarter arc's end face is a ruled surface, not a plane, so it is refused.
        let arc = EdgeRef::Ring { segment: segment_id(2) };
        let curved = EdgeBevel::new(arc, units::Degrees::from_millidegrees(20_000)).expect("a bevel");
        assert_eq!(
            project.validate_panel_bevel(panel_id, curved),
            Err(ProjectError::Panel(PanelError::CurvedBevel { on: arc }))
        );
        let missing = EdgeRef::Ring { segment: segment_id(9) };
        let ghost = EdgeBevel::new(missing, units::Degrees::from_millidegrees(20_000)).expect("a bevel");
        assert_eq!(
            project.validate_panel_bevel(panel_id, ghost),
            Err(ProjectError::Panel(PanelError::UnsupportedBevel { on: missing }))
        );
    }

    #[test]
    fn a_resize_that_the_bevel_would_empty_is_refused() {
        let mut project = sample_project();
        let id = small_panel(&mut project);
        project.set_panel_bevel(id, bevel(RectEdge::Right, 45_000)).expect("bevel the right edge");
        let narrow = PanelNominalSize::new(millimetres(10), millimetres(50)).expect("a narrow panel");
        assert_eq!(project.validate_panel_resize(id, narrow), Err(ProjectError::BevelRemovesBody { panel: id }));
        assert_eq!(
            project.panel(id).expect("panel").nominal_size(),
            PanelNominalSize::new(millimetres(100), millimetres(50)).expect("the size did not move")
        );
    }

    #[test]
    fn baking_a_rectangle_moves_its_bevels_onto_ring_segments() {
        let mut project = sample_project();
        let id = small_panel(&mut project);
        let right = bevel(RectEdge::Right, 45_000);
        project.set_panel_bevel(id, right).expect("bevel the right edge");
        project.convert_panel_to_contour(id).expect("bake the outline");

        let panel = project.panel(id).expect("panel");
        let ring = panel.outline_contour().expect("the outline is a ring");
        assert_eq!(panel.bevels().len(), 1, "the bevel survived the bake");
        let moved = panel.bevels().first().copied().expect("the moved bevel");
        assert_eq!(moved.angle(), right.angle(), "the angle is untouched");
        let EdgeRef::Ring { segment } = moved.source() else {
            panic!("a baked bevel names a ring segment, not a rectangle edge");
        };
        assert!(ring.segment(segment).is_some(), "the bevel names a segment the ring has");
        panel
            .bevel_violation(panel.nominal_size(), &panel.geometry_with_fallbacks().expect("geometry"))
            .expect("the baked body holds");
    }
    fn profile(edge: RectEdge, radius_mm: i64) -> EdgeProfile {
        EdgeProfile::roundover(EdgeRef::Rect { edge: edge.id() }, millimetres(radius_mm)).expect("a profile")
    }

    #[test]
    fn a_panel_end_takes_a_roundover_profile_and_one_clear_removes_it() {
        let mut project = sample_project();
        let id = small_panel(&mut project);
        let revision = project.revision();
        let bottom = profile(RectEdge::Bottom, 3);

        project.set_panel_profile(id, bottom).expect("set the profile");
        assert_eq!(project.revision(), revision.checked_next().expect("one revision"));
        let panel = project.panel(id).expect("panel");
        assert_eq!(panel.profile_at(bottom.source().expect("edge")), Some(bottom));
        assert_eq!(panel.edge_profiles(), &[bottom]);
        assert_eq!(panel.nominal_size(), PanelNominalSize::new(millimetres(100), millimetres(50)).expect("size"));

        let top = profile(RectEdge::Top, 4);
        project.set_panel_profile(id, top).expect("opposite edge takes a second profile");
        assert_eq!(project.panel(id).expect("panel").edge_profiles().len(), 2);

        let changed = profile(RectEdge::Bottom, 2);
        project.set_panel_profile(id, changed).expect("replace the radius on the same edge");
        assert_eq!(project.panel(id).expect("panel").profile_at(bottom.source().expect("edge")), Some(changed));

        project.clear_panel_profile(id, bottom.target()).expect("clear bottom");
        assert_eq!(project.panel(id).expect("panel").profile_at(bottom.source().expect("edge")), None);
        assert_eq!(
            project.clear_panel_profile(id, bottom.target()),
            Err(ProjectError::ProfileNotFound { panel: id, on: bottom.target() })
        );
        assert_eq!(project.panel(id).expect("panel").profile_at(top.source().expect("edge")), Some(top));
    }

    #[test]
    fn a_profile_refuses_a_large_radius_and_a_bevel_and_trims_a_band_and_adjacent_edge() {
        let mut project = sample_project();
        let id = small_panel(&mut project);
        let bottom = profile(RectEdge::Bottom, 3);

        // The thickness is 18 mm, so two 10 mm radii (20 mm) do not fit; 9 mm does.
        let large = EdgeProfile::postform(
            ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } },
            millimetres(10),
            millimetres(10),
            ThicknessShift::ZERO,
        )
        .expect("a postform profile");
        assert_eq!(
            project.validate_panel_profile(id, large),
            Err(ProjectError::ProfileRadiusTooLarge {
                panel: id,
                on: large.target(),
                radius: millimetres(20),
                thickness: millimetres(18),
            })
        );
        assert!(project.set_panel_profile(id, profile(RectEdge::Bottom, 9)).is_ok(), "half the thickness is allowed");
        project
            .clear_panel_profile(id, ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Bottom.id() } })
            .expect("clear bottom");

        // A profile trims the band on its own edge in the same command, and the reverse direction
        // still refuses a band added on a profiled edge.
        let left = RectEdge::Left;
        project
            .set_edge_banding(
                id,
                EdgeBanding::new(left.id(), sample_material(), false, millimetres(2), millimetres(22)).expect("band"),
            )
            .expect("band left");
        project.set_panel_profile(id, profile(left, 3)).expect("the profile trims the band");
        assert!(
            !project.panel(id).expect("panel").has_band_on(EdgeRef::Rect { edge: left.id() }),
            "the profiled edge loses its band"
        );
        project.set_panel_profile(id, profile(RectEdge::Right, 3)).expect("profile right");
        let band = EdgeBanding::new(RectEdge::Right.id(), sample_material(), false, millimetres(2), millimetres(22))
            .expect("band");
        assert_eq!(
            project.validate_edge_banding(id, band),
            Err(ProjectError::BandOnProfiledEdge { panel: id, on: EdgeRef::Rect { edge: RectEdge::Right.id() } })
        );

        // A bevel and a profile exclude each other on one edge, in both directions.
        let top_bevel = bevel(RectEdge::Top, 45_000);
        project.set_panel_bevel(id, top_bevel).expect("bevel top");
        assert_eq!(
            project.validate_panel_profile(id, profile(RectEdge::Top, 3)),
            Err(ProjectError::ProfileOnBeveledEdge { panel: id, on: top_bevel.source() })
        );
        assert_eq!(
            project.validate_panel_bevel(id, bevel(RectEdge::Right, 45_000)),
            Err(ProjectError::BevelOnProfiledEdge { panel: id, on: EdgeRef::Rect { edge: RectEdge::Right.id() } })
        );

        // Adjacent edges now take profiles together, up to all four rectangle edges.
        project
            .clear_panel_profile(id, ProfileTarget::Edge { source: EdgeRef::Rect { edge: RectEdge::Right.id() } })
            .expect("clear right");
        project.set_panel_profile(id, bottom).expect("profile bottom");
        project.validate_panel_profile(id, profile(RectEdge::Right, 3)).expect("adjacent profile allowed");
        for (edge, radius) in [(RectEdge::Right, 3), (RectEdge::Top, 3), (RectEdge::Left, 3)] {
            if edge == RectEdge::Top {
                project.clear_panel_bevel(id, bevel(RectEdge::Top, 45_000).source()).expect("clear bevel");
            }
            project.set_panel_profile(id, profile(edge, radius)).expect("every rectangle edge takes a profile");
        }
        assert_eq!(project.panel(id).expect("panel").edge_profiles().len(), 4);
    }

    #[test]
    fn a_cutout_profile_is_refused_before_it_is_stored() {
        // X177, owner Q5 (variant B): a cutout contour is recorded but its end treatment is not
        // built yet, so saving one would leave a panel that cannot be built. The refusal names the
        // cutout and leaves the panel, its revision and its profile list untouched.
        let mut project = sample_project();
        let id = small_panel(&mut project);
        let machining = project
            .add_cutout(
                id,
                CutoutShape::Rectangle(
                    PanelRect::new(millimetres(20), millimetres(15), millimetres(30), millimetres(10)).expect("rect"),
                ),
                CutoutDepth::Through,
                FaceSide::A,
            )
            .expect("cutout");
        let target = ProfileTarget::Cutout { machining };
        let profile = EdgeProfile::postform(target, millimetres(3), millimetres(1), ThicknessShift::HALF)
            .expect("postform")
            .with_finish(FinishSection::Addition1);
        let revision = project.revision();
        assert_eq!(
            project.validate_panel_profile(id, profile),
            Err(ProjectError::ProfileCutoutUnsupported { panel: id, on: target })
        );
        let error = project.set_panel_profile(id, profile).expect_err("a cutout profile is refused");
        assert_eq!(error, ProjectError::ProfileCutoutUnsupported { panel: id, on: target });
        assert!(error.to_string().contains("cutout"), "the sentence names the cutout: {error}");
        assert!(error.to_string().contains("not supported"), "and says it is unsupported: {error}");
        assert_eq!(project.revision(), revision, "refusal writes no revision");
        assert!(project.panel(id).expect("panel").edge_profiles().is_empty(), "nothing was stored");

        // Clearing stays possible for a legacy scene that still carries the record.
        let (mut legacy, panel) = crate::testing::sample_project_with_cutout_profile();
        let legacy_target = ProfileTarget::Cutout {
            machining: legacy.panel(panel).expect("panel").machining().first().expect("cutout").id(),
        };
        legacy.clear_panel_profile(panel, legacy_target).expect("legacy cutout profile can be cleared");
        assert!(legacy.panel(panel).expect("panel").edge_profiles().is_empty());
    }

    #[test]
    fn a_profile_moves_onto_the_ring_when_a_rectangle_bakes_and_a_ring_segment_takes_one() {
        let mut project = sample_project();
        let id = small_panel(&mut project);
        project.set_panel_profile(id, profile(RectEdge::Bottom, 3)).expect("profile bottom");
        project.validate_panel_contour_conversion(id).expect("a profiled rectangle bakes into a ring");
        project.convert_panel_to_contour(id).expect("convert");
        let panel = project.panel(id).expect("panel");
        assert_eq!(panel.edge_profiles().len(), 1);
        let converted = panel.edge_profiles()[0];
        let EdgeRef::Ring { segment } = converted.source().expect("an edge profile") else {
            panic!("the baked profile names a ring segment");
        };
        assert!(panel.outline_contour().expect("ring").segment(segment).is_some());
        assert_eq!(converted.top_radius(), millimetres(3));

        let contour = rounded_ring();
        let contour_id = project
            .add_panel_contour(project.root().id(), "Ring", &contour, None, sample_thickness(), Placement::IDENTITY)
            .expect("contour panel");
        let profile = EdgeProfile::roundover(EdgeRef::Ring { segment: contour.entries()[0].id() }, millimetres(3))
            .expect("profile");
        project.validate_panel_profile(contour_id, profile).expect("a ring segment takes a profile");
        project.set_panel_profile(contour_id, profile).expect("set ring profile");
        let whole =
            EdgeProfile::postform(ProfileTarget::WholeContour, millimetres(4), millimetres(0), ThicknessShift::ZERO)
                .expect("whole profile");
        let error = project.validate_panel_profile(contour_id, whole).expect_err("whole overlaps an edge profile");
        assert!(matches!(error, ProjectError::Panel(PanelError::ProfileOverlapsWholeContour { .. })), "{error:?}");
        project
            .clear_panel_profile(
                contour_id,
                ProfileTarget::Edge { source: EdgeRef::Ring { segment: contour.entries()[0].id() } },
            )
            .expect("clear edge");
        project.set_panel_profile(contour_id, whole).expect("whole contour profile");
        assert!(project.panel(contour_id).expect("panel").profile_on(ProfileTarget::WholeContour).is_some());
    }
}
