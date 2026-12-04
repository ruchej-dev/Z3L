//! A K3-Mebel project: the container, the geometry it stores, and the tree it places it with.
//!
//! K3 stores a furniture project as a binary container of eight sections. Section 6 holds named
//! attribute chunks, one continuous pool of prototype geometry, and a tree of scene nodes whose
//! placements are world matrices; section 2 holds the box those placements must add up to. The
//! grammar is written down in `docs/domain/k3-file.md`, measured on three projects and checked by
//! the tests in this module against the fixtures in `crates/import/tests/fixtures/k3/`.
//!
//! The reader's rules, in one place:
//!
//! - **Bounded before read.** Every offset and count is checked against the bytes before it is used,
//!   so a hostile file is one [`ImportError`] sentence naming the byte — never a panic, a slice past
//!   the end or an allocation the file did not pay for (§4.4).
//! - **Framing before meaning.** A record's length comes from its own counts and its tail's type, a
//!   pool's blocks from its own run, and a scene node from its declared payload. Nothing is located
//!   by a fixed offset observed in one sample: those offsets are the tests' expectations, not a map.
//! - **No invented surface.** An open shell stays open, a polygon with a hole is triangulated only
//!   when it becomes a body, and a value whose meaning is not proven is kept as bytes rather than
//!   guessed at.
//!
//! What is decoded and what is not is the document's list; a caller that meets the second kind gets
//! a count of it, not a substitute.

mod bytes;
pub(crate) mod container;
pub(crate) mod element;
pub(crate) mod pool;
pub(crate) mod topology;

use crate::error::ImportError;

pub use element::Element;
pub use pool::{Block, MeshRecord};

/// The extension a shell's file manager filters K3 projects by, without the dot.
pub const EXTENSIONS: &[&str] = &["k3"];

/// The seven bytes every K3 project opens with.
const MAGIC: &[u8] = b"\xca3Scene";

/// Whether the bytes begin like a K3 project, for a shell that has to tell the file kinds apart.
pub fn starts(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// A K3 project, read: the box it occupies and the prototypes it places.
///
/// The tree, the panels and the element list arrive in later steps of the task; this type is what
/// the reader answers today, and it grows with the reader rather than around it.
#[derive(Clone, Debug)]
pub struct Project {
    world_box: [f64; 6],
    pool_end: usize,
    blocks: Vec<Block>,
    elements: Vec<Element>,
}

impl Project {
    /// The product's world box, `[xmin, ymin, zmin, xmax, ymax, zmax]` in millimetres.
    pub const fn world_box(&self) -> [f64; 6] {
        self.world_box
    }

    /// Where the geometry pool ends in section six, which is where the scene tree begins.
    pub const fn pool_end(&self) -> usize {
        self.pool_end
    }

    /// The prototype blocks, in storage order.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The product's element list: what its parts are called and how big the file says they are.
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// How many mesh records the file holds.
    pub fn meshes(&self) -> usize {
        self.blocks.iter().map(|block| block.records().len()).sum()
    }
}

/// Reads a K3 project.
pub fn read(bytes: &[u8]) -> Result<Project, ImportError> {
    if bytes.len() > crate::MAX_MODEL_BYTES {
        return Err(ImportError::TooLarge { bytes: bytes.len(), max: crate::MAX_MODEL_BYTES });
    }
    let container = container::Container::read(bytes)?;
    let scene = container.scene()?;
    let pool = pool::locate(scene)?;
    let elements = element::read(scene);
    Ok(Project { world_box: container.world_box(), pool_end: pool.span.end, blocks: pool.blocks, elements })
}

/// One reason a K3 project is not shaped the way its own grammar says.
///
/// The offset is the byte the reader stopped at, relative to the file or the section it was reading,
/// so a person can open the file at that place; the reason is a sentence and never a bare number.
pub(crate) fn malformed(offset: usize, reason: impl Into<String>) -> ImportError {
    ImportError::K3 { offset, reason: reason.into() }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const CUBE: &[u8] = include_bytes!("../../tests/fixtures/k3/215.k3");
    const HINGE: &[u8] = include_bytes!("../../tests/fixtures/k3/Накладная.k3");
    const CABINET: &[u8] = include_bytes!("../../tests/fixtures/k3/214.k3");

    #[test]
    fn the_cube_reads_as_one_block_of_two_records() {
        let project = read(CUBE).expect("the cube is a K3 project");
        assert_eq!(project.blocks().len(), 1, "one prototype block");
        assert_eq!(project.meshes(), 2, "two mesh records");
        assert_eq!(project.pool_end(), 7_288, "the pool ends, relative to section 6, where the tree begins");
        let block = project.blocks().first().expect("the block");
        let ids: Vec<u16> = block.records().iter().map(|mesh| mesh.id).collect();
        assert_eq!(ids, vec![1, 2], "the block-local ids the file writes");
        let box_ = project.world_box();
        for (measured, expected) in box_.iter().zip([0.0, 0.0, 0.0, 100.0, 100.0, 100.0]) {
            assert!((measured - expected).abs() < 1e-9, "the file's own box is {box_:?}");
        }
        let first = block.mesh(1).expect("the outer shell");
        assert_eq!(first.vertices.len(), 56);
        assert_eq!(first.edges.len(), 60);
        assert_eq!(first.faces.len(), 6);
        assert_eq!(first.contours.len(), 8);
        let second = block.mesh(2).expect("the bore");
        assert_eq!(second.vertices.len(), 48);
        assert_eq!(second.faces.len(), 24);
    }

    #[test]
    fn the_three_fixtures_hold_the_records_the_grammar_promises() {
        for (bytes, blocks, meshes, faces, contours) in
            [(CUBE, 1, 2, 30, 32), (HINGE, 7, 120, 727, 743), (CABINET, 31, 340, 2745, 2765)]
        {
            let project = read(bytes).expect("a K3 project");
            assert_eq!(project.blocks().len(), blocks);
            assert_eq!(project.meshes(), meshes);
            let walked: usize =
                project.blocks().iter().flat_map(|block| block.records()).map(|mesh| mesh.faces.len()).sum();
            assert_eq!(walked, faces);
            let holes: usize =
                project.blocks().iter().flat_map(|block| block.records()).map(|mesh| mesh.contours.len()).sum();
            assert_eq!(holes, contours);
        }
    }

    #[test]
    fn a_pool_is_found_by_its_own_framing_and_not_by_a_fixed_offset() {
        // The cube's pool begins at 61 160: the sample's offset is an expectation, so the reader is
        // proved to find it from the bytes alone by reading the hinge and the cabinet as well.
        for bytes in [CUBE, HINGE, CABINET] {
            let container = container::Container::read(bytes).expect("a container");
            let scene = container.scene().expect("section 6");
            let pool = pool::locate(scene).expect("a pool");
            assert!(pool.span.start > 0, "the pool does not begin the section");
            assert!(pool.span.end <= scene.len());
        }
    }

    #[test]
    fn a_truncated_file_is_a_sentence_and_not_a_panic() {
        let short = &CUBE[..CUBE.len() / 2];
        let error = read(short).expect_err("half a cube is not a cube");
        assert!(matches!(error, ImportError::K3 { .. }), "{error}");
        assert!(read(b"").is_err());
        assert!(read(b"\xca3Scene").is_err());
        assert!(read(b"PK\x03\x04").is_err());
        assert!(!starts(b"PK\x03\x04"));
        assert!(starts(CUBE));
    }

    #[test]
    fn the_chunks_of_a_cabinet_are_named_and_hold_its_elements() {
        let container = container::Container::read(CABINET).expect("a container");
        let chunks = container::chunks(container.scene().expect("section 6"));
        assert_eq!(chunks.len(), 48, "the cabinet's named chunks");
        for name in ["ElemName", "XUnit", "YUnit", "ZUnit", "ProtoParams", "ProtoAtNm"] {
            assert!(chunks.iter().any(|chunk| chunk.name == name), "the file carries {name}");
        }
        let elements = chunks.iter().find(|chunk| chunk.name == "ElemName").expect("the element list");
        let scene = container.scene().expect("section 6");
        let payload = &scene[elements.payload..];
        let names: Vec<&[u8]> = container::values(payload)
            .into_iter()
            .filter_map(|value| match value {
                container::Value::Text(text) => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(names.len(), 74, "the cabinet's elements");

        // The list is what gives a part its name: the cabinet's own elements, in storage order.
        let project = read(CABINET).expect("the cabinet");
        let elements = project.elements();
        assert_eq!(elements.len(), 74);
        let labels: Vec<&str> = elements.iter().map(|element| element.name.as_str()).collect();
        for part in ["Полотно панели", "Кромка", "Полка", "Стойка", "Дно", "Крышка", "Задняя стенка"]
        {
            assert!(labels.contains(&part), "the list names {part}");
        }
        let shelf = elements.iter().find(|element| element.name == "Полка").expect("the shelf");
        let size = shelf.size.expect("the shelf has a size");
        assert!(size[0] > 0.0 && size[1] > 0.0 && size[2] > 0.0, "the shelf's size is {size:?}");
    }
}
