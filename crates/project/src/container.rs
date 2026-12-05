//! The bytes of a scene file: a header, an entry table and the entries it names.
//!
//! A saved scene is one container file. The layout is deliberately small and refusable:
//!
//! ```text
//! +0   magic      8 bytes  "Z3LSCENE"
//! +8   layout     1 byte   the container layout version, [`LAYOUT`]
//! +9   entries    4 bytes  u32, little-endian
//! +13  table      per entry: u16 name length, the name as UTF-8, u64 offset, u64 length
//!      blobs      the entries themselves, in table order, to the end of the file
//! ```
//!
//! Offsets are absolute from the start of the file and the blobs tile the rest of it: the table
//! describes the file exactly, so a truncated or padded container is a readable refusal instead of
//! bytes nobody claims. There is no compression, no alignment and no native endianness — the same
//! file opens on every platform this product runs on.
//!
//! Two kinds of entry exist, and a third is a refusal:
//!
//! - [`SCENE_ENTRY`] — the envelope, exactly the JSON `document` crate this crate has always written
//!   (see [`crate::SceneFile`]);
//! - `assets/<digest>` — one byte stream named by its SHA-256 digest in lowercase hexadecimal, which
//!   is how a scene carries the meshes it owns ([`crate::SceneFile`] fills and resolves them).
//!
//! The container is a value, not a reader: [`Container::parse`] validates before it allocates and
//! [`Container::to_bytes`] writes the table and the blobs from the same map, so the writer and the
//! reader cannot disagree about the layout. It is public because it is the file's own contract: a
//! test builds a corrupt container, and a tool that wants to look inside one does not have to
//! reimplement the table.

use std::collections::BTreeMap;

use thiserror::Error;

/// The first eight bytes of every scene file.
pub const MAGIC: [u8; 8] = *b"Z3LSCENE";

/// The container layout this build writes and reads.
pub const LAYOUT: u8 = 2;

/// The name of the entry that carries the envelope.
pub const SCENE_ENTRY: &str = "scene.json";

/// The prefix of every asset entry's name.
pub const ASSET_PREFIX: &str = "assets/";

/// The length of an asset digest in characters: SHA-256, lowercase hexadecimal.
pub const DIGEST_CHARS: usize = 64;

/// Largest accepted number of entries in one container.
///
/// A scene holds at most one asset per mesh object, and the document's own limits bound that; this
/// cap only stops a hostile table from asking for an allocation the file did not pay for.
pub const MAX_ENTRIES: u32 = 65_536;

/// Largest accepted length of one entry name, in bytes.
pub const MAX_NAME_BYTES: usize = 256;

/// The fixed part of the header: the magic, the layout byte and the entry count.
const HEADER_BYTES: usize = MAGIC.len() + 1 + 4;

/// The fixed part of one table row: the name length and the two 64-bit numbers.
const ROW_FIXED_BYTES: usize = 2 + 8 + 8;

/// A container that cannot be read or written.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ContainerError {
    /// The file does not begin with the scene container's magic.
    #[error("not a scene file: it does not begin with the scene container")]
    NotAContainer,
    /// The container was written with a layout this build does not know.
    #[error("unsupported scene container layout {found}; this build reads {supported}")]
    UnsupportedLayout {
        /// The layout found in the header.
        found: u8,
        /// The layout this build writes.
        supported: u8,
    },
    /// The container names more entries than this build accepts.
    #[error("the scene container names {count} entries; the limit is {max}")]
    EntryCount {
        /// The count found in the header.
        count: u32,
        /// The supported maximum.
        max: u32,
    },
    /// The header or the table ends before the number it promises.
    #[error("the scene container is truncated at byte {at}")]
    Truncated {
        /// The byte offset the read needed.
        at: usize,
    },
    /// An entry name is too long or is not UTF-8.
    #[error("the scene container names an entry that is not readable text")]
    BadEntryName,
    /// An entry is neither the envelope nor an asset.
    #[error("the scene container holds `{name}`, which a scene file does not carry")]
    UnknownEntry {
        /// The name that is not part of the layout.
        name: String,
    },
    /// Two entries share one name.
    #[error("the scene container holds `{name}` twice")]
    DuplicateEntry {
        /// The name that appears twice.
        name: String,
    },
    /// The envelope entry is missing.
    #[error("not a scene file: the container carries no `{SCENE_ENTRY}`")]
    MissingSceneEntry,
    /// An entry points outside the file.
    #[error("`{name}` claims bytes {offset} to {}, and the file is {file} bytes", offset.saturating_add(*length))]
    EntryOutOfBounds {
        /// The entry's name.
        name: String,
        /// The offset it declares.
        offset: u64,
        /// The length it declares.
        length: u64,
        /// The size of the file.
        file: usize,
    },
    /// The blobs do not tile the file: a gap, an overlap or trailing bytes.
    #[error("the scene container's entries do not follow one another")]
    BlobsDoNotTile,
    /// An asset name does not carry a SHA-256 digest in lowercase hexadecimal.
    #[error("`{name}` is not an asset entry")]
    BadAssetName {
        /// The name that is not an asset.
        name: String,
    },
    /// An asset's bytes do not hash to the name it is stored under.
    #[error("`{name}` does not hash its own bytes")]
    AssetDigest {
        /// The entry whose bytes and name disagree.
        name: String,
    },
}

/// The bytes of one scene file, split into the envelope and the assets it names.
///
/// Construction keeps the invariant the parser checks: the envelope entry is present and every other
/// entry is an asset named by its digest. There is therefore no `Option` to thread through a caller
/// and no second place that decides what a well-formed container is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    scene: Vec<u8>,
    assets: BTreeMap<String, Vec<u8>>,
}

impl Container {
    /// A container around an envelope and no assets.
    pub fn new(scene: impl Into<Vec<u8>>) -> Self {
        Self { scene: scene.into(), assets: BTreeMap::new() }
    }

    /// Parses and validates the bytes of a scene file.
    ///
    /// The whole table is read before a single allocation is made from it: the entry count is capped,
    /// each name is bounded, and each blob must lie inside the file and follow the one before it.
    pub fn parse(bytes: &[u8]) -> Result<Self, ContainerError> {
        if bytes.len() < HEADER_BYTES {
            return Err(ContainerError::Truncated { at: bytes.len() });
        }
        let magic = bytes.get(..MAGIC.len()).unwrap_or_default();
        if magic != MAGIC {
            return Err(ContainerError::NotAContainer);
        }
        let layout = bytes.get(MAGIC.len()).copied().unwrap_or_default();
        if layout != LAYOUT {
            return Err(ContainerError::UnsupportedLayout { found: layout, supported: LAYOUT });
        }
        let count = read_u32(bytes, HEADER_BYTES - 4).ok_or(ContainerError::Truncated { at: HEADER_BYTES })?;
        if count > MAX_ENTRIES {
            return Err(ContainerError::EntryCount { count, max: MAX_ENTRIES });
        }

        let mut cursor = HEADER_BYTES;
        let mut rows: Vec<(String, u64, u64)> = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let length = read_u16(bytes, cursor).ok_or(ContainerError::Truncated { at: cursor })? as usize;
            cursor = cursor.saturating_add(2);
            if length > MAX_NAME_BYTES {
                return Err(ContainerError::BadEntryName);
            }
            let end = cursor.saturating_add(length);
            let name = bytes.get(cursor..end).ok_or(ContainerError::Truncated { at: end })?;
            let name = std::str::from_utf8(name).map_err(|_| ContainerError::BadEntryName)?;
            cursor = end;
            if !is_known_entry(name) {
                return Err(ContainerError::UnknownEntry { name: name.to_owned() });
            }
            let offset = read_u64(bytes, cursor).ok_or(ContainerError::Truncated { at: cursor })?;
            cursor = cursor.saturating_add(8);
            let blob = read_u64(bytes, cursor).ok_or(ContainerError::Truncated { at: cursor })?;
            cursor = cursor.saturating_add(8);
            rows.push((name.to_owned(), offset, blob));
        }

        // The blobs follow the table and tile the rest of the file, in table order. Checking the
        // offsets in ascending order also refuses an overlap and a name that appears twice, because
        // a repeat would claim the same bytes twice.
        let mut claimed = cursor as u64;
        let mut ordered: Vec<&(String, u64, u64)> = rows.iter().collect();
        ordered.sort_by_key(|(_, offset, _)| *offset);
        let mut entries: BTreeMap<&str, &[u8]> = BTreeMap::new();
        for (name, offset, length) in ordered {
            if *offset != claimed {
                return Err(ContainerError::BlobsDoNotTile);
            }
            let end = offset.checked_add(*length).ok_or(ContainerError::BlobsDoNotTile)?;
            let range = usize::try_from(*offset)
                .ok()
                .zip(usize::try_from(end).ok())
                .and_then(|(start, end)| bytes.get(start..end));
            let Some(blob) = range else {
                return Err(ContainerError::EntryOutOfBounds {
                    name: name.clone(),
                    offset: *offset,
                    length: *length,
                    file: bytes.len(),
                });
            };
            if entries.insert(name.as_str(), blob).is_some() {
                return Err(ContainerError::DuplicateEntry { name: name.clone() });
            }
            claimed = end;
        }
        if claimed != bytes.len() as u64 {
            return Err(ContainerError::BlobsDoNotTile);
        }

        let scene = entries.remove(SCENE_ENTRY).ok_or(ContainerError::MissingSceneEntry)?;
        let mut assets = BTreeMap::new();
        for (name, blob) in entries {
            let digest = name.strip_prefix(ASSET_PREFIX).filter(|digest| is_digest(digest));
            let Some(digest) = digest else {
                return Err(ContainerError::BadAssetName { name: name.to_owned() });
            };
            // The name is the digest of the bytes it labels: an asset whose content moved is a
            // different asset, never a silent change under the name a document refers to.
            if model::AssetHash::of_bytes(blob).to_string() != digest {
                return Err(ContainerError::AssetDigest { name: name.to_owned() });
            }
            assets.insert(digest.to_owned(), blob.to_vec());
        }
        Ok(Self { scene: scene.to_vec(), assets })
    }

    /// The envelope entry.
    pub fn scene(&self) -> &[u8] {
        &self.scene
    }

    /// The asset entries, by digest.
    pub const fn assets(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.assets
    }

    /// One asset's bytes, by digest.
    pub fn asset(&self, digest: &str) -> Option<&[u8]> {
        self.assets.get(digest).map(Vec::as_slice)
    }

    /// Carries one asset under the digest that names it.
    ///
    /// The digest is not computed here: the caller owns what the bytes mean, and a container that
    /// renamed an asset would make the reference in the envelope point at other bytes.
    pub fn with_asset(mut self, digest: &str, bytes: impl Into<Vec<u8>>) -> Result<Self, ContainerError> {
        if !is_digest(digest) {
            return Err(ContainerError::BadAssetName { name: format!("{ASSET_PREFIX}{digest}") });
        }
        self.assets.insert(digest.to_owned(), bytes.into());
        Ok(self)
    }

    /// The container as the bytes of a scene file.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ContainerError> {
        let rows = self.rows();
        let count =
            u32::try_from(rows.len()).map_err(|_| ContainerError::EntryCount { count: u32::MAX, max: MAX_ENTRIES })?;
        if count > MAX_ENTRIES {
            return Err(ContainerError::EntryCount { count, max: MAX_ENTRIES });
        }
        // The table is written first, so the blobs start after every row and not after the header.
        let rows_bytes = rows
            .iter()
            .try_fold(0usize, |total, (name, _)| total.checked_add(ROW_FIXED_BYTES)?.checked_add(name.len()))
            .ok_or(ContainerError::BlobsDoNotTile)?;
        let blobs_bytes = rows
            .iter()
            .try_fold(0usize, |total, (_, blob)| total.checked_add(blob.len()))
            .ok_or(ContainerError::BlobsDoNotTile)?;
        let table_bytes = HEADER_BYTES
            .checked_add(rows_bytes)
            .and_then(|total| total.checked_add(blobs_bytes))
            .ok_or(ContainerError::BlobsDoNotTile)?;

        let mut out = Vec::with_capacity(table_bytes);
        out.extend_from_slice(&MAGIC);
        out.push(LAYOUT);
        out.extend_from_slice(&count.to_le_bytes());
        let mut offset = HEADER_BYTES.saturating_add(rows_bytes);
        for (name, blob) in &rows {
            let length = u16::try_from(name.len()).map_err(|_| ContainerError::BadEntryName)?;
            let start = u64::try_from(offset).map_err(|_| ContainerError::BlobsDoNotTile)?;
            out.extend_from_slice(&length.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&start.to_le_bytes());
            out.extend_from_slice(
                &u64::try_from(blob.len()).map_err(|_| ContainerError::BlobsDoNotTile)?.to_le_bytes(),
            );
            offset = offset.saturating_add(blob.len());
        }
        for (_, blob) in &rows {
            out.extend_from_slice(blob);
        }
        Ok(out)
    }

    /// The entries in the order the table writes them: the envelope first, then the assets by name.
    fn rows(&self) -> Vec<(String, &[u8])> {
        std::iter::once((SCENE_ENTRY.to_owned(), self.scene.as_slice()))
            .chain(self.assets.iter().map(|(digest, blob)| (format!("{ASSET_PREFIX}{digest}"), blob.as_slice())))
            .collect()
    }
}

/// Whether a name is part of the layout: the envelope, or an asset named by its digest.
fn is_known_entry(name: &str) -> bool {
    name == SCENE_ENTRY || name.strip_prefix(ASSET_PREFIX).is_some_and(is_digest)
}

/// Whether a string is a SHA-256 digest as this layout writes it: 64 lowercase hex characters.
fn is_digest(text: &str) -> bool {
    text.len() == DIGEST_CHARS && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let end = at.checked_add(2)?;
    let slice = bytes.get(at..end)?;
    <[u8; 2]>::try_from(slice).ok().map(u16::from_le_bytes)
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    let slice = bytes.get(at..end)?;
    <[u8; 4]>::try_from(slice).ok().map(u32::from_le_bytes)
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    let end = at.checked_add(8)?;
    let slice = bytes.get(at..end)?;
    <[u8; 8]>::try_from(slice).ok().map(u64::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The digest a test asset is named by: the SHA-256 of the bytes it carries.
    fn digest_of(bytes: &[u8]) -> String {
        model::AssetHash::of_bytes(bytes).to_string()
    }

    fn scene(text: &str) -> Container {
        Container::new(text.as_bytes().to_vec())
    }

    #[test]
    fn a_container_round_trips_the_envelope_and_its_assets() {
        let blob = b"mesh bytes".to_vec();
        let one =
            scene("{\"format\":\"furniture.scene\"}").with_asset(&digest_of(&blob), blob.clone()).expect("digest");
        let bytes = one.to_bytes().expect("a container writes");
        let read = Container::parse(&bytes).expect("the container reads");
        assert_eq!(read, one);
        assert_eq!(read.scene(), b"{\"format\":\"furniture.scene\"}");
        assert_eq!(read.asset(&digest_of(&blob)), Some(blob.as_slice()));
        assert_eq!(read.to_bytes().expect("a save gives the same bytes"), one.to_bytes().expect("again"));
    }

    #[test]
    fn the_layout_is_the_header_the_table_and_then_the_blobs() {
        let blob = b"blob".to_vec();
        let digest = digest_of(&blob);
        let one = scene("scene").with_asset(&digest, blob.clone()).expect("digest");
        let bytes = one.to_bytes().expect("a container writes");
        assert_eq!(bytes.get(..8), Some(MAGIC.as_slice()));
        assert_eq!(bytes.get(8), Some(&LAYOUT));
        assert_eq!(read_u32(&bytes, 9), Some(2), "two entries");

        // The first row is the envelope, and its blob is the five bytes of the text.
        let name_length = read_u16(&bytes, HEADER_BYTES).expect("a name length");
        assert_eq!(usize::from(name_length), SCENE_ENTRY.len());
        let first_offset_at = HEADER_BYTES + 2 + SCENE_ENTRY.len();
        let first = read_u64(&bytes, first_offset_at).expect("the envelope's offset");
        let first_length = read_u64(&bytes, first_offset_at + 8).expect("the envelope's length");
        assert_eq!(first_length, 5);
        assert_eq!(bytes.get(first as usize..(first + first_length) as usize), Some(b"scene".as_slice()));

        // The second row is the asset, and its blob follows the envelope to the end of the file.
        let second_name_at = first_offset_at + 16;
        let second_length = read_u16(&bytes, second_name_at).expect("a name length");
        assert_eq!(usize::from(second_length), ASSET_PREFIX.len() + DIGEST_CHARS);
        let second_offset_at = second_name_at + 2 + usize::from(second_length);
        let second = read_u64(&bytes, second_offset_at).expect("the asset's offset");
        let blob = read_u64(&bytes, second_offset_at + 8).expect("the asset's length");
        assert_eq!(second, first + first_length, "the blobs follow one another");
        assert_eq!(blob, 4);
        assert_eq!(second + blob, bytes.len() as u64, "the table describes the whole file");
    }

    #[test]
    fn a_foreign_file_is_refused_before_its_table_is_read() {
        assert_eq!(Container::parse(b""), Err(ContainerError::Truncated { at: 0 }));
        assert_eq!(Container::parse(b"{\"format\": \"furniture.scene\"}"), Err(ContainerError::NotAContainer));
        let mut bytes = scene("scene").to_bytes().expect("a container");
        bytes[8] = LAYOUT + 1;
        assert_eq!(
            Container::parse(&bytes),
            Err(ContainerError::UnsupportedLayout { found: LAYOUT + 1, supported: LAYOUT })
        );
    }

    #[test]
    fn a_truncated_container_is_a_readable_refusal_at_every_length() {
        let blob = b"the blob".to_vec();
        let bytes = scene("the envelope").with_asset(&digest_of(&blob), blob).expect("digest").to_bytes();
        let bytes = bytes.expect("a container writes");
        for length in 0..bytes.len() {
            let refused = Container::parse(bytes.get(..length).unwrap_or_default());
            assert!(refused.is_err(), "a container cut to {length} bytes is refused");
        }
        assert!(Container::parse(&bytes).is_ok(), "the whole file is not refused");
    }

    #[test]
    fn the_entry_table_cannot_claim_bytes_the_file_does_not_hold() {
        let blob = b"blob".to_vec();
        let one = scene("scene").with_asset(&digest_of(&blob), blob).expect("digest");
        let mut bytes = one.to_bytes().expect("a container");
        // The envelope's own length is the first blob's; make it claim one byte too many.
        let length_at = HEADER_BYTES + 2 + SCENE_ENTRY.len() + 8;
        let length = read_u64(&bytes, length_at).expect("a length");
        if let Some(field) = bytes.get_mut(length_at..length_at + 8) {
            field.copy_from_slice(&(length + 1).to_le_bytes());
        }
        assert_eq!(Container::parse(&bytes), Err(ContainerError::BlobsDoNotTile));
    }

    #[test]
    fn trailing_bytes_are_refused_because_the_table_must_describe_the_file() {
        let mut bytes = scene("scene").to_bytes().expect("a container");
        bytes.extend_from_slice(b"left over");
        assert_eq!(Container::parse(&bytes), Err(ContainerError::BlobsDoNotTile));
    }

    #[test]
    fn an_entry_that_is_not_the_envelope_or_an_asset_is_refused_by_name() {
        let mut bytes = scene("scene").to_bytes().expect("a container");
        // Rewrite the one name in the table and the blob count stays the same.
        let at = HEADER_BYTES + 2;
        if let Some(field) = bytes.get_mut(at..at + SCENE_ENTRY.len()) {
            field.copy_from_slice(b"other.json");
        }
        assert_eq!(Container::parse(&bytes), Err(ContainerError::UnknownEntry { name: "other.json".to_owned() }));
    }

    #[test]
    fn an_asset_name_must_be_a_lowercase_sha256_digest() {
        let blob = b"blob".to_vec();
        let one = scene("scene").with_asset(&digest_of(&blob), blob).expect("digest");
        let mut bytes = one.to_bytes().expect("a container");
        let at = HEADER_BYTES + (2 + SCENE_ENTRY.len() + 16) + 2 + ASSET_PREFIX.len();
        if let Some(field) = bytes.get_mut(at) {
            *field = b'A';
        }
        assert!(matches!(
            Container::parse(&bytes),
            Err(ContainerError::UnknownEntry { .. }) | Err(ContainerError::BadAssetName { .. })
        ));
        assert!(one.with_asset("ABCDEF", b"blob".to_vec()).is_err(), "a short digest is not an asset either");
    }

    #[test]
    fn the_writer_refuses_more_entries_than_the_layout_allows() {
        // The cap is checked on the header, which is where a hostile file could ask for the
        // allocation; a writer cannot reach it without that many assets, so the check is exercised
        // on the parse side with a declared count.
        let mut bytes = scene("scene").to_bytes().expect("a container");
        if let Some(field) = bytes.get_mut(9..13) {
            field.copy_from_slice(&(MAX_ENTRIES + 1).to_le_bytes());
        }
        assert_eq!(
            Container::parse(&bytes),
            Err(ContainerError::EntryCount { count: MAX_ENTRIES + 1, max: MAX_ENTRIES })
        );
    }

    #[test]
    fn two_meshes_of_one_digest_are_one_entry() {
        let blob = b"blob".to_vec();
        let digest = digest_of(&blob);
        let one = scene("scene").with_asset(&digest, blob.clone()).expect("digest");
        let two = one.clone().with_asset(&digest, blob).expect("the same digest");
        assert_eq!(two.to_bytes().expect("a container"), one.to_bytes().expect("a container"));
        assert_eq!(two.assets().len(), 1);
    }
}
