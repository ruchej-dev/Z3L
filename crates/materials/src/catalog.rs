//! All material libraries a workspace can draw from: the built-in standard set, its own library,
//! and any external folders a person connects.
//!
//! A material id is one number in a scene and in a catalogue record, so the catalog merges its
//! libraries into one index with stable id ranges: the workspace keeps its own `1..` numbers, the
//! embedded standard library owns `1_000_001..`, and every connected external library is assigned a
//! base (`2_000_000`, `3_000_000`, …) in `libraries.json` beside `library.json`. A connection keeps
//! its base when another library is added, so a scene that names a material keeps naming it.
//!
//! Nothing here reads a document or draws anything: [`Catalog`] is data validation and picture
//! lookup, and the shell watches its folder and swaps one validated snapshot into every tab.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::id::MaterialId;
use crate::library::{Composition, Library, ProceduralMap};
use crate::material::{Base, ComposeError, Material};
use crate::picture::Picture;
use crate::standard;
use crate::store::{LoadError, Revision, Store};
use crate::textures::TextureAsset;

/// The file beside `library.json` that lists connected external libraries.
pub const LIBRARIES_FILE: &str = "libraries.json";

/// The schema of `libraries.json` this build writes and reads.
pub const LIBRARIES_VERSION: u32 = 1;

/// The id range reserved for each connected external library.
///
/// The workspace library keeps `1..`, the standard library owns ids from one million, and each
/// external connection starts at a multiple of this stride. A base is stored with the connection, so
/// adding a library never renumbers another.
pub const LIBRARY_STRIDE: u32 = 1_000_000;

/// The first id base offered to an external connection.
pub const FIRST_EXTERNAL_BASE: u32 = 2_000_000;

/// The first id the embedded standard library owns; the workspace keeps `1..` under it.
pub const STANDARD_BASE: u32 = 1_000_000;

/// Whether `id` lies in the reserved standard-library id range.
pub const fn is_standard_id(id: MaterialId) -> bool {
    id.get() >= STANDARD_BASE && id.get() < FIRST_EXTERNAL_BASE
}

/// The most external libraries one workspace may connect.
pub const MAX_CONNECTIONS: usize = 64;

/// The display name of the embedded standard library, before a language names it.
pub const STANDARD_NAME: &str = "Standard";

/// The display name of the scene's own material records (U194).
pub const SCENE_NAME: &str = "Scene";

/// One external library connected to the workspace.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connection {
    /// The name a person reads, taken from the folder when the library was connected.
    name: String,
    /// The folder holding `library.json` and `textures/`.
    path: PathBuf,
    /// The first global id number this library's local ids are offset by.
    base: u32,
}

impl Connection {
    /// A connection with every field checked.
    pub fn new(name: impl Into<String>, path: impl Into<PathBuf>, base: u32) -> Option<Self> {
        let name = name.into();
        let path = path.into();
        if name.trim().is_empty() || path.as_os_str().is_empty() || base == 0 {
            return None;
        }
        Some(Self { name, path, base })
    }

    /// The name a person reads.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The same connection under a new display name; an empty or over-long name is refused.
    pub fn with_name(&self, name: impl Into<String>) -> Option<Self> {
        let name = name.into();
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > crate::material::MAX_GROUP_CHARS {
            return None;
        }
        let mut copy = self.clone();
        copy.name = trimmed.to_owned();
        Some(copy)
    }

    /// The folder holding `library.json` and `textures/`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The first global id number this library's local ids are offset by.
    pub const fn base(&self) -> u32 {
        self.base
    }
}

/// The written form of `libraries.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConnectionsWire {
    /// The schema of the file.
    pub(crate) version: u32,
    /// The connected external libraries, in the order a person connected them.
    #[serde(default)]
    pub(crate) libraries: Vec<Connection>,
}

/// Which library a record came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryKind {
    /// The built-in standard library compiled into the program.
    Standard,
    /// The workshop's own `library.json` beside the settings file.
    Workspace,
    /// A connected external folder.
    External {
        /// The folder holding this library.
        path: PathBuf,
    },
    /// The scene's own records, which stand in front of the libraries for that scene alone (U194).
    Scene,
}

impl LibraryKind {
    /// The stable word a report prints for where a library comes from (U178).
    pub const fn word(&self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Workspace => "workspace",
            Self::External { .. } => "external",
            Self::Scene => "scene",
        }
    }
}

/// One library of a catalog, as the material window lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryInfo {
    index: usize,
    name: String,
    kind: LibraryKind,
    base: u32,
    count: usize,
}

impl LibraryInfo {
    /// Where this library sits in [`Catalog::sources`].
    pub const fn index(&self) -> usize {
        self.index
    }

    /// The name a person reads.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The same connection under a new display name; an empty or over-long name is refused.
    pub fn with_name(&self, name: impl Into<String>) -> Option<Self> {
        let name = name.into();
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > crate::material::MAX_GROUP_CHARS {
            return None;
        }
        let mut copy = self.clone();
        copy.name = trimmed.to_owned();
        Some(copy)
    }

    /// Which kind of library this is.
    pub const fn kind(&self) -> &LibraryKind {
        &self.kind
    }

    /// The id base this library's records are offset by.
    pub const fn base(&self) -> u32 {
        self.base
    }

    /// How many records this library holds.
    pub const fn len(&self) -> usize {
        self.count
    }

    /// Whether this library holds no record.
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Whether a record of this library may be edited in the workspace.
    pub const fn editable(&self) -> bool {
        matches!(self.kind, LibraryKind::Workspace)
    }
}

/// Where one source library's pictures live.
#[derive(Clone, Debug, PartialEq)]
enum SourceStore {
    /// The pictures embedded in the binary.
    Embedded,
    /// A folder with `textures/` beside `library.json`.
    Folder(Store),
    /// No picture source: a catalog built around one in-memory library for tests.
    None,
}

/// One library inside the merged catalog.
#[derive(Clone, Debug, PartialEq)]
struct Source {
    info: LibraryInfo,
    library: Library,
    store: SourceStore,
}

/// Every material library a workspace can see, merged into one id space.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Catalog {
    sources: Vec<Source>,
    merged: Library,
    lookup: BTreeMap<MaterialId, (usize, MaterialId)>,
    connections: Vec<Connection>,
}

impl Catalog {
    /// The embedded standard library on its own, with no workspace folder behind it.
    pub fn standard() -> Result<Self, LoadError> {
        Self::open(None)
    }

    /// Opens the catalog of a workspace: the embedded standard library, the workspace's own
    /// `library.json` when `workspace` is some, and every external library its `libraries.json`
    /// connects.
    ///
    /// The first broken library refuses the whole snapshot with a sentence naming the file, so the
    /// shell keeps the records already in use instead of drawing half a catalog.
    pub fn open(workspace: Option<&Store>) -> Result<Self, LoadError> {
        let mut catalog = Self::default();
        let standard = standard::library()?;
        catalog.push_source(
            LibraryInfo {
                index: 0,
                name: STANDARD_NAME.to_owned(),
                kind: LibraryKind::Standard,
                base: 0,
                count: standard.len(),
            },
            standard,
            SourceStore::Embedded,
        )?;

        if let Some(workspace) = workspace {
            let library = workspace.read()?;
            let connections = workspace.read_connections()?;
            let workspace_index = catalog.sources.len();
            catalog.push_source(
                LibraryInfo {
                    index: workspace_index,
                    name: "Workspace".to_owned(),
                    kind: LibraryKind::Workspace,
                    base: 0,
                    count: library.len(),
                },
                library,
                SourceStore::Folder(workspace.clone()),
            )?;

            for connection in &connections {
                let store = Store::at(connection.path());
                if !store.has_library_file() {
                    return Err(LoadError::Connections {
                        path: workspace.connections_path(),
                        reason: format!(
                            "the library `{}` at {} has no {LIBRARY_FILE_INLINE}",
                            connection.name(),
                            connection.path().display()
                        ),
                    });
                }
                let library = store.read().map_err(LoadError::without_upgrade)?;
                let index = catalog.sources.len();
                catalog.push_source(
                    LibraryInfo {
                        index,
                        name: connection.name().to_owned(),
                        kind: LibraryKind::External { path: connection.path().to_path_buf() },
                        base: connection.base(),
                        count: library.len(),
                    },
                    library,
                    SourceStore::Folder(store),
                )?;
            }
            catalog.connections = connections;
        }
        Ok(catalog)
    }

    /// A catalog around one in-memory library, which is what a session built by a test has.
    pub fn from_library(library: Library) -> Self {
        let count = library.len();
        let mut catalog = Self::default();
        // The source is the workspace, so the material window may edit and add to it.
        if catalog
            .push_source(
                LibraryInfo { index: 0, name: "Workspace".to_owned(), kind: LibraryKind::Workspace, base: 0, count },
                library,
                SourceStore::None,
            )
            .is_err()
        {
            return Self::default();
        }
        catalog
    }

    /// Adds one source, renumbering external records by its base and refusing a collision.
    fn push_source(&mut self, mut info: LibraryInfo, library: Library, store: SourceStore) -> Result<(), LoadError> {
        let index = self.sources.len();
        info.index = index;
        info.count = library.len();
        let mut records = BTreeMap::new();
        for record in library.records() {
            let local = record.id();
            let global = if info.base == 0 {
                local
            } else {
                let Some(value) = info.base.checked_add(local.get()) else {
                    return Err(LoadError::Collision {
                        library: info.name.clone(),
                        other: "the u32 id range".to_owned(),
                        id: local,
                    });
                };
                MaterialId::new(value).unwrap_or(local)
            };
            if let Some((other, _)) = self.lookup.get(&global) {
                let other_kind = self.sources.get(*other).map(|source| &source.info.kind);
                // A workspace record under a standard id is an override of that record: the merged
                // library keeps the workspace copy, the list keeps it in the standard library, and
                // Reset removes the override to bring the embedded record back.
                let override_standard =
                    info.kind == LibraryKind::Workspace && matches!(other_kind, Some(LibraryKind::Standard));
                if !override_standard {
                    let other_name = self
                        .sources
                        .get(*other)
                        .map_or("another library".to_owned(), |source| source.info.name.clone());
                    return Err(LoadError::Collision { library: info.name.clone(), other: other_name, id: global });
                }
            } else {
                if info.kind == LibraryKind::Workspace && is_standard_id(global) {
                    return Err(LoadError::Collision {
                        library: info.name.clone(),
                        other: "the reserved standard id range".to_owned(),
                        id: global,
                    });
                }
                self.lookup.insert(global, (index, local));
            }
            records.insert(global, record.renumbered(global));
        }
        self.sources.push(Source { info, library, store });
        // Rebuild the merged library from every record, its order by global id.
        let mut merged = BTreeMap::new();
        for source in &self.sources {
            for record in source.library.records() {
                let global =
                    if source.info.base == 0 { record.id() } else { info_of_global(source.info.base, record.id()) };
                merged.insert(global, record.renumbered(global));
            }
        }
        self.merged = Library::from_map(merged);
        Ok(())
    }

    /// The same catalog with scene-local `records` standing in front of every library (U194).
    ///
    /// An override replaces the record with the same global id wherever it came from, and an id the
    /// catalog does not hold is added beside the workspace's own. The override's decor is read from
    /// the workshop folder, the folder every library path is relative to. Nothing on disk is written.
    pub fn with_overrides(&self, records: &Library) -> Self {
        let mut catalog = self.clone();
        let store = catalog
            .sources
            .iter()
            .find(|source| source.info.kind == LibraryKind::Workspace)
            .map(|source| source.store.clone())
            .unwrap_or(SourceStore::None);
        let index = catalog.sources.len();
        catalog.sources.push(Source {
            info: LibraryInfo {
                index,
                name: SCENE_NAME.to_owned(),
                kind: LibraryKind::Scene,
                base: 0,
                count: records.len(),
            },
            library: records.clone(),
            store,
        });
        let mut merged: BTreeMap<MaterialId, Material> =
            catalog.merged.records().map(|record| (record.id(), record.clone())).collect();
        for record in records.records() {
            let id = record.id();
            merged.insert(id, record.clone());
            catalog.lookup.insert(id, (index, id));
        }
        catalog.merged = Library::from_map(merged);
        catalog
    }

    /// The record `id` names, or `None` when the catalog holds no such material.
    pub fn get(&self, id: MaterialId) -> Option<&Material> {
        self.merged.get(id)
    }

    /// Every record of the catalog, in the order the global ids sort.
    pub fn records(&self) -> impl Iterator<Item = &Material> {
        self.merged.records()
    }

    /// How many records the catalog holds.
    pub fn len(&self) -> usize {
        self.merged.len()
    }

    /// Whether the catalog holds no record at all.
    pub fn is_empty(&self) -> bool {
        self.merged.is_empty()
    }

    /// The folders the source at `index` lists, each a path of `/`-separated names.
    pub fn folders_of(&self, index: usize) -> &[String] {
        self.sources.get(index).map_or(&[], |source| source.library.folders())
    }

    /// Resolves a base record and an optional finish record of the catalog (ADR 0243).
    pub fn compose(&self, base: MaterialId, finish: Option<MaterialId>) -> Result<Composition<'_>, ComposeError> {
        self.merged.compose(base, finish)
    }

    /// The next id a record added to the workspace library may take.
    ///
    /// It is past the workspace's own largest id and never into a number another library claims.
    pub fn next_id(&self) -> Option<MaterialId> {
        let mut value = self
            .sources
            .iter()
            .find(|source| source.info.kind == LibraryKind::Workspace)
            .and_then(|workspace| {
                workspace.library.records().map(|record| record.id().get()).filter(|id| *id < STANDARD_BASE).max()
            })
            .unwrap_or(0);
        for _ in 0..=self.sources.len().saturating_add(1) {
            value = value.checked_add(1)?;
            if value >= STANDARD_BASE {
                return None;
            }
            let candidate = MaterialId::new(value)?;
            if !self.lookup.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        // A workspace that somehow filled a long run of taken ids falls through to the same search
        // past every claimed number, still bounded by the registry's own count.
        for _ in 0..=self.lookup.len() {
            value = value.checked_add(1)?;
            let candidate = MaterialId::new(value)?;
            if !self.lookup.contains_key(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    /// The workspace's own library, without the standard or external sources.
    /// The workspace's saved procedural relief maps (U205).
    pub fn procedural(&self) -> &[ProceduralMap] {
        self.workspace_library().map_or(&[], Library::procedural)
    }

    /// One saved workspace procedural map by name, if present (U205).
    pub fn procedural_named(&self, name: &str) -> Option<&crate::Emboss> {
        self.workspace_library().and_then(|library| library.procedural_named(name))
    }

    pub fn workspace_library(&self) -> Option<&Library> {
        self.sources.iter().find(|source| source.info.kind == LibraryKind::Workspace).map(|source| &source.library)
    }

    /// Whether `id` belongs to the workspace and may be edited there.
    ///
    /// A workspace record is editable; a standard record is editable in a workspace because saving
    /// it writes an override under the standard id and Reset removes that override. An external
    /// library's record stays read-only. An id no library holds yet is editable when the catalog has
    /// a workspace: that is the number a new record takes and the number a deleted record leaves
    /// behind, which the window offers to fill again (ADR 0251).
    pub fn is_editable(&self, id: MaterialId) -> bool {
        match self.lookup.get(&id) {
            Some((index, _)) => self.sources.get(*index).is_some_and(|source| {
                source.info.kind == LibraryKind::Workspace
                    || (source.info.kind == LibraryKind::Standard && self.has_workspace())
            }),
            None => true,
        }
    }

    /// Whether the catalog has a workspace source that can hold an override or a new record.
    fn has_workspace(&self) -> bool {
        self.sources.iter().any(|source| source.info.kind == LibraryKind::Workspace)
    }

    /// The workspace store, when the catalog has a folder-backed workspace library.
    fn workspace_store(&self) -> Option<&Store> {
        self.sources.iter().find_map(|source| match &source.info.kind {
            LibraryKind::Workspace => match &source.store {
                SourceStore::Folder(store) => Some(store),
                _ => None,
            },
            _ => None,
        })
    }

    /// Whether `id` is a standard record replaced by a workspace override.
    pub fn overridden(&self, id: MaterialId) -> bool {
        let Some(info) = self.source_of(id) else {
            return false;
        };
        info.kind == LibraryKind::Standard && self.workspace_library().is_some_and(|library| library.get(id).is_some())
    }

    /// The embedded standard record `id` names, before any workspace override.
    pub fn standard_record(&self, id: MaterialId) -> Option<&Material> {
        self.sources
            .iter()
            .find(|source| source.info.kind == LibraryKind::Standard)
            .and_then(|source| source.library.get(id))
    }

    /// Whether `id` is a record of the embedded standard library.
    pub fn is_standard(&self, id: MaterialId) -> bool {
        self.source_of(id).is_some_and(|info| info.kind == LibraryKind::Standard)
    }

    /// Every library the catalog holds, in the order the window lists them.
    pub fn sources(&self) -> impl Iterator<Item = &LibraryInfo> {
        self.sources.iter().map(|source| &source.info)
    }

    /// The records of one source library, under the global ids the catalog uses.
    pub fn records_of(&self, source: usize) -> impl Iterator<Item = &Material> {
        self.merged
            .records()
            .filter(move |record| self.lookup.get(&record.id()).is_some_and(|(index, _)| *index == source))
    }

    /// The source library `id` belongs to.
    pub fn source_of(&self, id: MaterialId) -> Option<&LibraryInfo> {
        let index = self.lookup.get(&id)?.0;
        self.sources.get(index).map(|source| &source.info)
    }

    /// The connected external libraries, in the order they were connected.
    pub fn connections(&self) -> &[Connection] {
        &self.connections
    }

    /// The next free base for a newly connected library: past every connected base by one stride.
    pub fn next_connection_base(&self) -> Option<u32> {
        next_connection_base(&self.connections)
    }

    /// The picture a record's decor names, decoded from the library the record came from.
    ///
    /// A record that is not in the catalog yet (a draft being edited) reads from the workspace
    /// folder's pictures, because its decor path was just copied there.
    pub fn picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        let Some(Base { .. }) = material.base() else {
            return Ok(None);
        };
        let Some(decor) = material.base().and_then(Base::decor) else {
            return Ok(None);
        };
        let name = decor.picture();
        if self.is_standard(material.id())
            && let Some(store) = self.workspace_store()
            && store.root().join(name).is_file()
        {
            return store.picture(material);
        }
        match self.source_store(material.id()) {
            Some((SourceStore::Embedded, _)) => standard::picture(material, name),
            Some((SourceStore::Folder(store), _)) => store.picture(material),
            _ => self.workspace_picture(material, name, false),
        }
    }

    /// The normal-map picture a record's base names, decoded from its own library.
    pub fn normal_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        let Some(normal) = material.base().and_then(Base::normal_map) else {
            return Ok(None);
        };
        let name = normal.picture();
        if self.is_standard(material.id())
            && let Some(store) = self.workspace_store()
            && store.root().join(name).is_file()
        {
            return store.normal_picture(material);
        }
        match self.source_store(material.id()) {
            Some((SourceStore::Embedded, _)) => standard::normal_picture(material, name),
            Some((SourceStore::Folder(store), _)) => store.normal_picture(material),
            _ => self.workspace_picture(material, name, true),
        }
    }

    /// The emission mask picture a Light record names, decoded from the library the record came from
    /// (Y18).
    pub fn mask_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        let Some(mask) = material.light_block().and_then(crate::Light::mask) else {
            return Ok(None);
        };
        if self.is_standard(material.id())
            && let Some(store) = self.workspace_store()
            && store.root().join(mask).is_file()
        {
            return store.mask_picture(material);
        }
        match self.source_store(material.id()) {
            Some((SourceStore::Embedded, _)) => standard::mask_picture(material, mask),
            Some((SourceStore::Folder(store), _)) => store.mask_picture(material),
            _ => self.workspace_mask_picture(material, mask),
        }
    }

    /// Reads a Light's mask picture from the workspace folder for a record the merged index does
    /// not hold yet.
    fn workspace_mask_picture(&self, material: &Material, name: &str) -> Result<Option<Picture>, LoadError> {
        let Some(source) = self.sources.iter().find(|source| source.info.kind == LibraryKind::Workspace) else {
            return Ok(None);
        };
        let SourceStore::Folder(store) = &source.store else {
            return Ok(None);
        };
        let picture = store.root().join(name);
        let decoded = Picture::read(&picture).map_err(|error| LoadError::Picture {
            path: store.library_path(),
            material: material.id(),
            picture,
            reason: error.to_string(),
        })?;
        Ok(Some(decoded))
    }

    /// Every texture asset the catalog's libraries hold, in source and path order (U202).
    ///
    /// Each source contributes its own pictures — the embedded standard set, the workspace's
    /// `textures/` folder and every connected external library's — whether or not a record names
    /// them yet, each with the links that name it and the slot each link is in.
    pub fn texture_assets(&self) -> Vec<TextureAsset> {
        let records: Vec<(&Material, &str)> = self
            .sources
            .iter()
            .flat_map(|source| source.library.records().map(move |record| (record, source.info.name())))
            .collect();
        let mut assets = Vec::new();
        for source in &self.sources {
            if matches!(source.info.kind, LibraryKind::Scene) {
                continue;
            }
            let paths: Vec<String> = match &source.store {
                SourceStore::Embedded => standard::texture_names().map(str::to_owned).collect(),
                SourceStore::Folder(store) => store.texture_files(),
                SourceStore::None => Vec::new(),
            };
            for path in paths {
                let links = crate::textures::links_of(records.iter().copied(), &path);
                assets.push(TextureAsset::new(&path, &source.info, links));
            }
        }
        assets.sort_by(|a, b| (a.source(), a.path()).cmp(&(b.source(), b.path())));
        assets
    }

    /// The picture a texture asset holds, decoded from the library that owns it (U202).
    pub fn texture_picture(&self, source: usize, path: &str) -> Result<Option<Picture>, LoadError> {
        let Some(entry) = self.sources.get(source) else {
            return Ok(None);
        };
        match &entry.store {
            SourceStore::Embedded => standard::texture_picture(path).map(Some),
            SourceStore::Folder(store) => store.texture_picture(path).map(Some),
            SourceStore::None => Ok(None),
        }
    }

    /// Looks a record up in its source, keeping the local record for the file's own refusal.
    fn source_store(&self, id: MaterialId) -> Option<(&SourceStore, MaterialId)> {
        let (index, local) = self.lookup.get(&id)?;
        let source = self.sources.get(*index)?;
        Some((&source.store, *local))
    }

    /// Reads the picture from the workspace folder for a record the merged index does not hold yet.
    fn workspace_picture(&self, material: &Material, name: &str, normal: bool) -> Result<Option<Picture>, LoadError> {
        let Some(source) = self.sources.iter().find(|source| source.info.kind == LibraryKind::Workspace) else {
            return Ok(None);
        };
        let SourceStore::Folder(store) = &source.store else {
            return Ok(None);
        };
        let picture = store.root().join(name);
        let decoded = Picture::read(&picture).map_err(|error| LoadError::Picture {
            path: store.library_path(),
            material: material.id(),
            picture,
            reason: error.to_string(),
        })?;
        let _ = normal;
        Ok(Some(decoded))
    }

    /// The stamp of everything the catalog reads: the workspace library, its pictures, the
    /// connections file and every connected library and its pictures.
    ///
    /// Two reads of an untouched workspace answer the same number; connecting a library, replacing a
    /// picture or editing a JSON file answers another, which is what the watcher polls.
    pub fn revision(workspace: Option<&Store>) -> Result<Revision, LoadError> {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        if let Some(workspace) = workspace {
            workspace.revision()?.get().hash(&mut hasher);
            let connections = workspace.read_connections()?;
            for connection in &connections {
                connection.name().hash(&mut hasher);
                connection.path().hash(&mut hasher);
                connection.base().hash(&mut hasher);
                Store::at(connection.path()).revision()?.get().hash(&mut hasher);
            }
        }
        Ok(Revision::from_hash(hasher.finish()))
    }
}

/// The global id a local id takes under `base`.
fn info_of_global(base: u32, local: MaterialId) -> MaterialId {
    base.checked_add(local.get()).and_then(MaterialId::new).unwrap_or(local)
}

const LIBRARY_FILE_INLINE: &str = "library.json";

/// Where a frame asks for the decor and normal-map pictures of a record.
///
/// A [`Catalog`] resolves each record to the library it came from, and a bare [`Store`] serves one
/// folder; the scene builder and the 3D preview read one trait, so neither knows which kind of
/// library it is looking at.
pub trait PictureSource {
    /// The decor picture a record names, or `None` when it has no decor.
    fn picture(&self, material: &Material) -> Result<Option<Picture>, LoadError>;

    /// The normal-map picture a record's base names, or `None` when it has none.
    fn normal_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError>;

    /// The emission mask picture a Light record names, or `None` when it names none (Y18).
    fn mask_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError>;
}

impl PictureSource for Store {
    fn picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        Store::picture(self, material)
    }

    fn normal_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        Store::normal_picture(self, material)
    }

    fn mask_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        Store::mask_picture(self, material)
    }
}

impl PictureSource for Catalog {
    fn picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        Catalog::picture(self, material)
    }

    fn normal_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        Catalog::normal_picture(self, material)
    }

    fn mask_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        Catalog::mask_picture(self, material)
    }
}

impl From<std::sync::Arc<Catalog>> for Catalog {
    fn from(value: std::sync::Arc<Catalog>) -> Self {
        (*value).clone()
    }
}

/// The next free id base for a connection list, past every connected base by one stride.
pub fn next_connection_base(connections: &[Connection]) -> Option<u32> {
    let last = connections.iter().map(Connection::base).max().unwrap_or(FIRST_EXTERNAL_BASE - LIBRARY_STRIDE);
    last.checked_add(LIBRARY_STRIDE).filter(|base| *base > 0)
}

impl From<Library> for Catalog {
    fn from(library: Library) -> Self {
        Self::from_library(library)
    }
}

impl From<&Library> for Catalog {
    fn from(library: &Library) -> Self {
        Self::from_library(library.clone())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::material::{Base, Decor, Turns};
    use units::Length;

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn board(value: u32, name: &str) -> Material {
        let base = Base::matte([0.5, 0.4, 0.3]).expect("a board");
        Material::of_base(id(value), name, base).expect("a record")
    }

    #[test]
    fn the_standard_library_is_embedded_with_every_requested_group_and_procedural_roughness() {
        let library = standard::library().expect("the embedded standard library validates");
        assert!(library.len() >= 40, "the standard set holds the whole requested catalogue: {}", library.len());
        for needle in [
            "Gold",
            "Silver",
            "Aluminium",
            "Nickel",
            "Bronze",
            "Brass",
            "Black metal",
            "Glass clear",
            "Glass frosted",
            "Mirror",
            "Glass brown tinted",
            "Glass yellow tinted",
            "RAL",
            "Pine",
            "Oak",
            "Ash",
            "Mahogany",
            "Plastic",
            "Laminate",
            "Paint",
            "Wallpaper",
            "Ceiling",
        ] {
            assert!(
                library.records().any(|record| record.name().contains(needle)),
                "the standard set names `{needle}`"
            );
        }
        let bases: Vec<&Material> = library.records().filter(|record| record.base().is_some()).collect();
        assert_eq!(bases.len(), 52, "every standard base is present");
        for record in bases {
            let base = record.base().expect("a base");
            assert!(
                base.roughness_noise().is_some(),
                "the standard material `{}` carries procedural roughness",
                record.name()
            );
        }
        assert!(
            library
                .records()
                .filter(|record| record.base().is_some() && record.base().is_some_and(|base| base.decor().is_some()))
                .all(|record| {
                    let decor = record.base().and_then(Base::decor).expect("a decor");
                    standard::picture(record, decor.picture()).is_ok()
                }),
            "every embedded decor decodes"
        );
    }

    #[test]
    fn a_catalog_merges_the_standard_the_workspace_and_an_external_library_without_renumbering_the_workspace() {
        let workspace = Store::at(testkit::scratch_dir("catalog-merge-workspace"));
        let own = Library::new([board(1, "My oak")]).expect("one record");
        workspace.write(&own).expect("write");

        let external = testkit::scratch_dir("catalog-merge-external");
        let external_store = Store::at(&external);
        std::fs::create_dir_all(external_store.textures()).expect("textures folder");
        write_png(&external_store.textures().join("oak.png"), [10, 20, 30, 255]);
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = Base::new([0.6, 0.45, 0.25], Some(decor), 0.6, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        let ext_record = Material::of_base(id(1), "External oak", base).expect("a record");
        external_store.write(&Library::new([ext_record]).expect("one record")).expect("write");
        let connection = Connection::new("External", &external, FIRST_EXTERNAL_BASE).expect("a connection");
        workspace.write_connections(&[connection]).expect("connections");

        let catalog = Catalog::open(Some(&workspace)).expect("the catalog opens");
        assert_eq!(catalog.get(id(1)).map(Material::name), Some("My oak"), "the workspace keeps its id");
        assert!(catalog.get(id(1_000_001)).is_some(), "the standard library owns its reserved range");
        assert_eq!(
            catalog.get(id(FIRST_EXTERNAL_BASE + 1)).map(Material::name),
            Some("External oak"),
            "an external library is offset by its base"
        );
        assert!(catalog.get(id(1_000_001)).is_some_and(|record| catalog.is_editable(record.id())));
        assert!(catalog.is_editable(id(1)));
        assert!(!Catalog::standard().expect("the standard set alone").is_editable(id(1_000_001)));
        assert_eq!(
            catalog
                .picture(catalog.get(id(FIRST_EXTERNAL_BASE + 1)).expect("the record"))
                .expect("the picture reads")
                .expect("a decor")
                .texel(0, 0),
            Some([10, 20, 30, 255])
        );
    }

    #[test]
    fn a_workspace_override_replaces_a_standard_record_and_removing_it_restores_the_embedded_one() {
        let workspace = Store::at(testkit::scratch_dir("catalog-standard-override"));
        let standard = standard::library().expect("the embedded standard library");
        let oak = standard
            .records()
            .find(|record| record.base().and_then(Base::decor).is_some())
            .cloned()
            .expect("a standard record with a decor");
        let record_id = oak.id();
        let base = oak.base().expect("a base").clone().with_roughness(0.1).expect("a roughness");
        let override_record = Material::new(record_id, oak.name(), Some(base), oak.coat().copied())
            .expect("the override")
            .with_group("Wood")
            .expect("group");
        workspace.write(&Library::new([override_record.clone()]).expect("one record")).expect("write the override");

        let catalog = Catalog::open(Some(&workspace)).expect("the override opens");
        assert!(catalog.overridden(record_id), "the workspace holds an override of a standard id");
        assert_eq!(catalog.get(record_id), Some(&override_record), "the merged record is the override");
        assert_eq!(catalog.standard_record(record_id), Some(&oak), "the embedded record stays available for Reset");
        assert!(catalog.is_editable(record_id), "a standard record can be edited in a workspace");
        assert_eq!(
            catalog
                .picture(catalog.get(record_id).expect("the override"))
                .expect("the picture resolves")
                .expect("a decor")
                .width(),
            standard::picture(&oak, oak.base().and_then(Base::decor).expect("decor").picture())
                .expect("the embedded picture")
                .expect("a decor")
                .width(),
            "an override that keeps the embedded decor reads the embedded picture"
        );
        let standard_index = catalog
            .sources()
            .find(|info| matches!(info.kind(), LibraryKind::Standard))
            .expect("the standard source")
            .index();
        assert!(
            catalog.records_of(standard_index).any(|record| record.id() == record_id),
            "the overridden record stays listed in the standard library"
        );
        assert_eq!(
            catalog.next_id(),
            Some(id(1)),
            "an override never pushes the next workspace id into the standard range"
        );

        workspace.write(&Library::default()).expect("remove the override");
        let reset = Catalog::open(Some(&workspace)).expect("the catalog opens again");
        assert!(!reset.overridden(record_id), "no override is left");
        assert_eq!(reset.get(record_id), Some(&oak), "the embedded record returns");
    }

    #[test]
    fn a_workspace_record_under_an_unknown_standard_id_is_refused() {
        let workspace = Store::at(testkit::scratch_dir("catalog-standard-unknown"));
        workspace.write(&Library::new([board(1_000_999, "Not standard")]).expect("one record")).expect("write");
        let error = Catalog::open(Some(&workspace)).expect_err("an unknown reserved id is a collision");
        assert!(error.to_string().contains("1000999"), "{error}");
    }

    #[test]
    fn two_libraries_claiming_one_id_are_refused_by_name() {
        let workspace = Store::at(testkit::scratch_dir("catalog-collision-workspace"));
        workspace.write(&Library::new([board(2_000_001, "Mine")]).expect("one record")).expect("write");
        let external = testkit::scratch_dir("catalog-collision-external");
        let external_store = Store::at(&external);
        external_store.write(&Library::new([board(1, "Theirs")]).expect("one record")).expect("write");
        let connection = Connection::new("Collider", &external, FIRST_EXTERNAL_BASE).expect("a connection");
        workspace.write_connections(&[connection]).expect("connections");
        let error = Catalog::open(Some(&workspace)).expect_err("one id twice");
        let text = error.to_string();
        assert!(text.contains("Collider") && text.contains("2000001"), "{text}");
    }

    #[test]
    fn connections_round_trip_and_refuse_a_duplicate_or_unusable_entry() {
        let workspace = Store::at(testkit::scratch_dir("catalog-connections"));
        assert_eq!(workspace.read_connections().expect("no file is empty"), Vec::new());
        let connection = Connection::new("Woods", "/tmp/woods", FIRST_EXTERNAL_BASE).expect("a connection");
        workspace.write_connections(std::slice::from_ref(&connection)).expect("write");
        assert_eq!(workspace.read_connections().expect("read"), vec![connection]);
        let base = Catalog::open(Some(&workspace)).err();
        assert!(base.is_some(), "a connection to a folder without library.json is refused by name");
        std::fs::write(
            workspace.connections_path(),
            r#"{"version":1,"libraries":[{"name":"A","path":"/tmp/a","base":0}]}"#,
        )
        .expect("write");
        let error = workspace.read_connections().expect_err("base 0");
        assert!(error.to_string().contains("base 0"), "{error}");
        std::fs::write(
            workspace.connections_path(),
            r#"{"version":1,"libraries":[{"name":"A","path":"/tmp/a","base":2000000},{"name":"B","path":"/tmp/b","base":2000000}]}"#,
        )
        .expect("write");
        assert!(workspace.read_connections().expect_err("one base twice").to_string().contains("id base"));
    }

    #[test]
    fn a_scene_override_stands_in_front_of_the_workshop_record_and_writes_nothing() {
        let workspace = Store::at(testkit::scratch_dir("catalog-overrides"));
        let original = board(1, "Workshop oak");
        workspace.write(&Library::new([original.clone()]).expect("one record")).expect("write");
        let before = std::fs::read(workspace.library_path()).expect("the file reads");
        let catalog = Catalog::open(Some(&workspace)).expect("opens");

        let overridden = Material::of_base(
            id(1),
            "Scene oak",
            Base::matte([0.5, 0.4, 0.3]).expect("a board").with_roughness(0.25).expect("a roughness"),
        )
        .expect("a record");
        let with_scene = catalog.with_overrides(&Library::new([overridden]).expect("one record"));
        let row = with_scene.get(id(1)).expect("the record is there");
        assert_eq!(row.name(), "Scene oak");
        assert_eq!(row.base().map(Base::roughness), Some(0.25));
        let info = with_scene.source_of(id(1)).expect("the record has a source");
        assert_eq!(info.kind().word(), "scene");
        assert!(!info.editable(), "a scene override is not edited in the workshop library");
        assert_eq!(with_scene.records().count(), catalog.records().count(), "no record is duplicated");
        assert_eq!(std::fs::read(workspace.library_path()).expect("the file reads"), before, "nothing was written");
        assert_eq!(catalog.get(id(1)).map(Material::name), Some("Workshop oak"), "the read catalog is unchanged");
    }

    #[test]
    fn a_new_workspace_id_is_past_the_workspace_and_never_into_another_library() {
        let workspace = Store::at(testkit::scratch_dir("catalog-next-id"));
        workspace.write(&Library::new([board(1, "One")]).expect("one record")).expect("write");
        let catalog = Catalog::open(Some(&workspace)).expect("opens");
        assert_eq!(catalog.next_id(), Some(id(2)));
        let plain = Catalog::from(Library::new([board(4, "Four")]).expect("one record"));
        assert_eq!(plain.next_id(), Some(id(5)));
    }

    #[test]
    fn a_roughness_noise_is_validated_against_its_ranges() {
        let base = Base::matte([0.5, 0.4, 0.3]).expect("a board");
        assert!(
            base.clone()
                .with_roughness_noise(crate::RoughnessPattern::Fine, 1.5, Length::from_millimetres(2).expect("scale"))
                .is_err()
        );
        assert!(base.clone().with_roughness_noise(crate::RoughnessPattern::Fine, 0.2, Length::ZERO).is_err());
        assert!(
            base.with_roughness_noise(crate::RoughnessPattern::Grain, 0.2, Length::from_millimetres(4).expect("scale"))
                .is_ok()
        );
    }

    fn write_png(path: &Path, texel: [u8; 4]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("folder");
        }
        let file = std::fs::File::create(path).expect("file");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("header");
        writer.write_image_data(&texel).expect("texel");
    }
}
