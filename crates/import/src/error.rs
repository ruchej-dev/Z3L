//! The one reason a model file is refused, and the sentence a person reads.

use model::MeshError;
use thiserror::Error;

/// A model file this build could not turn into meshes.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum ImportError {
    /// The file is larger than this build reads.
    #[error("the model is {bytes} bytes, the limit is {max}")]
    TooLarge {
        /// The size of the file.
        bytes: usize,
        /// The largest file this build reads.
        max: usize,
    },
    /// The bytes are neither an STL nor a binary glTF.
    #[error("the file is neither an STL nor a binary glTF model")]
    Unrecognised,
    /// The file holds no triangle at all.
    #[error("the model holds no triangle")]
    Empty,
    /// The file holds more objects than an import makes.
    #[error("the model holds {count} objects, the limit is {max}")]
    TooManyMeshes {
        /// The number of objects the file asked for.
        count: usize,
        /// The most objects one import makes.
        max: usize,
    },
    /// A binary STL promises a triangle count its own length does not hold.
    #[error("the STL promises {expected} bytes for {triangles} triangles, and is {found} bytes")]
    StlLength {
        /// The number of triangles the header promises.
        triangles: usize,
        /// The length those triangles need.
        expected: usize,
        /// The length the file has.
        found: usize,
    },
    /// An ASCII STL is not shaped the way the format says.
    #[error("the STL is not shaped as an STL: line {line} holds `{found}`")]
    StlSyntax {
        /// The line the reader stopped at.
        line: usize,
        /// What it found there.
        found: String,
    },
    /// A coordinate is not a number the document can hold.
    #[error("a vertex stands at {value} micrometres, and a model may hold {max}")]
    Coordinate {
        /// The coordinate the file asked for.
        value: f64,
        /// The largest magnitude the document holds.
        max: i64,
    },
    /// A glTF is not shaped the way its own format says.
    #[error("the glTF is malformed: {reason}")]
    Gltf {
        /// What is wrong with it.
        reason: String,
    },
    /// A glTF names a buffer the file does not carry.
    #[error("the glTF keeps its geometry in `{uri}`, beside the model instead of inside it")]
    ExternalBuffer {
        /// The address the glTF named.
        uri: String,
    },
    /// A glTF draws something other than triangles.
    #[error("the glTF draws {mode}, and only triangles become a body")]
    NotTriangles {
        /// The primitive mode it draws, as the format names it.
        mode: &'static str,
    },
    /// A glTF stores its numbers in a form this build does not read.
    #[error("the glTF stores {what} as {found}, and this build reads {expected}")]
    Component {
        /// What the accessor holds: a position or an index.
        what: &'static str,
        /// The type the file used.
        found: String,
        /// The type this build reads.
        expected: &'static str,
    },
    /// The payload the reader built is not a mesh the document accepts.
    #[error("{0}")]
    Mesh(#[from] MeshError),
    /// A Basis-Mebelshchik document is not shaped the way its own container says.
    ///
    /// The offset is the byte inside the block's body the reader stopped at — or, when the block
    /// itself could not be framed, the byte inside the file; a compressed block's body is not the
    /// file as written, so its offsets count the decompressed bytes. The reason is a sentence,
    /// because a bare number tells a person nothing.
    #[error("the Basis document is malformed in block {block} at byte {offset}: {reason}")]
    Basis {
        /// The block the reader stopped in; a container-level refusal is block 0.
        block: usize,
        /// Where the reader stopped.
        offset: usize,
        /// What it found there.
        reason: String,
    },
    /// A K3 project is not shaped the way its own grammar says.
    ///
    /// The offset is the byte the reader stopped at, so the refusal can be looked at rather than
    /// argued with; the reason is a sentence, because a bare number tells a person nothing.
    #[error("the K3 project is malformed at byte {offset}: {reason}")]
    K3 {
        /// Where the reader stopped.
        offset: usize,
        /// What it found there.
        reason: String,
    },
}
