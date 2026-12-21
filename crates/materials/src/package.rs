//! Portable library packages and archives: one `library.json` + `textures/` layout, moved whole.
//!
//! A render material library already is a folder package (`library.json` beside `textures/`). This
//! module adds the two ways a workshop shares that package without inventing a second layout:
//! saving a self-contained folder copy, and packing/unpacking the same bytes in a plain stored ZIP
//! archive (`library.json` + the referenced `textures/...` entries). Both validate the whole library
//! before writing anything, refuse a conflicting target, write through temporary siblings and leave
//! no temporary files behind (ADR 0321).

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::catalog::Connection;
use crate::library::Library;
use crate::picture::Picture;
use crate::store::{Edited, LIBRARY_FILE, LoadError, SaveError, Store, TEXTURES_DIR, write_atomically};

/// The archive extension a material library package travels in.
pub const ARCHIVE_EXTENSION: &str = "zip";

/// The largest archive this build will read, in bytes.
pub const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

/// The most entries one archive may hold.
pub const MAX_ARCHIVE_ENTRIES: usize = 4096;

/// The largest name one archive entry may carry, in bytes.
const MAX_ENTRY_NAME: usize = 240;

/// Why a package or archive operation was refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PackageError {
    /// A file could not be read or written.
    #[error("cannot {action} {path}: {reason}")]
    Io {
        /// What was attempted (`read`, `write`, `create`).
        action: &'static str,
        /// The file the refusal names.
        path: PathBuf,
        /// The operating system's sentence.
        reason: String,
    },
    /// The target already holds a library or a conflicting file.
    #[error("{path} already holds {what}; choose an empty target")]
    Conflict {
        /// The conflicting path.
        path: PathBuf,
        /// What was found there.
        what: String,
    },
    /// The library or one of its pictures failed validation.
    #[error("{path}: {reason}")]
    Invalid {
        /// The library or archive inspected.
        path: PathBuf,
        /// The sentence explaining the refusal.
        reason: String,
    },
    /// A library could not be read while checking a package.
    #[error(transparent)]
    Load(#[from] LoadError),
    /// A save refused while writing the package.
    #[error(transparent)]
    Save(#[from] SaveError),
}

impl PackageError {
    fn io(action: &'static str, path: &Path, error: &io::Error) -> Self {
        Self::Io { action, path: path.to_path_buf(), reason: error.to_string() }
    }
}

/// Where a package was written and how many records and pictures it carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packaged {
    /// The package folder or archive file written.
    pub path: PathBuf,
    /// The number of material records.
    pub records: usize,
    /// The number of referenced pictures copied or packed.
    pub pictures: usize,
}

/// The relative picture paths every record of `library` names, decor and normal maps alike.
fn referenced_pictures(library: &Library) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for record in library.records() {
        if let Some(base) = record.base() {
            if let Some(decor) = base.decor() {
                names.insert(decor.picture().to_owned());
            }
            if let Some(normal) = base.normal_map() {
                names.insert(normal.picture().to_owned());
            }
        }
        if let Some(mask) = record.light_block().and_then(crate::Light::mask) {
            names.insert(mask.to_owned());
        }
    }
    names
}

/// Checks a picture path as an archive or package entry: relative, inside the library folder, no
/// `..`, no empty segments, bounded length.
fn safe_relative(name: &str) -> Option<&str> {
    if name.is_empty() || name.len() > MAX_ENTRY_NAME || name.contains('\\') {
        return None;
    }
    let path = Path::new(name);
    let mut count = 0;
    for part in path.components() {
        match part {
            Component::Normal(segment) => {
                if segment.is_empty() || segment.to_string_lossy() == "." {
                    return None;
                }
                count += 1;
            }
            _ => return None,
        }
    }
    (count > 0).then_some(name)
}

/// Validates the library records and decodes every picture they name, so a package is only written
/// when every picture is readable.
pub(crate) fn validate_pictures(root: &Path, library: &Library) -> Result<BTreeSet<String>, PackageError> {
    let names = referenced_pictures(library);
    for name in &names {
        let Some(relative) = safe_relative(name) else {
            return Err(PackageError::Invalid {
                path: root.join(LIBRARY_FILE),
                reason: format!("material picture `{name}` is not a relative path inside the library"),
            });
        };
        let picture = root.join(relative);
        Picture::read(&picture).map_err(|error| PackageError::Invalid {
            path: picture.clone(),
            reason: format!("material {name}: {error}"),
        })?;
    }
    Ok(names)
}

/// The library's JSON text exactly as its file holds it.
fn library_text(library: &Library) -> Result<Vec<u8>, PackageError> {
    let mut text = serde_json::to_string_pretty(&library.to_wire())
        .map_err(|error| PackageError::Invalid { path: PathBuf::from(LIBRARY_FILE), reason: error.to_string() })?;
    text.push('\n');
    Ok(text.into_bytes())
}

impl Store {
    /// Writes the workspace `library` as a self-contained folder package at `target`.
    ///
    /// The package is the same layout as the workshop folder: `library.json` and the pictures it
    /// names under their relative paths. `library` is validated and every picture decoded first; a
    /// target that already holds `library.json` or any of the picture paths is refused before
    /// anything is written. The library file is written last, through a temporary sibling.
    pub fn save_package_as(&self, library: &Library, target: &Path) -> Result<Packaged, PackageError> {
        let names = validate_pictures(self.root(), library)?;
        if target.join(LIBRARY_FILE).exists() {
            return Err(PackageError::Conflict {
                path: target.join(LIBRARY_FILE),
                what: "a material library already".to_owned(),
            });
        }
        for name in &names {
            if target.join(name).exists() {
                return Err(PackageError::Conflict { path: target.join(name), what: "a picture already".to_owned() });
            }
        }
        fs::create_dir_all(target).map_err(|error| PackageError::io("create", target, &error))?;
        let mut written: Vec<PathBuf> = Vec::new();
        for name in &names {
            let source = self.root().join(name);
            let bytes = fs::read(&source).map_err(|error| PackageError::io("read", &source, &error))?;
            let to = target.join(name);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|error| PackageError::io("create", parent, &error))?;
            }
            if let Err(error) = write_atomically(&to, &bytes) {
                cleanup(&written);
                return Err(error.into());
            }
            written.push(to);
        }
        let text = library_text(library)?;
        let path = target.join(LIBRARY_FILE);
        if let Err(error) = write_atomically(&path, &text) {
            cleanup(&written);
            return Err(error.into());
        }
        Ok(Packaged { path: target.to_path_buf(), records: library.len(), pictures: names.len() })
    }

    /// Packs `library` and its referenced pictures into one stored ZIP archive at `target`.
    ///
    /// The archive entries are exactly `library.json` and the same relative `textures/...` paths a
    /// folder package holds. A target file that already exists is refused so a save-as never
    /// silently destroys another archive; the archive is written through a temporary sibling.
    pub fn export_archive(&self, library: &Library, target: &Path) -> Result<Packaged, PackageError> {
        let names = validate_pictures(self.root(), library)?;
        if target.exists() {
            return Err(PackageError::Conflict { path: target.to_path_buf(), what: "a file already".to_owned() });
        }
        let mut entries: Vec<(String, Vec<u8>)> = Vec::with_capacity(names.len() + 1);
        entries.push((LIBRARY_FILE.to_owned(), library_text(library)?));
        for name in &names {
            let source = self.root().join(name);
            let bytes = fs::read(&source).map_err(|error| PackageError::io("read", &source, &error))?;
            entries.push((name.clone(), bytes));
        }
        let bytes = zip_stored(&entries);
        if let Some(parent) = target.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|error| PackageError::io("create", parent, &error))?;
        }
        write_atomically(target, &bytes)?;
        Ok(Packaged { path: target.to_path_buf(), records: library.len(), pictures: names.len() })
    }

    /// Extracts a library archive into `target` and answers the store that now reads it.
    ///
    /// The archive is read whole into memory with its size and entry count bounded, every entry is
    /// checked to be `library.json` or a safe relative path under `textures/` (no `..`, no absolute
    /// paths), and stored entries are verified by CRC. Nothing is extracted to a target that already
    /// holds `library.json`. After extraction the library is read and every referenced picture is
    /// decoded with the store's own reader; a broken package removes what it wrote.
    pub fn extract_archive(archive: &Path, target: &Path) -> Result<(Store, Library), PackageError> {
        let entries = read_archive_entries(archive)?;
        if target.join(LIBRARY_FILE).exists() {
            return Err(PackageError::Conflict {
                path: target.join(LIBRARY_FILE),
                what: "a material library already".to_owned(),
            });
        }
        fs::create_dir_all(target).map_err(|error| PackageError::io("create", target, &error))?;
        let mut written: Vec<PathBuf> = Vec::new();
        for (name, data) in &entries {
            let to = target.join(name);
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|error| PackageError::io("create", parent, &error))?;
            }
            if let Err(error) = write_atomically(&to, data) {
                cleanup(&written);
                return Err(error.into());
            }
            written.push(to);
        }
        let store = Store::at(target.to_path_buf());
        let result = store.read().and_then(|library| {
            for name in referenced_pictures(&library) {
                let path = target.join(&name);
                let Some(material) = library
                    .records()
                    .find(|record| {
                        record.base().is_some_and(|base| {
                            base.decor().is_some_and(|decor| decor.picture() == name)
                                || base.normal_map().is_some_and(|normal| normal.picture() == name)
                        }) || record.light_block().and_then(crate::Light::mask) == Some(name.as_str())
                    })
                    .map(|record| record.id())
                else {
                    continue;
                };
                Picture::read(&path).map_err(|error| crate::store::LoadError::Picture {
                    path: store.library_path(),
                    material,
                    picture: path,
                    reason: error.to_string(),
                })?;
            }
            Ok(library)
        });
        match result {
            Ok(library) => Ok((store, library)),
            Err(error) => {
                cleanup(&written);
                Err(PackageError::Invalid { path: archive.to_path_buf(), reason: error.to_string() })
            }
        }
    }

    /// Renames the connected external library at `path` in `libraries.json`.
    ///
    /// The path must match a connection already listed; the name is trimmed, bounded and must not
    /// duplicate another connection's name. The file is written atomically and the new connection
    /// list is returned.
    pub fn rename_connection(&self, path: &Path, name: &str) -> Result<Vec<Connection>, PackageError> {
        let connections = self.read_connections()?;
        let mut renamed: Vec<Connection> = Vec::with_capacity(connections.len());
        let mut found = false;
        for connection in &connections {
            if connection.path() == path {
                let next = connection.with_name(name).ok_or_else(|| PackageError::Invalid {
                    path: self.connections_path(),
                    reason: format!("`{name}` is not a valid library name (1..=60 characters)"),
                })?;
                renamed.push(next);
                found = true;
            } else {
                renamed.push(connection.clone());
            }
        }
        if !found {
            return Err(PackageError::Invalid {
                path: self.connections_path(),
                reason: format!("{} is not a connected library", path.display()),
            });
        }
        let target_name =
            renamed.iter().find(|connection| connection.path() == path).map(Connection::name).unwrap_or_default();
        if renamed.iter().filter(|connection| connection.name() == target_name).count() > 1 {
            return Err(PackageError::Invalid {
                path: self.connections_path(),
                reason: format!("another connected library is already named `{target_name}`"),
            });
        }
        self.write_connections(&renamed)?;
        Ok(renamed)
    }

    /// Renames or moves a texture file inside `textures/` and rewrites every record path that named it.
    ///
    /// `target` is a bare file name (the file stays in its folder) or a relative path under
    /// `textures/` (`wallpaper/stripes.png`, moving the file into that folder, created on the way);
    /// `wood2` gains `.png` and any other extension is refused. The file is written under the new
    /// path first, the library is written over the old one with its byte-for-byte backup pointing
    /// at the new path, and only then is the old file removed, so a refusal leaves both the file
    /// and the library as they were (U202).
    pub fn rename_texture(
        &self,
        library: &Library,
        old_path: &str,
        target: &str,
    ) -> Result<(String, Library, Edited), PackageError> {
        let old_relative = self.existing_texture(old_path)?;
        let new_relative = self.texture_target(&old_relative, target)?;
        let rewritten = library
            .retarget_picture(&old_relative, &new_relative)
            .map_err(|error| PackageError::Invalid { path: self.root().to_path_buf(), reason: error.to_string() })?;
        if new_relative == old_relative {
            let edited = self.write_keeping_backup(&rewritten)?;
            return Ok((new_relative, rewritten, edited));
        }
        let old_file = self.root().join(&old_relative);
        let new_file = self.root().join(&new_relative);
        if new_file.exists() {
            return Err(PackageError::Conflict { path: new_file, what: "a texture with that name already".to_owned() });
        }
        if let Some(parent) = new_file.parent() {
            fs::create_dir_all(parent).map_err(|error| PackageError::io("create", parent, &error))?;
        }
        let bytes = fs::read(&old_file).map_err(|error| PackageError::io("read", &old_file, &error))?;
        write_atomically(&new_file, &bytes)?;
        let edited = match self.write_keeping_backup(&rewritten) {
            Ok(edited) => edited,
            Err(error) => {
                let _ = fs::remove_file(&new_file);
                return Err(error.into());
            }
        };
        let _ = fs::remove_file(&old_file);
        Ok((new_relative, rewritten, edited))
    }

    /// Replaces a texture's bytes in place, keeping the old picture as a sibling backup (U202).
    ///
    /// The path a record names does not move, so every link stays readable and the library file is
    /// not rewritten. The new file must decode as a picture before anything is written; the old
    /// bytes are kept beside it as `<name>.bak` (then `.2.bak`, …) and the write is atomic.
    pub fn replace_texture(&self, path: &str, from: &Path) -> Result<PathBuf, PackageError> {
        let relative = self.existing_texture(path)?;
        let target = self.root().join(&relative);
        crate::picture::Picture::read(from).map_err(|error| PackageError::Invalid {
            path: from.to_path_buf(),
            reason: format!("is not a picture this build reads: {error}"),
        })?;
        let bytes = fs::read(from).map_err(|error| PackageError::io("read", from, &error))?;
        let backup = self.keep_texture_backup(&target)?;
        write_atomically(&target, &bytes)?;
        Ok(backup)
    }

    /// Copies a texture under the next free name in its own folder and answers the new path (U202).
    ///
    /// No record names the copy yet: it is a new asset a person may assign or move afterwards.
    pub fn duplicate_texture(&self, path: &str) -> Result<String, PackageError> {
        let relative = self.existing_texture(path)?;
        let source = self.root().join(&relative);
        let (folder, name) = match relative.rsplit_once('/') {
            Some((folder, name)) => (folder.to_owned(), name.to_owned()),
            None => (String::new(), relative.clone()),
        };
        let bytes = fs::read(&source).map_err(|error| PackageError::io("read", &source, &error))?;
        let free = free_texture_name(&self.root().join(&folder), &name)
            .map_err(|reason| PackageError::Invalid { path: self.root().to_path_buf(), reason })?;
        let new_relative = format!("{folder}/{free}");
        let target = self.root().join(&new_relative);
        write_atomically(&target, &bytes)?;
        Ok(new_relative)
    }

    /// Removes a texture no record of `library` names, keeping its bytes as a sibling backup (U202).
    ///
    /// A texture a record still names is refused with the record's id and name, so deleting never
    /// leaves a dead link; the file is moved aside as `<name>.bak` rather than destroyed, which
    /// takes it out of the listing (only `.png` files are listed) and keeps it recoverable.
    pub fn delete_texture(&self, library: &Library, path: &str) -> Result<PathBuf, PackageError> {
        let relative = self.existing_texture(path)?;
        for record in library.records() {
            let named = record.base().is_some_and(|base| {
                base.decor().is_some_and(|decor| decor.picture() == relative)
                    || base.normal_map().is_some_and(|normal| normal.picture() == relative)
            }) || record.light_block().and_then(crate::Light::mask) == Some(relative.as_str());
            if named {
                return Err(PackageError::Invalid {
                    path: self.library_path(),
                    reason: format!(
                        "material {} (`{}`) names the texture `{relative}`; clear its slot before deleting it",
                        record.id(),
                        record.name()
                    ),
                });
            }
        }
        let target = self.root().join(&relative);
        let backup = self.keep_texture_backup(&target)?;
        fs::rename(&target, &backup).map_err(|error| PackageError::io("move", &target, &error))?;
        Ok(backup)
    }

    /// The library-relative path of an existing texture file, refused when it is not one (U202).
    pub(crate) fn existing_texture(&self, path: &str) -> Result<String, PackageError> {
        let trimmed = path.trim();
        let Some(safe) = safe_relative(trimmed) else {
            return Err(PackageError::Invalid {
                path: self.root().to_path_buf(),
                reason: format!("`{path}` is not a relative texture path"),
            });
        };
        if !trimmed.starts_with(&format!("{TEXTURES_DIR}/")) {
            return Err(PackageError::Invalid {
                path: self.root().to_path_buf(),
                reason: format!("`{path}` is not under {TEXTURES_DIR}/"),
            });
        }
        if !self.root().join(safe).is_file() {
            return Err(PackageError::Invalid {
                path: self.root().join(safe),
                reason: "the texture file is not there".to_owned(),
            });
        }
        Ok(trimmed.to_owned())
    }

    /// The `textures/…` path `target` names for the file at `old_relative`: a bare name stays in the
    /// old folder (`wood2` → `.png`), a `folder/name.png` path moves it under that folder (U202).
    pub(crate) fn texture_target(&self, old_relative: &str, target: &str) -> Result<String, PackageError> {
        let trimmed = target.trim();
        let invalid = |reason: String| PackageError::Invalid { path: self.root().to_path_buf(), reason };
        if trimmed.is_empty() || trimmed.contains(['\\', '\0']) || trimmed.starts_with('/') {
            return Err(invalid(format!("`{target}` is not a file name or a folder path under {TEXTURES_DIR}/")));
        }
        let (folder, name) = match trimmed.rsplit_once('/') {
            Some((folder, name)) => (Some(folder), name),
            None => (None, trimmed),
        };
        if name.is_empty() || name == "." || name == ".." {
            return Err(invalid(format!("`{target}` names no file")));
        }
        let file_name = if name.to_ascii_lowercase().ends_with(".png") {
            name.to_owned()
        } else if !name.contains('.') {
            format!("{name}.png")
        } else {
            return Err(invalid(format!("`{target}` must be a PNG file name")));
        };
        let new_folder = match folder {
            Some(folder) => {
                if folder.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part != part.trim()) {
                    return Err(invalid(format!("`{target}` is not a clean folder path under {TEXTURES_DIR}/")));
                }
                format!("{TEXTURES_DIR}/{folder}")
            }
            None => old_relative.rsplit_once('/').map(|(folder, _)| folder.to_owned()).unwrap_or_default(),
        };
        let new_relative = format!("{new_folder}/{file_name}");
        if new_relative.chars().count() > crate::material::MAX_PICTURE_CHARS {
            return Err(invalid(format!("`{new_relative}` is a longer picture path than a record may carry")));
        }
        Ok(new_relative)
    }

    /// Moves the current bytes of `target` into the next free sibling backup name and answers it.
    fn keep_texture_backup(&self, target: &Path) -> Result<PathBuf, PackageError> {
        let bytes = fs::read(target).map_err(|error| PackageError::io("read", target, &error))?;
        let parent = target.parent().unwrap_or(self.root());
        let name = target.file_name().and_then(|name| name.to_str()).unwrap_or("texture.png");
        let stem = Path::new(name).file_stem().and_then(|stem| stem.to_str()).unwrap_or("texture");
        let extension = Path::new(name).extension().and_then(|extension| extension.to_str()).unwrap_or("png");
        for copy in 1..=crate::store::MAX_PICTURE_COPIES {
            let backup_name =
                if copy == 1 { format!("{stem}.{extension}.bak") } else { format!("{stem}.{extension}.{copy}.bak") };
            let candidate = parent.join(backup_name);
            if !candidate.exists() {
                write_atomically(&candidate, &bytes)?;
                return Ok(candidate);
            }
        }
        Err(PackageError::Invalid {
            path: parent.to_path_buf(),
            reason: format!("{stem}.{extension} already has the most backups this build writes beside it"),
        })
    }
}

/// The next free copy name of `name` in `folder`: `oak.png`, `oak-2.png`, `oak-3.png` (U202).
pub(crate) fn free_texture_name(folder: &Path, name: &str) -> Result<String, String> {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|stem| stem.to_str()).unwrap_or("texture");
    let extension = path.extension().and_then(|extension| extension.to_str()).unwrap_or("png");
    for copy in 1..=crate::store::MAX_PICTURE_COPIES {
        let candidate =
            if copy == 1 { format!("{stem}-copy.{extension}") } else { format!("{stem}-copy-{copy}.{extension}") };
        if !folder.join(&candidate).exists() {
            return Ok(candidate);
        }
    }
    Err(format!("{folder:?} already holds the most copies of {name} this build writes"))
}

/// Reads and validates one stored ZIP library archive, returning its entries without writing.
pub(crate) fn read_archive_entries(archive: &Path) -> Result<Vec<(String, Vec<u8>)>, PackageError> {
    let metadata = fs::metadata(archive).map_err(|error| PackageError::io("read", archive, &error))?;
    if metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(PackageError::Invalid {
            path: archive.to_path_buf(),
            reason: format!("the archive is {} bytes; the limit is {MAX_ARCHIVE_BYTES}", metadata.len()),
        });
    }
    let bytes = fs::read(archive).map_err(|error| PackageError::io("read", archive, &error))?;
    let entries =
        zip_entries(&bytes).map_err(|reason| PackageError::Invalid { path: archive.to_path_buf(), reason })?;
    if !entries.iter().any(|(name, _)| name == LIBRARY_FILE) {
        return Err(PackageError::Invalid {
            path: archive.to_path_buf(),
            reason: format!("the archive holds no {LIBRARY_FILE}"),
        });
    }
    for (name, _) in &entries {
        let allowed = name == LIBRARY_FILE || name.starts_with(&format!("{TEXTURES_DIR}/"));
        if !allowed || safe_relative(name).is_none() {
            return Err(PackageError::Invalid {
                path: archive.to_path_buf(),
                reason: format!("the archive entry `{name}` is not part of the library package layout"),
            });
        }
    }
    Ok(entries)
}

/// Removes the files a failed package wrote, ignoring a removal failure.
fn cleanup(paths: &[PathBuf]) {
    for path in paths {
        let _ = fs::remove_file(path);
    }
}

/// Packs entries into a standard ZIP archive with the stored method (no compression).
fn zip_stored(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_bytes = name.as_bytes();
        let flags: u16 = 0x0800;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&flags.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&flags.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    out.extend_from_slice(&central);
    let count = entries.len() as u16;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Reads the stored entries of a ZIP archive from its central directory, verifying CRC32.
fn zip_entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let last_start = bytes.len().saturating_sub(22);
    let end = (bytes.len().saturating_sub(22 + 65_535)..=last_start)
        .rev()
        .find(|&at| bytes.get(at..at + 4) == Some(&0x0605_4b50u32.to_le_bytes()))
        .ok_or_else(|| "not a ZIP archive: no end-of-central-directory record".to_owned())?;
    let field = |at: usize| -> Result<u32, String> {
        bytes
            .get(at..at + 4)
            .map(|slice| u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
            .ok_or_else(|| "truncated ZIP archive".to_owned())
    };
    let total = bytes.get(end + 10..end + 12).map(|s| u16::from_le_bytes([s[0], s[1]])).unwrap_or(0) as usize;
    if total > MAX_ARCHIVE_ENTRIES {
        return Err(format!("the archive holds {total} entries; the limit is {MAX_ARCHIVE_ENTRIES}"));
    }
    let cd_size = field(end + 12)? as usize;
    let cd_offset = field(end + 16)? as usize;
    let cd_end = cd_offset.checked_add(cd_size).ok_or_else(|| "ZIP central directory overflows".to_owned())?;
    if cd_end > bytes.len() {
        return Err("the ZIP central directory lies outside the file".to_owned());
    }
    let mut at = cd_offset;
    let mut out = Vec::with_capacity(total);
    for _ in 0..total {
        if bytes.get(at..at + 4) != Some(&0x0201_4b50u32.to_le_bytes()) {
            return Err("a ZIP central-directory entry has a bad signature".to_owned());
        }
        let read_u16 = |offset: usize| -> Result<u16, String> {
            bytes
                .get(at + offset..at + offset + 2)
                .map(|s| u16::from_le_bytes([s[0], s[1]]))
                .ok_or_else(|| "truncated ZIP central directory".to_owned())
        };
        let method = read_u16(10)?;
        if method != 0 {
            return Err(format!(
                "the archive entry uses ZIP compression method {method}; only stored entries are read"
            ));
        }
        let crc = field(at + 16)?;
        let compressed = field(at + 20)? as usize;
        let uncompressed = field(at + 24)? as usize;
        let name_len = read_u16(28)? as usize;
        let extra_len = read_u16(30)? as usize;
        let comment_len = read_u16(32)? as usize;
        let local_offset = field(at + 42)? as usize;
        let name_bytes = bytes.get(at + 46..at + 46 + name_len).ok_or_else(|| "truncated ZIP entry name".to_owned())?;
        let name = std::str::from_utf8(name_bytes).map_err(|_| "a ZIP entry name is not UTF-8".to_owned())?.to_owned();
        if compressed != uncompressed {
            return Err(format!("the ZIP entry `{name}` has mismatched sizes"));
        }
        if name.ends_with('/') {
            // A directory entry; nothing to extract.
        } else {
            if bytes.get(local_offset..local_offset + 4) != Some(&0x0403_4b50u32.to_le_bytes()) {
                return Err(format!("the ZIP entry `{name}` has a bad local header"));
            }
            let local_name = local_offset + 30;
            let local_name_len = bytes
                .get(local_name - 4..local_name - 2)
                .map(|s| u16::from_le_bytes([s[0], s[1]]) as usize)
                .ok_or_else(|| format!("the ZIP entry `{name}` has a truncated header"))?;
            let local_extra = bytes
                .get(local_name - 2..local_name)
                .map(|s| u16::from_le_bytes([s[0], s[1]]) as usize)
                .ok_or_else(|| format!("the ZIP entry `{name}` has a truncated header"))?;
            let data_start = local_name
                .checked_add(local_name_len)
                .and_then(|at| at.checked_add(local_extra))
                .ok_or_else(|| "ZIP entry offset overflows".to_owned())?;
            let data_end = data_start.checked_add(compressed).ok_or_else(|| "ZIP entry overflows".to_owned())?;
            let data = bytes
                .get(data_start..data_end)
                .ok_or_else(|| format!("the ZIP entry `{name}` lies outside the file"))?;
            if crc32(data) != crc {
                return Err(format!("the ZIP entry `{name}` fails its CRC32 check"));
            }
            out.push((name, data.to_vec()));
        }
        at += 46 + name_len + extra_len + comment_len;
        if at > cd_end {
            return Err("the ZIP central directory ends mid-entry".to_owned());
        }
    }
    Ok(out)
}

/// The standard ZIP CRC32 of `data`.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::catalog::{Catalog, Connection, LibraryInfo, LibraryKind};
    use crate::id::MaterialId;
    use crate::light::Light;
    use crate::material::{Base, Decor, Material, MaterialError, Turns};
    use crate::textures::TextureSlot;
    use units::Length;

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn scratch(name: &str) -> Store {
        Store::at(testkit::scratch_dir(&format!("materials-package-{name}")))
    }

    fn write_png(path: &Path, pixel: [u8; 4]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("the textures folder");
        }
        let file = fs::File::create(path).expect("a fresh file");
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("a PNG header");
        writer.write_image_data(&pixel).expect("the pixel");
    }

    fn board() -> Material {
        let decor = Decor::new("textures/oak.png", millimetres(600), Turns::ALONG).expect("a decor");
        let base = Base::matte([0.62, 0.42, 0.22])
            .expect("a board")
            .with_decor(Some(decor))
            .with_normal_map("textures/oak-normal.png", 0.8)
            .expect("a normal map");
        Material::of_base(id(1), "Oak", base).expect("a record").with_group("Wood/Veneer").expect("a folder")
    }

    fn store_with_board(name: &str) -> (Store, Library) {
        let store = scratch(name);
        write_png(&store.textures().join("oak.png"), [120, 80, 50, 255]);
        write_png(&store.textures().join("oak-normal.png"), [128, 128, 255, 255]);
        let library = Library::new([board()]).expect("one record").with_folder("Wood/Veneer").expect("a folder");
        store.write(&library).expect("the library writes");
        (store, library)
    }

    #[test]
    fn save_as_writes_one_self_contained_folder_package_and_refuses_a_conflicting_target() {
        let (store, library) = store_with_board("save-as");
        let parent = testkit::scratch_dir("materials-package-save-as-out");
        let target = parent.join("shared-library");
        let packaged = store.save_package_as(&library, &target).expect("the package writes");
        assert_eq!(packaged.path, target);
        assert_eq!((packaged.records, packaged.pictures), (1, 2));
        assert!(target.join(LIBRARY_FILE).is_file());
        assert!(target.join("textures/oak.png").is_file());
        assert!(target.join("textures/oak-normal.png").is_file());
        let read = Store::at(&target).read().expect("the package reads by the same reader");
        assert_eq!(read, library, "the package carries the same records and folders");
        assert_eq!(read.folders(), ["Wood".to_owned(), "Wood/Veneer".to_owned()]);

        let conflict = store.save_package_as(&library, &target).expect_err("a target with a library is refused");
        assert!(matches!(conflict, PackageError::Conflict { .. }), "{conflict}");
        assert!(target.join("textures/oak.png").is_file(), "the existing package is untouched");
        assert!(
            !parent.join(".library.json.tmp").exists() && !parent.join(".shared-library.tmp").exists(),
            "no temporary file is left behind"
        );
    }

    #[test]
    fn archive_export_and_import_use_the_same_package_layout_and_refuse_a_damaged_archive() {
        let (store, library) = store_with_board("archive");
        let folder = testkit::scratch_dir("materials-package-archive-out");
        let archive = folder.join("shop-library.zip");
        let packaged = store.export_archive(&library, &archive).expect("the archive writes");
        assert_eq!((packaged.records, packaged.pictures), (1, 2));
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926, "standard ZIP CRC32");
        let bytes = fs::read(&archive).expect("the archive file");
        let names: Vec<String> =
            zip_entries(&bytes).expect("the archive reads").into_iter().map(|(name, _)| name).collect();
        assert_eq!(
            names,
            ["library.json", "textures/oak-normal.png", "textures/oak.png"],
            "the archive holds the same flat layout, no hidden index"
        );
        let restored_folder = folder.join("restored");
        let (restored_store, restored) =
            Store::extract_archive(&archive, &restored_folder).expect("the archive imports");
        assert_eq!(restored, library, "the imported package reads back as the same library");
        assert_eq!(restored_store.read().expect("the extracted library"), library);
        assert!(restored_folder.join("textures/oak.png").is_file());

        let conflict = Store::extract_archive(&archive, &restored_folder).expect_err("existing target refused");
        assert!(matches!(conflict, PackageError::Conflict { .. }), "{conflict}");

        // A corrupted entry fails its CRC before anything is extracted.
        let mut damaged = bytes.clone();
        let data = b"textures/oak.png";
        let at = damaged.windows(data.len()).position(|w| w == data).expect("the entry name") + data.len();
        damaged[at] ^= 0xFF;
        let bad = folder.join("damaged.zip");
        fs::write(&bad, &damaged).expect("the damaged archive");
        let refusal = Store::extract_archive(&bad, &folder.join("bad-out")).expect_err("the CRC refuses it");
        assert!(refusal.to_string().contains("CRC32"), "{refusal}");
        assert!(!folder.join("bad-out/library.json").exists(), "a broken archive extracts nothing");

        // A traversal entry is refused by name.
        let traversal =
            zip_stored(&[("../evil.txt".to_owned(), b"x".to_vec()), (LIBRARY_FILE.to_owned(), b"{}".to_vec())]);
        let traversal_path = folder.join("traversal.zip");
        fs::write(&traversal_path, traversal).expect("the hostile archive");
        let refusal = Store::extract_archive(&traversal_path, &folder.join("traversal-out")).expect_err("refused");
        assert!(refusal.to_string().contains("../evil.txt"), "{refusal}");
        assert!(!folder.join("evil.txt").exists());
    }

    #[test]
    fn rename_folder_moves_nested_records_and_keeps_the_tree_whole() {
        let (store, library) = store_with_board("rename-folder");
        let moved = library.rename_folder("Wood", "Timber/Panels").expect("the move succeeds");
        let record = moved.get(id(1)).expect("the record");
        assert_eq!(record.group(), Some("Timber/Panels/Veneer"));
        assert_eq!(
            moved.folders(),
            ["Timber".to_owned(), "Timber/Panels".to_owned(), "Timber/Panels/Veneer".to_owned()]
        );
        store.write_keeping_backup(&moved).expect("the rename writes with a backup");
        assert_eq!(store.read().expect("reads").get(id(1)).and_then(Material::group), Some("Timber/Panels/Veneer"));
        let original = library.rename_folder("Wood", "Wood/Inner").expect_err("cannot move into itself");
        assert!(matches!(original, MaterialError::FolderName { .. }), "{original}");
        let taken = library.rename_folder("Wood", "Wood").expect("same path is a no-op");
        assert_eq!(taken, library);
        assert!(library.rename_folder("Nope", "Other").is_err());
    }

    #[test]
    fn nested_folder_creation_and_record_move_round_trip_in_the_file() {
        let store = scratch("nested-folders");
        write_png(&store.textures().join("oak.png"), [120, 80, 50, 255]);
        write_png(&store.textures().join("oak-normal.png"), [128, 128, 255, 255]);
        let library = Library::new([board()])
            .expect("one record")
            .with_folder("Wood/Veneer")
            .expect("parents are listed")
            .with_folder("Metal/Brushed")
            .expect("an empty nested folder");
        store.write(&library).expect("writes");
        let read = store.read().expect("reads");
        assert_eq!(read, library);
        assert_eq!(
            read.folders(),
            ["Metal".to_owned(), "Metal/Brushed".to_owned(), "Wood".to_owned(), "Wood/Veneer".to_owned()]
        );
    }

    #[test]
    fn rename_texture_rewrites_record_paths_atomically_with_a_backup() {
        let (store, library) = store_with_board("rename-texture");
        let original = fs::read(store.library_path()).expect("the old file");
        let (renamed_path, rewritten, edited) =
            store.rename_texture(&library, "textures/oak.png", "oak-dark").expect("the rename succeeds");
        assert_eq!(renamed_path, "textures/oak-dark.png");
        assert!(edited.backup.as_deref().is_some_and(|path| path.is_file()), "the old library is kept");
        assert_eq!(fs::read(edited.backup.expect("backup")).expect("the backup"), original);
        let record = rewritten.get(id(1)).expect("the record");
        let base = record.base().expect("a base");
        assert_eq!(base.decor().map(Decor::picture), Some("textures/oak-dark.png"));
        assert_eq!(base.normal_map().map(|normal| normal.picture()), Some("textures/oak-normal.png"));
        assert!(store.textures().join("oak-dark.png").is_file());
        assert!(!store.textures().join("oak.png").exists());
        assert_eq!(store.read().expect("the file reads").get(id(1)), Some(record));
        assert!(!store.textures().join(".oak-dark.png.tmp").exists());

        // A conflict or a bad name writes nothing.
        write_png(&store.textures().join("taken.png"), [1, 2, 3, 255]);
        let conflict = store
            .rename_texture(&rewritten, "textures/oak-dark.png", "taken")
            .expect_err("an existing file is refused");
        assert!(matches!(conflict, PackageError::Conflict { .. }), "{conflict}");
        assert!(store.textures().join("oak-dark.png").is_file(), "the old file stays after a refusal");
        assert!(store.rename_texture(&rewritten, "textures/oak-dark.png", "../oak.png").is_err());
        // A relative path under `textures/` moves the file into that folder, creating it.
        let (moved, moved_library, _) =
            store.rename_texture(&rewritten, "textures/oak-dark.png", "wallpaper/oak-fine").expect("a move");
        assert_eq!(moved, "textures/wallpaper/oak-fine.png");
        assert!(store.textures().join("wallpaper/oak-fine.png").is_file());
        assert!(!store.textures().join("oak-dark.png").exists());
        assert_eq!(
            moved_library.get(id(1)).and_then(Material::base).and_then(Base::decor).map(Decor::picture),
            Some("textures/wallpaper/oak-fine.png"),
            "the record follows the move"
        );
        assert!(store.rename_texture(&moved_library, "textures/wallpaper/oak-fine.png", "x.jpg").is_err());
        assert!(store.rename_texture(&rewritten, "textures/oak-dark.png", "x.jpg").is_err());
    }

    #[test]
    fn replace_duplicate_and_delete_textures_keep_links_and_bytes_recoverable() {
        let (store, library) = store_with_board("texture-ops");
        let target = store.textures().join("oak.png");
        let original = fs::read(&target).expect("the old picture");
        let fresh = testkit::scratch_dir("materials-replace-source").join("stripes.png");
        write_png(&fresh, [9, 8, 7, 255]);

        // Replacing keeps the old bytes beside the file and leaves the record's path readable.
        let backup = store.replace_texture("textures/oak.png", &fresh).expect("the replace succeeds");
        assert_eq!(fs::read(&backup).expect("the backup"), original, "the old picture is kept byte for byte");
        assert_eq!(fs::read(&target).expect("the new picture"), fs::read(&fresh).expect("the source"));
        assert_eq!(
            library.get(id(1)).and_then(Material::base).and_then(Base::decor).map(Decor::picture),
            Some("textures/oak.png")
        );
        assert!(
            !store.texture_files().iter().any(|path| path.ends_with(".bak")),
            "a backup is not listed as a texture"
        );
        let not_png = testkit::scratch_dir("materials-replace-bad").join("bad.png");
        fs::write(&not_png, b"not a png").expect("a bogus file");
        assert!(store.replace_texture("textures/oak.png", &not_png).is_err(), "a non-picture is refused");
        assert_eq!(fs::read(&target).expect("untouched after a refusal"), fs::read(&fresh).expect("source"));

        // Duplicating copies under the next free name; nothing names the copy yet.
        let copy = store.duplicate_texture("textures/oak.png").expect("a duplicate");
        assert_eq!(copy, "textures/oak-copy.png");
        assert_eq!(
            fs::read(store.textures().join("oak-copy.png")).expect("the copy"),
            fs::read(&target).expect("source")
        );
        let second = store.duplicate_texture("textures/oak.png").expect("a second duplicate");
        assert_ne!(second, copy, "each duplicate takes a fresh name");

        // Deleting a texture a record names is refused with the record named; an unreferenced copy is
        // removed from the listing and kept as a backup.
        let refusal = store.delete_texture(&library, "textures/oak.png").expect_err("still named");
        assert!(refusal.to_string().contains("material 1"), "{refusal}");
        assert!(target.is_file(), "the refused delete leaves the file");
        let kept = store.delete_texture(&library, &copy).expect("the copy is unreferenced");
        assert!(kept.is_file(), "the bytes stay recoverable as a backup");
        assert!(!store.textures().join("oak-copy.png").exists(), "the copy is gone from the listing");
    }

    #[test]
    fn the_catalog_indexes_textures_of_every_library_with_their_linked_slots() {
        let (store, _) = store_with_board("texture-assets");
        let external = testkit::scratch_dir("materials-textures-external").join("set");
        fs::create_dir_all(external.join("textures/veneer")).expect("the external textures folder");
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = Base::new([0.5, 0.4, 0.3], Some(decor), 1.0, 0.0, 1.5, 0.0, [0.0; 3])
            .expect("a board")
            .with_normal_map("textures/oak.png", 1.0)
            .expect("the same picture as a normal map");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let light = Light::colour([1.0, 1.0, 1.0], 2.0)
            .expect("a light")
            .with_mask(Some("textures/emblem.png"))
            .expect("a mask");
        let lamp = Material::light(id(2), "Lamp", light).expect("a Light record");
        let library = Library::new([record, lamp]).expect("two records");
        store.write(&library).expect("the library");
        write_png(&store.textures().join("emblem.png"), [255, 255, 255, 255]);
        write_png(&store.textures().join("loose.png"), [1, 2, 3, 255]);
        let external_store = Store::at(&external);
        external_store
            .write(&Library::new(Vec::<Material>::new()).expect("an empty library"))
            .expect("the external file");
        write_png(&external.join("textures/veneer/rift.png"), [4, 5, 6, 255]);
        fs::create_dir_all(external.join("textures")).expect("the folder");
        write_png(&external.join("textures/veneer/rift.png"), [4, 5, 6, 255]);
        store
            .write_connections(&[Connection::new("Oak set", &external, 2_000_000).expect("a connection")])
            .expect("the connections");
        let catalog = Catalog::open(Some(&store)).expect("the catalog opens");
        let assets = catalog.texture_assets();
        let workspace = assets
            .iter()
            .find(|asset| asset.path() == "textures/oak.png" && asset.kind() == &LibraryKind::Workspace)
            .expect("the workspace oak");
        assert!(workspace.editable(), "the workshop's own texture is editable");
        let decor_link = workspace.links().iter().find(|link| link.slot == TextureSlot::Decor).expect("a decor link");
        let normal_link =
            workspace.links().iter().find(|link| link.slot == TextureSlot::Normal).expect("a normal link");
        assert_eq!(decor_link.material, id(1), "the same picture is a decor and a normal map by slot");
        assert_eq!(normal_link.material, id(1));
        let mask = assets
            .iter()
            .find(|asset| asset.path() == "textures/emblem.png" && asset.kind() == &LibraryKind::Workspace)
            .expect("the Light's mask");
        assert!(mask.links().iter().any(|link| link.slot == TextureSlot::Mask && link.material == id(2)));
        let loose = assets
            .iter()
            .find(|asset| asset.path() == "textures/loose.png" && asset.kind() == &LibraryKind::Workspace)
            .expect("an unreferenced picture is still an asset");
        assert!(loose.links().is_empty(), "and carries no role of its own");
        let veneer = assets
            .iter()
            .find(|asset| {
                asset.path() == "textures/veneer/rift.png"
                    && asset.kind() == &LibraryKind::External { path: external.clone() }
            })
            .expect("a texture in an external subfolder");
        assert_eq!((veneer.folder(), veneer.name()), ("veneer", "rift.png"));
        assert!(!veneer.editable(), "an external library's textures are read-only");
        assert!(assets.iter().any(|asset| asset.kind() == &LibraryKind::Standard), "the embedded pictures are listed");
        let picture = catalog
            .texture_picture(veener_source(&catalog), "textures/veneer/rift.png")
            .expect("the picture decodes")
            .expect("a picture");
        assert_eq!((picture.width(), picture.height()), (1, 1));
    }

    /// The source index of the first external library, for a test that decodes one of its pictures.
    fn veener_source(catalog: &Catalog) -> usize {
        catalog
            .sources()
            .find(|info| matches!(info.kind(), LibraryKind::External { .. }))
            .map(LibraryInfo::index)
            .unwrap_or(0)
    }

    #[test]
    fn rename_connection_updates_the_name_and_refuses_a_duplicate_or_unknown_target() {
        let store = scratch("rename-connection");
        let external = testkit::scratch_dir("materials-package-external").join("set");
        let connections = [
            Connection::new("Oak set", &external, 2_000_000).expect("a connection"),
            Connection::new("Other", external.join("other"), 3_000_000).expect("a connection"),
        ];
        store.write_connections(&connections).expect("connections write");
        let renamed = store.rename_connection(&external, "  Kitchen oak  ").expect("the rename succeeds");
        assert_eq!(renamed[0].name(), "Kitchen oak");
        assert_eq!(store.read_connections().expect("reads")[0].name(), "Kitchen oak");
        let duplicate = store.rename_connection(&external, "Other").expect_err("duplicate name refused");
        assert!(duplicate.to_string().contains("already named"), "{duplicate}");
        let unknown = store.rename_connection(Path::new("/not/connected"), "X").expect_err("unknown path refused");
        assert!(unknown.to_string().contains("not a connected library"), "{unknown}");
        assert!(store.rename_connection(&external, "   ").is_err(), "blank name refused");
    }
}
