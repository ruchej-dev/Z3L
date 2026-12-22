//! Where a directory comes from: one port, and the folder that implements it.
//!
//! The port is what the shell and the tests hold; the folder is the first implementation
//! (`docs/domain/nomenclature.md` §14). A reader takes one snapshot and never writes, and a snapshot
//! is a whole `Catalogue` or an error — there is no half-loaded directory, because the editor runs
//! on the previous one until a new one validates (§13).
//!
//! ```text
//! nomenclature/
//!   directory.json                 the connected packages, in the order they load
//!   packages/<name>/manifest.json   the package's number, name and version
//!   packages/<name>/registry.json   the kinds, properties and families it declares
//!   packages/<name>/items/*.json    one record per file, stable order, diffable
//! ```
//!
//! Every refusal names the package and the file: a package arrives from a supplier, and a person has
//! to open the line the reader complains about.

use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Deserialize;

use crate::catalogue::Catalogue;
use crate::family::FamilyRegistry;
use crate::kind::KindRegistry;
use crate::property::PropertyRegistry;
use crate::rule::RuleTable;
use crate::wire::{
    CATALOGUE_VERSION, MANIFEST_VERSION, ManifestWire, OVERLAY_VERSION, OverlayWire, REGISTRY_VERSION, RULE_VERSION,
    RegistryWire, RuleTableWire,
};

/// The name of the file that lists the connected packages.
const DIRECTORY_FILE: &str = "directory.json";
/// The folder the packages live in.
const PACKAGES_DIR: &str = "packages";
/// The package's own index file: a projection of its record files, written last (O30).
const INDEX_FILE: &str = "index.json";
/// The manifest of one package.
const MANIFEST_FILE: &str = "manifest.json";
/// The registry rows of one package.
const REGISTRY_FILE: &str = "registry.json";
/// The folder one package's records live in.
const ITEMS_DIR: &str = "items";
/// The folder a package's overlays live in: stock on hand, and later other volatile rows (`§14`).
const OVERLAYS_DIR: &str = "overlays";
/// The folder a package's rule tables live in (`§12`, `§14`).
const RULES_DIR: &str = "rules";

/// Why a directory could not be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    /// A file could not be read.
    #[error("cannot read {path}: {reason}")]
    Read {
        /// The file that could not be read.
        path: PathBuf,
        /// The reason the operating system gave.
        reason: String,
    },
    /// A file does not match the schema of the package it belongs to.
    #[error("package `{package}`, {path}: {reason}")]
    File {
        /// The package the file belongs to.
        package: String,
        /// The file, relative to the directory's root.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// A package declares a schema this build does not read.
    #[error("package `{package}`, {path}: schema {found}, this build reads {expected}")]
    Version {
        /// The package the file belongs to.
        package: String,
        /// The file, relative to the directory's root.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The version this build writes.
        expected: u32,
    },
    /// A record names a package other than the one that carries it.
    #[error("package `{package}`, {path}: item `{item}` belongs to package {owner}")]
    ForeignItem {
        /// The package that carries the file.
        package: String,
        /// The file, relative to the directory's root.
        path: PathBuf,
        /// The id the record carries.
        item: model::ItemId,
        /// The package that id belongs to.
        owner: u32,
    },
    /// Two connected packages claim the same number, so the ids they own would collide.
    #[error("package `{package}`, {path}: number {id} is already claimed by package `{existing}`")]
    DuplicatePackage {
        /// The package that claims the number a second time.
        package: String,
        /// Its manifest.
        path: PathBuf,
        /// The number both packages claim.
        id: u32,
        /// The package that claimed it first.
        existing: String,
    },
    /// A package requires one the directory does not carry.
    #[error(
        "package `{package}`, {path}: requires package `{name}` (number {id}) at version {version}, which is not connected"
    )]
    RequiresMissing {
        /// The package that declares the requirement.
        package: String,
        /// Its manifest.
        path: PathBuf,
        /// The name of the package it needs.
        name: String,
        /// The number of the package it needs.
        id: u32,
        /// The content version it was written against.
        version: u32,
    },
    /// A package requires a newer version of one the directory carries.
    #[error(
        "package `{package}`, {path}: requires package `{name}` (number {id}) at version {version}, connected at {found}"
    )]
    RequiresStale {
        /// The package that declares the requirement.
        package: String,
        /// Its manifest.
        path: PathBuf,
        /// The name of the package it needs.
        name: String,
        /// The number of the package it needs.
        id: u32,
        /// The content version it was written against.
        version: u32,
        /// The content version the connected package carries.
        found: u32,
    },
    /// A package claims the number the program's own plain boards travel in.
    #[error(
        "package `{package}`, {path}: number {id} is the program's own, and the plain boards live there; a package may not claim it"
    )]
    ReservedPackage {
        /// The package that claims the reserved number.
        package: String,
        /// Its manifest.
        path: PathBuf,
        /// The number it claimed.
        id: u32,
    },
}

/// One connected package's manifest, as the loader read it.
struct Connected {
    package: String,
    path: PathBuf,
    manifest: ManifestWire,
}

/// One file read into the snapshot, with where it came from.
struct Loaded<T> {
    package: String,
    path: PathBuf,
    value: T,
}

/// The stamp of the files a directory is read from.
///
/// A directory is edited by another application, so a reader needs one cheap value that moves when
/// any file it reads changes and stays put when none did: the shell polls it off the frame path and
/// reads a new snapshot only when it moved (`docs/domain/nomenclature.md` §13).
///
/// It is the hash of every file's name, size and modification time, so it moves when a file is
/// added, removed or rewritten. It is compared, never stored and never written to a file, so a
/// build may change its value without a migration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Revision(u64);

impl Revision {
    /// The number itself, for a log line or a test that prints it.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Where an asset was found and whether its bytes still match the hash the record named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssetState {
    /// The file matches the hash the record declared.
    Current,
    /// The file changed since the record declared its hash: a new version to accept, never a swap.
    Changed {
        /// The hash the record declared.
        declared: String,
        /// The hash of the bytes on disk now.
        found: String,
    },
}

/// One asset resolved through the package chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedAsset {
    /// The package whose file won, in the chain's order.
    pub package: String,
    /// The file on disk.
    pub path: PathBuf,
    /// Whether the file still matches the declared hash.
    pub state: AssetState,
}

/// Checks every asset a record names: the package must carry the file and the path must stay
/// inside the package, so a copied package cannot point at another folder (`§5.5`).
fn check_assets(folder: &Path, package: &str, item_path: &Path, wire: &crate::wire::ItemWire) -> Result<(), LoadError> {
    fn walk(
        value: &crate::property::PropertyValue,
        folder: &Path,
        package: &str,
        item_path: &Path,
        item: model::ItemId,
    ) -> Result<(), LoadError> {
        match value {
            crate::property::PropertyValue::Asset(asset) => {
                let file = folder.join("assets").join(asset.path());
                let refuse = |reason: String| LoadError::File {
                    package: package.to_owned(),
                    path: item_path.to_path_buf(),
                    reason,
                };
                let canonical = fs::canonicalize(&file).map_err(|_| {
                    refuse(format!("item `{item}` names asset `{}`, which the package does not carry", asset.path()))
                })?;
                let root = fs::canonicalize(folder).map_err(|error| refuse(error.to_string()))?;
                if !canonical.starts_with(&root) || !canonical.is_file() {
                    return Err(refuse(format!(
                        "item `{item}` names asset `{}`, a path that leaves the package",
                        asset.path()
                    )));
                }
                Ok(())
            }
            crate::property::PropertyValue::Set(values) => {
                for element in values {
                    walk(element, folder, package, item_path, item)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    for value in wire.props.values() {
        walk(value, folder, package, item_path, wire.id)?;
    }
    Ok(())
}

/// A source of directory snapshots.
///
/// A reader hands over one value and never a live store (`§15`), so a consumer cannot hold half a
/// directory or accidentally depend on a package. The two halves are separate on purpose: a
/// revision costs one stat of each file, a snapshot parses and validates all of them, so the shell
/// polls the first far more often than it reads the second (`§13`).
pub trait CatalogueSource {
    /// Reads the directory as one validated snapshot.
    fn snapshot(&self) -> Result<Catalogue, LoadError>;

    /// The stamp of the files [`CatalogueSource::snapshot`] would read, without reading them.
    ///
    /// A file that is not there is part of the stamp too: a folder that gained its first package
    /// and one that lost one both move it, and a reader that cannot tell `NotFound` from a file it
    /// failed to stat cannot watch a folder at all.
    fn revision(&self) -> Result<Revision, LoadError>;
}

/// The names of the packages a directory lists, in the order they load.
#[derive(Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CatalogueWire {
    pub(crate) version: u32,
    #[serde(default)]
    pub(crate) packages: Vec<String>,
    /// The packages the directory marks read-only: the window refuses a write into one (ADR 0255).
    #[serde(default)]
    pub(crate) read_only: Vec<String>,
}

impl CatalogueWire {
    /// Whether `package` is marked read-only in this directory's list.
    pub(crate) fn is_read_only(&self, package: &str) -> bool {
        self.read_only.iter().any(|name| name == package)
    }
}

/// A package folder present under `packages/`, read from its manifest without connecting it.
///
/// Discovery is read-only: a folder with a valid manifest is offered to Connect, and Connect is what
/// validates the whole directory through [`crate::FolderWriter::connect`] before the list changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailablePackage {
    /// The folder name under `packages/`, which is the name a package connects by.
    pub folder: String,
    /// The manifest the folder declares, read through the same gate as a connected package.
    pub manifest: ManifestWire,
}

/// A directory read from a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderSource {
    root: PathBuf,
}

impl FolderSource {
    /// The folder at `root`.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder this source reads.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The manifest of one connected package: the number its item ids carry, its name and the
    /// version its writer bumps on every committed write.
    ///
    /// A writer needs the number before it can name the record it is about to write, and an editor
    /// needs the readable name to offer the package at all.
    pub fn manifest(&self, package: &str) -> Result<ManifestWire, LoadError> {
        let path = self.root.join(PACKAGES_DIR).join(package).join(MANIFEST_FILE);
        let manifest: ManifestWire = read_json(&path, package)?;
        if manifest.version != MANIFEST_VERSION {
            return Err(LoadError::Version {
                package: package.to_owned(),
                path,
                found: manifest.version,
                expected: MANIFEST_VERSION,
            });
        }
        Ok(manifest)
    }

    /// The packages a connected directory lists, in load order.
    ///
    /// A missing `directory.json` is an empty directory, not a failure: a workspace that has never
    /// connected a package has nothing to read, and the shell offers the starter one instead.
    pub fn packages(&self) -> Result<Vec<String>, LoadError> {
        connected(&self.root)
    }

    /// The packages the directory's own list marks read-only.
    pub fn read_only_packages(&self) -> Result<Vec<String>, LoadError> {
        Ok(read_listing(&self.root)?.read_only)
    }

    /// The package folders under `packages/` whose manifest reads, whether connected or not.
    ///
    /// A folder without a readable manifest of this build's schema is skipped: it is not a package
    /// this build could connect, and one broken folder must not hide every other one from the list.
    /// The order is the folder-name order, so two reads offer the same list.
    pub fn available_packages(&self) -> Result<Vec<AvailablePackage>, LoadError> {
        let dir = self.root.join(PACKAGES_DIR);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(LoadError::Read { path: dir, reason: error.to_string() }),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| LoadError::Read { path: dir.clone(), reason: error.to_string() })?;
            let Ok(kind) = entry.file_type() else { continue };
            if !kind.is_dir() {
                continue;
            }
            let Ok(name) = entry.file_name().into_string() else { continue };
            if name.starts_with('.') {
                continue;
            }
            names.push(name);
        }
        names.sort();
        let mut available = Vec::new();
        for name in names {
            if let Ok(manifest) = self.manifest(&name) {
                available.push(AvailablePackage { folder: name, manifest });
            }
        }
        Ok(available)
    }

    /// The registry rows one connected package declares, as the file holds them.
    pub fn registry(&self, package: &str) -> Result<RegistryWire, LoadError> {
        let path = self.root.join(PACKAGES_DIR).join(package).join(REGISTRY_FILE);
        read_json(&path, package)
    }

    /// Resolves an asset through the package chain: the workshop's own packages first, in the
    /// order the directory lists them, then the package that declared the record (`§5.5`).
    ///
    /// A file at the same path whose hash differs from the one the record named is answered as
    /// [`AssetState::Changed`] — a version to accept — and never silently swapped in.
    pub fn resolve_asset(&self, declaring: &str, asset: &crate::property::Asset) -> Result<ResolvedAsset, LoadError> {
        let listing = self.listing()?;
        let mut order: Vec<String> =
            listing.packages.iter().filter(|name| name.as_str() != declaring).cloned().collect();
        if listing.packages.iter().any(|name| name == declaring) {
            order.push(declaring.to_owned());
        }
        for package in order {
            let folder = self.root.join(PACKAGES_DIR).join(&package).join("assets");
            let path = folder.join(asset.path());
            let Ok(canonical) = fs::canonicalize(&path) else { continue };
            let Ok(root) = fs::canonicalize(self.root.join(PACKAGES_DIR).join(&package)) else { continue };
            if !canonical.starts_with(&root) || !canonical.is_file() {
                continue;
            }
            let bytes = fs::read(&canonical)
                .map_err(|error| LoadError::Read { path: canonical.clone(), reason: error.to_string() })?;
            let found = crate::part::ContentHash::of_bytes(&bytes);
            let state = if found.as_str() == asset.hash() {
                AssetState::Current
            } else {
                AssetState::Changed { declared: asset.hash().to_owned(), found: found.as_str().to_owned() }
            };
            return Ok(ResolvedAsset { package, path: canonical, state });
        }
        Err(LoadError::File {
            package: declaring.to_owned(),
            path: self.root.join(PACKAGES_DIR).join(declaring).join("assets").join(asset.path()),
            reason: format!("the package carries no asset `{}`", asset.path()),
        })
    }

    /// The connected packages, and the schema of the file that lists them.
    pub(crate) fn listing(&self) -> Result<CatalogueWire, LoadError> {
        read_listing(&self.root)
    }
}

impl FolderSource {
    /// The files a snapshot reads: the connected list, then every package's manifest, registry and
    /// records, in the order the loader reads them.
    ///
    /// A folder that is missing a level contributes no files instead of failing: the stamp exists
    /// to notice a change, and the snapshot is what refuses a package that is not there.
    fn watched(&self) -> Result<Vec<PathBuf>, LoadError> {
        let mut files = vec![self.root.join(DIRECTORY_FILE)];
        for package in self.packages()? {
            let folder = self.root.join(PACKAGES_DIR).join(&package);
            files.push(folder.join(MANIFEST_FILE));
            files.push(folder.join(REGISTRY_FILE));
            let index = folder.join(INDEX_FILE);
            let has_index = index.is_file();
            if has_index {
                // A package with an index states its own stamp: one file instead of a million.
                files.push(index);
            }
            if !has_index {
                let items = folder.join(ITEMS_DIR);
                let names = json_names(&items).map_err(|error| LoadError::Read {
                    path: items.clone(),
                    reason: format!("package `{package}`: {error}"),
                })?;
                for name in names.unwrap_or_default() {
                    files.push(items.join(name));
                }
            }
            // An overlay is one of the files a snapshot reads, so a supplier's new count moves the
            // stamp like a record does and a window that polls the folder reloads once (§13).
            let overlays = folder.join(OVERLAYS_DIR);
            let names = json_names(&overlays).map_err(|error| LoadError::Read {
                path: overlays.clone(),
                reason: format!("package `{package}`: {error}"),
            })?;
            for name in names.unwrap_or_default() {
                files.push(overlays.join(name));
            }
            // A rule table is a file a snapshot reads, so a supplier's new table moves the stamp.
            let rules = folder.join(RULES_DIR);
            let names = json_names(&rules).map_err(|error| LoadError::Read {
                path: rules.clone(),
                reason: format!("package `{package}`: {error}"),
            })?;
            for name in names.unwrap_or_default() {
                files.push(rules.join(name));
            }
        }
        Ok(files)
    }
}

impl CatalogueSource for FolderSource {
    fn revision(&self) -> Result<Revision, LoadError> {
        let mut hasher = DefaultHasher::new();
        for path in self.watched()? {
            path.hash(&mut hasher);
            let (modified, len) = stamp(&path)?;
            modified.hash(&mut hasher);
            len.hash(&mut hasher);
        }
        Ok(Revision(hasher.finish()))
    }

    fn snapshot(&self) -> Result<Catalogue, LoadError> {
        load(&self.root, &self.packages()?)
    }
}

/// Reads a chosen set of a directory's packages as one validated snapshot.
///
/// [`FolderSource::snapshot`] passes the names `directory.json` lists; the writer passes the list it
/// is about to write, so a connect, a disconnect and an import meet the loader's own refusals before
/// a file is touched (`§12`).
pub(crate) fn load(root: &Path, packages: &[String]) -> Result<Catalogue, LoadError> {
    load_inner(root, packages, None)
}

/// Reads a chosen set of a directory's packages with one package's registry replaced by a candidate
/// the writer is about to commit, so the loader's own rules decide whether it may be written.
pub(crate) fn load_with_registry(
    root: &Path,
    packages: &[String],
    package: &str,
    candidate: &RegistryWire,
) -> Result<Catalogue, LoadError> {
    load_inner(root, packages, Some((package, candidate)))
}

fn load_inner(
    root: &Path,
    packages: &[String],
    replacement: Option<(&str, &RegistryWire)>,
) -> Result<Catalogue, LoadError> {
    let mut axes = Vec::new();
    let mut kinds = Vec::new();
    let mut properties = Vec::new();
    let mut sets = Vec::new();
    let mut units = Vec::new();
    let mut folders = Vec::new();
    let mut families = Vec::new();
    let mut systems = Vec::new();
    let mut items = Vec::new();
    let mut overlays: Vec<Loaded<(String, OverlayWire)>> = Vec::new();
    let mut rules: Vec<Loaded<RuleTable>> = Vec::new();
    let mut connected: Vec<Connected> = Vec::new();
    for name in packages {
        let package = name.clone();
        let folder = root.join(PACKAGES_DIR).join(&package);
        let manifest_path = folder.join(MANIFEST_FILE);
        let manifest: ManifestWire = read_json(&manifest_path, &package)?;
        if manifest.version != MANIFEST_VERSION {
            return Err(LoadError::Version {
                package: package.clone(),
                path: manifest_path,
                found: manifest.version,
                expected: MANIFEST_VERSION,
            });
        }
        // Two folders that claim one number would own the same item ids, so the second one is
        // refused here rather than as a duplicated record three files later.
        if let Some(first) = connected.iter().find(|other| other.manifest.id == manifest.id) {
            return Err(LoadError::DuplicatePackage {
                package,
                path: manifest_path,
                id: manifest.id,
                existing: first.package.clone(),
            });
        }
        // The program's own plain boards live in a package number no folder may claim, so a workshop
        // record and a built-in one can never share an id (O36).
        if model::ItemId::is_reserved_package(manifest.id) {
            return Err(LoadError::ReservedPackage { package, path: manifest_path, id: manifest.id });
        }
        let owner = manifest.id;
        let listed = manifest.rules.clone();
        connected.push(Connected { package: package.clone(), path: manifest_path, manifest });

        let registry_path = folder.join(REGISTRY_FILE);
        let registry: RegistryWire = match replacement {
            Some((replaced, candidate)) if replaced == package => candidate.clone(),
            _ => read_json(&registry_path, &package)?,
        };
        if registry.version != REGISTRY_VERSION {
            return Err(LoadError::Version {
                package: package.clone(),
                path: registry_path,
                found: registry.version,
                expected: REGISTRY_VERSION,
            });
        }
        let rows = registry.rows().map_err(|error| LoadError::File {
            package: package.clone(),
            path: registry_path.clone(),
            reason: error.to_string(),
        })?;
        for row in rows.axes {
            axes.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }
        let (package_kinds, package_properties, package_families) = (rows.kinds, rows.properties, rows.families);
        for row in rows.systems {
            systems.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }
        for row in package_kinds {
            kinds.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }
        for row in package_properties {
            properties.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }
        for row in rows.sets {
            sets.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }
        for row in rows.units {
            units.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }
        for row in rows.folders {
            folders.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }
        for row in package_families {
            families.push(Loaded { package: package.clone(), path: registry_path.clone(), value: row });
        }

        let items_dir = folder.join(ITEMS_DIR);
        for entry in read_dir(&items_dir, &package)? {
            let path = items_dir.join(&entry);
            let wire: crate::wire::ItemWire = read_json(&path, &package)?;
            check_assets(&folder, &package, &path, &wire)?;
            if wire.id.package() != owner {
                return Err(LoadError::ForeignItem {
                    package: package.clone(),
                    path,
                    item: wire.id,
                    owner: wire.id.package(),
                });
            }
            items.push(Loaded { package: package.clone(), path, value: wire });
        }

        // A package with an index names every record file it carries: an index row pointing at a
        // record file that is not there is a readable refusal naming both, never a silent gap.
        let index_path = folder.join(INDEX_FILE);
        if index_path.is_file() {
            let wire: crate::wire::IndexWire = read_json(&index_path, &package)?;
            if wire.version != crate::wire::INDEX_VERSION {
                return Err(LoadError::Version {
                    package: package.clone(),
                    path: index_path.clone(),
                    found: wire.version,
                    expected: crate::wire::INDEX_VERSION,
                });
            }
            for row in &wire.rows {
                let record = folder.join(ITEMS_DIR).join(&row.file);
                if !record.is_file() {
                    return Err(LoadError::File {
                        package: package.clone(),
                        path: index_path.clone(),
                        reason: format!(
                            "the index names record file `{}`, which the package does not carry",
                            record.display()
                        ),
                    });
                }
            }
        }

        // A package without an overlay folder is complete: stock is volatile and most packages never
        // carry any (`§11`).
        let overlays_dir = folder.join(OVERLAYS_DIR);
        let names = json_names(&overlays_dir).map_err(|error| LoadError::Read {
            path: overlays_dir.clone(),
            reason: format!("package `{package}`: {error}"),
        })?;
        for entry in names.unwrap_or_default() {
            let path = overlays_dir.join(&entry);
            let wire: OverlayWire = read_json(&path, &package)?;
            if wire.version != OVERLAY_VERSION {
                return Err(LoadError::Version { package, path, found: wire.version, expected: OVERLAY_VERSION });
            }
            let name = entry.strip_suffix(".json").unwrap_or(&entry).to_owned();
            overlays.push(Loaded { package: package.clone(), path, value: (name, wire) });
        }

        // A table the package carries is a file, and the manifest names every one: a table the
        // manifest does not list is a mistake in the package, not a row to ignore (`§12`).
        let rules_dir = folder.join(RULES_DIR);
        let names = json_names(&rules_dir).map_err(|error| LoadError::Read {
            path: rules_dir.clone(),
            reason: format!("package `{package}`: {error}"),
        })?;
        for entry in names.unwrap_or_default() {
            let path = rules_dir.join(&entry);
            let wire: RuleTableWire = read_json(&path, &package)?;
            if wire.version != RULE_VERSION {
                return Err(LoadError::Version { package, path, found: wire.version, expected: RULE_VERSION });
            }
            if !listed.iter().any(|id| id == &wire.id) {
                return Err(LoadError::File {
                    package,
                    path,
                    reason: format!(
                        "the manifest does not list rule table `{}`; a package names every table it carries",
                        wire.id
                    ),
                });
            }
            let table = wire.to_table().map_err(|error| LoadError::File {
                package: package.clone(),
                path: path.clone(),
                reason: error.to_string(),
            })?;
            rules.push(Loaded { package: package.clone(), path, value: table });
        }
    }

    // A manifest that lists a table the package does not carry is a promise nothing keeps: the
    // reader refuses it instead of answering half the tables the package says it has.
    for package in &connected {
        for id in &package.manifest.rules {
            if rules.iter().any(|rule| rule.value.id().as_str() == id.as_str()) {
                continue;
            }
            let path = package.path.parent().map_or_else(|| PathBuf::from(RULES_DIR), |dir| dir.join(RULES_DIR));
            return Err(LoadError::File {
                package: package.package.clone(),
                path: path.join(format!("{id}.json")),
                reason: format!("the manifest lists rule table `{id}`, and the package carries no such file"),
            });
        }
    }

    // A requirement is checked against the whole set, never against load order: a package that
    // names another's rows is refused when that package is absent or older, whatever the order.
    for package in &connected {
        for requirement in &package.manifest.requires {
            let carried = connected.iter().find(|other| other.manifest.id == requirement.id);
            match carried {
                Some(other) if other.manifest.package_version < requirement.package_version => {
                    return Err(LoadError::RequiresStale {
                        package: package.package.clone(),
                        path: package.path.clone(),
                        name: requirement.name.clone(),
                        id: requirement.id,
                        version: requirement.package_version,
                        found: other.manifest.package_version,
                    });
                }
                Some(_) => {}
                None => {
                    return Err(LoadError::RequiresMissing {
                        package: package.package.clone(),
                        path: package.path.clone(),
                        name: requirement.name.clone(),
                        id: requirement.id,
                        version: requirement.package_version,
                    });
                }
            }
        }
    }

    let axes = crate::axes::AxisRegistry::new(axes.iter().map(|row| row.value.clone())).map_err(|error| {
        LoadError::File { package: String::new(), path: PathBuf::from(REGISTRY_FILE), reason: error.to_string() }
    })?;
    let properties = PropertyRegistry::new(properties.iter().map(|row| row.value.clone())).map_err(|error| {
        LoadError::File { package: String::new(), path: PathBuf::from(REGISTRY_FILE), reason: error.to_string() }
    })?;
    let families = FamilyRegistry::new(families.iter().map(|row| row.value.clone())).map_err(|error| {
        LoadError::File { package: String::new(), path: PathBuf::from(REGISTRY_FILE), reason: error.to_string() }
    })?;
    let sets = crate::set::SetRegistry::new(sets.iter().map(|row| row.value.clone())).map_err(|error| {
        LoadError::File { package: String::new(), path: PathBuf::from(REGISTRY_FILE), reason: error.to_string() }
    })?;
    // A kind's schema is its own rows plus the sets it cites, and a record is checked against that
    // schema and not against the rows the file happened to write beside the kind (`§4.1`, ADR 0255).
    // The fold happens here as well as in `Catalogue::new` because a record is turned into an item
    // before the catalogue exists, and a set-provided row would otherwise read as an unaccepted one.
    let kinds = KindRegistry::new(kinds.iter().map(|row| row.value.clone()))
        .and_then(|kinds| kinds.expanded(&sets))
        .map_err(|error| LoadError::File {
            package: String::new(),
            path: PathBuf::from(REGISTRY_FILE),
            reason: error.to_string(),
        })?;
    let units = crate::unit::UnitRegistry::new(units.iter().map(|row| row.value.clone())).map_err(|error| {
        LoadError::File { package: String::new(), path: PathBuf::from(REGISTRY_FILE), reason: error.to_string() }
    })?;
    let folders = crate::folder::FolderRegistry::new(folders.iter().map(|row| row.value.clone())).map_err(|error| {
        LoadError::File { package: String::new(), path: PathBuf::from(REGISTRY_FILE), reason: error.to_string() }
    })?;
    let systems =
        crate::external::ExternalSystemRegistry::new(systems.iter().map(|row| row.value.clone())).map_err(|error| {
            LoadError::File { package: String::new(), path: PathBuf::from(REGISTRY_FILE), reason: error.to_string() }
        })?;

    let mut records = Vec::with_capacity(items.len());
    for item in &items {
        let record = item.value.to_item(&kinds, &properties, &families, &folders, &units).map_err(|error| {
            LoadError::File { package: item.package.clone(), path: item.path.clone(), reason: error.to_string() }
        })?;
        records.push(record);
    }
    let directory = Catalogue::new(
        records,
        crate::catalogue::Registries { kinds, properties, families, systems, sets, units, folders, axes },
    )
    .map_err(|error| {
        let (package, path) = attributes(&items, &error);
        LoadError::File { package, path, reason: error.to_string() }
    })?;
    let directory = directory.with_rules(rules.iter().map(|rule| rule.value.clone())).map_err(|error| {
        let (package, path) = match &error {
            crate::CatalogError::UnknownItemRule { .. } => attributes(&items, &error),
            _ => rule_attributes(&rules, &error),
        };
        LoadError::File { package, path, reason: error.to_string() }
    })?;
    let mut stock = Vec::with_capacity(overlays.len());
    for overlay in &overlays {
        let (name, wire) = &overlay.value;
        stock.push(wire.to_overlay(name, directory.systems()).map_err(|error| LoadError::File {
            package: overlay.package.clone(),
            path: overlay.path.clone(),
            reason: error.to_string(),
        })?);
    }
    directory.with_overlays(stock).map(Catalogue::with_plain_boards).map_err(|error| LoadError::File {
        package: String::new(),
        path: PathBuf::from(OVERLAYS_DIR),
        reason: error.to_string(),
    })
}

/// The names of the packages a directory lists, in load order.
fn connected(root: &Path) -> Result<Vec<String>, LoadError> {
    Ok(read_listing(root)?.packages)
}

/// The file that lists the connected packages, as it was written.
///
/// A missing file is an empty list at the current schema rather than a refusal: a workspace that has
/// never connected a package has nothing to read (`§13`).
fn read_listing(root: &Path) -> Result<CatalogueWire, LoadError> {
    let path = root.join(DIRECTORY_FILE);
    let empty = CatalogueWire { version: CATALOGUE_VERSION, packages: Vec::new(), read_only: Vec::new() };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(empty),
        Err(error) => return Err(LoadError::Read { path, reason: error.to_string() }),
    };
    let wire: CatalogueWire = serde_json::from_str(&text).map_err(|error| LoadError::File {
        package: DIRECTORY_FILE.to_owned(),
        path: path.clone(),
        reason: error.to_string(),
    })?;
    if wire.version != CATALOGUE_VERSION {
        return Err(LoadError::Version {
            package: DIRECTORY_FILE.to_owned(),
            path,
            found: wire.version,
            expected: CATALOGUE_VERSION,
        });
    }
    Ok(wire)
}

/// The package and file an item-level refusal belongs to.
fn attributes(items: &[Loaded<crate::wire::ItemWire>], error: &crate::CatalogError) -> (String, PathBuf) {
    let id = match error {
        crate::CatalogError::MissingProperty { item, .. }
        | crate::CatalogError::PropertyNotAccepted { item, .. }
        | crate::CatalogError::Property { item, .. }
        | crate::CatalogError::UnknownKind { item, .. }
        | crate::CatalogError::UnknownProperty { item, .. }
        | crate::CatalogError::DuplicateItem { id: item }
        | crate::CatalogError::DuplicateItemSlug { item, .. }
        | crate::CatalogError::DuplicateExternalKey { item, .. }
        | crate::CatalogError::UnknownItemRule { item, .. } => Some(*item),
        _ => None,
    };
    items
        .iter()
        .find(|item| Some(item.value.id) == id)
        .map(|item| (item.package.clone(), item.path.clone()))
        .unwrap_or_else(|| (String::new(), PathBuf::from(ITEMS_DIR)))
}

/// The package and the file a rule-table refusal belongs to.
///
/// A table is checked against the whole directory, so the refusal names the table or the rule it
/// belongs to; this turns that name back into the file a person has to open.
fn rule_attributes(rules: &[Loaded<RuleTable>], error: &crate::CatalogError) -> (String, PathBuf) {
    let id = match error {
        crate::CatalogError::DuplicateRule { id } => Some(id.clone()),
        crate::CatalogError::RuleOwnerClaimed { rule, .. } => {
            rules.iter().find(|loaded| loaded.value.rule().as_str() == rule).map(|loaded| loaded.value.id().to_string())
        }
        crate::CatalogError::RuleUnknownOwner { table, .. } | crate::CatalogError::RuleUnknownItem { table, .. } => {
            Some(table.clone())
        }
        _ => None,
    };
    id.and_then(|id| {
        rules
            .iter()
            .find(|loaded| loaded.value.id().as_str() == id)
            .map(|loaded| (loaded.package.clone(), loaded.path.clone()))
    })
    .unwrap_or_else(|| (String::new(), PathBuf::from(RULES_DIR)))
}

/// Reads one JSON file, naming it and its package when it cannot be read or parsed.
fn read_json<T: for<'de> Deserialize<'de>>(path: &Path, package: &str) -> Result<T, LoadError> {
    let text = fs::read_to_string(path)
        .map_err(|error| LoadError::Read { path: path.to_path_buf(), reason: error.to_string() })?;
    serde_json::from_str(&text).map_err(|error| LoadError::File {
        package: package.to_owned(),
        path: path.to_path_buf(),
        reason: error.to_string(),
    })
}

/// The `*.json` files of one folder, in name order, so two loads of one directory agree.
fn read_dir(folder: &Path, package: &str) -> Result<Vec<String>, LoadError> {
    let named = |reason: String| LoadError::Read {
        path: folder.to_path_buf(),
        reason: format!("package `{package}`: {reason}"),
    };
    match json_names(folder) {
        Ok(Some(names)) => Ok(names),
        Ok(None) => Err(named("the folder is not there".to_owned())),
        Err(error) => Err(named(error.to_string())),
    }
}

/// The `*.json` files of one folder in name order, or `None` when the folder is not there.
fn json_names(folder: &Path) -> io::Result<Option<Vec<String>>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.ends_with(".json") {
            names.push(name);
        }
    }
    names.sort();
    Ok(Some(names))
}

/// The modification time and the size of one file, or zeroes when it is not there.
///
/// A file that cannot be stat'ed for any other reason is a refusal: a reader that silently stamped
/// `NotFound` over a permission error would reload the folder on every poll of a broken mount.
fn stamp(path: &Path) -> Result<(u128, u64), LoadError> {
    match fs::metadata(path) {
        Ok(metadata) => {
            let modified = metadata.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
            Ok((modified.map_or(0, |elapsed| elapsed.as_nanos()), metadata.len()))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok((0, 0)),
        Err(error) => Err(LoadError::Read { path: path.to_path_buf(), reason: error.to_string() }),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::collections::BTreeMap;
    use std::time::{SystemTime, UNIX_EPOCH};

    use model::ItemId;
    use units::Length;

    use super::*;
    use crate::rule::AxisValue;
    use crate::slug::Slug;

    /// A directory under the system temporary folder, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos()).unwrap_or(0);
            let path = std::env::temp_dir().join(format!("catalog-{tag}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&path).expect("create the temporary directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Writes the starter package's folder and lists it as connected.
    fn starter_folder(root: &Path) -> PathBuf {
        let package = root.join(PACKAGES_DIR).join("starter");
        fs::create_dir_all(package.join(ITEMS_DIR)).expect("create the package");
        fs::write(root.join(DIRECTORY_FILE), serde_json::json!({ "version": 1, "packages": ["starter"] }).to_string())
            .expect("write the connected list");
        fs::write(
            package.join(MANIFEST_FILE),
            serde_json::json!({ "version": MANIFEST_VERSION, "id": 1, "name": "Starter", "package_version": 1 })
                .to_string(),
        )
        .expect("write the manifest");
        fs::write(
            package.join(REGISTRY_FILE),
            serde_json::json!({
                "version": 2,
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 1000000 },
                    { "code": 2, "slug": "width", "label": "Width", "type": "length", "min_um": 1000, "max_um": 1000000 },
                    { "code": 3, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48 }
                ],
                "kinds": [{
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1, 2, 3], "required": [1], "traits": ["sheet", "nestable"]
                }, {
                    "code": 2, "slug": "edge-banding", "label": "Edge banding",
                    "accepts": [1, 2, 3], "required": [1, 2], "traits": ["banded", "bought"]
                }],
                "families": []
            })
            .to_string(),
        )
        .expect("write the registry");
        fs::write(
            package.join(ITEMS_DIR).join("board-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "White melamine", "slug": "board-1",
                "props": { "thickness": { "type": "length", "value": 18000 }, "color": { "type": "text", "value": "white" } }
            })
            .to_string(),
        )
        .expect("write the record");
        fs::write(
            package.join(ITEMS_DIR).join("band-101.json"),
            serde_json::json!({
                "id": "1-101", "kind": "edge-banding", "name": "PVC edge", "slug": "band-101",
                "props": {
                    "thickness": { "type": "length", "value": 2000 },
                    "width": { "type": "length", "value": 22000 },
                    "color": { "type": "text", "value": "white" }
                }
            })
            .to_string(),
        )
        .expect("write the band");
        package
    }

    #[test]
    fn available_packages_lists_every_folder_with_a_readable_manifest() {
        let temp = TempDir::new("available");
        starter_folder(&temp.0);
        let supplier = temp.0.join(PACKAGES_DIR).join("supplier");
        fs::create_dir_all(&supplier).expect("the supplier folder");
        fs::write(
            supplier.join(MANIFEST_FILE),
            serde_json::json!({ "version": MANIFEST_VERSION, "id": 2, "name": "Supplier", "package_version": 3 })
                .to_string(),
        )
        .expect("the supplier manifest");
        let broken = temp.0.join(PACKAGES_DIR).join("broken");
        fs::create_dir_all(&broken).expect("the broken folder");
        fs::write(broken.join(MANIFEST_FILE), "not json").expect("the broken manifest");
        let available = FolderSource::at(&temp.0).available_packages().expect("the listing reads");
        let names: Vec<&str> = available.iter().map(|entry| entry.folder.as_str()).collect();
        assert_eq!(names, ["starter", "supplier"], "the manifest of each valid folder is offered, broken ones skipped");
        let supplier = available.iter().find(|entry| entry.folder == "supplier").expect("the supplier entry");
        assert_eq!(supplier.manifest.name, "Supplier");
        assert_eq!(supplier.manifest.package_version, 3);
    }

    #[test]
    fn a_package_folder_loads_as_one_snapshot() {
        let temp = TempDir::new("load");
        starter_folder(&temp.0);
        let directory = FolderSource::at(&temp.0).snapshot().expect("the package loads");
        assert_eq!(directory.len(), 2, "a sheet and a band");
        let id = ItemId::new(1, 1).expect("an item id");
        let board = directory.board(id).expect("a board");
        assert_eq!(board.name, "White melamine");
        assert_eq!(board.thickness, units::Length::from_micrometres(18_000));
        assert_eq!(board.color.as_deref(), Some("white"), "a property is named by its slug");
        let band = directory.banding(ItemId::new(1, 101).expect("an item id")).expect("a band");
        assert_eq!(
            (band.thickness, band.width),
            (units::Length::from_micrometres(2_000), units::Length::from_micrometres(22_000))
        );
    }

    /// A package whose kind is composed from a set, and one record carrying a row the set names.
    ///
    /// This is the shape ADR 0255 asks a workshop to write: the kind declares no accepted row of its
    /// own and cites the sets its schema is composed from.
    fn set_composed_folder(root: &Path) -> PathBuf {
        let package = root.join(PACKAGES_DIR).join("workshop");
        fs::create_dir_all(package.join(ITEMS_DIR)).expect("create the package");
        fs::write(root.join(DIRECTORY_FILE), serde_json::json!({ "version": 1, "packages": ["workshop"] }).to_string())
            .expect("write the connected list");
        fs::write(
            package.join(MANIFEST_FILE),
            serde_json::json!({ "version": MANIFEST_VERSION, "id": 1, "name": "Workshop", "package_version": 1 })
                .to_string(),
        )
        .expect("write the manifest");
        fs::write(
            package.join(REGISTRY_FILE),
            serde_json::json!({
                "version": 2,
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 400, "max_um": 1000000 },
                    { "code": 2, "slug": "color", "label": "Decor", "type": "text", "max_chars": 48 }
                ],
                "sets": [{
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "entries": [
                        { "property": 1, "required": true },
                        { "property": 2, "required": false }
                    ]
                }],
                "kinds": [{
                    "code": 1, "slug": "chipboard", "label": "Chipboard",
                    "accepts": [], "required": [], "sets": ["sheet-material"], "traits": ["sheet", "price-sheet"]
                }],
                "units": [{ "code": 5, "slug": "sheet", "label": "Sheet", "quantity": "count", "scale": 1, "decimals": 0 }],
                "families": []
            })
            .to_string(),
        )
        .expect("write the registry");
        fs::write(
            package.join(ITEMS_DIR).join("board-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "chipboard", "name": "Graphite oak", "slug": "board-1",
                "unit": "sheet",
                "props": {
                    "thickness": { "type": "length", "value": 25000 },
                    "color": { "type": "text", "value": "graphite oak" }
                }
            })
            .to_string(),
        )
        .expect("write the record");
        package
    }

    #[test]
    fn a_record_carrying_a_row_its_kind_takes_from_a_set_reads_back() {
        // The fold that composes a kind's schema happens in `Catalogue::new`, and a record is turned
        // into an item before the catalogue exists: read against the rows the file wrote beside the
        // kind alone, a set-provided property looked like an unaccepted one and the package refused.
        let temp = TempDir::new("set-composed");
        set_composed_folder(&temp.0);
        let directory = FolderSource::at(&temp.0).snapshot().expect("a kind composed from its sets loads");
        let id = ItemId::new(1, 1).expect("an item id");
        let board = directory.board(id).expect("a board");
        assert_eq!(board.thickness, units::Length::from_micrometres(25_000));
        assert_eq!(board.color.as_deref(), Some("graphite oak"), "a row the set names is the record's");
        let kind = directory.kinds().by_slug("chipboard").expect("the kind");
        assert_eq!(kind.accepts().len(), 2, "the schema is the set's, once folded in");
    }

    #[test]
    fn a_workshop_directory_carries_the_plain_boards_of_the_materials_it_names() {
        // The set is installed on whatever directory the workshop connects, and it speaks that
        // directory's own words: the fixture declares a `chipboard` kind with a thickness, so its
        // five chipboard thicknesses are offered and no other material is, because the directory
        // never declared one (O36).
        let temp = TempDir::new("plain");
        set_composed_folder(&temp.0);
        let directory = FolderSource::at(&temp.0).snapshot().expect("the package loads");
        let plain: Vec<_> = directory.plain_boards().collect();
        assert_eq!(plain.len(), 5, "the workshop names a chipboard, so its thicknesses are offered");
        assert!(plain.iter().all(|board| board.built_in && board.color.is_none()));
        assert_eq!(plain.first().map(|board| board.thickness), Some(Length::from_micrometres(10_000)));
        let sixteen = directory.plain_board(Length::from_micrometres(16_000)).expect("the plain 16 mm board");
        assert_eq!(sixteen.id.package(), ItemId::BUILT_IN_PACKAGE);
        assert_eq!(sixteen.name, "Chipboard 16 mm");
        // The workshop's own record still answers first, and the plain boards come after it.
        let own = directory.boards().next().expect("a board");
        assert_eq!(own.id, ItemId::new(1, 1).expect("the fixture's record"));
        assert!(!own.built_in);
        assert_eq!(directory.len(), 1, "a plain board is not a row of the directory");
    }

    #[test]
    fn a_package_claiming_the_program_s_own_number_is_refused() {
        // The plain boards live in a package number outside the space a manifest allocates itself,
        // so a workshop record and a built-in one can never collide: a folder that claims the number
        // is refused by name instead of quietly owning the same ids (O36).
        let temp = TempDir::new("reserved");
        let package = starter_folder(&temp.0);
        let manifest = package.join(MANIFEST_FILE);
        let mut row: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&manifest).expect("the manifest")).expect("a manifest");
        row["id"] = serde_json::json!(ItemId::BUILT_IN_PACKAGE);
        fs::write(&manifest, row.to_string()).expect("write the manifest");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("the number is the program's own");
        let sentence = refusal.to_string();
        assert!(sentence.contains(&ItemId::BUILT_IN_PACKAGE.to_string()), "the number is named: {sentence}");
        assert!(sentence.contains("the program's own"), "and so is whose it is: {sentence}");
    }

    /// Adds the `erp` system to the starter package's registry and writes one overlay beside it.
    fn with_overlay(package: &Path, file: &str, source: &str, rows: serde_json::Value) {
        let path = package.join(REGISTRY_FILE);
        let mut registry: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("the registry")).expect("a registry");
        registry["systems"] = serde_json::json!([{ "id": "erp", "label": "ERP" }]);
        fs::write(&path, registry.to_string()).expect("write the registry");
        let overlays = package.join(OVERLAYS_DIR);
        fs::create_dir_all(&overlays).expect("create the overlay folder");
        let overlay = serde_json::json!({
            "version": 1,
            "kind": "stock",
            "source": source,
            "date": { "year": 2026, "month": 11, "day": 20 },
            "rows": rows
        });
        fs::write(overlays.join(file), overlay.to_string()).expect("write the overlay");
    }

    #[test]
    fn an_overlay_answers_the_stock_of_a_record_and_writes_nothing_on_the_record() {
        let temp = TempDir::new("overlay");
        let package = starter_folder(&temp.0);
        with_overlay(&package, "erp-stock.json", "erp", serde_json::json!([{ "id": "1-1", "on_hand": 12 }]));
        let source = FolderSource::at(&temp.0);
        let directory = source.snapshot().expect("the package loads with its overlay");
        let id = ItemId::new(1, 1).expect("an item id");
        let erp = crate::item::ExternalSystemId::new("erp").expect("a system");
        let on_hand = directory.on_hand(id, &erp).expect("the overlay counts the board");
        assert_eq!(on_hand.count(), 12);
        assert_eq!(on_hand.overlay(), "erp-stock");
        assert_eq!(on_hand.source().as_str(), "erp");
        assert_eq!((on_hand.date().year(), on_hand.date().month(), on_hand.date().day()), (2026, 11, 20));
        assert_eq!(directory.overlays().len(), 1);
        assert!(
            directory.on_hand(ItemId::new(1, 101).expect("an item id"), &erp).is_none(),
            "a record the overlay does not name has no count, not a zero"
        );
        // Stock is an overlay and not a property: the record carries the two values its file wrote and
        // nothing the overlay mentions.
        assert_eq!(directory.item(id).map(|item| item.props().len()), Some(2), "thickness and decor");
    }

    #[test]
    fn a_new_overlay_moves_the_stamp_a_window_polls() {
        let temp = TempDir::new("overlay-stamp");
        let package = starter_folder(&temp.0);
        with_overlay(&package, "erp-stock.json", "erp", serde_json::json!([{ "id": "1-1", "on_hand": 12 }]));
        let source = FolderSource::at(&temp.0);
        let before = source.revision().expect("a stamp");
        with_overlay(&package, "erp-stock.json", "erp", serde_json::json!([{ "id": "1-1", "on_hand": 7 }]));
        assert_ne!(source.revision().expect("a stamp"), before, "a supplier's new count is one reload");
        assert_eq!(
            source
                .snapshot()
                .expect("the snapshot")
                .on_hand(
                    ItemId::new(1, 1).expect("an item id"),
                    &crate::item::ExternalSystemId::new("erp").expect("a system"),
                )
                .map(|on| on.count()),
            Some(7)
        );
    }

    #[test]
    fn an_overlay_written_by_an_undeclared_system_is_refused_with_its_name() {
        let temp = TempDir::new("overlay-system");
        let package = starter_folder(&temp.0);
        with_overlay(&package, "handbook.json", "1c", serde_json::json!([{ "id": "1-1", "on_hand": 3 }]));
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("no package declares `1c`");
        let sentence = refusal.to_string();
        assert!(sentence.contains("handbook") && sentence.contains("`1c`"), "{sentence}");
    }

    #[test]
    fn two_overlays_that_count_one_record_are_refused_with_both_named() {
        let temp = TempDir::new("overlay-twice");
        let package = starter_folder(&temp.0);
        with_overlay(&package, "erp-stock.json", "erp", serde_json::json!([{ "id": "1-1", "on_hand": 12 }]));
        let overlays = package.join(OVERLAYS_DIR);
        let second = serde_json::json!({
            "version": 1, "kind": "stock", "source": "erp", "date": { "year": 2026, "month": 11, "day": 20 },
            "rows": [{ "id": "1-1", "on_hand": 4 }]
        });
        fs::write(overlays.join("counting.json"), second.to_string()).expect("write the second overlay");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("one record, one stock");
        let sentence = refusal.to_string();
        assert!(
            sentence.contains("1-1") && sentence.contains("erp-stock") && sentence.contains("counting"),
            "{sentence}"
        );
    }

    #[test]
    fn two_overlays_from_different_sources_coexist_and_one_price_overlay_quotes() {
        let temp = TempDir::new("overlay-sources");
        let package = starter_folder(&temp.0);
        with_overlay(&package, "erp-stock.json", "erp", serde_json::json!([{ "id": "1-1", "on_hand": 12 }]));
        // Register a second system and write its stock and a price overlay for the same record.
        let path = package.join(REGISTRY_FILE);
        let mut registry: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("the registry")).expect("a registry");
        registry["systems"] = serde_json::json!([
            { "id": "erp", "label": "ERP" },
            { "id": "dealer", "label": "Dealer" }
        ]);
        fs::write(&path, registry.to_string()).expect("write the registry");
        let overlays = package.join(OVERLAYS_DIR);
        let other = serde_json::json!({
            "version": 1, "kind": "stock", "source": "dealer",
            "date": { "year": 2026, "month": 11, "day": 21 },
            "rows": [{ "id": "1-1", "on_hand": 4 }]
        });
        fs::write(overlays.join("dealer-stock.json"), other.to_string()).expect("write the second source");
        let prices = serde_json::json!({
            "version": 1, "kind": "price", "source": "dealer", "currency": "RUB",
            "date": { "year": 2026, "month": 11, "day": 21 },
            "rows": [{ "id": "1-1", "price_minor": 320000 }]
        });
        fs::write(overlays.join("dealer-prices.json"), prices.to_string()).expect("write the price overlay");
        let directory = FolderSource::at(&temp.0).snapshot().expect("two sources load");
        let id = ItemId::new(1, 1).expect("an item id");
        let erp = crate::item::ExternalSystemId::new("erp").expect("a system");
        let dealer = crate::item::ExternalSystemId::new("dealer").expect("a system");
        assert_eq!(directory.on_hand(id, &erp).map(|row| row.count()), Some(12));
        assert_eq!(directory.on_hand(id, &dealer).map(|row| row.count()), Some(4));
        assert_eq!(directory.stocks(id).count(), 2);
        let quotes: Vec<_> = directory.quotes(id).collect();
        assert_eq!(quotes.len(), 1);
        assert_eq!(quotes[0].amount().minor(), 320_000);
        assert_eq!(quotes[0].currency().code(), "RUB");
        assert_eq!(quotes[0].source().as_str(), "dealer");
        assert_eq!(directory.overlays().len(), 3);
    }

    /// Two connected packages: `shop` first and `supplier` declaring one record with an asset.
    fn asset_packages(root: &Path, declared_hash: &str, asset_path: &str) {
        for (name, id) in [("shop", 2u32), ("supplier", 1u32)] {
            let package = root.join(PACKAGES_DIR).join(name);
            fs::create_dir_all(package.join(ITEMS_DIR)).expect("the package folder");
            fs::write(
                package.join(MANIFEST_FILE),
                serde_json::json!({ "version": MANIFEST_VERSION, "id": id, "name": name, "package_version": 1 })
                    .to_string(),
            )
            .expect("the manifest");
            fs::write(
                package.join(REGISTRY_FILE),
                serde_json::json!({ "version": 2, "properties": [], "kinds": [], "families": [] }).to_string(),
            )
            .expect("the registry");
        }
        fs::write(
            root.join(DIRECTORY_FILE),
            serde_json::json!({ "version": 1, "packages": ["shop", "supplier"] }).to_string(),
        )
        .expect("the listing");
        let supplier = root.join(PACKAGES_DIR).join("supplier");
        fs::write(
            supplier.join(REGISTRY_FILE),
            serde_json::json!({
                "version": 2,
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 1000000 },
                    { "code": 4, "slug": "picture", "label": "Picture", "type": "asset" }
                ],
                "kinds": [{
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1, 4], "required": [1], "traits": ["sheet"]
                }]
            })
            .to_string(),
        )
        .expect("the registry");
        fs::write(
            supplier.join(ITEMS_DIR).join("sheet-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak", "slug": "oak",
                "props": {
                    "thickness": { "type": "length", "value": 18000 },
                    "picture": { "type": "asset", "value": { "path": asset_path, "hash": declared_hash } }
                }
            })
            .to_string(),
        )
        .expect("the record");
    }

    fn write_asset(package: &Path, relative: &str, bytes: &[u8]) {
        let path = package.join("assets").join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("the asset folder");
        }
        fs::write(path, bytes).expect("the asset");
    }

    #[test]
    fn an_asset_is_found_in_the_workshop_package_first_and_a_change_is_a_notice() {
        let temp = TempDir::new("asset-chain");
        let shop_hash = crate::part::ContentHash::of_bytes(b"shop picture");
        asset_packages(&temp.0, shop_hash.as_str(), "pictures/oak.png");
        let shop = temp.0.join(PACKAGES_DIR).join("shop");
        let supplier = temp.0.join(PACKAGES_DIR).join("supplier");
        write_asset(&supplier, "pictures/oak.png", b"supplier picture");
        write_asset(&shop, "pictures/oak.png", b"shop picture");
        let source = FolderSource::at(&temp.0);
        let _directory = source.snapshot().expect("the package chain loads");
        let declared = crate::property::Asset::new("pictures/oak.png", shop_hash.as_str()).expect("an asset");
        let resolved = source.resolve_asset("supplier", &declared).expect("resolved");
        assert_eq!(resolved.package, "shop", "the workshop package wins over the declaring one");
        assert_eq!(resolved.path, fs::canonicalize(shop.join("assets").join("pictures/oak.png")).expect("a path"));
        assert_eq!(resolved.state, AssetState::Current);

        // The workshop replaces its picture: the record's hash no longer matches, and the answer is a
        // version to accept rather than a silent swap.
        write_asset(&shop, "pictures/oak.png", b"a new picture");
        let changed = source.resolve_asset("supplier", &declared).expect("resolved");
        assert_eq!(
            changed.state,
            AssetState::Changed {
                declared: shop_hash.as_str().to_owned(),
                found: crate::part::ContentHash::of_bytes(b"a new picture").as_str().to_owned(),
            }
        );
        assert_eq!(changed.package, "shop");
    }

    #[test]
    fn an_asset_path_leaving_its_package_or_missing_is_a_load_refusal() {
        let temp = TempDir::new("asset-refused");
        asset_packages(&temp.0, "abc", "../outside.png");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("a path leaving the package");
        let sentence = refusal.to_string();
        assert!(sentence.contains("outside.png"), "{sentence}");

        let temp = TempDir::new("asset-missing");
        asset_packages(&temp.0, "abc", "pictures/oak.png");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("the package carries no such file");
        let sentence = refusal.to_string();
        assert!(sentence.contains("pictures/oak.png"), "{sentence}");
    }

    #[test]
    fn an_empty_folder_is_an_empty_directory_and_not_a_failure() {
        let temp = TempDir::new("empty");
        let directory = FolderSource::at(&temp.0).snapshot().expect("nothing to load");
        assert!(directory.is_empty(), "a workspace that connected nothing has no records");
    }

    #[test]
    fn the_revision_moves_when_a_file_the_loader_reads_changes() {
        let temp = TempDir::new("revision");
        let source = FolderSource::at(&temp.0);
        // Nothing is connected yet, so the stamp describes a folder that will refuse a package and
        // a folder that holds none alike; either way it is one value the shell can poll.
        let empty = source.revision().expect("a revision of a folder with nothing in it");
        assert_eq!(
            empty,
            source.revision().expect("a second read of an untouched folder"),
            "an idle folder keeps its stamp"
        );

        let package = starter_folder(&temp.0);
        let connected = source.revision().expect("a revision of a connected folder");
        assert_ne!(connected, empty, "connecting a package moves the stamp");

        let record = package.join(ITEMS_DIR).join("board-1.json");
        let text = fs::read_to_string(&record).expect("read the record");
        fs::write(&record, text.replace("18000", "25000")).expect("write the record");
        assert_ne!(source.revision().expect("a revision"), connected, "editing a record moves the stamp");

        fs::remove_file(&record).expect("remove the record");
        assert!(source.revision().is_ok(), "a file that is gone is part of the stamp, not a refusal");
    }

    #[test]
    fn the_revision_of_a_folder_nobody_created_is_a_value_and_not_a_failure() {
        let temp = TempDir::new("absent");
        let source = FolderSource::at(temp.0.join("never-created"));
        assert!(source.revision().is_ok(), "a workspace that connected no folder still has a stamp to poll");
    }

    #[test]
    fn a_record_whose_id_belongs_to_another_package_is_refused_with_both_named() {
        let temp = TempDir::new("foreign");
        let package = starter_folder(&temp.0);
        fs::write(
            package.join(ITEMS_DIR).join("board-1.json"),
            serde_json::json!({
                "id": "2-1", "kind": "sheet-material", "name": "Someone else's", "slug": "board-1",
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string(),
        )
        .expect("write the record");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("a foreign id");
        let sentence = refusal.to_string();
        assert!(
            sentence.contains("2-1") && sentence.contains("starter") && sentence.contains("board-1.json"),
            "{sentence}"
        );
    }

    #[test]
    fn a_record_breaking_a_row_rule_is_refused_with_the_package_and_the_file() {
        let temp = TempDir::new("row");
        let package = starter_folder(&temp.0);
        fs::write(
            package.join(ITEMS_DIR).join("board-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "White melamine", "slug": "board-1",
                "props": { "thickness": { "type": "length", "value": 5_000_000 } }
            })
            .to_string(),
        )
        .expect("write the record");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("5000 mm is outside the row");
        let sentence = refusal.to_string();
        assert!(sentence.contains("starter"), "the package is named: {sentence}");
        assert!(sentence.contains("board-1.json"), "the file is named: {sentence}");
        assert!(sentence.contains("5000 mm"), "the value is named: {sentence}");
    }

    #[test]
    fn a_mistyped_row_is_refused_with_its_file() {
        let temp = TempDir::new("mistyped");
        let package = starter_folder(&temp.0);
        fs::write(
            package.join(REGISTRY_FILE),
            serde_json::json!({ "version": 2, "kinds": [{ "code": 1, "slug": "sheet-material" }] }).to_string(),
        )
        .expect("write the registry");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("a kind without a label");
        let sentence = refusal.to_string();
        assert!(sentence.contains("starter") && sentence.contains("registry.json"), "{sentence}");
    }

    #[test]
    fn a_package_of_another_schema_is_a_readable_refusal() {
        let temp = TempDir::new("version");
        let package = starter_folder(&temp.0);
        fs::write(
            package.join(MANIFEST_FILE),
            serde_json::json!({ "version": 3, "id": 1, "name": "Starter" }).to_string(),
        )
        .expect("write the manifest");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("a newer package");
        let sentence = refusal.to_string();
        assert!(sentence.contains("schema 3") && sentence.contains("reads 2"), "{sentence}");
    }

    /// A package folder of `id` at `package_version`, with an empty registry and no records.
    fn empty_package(root: &Path, name: &str, id: u32, package_version: u32) -> PathBuf {
        let package = root.join(PACKAGES_DIR).join(name);
        fs::create_dir_all(package.join(ITEMS_DIR)).expect("create the package");
        let mut manifest = ManifestWire::new(id, name);
        manifest.package_version = package_version;
        fs::write(package.join(MANIFEST_FILE), serde_json::to_string(&manifest).expect("serialize"))
            .expect("write the manifest");
        fs::write(package.join(REGISTRY_FILE), serde_json::json!({ "version": 2 }).to_string())
            .expect("write the registry");
        package
    }

    /// Lists `names` as connected, in that order.
    fn connect(root: &Path, names: &[&str]) {
        let wire = CatalogueWire {
            version: CATALOGUE_VERSION,
            packages: names.iter().map(|name| (*name).to_owned()).collect(),
            read_only: Vec::new(),
        };
        fs::write(root.join(DIRECTORY_FILE), serde_json::to_string(&wire).expect("serialize"))
            .expect("write the connected list");
    }

    /// Gives a package's manifest one requirement.
    fn require(package: &Path, id: u32, name: &str, package_version: u32) {
        let path = package.join(MANIFEST_FILE);
        let mut manifest: ManifestWire = read_json(&path, "the package").expect("the manifest");
        manifest.requires.push(crate::wire::RequiresWire::new(id, name, package_version));
        fs::write(&path, serde_json::to_string(&manifest).expect("serialize")).expect("write the manifest");
    }

    /// Writes a rule table into a package's `rules/` folder.
    fn rule_file(package: &Path, id: &str, table: &serde_json::Value) {
        let rules = package.join(RULES_DIR);
        fs::create_dir_all(&rules).expect("create the rules folder");
        fs::write(rules.join(format!("{id}.json")), table.to_string()).expect("write the rule table");
    }

    /// Names a rule table in a package's manifest, so the table is part of the package.
    fn list_rule(package: &Path, id: &str) {
        let path = package.join(MANIFEST_FILE);
        let mut manifest: ManifestWire = read_json(&path, "the package").expect("the manifest");
        manifest.rules.push(id.to_owned());
        fs::write(&path, serde_json::to_string(&manifest).expect("serialize")).expect("write the manifest");
    }

    /// A System 32 table in written form, answering the thicknesses it is given.
    fn system_32(thicknesses: &[i64]) -> serde_json::Value {
        let cells: Vec<serde_json::Value> = thicknesses
            .iter()
            .map(|thickness| {
                serde_json::json!({
                    "keys": [thickness * 1_000],
                    "result": {
                        "pattern": { "pitch": 32000, "setback": 37000, "min_corner": 32000, "count": { "kind": "fit" } },
                        "min-wall": 4000,
                        "engagement": 12000
                    }
                })
            })
            .collect();
        serde_json::json!({
            "version": RULE_VERSION,
            "id": "system-32-side",
            "rule": "side-panel-pattern",
            "label": "System 32 row on a side panel",
            "family": "fastener",
            "owner": { "kind": "standard" },
            "axes": [{ "kind": "steps", "key": "thickness", "type": "length", "min": 16000, "max": 22000, "step": 2000 }],
            "result": [
                { "key": "pattern", "type": "positions", "required": true },
                { "key": "min-wall", "type": "length", "required": true },
                { "key": "engagement", "type": "length", "required": true }
            ],
            "cells": cells,
        })
    }

    #[test]
    fn a_package_loads_the_rule_table_its_manifest_names() {
        let temp = TempDir::new("rule-load");
        let package = starter_folder(&temp.0);
        rule_file(&package, "system-32-side", &system_32(&[16, 18, 20, 22]));
        list_rule(&package, "system-32-side");
        let directory = FolderSource::at(&temp.0).snapshot().expect("the package and its table load");
        let table = directory.rule("system-32-side").expect("the table the package carries");
        let mut inputs = BTreeMap::new();
        inputs.insert(Slug::new("thickness").expect("a slug"), AxisValue::Length(Length::from_micrometres(18_000)));
        let cell = table.apply(&inputs).expect("the 18 mm answer");
        assert!(cell.value(&Slug::new("pattern").expect("a slug")).is_some(), "the cell answers a pattern");
        assert_eq!(directory.rules().len(), 1);
    }

    #[test]
    fn a_record_naming_a_rule_no_package_declares_is_refused_with_both_named() {
        // O45: a layout rule is a reference to a rule the package holds; a typo or a removed table is
        // refused when the package loads, naming the record and the rule, not discovered later as a
        // fastener line that yields nothing.
        let temp = TempDir::new("rule-missing");
        let package = starter_folder(&temp.0);
        fs::write(
            package.join(REGISTRY_FILE),
            serde_json::json!({
                "version": 2,
                "properties": [
                    { "code": 1, "slug": "length", "label": "Length", "type": "length", "min_um": 1000, "max_um": 1000000 },
                    { "code": 2, "slug": "layout-rule", "label": "Layout rule", "type": "rule", "family": "fastener" }
                ],
                "kinds": [{
                    "code": 1, "slug": "fastener", "label": "Fastener",
                    "accepts": [1, 2], "required": [1, 2], "traits": ["piece", "bought"]
                }]
            })
            .to_string(),
        )
        .expect("write the registry");
        fs::remove_file(package.join(ITEMS_DIR).join("band-101.json")).expect("remove the band");
        fs::write(
            package.join(ITEMS_DIR).join("board-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "fastener", "name": "Dowel", "slug": "dowel",
                "props": {
                    "length": { "type": "length", "value": 30000 },
                    "layout-rule": { "type": "rule", "value": "ghost-rule" }
                }
            })
            .to_string(),
        )
        .expect("write the record");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("no package declares ghost-rule");
        let sentence = refusal.to_string();
        assert!(sentence.contains("1-1"), "the record is named: {sentence}");
        assert!(sentence.contains("ghost-rule"), "the rule is named: {sentence}");
        assert!(sentence.contains("board-1.json"), "and the file to open: {sentence}");
        assert!(sentence.contains("starter"), "the package is named: {sentence}");
    }

    #[test]
    fn a_table_the_manifest_does_not_list_is_refused_with_its_file() {
        let temp = TempDir::new("rule-unlisted");
        let package = starter_folder(&temp.0);
        rule_file(&package, "system-32-side", &system_32(&[16, 18, 20, 22]));
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("the manifest does not name the table");
        let sentence = refusal.to_string();
        assert!(sentence.contains("starter") && sentence.contains("manifest does not list"), "{sentence}");
        assert!(sentence.contains("system-32-side"), "the table is named: {sentence}");
    }

    #[test]
    fn a_manifest_that_names_an_absent_table_is_refused() {
        let temp = TempDir::new("rule-absent");
        let package = starter_folder(&temp.0);
        list_rule(&package, "system-32-side");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("the package carries no such file");
        let sentence = refusal.to_string();
        assert!(sentence.contains("starter") && sentence.contains("carries no such file"), "{sentence}");
        assert!(sentence.contains("system-32-side.json"), "and the file it looked for: {sentence}");
    }

    #[test]
    fn a_table_with_a_gap_is_refused_with_the_axis_and_the_value() {
        let temp = TempDir::new("rule-gap");
        let package = starter_folder(&temp.0);
        rule_file(&package, "system-32-side", &system_32(&[16, 18, 22]));
        list_rule(&package, "system-32-side");
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("the 20 mm thickness has no cell");
        let sentence = refusal.to_string();
        assert!(sentence.contains("thickness") && sentence.contains("20 mm"), "the axis and the value: {sentence}");
        assert!(sentence.contains("system-32-side.json"), "and the file: {sentence}");
    }

    #[test]
    fn a_new_rule_table_moves_the_stamp_a_window_polls() {
        let temp = TempDir::new("rule-stamp");
        let package = starter_folder(&temp.0);
        let source = FolderSource::at(&temp.0);
        let before = source.revision().expect("a stamp");
        rule_file(&package, "system-32-side", &system_32(&[16, 18, 20, 22]));
        list_rule(&package, "system-32-side");
        let after = source.revision().expect("a stamp");
        assert_ne!(before, after, "a table is one of the files a snapshot reads");
    }

    #[test]
    fn two_connected_packages_that_claim_one_number_are_refused_with_both_named() {
        let temp = TempDir::new("number");
        starter_folder(&temp.0);
        empty_package(&temp.0, "supplier", 1, 1);
        connect(&temp.0, &["starter", "supplier"]);
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("one number, two packages");
        let sentence = refusal.to_string();
        assert!(sentence.contains("supplier") && sentence.contains("starter"), "{sentence}");
    }

    #[test]
    fn a_package_requiring_one_that_is_not_connected_is_refused_with_both_named() {
        let temp = TempDir::new("requires");
        let starter = starter_folder(&temp.0);
        require(&starter, 7, "supplier", 3);
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("a package that is not there");
        let sentence = refusal.to_string();
        assert!(
            sentence.contains("starter") && sentence.contains("supplier") && sentence.contains("not connected"),
            "{sentence}"
        );
    }

    #[test]
    fn a_requirement_the_connected_package_cannot_meet_is_refused_naming_both() {
        let temp = TempDir::new("stale");
        let starter = starter_folder(&temp.0);
        empty_package(&temp.0, "supplier", 2, 2);
        connect(&temp.0, &["starter", "supplier"]);
        require(&starter, 2, "supplier", 3);
        let refusal = FolderSource::at(&temp.0).snapshot().expect_err("needs a newer supplier");
        let sentence = refusal.to_string();
        assert!(
            sentence.contains("starter") && sentence.contains("supplier") && sentence.contains("connected at 2"),
            "{sentence}"
        );
    }

    /// Measures a poll and a load over a package with an index; ignored because it builds real
    /// files. `Z3L_RECORDS` sizes the package (default one million).
    #[test]
    #[ignore]
    fn a_poll_over_a_million_records_reads_one_index_file() {
        let count: usize = std::env::var("Z3L_RECORDS").ok().and_then(|text| text.parse().ok()).unwrap_or(1_000_000);
        let temp = TempDir::new("million-index");
        let package = temp.0.join(PACKAGES_DIR).join("big");
        let items = package.join(ITEMS_DIR);
        fs::create_dir_all(&items).expect("the items folder");
        fs::write(temp.0.join(DIRECTORY_FILE), serde_json::json!({ "version": 1, "packages": ["big"] }).to_string())
            .expect("the listing");
        fs::write(
            package.join(MANIFEST_FILE),
            serde_json::json!({ "version": MANIFEST_VERSION, "id": 1, "name": "Big", "package_version": 1 })
                .to_string(),
        )
        .expect("the manifest");
        fs::write(
            package.join(REGISTRY_FILE),
            serde_json::json!({
                "version": 2,
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 1000000 }
                ],
                "kinds": [{
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1], "required": [1], "traits": ["sheet"]
                }]
            })
            .to_string(),
        )
        .expect("the registry");
        let mut rows = Vec::with_capacity(count);
        for serial in 1..=count as u32 {
            let file = format!("sheet-material-{serial}.json");
            let id = ItemId::new(1, serial).expect("an id");
            let text = serde_json::json!({
                "id": format!("1-{serial}"), "kind": "sheet-material",
                "name": format!("Board {serial:06}"), "slug": format!("board-{serial:06}"),
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string();
            fs::write(items.join(&file), text).expect("a record file");
            rows.push(crate::wire::IndexRowWire {
                id,
                kind: "sheet-material".to_owned(),
                name: format!("Board {serial:06}"),
                slug: format!("board-{serial:06}"),
                folder: None,
                unit: None,
                archived: false,
                file,
            });
        }
        let index = crate::wire::IndexWire { version: crate::wire::INDEX_VERSION, stamp: 1, rows };
        fs::write(package.join(INDEX_FILE), serde_json::to_string(&index).expect("index json")).expect("the index");
        let source = FolderSource::at(&temp.0);
        let poll = std::time::Instant::now();
        for _ in 0..5 {
            let _ = source.revision().expect("a revision");
        }
        let poll = poll.elapsed() / 5;
        let load = std::time::Instant::now();
        let directory = source.snapshot().expect("the package loads");
        let load = load.elapsed();
        assert_eq!(directory.len(), count);
        eprintln!("records={count} poll_with_index={poll:?} load={load:?}");
        // Without the index the poll reads every record file; time it for the comparison.
        fs::remove_file(package.join(INDEX_FILE)).expect("drop the index");
        let old = std::time::Instant::now();
        let _ = source.revision().expect("a revision");
        let old = old.elapsed();
        eprintln!("records={count} poll_without_index={old:?}");
    }
}
