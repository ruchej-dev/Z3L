//! Where a directory is written: one writer, one lock, and the revision moved last.
//!
//! The reader is [`crate::FolderSource`]; this is its only writer (`docs/domain/nomenclature.md`
//! §14). Three rules are the whole of it:
//!
//! - **one writer at a time**, guarded by the `lock` file: a second writer refuses instead of
//!   racing, and the reader never locks;
//! - **nothing is written that the reader would refuse**: the candidate directory is built and
//!   validated with the same rows the loader uses, so a save either lands whole or leaves the folder
//!   exactly as it was;
//! - **the revision moves last**: the record is written first and the package's manifest — which the
//!   reader's stamp watches — last, so a window polling the folder sees one change, after every file
//!   of the write is in place, and never reads a half-written package (`§13`).
//!
//! Every write is one file: a temporary sibling, then a rename over the target, so a failure in the
//! middle leaves the old file whole.
//!
//! The verbs are the record ([`FolderWriter::save_item`]), the connected list
//! ([`FolderWriter::connect`], [`FolderWriter::disconnect`]) and the package's own travel
//! ([`FolderWriter::export_package`], [`FolderWriter::import_package`]). A package is its folder, so a
//! copy of the folder is the whole of an export and the import is the same copy in the other
//! direction (`§12`); only the connected list decides what a reader loads, which is why it is the
//! last file each of those writes touches.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::catalogue::Catalogue;
use crate::error::CatalogError;
use crate::item::NomenclatureItem;
use crate::overlay::Overlay;
use crate::rule::RuleTable;
use crate::source::{CatalogueSource, CatalogueWire, FolderSource, LoadError, Revision};
use crate::wire::{
    CATALOGUE_VERSION, ItemWire, MANIFEST_VERSION, ManifestWire, OverlayWire, RegistryWire, RuleTableWire,
};

/// The lock file one writer holds, in the directory's root.
const LOCK_FILE: &str = "lock";
/// The file that lists the connected packages.
const DIRECTORY_FILE: &str = "directory.json";
/// The folder a package's records live in.
const PACKAGES_DIR: &str = "packages";
/// The manifest of one package.
const MANIFEST_FILE: &str = "manifest.json";
/// The registry rows of one package.
const REGISTRY_FILE: &str = "registry.json";
/// The folder one package's records live in.
const ITEMS_DIR: &str = "items";
/// The package's own index file, written last (O30).
const INDEX_FILE: &str = "index.json";
/// The folder one package's overlays live in (quotes, stock and matrices).
const OVERLAYS_DIR: &str = "overlays";
/// The folder one package's rule tables live in (`docs/domain/nomenclature.md` §12, §14).
const RULES_DIR: &str = "rules";

/// Why a directory could not be written.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    /// The folder cannot be read, so a write would build on a state nobody measured.
    #[error("{0}")]
    Load(#[from] LoadError),
    /// Another writer holds the lock.
    #[error("{path} is held by another writer; a directory has one writer at a time")]
    Locked {
        /// The lock file that is already there.
        path: PathBuf,
    },
    /// A file could not be written.
    #[error("cannot write {path}: {reason}")]
    Write {
        /// The file that could not be written.
        path: PathBuf,
        /// The reason the operating system gave.
        reason: String,
    },
    /// A part document path or hash is not one a package may carry.
    #[error("{0}")]
    Part(#[from] crate::part::PartError),
    /// The package the write names is not one this directory carries.
    #[error("{path}: no package folder `{package}`")]
    MissingPackage {
        /// The package the write named.
        package: String,
        /// The folder the directory would have read it from.
        path: PathBuf,
    },
    /// A name is not one path component, so it is not a package.
    #[error("`{name}` is not a package name: a package is one folder name")]
    BadName {
        /// The name that was given.
        name: String,
    },
    /// A package of that name already sits in the directory's folder.
    #[error("{path}: package `{package}` is already there")]
    PackageExists {
        /// The package the import would have landed as.
        package: String,
        /// The folder it would have written.
        path: PathBuf,
    },
    /// The export target is not empty, so a package would be written over something else.
    #[error("{path} is not empty: an export writes into a folder of its own")]
    NotEmpty {
        /// The folder that was given as a target.
        path: PathBuf,
    },
    /// The folder is not a package this build reads.
    #[error("{path} is not a package: {reason}")]
    NotAPackage {
        /// The folder or file that was given as a package.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// The record belongs to a package other than the one it would be written into.
    #[error("package `{package}`: item `{item}` belongs to package {owner}")]
    ForeignItem {
        /// The package that would carry the file.
        package: String,
        /// The id the record carries.
        item: model::ItemId,
        /// The package that id belongs to.
        owner: u32,
    },
    /// The written records would not read back, so nothing was written.
    #[error("{0}")]
    Refused(#[from] CatalogError),
    /// A batch with no record in it: a write that changes nothing is not a save.
    #[error("there is nothing to write: a batch needs at least one record")]
    NothingToWrite,
    /// The directory marks this package read-only, so the window refuses a write into it.
    #[error("package `{package}` is read-only; the directory's own list marks it")]
    ReadOnly {
        /// The package the write named.
        package: String,
    },
    /// Another package already claims the number a new package would own.
    #[error("package number {id} is already claimed by package `{existing}`")]
    PackageIdClaimed {
        /// The number the new package asked for.
        id: u32,
        /// The package that already carries it.
        existing: String,
    },
    /// A file of a new package is outside `parts/` and `assets/`.
    #[error("`{path}` is not a package file: a new package writes only `parts/` and `assets/`")]
    NotAPackageFile {
        /// The path that was refused.
        path: String,
    },
    /// Two files of a new package claim one path.
    #[error("`{path}` is listed twice in the package's files")]
    DuplicateFile {
        /// The path that repeated.
        path: String,
    },
    /// A record names a part document the package draft does not carry.
    #[error("item `{item}` names part `{path}`, which the package draft does not carry")]
    MissingPart {
        /// The record that names the part.
        item: model::ItemId,
        /// The path it names.
        path: String,
    },
    /// A record names a package record that the directory does not carry.
    #[error("item `{id}` is not in the catalogue")]
    MissingItem {
        /// The record the request named.
        id: model::ItemId,
    },
    /// A record names a render base material its caller's library does not carry.
    #[error("item `{item}` names render material {material} as its base, which the workshop library does not carry")]
    MissingRenderBase {
        /// The record that names it.
        item: model::ItemId,
        /// The library number it names.
        material: model::MaterialRef,
    },
    /// A record names a render finish material its caller's library does not carry.
    #[error("item `{item}` names render material {material} as its finish, which the workshop library does not carry")]
    MissingRenderFinish {
        /// The record that names it.
        item: model::ItemId,
        /// The library number it names.
        material: model::MaterialRef,
    },
}

/// One file a new package carries: its path relative to the package folder and its bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
    path: String,
    bytes: Vec<u8>,
}

impl PackageFile {
    /// A part document at `path`, which already starts with `parts/`.
    pub fn part(path: &str, bytes: Vec<u8>) -> Self {
        Self { path: path.to_owned(), bytes }
    }

    /// A picture or texture at `relative`, inside the package's `assets/` folder.
    pub fn asset(relative: &str, bytes: Vec<u8>) -> Self {
        Self { path: format!("assets/{relative}"), bytes }
    }

    /// The path relative to the package folder.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The bytes the file carries.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// A package to author whole: its manifest, registry, records, overlays and files.
///
/// It is a draft until [`FolderWriter::install_package`] validates and writes it; every builder
/// method keeps the value plain data so the writer is the one gate.
#[derive(Clone, Debug)]
pub struct PackageDraft {
    folder: String,
    id: u32,
    title: String,
    registry: RegistryWire,
    items: Vec<NomenclatureItem>,
    overlays: Vec<Overlay>,
    files: Vec<PackageFile>,
}

impl PackageDraft {
    /// A draft for package `folder`, numbered `id`, named `title`, with its registry rows.
    pub fn new(
        folder: impl Into<String>,
        id: u32,
        title: impl Into<String>,
        registry: RegistryWire,
    ) -> Result<Self, WriteError> {
        let folder = folder.into();
        if !plain_name(&folder) {
            return Err(WriteError::BadName { name: folder });
        }
        let title = title.into();
        if title.trim().is_empty() {
            return Err(WriteError::Refused(CatalogError::Empty { row: "a package name" }));
        }
        if id == 0 || model::ItemId::is_reserved_package(id) {
            return Err(WriteError::Refused(CatalogError::Empty { row: "a package number" }));
        }
        Ok(Self { folder, id, title, registry, items: Vec::new(), overlays: Vec::new(), files: Vec::new() })
    }

    /// The package folder name.
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// The package number.
    pub const fn id(&self) -> u32 {
        self.id
    }

    /// The name a person reads.
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The registry rows the package declares.
    pub const fn registry(&self) -> &RegistryWire {
        &self.registry
    }

    /// The record rows the draft carries.
    pub fn items(&self) -> &[NomenclatureItem] {
        &self.items
    }

    /// The overlay rows the draft carries.
    pub fn overlays(&self) -> &[Overlay] {
        &self.overlays
    }

    /// The files the draft carries.
    pub fn files(&self) -> &[PackageFile] {
        &self.files
    }

    /// Adds one record.
    pub fn push_item(&mut self, item: NomenclatureItem) {
        self.items.push(item);
    }

    /// Adds one overlay.
    pub fn push_overlay(&mut self, overlay: Overlay) {
        self.overlays.push(overlay);
    }

    /// Adds one file, refusing a path outside `parts/` and `assets/`.
    pub fn push_file(&mut self, file: PackageFile) -> Result<(), WriteError> {
        let path = file.path().to_owned();
        let in_prefix = path.starts_with("parts/") || path.starts_with("assets/");
        if !in_prefix || crate::part::PartPath::new(path.clone()).is_err() {
            return Err(WriteError::NotAPackageFile { path });
        }
        if self.files.iter().any(|held| held.path() == file.path()) {
            return Err(WriteError::DuplicateFile { path });
        }
        self.files.push(file);
        Ok(())
    }
}

/// The one writer of a directory folder.
///
/// Holding a `FolderWriter` means holding the lock: [`FolderWriter::open`] creates the `lock` file
/// exclusively and refuses when it is already there, and dropping the value removes it again. A
/// dropped process leaves the file behind, so the shell opens the writer when the person asks to
/// edit and closes it when they are done, rather than holding it for the life of the window.
pub struct FolderWriter {
    root: PathBuf,
    lock: PathBuf,
}

impl FolderWriter {
    /// Takes the lock on the directory at `root`.
    ///
    /// The lock is created, never waited for: one writer at a time is the rule (`§14`), and a person
    /// who is told "another application is editing this directory" can close it, while a window that
    /// blocks on a lock file tells them nothing.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, WriteError> {
        let root = root.into();
        let lock = root.join(LOCK_FILE);
        if let Some(parent) = lock.parent() {
            fs::create_dir_all(parent).map_err(|error| refused(&lock, &error))?;
        }
        let mut file = match fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(WriteError::Locked { path: lock });
            }
            Err(error) => return Err(refused(&lock, &error)),
        };
        // Who holds it, for the person who finds the file after a crash: a lock nobody can attribute
        // is a folder nobody dares edit.
        let _ = writeln!(file, "pid {}", std::process::id());
        Ok(Self { root, lock })
    }

    /// The folder this writer edits.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The lock file it holds.
    pub fn lock_path(&self) -> &Path {
        &self.lock
    }

    /// The directory as it stands, read through the same port the editor uses.
    pub fn snapshot(&self) -> Result<Catalogue, WriteError> {
        Ok(FolderSource::at(&self.root).snapshot()?)
    }

    /// Writes one record into `package` and moves the revision.
    ///
    /// The candidate directory — every record the folder carries, with this one in place of the
    /// record of the same id — is built and validated first, so an item the reader would refuse is a
    /// sentence and an untouched folder. The record is written to `items/<kind>-<serial>.json`, any
    /// file that holds the same id under another name is removed, and the package's manifest is
    /// written last, which is what moves the stamp a window polls.
    ///
    /// The name is stable across a rename of the item's slug, because it is the kind and the id that
    /// name the file: a record a person edited twice keeps one path, and `git diff` shows one line.
    pub fn save_item(&mut self, package: &str, item: &NomenclatureItem) -> Result<PathBuf, WriteError> {
        let written = self.save_items(package, std::slice::from_ref(item))?;
        written.into_iter().next().ok_or(WriteError::NothingToWrite)
    }

    /// Writes several records into `package` as **one** committed change, and moves the revision once.
    ///
    /// A price list is one act and not one act per row: the batch is validated once, the records are
    /// written, and the package's manifest — the file the reader's stamp watches — is bumped exactly
    /// once afterwards, so a window polling the folder reloads once and the directory's history holds
    /// one entry for the whole batch (`§11`, `§13`).
    ///
    /// Everything [`FolderWriter::save_item`] promises holds for the batch: the candidate directory is
    /// validated before a file is touched, each record is written to a temporary sibling and renamed,
    /// and a record the reader would refuse leaves the folder exactly as it was.
    pub fn save_items(&mut self, package: &str, items: &[NomenclatureItem]) -> Result<Vec<PathBuf>, WriteError> {
        if items.is_empty() {
            return Err(WriteError::NothingToWrite);
        }
        self.refuse_read_only(package)?;
        let folder = self.package_folder(package)?;
        let manifest_path = folder.join(MANIFEST_FILE);
        let mut manifest: ManifestWire = read_json(&manifest_path)?;
        for item in items {
            if manifest.id != item.id().package() {
                return Err(WriteError::ForeignItem {
                    package: package.to_owned(),
                    item: item.id(),
                    owner: item.id().package(),
                });
            }
        }

        let registry_path = folder.join(REGISTRY_FILE);
        let registry: RegistryWire = read_json(&registry_path)?;
        let rows = registry.rows()?;
        let kinds = crate::kind::KindRegistry::new(rows.kinds)?;
        let properties = crate::property::PropertyRegistry::new(rows.properties)?;
        let families = crate::family::FamilyRegistry::new(rows.families)?;
        let systems = crate::external::ExternalSystemRegistry::new(rows.systems)?;
        let sets = crate::set::SetRegistry::new(rows.sets)?;
        let axes = crate::axes::AxisRegistry::new(rows.axes)?;
        let units = crate::unit::UnitRegistry::new(rows.units)?;
        let folders = crate::folder::FolderRegistry::new(rows.folders)?;
        let saved = items
            .iter()
            .map(|item| Ok((item, ItemWire::from_item(item, &kinds, &properties, &families, &folders, &units)?)))
            .collect::<Result<Vec<(&NomenclatureItem, ItemWire)>, CatalogError>>()?;

        // The candidate: every record this folder carries, the batch in place of its old selves.
        let items_dir = folder.join(ITEMS_DIR);
        let mut records: Vec<NomenclatureItem> = Vec::new();
        let mut replaced: Vec<PathBuf> = Vec::new();
        for path in json_files(&items_dir)? {
            let wire: ItemWire = read_json(&path)?;
            if items.iter().any(|item| item.id() == wire.id) {
                replaced.push(path.clone());
                continue;
            }
            records.push(wire.to_item(&kinds, &properties, &families, &folders, &units)?);
        }
        records.extend(items.iter().cloned());
        // The cheapest gate there is: the directory the reader would build decides, so a save and a
        // reload cannot disagree about what a valid record is — for the whole batch, not per record.
        Catalogue::new(
            records,
            crate::catalogue::Registries { kinds, properties, families, systems, sets, units, folders, axes },
        )?;

        let mut paths = Vec::with_capacity(items.len());
        for (item, wire) in &saved {
            let path = items_dir.join(item_name(item, &wire.kind));
            write_json(&path, wire)?;
            paths.push(path);
        }
        // A record whose file name carried another kind is the one case a write leaves two files: the
        // new one is in place, so the old one goes.
        for stale in replaced {
            if !paths.contains(&stale) {
                fs::remove_file(&stale).map_err(|error| refused(&stale, &error))?;
            }
        }

        // The manifest moves once for the whole batch; the package's own index is written last, so a
        // poll reads one file's stamp instead of a million record files (O30).
        manifest.version = MANIFEST_VERSION;
        manifest.package_version = manifest.package_version.saturating_add(1);
        write_json(&manifest_path, &manifest)?;
        write_index(&folder, manifest.package_version)?;
        Ok(paths)
    }

    /// Authors a whole new package and connects it in one act.
    ///
    /// The package folder is written with its files, records, overlays, registry, index and manifest
    /// first, then validated by the same loader the reader uses, and only then connected by the
    /// directory list. A refusal leaves the folder absent and the directory as it was; a successful
    /// install moves the revision once because the directory list is the one visible change.
    pub fn install_package(&mut self, draft: PackageDraft) -> Result<crate::source::Revision, WriteError> {
        let folder = draft.folder().to_owned();
        let landing = self.root.join(PACKAGES_DIR).join(&folder);
        if landing.exists() {
            return Err(WriteError::PackageExists { package: folder, path: landing });
        }
        // The number is what item ids are made of, so a second package may not reuse one.
        let packages_dir = self.root.join(PACKAGES_DIR);
        if let Ok(entries) = fs::read_dir(&packages_dir) {
            for entry in entries.flatten() {
                let path = entry.path().join(MANIFEST_FILE);
                if !path.is_file() {
                    continue;
                }
                let manifest: ManifestWire = read_json(&path)?;
                if manifest.id == draft.id() {
                    let existing = entry.file_name().to_string_lossy().into_owned();
                    return Err(WriteError::PackageIdClaimed { id: draft.id(), existing });
                }
            }
        }
        let listing = self.listing()?;
        if listing.packages.iter().any(|connected| connected == &folder) {
            return Err(WriteError::PackageExists { package: folder, path: landing });
        }

        let rows = draft.registry().rows()?;
        let kinds = crate::kind::KindRegistry::new(rows.kinds)?;
        let properties = crate::property::PropertyRegistry::new(rows.properties)?;
        let families = crate::family::FamilyRegistry::new(rows.families)?;
        let systems = crate::external::ExternalSystemRegistry::new(rows.systems)?;
        let sets = crate::set::SetRegistry::new(rows.sets)?;
        let units = crate::unit::UnitRegistry::new(rows.units)?;
        let folders = crate::folder::FolderRegistry::new(rows.folders)?;
        let axes = crate::axes::AxisRegistry::new(rows.axes)?;
        let registries = crate::catalogue::Registries {
            kinds: kinds.clone(),
            properties: properties.clone(),
            families: families.clone(),
            systems: systems.clone(),
            sets: sets.clone(),
            units: units.clone(),
            folders: folders.clone(),
            axes: axes.clone(),
        };
        let catalogue = Catalogue::new(draft.items().to_vec(), registries)?;
        let _ = catalogue.with_overlays(draft.overlays().to_vec())?;
        for overlay in draft.overlays() {
            if !plain_name(overlay.name()) {
                return Err(WriteError::BadName { name: overlay.name().to_owned() });
            }
        }
        let written_files: BTreeSet<&str> = draft.files().iter().map(PackageFile::path).collect();
        for item in draft.items() {
            if let Some(part) = item.part()
                && !written_files.contains(part.path().as_str())
            {
                return Err(WriteError::MissingPart { item: item.id(), path: part.path().as_str().to_owned() });
            }
        }
        let wires: Vec<(NomenclatureItem, ItemWire)> = draft
            .items()
            .iter()
            .map(|item| {
                Ok((item.clone(), ItemWire::from_item(item, &kinds, &properties, &families, &folders, &units)?))
            })
            .collect::<Result<Vec<_>, CatalogError>>()?;
        let manifest = ManifestWire::new(draft.id(), draft.title());

        let write = |draft: &PackageDraft, landing: &Path| -> Result<(), WriteError> {
            fs::create_dir_all(landing.join(ITEMS_DIR)).map_err(|error| refused(landing, &error))?;
            for file in draft.files() {
                write_atomically(&landing.join(file.path()), file.bytes())?;
            }
            for overlay in draft.overlays() {
                let path = landing.join(OVERLAYS_DIR).join(format!("{}.json", overlay.name()));
                write_json(&path, &OverlayWire::from_overlay(overlay))?;
            }
            let items_dir = landing.join(ITEMS_DIR);
            for (item, wire) in &wires {
                let path = items_dir.join(item_name(item, &wire.kind));
                write_json(&path, wire)?;
            }
            write_json(&landing.join(REGISTRY_FILE), &draft.registry)?;
            write_index(landing, manifest.package_version)?;
            write_json(&landing.join(MANIFEST_FILE), &manifest)?;
            let mut candidate = listing.packages.clone();
            candidate.push(folder.clone());
            crate::source::load(&self.root, &candidate)?;
            let read_only: Vec<String> =
                listing.read_only.iter().filter(|name| candidate.contains(name)).cloned().collect();
            let next_listing = CatalogueWire { version: CATALOGUE_VERSION, packages: candidate, read_only };
            write_json(&self.root.join(DIRECTORY_FILE), &next_listing)?;
            Ok(())
        };
        if let Err(error) = write(&draft, &landing) {
            let _ = fs::remove_dir_all(&landing);
            return Err(error);
        }
        self.revision()
    }

    /// Writes one package's registry rows and moves the revision once.
    ///
    /// The candidate registry is validated with the loader's own rules against every connected
    /// package before the file is touched, so a kind citing a set no package declares, a record
    /// whose kind or property just disappeared, or a default a property refuses is a sentence and
    /// an untouched folder. The registry is written atomically and the manifest is bumped last,
    /// which is what moves the stamp a window polls (`§13`, `§14`).
    pub fn save_registry(&mut self, package: &str, registry: &RegistryWire) -> Result<PathBuf, WriteError> {
        self.refuse_read_only(package)?;
        let folder = self.package_folder(package)?;
        let manifest_path = folder.join(MANIFEST_FILE);
        let mut manifest: ManifestWire = read_json(&manifest_path)?;
        let listing = self.listing()?;
        // The cheapest gate there is: the directory the reader would build decides, so a registry
        // change and a reload cannot disagree about what a valid package is.
        crate::source::load_with_registry(&self.root, &listing.packages, package, registry)?;
        let path = folder.join(REGISTRY_FILE);
        write_json(&path, registry)?;
        manifest.version = MANIFEST_VERSION;
        manifest.package_version = manifest.package_version.saturating_add(1);
        write_json(&manifest_path, &manifest)?;
        Ok(path)
    }

    /// Attaches `bytes` (the file `source`) as `item`'s part document in one write (`§8`, O41).
    ///
    /// The file is copied into the package's `parts/` under a free relative name, an identical file
    /// already there is reused by its hash, and an existing different file is never overwritten. The
    /// record's part stores the relative path, the hash and no box (the resolver measures it), and
    /// the manifest moves once. The candidate directory is validated before a byte is written, so a
    /// refused record leaves the folder exactly as it was.
    pub fn attach_part(
        &mut self,
        package: &str,
        item: &NomenclatureItem,
        source: &Path,
        bytes: &[u8],
    ) -> Result<NomenclatureItem, WriteError> {
        self.refuse_read_only(package)?;
        let folder = self.package_folder(package)?;
        let hash = crate::part::ContentHash::of_bytes(bytes);
        let parts_dir = folder.join("parts");
        // An identical file already in the package is reused by its hash.
        let mut reused: Option<String> = None;
        if let Ok(entries) = fs::read_dir(&parts_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                if let Ok(existing) = fs::read(&path)
                    && crate::part::ContentHash::of_bytes(&existing) == hash
                    && let Some(name) = path.file_name().and_then(|name| name.to_str())
                {
                    let candidate = format!("parts/{name}");
                    if crate::part::PartPath::new(candidate.clone()).is_ok() {
                        reused = Some(candidate);
                        break;
                    }
                }
            }
        }
        let relative = match reused {
            Some(path) => path,
            None => {
                let file_name = source
                    .file_name()
                    .and_then(|name| name.to_str())
                    .ok_or_else(|| WriteError::BadName { name: source.display().to_string() })?;
                let (stem, extension) = match file_name.rsplit_once('.') {
                    Some((stem, extension)) => (stem, format!(".{extension}")),
                    None => (file_name, String::new()),
                };
                let mut candidate = crate::part::PartPath::new(format!("parts/{file_name}"))?;
                let mut suffix = 0u32;
                while parts_dir.join(candidate.as_str().trim_start_matches("parts/")).exists() {
                    suffix = suffix.saturating_add(1);
                    candidate = crate::part::PartPath::new(format!("parts/{stem}-{suffix}{extension}"))?;
                }
                candidate.as_str().to_owned()
            }
        };
        let path = crate::part::PartPath::new(relative)?;
        let updated = item.clone().with_part(crate::part::PartRef::new(path.clone(), hash, None));
        // Validate the candidate directory before writing anything at all.
        let snapshot = self.snapshot()?;
        let registries = crate::catalogue::Registries {
            kinds: snapshot.kinds().clone(),
            properties: snapshot.properties().clone(),
            families: snapshot.families().clone(),
            systems: snapshot.systems().clone(),
            sets: snapshot.sets().clone(),
            units: snapshot.units().clone(),
            folders: snapshot.folders().clone(),
            axes: snapshot.axes().clone(),
        };
        let mut records: Vec<NomenclatureItem> =
            snapshot.items().filter(|record| record.id() != item.id()).cloned().collect();
        records.push(updated.clone());
        crate::catalogue::Catalogue::new(records, registries)?;
        // The bytes land first under their free name; then the record and the manifest move once.
        let target = folder.join(path.as_str());
        write_atomically(&target, bytes)?;
        self.save_items(package, std::slice::from_ref(&updated))?;
        Ok(updated)
    }

    /// Writes one overlay file into `package` and moves the revision once.
    ///
    /// The candidate directory — every overlay the folder carries, with this one in place of the
    /// overlay of the same name — is validated first, so two overlays from one source claiming one
    /// record is a sentence naming both files and an untouched folder. The file is written
    /// atomically and the manifest last, which is what moves the stamp a window polls (`§13`).
    pub fn save_overlay(&mut self, package: &str, overlay: &Overlay) -> Result<PathBuf, WriteError> {
        self.refuse_read_only(package)?;
        if !plain_name(overlay.name()) {
            return Err(WriteError::BadName { name: overlay.name().to_owned() });
        }
        let folder = self.package_folder(package)?;
        let manifest_path = folder.join(MANIFEST_FILE);
        let mut manifest: ManifestWire = read_json(&manifest_path)?;
        let directory = self.snapshot()?;
        let mut candidate: Vec<Overlay> =
            directory.overlays().iter().filter(|held| held.name() != overlay.name()).cloned().collect();
        candidate.push(overlay.clone());
        directory.with_overlays(candidate)?;
        let overlays_dir = folder.join("overlays");
        let path = overlays_dir.join(format!("{}.json", overlay.name()));
        write_json(&path, &OverlayWire::from_overlay(overlay))?;
        manifest.version = MANIFEST_VERSION;
        manifest.package_version = manifest.package_version.saturating_add(1);
        write_json(&manifest_path, &manifest)?;
        Ok(path)
    }

    /// Removes one overlay file from `package` and moves the revision once.
    ///
    /// Removing the last row of an overlay is a removal of the fact, not an empty file: the
    /// candidate directory without this overlay is validated first, then the file goes, then the
    /// manifest moves last so a polling window sees one change. A missing file is a no-op.
    pub fn remove_overlay(&mut self, package: &str, name: &str) -> Result<(), WriteError> {
        self.refuse_read_only(package)?;
        if !plain_name(name) {
            return Err(WriteError::BadName { name: name.to_owned() });
        }
        let folder = self.package_folder(package)?;
        let manifest_path = folder.join(MANIFEST_FILE);
        let mut manifest: ManifestWire = read_json(&manifest_path)?;
        let directory = self.snapshot()?;
        let candidate: Vec<Overlay> = directory.overlays().iter().filter(|held| held.name() != name).cloned().collect();
        directory.with_overlays(candidate)?;
        let path = folder.join(OVERLAYS_DIR).join(format!("{name}.json"));
        if !path.exists() {
            return Ok(());
        }
        fs::remove_file(&path).map_err(|error| refused(&path, &error))?;
        manifest.version = MANIFEST_VERSION;
        manifest.package_version = manifest.package_version.saturating_add(1);
        write_json(&manifest_path, &manifest)?;
        Ok(())
    }

    /// Writes one rule table into `package` and moves the revision.
    ///
    /// A table is a file of its own (`rules/<id>.json`) and the manifest names it, so the write
    /// validates the *whole* directory first — every other table and every record a cell names —
    /// then writes the table, then the manifest last, which is what moves the stamp a window polls
    /// (`§13`, `§14`). A table the loader would refuse is a sentence and an untouched folder.
    ///
    /// The file is named after the table's id, which is also its identity in the directory: a second
    /// save of the same id replaces the file in place, and a rename is a delete and a write.
    pub fn save_rule(&mut self, package: &str, table: &RuleTable) -> Result<PathBuf, WriteError> {
        self.refuse_read_only(package)?;
        let folder = self.package_folder(package)?;
        let manifest_path = folder.join(MANIFEST_FILE);
        let mut manifest: ManifestWire = read_json(&manifest_path)?;
        let directory = self.snapshot()?;
        let mut tables: Vec<RuleTable> =
            directory.rules().iter().filter(|held| held.id() != table.id()).cloned().collect();
        tables.push(table.clone());
        // The cheapest gate there is: the directory the reader would build decides, so a table that
        // answers nothing or claims an id twice cannot be written over one the window loaded.
        Catalogue::with_rules(directory, tables)?;

        let id = table.id().to_string();
        let rules_dir = folder.join(RULES_DIR);
        fs::create_dir_all(&rules_dir).map_err(|error| refused(&rules_dir, &error))?;
        let path = rules_dir.join(format!("{id}.json"));
        write_json(&path, &RuleTableWire::from_table(table))?;

        if !manifest.rules.iter().any(|listed| listed == &id) {
            manifest.rules.push(id);
            manifest.rules.sort();
        }
        manifest.version = MANIFEST_VERSION;
        manifest.package_version = manifest.package_version.saturating_add(1);
        write_json(&manifest_path, &manifest)?;
        Ok(path)
    }

    /// The stamp of the folder after a write, read through the reader's own port.
    pub fn revision(&self) -> Result<Revision, WriteError> {
        Ok(FolderSource::at(&self.root).revision()?)
    }

    /// Gives the lock up without waiting for the value to be dropped.
    pub fn close(self) {}

    /// Adds `package` to the connected list, so the reader loads it.
    ///
    /// The list is written only when the loader accepts the directory it would produce, so a
    /// package that claims another's number or requires a package that is not here is refused
    /// naming both, and the folder is untouched (`§12`). A package that is already connected is
    /// left exactly as it is: connecting twice is not a write.
    pub fn connect(&mut self, package: &str) -> Result<Revision, WriteError> {
        self.package_folder(package)?;
        let listing = FolderSource::at(&self.root).listing()?;
        if listing.packages.iter().any(|connected| connected == package) {
            return self.revision();
        }
        let mut candidate = listing.packages.clone();
        candidate.push(package.to_owned());
        self.write_listing(candidate)
    }

    /// Takes `package` out of the connected list; its folder stays where it is.
    ///
    /// A disconnected package is absent from the directory (§9.3), which is visible, and coming back
    /// is one `connect` away. The list is written only when the loader accepts what would remain: a
    /// package another one requires cannot be withdrawn silently.
    pub fn disconnect(&mut self, package: &str) -> Result<Revision, WriteError> {
        let listing = FolderSource::at(&self.root).listing()?;
        if !listing.packages.iter().any(|connected| connected == package) {
            return self.revision();
        }
        let candidate: Vec<String> = listing.packages.iter().filter(|name| name.as_str() != package).cloned().collect();
        self.write_listing(candidate)
    }

    /// Writes one package's folder into `target`, so another workshop can import it.
    ///
    /// The copy is the package: every file of its folder, whatever this build understands, because
    /// a copy that dropped one would change it (`§14`). The target must be a folder of its own — an
    /// export never writes over what is already there.
    pub fn export_package(&self, package: &str, target: &Path) -> Result<PathBuf, WriteError> {
        let source = self.package_folder(package)?;
        let occupied = match fs::read_dir(target) {
            Ok(mut entries) => entries.next().is_some(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) if error.kind() == io::ErrorKind::NotADirectory => true,
            Err(error) => return Err(refused(target, &error)),
        };
        if occupied {
            return Err(WriteError::NotEmpty { path: target.to_path_buf() });
        }
        copy_package(&source, target)?;
        Ok(target.to_path_buf())
    }

    /// Copies a package's folder into this directory and connects it.
    ///
    /// The folder name is the name the package is connected by, and its manifest is what makes it a
    /// package at all. The copy lands first and the connected list is written last, so the reader
    /// sees one change after every file is in place; a copy the loader refuses is removed again and
    /// the refusal is the caller's answer, with the directory listed exactly as it was.
    pub fn import_package(&mut self, source: &Path) -> Result<PathBuf, WriteError> {
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| plain_name(name))
            .ok_or_else(|| WriteError::BadName { name: source.display().to_string() })?;
        // A folder is a package when its manifest reads and has this build's schema; reading it
        // first is what names the reason when it is not one.
        let manifest_path = source.join(MANIFEST_FILE);
        let manifest: ManifestWire = read_manifest(&manifest_path)?;
        if manifest.version != MANIFEST_VERSION {
            return Err(WriteError::NotAPackage {
                path: manifest_path,
                reason: format!("schema {}, this build reads {MANIFEST_VERSION}", manifest.version),
            });
        }
        let landing = self.root.join(PACKAGES_DIR).join(&name);
        if landing.exists() {
            return Err(WriteError::PackageExists { package: name, path: landing });
        }
        // A copy that fails halfway is removed like a refused one: an unlisted folder nobody asked
        // for is a folder the next import of this package would trip over.
        if let Err(error) = copy_package(source, &landing) {
            let _ = fs::remove_dir_all(&landing);
            return Err(error);
        }
        let listing = FolderSource::at(&self.root).listing()?;
        let read_only = listing.read_only.clone();
        let mut candidate = listing.packages.clone();
        candidate.push(name.clone());
        if let Err(error) = crate::source::load(&self.root, &candidate) {
            // The folder is not listed yet, so it is inert; it must not stay and make the next
            // import of the same package fail for no reason a person can see.
            let _ = fs::remove_dir_all(&landing);
            return Err(error.into());
        }
        // The set was validated with the loader's own rows a line ago, and the copy is in place, so
        // this is the one write that makes the package visible.
        let listing = CatalogueWire {
            version: CATALOGUE_VERSION,
            packages: candidate.clone(),
            read_only: read_only.into_iter().filter(|name| candidate.contains(name)).collect(),
        };
        write_json(&self.root.join(DIRECTORY_FILE), &listing)?;
        Ok(landing)
    }

    /// The directory's list as it stands.
    fn listing(&self) -> Result<CatalogueWire, WriteError> {
        Ok(FolderSource::at(&self.root).listing()?)
    }

    /// Refuses a write into a package the directory's own list marks read-only.
    pub(crate) fn refuse_read_only(&self, package: &str) -> Result<(), WriteError> {
        let listing = self.listing()?;
        if listing.is_read_only(package) {
            return Err(WriteError::ReadOnly { package: package.to_owned() });
        }
        Ok(())
    }

    /// The folder of one package, refusing a name that is not there or not a name at all.
    pub(crate) fn package_folder(&self, package: &str) -> Result<PathBuf, WriteError> {
        if !plain_name(package) {
            return Err(WriteError::BadName { name: package.to_owned() });
        }
        let folder = self.root.join(PACKAGES_DIR).join(package);
        if !folder.is_dir() {
            return Err(WriteError::MissingPackage { package: package.to_owned(), path: folder });
        }
        Ok(folder)
    }

    /// Connects `candidate` after the loader has accepted it, and answers the moved stamp.
    fn write_listing(&mut self, candidate: Vec<String>) -> Result<Revision, WriteError> {
        crate::source::load(&self.root, &candidate)?;
        let read_only = self.listing()?.read_only.into_iter().filter(|name| candidate.contains(name)).collect();
        let listing = CatalogueWire { version: CATALOGUE_VERSION, packages: candidate, read_only };
        write_json(&self.root.join(DIRECTORY_FILE), &listing)?;
        self.revision()
    }
}

impl Drop for FolderWriter {
    fn drop(&mut self) {
        // A lock that cannot be removed is left for the person to see; the sentence they already got
        // from the failed write says which file it is.
        let _ = fs::remove_file(&self.lock);
    }
}

/// Rewrites a package's index as the projection of its record files, in file-name order.
fn write_index(folder: &Path, stamp: u32) -> Result<(), WriteError> {
    let items_dir = folder.join(ITEMS_DIR);
    let mut rows = Vec::new();
    for path in json_files(&items_dir)? {
        let file = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let wire: ItemWire = read_json(&path)?;
        rows.push(crate::wire::IndexRowWire {
            id: wire.id,
            kind: wire.kind,
            name: wire.name,
            slug: wire.slug,
            folder: wire.folder,
            unit: wire.unit,
            archived: wire.archived,
            file,
        });
    }
    let index = crate::wire::IndexWire { version: crate::wire::INDEX_VERSION, stamp, rows };
    write_json(&folder.join(INDEX_FILE), &index)
}

/// The file name of one record: its kind and its serial, both of which outlive a rename.
fn item_name(item: &NomenclatureItem, kind: &str) -> String {
    format!("{}-{}.json", kind.trim(), item.id().serial())
}

/// Whether `name` is one path component: a package is a folder name, never a path.
///
/// The name comes from a file a supplier wrote as often as from a person, so it is checked before it
/// is joined onto the directory's root.
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

/// Copies one package's folder into `to`, its manifest last.
///
/// Every file travels, whatever this build understands: the records, the registry, the part
/// documents and the rule tables are the package (`§12`), and a copy that dropped the ones it did
/// not recognise would change it. The manifest goes last, so a reader pointed at the copy never sees
/// a package that is still missing one of its files and calls it complete.
fn copy_package(from: &Path, to: &Path) -> Result<(), WriteError> {
    fs::create_dir_all(to).map_err(|error| refused(to, &error))?;
    for source in tree_files(from)? {
        if source == from.join(MANIFEST_FILE) {
            continue;
        }
        let relative = source.strip_prefix(from).unwrap_or(&source);
        copy_file(&source, &to.join(relative))?;
    }
    let manifest = from.join(MANIFEST_FILE);
    if manifest.is_file() {
        copy_file(&manifest, &to.join(MANIFEST_FILE))?;
    }
    Ok(())
}

/// Every file under `folder`, in name order.
///
/// The walk keeps its own stack instead of recursing, so a folder of any depth costs a heap vector
/// and not a call frame, and a symbolic link is refused rather than followed: a link into a folder
/// that links back would copy forever.
fn tree_files(folder: &Path) -> Result<Vec<PathBuf>, WriteError> {
    let mut files = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(refused(&directory, &error)),
        };
        for entry in entries {
            let entry = entry.map_err(|error| refused(&directory, &error))?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|error| refused(&path, &error))?;
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                files.push(path);
            } else {
                return Err(WriteError::NotAPackage {
                    path,
                    reason: "a symbolic link is not part of a package".to_owned(),
                });
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Copies one file, creating the folder it lands in.
fn copy_file(from: &Path, to: &Path) -> Result<(), WriteError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|error| refused(parent, &error))?;
    }
    fs::copy(from, to).map_err(|error| refused(to, &error))?;
    Ok(())
}

/// Reads a package's manifest, naming the file when it is not one.
fn read_manifest(path: &Path) -> Result<ManifestWire, WriteError> {
    let text = fs::read_to_string(path)
        .map_err(|error| WriteError::NotAPackage { path: path.to_path_buf(), reason: error.to_string() })?;
    serde_json::from_str(&text)
        .map_err(|error| WriteError::NotAPackage { path: path.to_path_buf(), reason: error.to_string() })
}

/// The `*.json` files of one folder, in name order, so two writes of one folder agree.
fn json_files(folder: &Path) -> Result<Vec<PathBuf>, WriteError> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(refused(folder, &error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| refused(folder, &error))?;
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "json") {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

/// Reads one JSON file of a package.
fn read_json<T: for<'de> serde::Deserialize<'de>>(path: &Path) -> Result<T, WriteError> {
    let text = fs::read_to_string(path).map_err(|error| refused(path, &error))?;
    serde_json::from_str(&text)
        .map_err(|error| WriteError::Write { path: path.to_path_buf(), reason: error.to_string() })
}

/// Writes one JSON file: a temporary sibling, then a rename over the target.
///
/// The scene file's writer has the same shape in `app`; this crate cannot reach it, and one folder's
/// rules are not worth a crate of their own yet (`plan/debt.md`).
fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), WriteError> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|error| WriteError::Write { path: path.to_path_buf(), reason: error.to_string() })?;
    write_atomically(path, text.as_bytes())
}

/// Writes `bytes` to a temporary sibling, flushes it and renames it over `target`.
fn write_atomically(target: &Path, bytes: &[u8]) -> Result<(), WriteError> {
    let parent = target
        .parent()
        .ok_or_else(|| WriteError::Write { path: target.to_path_buf(), reason: "the file has no folder".to_owned() })?;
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
fn refused(path: &Path, error: &io::Error) -> WriteError {
    WriteError::Write { path: path.to_path_buf(), reason: error.to_string() }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::BTreeMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    use model::ItemId;

    use super::*;
    use crate::kind::KindCode;
    use crate::property::{PropertyCode, PropertyValue};
    use crate::slug::Slug;
    use crate::wire::{KindWire, PropertyTypeWire, PropertyWire, REGISTRY_VERSION};

    /// A directory under the system temporary folder, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos()).unwrap_or(0);
            let path = std::env::temp_dir().join(format!("catalog-write-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&path).expect("create the temporary directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A folder holding one package with one kind and two properties, listed as connected.
    fn package_folder(root: &Path) -> PathBuf {
        let package = root.join(PACKAGES_DIR).join("starter");
        fs::create_dir_all(package.join(ITEMS_DIR)).expect("create the package");
        fs::write(
            root.join("directory.json"),
            serde_json::json!({ "version": 1, "packages": ["starter"] }).to_string(),
        )
        .expect("write the connected list");
        let manifest = ManifestWire::new(1, "Starter");
        write_json(&package.join(MANIFEST_FILE), &manifest).expect("write the manifest");
        let registry = RegistryWire {
            version: REGISTRY_VERSION,
            axes: Vec::new(),
            kinds: vec![KindWire {
                code: 1,
                slug: "sheet-material".to_owned(),
                label: "Sheet material".to_owned(),
                accepts: vec![1, 2],
                required: vec![1],
                sets: Vec::new(),
                axes: Vec::new(),
                traits: Vec::new(),
            }],
            properties: vec![
                PropertyWire {
                    code: 1,
                    slug: "thickness".to_owned(),
                    label: "Thickness".to_owned(),
                    mode: crate::property::PropertyMode::Single,
                    ty: PropertyTypeWire::Length { min_um: 1_000, max_um: 100_000 },
                },
                PropertyWire {
                    code: 2,
                    slug: "decor".to_owned(),
                    label: "Decor".to_owned(),
                    mode: crate::property::PropertyMode::Single,
                    ty: PropertyTypeWire::Text { max_chars: 48 },
                },
            ],
            sets: Vec::new(),
            units: Vec::new(),
            folders: Vec::new(),
            families: Vec::new(),
            systems: Vec::new(),
        };
        write_json(&package.join(REGISTRY_FILE), &registry).expect("write the registry");
        package
    }

    fn an_item(serial: u32, name: &str, thickness: i64) -> NomenclatureItem {
        let id = ItemId::new(1, serial).expect("an id");
        let mut props = BTreeMap::new();
        props.insert(
            PropertyCode::new(1).expect("a code"),
            PropertyValue::Length(units::Length::from_micrometres(thickness)),
        );
        NomenclatureItem::new(
            id,
            KindCode::new(1).expect("a code"),
            name,
            Slug::new(
                name.to_lowercase()
                    .chars()
                    .map(|letter| if letter.is_ascii_alphanumeric() { letter } else { '-' })
                    .collect::<String>(),
            )
            .expect("a slug"),
            props,
        )
        .expect("an item")
    }

    /// A package folder with `id` and its own registry, connected or not.
    fn package_of(root: &Path, name: &str, id: u32, listed: bool) -> PathBuf {
        let package = root.join(PACKAGES_DIR).join(name);
        fs::create_dir_all(package.join(ITEMS_DIR)).expect("create the package");
        write_json(&package.join(MANIFEST_FILE), &ManifestWire::new(id, name)).expect("write the manifest");
        write_json(&package.join(REGISTRY_FILE), &RegistryWire::new()).expect("write the registry");
        if listed {
            let mut names: Vec<String> = FolderSource::at(root).packages().expect("the list");
            if !names.iter().any(|connected| connected == name) {
                names.push(name.to_owned());
            }
            let listing = CatalogueWire { version: CATALOGUE_VERSION, packages: names, read_only: Vec::new() };
            write_json(&root.join(DIRECTORY_FILE), &listing).expect("write the list");
        }
        package
    }

    /// A package whose sheet kind is priced by the sheet, with two records an `erp` import knows.
    fn priced_package(root: &Path) -> PathBuf {
        let package = root.join(PACKAGES_DIR).join("starter");
        fs::create_dir_all(package.join(ITEMS_DIR)).expect("create the package");
        write_json(
            &root.join("directory.json"),
            &CatalogueWire { version: CATALOGUE_VERSION, packages: vec!["starter".to_owned()], read_only: Vec::new() },
        )
        .expect("write the connected list");
        write_json(&package.join(MANIFEST_FILE), &ManifestWire::new(1, "Starter")).expect("write the manifest");
        let registry = serde_json::json!({
            "version": 2,
            "kinds": [{
                "code": 1, "slug": "sheet-material", "label": "Sheet material",
                "accepts": [1, 2], "required": [1], "traits": ["sheet", "price-sheet"]
            }],
            "properties": [
                { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 100000 },
                { "code": 2, "slug": "price", "label": "Price", "type": "money" }
            ],
            "systems": [{ "id": "erp", "label": "ERP" }]
        });
        write_json(
            &package.join(REGISTRY_FILE),
            &serde_json::from_value::<RegistryWire>(registry).expect("a registry"),
        )
        .expect("write the registry");
        for (serial, key) in [(1, "A-1"), (2, "A-2")] {
            let record = serde_json::json!({
                "id": format!("1-{serial}"), "kind": "sheet-material", "name": format!("Board {serial}"),
                "slug": format!("board-{serial}"),
                "props": { "thickness": { "type": "length", "value": 18000 } },
                "external": [{ "system": "erp", "key": key }]
            });
            write_json(
                &package.join(ITEMS_DIR).join(format!("sheet-material-{serial}.json")),
                &serde_json::from_value::<ItemWire>(record).expect("a record"),
            )
            .expect("write the record");
        }
        package
    }

    #[test]
    fn a_price_list_writes_every_record_it_prices_as_one_revision() {
        // O8's Done: a CSV batch writes one history entry. The directory's history is its revision, one
        // bump per committed write, so a batch of two prices must bump the manifest exactly once.
        let temp = TempDir::new("price-batch");
        let package = priced_package(temp.path());
        let listed = FolderSource::at(temp.path()).snapshot().expect("the package reads");
        let list = "system,key,price_minor,currency,date\n\
                    erp,A-1,320000,RUB,2026-11-20\n\
                    erp,A-2,240000,RUB,2026-11-20\n";
        let batch = crate::import::PriceBatch::read(list, &listed);
        assert_eq!(batch.applied_count(), 2);
        let records = batch.records(&listed);
        assert_eq!(records.len(), 2);

        let before: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let written = writer.save_items("starter", &records).expect("one write");
        drop(writer);
        assert_eq!(written.len(), 2);
        let after: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        assert_eq!(
            after.package_version,
            before.package_version.saturating_add(1),
            "one batch is one entry in the history a reader watches, not one per row"
        );

        let reread = FolderSource::at(temp.path()).snapshot().expect("the folder reads back");
        assert_eq!(reread.currency().map(|currency| currency.code()), Some("RUB"));
        let priced = reread.item(ItemId::new(1, 1).expect("an id")).expect("the record");
        let price = reread.price(priced).expect("the price the batch wrote");
        assert_eq!(price.value().minor(), 320_000);
        assert_eq!(price.price.source().system().map(|system| system.as_str()), Some("erp"));
    }

    #[test]
    fn a_written_record_matches_the_golden() {
        // The checked-in file is the schema's witness (ADR 0096): the render material is written as
        // the number the library handed out, beside the workshop's own `material` property.
        let temp = TempDir::new("golden");
        package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let material = model::MaterialRef::new(4).expect("a material");
        let item = an_item(7, "Oak shelf", 18_000).with_render_material(material);
        let path = writer.save_item("starter", &item).expect("the write");
        drop(writer);

        let written = fs::read(&path).expect("the written record");
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/items/sheet-material-7.json");
        if std::env::var_os("Z3L_UPDATE_GOLDEN").is_some() {
            fs::create_dir_all(golden.parent().expect("a folder")).expect("create the golden folder");
            fs::write(&golden, &written).expect("update the golden");
            return;
        }
        assert_eq!(written, fs::read(&golden).expect("the golden file"), "`{}` matches the golden", path.display());
    }

    #[test]
    fn a_saved_record_reads_back_under_its_own_name() {
        let temp = TempDir::new("save");
        package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let item = an_item(7, "Oak shelf", 18_000);
        let path = writer.save_item("starter", &item).expect("the write");
        assert_eq!(path.file_name().and_then(|name| name.to_str()), Some("sheet-material-7.json"));
        drop(writer);

        let directory = FolderSource::at(temp.path()).snapshot().expect("the folder reads back");
        let saved = directory.item(item.id()).expect("the record is there");
        assert_eq!(saved.name(), "Oak shelf");
        assert_eq!(
            saved.prop(PropertyCode::new(1).expect("a code")),
            Some(&PropertyValue::Length(units::Length::from_micrometres(18_000)))
        );
    }

    #[test]
    fn a_save_moves_the_revision_and_writes_the_record_before_the_manifest() {
        let temp = TempDir::new("revision");
        let package = package_folder(temp.path());
        let before = FolderSource::at(temp.path()).revision().expect("a stamp");
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        writer.save_item("starter", &an_item(7, "Oak shelf", 18_000)).expect("the write");
        let after = writer.revision().expect("a stamp");
        assert_ne!(before, after, "a window polling the folder sees the change");
        drop(writer);

        let manifest: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        assert_eq!(manifest.package_version, 2, "the revision of the package moved with the record");
    }

    #[test]
    fn a_second_writer_is_refused_and_the_first_keeps_the_lock() {
        let temp = TempDir::new("lock");
        package_folder(temp.path());
        let first = FolderWriter::open(temp.path()).expect("the lock");
        let second = FolderWriter::open(temp.path());
        assert!(matches!(second, Err(WriteError::Locked { .. })), "one writer at a time");
        drop(first);
        let third = FolderWriter::open(temp.path()).expect("the lock is free again");
        assert!(third.lock_path().is_file());
    }

    #[test]
    fn a_record_the_reader_would_refuse_writes_nothing() {
        let temp = TempDir::new("refused");
        let package = package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        // The kind requires `thickness`, so a record without it is the loader's refusal, not the
        // writer's own rule.
        let id = ItemId::new(1, 9).expect("an id");
        let bare = NomenclatureItem::new(
            id,
            KindCode::new(1).expect("a code"),
            "Bare",
            Slug::new("bare").expect("a slug"),
            BTreeMap::new(),
        )
        .expect("an item");
        let refusal = writer.save_item("starter", &bare).expect_err("a required property is missing");
        assert!(refusal.to_string().contains("9"), "{refusal}");
        assert_eq!(json_files(&package.join(ITEMS_DIR)).expect("a listing").len(), 0, "no file was written");
        let manifest: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        assert_eq!(manifest.package_version, 1, "and the revision did not move");
    }

    #[test]
    fn a_record_of_another_package_is_refused() {
        let temp = TempDir::new("foreign");
        package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let mut item = an_item(7, "Oak shelf", 18_000);
        let foreign = ItemId::new(2, 7).expect("an id");
        item = NomenclatureItem::new(foreign, item.kind(), item.name(), item.slug().clone(), item.props().clone())
            .expect("an item");
        let refusal = writer.save_item("starter", &item).expect_err("another package's record");
        assert!(matches!(refusal, WriteError::ForeignItem { .. }), "{refusal}");
    }

    #[test]
    fn a_saved_record_replaces_its_old_file_instead_of_adding_one() {
        let temp = TempDir::new("replace");
        let package = package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        writer.save_item("starter", &an_item(7, "Oak shelf", 18_000)).expect("the first write");
        writer.save_item("starter", &an_item(7, "Oak shelf, 25", 25_000)).expect("the second write");
        drop(writer);
        let files = json_files(&package.join(ITEMS_DIR)).expect("a listing");
        assert_eq!(files.len(), 1, "one record keeps one file: {files:?}");
        let directory = FolderSource::at(temp.path()).snapshot().expect("the folder reads back");
        let saved = directory.item(ItemId::new(1, 7).expect("an id")).expect("the record");
        assert_eq!(
            saved.prop(PropertyCode::new(1).expect("a code")),
            Some(&PropertyValue::Length(units::Length::from_micrometres(25_000))),
            "the second save is what the reader sees"
        );
    }

    /// A package folder of `id` that carries one record of the starter's kind.
    fn supplier_folder(root: &Path, listed: bool) -> PathBuf {
        let package = package_of(root, "supplier", 2, listed);
        fs::write(
            package.join(ITEMS_DIR).join("sheet-material-8.json"),
            serde_json::json!({
                "id": "2-8", "kind": "sheet-material", "name": "Supplier shelf", "slug": "supplier-shelf",
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string(),
        )
        .expect("write the record");
        package
    }

    /// A directory of its own: one package named `shop` and nothing else.
    fn shop_folder(root: &Path) -> PathBuf {
        let package = package_of(root, "shop", 3, false);
        let listing =
            CatalogueWire { version: CATALOGUE_VERSION, packages: vec!["shop".to_owned()], read_only: Vec::new() };
        write_json(&root.join(DIRECTORY_FILE), &listing).expect("write the list");
        package
    }

    /// Adds one requirement to a package's manifest, as a workshop editing the file would.
    fn require(package: &Path, id: u32, name: &str, version: u32) {
        let mut manifest: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        manifest.requires.push(crate::wire::RequiresWire::new(id, name, version));
        write_json(&package.join(MANIFEST_FILE), &manifest).expect("write the manifest");
    }

    #[test]
    fn a_package_exports_and_imports_into_a_second_directory_unchanged() {
        let from = TempDir::new("export");
        let package = package_folder(from.path());
        let mut writer = FolderWriter::open(from.path()).expect("the lock");
        writer.save_item("starter", &an_item(7, "Oak shelf", 18_000)).expect("the write");
        let handover = from.path().join("handover").join("starter");
        writer.export_package("starter", &handover).expect("the export");
        drop(writer);

        let into = TempDir::new("import");
        shop_folder(into.path());
        let mut writer = FolderWriter::open(into.path()).expect("the lock");
        let imported = writer.import_package(&handover).expect("the import");
        drop(writer);

        let source = FolderSource::at(from.path()).snapshot().expect("the source reads");
        let target = FolderSource::at(into.path()).snapshot().expect("the target reads");
        let id = ItemId::new(1, 7).expect("an id");
        assert_eq!(target.item(id), source.item(id), "the record arrives unchanged");
        assert_eq!(
            fs::read_to_string(imported.join(ITEMS_DIR).join("sheet-material-7.json")).expect("the copy"),
            fs::read_to_string(package.join(ITEMS_DIR).join("sheet-material-7.json")).expect("the original"),
            "the copy is the file, not a re-serialization of it"
        );
        assert!(
            FolderSource::at(into.path()).packages().expect("the list").iter().any(|name| name == "starter"),
            "the package is connected in its new home"
        );
    }

    #[test]
    fn an_export_carries_the_package_s_rule_tables() {
        let from = TempDir::new("export-rules");
        let package = package_folder(from.path());
        {
            let mut writer = FolderWriter::open(from.path()).expect("the lock");
            writer.save_item("starter", &an_item(7, "Oak shelf", 18_000)).expect("the write");
        }
        let rules = package.join("rules");
        fs::create_dir_all(&rules).expect("the rules folder");
        let table = serde_json::json!({
            "version": crate::wire::RULE_VERSION,
            "id": "system-32-side",
            "rule": "side-panel-pattern",
            "label": "System 32 row on a side panel",
            "family": "fastener",
            "owner": { "kind": "standard" },
            "axes": [{ "kind": "values", "key": "thickness", "type": "length", "values": [18000] }],
            "result": [
                { "key": "length", "type": "length", "required": true },
                { "key": "pattern", "type": "positions", "required": true },
                { "key": "min-wall", "type": "length", "required": true },
                { "key": "engagement", "type": "length", "required": true },
            ],
            "cells": [{
                "keys": [18000],
                "result": {
                    "length": 20000,
                    "pattern": { "pitch": 32000, "setback": 37000, "min_corner": 32000, "count": { "kind": "fit" } },
                    "min-wall": 4000,
                    "engagement": 12000,
                },
            }],
        });
        write_json(&rules.join("system-32-side.json"), &table).expect("write the table");
        let mut manifest: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        manifest.rules.push("system-32-side".to_owned());
        write_json(&package.join(MANIFEST_FILE), &manifest).expect("write the manifest");
        assert!(FolderSource::at(from.path()).snapshot().expect("the source reads").rule("system-32-side").is_some());

        let handover = from.path().join("handover").join("starter");
        let writer = FolderWriter::open(from.path()).expect("the lock");
        writer.export_package("starter", &handover).expect("the export");
        drop(writer);
        assert!(handover.join("rules").join("system-32-side.json").is_file(), "the table travels with the package");

        let into = TempDir::new("import-rules");
        shop_folder(into.path());
        let mut writer = FolderWriter::open(into.path()).expect("the lock");
        writer.import_package(&handover).expect("the import accepts the table it brings");
        drop(writer);
        let target = FolderSource::at(into.path()).snapshot().expect("the target reads");
        assert!(target.rule("system-32-side").is_some(), "and the copy answers it");
    }

    #[test]
    fn an_import_that_claims_a_connected_number_is_refused_with_both_packages_named() {
        let from = TempDir::new("clash-source");
        package_folder(from.path());
        // The folder name is what a directory connects, the number is what it cannot share.
        let handover = from.path().join("supplier");
        let writer = FolderWriter::open(from.path()).expect("the lock");
        writer.export_package("starter", &handover).expect("the export");
        drop(writer);

        let into = TempDir::new("clash-target");
        package_folder(into.path());
        let mut writer = FolderWriter::open(into.path()).expect("the lock");
        let refusal = writer.import_package(&handover).expect_err("number 1 is already claimed");
        drop(writer);
        let sentence = refusal.to_string();
        assert!(sentence.contains("supplier") && sentence.contains("starter"), "both packages are named: {sentence}");
        assert!(!into.path().join(PACKAGES_DIR).join("supplier").exists(), "the copy did not stay");
        assert_eq!(
            FolderSource::at(into.path()).packages().expect("the list"),
            vec!["starter".to_owned()],
            "and the directory lists what it listed before"
        );
    }

    #[test]
    fn connect_shows_a_package_and_disconnect_hides_it_without_deleting_it() {
        let temp = TempDir::new("connect");
        package_folder(temp.path());
        let supplier = supplier_folder(temp.path(), false);
        let id = ItemId::new(2, 8).expect("an id");
        let source = FolderSource::at(temp.path());
        assert!(source.snapshot().expect("a snapshot").item(id).is_none(), "a loose folder is not connected");

        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let connected = writer.connect("supplier").expect("the connect");
        assert!(source.snapshot().expect("a snapshot").item(id).is_some(), "a connected package is read");
        assert_eq!(connected, writer.revision().expect("a stamp"), "the answer is the stamp the window polls");

        writer.disconnect("supplier").expect("the disconnect");
        assert!(source.snapshot().expect("a snapshot").item(id).is_none(), "a disconnected package is absent");
        assert!(supplier.is_dir(), "the folder stays: it is disconnected, not deleted");

        writer.connect("supplier").expect("the second connect");
        assert!(source.snapshot().expect("a snapshot").item(id).is_some(), "and coming back is one connect");
    }

    #[test]
    fn disconnecting_a_package_another_one_requires_is_refused_naming_both() {
        let temp = TempDir::new("required");
        let starter = package_folder(temp.path());
        supplier_folder(temp.path(), true);
        require(&starter, 2, "supplier", 1);
        FolderSource::at(temp.path()).snapshot().expect("the requirement is met");

        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let refusal = writer.disconnect("supplier").expect_err("starter requires it");
        let sentence = refusal.to_string();
        assert!(sentence.contains("starter") && sentence.contains("supplier"), "{sentence}");
        assert_eq!(
            FolderSource::at(temp.path()).packages().expect("the list"),
            vec!["starter".to_owned(), "supplier".to_owned()],
            "nothing was withdrawn"
        );
    }

    #[test]
    fn an_import_the_reader_would_refuse_writes_nothing() {
        let from = TempDir::new("refused-import");
        let package = package_folder(from.path());
        fs::write(
            package.join(ITEMS_DIR).join("sheet-material-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "no-such-kind", "name": "White melamine", "slug": "board-1",
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string(),
        )
        .expect("write the record");
        let handover = from.path().join("handover").join("starter");
        let writer = FolderWriter::open(from.path()).expect("the lock");
        writer.export_package("starter", &handover).expect("the export");
        drop(writer);

        let into = TempDir::new("refused-target");
        shop_folder(into.path());
        let mut writer = FolderWriter::open(into.path()).expect("the lock");
        let refusal = writer.import_package(&handover).expect_err("the record names no kind");
        drop(writer);
        assert!(refusal.to_string().contains("no-such-kind"), "{refusal}");
        assert!(!into.path().join(PACKAGES_DIR).join("starter").exists(), "the refused copy was removed");
        assert_eq!(
            FolderSource::at(into.path()).packages().expect("the list"),
            vec!["shop".to_owned()],
            "the directory is listed exactly as it was"
        );
    }

    #[test]
    fn an_export_into_a_folder_that_holds_something_is_refused() {
        let temp = TempDir::new("occupied");
        package_folder(temp.path());
        let target = temp.path().join("handover");
        fs::create_dir_all(&target).expect("create the target");
        fs::write(target.join("notes.txt"), "a person's folder").expect("write a file");
        let writer = FolderWriter::open(temp.path()).expect("the lock");
        let refusal = writer.export_package("starter", &target).expect_err("the folder is not empty");
        drop(writer);
        assert!(matches!(refusal, WriteError::NotEmpty { .. }), "{refusal}");
        assert_eq!(
            fs::read_to_string(target.join("notes.txt")).expect("the file"),
            "a person's folder",
            "nothing was written over it"
        );
    }

    /// The shop's fastener table, named and ruled as the caller says (O44).
    fn fastener_rule(id: &str, rule: &str) -> RuleTable {
        use crate::rule::{
            AxisDomain, AxisKey, AxisType, AxisValue, FieldType, Pattern, PatternCount, RuleAxis, RuleCell, RuleFamily,
            RuleField, RuleOwner, RuleTableParts, RuleValue,
        };
        let millimetres = units::Length::from_micrometres;
        let slug = |text: &str| Slug::new(text).expect("a slug");
        let axis = RuleAxis::of(
            slug("thickness"),
            AxisType::Length,
            AxisDomain::Values(vec![AxisValue::Length(millimetres(18_000))]),
        );
        let fields = [
            RuleField::new(slug("length"), FieldType::Length, true),
            RuleField::new(slug("pattern"), FieldType::Positions, true),
            RuleField::new(slug("min-wall"), FieldType::Length, true),
            RuleField::new(slug("engagement"), FieldType::Length, true),
        ];
        let cell = RuleCell::new(
            [AxisKey::point(AxisValue::Length(millimetres(18_000)))],
            [
                (slug("length"), RuleValue::Length(millimetres(20_000))),
                (
                    slug("pattern"),
                    RuleValue::Positions(Pattern::new(
                        millimetres(32_000),
                        millimetres(37_000),
                        millimetres(32_000),
                        PatternCount::Fit,
                    )),
                ),
                (slug("min-wall"), RuleValue::Length(millimetres(4_000))),
                (slug("engagement"), RuleValue::Length(millimetres(12_000))),
            ],
        );
        RuleTable::new(RuleTableParts {
            id: slug(id),
            label: "Shop pattern".to_owned(),
            family: RuleFamily::Fastener,
            rule: slug(rule),
            owner: RuleOwner::Standard,
            axes: vec![axis],
            fields: fields.to_vec(),
            cells: vec![cell],
        })
        .expect("a checked table")
    }

    #[test]
    fn a_rule_table_is_saved_listed_in_the_manifest_and_read_back() {
        // O44's Done: a rule created in the window survives a save and a reload.
        let temp = TempDir::new("rule-save");
        let package = package_folder(temp.path());
        let table = fastener_rule("shop-side", "side-panel-pattern");
        let before: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        assert!(before.rules.is_empty(), "the fixture ships no rule");

        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let path = writer.save_rule("starter", &table).expect("the write");
        drop(writer);
        assert_eq!(path, package.join(RULES_DIR).join("shop-side.json"));

        let after: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        assert_eq!(after.rules, vec!["shop-side".to_owned()], "the manifest names the table it carries");
        assert_eq!(
            after.package_version,
            before.package_version.saturating_add(1),
            "one save is one entry in the history a reader watches"
        );
        let reread = FolderSource::at(temp.path()).snapshot().expect("the folder reads back");
        assert_eq!(reread.rule("shop-side"), Some(&table), "the table the window saved answers every cell");
    }

    #[test]
    fn a_second_table_claiming_one_rule_and_owner_writes_nothing() {
        let temp = TempDir::new("rule-claimed");
        let package = package_folder(temp.path());
        let first = fastener_rule("shop-side", "side-panel-pattern");
        let second = fastener_rule("shop-drawer", "side-panel-pattern");
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        writer.save_rule("starter", &first).expect("the first table");
        let refusal = writer.save_rule("starter", &second).expect_err("one rule has one owner");
        writer.close();
        assert!(matches!(refusal, WriteError::Refused(CatalogError::RuleOwnerClaimed { .. })), "{refusal}");
        assert!(!package.join(RULES_DIR).join("shop-drawer.json").exists(), "the refused table was not written");
        let manifest: ManifestWire = read_json(&package.join(MANIFEST_FILE)).expect("the manifest");
        assert_eq!(manifest.rules, vec!["shop-side".to_owned()], "the folder is the one the first save left");
    }

    #[test]
    fn a_rule_table_round_trips_through_the_form_a_package_writes() {
        // The window writes `RuleTableWire`; the loader must read back the very table it checked.
        let table = fastener_rule("round-trip", "side-panel-pattern");
        let wire = crate::wire::RuleTableWire::from_table(&table);
        assert_eq!(wire.version, crate::wire::RULE_VERSION);
        assert_eq!(wire.to_table().expect("the written table reads"), table);
    }

    #[test]
    fn a_registry_row_is_saved_validated_and_read_back_on_a_new_revision() {
        let temp = TempDir::new("registry");
        let package = package_folder(temp.path());
        let before = FolderWriter::open(temp.path()).expect("the lock").revision().expect("a stamp");
        // The holder is dropped before the writer takes the lock again.
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let mut registry: RegistryWire = read_json(&package.join(REGISTRY_FILE)).expect("the registry");
        registry.folders.push(crate::wire::FolderWire {
            code: 3,
            slug: "sheets".to_owned(),
            label: "Sheets".to_owned(),
            parent: None,
        });
        let written = writer.save_registry("starter", &registry).expect("the registry writes");
        assert!(written.ends_with("registry.json"));
        let after = writer.revision().expect("a stamp");
        assert_ne!(before, after, "one write moves the revision");
        let snapshot = writer.snapshot().expect("read back");
        assert_eq!(snapshot.folders().by_slug("sheets").map(|folder| folder.code().get()), Some(3));

        // A registry the reader would refuse writes nothing.
        let mut broken = registry.clone();
        broken.kinds[0].sets.push("no-such-set".to_owned());
        let refusal = writer.save_registry("starter", &broken).expect_err("a missing set is refused");
        assert!(refusal.to_string().contains("no-such-set"), "{refusal}");
        assert_eq!(writer.revision().expect("a stamp"), after, "the refused write left the folder alone");
    }

    #[test]
    fn a_read_only_package_refuses_a_write_and_leaves_the_folder_alone() {
        let temp = TempDir::new("read-only");
        let package = package_folder(temp.path());
        let listing = CatalogueWire {
            version: CATALOGUE_VERSION,
            packages: vec!["starter".to_owned()],
            read_only: vec!["starter".to_owned()],
        };
        write_json(&temp.path().join(DIRECTORY_FILE), &listing).expect("the listing");
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let before = writer.revision().expect("a stamp");
        let item = an_item(1, "Oak shelf", 18_000);
        let refusal = writer.save_item("starter", &item).expect_err("a read-only package refuses");
        assert!(matches!(refusal, WriteError::ReadOnly { ref package } if package == "starter"), "{refusal}");
        let registry: RegistryWire = read_json(&package.join(REGISTRY_FILE)).expect("the registry");
        assert!(writer.save_registry("starter", &registry).is_err(), "the registry write is refused too");
        assert_eq!(writer.revision().expect("a stamp"), before, "nothing was written");
    }

    #[test]
    fn two_overlays_from_two_sources_coexist_and_one_source_twice_is_refused_naming_both() {
        let temp = TempDir::new("overlay-write");
        let package = package_folder(temp.path());
        let mut registry: RegistryWire = read_json(&package.join(REGISTRY_FILE)).expect("the registry");
        registry.systems = vec![
            crate::wire::SystemWire { id: "erp".to_owned(), label: "ERP".to_owned() },
            crate::wire::SystemWire { id: "dealer".to_owned(), label: "Dealer".to_owned() },
        ];
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        writer.save_registry("starter", &registry).expect("the systems land");
        let date = crate::property::Date::new(2026, 11, 20).expect("a date");
        let id = model::ItemId::new(1, 1).expect("an item id");
        let overlay = |name: &str, source: &str, minor: u64| {
            crate::overlay::Overlay::Prices(
                crate::overlay::PriceOverlay::new(
                    name,
                    crate::item::ExternalSystemId::new(source).expect("a system"),
                    date,
                    crate::money::Currency::new("RUB", 100).expect("a currency"),
                    [(id, crate::money::Money::from_minor(minor))],
                )
                .expect("an overlay"),
            )
        };
        let before = writer.revision().expect("a stamp");
        writer.save_overlay("starter", &overlay("erp-prices", "erp", 320_000)).expect("the first quote lands");
        let after = writer.revision().expect("a stamp");
        assert_ne!(before, after, "one overlay write moves the revision");
        writer.save_overlay("starter", &overlay("dealer-prices", "dealer", 350_000)).expect("the second source lands");
        let snapshot = writer.snapshot().expect("read back");
        let erp = crate::item::ExternalSystemId::new("erp").expect("a system");
        let dealer = crate::item::ExternalSystemId::new("dealer").expect("a system");
        assert_eq!(snapshot.quotes(id).count(), 2, "two sources quote one record at once");
        assert!(snapshot.on_hand(id, &erp).is_none(), "and a price is not stock");
        assert_eq!(
            snapshot.quotes(id).find(|quote| quote.source() == &dealer).map(|quote| quote.amount().minor()),
            Some(350_000)
        );
        let refusal =
            writer.save_overlay("starter", &overlay("erp-again", "erp", 1)).expect_err("one source, one quote");
        let sentence = refusal.to_string();
        assert!(sentence.contains("erp-prices") && sentence.contains("erp-again"), "{sentence}");
    }

    #[test]
    fn removing_the_last_overlay_removes_the_file_and_moves_the_revision() {
        let temp = TempDir::new("overlay-remove");
        let package = package_folder(temp.path());
        let mut registry: RegistryWire = read_json(&package.join(REGISTRY_FILE)).expect("the registry");
        registry.systems = vec![crate::wire::SystemWire { id: "erp".to_owned(), label: "ERP".to_owned() }];
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        writer.save_registry("starter", &registry).expect("the system lands");
        let date = crate::property::Date::new(2026, 11, 20).expect("a date");
        let id = model::ItemId::new(1, 1).expect("an item id");
        let overlay = crate::overlay::Overlay::Prices(
            crate::overlay::PriceOverlay::new(
                "prices-erp",
                crate::item::ExternalSystemId::new("erp").expect("a system"),
                date,
                crate::money::Currency::new("RUB", 100).expect("a currency"),
                [(id, crate::money::Money::from_minor(320_000))],
            )
            .expect("an overlay"),
        );
        writer.save_overlay("starter", &overlay).expect("the quote lands");
        let file = package.join(OVERLAYS_DIR).join("prices-erp.json");
        assert!(file.is_file());
        let before = writer.revision().expect("a stamp");
        writer.remove_overlay("starter", "prices-erp").expect("the overlay goes");
        assert!(!file.exists(), "the last row removes the file");
        let after = writer.revision().expect("a stamp");
        assert_ne!(before, after, "removing an overlay moves the revision");
        assert!(writer.snapshot().expect("read back").quotes(id).next().is_none());
        // Removing it again is a no-op, not a failure.
        let again = writer.revision().expect("a stamp");
        writer.remove_overlay("starter", "prices-erp").expect("missing is fine");
        assert_eq!(writer.revision().expect("a stamp"), again, "nothing moved");
    }

    #[test]
    fn deleting_a_folder_with_a_child_or_a_record_is_refused_naming_it() {
        let temp = TempDir::new("folder-delete");
        let package = package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let mut registry: RegistryWire = read_json(&package.join(REGISTRY_FILE)).expect("the registry");
        registry.folders = vec![
            crate::wire::FolderWire {
                code: 1,
                slug: "materials".to_owned(),
                label: "Materials".to_owned(),
                parent: None,
            },
            crate::wire::FolderWire { code: 2, slug: "sheets".to_owned(), label: "Sheets".to_owned(), parent: Some(1) },
            crate::wire::FolderWire { code: 3, slug: "edges".to_owned(), label: "Edges".to_owned(), parent: None },
        ];
        writer.save_registry("starter", &registry).expect("three folders land");
        let item = an_item(1, "Oak shelf", 18_000).filed_in(crate::folder::FolderCode::new(3).expect("a code"));
        writer.save_item("starter", &item).expect("the filed record lands");

        // A folder that still holds a child is refused and the child is named.
        let mut with_child = registry.clone();
        with_child.folders.retain(|folder| folder.code != 1);
        let refusal = writer.save_registry("starter", &with_child).expect_err("the child stays");
        let sentence = refusal.to_string();
        assert!(sentence.contains("folder `2`") || sentence.contains("2"), "{sentence}");
        assert_eq!(writer.snapshot().expect("read back").folders().len(), 3, "the folder stays whole");

        // A folder a record is filed in is refused and the record is named.
        let mut with_record = registry.clone();
        with_record.folders.retain(|folder| folder.code != 3);
        let refusal = writer.save_registry("starter", &with_record).expect_err("the record stays");
        let sentence = refusal.to_string();
        assert!(sentence.contains("1-1") && sentence.contains("edges"), "{sentence}");
        assert_eq!(writer.snapshot().expect("read back").folders().len(), 3, "the folder stays whole");
    }

    #[test]
    fn a_hundred_records_take_one_price_and_one_revision() {
        let temp = TempDir::new("bulk");
        let package = package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let items: Vec<NomenclatureItem> =
            (1..=100).map(|serial| an_item(serial, &format!("Board {serial:03}"), 18_000)).collect();
        let before = writer.snapshot().expect("snapshot").len();
        assert_eq!(before, 0);
        let initial = read_json::<ManifestWire>(&package.join(MANIFEST_FILE)).expect("the manifest").package_version;
        writer.save_items("starter", &items).expect("the hundred land in one write");
        assert_eq!(writer.snapshot().expect("snapshot").len(), 100);
        let version = read_json::<ManifestWire>(&package.join(MANIFEST_FILE)).expect("the manifest").package_version;
        assert_eq!(version, initial + 1, "the manifest moved once for the whole batch");
        let changed: Vec<NomenclatureItem> = items
            .iter()
            .map(|item| {
                item.clone().with_prop(
                    PropertyCode::new(1).expect("a code"),
                    PropertyValue::Length(units::Length::from_micrometres(22_000)),
                )
            })
            .collect();
        writer.save_items("starter", &changed).expect("the price edit lands in one write");
        let version = read_json::<ManifestWire>(&package.join(MANIFEST_FILE)).expect("the manifest").package_version;
        assert_eq!(version, initial + 2, "one revision for a hundred records");
        assert!(
            writer.snapshot().expect("snapshot").items().all(|item| item.prop(PropertyCode::new(1).expect("a code"))
                == Some(&PropertyValue::Length(units::Length::from_micrometres(22_000))))
        );
    }

    #[test]
    fn the_index_is_written_last_and_a_poll_reads_it_instead_of_the_records() {
        let temp = TempDir::new("index");
        let package = package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let items: Vec<NomenclatureItem> =
            (1..=5).map(|serial| an_item(serial, &format!("Board {serial}"), 18_000)).collect();
        writer.save_items("starter", &items).expect("the records land");
        let index_path = package.join(INDEX_FILE);
        assert!(index_path.is_file(), "the writer wrote the package index");
        let index: crate::wire::IndexWire = read_json(&index_path).expect("an index");
        assert_eq!(index.rows.len(), 5);
        assert_eq!(index.rows[0].file, "sheet-material-1.json");
        assert_eq!(index.rows[0].id, ItemId::new(1, 1).expect("an id"));
        assert_eq!(
            index.stamp,
            read_json::<ManifestWire>(&package.join(MANIFEST_FILE)).expect("manifest").package_version
        );

        // A package written by an older build carries no index and still opens.
        fs::remove_file(&index_path).expect("drop the index");
        assert_eq!(writer.snapshot().expect("the old folder loads").len(), 5);

        // Put the index back with one record write, then change one record file behind the writer's
        // back: the poll does not read the records (the revision stays), while a snapshot still
        // reads the file.
        writer.save_items("starter", std::slice::from_ref(&items[0])).expect("the index comes back");
        assert!(index_path.is_file(), "the write rewrote the index");
        let record = package.join(ITEMS_DIR).join("sheet-material-1.json");
        let before = writer.revision().expect("a stamp");
        let text = fs::read_to_string(&record).expect("the record");
        fs::write(&record, text.replace("Board 1", "Renamed behind the index")).expect("edit the record");
        assert_eq!(writer.revision().expect("a stamp"), before, "the poll reads the index, not the record files");
        assert_eq!(
            writer
                .snapshot()
                .expect("the snapshot reads records")
                .item(ItemId::new(1, 1).expect("an id"))
                .map(|item| item.name().to_owned()),
            Some("Renamed behind the index".to_owned()),
            "the index is a projection and never the replacement"
        );

        // An index that names a record file which is not there is a refusal naming both.
        fs::remove_file(&record).expect("remove the record");
        let refusal = writer.snapshot().expect_err("the index names a missing record");
        let sentence = refusal.to_string();
        assert!(sentence.contains("sheet-material-1.json") && sentence.contains("index.json"), "{sentence}");
    }

    #[test]
    fn a_part_file_is_copied_into_the_package_and_linked_in_one_write() {
        let temp = TempDir::new("attach-part");
        let package = package_folder(temp.path());
        let mut writer = FolderWriter::open(temp.path()).expect("the lock");
        let item = an_item(1, "Oak shelf", 18_000);
        writer.save_item("starter", &item).expect("the record lands");
        let version = || read_json::<ManifestWire>(&package.join(MANIFEST_FILE)).expect("the manifest").package_version;
        let before = version();
        let source = temp.path().join("drawer.z3l");
        let bytes = b"a scene document";
        let updated = writer.attach_part("starter", &item, &source, bytes).expect("the part attaches");
        let relative = updated.part().expect("a part").path().as_str().to_owned();
        assert_eq!(relative, "parts/drawer.z3l");
        assert_eq!(updated.part().expect("a part").hash(), &crate::part::ContentHash::of_bytes(bytes));
        assert!(updated.part().expect("a part").bounds().is_none(), "the box is measured by the resolver");
        assert_eq!(fs::read(package.join(&relative)).expect("the copied bytes"), bytes);
        assert_eq!(version(), before + 1, "one write, one revision");
        let read = writer.snapshot().expect("read back").item(item.id()).expect("the record").clone();
        assert_eq!(read.part().expect("the part").path().as_str(), relative);

        // The same bytes chosen twice reuse the one copy.
        let again = writer.attach_part("starter", &updated, &source, bytes).expect("attached again");
        assert_eq!(again.part().expect("a part").path().as_str(), relative);
        let files: Vec<_> = fs::read_dir(package.join("parts"))
            .expect("parts")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(files, vec!["drawer.z3l".to_owned()], "one copy, reused by its hash");

        // A different file with the same name never overwrites the first.
        let other = b"another scene document";
        let changed = writer.attach_part("starter", &again, &source, other).expect("the second file lands");
        let second = changed.part().expect("a part").path().as_str().to_owned();
        assert_ne!(second, relative);
        assert_eq!(second, "parts/drawer-1.z3l");
        assert_eq!(fs::read(package.join(&relative)).expect("the first copy stays"), bytes);
        assert_eq!(fs::read(package.join(&second)).expect("the second copy"), other);
    }
    #[test]
    fn a_new_package_is_installed_whole_and_refuses_a_number_another_holds() {
        let temp = TempDir::new("install-package");
        let registry: RegistryWire = serde_json::from_value(serde_json::json!({
            "version": REGISTRY_VERSION,
            "kinds": [{
                "code": 1, "slug": "sheet-material", "label": "Sheet material",
                "accepts": [1], "required": [1]
            }],
            "properties": [
                { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 100000 }
            ]
        }))
        .expect("a registry");
        let item = NomenclatureItem::new(
            ItemId::new(2, 1).expect("an id"),
            KindCode::new(1).expect("a kind"),
            "Hinge 35",
            Slug::new("a-1").expect("a slug"),
            BTreeMap::from([(
                PropertyCode::new(1).expect("a property"),
                PropertyValue::Length(units::Length::from_micrometres(18_000)),
            )]),
        )
        .expect("an item");
        let mut draft = PackageDraft::new("supplier", 2, "Supplier", registry.clone()).expect("a draft");
        draft.push_item(item);
        let mut writer = FolderWriter::open(temp.path()).expect("a writer");
        writer.install_package(draft).expect("the package installs");
        assert_eq!(FolderSource::at(temp.path()).packages().expect("the list"), ["supplier"]);
        assert_eq!(
            FolderSource::at(temp.path()).manifest("supplier").expect("its manifest").package_version,
            1,
            "the first write is one revision and one manifest version"
        );
        let snapshot = writer.snapshot().expect("the directory reads back");
        assert!(snapshot.item(ItemId::new(2, 1).expect("an id")).is_some(), "the record landed");

        let mut second = PackageDraft::new("other", 2, "Other", registry).expect("a draft");
        second.push_item(
            NomenclatureItem::new(
                ItemId::new(2, 2).expect("an id"),
                KindCode::new(1).expect("a kind"),
                "Other hinge",
                Slug::new("a-2").expect("a slug"),
                BTreeMap::from([(
                    PropertyCode::new(1).expect("a property"),
                    PropertyValue::Length(units::Length::from_micrometres(18_000)),
                )]),
            )
            .expect("an item"),
        );
        let refusal = writer.install_package(second).expect_err("number 2 is taken");
        assert!(matches!(refusal, WriteError::PackageIdClaimed { id: 2, .. }), "{refusal}");
        assert!(!temp.path().join(PACKAGES_DIR).join("other").exists(), "a refused install leaves no folder");
    }
}
