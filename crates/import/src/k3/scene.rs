//! The scene tree: what a block is placed as, and the groups it is placed under.
//!
//! The tree sits at the end of section six as a count and then length-delimited nodes. A node's kind
//! says what it is: a placed instance of a prototype (type 6), a line (type 2), a group (type 7) or a
//! panel container (type 14) whose children are one board's parts.
//!
//! The two things that make this tree unusual are worth stating before the code. Every matrix is
//! **world**, a leaf's included: applying a leaf's matrix alone reproduces section 2's box, so a
//! parent's matrix is never multiplied in again. And a group's or a panel's own framing starts after a
//! prefix whose meaning is not decoded, so the matrix is found from its own last row and proved by
//! the children fitting exactly to the end of the node.

use crate::error::ImportError;
use crate::k3::{bytes, malformed};

/// The bytes a type-6 node spends after its matrix: two unknown bytes, a block code, a box and an
/// index.
const INSTANCE_SUFFIX: usize = 184;

/// The bytes a type-2 node spends before its two world points.
const LINE_POINTS: usize = 48;

/// The most nodes one tree may hold, so a corrupt count cannot ask for an allocation.
const MAX_NODES: usize = 100_000;

/// The most levels the tree may nest.
const MAX_DEPTH: usize = 128;

/// The end of a node's payload where a type-6 matrix begins, counted back from the node's end.
const MATRIX_FROM_END: usize = INSTANCE_SUFFIX;

/// Where a group's child count lies, counted forward from the start of its matrix.
const GROUP_CHILDREN: usize = 176;
const GROUP_CHILDREN_START: usize = 180;

/// One node of the tree.
#[derive(Clone, Debug)]
pub struct Node {
    /// The byte the node starts at, relative to section six.
    pub offset: usize,
    /// What the node is.
    pub kind: Kind,
}

/// What a node is.
#[derive(Clone, Debug)]
pub enum Kind {
    /// A placed prototype: a world matrix and the block it draws.
    Instance {
        /// The block's index in the geometry pool.
        block: u32,
        /// The node's world matrix, row-major, in millimetres.
        matrix: [f64; 16],
        /// The block's own box, `[xmin, ymin, zmin, xmax, ymax, zmax]` in its local frame.
        local_box: [f64; 6],
        /// The code the file writes beside the index, which is a check and not a reference.
        code: u16,
    },
    /// A guide: two points in the world, already in millimetres.
    Line {
        /// The first point.
        from: [f64; 3],
        /// The second point.
        to: [f64; 3],
    },
    /// A group of nodes, or a panel and its parts.
    Group {
        /// Whether the group is a panel container.
        panel: bool,
        /// The group's world matrix, row-major.
        matrix: [f64; 16],
        /// The group's raw box, whose meaning is not decoded.
        raw_box: [f64; 6],
        /// The nodes under it, in order.
        children: Vec<Node>,
    },
}

impl Node {
    /// Whether this node answers a placed prototype.
    pub const fn instance(&self) -> Option<(u32, &[f64; 16], [f64; 6], u16)> {
        match &self.kind {
            Kind::Instance { block, matrix, local_box, code } => Some((*block, matrix, *local_box, *code)),
            _ => None,
        }
    }
}

/// The scene's roots, and what the file says about them.
#[derive(Clone, Debug)]
pub struct Scene {
    /// The root nodes, in order.
    pub roots: Vec<Node>,
}

/// One placed prototype: where it sits in the tree, what it draws and how it is turned.
#[derive(Clone, Debug)]
pub struct Placed {
    /// The child index at each level, from the root down.
    pub path: Vec<usize>,
    /// The block's index in the geometry pool.
    pub block: u32,
    /// The node's world matrix, row-major, in millimetres.
    pub matrix: [f64; 16],
    /// The block's own box in its local frame, as the leaf states it.
    pub local_box: [f64; 6],
}

impl Scene {
    /// Every instance in the tree, in the order a walk meets them.
    pub fn instances(&self) -> Vec<Placed> {
        let mut found = Vec::new();
        for (index, root) in self.roots.iter().enumerate() {
            walk(root, &[index], &mut found);
        }
        found
    }

    /// Every line in the tree, as two world points.
    pub fn lines(&self) -> Vec<([f64; 3], [f64; 3])> {
        let mut found = Vec::new();
        for root in &self.roots {
            collect_lines(root, &mut found);
        }
        found
    }

    /// How many nodes of each kind the tree holds, by the type the file writes.
    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for root in &self.roots {
            count(root, &mut counts);
        }
        counts
    }
}

/// How many nodes of each kind a tree holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Placed prototypes.
    pub instances: usize,
    /// Guide lines.
    pub lines: usize,
    /// Groups.
    pub groups: usize,
    /// Panel containers.
    pub panels: usize,
}

/// Reads the tree that ends section six.
///
/// The root count can only be found by trying: the file's whole tree must end exactly on the end of
/// the section, and a count that a nested group also happens to answer is not a root stream. The
/// first position whose stream accounts for the section wins, and a file whose tree cannot be found
/// is refused rather than imported as a pile of unplaced bodies.
pub(crate) fn read(section: &[u8], from: usize, title: &str, blocks: &[super::Block]) -> Result<Scene, ImportError> {
    let mut first: Option<ImportError> = None;
    for at in from..section.len().saturating_sub(4) {
        let Some(count) = bytes::u32_at(section, at) else { continue };
        let Ok(count) = usize::try_from(count) else { continue };
        if count == 0 || count > MAX_NODES {
            continue;
        }
        match roots(section, at.saturating_add(4), count, blocks) {
            Ok(roots) => return Ok(Scene { roots }),
            Err(error) => first = first.or(Some(error)),
        }
    }
    Err(first.map_or_else(|| other_version(from, title), |error| named(error, title)))
}

/// The same refusal with the file's own title on the end of it.
///
/// A tree that cannot be proved is either a wrong candidate or another version, and the person
/// holding the file can only act on the second — so the title travels with the sentence.
fn named(error: ImportError, title: &str) -> ImportError {
    match error {
        ImportError::K3 { offset, reason } if !reason.contains("7.6") => ImportError::K3 {
            offset,
            reason: format!("{reason} (this build reads the 7.6 layout; the file's own title is «{title}»)"),
        },
        other => other,
    }
}

/// The sentence a file of another version gets: the title it carries, named, and what a reader can
/// do about it.
///
/// K3 writes its own version into the title and nothing else states it. The three fixtures this
/// build was measured on are 7.6.1289; a project from another version frames its tree differently,
/// and reading it as 7.6 turns into a byte offset that means nothing to the person holding the file.
pub(crate) fn other_version(offset: usize, title: &str) -> ImportError {
    malformed(
        offset,
        format!(
            "this build reads the 7.6 layout of a K3 project and cannot find the scene tree of this one; the file's own title is «{title}»"
        ),
    )
}

/// The `count` nodes that start at `at` and must end at the end of the section.
fn roots(section: &[u8], at: usize, count: usize, blocks: &[super::Block]) -> Result<Vec<Node>, ImportError> {
    let mut nodes = Vec::with_capacity(count.min(MAX_NODES));
    let mut cursor = at;
    for _ in 0..count {
        let (node, end) = read_node(section, cursor, 0, blocks)?;
        nodes.push(node);
        cursor = end;
    }
    if cursor != section.len() {
        return Err(malformed(cursor, format!("the roots end at {cursor} and the section at {}", section.len())));
    }
    Ok(nodes)
}

/// One node, and the byte after it.
fn read_node(section: &[u8], at: usize, depth: usize, blocks: &[super::Block]) -> Result<(Node, usize), ImportError> {
    if depth > MAX_DEPTH {
        return Err(malformed(at, "the scene tree nests deeper than this build reads"));
    }
    let kind = bytes::u16_at(section, at).ok_or_else(|| malformed(at, "a node ends inside its type"))?;
    let size =
        bytes::u32_at(section, at.saturating_add(2)).ok_or_else(|| malformed(at, "a node ends inside its size"))?;
    let Ok(size) = usize::try_from(size) else {
        return Err(malformed(at, "a node's size does not fit this machine"));
    };
    let start = at.saturating_add(6);
    let end = start.checked_add(size).ok_or_else(|| malformed(at, "a node's size overflows the section"))?;
    if end > section.len() {
        return Err(malformed(at, format!("a node of {size} bytes runs past the end of section 6")));
    }
    let kind = match kind {
        6 => instance(section, at, start, end, blocks)?,
        2 => line(section, at, start, end)?,
        7 | 14 => group(section, start, end, kind == 14, depth, blocks)?,
        other => return Err(malformed(at, format!("a scene node of type {other} is not read by this build"))),
    };
    Ok((Node { offset: at, kind }, end))
}

/// A type-6 node: its suffix is at the end, so the matrix is found from the end.
fn instance(section: &[u8], at: usize, start: usize, end: usize, blocks: &[super::Block]) -> Result<Kind, ImportError> {
    let matrix_at = end.checked_sub(MATRIX_FROM_END).ok_or_else(|| malformed(at, "a type 6 node is too short"))?;
    if matrix_at < start {
        return Err(malformed(at, "a type 6 node's suffix begins before its payload"));
    }
    let matrix = matrix_at_offset(section, matrix_at)?;
    let code = bytes::u16_at(section, matrix_at.saturating_add(130))
        .ok_or_else(|| malformed(matrix_at.saturating_add(130), "an instance's block code is missing"))?;
    let mut local_box = [0.0f64; 6];
    for (index, slot) in local_box.iter_mut().enumerate() {
        let offset = matrix_at.saturating_add(132).saturating_add(index.saturating_mul(8));
        let value = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "an instance's box ends early"))?;
        if !value.is_finite() {
            return Err(malformed(offset, "an instance's box holds a number that is not finite"));
        }
        *slot = value;
    }
    let block = bytes::u32_at(section, matrix_at.saturating_add(180))
        .ok_or_else(|| malformed(matrix_at.saturating_add(180), "an instance's block index is missing"))?;
    // A leaf is proved by the prototype it names: the index must be one the pool holds, and the
    // code beside it must be the one the pool computes for that block. Without this a group whose
    // matrix was chosen wrongly parses into leaves that look right and name nothing — which is how a
    // 7.4 tree produced prototype 268 out of a pool of 192.
    let Some(held) = blocks.get(block as usize) else {
        return Err(malformed(
            matrix_at.saturating_add(180),
            format!("an instance names prototype {block} and the geometry holds {}", blocks.len()),
        ));
    };
    let expected = 0x8000 | held.highest_id().saturating_add(1);
    if code != expected {
        return Err(malformed(
            matrix_at.saturating_add(130),
            format!("an instance writes code 0x{code:04x} for prototype {block}, which is 0x{expected:04x}"),
        ));
    }
    Ok(Kind::Instance { block, matrix, local_box, code })
}

/// A type-2 node: 25 bytes of prefix, then two world points.
fn line(section: &[u8], at: usize, start: usize, end: usize) -> Result<Kind, ImportError> {
    let points = end.checked_sub(LINE_POINTS).ok_or_else(|| malformed(at, "a line node is too short"))?;
    if points < start {
        return Err(malformed(at, "a line node's points begin before its payload"));
    }
    let from = point(section, points)?;
    let to = point(section, points.saturating_add(24))?;
    Ok(Kind::Line { from, to })
}

/// Three finite doubles at `at`.
fn point(section: &[u8], at: usize) -> Result<[f64; 3], ImportError> {
    let mut point = [0.0f64; 3];
    for (axis, slot) in point.iter_mut().enumerate() {
        let offset = at.saturating_add(axis.saturating_mul(8));
        let value = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "a point ends early"))?;
        if !value.is_finite() {
            return Err(malformed(offset, "a point holds a number that is not finite"));
        }
        *slot = value;
    }
    Ok(point)
}

/// The sixteen doubles of a world matrix at `at`, whose last row must be the affine one.
fn matrix_at_offset(section: &[u8], at: usize) -> Result<[f64; 16], ImportError> {
    let mut matrix = [0.0f64; 16];
    for (index, slot) in matrix.iter_mut().enumerate() {
        let offset = at.saturating_add(index.saturating_mul(8));
        let value = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "a matrix ends early"))?;
        if !value.is_finite() {
            return Err(malformed(offset, "a matrix holds a number that is not finite"));
        }
        *slot = value;
    }
    let last = [matrix[12], matrix[13], matrix[14], matrix[15]];
    let approximated = last.iter().zip([0.0, 0.0, 0.0, 1.0]).all(|(found, want)| (found - want).abs() <= 1.0e-9);
    if !approximated {
        return Err(malformed(at, "a matrix's last row is not [0, 0, 0, 1]"));
    }
    Ok(matrix)
}

/// A type-7 or type-14 node: its matrix sits after a prefix, so the prefix is searched.
fn group(
    section: &[u8],
    start: usize,
    end: usize,
    panel: bool,
    depth: usize,
    blocks: &[super::Block],
) -> Result<Kind, ImportError> {
    let pattern = 1.0f64.to_le_bytes();
    let mut cursor = start.saturating_add(120);
    let mut fault = None;
    while let Some(found) = find(section, &pattern, cursor, end) {
        cursor = found.saturating_add(1);
        let Some(matrix_at) = found.checked_sub(120) else { continue };
        if matrix_at < start {
            continue;
        }
        match group_with(section, matrix_at, end, panel, depth, blocks) {
            Ok(kind) => return Ok(kind),
            Err(error) => fault = fault.or(Some(error)),
        }
    }
    Err(fault.unwrap_or_else(|| malformed(start, "a group's matrix is not in its payload")))
}

/// A group whose matrix is at `matrix_at`, proved by its children filling the node exactly.
fn group_with(
    section: &[u8],
    matrix_at: usize,
    end: usize,
    panel: bool,
    depth: usize,
    blocks: &[super::Block],
) -> Result<Kind, ImportError> {
    let matrix = matrix_at_offset(section, matrix_at)?;
    let count_at = matrix_at.saturating_add(GROUP_CHILDREN);
    let count =
        bytes::u32_at(section, count_at).ok_or_else(|| malformed(count_at, "a group's child count is missing"))?;
    let Ok(count) = usize::try_from(count) else {
        return Err(malformed(count_at, "a group's child count does not fit"));
    };
    if count == 0 || count > MAX_NODES {
        return Err(malformed(count_at, format!("a group declares {count} children")));
    }
    let mut raw_box = [0.0f64; 6];
    for (index, slot) in raw_box.iter_mut().enumerate() {
        let offset = matrix_at.saturating_add(128).saturating_add(index.saturating_mul(8));
        *slot = bytes::f64_at(section, offset).ok_or_else(|| malformed(offset, "a group's box ends early"))?;
    }
    let mut children = Vec::with_capacity(count.min(MAX_NODES));
    let mut cursor = matrix_at.saturating_add(GROUP_CHILDREN_START);
    for _ in 0..count {
        let (child, next) = read_node(section, cursor, depth.saturating_add(1), blocks)?;
        children.push(child);
        cursor = next;
    }
    if cursor != end {
        return Err(malformed(cursor, format!("a group's children end at {cursor} and its node at {end}")));
    }
    Ok(Kind::Group { panel, matrix, raw_box, children })
}

/// The next place `pattern` occurs in `section` between `from` and `to`.
fn find(section: &[u8], pattern: &[u8; 8], from: usize, to: usize) -> Option<usize> {
    let haystack = section.get(from..to)?;
    haystack.windows(pattern.len()).position(|window| window == pattern).map(|at| at.saturating_add(from))
}

/// Walks one node, gathering its instances with the path that names them.
fn walk(node: &Node, path: &[usize], into: &mut Vec<Placed>) {
    match &node.kind {
        Kind::Instance { block, matrix, local_box, .. } => {
            into.push(Placed { path: path.to_vec(), block: *block, matrix: *matrix, local_box: *local_box })
        }
        Kind::Group { children, .. } => {
            for (index, child) in children.iter().enumerate() {
                let mut child_path = path.to_vec();
                child_path.push(index);
                walk(child, &child_path, into);
            }
        }
        Kind::Line { .. } => {}
    }
}

/// Gathers every line of one subtree.
fn collect_lines(node: &Node, into: &mut Vec<([f64; 3], [f64; 3])>) {
    match &node.kind {
        Kind::Line { from, to } => into.push((*from, *to)),
        Kind::Group { children, .. } => children.iter().for_each(|child| collect_lines(child, into)),
        Kind::Instance { .. } => {}
    }
}

/// Counts the nodes of one subtree.
fn count(node: &Node, into: &mut Counts) {
    match &node.kind {
        Kind::Instance { .. } => into.instances = into.instances.saturating_add(1),
        Kind::Line { .. } => into.lines = into.lines.saturating_add(1),
        Kind::Group { panel, children, .. } => {
            if *panel {
                into.panels = into.panels.saturating_add(1);
            } else {
                into.groups = into.groups.saturating_add(1);
            }
            children.iter().for_each(|child| count(child, into));
        }
    }
}
