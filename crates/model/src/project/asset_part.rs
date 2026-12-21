//! Extracting a standalone part document from a scene selection, and relinking instances (N45).
//!
//! An interior asset is one model at the world origin (ADR 0367): the workspace's library keeps one
//! part document per asset, and every scene instance of the asset names that one document. Saving a
//! selection therefore copies the selected nodes into a fresh part document whose root is the origin
//! and whose children are rebased so the selection's own bounds start at zero. The copy is a part
//! document under the same contract a catalogue record's part obeys: one root container, no camera,
//! no light, no active camera, and fresh ids with every internal reference remapped.
//!
//! Promoting an asset to a nomenclature item (or linking it to one) relinks the scene's instances
//! from the asset id to the catalogue item id in one revision, so the order package sees a bought
//! commodity where it saw an interior prop.

use std::collections::BTreeMap;

use geom::DVec3;

use crate::project::contact_cutline::strip_contact_cutout_links;
use crate::tree::{assign_new_ids, count_nodes, remap_references};
use crate::*;

impl Project {
    /// Builds a standalone part document from the selected nodes, placed at the origin.
    ///
    /// The selection is reduced to its top-most geometry nodes (the root, cameras and lights are not
    /// part of an asset), copied with fresh ids and rebased so the union of its world bounds has its
    /// minimum corner at the part root's origin. A selection without bounds is anchored at the first
    /// node's world translation. The caller sets the root's class and contact plane, and writes the
    /// bytes through the part-document contract.
    pub fn extract_part(&self, nodes: &[Id], name: &str) -> Result<Project, ProjectError> {
        let top: Vec<Id> = self
            .top_most_nodes(nodes)
            .into_iter()
            .filter(|id| {
                *id != self.root.id() && !matches!(self.node(*id), Some(Node::Camera(_) | Node::Light(_)) | None)
            })
            .collect();
        if top.is_empty() {
            return Err(ProjectError::NoNodes);
        }
        let worlds: Vec<(Id, Placement)> =
            top.iter().filter_map(|id| Some((*id, self.world_placement(*id)?))).collect();
        if worlds.len() != top.len() {
            return Err(ProjectError::NodeNotFound { id: top[0] });
        }
        // The anchor is the minimum corner of the selection's world bounds, or the first node's
        // world translation when nothing in the selection measures a box.
        let mut bounds: Option<(DVec3, DVec3)> = None;
        for (id, _) in &worlds {
            if let Some((min, max)) = self.bounds_world(*id) {
                bounds = Some(match bounds {
                    Some((lo, hi)) => (lo.min(min), hi.max(max)),
                    None => (min, max),
                });
            }
        }
        let anchor = bounds.map(|(min, _)| min).unwrap_or(worlds[0].1.translation());
        // The asset's contact plane set is lifted from the selected nodes that carry one and turned
        // into the part's own frame (the selection's anchor is the root origin). The class travels
        // on the library record, not on the part root: a product class on a root container would read
        // as an envelope-less product.
        let mut lifted_planes: Vec<ContactPlane> = Vec::new();
        let mut lifted_origins: Vec<Id> = Vec::new();
        for (id, world) in &worlds {
            let Some(planes) = self.contact_planes(*id) else { continue };
            let relative = Placement::new(world.translation() - anchor, world.rotation())
                .map_err(|_| ProjectError::NodeNotFound { id: *id })?;
            for plane in planes.planes() {
                let mut transformed = plane.transformed(relative)?;
                if lifted_planes.iter().any(|existing| existing.id() == transformed.id()) {
                    let next = lifted_planes
                        .iter()
                        .map(|existing| existing.id().get())
                        .max()
                        .unwrap_or(0)
                        .checked_add(1)
                        .and_then(ContactPlaneId::new)
                        .ok_or(ProjectError::IdSpaceExhausted)?;
                    transformed = ContactPlane::with_frame(
                        next,
                        transformed.origin(),
                        transformed.normal(),
                        transformed.u(),
                        transformed.support().map(<[[Length; 2]]>::to_vec),
                        transformed.cutline().cloned(),
                    )?
                    .with_primary(transformed.primary());
                }
                lifted_planes.push(transformed);
            }
            lifted_origins.push(*id);
        }
        let lifted_set = if lifted_planes.is_empty() { None } else { Some(ContactPlanes::new(lifted_planes)?) };
        let total: u64 =
            worlds.iter().filter_map(|(id, _)| self.node(*id)).map(count_nodes).fold(0u64, u64::saturating_add);
        let mut ids = (0..total)
            .map(|index| Id::new(index.saturating_add(2)).ok_or(ProjectError::IdSpaceExhausted))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter();
        let mut map = BTreeMap::new();
        let mut children = Vec::with_capacity(worlds.len());
        for (id, world) in worlds {
            let mut node = self.node(id).ok_or(ProjectError::NodeNotFound { id })?.clone();
            assign_new_ids(&mut node, &mut ids, &mut map)?;
            strip_contact_cutout_links(&mut node);
            if lifted_origins.contains(&id) {
                node.properties_mut().remove(SYSTEM_CONTACT_PLANES);
            }
            let placed = Placement::new(world.translation() - anchor, world.rotation())
                .map_err(|_| ProjectError::NodeNotFound { id })?;
            node.set_placement(placed);
            children.push(node);
        }
        for node in &mut children {
            remap_references(node, &map);
        }
        let root_id = Id::new(1).ok_or(ProjectError::IdSpaceExhausted)?;
        let mut root = Container::new(root_id, name, Placement::IDENTITY, children);
        if let Some(set) = lifted_set {
            let value = serde_json::to_value(&set).map_err(|_| ProjectError::Contact(ContactError::NonFinite))?;
            root.set_property(SYSTEM_CONTACT_PLANES, PropertyValue::structured(value))?;
        }
        Project::new(root)
    }

    /// Sets or clears the semantic class on the document's root, which a part document uses to
    /// carry its asset's class (N45).
    ///
    /// The root is otherwise immutable to commands; this is the part-document author's one write,
    /// and it leaves the tree, the placements and the properties of the nodes below untouched.
    pub fn set_root_class(&mut self, class: Option<ClassCode>) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        match class {
            Some(class) => self.root.set_property(SYSTEM_CLASS, PropertyValue::class(class))?,
            None => {
                self.root.clear_property(SYSTEM_CLASS);
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Points every instance naming `from` at `to`, in one revision.
    ///
    /// Returns how many instances moved. Zero writes nothing and leaves the revision alone, so a
    /// promotion with no placed instance in the scene is no undo entry.
    pub fn relink_instances(&mut self, from: ItemId, to: ItemId) -> Result<usize, ProjectError> {
        if from == to {
            return Ok(0);
        }
        let targets: Vec<Id> = self
            .node_entries()
            .into_iter()
            .filter(|entry| self.instance(entry.id).is_some_and(|instance| instance.item() == from))
            .map(|entry| entry.id)
            .collect();
        if targets.is_empty() {
            return Ok(0);
        }
        let next_revision = self.next_revision()?;
        for id in &targets {
            if let Some(instance) = self.node_mut(*id).and_then(Node::as_instance_mut) {
                instance.set_item(to);
            }
        }
        self.revision = next_revision;
        Ok(targets.len())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::testing::sample_project;

    #[test]
    fn extracting_a_selection_rebases_it_at_the_origin_with_fresh_ids() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = project
            .add_panel(
                root,
                "Chair seat",
                PanelNominalSize::new(
                    units::Length::from_millimetres(400).expect("a length"),
                    units::Length::from_millimetres(400).expect("a width"),
                )
                .expect("a size"),
                None,
                units::Length::from_millimetres(18).expect("a thickness"),
                Placement::new(DVec3::new(1500.0, 2000.0, 450.0), geom::DQuat::IDENTITY).expect("a placement"),
            )
            .expect("a panel");
        let part = project.extract_part(&[panel], "Chair").expect("a part document");
        assert_eq!(part.root().name(), "Chair");
        assert_eq!(part.root().children().len(), 1);
        let child = &part.root().children()[0];
        assert_ne!(child.id(), panel, "the copy has its own id space");
        let at = child.placement().translation();
        assert!(
            at.x.abs() < 1.0e-6 && at.y.abs() < 1.0e-6 && at.z.abs() < 1.0e-6,
            "the selection starts at zero: {at:?}"
        );
        assert!(project.extract_part(&[], "Empty").is_err(), "no nodes is a refusal");
    }

    #[test]
    fn relinking_moves_every_instance_of_one_item_and_bumps_one_revision() {
        let mut project = sample_project();
        let root = project.root().id();
        let asset = ItemId::new(ItemId::INTERIOR_PACKAGE, 1).expect("an asset id");
        let item = ItemId::new(7, 3).expect("an item id");
        let a = project.add_instance(root, "Chair", asset, Placement::IDENTITY, None).expect("a chair");
        let b = project.add_instance(root, "Chair 2", asset, Placement::IDENTITY, None).expect("a chair");
        let before = project.revision();
        let moved = project.relink_instances(asset, item).expect("relink");
        assert_eq!(moved, 2);
        assert_eq!(project.instance(a).map(Instance::item), Some(item));
        assert_eq!(project.instance(b).map(Instance::item), Some(item));
        assert_eq!(project.revision().get(), before.get() + 1);
        assert_eq!(project.relink_instances(asset, item).expect("nothing left"), 0);
    }
}
