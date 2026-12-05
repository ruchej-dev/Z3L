//! A block of records as one body: its sub-meshes welded along their seams, then triangulated.
//!
//! A part is not one record. A hinge is 120 sub-meshes, and each of them ends where the next begins:
//! the boundary side of one carries a reference to the record that owns the matching boundary side,
//! and the two are welded there — and only there. Welding by coincident position instead would join
//! two surfaces that merely touch, which is what a fillet between two plates looks like, and it would
//! close a shell the shop meant to keep open.
//!
//! The seams are references, so they are proved before they are used: a side that names a record the
//! block does not hold, a side whose partner is missing, and a side with two partners are refusals.
//! An open shell keeps its open boundary — nothing here caps a hole the source left open.

use std::collections::HashMap;

use model::Mesh;
use units::Length;

use crate::error::ImportError;
use crate::k3::{Block, MeshRecord, face, malformed, topology};

/// Two seam ends closer than this are the same corner, in millimetres.
const SEAM_TOLERANCE: f64 = 1.0e-6;

/// The highest bit of a seam reference: the rest of the word is the neighbour's block-local id.
const SEAM_BIT: u16 = 0x7fff;

/// One block, welded and triangulated: the body the document stores.
pub struct Body {
    /// The surface, in the document's micrometres and the block's own frame.
    pub(crate) mesh: Mesh,
    /// How many mutual seams the weld joined.
    pub(crate) seams: usize,
}

impl Body {
    /// The surface, in the document's micrometres and the block's own frame.
    pub const fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    /// How many mutual seams the weld joined.
    pub const fn seams(&self) -> usize {
        self.seams
    }
}

/// One external side: the direction it runs in its own record, and whose seam it asks for.
#[derive(Clone, Copy, Debug)]
struct External {
    mesh: usize,
    from: u16,
    to: u16,
    neighbour: u16,
}

/// Builds the one body a prototype block stands for.
pub(crate) fn build(block: &Block) -> Result<Body, ImportError> {
    let records = block.records();
    let starts = offsets(records);
    let mut weld = Weld::new(records.iter().map(|record| record.vertices.len()).sum());
    let seams = join(block, &starts, &mut weld)?;
    let mut builder = Builder::default();
    for (index, record) in records.iter().enumerate() {
        for loops in by_face(record)? {
            for triangle in face::face(record, &loops)? {
                let mut corners = [0u32; 3];
                for (slot, vertex) in corners.iter_mut().zip(triangle) {
                    let root = weld.find(starts[index].saturating_add(vertex as usize));
                    *slot = builder.index(root, record.vertices[vertex as usize])?;
                }
                builder.triangles.push(corners);
            }
        }
    }
    let faces = builder.triangles.into_iter().map(|triangle| triangle.to_vec()).collect();
    let mesh = Mesh::new(builder.positions, faces)?;
    Ok(Body { mesh, seams })
}

/// Where each record's vertices begin in the block's flat vertex list.
fn offsets(records: &[MeshRecord]) -> Vec<usize> {
    let mut starts = Vec::with_capacity(records.len());
    let mut at = 0usize;
    for record in records {
        starts.push(at);
        at = at.saturating_add(record.vertices.len());
    }
    starts
}

/// Every external side of the block, in record order.
fn externals(block: &Block) -> Vec<External> {
    let mut found = Vec::new();
    for (index, record) in block.records().iter().enumerate() {
        for (edge, side) in record.sides.iter().enumerate() {
            let Ok(number) = i16::try_from(edge.saturating_add(1)) else { continue };
            let outer = number.saturating_neg();
            if side.plus == outer {
                found.push(External {
                    mesh: index,
                    from: record.edges[edge].0,
                    to: record.edges[edge].1,
                    neighbour: (side.next_plus as u16) & SEAM_BIT,
                });
            }
            if side.minus == outer {
                found.push(External {
                    mesh: index,
                    from: record.edges[edge].1,
                    to: record.edges[edge].0,
                    neighbour: (side.next_minus as u16) & SEAM_BIT,
                });
            }
        }
    }
    found
}

/// Welds every pair of external sides that name each other, and answers how many pairs it joined.
fn join(block: &Block, starts: &[usize], weld: &mut Weld) -> Result<usize, ImportError> {
    let records = block.records();
    let sides = externals(block);
    let mut pairs = 0usize;
    for side in &sides {
        let source = &records[side.mesh];
        let target = block.find(side.neighbour).ok_or_else(|| {
            malformed(source.start, format!("a seam names mesh {} which this block does not hold", side.neighbour))
        })?;
        let other = &records[target];
        let from = source.vertices[side.from as usize];
        let to = source.vertices[side.to as usize];
        let mut partner: Option<&External> = None;
        for candidate in sides.iter().filter(|candidate| candidate.mesh == target && candidate.neighbour == source.id) {
            if agrees(from, other.vertices[candidate.to as usize])
                && agrees(to, other.vertices[candidate.from as usize])
            {
                if partner.is_some() {
                    return Err(malformed(
                        source.start,
                        format!("a seam of mesh {} has two partners in mesh {}", source.id, other.id),
                    ));
                }
                partner = Some(candidate);
            }
        }
        let Some(partner) = partner else {
            return Err(malformed(
                source.start,
                format!("a seam of mesh {} names mesh {} and no side answers it", source.id, side.neighbour),
            ));
        };
        let near = |vertex: u16| starts[side.mesh].saturating_add(vertex as usize);
        let far = |vertex: u16| starts[partner.mesh].saturating_add(vertex as usize);
        weld.join(near(side.from), far(partner.to));
        weld.join(near(side.to), far(partner.from));
        pairs = pairs.saturating_add(1);
    }
    Ok(pairs / 2)
}

/// Whether two corners are the same place within the seam tolerance.
fn agrees(a: [f64; 3], b: [f64; 3]) -> bool {
    (a[0] - b[0]).abs() <= SEAM_TOLERANCE
        && (a[1] - b[1]).abs() <= SEAM_TOLERANCE
        && (a[2] - b[2]).abs() <= SEAM_TOLERANCE
}

impl Block {
    /// The record whose block-local id is `id`, and where it sits in storage order.
    fn find(&self, id: u16) -> Option<usize> {
        self.records().iter().position(|record| record.id == id)
    }
}

/// The loops of a record, gathered by the face they belong to, outer first.
pub(crate) fn by_face(record: &MeshRecord) -> Result<Vec<Vec<topology::Loop>>, ImportError> {
    let mut faces: Vec<Vec<topology::Loop>> = Vec::with_capacity(record.faces.len());
    for contour in topology::loops(record)? {
        let index = contour.face.saturating_sub(1);
        if faces.len() <= index {
            faces.resize_with(index.saturating_add(1), Vec::new);
        }
        faces[index].push(contour);
    }
    faces.retain(|face| !face.is_empty());
    Ok(faces)
}

/// The vertices and triangles of one body, as they are gathered.
#[derive(Default)]
struct Builder {
    positions: Vec<[Length; 3]>,
    triangles: Vec<[u32; 3]>,
    seen: HashMap<usize, u32>,
}

impl Builder {
    /// The body's index of one welded corner, adding it the first time it is seen.
    fn index(&mut self, root: usize, position: [f64; 3]) -> Result<u32, ImportError> {
        if let Some(index) = self.seen.get(&root) {
            return Ok(*index);
        }
        let mut converted = [Length::ZERO; 3];
        for (slot, value) in converted.iter_mut().zip(position) {
            *slot = crate::scale::micrometres(value, crate::scale::MICROMETRES_PER_MILLIMETRE)?;
        }
        let index = u32::try_from(self.positions.len())
            .map_err(|_| malformed(0, "a body holds more corners than one index can name"))?;
        self.positions.push(converted);
        self.seen.insert(root, index);
        Ok(index)
    }
}

/// The union-find a block's seams are welded with.
struct Weld {
    parent: Vec<usize>,
}

impl Weld {
    /// A weld over `count` vertices, each its own set.
    fn new(count: usize) -> Self {
        Self { parent: (0..count).collect() }
    }

    /// The representative of `at`.
    fn find(&mut self, at: usize) -> usize {
        let mut root = at;
        while let Some(parent) = self.parent.get(root).copied() {
            if parent == root {
                break;
            }
            root = parent;
        }
        let mut walk = at;
        while let Some(parent) = self.parent.get(walk).copied() {
            if parent == walk {
                break;
            }
            if let Some(slot) = self.parent.get_mut(walk) {
                *slot = root;
            }
            walk = parent;
        }
        root
    }

    /// Joins the sets of two vertices.
    fn join(&mut self, left: usize, right: usize) {
        let left = self.find(left);
        let right = self.find(right);
        if left != right
            && let Some(slot) = self.parent.get_mut(left.max(right))
        {
            *slot = left.min(right);
        }
    }
}
