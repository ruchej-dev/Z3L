//! Texture assets: the pictures under a library's `textures/` folder, as assets a person manages.
//!
//! A texture is a plain file — a PNG beside `library.json` — and a material's slots name it by a
//! path relative to the library. The asset itself has **no fixed role and no colour space** (U202,
//! ADR 0319): the same picture may be an albedo decor in one record (sRGB colour) and a normal map
//! in another (linear data), and which one it is is the slot that names it, never a property of the
//! file. [`TextureAsset`] therefore carries the file's place and the links that name it, each with
//! the slot it names it in.
//!
//! The assets are indexed from the libraries themselves — the embedded standard pictures, the
//! workspace's `textures/` folder and every connected external library's — so a picture that no
//! record names yet is still listed, and a library moved on disk is listed the same way.

use crate::catalog::{LibraryInfo, LibraryKind};
use crate::id::MaterialId;

/// Which slot of a material names a texture.
///
/// The slot is the link's, not the asset's: the same file can be a decor in one record and a normal
/// map in another (U202).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextureSlot {
    /// The albedo picture a base's decor names — sRGB colour.
    Decor,
    /// The tangent-space normal map a base names — linear data.
    Normal,
    /// The emission mask a Light names — sRGB colour multiplied into the emission.
    Mask,
}

impl TextureSlot {
    /// The stable word a report prints for the slot.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Decor => "decor",
            Self::Normal => "normal",
            Self::Mask => "mask",
        }
    }

    /// Whether the picture in this slot is sRGB-encoded colour rather than linear data.
    pub const fn is_colour(self) -> bool {
        !matches!(self, Self::Normal)
    }
}

/// One record that names a texture, and the slot it names it in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureLink {
    /// The material record that names the texture.
    pub material: MaterialId,
    /// The record's name, so a list reads as the workshop reads it.
    pub name: String,
    /// The slot the record names the texture in.
    pub slot: TextureSlot,
    /// The library the record itself belongs to (`decor` of a standard record, …).
    pub library: String,
}

/// One picture file under a library's `textures/` folder, with the records that name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureAsset {
    path: String,
    name: String,
    folder: String,
    source: usize,
    kind: LibraryKind,
    library: String,
    links: Vec<TextureLink>,
}

impl TextureAsset {
    /// The asset of `path` (relative to `info`'s library root, under `textures/`) with its links.
    pub(crate) fn new(path: &str, info: &LibraryInfo, links: Vec<TextureLink>) -> Self {
        let relative = path.strip_prefix("textures/").unwrap_or(path);
        let (folder, name) = match relative.rsplit_once('/') {
            Some((folder, name)) => (folder.to_owned(), name.to_owned()),
            None => (String::new(), relative.to_owned()),
        };
        Self {
            path: path.to_owned(),
            name,
            folder,
            source: info.index(),
            kind: info.kind().clone(),
            library: info.name().to_owned(),
            links,
        }
    }

    /// The path relative to the owning library's folder, `textures/…`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The file name a person reads.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The folder under `textures/` the file sits in, empty at the top.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The catalog source index of the library that owns the file.
    pub const fn source(&self) -> usize {
        self.source
    }

    /// Which kind of library owns the file.
    pub const fn kind(&self) -> &LibraryKind {
        &self.kind
    }

    /// The owning library's display name.
    pub fn library(&self) -> &str {
        &self.library
    }

    /// The records that name this file, in catalog order, each with its slot.
    pub fn links(&self) -> &[TextureLink] {
        &self.links
    }

    /// Whether a person may rename, move, replace or delete the file: only the workspace's own.
    pub const fn editable(&self) -> bool {
        matches!(self.kind, LibraryKind::Workspace)
    }
}

/// The `.png` files a `textures/` folder holds, relative to the library root (`textures/…`), sorted.
///
/// The walk is bounded in depth and in count so a hostile or half-synced folder cannot become an
/// unbounded listing; a missing folder is an empty list.
pub(crate) fn files_in(root: &std::path::Path) -> Vec<String> {
    const MAX_DEPTH: usize = 8;
    const MAX_FILES: usize = 4096;
    let textures = root.join(crate::store::TEXTURES_DIR);
    let mut out = Vec::new();
    let mut stack = vec![(textures, String::new(), 0usize)];
    while let Some((folder, prefix, depth)) = stack.pop() {
        if depth > MAX_DEPTH || out.len() >= MAX_FILES {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            let relative = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
            if kind.is_dir() {
                stack.push((entry.path(), relative, depth + 1));
            } else if kind.is_file()
                && std::path::Path::new(&name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
            {
                out.push(format!("{}/{}", crate::store::TEXTURES_DIR, relative));
                if out.len() >= MAX_FILES {
                    break;
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The links `records` place on `path`: every record naming the file in each slot it may name.
pub(crate) fn links_of<'a>(
    records: impl Iterator<Item = (&'a crate::material::Material, &'a str)>,
    path: &str,
) -> Vec<TextureLink> {
    let mut links = Vec::new();
    for (record, library) in records {
        let mut add = |slot: TextureSlot| {
            links.push(TextureLink {
                material: record.id(),
                name: record.name().to_owned(),
                slot,
                library: library.to_owned(),
            });
        };
        if let Some(base) = record.base() {
            if base.decor().is_some_and(|decor| decor.picture() == path) {
                add(TextureSlot::Decor);
            }
            if base.normal_map().is_some_and(|normal| normal.picture() == path) {
                add(TextureSlot::Normal);
            }
        }
        if record.light_block().and_then(crate::Light::mask) == Some(path) {
            add(TextureSlot::Mask);
        }
    }
    links
}
