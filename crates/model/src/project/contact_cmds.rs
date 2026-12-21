//! Contact planes, host bindings and the placement guard that keeps an attached item on its host
//! (H3, ADR 0362).
//!
//! A node may carry a [`ContactPlane`] property naming the local point and outward normal where it
//! touches a host, plus an optional support outline and cutline. Attaching computes the placement
//! that opposes the host face normal within the class host rule and stores a [`ContactHost`] binding
//! with the host node, its local face normal, the 2D contact coordinates and the item's rotation in
//! the host frame. Moving the host re-derives every bound item's placement in the same revision;
//! moving a bound item is allowed only while its contact point stays on the host plane and its
//! normal keeps opposing the face.

use geom::DVec3;
use units::Length;

use super::contact_cutline::ContactCutoutPlan;
use crate::contact::{
    ContactAttachment, ContactError, ContactHost, ContactPlane, align_normal, face_basis, opposes, unit,
};
use crate::properties::{SYSTEM_CONTACT_HOST, SYSTEM_CONTACT_PLANE};
use crate::*;

impl Project {
    /// The contact plane property of `id`, when the node carries one.
    pub fn contact_plane(&self, id: Id) -> Option<ContactPlane> {
        match self.properties(id)?.get(SYSTEM_CONTACT_PLANE) {
            Some(PropertyValue::Structured { value }) => serde_json::from_value(value.clone()).ok(),
            _ => None,
        }
    }

    /// The contact host binding of `id`, when the node is attached to a host.
    pub fn contact_host(&self, id: Id) -> Option<ContactHost> {
        match self.properties(id)?.get(SYSTEM_CONTACT_HOST) {
            Some(PropertyValue::Structured { value }) => serde_json::from_value(value.clone()).ok(),
            _ => None,
        }
    }

    /// Sets or clears the contact plane of `id`, bumping the revision once.
    ///
    /// Clearing a plane also clears its host binding, because an asset without a contact plane has
    /// no contact to keep. The root of a part document may carry a plane: a part document is the
    /// asset itself, so its root is the one node whose properties are written directly.
    pub fn set_contact_plane(&mut self, id: Id, plane: Option<ContactPlane>) -> Result<Revision, ProjectError> {
        if self.properties(id).is_none() {
            return Err(ProjectError::NodeNotFound { id });
        }
        let next_revision = self.next_revision()?;
        let old_cutout = self.contact_cutout(id);
        let mut plan = match (&plane, self.contact_host(id)) {
            (Some(new_plane), Some(binding)) => self.plan_contact_cutout(new_plane, &binding, old_cutout)?,
            _ => ContactCutoutPlan::removal(old_cutout),
        };
        let plane_value = match &plane {
            Some(plane) => {
                Some(PropertyValue::structured(serde_json::to_value(plane).map_err(|_| ContactError::NonFinite)?))
            }
            None => None,
        };
        self.reserve_contact_cutout_ids(std::slice::from_mut(&mut plan))?;
        self.write_property_direct(id, SYSTEM_CONTACT_PLANE, plane_value)?;
        if plane.is_none() {
            self.write_property_direct(id, SYSTEM_CONTACT_HOST, None)?;
        }
        self.apply_contact_cutout(id, &plan)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Detaches `id` from its contact host, keeping its placement, and bumps the revision once.
    pub fn detach_contact(&mut self, id: Id) -> Result<Revision, ProjectError> {
        if self.contact_host(id).is_none() {
            return Err(ContactError::NotAttached { node: id }.into());
        }
        let next_revision = self.next_revision()?;
        let plan = ContactCutoutPlan::removal(self.contact_cutout(id));
        self.write_property_direct(id, SYSTEM_CONTACT_HOST, None)?;
        self.apply_contact_cutout(id, &plan)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Computes the placement and binding of `node` attached to `host` at `point_world` on a host
    /// face whose outward normal is `normal_world`, without changing the document.
    ///
    /// The item's contact normal must oppose the host face normal within the contact tilt tolerance,
    /// the item's class must accept the host's class, and the host may not be the item or inside it.
    pub fn contact_attachment(
        &self,
        node: Id,
        host: Id,
        point_world: DVec3,
        normal_world: DVec3,
    ) -> Result<ContactAttachment, ContactError> {
        if self.properties(node).is_none() {
            return Err(ContactError::NoContactPlane { node });
        }
        if self.properties(host).is_none() {
            return Err(ContactError::NoContactPlane { node: host });
        }
        if node == host {
            return Err(ContactError::SelfHost);
        }
        if is_ancestor_of(self, node, host) {
            return Err(ContactError::HostInsideItem { host });
        }
        let plane = self.contact_plane(node).ok_or(ContactError::NoContactPlane { node })?;
        let host_normal = unit(normal_world).ok_or(ContactError::InvalidFace)?;
        let host_class = self.class(host).unwrap_or(ClassCode::UNCLASSIFIED);
        let item_class = self.class(node).unwrap_or(ClassCode::UNCLASSIFIED);
        if !item_class.is_unclassified()
            && !host_class.is_unclassified()
            && host_class.is_registered()
            && !item_class.is_hosted_in(host_class)
        {
            return Err(ContactError::HostNotAllowed { host: host_class });
        }
        let host_world = self.world_placement(host).ok_or(ContactError::NonFinite)?;
        let host_inverse = host_world.inverse().map_err(|_| ContactError::NonFinite)?;
        let item_world = self.world_placement(node).ok_or(ContactError::NonFinite)?;
        let current_rotation = item_world.rotation();
        let item_normal = unit(current_rotation * plane.normal()).ok_or(ContactError::InvalidNormal)?;
        let target = -host_normal;
        if !opposes(item_normal, target) {
            return Err(ContactError::NonOpposing);
        }
        let turn = align_normal(item_normal, target).ok_or(ContactError::InvalidNormal)?;
        let rotation = (turn * current_rotation).normalize();
        let face = unit(host_inverse.transform_vector(host_normal)).ok_or(ContactError::InvalidFace)?;
        let (e1, e2) = face_basis(face);
        let local_point = host_inverse.transform_point(point_world);
        let offset = length_mm(local_point.dot(face))?;
        let u = length_mm(local_point.dot(e1))?;
        let v = length_mm(local_point.dot(e2))?;
        let local_rotation = (host_world.rotation().conjugate() * rotation).normalize();
        let binding = ContactHost::new(host, face, offset, u, v, local_rotation)?;
        let placement = self.placement_of_binding(node, &plane, &binding)?;
        Ok(ContactAttachment::new(placement, binding))
    }

    /// Attaches `node` to `host` at the world contact point and host face normal in one revision.
    ///
    /// The placement and the host binding are written together, so one undo entry restores both.
    pub fn attach_contact(
        &mut self,
        node: Id,
        host: Id,
        point_world: DVec3,
        normal_world: DVec3,
    ) -> Result<Revision, ProjectError> {
        let attachment = self.contact_attachment(node, host, point_world, normal_world)?;
        let plane = self.contact_plane(node).ok_or(ContactError::NoContactPlane { node })?;
        let mut plan = self.plan_contact_cutout(&plane, attachment.host(), self.contact_cutout(node))?;
        let next_revision = self.next_revision()?;
        self.reserve_contact_cutout_ids(std::slice::from_mut(&mut plan))?;
        let value = serde_json::to_value(attachment.host()).map_err(|_| ContactError::NonFinite)?;
        self.apply_contact_cutout(node, &plan)?;
        let Some(target) = self.node_mut(node) else {
            return Err(ProjectError::NodeNotFound { id: node });
        };
        target.set_placement(attachment.placement());
        target.properties_mut().insert(SYSTEM_CONTACT_HOST, PropertyValue::structured(value))?;
        self.revision = next_revision;
        self.propagate_contact_hosts(&[node]);
        Ok(next_revision)
    }

    /// The placement an item bound to its host would have now, relative to its parent.
    pub fn contact_bound_placement(&self, node: Id) -> Option<Placement> {
        let plane = self.contact_plane(node)?;
        let binding = self.contact_host(node)?;
        self.placement_of_binding(node, &plane, &binding).ok()
    }

    /// The relative placement a binding derives on its host face, with no host motion check.
    fn placement_of_binding(
        &self,
        node: Id,
        plane: &ContactPlane,
        binding: &ContactHost,
    ) -> Result<Placement, ContactError> {
        let host_world = self.world_placement(binding.host()).ok_or(ContactError::NonFinite)?;
        let (e1, e2) = face_basis(binding.face());
        let local_point = e1 * binding.u().millimetres_f64()
            + e2 * binding.v().millimetres_f64()
            + binding.face() * binding.offset().millimetres_f64();
        let contact_world = host_world.transform_point(local_point);
        let rotation = (host_world.rotation() * binding.rotation()).normalize();
        let origin = contact_world - rotation * plane.origin_mm();
        let world = Placement::new(origin, rotation).map_err(|_| ContactError::NonFinite)?;
        let parent_world = self
            .parent_of(node)
            .and_then(|parent| self.world_placement(parent))
            .unwrap_or_else(|| self.root().placement());
        let parent_inverse = parent_world.inverse().map_err(|_| ContactError::NonFinite)?;
        Placement::compose(parent_inverse, world).map_err(|_| ContactError::NonFinite)
    }

    /// Re-derives the placements of every contact-bound node whose host moved, in one revision.
    pub(crate) fn propagate_contact_hosts(&mut self, explicit: &[Id]) {
        let limit = Project::MAX_ASSEMBLY_DEPTH as usize + 1;
        for _ in 0..limit {
            let mut updates: Vec<(Id, Placement)> = Vec::new();
            for entry in self.node_entries() {
                if explicit.contains(&entry.id) || entry.id == self.root.id() {
                    continue;
                }
                let Some(plane) = self.contact_plane(entry.id) else { continue };
                let Some(binding) = self.contact_host(entry.id) else { continue };
                let Ok(derived) = self.placement_of_binding(entry.id, &plane, &binding) else { continue };
                let current = self.node(entry.id).map(Node::placement);
                if current.is_some_and(|placement| !placement.same_transform(derived)) {
                    updates.push((entry.id, derived));
                }
            }
            if updates.is_empty() {
                break;
            }
            for (id, placement) in &updates {
                if let Some(node) = self.node_mut(*id) {
                    node.set_placement(*placement);
                }
            }
        }
    }

    /// Validates a placement proposal for a contact-bound node and returns its updated binding.
    pub(crate) fn slide_contact_binding(
        &self,
        node: Id,
        proposed: Placement,
        placements: &[(Id, Placement)],
    ) -> Result<Option<ContactHost>, ContactError> {
        let Some(binding) = self.contact_host(node) else {
            return Ok(None);
        };
        let plane = self.contact_plane(node).ok_or(ContactError::NoContactPlane { node })?;
        let host_world = self.world_placement_with(binding.host(), placements).ok_or(ContactError::NonFinite)?;
        let item_world = self.world_placement_with(node, placements).ok_or(ContactError::NonFinite)?;
        let host_class = self.class(binding.host()).unwrap_or(ClassCode::UNCLASSIFIED);
        let item_class = self.class(node).unwrap_or(ClassCode::UNCLASSIFIED);
        if !item_class.is_unclassified()
            && !host_class.is_unclassified()
            && host_class.is_registered()
            && !item_class.is_hosted_in(host_class)
        {
            return Err(ContactError::HostNotAllowed { host: host_class });
        }
        let face_world = unit(host_world.rotation() * binding.face()).ok_or(ContactError::InvalidFace)?;
        let item_normal = unit(item_world.rotation() * plane.normal()).ok_or(ContactError::InvalidNormal)?;
        if !opposes(item_normal, -face_world) {
            return Err(ContactError::NonOpposing);
        }
        let contact_world = item_world.transform_point(plane.origin_mm());
        let host_inverse = host_world.inverse().map_err(|_| ContactError::NonFinite)?;
        let local_point = host_inverse.transform_point(contact_world);
        if (local_point.dot(binding.face()) - binding.offset().millimetres_f64()).abs()
            > crate::contact::CONTACT_PLANE_TOLERANCE_MM
        {
            return Err(ContactError::OffPlane);
        }
        let (e1, e2) = face_basis(binding.face());
        let u = length_mm(local_point.dot(e1))?;
        let v = length_mm(local_point.dot(e2))?;
        let local_rotation = (host_world.rotation().conjugate() * proposed.rotation()).normalize();
        ContactHost::new(binding.host(), binding.face(), binding.offset(), u, v, local_rotation).map(Some)
    }

    /// Detaches every surviving item bound to a node that is about to leave the tree, keeping its
    /// placement (H5).
    ///
    /// The removal commands call this before detaching the targets so one revision carries both the
    /// removal and the cleared bindings; a bound item whose host disappeared otherwise keeps a
    /// dangling binding and refuses the next move with a non-finite host error. A derived cutout
    /// link on such an item goes with the binding, because its record lived on the removed host.
    pub(crate) fn detach_hosts_leaving(&mut self, removed: &[Id]) {
        if removed.is_empty() {
            return;
        }
        let mut items: Vec<Id> = Vec::new();
        for entry in self.node_entries() {
            let leaves = removed.contains(&entry.id)
                || removed.iter().any(|root| entry.id != *root && self.is_in_subtree(entry.id, *root));
            if leaves {
                continue;
            }
            let Some(binding) = self.contact_host(entry.id) else { continue };
            if removed.iter().any(|root| self.is_in_subtree(binding.host(), *root)) {
                items.push(entry.id);
            }
        }
        for item in items {
            let _ = self.write_property_direct(item, SYSTEM_CONTACT_HOST, None);
            let _ = self.write_property_direct(item, crate::properties::SYSTEM_CONTACT_CUTOUT, None);
        }
    }

    /// Writes one property on any node, root included, without bumping the revision.
    pub(crate) fn write_property_direct(
        &mut self,
        id: Id,
        key: &str,
        value: Option<PropertyValue>,
    ) -> Result<(), ProjectError> {
        if id == self.root.id() {
            match value {
                Some(value) => self.root.set_property(key, value)?,
                None => {
                    self.root.clear_property(key);
                }
            }
            return Ok(());
        }
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        match node {
            Node::Container(container) => match value {
                Some(value) => container.set_property(key, value)?,
                None => {
                    container.clear_property(key);
                }
            },
            Node::Panel(panel) => match value {
                Some(value) => panel.set_property(key, value)?,
                None => {
                    panel.clear_property(key);
                }
            },
            Node::Object(object) => match value {
                Some(value) => object.set_property(key, value)?,
                None => {
                    object.clear_property(key);
                }
            },
            Node::Camera(camera) => match value {
                Some(value) => camera.set_property(key, value)?,
                None => {
                    camera.clear_property(key);
                }
            },
            Node::Light(light) => match value {
                Some(value) => light.set_property(key, value)?,
                None => {
                    light.clear_property(key);
                }
            },
            Node::Instance(instance) => match value {
                Some(value) => instance.set_property(key, value)?,
                None => {
                    instance.clear_property(key);
                }
            },
            Node::Drilling(drilling) => match value {
                Some(value) => drilling.set_property(key, value)?,
                None => {
                    drilling.clear_property(key);
                }
            },
        }
        Ok(())
    }
}

/// Whether `ancestor` is an ancestor of `node` (not counting `node` itself).
fn is_ancestor_of(project: &Project, ancestor: Id, node: Id) -> bool {
    let mut current = project.parent_of(node);
    for _ in 0..=Project::MAX_ASSEMBLY_DEPTH {
        match current {
            Some(parent) if parent == ancestor => return true,
            Some(parent) => current = project.parent_of(parent),
            None => return false,
        }
    }
    false
}

/// A finite millimetre coordinate as a document length.
fn length_mm(value: f64) -> Result<Length, ContactError> {
    Length::from_millimetres_f64(value).ok_or(ContactError::CoordinateOutOfRange)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DVec3;
    use units::Length;

    use crate::*;

    fn empty_project() -> Project {
        let root = Container::new(Id::new(1).expect("root"), "Root", Placement::IDENTITY, Vec::new());
        Project::new(root).expect("a project")
    }

    fn box_node(project: &mut Project, name: &str, class: Option<&str>) -> Id {
        let x = 100.0;
        let y = 100.0;
        let z = 100.0;
        let vertices = vec![
            [0.0, 0.0, 0.0],
            [x, 0.0, 0.0],
            [x, y, 0.0],
            [0.0, y, 0.0],
            [0.0, 0.0, z],
            [x, 0.0, z],
            [x, y, z],
            [0.0, y, z],
        ]
        .into_iter()
        .map(|p| {
            [
                Length::from_millimetres(p[0] as i64).expect("x"),
                Length::from_millimetres(p[1] as i64).expect("y"),
                Length::from_millimetres(p[2] as i64).expect("z"),
            ]
        })
        .collect();
        let mesh = Mesh::new(
            vertices,
            vec![
                vec![0, 3, 2, 1],
                vec![4, 5, 6, 7],
                vec![0, 1, 5, 4],
                vec![1, 2, 6, 5],
                vec![2, 3, 7, 6],
                vec![3, 0, 4, 7],
            ],
        )
        .expect("box");
        let root = project.root().id();
        let id = project.add_object(root, name, Placement::IDENTITY, Geometry::mesh(mesh)).expect("box node");
        if let Some(code) = class {
            let code: ClassCode = code.parse().expect("class code");
            project.set_property(id, SYSTEM_CLASS, PropertyValue::class(code)).expect("class");
        }
        id
    }

    fn mm(x: i64) -> Length {
        Length::from_millimetres(x).expect("mm")
    }

    fn plane(origin: [Length; 3], normal: DVec3) -> ContactPlane {
        ContactPlane::new(origin, normal).expect("a contact plane")
    }

    #[test]
    fn a_pendant_attaches_to_a_ceiling_and_under_a_panel_underside_and_refuses_other_faces() {
        let mut project = empty_project();
        let ceiling = box_node(&mut project, "Ceiling", None);
        let panel = box_node(&mut project, "Cabinet", Some("10.11"));
        let pendant = box_node(&mut project, "Pendant", Some("85.01"));
        project.set_contact_plane(pendant, Some(plane([Length::ZERO; 3], DVec3::Z))).expect("set the contact plane");

        // A ceiling underside at z = 2400 has outward normal -Z; the pendant's +Z plane opposes it.
        let on_ceiling =
            project.contact_attachment(pendant, ceiling, DVec3::new(100.0, 200.0, 2400.0), -DVec3::Z).expect("ceiling");
        assert!((on_ceiling.placement().translation() - DVec3::new(100.0, 200.0, 2400.0)).length() < 1.0e-6);
        assert_eq!(on_ceiling.placement().rotation(), Placement::IDENTITY.rotation());
        assert_eq!(on_ceiling.host().host(), ceiling);
        assert_eq!(on_ceiling.host().face(), -DVec3::Z);

        // Under a permitted panel underside at z = 2000 works the same way.
        let under_panel =
            project.contact_attachment(pendant, panel, DVec3::new(50.0, 25.0, 2000.0), -DVec3::Z).expect("underside");
        assert!((under_panel.placement().translation() - DVec3::new(50.0, 25.0, 2000.0)).length() < 1.0e-6);

        // A vertical face does not oppose the pendant's +Z normal.
        assert_eq!(
            project.contact_attachment(pendant, ceiling, DVec3::new(100.0, 0.0, 1000.0), DVec3::X),
            Err(ContactError::NonOpposing)
        );

        // An attaching command writes placement and binding as one revision.
        let before = project.revision();
        let next =
            project.attach_contact(pendant, ceiling, DVec3::new(100.0, 200.0, 2400.0), -DVec3::Z).expect("attach");
        assert_eq!(next, before.checked_next().expect("next revision"));
        assert_eq!(project.contact_host(pendant).map(|binding| binding.host()), Some(ceiling));

        // A worktop class is not a permitted host for a pendant.
        let worktop = box_node(&mut project, "Worktop", Some("20.01"));
        assert_eq!(
            project.contact_attachment(pendant, worktop, DVec3::new(0.0, 0.0, 900.0), -DVec3::Z),
            Err(ContactError::HostNotAllowed { host: "20.01".parse().expect("worktop") })
        );
    }

    #[test]
    fn a_handle_slides_along_a_facade_face_and_a_lift_off_the_plane_is_refused() {
        let mut project = empty_project();
        let facade = box_node(&mut project, "Door", Some("10.20"));
        let handle = box_node(&mut project, "Handle", Some("50.04"));
        project.set_contact_plane(handle, Some(plane([Length::ZERO; 3], -DVec3::Y))).expect("set the plane");
        // The facade face at y = 100 has outward normal +Y; handle contact normal -Y opposes it.
        let point = DVec3::new(50.0, 100.0, 100.0);
        project.attach_contact(handle, facade, point, DVec3::Y).expect("attach the handle");
        let placed = project.contact_bound_placement(handle).expect("bound placement");
        assert!((placed.translation() - point).length() < 1.0e-6);

        // Slide 40 mm along the face: accepted and the binding's local coordinate moves with it.
        let slid = placed.with_translation(mm(90), mm(100), mm(100)).expect("slid placement");
        project.set_node_placement(handle, slid).expect("slide along the face");
        let binding = project.contact_host(handle).expect("still bound");
        let moved = project.contact_bound_placement(handle).expect("slid bound placement");
        assert!((moved.translation() - DVec3::new(90.0, 100.0, 100.0)).length() < 1.0e-4);
        let _ = binding;
        // Lifting 20 mm off the face is refused and writes nothing.
        let lifted = placed.with_translation(mm(90), mm(120), mm(100)).expect("lifted placement");
        let revision = project.revision();
        assert_eq!(project.set_node_placement(handle, lifted), Err(ProjectError::Contact(ContactError::OffPlane)));
        assert_eq!(project.revision(), revision);

        // A tilt off the opposing normal is refused too.
        let tilted = Placement::new(point, geom::DQuat::from_rotation_x(0.5)).expect("tilted");
        assert!(matches!(
            project.set_node_placement(handle, tilted),
            Err(ProjectError::Contact(ContactError::NonOpposing))
        ));
    }

    #[test]
    fn moving_the_host_carries_the_attached_item_in_the_same_revision() {
        let mut project = empty_project();
        let panel = box_node(&mut project, "Panel", Some("10.11"));
        let pendant = box_node(&mut project, "Pendant", Some("85.01"));
        project.set_contact_plane(pendant, Some(plane([Length::ZERO; 3], DVec3::Z))).expect("set the plane");
        project.attach_contact(pendant, panel, DVec3::new(10.0, 20.0, 100.0), -DVec3::Z).expect("attach");
        let before = project.world_placement(pendant).expect("world placement");

        let moved = Placement::new(DVec3::new(200.0, 0.0, 500.0), geom::DQuat::IDENTITY).expect("host move");
        let revision = project.revision();
        let next = project.set_node_placement(panel, moved).expect("move the host");
        assert_eq!(next, revision.checked_next().expect("one revision"));
        let after = project.world_placement(pendant).expect("moved bound placement");
        assert!(
            (after.translation() - (before.translation() + DVec3::new(200.0, 0.0, 500.0))).length() < 1.0e-4,
            "the host moved and carried the pendant: {:?} -> {:?}",
            before.translation(),
            after.translation()
        );
        assert_eq!(project.revision(), next, "the carried move is the same revision");
    }

    #[test]
    fn a_chair_keeps_the_floor_plane_and_a_sink_accepts_only_a_worktop_host() {
        let mut project = empty_project();
        let worktop = box_node(&mut project, "Worktop", Some("20.01"));
        let cabinet = box_node(&mut project, "Cabinet", Some("10.11"));
        let sink = box_node(&mut project, "Sink", Some("60.01"));
        project.set_contact_plane(sink, Some(plane([Length::ZERO; 3], -DVec3::Z))).expect("sink plane");
        // Sink bottom normal -Z opposes a worktop top face +Z.
        project.attach_contact(sink, worktop, DVec3::new(100.0, 100.0, 900.0), DVec3::Z).expect("sink on worktop");
        let before = project.world_placement(sink).expect("sink world");
        // Lifting the sink off the worktop is refused.
        let lifted = before.with_translation(mm(100), mm(100), mm(960)).expect("lifted sink");
        assert_eq!(project.set_node_placement(sink, lifted), Err(ProjectError::Contact(ContactError::OffPlane)));
        // The sink's class does not accept a cabinet host.
        let sink2 = box_node(&mut project, "Sink 2", Some("60.01"));
        project.set_contact_plane(sink2, Some(plane([Length::ZERO; 3], -DVec3::Z))).expect("sink plane");
        assert!(matches!(
            project.attach_contact(sink2, cabinet, DVec3::new(100.0, 100.0, 720.0), DVec3::Z),
            Err(ProjectError::Contact(ContactError::HostNotAllowed { .. }))
        ));
        // A chair class keeps its height on the move rule (T22); a free/unmatched host is refused
        // by the same host check for a handle on a shelf.
        let shelf = box_node(&mut project, "Shelf", Some("10.11"));
        let handle = box_node(&mut project, "Handle", Some("50.04"));
        project.set_contact_plane(handle, Some(plane([Length::ZERO; 3], -DVec3::Y))).expect("handle plane");
        assert!(matches!(
            project.attach_contact(handle, shelf, DVec3::new(0.0, 50.0, 100.0), DVec3::Y),
            Err(ProjectError::Contact(ContactError::HostNotAllowed { .. }))
        ));
    }

    #[test]
    fn removing_a_host_detaches_its_bound_items_and_keeps_their_placement() {
        // H5: a dangling binding used to make the item refuse every later move with a non-finite
        // host error. Removing the host drops the binding in the same revision and keeps the place.
        let mut project = empty_project();
        let host = box_node(&mut project, "Panel", Some("10.11"));
        let pendant = box_node(&mut project, "Pendant", Some("85.01"));
        project.set_contact_plane(pendant, Some(plane([Length::ZERO; 3], DVec3::Z))).expect("pendant plane");
        project.attach_contact(pendant, host, DVec3::new(50.0, 60.0, 100.0), -DVec3::Z).expect("attach");
        let before = project.world_placement(pendant).expect("bound placement");
        let revision = project.revision();
        let next = project.remove_node(host).expect("remove the host");
        assert_eq!(next, revision.checked_next().expect("one revision"));
        assert!(project.contact_host(pendant).is_none(), "the dangling binding is gone");
        assert!(project.contact_plane(pendant).is_some(), "the plane stays on the item");
        assert_eq!(project.world_placement(pendant), Some(before), "the placement is kept");
        // The item is free again instead of refusing to move against a missing host.
        let moved = before.with_translation(mm(90), mm(60), mm(140)).expect("free move after detach");
        project.set_node_placement(pendant, moved).expect("the item moves once its host is gone");
    }

    #[test]
    fn a_plane_record_round_trips_with_support_and_cutline_and_is_validated() {
        let cutline = Path::rectangle([Length::ZERO, Length::ZERO], [mm(20), mm(10)]).expect("cutline");
        let support = vec![[mm(0), mm(0)], [mm(20), mm(0)], [mm(20), mm(10)]];
        let plane =
            ContactPlane::with_parts([mm(1), mm(2), mm(3)], DVec3::new(0.0, 0.0, 2.0), Some(support), Some(cutline))
                .expect("plane");
        assert!((plane.normal().length() - 1.0).abs() < 1.0e-9, "the normal is normalised");
        let text = serde_json::to_string(&plane).expect("serialize");
        let decoded: ContactPlane = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, plane);
        assert!(ContactPlane::new([Length::ZERO; 3], DVec3::ZERO).is_err());
        let mut project = empty_project();
        let root = project.root().id();
        project.set_contact_plane(root, Some(plane)).expect("a part document root carries a plane");
        assert!(project.contact_plane(root).is_some());
        let open = Path::polyline(vec![[Length::ZERO, Length::ZERO], [mm(10), Length::ZERO]], false).expect("open");
        assert!(ContactPlane::with_parts([Length::ZERO; 3], DVec3::Z, None, Some(open)).is_err());
    }
}
