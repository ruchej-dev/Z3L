//! The built-in standard material library, compiled into the binary.
//!
//! It is an ordinary library — `library.json` in the current schema and its decors under
//! `textures/` — embedded from `crates/materials/assets/standard/` with `include_str!` and
//! `include_bytes!`. The standard set is read-only, owns the reserved id range around one million,
//! and is merged with the workspace and connected external libraries by [`crate::Catalog`].

use std::path::Path;

use crate::id::MaterialId;
use crate::library::Library;
use crate::material::{Base, Material};
use crate::picture::{Picture, PictureError};
use crate::store::LoadError;
use crate::wire::parse_library_text;

/// The standard records a room shell wears by default (U176): a matte white wall paint, an oak
/// laminate floor, a matte white ceiling, a white plastic window frame and clear glass.
///
/// The numbers are the embedded library's own ids; a node stores them as a render material
/// reference and the frame resolves them, so a room needs no catalogue board to be built.
pub const ROOM_WALL: MaterialId = MaterialId(1_000_033);
pub const ROOM_FLOOR: MaterialId = MaterialId(1_000_028);
pub const ROOM_CEILING: MaterialId = MaterialId(1_000_052);
pub const ROOM_FRAME: MaterialId = MaterialId(1_000_021);
pub const ROOM_GLASS: MaterialId = MaterialId(1_000_008);

/// The embedded library file.
const LIBRARY_JSON: &str = include_str!("../assets/standard/library.json");

/// The embedded decors, keyed by the relative path their records name.
const TEXTURES: &[(&str, &[u8])] = &[
    ("textures/wood_pine.png", include_bytes!("../assets/standard/textures/wood_pine.png")),
    ("textures/wood_oak.png", include_bytes!("../assets/standard/textures/wood_oak.png")),
    ("textures/wood_ash.png", include_bytes!("../assets/standard/textures/wood_ash.png")),
    ("textures/wood_mahogany.png", include_bytes!("../assets/standard/textures/wood_mahogany.png")),
    ("textures/laminate_oak.png", include_bytes!("../assets/standard/textures/laminate_oak.png")),
    ("textures/laminate_walnut.png", include_bytes!("../assets/standard/textures/laminate_walnut.png")),
    ("textures/laminate_grey.png", include_bytes!("../assets/standard/textures/laminate_grey.png")),
    ("textures/laminate_white.png", include_bytes!("../assets/standard/textures/laminate_white.png")),
    ("textures/laminate_beech.png", include_bytes!("../assets/standard/textures/laminate_beech.png")),
    ("textures/wallpaper_stripes.png", include_bytes!("../assets/standard/textures/wallpaper_stripes.png")),
    ("textures/wallpaper_ornament.png", include_bytes!("../assets/standard/textures/wallpaper_ornament.png")),
    ("textures/wallpaper_floral.png", include_bytes!("../assets/standard/textures/wallpaper_floral.png")),
];

/// The path the embedded library reports in a refusal, so a person knows which library is at fault.
const EMBEDDED_PATH: &str = "built-in standard library";

/// Parses and validates the embedded library, checking that every picture it names is embedded too.
pub(crate) fn library() -> Result<Library, LoadError> {
    let path = Path::new(EMBEDDED_PATH);
    let library = parse_library_text(LIBRARY_JSON, path)?;
    for record in library.records() {
        let Some(base) = record.base() else {
            continue;
        };
        for name in picture_names(base) {
            if !TEXTURES.iter().any(|(known, _)| *known == name) {
                return Err(LoadError::Picture {
                    path: path.to_path_buf(),
                    material: record.id(),
                    picture: Path::new(name).to_path_buf(),
                    reason: "is named by the built-in library but is not embedded".to_owned(),
                });
            }
        }
    }
    Ok(library)
}

/// Whether the embedded library carries the named picture, so a workspace override may keep it.
pub(crate) fn has_picture(name: &str) -> bool {
    TEXTURES.iter().any(|(known, _)| *known == name)
}

/// Every picture path the embedded library carries, in the order the table lists them (U202).
pub(crate) fn texture_names() -> impl Iterator<Item = &'static str> {
    TEXTURES.iter().map(|(name, _)| *name)
}

/// The picture `name` the embedded library carries, decoded, or a refusal naming the texture (U202).
pub(crate) fn texture_picture(name: &str) -> Result<Picture, LoadError> {
    let Some((_, bytes)) = TEXTURES.iter().find(|(known, _)| *known == name) else {
        return Err(LoadError::Texture {
            path: Path::new(name).to_path_buf(),
            reason: "is not a picture the built-in standard library carries".to_owned(),
        });
    };
    Picture::from_bytes(bytes, Path::new(name))
        .map_err(|error| LoadError::Texture { path: Path::new(name).to_path_buf(), reason: error.to_string() })
}

/// The decor picture `name` of a record of the embedded library.
pub(crate) fn picture(material: &Material, name: &str) -> Result<Option<Picture>, LoadError> {
    decode(material.id(), name)
}

/// The normal-map picture `name` of a record of the embedded library.
pub(crate) fn normal_picture(material: &Material, name: &str) -> Result<Option<Picture>, LoadError> {
    decode(material.id(), name)
}

/// The emission mask picture `name` of a record of the embedded library (Y18).
pub(crate) fn mask_picture(material: &Material, name: &str) -> Result<Option<Picture>, LoadError> {
    decode(material.id(), name)
}

/// Decodes one embedded picture under the record's name for a refusal.
fn decode(material: MaterialId, name: &str) -> Result<Option<Picture>, LoadError> {
    let Some((_, bytes)) = TEXTURES.iter().find(|(known, _)| *known == name) else {
        return Err(LoadError::Picture {
            path: Path::new(EMBEDDED_PATH).to_path_buf(),
            material,
            picture: Path::new(name).to_path_buf(),
            reason: "is not an embedded standard picture".to_owned(),
        });
    };
    Picture::from_bytes(bytes, Path::new(name)).map(Some).map_err(|error: PictureError| LoadError::Picture {
        path: Path::new(EMBEDDED_PATH).to_path_buf(),
        material,
        picture: Path::new(name).to_path_buf(),
        reason: error.to_string(),
    })
}

/// Every picture name a base's decor or normal map carries.
fn picture_names(base: &Base) -> impl Iterator<Item = &str> {
    base.decor().map(|decor| decor.picture()).into_iter().chain(base.normal_map().map(|normal| normal.picture()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn the_room_defaults_are_records_of_the_embedded_library() {
        let library = library().expect("the embedded library reads");
        for (id, name) in [
            (ROOM_WALL, "Paint white matte"),
            (ROOM_FLOOR, "Laminate oak"),
            (ROOM_CEILING, "Ceiling white matte"),
            (ROOM_FRAME, "Plastic white"),
            (ROOM_GLASS, "Glass clear"),
        ] {
            let record = library.get(id).unwrap_or_else(|| panic!("the standard library holds {id}"));
            assert_eq!(record.name(), name, "record {id} is the room default the constant names");
        }
    }
}
