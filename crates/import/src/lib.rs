//! Reading another program's triangle model as meshes the document can own.
//!
//! A supplier ships a hinge as a triangle model, and nothing else in the tree can turn one into a
//! document object; this crate is that one reader. It bakes what it read into [`model::Mesh`] — the
//! document's own polygon payload — and normalises the two things a file cannot state for itself:
//!
//! - **units.** An STL carries none, and the workshop convention for one is millimetres; a binary
//!   glTF is metres by specification. Both become the document's integer micrometres here, once, so
//!   no caller ever multiplies a vertex by a thousand, and a hinge is a hinge at its real size.
//! - **the up axis.** Z3L is Z-up and glTF is Y-up, so a glTF point is turned once from
//!   `(x, y, z)` to `(x, -z, y)`. That keeps the model's own handedness and leaves its front
//!   facing `+Y`, so an imported hinge stands the way the sheet it is screwed to does.
//!
//! Nothing here writes a file, opens a document or knows a path: the shell reads the bytes and
//! hands them over, so a hostile model is an [`ImportError`] sentence rather than a panic, an
//! out-of-bounds read or an allocation the file did not pay for. The crate sits beside `export` in
//! the layer map: it depends on the model and never on a document, a kernel or a window.
//!
//! What a file cannot be turned into is refused and named: a model that is neither an STL nor a
//! binary glTF, a triangle whose coordinate the document cannot hold, a glTF that draws lines or
//! points instead of triangles, and a buffer the file keeps outside itself.
//!
//! Beside the mesh formats sit the two containers a workshop's other programs write, each with its
//! own entry point and its own kind: [`k3`] reads a K3-Mebel project and [`basis`] frames a
//! Basis-Mebelshchik document. Neither is a [`Format`] — a container is not a triangle list, and
//! neither reader bakes a mesh the way [`read`] does.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use model::Mesh;

pub mod basis;
mod error;
mod glb;
pub mod k3;
pub mod plan;
mod scale;
mod stl;
mod weld;

pub use error::ImportError;
pub use weld::Welded;

/// The tolerance a workspace welds an imported body's corners with, in micrometres.
///
/// One micrometre is the document's own resolution: a corner the file put out by less than that is
/// the same corner at the size a panel is built to, and joining it costs nothing. A shop whose
/// supplier's exporter rounds harder raises the number; a shop that wants the file exactly as
/// written sets it to zero.
pub const DEFAULT_WELD: units::Length = units::Length::from_micrometres(1);

/// How a reader treats the corners of the file it is given.
///
/// The one number here is the workspace's, not the document's: how far out a supplier's file may be
/// is a property of the shop that buys from them, so it never reaches the scene file (ADR 0264).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportOptions {
    weld: units::Length,
}

impl ImportOptions {
    /// Options that weld corners `weld` micrometres apart or closer.
    pub const fn new(weld: units::Length) -> Self {
        Self { weld }
    }

    /// The tolerance this reader welds with.
    pub const fn weld(self) -> units::Length {
        self.weld
    }
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self { weld: DEFAULT_WELD }
    }
}

/// The largest model this build reads, so a hostile or mistaken file cannot fill memory.
///
/// Sixty-four mebibytes is a very detailed triangle model and a hundred times a supplier's hinge;
/// a file past it is refused before a byte of it is parsed.
pub const MAX_MODEL_BYTES: usize = 64 << 20;

/// The most objects one file may turn into, so a scene stays a scene.
pub const MAX_IMPORTED_MESHES: usize = 64;

/// The file extensions an importable model carries, without the dot.
///
/// A shell filters its file manager by these; the order is the one the dialog lists them in.
pub const EXTENSIONS: &[&str] = &["stl", "glb"];

/// The two model kinds this build reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// A triangle model: an ASCII or a binary STL, both in millimetres.
    Stl,
    /// A binary glTF (`.glb`): JSON and its buffer in one file, in metres and Y-up.
    Glb,
}

impl Format {
    /// The kind the bytes begin as, or `None` when they are neither one.
    pub fn of_bytes(bytes: &[u8]) -> Option<Self> {
        if glb::starts(bytes) {
            return Some(Self::Glb);
        }
        // An ASCII STL begins with `solid`, but so does the eighty-byte header of many binary
        // ones, so the binary test is made first and the word only decides the fallback.
        if stl::starts(bytes) {
            return Some(Self::Stl);
        }
        None
    }
}

/// One model file, read: the meshes it holds and the names it gave them.
#[derive(Clone, Debug)]
pub struct Imported {
    meshes: Vec<ImportedMesh>,
}

impl Imported {
    /// The meshes, in the order the file draws them.
    pub fn meshes(&self) -> &[ImportedMesh] {
        &self.meshes
    }

    /// How many corners the weld joined across the whole file.
    pub fn welded(&self) -> usize {
        self.meshes.iter().map(|mesh| mesh.welded().joined()).sum()
    }

    /// The meshes, taken out.
    pub fn into_meshes(self) -> Vec<ImportedMesh> {
        self.meshes
    }

    /// The number of objects one file turned into.
    pub fn len(&self) -> usize {
        self.meshes.len()
    }

    /// Whether the file held no geometry at all.
    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty()
    }
}

/// One mesh of a file: its payload and the name the file gave it, when it gave one.
///
/// A name is the file's own — an STL has none, a glTF names its nodes and meshes — so the shell
/// falls back to the file's name where this is `None` and never has to invent a number.
#[derive(Clone, Debug)]
pub struct ImportedMesh {
    name: Option<String>,
    mesh: Mesh,
    welded: Welded,
}

impl ImportedMesh {
    pub(crate) fn new(name: Option<String>, mesh: Mesh) -> Self {
        Self { name, mesh, welded: Welded::default() }
    }

    /// A mesh the reader welded, with what the weld joined.
    pub(crate) fn with_weld(name: Option<String>, mesh: Mesh, welded: Welded) -> Self {
        Self { name, mesh, welded }
    }

    /// The name and the payload, taken out.
    pub(crate) fn into_parts(self) -> (Option<String>, Mesh) {
        (self.name, self.mesh)
    }

    /// The name the file gave this mesh, when it gave one.
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// The baked payload, in the document's micrometres and its Z-up frame.
    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }

    /// What the weld joined in this mesh's corners.
    pub const fn welded(&self) -> Welded {
        self.welded
    }

    /// The payload, taken out.
    pub fn into_mesh(self) -> Mesh {
        self.mesh
    }
}

/// Reads a model file: an ASCII or binary STL, or a binary glTF.
///
/// The kind is decided by the bytes and not by a name, so a person who typed the wrong extension
/// still reads the file they meant. Every limit is checked before memory is asked for, and the
/// answer is refused — never truncated — when the file asks for more than the document holds.
pub fn read(bytes: &[u8]) -> Result<Imported, ImportError> {
    read_with(bytes, &ImportOptions::default())
}

/// Reads a model file as the workspace's options say, welding its corners.
pub fn read_with(bytes: &[u8], options: &ImportOptions) -> Result<Imported, ImportError> {
    if bytes.len() > MAX_MODEL_BYTES {
        return Err(ImportError::TooLarge { bytes: bytes.len(), max: MAX_MODEL_BYTES });
    }
    let meshes = match Format::of_bytes(bytes) {
        Some(Format::Stl) => vec![stl::read(bytes)?],
        Some(Format::Glb) => glb::read(bytes)?,
        None => return Err(ImportError::Unrecognised),
    };
    if meshes.is_empty() {
        return Err(ImportError::Empty);
    }
    if meshes.len() > MAX_IMPORTED_MESHES {
        return Err(ImportError::TooManyMeshes { count: meshes.len(), max: MAX_IMPORTED_MESHES });
    }
    // The weld is the reader's last act, so it answers for both formats at one place and the mesh
    // the shell stores is the closed surface a boolean can take (ADR 0264).
    let mut welded = Vec::with_capacity(meshes.len());
    for mesh in meshes {
        let (name, payload) = mesh.into_parts();
        let (payload, joined) = weld::weld(payload, options.weld())?;
        welded.push(ImportedMesh::with_weld(name, payload, joined));
    }
    Ok(Imported { meshes: welded })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_kind_of_a_model_is_decided_by_its_bytes_and_not_by_a_name() {
        // A person who saved a hinge as `hinge.txt` still imports a hinge: the three spellings are
        // told apart by what the file holds, and a file that holds none of them is refused.
        let mut binary = vec![0u8; 80];
        binary.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(Format::of_bytes(&binary), Some(Format::Stl), "an empty table is still a table");
        assert_eq!(Format::of_bytes(b"solid hinge\nendsolid hinge\n"), Some(Format::Stl));
        assert_eq!(Format::of_bytes(b"glTF\x02\0\0\0"), Some(Format::Glb));
        assert_eq!(Format::of_bytes(b"%PDF-1.7\n"), None);
        assert_eq!(read(b"%PDF-1.7\n").expect_err("not a model"), ImportError::Unrecognised);
    }

    #[test]
    fn the_extensions_are_the_two_kinds_a_file_manager_filters_by() {
        assert_eq!(EXTENSIONS, &["stl", "glb"]);
    }
}
