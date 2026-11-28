//! Commands that create and measure an instance of a catalogue item.
//!
//! An instance is a node like any other in the document's own sense — it has a parent, a placement,
//! a pivot and properties — and unlike the other leaves its contents are the item's. What a command
//! here writes is therefore only what this document owns: the reference, the placement, and the box
//! a resolve measured, which is the fallback a scene without its directory still draws.

use crate::tree::{find_container_mut, find_node_mut};
use crate::*;

impl Project {
    /// Adds an instance of a catalogue item to an existing container and bumps the revision once.
    ///
    /// `bounds` is the box the record was measured at, kept as this node's placeholder; an item that
    /// carries none leaves the node without one, and the frame then draws nothing where the parts
    /// would be until a resolve measures it.
    pub fn add_instance(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        item: ItemId,
        placement: Placement,
        bounds: Option<Bounds>,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let instance = Instance::new(id, name, item, placement, bounds);
        let Some((_depth, children)) = find_container_mut(&mut self.root, parent, 1) else {
            return Err(ProjectError::ContainerNotFound { id: parent });
        };
        children.push(Node::Instance(instance));
        self.revision = next_revision;
        Ok(id)
    }

    /// Records the box a resolve measured for `id`, and bumps the revision once.
    ///
    /// This is the same fallback a panel keeps in `last_known_thickness`: the number that lets the
    /// next open draw the node where it stood when the record or its part document is gone. It is
    /// not a geometric edit, so nothing else about the node moves.
    pub fn set_instance_bounds(&mut self, id: Id, bounds: Option<Bounds>) -> Result<Revision, ProjectError> {
        if !self.is_instance(id) {
            return Err(ProjectError::NodeNotFound { id });
        }
        let next_revision = self.next_revision()?;
        let Some(node) = find_node_mut(&mut self.root, id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        let Some(instance) = node.as_instance_mut() else {
            return Err(ProjectError::NodeNotFound { id });
        };
        instance.set_last_known_bounds(bounds);
        self.revision = next_revision;
        Ok(next_revision)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::fixtures::*;

    fn box_of_millimetres(length: i64, width: i64, height: i64) -> Bounds {
        Bounds::of_micrometres([0, 0, 0], [length * 1000, width * 1000, height * 1000]).expect("a box")
    }

    #[test]
    fn an_instance_is_created_with_its_record_and_the_box_it_was_measured_at() {
        let mut project = sample_project();
        let root = project.root().id();
        let item = ItemId::new(2, 7).expect("an item id");
        let bounds = box_of_millimetres(35, 60, 18);

        let id = project.add_instance(root, "Hinge", item, Placement::IDENTITY, Some(bounds)).expect("add an instance");
        assert_eq!(id.get(), 5, "the id comes from the document");
        assert_eq!(project.revision().get(), 1);

        let instance = project.instance(id).expect("an instance");
        assert_eq!(instance.item(), item);
        assert_eq!(instance.name(), "Hinge");
        assert_eq!(instance.last_known_bounds(), Some(bounds));
        assert!(project.is_instance(id));
        assert!(project.contains_node(id), "an instance is one node for the selection");
        assert_eq!(project.node(id).and_then(Node::children), None, "its parts are not children");

        // The placeholder box is what a frame draws, a group centres on and a drag snaps to.
        let (min, max) = project.bounds_local(id).expect("the recorded box");
        assert_eq!(min, geom::DVec3::ZERO);
        assert_eq!(max, geom::DVec3::new(35.0, 60.0, 18.0));
        let drawn = project.geometry_ids_under(root).expect("the root");
        assert!(drawn.contains(&id), "an instance draws its recorded box: {drawn:?}");
    }

    #[test]
    fn an_instance_needs_a_container_and_a_refusal_consumes_nothing() {
        let mut project = sample_project();
        let shelf = Id::new(2).expect("shelf id");
        let item = ItemId::new(2, 7).expect("an item id");
        let before = (project.next_id(), project.revision());

        let refused = project.add_instance(shelf, "Hinge", item, Placement::IDENTITY, None);
        assert!(matches!(refused, Err(ProjectError::ContainerNotFound { .. })));
        assert_eq!((project.next_id(), project.revision()), before);

        let error = project.set_instance_bounds(shelf, None);
        assert!(matches!(error, Err(ProjectError::NodeNotFound { .. })), "a panel is not an instance");
    }

    #[test]
    fn a_measured_box_moves_with_a_resolve_and_can_be_cleared() {
        let mut project = sample_project();
        let root = project.root().id();
        let item = ItemId::new(2, 7).expect("an item id");
        let id = project.add_instance(root, "Hinge", item, Placement::IDENTITY, None).expect("add an instance");
        assert_eq!(project.bounds_local(id), None, "a record with no box draws no placeholder");

        let measured = box_of_millimetres(40, 65, 20);
        project.set_instance_bounds(id, Some(measured)).expect("record the box");
        assert_eq!(project.instance(id).expect("instance").last_known_bounds(), Some(measured));

        project.set_instance_bounds(id, None).expect("clear the box");
        assert_eq!(project.instance(id).expect("instance").last_known_bounds(), None);
    }

    #[test]
    fn an_instance_round_trips_and_answers_its_own_structural_kind() {
        let mut project = sample_project();
        let root = project.root().id();
        let item = ItemId::new(2, 7).expect("an item id");
        let bounds = box_of_millimetres(35, 60, 18);
        let hinge =
            project.add_instance(root, "Hinge", item, Placement::IDENTITY, Some(bounds)).expect("add an instance");
        project.set_node_placement(hinge, Placement::IDENTITY).expect("place the instance");

        let text = serde_json::to_string(&project).expect("serialize");
        assert!(text.contains("\"instance\":{"), "the node is one externally tagged kind");
        assert!(text.contains(&format!("\"schema_version\":{}", Project::CURRENT_SCHEMA_VERSION)));
        let decoded: Project = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, project);
        assert_eq!(decoded.instance(hinge).expect("an instance").item(), item);

        let instances = decoded.query(&NodeQuery::any().with_kind(StructuralKind::Instance));
        assert_eq!(instances, vec![hinge]);
    }

    #[test]
    fn two_instances_may_not_share_an_id() {
        let item = ItemId::new(2, 7).expect("an item id");
        let id = Id::new(4).expect("id");
        let root = Container::new(
            Id::new(1).expect("root id"),
            "Root",
            Placement::IDENTITY,
            vec![
                Node::Instance(Instance::new(id, "Hinge", item, Placement::IDENTITY, None)),
                Node::Instance(Instance::new(id, "Hinge again", item, Placement::IDENTITY, None)),
            ],
        );
        assert!(matches!(Project::new(root), Err(ProjectError::DuplicateId(found)) if found == id));
    }
}
