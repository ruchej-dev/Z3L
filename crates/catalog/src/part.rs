//! The part document an item carries: a scene file inside the package, named by a relative path and
//! the hash of its contents.
//!
//! A record keeps the commercial facts and the part document keeps the geometry and its meaning, so
//! the two are one pointer apart (ADR 0149, `docs/domain/nomenclature.md` §8). The pointer is what
//! this module owns: where inside the package the file lives, which version of it the record was
//! linked against, and the coarse box a scene draws when the file is gone.
//!
//! Nothing here reads the file. A directory snapshot is path-free data, and the reader belongs to
//! whoever holds both the package folder and a scene loader.

use model::Bounds;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::CatalogError;

/// The longest path a part document may be stored under, in characters.
///
/// A package travels between workshops as a folder, so a path is a relative one and never a machine's
/// absolute path; a bound keeps a hostile manifest from naming something no file system holds.
pub const MAX_PART_PATH_CHARS: usize = 200;

/// The shortest content hash a record may name.
///
/// The algorithm is not fixed here — the hash is compared as text and the reader decides what it
/// computes — but a shorter string cannot be a digest of anything.
pub const MIN_HASH_CHARS: usize = 8;

/// The longest content hash a record may name.
pub const MAX_HASH_CHARS: usize = 128;

/// Why a part reference was refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum PartError {
    /// The path is not a relative file name inside the package.
    #[error("`{path}` is not a path inside the package: {why}")]
    Path {
        /// The path that was refused.
        path: String,
        /// The rule it broke, in the words a person reads.
        why: &'static str,
    },
    /// The hash is not a digest written in lowercase hexadecimal.
    #[error("`{hash}` is not a content hash: {MIN_HASH_CHARS} to {MAX_HASH_CHARS} lowercase hexadecimal characters")]
    Hash {
        /// The hash that was refused.
        hash: String,
    },
}

impl From<PartError> for CatalogError {
    fn from(error: PartError) -> Self {
        Self::Part(Box::new(error))
    }
}

/// A path to a part document, relative to the package folder.
///
/// Every component is a plain name: no leading slash, no `.` or `..`, no drive letter and no
/// backslash, so a record cannot point outside the folder it travelled in. The separator is `/` on
/// every platform, because a package is one folder copied between machines.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PartPath(String);

impl PartPath {
    /// Validates a relative path inside a package.
    pub fn new(text: impl Into<String>) -> Result<Self, PartError> {
        let text = text.into();
        let refuse = |why: &'static str| Err(PartError::Path { path: text.clone(), why });
        if text.is_empty() {
            return refuse("a part document is named by a file");
        }
        if text.chars().count() > MAX_PART_PATH_CHARS {
            return refuse("it is longer than the path limit");
        }
        if !text.is_ascii() {
            return refuse("a package path is ASCII, so it travels between machines");
        }
        if text.starts_with('/') || text.contains('\\') || text.contains(':') {
            return refuse("it is absolute, and a part document lives inside its package");
        }
        for component in text.split('/') {
            if component.is_empty() || component == "." || component == ".." {
                return refuse("one component is empty or a relative step");
            }
            if !component.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-')) {
                return refuse("a component may hold letters, digits, `.`, `_` and `-`");
            }
        }
        Ok(Self(text))
    }

    /// The path as written, always with `/` separators.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PartPath {
    type Error = PartError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text)
    }
}

impl From<PartPath> for String {
    fn from(path: PartPath) -> Self {
        path.0
    }
}

/// The hash of a part document's contents, as the record was linked against them.
///
/// Lowercase hexadecimal only: the value is compared as text, so two spellings of one digest would
/// otherwise be two versions of one file, and a re-link is a comparison rather than a parse.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ContentHash(String);

impl ContentHash {
    /// The digest of a file's contents: SHA-256, written in lowercase hexadecimal.
    ///
    /// The algorithm is the reader's to choose (§8), and it is written here rather than in the shell
    /// because the writer of a package must name the same digest the reader computes; one function is
    /// what makes a re-link a comparison. SHA-256 is 64 characters, well inside the bounds this type
    /// accepts, so the answer is always a valid [`ContentHash`].
    pub fn of_bytes(bytes: &[u8]) -> Self {
        use sha2::{Digest, Sha256};

        const HEX: &[u8; 16] = b"0123456789abcdef";
        let digest = Sha256::digest(bytes);
        let mut text = String::with_capacity(digest.len() * 2);
        for byte in digest {
            text.push(char::from(HEX.get(usize::from(byte >> 4)).copied().unwrap_or(b'0')));
            text.push(char::from(HEX.get(usize::from(byte & 0x0f)).copied().unwrap_or(b'0')));
        }
        Self(text)
    }

    /// Validates a digest.
    pub fn new(text: impl Into<String>) -> Result<Self, PartError> {
        let text = text.into();
        let length = text.chars().count();
        if !(MIN_HASH_CHARS..=MAX_HASH_CHARS).contains(&length)
            || !text.chars().all(|ch| ch.is_ascii_digit() || matches!(ch, 'a'..='f'))
        {
            return Err(PartError::Hash { hash: text });
        }
        Ok(Self(text))
    }

    /// The digest as written.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ContentHash {
    type Error = PartError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text)
    }
}

impl From<ContentHash> for String {
    fn from(hash: ContentHash) -> Self {
        hash.0
    }
}

/// Serialized form of [`PartRef`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PartRefWire {
    path: String,
    hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bounds: Option<Bounds>,
}

/// The part document a record carries.
///
/// The bounds are the coarse box the record's own file was measured at: a scene whose package went
/// away draws it as a placeholder, and a person sees where the thing stood instead of nothing
/// (`§9.3`). They are a record's fallback, never resolved geometry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PartRefWire", into = "PartRefWire")]
pub struct PartRef {
    path: PartPath,
    hash: ContentHash,
    bounds: Option<Bounds>,
}

impl PartRef {
    /// Links a record to a part document.
    pub fn new(path: PartPath, hash: ContentHash, bounds: Option<Bounds>) -> Self {
        Self { path, hash, bounds }
    }

    /// Where inside the package the file lives.
    pub const fn path(&self) -> &PartPath {
        &self.path
    }

    /// The version of the file the record was linked against.
    pub const fn hash(&self) -> &ContentHash {
        &self.hash
    }

    /// The box the record's part document was measured at, when it was measured.
    pub const fn bounds(&self) -> Option<Bounds> {
        self.bounds
    }
}

impl TryFrom<PartRefWire> for PartRef {
    type Error = PartError;

    fn try_from(wire: PartRefWire) -> Result<Self, Self::Error> {
        Ok(Self::new(PartPath::new(wire.path)?, ContentHash::new(wire.hash)?, wire.bounds))
    }
}

impl From<PartRef> for PartRefWire {
    fn from(part: PartRef) -> Self {
        Self { path: part.path.0, hash: part.hash.0, bounds: part.bounds }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash() -> ContentHash {
        ContentHash::new("9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08").expect("a digest")
    }

    #[test]
    fn a_part_path_is_a_relative_chain_of_plain_names() {
        let hinge = PartPath::new("parts/hinge-35.z3l").expect("a relative path");
        assert_eq!(hinge.as_str(), "parts/hinge-35.z3l");

        let refused = [
            "",
            "/etc/passwd",
            "../outside.z3l",
            "parts/../../outside.z3l",
            "parts//hinge.z3l",
            "parts\\hinge.z3l",
            "C:/parts/hinge.z3l",
            "части/петля.z3l",
        ];
        for path in refused {
            assert!(matches!(PartPath::new(path), Err(PartError::Path { .. })), "`{path}` must be refused");
        }
        assert!(matches!(PartPath::new("a".repeat(MAX_PART_PATH_CHARS + 1)), Err(PartError::Path { .. })));
    }

    #[test]
    fn a_content_hash_is_lowercase_hexadecimal_and_one_spelling() {
        assert_eq!(hash().as_str().len(), 64);
        for refused in ["", "abc", "9F86D081884C7D65", "zzzzzzzz", "9f86 d081"] {
            assert!(matches!(ContentHash::new(refused), Err(PartError::Hash { .. })), "`{refused}` must be refused");
        }
    }

    #[test]
    fn a_content_hash_is_the_sha256_of_the_bytes_in_lowercase_hexadecimal() {
        // The two published vectors: an empty input and `abc`.
        assert_eq!(
            ContentHash::of_bytes(b"").as_str(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            ContentHash::of_bytes(b"abc").as_str(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(ContentHash::of_bytes(b"abc"), ContentHash::of_bytes(b"abd"), "one byte is another version");
    }

    #[test]
    fn a_part_reference_round_trips_and_its_file_form_is_checked() {
        let bounds = Bounds::of_micrometres([0, 0, 0], [35_000, 60_000, 18_000]).expect("a box");
        let part = PartRef::new(PartPath::new("parts/hinge-35.z3l").expect("a path"), hash(), Some(bounds));
        assert_eq!(part.bounds(), Some(bounds));

        let text = serde_json::to_string(&part).expect("serialize");
        let decoded: PartRef = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, part);

        let outside = r#"{"path":"../hinge.z3l","hash":"9f86d081884c7d65"}"#;
        assert!(
            serde_json::from_str::<PartRef>(outside).is_err(),
            "a path out of the package is refused on the way in"
        );
        let shouting = r#"{"path":"hinge.z3l","hash":"9F86D081884C7D65"}"#;
        assert!(serde_json::from_str::<PartRef>(shouting).is_err(), "an uppercase digest is another version");
        let unknown = r#"{"path":"hinge.z3l","hash":"9f86d081884c7d65","colour":"red"}"#;
        assert!(serde_json::from_str::<PartRef>(unknown).is_err(), "an unknown field is a readable refusal");
    }
}
