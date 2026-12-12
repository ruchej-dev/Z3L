//! `TriData`: the multi-material triangle blob a component and a mesh body carry.
//!
//! The blob is a part count, then per part its material, a 4×4 matrix, a flag and a run of triangles
//! (`docs/domain/basis-file.md`). A part is what makes a hinge steel and plastic in one asset, so the
//! material is read with it and travels beside the mesh rather than being baked into a colour.
//!
//! Two things are deliberately not interpreted. The **matrix** is kept as the fact that the part
//! stated one: measured on 1 545 documents, every part in the live tree states the identity, and I1
//! ruled out baking one (a 0.001 scale over vertices that already read as millimetres), so a part that
//! states another is drawn at its own coordinates and reported. The **triangle's edge flags** are read
//! and dropped: a mesh in this document has no marks on its edges, and the `Edges` blob states them in
//! a fuller form that this reader does not read either.
//!
//! A triangle is 112 bytes: nine floats of positions, nine of vertex normals, three of the face normal,
//! six of UV pairs, and a `u32` whose value is the flags of its three edges. Only the nine position
//! floats become geometry.

use model::Mesh;
use units::Length;

use crate::basis::malformed;
use crate::basis::reader::Reader;
use crate::error::ImportError;

/// The most parts one blob may state, so a hostile count cannot reserve a vector for itself.
///
/// The corpus's largest component holds 99 parts and its largest blob 113; a square of that is still
/// a fitting and not a document.
pub(crate) const MAX_PARTS: usize = 4_096;

/// The floats one triangle states: three positions, three vertex normals, a face normal and three UV
/// pairs.
const TRIANGLE_FLOATS: usize = 27;

/// The bytes one triangle's edge flags take, after its floats.
const TRIANGLE_FLAGS: usize = 4;

/// The bytes one triangle takes.
const TRIANGLE: usize = TRIANGLE_FLOATS * 4 + TRIANGLE_FLAGS;

/// One part of a mesh: its material, whether it stated a matrix, and its triangles.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    /// The material the file states for this part, as `name\rcode` or a bare name.
    pub(crate) material: String,
    /// Whether the part states a matrix that is not the identity, which this build keeps as a count.
    pub(crate) stated_matrix: bool,
    /// The triangles, in micrometres and the part's own frame.
    pub(crate) mesh: Mesh,
}

/// The parts a `TriData` blob states.
pub(crate) fn parts(bytes: &[u8], block: usize) -> Result<Vec<Part>, ImportError> {
    let mut reader = Reader::new(bytes, block, 0);
    let count = reader.u32("a mesh's part count")?;
    let count =
        usize::try_from(count).map_err(|_| malformed(block, 0, "a mesh states more parts than a usize holds"))?;
    if count == 0 {
        return Ok(Vec::new());
    }
    if count > MAX_PARTS {
        return Err(malformed(
            block,
            reader.at(),
            format!("a mesh states {count} parts, and a mesh holds at most {MAX_PARTS}"),
        ));
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let at = reader.at();
        let chars = reader.u32("a part's material length")?;
        let material = reader.text(chars, "a part's material")?;
        let mut matrix = [0.0f64; 16];
        for value in &mut matrix {
            *value = reader.f64("a part's matrix")?;
        }
        let _flag = reader.u8("a part's flag")?;
        let triangles = reader.u32("a part's triangle count")?;
        let triangles = usize::try_from(triangles)
            .map_err(|_| malformed(block, at, "a part states more triangles than a usize holds"))?;
        let bytes = triangles.checked_mul(TRIANGLE).ok_or_else(|| {
            malformed(block, at, format!("a part claims {triangles} triangles, and its length wraps"))
        })?;
        if bytes > reader.remaining() {
            return Err(malformed(
                block,
                at,
                format!("a part claims {triangles} triangles and the mesh holds {} bytes", reader.remaining()),
            ));
        }
        let mut positions = Vec::with_capacity(triangles.saturating_mul(3));
        let mut faces = Vec::with_capacity(triangles);
        for _ in 0..triangles {
            let floats = read_floats(&mut reader)?;
            for corner in 0..3usize {
                let base = corner.saturating_mul(3);
                let point = [
                    floats.get(base).copied().unwrap_or_default(),
                    floats.get(base.saturating_add(1)).copied().unwrap_or_default(),
                    floats.get(base.saturating_add(2)).copied().unwrap_or_default(),
                ];
                positions.push(millimetres(point, block)?);
            }
            let first = u32::try_from(faces.len().saturating_mul(3))
                .map_err(|_| malformed(block, at, "a mesh holds more triangles than a face index holds"))?;
            faces.push(vec![first, first.saturating_add(1), first.saturating_add(2)]);
        }
        if faces.is_empty() {
            // A part with no triangle draws nothing, and the mesh would be empty: the count says so.
            continue;
        }
        let mesh = Mesh::new(positions, faces)
            .map_err(|error| malformed(block, at, format!("a mesh part is not a mesh: {error}")))?;
        out.push(Part { material, stated_matrix: !is_identity(&matrix), mesh });
    }
    if reader.remaining() != 0 {
        return Err(malformed(
            block,
            reader.at(),
            format!("a mesh ends at {} bytes and its blob holds more", reader.at()),
        ));
    }
    Ok(out)
}

/// The twenty-seven floats of one triangle, and the flag word that follows it.
///
/// The flags mark a triangle's edges for the program's own display and are no number: measured on
/// 231 087 triangles of 87 blobs, the word is 0 … 7 and never a plausible float, which is what a
/// third-party reader of the same files calls it too. This reader consumes the four bytes so the next
/// triangle starts where it should, and keeps nothing from them.
fn read_floats(reader: &mut Reader<'_>) -> Result<[f32; TRIANGLE_FLOATS], ImportError> {
    let bytes = reader.take(TRIANGLE, "a mesh triangle")?;
    let (floats, flags) = bytes.split_at(TRIANGLE_FLOATS * 4);
    let mut out = [0.0f32; TRIANGLE_FLOATS];
    for (slot, chunk) in out.iter_mut().zip(floats.as_chunks::<4>().0) {
        *slot = f32::from_le_bytes(*chunk);
    }
    let _edge_flags = flags.as_chunks::<4>().0.first().copied().map(u32::from_le_bytes).unwrap_or_default();
    Ok(out)
}

/// Three floats as a point in the document's micrometres.
fn millimetres(point: [f32; 3], block: usize) -> Result<[Length; 3], ImportError> {
    let mut out = [Length::ZERO; 3];
    for (slot, value) in out.iter_mut().zip(point) {
        let value = f64::from(value);
        *slot = Length::from_millimetres_f64(value)
            .ok_or_else(|| malformed(block, 0, format!("a mesh corner stands at {value} mm")))?;
    }
    Ok(out)
}

/// Whether a part's matrix is the identity, which every part of the measured corpus states.
fn is_identity(matrix: &[f64; 16]) -> bool {
    matrix.iter().enumerate().all(|(index, value)| {
        let expected = if index % 5 == 0 { 1.0 } else { 0.0 };
        (value - expected).abs() <= 1.0e-9
    })
}
