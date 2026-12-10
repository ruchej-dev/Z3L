//! The geometry pool: prototype blocks, and the mesh records inside them.
//!
//! A record's length is not written down anywhere. It is the sum of its own counts plus its tail,
//! and the tail's length depends on its type — four bytes for type 0, `12 + 20·nv` for types 1 and
//! 2 — so one wrong length shifts every following record and turns the pool into noise. That is why
//! a record is framed strictly, and why the pool is located by walking it rather than by a name.
//!
//! The pool is one continuous run of blocks in section six:
//!
//! ```text
//! u32 block_count
//! repeat: u16 0, u32 mesh_count, mesh_count records
//! ```
//!
//! with six bytes between two blocks and none between two records of a block.

use std::collections::HashSet;
use std::ops::Range;

use crate::error::ImportError;
use crate::k3::{bytes, malformed, topology};

/// The most vertices, edges, faces or contours one record may declare.
///
/// Signed references cap a record at 32767; the pool's own limit is lower because a furniture part
/// that needs more than twenty thousand of anything is not a part a shop drills.
const MAX_COUNT: usize = 20_000;

/// The bytes of a record's fixed header.
const HEADER: usize = 14;

/// The bytes one vertex, edge, topology entry, face, contour and angle take.
const VERTEX: usize = 24;
const EDGE: usize = 6;
const SIDE: usize = 8;
const FACE: usize = 4;
const CONTOUR: usize = 4;
const ANGLE: usize = 4;

/// The bytes a tail of type 0 takes, and what types 1 and 2 add per vertex.
const TAIL_FLAT: usize = 4;
const TAIL_SIZED: usize = 12;
const TAIL_PER_VERTEX: usize = 20;

/// The high bit of a mesh code, which every record sets.
const CODE_BIT: u16 = 0x8000;

/// The bytes between two blocks: a separator and the next block's count.
const BLOCK_GAP: usize = 6;

/// The largest coordinate a vertex may stand at, in millimetres.
const MAX_COORDINATE: f64 = 1.0e10;

/// One prototype block: the meshes of one part, welded among themselves.
#[derive(Clone, Debug)]
pub struct Block {
    /// The meshes of the block, in storage order.
    pub(crate) meshes: Vec<MeshRecord>,
}

impl Block {
    /// The meshes of the block, in storage order.
    pub fn records(&self) -> &[MeshRecord] {
        &self.meshes
    }

    /// The mesh whose block-local id is `id`.
    pub fn mesh(&self, id: u16) -> Option<&MeshRecord> {
        self.meshes.iter().find(|mesh| mesh.id == id)
    }

    /// The highest block-local id, which is what a scene leaf's block code checks against.
    pub fn highest_id(&self) -> u16 {
        self.meshes.iter().map(|mesh| mesh.id).max().unwrap_or(0)
    }
}

/// One mesh record: its arrays, framed by where it starts and ends in the section.
#[derive(Clone, Debug)]
pub struct MeshRecord {
    /// The byte the record starts at, relative to section six.
    pub start: usize,
    /// The byte the next record starts at.
    pub end: usize,
    /// The block-local id, the low fifteen bits of the record's code.
    pub id: u16,
    /// The vertices, in millimetres and in the block's own frame.
    pub vertices: Vec<[f64; 3]>,
    /// The edges, as pairs of vertex indices counted from zero.
    pub edges: Vec<(u16, u16)>,
    /// The two oriented sides of each edge.
    pub(crate) sides: Vec<Side>,
    /// One entry per face: its first contour and its flags.
    pub(crate) faces: Vec<FaceRecord>,
    /// One entry per contour: its first side and the next contour of its face.
    pub(crate) contours: Vec<ContourRecord>,
}

/// The two oriented sides of one edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Side {
    /// The face that owns the side running `v0 → v1`; 0 when the edge is open, `-i` when external.
    pub(crate) plus: i16,
    /// The side that continues the walk after `plus`.
    pub(crate) next_plus: i16,
    /// The face that owns the side running `v1 → v0`.
    pub(crate) minus: i16,
    /// The side that continues the walk after `minus`.
    pub(crate) next_minus: i16,
}

/// One face record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FaceRecord {
    /// The first contour of the face, counted from one.
    pub(crate) first_contour: i16,
    /// The face's flags, whose meaning is not decoded.
    pub(crate) flags: i16,
}

/// One contour record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContourRecord {
    /// The first side of the contour, signed: a positive number walks `v0 → v1`.
    pub(crate) first_side: i16,
    /// The next contour of the same face, or zero at the last.
    pub(crate) next_contour: i16,
}

/// The pool, framed: where it begins and ends, and what it holds.
#[derive(Clone, Debug)]
pub(crate) struct Pool {
    /// Where the pool begins in section six, and where its last record ends.
    pub(crate) span: Range<usize>,
    /// The blocks, in storage order.
    pub(crate) blocks: Vec<Block>,
}

/// Finds the pool in section six and frames every record in it.
///
/// A mesh header is not self-identifying — a run of bytes can look like five plausible counts — so a
/// candidate is only a pool when the whole run from it frames exactly, every count is spent exactly,
/// every block-local id is unique, and every record's own topology walks. The first candidate that
/// answers all of that wins; when none does, the sentence names the fault of the walk that framed
/// the most records, because a search that reports where its first candidate stopped reports byte
/// zero of every file it refuses, and a candidate that framed no record is not evidence of a pool.
pub(crate) fn locate(section: &[u8]) -> Result<Pool, ImportError> {
    let mut deepest: Option<Fault> = None;
    let last = section.len().saturating_sub(HEADER);
    for start in 0..last {
        match walk(section, start) {
            Ok(mut pool) => {
                // A project may hold more than one pool, and they are not adjacent: the 7.4 dialect
                // stores three of 64 blocks each with tables between them, and a leaf's prototype
                // index counts across all three. So the section is searched again after each pool,
                // and the blocks are numbered in the order they are stored.
                let mut at = pool.span.end;
                while at < last {
                    let Some(next) = find_from(section, at) else { break };
                    let was = pool.span.end;
                    pool.span = pool.span.start..next.span.end;
                    pool.blocks.extend(next.blocks);
                    if pool.span.end <= was {
                        break;
                    }
                    at = pool.span.end;
                }
                return Ok(pool);
            }
            Err(fault) => {
                if deepest.as_ref().is_none_or(|best| fault.records > best.records) {
                    deepest = Some(fault);
                }
            }
        }
    }
    Err(match deepest {
        Some(fault) if fault.records > 0 => fault.error,
        _ => malformed(0, "section 6 holds no run of mesh records that frames from any offset"),
    })
}

/// Why one candidate pool did not frame, and how many records it framed before it stopped.
///
/// The count is what tells a corrupt pool from a run of bytes that merely looks like one: only a
/// walk that consumed a whole record is evidence that a pool begins where it started.
struct Fault {
    error: ImportError,
    records: usize,
}

/// The first pool whose first record starts at or after `from`.
fn find_from(section: &[u8], from: usize) -> Option<Pool> {
    let last = section.len().saturating_sub(HEADER);
    (from..last).find_map(|start| walk(section, start).ok())
}

/// Frames the pool whose first record starts at `start`.
///
/// The refusal carries how many records the walk framed, because a corrupt pool and a run of bytes
/// that merely looks like one are told apart by that count and not by where the walk stopped.
fn walk(section: &[u8], start: usize) -> Result<Pool, Fault> {
    let mut records = 0usize;
    let failed = |error: ImportError, records: usize| Fault { error, records };
    let pool_start = start
        .checked_sub(BLOCK_GAP + 4)
        .ok_or_else(|| failed(malformed(start, "a pool needs ten bytes before its first record"), records))?;
    let block_count = bytes::u32_at(section, pool_start)
        .ok_or_else(|| failed(malformed(pool_start, "the pool's block count is missing"), records))?;
    let Ok(block_count) = usize::try_from(block_count) else {
        return Err(failed(malformed(pool_start, "the pool's block count does not fit"), records));
    };
    if block_count == 0 || block_count > MAX_COUNT {
        return Err(failed(malformed(pool_start, format!("a pool of {block_count} blocks is not a pool")), records));
    }
    let separator = bytes::u16_at(section, pool_start.saturating_add(4));
    if separator != Some(0) {
        return Err(failed(
            malformed(pool_start.saturating_add(4), "the separator between records is not zero"),
            records,
        ));
    }
    let mut blocks = Vec::with_capacity(block_count);
    let mut at = start;
    let mut count = u32_at(section, pool_start.saturating_add(6)).map_err(|error| failed(error, records))?;
    for block_index in 0..block_count {
        if block_index > 0 {
            // The gap belongs to the block that follows it: a zero and its own count.
            let separator_at = at;
            if bytes::u16_at(section, separator_at) != Some(0) {
                return Err(failed(
                    malformed(separator_at, format!("block {block_index} is not separated by a zero")),
                    records,
                ));
            }
            at = separator_at.saturating_add(2);
            count = bytes::u32_at(section, at)
                .ok_or_else(|| failed(malformed(at, "a block's mesh count is missing"), records))?;
            at = at.saturating_add(4);
        }
        let block =
            read_block(section, at, count, block_index, &mut records).map_err(|error| failed(error, records))?;
        at = block.end;
        blocks.push(block.block);
    }
    Ok(Pool { span: pool_start..at, blocks })
}

/// One block, read, with the byte its last record ends at.
struct Framed {
    block: Block,
    end: usize,
}

/// Reads a block's records from `at`, adding the records it framed to `framed`.
fn read_block(
    section: &[u8],
    at: usize,
    count: u32,
    block_index: usize,
    framed: &mut usize,
) -> Result<Framed, ImportError> {
    let Ok(count) = usize::try_from(count) else {
        return Err(malformed(at, "a block's mesh count does not fit"));
    };
    if count == 0 || count > MAX_COUNT {
        return Err(malformed(at, format!("block {block_index} declares {count} meshes")));
    }
    let mut meshes = Vec::with_capacity(count);
    let mut ids: HashSet<u16> = HashSet::with_capacity(count);
    let mut cursor = at;
    for _ in 0..count {
        let record = read_record(section, cursor)?;
        *framed = framed.saturating_add(1);
        if !ids.insert(record.id) {
            return Err(malformed(record.start, format!("block {block_index} reuses the mesh id {}", record.id)));
        }
        cursor = record.end;
        meshes.push(record);
    }
    Ok(Framed { block: Block { meshes }, end: cursor })
}

/// Reads one record and frames its end.
pub(crate) fn read_record(section: &[u8], start: usize) -> Result<MeshRecord, ImportError> {
    let vertices_count = usize::from(u16_at(section, start)?);
    let edges_count = usize::from(u16_at(section, start.saturating_add(2))?);
    let faces_count = usize::from(u16_at(section, start.saturating_add(4))?);
    let contours_count = usize::from(u16_at(section, start.saturating_add(6))?);
    let code = u16_at(section, start.saturating_add(8))?;
    let reserved = bytes::u32_at(section, start.saturating_add(10))
        .ok_or_else(|| malformed(start.saturating_add(10), "a record's reserved word is missing"))?;
    if code & CODE_BIT == 0 || code & !CODE_BIT == 0 {
        return Err(malformed(start.saturating_add(8), format!("0x{code:04x} is not a mesh code")));
    }
    if reserved != 0 {
        return Err(malformed(start.saturating_add(10), "a record's reserved word is not zero"));
    }
    for (count, what, floor) in [
        (vertices_count, "vertices", 3),
        (edges_count, "edges", 3),
        (faces_count, "faces", 1),
        (contours_count, "contours", 1),
    ] {
        if count < floor || count > MAX_COUNT {
            return Err(malformed(start, format!("a record declares {count} {what}")));
        }
    }
    if faces_count > contours_count {
        return Err(malformed(start, format!("a record has {faces_count} faces and {contours_count} contours")));
    }
    let vertices_at = start.checked_add(HEADER).ok_or_else(|| malformed(start, "the record's header overflows"))?;
    let edges_at =
        span(vertices_at, vertices_count, VERTEX).ok_or_else(|| malformed(start, "the vertex array overflows"))?;
    let sides_at = span(edges_at, edges_count, EDGE).ok_or_else(|| malformed(start, "the edge array overflows"))?;
    let faces_at = span(sides_at, edges_count, SIDE).ok_or_else(|| malformed(start, "the topology array overflows"))?;
    let contours_at = span(faces_at, faces_count, FACE).ok_or_else(|| malformed(start, "the face array overflows"))?;
    let angles_at =
        span(contours_at, contours_count, CONTOUR).ok_or_else(|| malformed(start, "the contour array overflows"))?;
    let tail_at = span(angles_at, edges_count, ANGLE).ok_or_else(|| malformed(start, "the angle array overflows"))?;
    let end = tail_end(section, tail_at, vertices_count, start)?;

    let vertices = read_vertices(section, vertices_at, vertices_count, start)?;
    let Edges { ends: edges, sides } = read_edges(section, edges_at, sides_at, edges_count, vertices_count, start)?;
    let faces = read_faces(section, faces_at, faces_count, start)?;
    let contours = read_contours(section, contours_at, contours_count, start)?;
    let record = MeshRecord { start, end, id: code & !CODE_BIT, vertices, edges, sides, faces, contours };
    // A record the topology does not walk is not a record, whatever its header said.
    topology::loops(&record)?;
    Ok(record)
}

/// The byte `count` items of `width` after `at`, or `None` when that would overflow.
fn span(at: usize, count: usize, width: usize) -> Option<usize> {
    at.checked_add(count.checked_mul(width)?)
}

/// Where a record ends, from its tail's type.
fn tail_end(section: &[u8], at: usize, vertices: usize, start: usize) -> Result<usize, ImportError> {
    let kind = u16_at(section, at)?;
    let size = match kind {
        0 => TAIL_FLAT,
        1 | 2 => {
            span(TAIL_SIZED, vertices, TAIL_PER_VERTEX).ok_or_else(|| malformed(start, "a record's tail overflows"))?
        }
        other => {
            return Err(malformed(at, format!("a record's tail type {other} is not read by this build")));
        }
    };
    let end = at.checked_add(size).ok_or_else(|| malformed(at, "a record's tail overflows"))?;
    if end > section.len() {
        return Err(malformed(at, "a record's tail runs past the end of section 6"));
    }
    // Every observed tail ends in two zero bytes; a record that does not is a framing fault and not
    // a shape this build has seen.
    if bytes::u16_at(section, end.saturating_sub(2)) != Some(0) {
        return Err(malformed(end.saturating_sub(2), "a record's tail does not end in two zero bytes"));
    }
    Ok(end)
}

/// The vertices, checked for being numbers the document can hold.
fn read_vertices(section: &[u8], at: usize, count: usize, start: usize) -> Result<Vec<[f64; 3]>, ImportError> {
    let mut vertices = Vec::with_capacity(count);
    for index in 0..count {
        let offset = bytes::at(at, index, VERTEX).ok_or_else(|| malformed(start, "a vertex offset overflows"))?;
        let mut vertex = [0.0f64; 3];
        for (axis, slot) in vertex.iter_mut().enumerate() {
            let coordinate_at = offset.saturating_add(axis.saturating_mul(8));
            let value = bytes::f64_at(section, coordinate_at)
                .ok_or_else(|| malformed(coordinate_at, "a vertex runs past the section"))?;
            if !value.is_finite() || value.abs() > MAX_COORDINATE {
                return Err(malformed(coordinate_at, format!("a vertex stands at {value} mm")));
            }
            *slot = value;
        }
        vertices.push(vertex);
    }
    Ok(vertices)
}

/// What the edge arrays hold: the vertex pairs, and the two sides of each pair.
struct Edges {
    ends: Vec<(u16, u16)>,
    sides: Vec<Side>,
}

/// The edges and their two sides.
fn read_edges(
    section: &[u8],
    edges_at: usize,
    sides_at: usize,
    count: usize,
    vertices: usize,
    start: usize,
) -> Result<Edges, ImportError> {
    let mut edges = Vec::with_capacity(count);
    let mut sides = Vec::with_capacity(count);
    for index in 0..count {
        let at = bytes::at(edges_at, index, EDGE).ok_or_else(|| malformed(start, "an edge offset overflows"))?;
        let from = u16_at(section, at)?;
        let to = u16_at(section, at.saturating_add(2))?;
        for end in [from, to] {
            if end == 0 || usize::from(end) > vertices {
                return Err(malformed(at, format!("an edge names vertex {end} of {vertices}")));
            }
        }
        if from == to {
            return Err(malformed(at, format!("an edge joins vertex {from} to itself")));
        }
        edges.push((from.saturating_sub(1), to.saturating_sub(1)));
        let side_at =
            bytes::at(sides_at, index, SIDE).ok_or_else(|| malformed(start, "a topology offset overflows"))?;
        sides.push(Side {
            plus: i16_at(section, side_at)?,
            next_plus: i16_at(section, side_at.saturating_add(2))?,
            minus: i16_at(section, side_at.saturating_add(4))?,
            next_minus: i16_at(section, side_at.saturating_add(6))?,
        });
    }
    Ok(Edges { ends: edges, sides })
}

/// The face records.
fn read_faces(section: &[u8], at: usize, count: usize, start: usize) -> Result<Vec<FaceRecord>, ImportError> {
    let mut faces = Vec::with_capacity(count);
    for index in 0..count {
        let offset = bytes::at(at, index, FACE).ok_or_else(|| malformed(start, "a face offset overflows"))?;
        faces.push(FaceRecord {
            first_contour: i16_at(section, offset)?,
            flags: i16_at(section, offset.saturating_add(2))?,
        });
    }
    Ok(faces)
}

/// The contour records.
fn read_contours(section: &[u8], at: usize, count: usize, start: usize) -> Result<Vec<ContourRecord>, ImportError> {
    let mut contours = Vec::with_capacity(count);
    for index in 0..count {
        let offset = bytes::at(at, index, CONTOUR).ok_or_else(|| malformed(start, "a contour offset overflows"))?;
        contours.push(ContourRecord {
            first_side: i16_at(section, offset)?,
            next_contour: i16_at(section, offset.saturating_add(2))?,
        });
    }
    Ok(contours)
}

/// An unsigned sixteen-bit integer at `at`, or the byte the record stops at.
fn u16_at(section: &[u8], at: usize) -> Result<u16, ImportError> {
    bytes::u16_at(section, at).ok_or_else(|| malformed(at, "the record ends inside a count"))
}

/// A signed sixteen-bit integer at `at`.
fn i16_at(section: &[u8], at: usize) -> Result<i16, ImportError> {
    bytes::i16_at(section, at).ok_or_else(|| malformed(at, "the record ends inside an index"))
}

/// An unsigned thirty-two-bit integer at `at`.
fn u32_at(section: &[u8], at: usize) -> Result<u32, ImportError> {
    bytes::u32_at(section, at).ok_or_else(|| malformed(at, "the record ends inside a count"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_section_with_no_pool_says_so_and_not_where_byte_zero_is() {
        // Every candidate before the tenth byte fails on the ten bytes a pool needs, so a search
        // that reports its first fault names byte zero of every file it refuses. When no walk gets
        // anywhere, the sentence is about the section and not about a byte.
        let section = [0u8; 96];
        let error = locate(&section).expect_err("no pool frames");
        assert!(error.to_string().contains("no run of mesh records"), "the refusal describes the section: {error}");
    }

    #[test]
    fn the_fault_a_search_reports_is_the_one_that_framed_the_most_records() {
        // The cabinet's own pool with one byte broken in its last record: the walk from the pool's
        // start frames every record before that one, and a stray candidate frames none. The
        // sentence must name the broken record and not the first byte the search happened to try.
        const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");
        let container = crate::k3::container::Container::read(CABINET).expect("the cabinet's container");
        let section = container.scene().expect("section six");
        let pool = locate(section).expect("the cabinet's pool");
        let record = pool.blocks.last().and_then(|block| block.records().last()).expect("a record");
        let mut broken = section.to_vec();
        // A record's reserved word must be zero, so one byte breaks this record and nothing before it.
        broken[record.start + 10] = 1;
        let error = locate(&broken).expect_err("the record no longer frames");
        let sentence = error.to_string();
        assert!(sentence.contains("reserved word"), "the refusal names the broken record: {sentence}");
        assert!(
            sentence.contains(&record.start.saturating_add(10).to_string()),
            "at the record's own byte: {sentence}"
        );
    }
}
