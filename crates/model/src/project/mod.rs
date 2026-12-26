//! The saved document: schema version, revision, id allocation and the container tree.
//!
//! This module is the composition point of the document. It owns [`Project`] and the core
//! operations that every other command builds on; the serialized envelope lives in `wire`, the
//! errors in `error` and the read-only lookups in `query`. Commands are grouped by the value family
//! they mutate.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use crate::tree::{Parents, attach, detach, find_container_mut, find_node_mut, forget_node, index_node};

mod array_cmds;
mod asset_part;
mod camera_light_cmds;
mod connection_cmds;
mod contact_cmds;
mod contact_cutline;
mod contact_shape;
mod drafting_cmds;
mod drilling_cmds;
mod error;
pub(crate) mod fill;
#[cfg(test)]
mod frame_contract;
mod instance_cmds;
mod move_query;
mod niche;
mod node_cmds;
mod object_cmds;
mod panel_cmds;
mod plinth_cmds;
mod product_cmds;
mod property_cmds;
mod query;
mod sight;
mod snap;
mod surface;
mod wire;

pub use contact_shape::{ShapeProvider, shape_of_node_with_cutters};
pub use drilling_cmds::{AxisPanel, DrillingAt};
pub use error::ProjectError;
pub use fill::{
    FillMode, FillMount, FillPlan, FillRefusal, FillRequest, FillRowAsk, FillRowPlan, FillRowRefusal, fill_row,
    free_axis,
};
pub use move_query::{
    Capture, MoveAxes, MoveAxis, MoveLimit, MoveRule, MoveSettings, Resting, RotateLimit, RotateRule, SnapEnd,
    SnapSettings, SnapSurface, Stop,
};
pub use niche::{Niche, NichePlane, NicheRefusal, NicheShape, Probe, ProbeFace, ProbeHit};
pub use panel_cmds::PanelBandingSet;
pub use query::{
    DEGENERATE_EXTRUSION_HEIGHT_MM, DEGENERATE_PATH_MM, DEGENERATE_PATH_SIDE_MM, FLAT_FRAGMENT_MAX_SIDE_MM,
    FLAT_FRAGMENT_THICKNESS_MM, Leftover, NodeEntry, SMALL_MESH_MM, SMALL_MESH_VERTICES,
};
pub use sight::Sight;
pub use snap::{
    SNAP_GRID_MM, SceneMark, SnapAnswer, SnapAxis, SnapKind, SnapKinds, SnapMode, SnapPlane, SnapRequest, SnapTarget,
    round_free_coordinate, snap_axis, snap_grid,
};
pub use surface::SurfaceKind;

use crate::*;
use panel_cmds::validate_panel_banding;

/// The root of a saved document: its schema version, revision, id allocation and node tree.
///
/// The material catalogue, dimensions and settings arrive with later M1 steps. Loading validates
/// the schema version and the tree invariants; an unsupported version or a duplicate id is a
/// readable error, never a reinterpretation. The reader itself lives in `wire`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Project {
    schema_version: u32,
    revision: Revision,
    next_id: Id,
    root: Container,
    #[serde(skip_serializing_if = "Option::is_none")]
    active_camera: Option<Id>,
    /// The fastener joints the document records, each keyed by its own stable id.
    ///
    /// A connection is a project-level record and not a node: it has no placement of its own and the
    /// tree never holds it, so this list is the only place a joint is written
    /// (`docs/domain/fasteners.md` §5, K13). The list is short — a joint is authored per crossing, not
    /// per fastener — so a lookup walks it, and the order it is written in is the order it was made.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    connections: Vec<Connection>,
    /// The scene's lighting environment: none, an HDRI picture or a physical sky (Y32).
    #[serde(default, skip_serializing_if = "Environment::is_none")]
    environment: Environment,
    /// The drafting dimensions the document records, in the order they were authored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    dimensions: Vec<Dimension>,
    /// The drafting text and leader-note annotations, in the order they were authored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    annotations: Vec<Annotation>,
    /// Where every node below the root hangs, so a lookup costs a lookup and not a walk (K19).
    ///
    /// Derived from `root` and never written: the tree is the document, and this map is what makes
    /// reading one node out of it cheap. It is skipped by the serializer and by `same_content`,
    /// because a file that carried it could disagree with the tree it came with.
    #[serde(skip)]
    parents: Parents,
}

impl Project {
    /// The schema version written by this build, and the only one it reads.
    ///
    /// A file with any other number is refused with one readable sentence, older and newer alike:
    /// before the first release the format has no past, so there is no migration and no alias for a
    /// field an earlier layout used (ADR 0096). Bumping this number is the whole procedure.
    pub const CURRENT_SCHEMA_VERSION: u32 = 66;

    /// Maximum nesting depth of containers, including the root at depth one.
    pub const MAX_ASSEMBLY_DEPTH: u32 = 64;

    /// Creates a project from a root container and validates its tree.
    ///
    /// The root defines the world frame, so its pivot is forced to zero even if the supplied
    /// container was built with children.
    pub fn new(root: Container) -> Result<Self, ProjectError> {
        let mut parents = Parents::default();
        let max_id = scan_tree(&root, &mut parents)?;
        let next_id = next_id_after(max_id)?;
        let mut root = root;
        root.set_pivot(PivotLocal::ZERO);
        Ok(Self {
            schema_version: Self::CURRENT_SCHEMA_VERSION,
            revision: Revision::ZERO,
            next_id,
            root,
            active_camera: None,
            connections: Vec::new(),
            environment: Environment::None,
            dimensions: Vec::new(),
            annotations: Vec::new(),
            parents,
        })
    }

    /// The schema version stored in the document.
    pub const fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// The current document revision.
    pub const fn revision(&self) -> Revision {
        self.revision
    }

    /// The next id that [`Project::add_panel`] or [`Project::add_component`] will allocate.
    pub const fn next_id(&self) -> Id {
        self.next_id
    }

    /// The root container.
    ///
    /// The root defines the world frame and is never a furniture component. It cannot be deleted,
    /// moved, grouped, ungrouped or dissolved.
    pub const fn root(&self) -> &Container {
        &self.root
    }

    /// The scene's lighting environment: none, an HDRI picture or a physical sky (Y32).
    pub const fn environment(&self) -> &Environment {
        &self.environment
    }

    /// Names the camera the scene is rendered from, or clears it, and bumps the revision once.
    ///
    /// `Some(id)` must name an existing camera node. `None` returns to the built-in camera. The
    /// document keeps no viewport state here: an active camera only says which authored camera
    /// frames the scene ([ADR 0036]).
    ///
    /// [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md
    pub fn set_active_camera(&mut self, camera: Option<Id>) -> Result<Revision, ProjectError> {
        if let Some(id) = camera
            && self.camera(id).is_none()
        {
            return Err(ProjectError::CameraNotFound { id });
        }
        let next_revision = self.next_revision()?;
        self.active_camera = camera;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Advances the revision by one and returns it.
    pub fn bump_revision(&mut self) -> Result<Revision, ProjectError> {
        let next = self.next_revision()?;
        self.revision = next;
        Ok(next)
    }

    /// Makes the revision the one after `before`, whatever the steps inside the operation did.
    ///
    /// A batch runs its commands on a copy where every step advances the revision by one, so a
    /// cache that counts revisions would see thirty-nine changes where the person made one, and
    /// the outside could not tell one operation from one command (X128). The caller hands in the
    /// revision the operation started from and the document ends one higher: the number stays
    /// monotonic, because no state between the steps was ever published.
    ///
    /// Returns the revision the document is at afterwards. A `before` with no successor — the
    /// counter is exhausted — leaves the revision as it is rather than moving it backwards, and
    /// the operation's own steps have already reported that same exhaustion.
    pub fn settle_revision(&mut self, before: Revision) -> Revision {
        if let Some(next) = before.checked_next() {
            self.revision = next;
        }
        self.revision
    }

    /// Replaces the user-visible content from a snapshot and advances the revision.
    ///
    /// Undo and redo use this instead of replacing the whole project: the revision stays
    /// monotonic for caches, and the id allocator never moves backwards, so allocated ids are
    /// never reused after an undo.
    pub fn restore_from(&mut self, snapshot: &Project) -> Result<Revision, ProjectError> {
        let next_revision = self.next_revision()?;
        self.schema_version = snapshot.schema_version;
        self.next_id = self.next_id.max(snapshot.next_id);
        self.root = snapshot.root.clone();
        self.parents = snapshot.parents.clone();
        self.active_camera = snapshot.active_camera;
        self.connections.clone_from(&snapshot.connections);
        self.environment = snapshot.environment.clone();
        self.dimensions.clone_from(&snapshot.dimensions);
        self.annotations.clone_from(&snapshot.annotations);
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Every mesh asset the document names, once each, by its digest.
    ///
    /// A scene writes what its nodes reference: two nodes that share a mesh contribute one entry,
    /// and an asset no node names any more is not written. The walk is bounded by the tree's own
    /// depth limit and allocates one map, not one entry per node.
    pub fn mesh_assets(&self) -> BTreeMap<AssetHash, &MeshAsset> {
        let mut assets = BTreeMap::new();
        collect_assets(&self.root, &mut assets, 1);
        assets
    }

    /// Compares user-visible content, ignoring the revision and the id allocator.
    pub fn same_content(&self, other: &Project) -> bool {
        self.schema_version == other.schema_version
            && self.root == other.root
            && self.active_camera == other.active_camera
            && self.connections == other.connections
            && self.environment == other.environment
            && self.dimensions == other.dimensions
            && self.annotations == other.annotations
    }

    /// A container's child list for mutation, the root included, with its depth.
    ///
    /// `attach` and `detach` are the doors a command inserts and removes a child through, because
    /// they also tell the index. This is the direct view for the two commands that rearrange one
    /// list in place — grouping and ungrouping — and each of them declares the move it made
    /// (`index_hanging`) before the revision lands.
    pub(crate) fn children_mut(&mut self, container: Id) -> Option<(u32, &mut Vec<Node>)> {
        find_container_mut(&mut self.root, &self.parents, container)
    }

    /// A node below the root, for mutation.
    pub(crate) fn node_mut(&mut self, id: Id) -> Option<&mut Node> {
        find_node_mut(&mut self.root, &self.parents, id)
    }

    /// Attaches `node` to `parent`'s children and records where it hangs.
    ///
    /// `index` places it among the siblings; `None` appends. Answers `None` when `parent` is not a
    /// container, and then nothing was attached.
    pub(crate) fn attach(&mut self, parent: Id, index: Option<usize>, node: Node) -> Option<Id> {
        attach(&mut self.root, &mut self.parents, parent, index, node)
    }

    /// Removes `id` and its whole subtree, forgetting every id it held.
    pub(crate) fn detach(&mut self, id: Id) -> Option<Node> {
        detach(&mut self.root, &mut self.parents, id)
    }

    /// Records `parent` as the owner of `id` and of everything that hangs under it.
    ///
    /// A move re-parents a subtree without touching its interior, so the interior ids are already
    /// right and only the root of the move is written; a command that rearranges one container's
    /// children calls this once per child it moved. The node is found under `parent`, because a
    /// subtree that was just attached is not in the index yet.
    pub(crate) fn index_hanging(&mut self, id: Id, parent: Id) {
        let mut added = Parents::default();
        if let Some(container) = crate::tree::container_at(&self.root, &self.parents, parent)
            && let Some(node) = container.children().iter().find(|child| child.id() == id)
        {
            index_node(node, parent, &mut added);
        }
        self.parents.extend(added);
    }

    /// Replaces the subtree rooted at `id` and records where its new contents hang.
    ///
    /// A conversion that keeps the node's id but changes what is inside it — an instance dissolved
    /// into the part it named — is one document node with a new interior, so the index learns the
    /// ids the new contents carry and forgets the ones that left.
    pub(crate) fn replace_contents(&mut self, id: Id, node: Node) -> bool {
        let Some(parent) = self.parents.get(&id).copied() else {
            return false;
        };
        let mut added = Parents::default();
        index_node(&node, parent, &mut added);
        let Some(slot) = self.node_mut(id) else {
            return false;
        };
        let old = std::mem::replace(slot, node);
        forget_node(&old, &mut self.parents);
        self.parents.extend(added);
        true
    }

    fn next_revision(&self) -> Result<Revision, ProjectError> {
        self.revision.checked_next().ok_or(ProjectError::RevisionExhausted)
    }

    fn allocate_id(&mut self) -> Result<Id, ProjectError> {
        let id = self.next_id;
        let next = id.get().checked_add(1).ok_or(ProjectError::IdSpaceExhausted)?;
        self.next_id = Id::new(next).ok_or(ProjectError::IdSpaceExhausted)?;
        Ok(id)
    }

    /// Reserves `count` consecutive ids before any tree mutation starts.
    ///
    /// The allocator must still be able to produce the next id after the last reserved one, so a
    /// full id space fails here instead of leaving a half-copied subtree behind.
    fn allocate_ids(&mut self, count: u64) -> Result<Vec<Id>, ProjectError> {
        let last = self.next_id.get().checked_add(count.saturating_sub(1)).ok_or(ProjectError::IdSpaceExhausted)?;
        if last == u64::MAX {
            return Err(ProjectError::IdSpaceExhausted);
        }
        let capacity = usize::try_from(count).map_err(|_| ProjectError::IdSpaceExhausted)?;
        let mut ids = Vec::with_capacity(capacity);
        for _ in 0..count {
            ids.push(self.allocate_id()?);
        }
        Ok(ids)
    }
}

/// Validates the tree, records where each node hangs and returns the largest id it uses.
fn scan_tree(root: &Container, parents: &mut Parents) -> Result<u64, ProjectError> {
    let mut seen = HashSet::new();
    let mut max_id = 0u64;
    let mut stack = vec![(root, 1u32, false, false)];
    while let Some((container, depth, inside_product, inside_array)) = stack.pop() {
        if depth > Project::MAX_ASSEMBLY_DEPTH {
            return Err(ProjectError::TooDeep { max: Project::MAX_ASSEMBLY_DEPTH });
        }
        let id = container.id();
        if !seen.insert(id.get()) {
            return Err(ProjectError::DuplicateId(id));
        }
        max_id = max_id.max(id.get());
        let is_product = container.is_product();
        if depth == 1 && is_product {
            return Err(ProjectError::RootIsAProduct { id });
        }
        match (is_product, container.envelope()) {
            (true, None) => return Err(ProjectError::ProductClassWithoutEnvelope { node: id }),
            (true, Some(_)) if inside_product => return Err(ProjectError::ProductInsideProduct { product: id }),
            (false, Some(_)) => return Err(ProjectError::EnvelopeWithoutProductClass { node: id }),
            _ => {}
        }
        let inside_product = inside_product || is_product;
        for child in container.children() {
            parents.insert(child.id(), id);
            match child {
                Node::Container(container) => {
                    stack.push((container, depth.saturating_add(1), inside_product, inside_array));
                }
                Node::Array(array) => {
                    if inside_array {
                        return Err(ArrayError::NestedSource { id: array.id() }.into());
                    }
                    let source = array.record().source();
                    if array.children().iter().all(|child| child.id() != source) {
                        return Err(ArrayError::SourceNotChild { array: array.id(), node: source }.into());
                    }
                    stack.push((array.container(), depth.saturating_add(1), inside_product, true));
                }
                Node::Panel(panel) => {
                    if !seen.insert(panel.id().get()) {
                        return Err(ProjectError::DuplicateId(panel.id()));
                    }
                    max_id = max_id.max(panel.id().get());
                    if !panel.pivot_local().is_zero() {
                        return Err(ProjectError::PanelPivotIsDerived { panel: panel.id() });
                    }
                    validate_panel_banding(panel)?;
                    for machining in panel.machining() {
                        if !seen.insert(machining.id().get()) {
                            return Err(ProjectError::DuplicateId(machining.id().as_id()));
                        }
                        max_id = max_id.max(machining.id().get());
                    }
                }
                Node::Object(object) => {
                    if !seen.insert(object.id().get()) {
                        return Err(ProjectError::DuplicateId(object.id()));
                    }
                    max_id = max_id.max(object.id().get());
                }
                Node::Camera(camera) => {
                    if !seen.insert(camera.id().get()) {
                        return Err(ProjectError::DuplicateId(camera.id()));
                    }
                    max_id = max_id.max(camera.id().get());
                }
                Node::Light(light) => {
                    if !seen.insert(light.id().get()) {
                        return Err(ProjectError::DuplicateId(light.id()));
                    }
                    max_id = max_id.max(light.id().get());
                }
                Node::Instance(instance) => {
                    if !seen.insert(instance.id().get()) {
                        return Err(ProjectError::DuplicateId(instance.id()));
                    }
                    max_id = max_id.max(instance.id().get());
                }
                Node::Drilling(drilling) => {
                    if !seen.insert(drilling.id().get()) {
                        return Err(ProjectError::DuplicateId(drilling.id()));
                    }
                    max_id = max_id.max(drilling.id().get());
                }
            }
        }
    }
    Ok(max_id)
}

/// The id immediately after the largest used id.
fn next_id_after(max_id: u64) -> Result<Id, ProjectError> {
    let next = max_id.checked_add(1).ok_or(ProjectError::IdSpaceExhausted)?;
    Id::new(next).ok_or(ProjectError::IdSpaceExhausted)
}

/// Collects the mesh assets of one container and its children, bounded by the tree's depth limit.
fn collect_assets<'a>(container: &'a Container, assets: &mut BTreeMap<AssetHash, &'a MeshAsset>, depth: u32) {
    if depth > Project::MAX_ASSEMBLY_DEPTH {
        return;
    }
    for child in container.children() {
        match child {
            Node::Container(inner) => collect_assets(inner, assets, depth.saturating_add(1)),
            Node::Array(array) => collect_assets(array.container(), assets, depth.saturating_add(1)),
            Node::Object(object) => collect_geometry_assets(object.geometry(), assets, 0),
            Node::Panel(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => {}
        }
    }
}

/// Every mesh asset one geometry names, the frozen tools of its history included.
///
/// A step stores the shape it cut with, and that shape may be a baked mesh — an imported supplier's
/// part, or a mesh the maker used as a cutter — so the asset a step names is the scene's to write
/// exactly as a mesh object's own payload is (ADR 0197, ADR 0263). The walk is bounded by the
/// document's own boolean depth, so a hostile file cannot make it recurse.
fn collect_geometry_assets<'a>(geometry: &'a Geometry, assets: &mut BTreeMap<AssetHash, &'a MeshAsset>, depth: usize) {
    if depth > MAX_BOOLEAN_DEPTH {
        return;
    }
    match geometry {
        Geometry::Mesh(asset) => {
            assets.insert(asset.hash(), asset);
        }
        Geometry::Constructive(body) => {
            for boolean in body.booleans() {
                collect_tool_assets(boolean.tool().body(), assets, depth.saturating_add(1));
            }
        }
        Geometry::Primitive(body) => {
            for boolean in body.steps() {
                collect_tool_assets(boolean.tool().body(), assets, depth.saturating_add(1));
            }
        }
        Geometry::Path(_) | Geometry::Contours(_) | Geometry::Profile(_) => {}
    }
}

/// The mesh assets one frozen tool body names, its own nested steps included.
fn collect_tool_assets<'a>(body: &'a ToolBody, assets: &mut BTreeMap<AssetHash, &'a MeshAsset>, depth: usize) {
    if depth > MAX_BOOLEAN_DEPTH {
        return;
    }
    match body {
        ToolBody::Mesh(asset) => {
            assets.insert(asset.hash(), asset);
        }
        ToolBody::Constructive(body) => {
            for boolean in body.booleans() {
                collect_tool_assets(boolean.tool().body(), assets, depth.saturating_add(1));
            }
        }
        ToolBody::Primitive(body) => {
            for boolean in body.steps() {
                collect_tool_assets(boolean.tool().body(), assets, depth.saturating_add(1));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::fixtures::*;
    use crate::*;

    #[test]
    fn projects_start_at_the_current_schema_and_revision() {
        let project = sample_project();
        assert_eq!(project.schema_version(), Project::CURRENT_SCHEMA_VERSION);
        assert_eq!(project.revision(), Revision::ZERO);
        assert_eq!(project.root().id(), Id::new(1).expect("id"));
        assert_eq!(project.next_id().get(), 5);
        assert_eq!(project.root().children().len(), 2);
    }

    #[test]
    fn every_change_to_the_shape_of_the_tree_keeps_the_index_true() {
        // The document reads its nodes through an id → parent index, so a command that moved a node
        // without saying so would answer about a tree that no longer exists — and every surface of
        // the frame reads through it (K19). `validate` compares the index with a fresh scan of the
        // tree, and each step below is one way the shape changes.
        let mut project = sample_project();
        project.validate().expect("the fixture");
        let root = project.root().id();
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let shelf = Id::new(2).expect("shelf id");

        let panel = project
            .add_panel(root, "Back", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("add a panel");
        project.validate().expect("a new panel");
        assert_eq!(project.node(panel).map(Node::id), Some(panel), "a new node is found at once");

        // A group is a container inserted among the moved children: both ends of the move change
        // owner, and the children below the group keep the group as their parent.
        let group = project.group_nodes(&[shelf, drawer], "Group").expect("group two siblings");
        project.validate().expect("a group");
        assert_eq!(project.parent_of(group), Some(root));
        assert_eq!(project.parent_of(shelf), Some(group));
        assert_eq!(project.parent_of(drawer), Some(group));
        assert_eq!(project.parent_of(front), Some(drawer), "an untouched subtree keeps its interior");

        // A copy is a fresh subtree under a new id space, inserted beside its original.
        let copy = project.duplicate_node(group).expect("duplicate the group");
        project.validate().expect("a copy");
        assert_eq!(project.parent_of(copy), Some(root));
        let copied: Vec<Id> = project.container(copy).expect("the copy").children().iter().map(Node::id).collect();
        assert_eq!(copied.len(), 2, "the copy holds the two nodes the group held");
        for node in &copied {
            assert_eq!(project.parent_of(*node), Some(copy), "the copy's children hang under it");
            assert_ne!(*node, shelf);
        }

        // Ungrouping puts the children back in the grandparent's list, in order.
        project.ungroup_group(copy).expect("flatten the copy");
        project.validate().expect("an ungrouped copy");
        for node in &copied {
            assert_eq!(project.parent_of(*node), Some(root));
        }

        // A removal takes the whole subtree with it, and every id it held stops answering.
        project.remove_node(group).expect("remove the group");
        project.validate().expect("a removed group");
        for gone in [group, shelf, drawer, front] {
            assert!(project.node(gone).is_none(), "{gone:?} left the tree with its group");
            assert!(project.parent_of(gone).is_none());
        }
        assert!(project.node(panel).is_some(), "a node beside the removed group is untouched");
    }

    #[test]
    fn projects_add_panels_and_assemblies_with_fresh_ids() {
        let mut project = sample_project();
        let root_id = project.root().id();

        let panel_id = project
            .add_panel(root_id, "Back", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("add panel");
        assert_eq!(panel_id.get(), 5);
        assert_eq!(project.revision().get(), 1);
        assert_eq!(project.root().children().len(), 3);

        let assembly_id = project.add_component(root_id, "Carcass", Placement::IDENTITY).expect("add assembly");
        assert_eq!(assembly_id.get(), 6);
        assert_eq!(project.revision().get(), 2);
        assert_eq!(project.container(assembly_id).expect("new component").name(), "Carcass");
        assert!(project.is_component(assembly_id));
        assert!(project.validate().is_ok());
    }

    #[test]
    fn failed_mutations_do_not_consume_ids_or_bump_revisions() {
        let mut project = sample_project();
        let next_id = project.next_id();
        let revision = project.revision();
        let missing = Id::new(999).expect("id");

        assert_eq!(
            project.add_panel(missing, "Orphan", sample_nominal(), None, sample_thickness(), Placement::IDENTITY),
            Err(ProjectError::ContainerNotFound { id: missing })
        );
        assert_eq!(project.next_id(), next_id);
        assert_eq!(project.revision(), revision);
    }

    #[test]
    fn projects_bump_revisions_explicitly() {
        let mut project = sample_project();
        assert_eq!(project.bump_revision().expect("bump revision").get(), 1);
        assert_eq!(project.revision().get(), 1);
    }

    #[test]
    fn project_restore_keeps_revisions_and_ids_monotonic() {
        let original = sample_project();
        let mut project = sample_project();
        let created = project
            .add_panel(project.root().id(), "Back", sample_nominal(), None, sample_thickness(), Placement::IDENTITY)
            .expect("add panel");
        let after = project.clone();

        let revision = project.restore_from(&original).expect("restore original");
        assert_eq!(revision.get(), 2);
        assert_eq!(project.root().children().len(), 2);
        assert!(project.next_id().get() > created.get());
        assert!(project.same_content(&original));
        assert!(!project.same_content(&after));

        let revision = project.restore_from(&after).expect("restore edited");
        assert_eq!(revision.get(), 3);
        assert_eq!(project.root().children().len(), 3);
        assert_eq!(project.next_id(), after.next_id());
    }

    #[test]
    fn projects_round_trip_through_json() {
        let project = sample_project();
        let text = serde_json::to_string(&project).expect("serialize project");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize project");
        assert_eq!(decoded, project);
    }

    #[test]
    fn projects_load_without_next_id() {
        let project = sample_project();
        let text = serde_json::to_string(&project).expect("serialize project");
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("parse project");
        value.as_object_mut().expect("project is an object").remove("next_id");
        let decoded: Project = serde_json::from_value(value).expect("older v1 project");
        assert_eq!(decoded, project);
    }

    #[test]
    fn projects_reject_next_id_at_or_below_the_largest_id() {
        let project = sample_project();
        let text = serde_json::to_string(&project).expect("serialize project");
        let invalid = text.replacen("\"next_id\":5", "\"next_id\":4", 1);
        let error = serde_json::from_str::<Project>(&invalid).expect_err("invalid next id");
        assert!(error.to_string().contains("must be greater"), "error was {error}");
    }

    #[test]
    fn projects_reject_duplicate_ids() {
        let duplicate = Id::new(1).expect("id");
        let panel = sample_panel(duplicate, "Panel");
        let root = Container::new(duplicate, "Root", Placement::IDENTITY, vec![panel.into()]);
        assert_eq!(Project::new(root), Err(ProjectError::DuplicateId(duplicate)));
    }

    #[test]
    fn the_old_pivot_field_name_is_an_unknown_field() {
        let project = sample_project();
        let mut wire = serde_json::to_value(&project).expect("serialize project");
        let panel = &mut wire["root"]["children"][0]["panel"];
        let fields = panel.as_object_mut().expect("the panel is an object");
        fields.remove("pivot_local");
        fields.insert("pivot".to_owned(), serde_json::json!([1_000, 0, 0]));

        let error = serde_json::from_value::<Project>(wire).expect_err("the old name is not accepted");
        assert!(error.to_string().contains("unknown field"), "error was {error}");
    }

    #[test]
    fn projects_reject_excessive_nesting() {
        let mut nested = Vec::new();
        for index in 0..Project::MAX_ASSEMBLY_DEPTH {
            let id = Id::new(u64::from(index) + 2).expect("id");
            let container = Container::new(id, "Nested", Placement::IDENTITY, nested);
            nested = vec![container.into()];
        }
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, nested);
        assert!(matches!(
            Project::new(root),
            Err(ProjectError::TooDeep { max }) if max == Project::MAX_ASSEMBLY_DEPTH
        ));
    }

    #[test]
    fn projects_reject_assemblies_below_the_depth_limit() {
        let mut nested = Vec::new();
        let mut deepest = None;
        for index in 0..(Project::MAX_ASSEMBLY_DEPTH - 1) {
            let id = Id::new(u64::from(index) + 2).expect("id");
            if deepest.is_none() {
                deepest = Some(id);
            }
            let container = Container::new(id, "Nested", Placement::IDENTITY, nested);
            nested = vec![container.into()];
        }
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, nested);
        let deepest = deepest.expect("at least one nested container");
        let mut project = Project::new(root).expect("tree at the depth limit");
        assert_eq!(
            project.add_component(deepest, "Too deep", Placement::IDENTITY),
            Err(ProjectError::TooDeep { max: Project::MAX_ASSEMBLY_DEPTH })
        );
        assert_eq!(project.revision(), Revision::ZERO);
    }

    #[test]
    fn two_nodes_that_carry_one_mesh_hold_one_asset() {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a document");
        let parent = project.root().id();
        let mesh = box_mesh();
        let first =
            project.add_object(parent, "Beam", Placement::IDENTITY, Geometry::mesh(mesh.clone())).expect("a beam");
        let second =
            project.add_object(parent, "Beam mirror", Placement::IDENTITY, Geometry::mesh(mesh)).expect("a beam");

        let one = project.object(first).expect("the beam").geometry().mesh_hash().expect("a mesh");
        let two = project.object(second).expect("the mirror").geometry().mesh_hash().expect("a mesh");
        assert_eq!(one, two, "one mesh is one name");
        assert_eq!(project.mesh_assets().len(), 1, "and one asset the scene stores");
        assert_eq!(
            project.mesh_assets().get(&one).expect("the asset").asset_bytes(),
            box_mesh().asset_bytes(),
            "the asset is the payload, kept once"
        );
    }

    #[test]
    fn a_vertex_edit_names_a_new_asset_and_leaves_the_shared_one_alone() {
        // Two nodes share one mesh; editing one is copy on write, because a content-addressed asset
        // may never change under a node that still names it (K8, ADR 0263).
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("a document");
        let parent = project.root().id();
        let mesh = box_mesh();
        let edited =
            project.add_object(parent, "Beam", Placement::IDENTITY, Geometry::mesh(mesh.clone())).expect("a beam");
        let kept =
            project.add_object(parent, "Beam mirror", Placement::IDENTITY, Geometry::mesh(mesh)).expect("a beam");
        let before = project.object(kept).expect("the mirror").geometry().mesh_hash().expect("a mesh");

        let target = [millimetres(3), millimetres(3), millimetres(3)];
        project.move_mesh_vertices(edited, &[(0, target)]).expect("the vertex moves");

        let after = project.object(edited).expect("the beam").geometry().mesh_hash().expect("a mesh");
        assert_ne!(after, before, "the edit names different bytes");
        assert_eq!(project.mesh_assets().len(), 2, "and the scene holds both assets until a save drops one");
        let mirror = project.object(kept).expect("the mirror").geometry().as_mesh().expect("a mesh");
        assert_eq!(mirror.positions().first().copied(), Some([Length::ZERO; 3]), "the other node is untouched");
        let beam = project.object(edited).expect("the beam").geometry().as_mesh().expect("a mesh");
        assert_eq!(beam.positions().first().copied(), Some(target));
    }
}
