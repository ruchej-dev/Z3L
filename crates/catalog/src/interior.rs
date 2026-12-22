//! The workspace's interior asset library: one origin-zero model per asset, filed by meaning (N45).
//!
//! The library is **not** a nomenclature package. A nomenclature package carries what a workshop
//! buys and sells — a kind, a price, a stock group, a commercial record; an interior asset is a
//! prop or a fixture the workshop *places*, and its home is the workspace beside `settings.json`
//! and `nomenclature/` (ADR 0367). The two share one idea and one format: an asset is a part
//! document under the contract of `crates/project/src/part.rs`, so a chair is one `.z3l` file whose
//! root is the world origin, and every scene instance of it names that one geometry source.
//!
//! ```text
//! interior/
//!   library.json       folders and asset records: one record per asset
//!   parts/<name>.z3l   the origin-zero part document of one asset
//!   thumbs/<name>.png  the optional picture a card draws
//! ```
//!
//! The record carries the metadata an instance and a card read: the semantic folder the asset is
//! filed in, its class, its contact planes (with their cutlines), its render material and an optional
//! thumbnail. The part document itself also carries the class and the contact planes on its root, so
//! a record promoted into a nomenclature package keeps the same geometry and meaning.
//!
//! An asset id is an [`ItemId`] in the reserved [`ItemId::INTERIOR_PACKAGE`]: a scene stores it on
//! an ordinary `Instance` node, so the document format does not move and four placed chairs share
//! one resolved part document. Promoting the asset to a nomenclature item copies the same part
//! bytes into the package and links the asset to that record (`linked_item`), after which the
//! scene's instances can name the commodity and the order package sees a bought line.
//!
//! Changes when: the record's fields, the folder tree or the folder layout changes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use model::{Appearance, ClassCode, ContactPlanes, ItemId};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::CatalogError;
use crate::part::{ContentHash, PartError, PartPath, PartRef};
use crate::slug::Slug;

/// The schema `library.json` declares, and the only one this build reads.
pub const INTERIOR_VERSION: u32 = 2;
/// The library's own file.
pub const LIBRARY_FILE: &str = "library.json";
/// The folder the part documents live in.
pub const PARTS_DIR: &str = "parts";
/// The folder the optional thumbnails live in.
pub const THUMBS_DIR: &str = "thumbs";
/// The longest name an asset may carry.
pub const MAX_ASSET_NAME_CHARS: usize = 120;
/// The deepest a semantic folder tree may nest.
pub const MAX_FOLDER_DEPTH: u16 = 16;
/// The most semantic folders one library may declare.
pub const MAX_ASSET_FOLDERS: usize = 256;
/// The most assets one library may hold.
pub const MAX_INTERIOR_ASSETS: usize = 100_000;

/// Why the interior asset library refused a file, a record or a write.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum InteriorError {
    /// A file could not be read.
    #[error("cannot read {path}: {reason}")]
    Read {
        /// The file that could not be read.
        path: PathBuf,
        /// The reason the operating system gave.
        reason: String,
    },
    /// A file could not be written.
    #[error("cannot write {path}: {reason}")]
    WriteFile {
        /// The file that could not be written.
        path: PathBuf,
        /// The reason the operating system gave.
        reason: String,
    },
    /// The library file is not the JSON this build reads.
    #[error("{path}: {reason}")]
    File {
        /// The file that was read.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// The library declares another schema.
    #[error("{path}: schema {found}, this build reads {expected}")]
    Version {
        /// The file that was read.
        path: PathBuf,
        /// The version found.
        found: u32,
        /// The version this build writes.
        expected: u32,
    },
    /// A required text is empty.
    #[error("{row} must not be empty")]
    Empty {
        /// The field that was empty.
        row: &'static str,
    },
    /// A text is longer than the limit.
    #[error("{text} is {length} characters, over the {limit} limit")]
    TooLong {
        /// The text that was refused.
        text: String,
        /// Its length.
        length: usize,
        /// The limit.
        limit: usize,
    },
    /// Two assets claim one id.
    #[error("asset {id} is listed twice")]
    DuplicateId {
        /// The repeated id.
        id: ItemId,
    },
    /// An id does not belong to the interior library's reserved package.
    #[error("{id} is not an interior asset id; an asset lives in package {}", ItemId::INTERIOR_PACKAGE)]
    WrongPackage {
        /// The refused id.
        id: ItemId,
    },
    /// Two semantic folders claim one slug.
    #[error("folder `{slug}` is declared twice")]
    DuplicateFolder {
        /// The repeated slug.
        slug: String,
    },
    /// An asset is filed in a folder the library does not declare.
    #[error("asset {asset} is filed in `{folder}`, which the library does not declare")]
    MissingFolder {
        /// The asset that names the folder.
        asset: ItemId,
        /// The folder slug.
        folder: String,
    },
    /// A folder names a parent the library does not declare.
    #[error("folder `{folder}` names parent `{parent}`, which the library does not declare")]
    MissingParent {
        /// The child folder.
        folder: String,
        /// The missing parent.
        parent: String,
    },
    /// A folder tree closes on itself.
    #[error("the folder tree loops at `{folder}`")]
    FolderCycle {
        /// The folder where the loop was found.
        folder: String,
    },
    /// A folder tree nests deeper than the limit.
    #[error("the folder tree is deeper than {limit} levels at `{folder}`")]
    FolderTooDeep {
        /// The folder that exceeded the limit.
        folder: String,
        /// The depth limit.
        limit: u16,
    },
    /// The library declares too many folders.
    #[error("the library declares {count} folders, over the {limit} limit")]
    FolderLimit {
        /// The count found.
        count: usize,
        /// The limit.
        limit: usize,
    },
    /// The library holds too many assets.
    #[error("the library holds {count} assets, over the {limit} limit")]
    AssetLimit {
        /// The count found.
        count: usize,
        /// The limit.
        limit: usize,
    },
    /// The next serial does not exceed the serials already used.
    #[error("the library's next serial {next} does not follow its highest asset serial {highest}")]
    BadNext {
        /// The stored next serial.
        next: u32,
        /// The highest serial an asset carries.
        highest: u32,
    },
    /// A path is not one an asset may store.
    #[error("{path} is not a {kind} path: {why}")]
    BadPath {
        /// The refused path.
        path: String,
        /// What the path names (`part` or `thumbnail`).
        kind: &'static str,
        /// Why it was refused.
        why: &'static str,
    },
    /// A part path or hash is not one a library may carry.
    #[error("{0}")]
    Part(#[from] PartError),
    /// The part document an asset names is not there.
    #[error("asset {asset} names part `{path}`, which the library does not carry")]
    PartMissing {
        /// The asset that names it.
        asset: ItemId,
        /// The path inside the library.
        path: String,
    },
    /// The part file's bytes do not match the hash the record declared.
    #[error("asset {asset} names part `{path}` with hash {declared}, but the file hashes to {found}")]
    PartHashMismatch {
        /// The asset that names it.
        asset: ItemId,
        /// The path inside the library.
        path: String,
        /// The hash the record declared.
        declared: String,
        /// The hash of the file on disk.
        found: String,
    },
    /// The thumbnail an asset names is not there.
    #[error("asset {asset} names thumbnail `{path}`, which the library does not carry")]
    ThumbnailMissing {
        /// The asset that names it.
        asset: ItemId,
        /// The path inside the library.
        path: String,
    },
    /// The asset id is not in the library.
    #[error("no interior asset has id {id}")]
    UnknownAsset {
        /// The id that was asked for.
        id: ItemId,
    },
    /// An asset cannot link to another interior asset or a built-in record.
    #[error("{item} is a built-in id, so it cannot be a nomenclature item an asset links to")]
    ReservedItem {
        /// The refused item id.
        item: ItemId,
    },
    /// The catalogue holds no record of that id.
    #[error("the nomenclature directory holds no item {item}")]
    UnknownItem {
        /// The missing item id.
        item: ItemId,
    },
    /// No connected package carries that number.
    #[error("no connected nomenclature package carries number {id}")]
    PackageNotFound {
        /// The missing package number.
        id: u32,
    },
    /// The write needs a package name when it creates an item.
    #[error("creating a nomenclature item needs the workshop package folder it is written into")]
    MissingPackage,
    /// The nomenclature directory refused the write.
    #[error("{0}")]
    Catalogue(#[from] crate::write::WriteError),
    /// The nomenclature directory could not be read.
    #[error("{0}")]
    Load(#[from] crate::source::LoadError),
    /// The record itself is refused by the catalogue rules.
    #[error("{0}")]
    Record(#[from] CatalogError),
}

/// One semantic folder of the asset tree: a word a maker looks under, never a behaviour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetFolder {
    slug: Slug,
    label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<Slug>,
}

impl AssetFolder {
    /// A root folder.
    pub fn new(slug: Slug, label: impl Into<String>) -> Result<Self, InteriorError> {
        let label = label.into();
        check_label(&label)?;
        Ok(Self { slug, label, parent: None })
    }

    /// The same folder under `parent`.
    #[must_use]
    pub fn under(mut self, parent: Slug) -> Self {
        self.parent = Some(parent);
        self
    }

    /// The folder's slug.
    pub const fn slug(&self) -> &Slug {
        &self.slug
    }

    /// The name a person reads.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The parent folder, when it is not a root.
    pub const fn parent(&self) -> Option<&Slug> {
        self.parent.as_ref()
    }
}

/// The semantic folders a fresh library starts with: the families an interior scene places.
pub const DEFAULT_ASSET_FOLDERS: &[(&str, &str)] = &[
    ("seating", "Seating"),
    ("tables", "Tables"),
    ("lighting", "Lighting"),
    ("fixtures", "Fixtures"),
    ("appliances", "Appliances"),
    ("decor", "Decor"),
    ("textiles", "Textiles"),
    ("other", "Other"),
];

/// The starter folder rows, or the sentence when the built-in list is malformed.
pub fn default_folders() -> Result<Vec<AssetFolder>, InteriorError> {
    DEFAULT_ASSET_FOLDERS.iter().map(|(slug, label)| AssetFolder::new(Slug::new(*slug)?, *label)).collect()
}

/// One interior asset: one origin-zero model and the metadata a card and an instance read.
#[derive(Clone, Debug, PartialEq)]
pub struct InteriorAsset {
    id: ItemId,
    name: String,
    folder: Slug,
    class: Option<ClassCode>,
    contact_planes: Option<ContactPlanes>,
    render_material: Option<Appearance>,
    thumbnail: Option<PartPath>,
    part: PartRef,
    linked_item: Option<ItemId>,
}

/// Serialized form of an asset; validation happens in its `TryFrom`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssetWire {
    id: ItemId,
    name: String,
    folder: Slug,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    class: Option<ClassCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    contact_planes: Option<ContactPlanes>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    render_material: Option<Appearance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    thumbnail: Option<PartPath>,
    part: PartRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    linked_item: Option<ItemId>,
}

impl TryFrom<AssetWire> for InteriorAsset {
    type Error = InteriorError;

    fn try_from(wire: AssetWire) -> Result<Self, Self::Error> {
        if !wire.id.is_interior_asset() {
            return Err(InteriorError::WrongPackage { id: wire.id });
        }
        check_name(&wire.name)?;
        let part = wire.part.path().as_str();
        if !part.starts_with(&format!("{PARTS_DIR}/")) {
            return Err(InteriorError::BadPath {
                path: part.to_owned(),
                kind: "part",
                why: "an asset part lives under `parts/`",
            });
        }
        if let Some(thumbnail) = &wire.thumbnail
            && !thumbnail.as_str().starts_with(&format!("{THUMBS_DIR}/"))
        {
            return Err(InteriorError::BadPath {
                path: thumbnail.as_str().to_owned(),
                kind: "thumbnail",
                why: "an asset thumbnail lives under `thumbs/`",
            });
        }
        if let Some(item) = wire.linked_item
            && item.is_built_in()
        {
            return Err(InteriorError::ReservedItem { item });
        }
        Ok(Self {
            id: wire.id,
            name: wire.name,
            folder: wire.folder,
            class: wire.class,
            contact_planes: wire.contact_planes,
            render_material: wire.render_material,
            thumbnail: wire.thumbnail,
            part: wire.part,
            linked_item: wire.linked_item,
        })
    }
}

impl From<&InteriorAsset> for AssetWire {
    fn from(asset: &InteriorAsset) -> Self {
        Self {
            id: asset.id,
            name: asset.name.clone(),
            folder: asset.folder.clone(),
            class: asset.class,
            contact_planes: asset.contact_planes.clone(),
            render_material: asset.render_material,
            thumbnail: asset.thumbnail.clone(),
            part: asset.part.clone(),
            linked_item: asset.linked_item,
        }
    }
}

impl InteriorAsset {
    /// Builds an asset record, validating its id, name, part path and linked item.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: ItemId,
        name: impl Into<String>,
        folder: Slug,
        class: Option<ClassCode>,
        contact_planes: Option<ContactPlanes>,
        render_material: Option<Appearance>,
        thumbnail: Option<PartPath>,
        part: PartRef,
        linked_item: Option<ItemId>,
    ) -> Result<Self, InteriorError> {
        let wire = AssetWire {
            id,
            name: name.into(),
            folder,
            class,
            contact_planes,
            render_material,
            thumbnail,
            part,
            linked_item,
        };
        Self::try_from(wire)
    }

    /// The asset's id: an [`ItemId`] in the reserved interior package.
    pub const fn id(&self) -> ItemId {
        self.id
    }

    /// The name a person reads.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The semantic folder the asset is filed in.
    pub const fn folder(&self) -> &Slug {
        &self.folder
    }

    /// The class the asset's instances carry.
    pub const fn class(&self) -> Option<ClassCode> {
        self.class
    }

    /// The contact planes, with their cutlines, the asset brings when it is placed (H3, H4, U215).
    pub const fn contact_planes(&self) -> Option<&ContactPlanes> {
        self.contact_planes.as_ref()
    }

    /// The render appearance the asset is made of.
    pub const fn render_material(&self) -> Option<Appearance> {
        self.render_material
    }

    /// The optional thumbnail the card draws.
    pub fn thumbnail(&self) -> Option<&PartPath> {
        self.thumbnail.as_ref()
    }

    /// The origin-zero part document the asset's geometry comes from.
    pub const fn part(&self) -> &PartRef {
        &self.part
    }

    /// The nomenclature item the asset was promoted to or linked with, when one was.
    pub const fn linked_item(&self) -> Option<ItemId> {
        self.linked_item
    }

    /// The same record linked to `item`.
    fn with_linked_item(mut self, item: ItemId) -> Self {
        self.linked_item = Some(item);
        self
    }
}

/// One library snapshot: its folder tree, its assets and the next serial it may hand out.
#[derive(Clone, Debug, PartialEq)]
pub struct InteriorLibrary {
    folders: Vec<AssetFolder>,
    assets: BTreeMap<ItemId, InteriorAsset>,
    next: u32,
}

impl Default for InteriorLibrary {
    fn default() -> Self {
        Self::empty()
    }
}

impl InteriorLibrary {
    /// A library with the starter semantic folders and no assets.
    pub fn empty() -> Self {
        let folders = default_folders().unwrap_or_default();
        Self { folders, assets: BTreeMap::new(), next: 1 }
    }

    /// Builds a validated library from its rows.
    pub fn new(folders: Vec<AssetFolder>, assets: Vec<InteriorAsset>, next: u32) -> Result<Self, InteriorError> {
        validate_folders(&folders)?;
        if assets.len() > MAX_INTERIOR_ASSETS {
            return Err(InteriorError::AssetLimit { count: assets.len(), limit: MAX_INTERIOR_ASSETS });
        }
        let known: BTreeSet<&str> = folders.iter().map(|folder| folder.slug.as_str()).collect();
        let mut map = BTreeMap::new();
        let mut highest = 0u32;
        for asset in assets {
            if map.contains_key(&asset.id) {
                return Err(InteriorError::DuplicateId { id: asset.id });
            }
            if !known.contains(asset.folder.as_str()) {
                return Err(InteriorError::MissingFolder { asset: asset.id, folder: asset.folder.to_string() });
            }
            highest = highest.max(asset.id.serial());
            map.insert(asset.id, asset);
        }
        let next = next.max(1);
        if next <= highest {
            return Err(InteriorError::BadNext { next, highest });
        }
        Ok(Self { folders, assets: map, next })
    }

    /// Every folder row, in declaration order.
    pub fn folders(&self) -> &[AssetFolder] {
        &self.folders
    }

    /// Every asset, in id order.
    pub fn assets(&self) -> impl Iterator<Item = &InteriorAsset> {
        self.assets.values()
    }

    /// How many assets the library holds.
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Whether the library holds no asset.
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }

    /// The asset with `id`, when the library holds one.
    pub fn asset(&self, id: ItemId) -> Option<&InteriorAsset> {
        self.assets.get(&id)
    }

    /// The assets filed directly under `folder`.
    pub fn assets_in(&self, folder: &str) -> impl Iterator<Item = &InteriorAsset> {
        self.assets.values().filter(move |asset| asset.folder.as_str() == folder)
    }

    /// The next serial a new asset takes.
    pub const fn next_serial(&self) -> u32 {
        self.next
    }

    /// The part reference of the asset `id`, for the engine's resolver.
    pub fn part_of(&self, id: ItemId) -> Option<&PartRef> {
        self.assets.get(&id).map(InteriorAsset::part)
    }

    /// The contact planes of the asset `id`.
    pub fn contact_planes_of(&self, id: ItemId) -> Option<&ContactPlanes> {
        self.assets.get(&id).and_then(InteriorAsset::contact_planes)
    }

    /// The class of the asset `id`.
    pub fn class_of(&self, id: ItemId) -> Option<ClassCode> {
        self.assets.get(&id).and_then(InteriorAsset::class)
    }

    /// The render material of the asset `id`.
    pub fn render_material_of(&self, id: ItemId) -> Option<Appearance> {
        self.assets.get(&id).and_then(InteriorAsset::render_material)
    }

    /// The nomenclature item the asset `id` is linked to, when it is.
    pub fn linked_item_of(&self, id: ItemId) -> Option<ItemId> {
        self.assets.get(&id).and_then(InteriorAsset::linked_item)
    }

    /// The same library with one asset added, moving the next serial past it.
    fn with_asset(mut self, asset: InteriorAsset) -> Result<Self, InteriorError> {
        if self.assets.contains_key(&asset.id) {
            return Err(InteriorError::DuplicateId { id: asset.id });
        }
        self.next = self.next.max(asset.id.serial().saturating_add(1));
        self.assets.insert(asset.id, asset);
        Ok(self)
    }

    /// The same library with one asset linked to a nomenclature item.
    fn with_link(mut self, asset: ItemId, item: ItemId) -> Result<Self, InteriorError> {
        let existing = self.assets.get(&asset).cloned().ok_or(InteriorError::UnknownAsset { id: asset })?;
        self.assets.insert(asset, existing.with_linked_item(item));
        Ok(self)
    }
}

/// Serialized form of the library file.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LibraryWire {
    version: u32,
    next: u32,
    folders: Vec<AssetFolder>,
    assets: Vec<AssetWire>,
}

/// What one save-from-selection hands the library: the metadata and the part bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetDraft {
    /// The name a person reads.
    pub name: String,
    /// The semantic folder slug the asset is filed under.
    pub folder: Slug,
    /// The class the instances carry.
    pub class: Option<ClassCode>,
    /// The contact planes and cutlines the asset brings.
    pub contact_planes: Option<ContactPlanes>,
    /// The render appearance the asset is made of.
    pub render_material: Option<Appearance>,
    /// The measured box of the part document, kept as the instance fallback.
    pub bounds: Option<model::Bounds>,
    /// The origin-zero part document's bytes.
    pub part: Vec<u8>,
    /// The optional thumbnail's bytes (PNG).
    pub thumbnail: Option<Vec<u8>>,
}

/// What a promotion or link did.
#[derive(Clone, Debug, PartialEq)]
pub struct Promoted {
    /// The nomenclature item the asset now names.
    pub item: ItemId,
    /// Whether the item was created rather than linked to an existing one.
    pub created: bool,
    /// The library after the asset record was linked.
    pub library: InteriorLibrary,
}

/// What one promotion asks: link to an existing item, or create one in a workshop package.
#[derive(Clone, Debug, PartialEq)]
pub struct PromoteRequest {
    /// The asset to promote or link.
    pub asset: ItemId,
    /// An existing nomenclature item to link to; `None` creates a new one.
    pub item: Option<ItemId>,
    /// The workshop package folder the new item is written into (ignored when linking).
    pub package: Option<String>,
    /// The kind of the new item (ignored when linking).
    pub kind: Option<crate::kind::KindCode>,
    /// The name of the new item (ignored when linking).
    pub name: Option<String>,
    /// The slug of the new item (ignored when linking).
    pub slug: Option<String>,
    /// The new item's properties (ignored when linking).
    pub props: crate::property::PropertySet,
}

/// The folder a workspace's interior asset library lives in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InteriorStore {
    root: PathBuf,
}

impl InteriorStore {
    /// The store in `root`, the `interior/` folder beside the workspace settings.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder this store reads and writes.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The library's own file.
    pub fn library_path(&self) -> PathBuf {
        self.root.join(LIBRARY_FILE)
    }

    /// The folder the part documents live in.
    pub fn parts_dir(&self) -> PathBuf {
        self.root.join(PARTS_DIR)
    }

    /// The folder the thumbnails live in.
    pub fn thumbs_dir(&self) -> PathBuf {
        self.root.join(THUMBS_DIR)
    }

    /// Reads the library, or an empty one with the starter folders when no file exists yet.
    ///
    /// A file that is present but broken is a named refusal, never a silently empty library.
    pub fn read(&self) -> Result<InteriorLibrary, InteriorError> {
        let path = self.library_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(InteriorLibrary::empty()),
            Err(error) => return Err(InteriorError::Read { path, reason: error.to_string() }),
        };
        let wire: LibraryWire = serde_json::from_str(&text)
            .map_err(|error| InteriorError::File { path: path.clone(), reason: error.to_string() })?;
        if wire.version != INTERIOR_VERSION {
            return Err(InteriorError::Version { path, found: wire.version, expected: INTERIOR_VERSION });
        }
        let assets = wire
            .assets
            .into_iter()
            .map(InteriorAsset::try_from)
            .collect::<Result<Vec<_>, InteriorError>>()
            .map_err(|error| InteriorError::File { path: path.clone(), reason: error.to_string() })?;
        let library = InteriorLibrary::new(wire.folders, assets, wire.next)
            .map_err(|error| InteriorError::File { path: path.clone(), reason: error.to_string() })?;
        self.check_files(&library)?;
        Ok(library)
    }

    /// Checks that every asset's part and thumbnail exist and match their record.
    fn check_files(&self, library: &InteriorLibrary) -> Result<(), InteriorError> {
        for asset in library.assets() {
            let part_path = asset.part().path().as_str();
            let file = self.root.join(part_path);
            let bytes = match fs::read(&file) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(InteriorError::PartMissing { asset: asset.id(), path: part_path.to_owned() });
                }
                Err(error) => return Err(InteriorError::Read { path: file, reason: error.to_string() }),
            };
            let found = ContentHash::of_bytes(&bytes);
            if &found != asset.part().hash() {
                return Err(InteriorError::PartHashMismatch {
                    asset: asset.id(),
                    path: part_path.to_owned(),
                    declared: asset.part().hash().as_str().to_owned(),
                    found: found.as_str().to_owned(),
                });
            }
            if let Some(thumbnail) = asset.thumbnail() {
                let file = self.root.join(thumbnail.as_str());
                if !file.is_file() {
                    return Err(InteriorError::ThumbnailMissing {
                        asset: asset.id(),
                        path: thumbnail.as_str().to_owned(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Writes the library file atomically, validating it and the files it names first.
    pub fn write(&self, library: &InteriorLibrary) -> Result<(), InteriorError> {
        let rebuilt =
            InteriorLibrary::new(library.folders.clone(), library.assets.values().cloned().collect(), library.next)?;
        self.check_files(&rebuilt)?;
        self.write_library(&rebuilt)
    }

    /// Writes the library file without the file check, for a save that just wrote its files.
    fn write_library(&self, library: &InteriorLibrary) -> Result<(), InteriorError> {
        let wire = LibraryWire {
            version: INTERIOR_VERSION,
            next: library.next,
            folders: library.folders.clone(),
            assets: library.assets.values().map(AssetWire::from).collect(),
        };
        let mut text = serde_json::to_string_pretty(&wire)
            .map_err(|error| InteriorError::File { path: self.library_path(), reason: error.to_string() })?;
        text.push('\n');
        write_atomically(&self.library_path(), text.as_bytes())
    }

    /// Saves one asset from a scene selection: its part document, optional thumbnail and record.
    ///
    /// The part and the thumbnail land first and `library.json` last, so a reader sees one change
    /// after every file it names is in place. The asset is one origin-zero part document shared by
    /// every instance that will name it.
    pub fn save_asset(
        &self,
        library: &InteriorLibrary,
        draft: &AssetDraft,
    ) -> Result<(InteriorLibrary, ItemId), InteriorError> {
        check_name(&draft.name)?;
        if library.assets.len() >= MAX_INTERIOR_ASSETS {
            return Err(InteriorError::AssetLimit { count: library.assets.len(), limit: MAX_INTERIOR_ASSETS });
        }
        if !library.folders().iter().any(|folder| folder.slug() == &draft.folder) {
            return Err(InteriorError::MissingFolder {
                asset: ItemId::new(ItemId::INTERIOR_PACKAGE, library.next).unwrap_or(ItemId::FIRST),
                folder: draft.folder.to_string(),
            });
        }
        if draft.part.is_empty() {
            return Err(InteriorError::Empty { row: "an asset part document" });
        }
        let serial = library.next;
        let id =
            ItemId::new(ItemId::INTERIOR_PACKAGE, serial).ok_or(InteriorError::Empty { row: "an asset serial" })?;
        let stem = free_stem(self, &draft.name, serial);
        let part_path = PartPath::new(format!("{PARTS_DIR}/{stem}.z3l"))?;
        let hash = ContentHash::of_bytes(&draft.part);
        write_atomically(&self.root.join(part_path.as_str()), &draft.part)?;
        let thumbnail = match &draft.thumbnail {
            Some(bytes) => {
                let path = PartPath::new(format!("{THUMBS_DIR}/{stem}.png"))?;
                write_atomically(&self.root.join(path.as_str()), bytes)?;
                Some(path)
            }
            None => None,
        };
        let part = PartRef::new(part_path, hash, draft.bounds);
        let asset = InteriorAsset::new(
            id,
            draft.name.clone(),
            draft.folder.clone(),
            draft.class,
            draft.contact_planes.clone(),
            draft.render_material,
            thumbnail,
            part,
            None,
        )?;
        let next = library.clone().with_asset(asset)?;
        self.write_library(&next)?;
        Ok((next, id))
    }

    /// Promotes an asset to a nomenclature item, or links it to an existing one.
    ///
    /// The commodity and the asset share the same part document: the asset's bytes are copied into
    /// the workshop package under a free name (an identical file already there is reused) and the
    /// record's `PartRef` hashes the same bytes. The asset record keeps the item id in `linked_item`,
    /// so instantiating the asset afterwards names the commodity and the order package sees a bought
    /// line. The catalogue write happens first and the library record last.
    pub fn promote(
        &self,
        catalogue_root: &Path,
        library: &InteriorLibrary,
        request: &PromoteRequest,
    ) -> Result<Promoted, InteriorError> {
        let asset = library.asset(request.asset).cloned().ok_or(InteriorError::UnknownAsset { id: request.asset })?;
        let part_path = asset.part().path().as_str();
        let file = self.root.join(part_path);
        let bytes =
            fs::read(&file).map_err(|error| InteriorError::Read { path: file.clone(), reason: error.to_string() })?;
        let hash = ContentHash::of_bytes(&bytes);
        if &hash != asset.part().hash() {
            return Err(InteriorError::PartHashMismatch {
                asset: asset.id(),
                path: part_path.to_owned(),
                declared: asset.part().hash().as_str().to_owned(),
                found: hash.as_str().to_owned(),
            });
        }
        let source = self.root.join(part_path);
        let mut writer = crate::write::FolderWriter::open(catalogue_root)?;
        let snapshot = writer.snapshot()?;
        let (item_id, created) = match request.item {
            Some(item) => {
                let record = snapshot.item(item).ok_or(InteriorError::UnknownItem { item })?;
                let package = package_of(catalogue_root, item.package())?;
                if record.part().map(PartRef::hash) != Some(&hash) {
                    writer.attach_part(&package, record, &source, &bytes)?;
                }
                (item, false)
            }
            None => {
                let package = request.package.clone().ok_or(InteriorError::MissingPackage)?;
                let kind = request.kind.ok_or(InteriorError::Empty { row: "a promoted item's kind" })?;
                let name = request.name.clone().ok_or(InteriorError::Empty { row: "a promoted item's name" })?;
                let slug =
                    Slug::new(request.slug.clone().ok_or(InteriorError::Empty { row: "a promoted item's slug" })?)?;
                let manifest = crate::source::FolderSource::at(catalogue_root).manifest(&package)?;
                let serial = snapshot
                    .items()
                    .filter(|record| record.id().package() == manifest.id)
                    .map(|record| record.id().serial())
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or(InteriorError::Empty { row: "a package serial" })?;
                let item =
                    ItemId::new(manifest.id, serial).ok_or(InteriorError::Empty { row: "a promoted item id" })?;
                let mut record = crate::item::NomenclatureItem::new(item, kind, name, slug, request.props.clone())?;
                if let Some(class) = asset.class() {
                    record = record.classed_as(class);
                }
                if let Some(appearance) = asset.render_material() {
                    record = record.with_appearance(appearance);
                }
                writer.attach_part(&package, &record, &source, &bytes)?;
                (item, true)
            }
        };
        writer.close();
        let next = library.clone().with_link(asset.id(), item_id)?;
        self.write_library(&next)?;
        Ok(Promoted { item: item_id, created, library: next })
    }
}

/// The connected package folder whose manifest carries `package_id`.
fn package_of(catalogue_root: &Path, package_id: u32) -> Result<String, InteriorError> {
    let source = crate::source::FolderSource::at(catalogue_root);
    for name in source.packages()? {
        let manifest = source.manifest(&name)?;
        if manifest.id == package_id {
            return Ok(name);
        }
    }
    Err(InteriorError::PackageNotFound { id: package_id })
}

/// Reads one library from a folder, for a caller that only has the folder path.
pub fn read_library(root: &Path) -> Result<InteriorLibrary, InteriorError> {
    InteriorStore::at(root).read()
}

/// Checks a name: non-empty, not only whitespace, within the limit.
fn check_name(name: &str) -> Result<(), InteriorError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(InteriorError::Empty { row: "an asset name" });
    }
    let length = name.chars().count();
    if length > MAX_ASSET_NAME_CHARS {
        return Err(InteriorError::TooLong { text: name.to_owned(), length, limit: MAX_ASSET_NAME_CHARS });
    }
    Ok(())
}

/// Checks a folder label.
fn check_label(label: &str) -> Result<(), InteriorError> {
    if label.trim().is_empty() {
        return Err(InteriorError::Empty { row: "a folder label" });
    }
    let length = label.chars().count();
    if length > MAX_ASSET_NAME_CHARS {
        return Err(InteriorError::TooLong { text: label.to_owned(), length, limit: MAX_ASSET_NAME_CHARS });
    }
    Ok(())
}

/// Validates the folder tree: unique slugs, existing parents, no cycle and bounded depth.
fn validate_folders(folders: &[AssetFolder]) -> Result<(), InteriorError> {
    if folders.len() > MAX_ASSET_FOLDERS {
        return Err(InteriorError::FolderLimit { count: folders.len(), limit: MAX_ASSET_FOLDERS });
    }
    let mut by_slug: BTreeMap<&str, &AssetFolder> = BTreeMap::new();
    for folder in folders {
        check_label(folder.label())?;
        if by_slug.insert(folder.slug().as_str(), folder).is_some() {
            return Err(InteriorError::DuplicateFolder { slug: folder.slug().to_string() });
        }
    }
    for folder in folders {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        seen.insert(folder.slug().as_str());
        let mut current = folder;
        let mut depth = 1u16;
        while let Some(parent) = current.parent() {
            if !seen.insert(parent.as_str()) {
                return Err(InteriorError::FolderCycle { folder: folder.slug().to_string() });
            }
            let Some(row) = by_slug.get(parent.as_str()) else {
                return Err(InteriorError::MissingParent {
                    folder: current.slug().to_string(),
                    parent: parent.to_string(),
                });
            };
            depth = depth.saturating_add(1);
            if depth > MAX_FOLDER_DEPTH {
                return Err(InteriorError::FolderTooDeep {
                    folder: folder.slug().to_string(),
                    limit: MAX_FOLDER_DEPTH,
                });
            }
            current = row;
        }
    }
    Ok(())
}

/// A free file stem for one asset, derived from its name and never colliding with a file already
/// in the parts folder.
fn free_stem(store: &InteriorStore, name: &str, serial: u32) -> String {
    let mut stem = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            stem.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !stem.is_empty() {
            stem.push('-');
            last_dash = true;
        }
    }
    let stem = stem.trim_matches('-').to_owned();
    let base = if stem.is_empty() { format!("asset-{serial}") } else { stem };
    let mut candidate = base.clone();
    let mut suffix = 1u32;
    while store.parts_dir().join(format!("{candidate}.z3l")).exists() {
        suffix = suffix.saturating_add(1);
        candidate = format!("{base}-{serial}-{suffix}");
    }
    candidate
}

/// Writes `bytes` to a temporary sibling, flushes it and renames it over `target`.
fn write_atomically(target: &Path, bytes: &[u8]) -> Result<(), InteriorError> {
    let parent = target
        .parent()
        .ok_or_else(|| InteriorError::WriteFile { path: target.to_path_buf(), reason: "no folder".to_owned() })?;
    fs::create_dir_all(parent).map_err(|error| refused(parent, &error))?;
    let name = target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let temporary = parent.join(format!(".{name}.tmp"));
    {
        let mut file = fs::File::create(&temporary).map_err(|error| refused(&temporary, &error))?;
        file.write_all(bytes).map_err(|error| refused(&temporary, &error))?;
        file.sync_all().map_err(|error| refused(&temporary, &error))?;
    }
    match fs::rename(&temporary, target) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            Err(refused(target, &error))
        }
    }
}

/// One refusal the operating system gave, naming the file it was about.
fn refused(path: &Path, error: &io::Error) -> InteriorError {
    InteriorError::WriteFile { path: path.to_path_buf(), reason: error.to_string() }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::source::CatalogueSource;

    /// A scratch folder removed on drop, as the crate's other writer tests use.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or(0);
            let path = std::env::temp_dir().join(format!("catalog-interior-{tag}-{}-{nanos}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("a scratch folder");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn part_bytes(name: &str) -> Vec<u8> {
        let root = model::Container::new(model::Id::new(1).expect("id"), name, model::Placement::IDENTITY, Vec::new());
        project_bytes(model::Project::new(root).expect("a project"))
    }

    fn project_bytes(project: model::Project) -> Vec<u8> {
        // The part-document contract is checked in the shell; the library only stores the bytes.
        serde_json::to_vec(&project).expect("bytes")
    }

    fn draft(name: &str, folder: &str) -> AssetDraft {
        AssetDraft {
            name: name.to_owned(),
            folder: Slug::new(folder).expect("a slug"),
            class: None,
            contact_planes: None,
            render_material: None,
            bounds: None,
            part: part_bytes(name),
            thumbnail: None,
        }
    }

    #[test]
    fn a_chair_is_saved_at_the_origin_filed_in_a_folder_and_read_back() {
        let root = TempDir::new("save");
        let root = root.0.clone();
        let store = InteriorStore::at(&root);
        let library = store.read().expect("an empty library");
        let (library, chair) = store.save_asset(&library, &draft("Dining chair", "seating")).expect("save");
        assert!(chair.is_interior_asset());
        assert_eq!(library.asset(chair).map(InteriorAsset::name), Some("Dining chair"));
        assert_eq!(library.asset(chair).map(|a| a.folder().as_str()), Some("seating"));
        assert!(root.join(library.asset(chair).expect("asset").part().path().as_str()).is_file());
        let reloaded = store.read().expect("reload");
        assert_eq!(reloaded, library);
        assert_eq!(reloaded.assets_in("seating").count(), 1);
        // A second asset with the same name gets a free part path and the next serial.
        let (library, second) = store.save_asset(&reloaded, &draft("Dining chair", "seating")).expect("save again");
        assert_ne!(chair, second);
        assert_ne!(
            library.asset(chair).map(|a| a.part().path().clone()),
            library.asset(second).map(|a| a.part().path().clone())
        );
    }

    /// A workshop catalogue folder with one connected package numbered 7 and one kind that takes no
    /// properties, so a promotion has a package to write its item into.
    fn workshop_catalogue() -> TempDir {
        let root = TempDir::new("catalogue");
        std::fs::create_dir_all(root.0.join("packages/shop/items")).expect("the package");
        std::fs::write(root.0.join("directory.json"), r#"{"version":1,"packages":["shop"]}"#).expect("the listing");
        std::fs::write(root.0.join("packages/shop/manifest.json"), r#"{"version":2,"id":7,"name":"Shop"}"#)
            .expect("the manifest");
        std::fs::write(
            root.0.join("packages/shop/registry.json"),
            r#"{"version":2,"kinds":[{"code":1,"slug":"sink","label":"Sink","accepts":[],"required":[]}]}"#,
        )
        .expect("the registry");
        root
    }

    #[test]
    fn promoting_an_asset_creates_or_links_a_nomenclature_item_with_the_same_part() {
        let root = TempDir::new("promote");
        let store = InteriorStore::at(&root.0);
        let library = store.read().expect("an empty library");
        let (library, asset) = store.save_asset(&library, &draft("Sink 600", "fixtures")).expect("save");
        let catalogue = workshop_catalogue();
        let promoted = store
            .promote(
                &catalogue.0,
                &library,
                &PromoteRequest {
                    asset,
                    item: None,
                    package: Some("shop".to_owned()),
                    kind: Some(crate::kind::KindCode::new(1).expect("a kind")),
                    name: Some("Sink 600".to_owned()),
                    slug: Some("sink-600".to_owned()),
                    props: Default::default(),
                },
            )
            .expect("the item is created");
        assert!(promoted.created);
        assert_eq!(promoted.item.package(), 7);
        assert_eq!(promoted.library.linked_item_of(asset), Some(promoted.item));
        let snapshot = crate::source::FolderSource::at(&catalogue.0).snapshot().expect("the directory reads");
        let record = snapshot.item(promoted.item).expect("the record is there");
        let asset_part = promoted.library.asset(asset).expect("the asset").part().clone();
        assert_eq!(record.part().map(PartRef::hash), Some(asset_part.hash()), "the item shares the asset's part");
        let part_file = catalogue.0.join("packages/shop").join(record.part().expect("a part").path().as_str());
        let bytes = std::fs::read(&part_file).expect("the part is in the package");
        assert_eq!(ContentHash::of_bytes(&bytes), *asset_part.hash());
        // A second asset links to that existing item without creating another record.
        let (library, second) = store.save_asset(&promoted.library, &draft("Sink 600 copy", "fixtures")).expect("save");
        let linked = store
            .promote(
                &catalogue.0,
                &library,
                &PromoteRequest {
                    asset: second,
                    item: Some(promoted.item),
                    package: None,
                    kind: None,
                    name: None,
                    slug: None,
                    props: Default::default(),
                },
            )
            .expect("the item links");
        assert!(!linked.created);
        assert_eq!(linked.item, promoted.item);
        assert_eq!(linked.library.linked_item_of(second), Some(promoted.item));
    }

    #[test]
    fn corrupt_metadata_is_a_named_refusal() {
        let root = TempDir::new("corrupt");
        let root = root.0.clone();
        let store = InteriorStore::at(&root);
        std::fs::create_dir_all(&root).expect("the folder");
        // A schema this build does not read.
        std::fs::write(store.library_path(), r#"{"version":99,"next":1,"folders":[],"assets":[]}"#).expect("write");
        assert!(matches!(store.read(), Err(InteriorError::Version { found: 99, .. })));
        // Unknown fields are refused rather than ignored.
        std::fs::write(store.library_path(), r#"{"version":1,"next":1,"folders":[],"assets":[],"extra":1}"#)
            .expect("write");
        assert!(matches!(store.read(), Err(InteriorError::File { .. })));
        // A folder cycle is refused by name.
        let cyclic = LibraryWire {
            version: INTERIOR_VERSION,
            next: 1,
            folders: vec![
                AssetFolder::new(Slug::new("a").expect("a"), "A").expect("a").under(Slug::new("b").expect("b")),
                AssetFolder::new(Slug::new("b").expect("b"), "B").expect("b").under(Slug::new("a").expect("a")),
            ],
            assets: Vec::new(),
        };
        std::fs::write(store.library_path(), serde_json::to_string(&cyclic).expect("json")).expect("write");
        assert!(matches!(store.read(), Err(InteriorError::File { reason, .. }) if reason.contains("loops")));
        // A part file whose bytes moved is refused by its hash.
        let fresh = TempDir::new("hash");
        let fresh = fresh.0.clone();
        let store = InteriorStore::at(&fresh);
        let library = store.read().expect("empty");
        let (library, id) = store.save_asset(&library, &draft("Sink", "fixtures")).expect("save");
        let path = fresh.join(library.asset(id).expect("asset").part().path().as_str());
        std::fs::write(&path, b"changed bytes").expect("tamper");
        assert!(matches!(store.read(), Err(InteriorError::PartHashMismatch { asset, .. }) if asset == id));
    }
}
