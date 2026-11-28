//! The meshes a scene owns: lifted out of the document into assets, and resolved back.
//!
//! A saved document never carries a baked mesh inline. A mesh object's geometry names the asset that
//! holds it — `{"kind": "mesh", "asset": "<digest>"}` — and the container stores the payload once
//! under that digest ([`crate::container`]). Two nodes that carry the same mesh therefore write one
//! entry, and moving the mesh out of the JSON keeps a scene of a hundred imported hinges from
//! repeating a hundred hinge meshes in text.
//!
//! Both directions walk the serialized document as a value and touch only the objects tagged
//! `"mesh"`, so the document's own model stays exactly what it was: a [`model::Mesh`] in memory, a
//! reference on disk. The walk is bounded, and a file whose mesh names no asset, names one the
//! container does not carry, or carries bytes that do not hash to their name is a readable refusal.
//! The document is validated after the walk, so a hostile asset is refused by the model's own limits
//! rather than by a second copy of them.

use std::collections::BTreeMap;

use model::Project;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Container, SceneFileError};

/// The deepest JSON nesting this walk follows.
///
/// A document is a tree of containers, and its own depth limit is far below this; the bound only
/// keeps a hand-written value from recursing without end. `serde_json` refuses deeper input while it
/// parses, so a file cannot reach the limit either.
const MAX_JSON_DEPTH: usize = 256;

/// The payload of one mesh asset, in the same shape the model's own reader accepts.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MeshAsset {
    positions: Value,
    faces: Value,
}

/// The digest that names bytes in a container: SHA-256 in lowercase hexadecimal.
pub(crate) fn digest_of(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        text.push(char::from(HEX.get(usize::from(byte >> 4)).copied().unwrap_or(b'0')));
        text.push(char::from(HEX.get(usize::from(byte & 0x0f)).copied().unwrap_or(b'0')));
    }
    text
}

/// Moves every baked mesh of `document` into an asset, keyed by its digest.
///
/// The document is the value about to be written, so this is the one place that decides the file's
/// form of a mesh. A mesh object always carries its positions and faces here: the value comes from a
/// validated [`Project`], never from a file.
pub(crate) fn lift(document: &mut Value) -> Result<BTreeMap<String, Vec<u8>>, SceneFileError> {
    let mut assets = BTreeMap::new();
    walk(document, 1, &mut |map| {
        if map.get("kind").and_then(Value::as_str) != Some("mesh") {
            return Ok(());
        }
        let (Some(positions), Some(faces)) = (map.remove("positions"), map.remove("faces")) else {
            return Err(SceneFileError::MeshWithoutAsset);
        };
        let blob = serde_json::to_vec(&MeshAsset { positions, faces })?;
        let digest = digest_of(&blob);
        assets.entry(digest.clone()).or_insert(blob);
        map.insert("asset".to_owned(), Value::String(digest));
        Ok(())
    })?;
    Ok(assets)
}

/// Puts every mesh asset the document names back into it, and returns the document.
///
/// The schema has been checked before this runs, so a mesh object that carries its payload inline
/// belongs to no layout this build writes and is refused rather than guessed at.
pub(crate) fn resolve(mut document: Value, container: &Container) -> Result<Project, SceneFileError> {
    walk(&mut document, 1, &mut |map| {
        if map.get("kind").and_then(Value::as_str) != Some("mesh") {
            return Ok(());
        }
        let Some(digest) = map.get("asset").and_then(Value::as_str).map(str::to_owned) else {
            return Err(SceneFileError::MeshWithoutAsset);
        };
        let blob = container.asset(&digest).ok_or_else(|| SceneFileError::MissingAsset { digest: digest.clone() })?;
        if digest_of(blob) != digest {
            return Err(SceneFileError::AssetDigestMismatch { digest });
        }
        let asset: MeshAsset = serde_json::from_slice(blob)
            .map_err(|source| SceneFileError::AssetMesh { digest: digest.clone(), source })?;
        map.remove("asset");
        map.insert("positions".to_owned(), asset.positions);
        map.insert("faces".to_owned(), asset.faces);
        Ok(())
    })?;
    Project::from_value(document).map_err(SceneFileError::from)
}

/// Visits every object of a JSON value, this one first, and lets the visitor rewrite it.
fn walk(
    value: &mut Value,
    depth: usize,
    visit: &mut impl FnMut(&mut Map<String, Value>) -> Result<(), SceneFileError>,
) -> Result<(), SceneFileError> {
    if depth > MAX_JSON_DEPTH {
        return Err(SceneFileError::TooDeep { depth, limit: MAX_JSON_DEPTH });
    }
    match value {
        Value::Object(map) => {
            visit(map)?;
            for child in map.values_mut() {
                walk(child, depth.saturating_add(1), visit)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, depth.saturating_add(1), visit)?;
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digest_is_lowercase_hexadecimal_of_the_sha256() {
        // The empty string's SHA-256, the one digest every implementation agrees on.
        assert_eq!(digest_of(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(digest_of(b"").len(), crate::DIGEST_CHARS);
    }
}
