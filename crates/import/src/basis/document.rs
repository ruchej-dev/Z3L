//! The document block: its version numbers, its parts and the history a reader leaves behind.
//!
//! The document is a tree whose parts are named, not numbered: a component list, the model, the
//! model's parameters and the camera. This reader frames all of them and interprets none of them —
//! the objects in the model become a scene in a later step, and the parts are handed on whole so the
//! step that reads them reads them from the file rather than from a summary of it.
//!
//! The program's undo history is the one part that is **not** document data: it repeats old objects
//! and old blob layouts under live names, so it is taken out of the tree here and named on
//! [`Document::stripped`], which is what keeps a later step from reading a deleted object as a
//! current one (`docs/domain/basis-file.md`).

use crate::basis::node::Node;
use crate::basis::{Header, Kind, malformed};
use crate::error::ImportError;
use std::fmt;

/// The document's own version numbers: the program's major and minor release.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    major: i32,
    minor: i32,
}

impl Version {
    /// The major number.
    pub const fn major(self) -> i32 {
        self.major
    }

    /// The minor number.
    pub const fn minor(self) -> i32 {
        self.minor
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}

/// A Basis document, framed: its header, its version and the parts of its own tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    root: Node,
    header: Header,
    version: Version,
    stripped: Vec<String>,
    tail: Vec<u8>,
    blocks: usize,
    block: usize,
}

impl Document {
    /// What kind of document this is, when its header names one this reader knows.
    pub fn kind(&self) -> Option<Kind> {
        self.header.kind()
    }

    /// The document type number the header states, which a caller that knows more than this reader
    /// can read for itself.
    pub const fn file_type(&self) -> Option<i32> {
        self.header.file_type()
    }

    /// The header: the article, the preview picture and the program's version.
    pub const fn header(&self) -> &Header {
        &self.header
    }

    /// The document's own version numbers, which are not the program's.
    pub const fn version(&self) -> Version {
        self.version
    }

    /// The part of this name, in the words the file writes — `Model`, `FurnList`, `Camera`.
    pub fn part(&self, name: &str) -> Option<&Node> {
        self.root.child(name)
    }

    /// Every part of the document, in the order the file writes them, the undo history left out.
    pub fn parts(&self) -> &[Node] {
        self.root.kids()
    }

    /// The component library: the fittings the model places by their `FastID`.
    pub fn furn_list(&self) -> Option<&Node> {
        self.part("FurnList")
    }

    /// The model: the tree of objects a scene is built from.
    pub fn model(&self) -> Option<&Node> {
        self.part("Model")
    }

    /// The model's parameters.
    pub fn model_params(&self) -> Option<&Node> {
        self.part("ModelParams")
    }

    /// The camera the document was last saved with.
    pub fn camera(&self) -> Option<&Node> {
        self.part("Camera")
    }

    /// The parts the reader took out of the tree because they are not document data.
    ///
    /// The samples state one: `Undo`, the program's whole undo history, which repeats old objects
    /// under live names. Naming it here is how a person learns that the file carried more than the
    /// reader kept.
    pub fn stripped(&self) -> &[String] {
        &self.stripped
    }

    /// The bytes that follow the last zlib stream and that the stream does not frame.
    ///
    /// Fourteen of the owner's 57 samples leave exactly 64 bytes there. They are kept and reported,
    /// never dropped silently: a file that carries more than its container frames is a fact about the
    /// file, not an error in it.
    pub fn tail(&self) -> &[u8] {
        &self.tail
    }

    /// How many blocks the container framed.
    pub const fn blocks(&self) -> usize {
        self.blocks
    }

    /// The block this document was framed in, for a refusal that has to name it.
    pub const fn block(&self) -> usize {
        self.block
    }
}

/// Reads a document block's `Document` root, with its header and what the container left over.
pub(crate) fn read(
    root: Node,
    block: usize,
    header: Header,
    tail: Vec<u8>,
    blocks: usize,
) -> Result<Document, ImportError> {
    let version = version(&root, block)?;
    let at = root.at();
    let name = root.name().to_owned();
    let mut stripped = Vec::new();
    let mut parts = Vec::new();
    for kid in root.into_kids() {
        if kid.name() == "Undo" {
            stripped.push(kid.name().to_owned());
        } else {
            parts.push(kid);
        }
    }
    Ok(Document { root: Node::object(name, at, parts), header, version, stripped, tail, blocks, block })
}

/// The document's own version numbers, which every sample states.
fn version(root: &Node, block: usize) -> Result<Version, ImportError> {
    let major =
        root.int("VersionMajor").ok_or_else(|| malformed(block, root.at(), "the document states no VersionMajor"))?;
    let minor =
        root.int("VersionMinor").ok_or_else(|| malformed(block, root.at(), "the document states no VersionMinor"))?;
    Ok(Version { major, minor })
}
