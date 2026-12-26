//! One traversal of the document tree: lookup, bounds, counting, removal and id reallocation.
//!
//! The tree is a container of nodes, each container holding more nodes. Every walker is bounded by
//! [`Project::MAX_ASSEMBLY_DEPTH`], so a hostile file cannot overflow the stack; a walk returns
//! `None` or an error rather than recursing forever. Ids are never reused while a document is open.

use std::collections::{BTreeMap, HashMap};

use geom::DVec3;

use crate::{Container, Geometry, Id, Node, Placement, Project, ProjectError};

/// Where every node of the document hangs: the id of the container that owns it.
///
/// The document nests its nodes, so without this index finding one is a walk of the whole tree and
/// every consumer that asks per selected member pays the document (K19). It is derived data built
/// with the tree and kept by every insert, remove and move: never serialized, never compared, and
/// never a second source of truth about what the tree holds.
///
/// A `HashMap` rather than a `Vec` of child positions, because a position shifts when a sibling
/// before it leaves and the document may hold thousands of children under one container.
pub(crate) type Parents = HashMap<Id, Id>;

/// A path from the root down to one node, root first.
///
/// It lives on the stack, because a lookup happens per selected node per surface and a heap
/// allocation per lookup would be the cost the index was built to remove (K19). The length is the
/// document's own nesting limit, so nothing is capped here that `Project` does not already cap.
pub(crate) struct Chain {
    ids: [Id; Project::MAX_ASSEMBLY_DEPTH as usize],
    len: usize,
}

impl Chain {
    /// The ids, the root first.
    pub(crate) fn as_slice(&self) -> &[Id] {
        self.ids.get(..self.len).unwrap_or_default()
    }

    /// How many containers the path names, the root included: the depth of its last node.
    pub(crate) const fn depth(&self) -> u32 {
        self.len as u32
    }
}

/// The containers from the root down to `id`, the root first and `id` last.
///
/// `None` for an id the index does not hold and for a chain deeper than
/// [`Project::MAX_ASSEMBLY_DEPTH`], so every reader is bounded by the document's own rule. The root
/// answers with itself alone, which is what makes a lookup of an unknown id and a lookup of the
/// root differ in the answer and not in the walk.
pub(crate) fn chain(parents: &Parents, root: Id, id: Id) -> Option<Chain> {
    let mut chain = Chain { ids: [root; Project::MAX_ASSEMBLY_DEPTH as usize], len: 0 };
    let mut current = id;
    loop {
        if chain.len == chain.ids.len() {
            return None;
        }
        if let Some(slot) = chain.ids.get_mut(chain.len) {
            *slot = current;
        }
        chain.len = chain.len.saturating_add(1);
        if current == root {
            break;
        }
        current = *parents.get(&current)?;
    }
    chain.ids.get_mut(..chain.len)?.reverse();
    Some(chain)
}

/// The container a chain names, the root first in the path.
pub(crate) fn container_path<'a>(root: &'a Container, path: &[Id]) -> Option<&'a Container> {
    container_in(root, path.get(1..)?)
}

/// The container reached by descending `path` from `root`, one child id per step.
fn container_in<'a>(root: &'a Container, path: &[Id]) -> Option<&'a Container> {
    let mut current = root;
    for id in path {
        current = current.children().iter().find(|child| child.id() == *id)?.as_container()?;
    }
    Some(current)
}

/// The nested container `id` at or below `root`.
pub(crate) fn container_at<'a>(root: &'a Container, parents: &Parents, id: Id) -> Option<&'a Container> {
    let path = chain(parents, root.id(), id)?;
    container_in(root, path.as_slice().get(1..)?)
}

/// The node `id` below `root` — the root itself is not a node.
pub(crate) fn node_at<'a>(root: &'a Container, parents: &Parents, id: Id) -> Option<&'a Node> {
    let path = chain(parents, root.id(), id)?;
    let (last, through) = path.as_slice().split_last()?;
    let parent = container_in(root, through.get(1..)?)?;
    parent.children().iter().find(|child| child.id() == *last)
}

/// The nested container `id`, for mutation, with its depth — the root is depth one.
fn container_mut<'a>(root: &'a mut Container, path: &[Id]) -> Option<&'a mut Container> {
    let mut current = root;
    for id in path {
        let position = current.children().iter().position(|child| child.id() == *id)?;
        match current.children_mut().get_mut(position)? {
            Node::Container(container) => current = container,
            Node::Array(array) => current = array.container_mut(),
            _ => return None,
        }
    }
    Some(current)
}

/// Finds a container's child list for mutation, including the root.
pub(crate) fn find_container_mut<'a>(
    root: &'a mut Container,
    parents: &Parents,
    id: Id,
) -> Option<(u32, &'a mut Vec<Node>)> {
    let path = chain(parents, root.id(), id)?;
    let depth = u32::try_from(path.len).ok()?;
    let container = container_mut(root, path.as_slice().get(1..)?)?;
    Some((depth, container.children_mut()))
}

/// Finds any node below the root for mutation.
pub(crate) fn find_node_mut<'a>(root: &'a mut Container, parents: &Parents, id: Id) -> Option<&'a mut Node> {
    let path = chain(parents, root.id(), id)?;
    let (last, through) = path.as_slice().split_last()?;
    let parent = container_mut(root, through.get(1..)?)?;
    let position = parent.children().iter().position(|child| child.id() == *last)?;
    parent.children_mut().get_mut(position)
}

/// Records `parent` as the owner of `node` and of everything it holds.
pub(crate) fn index_node(node: &Node, parent: Id, parents: &mut Parents) {
    parents.insert(node.id(), parent);
    if let Some(children) = node.children() {
        for child in children {
            index_node(child, node.id(), parents);
        }
    }
}

/// Forgets `node` and everything it holds.
pub(crate) fn forget_node(node: &Node, parents: &mut Parents) {
    parents.remove(&node.id());
    if let Some(children) = node.children() {
        for child in children {
            forget_node(child, parents);
        }
    }
}

/// Attaches `node` to `parent`'s children — at `index` when one is named — and records where it
/// hangs, so the one place that changes the shape of the tree is also the one place that keeps the
/// index true.
pub(crate) fn attach(
    root: &mut Container,
    parents: &mut Parents,
    parent: Id,
    index: Option<usize>,
    node: Node,
) -> Option<Id> {
    let mut added = Parents::default();
    index_node(&node, parent, &mut added);
    let id = node.id();
    let (_, children) = find_container_mut(root, parents, parent)?;
    match index {
        Some(index) => children.insert(index.min(children.len()), node),
        None => children.push(node),
    }
    parents.extend(added);
    Some(id)
}

/// Removes `id` and its whole subtree, forgetting every id it held.
pub(crate) fn detach(root: &mut Container, parents: &mut Parents, id: Id) -> Option<Node> {
    let parent = *parents.get(&id)?;
    let (_, children) = find_container_mut(root, parents, parent)?;
    let position = children.iter().position(|child| child.id() == id)?;
    let node = children.remove(position);
    forget_node(&node, parents);
    Some(node)
}

/// The local axis-aligned bounding box of the nominal panel boxes below `children`.
///
/// Returns `(min, max)` in the frame of the container that owns `children`, or `None` when the
/// subtree holds no panel or no finite corner. The walk starts from an identity parent, so each
/// child's own placement is relative to the frame being measured and no world lookup is needed per
/// panel.
pub(crate) fn panel_bounds(children: &[Node], parent: Placement, depth: u32) -> Option<(DVec3, DVec3)> {
    if depth > Project::MAX_ASSEMBLY_DEPTH {
        return None;
    }
    let mut bounds: Option<(DVec3, DVec3)> = None;
    let mut include = |point: DVec3| {
        if point.is_finite() {
            bounds = Some(match bounds {
                Some((min, max)) => (min.min(point), max.max(point)),
                None => (point, point),
            });
        }
    };
    for child in children {
        let Ok(relative) = Placement::compose(parent, child.placement()) else {
            continue;
        };
        match child {
            Node::Panel(panel) => {
                panel_corner_box(panel, relative, &mut include);
            }
            Node::Object(object) => {
                if let Some((min, max)) = object_bounds_mm(object.geometry()) {
                    for x in [min.x, max.x] {
                        for y in [min.y, max.y] {
                            for z in [min.z, max.z] {
                                include(relative.transform_point(DVec3::new(x, y, z)));
                            }
                        }
                    }
                }
            }
            Node::Container(container) => {
                if let Some((min, max)) = panel_bounds(container.children(), relative, depth.saturating_add(1)) {
                    include(min);
                    include(max);
                }
            }
            Node::Array(array) => {
                if let Some((min, max)) = panel_bounds(array.children(), relative, depth.saturating_add(1)) {
                    include(min);
                    include(max);
                }
            }
            Node::Instance(instance) => {
                // A placeholder of the box the instance was measured at: the parts inside it belong
                // to the catalogue and are not nodes here, and a scene without its record still has
                // to be seen where it was (`docs/domain/document.md` §5.4).
                if let Some(bounds) = instance.last_known_bounds() {
                    let (min, max) = (bounds.min_mm(), bounds.max_mm());
                    for x in [min[0], max[0]] {
                        for y in [min[1], max[1]] {
                            for z in [min[2], max[2]] {
                                include(relative.transform_point(DVec3::new(x, y, z)));
                            }
                        }
                    }
                }
            }
            // A drilling's origin is its position point and its axis has no length, so the
            // point is the whole of its bounds.
            Node::Drilling(drilling) => include(relative.transform_point(drilling.placement().translation())),
            Node::Camera(_) | Node::Light(_) => {}
        }
    }
    bounds
}

/// Includes the eight nominal corners of one panel into a bounds collector.
fn panel_corner_box(panel: &crate::Panel, relative: Placement, include: &mut impl FnMut(DVec3)) {
    let Ok(frame) = Placement::compose(relative, panel.kind().stance()) else {
        return;
    };
    let size = panel.nominal_size();
    let length = size.length().millimetres_f64();
    let width = size.width().millimetres_f64();
    let thickness = panel.last_known_thickness().millimetres_f64();
    for x in [0.0, length] {
        for y in [0.0, width] {
            for z in [0.0, thickness] {
                include(frame.transform_point(DVec3::new(x, y, z)));
            }
        }
    }
}

/// The local bounding box of an object's geometry, in millimetres.
pub(crate) fn object_bounds_mm(geometry: &Geometry) -> Option<(DVec3, DVec3)> {
    match geometry {
        Geometry::Mesh(asset) => {
            let (min, max) = asset.as_mesh().bounds_micrometres();
            let to_point = |values: [i64; 3]| {
                DVec3::new(values[0] as f64 / 1000.0, values[1] as f64 / 1000.0, values[2] as f64 / 1000.0)
            };
            Some((to_point(min), to_point(max)))
        }
        Geometry::Constructive(constructive) => {
            if let Some(loft) = constructive.loft_feature() {
                return loft.bounds_mm();
            }
            if let Some(sweep) = constructive.sweep_feature() {
                return sweep.bounds_mm(constructive.path());
            }
            let (min, max) = constructive.path().bounds_micrometres();
            let height = constructive.height()?.micrometres();
            Some((
                DVec3::new(min[0] as f64 / 1000.0, min[1] as f64 / 1000.0, 0.0),
                DVec3::new(max[0] as f64 / 1000.0, max[1] as f64 / 1000.0, height as f64 / 1000.0),
            ))
        }
        Geometry::Primitive(primitive) => {
            let (min, max) = primitive.bounds_micrometres();
            let to_point = |values: [i64; 3]| {
                DVec3::new(values[0] as f64 / 1000.0, values[1] as f64 / 1000.0, values[2] as f64 / 1000.0)
            };
            Some((to_point(min), to_point(max)))
        }
        Geometry::Path(path) => {
            let (min, max) = path.bounds_micrometres();
            Some((
                DVec3::new(min[0] as f64 / 1000.0, min[1] as f64 / 1000.0, 0.0),
                DVec3::new(max[0] as f64 / 1000.0, max[1] as f64 / 1000.0, 0.0),
            ))
        }
        Geometry::Contours(contours) => {
            let (min, max) = contours.bounds_micrometres();
            Some((
                DVec3::new(min[0] as f64 / 1000.0, min[1] as f64 / 1000.0, 0.0),
                DVec3::new(max[0] as f64 / 1000.0, max[1] as f64 / 1000.0, 0.0),
            ))
        }
        Geometry::Profile(member) => member.bounds_mm(),
    }
}

pub(crate) fn node_height(node: &Node) -> u32 {
    match node {
        Node::Panel(_) | Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => {
            1
        }
        Node::Container(container) => container.children().iter().map(node_height).max().unwrap_or(0).saturating_add(1),
        Node::Array(array) => array.children().iter().map(node_height).max().unwrap_or(0).saturating_add(1),
    }
}

pub(crate) fn count_nodes(node: &Node) -> u64 {
    let own = match node {
        // A panel's machining ids are document ids too: they are scanned for uniqueness with the
        // nodes, so a copy of a milled panel needs one id per record.
        Node::Panel(panel) => 1u64.saturating_add(panel.machining().len() as u64),
        Node::Object(_) | Node::Camera(_) | Node::Light(_) | Node::Instance(_) | Node::Drilling(_) => 1,
        Node::Container(container) => return count_container_nodes(container),
        Node::Array(array) => return count_container_nodes(array.container()),
    };
    own.saturating_add(
        node.children().map_or(0, |children| children.iter().map(count_nodes).fold(0, u64::saturating_add)),
    )
}

/// The ids a copy of one container's whole subtree needs, the container itself included.
pub(crate) fn count_container_nodes(container: &Container) -> u64 {
    1u64.saturating_add(container.children().iter().map(count_nodes).fold(0, u64::saturating_add))
}

/// Gives a copied subtree the ids `count_nodes` accounted for, and records where each node went.
///
/// The map answers what a document reference must point at after the copy: a reference that named a
/// node of the original names the node it was copied to (`Properties::remap_references`).
pub(crate) fn assign_new_ids(
    node: &mut Node,
    ids: &mut impl Iterator<Item = Id>,
    map: &mut BTreeMap<Id, Id>,
) -> Result<Id, ProjectError> {
    let id = ids.next().ok_or(ProjectError::IdSpaceExhausted)?;
    map.insert(node.id(), id);
    match node {
        Node::Panel(panel) => {
            panel.set_node_id(id);
            let count = panel.machining().len();
            let mut machining = Vec::with_capacity(count);
            for _ in 0..count {
                machining.push(ids.next().ok_or(ProjectError::IdSpaceExhausted)?);
            }
            panel.reassign_machining_ids(&machining);
        }
        Node::Object(object) => object.set_node_id(id),
        Node::Camera(camera) => camera.set_node_id(id),
        Node::Light(light) => light.set_node_id(id),
        Node::Instance(instance) => instance.set_node_id(id),
        Node::Drilling(drilling) => drilling.set_node_id(id),
        Node::Container(container) => {
            container.set_node_id(id);
            for child in container.children_mut() {
                assign_new_ids(child, ids, map)?;
            }
        }
        Node::Array(array) => {
            array.container_mut().set_node_id(id);
            for child in array.children_mut() {
                assign_new_ids(child, ids, map)?;
            }
            let mut record = array.record().clone();
            record.remap_source(map);
            array.set_record(record);
        }
    }
    Ok(id)
}

/// The same, for a copy whose root is the container itself: a part document's root is one.
pub(crate) fn assign_new_container_ids(
    container: &mut Container,
    ids: &mut impl Iterator<Item = Id>,
    map: &mut BTreeMap<Id, Id>,
) -> Result<Id, ProjectError> {
    let id = ids.next().ok_or(ProjectError::IdSpaceExhausted)?;
    map.insert(container.id(), id);
    container.set_node_id(id);
    for child in container.children_mut() {
        assign_new_ids(child, ids, map)?;
    }
    Ok(id)
}

/// Points every document reference inside a copied subtree at the node it was copied to.
pub(crate) fn remap_references(node: &mut Node, map: &BTreeMap<Id, Id>) {
    node.properties_mut().remap_references(map);
    if let Some(children) = node.children_mut() {
        for child in children {
            remap_references(child, map);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::fixtures::*;
    use crate::*;

    use geom::{DQuat, DVec3};

    #[test]
    fn world_placement_composes_the_chain_and_lists_geometry() {
        let mut project = sample_project();
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");
        let shelf = Id::new(2).expect("shelf id");
        let root = project.root().id();

        project
            .set_node_placement(
                drawer,
                Placement::new(DVec3::new(10.0, 0.0, 0.0), DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2))
                    .expect("drawer placement"),
            )
            .expect("place drawer");
        project
            .set_node_placement(
                front,
                Placement::new(DVec3::new(1.0, 0.0, 0.0), DQuat::IDENTITY).expect("front placement"),
            )
            .expect("place front");

        let world = project.world_placement(front).expect("front world placement");
        let origin = world.transform_point(DVec3::ZERO);
        assert!((origin - DVec3::new(10.0, 1.0, 0.0)).length() < 1.0e-12, "origin was {origin:?}");
        let world = project.world_placement(drawer).expect("drawer world placement");
        assert!((world.transform_point(DVec3::ZERO) - DVec3::new(10.0, 0.0, 0.0)).length() < 1.0e-12);
        assert_eq!(project.world_placement(root), Some(Placement::IDENTITY));
        assert_eq!(project.world_placement(Id::new(999).expect("id")), None);

        let cube = project
            .add_object(
                drawer,
                "Bracket",
                Placement::IDENTITY,
                Geometry::mesh(crate::testing::cube_mesh(Length::from_millimetres(20).expect("size"))),
            )
            .expect("add a geometry object");

        assert_eq!(project.geometry_ids_under(root), Some(vec![shelf, front, cube]));
        assert_eq!(project.geometry_ids_under(drawer), Some(vec![front, cube]));
        assert_eq!(project.geometry_ids_under(shelf), Some(vec![shelf]));
        assert_eq!(project.geometry_ids_under(cube), Some(vec![cube]));
        assert_eq!(project.geometry_ids_under(Id::new(999).expect("id")), None);
    }

    #[test]
    fn default_pivots_are_stored_and_keep_their_meaning() {
        let mut project = sample_project();
        let shelf = Id::new(2).expect("shelf id");
        let drawer = Id::new(3).expect("drawer id");
        let root = project.root().id();

        // A panel starts at its local zero, a container is born at its own origin — a group puts
        // the centre of its children into the translation instead — and the root is always zero.
        assert_eq!(project.pivot_local(shelf), Some(PivotLocal::ZERO));
        assert_eq!(project.pivot_local(drawer), Some(PivotLocal::ZERO));
        assert_eq!(project.pivot_local(root), Some(PivotLocal::ZERO));

        project
            .set_node_placement(
                shelf,
                Placement::new(DVec3::new(100.0, 200.0, 300.0), DQuat::IDENTITY).expect("shelf placement"),
            )
            .expect("place shelf");
        project
            .set_node_placement(
                drawer,
                Placement::new(DVec3::new(10.0, 20.0, 30.0), DQuat::IDENTITY).expect("drawer placement"),
            )
            .expect("place drawer");

        // Placing a node changes only its world pivot, never the stored local one.
        assert_eq!(project.pivot_local_mm(shelf), Some(DVec3::ZERO));
        assert_eq!(project.pivot_world(shelf), Some(DVec3::new(100.0, 200.0, 300.0)));
        assert_eq!(project.pivot_local_mm(drawer), Some(DVec3::ZERO));
        assert_eq!(project.pivot_world(drawer), Some(DVec3::new(10.0, 20.0, 30.0)));
        assert_eq!(project.pivot_local_mm(root), Some(DVec3::ZERO));
        assert_eq!(project.pivot_world(root), Some(DVec3::ZERO));

        let empty_placement = Placement::new(DVec3::new(-5.0, 7.0, 9.0), DQuat::IDENTITY).expect("empty placement");
        let empty = project.add_component(root, "Empty", empty_placement).expect("add empty assembly");
        assert_eq!(project.pivot_local_mm(empty), Some(DVec3::ZERO));
        assert_eq!(project.pivot_world(empty), Some(DVec3::new(-5.0, 7.0, 9.0)));
        assert_eq!(project.pivot_local_mm(Id::new(999).expect("id")), None);
        assert_eq!(project.pivot_world(Id::new(999).expect("id")), None);
    }

    #[test]
    fn a_container_pivot_is_local_and_turns_with_the_container() {
        let mut project = sample_project();
        let drawer = Id::new(3).expect("drawer id");
        project.center_node_pivot(drawer).expect("author a pivot at the children's centre");
        project
            .set_node_placement(
                drawer,
                Placement::new(DVec3::new(10.0, 20.0, 30.0), DQuat::IDENTITY).expect("drawer placement"),
            )
            .expect("place drawer");
        assert_eq!(project.pivot_local_mm(drawer), Some(DVec3::new(350.0, 250.0, 9.0)));

        let turn = DQuat::from_rotation_z(std::f64::consts::FRAC_PI_2);
        project
            .set_node_placement(
                drawer,
                Placement::new(DVec3::new(10.0, 20.0, 30.0), turn).expect("turned drawer placement"),
            )
            .expect("turn drawer");

        let local = project.pivot_local_mm(drawer).expect("local pivot");
        assert!(
            (local - DVec3::new(350.0, 250.0, 9.0)).length() < 1.0e-12,
            "the local pivot must not jump, was {local:?}"
        );
        let world = project.pivot_world(drawer).expect("world pivot");
        assert!((world - DVec3::new(-240.0, 370.0, 39.0)).length() < 1.0e-12, "world pivot was {world:?}");
    }

    #[test]
    fn pivots_are_authored_once_and_survive_later_edits() {
        let mut project = sample_project();
        let root = project.root().id();
        let drawer = Id::new(3).expect("drawer id");
        let front = Id::new(4).expect("front id");

        // A panel's pivot is derived from its base corner and cannot be authored.
        assert_eq!(project.pivot_local_mm(front), Some(DVec3::ZERO));
        assert!(matches!(project.center_node_pivot(front), Err(ProjectError::PanelPivotIsDerived { .. })));

        // Centring a container uses the union of its panels, including their child placements.
        project
            .set_node_placement(
                front,
                Placement::new(DVec3::new(1.0, 2.0, 3.0), DQuat::IDENTITY).expect("front placement"),
            )
            .expect("place front");
        project.center_node_pivot(drawer).expect("centre drawer");
        assert_eq!(project.pivot_local_mm(drawer), Some(DVec3::new(351.0, 252.0, 12.0)));

        // Moving or resizing geometry does not move the stored pivot.
        let pivot = project.pivot_local(drawer);
        project
            .set_node_placement(
                drawer,
                Placement::new(DVec3::new(10.0, 20.0, 30.0), DQuat::IDENTITY).expect("drawer placement"),
            )
            .expect("place drawer");
        project
            .set_panel_nominal_size(front, PanelNominalSize::new(millimetres(900), millimetres(600)).expect("size"))
            .expect("resize front");
        assert_eq!(project.pivot_local(drawer), pivot);

        // An explicit zero is a real value, and the root has no editable pivot.
        project.set_node_pivot(drawer, PivotLocal::ZERO).expect("clear the pivot");
        assert_eq!(project.pivot_local_mm(drawer), Some(DVec3::ZERO));
        assert!(matches!(project.set_node_pivot(root, PivotLocal::ZERO), Err(ProjectError::RootImmutable { .. })));
        assert!(matches!(project.center_node_pivot(root), Err(ProjectError::RootImmutable { .. })));
    }
}
