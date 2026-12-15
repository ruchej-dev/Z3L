//! The geometry pool: prototype blocks, and the mesh records inside them.
//!
//! A record's length is not written down anywhere. It is the sum of its own counts plus its tail,
//! and the tail's length depends on its shape — four bytes for a flat tail, `12 + 20·nv` for a sized
//! one, `4 + 12·a + 16·b + 2` for a counted one — so one wrong length shifts every following record
//! and turns the pool into noise. That is why a record is framed strictly, and why the pool is
//! located by walking it rather than by a name.
//!
//! Two spellings are measured and the file chooses between them by its own bytes, never by the
//! version in its title ([`Layout`]). A block is framed under each in turn and the spelling whose
//! whole run of records frames — every count spent, every id unique, every contour closing, every
//! tail ending in zero — is the one the file wrote.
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

/// The bytes a counted tail's header and terminator take, and the bytes one of its entries takes.
const TAIL_COUNTED: usize = 4;
const TAIL_COUNTED_END: usize = 2;
const TAIL_CORNER: usize = 12;
const TAIL_NORMAL: usize = 16;

/// The high bit of a mesh code, which every record sets.
const CODE_BIT: u16 = 0x8000;

/// The bytes between two blocks: a separator and the next block's count.
const BLOCK_GAP: usize = 6;

/// The largest coordinate a vertex may stand at, in millimetres.
const MAX_COORDINATE: f64 = 1.0e10;

/// How a record spells its array between the edges and the faces, and how its tail states its end.
///
/// Two spellings are measured and neither is chosen by the version the title carries: a 7.x record
/// writes its sides directly after the edges and a tail whose `u16` type states its size, while an
/// 8.x record writes a `u16` lead before the sides and a tail that states its two arrays by count.
/// The file itself decides which one it wrote: a block frames under exactly one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    /// The 7.x spelling: `plus`, `next_plus`, `minus`, `next_minus` per edge, then a typed tail.
    Typed,
    /// The 8.x spelling: a `u16` lead, the same sides, then a counted tail.
    Counted,
}

/// The spellings a block is tried under, in the order they are tried.
const LAYOUTS: [Layout; 2] = [Layout::Typed, Layout::Counted];

/// The `u16` a counted record writes between its edges and its side array.
const SIDES_LEAD: usize = 2;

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

    /// The corners of the block's own box, `[xmin, ymin, zmin, xmax, ymax, zmax]`, in its frame.
    ///
    /// This is the box a leaf states beside its matrix: the file writes the prototype's box there, so
    /// the two are compared to prove that a leaf names the block it says it does.
    pub fn bounds(&self) -> Option<[f64; 6]> {
        let mut out =
            [f64::INFINITY, f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut any = false;
        for record in &self.meshes {
            for vertex in &record.vertices {
                any = true;
                for (axis, value) in vertex.iter().enumerate() {
                    out[axis] = out[axis].min(*value);
                    out[axis + 3] = out[axis + 3].max(*value);
                }
            }
        }
        any.then_some(out)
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

/// One prototype the file states, in the file's own order.
///
/// A prototype is usually a block of mesh records. It may instead state only its parameters — a
/// cylinder's radius, height and sides, or a box's three sizes — and this build draws that solid
/// itself. `72.k3` states 15 such prototypes among its 368, and each leaf of one states the solid's
/// own box, which is how the parameters are proved: a cylinder of radius `a`, height `b` and `c`
/// sides fills a box `2a × 2a × b`, and a box fills `a × b × c`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prototype {
    /// A block of mesh records, by its index in [`Pool::blocks`].
    Block(usize),
    /// A cylinder standing on its own `z = 0` and centred on its axis.
    Cylinder {
        /// The radius.
        radius: f64,
        /// The height.
        height: f64,
        /// How many sides its polygon has.
        sides: u16,
    },
    /// A box whose zero corner is its own origin.
    Cuboid {
        /// The three sizes.
        size: [f64; 3],
    },
}

/// How far a solid's own size may be from the box a leaf states, in millimetres.
///
/// The leaf states the solid's own box, and a cylinder's polygonal radius is rounded in it (a
/// 60 mm handle states 29.99), so the check is a tolerance and not an equality.
const SOLID_TOLERANCE: f64 = 0.5;

impl Prototype {
    /// Whether the box a leaf states is this solid's own.
    pub(crate) fn states(self, local_box: [f64; 6]) -> bool {
        let stated = [local_box[3] - local_box[0], local_box[4] - local_box[1], local_box[5] - local_box[2]];
        let own = match self {
            Self::Cylinder { radius, height, .. } => [radius * 2.0, radius * 2.0, height],
            Self::Cuboid { size } => size,
            Self::Block(_) => return false,
        };
        own.iter().zip(stated).all(|(own, stated)| (own - stated).abs() <= SOLID_TOLERANCE)
    }
}

/// The pool, framed: where its prototypes begin and end, and what it holds.
#[derive(Clone, Debug)]
pub(crate) struct Pool {
    /// Where the prototypes begin in section six, and where the last one ends.
    pub(crate) span: Range<usize>,
    /// The blocks, in storage order.
    pub(crate) blocks: Vec<Block>,
    /// Every prototype, in the file's own order: a block's index, or the parameters of a solid.
    pub(crate) prototypes: Vec<Prototype>,
}

/// The kind and type a parameter-only prototype states, and the bytes its record takes.
///
/// A record is `u16 kind, u16 type, f64 a, f64 b, f64 c`, then the bytes this build does not read:
/// `(2, 27)` states a cylinder — radius `a`, height `b`, `c` sides — in 31 bytes, and `(1, 30)` a box
/// `a × b × c` in 34. Measured on `72.k3` (15 records) and proved by the box each leaf of one states.
const CYLINDER: (u16, u16) = (2, 27);
const CUBOID: (u16, u16) = (1, 30);
const CYLINDER_BYTES: usize = 31;
const CUBOID_BYTES: usize = 34;

/// The most sides a cylinder may state, so a corrupt record cannot ask for an unbounded mesh.
const MAX_SIDES: f64 = 1024.0;

/// Finds the prototypes in section six and frames every record of every block.
///
/// A mesh header is not self-identifying — a run of bytes can look like five plausible counts — so a
/// candidate is only a block when every count is spent exactly, every block-local id is unique, and
/// every record's own topology walks. The geometry itself must be *announced*: by the parameter
/// record of a prototype in front of it, or by the page header an older layout writes (`u32
/// block_count`, a zero separator and the block's own record count). That check is what keeps a run
/// of bytes inside the attribute chunks from being taken for the pool; a file whose geometry is
/// announced nowhere is refused, and the sentence names the fault that framed the most records.
///
/// The pool begins at the **earliest** announced block. A parameter record in front of a block is
/// how a chain continues, so a block announced that way can sit after the page header's own first
/// blocks; beginning there would leave those blocks out of the prototype list and shift every
/// leaf's id (110.k3). The page candidate is therefore kept and wins when its own chain reaches the
/// later record; a page candidate whose chain stops before it is a run of bytes in the chunks.
pub(crate) fn locate(section: &[u8]) -> Result<Pool, ImportError> {
    let mut deepest: Option<Fault> = None;
    // The first block a page header announces: the pool's own start when nothing earlier is announced.
    let mut page: Option<(usize, Block, usize, Layout)> = None;
    let last = section.len().saturating_sub(HEADER);
    for start in 0..last {
        for layout in LAYOUTS {
            let mut framed = 0usize;
            match block_at(section, start, layout, &mut framed) {
                Ok((block, end)) => {
                    let (before_start, before) = descriptors_before(section, start);
                    if !before.is_empty() {
                        // A chain that began earlier already contains this block. The earliest
                        // announced start is the pool's own, so a page header in front of the first
                        // blocks is preferred over a descriptor block the same run reaches (110.k3
                        // opens with three such blocks and its leaves name their prototypes only
                        // when they are counted from there). A page candidate whose own run stops
                        // before this block is a run of bytes in the chunks, and it is discarded.
                        let earlier = page.take().filter(|(page_start, _, _, _)| *page_start < start);
                        if let Some((page_start, page_block, page_end, page_layout)) = earlier
                            && let Ok(chained) =
                                chain(section, page_start, Vec::new(), page_start, page_block, page_end, page_layout)
                            && chained.span.end > start
                        {
                            return Ok(chained);
                        }
                        return chain(section, before_start, before, start, block, end, layout);
                    }
                    if page.is_none() && announced(section, start) {
                        page = Some((start, block, end, layout));
                    }
                }
                Err(error) => {
                    if deepest.as_ref().is_none_or(|best| framed > best.records) {
                        deepest = Some(Fault { error, records: framed });
                    }
                }
            }
        }
    }
    if let Some((start, block, end, layout)) = page {
        return chain(section, start, Vec::new(), start, block, end, layout);
    }
    Err(match deepest {
        Some(fault) if fault.records > 0 => fault.error,
        _ => malformed(0, "section 6 carries no geometry: no run of mesh records frames from any offset"),
    })
}

/// Why one candidate block did not frame, and how many records it framed before it stopped.
///
/// The count is what tells a corrupt pool from a run of bytes that merely looks like one: only a
/// candidate that consumed a whole record is evidence that geometry begins where it started.
struct Fault {
    error: ImportError,
    records: usize,
}

/// Whether a page header announces the block at `start`: a `u32 block_count` right in front of the
/// block's own separator, in the range a count of blocks can have.
///
/// The 7.6 layout opens a pool with `u32 block_count, u16 0, u32 count`, so the four bytes before the
/// first block's separator state how many blocks the page holds. A block that merely frames inside
/// the chunks has no such word in front of it.
fn announced(section: &[u8], start: usize) -> bool {
    let Some(header) = start.checked_sub(4) else { return false };
    matches!(bytes::u32_at(section, header), Some(count) if count > 0 && usize::try_from(count).is_ok_and(|count| count <= MAX_COUNT))
}

/// Every parameter-only prototype that ends at `at`, in the file's own order, and where the earliest
/// one starts.
fn descriptors_before(section: &[u8], at: usize) -> (usize, Vec<Prototype>) {
    let mut found = Vec::new();
    let mut cursor = at;
    while let Some((start, prototype)) = descriptor_ending_at(section, cursor) {
        found.push(prototype);
        cursor = start;
        if found.len() > MAX_COUNT {
            break;
        }
    }
    found.reverse();
    (cursor, found)
}

/// The parameter record that ends exactly at `at`, with the byte it starts at.
fn descriptor_ending_at(section: &[u8], at: usize) -> Option<(usize, Prototype)> {
    [CYLINDER_BYTES, CUBOID_BYTES].into_iter().find_map(|length| {
        let start = at.checked_sub(length)?;
        let (read, prototype) = descriptor_at(section, start)?;
        (read == length).then_some((start, prototype))
    })
}

/// The parameter record at `at`, with the bytes it takes, when the bytes there are one.
fn descriptor_at(section: &[u8], at: usize) -> Option<(usize, Prototype)> {
    let kind = bytes::u16_at(section, at)?;
    let shape = bytes::u16_at(section, at.checked_add(2)?)?;
    let mut values = [0.0f64; 3];
    for (index, slot) in values.iter_mut().enumerate() {
        let offset = at.checked_add(4)?.checked_add(index.checked_mul(8)?)?;
        *slot = bytes::f64_at(section, offset)?;
        if !slot.is_finite() || *slot < 0.0 || *slot > MAX_COORDINATE {
            return None;
        }
    }
    match (kind, shape) {
        CYLINDER => {
            let sides = values[2].round();
            if sides.fract() != 0.0 || !(3.0..=MAX_SIDES).contains(&sides) || values[1] <= 0.0 {
                return None;
            }
            Some((
                CYLINDER_BYTES,
                Prototype::Cylinder { radius: values[0], height: values[1], sides: u16::try_from(sides as u32).ok()? },
            ))
        }
        CUBOID => {
            if values.iter().any(|value| *value <= 0.0) {
                return None;
            }
            Some((CUBOID_BYTES, Prototype::Cuboid { size: values }))
        }
        _ => None,
    }
}

/// Reads every prototype from the first block on: blocks chained by their six bytes, and the
/// parameter-only prototypes that sit between the chains.
fn chain(
    section: &[u8],
    span_start: usize,
    before: Vec<Prototype>,
    start: usize,
    first: Block,
    first_end: usize,
    layout: Layout,
) -> Result<Pool, ImportError> {
    let mut blocks = vec![first];
    let mut prototypes = before;
    prototypes.push(Prototype::Block(0));
    let mut at = first_end;
    let last = section.len().saturating_sub(HEADER);
    while at < last && prototypes.len() < MAX_COUNT {
        let mut framed = 0usize;
        match block_at(section, at, layout, &mut framed) {
            Ok((block, end)) if end > at => {
                prototypes.push(Prototype::Block(blocks.len()));
                blocks.push(block);
                at = end;
                continue;
            }
            // A block header that states a plausible count and whose records do not frame is a
            // corrupt pool, not the end of the geometry: refusing names the record that broke
            // instead of dropping every prototype after it without a word.
            Err(error) if announces_a_block(section, at) => return Err(error),
            Ok(_) | Err(_) => {}
        }
        match descriptor_at(section, at) {
            Some((length, prototype)) => {
                prototypes.push(prototype);
                at = at.saturating_add(length);
            }
            None => break,
        }
    }
    Ok(Pool { span: span_start.min(start)..at, blocks, prototypes })
}

/// Whether the bytes at `at` announce a block: a zero separator and a record count a block can have.
fn announces_a_block(section: &[u8], at: usize) -> bool {
    bytes::u16_at(section, at) == Some(0)
        && matches!(bytes::u32_at(section, at.saturating_add(2)), Some(count) if count > 0 && usize::try_from(count).is_ok_and(|count| count <= MAX_COUNT))
}

/// Reads one block at `at`: its separator, its record count and its records.
///
/// `framed` counts the records read, so a section searched for the pool can report the candidate
/// that got furthest before it stopped.
fn block_at(section: &[u8], at: usize, layout: Layout, framed: &mut usize) -> Result<(Block, usize), ImportError> {
    let separator = bytes::u16_at(section, at).ok_or_else(|| malformed(at, "a block ends inside its separator"))?;
    if separator != 0 {
        return Err(malformed(at, "a block is not separated by a zero"));
    }
    let count = bytes::u32_at(section, at.saturating_add(2))
        .ok_or_else(|| malformed(at.saturating_add(2), "a block's mesh count is missing"))?;
    let Ok(count) = usize::try_from(count) else {
        return Err(malformed(at.saturating_add(2), "a block's mesh count does not fit"));
    };
    if count == 0 || count > MAX_COUNT {
        return Err(malformed(at.saturating_add(2), format!("a block declares {count} meshes")));
    }
    let mut meshes = Vec::with_capacity(count);
    let mut ids: HashSet<u16> = HashSet::with_capacity(count);
    let mut cursor = at.saturating_add(BLOCK_GAP);
    for _ in 0..count {
        let record = read_record(section, cursor, layout)?;
        *framed = framed.saturating_add(1);
        if !ids.insert(record.id) {
            return Err(malformed(record.start, format!("a block reuses the mesh id {}", record.id)));
        }
        cursor = record.end;
        meshes.push(record);
    }
    Ok((Block { meshes }, cursor))
}

/// Reads one record and frames its end.
fn read_record(section: &[u8], start: usize, layout: Layout) -> Result<MeshRecord, ImportError> {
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
    let sides_at = match layout {
        Layout::Typed => sides_at,
        Layout::Counted => {
            sides_at.checked_add(SIDES_LEAD).ok_or_else(|| malformed(start, "the side array's lead overflows"))?
        }
    };
    let faces_at = span(sides_at, edges_count, SIDE).ok_or_else(|| malformed(start, "the topology array overflows"))?;
    let contours_at = span(faces_at, faces_count, FACE).ok_or_else(|| malformed(start, "the face array overflows"))?;
    let angles_at =
        span(contours_at, contours_count, CONTOUR).ok_or_else(|| malformed(start, "the contour array overflows"))?;
    let tail_at = span(angles_at, edges_count, ANGLE).ok_or_else(|| malformed(start, "the angle array overflows"))?;
    let end = tail_end(section, tail_at, vertices_count, faces_count, start, layout)?;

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

/// Where a record ends, from its tail's own shape.
fn tail_end(
    section: &[u8],
    at: usize,
    vertices: usize,
    faces: usize,
    start: usize,
    layout: Layout,
) -> Result<usize, ImportError> {
    match layout {
        Layout::Typed => typed_tail_end(section, at, vertices, start),
        Layout::Counted => counted_tail_end(section, at, vertices, faces),
    }
}

/// A typed tail: its `u16` type states how long it is.
fn typed_tail_end(section: &[u8], at: usize, vertices: usize, start: usize) -> Result<usize, ImportError> {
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

/// A counted tail: two `u16` counts, then that many corners and normals, then a zero word.
///
/// The two arrays are, per corner, its vertex, the face it belongs to and its texture coordinate, and
/// per normal its vertex, the face it is flat on (or `0xffff` when it is one smooth normal for every
/// face that shares the vertex) and its direction. This build frames them and leaves their content
/// alone, but it proves them: a corner or a normal that names a vertex or a face this record does not
/// hold is a refusal. That is what makes the tail self-describing - `4 + 12·corners + 16·normals + 2`
/// bytes and no table of known shapes - and what keeps a count that does not describe this record from
/// shifting the next one.
fn counted_tail_end(section: &[u8], at: usize, vertices: usize, faces: usize) -> Result<usize, ImportError> {
    let corners = usize::from(u16_at(section, at)?);
    let normals = usize::from(u16_at(section, at.saturating_add(2))?);
    if corners > MAX_COUNT || normals > MAX_COUNT {
        return Err(malformed(at, format!("a record's tail states {corners} corners and {normals} normals")));
    }
    let mut size = TAIL_COUNTED.checked_add(TAIL_COUNTED_END).ok_or_else(|| malformed(at, "a tail overflows"))?;
    size = size.checked_add(corners.saturating_mul(TAIL_CORNER)).ok_or_else(|| malformed(at, "a tail overflows"))?;
    size = size.checked_add(normals.saturating_mul(TAIL_NORMAL)).ok_or_else(|| malformed(at, "a tail overflows"))?;
    let end = at.checked_add(size).ok_or_else(|| malformed(at, "a record's tail overflows"))?;
    if end > section.len() {
        return Err(malformed(at, "a record's tail runs past the end of section 6"));
    }
    if bytes::u16_at(section, end.saturating_sub(2)) != Some(0) {
        return Err(malformed(end.saturating_sub(2), "a record's tail does not end in two zero bytes"));
    }
    let corners_at = at.saturating_add(TAIL_COUNTED);
    for index in 0..corners {
        let entry = corners_at.saturating_add(index.saturating_mul(TAIL_CORNER));
        let vertex = usize::from(u16_at(section, entry)?);
        let face = u16_at(section, entry.saturating_add(2))?;
        if vertex == 0 || vertex > vertices || (face != u16::MAX && (face == 0 || usize::from(face) > faces)) {
            return Err(malformed(
                entry,
                format!("a corner names vertex {vertex} of {vertices} on face {face} of {faces}"),
            ));
        }
    }
    let normals_at = corners_at.saturating_add(corners.saturating_mul(TAIL_CORNER));
    for index in 0..normals {
        let entry = normals_at.saturating_add(index.saturating_mul(TAIL_NORMAL));
        let vertex = usize::from(u16_at(section, entry)?);
        let face = u16_at(section, entry.saturating_add(2))?;
        if vertex == 0 || vertex > vertices || (face != u16::MAX && (face == 0 || usize::from(face) > faces)) {
            return Err(malformed(
                entry,
                format!("a normal names vertex {vertex} of {vertices} on face {face} of {faces}"),
            ));
        }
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

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// A parameter record: `u16 kind, u16 type, f64 a, f64 b, f64 c`, then the bytes not read.
    fn cylinder_record(radius: f64, height: f64, sides: f64) -> [u8; CYLINDER_BYTES] {
        let mut record = [0u8; CYLINDER_BYTES];
        record[0..2].copy_from_slice(&CYLINDER.0.to_le_bytes());
        record[2..4].copy_from_slice(&CYLINDER.1.to_le_bytes());
        for (index, value) in [radius, height, sides].into_iter().enumerate() {
            record[4 + index * 8..12 + index * 8].copy_from_slice(&value.to_le_bytes());
        }
        record
    }

    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");
    const WARDROBE: &[u8] = include_bytes!("../../tests/fixtures/k3/80_7.k3");

    fn cabinet_section() -> Vec<u8> {
        let container = crate::k3::container::Container::read(CABINET).expect("the cabinet's container");
        container.scene().expect("section six").to_vec()
    }

    fn wardrobe_section() -> Vec<u8> {
        let container = crate::k3::container::Container::read(WARDROBE).expect("the wardrobe's container");
        container.scene().expect("section six").to_vec()
    }

    #[test]
    fn a_pool_is_framed_from_the_tail_its_records_state() {
        // The wardrobe's records state their own end: a `u16` lead before the sides, then a tail of
        // two counts and their arrays. No table of known tails can frame them, and no version number
        // is consulted: the run frames or it does not.
        let section = wardrobe_section();
        let pool = locate(&section).expect("the wardrobe's pool");
        assert_eq!(pool.blocks.len(), 90, "the wardrobe's blocks");
        assert_eq!(pool.prototypes.len(), 99, "its blocks and its parameter records");
        let meshes: usize = pool.blocks.iter().map(|block| block.records().len()).sum();
        assert_eq!(meshes, 451, "its mesh records");
    }

    #[test]
    fn a_tail_that_does_not_describe_its_record_names_the_byte() {
        // A counted tail is framed by its own counts, so a count that names no vertex of the record
        // is a framing fault and not a guess: the sentence names the entry's byte.
        let mut broken = wardrobe_section();
        let pool = locate(&broken).expect("the wardrobe's pool");
        let record = pool.blocks.first().and_then(|block| block.records().first()).expect("a record");
        let tail = record
            .start
            .saturating_add(HEADER)
            .saturating_add(record.vertices.len().saturating_mul(VERTEX))
            .saturating_add(record.edges.len().saturating_mul(EDGE))
            .saturating_add(SIDES_LEAD)
            .saturating_add(record.sides.len().saturating_mul(SIDE))
            .saturating_add(record.faces.len().saturating_mul(FACE))
            .saturating_add(record.contours.len().saturating_mul(CONTOUR))
            .saturating_add(record.edges.len().saturating_mul(ANGLE));
        // The corner array stands behind the tail's four header bytes: name a vertex the record does
        // not hold. The count still describes the same number of bytes, so only the entry itself is
        // wrong, and the sentence has to name it.
        let entry = tail.saturating_add(TAIL_COUNTED).saturating_add(TAIL_CORNER);
        broken[entry..entry.saturating_add(2)]
            .copy_from_slice(&u16::try_from(record.vertices.len().saturating_add(1)).unwrap_or(u16::MAX).to_le_bytes());
        let error = read_record(&broken, record.start, Layout::Counted).expect_err("the record no longer frames");
        let sentence = error.to_string();
        assert!(sentence.contains("a corner names vertex"), "the refusal names the corner: {sentence}");
        assert!(sentence.contains(&entry.to_string()), "at its own byte: {sentence}");
    }

    #[test]
    fn a_chain_is_read_past_the_page_its_header_states() {
        // The word a 7.6 pool opens with counts the blocks of one page, and a 7.4 file keeps
        // chaining blocks past it: `72.k3` states 64 and holds 119 in its first chain. Reading the
        // chain instead of the page is what finds its 353 blocks instead of 192.
        let section = cabinet_section();
        let pool = locate(&section).expect("the cabinet's pool");
        let mut lied = section.clone();
        // The page's own count is the word in front of the first block's separator.
        let page = pool.span.start.saturating_sub(4);
        lied[page..page.saturating_add(4)].copy_from_slice(&1u32.to_le_bytes());
        let again = locate(&lied).expect("the chain reads past the page");
        assert_eq!(again.blocks.len(), pool.blocks.len(), "every block of the chain, not the page");
        assert_eq!(again.prototypes.len(), pool.prototypes.len());
    }

    #[test]
    fn a_page_before_a_descriptor_block_is_the_start_of_the_pool() {
        // A 7.4 pool opens with a page header and keeps chaining, and a parameter record in front of
        // a later block announces that block as well. The later record must not move the pool past
        // the page: `110.k3` opens with three blocks before its first parameter record, and reading
        // from that record costs those blocks their places in the prototype list, so every leaf
        // names the wrong prototype (110.k3 would not open at all).
        let section = cabinet_section();
        let pool = locate(&section).expect("the cabinet's pool");
        let first = pool.blocks.first().expect("a first block");
        let end = first.records().last().expect("a record").end;
        let mut spliced = section[..end].to_vec();
        spliced.extend_from_slice(&cylinder_record(2.0, 30.0, 24.0));
        spliced.extend_from_slice(&section[end..]);
        let again = locate(&spliced).expect("the pool with a record between its blocks");
        assert_eq!(again.blocks.len(), pool.blocks.len(), "the blocks before the record are part of the same pool");
        assert_eq!(
            again.prototypes.first(),
            Some(&Prototype::Block(0)),
            "the pool begins at the page, not at the record"
        );
        assert_eq!(
            again.prototypes.get(1),
            Some(&Prototype::Cylinder { radius: 2.0, height: 30.0, sides: 24 }),
            "the record sits between the blocks it was written between"
        );
    }

    #[test]
    fn a_prototype_stated_as_parameters_sits_in_the_list_with_the_blocks() {
        // A parameter record ends exactly on the first block's separator, so it is announced by its
        // own bytes and holds a place in the prototype list like any block does.
        let section = cabinet_section();
        let pool = locate(&section).expect("the cabinet's pool");
        // The record ends exactly on the first block's separator.
        let block = pool.span.start;
        let mut spliced = section[..block].to_vec();
        spliced.extend_from_slice(&cylinder_record(2.0, 30.0, 24.0));
        spliced.extend_from_slice(&section[block..]);
        let again = locate(&spliced).expect("the pool with a parametric prototype");
        assert_eq!(
            again.prototypes.first(),
            Some(&Prototype::Cylinder { radius: 2.0, height: 30.0, sides: 24 }),
            "the record comes before the block it precedes"
        );
        assert_eq!(again.blocks.len(), pool.blocks.len(), "the blocks after it are unchanged");
        assert_eq!(again.prototypes.len(), pool.prototypes.len().saturating_add(1));
    }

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
        let mut broken = cabinet_section();
        let pool = locate(&broken).expect("the cabinet's pool");
        let record = pool.blocks.last().and_then(|block| block.records().last()).expect("a record");
        broken[record.start.saturating_add(10)] = 1;
        let error = locate(&broken).expect_err("the record no longer frames");
        let sentence = error.to_string();
        assert!(sentence.contains("reserved word"), "the refusal names the broken record: {sentence}");
        assert!(
            sentence.contains(&record.start.saturating_add(10).to_string()),
            "at the record's own byte: {sentence}"
        );
    }
}
