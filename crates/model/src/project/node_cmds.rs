//! Commands that change the tree: placement, naming, duplication, grouping and removal.

use std::collections::BTreeMap;

use geom::DVec3;
use units::Length;

use super::contact_cutline::{ContactCutoutPlan, strip_contact_cutout_links};
use crate::frame::children_center;
use crate::tree::{assign_new_ids, count_nodes, node_height, remap_references};
use crate::*;

impl Project {
    /// Moves a node's pivot within its own frame and bumps the revision once.
    ///
    /// The pivot is authored data: changing it never moves the node, and changing the geometry never
    /// moves it. The root defines the world frame and has no pivot to edit, and a panel's pivot is
    /// derived from its base corner (ADR 0083), so both are refused.
    pub fn set_node_pivot(&mut self, id: Id, pivot: PivotLocal) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        if self.panel(id).is_some() {
            return Err(ProjectError::PanelPivotIsDerived { panel: id });
        }
        let next_revision = self.next_revision()?;
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        match node {
            // A panel never reaches this arm: the check above refuses it before the revision moves.
            Node::Panel(_) => return Err(ProjectError::PanelPivotIsDerived { panel: id }),
            Node::Container(container) => container.set_pivot(pivot),
            Node::Array(array) => array.set_pivot(pivot),
            Node::Object(object) => object.set_pivot(pivot),
            Node::Camera(camera) => camera.set_pivot(pivot),
            Node::Light(light) => light.set_pivot(pivot),
            Node::Instance(instance) => instance.set_pivot(pivot),
            Node::Drilling(drilling) => drilling.set_pivot(pivot),
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Re-bases a node's origin with a frame strategy and bumps the revision once.
    ///
    /// The content is moved so the strategy's anchor becomes the node's local zero, the placement
    /// takes that anchor's parent-frame position, and every local vertex is written around the new
    /// zero. The world geometry does not move. An authored pivot is carried with the content, so
    /// `pivot_world` stays fixed: `pivot_local_new = pivot_local_old - anchor`. A path, contour,
    /// constructive or baked mesh re-bases; a panel, a primitive and a camera or light have no free
    /// vertex frame to re-base and are refused. A panel's outline edit is its own re-anchoring
    /// operation.
    pub fn rebase_origin(&mut self, id: Id, strategy: FrameAnchor) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        let node = self.node(id).ok_or(ProjectError::NodeNotFound { id })?.clone();
        let next_revision = self.next_revision()?;
        let rebased = rebase_node_origin(node, strategy)?;
        let Some(current) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        *current = rebased;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Sets a node's pivot to the centre of its local bounds and bumps the revision once.
    ///
    /// A container with no panels has no bounds and is centred at its own origin. Returns
    /// [`ProjectError::RootImmutable`] for the root and [`ProjectError::PanelPivotIsDerived`] for a
    /// panel, whose pivot is always its base corner.
    pub fn center_node_pivot(&mut self, id: Id) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        if self.panel(id).is_some() {
            return Err(ProjectError::PanelPivotIsDerived { panel: id });
        }
        let center = self.bounds_center_local(id).unwrap_or(DVec3::ZERO);
        let pivot = PivotLocal::from_local(center).unwrap_or(PivotLocal::ZERO);
        self.set_node_pivot(id, pivot)
    }

    /// Assigns or clears the render appearance every surface of a node wears, bumping the revision.
    ///
    /// A panel and an object draw a surface, so each wears a base material of the workshop's
    /// library and at most one finish over it, and the frame composes the two into one surface. A
    /// container, a camera and a light draw nothing and are refused. `None` clears the assignment,
    /// and the frame keeps its placeholder tone until one is named (Y7, O18).
    pub fn set_node_material(&mut self, id: Id, appearance: Option<Appearance>) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        let next_revision = self.next_revision()?;
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        match node {
            Node::Panel(panel) => panel.set_render_material(appearance),
            Node::Object(object) => object.set_render_material(appearance),
            Node::Container(_)
            | Node::Array(_)
            | Node::Camera(_)
            | Node::Light(_)
            | Node::Instance(_)
            | Node::Drilling(_) => {
                return Err(ProjectError::NodeHasNoMaterial { id });
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Assigns or clears the render appearance of many nodes, bumping the revision once (U173).
    ///
    /// Every node must be a panel or an object below the root; the first one that is not refuses
    /// the whole batch and nothing is written, so a selector that happened to include a container
    /// cannot leave half the scene painted.
    pub fn set_nodes_material(&mut self, changes: &[(Id, Option<Appearance>)]) -> Result<Revision, ProjectError> {
        if changes.is_empty() {
            return Ok(self.revision);
        }
        for (id, _) in changes {
            if *id == self.root.id() {
                return Err(ProjectError::RootImmutable { id: *id });
            }
            match self.node(*id) {
                Some(Node::Panel(_) | Node::Object(_)) => {}
                Some(_) => return Err(ProjectError::NodeHasNoMaterial { id: *id }),
                None => return Err(ProjectError::NodeNotFound { id: *id }),
            }
        }
        let next_revision = self.next_revision()?;
        for (id, appearance) in changes {
            match self.node_mut(*id) {
                Some(Node::Panel(panel)) => panel.set_render_material(*appearance),
                Some(Node::Object(object)) => object.set_render_material(*appearance),
                Some(_) => return Err(ProjectError::NodeHasNoMaterial { id: *id }),
                None => return Err(ProjectError::NodeNotFound { id: *id }),
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Assigns or clears where a node places its material's picture on itself, bumping the revision.
    ///
    /// A panel and an object draw a surface, so each may say how its material's picture covers it —
    /// a scale, an offset and a quarter turn — and a node that says nothing keeps the record's own
    /// numbers (Y15). A container, a camera and a light draw nothing and are refused. `None` clears
    /// the mapping, and the frame draws the record's numbers again.
    ///
    /// The mapping is stored even when the node names no material: a person may place a picture
    /// before choosing the board it belongs to, and the order of two commands is not a rule.
    pub fn set_node_decor(&mut self, id: Id, decor: Option<DecorMapping>) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        let next_revision = self.next_revision()?;
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        match node {
            Node::Panel(panel) => panel.set_decor(decor),
            Node::Object(object) => object.set_decor(decor),
            Node::Container(_)
            | Node::Array(_)
            | Node::Camera(_)
            | Node::Light(_)
            | Node::Instance(_)
            | Node::Drilling(_) => {
                return Err(ProjectError::NodeHasNoDecor { id });
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Assigns or clears the texture direction of a panel's material picture, bumping the revision
    /// once (U183).
    ///
    /// Only a panel carries a texture direction: an object, a container, a camera, a light, an
    /// instance and a drilling draw no panel material slot and are refused with the node id. `None`
    /// clears the direction, so the frame falls back to the record's default and then to the
    /// quarter-turn mapping.
    pub fn set_node_decor_direction(
        &mut self,
        id: Id,
        direction: Option<DecorDirection>,
    ) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        let next_revision = self.next_revision()?;
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        match node {
            Node::Panel(panel) => panel.set_decor_direction(direction),
            Node::Object(_)
            | Node::Container(_)
            | Node::Array(_)
            | Node::Camera(_)
            | Node::Light(_)
            | Node::Instance(_)
            | Node::Drilling(_) => return Err(ProjectError::NodeHasNoTextureDirection { id }),
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Checks that `nodes` can be wrapped in one new group.
    ///
    /// Grouping needs at least two distinct non-root nodes that share one parent container, and the
    /// new level must stay inside [`Project::MAX_ASSEMBLY_DEPTH`]; the name predates unified
    /// containers and is kept as a stable public name.
    pub fn validate_group(&self, nodes: &[Id]) -> Result<(), ProjectError> {
        self.group_parent(nodes).map(|_| ())
    }

    fn group_parent(&self, nodes: &[Id]) -> Result<(Id, u32), ProjectError> {
        if nodes.len() < 2 {
            return Err(ProjectError::TooFewNodes { minimum: 2, found: nodes.len() });
        }
        let mut seen = HashSet::new();
        let mut parent = None;
        for id in nodes {
            let id = *id;
            if !seen.insert(id.get()) {
                return Err(ProjectError::DuplicateNode { id });
            }
            if id == self.root.id() {
                return Err(ProjectError::RootImmutable { id });
            }
            if self.node(id).is_none() {
                return Err(ProjectError::NodeNotFound { id });
            }
            let node_parent = self.parent_of(id).ok_or(ProjectError::NodeNotFound { id })?;
            match parent {
                Some(expected) if expected != node_parent => return Err(ProjectError::NodesNotSiblings),
                Some(_) => {}
                None => parent = Some(node_parent),
            }
        }
        let parent_id = parent.ok_or(ProjectError::TooFewNodes { minimum: 2, found: nodes.len() })?;
        let (parent_depth, _) =
            self.container_with_depth(parent_id).ok_or(ProjectError::ContainerNotFound { id: parent_id })?;
        for id in nodes {
            let node = self.node(*id).ok_or(ProjectError::NodeNotFound { id: *id })?;
            let deepest = parent_depth
                .checked_add(node_height(node))
                .ok_or(ProjectError::TooDeep { max: Project::MAX_ASSEMBLY_DEPTH })?;
            if deepest > Project::MAX_ASSEMBLY_DEPTH {
                return Err(ProjectError::TooDeep { max: Project::MAX_ASSEMBLY_DEPTH });
            }
        }
        Ok((parent_id, parent_depth))
    }

    /// Adds an empty container marked as a furniture component and bumps the revision once.
    ///
    /// The parent may be the root or any nested container. Adding a child below
    /// [`Project::MAX_ASSEMBLY_DEPTH`] is rejected.
    pub fn add_component(
        &mut self,
        parent: Id,
        name: impl Into<String>,
        placement: Placement,
    ) -> Result<Id, ProjectError> {
        let Some((depth, _)) = self.container_with_depth(parent) else {
            return Err(ProjectError::ContainerNotFound { id: parent });
        };
        if depth >= Self::MAX_ASSEMBLY_DEPTH {
            return Err(ProjectError::TooDeep { max: Self::MAX_ASSEMBLY_DEPTH });
        }
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let mut container = Container::new(id, name, placement, Vec::new());
        container.set_component_marker(true)?;
        if self.attach(parent, None, Node::Container(container)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(id)
    }

    /// Renames any node, including the root container, and bumps the revision once.
    ///
    /// Callers validate that the name is not blank; the model keeps user-visible text verbatim.
    pub fn rename_node(&mut self, id: Id, name: impl Into<String>) -> Result<Revision, ProjectError> {
        let name = name.into();
        let next_revision = self.next_revision()?;
        if id == self.root.id() {
            self.root.set_name(name);
            self.revision = next_revision;
            return Ok(next_revision);
        }
        let Some(node) = self.node_mut(id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        node.set_name(name);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Renames several nodes in one revision and one undo entry (U182).
    ///
    /// Every id must be in the document; the first missing one refuses the whole batch and writes
    /// nothing. The names are stored verbatim, as [`Project::rename_node`] stores one.
    pub fn rename_nodes(&mut self, renames: &[(Id, String)]) -> Result<Revision, ProjectError> {
        if renames.is_empty() {
            return Ok(self.revision);
        }
        for (id, _) in renames {
            if !self.contains_node(*id) {
                return Err(ProjectError::NodeNotFound { id: *id });
            }
        }
        let next_revision = self.next_revision()?;
        for (id, name) in renames {
            if *id == self.root.id() {
                self.root.set_name(name.clone());
            } else if let Some(node) = self.node_mut(*id) {
                node.set_name(name.clone());
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Replaces a panel or container placement and bumps the revision once.
    ///
    /// The root container defines the world frame and cannot be moved. The placement stays relative to
    /// the parent container, so moving a container moves all of its leaves.
    pub fn set_node_placement(&mut self, id: Id, placement: Placement) -> Result<Revision, ProjectError> {
        self.set_node_placements(&[(id, placement)])
    }

    /// Replaces several node placements at once and bumps the revision once.
    ///
    /// The whole batch is validated before anything changes: it must not be empty, every node must
    /// exist, none may be the root, and no node may appear twice. Listing a container together with
    /// one of its descendants is allowed here; a caller that moves a selection computes the
    /// placements and should first keep only [`Project::top_most_nodes`].
    pub fn set_node_placements(&mut self, placements: &[(Id, Placement)]) -> Result<Revision, ProjectError> {
        if placements.is_empty() {
            return Err(ProjectError::NoPlacements);
        }
        let mut seen = HashSet::new();
        for (id, _) in placements {
            if !seen.insert(*id) {
                return Err(ProjectError::DuplicateNode { id: *id });
            }
            if *id == self.root.id() {
                return Err(ProjectError::RootImmutable { id: *id });
            }
            if !self.contains_node(*id) {
                return Err(ProjectError::NodeNotFound { id: *id });
            }
        }
        let next_revision = self.next_revision()?;
        // A bound item may slide on its host face or turn about its normal, never lift off it; a
        // host move carries every attached item in the same revision (H3, ADR 0362). A cutline on
        // the plane rewrites its derived cutout in that same revision (H4, ADR 0365).
        let mut bindings: Vec<(Id, ContactHost)> = Vec::new();
        let mut cutouts: Vec<(Id, ContactCutoutPlan)> = Vec::new();
        for (id, placement) in placements {
            if let Some(updated) = self.slide_contact_binding(*id, *placement, placements)? {
                let plane = self
                    .contact_plane(*id, updated.source_plane())
                    .ok_or(ContactError::PlaneNotFound { node: *id, plane: updated.source_plane() })?;
                let plan = self.plan_contact_cutout(&plane, &updated, self.contact_cutout(*id))?;
                bindings.push((*id, updated));
                cutouts.push((*id, plan));
            }
        }
        if !cutouts.is_empty() {
            let mut plans: Vec<ContactCutoutPlan> = cutouts.iter().map(|(_, plan)| plan.clone()).collect();
            self.reserve_contact_cutout_ids(&mut plans)?;
            for ((_, slot), reserved) in cutouts.iter_mut().zip(plans) {
                *slot = reserved;
            }
        }
        for (id, placement) in placements {
            let Some(node) = self.node_mut(*id) else {
                return Err(ProjectError::NodeNotFound { id: *id });
            };
            node.set_placement(*placement);
        }
        for (id, binding) in bindings {
            let value = serde_json::to_value(&binding).map_err(|_| ContactError::NonFinite)?;
            let Some(node) = self.node_mut(id) else {
                return Err(ProjectError::NodeNotFound { id });
            };
            node.properties_mut().insert(SYSTEM_CONTACT_HOST, PropertyValue::structured(value))?;
        }
        for (id, plan) in &cutouts {
            self.apply_contact_cutout(*id, plan)?;
        }
        self.revision = next_revision;
        let explicit: Vec<Id> = placements.iter().map(|(id, _)| *id).collect();
        self.propagate_contact_hosts(&explicit);
        Ok(next_revision)
    }

    /// Removes a panel or a container, with its children, and bumps the revision once.
    ///
    /// The root cannot be removed. Removed ids are never reused.
    pub fn remove_node(&mut self, id: Id) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        if self.node(id).is_none() {
            return Err(ProjectError::NodeNotFound { id });
        }
        let next_revision = self.next_revision()?;
        self.clean_removed_contact_cutouts(&[id]);
        self.detach_hosts_leaving(&[id]);
        if self.detach(id).is_none() {
            return Err(ProjectError::NodeNotFound { id });
        }
        // A deleted active camera, or a container that held it, returns the scene to the built-in
        // camera instead of leaving a dangling reference in the document.
        if self.active_camera.is_some_and(|camera| self.camera(camera).is_none()) {
            self.active_camera = None;
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Removes several nodes with their children and bumps the revision once.
    ///
    /// The batch is how one gesture — the Delete key over a multi-selection — becomes one document
    /// change and one undo entry. The ids are reduced to [`Project::top_most_nodes`], so a node
    /// whose ancestor is listed too is taken with that ancestor and an id the tree does not hold is
    /// stale view state rather than a reason to refuse the rest. The root is refused, because no
    /// gesture removes the document frame.
    pub fn remove_nodes(&mut self, nodes: &[Id]) -> Result<Revision, ProjectError> {
        let root = self.root.id();
        if nodes.contains(&root) {
            return Err(ProjectError::RootImmutable { id: root });
        }
        let targets = self.top_most_nodes(nodes);
        if targets.is_empty() {
            return Err(ProjectError::NoNodes);
        }
        let next_revision = self.next_revision()?;
        self.clean_removed_contact_cutouts(&targets);
        self.detach_hosts_leaving(&targets);
        for id in &targets {
            if self.detach(*id).is_none() {
                return Err(ProjectError::NodeNotFound { id: *id });
            }
        }
        // A deleted active camera, or a container that held it, returns the scene to the built-in
        // camera instead of leaving a dangling reference in the document.
        if self.active_camera.is_some_and(|camera| self.camera(camera).is_none()) {
            self.active_camera = None;
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Deep-copies a panel or a container under the same parent and returns the copy's id.
    ///
    /// Every copied node receives a fresh id from the document allocator. The copy keeps its kind,
    /// placement and geometry; only the copied root's name gets a `copy` suffix. The new node is
    /// inserted directly after the original.
    pub fn duplicate_node(&mut self, id: Id) -> Result<Id, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        let original = self.node(id).ok_or(ProjectError::NodeNotFound { id })?.clone();
        let parent_id = self.parent_of(id).ok_or(ProjectError::NodeNotFound { id })?;
        let next_revision = self.next_revision()?;
        let count = count_nodes(&original);
        let ids = self.allocate_ids(count)?;
        let mut copy = original;
        let name = format!("{} copy", copy.name());
        copy.set_name(name);
        let mut map = BTreeMap::new();
        let new_id = assign_new_ids(&mut copy, &mut ids.into_iter(), &mut map)?;
        remap_references(&mut copy, &map);
        strip_contact_cutout_links(&mut copy);
        // A copied pair carries its joints and a copied board does not: the joint joins the copy only
        // when every panel it names was copied with it (K13, `docs/domain/fasteners.md` §5).
        let drafts = self.copy_connections(&map);
        let joint_ids = self.allocate_ids(drafts.len() as u64)?;
        let mut joints = Vec::with_capacity(drafts.len());
        for (draft, joint_id) in drafts.into_iter().zip(joint_ids) {
            joints.push(Connection::new(joint_id, draft)?);
        }
        let index = self
            .container(parent_id)
            .and_then(|container| container.children().iter().position(|child| child.id() == id))
            .ok_or(ProjectError::NodeNotFound { id })?;
        if self.attach(parent_id, Some(index.saturating_add(1)), copy).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent_id });
        }
        self.connections.extend(joints);
        self.revision = next_revision;
        Ok(new_id)
    }

    /// Checks that `nodes` can be moved into `parent` without changing the tree.
    ///
    /// Every listed id must be a node below the root, distinct and present; `parent` must be a
    /// container and may not be one of the nodes or hang below one; the moved subtrees must stay
    /// inside [`Project::MAX_ASSEMBLY_DEPTH`], and moving a product into another product is
    /// refused. The optional index is clamped to the target's child count after the moved nodes
    /// are taken out, so it needs no range check here.
    pub fn validate_reparent(&self, nodes: &[Id], parent: Id, _index: Option<usize>) -> Result<(), ProjectError> {
        if nodes.is_empty() {
            return Err(ProjectError::NoNodesToReparent);
        }
        let root = self.root.id();
        let mut seen = HashSet::new();
        for id in nodes {
            let id = *id;
            if !seen.insert(id) {
                return Err(ProjectError::DuplicateNode { id });
            }
            if id == root {
                return Err(ProjectError::RootImmutable { id });
            }
            if !self.contains_node(id) {
                return Err(ProjectError::NodeNotFound { id });
            }
        }
        let targets = self.top_most_nodes(nodes);
        let Some((parent_depth, _)) = self.container_with_depth(parent) else {
            return Err(ProjectError::ContainerNotFound { id: parent });
        };
        let product_host = self.product_of(parent).is_some();
        for id in &targets {
            let id = *id;
            if self.is_in_subtree(parent, id) {
                return Err(ProjectError::ReparentIntoDescendant { node: id, parent });
            }
            let node = self.node(id).ok_or(ProjectError::NodeNotFound { id })?;
            let deepest = parent_depth
                .checked_add(node_height(node))
                .ok_or(ProjectError::TooDeep { max: Project::MAX_ASSEMBLY_DEPTH })?;
            if deepest > Project::MAX_ASSEMBLY_DEPTH {
                return Err(ProjectError::TooDeep { max: Project::MAX_ASSEMBLY_DEPTH });
            }
            if product_host && let Some(product) = first_product_in(node) {
                return Err(ProjectError::ProductInsideProduct { product });
            }
        }
        Ok(())
    }

    /// Moves `nodes` into `parent` without moving them in the world and bumps the revision once.
    ///
    /// The whole batch is one document change: every node's placement is converted from its old
    /// parent frame to the new one by composing the old parent's world transform and the inverse
    /// of the new parent's, so no world point moves. Ancestors in the list win over their
    /// descendants, as in removal; the remaining nodes keep the order they were listed in and are
    /// inserted at `index` among the target's children after the moved nodes leave (clamped to the
    /// end when past it). The root cannot move, a container cannot move into itself or a
    /// descendant, the target must be a container, the depth limit and the product-inside-product
    /// invariant hold.
    pub fn reparent_nodes(&mut self, nodes: &[Id], parent: Id, index: Option<usize>) -> Result<Revision, ProjectError> {
        self.validate_reparent(nodes, parent, index)?;
        let targets = self.top_most_nodes(nodes);
        let new_parent_world = self.world_placement(parent).ok_or(ProjectError::PlacementCompose { id: parent })?;
        let inverse = new_parent_world.inverse().map_err(|_| ProjectError::PlacementCompose { id: parent })?;
        let mut moved_placements: Vec<(Id, Placement)> = Vec::with_capacity(targets.len());
        for id in &targets {
            let id = *id;
            let old_parent = self.parent_of(id).ok_or(ProjectError::NodeNotFound { id })?;
            if old_parent == parent {
                continue;
            }
            let old_local = self.node(id).ok_or(ProjectError::NodeNotFound { id })?.placement();
            let old_parent_world =
                self.world_placement(old_parent).ok_or(ProjectError::PlacementCompose { id: old_parent })?;
            let world =
                Placement::compose(old_parent_world, old_local).map_err(|_| ProjectError::PlacementCompose { id })?;
            let local = Placement::compose(inverse, world).map_err(|_| ProjectError::PlacementCompose { id })?;
            moved_placements.push((id, local));
        }
        let next_revision = self.next_revision()?;
        let mut detached = Vec::with_capacity(targets.len());
        for id in &targets {
            let Some(mut node) = self.detach(*id) else {
                return Err(ProjectError::NodeNotFound { id: *id });
            };
            if let Some((_, placement)) = moved_placements.iter().find(|(moved, _)| moved == id) {
                node.set_placement(*placement);
            }
            detached.push(node);
        }
        let base = index.map(|index| {
            let len = self.container(parent).map_or(0, |container| container.children().len());
            index.min(len)
        });
        for (offset, node) in detached.into_iter().enumerate() {
            let at = base.map(|base| base.saturating_add(offset));
            if self.attach(parent, at, node).is_none() {
                return Err(ProjectError::ContainerNotFound { id: parent });
            }
        }
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Wraps sibling nodes in one new group and returns the new group id.
    ///
    /// All selected nodes stay in their existing order. The group is anchored at the centre of the
    /// selected children's union bounds: the new container's translation is that centre in the
    /// parent frame, every child placement moves by `-centre` and the pivot starts at zero, so no
    /// world transform changes while the card shows the point the group is grabbed at (ADR 0082).
    /// Children without bounds — only cameras and lights — have no centre, so such a group keeps the
    /// parent origin and its children's placements unchanged.
    pub fn group_nodes(&mut self, nodes: &[Id], name: impl Into<String>) -> Result<Id, ProjectError> {
        let (parent_id, _) = self.group_parent(nodes)?;
        let next_revision = self.next_revision()?;
        let id = self.allocate_id()?;
        let name = name.into();
        let selected: HashSet<u64> = nodes.iter().map(|id| id.get()).collect();
        let Some((_depth, parent)) = self.container_with_depth(parent_id) else {
            return Err(ProjectError::ContainerNotFound { id: parent_id });
        };
        // The frame is resolved on a copy of the selection and the copy is what the group holds, so
        // a refused frame leaves the tree untouched and nothing fallible runs after the tree moves.
        let moved: Vec<Node> =
            parent.children().iter().filter(|child| selected.contains(&child.id().get())).cloned().collect();
        let (placement, moved) = match children_center(&moved) {
            Ok(_) => {
                let rebased = rebase_origin_at(moved, Placement::IDENTITY, FrameAnchor::CenterOfBounds)
                    .map_err(|_| ProjectError::CreationFrame { id })?;
                (rebased.placement, rebased.content)
            }
            Err(FrameError::NoBounds) => (Placement::IDENTITY, moved),
            Err(_) => return Err(ProjectError::CreationFrame { id }),
        };
        let Some((_depth, children)) = self.children_mut(parent_id) else {
            return Err(ProjectError::ContainerNotFound { id: parent_id });
        };
        let mut rest = Vec::with_capacity(children.len());
        let mut insert_at = None;
        for child in children.drain(..) {
            if selected.contains(&child.id().get()) {
                if insert_at.is_none() {
                    insert_at = Some(rest.len());
                }
                continue;
            }
            rest.push(child);
        }
        let index = insert_at.unwrap_or(rest.len());
        rest.insert(index, Node::Container(Container::new(id, name, placement, moved)));
        *children = rest;
        // The moved children hang under the new group now, and the group under their old parent.
        self.index_hanging(id, parent_id);
        self.revision = next_revision;
        Ok(id)
    }

    /// Replaces an ordinary container with its children and bumps the revision once.
    ///
    /// The children keep their world transforms: each child placement is composed with the removed
    /// container's placement. A container marked as a furniture component has its own identity and
    /// cannot be ungrouped by this command; use [`Project::convert_to_group`] first. Panels are
    /// atomic leaves and cannot be ungrouped. The root cannot be ungrouped.
    pub fn ungroup_group(&mut self, id: Id) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        let node = self.node(id).ok_or(ProjectError::NodeNotFound { id })?.clone();
        let Node::Container(container) = node else {
            return Err(ProjectError::NotAnOrdinaryContainer { id });
        };
        if container.is_component() {
            return Err(ProjectError::NotAComponent { id });
        }
        self.flatten_container(container)
    }

    /// Clears the component marker and prototype keys, then flattens the container.
    ///
    /// The container becomes an ordinary group and its children take its place in the parent, as
    /// with [`Project::ungroup_group`]. Nothing else about the children changes.
    pub fn convert_to_group(&mut self, id: Id) -> Result<Revision, ProjectError> {
        if id == self.root.id() {
            return Err(ProjectError::RootImmutable { id });
        }
        let node = self.node(id).ok_or(ProjectError::NodeNotFound { id })?.clone();
        let Node::Container(mut container) = node else {
            return Err(ProjectError::NotAnOrdinaryContainer { id });
        };
        container.clear_component_marker();
        self.flatten_container(container)
    }

    /// Moves a container's children into its parent and removes the container.
    pub(crate) fn flatten_container(&mut self, container: Container) -> Result<Revision, ProjectError> {
        let id = container.id();
        let parent_id = self.parent_of(id).ok_or(ProjectError::NodeNotFound { id })?;
        let next_revision = self.next_revision()?;
        let container_placement = container.placement();
        let mut children = Vec::with_capacity(container.children().len());
        for mut child in container.into_children() {
            let placement = Placement::compose(container_placement, child.placement())
                .map_err(|_| ProjectError::PlacementCompose { id })?;
            child.set_placement(placement);
            children.push(child);
        }
        let moved: Vec<Id> = children.iter().map(Node::id).collect();
        let Some((_depth, parent)) = self.children_mut(parent_id) else {
            return Err(ProjectError::ContainerNotFound { id: parent_id });
        };
        let Some(index) = parent.iter().position(|child| child.id() == id) else {
            return Err(ProjectError::NodeNotFound { id });
        };
        parent.remove(index);
        parent.splice(index..index, children);
        // The container is gone and its children hang under its parent now.
        self.parents.remove(&id);
        for child in moved {
            self.index_hanging(child, parent_id);
        }
        self.revision = next_revision;
        Ok(next_revision)
    }
}

/// The first product at or below `node`, when its subtree holds one.
fn first_product_in(node: &Node) -> Option<Id> {
    match node {
        Node::Container(container) => {
            if container.is_product() {
                return Some(container.id());
            }
            container.children().iter().find_map(first_product_in)
        }
        Node::Array(array) => {
            if array.container().is_product() {
                return Some(array.id());
            }
            array.children().iter().find_map(first_product_in)
        }
        _ => None,
    }
}

/// Re-bases one node's content and keeps its pivot world position.
fn rebase_node_origin(node: Node, strategy: FrameAnchor) -> Result<Node, ProjectError> {
    let id = node.id();
    let rebase_error = |_| ProjectError::OriginRebase { id };
    match node {
        Node::Object(mut object) => {
            let pivot = object.pivot_local();
            match object.geometry() {
                Geometry::Path(path) => {
                    let rebased = rebase_origin_at(path.clone(), object.placement(), strategy).map_err(rebase_error)?;
                    let pivot = shift_pivot(pivot, rebased.anchor, id)?;
                    *object.geometry_mut() = Geometry::Path(rebased.content);
                    object.set_placement(rebased.placement);
                    object.set_pivot(pivot);
                    Ok(Node::Object(object))
                }
                Geometry::Constructive(constructive) => {
                    let rebased = rebase_origin_at(constructive.path().clone(), object.placement(), strategy)
                        .map_err(rebase_error)?;
                    let pivot = shift_pivot(pivot, rebased.anchor, id)?;
                    let mut constructive = constructive.clone();
                    constructive.set_path(rebased.content).map_err(|_| ProjectError::OriginRebase { id })?;
                    *object.geometry_mut() = Geometry::Constructive(constructive);
                    object.set_placement(rebased.placement);
                    object.set_pivot(pivot);
                    Ok(Node::Object(object))
                }
                Geometry::Mesh(asset) => {
                    let rebased =
                        rebase_origin_at(asset.to_mesh(), object.placement(), strategy).map_err(rebase_error)?;
                    let pivot = shift_pivot(pivot, rebased.anchor, id)?;
                    *object.geometry_mut() = Geometry::mesh(rebased.content);
                    object.set_placement(rebased.placement);
                    object.set_pivot(pivot);
                    Ok(Node::Object(object))
                }
                Geometry::Contours(contours) => {
                    let rebased =
                        rebase_origin_at(contours.clone(), object.placement(), strategy).map_err(rebase_error)?;
                    let pivot = shift_pivot(pivot, rebased.anchor, id)?;
                    *object.geometry_mut() = Geometry::Contours(rebased.content);
                    object.set_placement(rebased.placement);
                    object.set_pivot(pivot);
                    Ok(Node::Object(object))
                }
                Geometry::Primitive(_) | Geometry::Profile(_) => Err(ProjectError::OriginRebase { id }),
            }
        }
        Node::Container(mut container) => {
            let rebased = rebase_origin_at(container.children().to_vec(), container.placement(), strategy)
                .map_err(rebase_error)?;
            let pivot = shift_pivot(container.pivot_local(), rebased.anchor, id)?;
            *container.children_mut() = rebased.content;
            container.set_placement(rebased.placement);
            container.set_pivot(pivot);
            Ok(Node::Container(container))
        }
        Node::Array(mut array) => {
            let rebased =
                rebase_origin_at(array.children().to_vec(), array.placement(), strategy).map_err(rebase_error)?;
            let pivot = shift_pivot(array.pivot_local(), rebased.anchor, id)?;
            *array.children_mut() = rebased.content;
            array.set_placement(rebased.placement);
            array.set_pivot(pivot);
            Ok(Node::Array(array))
        }
        // An instance's contents are written by the item's part document, so this document has no
        // vertex frame to re-base: the anchor arrives with the resolve (`plan/debt.md`, O13).
        // A drilling's origin is the position point itself, so there is no content frame to re-base.
        Node::Panel(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => {
            Err(ProjectError::OriginRebase { id })
        }
    }
}

/// Carries a pivot through a re-anchor: `pivot_local_new = pivot_local_old - anchor`.
fn shift_pivot(pivot: PivotLocal, anchor: [Length; 3], id: Id) -> Result<PivotLocal, ProjectError> {
    let [x, y, z] = pivot.components();
    let shift = |value: Length, offset: Length| value.checked_sub(offset).ok_or(ProjectError::OriginRebase { id });
    Ok(PivotLocal::new(shift(x, anchor[0])?, shift(y, anchor[1])?, shift(z, anchor[2])?))
}

#[cfg(test)]
mod tests {
    use crate::fixtures::*;
    use crate::tree::panel_bounds;
    use crate::*;

    use geom::{DQuat, DVec3};

    /// Asserts that two placements describe the same frame within the micrometre an anchor keeps.
    fn assert_same_frame(actual: Placement, expected: Placement, what: &str) {
        let gap = (actual.translation() - expected.translation()).length();
        assert!(
            gap < 1.1e-3,
            "{what}: translation was {:?}, expected {:?}",
            actual.translation(),
            expected.translation()
        );
        assert_eq!(actual.rotation(), expected.rotation(), "{what}: rotation changed");
    }

    #[test]
    fn nodes_can_be_renamed_and_placed() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let placement = Placement::new(DVec3::new(10.0, 20.0, 30.0), DQuat::from_rotation_z(0.5)).expect("placement");

        assert_eq!(project.rename_node(panel, "Top").expect("rename panel").get(), 1);
        assert_eq!(project.rename_node(drawer, "Drawer box").expect("rename assembly").get(), 2);
        assert_eq!(project.rename_node(root, "Cabinet").expect("rename root").get(), 3);
        assert_eq!(project.panel(panel).expect("panel").name(), "Top");
        assert_eq!(project.container(drawer).expect("assembly").name(), "Drawer box");
        assert_eq!(project.root().name(), "Cabinet");

        assert_eq!(project.set_node_placement(panel, placement).expect("place panel").get(), 4);
        assert_eq!(project.set_node_placement(drawer, placement).expect("place assembly").get(), 5);
        assert_eq!(project.panel(panel).expect("panel").placement(), placement);
        assert_eq!(project.container(drawer).expect("assembly").placement(), placement);

        assert_eq!(project.set_node_placement(root, placement), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(project.revision().get(), 5);
    }

    #[test]
    fn placement_batches_validate_before_mutating_and_bump_once() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");
        let missing = Id::new(99).expect("id");
        let moved = Placement::new(DVec3::new(10.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement");
        let raised = Placement::new(DVec3::new(0.0, 0.0, 25.0), DQuat::IDENTITY).expect("placement");
        let revision = project.revision().get();

        assert_eq!(project.set_node_placements(&[]), Err(ProjectError::NoPlacements));
        assert_eq!(
            project.set_node_placements(&[(panel, moved), (panel, raised)]),
            Err(ProjectError::DuplicateNode { id: panel })
        );
        assert_eq!(
            project.set_node_placements(&[(panel, moved), (root, raised)]),
            Err(ProjectError::RootImmutable { id: root })
        );
        assert_eq!(
            project.set_node_placements(&[(panel, moved), (missing, raised)]),
            Err(ProjectError::NodeNotFound { id: missing })
        );
        assert_eq!(project.revision().get(), revision);
        assert_eq!(project.panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert_eq!(project.container(drawer).expect("assembly").placement(), Placement::IDENTITY);

        assert_eq!(
            project.set_node_placements(&[(panel, moved), (drawer, raised)]).expect("batch").get(),
            revision + 1
        );
        assert_eq!(project.panel(panel).expect("panel").placement(), moved);
        assert_eq!(project.container(drawer).expect("assembly").placement(), raised);
        assert_eq!(project.panel(front).expect("front").placement(), Placement::IDENTITY);
    }

    #[test]
    fn top_most_nodes_drop_descendants_repeats_and_unknown_ids() {
        let project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");
        let missing = Id::new(99).expect("id");

        assert!(project.top_most_nodes(&[]).is_empty());
        assert_eq!(project.top_most_nodes(&[front, panel]), vec![front, panel]);
        assert_eq!(project.top_most_nodes(&[panel, drawer, front]), vec![panel, drawer]);
        assert_eq!(project.top_most_nodes(&[front, drawer]), vec![drawer]);
        assert_eq!(project.top_most_nodes(&[panel, panel, missing]), vec![panel]);
        assert_eq!(project.top_most_nodes(&[root, drawer, panel]), vec![root]);
    }

    #[test]
    fn removing_a_node_cascades_and_protects_the_root() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");
        let next_id = project.next_id();

        assert_eq!(project.remove_node(drawer).expect("remove assembly").get(), 1);
        assert!(project.container(drawer).is_none());
        assert!(project.panel(front).is_none());
        assert!(project.panel(panel).is_some());
        assert_eq!(project.root().children().len(), 1);
        assert_eq!(project.next_id(), next_id);

        assert_eq!(project.remove_node(root), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(
            project.remove_node(Id::new(999).expect("id")),
            Err(ProjectError::NodeNotFound { id: Id::new(999).expect("id") })
        );
        assert_eq!(project.revision().get(), 1);
    }

    #[test]
    fn removing_a_batch_skips_covered_children_and_bumps_once() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");
        let missing = Id::new(999).expect("id");
        let revision = project.revision();

        // The child is listed beside its parent and an unknown id sits in the list: the batch takes
        // the parent, keeps the child with it and never fails on a stale id.
        let next = project.remove_nodes(&[panel, front, drawer, missing]).expect("remove the batch");
        assert_eq!(next.get(), revision.get() + 1, "one gesture is one revision");
        assert!(project.panel(panel).is_none());
        assert!(project.container(drawer).is_none());
        assert!(project.panel(front).is_none());
        assert!(project.root().children().is_empty());

        assert_eq!(project.remove_nodes(&[]), Err(ProjectError::NoNodes));
        assert_eq!(project.remove_nodes(&[missing]), Err(ProjectError::NoNodes));
        assert_eq!(project.remove_nodes(&[root]), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(project.revision(), next, "a refused batch writes nothing");
    }

    #[test]
    fn duplicating_a_node_remaps_every_id() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");

        let copy = project.duplicate_node(panel).expect("duplicate panel");
        assert_eq!(copy, Id::new(5).expect("id"));
        let copied_panel = project.panel(copy).expect("copied panel");
        assert_eq!(copied_panel.name(), "Shelf copy");
        assert_eq!(copied_panel.nominal_size(), project.panel(panel).expect("panel").nominal_size());
        assert_eq!(project.root().children().len(), 3);

        let copied_drawer = project.duplicate_node(drawer).expect("duplicate assembly");
        assert_eq!(copied_drawer, Id::new(6).expect("id"));
        let assembly = project.container(copied_drawer).expect("copied assembly");
        assert_eq!(assembly.name(), "Drawer copy");
        assert_eq!(assembly.children().len(), 1);
        let copied_front = assembly.children().first().expect("copied child").id();
        assert_ne!(copied_front, front);
        assert_eq!(project.node(copied_front).expect("child").name(), "Front");
        assert_eq!(project.parent_of(copied_front), Some(copied_drawer));
        project.validate().expect("ids stay unique");
        assert_eq!(project.root().id(), Id::new(1).expect("id"));
        assert_eq!(
            project.duplicate_node(project.root().id()),
            Err(ProjectError::RootImmutable { id: project.root().id() })
        );
    }

    #[test]
    fn a_copied_panel_takes_a_fresh_machining_id() {
        // Machining ids are scanned for uniqueness together with node ids, so a copy needs one id per
        // record: a duplicated milled board is a second board and not a second claim on the first one.
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let record = project
            .add_machining(
                panel,
                MachiningAnchor::face(FaceSide::A),
                MachiningParams::Cutout(Cutout::new(
                    CutoutShape::Rectangle(
                        PanelRect::new(millimetres(10), millimetres(10), millimetres(50), millimetres(50))
                            .expect("a cutout inside the board"),
                    ),
                    CutoutDepth::Through,
                )),
            )
            .expect("a cutout");
        let next_before = project.next_id().get();

        let copy = project.duplicate_node(panel).expect("duplicate the board");
        project.validate().expect("a copy is one more document, not two with one id");
        let copied = project.panel(copy).expect("the copied board").machining().first().expect("its cutout");
        assert_ne!(copied.id(), record, "the copy's record is its own");
        assert!(copied.id().get() >= next_before, "and its id came from the document");
    }

    #[test]
    fn grouping_siblings_preserves_order_and_world_placements() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");
        let panel_placement = Placement::new(DVec3::new(10.0, 0.0, 0.0), DQuat::IDENTITY).expect("panel placement");
        let drawer_placement =
            Placement::new(DVec3::new(0.0, 20.0, 0.0), DQuat::from_rotation_z(0.25)).expect("drawer placement");
        let front_placement = Placement::new(DVec3::new(5.0, 0.0, 0.0), DQuat::IDENTITY).expect("front placement");
        project.set_node_placement(panel, panel_placement).expect("place panel");
        project.set_node_placement(drawer, drawer_placement).expect("place drawer");
        project.set_node_placement(front, front_placement).expect("place front");
        let before = project.world_placement(front).expect("front world before");
        let panel_world = project.world_placement(panel).expect("panel world before");
        let drawer_world = project.world_placement(drawer).expect("drawer world before");
        let siblings: Vec<Node> = project.root().children().to_vec();
        let (min, max) = panel_bounds(&siblings, Placement::IDENTITY, 0).expect("the union has bounds");
        let centre = (min + max) * 0.5;
        let next_id = project.next_id();
        let revision = project.revision();

        assert_eq!(project.group_nodes(&[panel, front], "Nested"), Err(ProjectError::NodesNotSiblings));
        assert_eq!(project.next_id(), next_id);
        assert_eq!(project.revision(), revision);

        let group_id = project.group_nodes(&[panel, drawer], "Group").expect("group siblings");
        assert_eq!(group_id, Id::new(5).expect("id"));
        assert_eq!(project.root().children().len(), 1);
        assert_eq!(project.root().children().first().expect("group").id(), group_id);
        let group = project.container(group_id).expect("group");
        // The group's translation is the parent-frame centre of the children's union and its pivot
        // is zero, so the card names the point the group is grabbed at.
        assert_eq!(group.placement().rotation(), DQuat::IDENTITY);
        let translation = group.placement().translation();
        assert!((translation - centre).length() < 1.1e-3, "translation was {translation:?}, centre {centre:?}");
        assert_eq!(project.pivot_local_mm(group_id), Some(DVec3::ZERO));
        let pivot_world = project.pivot_world(group_id).expect("world pivot");
        assert!((pivot_world - centre).length() < 1.1e-3, "world pivot was {pivot_world:?}");
        assert_eq!(group.children().len(), 2);
        assert_eq!(group.children()[0].id(), panel);
        assert_eq!(group.children()[1].id(), drawer);
        assert_eq!(project.parent_of(panel), Some(group_id));
        assert_eq!(project.parent_of(drawer), Some(group_id));
        // Every child moves by `-centre`, so its world transform and its rotation do not change.
        let moved_panel = project.panel(panel).expect("panel").placement();
        assert_eq!(moved_panel.rotation(), panel_placement.rotation());
        assert!(
            (moved_panel.translation() - (panel_placement.translation() - centre)).length() < 1.1e-3,
            "panel placement was {moved_panel:?}"
        );
        let moved_drawer = project.container(drawer).expect("drawer").placement();
        assert_eq!(moved_drawer.rotation(), drawer_placement.rotation());
        assert!(
            (moved_drawer.translation() - (drawer_placement.translation() - centre)).length() < 1.1e-3,
            "drawer placement was {moved_drawer:?}"
        );
        assert_same_frame(project.world_placement(panel).expect("panel world"), panel_world, "panel");
        assert_same_frame(project.world_placement(drawer).expect("drawer world"), drawer_world, "drawer");
        assert_same_frame(project.world_placement(front).expect("front world"), before, "front");
        // The children's union is centred on the group's own origin.
        let centre_after = project.bounds_center_local(group_id).expect("local centre");
        assert!(centre_after.length() < 1.1e-3, "local centre was {centre_after:?}");
        assert_eq!(project.revision().get(), revision.get() + 1);
    }

    #[test]
    fn grouping_rejects_duplicates_a_short_selection_and_the_root() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let next_id = project.next_id();
        let revision = project.revision();

        assert_eq!(project.group_nodes(&[panel], "Group"), Err(ProjectError::TooFewNodes { minimum: 2, found: 1 }));
        assert_eq!(project.group_nodes(&[panel, panel], "Group"), Err(ProjectError::DuplicateNode { id: panel }));
        assert_eq!(project.group_nodes(&[root, panel], "Group"), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(project.group_nodes(&[root, root], "Group"), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(project.next_id(), next_id);
        assert_eq!(project.revision(), revision);
    }

    #[test]
    fn a_group_inside_a_rotated_container_uses_the_parent_frame_centre() {
        let mut project = sample_project();
        let root = project.root().id();
        let frame_placement =
            Placement::new(DVec3::new(100.0, 50.0, 0.0), DQuat::from_rotation_z(0.4)).expect("frame placement");
        let frame = project.add_component(root, "Frame", frame_placement).expect("add a container");
        let first = project
            .add_panel(
                frame,
                "Side",
                sample_nominal(),
                None,
                sample_thickness(),
                Placement::new(DVec3::new(10.0, 0.0, 0.0), DQuat::IDENTITY).expect("first placement"),
            )
            .expect("add a panel");
        let second = project
            .add_panel(
                frame,
                "Top",
                sample_nominal(),
                None,
                sample_thickness(),
                Placement::new(DVec3::new(0.0, 40.0, 12.0), DQuat::from_rotation_y(0.2)).expect("second placement"),
            )
            .expect("add a panel");
        let first_world = project.world_placement(first).expect("first world before");
        let second_world = project.world_placement(second).expect("second world before");
        let children: Vec<Node> = project.container(frame).expect("frame").children().to_vec();
        let (min, max) = panel_bounds(&children, Placement::IDENTITY, 0).expect("the union has bounds");
        let centre = (min + max) * 0.5;

        let group = project.group_nodes(&[first, second], "Pair").expect("group inside the frame");

        // The centre is in the parent (the rotated container's own) frame, so it is not the world
        // centre of the union.
        let container = project.container(group).expect("group");
        let translation = container.placement().translation();
        assert!((translation - centre).length() < 1.1e-3, "translation was {translation:?}, centre {centre:?}");
        assert_eq!(container.placement().rotation(), DQuat::IDENTITY);
        assert_eq!(project.parent_of(group), Some(frame));
        assert_eq!(project.pivot_local_mm(group), Some(DVec3::ZERO));
        assert_same_frame(project.world_placement(first).expect("first world"), first_world, "first");
        assert_same_frame(project.world_placement(second).expect("second world"), second_world, "second");
        let group_world = project.pivot_world(group).expect("group world pivot");
        let expected_world = frame_placement.transform_point(centre);
        assert!((group_world - expected_world).length() < 1.1e-3, "pivot was {group_world:?}");
    }

    #[test]
    fn a_group_of_objects_and_panels_uses_the_same_union() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let object = project
            .add_object(
                root,
                "Brace",
                Placement::new(DVec3::new(1200.0, -30.0, 25.0), DQuat::from_rotation_z(0.1)).expect("placement"),
                Geometry::mesh(box_mesh()),
            )
            .expect("add an object");
        project
            .set_node_placement(
                panel,
                Placement::new(DVec3::new(0.0, 0.0, 0.0), DQuat::from_rotation_x(0.15)).expect("panel placement"),
            )
            .expect("place panel");
        let panel_world = project.world_placement(panel).expect("panel world before");
        let object_world = project.world_placement(object).expect("object world before");
        let selection: Vec<Node> =
            [panel, object].iter().map(|id| project.node(*id).expect("selected node").clone()).collect();
        let (min, max) = panel_bounds(&selection, Placement::IDENTITY, 0).expect("the union has bounds");
        let centre = (min + max) * 0.5;

        let group = project.group_nodes(&[panel, object], "Mixed").expect("group a panel and an object");

        let translation = project.container(group).expect("group").placement().translation();
        assert!((translation - centre).length() < 1.1e-3, "translation was {translation:?}, centre {centre:?}");
        assert_eq!(project.pivot_local_mm(group), Some(DVec3::ZERO));
        assert_same_frame(project.world_placement(panel).expect("panel world"), panel_world, "panel");
        assert_same_frame(project.world_placement(object).expect("object world"), object_world, "object");
        assert_eq!(project.panel(panel).expect("panel").placement().rotation(), DQuat::from_rotation_x(0.15));
    }

    #[test]
    fn a_group_without_bounds_keeps_the_parent_origin() {
        let mut project = sample_project();
        let root = project.root().id();
        let first = project.add_component(root, "First", Placement::IDENTITY).expect("add a container");
        let second_placement =
            Placement::new(DVec3::new(30.0, 0.0, 0.0), DQuat::from_rotation_z(0.25)).expect("placement");
        let second = project.add_component(root, "Second", second_placement).expect("add a container");

        let group = project.group_nodes(&[first, second], "Empty").expect("group two empty containers");

        // Children without geometry have no centre, so their placements and the parent origin stay.
        let container = project.container(group).expect("group");
        assert_eq!(container.placement(), Placement::IDENTITY);
        assert_eq!(project.pivot_local_mm(group), Some(DVec3::ZERO));
        assert_eq!(project.container(first).expect("first").placement(), Placement::IDENTITY);
        assert_eq!(project.container(second).expect("second").placement(), second_placement);
        assert_eq!(container.children().len(), 2);
        assert_eq!(container.children()[0].id(), first);
        assert_eq!(container.children()[1].id(), second);
    }

    #[test]
    fn ungrouping_flattens_children_and_keeps_their_world_placements() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("assembly id");
        let front = Id::new(4).expect("panel id");
        let panel_placement = Placement::new(DVec3::new(10.0, 0.0, 0.0), DQuat::IDENTITY).expect("panel placement");
        let drawer_placement =
            Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::from_rotation_z(0.5)).expect("drawer placement");
        let front_placement =
            Placement::new(DVec3::new(0.0, 5.0, 0.0), DQuat::from_rotation_x(0.25)).expect("front placement");
        project.set_node_placement(panel, panel_placement).expect("place panel");
        project.set_node_placement(drawer, drawer_placement).expect("place drawer");
        project.set_node_placement(front, front_placement).expect("place front");

        let group_id = project.group_nodes(&[panel, drawer], "Group").expect("group siblings");
        // Grouping moves the children into the group's frame; remember what it wrote.
        let grouped_panel = project.panel(panel).expect("panel").placement();
        let grouped_drawer = project.container(drawer).expect("drawer").placement();
        let group_placement =
            Placement::new(DVec3::new(50.0, 60.0, 70.0), DQuat::from_rotation_y(0.3)).expect("group placement");
        project.set_node_placement(group_id, group_placement).expect("place group");
        let revision = project.revision();

        assert_eq!(project.ungroup_group(group_id).expect("ungroup").get(), revision.get() + 1);
        assert!(project.container(group_id).is_none());
        assert_eq!(project.parent_of(panel), Some(root));
        assert_eq!(project.parent_of(drawer), Some(root));
        assert_eq!(project.parent_of(front), Some(drawer));
        assert_eq!(project.root().children().len(), 2);

        let expected_panel = Placement::compose(group_placement, grouped_panel).expect("panel world");
        assert_eq!(project.panel(panel).expect("panel").placement(), expected_panel);
        let expected_drawer = Placement::compose(group_placement, grouped_drawer).expect("drawer world");
        assert_eq!(project.container(drawer).expect("drawer").placement(), expected_drawer);
        let expected_front = Placement::compose(expected_drawer, front_placement).expect("front world");
        assert_eq!(project.world_placement(front).expect("front world"), expected_front);
        assert_eq!(project.panel(front).expect("front").placement(), front_placement);

        assert_eq!(project.ungroup_group(drawer), Err(ProjectError::NotAComponent { id: drawer }));
        assert_eq!(project.ungroup_group(panel), Err(ProjectError::NotAnOrdinaryContainer { id: panel }));
        assert_eq!(project.ungroup_group(root), Err(ProjectError::RootImmutable { id: root }));
    }

    #[test]
    fn reparenting_keeps_world_placement_order_and_undo_state() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        // Give the panel a turned parent frame so converting its placement is not a translation only.
        let source = project.add_component(root, "Source", Placement::IDENTITY).expect("add source");
        let target_placement =
            Placement::new(DVec3::new(100.0, 200.0, 300.0), DQuat::from_rotation_z(0.7)).expect("target placement");
        let target = project.add_component(root, "Target", target_placement).expect("add target");
        let panel_placement =
            Placement::new(DVec3::new(30.0, 40.0, 50.0), DQuat::from_rotation_x(0.3)).expect("panel placement");
        project.set_node_placement(panel, panel_placement).expect("place panel in source");
        project.reparent_nodes(&[panel], source, None).expect("put panel in source");
        let old_world = project.world_placement(panel).expect("panel world before");
        let old_parent = project.parent_of(panel);

        let moved_revision = project.reparent_nodes(&[panel], target, Some(0)).expect("move panel to target");
        assert_eq!(moved_revision.get(), project.revision().get());
        assert_eq!(project.parent_of(panel), Some(target));
        let target_children = project.container(target).expect("target").children();
        assert_eq!(target_children.first().map(Node::id), Some(panel), "the index places it first");
        let new_world = project.world_placement(panel).expect("panel world after");
        assert!(
            new_world.same_transform(old_world),
            "panel after reparent: world was {new_world:?}, expected {old_world:?}"
        );
        assert_ne!(old_parent, Some(target));

        // Reordering inside the same parent does not compose a frame and keeps the stored placement.
        let stored = project.panel(panel).expect("panel").placement();
        project.reparent_nodes(&[panel], target, None).expect("append to the same parent");
        assert_eq!(project.panel(panel).expect("panel").placement(), stored);
        assert_eq!(project.container(target).expect("target").children().last().map(Node::id), Some(panel));

        // Multi-selection keeps input order after the target's existing children.
        let first = project.add_component(target, "First", Placement::IDENTITY).expect("first child");
        let second = project.add_component(target, "Second", Placement::IDENTITY).expect("second child");
        let third = project.add_component(source, "Third", Placement::IDENTITY).expect("third child");
        project.reparent_nodes(&[second, third], target, Some(1)).expect("move two nodes in one revision");
        let order: Vec<Id> = project.container(target).expect("target").children().iter().map(Node::id).collect();
        assert_eq!(order.get(1..3), Some([second, third].as_slice()), "order follows the input list");
        assert_eq!(order.len(), 4, "target keeps its remaining children");
        assert_ne!(first, second);
    }

    #[test]
    fn reparent_refuses_root_missing_duplicate_cycle_and_a_non_container() {
        let mut project = sample_project();
        let root = project.root().id();
        let panel = Id::new(2).expect("panel id");
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let nested = project.add_component(drawer, "Inner", Placement::IDENTITY).expect("nested group");
        let missing = Id::new(99).expect("missing id");
        let revision = project.revision();

        assert_eq!(project.reparent_nodes(&[], root, None), Err(ProjectError::NoNodesToReparent));
        assert_eq!(project.reparent_nodes(&[root], drawer, None), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(project.reparent_nodes(&[missing], drawer, None), Err(ProjectError::NodeNotFound { id: missing }));
        assert_eq!(
            project.reparent_nodes(&[panel, panel], drawer, None),
            Err(ProjectError::DuplicateNode { id: panel })
        );
        assert_eq!(project.reparent_nodes(&[panel], panel, None), Err(ProjectError::ContainerNotFound { id: panel }));
        assert_eq!(
            project.reparent_nodes(&[drawer], drawer, None),
            Err(ProjectError::ReparentIntoDescendant { node: drawer, parent: drawer })
        );
        assert_eq!(
            project.reparent_nodes(&[drawer], nested, None),
            Err(ProjectError::ReparentIntoDescendant { node: drawer, parent: nested })
        );
        assert_eq!(project.reparent_nodes(&[drawer], front, None), Err(ProjectError::ContainerNotFound { id: front }));
        assert_eq!(
            project.reparent_nodes(&[drawer], Id::new(998).expect("missing leaf"), None),
            Err(ProjectError::ContainerNotFound { id: Id::new(998).expect("missing leaf") })
        );
        assert_eq!(project.revision(), revision, "a refused reparent writes nothing");
        assert_eq!(project.parent_of(front), Some(drawer));
    }

    #[test]
    fn reparent_refuses_depth_overflow_and_a_product_inside_a_product() {
        let mut project = sample_project();
        let root = project.root().id();
        let source = project.add_component(root, "Source", Placement::IDENTITY).expect("source group");
        let panel = Id::new(2).expect("panel id");
        project.reparent_nodes(&[panel], source, None).expect("panel into source");
        let mut deep = root;
        for index in 0..62 {
            deep = project
                .add_component(deep, format!("Level {index}"), Placement::IDENTITY)
                .expect("a nested container inside the depth limit");
        }
        assert_eq!(
            project.reparent_nodes(&[source], deep, None),
            Err(ProjectError::TooDeep { max: Project::MAX_ASSEMBLY_DEPTH })
        );

        let envelope = || Envelope::new(millimetres(600), millimetres(500), millimetres(720)).expect("envelope");
        let first = project
            .add_product(root, "First product", class("10.01.02"), envelope(), Placement::IDENTITY)
            .expect("first product");
        let second = project
            .add_product(root, "Second product", class("10.01.02"), envelope(), Placement::IDENTITY)
            .expect("second product");
        assert_eq!(
            project.reparent_nodes(&[second], first, None),
            Err(ProjectError::ProductInsideProduct { product: second })
        );
        let plain = project.add_component(first, "Inner group", Placement::IDENTITY).expect("inner group");
        assert_eq!(
            project.reparent_nodes(&[second], plain, None),
            Err(ProjectError::ProductInsideProduct { product: second })
        );
    }

    #[test]
    fn a_panel_pivot_is_derived_and_both_pivot_commands_refuse_it() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let revision = project.revision();
        let stored = project.panel(panel).expect("panel").placement();
        let pivot = PivotLocal::new(millimetres(1), millimetres(2), millimetres(3));

        assert_eq!(project.set_node_pivot(panel, pivot), Err(ProjectError::PanelPivotIsDerived { panel }));
        assert_eq!(project.center_node_pivot(panel), Err(ProjectError::PanelPivotIsDerived { panel }));
        assert_eq!(project.revision(), revision, "a refused pivot edit does not bump the revision");
        assert_eq!(project.pivot_local(panel), Some(PivotLocal::ZERO), "a panel's pivot stays at its base corner");
        assert_eq!(project.panel(panel).expect("panel").placement(), stored, "the refusal changes nothing");
    }

    #[test]
    fn a_surface_node_takes_one_render_material_and_a_container_has_none_to_take() {
        let object = crate::fixtures::sample_object(2);
        let root = Container::new(Id::new(1).expect("root id"), "Root", Placement::IDENTITY, vec![object.into()]);
        let mut project = Project::new(root).expect("a project around one object");
        let object = Id::new(2).expect("object id");
        let root = project.root().id();
        let oak = Appearance::base_only(MaterialRef::new(1).expect("a non-zero material"));

        assert_eq!(project.set_node_material(object, Some(oak)).expect("an object wears a material").get(), 1);
        assert_eq!(project.object(object).expect("object").render_material(), Some(oak.base()));
        assert!(project.object(object).expect("object").geometry().as_mesh().is_some(), "the body is untouched");

        let panel = Id::new(2).expect("panel id");
        let mut project = sample_project();
        assert_eq!(project.set_node_material(panel, Some(oak)).expect("a panel wears a material").get(), 1);
        assert_eq!(project.panel(panel).expect("panel").render_material(), Some(oak.base()));
        assert_eq!(project.set_node_material(panel, None).expect("the assignment is cleared").get(), 2);
        assert_eq!(project.panel(panel).expect("panel").render_material(), None, "a cleared panel keeps no material");

        let drawer = Id::new(3).expect("drawer id");
        let revision = project.revision();
        assert_eq!(
            project.set_node_material(drawer, Some(oak)),
            Err(ProjectError::NodeHasNoMaterial { id: drawer }),
            "a container draws no surface"
        );
        assert_eq!(project.set_node_material(root, Some(oak)), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(project.revision(), revision, "a refused assignment bumps nothing");
        assert_eq!(MaterialRef::new(0), None, "zero is not a material");
    }

    #[test]
    fn a_surface_node_places_its_picture_itself_and_a_container_has_none_to_place() {
        let millimetres = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        let mapping =
            DecorMapping::new(millimetres(300), [millimetres(-40), millimetres(15)], Turns::ACROSS).expect("a mapping");
        let panel = Id::new(2).expect("panel id");
        let mut project = sample_project();
        let root = project.root().id();

        assert_eq!(project.set_node_decor(panel, Some(mapping)).expect("a panel places its picture").get(), 1);
        assert_eq!(project.panel(panel).expect("panel").decor(), Some(mapping));
        assert_eq!(
            project.panel(panel).expect("panel").render_material(),
            None,
            "the picture is placed, no board is named"
        );
        assert_eq!(project.set_node_decor(panel, None).expect("the placement is cleared").get(), 2);
        assert_eq!(project.panel(panel).expect("panel").decor(), None, "a cleared panel keeps the record's numbers");

        let object = crate::fixtures::sample_object(2);
        let root_container =
            Container::new(Id::new(1).expect("root id"), "Root", Placement::IDENTITY, vec![object.into()]);
        let mut project = Project::new(root_container).expect("a project around one object");
        let object = Id::new(2).expect("object id");
        assert_eq!(project.set_node_decor(object, Some(mapping)).expect("an object places its picture").get(), 1);
        assert_eq!(project.object(object).expect("object").decor(), Some(mapping));

        let mut project = sample_project();
        let drawer = Id::new(3).expect("drawer id");
        let revision = project.revision();
        assert_eq!(
            project.set_node_decor(drawer, Some(mapping)),
            Err(ProjectError::NodeHasNoDecor { id: drawer }),
            "a container draws no surface"
        );
        assert_eq!(project.set_node_decor(root, Some(mapping)), Err(ProjectError::RootImmutable { id: root }));
        assert_eq!(
            project.set_node_decor(Id::new(99).expect("a free id"), Some(mapping)),
            Err(ProjectError::NodeNotFound { id: Id::new(99).expect("a free id") })
        );
        assert_eq!(project.revision(), revision, "a refused placement bumps nothing");
    }
}
