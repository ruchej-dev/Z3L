//! The cutout a contact plane's cutline derives on its host panel (H4, ADR 0365).
//!
//! A mounted item whose [`ContactPlane`] carries a closed cutline cuts its host panel while it is
//! mounted: the cutline is mapped from the item's local contact plane onto the host panel's large
//! face and written as an ordinary through cutout, recorded by a [`DerivedCutout`] link on the item.
//! Sliding or turning the item rewrites the cutout in the same revision, a host change moves it
//! between panels, and detaching removes it. Nothing here bumps the revision: the enclosing attach,
//! slide, turn, plane edit or detach owns that one undo entry.

use geom::DVec2;
use units::{Degrees, Length};

use crate::contact::{ContactError, ContactHost, ContactPlane, DerivedCutout, face_basis};
use crate::properties::SYSTEM_CONTACT_CUTOUT;
use crate::*;

/// One derived cutout the model prepared and validated, ready to be written into its host panel.
#[derive(Clone, Debug)]
struct CutoutTarget {
    host: Id,
    /// The record the same host panel already owns for this item, when it still exists.
    existing: Option<MachiningId>,
    anchor: MachiningAnchor,
    params: MachiningParams,
}

/// A validated change of one item's derived cutout: the old link and the new target, with a
/// reserved machining id when a new record is needed.
#[derive(Clone, Debug)]
pub(crate) struct ContactCutoutPlan {
    old: Option<DerivedCutout>,
    target: Option<CutoutTarget>,
    new_id: Option<Id>,
}

impl ContactCutoutPlan {
    /// A plan that only takes the old derived cutout away.
    pub(crate) fn removal(old: Option<DerivedCutout>) -> Self {
        Self { old, target: None, new_id: None }
    }
}

/// Removes the derived cutout link from a copied node and its subtree: a copy is a new item and must
/// never share the machining record of the original.
pub(crate) fn strip_contact_cutout_links(node: &mut Node) {
    node.properties_mut().remove(SYSTEM_CONTACT_CUTOUT);
    if let Some(children) = node.children_mut() {
        for child in children {
            strip_contact_cutout_links(child);
        }
    }
}

impl Project {
    /// The derived cutout link an item carries, when a mounted cutline cut its host panel.
    pub fn contact_cutout(&self, id: Id) -> Option<DerivedCutout> {
        match self.properties(id)?.get(SYSTEM_CONTACT_CUTOUT) {
            Some(PropertyValue::Structured { value }) => serde_json::from_value(value.clone()).ok(),
            _ => None,
        }
    }

    /// Plans and validates the derived cutout of a contact binding without changing the document.
    ///
    /// A plane without a cutline plans the removal of the old record; a cutline on a panel host
    /// maps onto that panel's face and is checked by the same cutout rules a manual cut obeys. A
    /// cutline whose host is not a panel or lies on the panel's edge is a named refusal.
    pub(crate) fn plan_contact_cutout(
        &self,
        plane: &ContactPlane,
        binding: &ContactHost,
        old: Option<DerivedCutout>,
    ) -> Result<ContactCutoutPlan, ProjectError> {
        let Some(cutline) = plane.cutline() else {
            return Ok(ContactCutoutPlan::removal(old));
        };
        let host = binding.host();
        let Some(panel) = self.panel(host) else {
            return Err(ContactError::CutlineNotOnPanel { host }.into());
        };
        if self.contact_plane(host, binding.target_plane()).is_none() {
            return Err(ContactError::PlaneNotFound { node: host, plane: binding.target_plane() }.into());
        }
        let face = binding.face();
        let side = if face.z > 0.999 {
            FaceSide::A
        } else if face.z < -0.999 {
            FaceSide::B
        } else {
            return Err(ContactError::CutlineNotOnFace { host }.into());
        };
        let ring = cutline_contour(cutline, plane, binding, host)?;
        let anchor = MachiningAnchor::face(side);
        let params = MachiningParams::Cutout(Cutout::new(CutoutShape::Contour(ring), CutoutDepth::Through));
        let existing = old
            .filter(|old| old.host() == host && panel.machining_by_id(old.machining()).is_some())
            .map(DerivedCutout::machining);
        self.validate_derived_cutout(host, existing, anchor, &params)?;
        Ok(ContactCutoutPlan { old, target: Some(CutoutTarget { host, existing, anchor, params }), new_id: None })
    }

    /// Reserves the ids of every new derived cutout before the enclosing command changes anything.
    pub(crate) fn reserve_contact_cutout_ids(&mut self, plans: &mut [ContactCutoutPlan]) -> Result<(), ProjectError> {
        let needed =
            plans.iter().filter(|plan| plan.target.as_ref().is_some_and(|target| target.existing.is_none())).count();
        if needed == 0 {
            return Ok(());
        }
        let count = u64::try_from(needed).map_err(|_| ProjectError::IdSpaceExhausted)?;
        let ids = self.allocate_ids(count)?;
        let mut ids = ids.into_iter();
        for plan in plans {
            if let Some(target) = &plan.target
                && target.existing.is_none()
            {
                plan.new_id = ids.next();
            }
        }
        Ok(())
    }

    /// Writes one prepared derived cutout onto its host, removes the old one when it moved or went
    /// away, and stores or clears the item's link. No failure follows a validated plan.
    pub(crate) fn apply_contact_cutout(
        &mut self,
        item: Id,
        panel: &ContactCutoutPlan,
    ) -> Result<Option<DerivedCutout>, ProjectError> {
        let link = match &panel.target {
            Some(target) => {
                if let Some(old) = panel.old
                    && !(old.host() == target.host && target.existing == Some(old.machining()))
                {
                    self.remove_derived_cutout(old.host(), old.machining());
                }
                let id =
                    target.existing.map(MachiningId::as_id).or(panel.new_id).ok_or(ProjectError::IdSpaceExhausted)?;
                let machining =
                    self.write_derived_cutout(target.host, target.existing, id, target.anchor, target.params.clone())?;
                Some(DerivedCutout::new(target.host, machining))
            }
            None => {
                if let Some(old) = panel.old {
                    self.remove_derived_cutout(old.host(), old.machining());
                }
                None
            }
        };
        let property = match link {
            Some(link) => {
                let value = serde_json::to_value(link).map_err(|_| ContactError::NonFinite)?;
                Some(PropertyValue::structured(value))
            }
            None => None,
        };
        self.write_property_direct(item, SYSTEM_CONTACT_CUTOUT, property)?;
        Ok(link)
    }

    /// Removes the derived cutouts of nodes that are about to leave the tree and clears links whose
    /// host also leaves, before any node is detached, so the same revision keeps the host panels
    /// consistent.
    pub(crate) fn clean_removed_contact_cutouts(&mut self, removed: &[Id]) {
        if removed.is_empty() {
            return;
        }
        let mut clear_hosts: Vec<(Id, DerivedCutout)> = Vec::new();
        let mut clear_links: Vec<DerivedCutout> = Vec::new();
        for entry in self.node_entries() {
            let leaves = removed.contains(&entry.id)
                || removed.iter().any(|root| entry.id != *root && self.is_in_subtree(entry.id, *root));
            if !leaves {
                continue;
            }
            if let Some(link) = self.contact_cutout(entry.id) {
                if removed.contains(&link.host()) {
                    clear_hosts.push((entry.id, link));
                } else {
                    clear_links.push(link);
                }
            }
        }
        for link in clear_links {
            self.remove_derived_cutout(link.host(), link.machining());
        }
        for (item, _link) in clear_hosts {
            let _ = self.write_property_direct(item, SYSTEM_CONTACT_CUTOUT, None);
        }
    }
}

/// A rigid map from the item's local contact plane coordinates onto the host panel's local XY.
struct CutlineMap {
    origin: DVec2,
    ex: DVec2,
    ey: DVec2,
    /// The sign of the linear map's determinant: `-1` when the plane maps onto a mirrored face.
    orientation: f64,
}

impl CutlineMap {
    fn point(&self, [u, v]: [Length; 2]) -> Result<[Length; 2], ContactError> {
        let u = u.millimetres_f64();
        let v = v.millimetres_f64();
        let x = self.origin.x + self.ex.x * u + self.ey.x * v;
        let y = self.origin.y + self.ex.y * u + self.ey.y * v;
        document_point(x, y)
    }

    /// Maps a direction vector from the plane into the panel's XY.
    fn vector(&self, direction: DVec2) -> DVec2 {
        DVec2::new(self.ex.x * direction.x + self.ey.x * direction.y, self.ex.y * direction.x + self.ey.y * direction.y)
    }
}

/// The contact plane's cutline in the host panel's local two-dimensional coordinates, as a closed
/// ring ready for a cutout record.
fn cutline_contour(
    cutline: &Path,
    plane: &ContactPlane,
    binding: &ContactHost,
    host: Id,
) -> Result<Contour, ProjectError> {
    let map = cutline_map(plane, binding, host)?;
    let mut segments = Vec::with_capacity(cutline.entries().len());
    for entry in cutline.entries() {
        let segment = match entry.segment() {
            ContourSegment::Line { start, end } => {
                let start = map.point(start)?;
                let end = map.point(end)?;
                ContourSegment::line(start, end).map_err(|error| ContactError::InvalidCutline(error.to_string()))?
            }
            ContourSegment::Arc { center, radius, start_angle, sweep } => {
                let center = map.point(center)?;
                let radius =
                    Length::from_millimetres_f64(radius.millimetres_f64()).ok_or(ContactError::CoordinateOutOfRange)?;
                let start = start_angle.radians_f64();
                let mapped = map.vector(DVec2::new(start.cos(), start.sin()));
                let mapped_start = mapped.y.atan2(mapped.x);
                let start_angle = Degrees::from_radians(mapped_start).ok_or(ContactError::NonFinite)?;
                let sweep =
                    Degrees::from_radians(sweep.radians_f64() * map.orientation).ok_or(ContactError::NonFinite)?;
                ContourSegment::arc(center, radius, start_angle, sweep)
                    .map_err(|error| ContactError::InvalidCutline(error.to_string()))?
            }
        };
        segments.push(segment);
    }
    let path = Path::new(segments, true).map_err(|error| ContactError::InvalidCutline(error.to_string()))?;
    path.to_contour().map_err(|error| ContactError::InvalidCutline(error.to_string()).into())
}

/// Builds the plane-to-panel map and refuses a binding that does not place the cutline on a large
/// panel face.
fn cutline_map(plane: &ContactPlane, binding: &ContactHost, host: Id) -> Result<CutlineMap, ContactError> {
    let (fe1, fe2) = face_basis(binding.face());
    let contact = binding.face() * binding.offset().millimetres_f64()
        + fe1 * binding.u().millimetres_f64()
        + fe2 * binding.v().millimetres_f64();
    let (pe1, pe2) = (plane.u(), plane.v());
    if !pe1.is_finite() || !pe2.is_finite() {
        return Err(ContactError::InvalidTangent);
    }
    let rotation = binding.rotation();
    let he1 = rotation * pe1;
    let he2 = rotation * pe2;
    let ex = DVec2::new(he1.x, he1.y);
    let ey = DVec2::new(he2.x, he2.y);
    let determinant = ex.x * ey.y - ex.y * ey.x;
    if !determinant.is_finite() || determinant.abs() < 0.9 || he1.z.abs() > 1.0e-3 || he2.z.abs() > 1.0e-3 {
        return Err(ContactError::CutlineNotOnFace { host });
    }
    Ok(CutlineMap { origin: DVec2::new(contact.x, contact.y), ex, ey, orientation: determinant.signum() })
}

/// A millimetre point as a whole-micrometre document pair.
fn document_point(x: f64, y: f64) -> Result<[Length; 2], ContactError> {
    let x = Length::from_millimetres_f64(x).ok_or(ContactError::CoordinateOutOfRange)?;
    let y = Length::from_millimetres_f64(y).ok_or(ContactError::CoordinateOutOfRange)?;
    Ok([x, y])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DQuat;

    use crate::*;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("mm")
    }

    fn empty_project() -> Project {
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        Project::new(root).expect("project")
    }

    fn box_node(project: &mut Project, name: &str, class: &str) -> Id {
        let size = mm(100);
        let mesh = Mesh::cuboid([Length::ZERO; 3], [size, size, size]).expect("box");
        let root = project.root().id();
        let id = project.add_object(root, name, Placement::IDENTITY, Geometry::mesh(mesh)).expect("box");
        project.set_property(id, SYSTEM_CLASS, PropertyValue::class(class.parse().expect("class"))).expect("class");
        id
    }

    fn worktop(project: &mut Project, name: &str) -> Id {
        let size = PanelNominalSize::new(mm(800), mm(600)).expect("size");
        let root = project.root().id();
        let panel = project.add_panel(root, name, size, None, mm(18), Placement::IDENTITY).expect("worktop");
        project
            .set_property(panel, SYSTEM_CLASS, PropertyValue::class("20.01".parse().expect("worktop class")))
            .expect("class");
        panel
    }

    fn pid(value: u32) -> ContactPlaneId {
        ContactPlaneId::new(value).expect("plane id")
    }

    fn zero() -> units::Degrees {
        units::Degrees::from_millidegrees(0)
    }

    fn sink_with_cutline(project: &mut Project, cutline: Path) -> Id {
        let sink = box_node(project, "Sink", "60.01");
        let plane = ContactPlane::with_parts(pid(1), [Length::ZERO; 3], -geom::DVec3::Z, None, Some(cutline))
            .expect("contact plane");
        project.add_contact_plane(sink, plane).expect("set plane");
        sink
    }

    fn panel_target(project: &mut Project, panel: Id, x: i64, y: i64) {
        let plane = ContactPlane::new(pid(1), [mm(x), mm(y), mm(18)], geom::DVec3::Z).expect("panel target plane");
        project.add_contact_plane(panel, plane).expect("panel target plane");
    }

    fn cutout_bounds(project: &Project, panel: Id) -> ([i64; 2], [i64; 2]) {
        let machining = project.panel(panel).expect("panel").machining();
        assert_eq!(machining.len(), 1, "one derived cutout");
        let cutout = machining[0].cutout().expect("a cutout record");
        let CutoutShape::Contour(contour) = cutout.shape() else {
            panic!("the derived cutout is a contour");
        };
        contour.bounds_micrometres()
    }

    #[test]
    fn a_mounted_sink_cutline_cuts_the_host_and_follows_slide_turn_and_detach_in_one_revision() {
        let mut project = empty_project();
        let panel = worktop(&mut project, "Worktop");
        let cutline = Path::rectangle([mm(-100), mm(-50)], [mm(100), mm(50)]).expect("cutline");
        let sink = sink_with_cutline(&mut project, cutline);
        panel_target(&mut project, panel, 400, 300);
        let revision = project.revision();
        let next = project.attach_contact(sink, pid(1), panel, pid(1), [mm(0); 2], zero()).expect("attach the sink");
        assert_eq!(next, revision.checked_next().expect("next"));
        let bounds = cutout_bounds(&project, panel);
        assert_eq!(bounds, ([300_000, 250_000], [500_000, 350_000]));
        let link = project.contact_cutout(sink).expect("a derived cutout link");
        assert_eq!(link.host(), panel);
        let machining = link.machining();

        // Slide 50 mm along the face: the cutout moves with the sink in one revision.
        let revision = project.revision();
        let slid = Placement::IDENTITY.with_translation(mm(450), mm(300), mm(18)).expect("slid");
        let next = project.set_node_placement(sink, slid).expect("slide");
        assert_eq!(next, revision.checked_next().expect("next"));
        assert_eq!(cutout_bounds(&project, panel), ([350_000, 250_000], [550_000, 350_000]));
        assert_eq!(project.contact_cutout(sink).expect("link").machining(), machining, "the record keeps its id");

        // Turn a quarter about the face normal: the cutout turns with the sink.
        let revision = project.revision();
        let turned =
            Placement::new(geom::DVec3::new(450.0, 300.0, 18.0), DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2))
                .expect("turned");
        let next = project.set_node_placement(sink, turned).expect("turn");
        assert_eq!(next, revision.checked_next().expect("next"));
        assert_eq!(cutout_bounds(&project, panel), ([400_000, 200_000], [500_000, 400_000]));

        // The derived cutout and its link survive a save and load as ordinary document data.
        let saved = serde_json::to_string(&project).expect("serialize");
        let loaded: Project = serde_json::from_str(&saved).expect("load");
        assert_eq!(loaded.contact_cutout(sink).map(|link| link.host()), Some(panel));
        assert_eq!(loaded.panel(panel).expect("panel").machining().len(), 1);

        // Detaching removes the derived cutout and keeps the sink where it stands, in one revision.
        let revision = project.revision();
        let before = project.world_placement(sink).expect("world");
        let next = project.detach_contact(sink).expect("detach");
        assert_eq!(next, revision.checked_next().expect("next"));
        assert!(project.panel(panel).expect("panel").machining().is_empty(), "detach removes the cutout");
        assert!(project.contact_cutout(sink).is_none(), "and its link");
        assert!(project.contact_host(sink).is_none());
        let after = project.world_placement(sink).expect("world");
        assert_eq!(after, before, "detach keeps the placement");
    }

    #[test]
    fn a_cutline_outside_or_overlapping_is_refused_with_no_revision_and_no_cutout() {
        let mut project = empty_project();
        let panel = worktop(&mut project, "Worktop");
        let outside = Path::rectangle([mm(900), mm(100)], [mm(1000), mm(200)]).expect("outside cutline");
        let sink = sink_with_cutline(&mut project, outside);
        panel_target(&mut project, panel, 400, 300);
        let revision = project.revision();
        let error = project
            .attach_contact(sink, pid(1), panel, pid(1), [mm(0); 2], zero())
            .expect_err("an outside cutline is refused");
        assert_eq!(error, ProjectError::CutoutOutsidePanel { panel });
        assert_eq!(project.revision(), revision);
        assert!(project.panel(panel).expect("panel").machining().is_empty());
        assert!(project.contact_host(sink).is_none());

        // A blind cutout already on the panel overlaps the sink's derived through cutout.
        let rect = PanelRect::new(mm(300), mm(250), mm(100), mm(100)).expect("rect");
        project
            .add_cutout(panel, CutoutShape::Rectangle(rect), CutoutDepth::Blind { depth: mm(8) }, FaceSide::A)
            .expect("blind cutout");
        let overlap = Path::rectangle([mm(-100), mm(-50)], [mm(100), mm(50)]).expect("overlap cutline");
        let sink2 = sink_with_cutline(&mut project, overlap);
        let revision = project.revision();
        let error = project
            .attach_contact(sink2, pid(1), panel, pid(1), [mm(0); 2], zero())
            .expect_err("an overlapping cutout is refused");
        assert!(matches!(error, ProjectError::CutoutOverlap { panel: host, .. } if host == panel));
        assert_eq!(project.revision(), revision);
        assert_eq!(project.panel(panel).expect("panel").machining().len(), 1);
    }

    #[test]
    fn a_rehost_moves_the_cutout_and_clearing_the_plane_removes_it_in_one_revision() {
        let mut project = empty_project();
        let first = worktop(&mut project, "Worktop One");
        let second = worktop(&mut project, "Worktop Two");
        let cutline = Path::rectangle([mm(-100), mm(-50)], [mm(100), mm(50)]).expect("cutline");
        let sink = sink_with_cutline(&mut project, cutline);
        panel_target(&mut project, first, 400, 300);
        panel_target(&mut project, second, 300, 200);
        project.attach_contact(sink, pid(1), first, pid(1), [mm(0); 2], zero()).expect("attach to the first worktop");
        let revision = project.revision();
        let next = project
            .attach_contact(sink, pid(1), second, pid(1), [mm(0); 2], zero())
            .expect("rehost to the second worktop");
        assert_eq!(next, revision.checked_next().expect("next"));
        assert!(project.panel(first).expect("first").machining().is_empty(), "the old host loses the cutout");
        assert_eq!(cutout_bounds(&project, second), ([200_000, 150_000], [400_000, 250_000]));
        assert_eq!(project.contact_cutout(sink).map(|link| link.host()), Some(second));

        let revision = project.revision();
        let next = project.clear_contact_planes(sink).expect("clear the planes");
        assert_eq!(next, revision.checked_next().expect("next"));
        assert!(project.panel(second).expect("second").machining().is_empty(), "clearing the plane removes it");
        assert!(project.contact_host(sink).is_none());
        assert!(project.contact_cutout(sink).is_none());
    }

    #[test]
    fn a_cutline_on_a_non_panel_or_panel_edge_is_refused_by_name() {
        let mut project = empty_project();
        let box_host = box_node(&mut project, "Box", "20.01");
        project
            .add_contact_plane(
                box_host,
                ContactPlane::new(pid(1), [mm(50), mm(50), mm(100)], geom::DVec3::Z).expect("box plane"),
            )
            .expect("box target");
        let cutline = Path::rectangle([mm(-100), mm(-50)], [mm(100), mm(50)]).expect("cutline");
        let sink = sink_with_cutline(&mut project, cutline);
        let revision = project.revision();
        let error = project
            .attach_contact(sink, pid(1), box_host, pid(1), [mm(0); 2], zero())
            .expect_err("a non-panel host cannot carry a cutline");
        assert_eq!(error, ProjectError::Contact(ContactError::CutlineNotOnPanel { host: box_host }));
        assert_eq!(project.revision(), revision);

        let panel = worktop(&mut project, "Worktop");
        project
            .add_contact_plane(
                panel,
                ContactPlane::new(pid(10), [Length::ZERO, mm(300), mm(9)], geom::DVec3::X).expect("edge target"),
            )
            .expect("edge target");
        let edge_sink = box_node(&mut project, "Edge Sink", "60.01");
        let edge_cutline = Path::rectangle([mm(-30), mm(-20)], [mm(30), mm(20)]).expect("edge cutline");
        let edge_plane = ContactPlane::with_parts(pid(1), [Length::ZERO; 3], -geom::DVec3::X, None, Some(edge_cutline))
            .expect("contact plane");
        project.add_contact_plane(edge_sink, edge_plane).expect("set plane");
        let revision = project.revision();
        let error = project
            .attach_contact(edge_sink, pid(1), panel, pid(10), [mm(0); 2], zero())
            .expect_err("the panel edge is not a large face");
        assert_eq!(error, ProjectError::Contact(ContactError::CutlineNotOnFace { host: panel }));
        assert_eq!(project.revision(), revision);
    }

    #[test]
    fn the_manual_cut_by_contour_creates_one_cutout_and_names_its_refusals() {
        let mut project = empty_project();
        let panel = worktop(&mut project, "Worktop");
        let anchor = MachiningAnchor::face(FaceSide::A);
        let contour = Path::rectangle([mm(100), mm(100)], [mm(300), mm(250)]).expect("contour");
        let revision = project.revision();
        let id = project.cut_panel_by_contour(panel, anchor, CutoutDepth::Through, &contour).expect("manual cut");
        assert_eq!(project.revision(), revision.checked_next().expect("next"));
        let machining = project.panel(panel).expect("panel").machining();
        assert_eq!(machining.len(), 1);
        assert_eq!(machining[0].id(), id);
        assert_eq!(machining[0].cutout().expect("cutout").depth(), CutoutDepth::Through);

        // A blind cutout under a second contour is an overlap refusal by name.
        let blind_rect = PanelRect::new(mm(400), mm(300), mm(100), mm(100)).expect("rect");
        project
            .add_cutout(panel, CutoutShape::Rectangle(blind_rect), CutoutDepth::Blind { depth: mm(8) }, FaceSide::A)
            .expect("blind cutout");
        let overlap = Path::rectangle([mm(420), mm(320)], [mm(520), mm(420)]).expect("overlap");
        assert!(matches!(
            project.cut_panel_by_contour(panel, anchor, CutoutDepth::Through, &overlap),
            Err(ProjectError::CutoutOverlap { .. })
        ));
        let outside = Path::rectangle([mm(900), mm(100)], [mm(1000), mm(200)]).expect("outside");
        assert_eq!(
            project.cut_panel_by_contour(panel, anchor, CutoutDepth::Through, &outside),
            Err(ProjectError::CutoutOutsidePanel { panel })
        );
        let open = Path::polyline(vec![[mm(0), mm(0)], [mm(50), mm(0)]], false).expect("open");
        assert!(matches!(
            project.cut_panel_by_contour(panel, anchor, CutoutDepth::Through, &open),
            Err(ProjectError::CutoutPath(_))
        ));
        let crossing = Path::polyline(vec![[mm(0), mm(0)], [mm(50), mm(50)], [mm(50), mm(0)], [mm(0), mm(50)]], true)
            .expect("crossing path");
        assert!(matches!(
            project.cut_panel_by_contour(panel, anchor, CutoutDepth::Through, &crossing),
            Err(ProjectError::CutoutPath(_))
        ));
    }
}
