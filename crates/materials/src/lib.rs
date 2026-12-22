//! The render's material base: what a surface a workshop buys is made of.
//!
//! This crate is the **renderer's** library and not the workshop's catalogue. A workshop names
//! materials in its nomenclature — a chipboard, a glass, a veneer, a lacquer — and a record there
//! points at one record here by [`MaterialId`] (`docs/domain/nomenclature.md` §7, task O16). The
//! render reads only this library, so it can be lifted into another project with its file and its
//! pictures and draw the same surfaces there.
//!
//! The vocabulary follows the renderers people already use (V-Ray, Cycles): a record is a **base** —
//! the albedo and its decor, roughness, metallic, ior, transmission and absorption — and at most one
//! **coat**, a clear dielectric layer with a weight, a gloss in percent and its own ior (ADR 0243).
//! Veneer is a base with a decor, patina is a base, and lacquer is the coat: three words, two places,
//! no record per combination.
//!
//! ```text
//! <the workshop's settings folder>
//!   settings.json          the workspace (the shell's own file)
//!   library.json           this library: one record per material
//!   textures/oak.png       the picture a decor is faced with, at a relative path
//! ```
//!
//! The folder is watched and read whole the way the nomenclature directory is: [`Store`] reads one
//! validated [`Library`] or refuses with a sentence naming the record and the file, and a picture is
//! an ordinary file a person replaces — no hash pins it, unlike the part documents of a package
//! (ADR 0149), because a decor is replaced and not versioned.
//!
//! Numbers are the frame's: a length is [`units::Length`] in micrometres and is written in the file
//! as `…_um`, a colour is linear RGB in `0..=1` like the scene file's light colours, and a gloss is
//! a percent of 0 to 100. The one conversion this crate owns is the file's own: nothing here knows
//! about a document, a scene, a frame or a GPU.
//!
//! Changes when: what a material a shop can name is made of changes, or where its file and its
//! pictures live.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod catalog;
mod edit;
mod emboss;
mod generator;
mod id;
mod library;
mod light;
mod material;
mod ops;
mod package;
mod picture;
mod roughness;
mod standard;
mod store;
mod textures;
mod wire;

pub use catalog::{
    Catalog, Connection, FIRST_EXTERNAL_BASE, LIBRARIES_FILE, LIBRARIES_VERSION, LIBRARY_STRIDE, LibraryInfo,
    LibraryKind, MAX_CONNECTIONS, PictureSource, STANDARD_BASE, STANDARD_NAME, is_standard_id, next_connection_base,
};
pub use edit::{DecorEdit, EditError, EmbossEdit, LightEdit, MaterialEdit, NormalEdit, RoughnessNoiseEdit};
pub use emboss::{
    DEFAULT_BOARD_LENGTH, DEFAULT_BOARD_WIDTH, Emboss, EmbossKind, EmbossKnot, EmbossMaps, EmbossPreset,
    EmbossSettings, MAX_BOARD, MAX_DEPTH, MAX_KNOTS, MAX_MAP_SIDE, MAX_MAP_TEXELS, MIN_BOARD, REFERENCE_TILE_MM,
};
pub use generator::{
    BoardInfo, DEFAULT_GROUT, DEFAULT_KNOT_FREQUENCY, DEFAULT_KNOT_SIZE, DEFAULT_PLANK_LENGTH, DEFAULT_PLANK_WIDTH,
    DEFAULT_REPEAT, DEFAULT_TEXTURE_SIDE, DEFAULT_TILE, GeneratedTexture, KnotInfo, MAX_GROUT, MAX_KNOT_FREQUENCY,
    MAX_KNOT_SIZE, MAX_PALETTE_STOPS, MAX_PLANK_LENGTH, MAX_PLANK_WIDTH, MAX_REPEAT, MAX_TEXTURE_SIDE, MAX_TILE,
    MIN_GROUT, MIN_KNOT_SIZE, MIN_PALETTE_STOPS, MIN_PLANK_LENGTH, MIN_PLANK_WIDTH, MIN_REPEAT, MIN_TEXTURE_SIDE,
    MIN_TILE, TextureError, TextureFamily, TextureSettings, generate, validate,
};
pub use id::MaterialId;
pub use library::{Composition, Library, ProceduralMap};
pub use light::{
    DEFAULT_INTENSITY, Light, LightColour, MAX_BEAM_EXPONENT, MAX_NEAR_FADE, MAX_TEMPERATURE, MIN_TEMPERATURE,
    beam_exponent, kelvin_rgb,
};
pub use material::{
    Base, Coat, ComposeError, DEFAULT_SUBSURFACE_RADIUS, Decor, DecorDirection, DecorProjection, FibreAxis,
    MAX_ABSORPTION, MAX_DECOR_SIZE, MAX_DISPERSION, MAX_EMISSION_STRENGTH, MAX_GROUP_CHARS, MAX_IOR, MAX_NAME_CHARS,
    MAX_NORMAL_STRENGTH, MAX_PICTURE_CHARS, MAX_SUBSURFACE_RADIUS, Material, MaterialError, MaterialKind, NormalMap,
    Turns,
};
pub use ops::{MaterialRequest, OpError, Outcome, PREVIEW_HEIGHT, PREVIEW_SAMPLES, PREVIEW_WIDTH, Workshop};
pub use package::{ARCHIVE_EXTENSION, MAX_ARCHIVE_BYTES, MAX_ARCHIVE_ENTRIES, PackageError, Packaged};
pub use picture::{MAX_PICTURE_SIDE, Picture, PictureError};
pub use roughness::{MAX_NOISE_SCALE, MIN_NOISE_SCALE, RoughnessNoise, RoughnessPattern};
pub use standard::{ROOM_CEILING, ROOM_FLOOR, ROOM_FRAME, ROOM_GLASS, ROOM_WALL};
pub use store::{
    Edited, ImportError, LIBRARY_FILE, LoadError, MAX_BACKUP_COPIES, MAX_PICTURE_COPIES, Revision, SaveError, Store,
    TEXTURES_DIR, UpgradeError, Upgraded,
};
pub use textures::{TextureAsset, TextureLink, TextureSlot};
pub use wire::{
    LIBRARY_VERSION, RecordError, record_from_value, record_to_value, records_from_value, records_to_value,
};
