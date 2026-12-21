//! The scene file: an envelope around the document, its container and its atomic writer.
//!
//! A saved scene is one binary container with the extension in [`EXTENSION`]: a header and an entry
//! table in front of the envelope's JSON and the meshes the document owns ([`container`]). The
//! envelope owns the format identity and its version, carries the serialized [`Project`] as its only
//! document payload, and preserves top-level sections it does not understand so an older build never
//! destroys a newer build's data. The document keeps its own schema version in [`model`], and that
//! version is the only one this build reads: a file from any other build is a readable error, never a
//! migration.
//!
//! The crate is deliberately below `engine` and `ui`: saving and loading are file operations on
//! data, and a headless job or the assistant needs them without a window. The contract is
//! specified in `docs/domain/scene-file.md`.
//!
//! What the file never stores — order data, the material catalogue, derived meshes, diagnostics,
//! undo history, selection and viewport state — is enforced by the document model, not by this
//! crate: the envelope can only serialize a [`Project`].
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use model::{PanelMaterialDefaults, Project};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use units::Length;

mod assets;
pub mod container;
mod part;
pub use container::{ASSET_PREFIX, Container, ContainerError, DIGEST_CHARS, LAYOUT, MAGIC, SCENE_ENTRY};
pub use part::{PartError, check_part, parse_part, read_part};

/// The value of the envelope's `format` field.
///
/// It names a contract rather than a brand: the only job of this string is to reject a foreign JSON
/// before a document is parsed, and an `owner.thing` spelling keeps that check strong through any
/// rename of the product (ADR 0135).
pub const FORMAT: &str = "furniture.scene";

/// The file extension a scene file carries, without the dot.
///
/// This one follows the product, because it is what a person reads in a file manager and what the
/// open dialog filters by.
pub const EXTENSION: &str = "z3l";

/// The envelope version this build writes and understands.
///
/// It versions the framing: the envelope keys and the document key. The container that carries the
/// envelope has its own layout number ([`LAYOUT`]), and the document its own schema.
pub const FORMAT_VERSION: u32 = 2;

/// Largest scene file this build reads, so a hostile file cannot force an unbounded allocation.
pub const MAX_SCENE_BYTES: u64 = 1 << 30;

/// How much of a scene file one read step asks the operating system for.
///
/// A kitchen is tens of megabytes: one read of the whole file reports no progress and cannot stop at
/// the next step when the person cancels, while chunks keep both answers cheap (X156).
const READ_CHUNK_BYTES: usize = 256 * 1024;

/// What a staged scene read is doing now.
///
/// The enum is the reader's own vocabulary: the shell adds its preparation stage beside it, and one
/// callback carries the answer to whatever surface paints the wait (X156).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadStage {
    /// Raw bytes are being read from the file.
    Reading {
        /// How many bytes have been read so far.
        bytes: u64,
        /// The file's own size from metadata, when the file stated one.
        total: Option<u64>,
    },
    /// The bytes are in memory and the container, envelope and assets are being decoded.
    Decoding,
}

/// The lap an overlay front takes past the opening when a scene carries no number of its own.
///
/// Fourteen millimetres is the factory's number this build knows. A workshop's own numbers live in
/// the standards file O2 lands, and until it does every scene written here carries this one;
/// `plan/debt.md` records the flip from the constant to that file (ADR 0240).
pub const DEFAULT_OVERLAY_LAP: Length = Length::from_micrometres(14_000);

/// The factory's numbers a scene carries, so a reopened file builds the parts it built before.
///
/// These are the *project's* numbers and not the workspace's: the theme and the language belong to a
/// person, a lap belongs to the piece of furniture, and a command that lays a front over the frame
/// reads it from the scene it is writing (ADR 0240). A file that carries no section answers this
/// build's defaults, which is the gap O2 closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SceneSettings {
    /// The lap an overlay front takes past the opening, in micrometres.
    pub overlay_lap: Length,
    /// The factory material defaults a newly created panel takes (U225, ADR 0391).
    #[serde(default, skip_serializing_if = "PanelMaterialDefaults::is_empty")]
    pub panel: PanelMaterialDefaults,
}

impl Default for SceneSettings {
    fn default() -> Self {
        Self { overlay_lap: DEFAULT_OVERLAY_LAP, panel: PanelMaterialDefaults::default() }
    }
}

/// A scene file that cannot be read, parsed or written.
#[derive(Debug, Error)]
pub enum SceneFileError {
    /// The file could not be read.
    #[error("cannot read {path}: {source}")]
    Read {
        /// The path that was read.
        path: PathBuf,
        /// The underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The file is larger than this build accepts.
    #[error(
        "{} is {bytes} bytes; the limit is {max}",
        path.as_deref().unwrap_or(Path::new("the scene")).display()
    )]
    TooLarge {
        /// The path that was read, when the bytes came from a file.
        path: Option<PathBuf>,
        /// The size on disk, or the length of the bytes handed over.
        bytes: u64,
        /// The supported maximum.
        max: u64,
    },
    /// The file could not be written.
    #[error("cannot write {path}: {source}")]
    Write {
        /// The path that was written.
        path: PathBuf,
        /// The underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The file is not a scene container, or one of its entries is broken.
    #[error(transparent)]
    Container(#[from] ContainerError),
    /// The file is not valid JSON for the envelope or the document.
    #[error("invalid scene JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// The envelope has no `format` field.
    #[error("not a scene file: the `format` field is missing")]
    MissingFormat,
    /// The envelope names another format.
    #[error("not a scene file: format `{found}` is not `{expected}`")]
    WrongFormat {
        /// The value found in the file.
        found: String,
        /// The value this build writes.
        expected: &'static str,
    },
    /// The envelope was written by a newer or otherwise unsupported build.
    #[error("unsupported scene format version {found}; this build supports {supported}")]
    UnsupportedFormatVersion {
        /// The version found in the file.
        found: u32,
        /// The version this build writes.
        supported: u32,
    },
    /// The document was written by another schema than this build reads.
    #[error("unsupported schema version {found}; this build supports {supported}")]
    UnsupportedSchemaVersion {
        /// The version found in the file, or a word saying it could not be read.
        found: String,
        /// The version this build writes.
        supported: u32,
    },
    /// A mesh object carries its payload inline instead of naming an asset.
    #[error("a scene stores a mesh as an asset, not inside the document")]
    MeshWithoutAsset,
    /// The document names an asset the container does not carry.
    #[error("the scene names the asset {digest}, and the file does not carry it")]
    MissingAsset {
        /// The digest the document names.
        digest: String,
    },
    /// An asset's bytes do not hash to the name it is stored under.
    #[error("the asset {digest} does not match its own bytes")]
    AssetDigestMismatch {
        /// The digest the document names.
        digest: String,
    },
    /// An asset is not a mesh payload.
    #[error("the asset {digest} is not a mesh: {source}")]
    AssetMesh {
        /// The digest the document names.
        digest: String,
        /// Why the bytes are not a mesh.
        source: model::MeshError,
    },
    /// A value nested deeper than this walk follows.
    #[error("the scene nests deeper than {limit} levels at depth {depth}")]
    TooDeep {
        /// The depth the walk reached.
        depth: usize,
        /// The deepest nesting this build reads.
        limit: usize,
    },
    /// The caller asked the read to stop before it finished.
    #[error("the scene read was cancelled")]
    Cancelled,
}

/// A loaded scene: the document, the factory's numbers, the scene's own material records and any
/// top-level sections this build does not understand.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneFile {
    document: Project,
    settings: SceneSettings,
    materials: Option<Value>,
    extra: BTreeMap<String, Value>,
}

/// The serialized envelope; only reading is derived, writing is explicit to borrow the parts.
#[derive(Deserialize)]
struct Envelope {
    #[serde(default)]
    format: Option<String>,
    format_version: u32,
    /// The document as it stands in the file: read as a value first, so the schema is checked
    /// before a field of some older layout is reported as a broken one (ADR 0096).
    document: Value,
    /// The factory's numbers, absent in a file written before they existed.
    #[serde(default)]
    settings: SceneSettings,
    /// The scene's own render-material records, absent when the scene wears the workshop's library.
    ///
    /// The section is additive and preserved by a build that does not know it, so the framing
    /// version does not move (U194). Its records are validated where a frame or a command reads
    /// them, because the envelope holds them as data and not as a renderer's type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    materials: Option<Value>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

/// The serialized envelope, borrowed from a [`SceneFile`].
#[derive(Serialize)]
struct EnvelopeRef<'a> {
    format: &'static str,
    format_version: u32,
    document: &'a Project,
    settings: &'a SceneSettings,
    #[serde(skip_serializing_if = "Option::is_none")]
    materials: &'a Option<Value>,
    #[serde(flatten)]
    extra: &'a BTreeMap<String, Value>,
}

impl SceneFile {
    /// Wraps a document that is about to be saved. No unknown sections are carried.
    ///
    /// The scene starts with this build's factory numbers, which is what a new piece of furniture
    /// is built with; [`SceneFile::with_settings`] is how a reopened scene keeps its own.
    pub fn new(document: Project) -> Self {
        Self { document, settings: SceneSettings::default(), materials: None, extra: BTreeMap::new() }
    }

    /// Carries the factory's numbers a scene was built with, so a save gives them back.
    pub fn with_settings(mut self, settings: SceneSettings) -> Self {
        self.settings = settings;
        self
    }

    /// Carries the scene's own render-material records, so a save gives them back (U194).
    pub fn with_materials(mut self, materials: Value) -> Self {
        self.materials = Some(materials);
        self
    }

    /// Carries top-level sections from a file that was loaded earlier, so a save of that scene
    /// gives them back unchanged.
    pub fn with_extra(mut self, extra: BTreeMap<String, Value>) -> Self {
        self.extra = extra;
        self
    }

    /// Parses and checks the bytes of a scene file.
    ///
    /// The container is validated first: its header, its entry table and the assets the envelope
    /// names. Only then is the envelope read, and the document is validated by its own deserializer.
    /// This function checks the framing: the format identity, the format version, the schema number
    /// and the sections it preserves.
    pub fn parse(bytes: &[u8]) -> Result<Self, SceneFileError> {
        if bytes.len() as u64 > MAX_SCENE_BYTES {
            return Err(SceneFileError::TooLarge { path: None, bytes: bytes.len() as u64, max: MAX_SCENE_BYTES });
        }
        let container = Container::parse(bytes)?;
        Self::parse_envelope(&container)
    }

    /// Parses the envelope entry of a validated container.
    ///
    /// The mesh assets are resolved into the document before the document is typed, so a scene whose
    /// mesh is missing or altered is refused here rather than losing a body (ADR 0096).
    fn parse_envelope(container: &Container) -> Result<Self, SceneFileError> {
        let text = std::str::from_utf8(container.scene()).map_err(|_| {
            SceneFileError::Json(serde::de::Error::custom("the scene container's envelope is not UTF-8"))
        })?;
        let envelope: Envelope = serde_json::from_str(text)?;
        let Some(format) = envelope.format else {
            return Err(SceneFileError::MissingFormat);
        };
        if format != FORMAT {
            return Err(SceneFileError::WrongFormat { found: format, expected: FORMAT });
        }
        if envelope.format_version != FORMAT_VERSION {
            return Err(SceneFileError::UnsupportedFormatVersion {
                found: envelope.format_version,
                supported: FORMAT_VERSION,
            });
        }
        // A document from another build says which build wrote it: the schema number is read
        // before the tree, so an older layout names its version instead of failing inside the first
        // field that moved (ADR 0096). The document's own reader refuses the same number, so every
        // door into a document answers this one sentence; here it also keeps the envelope's own
        // error, which does not read as broken JSON.
        let found = envelope.document.get("schema_version").and_then(Value::as_u64);
        if found != Some(u64::from(Project::CURRENT_SCHEMA_VERSION)) {
            return Err(SceneFileError::UnsupportedSchemaVersion {
                found: found.map_or_else(|| "missing".to_owned(), |version| version.to_string()),
                supported: Project::CURRENT_SCHEMA_VERSION,
            });
        }
        let document = assets::resolve(envelope.document, container)?;
        Ok(Self { document, settings: envelope.settings, materials: envelope.materials, extra: envelope.extra })
    }

    /// Reads and parses a scene file from disk.
    pub fn read(path: &Path) -> Result<Self, SceneFileError> {
        Self::read_reporting(path, &mut |_| {}, &|| false)
    }

    /// Reads and parses a scene file from disk, reporting its stages and stopping when `cancel` asks.
    ///
    /// The bytes arrive a bounded chunk at a time, so a large scene can report how far its read is and
    /// stop at the next chunk; once the bytes are in memory the reader reports [`ReadStage::Decoding`]
    /// before it validates the container and reads the document. A cancelled read returns
    /// [`SceneFileError::Cancelled`] and leaves nothing opened, so the shell can keep the scene it
    /// already had in front (X156).
    pub fn read_reporting(
        path: &Path,
        progress: &mut dyn FnMut(ReadStage),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Self, SceneFileError> {
        if cancel() {
            return Err(SceneFileError::Cancelled);
        }
        let metadata = fs::metadata(path).map_err(|source| SceneFileError::Read { path: path.to_owned(), source })?;
        let total = metadata.len();
        if total > MAX_SCENE_BYTES {
            return Err(SceneFileError::TooLarge { path: Some(path.to_owned()), bytes: total, max: MAX_SCENE_BYTES });
        }
        let mut file = File::open(path).map_err(|source| SceneFileError::Read { path: path.to_owned(), source })?;
        let mut bytes = Vec::new();
        if let Ok(capacity) = usize::try_from(total)
            && bytes.try_reserve_exact(capacity).is_err()
        {
            return Err(SceneFileError::Read {
                path: path.to_owned(),
                source: io::Error::new(io::ErrorKind::OutOfMemory, "the scene is too large to hold in memory"),
            });
        }
        let mut chunk = vec![0u8; READ_CHUNK_BYTES];
        let mut done = 0u64;
        progress(ReadStage::Reading { bytes: 0, total: Some(total) });
        loop {
            if cancel() {
                return Err(SceneFileError::Cancelled);
            }
            let read = match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(source) => return Err(SceneFileError::Read { path: path.to_owned(), source }),
            };
            done = done.saturating_add(read as u64);
            if done > MAX_SCENE_BYTES {
                return Err(SceneFileError::TooLarge {
                    path: Some(path.to_owned()),
                    bytes: done,
                    max: MAX_SCENE_BYTES,
                });
            }
            if bytes.try_reserve(read).is_err() {
                return Err(SceneFileError::Read {
                    path: path.to_owned(),
                    source: io::Error::new(io::ErrorKind::OutOfMemory, "the scene is too large to hold in memory"),
                });
            }
            bytes.extend_from_slice(chunk.get(..read).unwrap_or_default());
            progress(ReadStage::Reading { bytes: done, total: Some(total.max(done)) });
        }
        if cancel() {
            return Err(SceneFileError::Cancelled);
        }
        progress(ReadStage::Decoding);
        if cancel() {
            return Err(SceneFileError::Cancelled);
        }
        let parsed = Self::parse(&bytes)?;
        if cancel() {
            return Err(SceneFileError::Cancelled);
        }
        Ok(parsed)
    }

    /// A scene around a document this build built, with no sections it does not understand.
    ///
    /// It is how a fixture or a tool writes the same envelope the editor writes: one format, one
    /// version, one set of preserved sections — empty here because this build authored all of it.
    pub fn from_document(document: Project) -> Self {
        Self { document, settings: SceneSettings::default(), materials: None, extra: BTreeMap::new() }
    }

    /// The document carried by the file.
    pub const fn document(&self) -> &Project {
        &self.document
    }

    /// The factory's numbers the scene was built with.
    ///
    /// A file written before the section existed answers this build's defaults, so the number a
    /// command reads is always one number and never an `Option` the caller has to guess about.
    pub const fn settings(&self) -> SceneSettings {
        self.settings
    }

    /// Consumes the scene and returns its document.
    pub fn into_document(self) -> Project {
        self.document
    }

    /// The scene's own render-material records, when the scene carries any (U194).
    ///
    /// The value is the section as the file holds it: a list of records in the shape
    /// `library.json` writes, which stand in front of the workshop library for this scene alone.
    pub fn materials(&self) -> Option<&Value> {
        self.materials.as_ref()
    }

    /// Top-level sections this build does not understand, preserved for a newer build.
    pub const fn extra(&self) -> &BTreeMap<String, Value> {
        &self.extra
    }

    /// Serializes the scene as the bytes of one container file.
    ///
    /// The envelope is written as sorted JSON, one key per field, with a trailing newline; every
    /// baked mesh's payload becomes an entry named by its digest, so two nodes that carry the same
    /// mesh store it once and the document names it ([`container`]).
    pub fn to_bytes(&self) -> Result<Vec<u8>, SceneFileError> {
        let envelope = EnvelopeRef {
            format: FORMAT,
            format_version: FORMAT_VERSION,
            document: &self.document,
            settings: &self.settings,
            materials: &self.materials,
            extra: &self.extra,
        };
        let mut value = serde_json::to_value(&envelope)?;
        assets::strip(&mut value)?;
        let mut text = serde_json::to_string_pretty(&value)?;
        text.push('\n');
        let container = assets::of_document(&self.document)
            .try_fold(Container::new(text.into_bytes()), |container, (digest, blob)| {
                container.with_asset(&digest, blob)
            })?;
        Ok(container.to_bytes()?)
    }

    /// Writes the scene atomically: a temporary sibling is flushed and renamed over the target.
    ///
    /// A failure before the rename leaves the previous file untouched and removes the temporary
    /// file; the target is never truncated before the new content exists.
    pub fn write(&self, path: &Path) -> Result<(), SceneFileError> {
        let bytes = self.to_bytes()?;
        let temp = temp_path(path)?;
        write_and_rename(&temp, path, &bytes)
    }
}

/// The sibling path a save writes before renaming: `<name>.<extension>.tmp`.
fn temp_path(path: &Path) -> Result<PathBuf, SceneFileError> {
    let Some(name) = path.file_name() else {
        return Err(SceneFileError::Write {
            path: path.to_owned(),
            source: io::Error::new(io::ErrorKind::InvalidInput, "the scene path has no file name"),
        });
    };
    let mut temp = name.to_os_string();
    temp.push(".tmp");
    Ok(path.with_file_name(temp))
}

/// Writes `bytes` to `temp`, syncs it and renames it over `target`.
fn write_and_rename(temp: &Path, target: &Path, bytes: &[u8]) -> Result<(), SceneFileError> {
    let mut file = File::create(temp).map_err(|source| write_failure(temp, source))?;
    if let Err(source) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(temp);
        return Err(write_failure(temp, source));
    }
    drop(file);
    if let Err(source) = fs::rename(temp, target) {
        let _ = fs::remove_file(temp);
        return Err(write_failure(target, source));
    }
    Ok(())
}

fn write_failure(path: &Path, source: io::Error) -> SceneFileError {
    SceneFileError::Write { path: path.to_owned(), source }
}
