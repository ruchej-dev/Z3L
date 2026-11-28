//! STL: a triangle soup in millimetres, written either as binary or as ASCII text.
//!
//! The two spellings of one model read to one mesh. A binary facet stores nine `f32`, and the
//! reader takes an ASCII vertex as an `f32` too, so a rounded decimal and its binary twin become
//! the same micrometres ([`crate::scale`]) and a test can open both and compare the payloads.
//!
//! An STL repeats every vertex once per facet it touches, so the triangles are merged into one
//! vertex array as they are read: the first spelling of a position keeps its slot and the later
//! ones name it. A facet whose three corners are one position is a zero-area facet — a real file
//! carries them, they draw nothing and the document refuses a face that repeats a vertex — so it is
//! dropped and the mesh keeps the facets that are a surface.

use std::collections::HashMap;
use std::iter::Peekable;

use model::{MAX_MESH_FACES, MAX_MESH_VERTICES, Mesh, MeshError};
use units::Length;

use crate::ImportedMesh;
use crate::error::ImportError;
use crate::scale::{self, MICROMETRES_PER_MILLIMETRE};

/// The bytes a binary STL spends on its header and its triangle count.
const HEADER_BYTES: usize = 80;

/// The bytes one binary facet takes: a normal, three corners and an attribute count.
const FACET_BYTES: usize = 50;

/// The bytes in front of the first facet: the header and the count.
const BODY_START: usize = HEADER_BYTES + 4;

/// Whether the bytes could be an STL at all, for the format's own test.
///
/// A binary STL has no magic: its eighty-byte header is a person's sentence that any tool may
/// write, and STL files made by the common tools begin it with `solid`. So the word decides only
/// the ASCII case, and a file long enough to hold a table is left to the reader to judge.
pub(crate) fn starts(bytes: &[u8]) -> bool {
    ascii_starts(bytes) || bytes.len() >= BODY_START
}

/// Whether the text begins with the word an ASCII STL opens with.
fn ascii_starts(bytes: &[u8]) -> bool {
    // A file saved on Windows may carry a byte-order mark before the word.
    let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let head = text.iter().take_while(|byte| byte.is_ascii_whitespace()).count();
    text.get(head..).is_some_and(|rest| rest.starts_with(b"solid"))
}

/// Reads one STL: the binary table when its length is the one it promises, the text otherwise.
pub(crate) fn read(bytes: &[u8]) -> Result<ImportedMesh, ImportError> {
    if bytes.len() >= BODY_START {
        let triangles = triangle_count(bytes).unwrap_or(0);
        let promised = triangles.saturating_mul(FACET_BYTES).saturating_add(BODY_START);
        if promised == bytes.len() {
            return read_binary(bytes, triangles);
        }
        if !ascii_starts(bytes) {
            // It looks like a table and is not the table it promises: a truncated or padded file is
            // a sentence, never a mesh read past its own end.
            return Err(ImportError::StlLength { triangles, expected: promised, found: bytes.len() });
        }
    }
    read_ascii(bytes)
}

/// The triangle count a binary STL's header states.
fn triangle_count(bytes: &[u8]) -> Option<usize> {
    let at = bytes.get(HEADER_BYTES..BODY_START)?;
    let count = u32::from_le_bytes(at.try_into().ok()?);
    usize::try_from(count).ok()
}

/// Reads the fixed-size table of a binary STL.
fn read_binary(bytes: &[u8], triangles: usize) -> Result<ImportedMesh, ImportError> {
    if triangles > MAX_MESH_FACES {
        return Err(MeshError::TooManyFaces { count: triangles, max: MAX_MESH_FACES }.into());
    }
    let mut builder = Builder::new();
    for triangle in 0..triangles {
        // The facet's normal is the first twelve bytes and is not read: a mesh's faces carry their
        // winding, and a normal a file states may disagree with it.
        let corners_at = BODY_START.saturating_add(triangle.saturating_mul(FACET_BYTES)).saturating_add(12);
        let mut corners = [[Length::ZERO; 3]; 3];
        for (index, corner) in corners.iter_mut().enumerate() {
            for (axis, slot) in corner.iter_mut().enumerate() {
                let at = corners_at.saturating_add(index.saturating_mul(12)).saturating_add(axis.saturating_mul(4));
                let value = read_f32(bytes, at).ok_or(ImportError::StlLength {
                    triangles,
                    expected: BODY_START.saturating_add(triangles.saturating_mul(FACET_BYTES)),
                    found: bytes.len(),
                })?;
                *slot = scale::micrometres(f64::from(value), MICROMETRES_PER_MILLIMETRE)?;
            }
        }
        builder.push(corners)?;
    }
    builder.build()
}

/// One little-endian `f32` of the table, or `None` when the file ends first.
fn read_f32(bytes: &[u8], at: usize) -> Option<f32> {
    let end = at.checked_add(4)?;
    let raw: [u8; 4] = bytes.get(at..end)?.try_into().ok()?;
    Some(f32::from_le_bytes(raw))
}

/// Reads the text form: the word `solid`, a name, then one `facet normal … vertex … endfacet` block
/// per triangle.
fn read_ascii(bytes: &[u8]) -> Result<ImportedMesh, ImportError> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| ImportError::StlSyntax { line: 0, found: "bytes that are not UTF-8 text".to_owned() })?;
    let mut words = text
        .lines()
        .enumerate()
        .flat_map(|(line, text)| text.split_whitespace().map(move |word| (line.saturating_add(1), word)))
        .peekable();
    expect(&mut words, "solid")?;
    // The name after `solid` is one or more words and is not read: a file names itself, and a mesh
    // is named by the object the shell makes.
    while let Some((_, word)) = words.peek() {
        if is_keyword(word) {
            break;
        }
        words.next();
    }
    let mut builder = Builder::new();
    while let Some((line, word)) = words.next() {
        match word {
            "endsolid" => break,
            "facet" => builder.push(read_facet(&mut words)?)?,
            found => return Err(ImportError::StlSyntax { line, found: found.to_owned() }),
        }
    }
    builder.build()
}

/// Whether a word belongs to the format's own grammar rather than to the name after `solid`.
fn is_keyword(word: &str) -> bool {
    matches!(word, "facet" | "endsolid")
}

/// One `facet` block, from its normal to its `endfacet`.
fn read_facet<'a, I>(words: &mut Peekable<I>) -> Result<[[Length; 3]; 3], ImportError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    expect(words, "normal")?;
    for _ in 0..3 {
        read_number(words)?;
    }
    expect(words, "outer")?;
    expect(words, "loop")?;
    let mut corners = [[Length::ZERO; 3]; 3];
    for corner in &mut corners {
        expect(words, "vertex")?;
        for slot in corner.iter_mut() {
            *slot = read_number(words)?;
        }
    }
    expect(words, "endloop")?;
    expect(words, "endfacet")?;
    Ok(corners)
}

/// The next word, refused with a sentence when it is not the one the grammar names.
fn expect<'a, I>(words: &mut Peekable<I>, keyword: &str) -> Result<(), ImportError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    match words.next() {
        Some((_, found)) if found == keyword => Ok(()),
        Some((line, found)) => Err(ImportError::StlSyntax { line, found: found.to_owned() }),
        None => Err(ImportError::StlSyntax { line: 0, found: format!("the file ends where `{keyword}` belongs") }),
    }
}

/// The next word as a coordinate, in millimetres.
fn read_number<'a, I>(words: &mut Peekable<I>) -> Result<Length, ImportError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    let Some((line, word)) = words.next() else {
        return Err(ImportError::StlSyntax { line: 0, found: "the file ends where a number belongs".to_owned() });
    };
    let value = word.parse::<f32>().map_err(|_| ImportError::StlSyntax { line, found: word.to_owned() })?;
    scale::micrometres(f64::from(value), MICROMETRES_PER_MILLIMETRE)
}

/// The mesh as it is being read: one vertex array, a map from a position to its slot, and the faces.
struct Builder {
    positions: Vec<[Length; 3]>,
    slots: HashMap<[i64; 3], u32>,
    faces: Vec<Vec<u32>>,
}

impl Builder {
    fn new() -> Self {
        Self { positions: Vec::new(), slots: HashMap::new(), faces: Vec::new() }
    }

    /// Adds one triangle, merging its corners into the vertex array.
    fn push(&mut self, corners: [[Length; 3]; 3]) -> Result<(), ImportError> {
        let keys = corners.map(|corner| corner.map(Length::micrometres));
        if keys[0] == keys[1] || keys[1] == keys[2] || keys[0] == keys[2] {
            return Ok(());
        }
        if self.faces.len() >= MAX_MESH_FACES {
            return Err(
                MeshError::TooManyFaces { count: self.faces.len().saturating_add(1), max: MAX_MESH_FACES }.into()
            );
        }
        let mut face = Vec::with_capacity(3);
        for (corner, key) in corners.into_iter().zip(keys) {
            let slot = match self.slots.get(&key) {
                Some(slot) => *slot,
                None => {
                    if self.positions.len() >= MAX_MESH_VERTICES {
                        return Err(MeshError::TooManyVertices {
                            count: self.positions.len().saturating_add(1),
                            max: MAX_MESH_VERTICES,
                        }
                        .into());
                    }
                    let slot = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
                    self.positions.push(corner);
                    self.slots.insert(key, slot);
                    slot
                }
            };
            face.push(slot);
        }
        self.faces.push(face);
        Ok(())
    }

    fn build(self) -> Result<ImportedMesh, ImportError> {
        Ok(ImportedMesh::new(None, Mesh::new(self.positions, self.faces)?))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    /// The triangles a test model is made of: one square as two facets, and one facet at an angle.
    const TRIANGLES: [[[f32; 3]; 3]; 3] = [
        [[0.0, 0.0, 0.0], [40.0, 0.0, 0.0], [40.0, 30.0, 0.0]],
        [[0.0, 0.0, 0.0], [40.0, 30.0, 0.0], [0.0, 30.0, 0.0]],
        [[0.0, 0.0, 0.0], [0.0, 30.0, 0.0], [0.0, 30.0, 12.0]],
    ];

    /// The binary spelling of [`TRIANGLES`], header and attribute counts included.
    fn binary(triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER_BYTES];
        bytes[..5].copy_from_slice(b"solid");
        bytes.extend_from_slice(&u32::try_from(triangles.len()).expect("a small table").to_le_bytes());
        for corners in triangles {
            for _ in 0..3 {
                bytes.extend_from_slice(&0f32.to_le_bytes());
            }
            for corner in corners {
                for value in corner {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&0u16.to_le_bytes());
        }
        bytes
    }

    /// The text spelling of [`TRIANGLES`], the way a CAD program writes one.
    fn ascii(triangles: &[[[f32; 3]; 3]]) -> String {
        let mut text = String::from("solid hinge\n");
        for corners in triangles {
            text.push_str("  facet normal 0 0 0\n    outer loop\n");
            for corner in corners {
                text.push_str(&format!("      vertex {} {} {}\n", corner[0], corner[1], corner[2]));
            }
            text.push_str("    endloop\n  endfacet\n");
        }
        text.push_str("endsolid hinge\n");
        text
    }

    #[test]
    fn a_binary_and_an_ascii_spelling_of_one_model_read_to_one_mesh() {
        // The clause the task turns on: the same hinge is the same mesh whichever way the supplier's
        // program saved it, so a hinge authored once is imported once.
        let from_binary = read(&binary(&TRIANGLES)).expect("the binary table reads");
        let from_ascii = read(ascii(&TRIANGLES).as_bytes()).expect("the text reads");
        assert_eq!(from_binary.mesh(), from_ascii.mesh(), "one model, one mesh");
        assert_eq!(from_binary.mesh().positions().len(), 5, "the square shares a corner and the facets share three");
        assert_eq!(from_binary.mesh().faces().len(), 3);
    }

    #[test]
    fn a_millimetre_of_the_file_is_a_thousand_micrometres_of_the_document() {
        // STL carries no unit: the workshop's convention is millimetres, and a 40 mm hinge is 40 mm
        // in the document — the conversion happens once, here.
        let read = read(&binary(&TRIANGLES)).expect("the table reads");
        let position = read.mesh().positions().first().expect("a vertex");
        assert_eq!(position.map(Length::micrometres), [0, 0, 0]);
        assert!(read.mesh().positions().iter().any(|point| point.map(Length::micrometres) == [40_000, 0, 0]));
    }

    #[test]
    fn a_binary_header_that_begins_with_solid_is_still_read_as_a_table() {
        // The common binary spelling begins its header with the word an ASCII file starts with, so
        // the word decides nothing when the length is the one the count promises.
        let bytes = binary(&TRIANGLES);
        assert!(ascii_starts(&bytes), "this header says `solid`");
        assert_eq!(read(&bytes).expect("the table reads").mesh().faces().len(), 3);
    }

    #[test]
    fn a_truncated_table_is_a_sentence_and_not_a_mesh_read_past_its_end() {
        let mut bytes = binary(&TRIANGLES);
        // A header that does not begin with `solid` is the other half of the test: the file is a
        // table and nothing else, so it cannot be read as text either.
        bytes[..5].copy_from_slice(&[0, 0, 0, 0, 0]);
        bytes.truncate(bytes.len() - 7);
        let refusal = read(&bytes).expect_err("a short table is refused");
        assert!(matches!(refusal, ImportError::StlLength { triangles: 3, .. }), "{refusal:?}");
    }

    #[test]
    fn a_text_file_that_is_not_an_stl_says_where_it_stopped() {
        let refusal = read(b"solid hinge\n  facet normal 0 0 0\n    outer loop\n").expect_err("no corners");
        assert!(matches!(refusal, ImportError::StlSyntax { .. }), "{refusal:?}");
        let refusal =
            read(b"solid hinge\n  facet normal 0 0 0\n    outer loop\n      vertex 1 2 x\n").expect_err("no number");
        assert!(matches!(refusal, ImportError::StlSyntax { .. }), "{refusal:?}");
    }

    #[test]
    fn a_facet_whose_corners_are_one_point_is_dropped() {
        // A zero-area facet is a real thing in a supplier's file and it draws nothing; the document
        // refuses a face that repeats a vertex, so the reader drops the facet and keeps the surface.
        let degenerate = [[[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [10.0, 0.0, 0.0]]; 1];
        let mut triangles = TRIANGLES.to_vec();
        triangles.extend(degenerate);
        let read = read(&binary(&triangles)).expect("the good facets read");
        assert_eq!(read.mesh().faces().len(), 3, "the zero-area facet is gone");
    }

    #[test]
    fn a_coordinate_the_document_cannot_hold_is_refused_by_its_value() {
        // A file that meant metres where the convention says millimetres is 3 000 km wide; the
        // document says so instead of storing a body no frame can enclose.
        let huge = [[[0.0, 0.0, 0.0], [3.0e9, 0.0, 0.0], [0.0, 10.0, 0.0]]];
        let refusal = read(&binary(&huge)).expect_err("3e9 mm is past a kilometre");
        assert!(matches!(refusal, ImportError::Coordinate { .. }), "{refusal:?}");
    }

    #[test]
    fn an_empty_table_is_refused_as_an_empty_mesh() {
        let refusal = read(&binary(&[])).expect_err("no triangle");
        assert!(matches!(refusal, ImportError::Mesh(MeshError::Empty)), "{refusal:?}");
    }
}
