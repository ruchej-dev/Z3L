//! The meshes a scene owns: the payload stripped from the document, and resolved back into it.
//!
//! A saved document never carries a baked mesh inline. A mesh object's geometry names the asset that
//! holds it — `{"kind": "mesh", "asset": "<digest>"}` — and the container stores the payload once
//! under that digest ([`crate::container`]). The document's own value keeps the payload beside the
//! name so a `serde` round trip of a project is one document; the writer drops the payload and the
//! loader puts it back, so the file names the asset and only the container holds it.
//!
//! Both directions walk the serialized document as a value and touch only the objects tagged
//! `"mesh"`. The walk is bounded, and a file whose mesh names no asset, names one the container does
//! not carry, or carries bytes that do not hash to their name is a readable refusal: the model's own
//! reader checks that the name is the digest of the payload it was given, and the payload's limits
//! are the mesh's own, not a second copy.

use model::Project;
use serde_json::{Map, Value};

use crate::{Container, SceneFileError};

/// The deepest JSON nesting this walk follows.
///
/// A document is a tree of containers, and its own depth limit is far below this; the bound only
/// keeps a hand-written value from recursing without end. `serde_json` refuses deeper input while it
/// parses, so a file cannot reach the limit either.
const MAX_JSON_DEPTH: usize = 256;

/// Drops every baked mesh's payload from the document, leaving the asset's name.
///
/// The document that goes into the container holds the name and nothing else: the payload is the
/// container's entry, written once however many nodes carry it. A mesh object always carries its
/// payload here, because the value comes from a validated [`Project`], never from a file.
pub(crate) fn strip(document: &mut Value) -> Result<(), SceneFileError> {
    walk(document, 1, &mut |map| {
        if map.get("kind").and_then(Value::as_str) != Some("mesh") {
            return Ok(());
        }
        if !map.contains_key("asset") {
            return Err(SceneFileError::MeshWithoutAsset);
        }
        map.remove("positions");
        map.remove("faces");
        Ok(())
    })
}

/// Puts every mesh asset the document names back into it, and returns the document.
///
/// The schema has been checked before this runs, so a mesh object that carries its payload inline
/// belongs to no layout this build writes and is refused rather than guessed at. The payload is
/// decoded by the model, so a hostile asset answers with the mesh's own limit and not with a second
/// copy of it; the name is checked against the bytes by the document's reader.
pub(crate) fn resolve(mut document: Value, container: &Container) -> Result<Project, SceneFileError> {
    walk(&mut document, 1, &mut |map| {
        if map.get("kind").and_then(Value::as_str) != Some("mesh") {
            return Ok(());
        }
        let Some(digest) = map.get("asset").and_then(Value::as_str).map(str::to_owned) else {
            return Err(SceneFileError::MeshWithoutAsset);
        };
        let blob = container.asset(&digest).ok_or_else(|| SceneFileError::MissingAsset { digest: digest.clone() })?;
        let mesh = model::Mesh::from_asset_bytes(blob)
            .map_err(|source| SceneFileError::AssetMesh { digest: digest.clone(), source })?;
        let payload = serde_json::to_value(&mesh)?;
        let Some(fields) = payload.as_object() else {
            return Err(SceneFileError::MeshWithoutAsset);
        };
        for (key, value) in fields {
            map.insert(key.clone(), value.clone());
        }
        Ok(())
    })?;
    Project::from_value(document).map_err(SceneFileError::from)
}

/// The assets a document names, by digest, as the container writes them.
pub(crate) fn of_document(document: &Project) -> impl Iterator<Item = (String, Vec<u8>)> + '_ {
    document.mesh_assets().into_iter().map(|(hash, asset)| (hash.to_string(), asset.asset_bytes()))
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
