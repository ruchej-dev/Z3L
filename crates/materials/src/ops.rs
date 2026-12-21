//! The one operation layer over the workshop's material library (J34).
//!
//! The material window, the command line and the MCP tool all perform the same acts through
//! [`Workshop`]: they reopen the catalog from disk, validate the whole library with the same rules
//! the file reader uses, keep the byte-for-byte backup before a write and log the write to the audit
//! trail. No door writes `library.json`, `libraries.json` or `textures/` itself, so the three cannot
//! drift about what a valid record, a refusal sentence or a backup is (ADR 0323, AGENTS §4.11).

use std::path::{Path, PathBuf};

use crate::catalog::{Catalog, Connection, LibraryInfo, LibraryKind, next_connection_base};
use crate::edit::{DecorEdit, MaterialEdit};
use crate::emboss::Emboss;
use crate::id::MaterialId;
use crate::library::Library;
use crate::light::Light;
use crate::material::{Base, DecorDirection, Material, MaterialError, MaterialKind};
use crate::package::{Packaged, free_texture_name, read_archive_entries, validate_pictures};
use crate::picture::PictureError;
use crate::store::{
    Edited, ImportError, LoadError, SaveError, Store, UpgradeError, free_picture_name, inside, picture_name,
    write_atomically,
};
use crate::wire::{LIBRARY_VERSION, RecordError, parse_library_text, record_to_value, upgradable};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use units::Degrees;

/// The default width and height of a material preview picture, in pixels.
pub const PREVIEW_WIDTH: u32 = 360;
/// The default height of a material preview picture, in pixels.
pub const PREVIEW_HEIGHT: u32 = 250;
/// The default samples per pixel of a material preview.
pub const PREVIEW_SAMPLES: u32 = 12;

/// One material-library request, the same vocabulary the MCP tool and the command line speak.
///
/// On the JSON wire every `Length` field is an integer count of micrometres (a decor tile`width`,
/// `height`, `offset`, a roughness-noise `scale`, an emboss `length`, `width`, `depth` or a Light's
/// `near_fade`), every `Degrees` field is integer millidegrees, and every colour channel is linear
/// RGB in `0..=1`. A refused length reports the value and its bounds in micrometres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaterialRequest {
    /// List the materials, optionally narrowed by library origin, name substring, group or id.
    List {
        /// Keep only one origin (`standard`, `workspace`, `external`) or library name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        library: Option<String>,
        /// Keep only names containing this text, without case.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Keep only record whose folder path contains this text, without case.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        /// Keep only the record with this global id.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u32>,
    },
    /// List the libraries the workspace reads (standard, workspace and connected externals).
    Libraries,
    /// List the texture assets, optionally narrowed by library origin/name or file name.
    Textures {
        /// Keep only one origin or library name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        library: Option<String>,
        /// Keep only names or paths containing this text, without case.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Read one material in full.
    Read {
        /// The record's global id.
        id: u32,
    },
    /// Create a Surface or Light asset with its explicit immutable kind.
    Create {
        /// The id to use, or the next free workshop id when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u32>,
        /// The record's name.
        name: String,
        /// The asset kind, chosen at creation and never switched.
        kind: MaterialKind,
        /// The folder to file it under.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        /// Channels to set on the fresh record in the same write.
        #[serde(default)]
        edit: MaterialEdit,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Edit one record's channels, creating a workspace override for a standard record.
    Edit {
        /// The record's global id.
        id: u32,
        /// The channels to change.
        edit: MaterialEdit,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Rename one record.
    Rename {
        /// The record's global id.
        id: u32,
        /// The new name.
        name: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Copy one record into the workspace under a fresh id and name.
    Duplicate {
        /// The source record's global id.
        id: u32,
        /// The copy's id, or the next free workshop id when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_id: Option<u32>,
        /// The copy's name, or `<source> copy` when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Delete one workspace record (or remove a standard record's override).
    Delete {
        /// The record's global id.
        id: u32,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Copy a standard record into the workspace as an override under the same id.
    OverrideStandard {
        /// The standard record's id.
        id: u32,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Remove a standard record's workspace override, restoring the embedded default.
    ResetStandard {
        /// The standard record's id.
        id: u32,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// List a new folder path in the workspace library.
    FolderCreate {
        /// The folder path, names separated by `/`.
        path: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Rename or move a folder path in the workspace library.
    FolderRename {
        /// The old folder path.
        from: String,
        /// The new folder path from the library root.
        to: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Copy a PNG into the workspace `textures/` folder as a texture asset.
    TextureImport {
        /// The source file on disk.
        from: String,
        /// The destination under `textures/` (`oak.png`, `folder/oak.png`), or the source name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Replace a workspace texture's bytes in place, keeping the old picture as a backup.
    TextureReplace {
        /// The texture path relative to the library, `textures/…`.
        path: String,
        /// The new PNG file on disk.
        from: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Rename or move a workspace texture and rewrite every record that names it.
    TextureRename {
        /// The old path, `textures/…`.
        path: String,
        /// The new bare name or `folder/name.png` path under `textures/`.
        target: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Copy a workspace texture under the next free name in its folder.
    TextureDuplicate {
        /// The texture path relative to the library, `textures/…`.
        path: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Delete an unreferenced workspace texture, keeping its bytes as a backup.
    TextureDelete {
        /// The texture path relative to the library, `textures/…`.
        path: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Connect an external material library folder read-only.
    LibraryConnect {
        /// The folder holding `library.json` and `textures/`.
        path: String,
        /// The display name, or the folder's own name when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Disconnect an external library by its path or display name.
    LibraryDisconnect {
        /// The connected folder path or display name.
        path: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Rename a connected external library's display name.
    LibraryRename {
        /// The connected folder path or display name.
        path: String,
        /// The new display name.
        name: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Write the workspace library as a self-contained folder package.
    PackageSave {
        /// The target folder.
        target: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Pack the workspace library and its pictures into a stored ZIP archive.
    ArchiveExport {
        /// The target archive path.
        target: String,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Extract a library archive beside the workspace, connect it read-only and report its folder.
    ArchiveImport {
        /// The archive to import.
        archive: String,
        /// The connection's display name, or the archive's stem when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Connect an existing folder package read-only.
    PackageImport {
        /// The folder holding `library.json` and `textures/`.
        folder: String,
        /// The connection's display name, or the folder's name when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Generate a tileable procedural decor PNG into the workspace `textures/` folder and
    /// optionally attach it as a Surface record's decor in the same operation (Y30).
    TextureGenerate {
        /// The destination under `textures/` (`oak.png`, `wood/oak.png`), or a free family name
        /// when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        /// The family and its physical numbers; lengths are integer micrometres on the wire.
        settings: crate::generator::TextureSettings,
        /// An optional Surface record to attach the picture to as its decor.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material: Option<u32>,
        /// The decor's grain direction in millidegrees when attaching, `0..<360000`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<Degrees>,
        /// Overwrite an existing texture, keeping the old picture as a sibling backup.
        #[serde(default)]
        replace: bool,
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Rewrite the workshop's library file in the current schema, keeping the old bytes as a backup.
    Upgrade {
        /// Validate and report without writing.
        #[serde(default)]
        dry_run: bool,
    },
    /// Trace one record's preview picture; answered by the shell's renderer, not by this crate.
    Preview {
        /// The record's global id.
        id: u32,
        /// Picture width in pixels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        /// Picture height in pixels.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
        /// Samples per pixel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        samples: Option<u32>,
    },
}

/// What one operation did, its sentence, the report a caller reads and the values the shell uses.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// The sentence a person reads.
    pub sentence: String,
    /// The complete JSON report shared by the CLI and the MCP tool.
    pub body: Value,
    /// Whether the request changed or would change something.
    pub changed: bool,
    /// Whether the call was a dry run that wrote nothing.
    pub dry_run: bool,
    /// The byte-for-byte backup written beside the changed file, when there was one.
    pub backup: Option<PathBuf>,
    /// The record a material operation wrote, when it wrote one.
    pub material: Option<Material>,
    /// A folder, archive or connection path the operation named or wrote.
    pub path: Option<PathBuf>,
    /// The texture path an operation produced or removed.
    pub texture: Option<String>,
}

impl Outcome {
    fn new(action: &'static str, sentence: impl Into<String>, mut body: Value) -> Self {
        if let Some(object) = body.as_object_mut() {
            object.insert("action".to_owned(), json!(action));
        }
        let sentence = sentence.into();
        if let Some(object) = body.as_object_mut() {
            object.insert("sentence".to_owned(), json!(sentence));
        }
        Self { sentence, body, changed: true, dry_run: false, backup: None, material: None, path: None, texture: None }
    }
}

/// Why a material-library operation was refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum OpError {
    /// A refusal stated in one sentence.
    #[error("{0}")]
    Refused(String),
    /// Reading one library failed.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// Writing one library failed.
    #[error(transparent)]
    Save(#[from] SaveError),
    /// A package or archive operation failed.
    #[error(transparent)]
    Package(#[from] crate::package::PackageError),
    /// Importing a texture failed.
    #[error(transparent)]
    Import(#[from] ImportError),
    /// Upgrading the library failed.
    #[error(transparent)]
    Upgrade(#[from] UpgradeError),
    /// A record constructor refused a value.
    #[error("{0}")]
    Material(#[from] MaterialError),
    /// A record could not be written as JSON.
    #[error("{0}")]
    Record(#[from] RecordError),
    /// A picture file could not be decoded.
    #[error("{0}")]
    Picture(#[from] PictureError),
    /// A procedural texture request was refused by name.
    #[error("{0}")]
    Texture(#[from] crate::generator::TextureError),
    /// The channel edit on one record was refused.
    #[error("{id} (`{name}`): {error}; nothing was written")]
    Edit {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
        /// The edit's own refusal.
        error: crate::edit::EditError,
    },
    /// Building the next library was refused by the library's own rules.
    #[error("{path}: {error}; nothing was written")]
    Library {
        /// The library file.
        path: PathBuf,
        /// The library's own refusal.
        error: MaterialError,
    },
    /// The record does not exist in the workshop library.
    #[error("{id} is not in the workshop library {library}; nothing was written")]
    Missing {
        /// The id that was named.
        id: MaterialId,
        /// The workshop library file.
        library: PathBuf,
    },
    /// The record belongs to a read-only external library.
    #[error("{id} (`{name}`) belongs to the external library {file}, which is read-only; nothing was written")]
    ReadOnly {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
        /// The external library file.
        file: PathBuf,
    },
    /// A standard record has no workspace override to remove.
    #[error("{id} (`{name}`) is the built-in standard record and has no workspace override; nothing was written")]
    StandardNotOverridden {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// A standard record already carries a workspace override.
    #[error("{id} (`{name}`) already has a workspace override; nothing was written")]
    AlreadyOverridden {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// The record is not a built-in standard record.
    #[error("{id} is not a built-in standard record; nothing was written")]
    NotStandard {
        /// The id that was named.
        id: MaterialId,
    },
    /// The preview needs the shell's device.
    #[error("a material preview is drawn by the shell, not by the operation layer")]
    NeedsRenderer,
}

impl OpError {
    fn refused(sentence: impl Into<String>) -> Self {
        Self::Refused(sentence.into())
    }
}

/// The workshop material library and the operations every door performs on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workshop {
    store: Option<Store>,
}

impl Workshop {
    /// A workshop over `store`, or no workshop at all when this build knows no config folder.
    pub const fn new(store: Option<Store>) -> Self {
        Self { store }
    }

    /// The folder this workshop reads and writes, when it has one.
    pub const fn store(&self) -> Option<&Store> {
        self.store.as_ref()
    }

    fn require_store(&self) -> Result<&Store, OpError> {
        self.store.as_ref().ok_or_else(|| {
            OpError::refused("this build has no workshop folder, so the material library cannot be edited")
        })
    }

    /// Opens the merged catalog this workshop reads (the embedded standard set included).
    pub fn catalog(&self) -> Result<Catalog, OpError> {
        Ok(Catalog::open(self.store.as_ref())?)
    }

    /// Performs one request and answers its report, writing only when validation passed.
    pub fn execute(&self, request: &MaterialRequest) -> Result<Outcome, OpError> {
        match request {
            MaterialRequest::List { library, name, group, id } => {
                self.list(library.as_deref(), name.as_deref(), group.as_deref(), *id)
            }
            MaterialRequest::Libraries => self.libraries(),
            MaterialRequest::Textures { library, name } => self.textures(library.as_deref(), name.as_deref()),
            MaterialRequest::Read { id } => self.read(*id),
            MaterialRequest::Create { id, name, kind, group, edit, dry_run } => {
                self.create(*id, name, *kind, group.as_deref(), edit, *dry_run)
            }
            MaterialRequest::Edit { id, edit, dry_run } => self.edit(*id, edit, *dry_run),
            MaterialRequest::Rename { id, name, dry_run } => {
                let edit = MaterialEdit { name: Some(name.clone()), ..MaterialEdit::default() };
                self.edit(*id, &edit, *dry_run)
            }
            MaterialRequest::Duplicate { id, new_id, name, dry_run } => {
                self.duplicate(*id, *new_id, name.as_deref(), *dry_run)
            }
            MaterialRequest::Delete { id, dry_run } => self.delete(*id, *dry_run),
            MaterialRequest::OverrideStandard { id, dry_run } => self.override_standard(*id, *dry_run),
            MaterialRequest::ResetStandard { id, dry_run } => self.reset_standard(*id, *dry_run),
            MaterialRequest::FolderCreate { path, dry_run } => self.folder_create(path, *dry_run),
            MaterialRequest::FolderRename { from, to, dry_run } => self.folder_rename(from, to, *dry_run),
            MaterialRequest::TextureImport { from, target, dry_run } => {
                self.texture_import(Path::new(from), target.as_deref(), *dry_run)
            }
            MaterialRequest::TextureReplace { path, from, dry_run } => {
                self.texture_replace(path, Path::new(from), *dry_run)
            }
            MaterialRequest::TextureRename { path, target, dry_run } => self.texture_rename(path, target, *dry_run),
            MaterialRequest::TextureDuplicate { path, dry_run } => self.texture_duplicate(path, *dry_run),
            MaterialRequest::TextureDelete { path, dry_run } => self.texture_delete(path, *dry_run),
            MaterialRequest::LibraryConnect { path, name, dry_run } => {
                self.library_connect(Path::new(path), name.as_deref(), *dry_run)
            }
            MaterialRequest::LibraryDisconnect { path, dry_run } => self.library_disconnect(path, *dry_run),
            MaterialRequest::LibraryRename { path, name, dry_run } => self.library_rename(path, name, *dry_run),
            MaterialRequest::PackageSave { target, dry_run } => self.package_save(Path::new(target), *dry_run),
            MaterialRequest::ArchiveExport { target, dry_run } => self.archive_export(Path::new(target), *dry_run),
            MaterialRequest::ArchiveImport { archive, name, dry_run } => {
                self.archive_import(Path::new(archive), name.as_deref(), *dry_run)
            }
            MaterialRequest::PackageImport { folder, name, dry_run } => {
                self.package_import(Path::new(folder), name.as_deref(), *dry_run)
            }
            MaterialRequest::TextureGenerate { target, settings, material, direction, replace, dry_run } => {
                self.texture_generate(target.as_deref(), settings, *material, *direction, *replace, *dry_run)
            }
            MaterialRequest::Upgrade { dry_run } => self.upgrade(*dry_run),
            MaterialRequest::Preview { .. } => Err(OpError::NeedsRenderer),
        }
    }

    fn library_origin(filter: Option<&str>, info: &LibraryInfo) -> bool {
        let Some(filter) = filter.map(str::trim).filter(|text| !text.is_empty()) else {
            return true;
        };
        let origin = filter.to_ascii_lowercase();
        origin == info.kind().word() || filter.eq_ignore_ascii_case(info.name())
    }

    fn material_row(catalog: &Catalog, record: &Material) -> Result<Value, OpError> {
        let info = catalog.source_of(record.id()).ok_or_else(|| {
            OpError::refused(format!("material {} (`{}`) has no library origin", record.id(), record.name()))
        })?;
        let mut row = record_json(record)?;
        if let Some(object) = row.as_object_mut() {
            object.insert("library".to_owned(), json!(info.kind().word()));
            object.insert("library_name".to_owned(), json!(info.name()));
            object.insert("read_only".to_owned(), json!(!catalog.is_editable(record.id())));
            object.insert("overridden".to_owned(), json!(catalog.overridden(record.id())));
        }
        Ok(row)
    }

    fn list(
        &self,
        library: Option<&str>,
        name: Option<&str>,
        group: Option<&str>,
        id: Option<u32>,
    ) -> Result<Outcome, OpError> {
        let catalog = self.catalog()?;
        let needle = name.map(str::to_lowercase);
        let group_needle = group.map(str::to_lowercase);
        let mut rows = Vec::new();
        for record in catalog.records() {
            let Some(info) = catalog.source_of(record.id()) else { continue };
            if !Self::library_origin(library, info) {
                continue;
            }
            if id.is_some_and(|wanted| wanted != record.id().get()) {
                continue;
            }
            if let Some(needle) = needle.as_deref()
                && !record.name().to_lowercase().contains(needle)
            {
                continue;
            }
            if let Some(needle) = group_needle.as_deref()
                && !record.group().is_some_and(|group| group.to_lowercase().contains(needle))
            {
                continue;
            }
            rows.push(Self::material_row(&catalog, record)?);
        }
        let mut outcome =
            Outcome::new("list", format!("{} material record(s)", rows.len()), json!({ "materials": rows }));
        outcome.changed = false;
        Ok(outcome)
    }

    fn libraries(&self) -> Result<Outcome, OpError> {
        let catalog = self.catalog()?;
        let libraries: Vec<Value> = catalog
            .sources()
            .map(|info| {
                json!({
                    "index": info.index(),
                    "name": info.name(),
                    "kind": info.kind().word(),
                    "base": info.base(),
                    "count": info.len(),
                    "read_only": !info.editable(),
                })
            })
            .collect();
        let connections: Vec<Value> = catalog.connections().iter().map(connection_json).collect();
        let count = libraries.len();
        let mut outcome = Outcome::new(
            "libraries",
            format!("{count} material librar(ies) read"),
            json!({ "libraries": libraries, "connections": connections }),
        );
        outcome.changed = false;
        Ok(outcome)
    }

    fn textures(&self, library: Option<&str>, name: Option<&str>) -> Result<Outcome, OpError> {
        let catalog = self.catalog()?;
        let needle = name.map(str::to_lowercase);
        let sources: Vec<LibraryInfo> = catalog.sources().cloned().collect();
        let textures: Vec<Value> = catalog
            .texture_assets()
            .into_iter()
            .filter(|asset| sources.get(asset.source()).is_none_or(|info| Self::library_origin(library, info)))
            .filter(|asset| {
                needle.as_deref().is_none_or(|needle| {
                    asset.name().to_lowercase().contains(needle) || asset.path().to_lowercase().contains(needle)
                })
            })
            .map(|asset| {
                let links: Vec<Value> = asset
                    .links()
                    .iter()
                    .map(|link| {
                        json!({
                            "material": link.material.get(),
                            "name": link.name,
                            "slot": link.slot.word(),
                            "library": link.library,
                        })
                    })
                    .collect();
                json!({
                    "path": asset.path(),
                    "name": asset.name(),
                    "folder": asset.folder(),
                    "source": asset.source(),
                    "library": asset.library(),
                    "kind": asset.kind().word(),
                    "editable": asset.editable(),
                    "links": links,
                })
            })
            .collect();
        let count = textures.len();
        let mut outcome =
            Outcome::new("textures", format!("{count} texture asset(s)"), json!({ "textures": textures }));
        outcome.changed = false;
        Ok(outcome)
    }

    fn read(&self, id: u32) -> Result<Outcome, OpError> {
        let catalog = self.catalog()?;
        let id = material_id(id)?;
        let record = catalog
            .get(id)
            .ok_or_else(|| OpError::refused(format!("{id} is not in the material libraries this workspace reads")))?;
        let row = Self::material_row(&catalog, record)?;
        let mut outcome =
            Outcome::new("read", format!("material {id} `{}`", record.name()), json!({ "material": row }));
        outcome.changed = false;
        outcome.material = Some(record.clone());
        Ok(outcome)
    }

    fn create(
        &self,
        requested_id: Option<u32>,
        name: &str,
        kind: MaterialKind,
        group: Option<&str>,
        edit: &MaterialEdit,
        dry_run: bool,
    ) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let id = match requested_id {
            Some(number) => {
                let id = material_id(number)?;
                if number >= crate::catalog::STANDARD_BASE {
                    return Err(OpError::refused(format!(
                        "{id} lies in the reserved standard or external range; a new workshop record takes a number under {}; nothing was written",
                        crate::catalog::STANDARD_BASE
                    )));
                }
                if catalog.get(id).is_some() {
                    return Err(OpError::refused(format!(
                        "material {id} already exists in the material libraries; nothing was written"
                    )));
                }
                id
            }
            None => catalog
                .next_id()
                .ok_or_else(|| OpError::refused("the workshop library has no free material id; nothing was written"))?,
        };
        let record = match kind {
            MaterialKind::Surface => Material::new(id, name, Some(Base::matte([0.6; 3])?), None)?,
            MaterialKind::Light => Material::light(id, name, Light::warm())?,
        };
        let mut record = match group {
            Some(group) => record.with_group(group)?,
            None => record,
        };
        if !edit.is_empty() {
            let before = record.clone();
            record =
                edit.apply(&record).map_err(|error| OpError::Edit { id, name: before.name().to_owned(), error })?;
        }
        if record.id() != id {
            return Err(OpError::refused(format!(
                "the edit changed the record id away from {id}; nothing was written"
            )));
        }
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next = workspace
            .with_record(record.clone())
            .map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let body = json!({ "id": id.get(), "material": record_json(&record)? });
        let sentence = format!(
            "{} material {id} `{}` in {}",
            if dry_run { "dry run: would create" } else { "created" },
            record.name(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "create", sentence, body, Some(record))
    }

    fn editable_record(&self, catalog: &Catalog, id: MaterialId) -> Result<Material, OpError> {
        let store = self.require_store()?;
        let Some(record) = catalog.get(id) else {
            return Err(OpError::Missing { id, library: store.library_path() });
        };
        match catalog.source_of(id).map(LibraryInfo::kind) {
            Some(LibraryKind::Workspace | LibraryKind::Standard) => Ok(record.clone()),
            Some(LibraryKind::External { path }) => {
                Err(OpError::ReadOnly { id, name: record.name().to_owned(), file: Store::at(path).library_path() })
            }
            Some(LibraryKind::Scene) | None => Err(OpError::Missing { id, library: store.library_path() }),
        }
    }

    fn edit(&self, id: u32, edit: &MaterialEdit, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let id = material_id(id)?;
        let record = self.editable_record(&catalog, id)?;
        let edited =
            edit.apply(&record).map_err(|error| OpError::Edit { id, name: record.name().to_owned(), error })?;
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next = workspace
            .with_record(edited.clone())
            .map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let channels = edit.channels().join(", ");
        let sentence = format!(
            "{} material {id} `{}` in {}: {} {}",
            if dry_run { "dry run:" } else { "" },
            record.name(),
            store.library_path().display(),
            if dry_run { "would change" } else { "changed" },
            channels
        )
        .trim()
        .to_owned();
        let body = json!({ "id": id.get(), "channels": edit.channels(), "material": record_json(&edited)? });
        let outcome = self.persist(store, next, dry_run, "edit", sentence, body, Some(edited))?;
        Ok(outcome)
    }

    fn duplicate(
        &self,
        id: u32,
        requested_id: Option<u32>,
        requested_name: Option<&str>,
        dry_run: bool,
    ) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let id = material_id(id)?;
        let Some(source) = catalog.get(id) else {
            return Err(OpError::Missing { id, library: store.library_path() });
        };
        let new_id = match requested_id {
            Some(number) => {
                let new_id = material_id(number)?;
                if number >= crate::catalog::STANDARD_BASE {
                    return Err(OpError::refused(format!(
                        "{new_id} lies in the reserved standard or external range; a copy takes a number under {}; nothing was written",
                        crate::catalog::STANDARD_BASE
                    )));
                }
                if catalog.get(new_id).is_some() {
                    return Err(OpError::refused(format!(
                        "material {new_id} already exists in the material libraries; nothing was written"
                    )));
                }
                new_id
            }
            None => catalog
                .next_id()
                .ok_or_else(|| OpError::refused("the workshop library has no free material id; nothing was written"))?,
        };
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let name = match requested_name {
            Some(name) => name.to_owned(),
            None => free_copy_name(&workspace, source.name()),
        };
        let copy = if source.is_light() {
            let light = source.light_block().cloned().ok_or(MaterialError::LightShape)?;
            Material::light(new_id, name, light)?
        } else {
            Material::new(new_id, name, source.base().cloned(), source.coat().copied())?
                .with_emboss(source.emboss().cloned())?
        };
        let copy = match source.group() {
            Some(group) => copy.with_group(group)?,
            None => copy,
        };
        let next = workspace
            .with_record(copy.clone())
            .map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let body = json!({ "id": new_id.get(), "source": id.get(), "material": record_json(&copy)? });
        let sentence = format!(
            "{} material {id} as {new_id} `{}` in {}",
            if dry_run { "dry run: would duplicate" } else { "duplicated" },
            copy.name(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "duplicate", sentence, body, Some(copy))
    }

    fn delete(&self, id: u32, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let id = material_id(id)?;
        let Some(record) = catalog.get(id) else {
            return Err(OpError::Missing { id, library: store.library_path() });
        };
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let info = catalog.source_of(id).cloned();
        match info.as_ref().map(LibraryInfo::kind) {
            Some(LibraryKind::External { path }) => {
                return Err(OpError::ReadOnly {
                    id,
                    name: record.name().to_owned(),
                    file: Store::at(path).library_path(),
                });
            }
            Some(LibraryKind::Standard) => {
                if !catalog.overridden(id) {
                    return Err(OpError::StandardNotOverridden { id, name: record.name().to_owned() });
                }
            }
            Some(LibraryKind::Workspace) => {}
            Some(LibraryKind::Scene) | None => {
                return Err(OpError::Missing { id, library: store.library_path() });
            }
        }
        let next = workspace.without_record(id);
        let body = json!({
            "id": id.get(),
            "removed": id.get(),
            "restored_standard": matches!(info.map(|info| info.kind().clone()), Some(LibraryKind::Standard)),
        });
        let sentence = format!(
            "{} {id} `{}` from {}",
            if dry_run { "dry run: would remove" } else { "removed" },
            record.name(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "delete", sentence, body, None)
    }

    fn override_standard(&self, id: u32, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let id = material_id(id)?;
        let Some(record) = catalog.get(id).cloned() else {
            return Err(OpError::Missing { id, library: store.library_path() });
        };
        if !catalog.is_standard(id) {
            return Err(OpError::NotStandard { id });
        }
        if catalog.overridden(id) {
            return Err(OpError::AlreadyOverridden { id, name: record.name().to_owned() });
        }
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next = workspace
            .with_record(record.clone())
            .map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let body = json!({ "id": id.get(), "material": record_json(&record)? });
        let sentence = format!(
            "{} standard material {id} `{}` into the workspace library {}",
            if dry_run { "dry run: would copy" } else { "copied" },
            record.name(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "override_standard", sentence, body, Some(record))
    }

    fn reset_standard(&self, id: u32, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let id = material_id(id)?;
        let Some(standard) = catalog.standard_record(id).cloned() else {
            return Err(OpError::NotStandard { id });
        };
        if !catalog.overridden(id) {
            let mut outcome = Outcome::new(
                "reset_standard",
                format!(
                    "material {id} `{}` is the built-in standard record and has no workspace override; nothing was written",
                    standard.name()
                ),
                json!({ "id": id.get(), "material": record_json(&standard)?, "changed": false }),
            );
            outcome.changed = false;
            outcome.material = Some(standard);
            return Ok(outcome);
        }
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next = workspace.without_record(id);
        let body = json!({ "id": id.get(), "material": record_json(&standard)? });
        let sentence = format!(
            "{} override of standard material {id} `{}` from {}",
            if dry_run { "dry run: would remove" } else { "removed" },
            standard.name(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "reset_standard", sentence, body, Some(standard))
    }

    fn folder_create(&self, path: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next =
            workspace.with_folder(path).map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let folders: Vec<String> = next.folders().to_vec();
        let body = json!({ "folder": path.trim(), "folders": folders });
        let sentence = format!(
            "{} folder `{}` in {}",
            if dry_run { "dry run: would create" } else { "created" },
            path.trim(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "folder_create", sentence, body, None)
    }

    fn folder_rename(&self, from: &str, to: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next = workspace
            .rename_folder(from, to)
            .map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let folders: Vec<String> = next.folders().to_vec();
        let body = json!({ "from": from.trim(), "to": to.trim(), "folders": folders });
        let sentence = format!(
            "{} folder `{}` to `{}` in {}",
            if dry_run { "dry run: would rename" } else { "renamed" },
            from.trim(),
            to.trim(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "folder_rename", sentence, body, None)
    }

    fn texture_import(&self, from: &Path, target: Option<&str>, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        crate::picture::Picture::read(from)?;
        let textures = store.textures();
        // A picture already sitting directly in `textures/` is named where it is: picking it
        // again must not point the record at an `-2.png` copy that was never written (U206).
        let in_place = target.is_none() && inside(&textures, from);
        let relative = match target {
            Some(target) => normalize_texture_target(target)?,
            None => {
                let name = picture_name(from)?;
                if in_place {
                    format!("{}/{}", crate::store::TEXTURES_DIR, name)
                } else {
                    let free = free_picture_name(&textures, &name)?;
                    format!("{}/{}", crate::store::TEXTURES_DIR, free)
                }
            }
        };
        let destination = store.root().join(&relative);
        if !in_place && destination.exists() {
            return Err(OpError::refused(format!(
                "texture `{relative}` already exists in {}; replace it instead of importing over it; nothing was written",
                store.root().display()
            )));
        }
        if !dry_run && !inside(&textures, from) {
            let bytes = std::fs::read(from).map_err(|error| {
                OpError::refused(format!("cannot read {}: {error}; nothing was written", from.display()))
            })?;
            write_atomically(&destination, &bytes)?;
            log::info!(target: "z3l::materials", "texture_import: {} -> {}", from.display(), destination.display());
        }
        let body = json!({ "path": relative, "source": from.display().to_string(), "dry_run": dry_run });
        let mut outcome = Outcome::new(
            "texture_import",
            format!(
                "{} texture `{relative}` in {}",
                if dry_run { "dry run: would import" } else { "imported" },
                store.root().display()
            ),
            body,
        );
        outcome.texture = Some(relative);
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
            object.insert("nothing_written".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn texture_replace(&self, path: &str, from: &Path, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let relative = store.existing_texture(path)?;
        crate::picture::Picture::read(from)?;
        let backup = if dry_run { None } else { Some(store.replace_texture(&relative, from)?) };
        let body = json!({ "path": relative, "backup": backup.as_ref().map(|path| path.display().to_string()) });
        let mut outcome = Outcome::new(
            "texture_replace",
            format!(
                "{} texture `{relative}`{}",
                if dry_run { "dry run: would replace" } else { "replaced" },
                backup.as_ref().map(|path| format!("; old picture kept as {}", path.display())).unwrap_or_default()
            ),
            body,
        );
        outcome.backup = backup;
        outcome.texture = Some(relative);
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
            object.insert("nothing_written".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn texture_rename(&self, path: &str, target: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let relative = store.existing_texture(path)?;
        let shared = catalog
            .sources()
            .filter(|info| *info.kind() != LibraryKind::Workspace)
            .any(|info| catalog.records_of(info.index()).any(|record| record_names_texture(record, &relative)));
        if shared {
            return Err(OpError::refused(format!(
                "texture `{relative}` is named by a standard or external record, so it cannot be moved from the workspace library; nothing was written"
            )));
        }
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        if dry_run {
            let new_relative = store.texture_target(&relative, target)?;
            if new_relative != relative && store.root().join(&new_relative).exists() {
                return Err(OpError::refused(format!(
                    "texture `{new_relative}` already exists in {}; nothing was written",
                    store.root().display()
                )));
            }
            let body = json!({ "path": relative, "new_path": new_relative });
            let mut outcome = Outcome::new(
                "texture_rename",
                format!("dry run: would rename texture `{relative}` to `{new_relative}`; nothing was written"),
                body,
            );
            outcome.texture = Some(new_relative);
            outcome.dry_run = true;
            if let Some(object) = outcome.body.as_object_mut() {
                object.insert("dry_run".to_owned(), json!(true));
            }
            return Ok(outcome);
        }
        let (new_relative, _, edited) = store.rename_texture(&workspace, &relative, target)?;
        let body = json!({
            "path": relative,
            "new_path": new_relative,
            "backup": edited.backup.as_ref().map(|path| path.display().to_string()),
        });
        let mut outcome = Outcome::new(
            "texture_rename",
            format!(
                "renamed texture `{relative}` to `{new_relative}`{}",
                edited
                    .backup
                    .as_ref()
                    .map(|path| format!("; old library kept as {}", path.display()))
                    .unwrap_or_default()
            ),
            body,
        );
        outcome.backup = edited.backup;
        outcome.texture = Some(new_relative);
        Ok(outcome)
    }

    fn texture_duplicate(&self, path: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let relative = store.existing_texture(path)?;
        let new_relative = if dry_run {
            let (folder, name) = match relative.rsplit_once('/') {
                Some((folder, name)) => (folder.to_owned(), name.to_owned()),
                None => (String::new(), relative.clone()),
            };
            let free = free_texture_name(&store.root().join(&folder), &name)
                .map_err(|reason| OpError::refused(format!("{reason}; nothing was written")))?;
            format!("{folder}/{free}")
        } else {
            store.duplicate_texture(&relative)?
        };
        let body = json!({ "path": relative, "new_path": new_relative });
        let mut outcome = Outcome::new(
            "texture_duplicate",
            format!(
                "{} texture `{relative}` as `{new_relative}`",
                if dry_run { "dry run: would duplicate" } else { "duplicated" }
            ),
            body,
        );
        outcome.texture = Some(new_relative);
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn texture_delete(&self, path: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let relative = store.existing_texture(path)?;
        if let Some(asset) = catalog.texture_assets().into_iter().find(|asset| asset.path() == relative)
            && let Some(link) = asset.links().first()
        {
            return Err(OpError::refused(format!(
                "material {} (`{}`) names the texture `{relative}` in its {} slot; clear its slot before deleting it; nothing was written",
                link.material,
                link.name,
                link.slot.word()
            )));
        }
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let backup = if dry_run { None } else { Some(store.delete_texture(&workspace, &relative)?) };
        let body = json!({ "path": relative, "backup": backup.as_ref().map(|path| path.display().to_string()) });
        let mut outcome = Outcome::new(
            "texture_delete",
            format!(
                "{} texture `{relative}`{}",
                if dry_run { "dry run: would delete" } else { "deleted" },
                backup.as_ref().map(|path| format!("; bytes kept as {}", path.display())).unwrap_or_default()
            ),
            body,
        );
        outcome.backup = backup;
        outcome.texture = Some(relative);
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    #[allow(clippy::too_many_arguments)]
    fn texture_generate(
        &self,
        target: Option<&str>,
        settings: &crate::generator::TextureSettings,
        material: Option<u32>,
        direction: Option<Degrees>,
        replace: bool,
        dry_run: bool,
    ) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        crate::generator::validate(settings)?;
        let direction = match direction {
            Some(degrees) => Some(
                DecorDirection::angle(degrees)
                    .map_err(|error| OpError::refused(format!("texture direction: {error}; nothing was written")))?,
            ),
            None => None,
        };
        let relative = match target {
            Some(target) => normalize_texture_target(target)?,
            None => {
                let stem = format!("{}.png", settings.family.default_name());
                let free = free_picture_name(&store.textures(), &stem)
                    .map_err(|reason| OpError::refused(format!("{reason}; nothing was written")))?;
                format!("{}/{}", crate::store::TEXTURES_DIR, free)
            }
        };
        let exists = store.root().join(&relative).is_file();
        if replace && !exists {
            return Err(OpError::refused(format!(
                "texture `{relative}` is not in {} to replace; nothing was written",
                store.root().display()
            )));
        }
        if !replace && store.root().join(&relative).exists() {
            return Err(OpError::refused(format!(
                "texture `{relative}` already exists in {}; name another target or pass `replace` to keep the old picture as a backup; nothing was written",
                store.root().display()
            )));
        }
        // Validate the optional decor attachment before writing anything: the record must be an
        // editable Surface and the decor fields valid. The picture file is written before the edit
        // so the library validation finds it on disk.
        let attach = match material {
            Some(id) => {
                let catalog = self.catalog()?;
                let id = material_id(id)?;
                let record = self.editable_record(&catalog, id)?;
                if record.base().is_none() {
                    return Err(OpError::refused(format!(
                        "{id} (`{}`) is a Light, which emits and does not carry a decor; nothing was written",
                        record.name()
                    )));
                }
                let decor = DecorEdit {
                    picture: Some(relative.clone()),
                    width: Some(settings.tile_width),
                    height: Some(settings.tile_height),
                    direction,
                    ..DecorEdit::default()
                };
                let edit = MaterialEdit { decor: Some(decor), ..MaterialEdit::default() };
                let edited =
                    edit.apply(&record).map_err(|error| OpError::Edit { id, name: record.name().to_owned(), error })?;
                let workspace = catalog.workspace_library().cloned().unwrap_or_default();
                workspace
                    .with_record(edited.clone())
                    .map_err(|error| OpError::Library { path: store.library_path(), error })?;
                Some((id, edit, edited))
            }
            None => None,
        };
        let body_settings = |body: &mut Value| {
            if let Some(object) = body.as_object_mut() {
                object.insert("family".to_owned(), json!(settings.family.word()));
                object.insert("width".to_owned(), json!(settings.width));
                object.insert("height".to_owned(), json!(settings.height));
                object.insert("tile_width_um".to_owned(), json!(settings.tile_width.micrometres()));
                object.insert("tile_height_um".to_owned(), json!(settings.tile_height.micrometres()));
                object.insert("repeat".to_owned(), json!(settings.repeat));
                object.insert("seed".to_owned(), json!(settings.seed));
            }
        };
        let attach_body = |body: &mut Value, edited: &Material, prevalidated: bool| -> Result<(), OpError> {
            if let Some(object) = body.as_object_mut() {
                object.insert("material_id".to_owned(), json!(edited.id().get()));
                object.insert("material".to_owned(), record_json(edited)?);
                object.insert("library".to_owned(), json!(store.library_path().display().to_string()));
                if prevalidated {
                    object.insert("channels".to_owned(), json!(["decor"]));
                }
            }
            Ok(())
        };
        if dry_run {
            let mut body = json!({
                "path": relative,
                "source": "procedural",
                "replace": replace,
                "dry_run": true,
                "nothing_written": true,
            });
            body_settings(&mut body);
            if let Some((_, _, edited)) = &attach {
                attach_body(&mut body, edited, true)?;
            }
            let sentence = format!(
                "dry run: would generate {} texture `{relative}` ({} x {}, {} x {} mm, seed {}) in {}{}",
                settings.family.word(),
                settings.width,
                settings.height,
                settings.tile_width.micrometres() as f64 / 1000.0,
                settings.tile_height.micrometres() as f64 / 1000.0,
                settings.seed,
                store.root().display(),
                attach
                    .as_ref()
                    .map(|(id, _, record)| format!(" and attach it to material {id} `{}`", record.name()))
                    .unwrap_or_default()
            );
            let mut outcome = Outcome::new("texture_generate", sentence, body);
            outcome.texture = Some(relative);
            outcome.dry_run = true;
            return Ok(outcome);
        }
        let generated = crate::generator::generate(settings)?;
        let bytes = generated.picture().png_bytes()?;
        let temp = store.root().join(format!(".z3l-texture-generate-{}.png.tmp", std::process::id()));
        std::fs::write(&temp, &bytes).map_err(|error| {
            OpError::refused(format!("cannot write {}: {error}; nothing was written", temp.display()))
        })?;
        let written: Result<Option<PathBuf>, OpError> = if replace {
            store
                .replace_texture(&relative, &temp)
                .map(Some)
                .map_err(|error| OpError::refused(format!("{error}; nothing was written")))
        } else {
            let short = relative
                .strip_prefix(&format!("{}/", crate::store::TEXTURES_DIR))
                .unwrap_or(relative.as_str())
                .to_owned();
            self.texture_import(&temp, Some(&short), false).map(|_| None)
        };
        let _ = std::fs::remove_file(&temp);
        let texture_backup = written?;
        let attached = match &attach {
            Some((id, edit, _)) => Some(self.edit(id.get(), edit, false)?),
            None => None,
        };
        let body = {
            let mut body = json!({
                "path": relative,
                "source": "procedural",
                "replace": replace,
                "dry_run": false,
                "nothing_written": false,
                "texture_backup": texture_backup.as_ref().map(|path| path.display().to_string()),
            });
            body_settings(&mut body);
            if let Some(outcome) = &attached {
                if let Some(record) = &outcome.material {
                    attach_body(&mut body, record, false)?;
                }
                if let Some(object) = body.as_object_mut() {
                    object.insert(
                        "backup".to_owned(),
                        json!(outcome.backup.as_ref().map(|path| path.display().to_string())),
                    );
                }
            }
            body
        };
        let sentence = format!(
            "generated {} texture `{relative}` ({} x {}, {} x {} mm, seed {}) in {}{}",
            settings.family.word(),
            settings.width,
            settings.height,
            settings.tile_width.micrometres() as f64 / 1000.0,
            settings.tile_height.micrometres() as f64 / 1000.0,
            settings.seed,
            store.root().display(),
            attached
                .as_ref()
                .and_then(|outcome| outcome.material.as_ref())
                .map(|record| format!(" and attached it to material {} `{}`", record.id(), record.name()))
                .unwrap_or_default()
        );
        let mut outcome = Outcome::new("texture_generate", sentence, body);
        outcome.texture = Some(relative);
        outcome.backup = attached.as_ref().and_then(|outcome| outcome.backup.clone()).or(texture_backup);
        outcome.material = attached.and_then(|outcome| outcome.material);
        Ok(outcome)
    }

    fn library_connect(&self, path: &Path, name: Option<&str>, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let (connection, backup) = connect_library(store, path, name, dry_run)?;
        let body = json!({
            "connection": connection_json(&connection),
            "connections": store.read_connections()?.iter().map(connection_json).collect::<Vec<_>>(),
        });
        let mut outcome = Outcome::new(
            "library_connect",
            format!(
                "{} external library `{}` at {}",
                if dry_run { "dry run: would connect" } else { "connected" },
                connection.name(),
                connection.path().display()
            ),
            body,
        );
        outcome.backup = backup;
        outcome.path = Some(connection.path().to_path_buf());
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn library_disconnect(&self, path: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let connections = store.read_connections()?;
        let Some(index) = find_connection(&connections, path) else {
            return Err(OpError::refused(format!(
                "`{path}` is not a connected library in {}; nothing was written",
                store.connections_path().display()
            )));
        };
        let removed = connections[index].clone();
        let next: Vec<Connection> = connections.into_iter().filter(|c| c.path() != removed.path()).collect();
        let backup = if dry_run { None } else { store.write_connections_keeping_backup(&next)?.backup };
        let body = json!({
            "removed": connection_json(&removed),
            "connections": next.iter().map(connection_json).collect::<Vec<_>>(),
        });
        let mut outcome = Outcome::new(
            "library_disconnect",
            format!(
                "{} external library `{}` at {}",
                if dry_run { "dry run: would disconnect" } else { "disconnected" },
                removed.name(),
                removed.path().display()
            ),
            body,
        );
        outcome.backup = backup;
        outcome.path = Some(removed.path().to_path_buf());
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn library_rename(&self, path: &str, name: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let connections = store.read_connections()?;
        let Some(index) = find_connection(&connections, path) else {
            return Err(OpError::refused(format!(
                "`{path}` is not a connected library in {}; nothing was written",
                store.connections_path().display()
            )));
        };
        let renamed = connections[index].with_name(name).ok_or_else(|| {
            OpError::refused(format!("`{name}` is not a valid library name (1..=60 characters); nothing was written"))
        })?;
        if connections.iter().enumerate().any(|(at, connection)| at != index && connection.name() == renamed.name()) {
            return Err(OpError::refused(format!(
                "another connected library is already named `{}`; nothing was written",
                renamed.name()
            )));
        }
        let mut next = connections;
        next[index] = renamed.clone();
        let backup = if dry_run { None } else { store.write_connections_keeping_backup(&next)?.backup };
        let body = json!({
            "connection": connection_json(&renamed),
            "connections": next.iter().map(connection_json).collect::<Vec<_>>(),
        });
        let mut outcome = Outcome::new(
            "library_rename",
            format!(
                "{} external library at {} to `{}`",
                if dry_run { "dry run: would rename" } else { "renamed" },
                renamed.path().display(),
                renamed.name()
            ),
            body,
        );
        outcome.backup = backup;
        outcome.path = Some(renamed.path().to_path_buf());
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn package_save(&self, target: &Path, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let library = catalog.workspace_library().cloned().unwrap_or_default();
        let names = validate_pictures(store.root(), &library)?;
        let library_file = target.join(crate::store::LIBRARY_FILE);
        if library_file.exists() {
            return Err(OpError::refused(format!(
                "{} already holds a material library; choose an empty target; nothing was written",
                library_file.display()
            )));
        }
        for name in &names {
            let picture = target.join(name);
            if picture.exists() {
                return Err(OpError::refused(format!(
                    "{} already holds a picture; choose an empty target; nothing was written",
                    picture.display()
                )));
            }
        }
        let packaged = if dry_run {
            Packaged { path: target.to_path_buf(), records: library.len(), pictures: names.len() }
        } else {
            store.save_package_as(&library, target)?
        };
        let body = json!({
            "path": packaged.path.display().to_string(),
            "records": packaged.records,
            "pictures": packaged.pictures,
        });
        let mut outcome = Outcome::new(
            "package_save",
            format!(
                "{} material package at {} ({} record(s), {} picture(s))",
                if dry_run { "dry run: would write" } else { "wrote" },
                packaged.path.display(),
                packaged.records,
                packaged.pictures
            ),
            body,
        );
        outcome.path = Some(packaged.path);
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn archive_export(&self, target: &Path, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let library = catalog.workspace_library().cloned().unwrap_or_default();
        let names = validate_pictures(store.root(), &library)?;
        if target.exists() {
            return Err(OpError::refused(format!(
                "{} already exists; choose a new archive path; nothing was written",
                target.display()
            )));
        }
        let packaged = if dry_run {
            Packaged { path: target.to_path_buf(), records: library.len(), pictures: names.len() }
        } else {
            store.export_archive(&library, target)?
        };
        let body = json!({
            "path": packaged.path.display().to_string(),
            "records": packaged.records,
            "pictures": packaged.pictures,
        });
        let mut outcome = Outcome::new(
            "archive_export",
            format!(
                "{} material archive at {} ({} record(s), {} picture(s))",
                if dry_run { "dry run: would write" } else { "wrote" },
                packaged.path.display(),
                packaged.records,
                packaged.pictures
            ),
            body,
        );
        outcome.path = Some(packaged.path);
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn archive_import(&self, archive: &Path, name: Option<&str>, dry_run: bool) -> Result<Outcome, OpError> {
        let workspace = self.require_store()?;
        let entries = read_archive_entries(archive)?;
        let Some((_, library_bytes)) = entries.iter().find(|(entry, _)| entry == crate::store::LIBRARY_FILE) else {
            return Err(OpError::refused(format!(
                "{} holds no {}; nothing was written",
                archive.display(),
                crate::store::LIBRARY_FILE
            )));
        };
        let text = String::from_utf8(library_bytes.clone()).map_err(|_| {
            OpError::refused(format!("{}: library.json is not UTF-8; nothing was written", archive.display()))
        })?;
        let library = parse_library_text(&text, &archive.join(crate::store::LIBRARY_FILE))?;
        let available: std::collections::BTreeSet<&str> = entries.iter().map(|(entry, _)| entry.as_str()).collect();
        for record in library.records() {
            if let Some(base) = record.base() {
                if let Some(decor) = base.decor()
                    && !available.contains(decor.picture())
                {
                    return Err(OpError::refused(format!(
                        "the archive names the decor picture `{}` but does not hold it; nothing was written",
                        decor.picture()
                    )));
                }
                if let Some(normal) = base.normal_map()
                    && !available.contains(normal.picture())
                {
                    return Err(OpError::refused(format!(
                        "the archive names the normal map `{}` but does not hold it; nothing was written",
                        normal.picture()
                    )));
                }
            }
            if let Some(mask) = record.light_block().and_then(Light::mask)
                && !available.contains(mask)
            {
                return Err(OpError::refused(format!(
                    "the archive names the emission mask `{mask}` but does not hold it; nothing was written"
                )));
            }
        }
        let imported_root = workspace.root().join("imported");
        let stem = archive.file_stem().and_then(|stem| stem.to_str()).unwrap_or("library");
        let base_name = sanitize_folder_name(stem);
        let mut target = imported_root.join(&base_name);
        let mut suffix: usize = 2;
        while target.exists() && suffix < 10_000 {
            target = imported_root.join(format!("{base_name}-{suffix}"));
            suffix = suffix.saturating_add(1);
        }
        let display_name = name.map(str::trim).filter(|name| !name.is_empty()).unwrap_or(&base_name);
        let connections = workspace.read_connections()?;
        let base = next_connection_base(&connections).ok_or_else(|| {
            OpError::refused("no free id range is left for another external library; nothing was written")
        })?;
        let canonical = std::fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
        let connection = Connection::new(display_name, canonical.clone(), base).ok_or_else(|| {
            OpError::refused(format!(
                "`{display_name}` is not a valid library name (1..=60 characters); nothing was written"
            ))
        })?;
        if connections.iter().any(|existing| existing.path() == canonical || existing.path() == target) {
            return Err(OpError::refused(format!("{} is already connected; nothing was written", target.display())));
        }
        if let Some(existing) = connections.iter().find(|existing| existing.name() == connection.name()) {
            return Err(OpError::refused(format!(
                "another connected library is already named `{}`; nothing was written",
                existing.name()
            )));
        }
        let backup = if dry_run {
            None
        } else {
            let (_, extracted) = Store::extract_archive(archive, &target)?;
            let _ = extracted;
            let mut next = connections.clone();
            next.push(connection.clone());
            match workspace.write_connections_keeping_backup(&next) {
                Ok(edited) => edited.backup,
                Err(error) => {
                    let _ = std::fs::remove_dir_all(&target);
                    return Err(OpError::Save(error));
                }
            }
        };
        let body = json!({
            "archive": archive.display().to_string(),
            "path": target.display().to_string(),
            "connection": connection_json(&connection),
        });
        let mut outcome = Outcome::new(
            "archive_import",
            format!(
                "{} material archive {} into {}",
                if dry_run { "dry run: would import" } else { "imported" },
                archive.display(),
                target.display()
            ),
            body,
        );
        outcome.backup = backup;
        outcome.path = Some(target);
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn package_import(&self, folder: &Path, name: Option<&str>, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        if !Store::at(folder).has_library_file() {
            return Err(OpError::refused(format!("{} has no library.json; nothing was written", folder.display())));
        }
        Store::at(folder).read()?;
        let (connection, backup) = connect_library(store, folder, name, dry_run)?;
        let body = json!({
            "path": connection.path().display().to_string(),
            "connection": connection_json(&connection),
            "connections": store.read_connections()?.iter().map(connection_json).collect::<Vec<_>>(),
        });
        let mut outcome = Outcome::new(
            "package_import",
            format!(
                "{} material package at {} as external library `{}`",
                if dry_run { "dry run: would connect" } else { "connected" },
                connection.path().display(),
                connection.name()
            ),
            body,
        );
        outcome.backup = backup;
        outcome.path = Some(connection.path().to_path_buf());
        outcome.dry_run = dry_run;
        if let Some(object) = outcome.body.as_object_mut() {
            object.insert("dry_run".to_owned(), json!(dry_run));
        }
        Ok(outcome)
    }

    fn upgrade(&self, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        if dry_run {
            let path = store.library_path();
            let found = store.declared_version()?.ok_or_else(|| UpgradeError::Missing { path: path.clone() })?;
            if found == LIBRARY_VERSION {
                return Err(UpgradeError::Current { path, version: found }.into());
            }
            if found > LIBRARY_VERSION {
                return Err(UpgradeError::Newer { path, found, expected: LIBRARY_VERSION }.into());
            }
            if !upgradable(found) {
                return Err(UpgradeError::Unsupported { path, found, expected: LIBRARY_VERSION }.into());
            }
            if store.backup_path(found).is_none() {
                return Err(UpgradeError::BackupFull { path, found }.into());
            }
            let body = json!({
                "library": path.display().to_string(),
                "from": found,
                "to": LIBRARY_VERSION,
            });
            let mut outcome = Outcome::new(
                "upgrade",
                format!(
                    "dry run: would upgrade {} from schema {found} to {LIBRARY_VERSION}; nothing was written",
                    path.display()
                ),
                body,
            );
            outcome.path = Some(path);
            outcome.dry_run = true;
            if let Some(object) = outcome.body.as_object_mut() {
                object.insert("dry_run".to_owned(), json!(true));
            }
            return Ok(outcome);
        }
        let upgraded = store.upgrade()?;
        log::info!(target: "z3l::materials", "upgrade: {} from schema {} to {}; backup {}", upgraded.library.display(), upgraded.from, upgraded.to, upgraded.backup.display());
        let body = json!({
            "library": upgraded.library.display().to_string(),
            "backup": upgraded.backup.display().to_string(),
            "from": upgraded.from,
            "to": upgraded.to,
            "records": upgraded.records,
        });
        let mut outcome = Outcome::new(
            "upgrade",
            format!(
                "{}: schema {} -> {}, {} record(s); the old file is kept as {}",
                upgraded.library.display(),
                upgraded.from,
                upgraded.to,
                upgraded.records,
                upgraded.backup.display()
            ),
            body,
        );
        outcome.backup = Some(upgraded.backup);
        outcome.path = Some(upgraded.library);
        Ok(outcome)
    }

    /// Persists a whole workspace library through the same validated, backed-up, audited write
    /// every operation uses (J34). The shell uses it for a session snapshot that has not reached
    /// disk yet; the public operations reach this path too.
    pub fn save_workspace_library(&self, library: &Library, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let body = json!({ "records": library.len() });
        let sentence = format!(
            "{} {} record(s) to {}",
            if dry_run { "dry run: would write" } else { "wrote" },
            library.len(),
            store.library_path().display()
        );
        self.persist(store, library.clone(), dry_run, "save_library", sentence, body, None)
    }

    /// Saves one named procedural relief map into the workspace library (U205), replacing a map of
    /// the same name and keeping the previous library bytes as a backup.
    pub fn save_procedural_map(&self, name: &str, emboss: &Emboss, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next = workspace
            .with_procedural(name, emboss.clone())
            .map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let body = json!({ "name": name.trim(), "maps": next.procedural().iter().map(|map| map.name().to_owned()).collect::<Vec<_>>() });
        let sentence = format!(
            "{} procedural map `{}` in {}",
            if dry_run { "dry run: would save" } else { "saved" },
            name.trim(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "procedural_save", sentence, body, None)
    }

    /// Removes one named procedural relief map from the workspace library (U205).
    pub fn delete_procedural_map(&self, name: &str, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        if workspace.procedural_named(name).is_none() {
            return Err(OpError::refused(format!(
                "the workspace library has no procedural map named `{}`; nothing was written",
                name.trim()
            )));
        }
        let next = workspace.without_procedural(name);
        let body = json!({ "name": name.trim(), "removed": name.trim() });
        let sentence = format!(
            "{} procedural map `{}` from {}",
            if dry_run { "dry run: would remove" } else { "removed" },
            name.trim(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "procedural_delete", sentence, body, None)
    }

    /// Saves one already built record from the material window's draft (J34).
    ///
    /// The window builds the record from its fields and hands it here; this layer performs the same
    /// editability check, whole-library validation, backup and audit line every other write makes.
    pub fn save_record(&self, record: &Material, dry_run: bool) -> Result<Outcome, OpError> {
        let store = self.require_store()?;
        let catalog = self.catalog()?;
        let id = record.id();
        if id.get() >= crate::catalog::STANDARD_BASE && catalog.get(id).is_none() {
            return Err(OpError::refused(format!(
                "{id} lies in the reserved standard or external range; a new workshop record takes a number under {}; nothing was written",
                crate::catalog::STANDARD_BASE
            )));
        }
        match catalog.source_of(id).map(LibraryInfo::kind) {
            Some(LibraryKind::External { path }) => {
                return Err(OpError::ReadOnly {
                    id,
                    name: record.name().to_owned(),
                    file: Store::at(path).library_path(),
                });
            }
            Some(LibraryKind::Workspace | LibraryKind::Standard) | None => {}
            Some(LibraryKind::Scene) => {
                return Err(OpError::Missing { id, library: store.library_path() });
            }
        }
        let workspace = catalog.workspace_library().cloned().unwrap_or_default();
        let next = workspace
            .with_record(record.clone())
            .map_err(|error| OpError::Library { path: store.library_path(), error })?;
        let body = json!({ "id": id.get(), "material": record_json(record)? });
        let sentence = format!(
            "{} material {id} `{}` in {}",
            if dry_run { "dry run: would file" } else { "filed" },
            record.name(),
            store.library_path().display()
        );
        self.persist(store, next, dry_run, "save_record", sentence, body, Some(record.clone()))
    }

    #[allow(clippy::too_many_arguments)]
    fn persist(
        &self,
        store: &Store,
        next: Library,
        dry_run: bool,
        action: &'static str,
        sentence: String,
        mut body: Value,
        material: Option<Material>,
    ) -> Result<Outcome, OpError> {
        store.validate_library(&next).map_err(|error| OpError::refused(format!("{error}; nothing was written")))?;
        let backup = if dry_run {
            None
        } else {
            let edited: Edited = store.write_keeping_backup(&next)?;
            log::info!(
                target: "z3l::materials",
                "{}: {} (backup {})",
                action,
                edited.library.display(),
                edited.backup.as_ref().map(|path| path.display().to_string()).unwrap_or_else(|| "none".to_owned())
            );
            edited.backup
        };
        if let Some(object) = body.as_object_mut() {
            object.insert("library".to_owned(), json!(store.library_path().display().to_string()));
            object.insert("backup".to_owned(), json!(backup.as_ref().map(|path| path.display().to_string())));
            object.insert("dry_run".to_owned(), json!(dry_run));
            object.insert("nothing_written".to_owned(), json!(dry_run));
        }
        let mut outcome = Outcome::new(action, sentence, body);
        outcome.backup = backup;
        outcome.material = material;
        outcome.dry_run = dry_run;
        Ok(outcome)
    }
}

/// One record as the JSON report carries it: the written form plus the kind word even for a
/// Surface, whose wire form omits the default.
fn record_json(record: &Material) -> Result<Value, OpError> {
    let mut row = record_to_value(record)?;
    if let Some(object) = row.as_object_mut() {
        object.insert("kind".to_owned(), json!(record.kind().word()));
    }
    Ok(row)
}

fn material_id(value: u32) -> Result<MaterialId, OpError> {
    MaterialId::new(value).ok_or_else(|| {
        OpError::refused(format!(
            "material {value} names no material; a material id is a positive number; nothing was written"
        ))
    })
}

fn connection_json(connection: &Connection) -> Value {
    json!({
        "name": connection.name(),
        "path": connection.path().display().to_string(),
        "base": connection.base(),
    })
}

fn find_connection(connections: &[Connection], key: &str) -> Option<usize> {
    let trimmed = key.trim();
    let canonical = std::fs::canonicalize(trimmed).ok();
    connections.iter().position(|connection| {
        connection.name() == trimmed
            || connection.path() == Path::new(trimmed)
            || canonical
                .as_ref()
                .is_some_and(|canonical| std::fs::canonicalize(connection.path()).ok().as_ref() == Some(canonical))
    })
}

fn connect_library(
    workspace: &Store,
    path: &Path,
    name: Option<&str>,
    dry_run: bool,
) -> Result<(Connection, Option<PathBuf>), OpError> {
    let external = Store::at(path);
    if !external.has_library_file() {
        return Err(OpError::refused(format!("{} has no library.json; nothing was written", path.display())));
    }
    external.read()?;
    let mut connections = workspace.read_connections()?;
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if connections.iter().any(|connection| connection.path() == canonical || connection.path() == path) {
        return Err(OpError::refused(format!("{} is already connected; nothing was written", path.display())));
    }
    let display_name = name
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .or_else(|| path.file_name().and_then(|name| name.to_str()).map(str::to_owned))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "Library".to_owned());
    let base = next_connection_base(&connections).ok_or_else(|| {
        OpError::refused("no free id range is left for another external library; nothing was written")
    })?;
    let connection = Connection::new(&display_name, canonical, base).ok_or_else(|| {
        OpError::refused(format!("`{display_name}` cannot be connected as a material library; nothing was written"))
    })?;
    if let Some(existing) = connections.iter().find(|existing| existing.name() == connection.name()) {
        return Err(OpError::refused(format!(
            "another connected library is already named `{}`; nothing was written",
            existing.name()
        )));
    }
    let backup = if dry_run {
        None
    } else {
        connections.push(connection.clone());
        workspace.write_connections_keeping_backup(&connections)?.backup
    };
    Ok((connection, backup))
}

fn record_names_texture(record: &Material, path: &str) -> bool {
    record.base().is_some_and(|base| {
        base.decor().is_some_and(|decor| decor.picture() == path)
            || base.normal_map().is_some_and(|normal| normal.picture() == path)
    }) || record.light_block().and_then(Light::mask) == Some(path)
}

fn free_copy_name(workspace: &Library, source: &str) -> String {
    let mut name = format!("{source} copy");
    let taken: Vec<String> = workspace.records().map(|record| record.name().trim().to_lowercase()).collect();
    let mut suffix: usize = 2;
    while taken.contains(&name.trim().to_lowercase()) && suffix <= 10_000 {
        name = format!("{source} copy {suffix}");
        suffix = suffix.saturating_add(1);
    }
    name
}

fn sanitize_folder_name(stem: &str) -> String {
    let cleaned: String =
        stem.chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | ' ') { character } else { '-' }
            })
            .collect();
    let cleaned = cleaned.trim().to_owned();
    if cleaned.is_empty() { "library".to_owned() } else { cleaned }
}

fn normalize_texture_target(target: &str) -> Result<String, OpError> {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.contains(['\\', '\0']) || trimmed.starts_with('/') {
        return Err(OpError::refused(format!(
            "`{target}` is not a file name or a folder path under {}; nothing was written",
            crate::store::TEXTURES_DIR
        )));
    }
    let without_root = trimmed.strip_prefix(&format!("{}/", crate::store::TEXTURES_DIR)).unwrap_or(trimmed);
    let (folder, name) = match without_root.rsplit_once('/') {
        Some((folder, name)) => (Some(folder), name),
        None => (None, without_root),
    };
    if name.is_empty() || name == "." || name == ".." {
        return Err(OpError::refused(format!("`{target}` names no texture file; nothing was written")));
    }
    let file_name = if name.to_ascii_lowercase().ends_with(".png") {
        name.to_owned()
    } else if !name.contains('.') {
        format!("{name}.png")
    } else {
        return Err(OpError::refused(format!("`{target}` must be a PNG file name; nothing was written")));
    };
    let new_folder = match folder {
        Some(folder) => {
            if folder.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part != part.trim()) {
                return Err(OpError::refused(format!(
                    "`{target}` is not a clean folder path under {}/; nothing was written",
                    crate::store::TEXTURES_DIR
                )));
            }
            format!("{}/{folder}", crate::store::TEXTURES_DIR)
        }
        None => crate::store::TEXTURES_DIR.to_owned(),
    };
    let relative = format!("{new_folder}/{file_name}");
    if relative.chars().count() > crate::material::MAX_PICTURE_CHARS {
        return Err(OpError::refused(format!(
            "`{relative}` is a longer picture path than a record may carry; nothing was written"
        )));
    }
    Ok(relative)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::edit::{DecorEdit, EmbossEdit, LightEdit, NormalEdit};
    use crate::emboss::{EmbossPreset, EmbossSettings};
    use crate::material::{Coat, Decor, FibreAxis, Turns};
    use units::Length;

    fn workshop(name: &str) -> (Store, Workshop) {
        let store = Store::at(testkit::scratch_dir(&format!("materials-ops-{name}")));
        let _ = std::fs::remove_dir_all(store.root());
        std::fs::create_dir_all(store.root()).expect("scratch root");
        (store.clone(), Workshop::new(Some(store)))
    }

    fn png_at(path: &Path, pixels: [u8; 4]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("picture folder");
        }
        testkit::write_png(path, 1, 1, &pixels).expect("a test picture");
    }

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn board(value: u32, name: &str) -> Material {
        Material::of_base(id(value), name, Base::matte([0.6, 0.4, 0.2]).expect("a board")).expect("a record")
    }

    #[test]
    fn create_read_edit_duplicate_delete_and_backups_keep_the_old_bytes() {
        let (store, workshop) = workshop("create-edit");
        let created = workshop.execute(&MaterialRequest::Create {
            id: Some(1),
            name: "Oak".to_owned(),
            kind: MaterialKind::Surface,
            group: Some("Wood/Veneer".to_owned()),
            edit: MaterialEdit {
                colour: Some([0.55, 0.38, 0.20]),
                roughness: Some(0.6),
                specular: Some(0.4),
                normal: Some(NormalEdit {
                    picture: Some("textures/n.png".to_owned()),
                    strength: Some(0.5),
                    ..NormalEdit::default()
                }),
                ..MaterialEdit::default()
            },
            dry_run: false,
        });
        // The normal picture does not exist yet, so the write is refused before any file lands.
        assert!(created.is_err(), "a missing picture is refused before the write");
        assert!(!store.library_path().exists(), "nothing was written");
        png_at(&store.textures().join("n.png"), [128, 128, 255, 255]);
        let created = workshop
            .execute(&MaterialRequest::Create {
                id: Some(1),
                name: "Oak".to_owned(),
                kind: MaterialKind::Surface,
                group: Some("Wood/Veneer".to_owned()),
                edit: MaterialEdit {
                    colour: Some([0.55, 0.38, 0.20]),
                    roughness: Some(0.6),
                    specular: Some(0.4),
                    normal: Some(NormalEdit {
                        picture: Some("textures/n.png".to_owned()),
                        strength: Some(0.5),
                        ..NormalEdit::default()
                    }),
                    emboss: Some(EmbossEdit { preset: Some(EmbossPreset::St10), ..EmbossEdit::default() }),
                    ..MaterialEdit::default()
                },
                dry_run: false,
            })
            .expect("the Surface record lands");
        let record = created.material.clone().expect("a record");
        assert_eq!(record.kind(), MaterialKind::Surface);
        assert_eq!(record.group(), Some("Wood/Veneer"));
        assert_eq!(record.emboss().and_then(|emboss| emboss.kind().preset()), Some(EmbossPreset::St10));
        let original = std::fs::read(store.library_path()).expect("the first library");

        let edit = MaterialEdit {
            roughness: Some(0.35),
            coat_gloss: Some(80.0),
            decor: Some(DecorEdit {
                picture: Some("textures/n.png".to_owned()),
                width: Some(Length::from_millimetres(600).expect("a length")),
                fibre: Some(FibreAxis::Height),
                ..DecorEdit::default()
            }),
            ..MaterialEdit::default()
        };
        let edited = workshop.execute(&MaterialRequest::Edit { id: 1, edit, dry_run: false }).expect("the edit lands");
        assert!(edited.backup.as_deref().is_some_and(|path| path.exists()), "the old file is kept");
        assert_eq!(std::fs::read(edited.backup.as_ref().expect("backup")).expect("the backup"), original);
        let read = workshop.execute(&MaterialRequest::Read { id: 1 }).expect("read back");
        let material = &read.body["material"];
        assert_eq!(material["base"]["roughness"], json!(0.35));
        assert_eq!(material["coat"]["gloss"], json!(80.0));
        assert_eq!(material["base"]["decor"]["fibre"], json!("height"));
        assert!(material["emboss"].is_object(), "the query carries the emboss descriptor");

        let copy = workshop
            .execute(&MaterialRequest::Duplicate { id: 1, new_id: None, name: None, dry_run: false })
            .expect("the duplicate lands");
        assert_eq!(copy.material.as_ref().map(Material::name), Some("Oak copy"));
        assert_ne!(copy.material.as_ref().map(Material::id), Some(id(1)));
        assert!(copy.material.as_ref().is_some_and(|copy| copy.emboss().is_some()), "the copy keeps its emboss");

        let removed =
            workshop.execute(&MaterialRequest::Delete { id: 1, dry_run: false }).expect("the record is removed");
        assert!(removed.changed);
        let catalog = workshop.catalog().expect("catalog");
        assert!(catalog.get(id(1)).is_none(), "the record left the library");
        assert!(catalog.get(id(2)).is_some(), "the copy stayed");
    }

    #[test]
    fn a_light_is_created_edited_and_duplicated_with_its_kind_and_mask() {
        let (store, workshop) = workshop("light");
        png_at(&store.textures().join("mask.png"), [255, 255, 255, 255]);
        let created = workshop
            .execute(&MaterialRequest::Create {
                id: Some(7),
                name: "Warm lamp".to_owned(),
                kind: MaterialKind::Light,
                group: None,
                edit: MaterialEdit {
                    light: Some(LightEdit {
                        temperature: Some(3000.0),
                        intensity: Some(8.0),
                        mask: Some("textures/mask.png".to_owned()),
                        spread: Some(0.5),
                        near_fade: Some([
                            Length::from_millimetres(10).expect("a length"),
                            Length::from_millimetres(100).expect("a length"),
                        ]),
                        two_sided: Some(true),
                        colour: None,
                    }),
                    ..MaterialEdit::default()
                },
                dry_run: false,
            })
            .expect("the Light lands");
        let record = created.material.expect("a Light record");
        assert_eq!(record.kind(), MaterialKind::Light);
        assert!(record.base().is_none());
        let light = record.light_block().expect("light controls");
        assert_eq!(light.colour_mode().kelvin(), Some(3000.0));
        assert_eq!(light.intensity(), 8.0);
        assert_eq!(light.mask(), Some("textures/mask.png"));
        assert!(light.two_sided());
        let copy = workshop
            .execute(&MaterialRequest::Duplicate {
                id: 7,
                new_id: Some(8),
                name: Some("Lamp copy".to_owned()),
                dry_run: false,
            })
            .expect("a Light duplicates as a Light");
        let copy = copy.material.expect("the copy");
        assert_eq!(copy.kind(), MaterialKind::Light);
        assert_eq!(copy.light_block().and_then(Light::mask), Some("textures/mask.png"));
        let listed = workshop
            .execute(&MaterialRequest::List { library: None, name: Some("lamp".to_owned()), group: None, id: None })
            .expect("list");
        assert_eq!(listed.body["materials"].as_array().map(Vec::len), Some(2));
        let wrong_kind = workshop
            .execute(&MaterialRequest::Edit {
                id: 7,
                edit: MaterialEdit { colour: Some([1.0; 3]), ..MaterialEdit::default() },
                dry_run: true,
            })
            .expect_err("a Light has no base");
        assert!(wrong_kind.to_string().contains("emission-only Light"), "{wrong_kind}");
    }

    #[test]
    fn standard_records_override_reset_and_refuse_a_read_only_external_library() {
        let (store, workshop) = workshop("standard");
        let standard = workshop
            .catalog()
            .expect("catalog")
            .records()
            .find(|record| crate::is_standard_id(record.id()))
            .map(Material::id)
            .expect("a standard record");
        let overwritten = workshop
            .execute(&MaterialRequest::Edit {
                id: standard.get(),
                edit: MaterialEdit { roughness: Some(0.4), ..MaterialEdit::default() },
                dry_run: false,
            })
            .expect("a standard record saves as an override");
        assert_eq!(overwritten.body["material"]["base"]["roughness"], json!(0.4));
        let catalog = workshop.catalog().expect("catalog");
        assert!(catalog.overridden(standard), "the override is in the workspace");
        let reset =
            workshop.execute(&MaterialRequest::ResetStandard { id: standard.get(), dry_run: false }).expect("reset");
        assert!(reset.changed);
        let catalog = workshop.catalog().expect("catalog");
        assert!(!catalog.overridden(standard), "reset removes the override");
        let no_override = workshop
            .execute(&MaterialRequest::ResetStandard { id: standard.get(), dry_run: false })
            .expect("a second reset is a no-op");
        assert!(!no_override.changed, "nothing to remove");

        // An external library is read-only, and its own file stays byte for byte.
        let external = Store::at(testkit::scratch_dir("materials-ops-external"));
        let _ = std::fs::remove_dir_all(external.root());
        external.write(&Library::new([board(1, "External oak")]).expect("library")).expect("external write");
        let external_before = std::fs::read(external.library_path()).expect("external bytes");
        let connected = workshop
            .execute(&MaterialRequest::LibraryConnect {
                path: external.root().display().to_string(),
                name: Some("Shop".to_owned()),
                dry_run: false,
            })
            .expect("connect");
        assert!(connected.backup.is_none(), "the first connections file has nothing to back up");
        let external_id = crate::FIRST_EXTERNAL_BASE + 1;
        let refusal = workshop
            .execute(&MaterialRequest::Edit {
                id: external_id,
                edit: MaterialEdit { roughness: Some(0.2), ..MaterialEdit::default() },
                dry_run: false,
            })
            .expect_err("an external record is read-only");
        let sentence = refusal.to_string();
        assert!(sentence.contains("read-only") && sentence.contains("library.json"), "{sentence}");
        assert_eq!(std::fs::read(external.library_path()).expect("external bytes"), external_before);
        let disconnected = workshop
            .execute(&MaterialRequest::LibraryDisconnect {
                path: external.root().display().to_string(),
                dry_run: false,
            })
            .expect("disconnect");
        assert!(disconnected.backup.as_deref().is_some_and(|path| path.exists()), "connections keep a backup");
        assert!(store.read_connections().expect("connections").is_empty());
    }

    #[test]
    fn folder_and_texture_operations_write_rewrite_records_and_keep_backups() {
        let (store, workshop) = workshop("textures");
        let source = testkit::scratch_dir("materials-ops-source").join("oak.png");
        png_at(&source, [180, 120, 60, 255]);
        let imported = workshop
            .execute(&MaterialRequest::TextureImport {
                from: source.display().to_string(),
                target: Some("wood/oak.png".to_owned()),
                dry_run: false,
            })
            .expect("the texture imports");
        assert_eq!(imported.texture.as_deref(), Some("textures/wood/oak.png"));
        assert!(store.textures().join("wood/oak.png").is_file());

        // Picking a picture already in the library folder names it in place instead of inventing
        // an `-2.png` copy that is never written (U206).
        let root = workshop
            .execute(&MaterialRequest::TextureImport {
                from: source.display().to_string(),
                target: None,
                dry_run: false,
            })
            .expect("a root texture imports");
        assert_eq!(root.texture.as_deref(), Some("textures/oak.png"));
        let in_place = store.textures().join("oak.png");
        let picked = workshop
            .execute(&MaterialRequest::TextureImport {
                from: in_place.display().to_string(),
                target: None,
                dry_run: false,
            })
            .expect("an existing texture is named in place");
        assert_eq!(picked.texture.as_deref(), Some("textures/oak.png"));
        assert!(!store.textures().join("oak-2.png").exists(), "no phantom copy is named");

        workshop
            .execute(&MaterialRequest::FolderCreate { path: "Wood/Veneer".to_owned(), dry_run: false })
            .expect("folder");
        let renamed = workshop
            .execute(&MaterialRequest::FolderRename {
                from: "Wood/Veneer".to_owned(),
                to: "Wood/Board".to_owned(),
                dry_run: false,
            })
            .expect("folder rename");
        assert!(renamed.body["folders"].as_array().is_some_and(|folders| folders.iter().any(|f| f == "Wood/Board")));

        let record = Material::new(
            id(1),
            "Oak",
            Some(
                Base::matte([0.6, 0.4, 0.2]).expect("base").with_decor(Some(
                    Decor::new("textures/wood/oak.png", Length::from_millimetres(600).expect("length"), Turns::ALONG)
                        .expect("decor"),
                )),
            ),
            Some(Coat::glossed(70.0).expect("coat")),
        )
        .expect("record");
        let catalog = workshop.catalog().expect("catalog");
        let next = catalog.workspace_library().cloned().unwrap_or_default().with_record(record).expect("library");
        store.write(&next).expect("library write");

        let duplicate = workshop
            .execute(&MaterialRequest::TextureDuplicate { path: "textures/wood/oak.png".to_owned(), dry_run: false })
            .expect("duplicate");
        assert_eq!(duplicate.texture.as_deref(), Some("textures/wood/oak-copy.png"));
        let replacement = store.root().join("replacement.png");
        png_at(&replacement, [200, 150, 80, 255]);
        let replaced = workshop
            .execute(&MaterialRequest::TextureReplace {
                path: "textures/wood/oak.png".to_owned(),
                from: replacement.display().to_string(),
                dry_run: false,
            })
            .expect("replace");
        assert!(replaced.backup.as_deref().is_some_and(|path| path.exists()));
        assert_eq!(
            std::fs::read(replaced.backup.expect("backup")).expect("backup"),
            std::fs::read(&source).expect("source")
        );

        let renamed_texture = workshop
            .execute(&MaterialRequest::TextureRename {
                path: "textures/wood/oak.png".to_owned(),
                target: "tiles/oak.png".to_owned(),
                dry_run: false,
            })
            .expect("texture rename");
        assert_eq!(renamed_texture.texture.as_deref(), Some("textures/tiles/oak.png"));
        let catalog = workshop.catalog().expect("catalog");
        let record = catalog.get(id(1)).expect("the record");
        assert_eq!(record.base().and_then(Base::decor).map(Decor::picture), Some("textures/tiles/oak.png"));

        let in_use = workshop
            .execute(&MaterialRequest::TextureDelete { path: "textures/tiles/oak.png".to_owned(), dry_run: false })
            .expect_err("a named texture is not deleted");
        assert!(in_use.to_string().contains("names the texture"), "{in_use}");
        let deleted = workshop
            .execute(&MaterialRequest::TextureDelete { path: "textures/wood/oak-copy.png".to_owned(), dry_run: false })
            .expect("an unreferenced texture is deleted");
        assert!(deleted.backup.as_deref().is_some_and(|path| path.exists()));
        assert!(!store.textures().join("wood/oak-copy.png").exists());
    }

    #[test]
    fn packages_and_archives_travel_whole_and_include_the_light_mask() {
        let (store, workshop) = workshop("packages");
        png_at(&store.textures().join("mask.png"), [255, 255, 255, 255]);
        workshop
            .execute(&MaterialRequest::Create {
                id: Some(1),
                name: "Lamp".to_owned(),
                kind: MaterialKind::Light,
                group: None,
                edit: MaterialEdit {
                    light: Some(LightEdit { mask: Some("textures/mask.png".to_owned()), ..LightEdit::default() }),
                    ..MaterialEdit::default()
                },
                dry_run: false,
            })
            .expect("light with mask");
        let package = testkit::scratch_dir("materials-ops-package").join("exported");
        let _ = std::fs::remove_dir_all(&package);
        let saved = workshop
            .execute(&MaterialRequest::PackageSave { target: package.display().to_string(), dry_run: false })
            .expect("save package");
        assert!(package.join("library.json").is_file());
        assert!(package.join("textures/mask.png").is_file(), "the archive and package carry the mask: {saved:?}");
        let archive = testkit::scratch_dir("materials-ops-archive").join("look.zip");
        let _ = std::fs::remove_dir_all(archive.parent().expect("parent"));
        let exported = workshop
            .execute(&MaterialRequest::ArchiveExport { target: archive.display().to_string(), dry_run: false })
            .expect("export archive");
        assert!(exported.path.as_deref().is_some_and(Path::exists));
        let imported = workshop
            .execute(&MaterialRequest::ArchiveImport {
                archive: archive.display().to_string(),
                name: Some("Imported look".to_owned()),
                dry_run: false,
            })
            .expect("import archive");
        let imported_path = imported.path.clone().expect("imported folder");
        assert!(imported_path.join("library.json").is_file());
        let connections = store.read_connections().expect("connections");
        assert_eq!(connections.len(), 1);
        assert_eq!(connections[0].name(), "Imported look");
        let catalog = workshop.catalog().expect("catalog");
        assert!(
            catalog.sources().any(|info| info.name() == "Imported look"
                && info.kind() == &LibraryKind::External { path: imported_path.clone() }),
            "the imported package is connected read-only"
        );
    }

    #[test]
    fn a_dry_run_validates_and_writes_nothing() {
        let (store, workshop) = workshop("dry");
        let outcome = workshop
            .execute(&MaterialRequest::Create {
                id: Some(1),
                name: "Oak".to_owned(),
                kind: MaterialKind::Surface,
                group: None,
                edit: MaterialEdit { roughness: Some(0.5), ..MaterialEdit::default() },
                dry_run: true,
            })
            .expect("dry run");
        assert!(outcome.dry_run && outcome.backup.is_none());
        assert!(!store.library_path().exists());
        assert!(!store.root().join("library.json.bak").exists());
        let bad = workshop
            .execute(&MaterialRequest::Create {
                id: Some(1),
                name: "Oak".to_owned(),
                kind: MaterialKind::Surface,
                group: None,
                edit: MaterialEdit { roughness: Some(1.5), ..MaterialEdit::default() },
                dry_run: true,
            })
            .expect_err("out of range");
        assert!(bad.to_string().contains("base roughness"), "{bad}");

        let missing = workshop
            .execute(&MaterialRequest::Edit {
                id: 42,
                edit: MaterialEdit { roughness: Some(0.5), ..MaterialEdit::default() },
                dry_run: true,
            })
            .expect_err("missing record");
        assert!(missing.to_string().contains("not in the workshop library"), "{missing}");
        let empty_edit =
            MaterialRequest::Edit { id: 1, edit: MaterialEdit { ..MaterialEdit::default() }, dry_run: true };
        assert!(workshop.execute(&empty_edit).is_err(), "an edit naming no channel is refused");
    }

    #[test]
    fn a_request_round_trips_through_json_and_refuses_an_unknown_action() {
        let request = MaterialRequest::TextureImport {
            from: "a.png".to_owned(),
            target: Some("b.png".to_owned()),
            dry_run: true,
        };
        let value = serde_json::to_value(&request).expect("json");
        let back: MaterialRequest = serde_json::from_value(value).expect("parse");
        assert_eq!(back, request);
        assert!(serde_json::from_str::<MaterialRequest>(r#"{"action":"bogus"}"#).is_err());
        let custom = EmbossSettings { bands: 12, ..EmbossSettings::FLAT };
        let edit = EmbossEdit { custom: Some(custom), ..EmbossEdit::default() };
        let text = serde_json::to_string(&edit).expect("custom emboss serializes");
        let back: EmbossEdit = serde_json::from_str(&text).expect("custom emboss parses");
        assert_eq!(back, edit);
    }

    fn small_settings(family: crate::generator::TextureFamily) -> crate::generator::TextureSettings {
        let mut settings = crate::generator::TextureSettings::of_family(family);
        settings.width = 48;
        settings.height = 48;
        settings.seed = 11;
        settings
    }

    fn picture_flat(picture: &crate::picture::Picture) -> f64 {
        let bytes = picture.rgba8();
        let count = bytes.len() as f64 / 4.0 * 3.0;
        let sum: f64 =
            bytes.as_chunks::<4>().0.iter().map(|p| f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2])).sum();
        let mean = sum / count;
        let variance: f64 = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| p[..3].iter().map(move |v| (f64::from(*v) - mean).powi(2)))
            .sum();
        (variance / count).sqrt()
    }

    fn picture_seam_max_ratio(picture: &crate::picture::Picture) -> f64 {
        let (w, h) = (picture.width(), picture.height());
        let mut seam_max: f64 = 0.0;
        let diff = |a: [u8; 4], b: [u8; 4]| -> f64 { (0..3).map(|c| (f64::from(a[c]) - f64::from(b[c])).abs()).sum() };
        for y in 0..h {
            seam_max = seam_max.max(diff(picture.texel(0, y).expect("texel"), picture.texel(w - 1, y).expect("texel")));
        }
        for x in 0..w {
            seam_max = seam_max.max(diff(picture.texel(x, 0).expect("texel"), picture.texel(x, h - 1).expect("texel")));
        }
        let mut interior_max: f64 = 0.0;
        for y in 0..h {
            for x in 0..w {
                interior_max = interior_max
                    .max(diff(picture.texel(x, y).expect("texel"), picture.texel((x + 1) % w, y).expect("texel")));
            }
        }
        seam_max / interior_max.max(1.0e-9)
    }

    #[test]
    fn every_procedural_family_writes_a_tileable_png_into_the_scratch_library() {
        use crate::generator::TextureFamily;
        let (store, workshop) = workshop("generate families");
        for family in TextureFamily::ALL {
            let settings = small_settings(family);
            let outcome = workshop
                .execute(&MaterialRequest::TextureGenerate {
                    target: None,
                    settings,
                    material: None,
                    direction: None,
                    replace: false,
                    dry_run: false,
                })
                .expect("the family generates");
            let relative = outcome.texture.clone().expect("a texture path");
            assert!(relative.starts_with("textures/") && relative.ends_with(".png"), "{relative}");
            let file = store.root().join(&relative);
            assert!(file.is_file(), "{family:?} wrote {relative}");
            assert!(std::fs::read(&file).expect("the file reads").starts_with(&[0x89, b'P', b'N', b'G']));
            let picture = crate::picture::Picture::read(&file).expect("the PNG decodes");
            assert_eq!((picture.width(), picture.height()), (48, 48), "{family:?}");
            assert!(picture_flat(&picture) > 2.0, "{family:?} is not flat");
            assert!(picture_seam_max_ratio(&picture) < 1.2, "{family:?} wraps without a seam");
            assert_eq!(outcome.body["family"], json!(family.word()));
        }
        assert!(store.textures().is_dir());
    }

    #[test]
    fn a_generated_texture_attaches_to_a_surface_keeps_backups_and_refuses_by_name() {
        use crate::generator::TextureFamily;
        let (store, workshop) = workshop("generate attach");
        let created = workshop
            .execute(&MaterialRequest::Create {
                id: Some(5),
                name: "Marble top".to_owned(),
                kind: MaterialKind::Surface,
                group: None,
                edit: MaterialEdit::default(),
                dry_run: false,
            })
            .expect("a Surface record");
        let record = created.material.expect("a record");
        assert_eq!(record.id(), id(5));
        let original = std::fs::read(store.library_path()).expect("the library before");

        let mut settings = small_settings(TextureFamily::Marble);
        settings.tile_width = Length::from_millimetres(600).expect("a width");
        settings.tile_height = Length::from_millimetres(400).expect("a height");
        let dry = workshop
            .execute(&MaterialRequest::TextureGenerate {
                target: Some("stone/marble-gen.png".to_owned()),
                settings: settings.clone(),
                material: Some(5),
                direction: Some(Degrees::from_millidegrees(90_000)),
                replace: false,
                dry_run: true,
            })
            .expect("the dry run validates");
        assert!(dry.dry_run && dry.body["nothing_written"] == json!(true));
        assert!(!store.root().join("textures/stone/marble-gen.png").exists(), "a dry run writes no picture");
        assert_eq!(std::fs::read(store.library_path()).expect("the library"), original);

        let landed = workshop
            .execute(&MaterialRequest::TextureGenerate {
                target: Some("stone/marble-gen.png".to_owned()),
                settings: settings.clone(),
                material: Some(5),
                direction: Some(Degrees::from_millidegrees(90_000)),
                replace: false,
                dry_run: false,
            })
            .expect("the generator writes and attaches");
        assert_eq!(landed.texture.as_deref(), Some("textures/stone/marble-gen.png"));
        let attached = landed.material.expect("the attached record");
        let decor = attached.base().and_then(Base::decor).expect("the record wears the decor");
        assert_eq!(decor.picture(), "textures/stone/marble-gen.png");
        assert_eq!(decor.width(), Length::from_millimetres(600).expect("a width"));
        assert_eq!(decor.height(), Length::from_millimetres(400).expect("a height"));
        assert_eq!(decor.grain_degrees(), Degrees::from_millidegrees(90_000));
        assert_eq!(std::fs::read(store.root().join("library.json.bak")).expect("backup"), original);

        // Refusals write nothing: an existing target without replace, a hostile parameter, and a
        // Light record that cannot take a decor.
        let before = std::fs::read(store.root().join("textures/stone/marble-gen.png")).expect("picture");
        let clash = workshop
            .execute(&MaterialRequest::TextureGenerate {
                target: Some("stone/marble-gen.png".to_owned()),
                settings: settings.clone(),
                material: None,
                direction: None,
                replace: false,
                dry_run: false,
            })
            .expect_err("an existing target is refused without replace");
        assert!(clash.to_string().contains("already exists"), "{clash}");
        let mut broken = settings.clone();
        broken.repeat = 99;
        let refusal = workshop
            .execute(&MaterialRequest::TextureGenerate {
                target: Some("stone/broken.png".to_owned()),
                settings: broken,
                material: None,
                direction: None,
                replace: false,
                dry_run: false,
            })
            .expect_err("a hostile repeat is refused by name");
        assert!(refusal.to_string().contains("repeat"), "{refusal}");
        assert!(!store.root().join("textures/stone/broken.png").exists());

        let lamp = workshop
            .execute(&MaterialRequest::Create {
                id: Some(6),
                name: "Lamp".to_owned(),
                kind: MaterialKind::Light,
                group: None,
                edit: MaterialEdit::default(),
                dry_run: false,
            })
            .expect("a Light record");
        assert!(lamp.material.is_some());
        let no_decor = workshop
            .execute(&MaterialRequest::TextureGenerate {
                target: Some("stone/on-lamp.png".to_owned()),
                settings: settings.clone(),
                material: Some(6),
                direction: None,
                replace: false,
                dry_run: false,
            })
            .expect_err("a Light cannot carry a decor");
        assert!(no_decor.to_string().contains("Light"), "{no_decor}");
        assert!(!store.root().join("textures/stone/on-lamp.png").exists(), "the refused attach wrote no picture");

        // Replacing keeps the old picture beside the new one as a backup.
        let replaced = workshop
            .execute(&MaterialRequest::TextureGenerate {
                target: Some("stone/marble-gen.png".to_owned()),
                settings: {
                    let mut s = settings.clone();
                    s.seed = 12;
                    s
                },
                material: None,
                direction: None,
                replace: true,
                dry_run: false,
            })
            .expect("the replace lands");
        let backup = replaced.backup.expect("a picture backup");
        assert_eq!(std::fs::read(&backup).expect("the backup reads"), before);
        assert_ne!(std::fs::read(store.root().join("textures/stone/marble-gen.png")).expect("new"), before);
    }

    #[test]
    fn a_texture_generate_request_round_trips_through_json() {
        let request = MaterialRequest::TextureGenerate {
            target: Some("wood/oak-gen.png".to_owned()),
            settings: small_settings(crate::generator::TextureFamily::Wood),
            material: Some(5),
            direction: Some(Degrees::from_millidegrees(45_000)),
            replace: false,
            dry_run: true,
        };
        let value = serde_json::to_value(&request).expect("json");
        let back: MaterialRequest = serde_json::from_value(value).expect("parse");
        assert_eq!(back, request);
    }
}
