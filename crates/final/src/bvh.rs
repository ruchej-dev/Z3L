//! A binned-SAH BVH2 over the frame's faces, and the traversal that reads it.
//!
//! The build is Wald's, *On Fast Construction of SAH-based Bounding Volume Hierarchies* (2007): each
//! node bins its faces by centroid into sixteen slabs on every axis with a non-zero centroid spread,
//! costs every split by surface area across all three axes and keeps the cheapest, which is one
//! pass over the range and no sorting (Y77). A node that holds few enough faces, or whose split costs more than testing them,
//! becomes a leaf. The tree is a binary layout depth-first, so a node's right child is its left
//! child plus one and a leaf is a contiguous run of the reordered triangle array.
//!
//! Why a two-wide tree and not a compressed one: a whole kitchen is tens of thousands of faces,
//! and a wide BVH pays in the millions — `plan/notes/Y1.md` carries the measurement behind that
//! decision.
//!
//! Determinism is part of the contract: the same faces in the same order give the same nodes, so
//! a cached tree can be compared rather than trusted, and a test that a revision keyed the tree
//! correctly has something exact to compare.
//!
//! Refuses: a face with a non-finite vertex is dropped by the build (no ray can hit it, and one
//! NaN box would poison every ancestor's); a range that would need a deeper tree than [`MAX_DEPTH`]
//! becomes a leaf, so traversal's fixed stack cannot overflow by construction.
//!
//! Changes when: the split heuristic, the node layout or the traversal order changes.

use geom::{Aabb, DMat4, DVec3};

use crate::ray::{Hit, Ray};
use crate::soup::{Face, Soup};

/// How many bins each axis is divided into while a split is chosen.
const BINS: usize = 16;

/// How many faces a node may hold before it is split.
const MAX_LEAF: usize = 4;

/// How deep the tree may go, which is what bounds traversal's stack.
pub(crate) const MAX_DEPTH: u32 = 48;

/// The relative cost of stepping into a child, in the units the surface-area cost is measured in.
const TRAVERSAL_COST: f64 = 1.0;

/// The relative cost of one triangle test.
const INTERSECTION_COST: f64 = 1.0;

/// The axis byte of a leaf, which splits nothing.
const AXIS_NONE: u8 = 3;

/// The slots traversal may occupy: one per level plus the root, with room to spare.
const MAX_STACK: usize = MAX_DEPTH as usize + 16;

/// One node: a box, and either a run of faces or the index of its left child.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    /// The box around everything below this node.
    bounds: Aabb,
    /// A leaf's first triangle index, or an interior node's left child.
    first: usize,
    /// A leaf's triangle count, or zero for an interior node.
    count: usize,
    /// The axis an interior node was split on; [`AXIS_NONE`] for a leaf.
    axis: u8,
}

impl Node {
    /// The box around everything below this node, in world millimetres.
    pub fn bounds(&self) -> Aabb {
        self.bounds
    }

    /// A leaf's first face index, or an interior node's left child.
    pub fn first(&self) -> usize {
        self.first
    }

    /// A leaf's face count, or zero for an interior node.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The axis an interior node was split on; [`AXIS_NONE`] for a leaf.
    ///
    /// [`AXIS_NONE`] is not public: a caller that needs "which axis" is the debug view, and a caller
    /// that needs "leaf or not" asks [`Node::is_leaf`].
    pub fn axis(&self) -> u8 {
        self.axis
    }

    /// Whether this node holds faces rather than children.
    pub fn is_leaf(&self) -> bool {
        self.count > 0
    }
}

/// The split a node chose: an axis and the last bin that stays on the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Split {
    /// The axis the centroids were binned on.
    axis: u8,
    /// The bin the left side ends at, inclusive.
    bin: usize,
}

/// One unique template in an instanced [`Bvh`]: its reordered faces in [`Bvh::faces`] and its tree
/// root in the combined node list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BvhTemplate {
    pub(crate) face_start: usize,
    pub(crate) face_count: usize,
    pub(crate) node_root: usize,
}

/// One rigid instance in an instanced [`Bvh`], referencing a template and its world transform.
#[derive(Clone, Debug, PartialEq)]
pub struct BvhInstance {
    pub(crate) template: usize,
    pub(crate) transform: DMat4,
}

/// A bounding volume hierarchy over a face list, with optional shared-geometry instances (Y48).
///
/// An ordinary tree is the old one-level structure: `faces` are world-space and `nodes` is their
/// tree. An instanced tree keeps every unique template's faces once, appends each template's own
/// tree after the top-level instance tree, and stores one [`BvhInstance`] per placement. The
/// top-level tree's leaves name runs of instances; an instance's template root names that
/// template's subtree whose leaves name runs of unique faces. Memory and build work therefore scale
/// with unique geometry plus instance count, not with the member count times the vertex count.
#[derive(Clone, Debug, Default)]
pub struct Bvh {
    /// The faces: world-space for an ordinary tree, template-space unique faces for an instanced one.
    faces: Vec<Face>,
    /// For each face in tree order, the index of the source face in the flattened [`Soup`] (Y67).
    ///
    /// The mapping lets a material-only edit replace the material fields of the faces without
    /// rebuilding the tree: the triangles and their order did not change, so the nodes stay valid
    /// and only the face buffer and its dependents are written again.
    sources: Vec<usize>,
    /// The nodes: ordinary tree, or instance tree then template trees in an instanced tree.
    nodes: Vec<Node>,
    /// The instances, in the order the top-level tree's leaves name them.
    instances: Vec<BvhInstance>,
    /// The unique templates of an instanced tree.
    templates: Vec<BvhTemplate>,
    /// How many leading nodes belong to the top-level instance tree (zero for ordinary).
    instance_nodes: usize,
    /// Whether this tree uses the two-level instance layout.
    instanced: bool,
}

impl Bvh {
    /// Builds the tree over `faces`, dropping any whose vertices are not finite.
    pub fn build(faces: Vec<Face>) -> Self {
        // A triangle's box and centroid are read by the split of its node, by the bounds of its
        // children and by the traversal, and computing them once here is the difference between a
        // kitchen's tree in tens of milliseconds and in hundreds: one triangle's box used to be
        // rebuilt three times per tree level.
        let mut items: Vec<Item<(usize, Face)>> = Vec::with_capacity(faces.len());
        for (source, face) in faces.into_iter().enumerate() {
            let Some(bounds) = face.triangle.bounds() else { continue };
            items.push(Item { payload: (source, face), bounds, centroid: face.triangle.centroid() });
        }
        let (ordered, nodes) = build_layout(items);
        let mut sources = Vec::with_capacity(ordered.len());
        let mut faces = Vec::with_capacity(ordered.len());
        for (source, face) in ordered {
            sources.push(source);
            faces.push(face);
        }
        Self { faces, sources, nodes, ..Self::default() }
    }

    /// Builds the tree over a flattened soup, keeping shared-geometry templates unique when the
    /// soup carries instances and taking the ordinary expanded path otherwise.
    pub fn from_soup(soup: &Soup) -> Self {
        if soup.instances.is_empty() || soup.templates.is_empty() {
            return Self::build(soup.faces.clone());
        }
        let mut all_faces: Vec<Face> = Vec::new();
        let mut all_sources: Vec<usize> = Vec::new();
        let mut template_parts: Vec<(BvhTemplate, Vec<Node>)> = Vec::with_capacity(soup.templates.len());
        for template in &soup.templates {
            let slice = soup.faces.get(template.faces.clone()).unwrap_or_default();
            let mut items: Vec<Item<(usize, Face)>> = Vec::with_capacity(slice.len());
            for (local, face) in slice.iter().copied().enumerate() {
                let Some(bounds) = face.triangle.bounds() else { continue };
                items.push(Item {
                    payload: (template.faces.start.saturating_add(local), face),
                    bounds,
                    centroid: face.triangle.centroid(),
                });
            }
            let (ordered, nodes) = build_layout(items);
            // The template's faces are appended in their tree order; its leaf face indices start
            // at zero and are shifted to the concatenated list once every template is placed.
            let part = BvhTemplate { face_start: all_faces.len(), face_count: ordered.len(), node_root: 0 };
            for (source, face) in ordered {
                all_sources.push(source);
                all_faces.push(face);
            }
            template_parts.push((part, nodes));
        }
        // The instance boxes in world space, in soup instance order.
        let mut instance_items: Vec<Item<(usize, DMat4)>> = Vec::with_capacity(soup.instances.len());
        for instance in &soup.instances {
            let Some(template) = template_parts.get(instance.template as usize) else { continue };
            let source = template.0.face_start..template.0.face_start + template.0.face_count;
            let Some(faces) = all_faces.get(source) else { continue };
            let Some(local_bounds) = faces_bounds(faces) else { continue };
            let bounds = transform_bounds(local_bounds, instance.transform);
            instance_items.push(Item {
                payload: (instance.template as usize, instance.transform),
                bounds,
                centroid: (bounds.min() + bounds.max()) * 0.5,
            });
        }
        let (placed, instance_nodes) = build_layout(instance_items);
        let instances: Vec<BvhInstance> =
            placed.into_iter().map(|(template, transform)| BvhInstance { template, transform }).collect();
        let mut nodes = instance_nodes;
        let instance_nodes_len = nodes.len();
        let mut templates = Vec::with_capacity(template_parts.len());
        for (index, (mut part, mut template_nodes)) in template_parts.into_iter().enumerate() {
            let node_buffer = nodes.len();
            part.node_root = node_buffer;
            for node in &mut template_nodes {
                if node.count > 0 {
                    node.first = node.first.saturating_add(part.face_start);
                } else {
                    node.first = node.first.saturating_add(node_buffer);
                }
            }
            // Keep the index consistent with the parts vector even if a template was empty.
            let _ = index;
            templates.push(part);
            nodes.extend(template_nodes);
        }
        Self {
            faces: all_faces,
            sources: all_sources,
            nodes,
            instances,
            templates,
            instance_nodes: instance_nodes_len,
            instanced: true,
        }
    }

    /// Replaces every face's record from the new soup when the triangles still stand in the same
    /// place and order, without rebuilding the tree (Y67).
    ///
    /// A material edit leaves every triangle where it was: the nodes are still the answer for the
    /// ray, and only the face buffer the shader reads needs the new colour, finish and decor
    /// coordinates. Returns `false` when the source faces no longer match this tree — a changed
    /// triangle, count or order — so the caller rebuilds the tree instead of trusting a stale one.
    pub fn update_materials(&mut self, soup: &Soup) -> bool {
        if soup.faces.len() < self.sources.len() || self.faces.len() != self.sources.len() {
            return false;
        }
        let mut updated: Vec<Face> = Vec::with_capacity(self.faces.len());
        for (face, source) in self.faces.iter().zip(&self.sources) {
            let Some(next) = soup.faces.get(*source) else { return false };
            if face.triangle != next.triangle {
                return false;
            }
            updated.push(*next);
        }
        self.faces = updated;
        true
    }

    /// Whether the tree uses the shared-geometry instance layout.
    pub fn is_instanced(&self) -> bool {
        self.instanced
    }

    /// How many unique templates the tree carries; zero for an ordinary tree.
    pub fn template_count(&self) -> usize {
        self.templates.len()
    }

    /// How many instances the tree carries; zero for an ordinary tree.
    pub fn instance_count(&self) -> usize {
        self.instances.len()
    }

    /// The templates of an instanced tree, in face-buffer order.
    pub fn templates(&self) -> &[BvhTemplate] {
        &self.templates
    }

    /// The instances of an instanced tree, in instance-tree leaf order.
    pub fn instances(&self) -> &[BvhInstance] {
        &self.instances
    }

    /// The faces the tree holds, in tree order.
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    /// How many faces the tree holds.
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// The nodes, in the depth-first layout the traversal reads.
    ///
    /// A node's right child is its left child plus one, which is what lets the tracer flatten the
    /// tree for the device without a second index array.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// How many nodes the tree holds; zero for an empty tree.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// The depth of the deepest leaf, or zero for an empty tree.
    pub fn depth(&self) -> u32 {
        let mut deepest = 0;
        let mut work: Vec<(usize, u32)> = Vec::new();
        if !self.nodes.is_empty() {
            work.push((0, 0));
        }
        while let Some((node_index, depth)) = work.pop() {
            let Some(node) = self.nodes.get(node_index) else { continue };
            if node.is_leaf() {
                deepest = deepest.max(depth);
                continue;
            }
            work.push((node.first, depth + 1));
            work.push((node.first + 1, depth + 1));
        }
        deepest
    }

    /// The nearest triangle the ray meets inside `[t_min, t_max]`, and its index in tree order.
    ///
    /// Children are entered nearest first and a hit shortens the far end of every later box test, so
    /// the work falls away as soon as something is in front: the order is what makes a primary ray
    /// cheap, and it changes no answer.
    pub fn intersect(&self, ray: Ray, t_min: f64, t_max: f64) -> Option<(usize, Hit)> {
        if self.instanced {
            return self.intersect_instanced(ray, t_min, t_max);
        }
        let root = self.nodes.first()?;
        ray.bounds_entry(root.bounds, t_min, t_max)?;
        let mut best: Option<(usize, Hit)> = None;
        let mut far = t_max;
        let mut stack: [(usize, f64); MAX_STACK] = [(0, 0.0); MAX_STACK];
        let mut len = 0usize;
        stack[0] = (0, t_min);
        len += 1;
        while len > 0 {
            len -= 1;
            let Some(&(node_index, entry)) = stack.get(len) else { continue };
            if entry > far {
                continue;
            }
            let Some(node) = self.nodes.get(node_index) else { continue };
            if node.is_leaf() {
                for index in node.first..node.first + node.count {
                    let Some(face) = self.faces.get(index) else { continue };
                    if let Some(hit) = face.triangle.intersect(ray, t_min, far) {
                        far = hit.t;
                        best = Some((index, hit));
                    }
                }
                continue;
            }
            // The two children, nearest first; the farther one is pushed first so the nearer pops.
            let mut children: [(usize, f64); 2] = [(node.first, 0.0), (node.first + 1, 0.0)];
            let mut entered = 0usize;
            for child in [node.first, node.first + 1] {
                let Some(child_node) = self.nodes.get(child) else { continue };
                let Some(entry) = ray.bounds_entry(child_node.bounds, t_min, far) else { continue };
                if let Some(slot) = children.get_mut(entered) {
                    *slot = (child, entry);
                    entered += 1;
                }
            }
            if entered == 2 && children[0].1 > children[1].1 {
                children.swap(0, 1);
            }
            for &(child, entry) in children.iter().take(entered) {
                if let Some(slot) = stack.get_mut(len) {
                    *slot = (child, entry);
                    len += 1;
                }
            }
        }
        best
    }
    /// The nearest hit of an instanced tree: walk the top-level instance tree in world space, then
    /// each candidate instance's template tree in the template's frame, returning the unique face
    /// index in the concatenated face buffer and a world-space hit.
    fn intersect_instanced(&self, ray: Ray, t_min: f64, t_max: f64) -> Option<(usize, Hit)> {
        let root = self.nodes.first()?;
        ray.bounds_entry(root.bounds, t_min, t_max)?;
        let mut best: Option<(usize, Hit)> = None;
        let mut far = t_max;
        let mut stack: [(usize, f64); MAX_STACK] = [(0, 0.0); MAX_STACK];
        let mut len = 0usize;
        stack[0] = (0, t_min);
        len += 1;
        while len > 0 {
            len -= 1;
            let Some(&(node_index, entry)) = stack.get(len) else { continue };
            if entry > far || node_index >= self.instance_nodes {
                continue;
            }
            let Some(node) = self.nodes.get(node_index) else { continue };
            if node.is_leaf() {
                for index in node.first..node.first + node.count {
                    let Some(instance) = self.instances.get(index) else { continue };
                    let Some(template) = self.templates.get(instance.template) else { continue };
                    let inverse = instance.transform.inverse();
                    let local_origin = inverse.transform_point3(ray.origin());
                    let local_direction = inverse.transform_vector3(ray.direction());
                    let Some(local_ray) = Ray::new(local_origin, local_direction) else { continue };
                    let Some((face_index, local_hit)) = self.intersect_template(template, local_ray, t_min, far) else {
                        continue;
                    };
                    far = local_hit.t;
                    let normal = instance.transform.transform_vector3(local_hit.normal);
                    best = Some((face_index, Hit { t: local_hit.t, normal, ..local_hit }));
                }
                continue;
            }
            let mut children: [(usize, f64); 2] = [(node.first, 0.0), (node.first + 1, 0.0)];
            let mut entered = 0usize;
            for child in [node.first, node.first + 1] {
                let Some(child_node) = self.nodes.get(child) else { continue };
                let Some(entry) = ray.bounds_entry(child_node.bounds, t_min, far) else { continue };
                if let Some(slot) = children.get_mut(entered) {
                    *slot = (child, entry);
                    entered += 1;
                }
            }
            if entered == 2 && children[0].1 > children[1].1 {
                children.swap(0, 1);
            }
            for &(child, entry) in children.iter().take(entered) {
                if let Some(slot) = stack.get_mut(len) {
                    *slot = (child, entry);
                    len += 1;
                }
            }
        }
        best
    }

    /// The nearest hit of one template's subtree in its own frame.
    fn intersect_template(&self, template: &BvhTemplate, ray: Ray, t_min: f64, t_max: f64) -> Option<(usize, Hit)> {
        let root = self.nodes.get(template.node_root)?;
        ray.bounds_entry(root.bounds, t_min, t_max)?;
        let mut best: Option<(usize, Hit)> = None;
        let mut far = t_max;
        let mut stack: [(usize, f64); MAX_STACK] = [(0, 0.0); MAX_STACK];
        let mut len = 0usize;
        stack[0] = (template.node_root, t_min);
        len += 1;
        while len > 0 {
            len -= 1;
            let Some(&(node_index, entry)) = stack.get(len) else { continue };
            if entry > far {
                continue;
            }
            let Some(node) = self.nodes.get(node_index) else { continue };
            if node.is_leaf() {
                for index in node.first..node.first + node.count {
                    let Some(face) = self.faces.get(index) else { continue };
                    if let Some(hit) = face.triangle.intersect(ray, t_min, far) {
                        far = hit.t;
                        best = Some((index, hit));
                    }
                }
                continue;
            }
            let mut children: [(usize, f64); 2] = [(node.first, 0.0), (node.first + 1, 0.0)];
            let mut entered = 0usize;
            for child in [node.first, node.first + 1] {
                let Some(child_node) = self.nodes.get(child) else { continue };
                let Some(entry) = ray.bounds_entry(child_node.bounds, t_min, far) else { continue };
                if let Some(slot) = children.get_mut(entered) {
                    *slot = (child, entry);
                    entered += 1;
                }
            }
            if entered == 2 && children[0].1 > children[1].1 {
                children.swap(0, 1);
            }
            for &(child, entry) in children.iter().take(entered) {
                if let Some(slot) = stack.get_mut(len) {
                    *slot = (child, entry);
                    len += 1;
                }
            }
        }
        best
    }
}

/// One build item with the two numbers the build reads again and again.
#[derive(Clone, Copy, Debug)]
struct Item<T> {
    /// The payload carried through the reorder (a face, or an instance).
    payload: T,
    /// The box around it, measured once.
    bounds: Aabb,
    /// The average of its geometry, which the split bins by.
    centroid: DVec3,
}

/// Reorders `items` into leaves and builds a binary binned-SAH tree over them.
fn build_layout<T>(mut items: Vec<Item<T>>) -> (Vec<T>, Vec<Node>) {
    let count = items.len();
    let Some(root_bounds) = bounds_of(&items, 0, count) else {
        return (Vec::new(), Vec::new());
    };
    let mut nodes = vec![Node { bounds: root_bounds, first: 0, count, axis: AXIS_NONE }];
    // An explicit work list rather than recursion: the depth is bounded anyway, and a session
    // thread's stack is not this crate's to spend.
    let mut work: Vec<(usize, usize, usize, u32)> = Vec::with_capacity(64);
    work.push((0, 0, count, 0));
    while let Some((node_index, first, count, depth)) = work.pop() {
        let Some(node) = nodes.get(node_index) else { continue };
        let bounds = node.bounds;
        if count <= MAX_LEAF || depth >= MAX_DEPTH {
            continue;
        }
        let spread = centroids_range(&items, first, count);
        let Some(split) = best_split(&items, first, count, bounds) else { continue };
        let mid = partition(&mut items, first, count, spread, split);
        if mid == first || mid == first + count {
            continue;
        }
        let (Some(left_bounds), Some(right_bounds)) =
            (bounds_of(&items, first, mid), bounds_of(&items, mid, first + count))
        else {
            continue;
        };
        let left = nodes.len();
        nodes.push(Node { bounds: left_bounds, first, count: mid - first, axis: AXIS_NONE });
        nodes.push(Node { bounds: right_bounds, first: mid, count: first + count - mid, axis: AXIS_NONE });
        if let Some(father) = nodes.get_mut(node_index) {
            father.first = left;
            father.count = 0;
            father.axis = split.axis;
        }
        work.push((left + 1, mid, first + count - mid, depth + 1));
        work.push((left, first, mid - first, depth + 1));
    }
    (items.into_iter().map(|item| item.payload).collect(), nodes)
}

/// The box around a list of faces, or `None` when none has a finite box.
fn faces_bounds(faces: &[Face]) -> Option<Aabb> {
    let mut bounds: Option<Aabb> = None;
    for face in faces {
        let Some(face_bounds) = face.triangle.bounds() else { continue };
        bounds = Some(bounds.map_or(face_bounds, |current: Aabb| current.union(face_bounds)));
    }
    bounds
}

/// The box around a box after a rigid transform, from its eight corners.
fn transform_bounds(bounds: Aabb, transform: DMat4) -> Aabb {
    let (min, max) = (bounds.min(), bounds.max());
    let corners = [
        DVec3::new(min.x, min.y, min.z),
        DVec3::new(max.x, min.y, min.z),
        DVec3::new(min.x, max.y, min.z),
        DVec3::new(max.x, max.y, min.z),
        DVec3::new(min.x, min.y, max.z),
        DVec3::new(max.x, min.y, max.z),
        DVec3::new(min.x, max.y, max.z),
        DVec3::new(max.x, max.y, max.z),
    ];
    Aabb::of_points(corners.map(|corner| transform.transform_point3(corner))).unwrap_or(bounds)
}

/// The box around a range of faces, or `None` when the range holds none.
fn bounds_of<T>(items: &[Item<T>], first: usize, end: usize) -> Option<Aabb> {
    let mut bounds: Option<Aabb> = None;
    for item in items.get(first..end).unwrap_or_default() {
        bounds = Some(bounds.map_or(item.bounds, |current: Aabb| current.union(item.bounds)));
    }
    bounds
}

/// The full surface area of a box, which is the cost every split is measured in.
fn surface_area(bounds: Aabb) -> f64 {
    let extent = bounds.max() - bounds.min();
    2.0 * (extent.x * extent.y + extent.y * extent.z + extent.z * extent.x)
}

/// The box around the centroids of a range, which is the space a split divides.
fn centroids_range<T>(items: &[Item<T>], first: usize, count: usize) -> Option<Aabb> {
    Aabb::of_points(items.iter().skip(first).take(count).map(|item| item.centroid))
}

/// The cheapest split of a node, or `None` when no split beats testing the faces where they are.
fn best_split<T>(items: &[Item<T>], first: usize, count: usize, bounds: Aabb) -> Option<Split> {
    let parent_area = surface_area(bounds);
    if parent_area <= 0.0 || parent_area.is_nan() {
        return None;
    }
    let spread = centroids_range(items, first, count)?;
    let extent = spread.max() - spread.min();
    let leaf_cost = INTERSECTION_COST * count as f64;
    let mut best: Option<(f64, Split)> = None;
    for axis in 0..3u8 {
        let axis_index = usize::from(axis);
        if extent[axis_index] <= 0.0 || extent[axis_index].is_nan() {
            continue;
        }
        let scale = BINS as f64 / extent[axis_index];
        let origin = spread.min()[axis_index];
        let mut bin_bounds: [Option<Aabb>; BINS] = [None; BINS];
        let mut bin_count: [usize; BINS] = [0; BINS];
        for item in items.iter().skip(first).take(count) {
            let bin = bin_of(item.centroid[axis_index], origin, scale);
            if let Some(slot) = bin_bounds.get_mut(bin) {
                *slot = Some(slot.map_or(item.bounds, |current: Aabb| current.union(item.bounds)));
                if let Some(count_slot) = bin_count.get_mut(bin) {
                    *count_slot = count_slot.saturating_add(1);
                }
            }
        }
        // The areas and counts either side of every bin boundary, built once on each side of the axis.
        let mut left_area = [0.0f64; BINS];
        let mut left_count = [0usize; BINS];
        let mut grown: Option<Aabb> = None;
        let mut running = 0usize;
        for bin in 0..BINS {
            if let Some(bin_box) = bin_bounds[bin] {
                grown = Some(grown.map_or(bin_box, |current: Aabb| current.union(bin_box)));
            }
            running = running.saturating_add(bin_count[bin]);
            left_area[bin] = grown.map_or(0.0, surface_area);
            left_count[bin] = running;
        }
        let mut right_area = [0.0f64; BINS];
        let mut right_count = [0usize; BINS];
        grown = None;
        running = 0;
        for bin in (0..BINS).rev() {
            if let Some(bin_box) = bin_bounds[bin] {
                grown = Some(grown.map_or(bin_box, |current: Aabb| current.union(bin_box)));
            }
            running = running.saturating_add(bin_count[bin]);
            right_area[bin] = grown.map_or(0.0, surface_area);
            right_count[bin] = running;
        }
        for bin in 0..BINS.saturating_sub(1) {
            let left = left_count[bin];
            let right = right_count[bin + 1];
            if left == 0 || right == 0 {
                continue;
            }
            let cost = TRAVERSAL_COST
                + INTERSECTION_COST * (left_area[bin] * left as f64 + right_area[bin + 1] * right as f64) / parent_area;
            if cost >= leaf_cost {
                continue;
            }
            let better = best.is_none_or(|(best_cost, _)| cost < best_cost);
            if better {
                best = Some((cost, Split { axis, bin }));
            }
        }
    }
    best.map(|(_, split)| split)
}

/// The bin a centroid falls into, clamped to the last one so the widest centroid is not out of range.
fn bin_of(value: f64, origin: f64, scale: f64) -> usize {
    let scaled = (value - origin) * scale;
    if scaled <= 0.0 || scaled.is_nan() {
        return 0;
    }
    (scaled as usize).min(BINS - 1)
}

/// Reorders the range so the faces before the returned index are on the left of the split.
fn partition<T>(items: &mut [Item<T>], first: usize, count: usize, spread: Option<Aabb>, split: Split) -> usize {
    let axis_index = usize::from(split.axis);
    let Some(spread) = spread else { return first };
    let extent = spread.max()[axis_index] - spread.min()[axis_index];
    if extent <= 0.0 || extent.is_nan() {
        return first;
    }
    let origin = spread.min()[axis_index];
    let scale = BINS as f64 / extent;
    let mut left = first;
    let mut right = first + count;
    while left < right {
        let Some(item) = items.get(left) else { break };
        if bin_of(item.centroid[axis_index], origin, scale) <= split.bin {
            left += 1;
        } else {
            right -= 1;
            items.swap(left, right);
        }
    }
    left
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::time::{Duration, Instant};

    use crate::ray::Triangle;

    use super::*;

    /// A deterministic pseudo-random generator, so a failure is the same failure twice.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn range(&mut self, low: f64, high: f64) -> f64 {
            low + (high - low) * self.next()
        }

        fn point(&mut self, extent: f64) -> DVec3 {
            DVec3::new(self.range(-extent, extent), self.range(-extent, extent), self.range(-extent, extent))
        }
    }

    /// One face of one grey surface, which is what a flat colour makes of a triangle.
    fn face(triangle: Triangle) -> Face {
        Face::matte(triangle, [0.5, 0.5, 0.5])
    }

    /// A kitchen's worth of quads: `quads` two-triangle faces spread over a 3000 × 2200 × 600 box.
    fn kitchen(quads: usize) -> Vec<Face> {
        let mut faces = Vec::with_capacity(quads * 2);
        for index in 0..quads {
            let x = (index % 100) as f64 * 30.0;
            let y = ((index / 100) % 50) as f64 * 44.0;
            let z = (index / 5000) as f64 * 18.0;
            let a = DVec3::new(x, y, z);
            let b = DVec3::new(x + 28.0, y, z);
            let c = DVec3::new(x + 28.0, y + 42.0, z);
            let d = DVec3::new(x, y + 42.0, z + 6.0);
            faces.push(face(Triangle::new(a, b, c)));
            faces.push(face(Triangle::new(a, c, d)));
        }
        faces
    }

    fn random_scene(faces: usize, extent: f64, seed: u64) -> Vec<Face> {
        let mut rng = Lcg(seed);
        (0..faces).map(|_| face(Triangle::new(rng.point(extent), rng.point(extent), rng.point(extent)))).collect()
    }

    #[test]
    fn the_tree_answers_the_nearest_hit_a_brute_force_scan_finds() {
        let scene = random_scene(400, 1000.0, 7);
        let tree = Bvh::build(scene.clone());
        assert!(tree.node_count() > 1, "400 random triangles split: {}", tree.node_count());
        let mut rng = Lcg(11);
        for _ in 0..500 {
            let ray = Ray::new(rng.point(1500.0), rng.point(1.0)).expect("a ray with a direction");
            let expected = scene
                .iter()
                .filter_map(|face| face.triangle.intersect(ray, 0.0, f64::INFINITY))
                .map(|hit| hit.t)
                .fold(f64::INFINITY, f64::min);
            let answered = tree.intersect(ray, 0.0, f64::INFINITY).map(|(_, hit)| hit.t).unwrap_or(f64::INFINITY);
            assert!(
                (answered == expected) || (answered - expected).abs() <= 1e-9,
                "the tree answered {answered} and the scan {expected} for {ray:?}"
            );
        }
    }

    #[test]
    fn the_tree_is_deterministic_and_empty_input_is_empty() {
        let scene = random_scene(200, 500.0, 3);
        let first = Bvh::build(scene.clone());
        let second = Bvh::build(scene);
        assert_eq!(first.nodes.len(), second.nodes.len());
        assert_eq!(first.faces, second.faces, "the same input gives the same reorder");
        for (a, b) in first.nodes.iter().zip(&second.nodes) {
            assert_eq!(a.first, b.first);
            assert_eq!(a.count, b.count);
            assert_eq!(a.axis, b.axis);
        }
        let empty = Bvh::build(Vec::new());
        assert_eq!(empty.node_count(), 0);
        assert_eq!(empty.face_count(), 0);
        assert_eq!(empty.depth(), 0);
        assert!(empty.intersect(Ray::new(DVec3::ZERO, DVec3::Z).expect("a ray"), 0.0, 1.0).is_none());
    }

    #[test]
    fn a_triangle_with_a_non_finite_vertex_is_dropped_rather_than_poisoning_a_box() {
        let mut scene = random_scene(10, 100.0, 5);
        scene.push(face(Triangle::new(DVec3::NAN, DVec3::ZERO, DVec3::X)));
        scene.push(face(Triangle::new(DVec3::ZERO, DVec3::new(f64::INFINITY, 0.0, 0.0), DVec3::X)));
        let tree = Bvh::build(scene);
        assert_eq!(tree.face_count(), 10, "the two hostile triangles are not in the tree");
        for node in &tree.nodes {
            assert!(node.bounds.min().is_finite() && node.bounds.max().is_finite(), "{node:?}");
        }
    }

    #[test]
    fn a_kitchen_sized_frame_builds_fast_and_shallow() {
        let faces = kitchen(25_000);
        assert_eq!(faces.len(), 50_000);
        let start = Instant::now();
        let tree = Bvh::build(faces);
        let elapsed = start.elapsed();
        println!(
            "BVH build: {} faces, {} nodes, depth {}, {elapsed:?}",
            tree.face_count(),
            tree.node_count(),
            tree.depth()
        );
        assert!(elapsed < Duration::from_millis(500), "a kitchen's tree took {elapsed:?}");
        assert!(tree.depth() < MAX_DEPTH, "a kitchen's tree is not at the depth limit: {}", tree.depth());
        // A binary layout cannot exceed two nodes per leaf, and our leaf size keeps it far below.
        assert!(tree.node_count() < 2 * tree.face_count(), "{} nodes", tree.node_count());
        assert!(
            tree.node_count() * 8 < tree.face_count() * 12,
            "the tree holds more nodes than a coarse split needs: {}",
            tree.node_count()
        );
    }

    #[test]
    fn a_split_compares_all_three_axes_not_only_the_widest_centroid_spread() {
        // Two rows a hundred millimetres apart along Y, each spread across X from -900 to 900: the
        // X spread is far wider, but splitting on Y gives every child a thin box while any X split
        // cuts both rows and keeps the full Y extent, so a binned SAH must choose Y.
        let mut faces = Vec::new();
        for row in [0.0, 100.0] {
            for column in [-900.0, -600.0, -300.0, 0.0, 300.0, 600.0, 900.0] {
                let c = DVec3::new(column, row, 0.0);
                faces.push(face(Triangle::new(
                    c + DVec3::new(-1.0, -0.5, -0.1),
                    c + DVec3::new(1.0, -0.5, -0.1),
                    c + DVec3::new(0.0, 1.0, 0.2),
                )));
            }
        }
        let tree = Bvh::build(faces);
        assert!(!tree.nodes[0].is_leaf(), "the root splits the two rows");
        assert_eq!(
            tree.nodes[0].axis, 1,
            "the Y split is cheaper than the wider X centroid spread, got axis {}",
            tree.nodes[0].axis
        );
    }

    #[test]
    fn a_hit_shortens_the_search_and_a_far_hit_is_not_reported() {
        let scene = kitchen(4);
        let tree = Bvh::build(scene);
        let near = Ray::new(DVec3::new(10.0, 10.0, 100.0), -DVec3::Z).expect("a ray");
        let hit = tree.intersect(near, 0.0, f64::INFINITY).expect("the ray meets the first quad");
        assert!((hit.1.t - 100.0).abs() < 1e-9, "{hit:?}");
        assert!(tree.intersect(near, 0.0, 50.0).is_none(), "a far end short of the face reports nothing");
    }
}
