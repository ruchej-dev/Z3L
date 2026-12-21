//! Read-only questions about a project: nodes, panels, origins, pivots, properties and queries.
//!
//! A query never mutates the document and never allocates more than the answer needs. The same
//! lookups feed the UI, reports and commands, so every caller agrees on what a node is.

use geom::{DQuat, DVec3};

use crate::project::Project;
use crate::tree::{chain, container_at, container_path, node_at, object_bounds_mm, panel_bounds};
use crate::*;

impl Project {
    /// Finds a container anywhere in the tree, including the root.
    pub fn container(&self, id: Id) -> Option<&Container> {
        container_at(&self.root, &self.parents, id)
    }

    /// Finds a container anywhere in the tree, including the root, with its depth.
    ///
    /// The root is depth one; `None` for an id that names a leaf, an id the tree does not hold and
    /// a chain deeper than [`Project::MAX_ASSEMBLY_DEPTH`].
    pub(crate) fn container_with_depth(&self, id: Id) -> Option<(u32, &Container)> {
        let path = chain(&self.parents, self.root.id(), id)?;
        Some((path.depth(), container_path(&self.root, path.as_slice())?))
    }

    /// The depth of a node: the number of containers from the root down to it, the root being one.
    ///
    /// `None` for an unknown id. The number is the one [`Project::MAX_ASSEMBLY_DEPTH`] bounds, so a
    /// command that plans to nest one level deeper asks here instead of counting a walk.
    pub(crate) fn depth_of(&self, id: Id) -> Option<u32> {
        let path = chain(&self.parents, self.root.id(), id)?;
        Some(path.depth())
    }

    /// The name a new child of `container` takes when it would be called `base`.
    ///
    /// Siblings never share a name, so a wall of five identical spheres reads *Sphere*, *Sphere 2*,
    /// *Sphere 3* in the tree, the card and the undo history instead of five rows a reader cannot
    /// tell apart (X63). The number is decided on read, from the children the container holds now:
    /// nothing rewrites a stored name, a name the user typed stays theirs, and a number a rename or
    /// a delete freed is used again. A parent that is not a container keeps the base name.
    pub fn unique_child_name(&self, parent: Id, base: &str) -> String {
        let Some(container) = self.container(parent) else {
            return base.to_owned();
        };
        let children = container.children();
        let taken = |name: &str| children.iter().any(|child| child.name() == name);
        if !taken(base) {
            return base.to_owned();
        }
        // `children.len()` names are taken at most, so one of the next few numbers is always free;
        // the bound keeps a hostile document from making the search unbounded.
        for number in 2..=children.len().saturating_add(2) {
            let candidate = format!("{base} {number}");
            if !taken(&candidate) {
                return candidate;
            }
        }
        base.to_owned()
    }

    /// Whether the id names a container or a panel.
    pub fn is_container(&self, id: Id) -> bool {
        self.container(id).is_some()
    }

    /// Whether the id names a container marked as a furniture component.
    pub fn is_component(&self, id: Id) -> bool {
        id != self.root.id() && self.container(id).is_some_and(Container::is_component)
    }

    /// Finds a panel anywhere in the tree.
    pub fn panel(&self, id: Id) -> Option<&Panel> {
        self.node(id)?.as_panel()
    }

    /// Finds a panel for mutation, with its depth.
    pub(crate) fn panel_mut(&mut self, id: Id) -> Option<(u32, &mut Panel)> {
        let depth = self.depth_of(id)?;
        let panel = self.node_mut(id)?.as_panel_mut()?;
        Some((depth, panel))
    }

    /// Finds a bent panel anywhere in the tree.
    pub fn bent_panel(&self, id: Id) -> Option<&BentPanel> {
        self.node(id)?.as_bent_panel()
    }

    /// Finds a bent panel for mutation, with its depth.
    pub(crate) fn bent_panel_mut(&mut self, id: Id) -> Option<(u32, &mut BentPanel)> {
        let depth = self.depth_of(id)?;
        let panel = self.node_mut(id)?.as_bent_panel_mut()?;
        Some((depth, panel))
    }

    /// Finds a geometry object anywhere in the tree.
    pub fn object(&self, id: Id) -> Option<&Object> {
        self.node(id)?.as_object()
    }

    /// Finds an authored camera anywhere in the tree.
    pub fn camera(&self, id: Id) -> Option<&CameraNode> {
        self.node(id)?.as_camera()
    }

    /// Finds an authored light anywhere in the tree.
    pub fn light(&self, id: Id) -> Option<&LightNode> {
        self.node(id)?.as_light()
    }

    /// Whether `id` names an instance of a catalogue item.
    pub fn is_instance(&self, id: Id) -> bool {
        self.instance(id).is_some()
    }

    /// Finds an instance of a catalogue item anywhere in the tree.
    pub fn instance(&self, id: Id) -> Option<&Instance> {
        self.node(id)?.as_instance()
    }

    /// The camera the scene is rendered from, or `None` for the built-in camera.
    pub const fn active_camera(&self) -> Option<Id> {
        self.active_camera
    }

    /// Finds a panel or a nested container below the root.
    ///
    /// The root container is not a [`Node`]; use [`Project::container`] with the root id to reach
    /// it.
    pub fn node(&self, id: Id) -> Option<&Node> {
        node_at(&self.root, &self.parents, id)
    }

    /// The id of the container that directly owns `id`, or `None` for the root and unknown ids.
    pub fn parent_of(&self, id: Id) -> Option<Id> {
        self.parents.get(&id).copied()
    }

    /// The given nodes that have no ancestor in the same list, in their original order.
    ///
    /// Unknown ids are skipped and a repeated id is kept once. The root counts as a top-most node;
    /// callers that cannot move it filter it out themselves. A multi-selection transform uses this
    /// so a moved container is not moved again through one of its descendants.
    pub fn top_most_nodes(&self, ids: &[Id]) -> Vec<Id> {
        let selected: HashSet<Id> = ids.iter().copied().filter(|id| self.contains_node(*id)).collect();
        let mut kept = HashSet::new();
        let mut top_most = Vec::new();
        for id in ids {
            if !selected.contains(id) || !kept.insert(*id) {
                continue;
            }
            let mut ancestor = self.parent_of(*id);
            let covered = loop {
                let Some(current) = ancestor else {
                    break false;
                };
                if selected.contains(&current) {
                    break true;
                }
                ancestor = self.parent_of(current);
            };
            if !covered {
                top_most.push(*id);
            }
        }
        top_most
    }

    /// Whether the id names the root or any node below it.
    ///
    /// Every node kind counts: a container, a panel, an object, a camera or a light. The root is
    /// included because it owns the document frame.
    pub fn contains_node(&self, id: Id) -> bool {
        id == self.root.id() || self.node(id).is_some()
    }

    /// The world placement of a node: every placement from the root down to it, composed.
    ///
    /// The root contributes its own placement, which is normally the identity. Returns `None` for
    /// an unknown id or a tree deeper than [`Project::MAX_ASSEMBLY_DEPTH`].
    pub fn world_placement(&self, id: Id) -> Option<Placement> {
        self.world_placement_with(id, &[])
    }

    /// The world placement of a node when `overrides` replace the stored placements they name.
    ///
    /// A placement write is refused before it lands, and the refusal has to measure the box the node
    /// *would* carry: this is that measurement (`Project::resting_conflict`). An override of an
    /// ancestor composes with the overrides below it, so a batch that names a container and one of
    /// its children is measured as the tree would hold them afterwards. An override naming the root is
    /// ignored: the root's placement is the world frame, and no command writes it.
    pub fn world_placement_with(&self, id: Id, overrides: &[(Id, Placement)]) -> Option<Placement> {
        // The world frame is the root's own placement, and no command writes it: an override that
        // names the root is a contradiction, not a placement.
        let root_world = self.root.placement();
        let root_own = overrides
            .iter()
            .find(|(node_id, _)| *node_id == self.root.id())
            .map_or_else(|| self.root.placement(), |(_, placement)| *placement);
        if root_own != root_world {
            return None;
        }
        let path = chain(&self.parents, self.root.id(), id)?;
        let mut world = root_world;
        let mut level: Option<&Container> = None;
        let mut last: Option<&Node> = None;
        for step in path.as_slice().iter().skip(1) {
            let children = level.map_or_else(|| self.root.children(), Container::children);
            let node = children.iter().find(|child| child.id() == *step)?;
            let own = overrides
                .iter()
                .find(|(node_id, _)| node_id == step)
                .map_or_else(|| node.placement(), |(_, placement)| *placement);
            world = Placement::compose(world, own).ok()?;
            last = Some(node);
            level = node.as_container();
        }
        // A panel's stored placement stands the node's own frame; the declared type's stance turns
        // the panel-local frame into it, so the world frame of the panel's geometry composes the
        // stance last (U139).
        if let Some(Node::Panel(panel)) = last {
            world = Placement::compose(world, panel.kind().stance()).ok()?;
        }
        if let Some(Node::BentPanel(panel)) = last {
            world = Placement::compose(world, panel.kind().stance()).ok()?;
        }
        Some(world)
    }

    /// The world transform of a node as a 4×4 row-major matrix in millimetres.
    ///
    /// The rotation columns and the translation of [`Self::world_placement`], with the bottom row
    /// `[0, 0, 0, 1]`, so a script can multiply a local point by one matrix without recomposing the
    /// placement. A panel's stance is part of the world placement and therefore of the matrix.
    pub fn world_matrix(&self, id: Id) -> Option<[[f64; 4]; 4]> {
        let placement = self.world_placement(id)?;
        let rotation = placement.rotation();
        let x = rotation * DVec3::X;
        let y = rotation * DVec3::Y;
        let z = rotation * DVec3::Z;
        let t = placement.translation();
        Some([[x.x, y.x, z.x, t.x], [x.y, y.y, z.y, t.y], [x.z, y.z, z.z, t.z], [0.0, 0.0, 0.0, 1.0]])
    }

    /// The same world placement expressed in `parent`'s frame.
    ///
    /// `inverse(parent_world) ∘ world`. The root's world placement is normally the identity, so a
    /// placement converted through the root comes back unchanged. A caller that knows a work-plane
    /// frame only in world space converts it here before handing it to a command that stores a
    /// placement relative to the parent.
    ///
    /// Returns [`ProjectError::NodeNotFound`] when `parent` is not in the tree and
    /// [`ProjectError::PlacementCompose`] when the parent frame or the world placement is not a
    /// rigid transform.
    pub fn placement_in_parent(&self, parent: Id, world: Placement) -> Result<Placement, ProjectError> {
        let parent_world = self.world_placement(parent).ok_or(ProjectError::NodeNotFound { id: parent })?;
        let parent_inverse = parent_world.inverse().map_err(|_| ProjectError::PlacementCompose { id: parent })?;
        Placement::compose(parent_inverse, world).map_err(|_| ProjectError::PlacementCompose { id: parent })
    }

    /// The ids of the nodes that produce geometry at or below `id`, in tree order.
    ///
    /// A panel and an object both produce a drawable, so each yields itself; a container yields
    /// every geometry node in its subtree. Cameras and lights carry no geometry and are skipped.
    /// Returns `None` for an unknown id; the list is empty for a container with no geometry.
    pub fn geometry_ids_under(&self, id: Id) -> Option<Vec<Id>> {
        fn collect(children: &[Node], ids: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                match child {
                    Node::Panel(panel) => ids.push(panel.id()),
                    Node::BentPanel(panel) => ids.push(panel.id()),
                    Node::Object(object) => ids.push(object.id()),
                    Node::Container(container) => collect(container.children(), ids, depth.saturating_add(1)),
                    Node::Instance(instance) => ids.push(instance.id()),
                    Node::Camera(_) | Node::Light(_) | Node::Drilling(_) => {}
                }
            }
        }

        if self.panel(id).is_some() || self.object(id).is_some() || self.instance(id).is_some() {
            return Some(vec![id]);
        }
        let container = self.container(id)?;
        let mut ids = Vec::new();
        collect(container.children(), &mut ids, 0);
        Some(ids)
    }

    /// The ids of the drilling segments at or below `id`, in tree order.
    ///
    /// A line is not geometry — it draws no solid — but it *is* drawn: the viewport carries its axis
    /// as a line chain, so a drag preview moves it with the drawables of the same node. This is the
    /// list a preview hands the frame for that reason. Returns `None` for an unknown id; the list is
    /// empty for a container with no line.
    pub fn drilling_ids_under(&self, id: Id) -> Option<Vec<Id>> {
        fn collect(children: &[Node], ids: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                match child {
                    Node::Drilling(segment) => ids.push(segment.id()),
                    Node::Container(container) => collect(container.children(), ids, depth.saturating_add(1)),
                    Node::Panel(_)
                    | Node::BentPanel(_)
                    | Node::Object(_)
                    | Node::Instance(_)
                    | Node::Camera(_)
                    | Node::Light(_) => {}
                }
            }
        }

        if let Some(segment) = self.drilling(id) {
            return Some(vec![segment.id()]);
        }
        let container = self.container(id)?;
        let mut ids = Vec::new();
        collect(container.children(), &mut ids, 0);
        Some(ids)
    }

    /// The ids of the authored cameras in the tree, in tree order.
    ///
    /// Cameras are not geometry and draw no solid, so they have their own walk: the render place's
    /// camera selector lists exactly these, and a camera outside the tree can never be chosen.
    pub fn camera_ids(&self) -> Vec<Id> {
        fn collect(children: &[Node], ids: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                match child {
                    Node::Camera(camera) => ids.push(camera.id()),
                    Node::Container(container) => collect(container.children(), ids, depth.saturating_add(1)),
                    Node::Panel(_)
                    | Node::BentPanel(_)
                    | Node::Object(_)
                    | Node::Instance(_)
                    | Node::Light(_)
                    | Node::Drilling(_) => {}
                }
            }
        }
        let mut ids = Vec::new();
        collect(self.root.children(), &mut ids, 0);
        ids
    }

    /// The ids of the light nodes at or below `id`, in tree order.
    ///
    /// A light draws no solid, but a rectangular one draws its face and every light draws its glyph:
    /// the pane is a frame drawable (and its outline a line chain) carrying the light's own id, so a
    /// drag preview moves the symbol when this list travels with the drawables. Returns `None` for an
    /// unknown id; the list is empty for a container with no light.
    pub fn light_ids_under(&self, id: Id) -> Option<Vec<Id>> {
        fn collect(children: &[Node], ids: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                match child {
                    Node::Light(light) => ids.push(light.id()),
                    Node::Container(container) => collect(container.children(), ids, depth.saturating_add(1)),
                    Node::Panel(_)
                    | Node::BentPanel(_)
                    | Node::Object(_)
                    | Node::Instance(_)
                    | Node::Camera(_)
                    | Node::Drilling(_) => {}
                }
            }
        }

        if let Some(light) = self.light(id) {
            return Some(vec![light.id()]);
        }
        let container = self.container(id)?;
        let mut ids = Vec::new();
        collect(container.children(), &mut ids, 0);
        Some(ids)
    }

    /// The ids of the camera nodes at or below `id`, in tree order.
    ///
    /// A camera is drawn as a depth-tested polyline figure in the viewport, carrying its own id, so
    /// a drag preview moves its chain with the drawables of the same node (U212). Returns `None` for
    /// an unknown id; the list is empty for a container with no camera.
    pub fn camera_ids_under(&self, id: Id) -> Option<Vec<Id>> {
        fn collect(children: &[Node], ids: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                match child {
                    Node::Camera(camera) => ids.push(camera.id()),
                    Node::Container(container) => collect(container.children(), ids, depth.saturating_add(1)),
                    Node::Panel(_)
                    | Node::BentPanel(_)
                    | Node::Object(_)
                    | Node::Instance(_)
                    | Node::Light(_)
                    | Node::Drilling(_) => {}
                }
            }
        }

        if let Some(camera) = self.camera(id) {
            return Some(vec![camera.id()]);
        }
        let container = self.container(id)?;
        let mut ids = Vec::new();
        collect(container.children(), &mut ids, 0);
        Some(ids)
    }

    /// The parent-frame position of the node's local zero, the point its content is written around.
    ///
    /// The origin is implicit in [`Placement::translation`]: it is not a separately stored field.
    /// Moving a node changes this position; re-anchoring the content changes how the vertices are
    /// written around it (`rebase_origin_at`). The root defines the world frame and returns its own
    /// placement. Returns `None` for an unknown id.
    pub fn origin_local(&self, id: Id) -> Option<DVec3> {
        if id == self.root.id() {
            return Some(self.root.placement().translation());
        }
        Some(self.node(id)?.placement().translation())
    }

    /// The world-space position of the node's local zero, composed from the root.
    ///
    /// This is the world point the inspector labels *World origin*. Returns `None` for an unknown id.
    pub fn origin_world(&self, id: Id) -> Option<DVec3> {
        Some(self.world_placement(id)?.translation())
    }

    /// The stored pivot of a node, as an exact offset from its origin.
    ///
    /// A panel always returns zero: its pivot is derived from its base corner (ADR 0083). A
    /// container or an object may author a non-zero offset; a group's translation is the centre of
    /// its children's union and its offset starts at zero. The root is not selectable and always
    /// returns zero. Returns `None` for an unknown id.
    pub fn pivot_local(&self, id: Id) -> Option<PivotLocal> {
        if id == self.root.id() {
            return Some(self.root.pivot_local());
        }
        match self.node(id)? {
            Node::Panel(panel) => Some(panel.pivot_local()),
            Node::BentPanel(panel) => Some(panel.pivot_local()),
            Node::Container(container) => Some(container.pivot_local()),
            Node::Object(object) => Some(object.pivot_local()),
            Node::Camera(camera) => Some(camera.pivot_local()),
            Node::Light(light) => Some(light.pivot_local()),
            Node::Instance(instance) => Some(instance.pivot_local()),
            Node::Drilling(drilling) => Some(drilling.pivot_local()),
        }
    }

    /// The stored pivot as millimetres from the origin, for gizmos and tests.
    pub fn pivot_local_mm(&self, id: Id) -> Option<DVec3> {
        Some(self.pivot_local(id)?.to_local())
    }

    /// The manipulation pivot in world space: [`Self::pivot_local`] through the node's world placement.
    ///
    /// Both the translate and the rotate gizmo draw and rotate around this point. Returns `None` for
    /// an unknown id.
    pub fn pivot_world(&self, id: Id) -> Option<DVec3> {
        let local = self.pivot_local_mm(id)?;
        Some(self.world_placement(id)?.transform_point(local))
    }

    /// The axis-aligned box a node occupies, `(min, max)` in millimetres in its own frame.
    ///
    /// A panel's box is its nominal rectangle times its last known thickness, a body's is the bounds
    /// of its own geometry, and a container's — the root and a product included — is the union of
    /// the boxes below it, each transformed by its placement relative to the container. A camera, a
    /// light and a container with no geometry below it occupy no box and answer `None`.
    pub fn bounds_local(&self, id: Id) -> Option<(DVec3, DVec3)> {
        if let Some(panel) = self.panel(id) {
            let size = panel.nominal_size();
            let max = DVec3::new(
                size.length().millimetres_f64(),
                size.width().millimetres_f64(),
                panel.last_known_thickness().millimetres_f64(),
            );
            return Some((DVec3::ZERO, max));
        }
        if let Some(object) = self.object(id) {
            return object_bounds_mm(object.geometry());
        }
        if let Some(instance) = self.instance(id) {
            let bounds = instance.last_known_bounds()?;
            let point = |values: [f64; 3]| DVec3::new(values[0], values[1], values[2]);
            return Some((point(bounds.min_mm()), point(bounds.max_mm())));
        }
        let (_, container) = self.container_with_depth(id)?;
        panel_bounds(container.children(), Placement::IDENTITY, 0)
    }

    /// The axis-aligned box a node occupies in world millimetres.
    ///
    /// The local box's eight corners through the node's world placement — a panel's stance
    /// included — and the tightest box around them, so a turned node answers the box it really
    /// stands in. A node with no geometry answers `None`.
    pub fn bounds_world(&self, id: Id) -> Option<(DVec3, DVec3)> {
        let (min, max) = self.bounds_local(id)?;
        let placement = self.world_placement(id)?;
        let mut low = DVec3::splat(f64::INFINITY);
        let mut high = DVec3::splat(f64::NEG_INFINITY);
        for x in [min.x, max.x] {
            for y in [min.y, max.y] {
                for z in [min.z, max.z] {
                    let corner = placement.transform_point(DVec3::new(x, y, z));
                    low = low.min(corner);
                    high = high.max(corner);
                }
            }
        }
        (low.is_finite() && high.is_finite()).then_some((low, high))
    }

    /// The centre of the node's local axis-aligned bounding box, in its own frame.
    ///
    /// The centre of [`Self::bounds_local`], so the two cannot disagree about where a node stands.
    pub fn bounds_center_local(&self, id: Id) -> Option<DVec3> {
        let (min, max) = self.bounds_local(id)?;
        Some((min + max) * 0.5)
    }

    /// The property bag of a node, including the root.
    pub fn properties(&self, id: Id) -> Option<&Properties> {
        if id == self.root.id() {
            return Some(self.root.properties());
        }
        match self.node(id)? {
            Node::Container(container) => Some(container.properties()),
            Node::Panel(panel) => Some(panel.properties()),
            Node::BentPanel(panel) => Some(panel.properties()),
            Node::Object(object) => Some(object.properties()),
            Node::Camera(camera) => Some(camera.properties()),
            Node::Light(light) => Some(light.properties()),
            Node::Instance(instance) => Some(instance.properties()),
            Node::Drilling(drilling) => Some(drilling.properties()),
        }
    }

    /// Whether the node carries the saved cutaway flag (U175).
    pub fn cutaway(&self, id: Id) -> bool {
        self.properties(id).is_some_and(Properties::cutaway)
    }

    /// Whether the node is marked as a compartment — a section of a case (Q1).
    pub fn is_compartment(&self, id: Id) -> bool {
        self.properties(id).is_some_and(Properties::compartment)
    }

    /// Whether the node is frozen by hand, so the parent's rebuild skips it (Q1).
    pub fn is_manual(&self, id: Id) -> bool {
        self.properties(id).is_some_and(Properties::manual)
    }

    /// The kind of prototype that built the node, from the reserved `prototype.kind` key (Q1).
    ///
    /// The kind lives on the node, so it reads while the prototype library holding the recipe is
    /// missing; `None` when the key is absent.
    pub fn prototype_kind(&self, id: Id) -> Option<PrototypeKind> {
        self.properties(id).and_then(Properties::prototype_kind)
    }

    /// Whether a cutaway flag fires for a frame with the camera at `eye` (U175).
    ///
    /// Only a node with the saved cutaway flag can be cut: its own local `+Z` is its outer side,
    /// and a camera eye carried into the node's frame answers true when its local z lies above the
    /// node's own box's maximum z — beyond the outer face of a wall panel or of a wall group. A node
    /// without the flag, without a box or seen from the room side answers false, so the frame follows
    /// the camera with no document write. The viewport omits the node's branch; the final render
    /// keeps it and marks its drawables hidden from its camera rays alone (U211).
    pub fn cutaway_omits(&self, id: Id, eye: DVec3) -> bool {
        if !self.cutaway(id) {
            return false;
        }
        let Some((_, max)) = self.bounds_local(id) else {
            return false;
        };
        let Some(placement) = self.world_placement(id) else {
            return false;
        };
        let Ok(world_inverse) = placement.inverse() else {
            return false;
        };
        let local = world_inverse.transform_point(eye);
        local.is_finite() && local.z > max.z
    }

    /// The class stored on a node; unclassified when the node has no class.
    pub fn class(&self, id: Id) -> Option<ClassCode> {
        match self.properties(id)?.get(SYSTEM_CLASS) {
            Some(PropertyValue::Class { value }) => Some(*value),
            Some(_) => None,
            None => Some(ClassCode::UNCLASSIFIED),
        }
    }

    /// The nearest product at or above `id`, or `None` when the node is outside every product.
    ///
    /// The answer is computed by a walk and never stored, so no reference can go stale (ADR 0097).
    /// A part two levels down answers with the product that owns it, and a product answers with
    /// itself; physical containment is not kinship, so a piece standing in another's niche is not
    /// part of it.
    pub fn product_of(&self, id: Id) -> Option<Id> {
        let mut current = Some(id);
        while let Some(id) = current {
            if self.container(id).is_some_and(Container::is_product) {
                return Some(id);
            }
            current = self.parent_of(id);
        }
        None
    }

    /// Every product in the tree, in tree order.
    pub fn products(&self) -> Vec<Id> {
        fn walk(children: &[Node], found: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                if let Node::Container(container) = child {
                    if container.is_product() {
                        found.push(container.id());
                    }
                    walk(container.children(), found, depth.saturating_add(1));
                }
            }
        }
        let mut found = Vec::new();
        walk(self.root.children(), &mut found, 1);
        found
    }

    /// The placement a newly created product takes in the root's frame.
    ///
    /// An empty scene puts it at the origin, on the floor. Otherwise it stands beside the nearest
    /// product, on the floor, clear of every product's envelope: a reserved space that overlapped
    /// another would make the two pieces ambiguous from the first frame. Beyond the nearest piece
    /// the candidate slides along +X until no envelope overlaps it, so the answer depends only on
    /// the document and never on the order the products were authored in.
    ///
    /// The envelope stands on its base-min corner, so the reserved box is `[0..W] x [0..D] x
    /// [0..H]` in its own frame (ADR 0097, ADR 0101). Every distance is measured in world
    /// millimetres, because a product may be turned or hang off the floor, and the result is
    /// converted back into the root's frame at the end.
    pub fn product_placement(&self, envelope: Envelope) -> Placement {
        let products = self.product_boxes();
        let root_inverse = self.root.placement().inverse().unwrap_or(Placement::IDENTITY);
        let Some(nearest) = nearest_box(&products, self.root.placement().translation()) else {
            return Placement::IDENTITY;
        };
        let size =
            DVec3::new(envelope.x().millimetres_f64(), envelope.y().millimetres_f64(), envelope.z().millimetres_f64());
        // The newcomer stands beside the nearest piece, on the floor, its base-min corner on that
        // piece's near-left corner line.
        let mut min = DVec3::new(nearest.max.x, nearest.min.y, 0.0);
        let mut max = min + size;
        // Each pass pushes the candidate past every envelope it still overlaps; x only grows, so a
        // finite number of products settles in at most that many passes.
        for _ in 0..=products.len() {
            let mut moved = false;
            for box_ in &products {
                if !overlaps(min, max, box_) {
                    continue;
                }
                min.x = box_.max.x;
                max.x = min.x + size.x;
                moved = true;
            }
            if !moved {
                break;
            }
        }
        // A finite translation built from finite document data cannot fail; the fallback keeps a
        // corrupt coordinate from becoming a panic.
        Placement::new(root_inverse.transform_point(min), DQuat::IDENTITY).unwrap_or(Placement::IDENTITY)
    }

    /// The world-space box of every product envelope, in tree order.
    fn product_boxes(&self) -> Vec<ProductBox> {
        self.products()
            .into_iter()
            .filter_map(|id| {
                let envelope = self.container(id)?.envelope()?;
                let world = self.world_placement(id)?;
                ProductBox::of(envelope, world)
            })
            .collect()
    }

    /// Every node that names a render material, grouped by the reference it carries.
    ///
    /// A panel and an object take one record of the render's library each; a container, a camera and
    /// a light name none. The answer is a derivation and never a stored index: a record's own list is
    /// what a material's row counts, and what says a reference the library no longer holds is still
    /// in the scene. The names come along because the reader is a person deciding whether a record
    /// may go.
    pub fn nodes_by_material(&self) -> std::collections::BTreeMap<MaterialRef, Vec<(Id, &str)>> {
        fn collect<'a>(
            children: &'a [Node],
            found: &mut std::collections::BTreeMap<MaterialRef, Vec<(Id, &'a str)>>,
            depth: u32,
        ) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                let named = match child {
                    Node::Panel(panel) => Some((panel.id(), panel.render_appearance(), panel.name())),
                    Node::BentPanel(panel) => Some((panel.id(), panel.render_appearance(), panel.name())),
                    Node::Object(object) => Some((object.id(), object.render_appearance(), object.name())),
                    Node::Container(container) => {
                        collect(container.children(), found, depth.saturating_add(1));
                        None
                    }
                    Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => None,
                };
                if let Some((id, Some(appearance), name)) = named {
                    found.entry(appearance.base()).or_default().push((id, name));
                    if let Some(finish) = appearance.finish()
                        && finish != appearance.base()
                    {
                        found.entry(finish).or_default().push((id, name));
                    }
                }
            }
        }

        let mut found = std::collections::BTreeMap::new();
        collect(self.root.children(), &mut found, 0);
        found
    }

    /// Selects the nodes that match a query, in tree order.
    pub fn query(&self, query: &NodeQuery) -> Vec<Id> {
        fn matches(properties: &Properties, kind: StructuralKind, query: &NodeQuery) -> bool {
            if let Some(wanted) = query.kind()
                && wanted != kind
            {
                return false;
            }
            if let Some(wanted) = query.class() {
                let found = match properties.get(SYSTEM_CLASS) {
                    Some(PropertyValue::Class { value }) => *value,
                    _ => ClassCode::UNCLASSIFIED,
                };
                if !found.is_ancestor_or_self(wanted) {
                    return false;
                }
            }
            if let Some(predicate) = query.property()
                && properties.get(predicate.key()) != Some(predicate.value())
            {
                return false;
            }
            true
        }
        fn walk(children: &[Node], query: &NodeQuery, ids: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                match child {
                    Node::Container(container) => {
                        if matches(container.properties(), StructuralKind::Container, query) {
                            ids.push(container.id());
                        }
                        walk(container.children(), query, ids, depth.saturating_add(1));
                    }
                    Node::Panel(panel) => {
                        if matches(panel.properties(), StructuralKind::Panel, query) {
                            ids.push(panel.id());
                        }
                    }
                    Node::BentPanel(panel) => {
                        if matches(panel.properties(), StructuralKind::Panel, query) {
                            ids.push(panel.id());
                        }
                    }
                    Node::Object(object) => {
                        if matches(object.properties(), StructuralKind::Object, query) {
                            ids.push(object.id());
                        }
                    }
                    Node::Camera(camera) => {
                        if matches(camera.properties(), StructuralKind::Camera, query) {
                            ids.push(camera.id());
                        }
                    }
                    Node::Light(light) => {
                        if matches(light.properties(), StructuralKind::Light, query) {
                            ids.push(light.id());
                        }
                    }
                    Node::Instance(instance) => {
                        if matches(instance.properties(), StructuralKind::Instance, query) {
                            ids.push(instance.id());
                        }
                    }
                    Node::Drilling(drilling) => {
                        if matches(drilling.properties(), StructuralKind::Drilling, query) {
                            ids.push(drilling.id());
                        }
                    }
                }
            }
        }
        let mut ids = Vec::new();
        walk(self.root.children(), query, &mut ids, 1);
        ids
    }

    /// Whether `id` is `root` itself or stands at or below it, bounded by the document's nesting limit.
    pub fn is_in_subtree(&self, id: Id, root: Id) -> bool {
        let mut current = Some(id);
        let mut depth = 0_u32;
        while let Some(node) = current {
            if node == root {
                return true;
            }
            if depth >= Self::MAX_ASSEMBLY_DEPTH {
                break;
            }
            depth = depth.saturating_add(1);
            current = self.parent_of(node);
        }
        false
    }

    /// The structural kind a node below the root has, by its id.
    ///
    /// `None` for an unknown id and for the root, which is no [`Node`] variant.
    pub fn structural_kind(&self, id: Id) -> Option<StructuralKind> {
        Some(structural_kind_of(self.node(id)?))
    }

    /// The entry of one node below the root, as the tree walk sees it.
    ///
    /// `None` for the root, an unknown id and a leaf beyond the assembly depth; a caller that asks
    /// about one node does not have to carry the whole list.
    pub fn node_entry(&self, id: Id) -> Option<NodeEntry> {
        if id == self.root.id() {
            return None;
        }
        self.node_entries().into_iter().find(|entry| entry.id == id)
    }

    /// Every node below the root in tree order, with the container that owns it and the top-level
    /// group it stands in (U172).
    ///
    /// The root itself is not a row: a report lists the nodes the tree holds. A container directly
    /// below the root is its own group and every node inside it names that container as its group;
    /// a leaf directly below the root stands in no group. The walk is bounded by the document's own
    /// nesting limit.
    pub fn node_entries(&self) -> Vec<NodeEntry> {
        fn walk(children: &[Node], parent: Id, group: Option<Id>, entries: &mut Vec<NodeEntry>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                let kind = structural_kind_of(child);
                let entry_group = match child {
                    Node::Container(container) if depth == 1 => Some(container.id()),
                    _ => group,
                };
                entries.push(NodeEntry { id: child.id(), parent, group: entry_group, kind });
                if let Node::Container(container) = child {
                    walk(container.children(), container.id(), entry_group, entries, depth.saturating_add(1));
                }
            }
        }
        let mut entries = Vec::new();
        walk(self.root.children(), self.root.id(), None, &mut entries, 1);
        entries
    }

    /// The payload kind of an object's geometry, when the id names an object (U172).
    pub fn geometry_kind(&self, id: Id) -> Option<GeometryKind> {
        self.object(id).map(|object| object.geometry().kind())
    }

    /// The catalogue record a panel is made from, when the panel names one.
    ///
    /// A board's `ItemId` is what a command names the material by, and the word the report
    /// prints; an object and a container name no catalogue material.
    pub fn node_material(&self, id: Id) -> Option<ItemId> {
        self.panel(id).and_then(Panel::material)
    }

    /// The render material a node wears, when one is assigned.
    ///
    /// A panel and an object are the two nodes that draw a surface and therefore wear one; a
    /// container, a camera, a light and a drilling name none.
    pub fn node_render_material(&self, id: Id) -> Option<MaterialRef> {
        match self.node(id)? {
            Node::Panel(panel) => panel.render_material(),
            Node::BentPanel(panel) => panel.render_material(),
            Node::Object(object) => object.render_material(),
            Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) | Node::Container(_) => None,
        }
    }

    /// The render appearance a node wears: a base and an optional finish, when it is a panel or an
    /// object that names one (N45).
    pub fn node_render_appearance(&self, id: Id) -> Option<crate::Appearance> {
        match self.node(id)? {
            Node::Panel(panel) => panel.render_appearance(),
            Node::BentPanel(panel) => panel.render_appearance(),
            Node::Object(object) => object.render_appearance(),
            Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) | Node::Container(_) => None,
        }
    }

    /// Whether the node is one that wears a render material: a panel or an object.
    pub fn takes_render_material(&self, id: Id) -> bool {
        matches!(self.node(id), Some(Node::Panel(_) | Node::BentPanel(_) | Node::Object(_)))
    }

    /// The import leftover class a node belongs to, if any (U172, U174).
    ///
    /// The classes are exclusive, so every node is counted once: a container with no child is an
    /// empty container, a flat drawing that is closed is a closed path, a feature body whose
    /// extrusion is degenerate is one, and a baked mesh is a micro mesh or a flat fragment by the
    /// order the thresholds are read. Everything else — a panel, a camera, a light, an instance, a
    /// drilling, a plain body, a large mesh and an open path — is no leftover.
    pub fn leftover(&self, id: Id) -> Option<Leftover> {
        if let Some(container) = self.container(id) {
            if id != self.root.id() && container.children().is_empty() {
                return Some(Leftover::EmptyContainer);
            }
            return None;
        }
        let Node::Object(object) = self.node(id)? else {
            return None;
        };
        let geometry = object.geometry();
        match geometry {
            Geometry::Path(path) => path.is_closed().then_some(Leftover::ClosedPath),
            Geometry::Contours(_) => Some(Leftover::ClosedPath),
            Geometry::Constructive(_) => {
                let (min, max) = object_bounds_mm(geometry)?;
                let (across_x, across_y, height) = (max.x - min.x, max.y - min.y, max.z - min.z);
                let degenerate = height < DEGENERATE_EXTRUSION_HEIGHT_MM
                    || across_x < DEGENERATE_PATH_SIDE_MM
                    || across_y < DEGENERATE_PATH_SIDE_MM
                    || across_x.max(across_y) < DEGENERATE_PATH_MM;
                degenerate.then_some(Leftover::DegenerateExtrusion)
            }
            Geometry::Mesh(asset) => {
                let (min, max) = object_bounds_mm(geometry)?;
                let sides = [max.x - min.x, max.y - min.y, max.z - min.z];
                let largest = sides.into_iter().fold(0.0_f64, f64::max);
                let smallest = sides.into_iter().fold(f64::INFINITY, f64::min);
                let vertices = asset.as_mesh().positions().len();
                if largest < SMALL_MESH_MM || vertices <= SMALL_MESH_VERTICES {
                    Some(Leftover::SmallMesh)
                } else if smallest < FLAT_FRAGMENT_THICKNESS_MM && largest < FLAT_FRAGMENT_MAX_SIDE_MM {
                    Some(Leftover::FlatFragment)
                } else {
                    None
                }
            }
            Geometry::Primitive(_) | Geometry::Profile(_) => None,
        }
    }
}

/// The structural kind of one node, as a report names it.
const fn structural_kind_of(node: &Node) -> StructuralKind {
    match node {
        Node::Container(_) => StructuralKind::Container,
        Node::Panel(_) | Node::BentPanel(_) => StructuralKind::Panel,
        Node::Object(_) => StructuralKind::Object,
        Node::Camera(_) => StructuralKind::Camera,
        Node::Light(_) => StructuralKind::Light,
        Node::Instance(_) => StructuralKind::Instance,
        Node::Drilling(_) => StructuralKind::Drilling,
    }
}

/// One node below the root, with the container that owns it and the top-level group it stands in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeEntry {
    /// The node the walk reached.
    pub id: Id,
    /// The container that directly owns it: the root for a top-level node.
    pub parent: Id,
    /// The container directly below the root that holds it: a top-level container is its own
    /// group, a deeper node names its ancestor, and a leaf directly below the root stands in none.
    pub group: Option<Id>,
    /// The node's structural kind.
    pub kind: StructuralKind,
}

/// The class of import leftover a node belongs to (U172, U174).
///
/// The classes are exclusive: a node is classified once, in the order [`Project::leftover`] reads
/// them, so the summary counts every garbage node of the scene exactly once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leftover {
    /// A container below the root holding no child.
    EmptyContainer,
    /// A flat drawing that is closed: a closed path or a contour set, with no solid.
    ClosedPath,
    /// A feature body whose extrusion is degenerate: too flat, too narrow or too small (U172).
    DegenerateExtrusion,
    /// A baked mesh that is a micro mesh: under the small side, or a shard of four corners or fewer.
    SmallMesh,
    /// A baked mesh that is a thin sheet fragment under the flat side limit.
    FlatFragment,
}

impl Leftover {
    /// Every class, in the order a summary prints them.
    pub const ALL: [Self; 5] =
        [Self::ClosedPath, Self::SmallMesh, Self::FlatFragment, Self::DegenerateExtrusion, Self::EmptyContainer];

    /// The stable word a row flags a leftover with.
    pub const fn word(self) -> &'static str {
        match self {
            Self::EmptyContainer => "empty_container",
            Self::ClosedPath => "closed_path",
            Self::DegenerateExtrusion => "degenerate_extrusion",
            Self::SmallMesh => "mesh_under_5mm",
            Self::FlatFragment => "flat_fragment",
        }
    }

    /// The key the summary counts this class under.
    pub const fn count_key(self) -> &'static str {
        match self {
            Self::EmptyContainer => "empty_containers",
            Self::ClosedPath => "closed_paths",
            Self::DegenerateExtrusion => "degenerate_extrusions",
            Self::SmallMesh => "meshes_under_5mm",
            Self::FlatFragment => "flat_fragments",
        }
    }
}

/// Largest side of a baked mesh that still counts as a micro mesh, in millimetres (U172).
///
/// The threshold table of the leftover rules: U172 and U174 read the same numbers, so the query
/// and the inspector cannot disagree about what counts as garbage.
pub const SMALL_MESH_MM: f64 = 5.0;

/// Fewest corners of a baked mesh that is a solid part rather than a single shard.
pub const SMALL_MESH_VERTICES: usize = 4;

/// Thickness under which a small baked mesh counts as a flat sheet fragment, in millimetres.
pub const FLAT_FRAGMENT_THICKNESS_MM: f64 = 0.05;

/// Largest side a flat baked mesh may have and still count as a sheet fragment, in millimetres.
pub const FLAT_FRAGMENT_MAX_SIDE_MM: f64 = 20.0;

/// Extrusion height under which a feature body counts as a degenerate extrusion, in millimetres.
pub const DEGENERATE_EXTRUSION_HEIGHT_MM: f64 = 2.0;

/// Path side under which a feature body counts as a degenerate extrusion, in millimetres.
pub const DEGENERATE_PATH_SIDE_MM: f64 = 2.0;

/// Largest path side under which a feature body counts as a degenerate extrusion, in millimetres.
pub const DEGENERATE_PATH_MM: f64 = 5.0;

/// One product's authored box in world millimetres, as an axis-aligned box.
#[derive(Clone, Copy, Debug)]
struct ProductBox {
    min: DVec3,
    max: DVec3,
}

impl ProductBox {
    /// The world box of an envelope through its world placement.
    ///
    /// A turned piece no longer has axis-aligned sides, so its eight corners are collected and the
    /// tightest box around them is used: placement is used for containment, never for a decision a
    /// maker reads off an axis.
    fn of(envelope: &Envelope, world: Placement) -> Option<Self> {
        let size =
            DVec3::new(envelope.x().millimetres_f64(), envelope.y().millimetres_f64(), envelope.z().millimetres_f64());
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for x in [0.0, size.x] {
            for y in [0.0, size.y] {
                for z in [0.0, size.z] {
                    let corner = world.transform_point(DVec3::new(x, y, z));
                    if !corner.is_finite() {
                        return None;
                    }
                    min = min.min(corner);
                    max = max.max(corner);
                }
            }
        }
        Some(Self { min, max })
    }

    /// The squared distance from `point` to the box, zero inside it.
    fn distance_squared(self, point: DVec3) -> f64 {
        (point.clamp(self.min, self.max) - point).length_squared()
    }
}

/// The product whose box is nearest to `origin`; the first one in tree order wins a tie.
fn nearest_box(products: &[ProductBox], origin: DVec3) -> Option<ProductBox> {
    let mut nearest: Option<(f64, ProductBox)> = None;
    for box_ in products {
        let distance = box_.distance_squared(origin);
        if nearest.is_none_or(|(best, _)| distance < best) {
            nearest = Some((distance, *box_));
        }
    }
    nearest.map(|(_, box_)| box_)
}

/// Whether two boxes share a volume; touching faces are clear, not an overlap.
fn overlaps(min: DVec3, max: DVec3, other: &ProductBox) -> bool {
    min.x < other.max.x
        && other.min.x < max.x
        && min.y < other.max.y
        && other.min.y < max.y
        && min.z < other.max.z
        && other.min.z < max.z
}

#[cfg(test)]
mod tests {
    use geom::{DQuat, DVec3};
    use units::{Degrees, Length};

    use crate::fixtures::*;
    use crate::*;

    #[test]
    fn a_line_is_listed_under_the_container_it_belongs_to() {
        // A drilling is not geometry, but a drag preview moves its drawn chain with the drawables of
        // the same node, so the walk that answers "what moves" has a list of lines too (ADR 0290).
        let group = Container::new(Id::new(3).expect("id"), "Group", Placement::IDENTITY, Vec::new());
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, vec![group.into()]);
        let mut project = Project::new(root).expect("a project");
        let spec = DrillingSpec::new(
            None,
            Some(Bore::new(millimetres(5), BoreDepth::Blind(millimetres(10))).expect("a bore")),
            millimetres(10),
            true,
        )
        .expect("a line spec");
        let line = project
            .add_drilling(Id::new(3).expect("id"), "Confirmat", Placement::IDENTITY, spec)
            .expect("the line joins the group");
        assert_eq!(project.drilling_ids_under(Id::new(3).expect("id")), Some(vec![line]), "the group holds the line");
        assert_eq!(project.drilling_ids_under(Id::new(1).expect("id")), Some(vec![line]), "and so does the root");
        assert_eq!(project.drilling_ids_under(line), Some(vec![line]), "the line answers itself");
        assert_eq!(project.drilling_ids_under(Id::new(9_999).expect("an unknown id")), None, "an unknown id has none");
    }

    #[test]
    fn a_new_child_takes_the_first_name_no_sibling_carries() {
        let mut project = sample_project();
        let root = project.root().id();
        let sphere = Primitive::from_kind(PrimitiveKind::Sphere, millimetres(10)).expect("a sphere");
        let next = |project: &mut Project| {
            let name = project.unique_child_name(root, "Sphere");
            project
                .add_object(root, name.clone(), Placement::IDENTITY, Geometry::Primitive(sphere.clone()))
                .expect("the object joins the root");
            name
        };

        assert_eq!(next(&mut project), "Sphere", "the first object keeps the plain name");
        assert_eq!(next(&mut project), "Sphere 2", "the second one is numbered");
        assert_eq!(next(&mut project), "Sphere 3");

        // A freed number is used again: the names describe the tree, not a counter.
        let second = project
            .container(root)
            .and_then(|container| container.children().iter().find(|child| child.name() == "Sphere 2"))
            .map(|child| child.id())
            .expect("the second sphere");
        project.rename_node(second, "Ball").expect("a rename frees the number");
        assert_eq!(next(&mut project), "Sphere 2", "the freed number is taken again");
        assert_eq!(project.unique_child_name(Id::new(9_999).expect("an unknown id"), "Sphere"), "Sphere");
    }

    #[test]
    fn placement_in_parent_undoes_the_parent_frame() {
        let mut project = sample_project();
        let root = project.root().id();
        let drawer = Id::new(3).expect("drawer id");
        let world = Placement::IDENTITY
            .with_translation(millimetres(30), millimetres(-10), millimetres(5))
            .expect("a world placement");

        assert_eq!(project.placement_in_parent(root, world), Ok(world), "the root frame is the identity");

        let turned = Placement::IDENTITY
            .with_translation(millimetres(100), Length::ZERO, Length::ZERO)
            .and_then(|placement| {
                placement.with_rotation_euler(EulerAngles {
                    z: Degrees::from_millidegrees(90_000),
                    ..EulerAngles::default()
                })
            })
            .expect("a turned parent");
        project.set_node_placement(drawer, turned).expect("turn the drawer");

        let local = project.placement_in_parent(drawer, world).expect("the world frame in the parent");
        // The parent is at (100, 0, 0) turned +90° about Z, so in its frame the world placement
        // lands at (−10, 70, 5) and the world X axis points along its −Y axis.
        assert!((local.translation() - DVec3::new(-10.0, 70.0, 5.0)).length() < 1e-9, "was {local:?}");
        assert!((local.transform_vector(DVec3::X) - DVec3::new(0.0, -1.0, 0.0)).length() < 1e-9, "was {local:?}");

        let parent_world = project.world_placement(drawer).expect("the parent's world frame");
        let rebuilt = Placement::compose(parent_world, local).expect("compose the frames back");
        assert!((rebuilt.translation() - world.translation()).length() < 1e-9, "was {rebuilt:?}");
        assert!(rebuilt.rotation().dot(world.rotation()).abs() >= 1.0 - 1e-12, "was {rebuilt:?}");

        let missing = Id::new(999).expect("id");
        assert_eq!(
            project.placement_in_parent(missing, world),
            Err(ProjectError::NodeNotFound { id: missing }),
            "an unknown parent has no frame"
        );
    }

    #[test]
    fn a_furniture_type_marks_a_container_as_a_component() {
        let mut project = sample_project();
        let root = project.root().id();
        let group = project.group_nodes(&[Id::new(2).expect("id"), Id::new(3).expect("id")], "G").expect("group");
        assert!(!project.is_component(group));

        project.set_property(group, SYSTEM_CLASS, PropertyValue::class(class("10.11"))).expect("class");
        assert!(project.is_component(group));
        project.set_property(group, SYSTEM_COMPONENT, PropertyValue::bool(false)).expect("false marker");
        assert!(project.is_component(group), "an explicit false does not erase the furniture type");
        assert_eq!(project.class(group), Some(class("10.11")));
        assert_eq!(project.class(root), Some(ClassCode::UNCLASSIFIED));

        assert_eq!(project.ungroup_group(group), Err(ProjectError::NotAComponent { id: group }));

        project.convert_to_group(group).expect("convert to group");
        assert!(project.container(group).is_none());
        assert!(project.properties(Id::new(2).expect("id")).is_some());
    }

    #[test]
    fn queries_select_by_kind_furniture_type_and_property() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel");
        let front = Id::new(4).expect("front");
        let drawer = Id::new(3).expect("drawer");
        project.set_property(drawer, SYSTEM_CLASS, PropertyValue::class(class("10.11"))).expect("class");
        project.set_property(panel, "role", PropertyValue::text("shelf")).expect("role");

        assert_eq!(project.query(&NodeQuery::any()), vec![panel, drawer, front]);
        assert_eq!(project.query(&NodeQuery::any().with_kind(StructuralKind::Container)), vec![drawer]);
        assert_eq!(project.query(&NodeQuery::any().with_kind(StructuralKind::Panel)), vec![panel, front]);
        assert_eq!(
            project.query(&NodeQuery::any().with_class_under(class("10"))),
            vec![drawer],
            "a query on a group matches every type below it"
        );
        assert_eq!(project.query(&NodeQuery::any().with_class_under(class("10.11"))), vec![drawer]);
        assert!(project.query(&NodeQuery::any().with_class_under(class("30"))).is_empty());
        assert_eq!(
            project.query(&NodeQuery::any().with_class_under(ClassCode::UNCLASSIFIED)),
            vec![panel, front],
            "unclassified is a sentinel, not the root of the type tree"
        );
        assert_eq!(project.query(&NodeQuery::any().with_property("role", PropertyValue::text("shelf"))), vec![panel]);
        assert!(
            project
                .query(
                    &NodeQuery::any()
                        .with_kind(StructuralKind::Panel)
                        .with_property("role", PropertyValue::text("shelf"))
                )
                .len()
                == 1
        );
    }

    /// A product of `w x d x h` millimetres, placed on the floor at `x`.
    fn product(project: &mut Project, name: &str, w: i64, d: i64, h: i64, x: i64) -> Id {
        let root = project.root().id();
        let placement = Placement::IDENTITY
            .with_translation(millimetres(x), Length::ZERO, Length::ZERO)
            .expect("a floor placement");
        project
            .add_product(
                root,
                name,
                ClassCode::GENERAL_PRODUCT,
                Envelope::new(millimetres(w), millimetres(d), millimetres(h)).expect("a valid box"),
                placement,
            )
            .expect("add product")
    }

    fn box_(w: i64, d: i64, h: i64) -> Envelope {
        Envelope::new(millimetres(w), millimetres(d), millimetres(h)).expect("a valid box")
    }

    #[test]
    fn an_empty_scene_puts_the_first_product_at_the_origin() {
        let project = sample_project();
        assert!(project.products().is_empty());
        assert_eq!(project.product_placement(box_(600, 560, 720)), Placement::IDENTITY);
    }

    #[test]
    fn a_new_product_stands_beside_the_nearest_one_and_clear_of_every_box() {
        let mut project = sample_project();
        // Two pieces on the same floor line: the newcomer starts to the right of the nearest one
        // and is pushed again until the far piece no longer shares a volume with it.
        product(&mut project, "Near", 600, 560, 720, 0);
        product(&mut project, "Far", 400, 560, 720, 700);
        let placement = project.product_placement(box_(600, 560, 720));
        assert_eq!(placement.translation(), DVec3::new(1100.0, 0.0, 0.0), "clear of both boxes");
        assert_eq!(placement.rotation(), DQuat::IDENTITY, "a frame is born square to the root");

        // A piece standing elsewhere on the floor is further away, so the newcomer joins the one
        // nearest the root instead of lining up behind the furthest.
        product(&mut project, "Far away", 600, 560, 720, 5000);
        let placement = project.product_placement(box_(600, 560, 720));
        assert_eq!(placement.translation(), DVec3::new(1100.0, 0.0, 0.0));
    }

    #[test]
    fn a_node_answers_the_box_it_occupies_in_its_own_frame() {
        let mut project = sample_project();
        let root = project.root().id();
        let shelf = Id::new(2).expect("shelf id");
        assert_eq!(
            project.bounds_local(shelf),
            Some((DVec3::ZERO, DVec3::new(700.0, 500.0, 18.0))),
            "a panel's box is its rectangle times its thickness"
        );

        // The drawer is a container of one panel, so its box is the union below it — the same box,
        // because the panel stands at the container's zero.
        let drawer = Id::new(3).expect("drawer id");
        assert_eq!(project.bounds_local(drawer), Some((DVec3::ZERO, DVec3::new(700.0, 500.0, 18.0))));
        assert_eq!(
            project.bounds_center_local(drawer),
            Some(DVec3::new(350.0, 250.0, 9.0)),
            "the centre is the box's own centre"
        );

        // A body beside the panels is measured by its own geometry, through its own placement.
        let body = project
            .add_object(
                root,
                "Body",
                Placement::new(DVec3::new(1000.0, 0.0, 0.0), DQuat::IDENTITY).expect("a placement"),
                Geometry::mesh(box_mesh()),
            )
            .expect("a body joins the root");
        assert_eq!(project.bounds_local(body), Some((DVec3::ZERO, DVec3::new(10.0, 10.0, 10.0))));
        assert_eq!(
            project.bounds_local(root),
            Some((DVec3::ZERO, DVec3::new(1010.0, 500.0, 18.0))),
            "a container's box is the union of what it holds, the body included"
        );

        // A light is no geometry, and neither is a container that holds none.
        let light = project
            .add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0))
            .expect("a light joins the root");
        assert_eq!(project.bounds_local(light), None, "a light occupies no box");
        let empty = project.add_component(root, "Empty", Placement::IDENTITY).expect("an empty component");
        assert_eq!(project.bounds_local(empty), None, "a container with no geometry occupies nothing");
        assert_eq!(project.bounds_local(Id::new(9_999).expect("an id")), None, "an unknown id has no box");
    }

    #[test]
    fn a_new_product_slides_past_a_second_box_that_stands_in_the_way() {
        let mut project = sample_project();
        product(&mut project, "Near", 600, 560, 720, 0);
        // This piece starts where the newcomer would land beside the nearest one, so the sideways
        // push has to run once more before the box is clear.
        product(&mut project, "Next", 600, 560, 720, 600);
        let placement = project.product_placement(box_(600, 560, 720));
        assert_eq!(placement.translation(), DVec3::new(1200.0, 0.0, 0.0));
    }

    #[test]
    fn the_nodes_that_name_a_material_are_the_surfaces_that_wear_one() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let root = project.root().id();
        let oak = MaterialRef::new(1).expect("a non-zero material");
        let ball = project
            .add_object(root, "Ball", Placement::IDENTITY, crate::fixtures::sample_object(9).geometry().clone())
            .expect("a body at the root");
        project.set_node_material(panel, Some(Appearance::base_only(oak))).expect("the panel wears oak");
        project.set_node_material(ball, Some(Appearance::base_only(oak))).expect("the ball wears oak too");

        let found = project.nodes_by_material();
        let named = found.get(&oak).expect("oak is named twice");
        assert_eq!(named.len(), 2, "a panel and a body: {named:?}");
        assert!(named.iter().any(|(id, name)| *id == panel && !name.is_empty()));
        assert!(named.iter().any(|(id, _)| *id == ball));
        assert!(found.keys().all(|material| *material == oak), "a container names no surface");
        // A finish is a material a node names too, so the list of users keeps both halves of an
        // appearance (O18).
        let finish = MaterialRef::new(9).expect("a finish");
        project
            .set_node_material(panel, Some(Appearance::new(oak, Some(finish))))
            .expect("the panel wears a finish over oak");
        let found = project.nodes_by_material();
        assert!(found.get(&oak).is_some_and(|nodes| nodes.iter().any(|(id, _)| *id == panel)));
        assert!(found.get(&finish).is_some_and(|nodes| nodes.iter().any(|(id, _)| *id == panel)));
    }

    #[test]
    fn a_turned_product_is_cleared_by_its_world_box() {
        let mut project = sample_project();
        let near = product(&mut project, "Near", 600, 560, 720, 0);
        let turned = Placement::IDENTITY
            .with_rotation_euler(EulerAngles { z: Degrees::from_millidegrees(45_000), ..EulerAngles::default() })
            .expect("a turned placement");
        project.set_node_placement(near, turned).expect("turn the product");
        let placement = project.product_placement(box_(100, 100, 720));
        // The turned box reaches 0.707 · 600 along world X, so the newcomer starts there.
        let expected = 0.5_f64.sqrt() * 600.0;
        assert!((placement.translation().x - expected).abs() < 1e-9, "was {placement:?}");
        assert!(placement.translation().z.abs() < 1e-9, "the newcomer stands on the floor: {placement:?}");
        assert_eq!(placement.rotation(), DQuat::IDENTITY, "the frame itself is never turned by its neighbour");
    }

    #[test]
    fn a_cutaway_wall_is_cut_only_when_the_eye_stands_beyond_its_outer_face() {
        let wall_stance = DQuat::from_xyzw(-0.5, -0.5, -0.5, 0.5);
        let at = Placement::new(DVec3::new(0.0, 500.0, 0.0), wall_stance).expect("a wall placement");
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a project");
        let root = project.root().id();
        let size = PanelNominalSize::new(millimetres(600), millimetres(400)).expect("a size");
        let wall = project.add_panel(root, "Wall", size, None, millimetres(18), at).expect("a wall");
        // The wall stance maps local +Z onto world +Y, so the wall spans y = 500..518 and its
        // outer side is the +Y side.
        let outside = DVec3::new(100.0, 600.0, 100.0);
        let room_side = DVec3::new(100.0, 400.0, 100.0);
        assert!(!project.cutaway(wall) && !project.cutaway_omits(wall, outside), "an ordinary panel is never cut");
        project.set_property(wall, SYSTEM_CUTAWAY, PropertyValue::bool(true)).expect("a saved cutaway flag");
        assert!(project.cutaway(wall));
        assert!(project.cutaway_omits(wall, outside), "the eye beyond the outer face cuts the wall");
        assert!(!project.cutaway_omits(wall, room_side), "the room side keeps it");
        assert!(
            !project.cutaway_omits(wall, DVec3::new(100.0, 510.0, 100.0)),
            "an eye inside the thickness is not beyond the outer face"
        );
        assert!(!project.cutaway_omits(Id::new(9_999).expect("id"), outside), "an unknown node is never cut");

        // A room group carries the same saved flag: its local +Z beyond its own box is outside.
        let group = project.add_component(root, "Room", Placement::IDENTITY).expect("a room group");
        let _inner =
            project.add_panel(group, "Inner", size, None, millimetres(18), Placement::IDENTITY).expect("a panel");
        project.set_property(group, SYSTEM_CUTAWAY, PropertyValue::bool(true)).expect("a cutaway room group");
        assert!(project.container(group).is_some_and(Container::cutaway));
        assert!(project.cutaway_omits(group, DVec3::new(100.0, 100.0, 100.0)), "above the group's top face");
        assert!(!project.cutaway_omits(group, DVec3::new(100.0, 100.0, 5.0)), "under its top face");

        let text = serde_json::to_string(&project).expect("serialize the project");
        let loaded: Project = serde_json::from_str(&text).expect("the saved scene loads back");
        assert!(loaded.properties(wall).is_some_and(Properties::cutaway), "the flag survives the scene file");
        assert!(loaded.panel(wall).is_some_and(Panel::cutaway), "and the panel's own accessor reads it");
    }

    #[test]
    fn reserved_prototype_properties_round_trip_without_a_prototype_library() {
        let mut project = sample_project();
        let drawer = Id::new(3).expect("drawer");
        assert!(!project.is_compartment(drawer) && !project.is_manual(drawer), "absent flags are false");
        assert_eq!(project.prototype_kind(drawer), None, "an absent kind is none");

        project
            .set_properties(&[
                PropertyChange { node: drawer, key: SYSTEM_COMPARTMENT.to_owned(), value: PropertyValue::bool(true) },
                PropertyChange {
                    node: drawer,
                    key: SYSTEM_PROTOTYPE_KIND.to_owned(),
                    value: PropertyValue::text(PrototypeKind::Case.key()),
                },
                PropertyChange { node: drawer, key: SYSTEM_MANUAL.to_owned(), value: PropertyValue::bool(true) },
            ])
            .expect("the three reserved keys");
        assert!(project.is_compartment(drawer) && project.is_manual(drawer));
        assert_eq!(project.prototype_kind(drawer), Some(PrototypeKind::Case));

        // The scene file holds all three facts: loading it reads no prototype library and needs
        // none, so a missing library changes nothing in the load (Q1).
        let text = serde_json::to_string(&project).expect("serialize the project");
        let loaded: Project = serde_json::from_str(&text).expect("the scene opens without its prototype library");
        assert!(loaded.is_compartment(drawer) && loaded.is_manual(drawer));
        assert_eq!(loaded.prototype_kind(drawer), Some(PrototypeKind::Case));
        // A wrong type is refused on the write path and on the load path alike.
        let wrong = project.set_property(drawer, SYSTEM_PROTOTYPE_KIND, PropertyValue::integer(2));
        let error = wrong.expect_err("a bare integer is not a prototype kind");
        assert!(error.to_string().contains("prototype.kind"), "the refusal names the key: {error}");
        let wrong = project.set_property(drawer, SYSTEM_COMPARTMENT, PropertyValue::text("yes"));
        let error = wrong.expect_err("a text compartment flag is refused");
        assert!(error.to_string().contains("must be a boolean"), "the refusal names the type: {error}");
        let stored = serde_json::json!({ SYSTEM_PROTOTYPE_KIND: PropertyValue::text("drawer") });
        let loaded = serde_json::from_value::<Properties>(stored);
        assert!(loaded.is_err(), "a kind outside the three words fails the load");
    }

    #[test]
    fn a_node_entry_names_its_parent_and_top_level_group() {
        let mut project = sample_project();
        let root = project.root().id();
        let outer = project.add_component(root, "Group", Placement::IDENTITY).expect("a top-level group");
        let inner = project.add_component(outer, "Inner", Placement::IDENTITY).expect("a nested group");
        let screen =
            project.add_object(inner, "Shard", Placement::IDENTITY, Geometry::mesh(box_mesh())).expect("an object");
        let entries = project.node_entries();
        let ids: Vec<u64> = entries.iter().map(|entry| entry.id.get()).collect();
        assert_eq!(ids, vec![2, 3, 4, outer.get(), inner.get(), screen.get()], "tree order, with the root left out");
        let entry = |id: Id| entries.iter().find(|entry| entry.id == id).expect("the entry");
        assert_eq!(entry(Id::new(2).expect("id")).parent, root);
        assert_eq!(entry(Id::new(2).expect("id")).group, None, "a leaf at the root stands in no group");
        assert_eq!(
            entry(Id::new(3).expect("id")).group,
            Some(Id::new(3).expect("id")),
            "a top-level container is its own group"
        );
        assert_eq!(entry(Id::new(4).expect("id")).group, Some(Id::new(3).expect("id")), "a child inherits it");
        assert_eq!(entry(outer).group, Some(outer));
        assert_eq!(entry(inner).parent, outer);
        assert_eq!(entry(inner).group, Some(outer), "a nested container names the top-level group");
        assert_eq!(entry(screen).group, Some(outer));
        assert_eq!(entry(screen).kind, StructuralKind::Object);
    }

    #[test]
    fn the_leftover_classes_are_exclusive_and_read_the_thresholds_once() {
        let p = millimetres;
        let mut project = sample_project();
        let root = project.root().id();
        let real = project
            .add_object(
                root,
                "Real",
                Placement::IDENTITY,
                Geometry::mesh(Mesh::cuboid([p(0); 3], [p(100), p(80), p(60)]).expect("a real box")),
            )
            .expect("a real mesh");
        let triangle = Mesh::new(vec![[p(0), p(0), p(0)], [p(3), p(0), p(0)], [p(0), p(2), p(0)]], vec![vec![0, 1, 2]])
            .expect("a micro triangle");
        let micro =
            project.add_object(root, "Micro", Placement::IDENTITY, Geometry::mesh(triangle)).expect("a micro triangle");
        let sheet = Mesh::cuboid([p(0); 3], [p(10), p(10), Length::from_micrometres(20)]).expect("a thin sheet");
        let flat = project.add_object(root, "Sheet", Placement::IDENTITY, Geometry::mesh(sheet)).expect("a flat sheet");
        let closed = Path::rectangle([p(0), p(0)], [p(100), p(50)]).expect("a closed rectangle");
        let closed_path =
            project.add_object(root, "Outline", Placement::IDENTITY, Geometry::Path(closed)).expect("a closed path");
        let open = Path::polyline(vec![[p(0), p(0)], [p(100), p(0)]], false).expect("an open line");
        let open_path =
            project.add_object(root, "Line", Placement::IDENTITY, Geometry::Path(open)).expect("an open path");
        let squat = Constructive::extrude(Path::rectangle([p(0), p(0)], [p(100), p(50)]).expect("a rectangle"), p(1))
            .expect("a one-millimetre extrusion");
        let extrusion = project
            .add_object(root, "Squat", Placement::IDENTITY, Geometry::Constructive(squat))
            .expect("a degenerate extrusion");
        let ball = Primitive::sphere(p(30), 16, 8).expect("a sphere");
        let primitive = project
            .add_object(root, "Ball", Placement::IDENTITY, Geometry::Primitive(ball))
            .expect("a parametric primitive");
        let empty = project.add_component(root, "Empty", Placement::IDENTITY).expect("an empty container");

        assert_eq!(project.leftover(real), None, "a real mesh is no leftover");
        assert_eq!(project.leftover(micro), Some(Leftover::SmallMesh), "three corners and under 5 mm");
        assert_eq!(project.leftover(flat), Some(Leftover::FlatFragment), "thin and under 20 mm across");
        assert_eq!(project.leftover(closed_path), Some(Leftover::ClosedPath));
        assert_eq!(project.leftover(open_path), None, "an open drawing is not a closed path");
        assert_eq!(project.leftover(extrusion), Some(Leftover::DegenerateExtrusion));
        assert_eq!(project.leftover(primitive), None, "a parametric form is no import leftover");
        assert_eq!(project.leftover(empty), Some(Leftover::EmptyContainer));
        assert_eq!(project.leftover(Id::new(2).expect("id")), None, "a panel is no leftover");
        assert_eq!(project.leftover(root), None, "the root is no empty container");
        assert_eq!(project.leftover(Id::new(9_999).expect("id")), None);

        assert_eq!(project.geometry_kind(real), Some(GeometryKind::Asset));
        assert_eq!(project.geometry_kind(closed_path), Some(GeometryKind::Path));
        assert_eq!(project.geometry_kind(extrusion), Some(GeometryKind::Feature));
        assert_eq!(project.geometry_kind(primitive), Some(GeometryKind::Primitive));
        assert_eq!(project.geometry_kind(empty), None);
    }
}
