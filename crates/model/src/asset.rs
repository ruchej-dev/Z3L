//! The name of an asset the scene owns: the SHA-256 of the payload's own bytes.
//!
//! A scene stores its baked meshes once each and names them by their content, so the name is the
//! identity: two nodes that carry one mesh name one asset, and an asset whose bytes moved is a
//! different asset instead of a silent change under the nodes that draw it. The digest is written as
//! 64 lowercase hexadecimal characters and kept as 32 bytes in memory, because it is compared and
//! copied far more often than it is printed.
//!
//! The algorithm is SHA-256, the same one a catalogue record links a part document with
//! ([`catalog::ContentHash`] in the layer above); this type is the scene's own spelling of it, so a
//! document does not depend on the nomenclature's crate.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The number of characters a digest is written with.
pub const ASSET_HASH_CHARS: usize = 64;

/// The number of bytes a digest holds.
pub const ASSET_HASH_BYTES: usize = 32;

/// A digest that is not a SHA-256 written in lowercase hexadecimal.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum AssetHashError {
    /// The text has the wrong length.
    #[error("an asset name is {ASSET_HASH_CHARS} characters, not {found}")]
    Length {
        /// The number of characters found.
        found: usize,
    },
    /// The text holds a character that is not a lowercase hexadecimal digit.
    #[error("an asset name holds `{found}`, which is not a lowercase hexadecimal digit")]
    Character {
        /// The rejected character.
        found: char,
    },
}

/// The content-addressed name of one asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AssetHash([u8; ASSET_HASH_BYTES]);

impl AssetHash {
    /// The digest of some bytes.
    pub fn of_bytes(bytes: &[u8]) -> Self {
        use sha2::{Digest, Sha256};

        let digest = Sha256::digest(bytes);
        let mut hash = [0u8; ASSET_HASH_BYTES];
        for (slot, byte) in hash.iter_mut().zip(digest.iter()) {
            *slot = *byte;
        }
        Self(hash)
    }

    /// The digest of the mesh payload: the bytes a scene stores for it.
    pub fn of_mesh(mesh: &crate::Mesh) -> Self {
        Self::of_bytes(&mesh.asset_bytes())
    }

    /// The bytes of the digest.
    pub const fn as_bytes(&self) -> &[u8; ASSET_HASH_BYTES] {
        &self.0
    }
}

impl fmt::Display for AssetHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for byte in self.0 {
            let high = HEX.get(usize::from(byte >> 4)).copied().unwrap_or(b'0');
            let low = HEX.get(usize::from(byte & 0x0f)).copied().unwrap_or(b'0');
            formatter.write_str(&char::from(high).to_string())?;
            formatter.write_str(&char::from(low).to_string())?;
        }
        Ok(())
    }
}

impl FromStr for AssetHash {
    type Err = AssetHashError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let found = text.chars().count();
        if found != ASSET_HASH_CHARS {
            return Err(AssetHashError::Length { found });
        }
        let mut hash = [0u8; ASSET_HASH_BYTES];
        let mut digits = text.chars();
        for slot in &mut hash {
            let high = digits.next().ok_or(AssetHashError::Length { found })?;
            let low = digits.next().ok_or(AssetHashError::Length { found })?;
            *slot = (nibble(high)? << 4) | nibble(low)?;
        }
        Ok(Self(hash))
    }
}

/// One lowercase hexadecimal digit as its value.
fn nibble(digit: char) -> Result<u8, AssetHashError> {
    match digit {
        '0'..='9' => Ok(digit as u8 - b'0'),
        'a'..='f' => Ok(digit as u8 - b'a' + 10),
        found => Err(AssetHashError::Character { found }),
    }
}

impl Serialize for AssetHash {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for AssetHash {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_str(&text).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_is_written_as_lowercase_hexadecimal_and_reads_back() {
        // The empty string's SHA-256, the digest every implementation agrees on.
        let hash = AssetHash::of_bytes(b"");
        assert_eq!(hash.to_string(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hash.to_string().parse::<AssetHash>(), Ok(hash));
    }

    #[test]
    fn a_name_that_is_not_a_lowercase_sha256_is_refused() {
        assert_eq!("ABC".parse::<AssetHash>(), Err(AssetHashError::Length { found: 3 }));
        let upper = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        assert!(matches!(upper.parse::<AssetHash>(), Err(AssetHashError::Character { found: 'E' })));
        let short = "e3b0";
        assert!(matches!(short.parse::<AssetHash>(), Err(AssetHashError::Length { .. })));
    }
}
