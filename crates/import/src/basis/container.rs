//! The container: the magic, the block markers, the two compressions and the bytes left after them.
//!
//! A Basis-Mebelshchik document is one magic and a run of blocks. Every block opens with the same
//! four-byte marker and one byte of compression, followed by a body of a name dictionary and a typed
//! field tree; an uncompressed body states no length of its own and ends where the next block's
//! marker stands, so the tree is framed as it is read and the marker is only a boundary at the start
//! of a field, never inside a payload. A compressed body is a zlib stream that runs to the end of the
//! file, and some documents leave a fixed tail after it, which this reader keeps and reports rather
//! than drops (measured: 64 bytes, in fourteen of the 57 samples; a third-party reader of the same
//! files trims exactly 64 bytes from every compressed block, which is what the tail is).

use flate2::{Decompress, FlushDecompress, Status};

use crate::basis::node::{self, Node};
use crate::basis::{MAGIC, malformed};
use crate::error::ImportError;

/// The four bytes that open every block.
pub(crate) const BLOCK: &[u8] = &[0x01, 0x00, 0x00, 0xff];

/// The compression a block states: its body stands in the file as written.
const RAW: u8 = 0;
/// The compression a block states: its body is a zlib stream to the end of the file.
const ZLIB: u8 = 1;

/// The largest body this reader decompresses.
///
/// The largest of the owner's documents holds 4 242 970 bytes uncompressed, so this is sixty times a
/// sample and still a bound: a stream that asks for more is refused before the memory is asked for,
/// which is what keeps a compressed file from becoming an allocation it never paid for.
pub(crate) const MAX_BLOCK_BYTES: usize = 256 << 20;

/// One block of a document: the fields it holds and the bytes left after its stream.
#[derive(Debug)]
pub(crate) struct Block {
    /// The roots of the block's field tree, in the order the file writes them.
    pub(crate) roots: Vec<Node>,
    /// The bytes after a zlib stream that the stream does not frame.
    pub(crate) tail: Vec<u8>,
}

/// Reads every block of a document.
///
/// The answer is what the container framed and not what the document means: a block's roots are the
/// header, the document and anything else the file put beside them.
pub(crate) fn blocks(data: &[u8]) -> Result<Vec<Block>, ImportError> {
    let Some(magic) = data.get(..MAGIC.len()) else {
        return Err(malformed(0, 0, "the file ends inside its first four bytes"));
    };
    if magic != MAGIC {
        return Err(malformed(0, 0, "the file does not begin with BZ85"));
    }
    let mut blocks = Vec::new();
    let mut at = MAGIC.len();
    while at < data.len() {
        let index = blocks.len();
        let Some(marker) = data.get(at..at.saturating_add(BLOCK.len())) else {
            return Err(malformed(index, at, "the file ends inside a block marker"));
        };
        if marker != BLOCK {
            return Err(malformed(index, at, "the block marker is missing, and a block always opens with it"));
        }
        let Some(compression) = data.get(at.saturating_add(BLOCK.len())).copied() else {
            return Err(malformed(index, at, "the file ends before the block states its compression"));
        };
        let start = at.saturating_add(BLOCK.len()).saturating_add(1);
        match compression {
            RAW => {
                let (roots, end) = node::read(data, start, index, Some(BLOCK))?;
                blocks.push(Block { roots, tail: Vec::new() });
                at = end;
            }
            ZLIB => {
                let stream = data.get(start..).unwrap_or_default();
                let (body, tail) = inflate(stream, index, start)?;
                let (roots, _) = node::read(&body, 0, index, None)?;
                blocks.push(Block { roots, tail });
                at = data.len();
            }
            other => {
                return Err(malformed(
                    index,
                    at.saturating_add(BLOCK.len()),
                    format!("the block states the compression {other}, and this reader frames 0 (raw) and 1 (zlib)"),
                ));
            }
        }
    }
    if blocks.is_empty() {
        return Err(malformed(0, MAGIC.len(), "the file holds no block after its magic"));
    }
    Ok(blocks)
}

/// The bytes one decompression step offers the decoder at a time.
const CHUNK: usize = 32 * 1024;

/// Decompresses one block's zlib stream, and answers the bytes the stream left behind.
///
/// A stream that never states its end is refused rather than read as a short body: the decompressed
/// bytes are handed to the tree, and a tree read from half a stream would be a wrong document with no
/// sign that anything was missing.
fn inflate(data: &[u8], block: usize, start: usize) -> Result<(Vec<u8>, Vec<u8>), ImportError> {
    let mut stream = Decompress::new(true);
    let mut body = Vec::new();
    let mut buffer = vec![0u8; CHUNK];
    loop {
        let consumed = usize::try_from(stream.total_in()).unwrap_or(usize::MAX);
        let produced = usize::try_from(stream.total_out()).unwrap_or(usize::MAX);
        let input = data.get(consumed..).unwrap_or_default();
        let status = stream
            .decompress(input, &mut buffer, FlushDecompress::None)
            .map_err(|error| malformed(block, start, format!("the zlib stream is malformed: {error}")))?;
        let now = usize::try_from(stream.total_out()).unwrap_or(usize::MAX);
        let wrote = now.saturating_sub(produced);
        body.extend_from_slice(buffer.get(..wrote.min(buffer.len())).unwrap_or_default());
        if body.len() > MAX_BLOCK_BYTES {
            return Err(malformed(
                block,
                start,
                format!("the zlib stream expands past the {MAX_BLOCK_BYTES} bytes this reader frames"),
            ));
        }
        match status {
            Status::StreamEnd => break,
            Status::Ok | Status::BufError => {
                let read = usize::try_from(stream.total_in()).unwrap_or(usize::MAX).saturating_sub(consumed);
                if input.is_empty() && read == 0 && wrote == 0 {
                    return Err(malformed(block, start, "the zlib stream does not end inside the file"));
                }
            }
        }
    }
    let framed = usize::try_from(stream.total_in()).unwrap_or(usize::MAX);
    let tail = data.get(framed..).unwrap_or_default().to_vec();
    Ok((body, tail))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    use super::*;

    /// A block body with an empty dictionary and no field.
    fn empty_body() -> Vec<u8> {
        0u32.to_le_bytes().to_vec()
    }

    /// One block: the marker, its compression and its body.
    fn block(compression: u8, body: &[u8]) -> Vec<u8> {
        let mut out = BLOCK.to_vec();
        out.push(compression);
        out.extend_from_slice(body);
        out
    }

    fn file(blocks: &[Vec<u8>]) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for block in blocks {
            out.extend_from_slice(block);
        }
        out
    }

    #[test]
    fn a_file_that_does_not_begin_with_the_magic_is_refused_at_its_first_byte() {
        let error = blocks(b"solid hinge").expect_err("not a Basis document");
        assert!(matches!(error, ImportError::Basis { offset: 0, .. }), "{error}");
        assert!(error.to_string().contains("BZ85"), "{error}");
        let error = blocks(b"BZ").expect_err("a file shorter than its magic");
        assert!(error.to_string().contains("first four bytes"), "{error}");
    }

    #[test]
    fn a_file_with_no_block_after_its_magic_is_refused() {
        let error = blocks(b"BZ85").expect_err("no block");
        assert!(error.to_string().contains("holds no block"), "{error}");
    }

    #[test]
    fn a_lost_marker_and_an_unknown_compression_name_their_byte() {
        let error = blocks(&file(&[vec![0x01, 0x00, 0x00, 0xfe, 0]])).expect_err("no marker");
        assert!(matches!(error, ImportError::Basis { offset: 4, .. }), "{error}");
        assert!(error.to_string().contains("marker is missing"), "{error}");

        let error = blocks(&file(&[block(2, &empty_body())])).expect_err("no such compression");
        assert!(error.to_string().contains("compression 2"), "{error}");
    }

    #[test]
    fn an_uncompressed_block_ends_where_the_next_marker_stands() {
        let framed = blocks(&file(&[block(RAW, &empty_body()), block(RAW, &empty_body())])).expect("two blocks");
        assert_eq!(framed.len(), 2);
        assert!(framed.iter().all(|block| block.roots.is_empty() && block.tail.is_empty()));

        // A block cut short of its dictionary is a refusal, not an empty tree.
        let error = blocks(&file(&[block(RAW, &[1, 0])])).expect_err("a truncated dictionary");
        assert!(error.to_string().contains("name dictionary"), "{error}");
    }

    #[test]
    fn a_zlib_block_is_decompressed_and_what_it_leaves_behind_is_kept() {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&empty_body()).expect("a small body");
        let stream = encoder.finish().expect("a zlib stream");
        let mut compressed = block(ZLIB, &stream);
        // The samples leave a fixed tail after the stream; a reader keeps it instead of dropping it.
        compressed.extend_from_slice(&[0u8; 64]);
        let framed = blocks(&file(&[block(RAW, &empty_body()), compressed])).expect("two blocks");
        assert_eq!(framed.len(), 2);
        assert_eq!(framed[1].tail, vec![0u8; 64]);
        assert!(framed[0].tail.is_empty());
    }

    #[test]
    fn a_bad_zlib_stream_is_one_sentence_and_not_a_panic() {
        // The marker and the compression are right and the stream is not a stream at all.
        let error = blocks(&file(&[block(ZLIB, b"not a zlib stream at all")])).expect_err("bad zlib");
        assert!(error.to_string().contains("zlib stream is malformed"), "{error}");

        // A stream cut in half is refused the same way rather than read as a short body.
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&vec![0u8; 4096]).expect("a body");
        let stream = encoder.finish().expect("a zlib stream");
        let half = stream.get(..stream.len() / 2).unwrap_or_default();
        let error = blocks(&file(&[block(ZLIB, half)])).expect_err("a truncated stream");
        assert!(matches!(error, ImportError::Basis { .. }), "{error}");
    }
}
