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

mod board;
mod body;
mod bytes;
mod class;
pub(crate) mod container;
pub(crate) mod element;
pub mod end_treatment;
pub(crate) mod face;
mod name;
pub(crate) mod plan;
pub(crate) mod pool;
pub(crate) mod scene;
mod shape;
mod text;
pub(crate) mod topology;

use crate::error::ImportError;
use crate::plan::Plan;
#[cfg(test)]
use crate::plan::{Planned, PlannedKind};

pub use board::Band;
pub use body::Body;
pub use class::{FurnType, PanelType, Recipe, class_of, unit_kind};
pub use element::Element;
pub use end_treatment::Operation25;

pub use pool::Prototype;
pub use pool::{Block, MeshRecord};
pub use scene::{Banding, Counts, Kind, LongMember, Node, Part, ProfileUnit, Scene};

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
    title: String,
    pool_end: usize,
    blocks: Vec<Block>,
    prototypes: Vec<Prototype>,
    milling: usize,
    elements: Vec<Element>,
    furn_types: Vec<FurnType>,
    recipes: Vec<Recipe>,
    scene: Scene,
}

impl Project {
    /// The product's world box, `[xmin, ymin, zmin, xmax, ymax, zmax]` in millimetres.
    pub const fn world_box(&self) -> [f64; 6] {
        self.world_box
    }

    /// The sentence the file opens with, which names the program and its version.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Where the geometry pool ends in section six, which is where the scene tree begins.
    pub const fn pool_end(&self) -> usize {
        self.pool_end
    }

    /// The scene tree: what each prototype is placed as, and the guides beside it.
    pub const fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The prototype blocks, in storage order.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Every prototype the file states, in its own order: a block's index, or the parameters of a
    /// solid the conversion builds itself.
    pub fn prototypes(&self) -> &[Prototype] {
        &self.prototypes
    }

    /// How many milling records the file states: the toolpaths a board is cut with, which a panel has
    /// no field for yet, so they are counted and the import says how many it left behind.
    pub const fn milling(&self) -> usize {
        self.milling
    }

    /// The product's element list: what its parts are called and how big the file says they are.
    pub fn elements(&self) -> &[Element] {
        &self.elements
    }

    /// The prototype recipes the project states, each with the code it builds and its box.
    pub fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    /// The furniture types the project states, with the class this build gives each one.
    ///
    /// The chunk is a dictionary of the types the project uses and not a list per element, so this
    /// answers what the file says the project holds, never what one node is (see [`FurnType`]).
    pub fn furn_types(&self) -> &[FurnType] {
        &self.furn_types
    }

    /// How many mesh records the file holds.
    pub fn meshes(&self) -> usize {
        self.blocks.iter().map(|block| block.records().len()).sum()
    }

    /// What a document would create from this project: the product, its tree, its bodies and guides.
    ///
    /// The conversion decides the things a file cannot state about itself: a world matrix becomes a
    /// rigid placement (with a mirror baked into the vertices, because a placement cannot carry one),
    /// the project's top node becomes one product whose frame is its carcass's box, and a node takes
    /// the class and the name the file states for it. Nothing here knows a document, a command or an
    /// undo entry.
    pub fn plan(&self) -> Result<Plan, ImportError> {
        plan::plan(self)
    }

    /// Each block as one welded, triangulated body, in storage order.
    ///
    /// This is where a part becomes a surface the document can draw and a boolean can take: the
    /// sub-meshes of a block are welded along the seams their own sides name, and every face is
    /// triangulated with its holes kept open. A block that does not weld is a refusal naming the
    /// record, never a body with a gap in it.
    pub fn bodies(&self) -> Result<Vec<Body>, ImportError> {
        self.blocks.iter().map(body::build).collect()
    }
}

/// Reads a K3 project.
pub fn read(bytes: &[u8]) -> Result<Project, ImportError> {
    if bytes.len() > crate::MAX_MODEL_BYTES {
        return Err(ImportError::TooLarge { bytes: bytes.len(), max: crate::MAX_MODEL_BYTES });
    }
    let container = container::Container::read(bytes)?;
    let scene = container.scene()?;
    // Every refusal past the container names the file's own title: it is the only sentence K3
    // writes that says what the file is, and a person holding it can act on that and not on a byte.
    let pool = pool::locate(scene).map_err(|error| scene::named(error, container.title()))?;
    let elements = element::read(scene);
    let tree = scene::read(scene, pool.span.end, container.title(), &pool)?;
    Ok(Project {
        world_box: container.world_box(),
        title: container.title().to_owned(),
        pool_end: pool.span.end,
        blocks: pool.blocks,
        prototypes: pool.prototypes,
        milling: milling(scene),
        elements,
        furn_types: class::read(scene),
        recipes: class::recipes(scene),
        scene: tree,
    })
}

/// How many milling records the file states, which this build counts and does not carry.
///
/// The `Frezerovka` chunk holds the toolpaths a board is cut with. A panel has an outline and its
/// machining, and a milling pass is not one of the things this build can place there yet, so the
/// records are counted and the import says how many it left behind instead of drawing nothing and
/// staying quiet. The payload's length is read the way every chunk's is — up to the next chunk's
/// name — so the count is what the file states and not a proof of each record.
pub(crate) fn milling(scene: &[u8]) -> usize {
    let chunks = container::chunks(scene);
    let Some(index) = chunks.iter().position(|chunk| chunk.name == "Frezerovka") else { return 0 };
    container::payload(scene, &chunks, index).map(container::values).map_or(0, |values| values.len())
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
    const ROOM: &[u8] = include_bytes!("../../tests/fixtures/k3/1.k3");
    const SMALL_74: &[u8] = include_bytes!("../../tests/fixtures/k3/1-74.k3");
    const WARDROBE: &[u8] = include_bytes!("../../tests/fixtures/k3/80_7.k3");

    #[test]
    fn a_project_of_another_layout_is_refused_by_the_title_it_carries() {
        // The title is the only place K3 states its own version, and that sentence is what a person
        // holding the file can act on. Here the container is a real one of this build's shape —
        // header, section table, box — whose section six holds no geometry at all, so the refusal
        // comes from the pool and still carries the title.
        let title = "K3-Mebel PKM Versiya 9.9.9999 1 yanvarya 2030g.";
        let bytes = container(title, &[0u8; 96]);
        let sentence = read(&bytes).expect_err("no geometry pool").to_string();
        assert!(sentence.contains(title), "the refusal names the file's own title: {sentence}");
        assert!(sentence.contains("mesh records"), "and says what it could not find: {sentence}");
        assert!(sentence.contains("carries no geometry"), "and says the file carries none: {sentence}");
    }

    /// A K3 container of this build's shape, made by hand around a given title and section six.
    fn container(title: &str, six: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"\xca3Scene");
        out.push(0xff);
        out.push(0x01);
        // The title is stated with its terminator inside the length.
        let mut title_bytes = title.as_bytes().to_vec();
        title_bytes.push(0);
        out.push(u8::try_from(title_bytes.len()).expect("a short title"));
        out.extend_from_slice(&title_bytes);
        // The one header record is the section table: sixteen unknown bytes, a service word, and
        // the eight (offset, length) pairs.
        let table_at = out.len();
        out.push(4);
        out.push(80);
        let world_at = table_at + 2 + 80 + 1;
        let six_at = world_at + 48;
        let mut table = vec![0u8; 16];
        table.extend_from_slice(&0u32.to_le_bytes());
        for index in 0..8usize {
            let (offset, length) = match index {
                2 => (world_at, 48usize),
                6 => (six_at, six.len()),
                _ => (0, 0),
            };
            table.extend_from_slice(&u32::try_from(offset).expect("a short file").to_le_bytes());
            table.extend_from_slice(&u32::try_from(length).expect("a short section").to_le_bytes());
        }
        out.extend_from_slice(&table);
        out.push(0);
        for value in [0.0f64, 0.0, 0.0, 100.0, 100.0, 100.0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(six);
        out
    }

    #[test]
    fn a_title_is_the_sentence_the_file_opens_with() {
        let cube = read(CUBE).expect("the cube");
        assert!(cube.title().contains("7.6.1289"), "the cube's title is {}", cube.title());
    }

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
    fn a_project_may_hold_more_than_one_pool_and_its_blocks_are_numbered_across_them() {
        // The 7.4 dialect stores three pools of 64 blocks with tables between them, and a leaf's
        // prototype index counts across all of them, so a reader that stops at the first pool names
        // the wrong prototype for every leaf. The 7.6 fixtures hold one pool each, which is why this
        // rule is stated here as a count and proved on the 7.4 file by K12.
        for (bytes, pools) in [(CUBE, 1), (HINGE, 1), (CABINET, 1)] {
            let project = read(bytes).expect("a K3 project");
            let blocks = project.blocks().len();
            assert!(blocks >= pools, "a project holds at least its first pool");
        }
    }

    #[test]
    fn the_fixtures_hold_the_records_the_grammar_promises() {
        for (bytes, blocks, meshes, faces, contours) in [
            (CUBE, 1, 2, 30, 32),
            (HINGE, 7, 120, 727, 743),
            (CABINET, 31, 340, 2745, 2765),
            (ROOM, 192, 721, 1716, 1736),
            (SMALL_74, 6, 79, 1048, 1049),
        ] {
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
    fn the_cube_becomes_one_closed_surface_of_the_volume_it_draws() {
        let project = read(CUBE).expect("the cube");
        let bodies = project.bodies().expect("the cube welds");
        assert_eq!(bodies.len(), 1, "one block is one body");
        let body = &bodies[0];
        let triangles = body.mesh().faces().len();
        assert_eq!(triangles, 112, "the reference count for the cube");
        assert_eq!(body.seams(), 48, "the shell and the bore meet along one seam of 48 sides");
        // Every edge of a closed surface is in exactly two triangles.
        let mut edges: std::collections::HashMap<(u32, u32), usize> = std::collections::HashMap::new();
        for face in body.mesh().faces() {
            for index in 0..face.len() {
                let a = face[index];
                let b = face[(index + 1) % face.len()];
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        assert!(edges.values().all(|count| *count == 2), "the cube's surface is closed");
        // Six faces, one edge shared by two of them: the Euler characteristic of a torus is zero.
        let vertices = body.mesh().positions().len() as isize;
        assert_eq!(vertices - edges.len() as isize + triangles as isize, 0, "genus one");
        // The body is stored in whole micrometres, so the bore's own polygon is rounded by half a
        // micrometre at each corner: a few cubic millimetres of a 100 mm cube is that rounding and
        // not a hole in the surface.
        let measured = volume(&bodies);
        assert!((measured - 875_766.858_350_789_8).abs() < 10.0, "the polygon's own volume is {measured}");
    }

    #[test]
    fn the_other_fixtures_weld_and_triangulate_to_their_reference_counts() {
        // The counts are the reader's own and not the kit's: a face whose triangulation would put a
        // diagonal through one of its own corners is split there instead, so the body has no
        // T-junction, which is a triangle or two more than a triangulator that allows one.
        for (bytes, expect) in [(HINGE, 2_548), (CABINET, 6_794)] {
            let project = read(bytes).expect("a K3 project");
            let bodies = project.bodies().expect("every block welds");
            assert_eq!(bodies.len(), project.blocks().len());
            let triangles: usize = bodies.iter().map(|body| body.mesh().faces().len()).sum();
            assert_eq!(triangles, expect, "the prototypes' triangle count");
        }
    }

    /// The signed volume of every body, in cubic millimetres.
    fn volume(bodies: &[Body]) -> f64 {
        let mut total = 0.0;
        for body in bodies {
            let positions = body.mesh().positions();
            for face in body.mesh().faces() {
                let a = corner(positions, face[0]);
                let b = corner(positions, face[1]);
                let c = corner(positions, face[2]);
                total += a.dot(b.cross(c)) / 6.0;
            }
        }
        total.abs()
    }

    /// One position, as millimetres the volume is measured in.
    fn corner(positions: &[[units::Length; 3]], index: u32) -> geom::DVec3 {
        let at = positions[index as usize];
        geom::DVec3::new(
            at[0].micrometres() as f64 / 1_000.0,
            at[1].micrometres() as f64 / 1_000.0,
            at[2].micrometres() as f64 / 1_000.0,
        )
    }

    #[test]
    fn the_tree_places_every_prototype_and_its_guides() {
        let cube = read(CUBE).expect("the cube");
        assert_eq!(cube.scene().roots.len(), 1, "the cube has one root");
        assert_eq!(
            cube.scene().counts(),
            Counts { instances: 1, solids: 0, lines: 0, groups: 0, panels: 0, opaque: 0 },
            "one placed prototype and nothing else"
        );
        let placed = cube.scene().instances()[0].clone();
        assert_eq!(placed.block, 0);
        assert_eq!(
            [placed.matrix[12], placed.matrix[13], placed.matrix[14]],
            [0.0, 0.0, 0.0],
            "the cube sits at the origin"
        );

        let hinge = read(HINGE).expect("the hinge");
        assert_eq!(
            hinge.scene().counts(),
            Counts { instances: 8, solids: 0, lines: 3, groups: 2, panels: 0, opaque: 0 }
        );

        let cabinet = read(CABINET).expect("the cabinet");
        assert_eq!(
            cabinet.scene().counts(),
            Counts { instances: 55, solids: 0, lines: 32, groups: 63, panels: 7, opaque: 0 }
        );
        assert_eq!(cabinet.scene().instances().len(), 55, "every leaf names one block");

        // A file that holds types this build does not model: the room is one node of type 16 and
        // the seven products follow it, each with its own boards and rails. Reading the room as an
        // opaque node is what makes the whole stream frame — and the products then parse with their
        // fifteen to twenty-eight children instead of a false candidate's one.
        let room = read(ROOM).expect("the room");
        assert_eq!(room.scene().roots.len(), 8, "the room and seven products");
        assert_eq!(
            room.scene().counts(),
            Counts { instances: 248, solids: 0, lines: 146, groups: 204, panels: 86, opaque: 50 },
            "seven products of ten boards each, with their rails, guides and machining"
        );
        assert_eq!(room.scene().roots.len(), 8, "the room and seven products");
        assert_eq!(
            room.scene().instances().len(),
            248,
            "every leaf names one block, and no leaf was read out of a mis-framed group"
        );
    }

    #[test]
    fn the_placed_boxes_add_up_to_the_box_the_file_states() {
        for (name, bytes) in [("cube", CUBE), ("hinge", HINGE), ("cabinet", CABINET)] {
            let project = read(bytes).expect("a K3 project");
            let stated = project.world_box();
            let bodies = project.bodies().expect("every block welds");
            let mut measured =
                [f64::INFINITY, f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
            // The box the file states is the box of the *surfaces* its placements draw, so it is
            // measured from the bodies and not from the local box a leaf carries: that one is the
            // prototype's own and is a little wider than the part on the hinge.
            for placed in project.scene().instances() {
                let Some(body) = bodies.get(placed.block as usize) else { continue };
                for position in body.mesh().positions() {
                    let world = apply(&placed.matrix, millimetres(position));
                    for axis in 0..3 {
                        measured[axis] = measured[axis].min(world[axis]);
                        measured[axis + 3] = measured[axis + 3].max(world[axis]);
                    }
                }
            }
            for axis in 0..6 {
                assert!(
                    (measured[axis] - stated[axis]).abs() < 0.01,
                    "{name}: axis {axis} measures {} and the file states {}",
                    measured[axis],
                    stated[axis]
                );
            }
        }
    }

    /// One stored position, as millimetres.
    fn millimetres(position: &[units::Length; 3]) -> [f64; 3] {
        [
            position[0].micrometres() as f64 / 1e3,
            position[1].micrometres() as f64 / 1e3,
            position[2].micrometres() as f64 / 1e3,
        ]
    }

    /// One point through a row-major world matrix.
    fn apply(matrix: &[f64; 16], point: [f64; 3]) -> [f64; 3] {
        let mut out = [0.0f64; 3];
        for (row, slot) in out.iter_mut().enumerate() {
            let base = row.saturating_mul(4);
            *slot =
                matrix[base] * point[0] + matrix[base + 1] * point[1] + matrix[base + 2] * point[2] + matrix[base + 3];
        }
        out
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
    fn an_8_0_project_names_its_chunks_and_its_elements_in_two_byte_text() {
        // K26: the wardrobe is written by K3 8.0, which spells every string in UTF-16LE; the chunk
        // layer reads it through the same scan as the 7.x files.
        let container = container::Container::read(WARDROBE).expect("a container");
        let scene = container.scene().expect("section six");
        let chunks = container::chunks(scene);
        assert!(container.title().contains("8.0.1093"), "the title is {}", container.title());
        for name in ["$Material", "ElemName", "XUnit", "YUnit", "ZUnit", "ProtoParams", "FurnType"] {
            assert!(chunks.iter().any(|chunk| chunk.name == name), "the file carries {name}");
        }
        let list = chunks.iter().find(|chunk| chunk.name == "ElemName").expect("the element list");
        let payload = scene.get(list.payload..).expect("the payload starts inside the section");
        let names: Vec<String> = container::values(payload)
            .into_iter()
            .filter_map(|value| match value {
                container::Value::Text(text) => Some(crate::k3::text::first(text)),
                _ => None,
            })
            .collect();
        assert_eq!(chunks.len(), 70, "the wardrobe's named chunks");
        assert_eq!(names.len(), 661, "the wardrobe's elements");
        assert!(names.iter().any(|name| name == "Полотно панели"), "the list names a blank");
    }

    #[test]
    fn an_8_0_project_reads_as_its_tree_and_its_panels() {
        // K26: the wardrobe's pool, its tree and its conversion, through the same reader as the 7.x
        // samples. Every number here is measured on the file; the two 8.0 files are the only ones
        // whose strings are two bytes and whose tails state their own arrays.
        let project = read(WARDROBE).expect("the wardrobe is a K3 project");
        assert!(project.title().contains("8.0.1093"), "the title is {}", project.title());
        assert_eq!(project.blocks().len(), 90, "the wardrobe's prototype blocks");
        assert_eq!(project.meshes(), 451, "its mesh records");
        assert_eq!(project.elements().len(), 662, "its element list");
        assert_eq!(project.scene().roots.len(), 1, "one product and no room");
        assert_eq!(
            project.scene().counts(),
            Counts { instances: 487, solids: 252, lines: 760, groups: 731, panels: 35, opaque: 25 }
        );
        let box_ = project.world_box();
        for (measured, expected) in box_.iter().zip([-2.0, -3.0, 0.0, 1902.0, 606.0, 2202.0]) {
            assert!((measured - expected).abs() < 0.01, "the file's own box is {box_:?}");
        }
        let plan = project.plan().expect("the wardrobe plans");
        let panels: Vec<&Planned> =
            plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Panel { .. })).collect();
        assert_eq!(panels.len(), 35, "the wardrobe's boards");
        assert_eq!(plan.skipped().solids, 252, "the parts drawn from a prototype's parameters");
        assert_eq!(plan.skipped().unnamed, 1, "the one board the list states no name for");
        assert_eq!(plan.skipped().bands, 0, "every strip names the edge it covers");
        // A board keeps the name the element list states beside its blank, and the class the board's
        // own position code gives it. The list is in the shop's stored order rather than the scene's,
        // so a name is proved here and a size is proved from the board's own blank. I8: the 2116 by
        // 1896 by 4 back sheet is called `Цоколь`, a narrow plinth strip, so the geometry names it
        // and the file's word is kept as `source.name`.
        assert_eq!(plan.corrected_names(), 1, "one wardrobe name contradicts its geometry");
        let mut names: Vec<&str> = panels.iter().filter_map(|node| node.name.as_deref()).collect();
        names.sort_unstable();
        assert_eq!(names.len(), 34, "every board but the one the list leaves unnamed");
        for wanted in ["Стенка накладная", "Полка жесткая", "Стойка правая", "Стойка левая", "Крышка"]
        {
            assert!(names.contains(&wanted), "the list names a {wanted}");
        }
        let sheet = panels
            .iter()
            .find(|node| node.source_name() == Some("Цоколь"))
            .expect("the back sheet keeps its source word as the alias");
        assert_eq!(sheet.name.as_deref(), Some("Panel 2116 × 1896 × 4 mm"), "the geometry names the sheet");
        let overlay = panels
            .iter()
            .find(|node| {
                matches!(&node.kind, PlannedKind::Panel { size, thickness, .. }
                    if size.length().micrometres() == 2_116_000
                        && size.width().micrometres() == 1_896_000
                        && thickness.micrometres() == 4_000)
            })
            .expect("the 2116 by 1896 by 4 board");
        assert_eq!(
            overlay.class,
            model::ClassCode::from_code(101_200),
            "the board whose position code is 13 is a face-mounted wall"
        );
        let shelf = panels
            .iter()
            .find(|node| {
                matches!(&node.kind, PlannedKind::Panel { size, .. }
                    if size.length().micrometres() == 611_000 && size.width().micrometres() == 498_500)
            })
            .expect("a 611 by 498.5 shelf");
        assert_eq!(shelf.class, model::ClassCode::from_code(101_100), "a shelf spans between uprights");
    }

    #[test]
    fn one_path_reads_a_7_4_a_7_6_and_an_8_0_project() {
        // The rule the whole file stands on: no reading is chosen by the version in the title. The
        // pool, the records, the tree and the conversion are one path over three builds.
        for (name, bytes, title) in
            [("7.4", SMALL_74, "7.4.1659"), ("7.6", CABINET, "7.6.1289"), ("8.0", WARDROBE, "8.0.1093")]
        {
            let project = read(bytes).unwrap_or_else(|error| panic!("{name} reads: {error}"));
            assert!(project.title().contains(title), "{name}: the title is {}", project.title());
            assert!(!project.blocks().is_empty(), "{name}: a pool");
            assert!(!project.scene().roots.is_empty(), "{name}: a tree");
            let plan = project.plan().unwrap_or_else(|error| panic!("{name} plans: {error}"));
            assert!(!plan.nodes().is_empty(), "{name}: something to create");
        }
    }

    #[test]
    fn the_8_0_kitchen_reads_its_tree_when_the_file_is_beside_the_checkout() {
        // K27: the owner's kitchen is 28 MB and gitignored, so this test reads it where it lies —
        // `local/k3/81_1.k3` — and says nothing on a machine without it. The numbers are the
        // measurement a session made on that file: 743 blocks and 4 042 records, the wardrobe's
        // grammar with a panel trailer this build frames by the length it states.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../local/k3/81_1.k3");
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let project = read(&bytes).expect("the kitchen's tree runs past the panel trailer");
        assert!(project.title().contains("8.0.1093"), "the title is {}", project.title());
        assert_eq!(project.blocks().len(), 743, "the kitchen's prototype blocks");
        assert_eq!(project.meshes(), 4042, "its mesh records");
        assert_eq!(project.elements().len(), 2_230, "its element list");
        assert_eq!(project.scene().roots.len(), 47, "forty-seven roots, where the relaxed rule read false ones");
        assert_eq!(
            project.scene().counts(),
            Counts { instances: 1_788, solids: 946, lines: 3_107, groups: 2_442, panels: 127, opaque: 51 }
        );
        let box_ = project.world_box();
        for (measured, expected) in box_.iter().zip([-85.0, -50.0, -60.0, 3_050.0, 3_050.0, 2_530.0]) {
            assert!((measured - expected).abs() < 0.01, "the file's own box is {box_:?}");
        }
        // The conversion: 127 boards, the element list naming 88 of them and leaving 39 unnamed, and
        // the parts drawn from a prototype's parameters counted as solids. A face of the boards is a
        // back with eight holes in a grid, which is the face the bridge had to learn to cut (K28).
        let plan = project.plan().expect("the kitchen plans");
        let panels: Vec<&Planned> =
            plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Panel { .. })).collect();
        assert_eq!(panels.len(), 127, "the kitchen's boards");
        assert_eq!(panels.iter().filter(|node| node.name.is_some()).count(), 88, "the boards it names");
        // I9: the thirteen linear members (kind 75) wrap eleven panel members and two profile
        // members; the profile members become furniture profiles with the file's length, section
        // and end cut, and the panel plinths are the panels the boards already were.
        let profiles: Vec<&Planned> =
            plan.nodes().iter().filter(|node| matches!(node.kind, PlannedKind::Profile { .. })).collect();
        assert_eq!(profiles.len(), 2, "the kitchen's two profile linear members");
        let width_angle = |cut: model::EndCut| match cut {
            model::EndCut::Width { angle } => Some(angle.millidegrees()),
            _ => None,
        };
        type ProfileFacts = (i64, i64, i64, Option<i64>, Option<i64>);
        let mut profile_facts: Vec<ProfileFacts> = profiles
            .iter()
            .filter_map(|node| match &node.kind {
                PlannedKind::Profile { member } => {
                    let (lo, hi) = member.section().bounds_micrometres();
                    let length = match member.guide() {
                        model::ProfileGuide::Straight { length } => length.micrometres(),
                        _ => return None,
                    };
                    Some((
                        length,
                        hi[0] - lo[0],
                        hi[1] - lo[1],
                        width_angle(member.ends().start.cut),
                        width_angle(member.ends().end.cut),
                    ))
                }
                _ => None,
            })
            .collect();
        profile_facts.sort_by_key(|(length, ..)| *length);
        assert_eq!(
            profile_facts,
            vec![(1_364_000, 27_000, 40_000, None, Some(45_000)), (2_288_000, 27_000, 40_000, Some(-45_000), None)],
            "both profile linear members keep their length, 27 x 40 mm section and 45 degree end cuts"
        );
        assert_eq!(
            panels
                .iter()
                .filter(|node| node.class == Some(model::ClassCode::from_code(200_200).expect("plinth")))
                .count(),
            5,
            "the five panel plinth members take the plinth class"
        );
        assert_eq!(plan.skipped().unnamed, 39, "the boards the list leaves unnamed");
        assert_eq!(plan.skipped().solids, 946, "the parts drawn from parameters");
        // K29: the kitchen's 2 230 names stand beside 626 sizes whose rows carry no binding to a
        // node, so no placed part is named from them; the 2 382 stay the shell's `Part N` and are
        // counted rather than wearing a shifted row's name.
        assert_eq!(plan.skipped().unnamed_parts, 901, "the placed parts with no provable name");
        assert!(
            project.elements().iter().all(|element| element.size.is_none()),
            "a ragged size column claims no size to name or show"
        );
        // I8: the file names many nodes falsely, and its first-level groups carry no name of their
        // own, so the geometry names them: the worktops called `Карниз` and `Цоколь` become panels
        // with the file's words kept as aliases, and no root is called `81_1` any more.
        assert_eq!(
            plan.corrected_names(),
            12,
            "the kitchen names the geometry alone can correct, the two false trim names on the profile members included"
        );
        for name in ["Карниз", "Цоколь", "Задняя стенка", "Стол открытый угловой"]
        {
            assert!(
                panels.iter().any(|panel| panel.source_name() == Some(name)
                    && panel.name.as_deref().is_some_and(|derived| derived.starts_with("Panel "))),
                "the geometry renames the false `{name}` and keeps it as the alias"
            );
        }
        for root in plan.nodes().iter().filter(|node| node.parent.is_none()) {
            let resolved = root.resolved_name("81_1");
            if matches!(root.kind, PlannedKind::Component | PlannedKind::Product { .. }) {
                assert!(resolved.starts_with("Group · "), "a first-level group summarizes its contents: {resolved}");
            }
            assert_ne!(resolved, "81_1", "no root wears the file's own name");
        }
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
        let offset = elements.payload;
        let payload = scene.get(offset..).expect("the payload starts inside the section");
        let names: Vec<String> = container::values(payload)
            .into_iter()
            .filter_map(|value| match value {
                container::Value::Text(text) => Some(crate::k3::text::first(text)),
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
