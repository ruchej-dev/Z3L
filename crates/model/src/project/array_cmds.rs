//! Commands that build, edit, synchronise and bake a parametric array (N48, ADR 0381).
//!
//! An array is a plain container carrying one typed [`ArrayRecord`] in its system `array`
//! property. Its children are the source node followed by every repeated member in grid order
//! (`x` fastest, then `y`, then `z`), so the tree, frame, picking, bounds and history keep working
//! with ordinary nodes. The controller sits at the source's original placement and the source child
//! stands at identity, which makes the controller's own frame the array's direction frame.
//!
//! Copies mode keeps each member's content independent; linked mode refreshes every member from the
//! source after a command changed it, inside the same revision and undo entry. Baking removes the
//! controller and leaves the source and every member as ordinary siblings without moving them.

use std::collections::{BTreeMap, HashSet};

use geom::{DQuat, DVec3};
use units::Length;

use super::contact_cutline::strip_contact_cutout_links;
use crate::tree::{assign_new_ids, count_nodes, node_height, remap_references};
use crate::*;

/// The default pitch on an axis the source measures no extent on.
const DEFAULT_ARRAY_SPACING_MM: i64 = 100;

/// The record an array node carries, or `None` when `id` is not an array.
pub fn array_record_of(project: &Project, id: Id) -> Option<ArrayRecord> {
    project.node(id)?.as_array().map(|array| array.record().clone())
}

impl Project {
    /// The typed array record carried by `id`, when it is an array controller.
    pub fn array_record(&self, id: Id) -> Option<ArrayRecord> {
        array_record_of(self, id)
    }

    /// Whether `id` is an array node.
    pub fn is_array(&self, id: Id) -> bool {
        self.node(id).and_then(Node::as_array).is_some()
    }

    /// Whether `id` can be the source of a new array.
    ///
    /// The root owns the world frame, and a node that is an array controller or hangs inside one
    /// cannot seed a second array because its source edits would be synchronised by two records.
    pub fn can_create_array(&self, id: Id) -> bool {
        id != self.root.id() && self.contains_node(id) && !self.in_array(id)
    }

    /// Whether `id` is an array controller or a node inside one.
    pub fn in_array(&self, id: Id) -> bool {
        let mut current = id;
        let mut steps = 0u32;
        while steps <= Self::MAX_ASSEMBLY_DEPTH {
            if self.is_array(current) {
                return true;
            }
            let Some(parent) = self.parent_of(current) else {
                return false;
            };
            if parent == self.root.id() {
                return false;
            }
            current = parent;
            steps = steps.saturating_add(1);
        }
        false
    }

    /// The defaults a creation control offers for `source`'s array: 2 × 1 × 1 with the source's
    /// own local extent on each axis as pitch, or 100 mm where the extent is empty.
    pub fn default_array(&self, source: Id) -> Result<([u32; 3], [Length; 3]), ProjectError> {
        if source == self.root.id() {
            return Err(ProjectError::RootImmutable { id: source });
        }
        if !self.contains_node(source) {
            return Err(ProjectError::NodeNotFound { id: source });
        }
        if self.in_array(source) {
            return Err(ArrayError::NestedSource { id: source }.into());
        }
        let fallback = Length::from_micrometres(DEFAULT_ARRAY_SPACING_MM.saturating_mul(1_000));
        let mut spacing = [fallback; 3];
        if let Some((min, max)) = self.bounds_local(source) {
            let size = max - min;
            for (axis, extent) in [size.x, size.y, size.z].into_iter().enumerate() {
                if let Some(length) = Length::from_millimetres_f64(extent)
                    && length.is_positive()
                    && let Some(slot) = spacing.get_mut(axis)
                {
                    *slot = length;
                }
            }
        }
        Ok(([2, 1, 1], spacing))
    }

    /// Wraps `source` in an array controller repeated by `counts` and `spacing` and bumps the
    /// revision once.
    ///
    /// Every placement and every id the members need is validated and reserved before the tree
    /// moves, so a refused count, spacing or bound leaves the document, its id counter and its
    /// revision untouched.
    pub fn create_array(
        &mut self,
        source: Id,
        counts: [u32; 3],
        spacing: [Length; 3],
        mode: ArrayMode,
    ) -> Result<Id, ProjectError> {
        if source == self.root.id() {
            return Err(ProjectError::RootImmutable { id: source });
        }
        let source_node = self.node(source).ok_or(ProjectError::NodeNotFound { id: source })?.clone();
        if self.in_array(source) {
            return Err(ArrayError::NestedSource { id: source }.into());
        }
        let parent = self.parent_of(source).ok_or(ProjectError::NodeNotFound { id: source })?;
        let (parent_depth, _) =
            self.container_with_depth(parent).ok_or(ProjectError::ContainerNotFound { id: parent })?;
        let depth = parent_depth
            .checked_add(node_height(&source_node))
            .and_then(|value| value.checked_add(1))
            .ok_or(ProjectError::TooDeep { max: Self::MAX_ASSEMBLY_DEPTH })?;
        if depth > Self::MAX_ASSEMBLY_DEPTH {
            return Err(ProjectError::TooDeep { max: Self::MAX_ASSEMBLY_DEPTH });
        }
        let index = self
            .container(parent)
            .and_then(|container| container.children().iter().position(|child| child.id() == source))
            .ok_or(ProjectError::NodeNotFound { id: source })?;

        let mut source_inside = source_node.clone();
        source_inside.set_placement(Placement::IDENTITY);
        let record = ArrayRecord::new(source, counts, spacing, mode, source_inside.clone())?;
        let total = record.total()?;
        let member_count = total.saturating_sub(1);
        let mut placements = Vec::with_capacity(usize::try_from(member_count).unwrap_or(0));
        for grid in 1..total {
            placements.push(member_placement(Placement::IDENTITY, grid, counts, spacing)?);
        }

        let per_copy = count_nodes(&source_node);
        let copy_ids = member_count.checked_mul(per_copy).ok_or(ProjectError::IdSpaceExhausted)?;
        let total_ids = copy_ids.checked_add(1).ok_or(ProjectError::IdSpaceExhausted)?;
        let next_revision = self.next_revision()?;
        let mut fresh = self.allocate_ids(total_ids)?.into_iter();
        let controller_id = fresh.next().ok_or(ProjectError::IdSpaceExhausted)?;
        let controller_name = self.unique_child_name(parent, &format!("{} array", source_node.name()));

        let mut taken = HashSet::new();
        taken.insert(source_inside.name().to_owned());
        let mut members = Vec::with_capacity(usize::try_from(member_count).unwrap_or(0));
        for (offset, placement) in placements.into_iter().enumerate() {
            let grid = u64::try_from(offset).unwrap_or(u64::MAX).saturating_add(1);
            let root_id = fresh.next().ok_or(ProjectError::IdSpaceExhausted)?;
            let name = unique_member_name(source_inside.name(), grid.saturating_add(1), &mut taken);
            let node = copy_from_source(&source_node, root_id, &mut fresh, placement, Some(name))?;
            members.push(node);
        }

        let Some(mut moved) = self.detach(source) else {
            return Err(ProjectError::NodeNotFound { id: source });
        };
        moved.set_placement(Placement::IDENTITY);
        let mut children = Vec::with_capacity(members.len().saturating_add(1));
        children.push(moved);
        children.extend(members);
        let controller = Container::new(controller_id, controller_name, source_node.placement(), children);
        let array = ArrayNode::new(controller, record);
        if self.attach(parent, Some(index), Node::Array(array)).is_none() {
            return Err(ProjectError::ContainerNotFound { id: parent });
        }
        self.revision = next_revision;
        Ok(controller_id)
    }

    /// Edits an array's counts, spacing and mode and bumps the revision once.
    ///
    /// Existing members keep their ids and, in copies mode, their own content: only their
    /// placements follow the new grid. New members are cloned from the source; members past the new
    /// total are removed. Switching to linked mode refreshes every member from the source at once.
    pub fn set_array(
        &mut self,
        array: Id,
        counts: [u32; 3],
        spacing: [Length; 3],
        mode: ArrayMode,
    ) -> Result<Revision, ProjectError> {
        let record = self.array_record(array).ok_or(ArrayError::NotAnArray { id: array })?;
        let source = record.source();
        let source_node = self.node(source).ok_or(ProjectError::NodeNotFound { id: source })?.clone();
        if self.parent_of(source) != Some(array) {
            return Err(ArrayError::SourceNotChild { array, node: source }.into());
        }
        let updated = record.with_settings(counts, spacing, mode)?;
        let total = updated.total()?;
        let wanted_members = total.saturating_sub(1);
        let source_placement = source_node.placement();
        for grid in 1..total {
            member_placement(source_placement, grid, counts, spacing)?;
        }

        let children: Vec<Id> = self
            .container(array)
            .ok_or(ProjectError::NotAnOrdinaryContainer { id: array })?
            .children()
            .iter()
            .filter(|child| child.id() != source)
            .map(Node::id)
            .collect();
        let existing_members =
            u64::try_from(children.len()).map_err(|_| ArrayError::MemberOutOfRange { index: u64::MAX })?;
        let kept_existing = existing_members.min(wanted_members);
        let add_count = wanted_members.saturating_sub(existing_members);

        let mut existing_targets = Vec::with_capacity(usize::try_from(kept_existing).unwrap_or(0));
        let mut old_names = Vec::with_capacity(usize::try_from(kept_existing).unwrap_or(0));
        for (offset, member) in children.iter().take(usize::try_from(kept_existing).unwrap_or(0)).enumerate() {
            let grid = u64::try_from(offset).unwrap_or(u64::MAX).saturating_add(1);
            let placement = member_placement(source_placement, grid, counts, spacing)?;
            let name = self.node(*member).map(Node::name).unwrap_or_default().to_owned();
            old_names.push(name);
            existing_targets.push((*member, placement));
        }
        let mut new_grids = Vec::with_capacity(usize::try_from(add_count).unwrap_or(0));
        for offset in 0..add_count {
            let grid = existing_members.saturating_add(1).saturating_add(offset);
            let placement = member_placement(source_placement, grid, counts, spacing)?;
            new_grids.push((grid, placement));
        }

        let mode_changed = record.mode() != mode;
        let content_changed = mode == ArrayMode::Linked && (mode_changed || record.source_snapshot() != &source_node);
        let per_copy = count_nodes(&source_node);
        let sync_per_member = per_copy.saturating_sub(1);
        let sync_fresh = if content_changed {
            kept_existing.checked_mul(sync_per_member).ok_or(ProjectError::IdSpaceExhausted)?
        } else {
            0
        };
        let new_fresh = add_count.checked_mul(per_copy).ok_or(ProjectError::IdSpaceExhausted)?;
        let total_fresh = sync_fresh.checked_add(new_fresh).ok_or(ProjectError::IdSpaceExhausted)?;
        let next_revision = self.next_revision()?;
        let mut fresh = self.allocate_ids(total_fresh)?.into_iter();

        let mut replacements: BTreeMap<Id, Node> = BTreeMap::new();
        if content_changed {
            for ((member, placement), name) in existing_targets.iter().zip(old_names) {
                let copy = copy_from_source(&source_node, *member, &mut fresh, *placement, Some(name))?;
                replacements.insert(*member, copy);
            }
        }
        let mut taken: HashSet<String> = self
            .container(array)
            .map(|container| container.children().iter().map(|child| child.name().to_owned()).collect())
            .unwrap_or_default();
        let mut added = Vec::with_capacity(usize::try_from(add_count).unwrap_or(0));
        for (grid, placement) in new_grids {
            let root_id = fresh.next().ok_or(ProjectError::IdSpaceExhausted)?;
            let name = unique_member_name(source_node.name(), grid.saturating_add(1), &mut taken);
            let node = copy_from_source(&source_node, root_id, &mut fresh, placement, Some(name))?;
            added.push(node);
        }

        let extras: Vec<Id> = children.iter().skip(usize::try_from(kept_existing).unwrap_or(0)).copied().collect();
        for extra in extras {
            let _ = self.detach(extra);
        }
        for (member, placement) in existing_targets {
            if let Some(node) = replacements.remove(&member) {
                if !self.replace_contents(member, node) {
                    return Err(ProjectError::NodeNotFound { id: member });
                }
            } else if let Some(node) = self.node_mut(member) {
                node.set_placement(placement);
            } else {
                return Err(ProjectError::NodeNotFound { id: member });
            }
        }
        for node in added {
            if self.attach(array, None, node).is_none() {
                return Err(ProjectError::ContainerNotFound { id: array });
            }
        }
        let stored = updated.with_snapshot(source_node);
        self.store_array_record(array, &stored)?;
        self.revision = next_revision;
        Ok(next_revision)
    }

    /// Refreshes every linked array whose source node changed since the members were last synced.
    ///
    /// This runs after each command in the session (never bumping the revision itself), so a
    /// command that edits a source updates its linked members in the same revision and the same
    /// undo entry. Copies-mode arrays and arrays whose source did not change are left alone; a
    /// source that left the tree drops its array record so the controller becomes an ordinary group.
    pub fn sync_arrays(&mut self) -> Result<(), ProjectError> {
        let controllers = self.array_controllers();
        for array in controllers {
            let Some(record) = self.array_record(array) else {
                continue;
            };
            let source = record.source();
            let Some(source_node) = self.node(source).cloned() else {
                self.clear_array_record(array);
                continue;
            };
            if self.parent_of(source) != Some(array) {
                self.clear_array_record(array);
                continue;
            }
            if record.mode() != ArrayMode::Linked || record.source_snapshot() == &source_node {
                continue;
            }
            let child_ids: Vec<Id> = self
                .container(array)
                .map(|container| {
                    container.children().iter().filter(|child| child.id() != source).map(Node::id).collect()
                })
                .unwrap_or_default();
            let mut targets = Vec::with_capacity(child_ids.len());
            for (offset, member) in child_ids.iter().enumerate() {
                let grid = u64::try_from(offset).unwrap_or(u64::MAX).saturating_add(1);
                let placement = member_placement(source_node.placement(), grid, record.counts(), record.spacing())?;
                let name = self.node(*member).map(Node::name).unwrap_or_default().to_owned();
                targets.push((*member, placement, name));
            }
            let per_copy = count_nodes(&source_node).saturating_sub(1);
            let member_count =
                u64::try_from(targets.len()).map_err(|_| ArrayError::MemberOutOfRange { index: u64::MAX })?;
            let fresh_needed = member_count.checked_mul(per_copy).ok_or(ProjectError::IdSpaceExhausted)?;
            let mut fresh = self.allocate_ids(fresh_needed)?.into_iter();
            let mut replacements = Vec::with_capacity(targets.len());
            for (member, placement, name) in targets {
                let copy = copy_from_source(&source_node, member, &mut fresh, placement, Some(name))?;
                replacements.push((member, copy));
            }
            let stored = record.with_snapshot(source_node);
            for (member, node) in replacements {
                if !self.replace_contents(member, node) {
                    return Err(ProjectError::NodeNotFound { id: member });
                }
            }
            self.store_array_record(array, &stored)?;
        }
        Ok(())
    }

    /// Converts an array to ordinary objects: removes the array node and leaves its source and
    /// members as ordinary siblings without moving any of them, in one revision.
    ///
    /// Linked members are refreshed first when the source changed since the last command, so the
    /// converted scene holds exactly what the array showed and no parametric record remains.
    pub fn convert_array_to_objects(&mut self, id: Id) -> Result<Revision, ProjectError> {
        if !self.is_array(id) {
            return Err(ArrayError::NotAnArray { id }.into());
        }
        self.sync_arrays()?;
        let node = self.node(id).ok_or(ProjectError::NodeNotFound { id })?.clone();
        let Node::Array(array) = node else {
            return Err(ArrayError::NotAnArray { id }.into());
        };
        let (container, _record) = array.into_parts();
        self.flatten_container(container)
    }

    fn store_array_record(&mut self, array: Id, record: &ArrayRecord) -> Result<(), ProjectError> {
        let Some(node) = self.node_mut(array) else {
            return Err(ProjectError::NodeNotFound { id: array });
        };
        let Some(array) = node.as_array_mut() else {
            return Err(ArrayError::NotAnArray { id: array }.into());
        };
        array.set_record(record.clone());
        Ok(())
    }

    /// Drops an array whose source vanished: the node becomes an ordinary container keeping its
    /// children in place, with no parametric record left.
    fn clear_array_record(&mut self, array: Id) {
        let Some(node) = self.node_mut(array) else {
            return;
        };
        let Some(inner) = node.as_array() else {
            return;
        };
        let (container, _record) = inner.clone().into_parts();
        *node = Node::Container(container);
    }
}

impl Project {
    /// Every container below the root that carries an array record, in tree order.
    fn array_controllers(&self) -> Vec<Id> {
        fn walk(children: &[Node], found: &mut Vec<Id>, depth: u32) {
            if depth > Project::MAX_ASSEMBLY_DEPTH {
                return;
            }
            for child in children {
                match child {
                    Node::Array(array) => {
                        found.push(array.id());
                        walk(array.children(), found, depth.saturating_add(1));
                    }
                    Node::Container(container) => {
                        walk(container.children(), found, depth.saturating_add(1));
                    }
                    Node::Panel(_)
                    | Node::Object(_)
                    | Node::Camera(_)
                    | Node::Light(_)
                    | Node::Instance(_)
                    | Node::Drilling(_) => {}
                }
            }
        }
        let mut found = Vec::new();
        walk(self.root.children(), &mut found, 1);
        found
    }
}

/// The placement of one member grid index relative to the controller's frame.
///
/// The grid walks `x` fastest, then `y`, then `z`. Index 0 is the source itself, which keeps its
/// own placement; every other index composes that placement with the offset along the source's
/// axes, so turning or moving the source inside the controller carries linked members with it.
fn member_placement(
    source: Placement,
    index: u64,
    counts: [u32; 3],
    spacing: [Length; 3],
) -> Result<Placement, ProjectError> {
    if index == 0 {
        return Ok(source);
    }
    let cx = u64::from(counts[0]);
    let cy = u64::from(counts[1]);
    if cx == 0 {
        return Err(ArrayError::CountZero { axis: "x" }.into());
    }
    if cy == 0 {
        return Err(ArrayError::CountZero { axis: "y" }.into());
    }
    let ix = index % cx;
    let iy = (index / cx) % cy;
    let iz = index / cx.saturating_mul(cy).max(1);
    let mut offset = [Length::ZERO; 3];
    for (slot, (step, pitch)) in offset.iter_mut().zip([(ix, spacing[0]), (iy, spacing[1]), (iz, spacing[2])]) {
        let step = i64::try_from(step).map_err(|_| ArrayError::MemberOutOfRange { index })?;
        let value = pitch.micrometres().checked_mul(step).ok_or(ArrayError::MemberOutOfRange { index })?;
        *slot = Length::from_micrometres(value);
    }
    let translation = DVec3::new(offset[0].millimetres_f64(), offset[1].millimetres_f64(), offset[2].millimetres_f64());
    let local = Placement::new(translation, DQuat::IDENTITY).map_err(|_| ArrayError::MemberOutOfRange { index })?;
    Placement::compose(source, local).map_err(|_| ArrayError::MemberOutOfRange { index }.into())
}

/// Copies one source node into a member with `root_id` and fresh interior ids, placed where
/// `placement` says and keeping `name` when one is given.
fn copy_from_source(
    source: &Node,
    root_id: Id,
    fresh: &mut std::vec::IntoIter<Id>,
    placement: Placement,
    name: Option<String>,
) -> Result<Node, ProjectError> {
    let mut copy = source.clone();
    let mut ids = std::iter::once(root_id).chain(fresh.by_ref());
    let mut map = BTreeMap::new();
    let _ = assign_new_ids(&mut copy, &mut ids, &mut map)?;
    remap_references(&mut copy, &map);
    strip_copy_links(&mut copy);
    copy.set_placement(placement);
    if let Some(name) = name {
        copy.set_name(name);
    }
    Ok(copy)
}

/// Removes a copied member's contact binding and derived-cutout link: an array member is a new node
/// and must never share its source's host record or cutout machining.
fn strip_copy_links(node: &mut Node) {
    node.properties_mut().remove(SYSTEM_CONTACT_HOST);
    strip_contact_cutout_links(node);
    if let Some(children) = node.children_mut() {
        for child in children {
            strip_copy_links(child);
        }
    }
}

/// A member name beside the source: `<source> 2`, `<source> 3`, … or the next free suffix.
fn unique_member_name(base: &str, ordinal: u64, taken: &mut HashSet<String>) -> String {
    let first = format!("{base} {ordinal}");
    if taken.insert(first.clone()) {
        return first;
    }
    let bound = u64::try_from(taken.len()).unwrap_or(0).saturating_add(MAX_ARRAY_MEMBERS).saturating_add(2);
    for suffix in 2..=bound {
        let candidate = format!("{first} {suffix}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
    }
    first
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use crate::fixtures::*;

    use super::*;

    fn sample_array_project() -> (Project, Id) {
        let project = sample_project();
        let shelf = Id::new(2).expect("shelf");
        (project, shelf)
    }

    #[test]
    fn a_two_by_three_array_wraps_the_source_and_places_every_member() {
        let (mut project, shelf) = sample_array_project();
        let before = project.panel(shelf).expect("shelf").placement();
        let spacing = [millimetres(800), millimetres(600), Length::ZERO];
        let controller = project.create_array(shelf, [2, 3, 1], spacing, ArrayMode::Copies).expect("create array");
        assert_eq!(project.parent_of(shelf), Some(controller));
        assert_eq!(project.node(controller).map(Node::placement), Some(before));
        assert_eq!(project.panel(shelf).expect("source").placement(), Placement::IDENTITY);
        let record = project.array_record(controller).expect("the record");
        assert_eq!(record.source(), shelf);
        assert_eq!(record.counts(), [2, 3, 1]);
        assert_eq!(record.spacing(), spacing);
        assert_eq!(record.mode(), ArrayMode::Copies);
        assert_eq!(record.total().expect("total"), 6);

        let children = project.container(controller).expect("controller").children();
        assert_eq!(children.len(), 6, "the source and five members");
        let ids: Vec<Id> = children.iter().map(Node::id).collect();
        for (offset, id) in ids.iter().enumerate().skip(1) {
            let ix = offset % 2;
            let iy = offset / 2;
            let placement = project.node(*id).expect("member").placement();
            assert_eq!(
                placement.translation_lengths(),
                Some([
                    Length::from_micrometres(800_000 * ix as i64),
                    Length::from_micrometres(600_000 * iy as i64),
                    Length::ZERO,
                ]),
                "member {offset} lands on its grid point"
            );
        }
        let local = project.bounds_local(controller).expect("array bounds");
        let size = local.1 - local.0;
        assert!((size.x - 1_500.0).abs() < 1e-6, "2 × 700 with 800 pitch spans 1500: {size:?}");
        assert!((size.y - 1_700.0).abs() < 1e-6, "3 × 500 with 600 pitch spans 1700: {size:?}");
        project.validate().expect("the array is a valid tree");
    }

    #[test]
    fn changing_counts_and_spacing_repositions_and_resizes_in_one_revision() {
        let (mut project, shelf) = sample_array_project();
        let controller = project
            .create_array(shelf, [2, 1, 1], [millimetres(800), Length::ZERO, Length::ZERO], ArrayMode::Copies)
            .expect("create");
        let revision = project.revision();
        let copy = project.container(controller).expect("controller").children().get(1).map(Node::id).expect("copy");
        project.rename_node(copy, "Edited copy").expect("rename copy");
        project.set_node_placement(copy, Placement::IDENTITY).expect("place copy");
        let before = project.revision();

        let next = project
            .set_array(controller, [3, 2, 1], [millimetres(700), millimetres(550), Length::ZERO], ArrayMode::Copies)
            .expect("resize array");
        assert_eq!(next.get(), before.get() + 1, "one revision for the whole edit");
        assert!(revision.get() < next.get());
        assert_eq!(project.container(controller).expect("controller").children().len(), 6);
        assert_eq!(
            project.node(copy).map(Node::name),
            Some("Edited copy"),
            "a copies-mode member keeps its content and name"
        );
        let local = project.bounds_local(controller).expect("bounds");
        let size = local.1 - local.0;
        assert!((size.x - 2_100.0).abs() < 1e-6, "3 × 700 with 700 pitch: {size:?}");
        assert!((size.y - 1_050.0).abs() < 1e-6, "2 × 500 with 550 pitch: {size:?}");
    }

    #[test]
    fn linked_members_follow_a_source_edit_and_copies_do_not() {
        let (mut project, shelf) = sample_array_project();
        let linked = project
            .create_array(shelf, [2, 1, 1], [millimetres(800), Length::ZERO, Length::ZERO], ArrayMode::Linked)
            .expect("linked array");
        let linked_member = project.container(linked).expect("linked").children()[1].id();
        let copies_source = {
            let root = project.root().id();
            project
                .add_panel(
                    root,
                    "Other",
                    sample_nominal(),
                    None,
                    sample_thickness(),
                    Placement::new(DVec3::new(3_000.0, 0.0, 0.0), DQuat::IDENTITY).expect("place"),
                )
                .expect("second panel")
        };
        let copies = project
            .create_array(copies_source, [2, 1, 1], [millimetres(800), Length::ZERO, Length::ZERO], ArrayMode::Copies)
            .expect("copies array");
        let copies_member = project.container(copies).expect("copies").children()[1].id();

        let resized = PanelNominalSize::new(millimetres(600), millimetres(450)).expect("size");
        project.set_panel_nominal_size(shelf, resized).expect("resize source");
        project.sync_arrays().expect("sync linked arrays");
        assert_eq!(
            project.panel(linked_member).expect("linked member").nominal_size(),
            resized,
            "a linked member follows the source edit"
        );
        project.set_panel_nominal_size(copies_source, resized).expect("resize copy source");
        project.sync_arrays().expect("sync again");
        assert_eq!(
            project.panel(copies_member).expect("copies member").nominal_size(),
            sample_nominal(),
            "a copy keeps what it had"
        );
    }

    #[test]
    fn zero_counts_and_hostile_totals_are_refused_before_the_tree_moves() {
        let (mut project, shelf) = sample_array_project();
        let before = project.clone();
        let zero = project.create_array(shelf, [0, 1, 1], [Length::ZERO; 3], ArrayMode::Copies);
        assert!(matches!(zero, Err(ProjectError::Array(ArrayError::CountZero { axis: "x" }))));
        let total = project.create_array(shelf, [100, 100, 1], [Length::ZERO; 3], ArrayMode::Copies);
        assert!(matches!(total, Err(ProjectError::Array(ArrayError::TooMany { .. }))));
        let spacing = project.create_array(
            shelf,
            [2, 1, 1],
            [MAX_ARRAY_SPACING.checked_add(Length::from_micrometres(1)).expect("length"), Length::ZERO, Length::ZERO],
            ArrayMode::Copies,
        );
        assert!(matches!(spacing, Err(ProjectError::Array(ArrayError::SpacingOutOfRange { .. }))));
        assert_eq!(project.revision(), before.revision());
        assert_eq!(project.next_id(), before.next_id());
        assert_eq!(project.root(), before.root());
    }

    #[test]
    fn an_array_cannot_be_nested_and_bake_leaves_ordinary_children_in_place() {
        let (mut project, shelf) = sample_array_project();
        let controller = project
            .create_array(shelf, [2, 1, 1], [millimetres(800), Length::ZERO, Length::ZERO], ArrayMode::Linked)
            .expect("array");
        let nested =
            project.create_array(shelf, [2, 1, 1], [millimetres(800), Length::ZERO, Length::ZERO], ArrayMode::Copies);
        assert!(matches!(nested, Err(ProjectError::Array(ArrayError::NestedSource { .. }))));
        let member = project.container(controller).expect("controller").children()[1].id();
        let world = project.world_placement(member).expect("member world");
        let revision = project.convert_array_to_objects(controller).expect("bake");
        assert_eq!(project.revision(), revision);
        assert!(project.array_record(controller).is_none());
        assert!(project.container(controller).is_none(), "the controller is flattened away");
        assert!(project.panel(shelf).is_some());
        assert!(project.panel(member).is_some());
        assert!(
            project.world_placement(member).expect("world after bake").same_transform(world),
            "baking keeps every member in the world where it stood"
        );
    }

    #[test]
    fn arraying_a_panel_keeps_every_other_panels_material_and_copies_the_sources() {
        // U225 regression: creating an array once changed an unrelated frame's panel material. The
        // array copies its source and touches no sibling outside the controller, so another panel's
        // record must stay exactly as the maker set it.
        let mut project = sample_project();
        let source = Id::new(2).expect("shelf");
        let source_material = sample_material();
        project.set_panel_material(source, source_material, sample_thickness()).expect("source material");
        let root = project.root().id();
        let other_material = ItemId::new(1, 2).expect("another board");
        let other = project
            .add_panel(
                root,
                "Other frame side",
                sample_nominal(),
                Some(other_material),
                sample_thickness(),
                Placement::IDENTITY,
            )
            .expect("other panel");
        let before = project.panel(other).expect("other panel").material();
        let controller = project
            .create_array(source, [3, 2, 1], [millimetres(700), millimetres(500), Length::ZERO], ArrayMode::Copies)
            .expect("array");
        assert_eq!(project.panel(other).expect("other panel").material(), before, "unrelated panel material unchanged");
        let children = project.container(controller).expect("controller").children();
        for member in children.iter().skip(1) {
            let panel = match member {
                Node::Panel(panel) => panel,
                _ => panic!("a panel array has panel members"),
            };
            assert_eq!(panel.material(), Some(source_material), "every copied member keeps the source material");
        }
    }

    #[test]
    fn the_record_survives_a_scene_file_and_its_source_reference_remaps_on_copy() {
        let (mut project, shelf) = sample_array_project();
        let controller = project
            .create_array(shelf, [2, 2, 1], [millimetres(800), millimetres(600), Length::ZERO], ArrayMode::Linked)
            .expect("array");
        let text = serde_json::to_string(&project).expect("serialize");
        let loaded: Project = serde_json::from_str(&text).expect("load");
        assert_eq!(loaded.array_record(controller), project.array_record(controller));

        let copy = project.duplicate_node(controller).expect("duplicate controller");
        let copied = project.array_record(copy).expect("copied record");
        assert!(project.parent_of(copied.source()).is_some());
        assert_ne!(copied.source(), shelf, "the copy's record names the copied source");
        assert_eq!(project.parent_of(copied.source()), Some(copy));
        project.validate().expect("copied array is valid");
    }
}
