//! A Basis-Mebelshchik document: the container, the typed tree, the header and the document.
//!
//! Basis-Mebelshchik writes three documents a workshop's import needs — a product model (`.b3d`), a
//! hardware document (`.f3d`) and a hardware fragment (`.fr3d`) — and all three are one container: the
//! magic `BZ85`, then blocks of a name dictionary and a typed field tree, compressed or not. The
//! grammar is written down in `docs/domain/basis-file.md`, measured on the owner's collection, which is
//! why the samples are never checked in: a paid library item is not ours to ship.
//!
//! This module is the reader everything else composes. What it frames is the file, not its meaning:
//!
//! - **the container**, its markers and both compressions, including the bytes some documents leave
//!   after a zlib stream, which are kept and reported rather than dropped;
//! - **the name dictionary and the typed tree**, with every count and length checked against the
//!   block before it is used and every field type that is not one of the nine refused by name;
//! - **the header**, the article and the document type it states, and **the document skeleton**: the
//!   version numbers, the component list, the model, its parameters and the camera, with the program's
//!   undo history taken out because it is not document data.
//!
//! The document type is read from the header's `FileType` and never from an extension: the file
//! manager's name is a hint, and a fragment saved as `.b3d` is read as a fragment. Detection is
//! [`starts`], the magic alone, so a shell can tell the three kinds from the mesh formats [`crate::read`]
//! bakes — the same way [`crate::k3`] sits beside them rather than inside [`crate::Format`].
//!
//! What a reader may not do here: guess. An object type, a field type, a document type or a part this
//! module does not frame is a refusal naming the block and the byte, never a value invented to keep
//! going (§4.4, §4.5).

mod container;
mod contour;
mod cut;
mod document;
mod header;
mod mesh;
mod node;
mod outline;
mod reader;
mod revolve;
mod scene;

#[cfg(test)]
mod fixtures;

pub use document::{Document, Version};
pub use header::Header;
pub use node::{Node, Value};

use crate::error::ImportError;

/// The four bytes every Basis document begins with.
pub const MAGIC: &[u8] = b"BZ85";

/// The extensions the three document kinds carry, without the dot.
///
/// A shell filters its file manager by these; the order is the one the document types are listed in.
pub const EXTENSIONS: &[&str] = &["b3d", "f3d", "fr3d"];

/// What kind of document a Basis file is, as its header's `FileType` states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// A product model: the three-dimensional image of a product (`.b3d`).
    Model,
    /// A hardware document: the fittings and fasteners a product is assembled with (`.f3d`).
    Hardware,
    /// A hardware fragment: objects with a base point, as a library ships them (`.fr3d`).
    Fragment,
}

impl Kind {
    /// The kind a `FileType` number states, or `None` when it is no kind this reader frames.
    pub const fn of(file_type: i32) -> Option<Self> {
        match file_type {
            1 => Some(Self::Model),
            2 => Some(Self::Hardware),
            3 => Some(Self::Fragment),
            _ => None,
        }
    }

    /// The `FileType` number the program writes for this kind.
    pub const fn file_type(self) -> i32 {
        match self {
            Self::Model => 1,
            Self::Hardware => 2,
            Self::Fragment => 3,
        }
    }

    /// The extension a shell lists this kind by, without the dot.
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Model => "b3d",
            Self::Hardware => "f3d",
            Self::Fragment => "fr3d",
        }
    }
}

/// Whether the bytes begin like a Basis document, for a shell that has to tell the file kinds apart.
pub fn starts(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Reads a Basis-Mebelshchik document: its container, its header and its document skeleton.
///
/// The kind comes from the file's own header. A file this reader cannot frame is one
/// [`ImportError`] naming the block and the byte, never a document with a part quietly missing.
pub fn read(bytes: &[u8]) -> Result<Document, ImportError> {
    if bytes.len() > crate::MAX_MODEL_BYTES {
        return Err(ImportError::TooLarge { bytes: bytes.len(), max: crate::MAX_MODEL_BYTES });
    }
    let blocks = container::blocks(bytes)?;
    let count = blocks.len();
    let mut header = None;
    let mut document = None;
    let mut tail = Vec::new();
    for (index, block) in blocks.into_iter().enumerate() {
        tail.extend_from_slice(&block.tail);
        for root in block.roots {
            match root.name() {
                "Header" if header.is_none() => header = Some((root, index)),
                "Document" if document.is_none() => document = Some((root, index)),
                _ => {}
            }
        }
    }
    let (header, header_block) =
        header.ok_or_else(|| malformed(0, 0, "the file holds no Header root, and one states the document type"))?;
    let at = header.at();
    let (document, document_block) = document
        .ok_or_else(|| malformed(header_block, at, "the file holds no Document root, and one holds its parts"))?;
    let header = header::read(header, header_block)?;
    document::read(document, document_block, header, tail, count)
}

/// One reason a Basis document is not shaped the way its own container says.
///
/// The offset is the byte the reader stopped at inside the block's body — or inside the file, when
/// the block itself could not be framed — and the reason is a sentence rather than a bare number.
pub(crate) fn malformed(block: usize, offset: usize, reason: impl Into<String>) -> ImportError {
    ImportError::Basis { block, offset, reason: reason.into() }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::fixtures::*;
    use super::*;

    /// A header block of `file_type`, as the samples write one: raw, and the first block of the file.
    fn header(file_type: i32) -> Vec<u8> {
        header_written_as(file_type, false)
    }

    /// The same header, with the document type written in the byte-wide type when asked.
    fn header_written_as(file_type: i32, narrow: bool) -> Vec<u8> {
        let names =
            ["", "Header", "Version", "Thumbnail", "Article", "Name", "Code", "FurnType", "FileType", "Furniture"];
        let article = object(
            4,
            &[
                text(5, "Навесы + рейка"),
                text(6, "F069"),
                text(7, "Навесы"),
                if narrow { byte(8, u8::try_from(file_type).expect("a small type")) } else { int(8, file_type) },
                flag(9, false),
            ],
        );
        raw(&body(&names, &[object(1, &[int(2, 15), blob(3, b"\x89PNG"), article])]))
    }

    /// A document block, as the samples write one: compressed, and the last block of the file.
    fn document() -> Vec<u8> {
        let names = [
            "",
            "Document",
            "VersionMajor",
            "VersionMinor",
            "FurnList",
            "Model",
            "ModelParams",
            "Camera",
            "Undo",
            "Name",
            "Old",
        ];
        let undo = object(8, &[blob(10, b"\x01\x00\x00\xff")]);
        zlib(&body(
            &names,
            &[object(
                1,
                &[
                    int(2, 23),
                    int(3, 15),
                    object(4, &[text(9, "F1841037235")]),
                    object(5, &[text(9, "Шкаф")]),
                    object(6, &[]),
                    object(7, &[]),
                    undo,
                ],
            )],
        ))
    }

    /// A file of the two blocks with `tail` bytes after the last stream.
    fn sample(file_type: i32, tail: usize) -> Vec<u8> {
        let mut document = document();
        document.extend_from_slice(&vec![0xaa; tail]);
        file(&[header(file_type), document])
    }

    #[test]
    fn a_model_a_hardware_document_and_a_fragment_each_frame_with_their_header_and_parts() {
        for (file_type, kind) in [(1, Kind::Model), (2, Kind::Hardware), (3, Kind::Fragment)] {
            let document = read(&sample(file_type, 0)).expect("a frameable document");
            assert_eq!(document.kind(), Some(kind));
            assert_eq!(document.file_type(), Some(file_type));
            assert_eq!(kind.file_type(), file_type);
            assert_eq!(document.blocks(), 2);

            let header = document.header();
            assert_eq!(header.version(), Some(15));
            assert_eq!(header.name(), "Навесы + рейка");
            assert_eq!(header.code(), Some("F069"));
            assert_eq!(header.furn_type(), Some("Навесы"));
            assert_eq!(header.thumbnail(), Some(&b"\x89PNG"[..]));

            assert_eq!(document.version().major(), 23);
            assert_eq!(document.version().minor(), 15);
            assert_eq!(document.version().to_string(), "23.15");
            let parts: Vec<&str> = document.parts().iter().map(Node::name).collect();
            assert_eq!(parts, ["VersionMajor", "VersionMinor", "FurnList", "Model", "ModelParams", "Camera"]);
            assert!(document.furn_list().is_some(), "the component list is a part of its own");
            assert!(document.model_params().is_some());
            assert!(document.camera().is_some());
            assert_eq!(document.model().and_then(|model| model.text("Name")), Some("Шкаф"));
        }
    }

    #[test]
    fn the_document_type_is_the_header_field_and_never_a_name_on_disk() {
        // The reader is handed bytes and no path at all: the same document with a different
        // `FileType` is a different kind, so an extension could not have decided it.
        let model = read(&sample(1, 0)).expect("a model");
        let fragment = read(&sample(3, 0)).expect("a fragment");
        assert_eq!(model.kind(), Some(Kind::Model));
        assert_eq!(fragment.kind(), Some(Kind::Fragment));
        assert_eq!(Kind::Fragment.extension(), "fr3d");
        assert_eq!(EXTENSIONS, &["b3d", "f3d", "fr3d"]);
    }

    #[test]
    fn the_document_type_reads_from_either_integer_width_the_header_writes_it_in() {
        // The program writes a whole number in the narrowest type that holds it: `FileType` is a
        // thirty-two-bit number in most samples and one byte in a document saved by another build.
        for narrow in [false, true] {
            let document = read(&file(&[header_written_as(2, narrow), document()])).expect("a header");
            assert_eq!(document.kind(), Some(Kind::Hardware), "narrow: {narrow}");
            assert_eq!(document.header().version(), Some(15));
        }
    }

    #[test]
    fn a_document_type_this_reader_does_not_name_is_kept_as_the_number_it_states() {
        // The program states a fourth type in 22 of the owner's models and none at all in three, so
        // the reader keeps the number instead of renaming one of them to a kind it knows.
        let fourth = read(&sample(4, 0)).expect("a document of an unclassified type");
        assert_eq!(fourth.kind(), None);
        assert_eq!(fourth.file_type(), Some(4));
        assert!(!fourth.parts().is_empty(), "an unclassified document still frames");

        let unstated = read(&header_without_type()).expect("a document with no stated type");
        assert_eq!(unstated.kind(), None);
        assert_eq!(unstated.file_type(), None);
        assert!(unstated.model().is_some(), "the document behind the header still frames");
    }

    /// A file whose article states no `FileType`, as three of the owner's older hardware documents do.
    fn header_without_type() -> Vec<u8> {
        let names = ["", "Header", "Version", "Thumbnail", "Article", "Name", "ID", "Furniture"];
        let article = object(4, &[text(5, "Полкодержатель, арт 141"), int(6, 5), flag(7, true)]);
        file(&[raw(&body(&names, &[object(1, &[int(2, 8), blob(3, b"\x89PNG"), article])])), document()])
    }

    #[test]
    fn a_file_without_its_header_or_its_document_is_refused_by_name() {
        let orphan = file(&[raw(&body(&[], &[]))]);
        let error = read(&orphan).expect_err("no header");
        assert!(error.to_string().contains("no Header"), "{error}");

        let error = read(&file(&[header(2)])).expect_err("no document");
        assert!(error.to_string().contains("no Document"), "{error}");
    }

    #[test]
    fn a_document_without_its_version_numbers_is_refused_rather_than_defaulted() {
        let block = zlib(&body(&["", "Document", "FurnList"], &[object(1, &[object(2, &[])])]));
        let error = read(&file(&[header(1), block])).expect_err("no version");
        assert!(error.to_string().contains("VersionMajor"), "{error}");
    }

    #[test]
    fn the_bytes_a_zlib_stream_leaves_behind_are_reported_and_kept() {
        let document = read(&sample(1, 64)).expect("a document with a tail");
        assert_eq!(document.tail().len(), 64);
        assert!(document.tail().iter().all(|byte| *byte == 0xaa));
        assert!(read(&sample(1, 0)).expect("no tail").tail().is_empty());
    }

    #[test]
    fn the_undo_history_is_taken_out_and_named() {
        let document = read(&sample(1, 0)).expect("a document");
        assert_eq!(document.stripped(), ["Undo"]);
        assert!(document.part("Undo").is_none(), "an old object is not a part of the document");
        assert!(document.parts().iter().all(|part| part.name() != "Undo"));
    }

    #[test]
    fn a_truncated_block_is_a_refusal_naming_its_block_and_byte() {
        let whole = sample(1, 0);
        // Cut inside the compressed block: the stream never ends, which is the refusal, and the
        // sentence names the block rather than the file so a person knows which body to look at.
        let cut = whole.get(..whole.len().saturating_sub(12)).expect("the file");
        let error = read(cut).expect_err("a truncated block");
        assert!(matches!(error, ImportError::Basis { block: 1, .. }), "{error}");
        assert!(error.to_string().contains("block 1"), "{error}");
    }

    #[test]
    fn the_magic_is_what_tells_a_basis_document_from_another_file() {
        let sample = sample(1, 0);
        assert!(starts(&sample));
        assert!(!starts(b"\xca3Scene"), "a K3 project is not a Basis document");
        assert!(!starts(b"solid hinge\n"));
        assert!(!starts(b"BZ"));
        let error = read(b"solid hinge\n").expect_err("not a Basis document");
        assert!(error.to_string().contains("BZ85"), "{error}");
    }
}
