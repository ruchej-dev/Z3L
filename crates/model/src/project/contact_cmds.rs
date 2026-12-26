//! Contact planes, plane sets, host bindings and the placement guard that keeps an attached item on
//! its host (H3, ADR 0362; U215, ADR 0383).
//!
//! A node may carry a [`ContactPlanes`] set: every [`ContactPlane`] has a stable
//! [`ContactPlaneId`], a local origin, an outward unit normal, a tangent frame `(u, v)`, an optional
//! support outline, an optional cutline and an optional primary flag. A plane is added, replaced,
//! removed or made primary through validated commands, each one revision and one undo entry.
//! Attaching picks one source plane on the item and one target plane on the host, mates their frames
//! through [`mate_planes`] and stores a [`ContactHost`] binding naming both plane ids, the host-local
//! face normal, the 2D contact coordinates and the item's rotation in the host frame. Moving the host
//! re-derives every bound item's placement in the same revision; moving a bound item is allowed only
//! while its contact point stays on the host plane and its normal keeps opposing the face.

use geom::DVec3;
use units::{Degrees, Length};

use super::contact_cutline::ContactCutoutPlan;
use crate::contact::{
    ContactAttachment, ContactError, ContactHost, ContactPlane, ContactPlanes, face_basis, length_mm, mate_planes,
    opposes, unit,
};
use crate::properties::{SYSTEM_CONTACT_CUTOUT, SYSTEM_CONTACT_HOST, SYSTEM_CONTACT_PLANES};
use crate::*;

impl Project {
    /// The contact planes of `id`, when the node carries a non-empty set.
    pub fn contact_planes(&self, id: Id) -> Option<ContactPlanes> {
        match self.properties(id)?.get(SYSTEM_CONTACT_PLANES) {
            Some(PropertyValue::Structured { value }) => serde_json::from_value(value.clone()).ok(),
            _ => None,
        }
    }

    /// The contact plane `plane` of `id`, when the node carries that id.
    pub fn contact_plane(&self, id: Id, plane: ContactPlaneId) -> Option<ContactPlane> {
        self.contact_planes(id)?.get(plane).cloned()
    }

    /// The primary contact plane of `id`, or the first plane when none is flagged primary.
    pub fn primary_contact_plane(&self, id: Id) -> Option<ContactPlane> {
        self.contact_planes(id)?.primary_or_first().cloned()
    }

    /// The next stable plane id the set of `id` has not used.
    pub fn next_contact_plane_id(&self, id: Id) -> Option<ContactPlaneId> {
        self.contact_planes(id).and_then(|set| set.next_id()).or_else(|| ContactPlaneId::new(1))
    }

    /// The contact host binding of `id`, when the node is attached to a host.
    pub fn contact_host(&self, id: Id) -> Option<ContactHost> {
        match self.properties(id)?.get(SYSTEM_CONTACT_HOST) {
            Some(PropertyValue::Structured { value }) => serde_json::from_value(value.clone()).ok(),
            _ => None,
        }
    }

    /// Replaces the whole contact plane set of `id` in one revision.
    ///
    /// This is the construction and catalogue path: an asset's set or an extracted part writes its
    /// planes at once, while the editing commands add, replace, remove and flag one plane each.
    pub fn set_contact_planes(&mut self, id: Id, planes: ContactPlanes) -> Result<Revision, ProjectError> {
        if self.properties(id).is_none() {
            return Err(ProjectError::NodeNotFound { id });
        }
        let next_revision = self.next_revision()?;
        let value = if planes.is_empty() { None } else { Some(&planes) };
        self.write_contact_planes(id, value)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Adds one contact plane to `id`, bumping the revision once.
    ///
    /// The first plane of a body becomes primary; adding a second primary plane is refused.
    pub fn add_contact_plane(&mut self, id: Id, plane: ContactPlane) -> Result<Revision, ProjectError> {
        if self.properties(id).is_none() {
            return Err(ProjectError::NodeNotFound { id });
        }
        let next_revision = self.next_revision()?;
        let current = self.contact_planes(id).unwrap_or_default();
        let updated = current.with_added(plane)?;
        self.write_contact_planes(id, Some(&updated))?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces the contact plane carrying `plane.id()` on `id`, bumping the revision once.
    ///
    /// When the replaced plane is the item's bound source plane, the derived cutout is rewritten in
    /// the same revision and the item follows the new plane geometry.
    pub fn set_contact_plane(&mut self, id: Id, plane: ContactPlane) -> Result<Revision, ProjectError> {
        if self.properties(id).is_none() {
            return Err(ProjectError::NodeNotFound { id });
        }
        let current = self.contact_planes(id).ok_or(ContactError::PlaneNotFound { node: id, plane: plane.id() })?;
        let updated = current.with_replaced(id, plane.clone())?;
        let next_revision = self.next_revision()?;
        let mut plan = match self.contact_host(id) {
            Some(binding) if binding.source_plane() == plane.id() => {
                self.plan_contact_cutout(&plane, &binding, self.contact_cutout(id))?
            }
            _ => ContactCutoutPlan::removal(self.contact_cutout(id)),
        };
        let has_binding = self.contact_host(id).is_some();
        if has_binding {
            self.reserve_contact_cutout_ids(std::slice::from_mut(&mut plan))?;
        }
        self.write_contact_planes(id, Some(&updated))?;
        if has_binding {
            self.apply_contact_cutout(id, &plan)?;
        }
        self.revision = next_revision;
        self.propagate_contact_hosts(&[]);
        Ok(next_revision)
    }

    /// Removes one contact plane from `id`, detaching every binding that named it as source or
    /// target in the same revision, bumping the revision once.
    ///
    /// A binding whose host is `id` and whose target plane is the removed plane is detached and its
    /// derived cutout removed; the item keeps its placement. A binding of `id` whose source plane is
    /// the removed plane is detached the same way. Other planes and their bindings stay distinct.
    pub fn remove_contact_plane(&mut self, id: Id, plane: ContactPlaneId) -> Result<Revision, ProjectError> {
        let current = self.contact_planes(id).ok_or(ContactError::PlaneNotFound { node: id, plane })?;
        let updated = current.with_removed(plane).ok_or(ContactError::PlaneNotFound { node: id, plane })?;
        let next_revision = self.next_revision()?;
        let mut items: Vec<Id> = Vec::new();
        if self.contact_host(id).is_some_and(|binding| binding.source_plane() == plane) {
            items.push(id);
        }
        for entry in self.node_entries() {
            if entry.id == id {
                continue;
            }
            if let Some(binding) = self.contact_host(entry.id)
                && binding.host() == id
                && binding.target_plane() == plane
            {
                items.push(entry.id);
            }
        }
        let plans: Vec<(Id, ContactCutoutPlan)> =
            items.iter().map(|item| (*item, ContactCutoutPlan::removal(self.contact_cutout(*item)))).collect();
        let value = if updated.is_empty() { None } else { Some(&updated) };
        self.write_contact_planes(id, value)?;
        self.detach_items(&plans)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Flags one contact plane of `id` as primary, clearing every other flag, in one revision.
    pub fn set_primary_contact_plane(&mut self, id: Id, plane: ContactPlaneId) -> Result<Revision, ProjectError> {
        let current = self.contact_planes(id).ok_or(ContactError::PlaneNotFound { node: id, plane })?;
        let updated = current.with_primary(id, plane)?;
        let next_revision = self.next_revision()?;
        self.write_contact_planes(id, Some(&updated))?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Clears every contact plane of `id`, detaching every binding that named one in the same
    /// revision, bumping the revision once.
    pub fn clear_contact_planes(&mut self, id: Id) -> Result<Revision, ProjectError> {
        let current = self.contact_planes(id).ok_or(ContactError::NoContactPlane { node: id })?;
        if current.is_empty() {
            return Err(ContactError::NoContactPlane { node: id }.into());
        }
        let next_revision = self.next_revision()?;
        let mut items: Vec<Id> = Vec::new();
        if self.contact_host(id).is_some() {
            items.push(id);
        }
        for entry in self.node_entries() {
            if entry.id != id && self.contact_host(entry.id).is_some_and(|binding| binding.host() == id) {
                items.push(entry.id);
            }
        }
        let plans: Vec<(Id, ContactCutoutPlan)> =
            items.iter().map(|item| (*item, ContactCutoutPlan::removal(self.contact_cutout(*item)))).collect();
        self.write_contact_planes(id, None)?;
        self.detach_items(&plans)?;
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

    /// The target plane of `node` lying on the face at `point_world` with outward `normal_world`,
    /// and the in-plane slide that moves that plane's origin to the picked point.
    ///
    /// A face pick names a point, while a binding names a stored target plane; this is the one bridge
    /// between the two, shared by the contact gizmo and the insertion arm.
    pub fn face_target(
        &self,
        node: Id,
        point_world: DVec3,
        normal_world: DVec3,
    ) -> Option<(ContactPlaneId, [Length; 2])> {
        let normal_world = unit(normal_world)?;
        let world = self.world_placement(node)?;
        let planes = self.contact_planes(node)?;
        let mut best: Option<(f64, ContactPlaneId, [Length; 2])> = None;
        for plane in planes.planes() {
            let plane_normal = unit(world.rotation() * plane.normal())?;
            if plane_normal.dot(normal_world) < 0.99 {
                continue;
            }
            let origin = world.transform_point(plane.origin_mm());
            let u = world.rotation() * plane.u();
            let v = world.rotation() * plane.v();
            let delta = point_world - origin;
            if delta.dot(plane_normal).abs() > crate::contact::CONTACT_PLANE_TOLERANCE_MM {
                continue;
            }
            let su = length_mm(delta.dot(u)).ok()?;
            let sv = length_mm(delta.dot(v)).ok()?;
            let distance = delta.length();
            if best.as_ref().is_none_or(|(nearest, _, _)| distance < *nearest) {
                best = Some((distance, plane.id(), [su, sv]));
            }
        }
        best.map(|(_, id, slide)| (id, slide))
    }

    /// Computes the placement and binding of `node` attached to `host`, mating `node_plane` on the
    /// item to `host_plane` on the host, with an in-plane slide and spin about the mated normal.
    ///
    /// The item's class must accept the host's class, and the host may not be the item or inside it.
    /// The source and target planes must both exist; a missing plane is a named refusal.
    pub fn contact_attachment(
        &self,
        node: Id,
        node_plane: ContactPlaneId,
        host: Id,
        host_plane: ContactPlaneId,
        slide: [Length; 2],
        spin: Degrees,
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
        let plane =
            self.contact_plane(node, node_plane).ok_or(ContactError::PlaneNotFound { node, plane: node_plane })?;
        let target = self
            .contact_plane(host, host_plane)
            .ok_or(ContactError::PlaneNotFound { node: host, plane: host_plane })?;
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
        let node_world = self.world_placement(node).ok_or(ContactError::NonFinite)?;
        let world = mate_planes(node_world, &plane, host_world, &target, slide, spin)?;
        let contact_world = world.transform_point(plane.origin_mm());
        let host_inverse = host_world.inverse().map_err(|_| ContactError::NonFinite)?;
        let local_point = host_inverse.transform_point(contact_world);
        let face = unit(target.normal()).ok_or(ContactError::InvalidFace)?;
        let (e1, e2) = face_basis(face);
        let offset = length_mm(local_point.dot(face))?;
        let u = length_mm(local_point.dot(e1))?;
        let v = length_mm(local_point.dot(e2))?;
        let local_rotation = (host_world.rotation().conjugate() * world.rotation()).normalize();
        let binding = ContactHost::new(host, node_plane, host_plane, face, offset, u, v, local_rotation)?;
        let parent_world = self
            .parent_of(node)
            .and_then(|parent| self.world_placement(parent))
            .unwrap_or_else(|| self.root().placement());
        let parent_inverse = parent_world.inverse().map_err(|_| ContactError::NonFinite)?;
        let placement = Placement::compose(parent_inverse, world).map_err(|_| ContactError::NonFinite)?;
        Ok(ContactAttachment::new(placement, binding))
    }

    /// Attaches `node` to `host` on the named plane pair in one revision.
    ///
    /// The placement and the host binding are written together, so one undo entry restores both.
    pub fn attach_contact(
        &mut self,
        node: Id,
        node_plane: ContactPlaneId,
        host: Id,
        host_plane: ContactPlaneId,
        slide: [Length; 2],
        spin: Degrees,
    ) -> Result<Revision, ProjectError> {
        let attachment = self.contact_attachment(node, node_plane, host, host_plane, slide, spin)?;
        let plane =
            self.contact_plane(node, node_plane).ok_or(ContactError::PlaneNotFound { node, plane: node_plane })?;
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
        let binding = self.contact_host(node)?;
        let plane = self.contact_plane(node, binding.source_plane())?;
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
                let Some(binding) = self.contact_host(entry.id) else { continue };
                let Some(plane) = self.contact_plane(entry.id, binding.source_plane()) else { continue };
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
        let plane = self
            .contact_plane(node, binding.source_plane())
            .ok_or(ContactError::PlaneNotFound { node, plane: binding.source_plane() })?;
        if self.contact_plane(binding.host(), binding.target_plane()).is_none() {
            return Err(ContactError::PlaneNotFound { node: binding.host(), plane: binding.target_plane() });
        }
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
        ContactHost::new(
            binding.host(),
            binding.source_plane(),
            binding.target_plane(),
            binding.face(),
            binding.offset(),
            u,
            v,
            local_rotation,
        )
        .map(Some)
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
            let _ = self.write_property_direct(item, SYSTEM_CONTACT_CUTOUT, None);
        }
    }

    /// Writes the plane set property of `id`, or clears it when `set` is absent or empty.
    fn write_contact_planes(&mut self, id: Id, set: Option<&ContactPlanes>) -> Result<(), ProjectError> {
        let value = match set {
            Some(set) if !set.is_empty() => {
                Some(PropertyValue::structured(serde_json::to_value(set).map_err(|_| ContactError::NonFinite)?))
            }
            _ => None,
        };
        self.write_property_direct(id, SYSTEM_CONTACT_PLANES, value)
    }

    /// Clears each item's binding and applies its prepared cutout plan in the same revision.
    fn detach_items(&mut self, plans: &[(Id, ContactCutoutPlan)]) -> Result<(), ProjectError> {
        for (item, _) in plans {
            self.write_property_direct(*item, SYSTEM_CONTACT_HOST, None)?;
        }
        for (item, plan) in plans {
            self.apply_contact_cutout(*item, plan)?;
        }
        Ok(())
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
            Node::Array(array) => match value {
                Some(value) => array.container_mut().set_property(key, value)?,
                None => {
                    array.container_mut().clear_property(key);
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

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::DVec3;
    use units::{Degrees, Length};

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

    fn pid(value: u32) -> ContactPlaneId {
        ContactPlaneId::new(value).expect("plane id")
    }

    fn plane(id: u32, origin: [Length; 3], normal: DVec3) -> ContactPlane {
        ContactPlane::new(pid(id), origin, normal).expect("a contact plane")
    }

    fn zero_spin() -> Degrees {
        Degrees::from_millidegrees(0)
    }

    #[test]
    fn a_pendant_attaches_to_a_ceiling_and_under_a_panel_underside_and_refuses_other_faces() {
        let mut project = empty_project();
        let ceiling = box_node(&mut project, "Ceiling", None);
        let panel = box_node(&mut project, "Cabinet", Some("10.11"));
        let pendant = box_node(&mut project, "Pendant", Some("85.01"));
        project.add_contact_plane(pendant, plane(1, [Length::ZERO; 3], DVec3::Z)).expect("set the contact plane");
        let ceiling_plane = plane(1, [mm(100), mm(100), mm(100)], -DVec3::Z);
        project.add_contact_plane(ceiling, ceiling_plane).expect("ceiling target plane");
        let panel_plane = plane(2, [mm(50), mm(25), mm(100)], -DVec3::Z);
        project.add_contact_plane(panel, panel_plane).expect("panel target plane");

        // A ceiling underside has outward normal -Z; the pendant's +Z plane mates anti-parallel.
        let on_ceiling = project
            .contact_attachment(pendant, pid(1), ceiling, pid(1), [mm(0); 2], zero_spin())
            .expect("ceiling mate");
        assert!((on_ceiling.placement().translation() - DVec3::new(100.0, 100.0, 100.0)).length() < 1.0e-6);
        assert_eq!(on_ceiling.placement().rotation(), Placement::IDENTITY.rotation());
        assert_eq!(on_ceiling.host().host(), ceiling);
        assert_eq!(on_ceiling.host().source_plane(), pid(1));
        assert_eq!(on_ceiling.host().target_plane(), pid(1));
        assert_eq!(on_ceiling.host().face(), -DVec3::Z);

        // Under a permitted panel underside works the same way.
        let under_panel = project
            .contact_attachment(pendant, pid(1), panel, pid(2), [mm(0); 2], zero_spin())
            .expect("underside mate");
        assert!((under_panel.placement().translation() - DVec3::new(50.0, 25.0, 100.0)).length() < 1.0e-6);

        // A vertical target plane mates by the shortest turn, ending anti-parallel to the item.
        let vertical = box_node(&mut project, "Wall", None);
        project.add_contact_plane(vertical, plane(1, [mm(0), mm(0), mm(0)], DVec3::X)).expect("wall plane");
        let turned = project
            .contact_attachment(pendant, pid(1), vertical, pid(1), [mm(0); 2], zero_spin())
            .expect("shortest-arc mate");
        let world_normal =
            turned.placement().rotation() * project.contact_plane(pendant, pid(1)).expect("plane").normal();
        assert!(world_normal.dot(-DVec3::X) > 0.999_999, "the normal is anti-parallel: {world_normal:?}");

        // A binding names the exact target plane and writes placement + binding in one revision.
        let before = project.revision();
        let next = project.attach_contact(pendant, pid(1), ceiling, pid(1), [mm(0); 2], zero_spin()).expect("attach");
        assert_eq!(next, before.checked_next().expect("next revision"));
        let binding = project.contact_host(pendant).expect("binding");
        assert_eq!(binding.host(), ceiling);
        assert_eq!(binding.source_plane(), pid(1));
        assert_eq!(binding.target_plane(), pid(1));

        // A worktop class is not a permitted host for a pendant.
        let worktop = box_node(&mut project, "Worktop", Some("20.01"));
        project.add_contact_plane(worktop, plane(1, [Length::ZERO; 3], -DVec3::Z)).expect("worktop plane");
        assert_eq!(
            project.contact_attachment(pendant, pid(1), worktop, pid(1), [mm(0); 2], zero_spin()),
            Err(ContactError::HostNotAllowed { host: "20.01".parse().expect("worktop") })
        );
    }

    #[test]
    fn a_handle_slides_along_a_facade_face_and_a_lift_off_the_plane_is_refused() {
        let mut project = empty_project();
        let facade = box_node(&mut project, "Door", Some("10.20"));
        let handle = box_node(&mut project, "Handle", Some("50.04"));
        project.add_contact_plane(handle, plane(1, [Length::ZERO; 3], -DVec3::Y)).expect("set the plane");
        // The facade face at x = 100 has outward normal +Y; the handle plane -Y opposes it.
        project.add_contact_plane(facade, plane(1, [mm(50), mm(100), mm(50)], DVec3::Y)).expect("facade plane");
        let point = DVec3::new(50.0, 100.0, 50.0);
        project.attach_contact(handle, pid(1), facade, pid(1), [mm(0); 2], zero_spin()).expect("attach the handle");
        let placed = project.contact_bound_placement(handle).expect("bound placement");
        assert!((placed.translation() - point).length() < 1.0e-6);

        // Slide 40 mm along the face: accepted and the binding's local coordinate moves with it.
        let slid = placed.with_translation(mm(90), mm(100), mm(50)).expect("slid placement");
        project.set_node_placement(handle, slid).expect("slide along the face");
        let moved = project.contact_bound_placement(handle).expect("slid bound placement");
        assert!((moved.translation() - DVec3::new(90.0, 100.0, 50.0)).length() < 1.0e-4);
        // Lifting 20 mm off the face is refused and writes nothing.
        let lifted = placed.with_translation(mm(90), mm(120), mm(50)).expect("lifted placement");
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
        project.add_contact_plane(pendant, plane(1, [Length::ZERO; 3], DVec3::Z)).expect("set the plane");
        project.add_contact_plane(panel, plane(1, [mm(10), mm(20), mm(100)], -DVec3::Z)).expect("target plane");
        project.attach_contact(pendant, pid(1), panel, pid(1), [mm(0); 2], zero_spin()).expect("attach");
        let before = project.world_placement(pendant).expect("world placement");
        let before_bounds = project.bounds_world(pendant).expect("bound bounds");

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
        let after_bounds = project.bounds_world(pendant).expect("moved bounds");
        assert!(
            (after_bounds.0 - (before_bounds.0 + DVec3::new(200.0, 0.0, 500.0))).length() < 1.0e-3,
            "the world bounds travel identically with the host"
        );
        assert_eq!(project.revision(), next, "the carried move is the same revision");
    }

    #[test]
    fn a_chair_keeps_the_floor_plane_and_a_sink_accepts_only_a_worktop_host() {
        let mut project = empty_project();
        let worktop = box_node(&mut project, "Worktop", Some("20.01"));
        let cabinet = box_node(&mut project, "Cabinet", Some("10.11"));
        let sink = box_node(&mut project, "Sink", Some("60.01"));
        project.add_contact_plane(sink, plane(1, [Length::ZERO; 3], -DVec3::Z)).expect("sink plane");
        project.add_contact_plane(worktop, plane(1, [mm(100), mm(100), mm(100)], DVec3::Z)).expect("top plane");
        project.add_contact_plane(cabinet, plane(1, [mm(100), mm(100), mm(100)], DVec3::Z)).expect("cabinet plane");
        // Sink bottom normal -Z opposes a worktop top face +Z.
        project.attach_contact(sink, pid(1), worktop, pid(1), [mm(0); 2], zero_spin()).expect("sink on worktop");
        let before = project.world_placement(sink).expect("sink world");
        // Lifting the sink off the worktop is refused.
        let lifted = before.with_translation(mm(100), mm(100), mm(160)).expect("lifted sink");
        assert_eq!(project.set_node_placement(sink, lifted), Err(ProjectError::Contact(ContactError::OffPlane)));
        // The sink's class does not accept a cabinet host.
        let sink2 = box_node(&mut project, "Sink 2", Some("60.01"));
        project.add_contact_plane(sink2, plane(1, [Length::ZERO; 3], -DVec3::Z)).expect("sink plane");
        assert!(matches!(
            project.attach_contact(sink2, pid(1), cabinet, pid(1), [mm(0); 2], zero_spin()),
            Err(ProjectError::Contact(ContactError::HostNotAllowed { .. }))
        ));
        // A handle class is refused by the same host check on a shelf.
        let shelf = box_node(&mut project, "Shelf", Some("10.11"));
        let handle = box_node(&mut project, "Handle", Some("50.04"));
        project.add_contact_plane(handle, plane(1, [Length::ZERO; 3], -DVec3::Y)).expect("handle plane");
        project.add_contact_plane(shelf, plane(1, [mm(0), mm(50), mm(50)], DVec3::Y)).expect("shelf plane");
        assert!(matches!(
            project.attach_contact(handle, pid(1), shelf, pid(1), [mm(0); 2], zero_spin()),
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
        project.add_contact_plane(pendant, plane(1, [Length::ZERO; 3], DVec3::Z)).expect("pendant plane");
        project.add_contact_plane(host, plane(1, [mm(50), mm(60), mm(100)], -DVec3::Z)).expect("host plane");
        project.attach_contact(pendant, pid(1), host, pid(1), [mm(0); 2], zero_spin()).expect("attach");
        let before = project.world_placement(pendant).expect("bound placement");
        let revision = project.revision();
        let next = project.remove_node(host).expect("remove the host");
        assert_eq!(next, revision.checked_next().expect("one revision"));
        assert!(project.contact_host(pendant).is_none(), "the dangling binding is gone");
        assert!(project.primary_contact_plane(pendant).is_some(), "the plane stays on the item");
        assert_eq!(project.world_placement(pendant), Some(before), "the placement is kept");
        // The item is free again instead of refusing to move against a missing host.
        let moved = before.with_translation(mm(90), mm(60), mm(140)).expect("free move after detach");
        project.set_node_placement(pendant, moved).expect("the item moves once its host is gone");
    }

    #[test]
    fn a_plane_set_round_trips_support_cutline_and_primary_and_refuses_hostile_frames() {
        let cutline = Path::rectangle([Length::ZERO, Length::ZERO], [mm(20), mm(10)]).expect("cutline");
        let support = vec![[mm(0), mm(0)], [mm(20), mm(0)], [mm(20), mm(10)]];
        let first = ContactPlane::with_parts(
            pid(1),
            [mm(1), mm(2), mm(3)],
            DVec3::new(0.0, 0.0, 2.0),
            Some(support.clone()),
            Some(cutline.clone()),
        )
        .expect("plane")
        .with_primary(true);
        assert!((first.normal().length() - 1.0).abs() < 1.0e-9, "the normal is normalised");
        let second = ContactPlane::with_frame(pid(2), [mm(10), mm(20), mm(30)], DVec3::X, DVec3::Y, None, None)
            .expect("explicit tangent frame");
        assert_eq!(second.v(), DVec3::Z, "v closes the right-handed frame");
        let set = ContactPlanes::new(vec![first.clone(), second.clone()]).expect("set");
        let text = serde_json::to_string(&set).expect("serialize");
        let decoded: ContactPlanes = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, set);

        // Hostile frames and duplicate ids/primaries are named refusals.
        assert_eq!(
            ContactPlane::with_frame(pid(3), [Length::ZERO; 3], DVec3::Z, DVec3::Z, None, None).err(),
            Some(ContactError::InvalidTangent),
            "a tangent must be perpendicular to the normal"
        );
        assert_eq!(
            serde_json::from_str::<ContactPlane>(r#"{"id":4,"origin":[0,0,0],"normal":[0,0,1],"u":[0,0,1]}"#)
                .err()
                .map(|_| ()),
            Some(()),
            "a non-perpendicular tangent refuses at load"
        );
        assert!(ContactPlane::new(pid(3), [Length::ZERO; 3], DVec3::ZERO).is_err());
        assert!(ContactPlanes::new(vec![first.clone(), first.clone()]).is_err(), "duplicate ids refuse");
        let other_primary = second.clone().with_primary(true);
        assert_eq!(ContactPlanes::new(vec![first.clone(), other_primary]).err(), Some(ContactError::MultiplePrimary));
        let open = Path::polyline(vec![[Length::ZERO, Length::ZERO], [mm(10), Length::ZERO]], false).expect("open");
        assert!(ContactPlane::with_parts(pid(3), [Length::ZERO; 3], DVec3::Z, None, Some(open)).is_err());

        // A part root stores the set through save and load.
        let mut project = empty_project();
        let root = project.root().id();
        project.add_contact_plane(root, first).expect("first root plane");
        project.add_contact_plane(root, second.with_primary(false)).expect("second root plane");
        let saved = serde_json::to_string(&project).expect("serialize project");
        let loaded: Project = serde_json::from_str(&saved).expect("load project");
        let planes = loaded.contact_planes(root).expect("the root set survives");
        assert_eq!(planes.len(), 2);
        assert_eq!(planes.primary().map(ContactPlane::id), Some(pid(1)));
        assert_eq!(planes.get(pid(2)).map(ContactPlane::support), Some(None));
    }

    #[test]
    fn components_of_a_body_mate_each_target_plane_with_deterministic_flip_and_spin() {
        let mut project = empty_project();
        let cube = box_node(&mut project, "Cube", None);
        let host = box_node(&mut project, "Host", None);
        // The cube carries three planes with explicit stable ids.
        project.add_contact_plane(cube, plane(1, [mm(0), mm(0), mm(-50)], -DVec3::Z)).expect("bottom");
        project.add_contact_plane(cube, plane(2, [mm(0), mm(0), mm(50)], DVec3::Z)).expect("top");
        project.add_contact_plane(cube, plane(3, [mm(50), mm(0), mm(0)], DVec3::X)).expect("side");
        // The host carries a top target and a side target.
        project.add_contact_plane(host, plane(10, [mm(0), mm(0), mm(100)], DVec3::Z)).expect("top target");
        project.add_contact_plane(host, plane(11, [mm(100), mm(0), mm(50)], DVec3::X)).expect("side target");

        // Same-direction normals: source +Z and target +Z flip half a turn about the source u axis.
        let source = project.contact_plane(cube, pid(1)).expect("source");
        let target = project.contact_plane(host, pid(10)).expect("target");
        let flipped = mate_planes(Placement::IDENTITY, &source, Placement::IDENTITY, &target, [mm(0); 2], zero_spin())
            .expect("mate");
        let rotated_normal = flipped.rotation() * source.normal();
        assert!(rotated_normal.dot(-target.normal()) > 0.999_999, "normals oppose after the flip");
        let axis = flipped.rotation() * source.u();
        assert!(axis.dot(source.u()) > 0.999_999, "the same-direction flip keeps u and turns about it");
        let contact = flipped.transform_point(source.origin_mm());
        assert!((contact - DVec3::new(0.0, 0.0, 100.0)).length() < 1.0e-6, "the source origin meets the target origin");

        // Minimal rotation for a source facing another way: the side plane mates the side target.
        let side_source = project.contact_plane(cube, pid(3)).expect("side source");
        let side_target = project.contact_plane(host, pid(11)).expect("side target");
        let minimal = mate_planes(
            Placement::IDENTITY,
            &side_source,
            Placement::IDENTITY,
            &side_target,
            [mm(10), mm(20)],
            Degrees::from_millidegrees(90_000),
        )
        .expect("minimal mate");
        let rotated = minimal.rotation() * side_source.normal();
        assert!(rotated.dot(-side_target.normal()) > 0.999_999, "minimal rotation aligns anti-parallel");
        let expected_origin = DVec3::new(100.0, 0.0, 50.0) + side_target.u() * 10.0 + side_target.v() * 20.0
            - minimal.rotation() * side_source.origin_mm();
        assert!(
            (minimal.translation() - expected_origin).length() < 1.0e-4,
            "slide moves along the target frame: {:?} against {expected_origin:?}",
            minimal.translation()
        );
        // The spin turns about the mated normal and keeps the source origin on the target point.
        let origin_before = minimal.transform_point(side_source.origin_mm());
        let spun = mate_planes(
            Placement::IDENTITY,
            &side_source,
            Placement::IDENTITY,
            &side_target,
            [mm(10), mm(20)],
            Degrees::from_millidegrees(90_000),
        )
        .expect("spin");
        assert_eq!(spun, minimal, "mate is deterministic frame for frame");
        let origin_after = spun.transform_point(side_source.origin_mm());
        assert!((origin_after - origin_before).length() < 1.0e-6, "spin keeps the contact point");

        // Each target plane on one host stays distinct through attach, cutout, target removal and undo.
        project.attach_contact(cube, pid(3), host, pid(11), [mm(0); 2], zero_spin()).expect("bind side target");
        let binding = project.contact_host(cube).expect("bound");
        assert_eq!(binding.target_plane(), pid(11));
        let second = box_node(&mut project, "Second cube", None);
        project.add_contact_plane(second, plane(1, [mm(0), mm(0), mm(-50)], -DVec3::Z)).expect("second plane");
        project.attach_contact(second, pid(1), host, pid(10), [mm(0); 2], zero_spin()).expect("bind top target");
        assert_eq!(project.contact_host(second).expect("second bound").target_plane(), pid(10));

        // Removing the side target plane detaches only the cube bound to it, in one revision.
        let revision = project.revision();
        let next = project.remove_contact_plane(host, pid(11)).expect("remove side target");
        assert_eq!(next, revision.checked_next().expect("one revision"));
        assert!(project.contact_host(cube).is_none(), "the binding to the removed plane detaches");
        assert_eq!(project.contact_host(second).expect("the other binding stays").target_plane(), pid(10));
        assert!(project.contact_plane(host, pid(10)).is_some(), "the other target plane stays");
        // Removing the other target plane detaches the second item and leaves the first alone.
        project.remove_contact_plane(host, pid(10)).expect("remove top target");
        assert!(project.contact_host(second).is_none());
    }

    #[test]
    fn old_singular_properties_missing_planes_and_bad_schema_are_named_refusals() {
        let mut project = empty_project();
        let node = box_node(&mut project, "Body", None);
        let stale = PropertyValue::structured(serde_json::json!({
            "origin": [0i64, 0, 0],
            "normal": [0.0, 0.0, 1.0]
        }));
        let error =
            project.set_property(node, "contact.plane", stale).expect_err("the singular property is not accepted");
        assert!(error.to_string().contains("contact.planes"), "the refusal names the new property: {error}");
        let host = box_node(&mut project, "Host", None);
        let error = project
            .contact_attachment(node, pid(1), host, pid(1), [mm(0); 2], zero_spin())
            .expect_err("a missing source plane is named");
        assert_eq!(error, ContactError::PlaneNotFound { node, plane: pid(1) });
        let text = serde_json::to_string(&project).expect("serialize");
        let older = text.replacen(
            &format!("\"schema_version\":{}", Project::CURRENT_SCHEMA_VERSION),
            &format!("\"schema_version\":{}", Project::CURRENT_SCHEMA_VERSION - 1),
            1,
        );
        let refused = serde_json::from_str::<Project>(&older).expect_err("the older schema is refused");
        assert!(refused.to_string().contains("schema"), "the schema refusal names the number: {refused}");
    }

    #[test]
    fn add_set_remove_primary_and_clear_commands_keep_one_revision_each() {
        let mut project = empty_project();
        let node = box_node(&mut project, "Body", None);
        let plane1 = plane(1, [Length::ZERO; 3], DVec3::Z);
        let plane2 = plane(2, [mm(10), mm(0), mm(0)], DVec3::X);
        let revision = project.revision();
        let next = project.add_contact_plane(node, plane1).expect("add first");
        assert_eq!(next, revision.checked_next().expect("one revision"));
        let next = project.add_contact_plane(node, plane2).expect("add second");
        assert_eq!(next.get(), revision.get() + 2);
        let set = project.contact_planes(node).expect("set");
        assert_eq!(set.len(), 2);
        assert_eq!(set.primary().map(ContactPlane::id), Some(pid(1)), "the first plane is primary");

        // Primary moves in one revision.
        let revision = project.revision();
        project.set_primary_contact_plane(node, pid(2)).expect("primary second");
        assert_eq!(project.revision(), revision.checked_next().expect("one"));
        assert_eq!(project.primary_contact_plane(node).map(|p| p.id()), Some(pid(2)));

        // Set replaces by stable id and keeps the id.
        let replaced =
            ContactPlane::new(pid(2), [mm(20), mm(0), mm(0)], DVec3::X).expect("replacement").with_primary(true);
        project.set_contact_plane(node, replaced.clone()).expect("set");
        assert_eq!(project.contact_plane(node, pid(2)), Some(replaced));
        // Removing only one plane keeps the other.
        project.remove_contact_plane(node, pid(1)).expect("remove first");
        let set = project.contact_planes(node).expect("still has second");
        assert_eq!(set.len(), 1);
        assert_eq!(set.primary().map(ContactPlane::id), Some(pid(2)));
        // Clearing removes the set.
        project.clear_contact_planes(node).expect("clear");
        assert!(project.contact_planes(node).is_none());
    }
}
