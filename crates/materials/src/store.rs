//! The library's folder: one file, its pictures, and the atomic write that keeps both whole.
//!
//! The folder is the workshop's settings folder, so `library.json` and `textures/` sit beside
//! `settings.json` and a shop moves one folder to carry its whole workspace. The library file itself
//! is portable: a record names its picture by a relative path, so a folder copied to another machine
//! arrives with the same materials.
//!
//! Reading is one value or one refusal naming the record and the file; writing is a temporary
//! sibling that is flushed, synced and renamed over the target, so a crash during a save cannot
//! leave a half-written library behind. A missing file is an empty library and not a failure: a
//! workspace that has never named a material keeps the shell's placeholder tones.
//!
//! [`Revision`] is the cheap half, as in the nomenclature directory: one stat of the file and one of
//! each picture, so a window can poll a folder a person edits by hand without reading it.

use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File};
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::catalog::{Connection, ConnectionsWire, LIBRARIES_FILE, LIBRARIES_VERSION, MAX_CONNECTIONS};
use crate::id::MaterialId;
use crate::library::Library;
use crate::material::{Base, Material};
use crate::picture::{Picture, PictureError};
use crate::wire::{
    LIBRARY_VERSION, LibraryWire, parse_library_for_upgrade, parse_library_text, probe_version, upgradable,
};

/// The library's file inside the workshop's settings folder.
pub const LIBRARY_FILE: &str = "library.json";

/// The folder of decor pictures beside the library, which its records name relatively.
pub const TEXTURES_DIR: &str = "textures";

/// Why a library could not be read.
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
    /// The library file is not the JSON this build reads.
    #[error("{path} is not a material library this build reads: {reason}")]
    Parse {
        /// The file that was read.
        path: PathBuf,
        /// What the parser said.
        reason: String,
    },
    /// The file declares a schema this build does not read.
    #[error("{}", describe_version(path, *found, *expected, backup.as_deref()))]
    Version {
        /// The file that was read.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The version this build writes.
        expected: u32,
        /// Where an explicit upgrade of an older workshop library keeps the old bytes, when this
        /// build can upgrade it; an external folder's file is refused without an offer (ADR 0306).
        backup: Option<PathBuf>,
    },
    /// One record of the file breaks a rule.
    #[error("{path}{}: {reason}", .material.map(|id| format!(", {}", id)).unwrap_or_default())]
    Record {
        /// The file that was read.
        path: PathBuf,
        /// The record the refusal is about, when one record is to blame.
        material: Option<MaterialId>,
        /// What is wrong with it.
        reason: String,
    },
    /// A decor names a picture that is not there, or one this build cannot read.
    #[error("{path}: material {material} names the picture {picture}: {reason}")]
    Picture {
        /// The file that was read.
        path: PathBuf,
        /// The record whose decor named the picture.
        material: MaterialId,
        /// The picture, resolved against the library's folder.
        picture: PathBuf,
        /// What is wrong with the picture.
        reason: String,
    },
    /// A texture file is not a picture this build reads.
    #[error("the texture {path} is not a picture this build reads: {reason}")]
    Texture {
        /// The texture file that was read.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// The connected-libraries file is not one this build reads.
    #[error("{path} is not a material connections file this build reads: {reason}")]
    Connections {
        /// The file that was read.
        path: PathBuf,
        /// What is wrong with it.
        reason: String,
    },
    /// Two libraries of the catalog claim one global material id.
    #[error("material {id} is claimed by both `{other}` and `{library}`")]
    Collision {
        /// The library being merged when the collision was found.
        library: String,
        /// The library that already claimed the id.
        other: String,
        /// The id both libraries claim.
        id: MaterialId,
    },
}

/// Why a library could not be written.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    /// The file could not be written.
    #[error("cannot write {path}: {reason}")]
    Write {
        /// The file that could not be written.
        path: PathBuf,
        /// The reason the operating system gave.
        reason: String,
    },
    /// The file could not be read before a backup of it was written.
    #[error("cannot read {path}: {reason}")]
    Read {
        /// The file that could not be read.
        path: PathBuf,
        /// The reason the operating system gave.
        reason: String,
    },
    /// Every backup name beside the library is taken.
    #[error("{path} already has the most backups this build writes beside it; tidy them before editing")]
    BackupFull {
        /// The library file whose backups are all taken.
        path: PathBuf,
    },
}

/// What an edit of the workshop library did: the file written and the old bytes kept beside it (U194).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    /// The library file rewritten.
    pub library: PathBuf,
    /// The sibling the old file's bytes were kept in, or `None` when there was no file before.
    pub backup: Option<PathBuf>,
}

/// What an explicit upgrade of a workshop material library did (ADR 0306).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upgraded {
    /// The library file rewritten in the schema this build reads.
    pub library: PathBuf,
    /// The sibling the old file's bytes were kept in.
    pub backup: PathBuf,
    /// The schema the file declared before.
    pub from: u32,
    /// The schema this build writes.
    pub to: u32,
    /// How many records the upgraded file keeps.
    pub records: usize,
}

/// Why an explicit upgrade of a workshop library wrote nothing.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UpgradeError {
    /// The library could not be read, or its records do not validate.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// The upgraded file could not be written.
    #[error(transparent)]
    Save(#[from] SaveError),
    /// The file is not there, so there is nothing to upgrade.
    #[error("{path} is not there, so there is no workshop library to upgrade")]
    Missing {
        /// The library file the store looked for.
        path: PathBuf,
    },
    /// The file already declares the schema this build reads.
    #[error("{path} already declares schema {version}; nothing was written")]
    Current {
        /// The library file.
        path: PathBuf,
        /// The schema the file declares.
        version: u32,
    },
    /// The file declares a schema newer than this build reads: a newer file is never downgraded.
    #[error(
        "{path} declares schema {found}, newer than {expected}; this build never downgrades a newer file, so \
         nothing was written"
    )]
    Newer {
        /// The library file.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The version this build writes.
        expected: u32,
    },
    /// The file declares an older schema whose layout this build no longer reads.
    #[error(
        "{path} declares schema {found}; this build has no conversion from it to schema {expected}, so \
         nothing was written"
    )]
    Unsupported {
        /// The library file.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
        /// The version this build writes.
        expected: u32,
    },
    /// Too many backups of the older schema already stand beside the library.
    #[error("{path} already has the most backups of schema {found} this build writes; tidy them before upgrading")]
    BackupFull {
        /// The library file.
        path: PathBuf,
        /// The version the file declares.
        found: u32,
    },
}

/// How many backups of one older schema the upgrade keeps beside one library before it refuses
/// to add another.
pub const MAX_BACKUP_COPIES: u32 = 99;

/// The sibling a backup of schema `found` takes, trying `library.json.v<found>.bak`, then
/// `library.json.v<found>.2.bak` and so on until a name is free: an upgrade never overwrites an
/// earlier backup (ADR 0306).
pub(crate) fn free_backup_path(library: &Path, found: u32) -> Option<PathBuf> {
    for copy in 1..=MAX_BACKUP_COPIES {
        let name = if copy == 1 {
            format!("{LIBRARY_FILE}.v{found}.bak")
        } else {
            format!("{LIBRARY_FILE}.v{found}.{copy}.bak")
        };
        let candidate = library.with_file_name(name);
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

/// The sibling an edit of the library keeps the previous bytes in: `library.json.bak`, then
/// `library.json.2.bak` and so on, so an earlier backup is never overwritten (U194).
pub(crate) fn free_edit_backup_path(library: &Path) -> Option<PathBuf> {
    for copy in 1..=MAX_BACKUP_COPIES {
        let name = if copy == 1 { format!("{LIBRARY_FILE}.bak") } else { format!("{LIBRARY_FILE}.{copy}.bak") };
        let candidate = library.with_file_name(name);
        if !candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

/// The sentence a file of another schema is refused with: the path, both schemas and, when the
/// workshop's own library can be upgraded, the backup sibling the old file would be kept as.
fn describe_version(path: &Path, found: u32, expected: u32, backup: Option<&Path>) -> String {
    let base = format!("{} declares schema {found}; this build reads {expected}", path.display());
    match backup {
        Some(backup) => format!(
            "{base}. Upgrade it explicitly to keep its records: the old file is kept as {} and the current \
             schema is written in its place",
            backup.display()
        ),
        None => base,
    }
}

impl LoadError {
    /// The same refusal with no upgrade offer: a connected external library is its owner's file,
    /// and this build never offers to rewrite it (ADR 0306).
    pub fn without_upgrade(self) -> Self {
        match self {
            Self::Version { path, found, expected, .. } => Self::Version { path, found, expected, backup: None },
            other => other,
        }
    }
}

/// Why a picture a person chose could not be moved into the library's folder.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    /// The chosen file is not a PNG this build reads, so no record could name it.
    #[error(transparent)]
    Picture(#[from] PictureError),
    /// The file could not be copied into the textures folder.
    #[error(transparent)]
    Write(#[from] SaveError),
    /// The chosen file's own name is not a text path the library's file could carry.
    #[error("the picture {path} has a name this build cannot write into the library")]
    Name {
        /// The file the person chose.
        path: PathBuf,
    },
    /// The folder holds a picture of every number this one name can take.
    #[error("the textures folder already holds {MAX_PICTURE_COPIES} pictures named `{name}`")]
    Full {
        /// The name the copies were made under.
        name: String,
    },
}

/// How many copies of one picture's name a single import is willing to make before it gives up.
///
/// Picking the same scan twice makes `oak.png` and `oak-2.png`, which is what a person expects; a
/// folder with ninety-nine of them is a folder to tidy, not a loop to keep opening files in.
pub const MAX_PICTURE_COPIES: u32 = 99;

/// A stamp of the library's folder: the file and every picture its records name.
///
/// Two reads of one untouched folder answer the same number, and replacing one scan answers another,
/// which is what the shell polls for (`crate::Store::revision`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Revision(u64);

impl Revision {
    /// A revision from an already computed hash, for the catalog's combined stamp.
    pub(crate) const fn from_hash(hash: u64) -> Self {
        Self(hash)
    }

    /// The number itself, for a log line or a test that prints it.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// The folder a workshop's material library lives in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    /// The store in `root`, the folder that also holds the settings file.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The folder this store reads and writes.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The library's file.
    pub fn library_path(&self) -> PathBuf {
        self.root.join(LIBRARY_FILE)
    }

    /// The folder the decor pictures live in.
    pub fn textures(&self) -> PathBuf {
        self.root.join(TEXTURES_DIR)
    }

    /// The connected-libraries file beside the workspace library.
    pub fn connections_path(&self) -> PathBuf {
        self.root.join(LIBRARIES_FILE)
    }

    /// Whether the library file itself exists, as opposed to an empty missing-library answer.
    pub fn has_library_file(&self) -> bool {
        self.library_path().is_file()
    }

    /// The schema `library.json` declares, read from the file's version field alone, or `None`
    /// when the file is not there (ADR 0306).
    pub fn declared_version(&self) -> Result<Option<u32>, LoadError> {
        let path = self.library_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(LoadError::Read { path, reason: error.to_string() }),
        };
        probe_version(&text, &path).map(Some)
    }

    /// The sibling an explicit upgrade of a schema-`found` library would keep the old bytes in, or
    /// `None` when every backup name is already taken (ADR 0306).
    pub fn backup_path(&self, found: u32) -> Option<PathBuf> {
        free_backup_path(&self.library_path(), found)
    }

    /// Explicitly rewrites the workshop's own library file in the schema this build reads, after
    /// keeping the old file byte for byte in a backup sibling (ADR 0306).
    ///
    /// A file already current, newer than this build, or of an older layout the current reader
    /// cannot accept is refused and written nowhere; declining is simply not calling this. The
    /// older layout is validated as one whole library, its records and pictures checked, before
    /// the backup is written and the validated records are written in the current schema through
    /// [`Store::write`]. One file is never rewritten in place without the copy beside it.
    pub fn upgrade(&self) -> Result<Upgraded, UpgradeError> {
        let path = self.library_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(UpgradeError::Missing { path }),
            Err(error) => {
                return Err(UpgradeError::Load(LoadError::Read { path, reason: error.to_string() }));
            }
        };
        let found = probe_version(&text, &path)?;
        if found == LIBRARY_VERSION {
            return Err(UpgradeError::Current { path, version: found });
        }
        if found > LIBRARY_VERSION {
            return Err(UpgradeError::Newer { path, found, expected: LIBRARY_VERSION });
        }
        if !upgradable(found) {
            return Err(UpgradeError::Unsupported { path, found, expected: LIBRARY_VERSION });
        }
        let library = parse_library_for_upgrade(&text, &path)?;
        self.check_pictures(&library, &path)?;
        let backup =
            free_backup_path(&path, found).ok_or_else(|| UpgradeError::BackupFull { path: path.clone(), found })?;
        write_atomically(&backup, text.as_bytes())?;
        self.write(&library)?;
        Ok(Upgraded { library: path, backup, from: found, to: LIBRARY_VERSION, records: library.len() })
    }

    /// Reads the connected external libraries, or an empty list when no file exists.
    pub fn read_connections(&self) -> Result<Vec<Connection>, LoadError> {
        let path = self.connections_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(LoadError::Read { path, reason: error.to_string() }),
        };
        let wire: ConnectionsWire = serde_json::from_str(&text)
            .map_err(|error| LoadError::Connections { path: path.clone(), reason: error.to_string() })?;
        if wire.version != LIBRARIES_VERSION {
            return Err(LoadError::Connections {
                path,
                reason: format!("it declares schema {}; this build reads {LIBRARIES_VERSION}", wire.version),
            });
        }
        if wire.libraries.len() > MAX_CONNECTIONS {
            return Err(LoadError::Connections {
                path,
                reason: format!(
                    "it lists {} libraries; at most {MAX_CONNECTIONS} may be connected",
                    wire.libraries.len()
                ),
            });
        }
        let mut seen_paths = std::collections::HashSet::new();
        let mut seen_bases = std::collections::HashSet::new();
        for connection in &wire.libraries {
            if connection.name().trim().is_empty() {
                return Err(LoadError::Connections { path, reason: "a connected library has no name".to_owned() });
            }
            if connection.path().as_os_str().is_empty() {
                return Err(LoadError::Connections { path, reason: "a connected library has no folder".to_owned() });
            }
            if connection.base() == 0 {
                return Err(LoadError::Connections {
                    path,
                    reason: format!(
                        "the library `{}` has id base 0, which is the workspace's own range",
                        connection.name()
                    ),
                });
            }
            if !seen_paths.insert(connection.path().to_path_buf()) {
                return Err(LoadError::Connections {
                    path,
                    reason: format!("the folder {} is connected twice", connection.path().display()),
                });
            }
            if !seen_bases.insert(connection.base()) {
                return Err(LoadError::Connections {
                    path,
                    reason: format!("two connected libraries claim id base {}", connection.base()),
                });
            }
        }
        Ok(wire.libraries)
    }

    /// Writes the connected-libraries file atomically, creating the folder if it is missing.
    pub fn write_connections(&self, connections: &[Connection]) -> Result<(), SaveError> {
        let path = self.connections_path();
        let wire = ConnectionsWire { version: LIBRARIES_VERSION, libraries: connections.to_vec() };
        let mut text = serde_json::to_string_pretty(&wire)
            .map_err(|error| SaveError::Write { path: path.clone(), reason: error.to_string() })?;
        text.push('\n');
        write_atomically(&path, text.as_bytes())
    }

    /// Writes the connected-libraries file after keeping the old bytes beside it (J34).
    ///
    /// The same backup rule a library write keeps: `libraries.json.bak`, then `.2.bak`, … before
    /// the new file lands atomically. A folder with no connections file yet writes one with no
    /// backup, because there is nothing to keep.
    pub fn write_connections_keeping_backup(&self, connections: &[Connection]) -> Result<Edited, SaveError> {
        let path = self.connections_path();
        let old = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(SaveError::Read { path, reason: error.to_string() }),
        };
        let backup = match old {
            Some(bytes) => {
                let backup =
                    free_edit_backup_path(&path).ok_or_else(|| SaveError::BackupFull { path: path.clone() })?;
                write_atomically(&backup, &bytes)?;
                Some(backup)
            }
            None => None,
        };
        self.write_connections(connections)?;
        Ok(Edited { library: path, backup })
    }

    /// Reads one whole library, or the sentence that refused it.
    ///
    /// A missing file is an empty library: a workshop that has named no material still opens a
    /// scene, and the shell draws the tones it always did. A file that is there but breaks a rule is
    /// a refusal, not a partial library.
    pub fn read(&self) -> Result<Library, LoadError> {
        let path = self.library_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Library::default()),
            Err(error) => return Err(LoadError::Read { path, reason: error.to_string() }),
        };
        let library = parse_library_text(&text, &path)?;
        self.check_pictures(&library, &path)?;
        Ok(library)
    }

    /// Checks that every picture a library's records name is a file this build can start to read,
    /// without writing anything (the check a dry run and a real write both make).
    pub(crate) fn validate_library(&self, library: &Library) -> Result<(), LoadError> {
        self.check_pictures(library, &self.library_path())
    }

    /// That every picture a record names is a file this build can start to read.
    ///
    /// Only the file's presence is checked here, not its texels: a library of thirty decors must not
    /// decode thirty megabytes to open a window. A picture that cannot be decoded is a refusal when
    /// a frame asks for it ([`Store::picture`]), which names the record the same way.
    fn check_pictures(&self, library: &Library, path: &Path) -> Result<(), LoadError> {
        let mut picture_names: Vec<(MaterialId, String)> = library
            .records()
            .flat_map(|material| {
                let decor =
                    material.base().and_then(Base::decor).map(|decor| (material.id(), decor.picture().to_owned()));
                let normal = material
                    .base()
                    .and_then(Base::normal_map)
                    .map(|normal| (material.id(), normal.picture().to_owned()));
                let mask =
                    material.light_block().and_then(crate::Light::mask).map(|mask| (material.id(), mask.to_owned()));
                decor.into_iter().chain(normal).chain(mask)
            })
            .collect();
        picture_names.sort();
        picture_names.dedup();
        for (material, name) in picture_names {
            if crate::catalog::is_standard_id(material) && crate::standard::has_picture(&name) {
                continue;
            }
            let picture = self.root.join(&name);
            match fs::metadata(&picture) {
                Ok(metadata) if metadata.is_file() => {}
                Ok(_) => {
                    return Err(LoadError::Picture {
                        path: path.to_path_buf(),
                        material,
                        picture,
                        reason: "is a folder, not a picture".to_owned(),
                    });
                }
                Err(error) => {
                    return Err(LoadError::Picture {
                        path: path.to_path_buf(),
                        material,
                        picture,
                        reason: error.to_string(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Writes the library atomically, creating its folder if it is missing.
    pub fn write(&self, library: &Library) -> Result<(), SaveError> {
        let path = self.library_path();
        let mut text = serde_json::to_string_pretty(&library.to_wire())
            .map_err(|error| SaveError::Write { path: path.clone(), reason: error.to_string() })?;
        text.push('\n');
        write_atomically(&path, text.as_bytes())
    }

    /// Writes the library over the workshop's own file after keeping the old bytes beside it (U194).
    ///
    /// The old file is copied byte for byte into the first free sibling `library.json.bak`,
    /// `library.json.2.bak`, … before the new library is written atomically, so a shop can always
    /// go back to the file the edit found. A folder with no library file yet writes the new one and
    /// keeps no backup, because there is nothing to keep.
    pub fn write_keeping_backup(&self, library: &Library) -> Result<Edited, SaveError> {
        let path = self.library_path();
        let old = match fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(SaveError::Read { path, reason: error.to_string() }),
        };
        let backup = match old {
            Some(bytes) => {
                let backup =
                    free_edit_backup_path(&path).ok_or_else(|| SaveError::BackupFull { path: path.clone() })?;
                write_atomically(&backup, &bytes)?;
                Some(backup)
            }
            None => None,
        };
        self.write(library)?;
        Ok(Edited { library: path, backup })
    }

    /// The stamp of the file and of every picture its records name, without reading any of them.
    ///
    /// A file that is not there is part of the stamp too, so a folder that gains its first library
    /// moves the stamp and a window that is waiting reloads. A file that does not parse still
    /// contributes its own stamp: a person fixing it moves it again.
    pub fn revision(&self) -> Result<Revision, LoadError> {
        let mut hasher = DefaultHasher::new();
        let path = self.library_path();
        path.hash(&mut hasher);
        stamp(&path)?.hash(&mut hasher);
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(wire) = serde_json::from_str::<LibraryWire>(&text)
        {
            for material in &wire.materials {
                let Some(base) = material.base.as_ref() else {
                    continue;
                };
                if let Some(decor) = base.decor.as_ref() {
                    let picture = self.root.join(&decor.picture);
                    picture.hash(&mut hasher);
                    stamp(&picture)?.hash(&mut hasher);
                }
                if let Some(normal) = base.normal.as_ref() {
                    let picture = self.root.join(&normal.picture);
                    picture.hash(&mut hasher);
                    stamp(&picture)?.hash(&mut hasher);
                }
            }
        }
        Ok(Revision(hasher.finish()))
    }

    /// The picture `material`'s decor names, or `None` when it has no decor.
    ///
    /// Every frame asks only for the materials it draws, so a library of thirty decors decodes the
    /// ones on screen. A picture that is not there or does not decode is a refusal naming the record
    /// and the file, never a board that draws black.
    pub fn picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        let Some(decor) = material.base().and_then(Base::decor) else {
            return Ok(None);
        };
        self.read_picture(material.id(), decor.picture())
    }

    /// The normal map picture `material`'s base names, or `None` when it has none.
    pub fn normal_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        let Some(normal) = material.base().and_then(Base::normal_map) else {
            return Ok(None);
        };
        self.read_picture(material.id(), normal.picture())
    }

    /// Every `.png` file under this library's `textures/` folder, relative to the library root
    /// (`textures/…`), sorted; a library with no folder or no file answers an empty list (U202).
    pub fn texture_files(&self) -> Vec<String> {
        crate::textures::files_in(self.root())
    }

    /// The picture a texture file holds, decoded, or an error naming the file (U202).
    pub fn texture_picture(&self, path: &str) -> Result<Picture, LoadError> {
        let file = self.root().join(path);
        Picture::read(&file).map_err(|error| LoadError::Texture { path: file, reason: error.to_string() })
    }

    /// The emission mask picture a Light record names, or `None` when it names none (Y18).
    pub fn mask_picture(&self, material: &Material) -> Result<Option<Picture>, LoadError> {
        let Some(mask) = material.light_block().and_then(crate::Light::mask) else {
            return Ok(None);
        };
        self.read_picture(material.id(), mask)
    }

    /// Reads one named picture beside the library, with a refusal naming the record and the file.
    fn read_picture(&self, material: MaterialId, name: &str) -> Result<Option<Picture>, LoadError> {
        let picture = self.root.join(name);
        Picture::read(&picture).map(Some).map_err(|error: PictureError| LoadError::Picture {
            path: self.library_path(),
            material,
            picture,
            reason: error.to_string(),
        })
    }

    /// Copies a picture a person chose into the textures folder, and answers the path a record names.
    ///
    /// The chosen file is decoded first, so a file that is not a PNG this build reads is refused
    /// before anything is written: a record can only name a picture the frame is able to draw. The
    /// name is the file's own, and a name the folder already holds becomes `oak-2.png` rather than
    /// replacing another record's scan (ADR 0244: a decor is a path, and a picture is replaced by a
    /// person who means it). A file that already sits in the folder is named in place and not copied
    /// onto itself.
    pub fn import_picture(&self, from: &Path) -> Result<String, ImportError> {
        Picture::read(from)?;
        let textures = self.textures();
        fs::create_dir_all(&textures).map_err(|error| ImportError::Write(refused(&textures, &error)))?;
        let name = picture_name(from)?;
        if inside(&textures, from) {
            return Ok(format!("{TEXTURES_DIR}/{name}"));
        }
        let free = free_picture_name(&textures, &name)?;
        let target = textures.join(&free);
        fs::copy(from, &target).map_err(|error| ImportError::Write(refused(&target, &error)))?;
        Ok(format!("{TEXTURES_DIR}/{free}"))
    }
}

/// The file name a chosen picture is filed under, as the library's file can write it.
///
/// The extension is the one this crate reads whatever the person typed: the filter offered `png`,
/// the decoder has already accepted the bytes, and a record's path should read as the picture it is.
pub(crate) fn picture_name(from: &Path) -> Result<String, ImportError> {
    let Some(name) = from.file_name().and_then(|name| name.to_str()) else {
        return Err(ImportError::Name { path: from.to_path_buf() });
    };
    let name = Path::new(name);
    let png = name.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("png"));
    let named = if png { name.to_path_buf() } else { name.with_extension("png") };
    match named.to_str() {
        Some(named) if !named.is_empty() => Ok(named.to_owned()),
        _ => Err(ImportError::Name { path: from.to_path_buf() }),
    }
}

/// Whether `file` already sits in `folder`, so importing it names it instead of copying it.
///
/// Copying a file onto itself opens it for writing and empties it, which is the one trap this
/// function exists to close.
pub(crate) fn inside(folder: &Path, file: &Path) -> bool {
    match (fs::canonicalize(folder), fs::canonicalize(file)) {
        (Ok(folder), Ok(file)) => file.parent() == Some(folder.as_path()),
        _ => false,
    }
}

/// The first name of `name`'s family the folder does not hold: `oak.png`, `oak-2.png`, `oak-3.png`.
pub(crate) fn free_picture_name(folder: &Path, name: &str) -> Result<String, ImportError> {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("picture");
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or("png");
    for copy in 1..=MAX_PICTURE_COPIES {
        let candidate = if copy == 1 { name.to_owned() } else { format!("{stem}-{copy}.{extension}") };
        if !folder.join(&candidate).exists() {
            return Ok(candidate);
        }
    }
    Err(ImportError::Full { name: name.to_owned() })
}

/// The modification time and size of `path`, or zeroes when it is not there.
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

/// Writes `bytes` to a temporary sibling, flushes it and renames it over `target`.
pub(crate) fn write_atomically(target: &Path, bytes: &[u8]) -> Result<(), SaveError> {
    let parent = target.parent().ok_or_else(|| SaveError::Write {
        path: target.to_path_buf(),
        reason: "the library path has no folder".to_owned(),
    })?;
    fs::create_dir_all(parent).map_err(|error| refused(parent, &error))?;
    let name =
        target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| LIBRARY_FILE.to_owned());
    let temporary = target.with_file_name(format!(".{name}.tmp"));
    let result = (|| {
        let mut file = File::create(&temporary).map_err(|error| refused(&temporary, &error))?;
        file.write_all(bytes).map_err(|error| refused(&temporary, &error))?;
        file.sync_all().map_err(|error| refused(&temporary, &error))?;
        drop(file);
        fs::rename(&temporary, target).map_err(|error| refused(target, &error))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// One refusal the operating system gave, naming the file it was about.
fn refused(path: &Path, error: &io::Error) -> SaveError {
    SaveError::Write { path: path.to_path_buf(), reason: error.to_string() }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::path::PathBuf;

    use units::Length;

    use super::*;
    use crate::material::{Coat, Decor, Turns};
    use crate::wire::LIBRARY_VERSION;

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    /// A store in a folder this test owns, emptied before use.
    fn scratch(name: &str) -> Store {
        Store::at(testkit::scratch_dir(&format!("materials-store-{name}")))
    }

    /// Writes `pixels` as the PNG at `path`.
    fn write_png(path: &Path, pixels: &[[u8; 4]]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("the textures folder");
        }
        let file = File::create(path).expect("a fresh file");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = pixels.iter().flatten().copied().collect();
        let mut writer = encoder.write_header().expect("a PNG header");
        writer.write_image_data(&bytes).expect("the pixels");
    }

    /// A record with every channel away from its default.
    fn full() -> Material {
        let decor = Decor::new("textures/oak.png", millimetres(600), Turns::ACROSS).expect("a decor");
        let base = Base::new([0.62, 0.42, 0.22], Some(decor), 0.7, 0.0, 1.9, 0.3, [0.5, 1.5, 2.5])
            .expect("a board")
            .with_specular(0.35)
            .expect("a specular level")
            .with_emission([0.2, 0.3, 0.4], 3.5)
            .expect("an emission")
            .with_sheen(0.4, 0.3, [0.9, 0.8, 0.7])
            .expect("a sheen")
            .with_bump(0.25)
            .expect("a bump")
            .with_normal_map("textures/oak-normal.png", 0.8)
            .expect("a normal map");
        let coat = Coat::new(0.75, 70.0, 1.62).expect("a coat").with_tint([0.9, 0.8, 0.7]).expect("a tint");
        Material::new(id(1), "Oak, 70 % lacquer", Some(base), Some(coat)).expect("a record")
    }

    #[test]
    fn a_library_round_trips_through_its_file_with_every_channel() {
        let store = scratch("round-trip");
        write_png(&store.textures().join("oak.png"), &[[10, 20, 30, 255]]);
        write_png(&store.textures().join("oak-normal.png"), &[[128, 128, 255, 255]]);
        let library = Library::new([full()]).expect("one record");
        store.write(&library).expect("the write");
        assert!(store.library_path().exists(), "the file is the folder's own name");
        assert!(!store.root().join(format!(".{LIBRARY_FILE}.tmp")).exists(), "the temporary is renamed away");

        let read = store.read().expect("the file this build wrote");
        assert_eq!(read, library);
        let material = read.get(id(1)).expect("the record");
        let base = material.base().expect("a base");
        assert_eq!(base.colour(), [0.62, 0.42, 0.22]);
        assert_eq!((base.roughness(), base.metallic(), base.ior()), (0.7, 0.0, 1.9));
        assert_eq!((base.transmission(), base.absorption()), (0.3, [0.5, 1.5, 2.5]));
        assert_eq!((base.specular(), base.emission_strength(), base.bump()), (0.35, 3.5, 0.25));
        let decor = base.decor().expect("the decor");
        assert_eq!(
            (decor.picture(), decor.covers(), decor.direction()),
            ("textures/oak.png", millimetres(600), crate::DecorDirection::AlongWidth)
        );
        let coat = material.coat().expect("the coat");
        assert_eq!((coat.weight(), coat.gloss(), coat.ior()), (0.75, 70.0, 1.62));
        assert_eq!(coat.tint(), [0.9, 0.8, 0.7]);
        let normal = base.normal_map().expect("the normal map");
        assert_eq!((normal.picture(), normal.strength()), ("textures/oak-normal.png", 0.8));
    }

    #[test]
    fn a_workspace_that_names_no_material_reads_as_an_empty_library() {
        let store = scratch("absent");
        assert!(!store.library_path().exists());
        assert_eq!(store.read(), Ok(Library::default()));
    }

    /// Writes `text` as the library file and reads it back.
    fn refusal(store: &Store, text: &str) -> LoadError {
        fs::create_dir_all(store.root()).expect("the folder");
        fs::write(store.library_path(), text).expect("the file");
        store.read().expect_err("a refusal")
    }

    #[test]
    fn a_duplicate_id_is_a_sentence_that_names_the_record() {
        let store = scratch("duplicate");
        let error = refusal(
            &store,
            r#"{ "version": 11, "materials": [
                 { "id": 4, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3] } },
                 { "id": 4, "name": "Beech", "base": { "colour": [0.5, 0.4, 0.3] } } ] }"#,
        );
        let text = error.to_string();
        assert!(text.contains("material 4") && text.contains("twice"), "{text}");
        assert!(text.contains("library.json"), "the sentence names the file a person opens: {text}");
    }

    #[test]
    fn an_empty_name_and_a_decor_that_covers_nothing_are_sentences_too() {
        let store = scratch("records");
        let nameless = refusal(
            &store,
            r#"{ "version": 11, "materials": [ { "id": 2, "name": "  ", "base": { "colour": [0.5, 0.4, 0.3] } } ] }"#,
        );
        assert!(nameless.to_string().contains("no name"), "{nameless}");
        let coverless = refusal(
            &store,
            r#"{ "version": 11, "materials": [ { "id": 3, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3],
                 "decor": { "picture": "textures/oak.png", "width_um": 0, "height_um": 600000 } } } ] }"#,
        );
        assert!(coverless.to_string().contains("more than nothing"), "{coverless}");
    }

    #[test]
    fn a_decor_whose_picture_is_missing_is_refused_with_the_record_and_the_file() {
        let store = scratch("missing-picture");
        let error = refusal(
            &store,
            r#"{ "version": 11, "materials": [ { "id": 6, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3],
                 "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 600000 } } } ] }"#,
        );
        let text = error.to_string();
        assert!(text.contains("material 6") && text.contains("oak.png"), "{text}");
        assert!(text.contains("No such file"), "the operating system's reason reaches the person: {text}");
    }

    #[test]
    fn a_file_of_another_schema_is_refused_with_both_numbers() {
        let store = scratch("version");
        let error = refusal(&store, r#"{ "version": 99, "materials": [] }"#);
        assert_eq!(
            error,
            LoadError::Version { path: store.library_path(), found: 99, expected: LIBRARY_VERSION, backup: None }
        );
        assert!(error.to_string().contains("99") && error.to_string().contains(&LIBRARY_VERSION.to_string()));
    }

    #[test]
    fn a_replaced_picture_moves_the_stamp_and_answers_its_new_texels() {
        let store = scratch("replaced");
        let picture = store.textures().join("oak.png");
        write_png(&picture, &[[255, 0, 0, 255]]);
        write_png(&store.textures().join("oak-normal.png"), &[[128, 128, 255, 255]]);
        let library = Library::new([full()]).expect("one record");
        store.write(&library).expect("the write");
        let material = library.get(id(1)).expect("the record");
        let before = store.picture(material).expect("a readable picture").expect("a decor");
        assert_eq!(before.texel(0, 0), Some([255, 0, 0, 255]));
        let stamp = store.revision().expect("a stamp");

        // A person replaces the scan; the library's own bytes are untouched.
        std::thread::sleep(std::time::Duration::from_millis(2));
        write_png(&picture, &[[0, 0, 255, 255]]);
        assert_ne!(store.revision().map(Revision::get), Ok(stamp.get()), "a replaced picture moves the stamp");
        let after = store.picture(material).expect("a readable picture").expect("a decor");
        assert_eq!(after.texel(0, 0), Some([0, 0, 255, 255]), "the frame reads the picture the shop replaced");
    }

    #[test]
    fn a_chosen_picture_is_copied_under_the_textures_folder_and_named_relatively() {
        let store = scratch("import");
        let picked = store.root().join("scan.png");
        write_png(&picked, &[[12, 34, 56, 255]]);

        let named = store.import_picture(&picked).expect("a picture this build reads");
        assert_eq!(named, "textures/scan.png", "the record names a path inside the folder, never a disk");
        assert!(store.textures().join("scan.png").exists(), "the scan lands beside the library");
        let decor = Decor::new(named, millimetres(600), Turns::ALONG).expect("a decor names the copy");
        let base = Base::new([0.6, 0.4, 0.2], Some(decor), 1.0, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        let board = Material::of_base(id(1), "Oak", base).expect("a record");
        assert_eq!(store.picture(&board).expect("readable").expect("a decor").texel(0, 0), Some([12, 34, 56, 255]));
    }

    #[test]
    fn a_second_picture_of_one_name_does_not_replace_the_first() {
        let store = scratch("import-twice");
        let first = store.root().join("oak.png");
        write_png(&first, &[[1, 2, 3, 255]]);
        assert_eq!(store.import_picture(&first).expect("the first copy"), "textures/oak.png");

        let elsewhere = store.root().join("scans");
        fs::create_dir_all(&elsewhere).expect("a folder of its own");
        let second = elsewhere.join("oak.png");
        write_png(&second, &[[4, 5, 6, 255]]);
        assert_eq!(store.import_picture(&second).expect("the second copy"), "textures/oak-2.png");
        assert_eq!(
            Picture::read(&store.textures().join("oak.png")).expect("the first").texel(0, 0),
            Some([1, 2, 3, 255])
        );
    }

    #[test]
    fn a_file_that_is_not_a_picture_is_refused_and_nothing_is_written() {
        let store = scratch("import-refused");
        let text = store.root().join("notes.png");
        fs::create_dir_all(store.root()).expect("the folder");
        fs::write(&text, b"a recipe, not a scan").expect("a file");
        let error = store.import_picture(&text).expect_err("a PNG is the one picture format");
        assert!(matches!(error, ImportError::Picture(_)), "the decoder's sentence is the one a person reads: {error}");
        assert!(!store.textures().exists(), "the file is refused before the folder a copy would land in is even made");
    }

    #[test]
    fn a_picture_that_already_lives_in_the_folder_is_named_and_not_copied_onto_itself() {
        let store = scratch("import-in-place");
        let in_place = store.textures().join("oak.png");
        write_png(&in_place, &[[7, 8, 9, 255]]);
        assert_eq!(store.import_picture(&in_place).expect("the file is already there"), "textures/oak.png");
        assert_eq!(
            Picture::read(&in_place).expect("the file is whole").texel(0, 0),
            Some([7, 8, 9, 255]),
            "a copy onto itself would have emptied it"
        );
    }

    #[test]
    fn a_record_with_no_decor_asks_for_no_picture() {
        let store = scratch("flat");
        let board =
            Material::of_base(id(1), "White", Base::matte([0.9, 0.9, 0.9]).expect("a board")).expect("a record");
        assert_eq!(store.picture(&board), Ok(None));
    }

    #[test]
    fn a_failed_save_leaves_no_temporary_behind() {
        let store = scratch("failed");
        // A folder where the file should be makes the rename fail after the temporary is written.
        fs::create_dir_all(store.library_path()).expect("a folder in place of the file");
        assert!(store.write(&Library::default()).is_err());
        assert!(!store.root().join(format!(".{LIBRARY_FILE}.tmp")).exists());
    }

    #[test]
    fn the_store_is_a_folder_and_not_a_machine() {
        let root: PathBuf = scratch("paths").root().to_path_buf();
        let store = Store::at(&root);
        assert_eq!(store.library_path(), root.join("library.json"));
        assert_eq!(store.textures(), root.join("textures"));
    }

    /// A schema-2 library of one board, as a workshop that has not upgraded keeps on disk.
    const SCHEMA_TWO: &str = r#"{
  "version": 2,
  "materials": [
    { "id": 1, "name": "EGGER oak", "base": { "colour": [0.55, 0.4, 0.25], "roughness": 0.6 } }
  ]
}"#;

    #[test]
    fn a_schema_two_library_is_reported_with_both_schemas_and_a_backup_path_and_upgrades_explicitly() {
        let store = scratch("upgrade-schema-two");
        fs::create_dir_all(store.root()).expect("the folder");
        fs::write(store.library_path(), SCHEMA_TWO).expect("the old file");

        // The refusal names the file, both schema numbers and the backup sibling an upgrade would
        // keep the old bytes in; it writes nothing.
        let error = store.read().expect_err("schema 2 is refused by the reader");
        let backup = store.root().join("library.json.v2.bak");
        assert_eq!(
            error,
            LoadError::Version {
                path: store.library_path(),
                found: 2,
                expected: LIBRARY_VERSION,
                backup: Some(backup.clone())
            }
        );
        let sentence = error.to_string();
        assert!(sentence.contains("library.json"), "{sentence}");
        assert!(sentence.contains("schema 2") && sentence.contains(&format!("reads {LIBRARY_VERSION}")), "{sentence}");
        assert!(sentence.contains("library.json.v2.bak"), "{sentence}");
        assert_eq!(store.read().expect_err("still refused"), error, "declining leaves the file as it was");
        assert_eq!(fs::read_to_string(store.library_path()).expect("the old file"), SCHEMA_TWO, "byte for byte");
        assert!(!backup.exists(), "no backup before the upgrade is asked for");
        assert_eq!(store.declared_version(), Ok(Some(2)));

        // The explicit upgrade keeps the old bytes as the backup and writes the current schema with
        // the record preserved.
        let upgraded = store.upgrade().expect("schema 2 upgrades");
        assert_eq!((upgraded.from, upgraded.to, upgraded.records), (2, LIBRARY_VERSION, 1));
        assert_eq!(upgraded.backup, backup);
        assert_eq!(fs::read_to_string(&backup).expect("the backup"), SCHEMA_TWO, "the old file is kept whole");
        let read = store.read().expect("the upgraded file loads");
        let record = read.get(id(1)).expect("the record is preserved");
        assert_eq!(record.name(), "EGGER oak");
        assert_eq!(record.base().expect("a base").colour(), [0.55, 0.4, 0.25]);
        assert_eq!(store.declared_version(), Ok(Some(LIBRARY_VERSION)));
        assert!(
            fs::read_to_string(store.library_path())
                .expect("the new file")
                .contains(&format!("\"version\": {LIBRARY_VERSION}"))
        );

        // A second upgrade of the current file is refused and writes nothing.
        let current = fs::read_to_string(store.library_path()).expect("the new file");
        let error = store.upgrade().expect_err("already current");
        assert!(matches!(error, UpgradeError::Current { version, .. } if version == LIBRARY_VERSION));
        assert_eq!(fs::read_to_string(store.library_path()).expect("the new file"), current);
    }

    #[test]
    fn a_schema_three_library_upgrades_to_the_current_schema_with_its_decor_kept() {
        // ADR 0307 added an optional decor direction as schema 4; schema 3 still reads field for
        // field, so the explicit upgrade path carries it too.
        let store = scratch("upgrade-schema-three");
        fs::create_dir_all(store.root()).expect("the folder");
        let old = r#"{ "version": 3, "materials": [ { "id": 1, "name": "EGGER oak", "base": { "colour": [0.5, 0.4, 0.25], "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 300000, "turns": 1 } } } ] }"#;
        fs::write(store.library_path(), old).expect("the old file");
        write_png(&store.textures().join("oak.png"), &[[10, 20, 30, 255]]);
        let upgraded = store.upgrade().expect("schema 3 upgrades");
        assert_eq!((upgraded.from, upgraded.to), (3, LIBRARY_VERSION));
        assert_eq!(fs::read_to_string(&upgraded.backup).expect("the backup"), old);
        let library = store.read().expect("the upgraded file loads");
        let record = library.get(id(1)).expect("the record is kept");
        let decor = record.base().and_then(Base::decor).expect("the decor is kept");
        assert_eq!(decor.direction(), crate::DecorDirection::AlongWidth);
    }

    #[test]
    fn a_schema_four_library_upgrades_to_the_current_schema_with_its_direction_and_fibre_kept() {
        // ADR 0314 added the decor fibre axis as schema 5; schema 4 still reads field for field
        // with its fibre along the picture's width, so the explicit upgrade path carries it too.
        let store = scratch("upgrade-schema-four");
        fs::create_dir_all(store.root()).expect("the folder");
        let old = r#"{ "version": 4, "materials": [ { "id": 1, "name": "EGGER oak", "base": { "colour": [0.5, 0.4, 0.25], "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 300000, "turns": 1, "direction": "along_width" } } } ] }"#;
        fs::write(store.library_path(), old).expect("the old file");
        write_png(&store.textures().join("oak.png"), &[[10, 20, 30, 255]]);
        let upgraded = store.upgrade().expect("schema 4 upgrades");
        assert_eq!((upgraded.from, upgraded.to), (4, LIBRARY_VERSION));
        assert_eq!(fs::read_to_string(&upgraded.backup).expect("the backup"), old);
        let library = store.read().expect("the upgraded file loads");
        let decor = library.get(id(1)).and_then(Material::base).and_then(Base::decor).expect("the decor is kept");
        assert_eq!(decor.direction(), crate::DecorDirection::AlongWidth);
        assert_eq!(decor.fibre(), crate::FibreAxis::Width, "a schema-4 picture had its fibre along U");
        let written = fs::read_to_string(store.library_path()).expect("the written file");
        assert!(written.contains("\"fibre\": \"width\""), "{written}");
    }

    #[test]
    fn a_schema_five_library_upgrades_to_the_current_schema_with_its_fibre_kept() {
        // X163, the owner's own library: schema 5 added the decor fibre axis and schema 6 only adds
        // the optional folder, so the explicit upgrade carries every channel into schema 6 and
        // keeps the old file byte for byte beside it as library.json.v5.bak.
        let store = scratch("upgrade-schema-five");
        fs::create_dir_all(store.root()).expect("the folder");
        let old = r#"{ "version": 5, "materials": [ { "id": 1, "name": "EGGER H1277 ST9 Light Oak", "base": { "colour": [0.62, 0.45, 0.26], "roughness": 0.55, "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 600000, "turns": 1, "direction": "along_width", "fibre": "height" } } } ] }"#;
        fs::write(store.library_path(), old).expect("the old file");
        write_png(&store.textures().join("oak.png"), &[[10, 20, 30, 255]]);
        assert_eq!(store.declared_version(), Ok(Some(5)));

        let upgraded = store.upgrade().expect("schema 5 upgrades");
        assert_eq!((upgraded.from, upgraded.to, upgraded.records), (5, LIBRARY_VERSION, 1));
        assert_eq!(upgraded.backup, store.root().join("library.json.v5.bak"));
        assert_eq!(fs::read_to_string(&upgraded.backup).expect("the backup"), old);
        let library = store.read().expect("the upgraded file loads");
        let record = library.get(id(1)).expect("the record is kept");
        assert_eq!(record.name(), "EGGER H1277 ST9 Light Oak");
        assert_eq!(record.group(), None, "schema 5 had no folder field");
        let decor = record.base().and_then(Base::decor).expect("the decor is kept");
        assert_eq!((decor.direction(), decor.fibre()), (crate::DecorDirection::AlongWidth, crate::FibreAxis::Height));
        assert_eq!(store.declared_version(), Ok(Some(LIBRARY_VERSION)));
    }

    #[test]
    fn a_schema_seven_library_upgrades_to_schema_eight_with_its_turns_normalised() {
        // U200: schema 8 replaced the quarter turns and optional direction with one continuous
        // grain direction; the explicit upgrade keeps the old file byte for byte and writes the
        // normalised direction, never a `turns` field again.
        let store = scratch("upgrade-schema-seven");
        fs::create_dir_all(store.root()).expect("the folder");
        let old = r#"{ "version": 7, "materials": [ { "id": 1, "name": "EGGER oak", "base": { "colour": [0.5, 0.4, 0.25], "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 300000, "turns": 1 } } } ] }"#;
        fs::write(store.library_path(), old).expect("the old file");
        write_png(&store.textures().join("oak.png"), &[[10, 20, 30, 255]]);
        let upgraded = store.upgrade().expect("schema 7 upgrades");
        assert_eq!((upgraded.from, upgraded.to), (7, LIBRARY_VERSION));
        assert_eq!(fs::read_to_string(&upgraded.backup).expect("the backup"), old);
        let library = store.read().expect("the upgraded file loads");
        let decor = library.get(id(1)).and_then(Material::base).and_then(Base::decor).expect("the decor is kept");
        assert_eq!(decor.direction(), crate::DecorDirection::AlongWidth, "a quarter turn is 90° along the width");
        let written = fs::read_to_string(store.library_path()).expect("the written file");
        assert!(written.contains("\"direction\": \"along_width\""), "{written}");
        assert!(!written.contains("\"turns\""), "the current schema writes one direction field: {written}");
    }

    #[test]
    fn an_upgrade_of_a_newer_or_unknown_file_writes_nothing() {
        let newer = scratch("upgrade-newer");
        fs::create_dir_all(newer.root()).expect("the folder");
        let text = r#"{ "version": 99, "materials": [] }"#;
        fs::write(newer.library_path(), text).expect("the file");
        let error = newer.upgrade().expect_err("a newer schema is refused");
        assert!(matches!(error, UpgradeError::Newer { found: 99, .. }), "{error}");
        assert_eq!(fs::read_to_string(newer.library_path()).expect("the file"), text, "nothing written");

        let unknown = scratch("upgrade-old");
        fs::create_dir_all(unknown.root()).expect("the folder");
        let text = r#"{ "version": 1, "materials": [] }"#;
        fs::write(unknown.library_path(), text).expect("the file");
        let error = unknown.upgrade().expect_err("schema 1 has no conversion");
        assert!(matches!(error, UpgradeError::Unsupported { found: 1, .. }), "{error}");
        assert_eq!(fs::read_to_string(unknown.library_path()).expect("the file"), text);

        let missing = scratch("upgrade-missing");
        let error = missing.upgrade().expect_err("there is no file to upgrade");
        assert!(matches!(error, UpgradeError::Missing { .. }), "{error}");
    }

    #[test]
    fn an_existing_backup_is_never_overwritten_by_a_second_upgrade() {
        let store = scratch("upgrade-backup");
        fs::create_dir_all(store.root()).expect("the folder");
        fs::write(store.library_path(), SCHEMA_TWO).expect("the old file");
        let first = store.root().join("library.json.v2.bak");
        fs::write(&first, "an earlier backup").expect("the earlier backup");
        let upgraded = store.upgrade().expect("the upgrade takes the next free name");
        assert_eq!(upgraded.backup, store.root().join("library.json.v2.2.bak"));
        assert_eq!(fs::read_to_string(&first).expect("the earlier backup"), "an earlier backup");
        assert_eq!(fs::read_to_string(&upgraded.backup).expect("the new backup"), SCHEMA_TWO);
    }

    #[test]
    fn an_edit_keeps_a_byte_for_byte_backup_and_a_second_edit_round_trips() {
        let store = scratch("edit-backup");
        write_png(&store.textures().join("oak.png"), &[[10, 20, 30, 255]]);
        write_png(&store.textures().join("oak-normal.png"), &[[128, 128, 255, 255]]);
        let library = Library::new([full()]).expect("one record");
        store.write(&library).expect("the first write");
        let original = fs::read(store.library_path()).expect("the file reads");
        let record = library.get(id(1)).expect("the record");

        let edited = crate::MaterialEdit { roughness: Some(0.35), ..crate::MaterialEdit::default() }
            .apply(record)
            .expect("the edit applies");
        let next = library.with_record(edited).expect("the library validates");
        let first = store.write_keeping_backup(&next).expect("the edit writes");
        assert_eq!(first.backup, Some(store.root().join("library.json.bak")));
        assert_eq!(
            fs::read(first.backup.as_ref().expect("a backup")).expect("the backup reads"),
            original,
            "the old file is kept byte for byte"
        );
        let after_first = fs::read(store.library_path()).expect("the file reads");
        assert_eq!(
            store.read().expect("the library reads").get(id(1)).and_then(Material::base).map(Base::roughness),
            Some(0.35)
        );

        // A second edit back to the original roughness restores the original bytes, and its own
        // backup holds the state between the two edits.
        let back = crate::MaterialEdit { roughness: Some(0.7), ..crate::MaterialEdit::default() }
            .apply(next.get(id(1)).expect("the record"))
            .expect("the edit applies");
        let second = store.write_keeping_backup(&next.with_record(back).expect("validates")).expect("writes");
        assert_eq!(second.backup, Some(store.root().join("library.json.2.bak")));
        assert_eq!(fs::read(second.backup.as_ref().expect("a backup")).expect("the backup reads"), after_first);
        assert_eq!(
            fs::read(store.library_path()).expect("the file reads"),
            original,
            "the round trip is byte for byte"
        );
    }
}
