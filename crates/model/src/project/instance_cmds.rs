//! Commands that create, measure and detach an instance of a catalogue item.
//!
//! An instance is a node like any other in the document's own sense — it has a parent, a placement,
//! a pivot and properties — and unlike the other leaves its contents are the item's. What a command
//! here writes is therefore only what this document owns: the reference, the placement, and the box
//! a resolve measured, which is the fallback a scene without its directory still draws.

use crate::tree::{assign_new_container_ids, count_container_nodes, remap_references};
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
        self.add_classed_instance(parent, name, item, placement, bounds, None)
    }

    /// Adds an instance and stores its class in the same revision.
    ///
    /// A catalogue record that carries a class gives its node that class, so the tree, the order
    /// package and the class rules read the same meaning the record does (ADR 0267). Writing the
    /// class before the node attaches keeps the creation one revision instead of two.
    pub fn add_classed_instance(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        item: ItemId,
        placement: Placement,
        bounds: Option<Bounds>,
        class: Option<ClassCode>,
    ) -> Result<Id, ProjectError> {
        if !self.is_container(parent) {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let mut instance = Instance::new(id, name, item, placement, bounds);
        if let Some(class) = class {
            instance.set_property(SYSTEM_CLASS, PropertyValue::class(class))?;
        }
        if self.attach(parent, None, Node::Instance(instance)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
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
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        let Some(instance) = node.as_instance_mut() else {
            return Err(ProjectError::NodeNotFound { id });
        };
        instance.set_last_known_bounds(bounds);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Sets whether the model's lines of drilling drill the panels they cross, in one revision.
    ///
    /// The switch is the placement's own decision and not the package's (O39): the line stays in the
    /// model, and this node stops deriving the drillings it would cause.
    pub fn set_instance_drill(&mut self, id: Id, drill: bool) -> Result<Revision, ProjectError> {
        if self.instance(id).is_none() {
            return Err(ProjectError::NotAnInstance { id });
        }
        let next_revision = self.next_revision()?;
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        let Some(instance) = node.as_instance_mut() else {
            return Err(ProjectError::NotAnInstance { id });
        };
        instance.set_drill(drill);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Turns an instance into ordinary nodes: the record's contents become this document's.
    ///
    /// The node keeps its id, name, placement, pivot and properties and becomes an ordinary group;
    /// the part document's root is copied into it with fresh ids, so the copy is the scene's and the
    /// link is gone — a later change to the item no longer reaches this node (ADR 0149,
    /// `docs/domain/document.md` §2.3). The default is always the instance, and a copy is this
    /// deliberate act.
    ///
    /// Every id in the copy comes from this document's counter: a part document has its own id space,
    /// and its node, machining and property-reference ids would otherwise name the scene's nodes.
    /// The part's root is kept as one container rather than flattened into the instance, so nothing
    /// of either document is dropped — its name, class, envelope and properties included.
    pub fn detach_instance(&mut self, id: Id, contents: &Project) -> Result<Revision, ProjectError> {
        let Some(instance) = self.instance(id) else {
            return Err(ProjectError::NotAnInstance { id });
        };
        let instance = instance.clone();
        let next_revision = self.next_revision()?;
        let mut root = contents.root().clone();
        let count = count_container_nodes(&root);
        let ids = self.allocate_ids(count)?;
        let mut map = std::collections::BTreeMap::new();
        assign_new_container_ids(&mut root, &mut ids.into_iter(), &mut map)?;
        root.properties_mut().remap_references(&map);
        for child in root.children_mut() {
            remap_references(child, &map);
        }

        let mut group = Container::new(id, instance.name(), instance.placement(), vec![Node::Container(root)]);
        group.set_pivot(instance.pivot_local());
        // The instance's own properties travel with it, and a reference among them follows the copy:
        // the node a prototype names is the same thing under a new number.
        let mut properties = instance.properties().clone();
        properties.remap_references(&map);
        *group.properties_mut() = properties;

        // The instance keeps its id and its place, and everything the part document brought hangs
        // inside it now, so the index learns the new interior in one step.
        if !self.replace_contents(id, Node::Container(group)) {
            return Err(ProjectError::NodeNotFound { id });
        }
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

    /// A part document: one root holding a milled board, and a property that names the board.
    ///
    /// It is the smallest document whose copy needs three different ids: the nodes, the machining
    /// record and the reference inside a property bag.
    fn part_document() -> (Project, Id) {
        let panel = Panel::new(
            Id::new(2).expect("id"),
            "Body",
            PanelNominalSize::new(millimetres(35), millimetres(60)).expect("a size"),
            None,
            millimetres(18),
            Placement::IDENTITY,
        )
        .expect("a panel");
        let panel_id = panel.id();
        let root = Container::new(Id::new(1).expect("id"), "Hinge 35", Placement::IDENTITY, vec![panel.into()]);
        let mut document = Project::new(root).expect("a part document");
        document
            .add_machining(
                panel_id,
                MachiningAnchor::face(FaceSide::A),
                MachiningParams::Cutout(Cutout::new(
                    CutoutShape::Rectangle(
                        PanelRect::new(millimetres(10), millimetres(10), millimetres(5), millimetres(5))
                            .expect("a cutout inside the board"),
                    ),
                    CutoutDepth::Blind { depth: millimetres(8) },
                )),
            )
            .expect("a cutout");
        document
            .set_property(panel_id, "body.part", PropertyValue::reference(Id::new(1).expect("the root")))
            .expect("a reference to the root");
        (document, panel_id)
    }

    #[test]
    fn detaching_keeps_the_node_and_copies_the_record_into_the_document() {
        let (contents, part_panel) = part_document();
        let mut project = sample_project();
        let root = project.root().id();
        let item = ItemId::new(2, 7).expect("an item id");
        let at = Placement::new(geom::DVec3::new(100.0, 0.0, 200.0), geom::DQuat::IDENTITY).expect("a placement");
        let hinge = project.add_instance(root, "Left hinge", item, at, None).expect("an instance");
        let pivot = PivotLocal::new(millimetres(5), Length::ZERO, Length::ZERO);
        project.set_node_pivot(hinge, pivot).expect("a pivot");
        project
            .set_property(hinge, "fastener.length", PropertyValue::Length { value: millimetres(16) })
            .expect("a property");

        // The part's own ids, which the copy must not carry into the scene.
        let part_ids: Vec<u64> = contents
            .query(&NodeQuery::any())
            .into_iter()
            .map(Id::get)
            .chain(contents.panel(part_panel).expect("the board").machining().iter().map(|record| record.id().get()))
            .collect();
        let next_before = project.next_id().get();

        project.detach_instance(hinge, &contents).expect("detach the hinge");

        let group = project.container(hinge).expect("the instance is an ordinary group");
        assert_eq!(group.name(), "Left hinge", "the node keeps the name the person gave it");
        assert_eq!(group.placement(), at, "and the place it stands");
        assert_eq!(group.pivot_local(), pivot, "and the point it is grabbed at");
        assert!(group.properties().get("fastener.length").is_some(), "and what the person typed on it");
        assert!(!project.is_instance(hinge), "the link is gone, which is what detaching means");

        let [child] = group.children() else {
            panic!("the record's root is one child");
        };
        let part_root = child.as_container().expect("the record's root is a container");
        assert_eq!(part_root.name(), "Hinge 35", "the record's own name is kept too");
        assert_eq!(part_root.children().len(), 1);

        // Every id of the copy comes from this document's own counter, so a part number can never
        // name a scene node.
        let board = part_root.children().first().and_then(|child| project.panel(child.id())).expect("the board");
        assert!(part_ids.contains(&part_panel.get()), "the fixture's board keeps its own number");
        assert!(board.id().get() >= next_before, "the board is copied under a fresh id");
        let machining = board.machining().first().expect("the cutout came with the board");
        assert!(machining.id().get() >= next_before, "the machining record has a fresh id");
        assert!(part_root.id().get() >= next_before, "and so does the record's root");
        let PropertyValue::Reference { id } = board.properties().get("body.part").expect("the reference") else {
            panic!("a reference stays a reference");
        };
        assert_eq!(*id, part_root.id(), "a reference inside the copy names the copy's own node");

        // The document is still one valid scene: the copy's ids are unique and the tree round-trips.
        let text = serde_json::to_string(&project).expect("serialize");
        let decoded: Project = serde_json::from_str(&text).expect("the copy validates");
        assert_eq!(decoded, project);
    }

    #[test]
    fn detaching_a_node_that_is_not_an_instance_consumes_nothing() {
        let (contents, _) = part_document();
        let mut project = sample_project();
        let shelf = Id::new(2).expect("the sample shelf");
        let before = (project.next_id(), project.revision());

        let refused = project.detach_instance(shelf, &contents);
        assert!(matches!(refused, Err(ProjectError::NotAnInstance { id }) if id == shelf));
        let missing = Id::new(99).expect("an id");
        assert!(
            matches!(project.detach_instance(missing, &contents), Err(ProjectError::NotAnInstance { id }) if id == missing)
        );
        assert_eq!((project.next_id(), project.revision()), before, "a refusal writes no id and moves no revision");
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
