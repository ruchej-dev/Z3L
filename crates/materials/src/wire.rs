//! The written form: the one file a workshop carries, and the pictures beside it.
//!
//! The file is a person's to read and to edit before the interface learns to edit it, so it names
//! its channels plainly and refuses a key it does not know (`AGENTS.md` §4.5): an unknown field is a
//! mistake in a hand-edited file, not a value to ignore. A length is micrometres with a `_um`
//! suffix, as the scene file and a catalogue package write it, so one integer travels from the file
//! to a frame and back without a rounding step. A colour is linear RGB in `0..=1`, the same space
//! `scene::Drawable::color` and the scene file's light colours are in.
//!
//! Only the channels a renderer reads are here; the version is the whole file's, and a file that
//! declares another one is a refusal naming both numbers (ADR 0096: before the first release the
//! format has no past, so a bump replaces this layout instead of migrating it).

use std::path::Path;

use serde::{Deserialize, Serialize};

use units::{Degrees, Length};

use crate::emboss::{Emboss, EmbossKind, EmbossKnot, EmbossPreset, EmbossSettings};
use crate::id::MaterialId;
use crate::library::Library;
use crate::light::Light;
use crate::material::{
    Base, Coat, Decor, DecorDirection, DecorProjection, FibreAxis, Material, MaterialError, MaterialKind, NormalMap,
    Turns, direction_of_turns,
};
use crate::roughness::RoughnessPattern;
use crate::store::LoadError;

/// The schema of `library.json` this build writes and reads.
///
/// Schema 9 adds the Light asset's own emission controls (`light`: colour or temperature, intensity,
/// mask, directionality, near fade, two-sided), so a Light record carries no base (Y18, ADR 0319).
/// Schema 10 adds a Surface record's procedural emboss (`emboss`: a built-in preset or a custom row
/// of raw generator settings, Y19, ADR 0320). Schema 11 gives the normal map its own tile size,
/// offset, direction and projection (U205) and stores named workspace procedural maps beside the
/// material records. Schema 12 replaces the emboss's square tile with the board length and width
/// the map covers (U209). Schema 13 adds the finish channels of Y34: subsurface scattering weight
/// and radius, GGX anisotropy on the base and the coat, and glass dispersion.
pub const LIBRARY_VERSION: u32 = 13;

/// The roughness a record that names none is: the tracer's matte, not a number invented here.
const MATTE_ROUGHNESS: f32 = 1.0;

/// The index of refraction a record that names none is: glass, the tracer's own default.
const GLASS_IOR: f32 = 1.5;

/// One library, as its file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LibraryWire {
    /// The schema of this file.
    pub(crate) version: u32,
    /// The folders the library lists, including folders that hold no record yet (schema 7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) folders: Vec<String>,
    /// Named procedural relief maps saved for reuse (schema 11, U205).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) procedural: Vec<ProceduralWire>,
    /// One record per material, in the order a person reads them.
    #[serde(default)]
    pub(crate) materials: Vec<MaterialWire>,
}

/// One saved procedural map, as the file holds it (schema 11, U205).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProceduralWire {
    /// The map's name in the gallery.
    pub(crate) name: String,
    /// The emboss descriptor it applies.
    pub(crate) emboss: EmbossWire,
}

/// One material, as its file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MaterialWire {
    /// The stable id a catalogue record names.
    pub(crate) id: MaterialId,
    /// The name a person reads.
    pub(crate) name: String,
    /// The asset type chosen at creation (schema 7); absent is a shaded Surface.
    #[serde(default, skip_serializing_if = "surface_kind")]
    pub(crate) kind: MaterialKind,
    /// The folder the record is listed under, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) group: Option<String>,
    /// What the part is made of, or nothing for a finish that is only a coat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) base: Option<BaseWire>,
    /// The coat over the base, or nothing for a surface with no finish.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) coat: Option<CoatWire>,
    /// The emission controls of a Light asset, or nothing for a shaded Surface (schema 9, Y18).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) light: Option<LightWire>,
    /// The procedural emboss of a Surface record (schema 10, Y19).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) emboss: Option<EmbossWire>,
}

/// A procedural emboss, as the file holds it (schema 10, Y19).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EmbossWire {
    /// A built-in preset's code (`pg`, `hg`, `st10`, …) or `custom`.
    pub(crate) kind: String,
    /// The raw generator settings of a custom emboss; absent while a preset is named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) settings: Option<EmbossSettingsWire>,
    /// The board length along the grain the map covers, in micrometres (schema 12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) length_um: Option<i64>,
    /// The board width across the grain the map covers, in micrometres (schema 12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) width_um: Option<i64>,
    /// The former square tile size, read only when upgrading a schema-11 file and never written
    /// by this build (U209).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) scale_um: Option<i64>,
    /// The physical relief depth in micrometres.
    pub(crate) depth_um: i64,
    /// The rotation of the pattern in the surface plane, in millidegrees.
    #[serde(default)]
    pub(crate) grain_angle: Degrees,
    /// The generator seed.
    #[serde(default)]
    pub(crate) seed: u32,
    /// The roughness the relief's ridges have.
    pub(crate) roughness: f32,
    /// The ridge-to-valley roughness contrast.
    #[serde(default)]
    pub(crate) contrast: f32,
}

/// A custom emboss's raw generator settings, as the file holds them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EmbossSettingsWire {
    #[serde(default)]
    pub(crate) micro: f32,
    #[serde(default = "unit_micro_size")]
    pub(crate) micro_size: f32,
    #[serde(default)]
    pub(crate) film: f32,
    #[serde(default)]
    pub(crate) pebble: f32,
    #[serde(default)]
    pub(crate) bands: u32,
    #[serde(default)]
    pub(crate) fine: u32,
    #[serde(default)]
    pub(crate) warp: f32,
    #[serde(default)]
    pub(crate) band: f32,
    #[serde(default)]
    pub(crate) fine_weight: f32,
    #[serde(default)]
    pub(crate) breaks: f32,
    #[serde(default = "unit_band_shape")]
    pub(crate) band_shape: f32,
    #[serde(default)]
    pub(crate) valley: f32,
    #[serde(default)]
    pub(crate) fibre: f32,
    #[serde(default = "default_fibre_stretch")]
    pub(crate) fibre_stretch: f32,
    #[serde(default = "default_fibre_warp")]
    pub(crate) fibre_warp: f32,
    #[serde(default = "unit_band_shape")]
    pub(crate) fibre_shape: f32,
    #[serde(default)]
    pub(crate) pores: u32,
    #[serde(default = "default_pore_length")]
    pub(crate) pore_length_um: i64,
    #[serde(default = "default_pore_width")]
    pub(crate) pore_width_um: i64,
    #[serde(default)]
    pub(crate) pore_depth: f32,
    #[serde(default = "default_jitter")]
    pub(crate) pore_jitter: f32,
    #[serde(default = "default_pore_shape")]
    pub(crate) pore_shape: f32,
    #[serde(default)]
    pub(crate) cracks: u32,
    #[serde(default = "default_crack_length")]
    pub(crate) crack_length_um: i64,
    #[serde(default = "default_pore_width")]
    pub(crate) crack_width_um: i64,
    #[serde(default)]
    pub(crate) crack_depth: f32,
    #[serde(default)]
    pub(crate) knots: Vec<EmbossKnotWire>,
    #[serde(default = "default_rough_micro")]
    pub(crate) rough_micro: f32,
}

/// One knot of a custom emboss row, as the file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EmbossKnotWire {
    pub(crate) u: f32,
    pub(crate) v: f32,
    pub(crate) radius_um: i64,
    pub(crate) depth: f32,
    pub(crate) swirl: f32,
    pub(crate) rings: f32,
}

fn unit_micro_size() -> f32 {
    0.65
}

fn unit_band_shape() -> f32 {
    1.0
}

fn default_fibre_stretch() -> f32 {
    4.0
}

fn default_fibre_warp() -> f32 {
    8.0
}

fn default_pore_length() -> i64 {
    9_000
}

fn default_pore_width() -> i64 {
    1_000
}

fn default_jitter() -> f32 {
    0.2
}

fn default_pore_shape() -> f32 {
    2.0
}

fn default_crack_length() -> i64 {
    30_000
}

fn default_rough_micro() -> f32 {
    0.025
}

/// A Light asset's emission controls, as its file holds them (Y18, ADR 0319).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct LightWire {
    /// The linear RGB colour, when the Light names a colour rather than a temperature.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) colour: Option<[f32; 3]>,
    /// The blackbody temperature in kelvin, when the Light names a temperature rather than a colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) temperature_k: Option<f32>,
    /// The multiplier on the emitted radiance, `0..=1000`.
    pub(crate) intensity: f32,
    /// The emission mask picture, relative to the library's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mask: Option<String>,
    /// The directionality, `0..=1`.
    #[serde(default)]
    pub(crate) spread: f32,
    /// The near fade's start and end distances in micrometres, both zero for no fade.
    #[serde(default)]
    pub(crate) near_fade_um: [i64; 2],
    /// Whether the Light emits from both sides of its faces.
    #[serde(default)]
    pub(crate) two_sided: bool,
}

/// A base, as its file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BaseWire {
    /// The linear RGB albedo the decor multiplies.
    pub(crate) colour: [f32; 3],
    /// The picture the surface is faced with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) decor: Option<DecorWire>,
    /// Microfacet roughness, `0..=1`.
    #[serde(default = "matte_roughness")]
    pub(crate) roughness: f32,
    /// `0` for a dielectric, `1` for a metal.
    #[serde(default)]
    pub(crate) metallic: f32,
    /// Index of refraction of the dielectric.
    #[serde(default = "glass_ior")]
    pub(crate) ior: f32,
    /// How much of the beam crosses the base, `0..=1`.
    #[serde(default)]
    pub(crate) transmission: f32,
    /// Beer-Lambert extinction per millimetre, linear RGB.
    #[serde(default)]
    pub(crate) absorption: [f32; 3],
    /// Dielectric specular level, `0..=1`; zero is the diffuse board the older records were.
    #[serde(default)]
    pub(crate) specular: f32,
    /// Linear RGB emission colour.
    #[serde(default)]
    pub(crate) emission: [f32; 3],
    /// Emission multiplier, `0..=1000`.
    #[serde(default)]
    pub(crate) emission_strength: f32,
    /// Sheen layer weight, `0..=1`.
    #[serde(default)]
    pub(crate) sheen: f32,
    /// Sheen layer roughness, `0..=1`.
    #[serde(default = "sheen_roughness")]
    pub(crate) sheen_roughness: f32,
    /// Sheen layer tint, linear RGB.
    #[serde(default = "white")]
    pub(crate) sheen_tint: [f32; 3],
    /// Bump strength read from the decor's luminance, `0..=1`.
    #[serde(default)]
    pub(crate) bump: f32,
    /// The tangent-space normal map, when the base names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) normal: Option<NormalWire>,
    /// The procedural variation of the roughness, when the base names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) roughness_noise: Option<RoughnessNoiseWire>,
    /// The subsurface scattering weight, `0..=1` (schema 13, Y34).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub(crate) subsurface: f32,
    /// The subsurface mean penetration depth in micrometres (schema 13, Y34).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) subsurface_radius_um: Option<i64>,
    /// The GGX metal anisotropy, `0..=1` (schema 13, Y34).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub(crate) anisotropy: f32,
    /// The glass per-channel index offset, `0..=0.5` (schema 13, Y34).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub(crate) dispersion: f32,
}

/// A procedural roughness variation, as the file holds it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RoughnessNoiseWire {
    /// The noise shape: `fine`, `brushed`, `grain`, `pores` or `cloud`.
    pub(crate) pattern: RoughnessPatternWire,
    /// The share of the base roughness the noise moves it by, `0..=1`.
    #[serde(default)]
    pub(crate) strength: f32,
    /// The physical size of one noise cell, in micrometres.
    pub(crate) scale_um: i64,
}

/// How a roughness noise is shaped, as the file spells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RoughnessPatternWire {
    /// Fine isotropic grain.
    #[default]
    Fine,
    /// Parallel brushed lines.
    Brushed,
    /// Elongated grain along a board.
    Grain,
    /// Small round pores.
    Pores,
    /// Broad soft patches.
    Cloud,
}

impl From<RoughnessPatternWire> for RoughnessPattern {
    fn from(value: RoughnessPatternWire) -> Self {
        match value {
            RoughnessPatternWire::Fine => Self::Fine,
            RoughnessPatternWire::Brushed => Self::Brushed,
            RoughnessPatternWire::Grain => Self::Grain,
            RoughnessPatternWire::Pores => Self::Pores,
            RoughnessPatternWire::Cloud => Self::Cloud,
        }
    }
}

impl From<RoughnessPattern> for RoughnessPatternWire {
    fn from(value: RoughnessPattern) -> Self {
        match value {
            RoughnessPattern::Fine => Self::Fine,
            RoughnessPattern::Brushed => Self::Brushed,
            RoughnessPattern::Grain => Self::Grain,
            RoughnessPattern::Pores => Self::Pores,
            RoughnessPattern::Cloud => Self::Cloud,
        }
    }
}

/// A normal map, as the file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NormalWire {
    /// The picture, as a path relative to the library's folder.
    pub(crate) picture: String,
    /// How strongly it bends the normal, `0..=2`.
    #[serde(default = "unit_strength")]
    pub(crate) strength: f32,
    /// How many micrometres of surface one map width spans; absent on schema 10 upgrades, where
    /// the decor's placement is copied when one exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) width_um: Option<i64>,
    /// How many micrometres of surface one map height spans.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) height_um: Option<i64>,
    /// Shift along the surface's own X and Y, in micrometres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) offset_um: Option<[i64; 2]>,
    /// Projection of the map: `planar` or `box`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) projection: Option<ProjectionWire>,
    /// The continuous grain direction, `0..360°`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) direction: Option<DecorDirection>,
}

/// A decor, as its file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DecorWire {
    /// The picture, as a path relative to the library's folder.
    pub(crate) picture: String,
    /// How many micrometres of board one image width spans.
    pub(crate) width_um: i64,
    /// How many micrometres of board one image height spans.
    pub(crate) height_um: i64,
    /// Shift along the surface's own X and Y, in micrometres.
    #[serde(default)]
    pub(crate) offset_um: [i64; 2],
    /// The former quarter-turn count, read only when upgrading a file older than schema 8 and never
    /// written by this build (U200): the one `direction` field replaced it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) turns: Option<u8>,
    /// Projection: `planar` or `box`.
    #[serde(default)]
    pub(crate) projection: ProjectionWire,
    /// The one continuous grain direction, `0..360°`, in every file this build writes (U200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) direction: Option<DecorDirection>,
    /// Which axis of the picture the board's fibre runs along (U185); absent is width.
    #[serde(default)]
    pub(crate) fibre: FibreAxis,
}

/// A coat, as its file holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CoatWire {
    /// How much of the surface the coat covers, `0..=1`.
    pub(crate) weight: f32,
    /// The gloss in percent, `0..=100`.
    pub(crate) gloss: f32,
    /// The coat's own index of refraction.
    #[serde(default = "glass_ior")]
    pub(crate) ior: f32,
    /// The coat's linear RGB tint.
    #[serde(default = "white")]
    pub(crate) tint: [f32; 3],
    /// The coat's GGX anisotropy, `0..=1` (schema 13, Y34).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub(crate) anisotropy: f32,
}

/// How a decor is projected onto a surface, as the file spells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProjectionWire {
    /// Local XY projection.
    #[default]
    Planar,
    /// Dominant-axis box projection.
    Box,
}

impl From<ProjectionWire> for DecorProjection {
    fn from(value: ProjectionWire) -> Self {
        match value {
            ProjectionWire::Planar => Self::Planar,
            ProjectionWire::Box => Self::Box,
        }
    }
}

impl From<DecorProjection> for ProjectionWire {
    fn from(value: DecorProjection) -> Self {
        match value {
            DecorProjection::Planar => Self::Planar,
            DecorProjection::Box => Self::Box,
        }
    }
}

fn matte_roughness() -> f32 {
    MATTE_ROUGHNESS
}

fn glass_ior() -> f32 {
    GLASS_IOR
}

fn sheen_roughness() -> f32 {
    0.5
}

fn white() -> [f32; 3] {
    [1.0; 3]
}

fn is_zero_f32(value: &f32) -> bool {
    *value == 0.0
}

fn unit_strength() -> f32 {
    1.0
}

fn surface_kind(kind: &MaterialKind) -> bool {
    kind.is_surface()
}

/// Why one record of a scene's material section or a recipe line could not be read (U194).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum RecordError {
    /// The JSON is not one record in the shape `library.json` writes.
    #[error("not a material record: {reason}")]
    Shape {
        /// What the reader refused.
        reason: String,
    },
    /// The record, or the list of records, breaks a rule.
    #[error(transparent)]
    Material(#[from] MaterialError),
}

/// Reads one material record from the JSON shape `library.json` writes it in (U194).
pub fn record_from_value(value: serde_json::Value) -> Result<Material, RecordError> {
    let wire: MaterialWire =
        serde_json::from_value(value).map_err(|error| RecordError::Shape { reason: error.to_string() })?;
    wire.into_material().map_err(RecordError::Material)
}

/// Writes one material record as the JSON shape `library.json` writes it in (U194).
///
/// The value is read back from the text `library.json` would hold, so an `f32` channel keeps its
/// shortest decimal form (`0.35`, never the widened `0.3499999940395355`) and a scene section reads
/// like the file it overrides.
pub fn record_to_value(record: &Material) -> Result<serde_json::Value, RecordError> {
    let text =
        serde_json::to_string(&record.to_wire()).map_err(|error| RecordError::Shape { reason: error.to_string() })?;
    serde_json::from_str(&text).map_err(|error| RecordError::Shape { reason: error.to_string() })
}

/// Reads a scene's own material records from the JSON array its `materials` section carries (U194).
///
/// The records are validated as one library: an id or a name two records claim is refused here.
pub fn records_from_value(value: &serde_json::Value) -> Result<Library, RecordError> {
    let Some(values) = value.as_array() else {
        return Err(RecordError::Shape { reason: "a scene's `materials` section is a list of records".to_owned() });
    };
    let mut records = Vec::with_capacity(values.len());
    for value in values {
        records.push(record_from_value(value.clone())?);
    }
    Library::new(records).map_err(RecordError::Material)
}

/// Writes `library` as the JSON array a scene's `materials` section carries (U194).
pub fn records_to_value(library: &Library) -> Result<serde_json::Value, RecordError> {
    let mut values = Vec::with_capacity(library.len());
    for record in library.records() {
        values.push(record_to_value(record)?);
    }
    Ok(serde_json::Value::Array(values))
}

/// Parses one library file's text, checking its schema version and validating every record.
pub(crate) fn parse_library_text(text: &str, path: &Path) -> Result<Library, LoadError> {
    let wire: LibraryWire = serde_json::from_str(text)
        .map_err(|error| LoadError::Parse { path: path.to_path_buf(), reason: error.to_string() })?;
    if wire.version != LIBRARY_VERSION {
        // The workshop's own library of an older schema the current reader still accepts is offered
        // an explicit upgrade, with the sibling the old bytes would be kept as (ADR 0306). A newer
        // file, or one whose layout this build cannot read, carries no offer.
        let backup = if upgradable(wire.version) { crate::store::free_backup_path(path, wire.version) } else { None };
        return Err(LoadError::Version {
            path: path.to_path_buf(),
            found: wire.version,
            expected: LIBRARY_VERSION,
            backup,
        });
    }
    wire.into_library(path)
}

/// The older schemas an explicit upgrade can convert into this one without a migration (ADR 0306).
///
/// Schema 3 added one optional field (`roughness_noise`), schema 4 added an optional decor direction,
/// schema 5 added the decor fibre axis, schema 6 added an optional group, and schema 7 added the
/// asset kind and the folder list, each defaulting when absent, so the current reader accepts a
/// schema-2 layout field for field (ADR 0306, ADR 0314, ADR 0319). Schema 8 replaced the quarter
/// turns and optional direction with one continuous grain direction `0..360°` (U200). Schema 9 adds
/// the Light asset's own emission controls and moves a Light record's emission out of its base
/// (Y18). Schema 10 adds the Surface record's optional emboss (Y19). Schema 11 adds the normal
/// map's own placement and the named workspace procedural maps (U205). Schema 12 gives the emboss
/// a board length and width instead of a square tile (U209). Schema 13 adds the optional finish
/// channels of Y34 (subsurface, anisotropy, dispersion), each defaulting when absent.
/// Schema 1 renamed `covers_um` to `width_um` and is not readable by this build, so it is refused
/// rather than guessed.
pub(crate) const UPGRADABLE: &[u32] = &[2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];

/// Whether `version` is an older schema this build can convert into the one it reads.
pub(crate) fn upgradable(version: u32) -> bool {
    version < LIBRARY_VERSION && UPGRADABLE.contains(&version)
}

/// The schema a library file declares, read from its `version` field alone.
pub(crate) fn probe_version(text: &str, path: &Path) -> Result<u32, LoadError> {
    #[derive(Deserialize)]
    struct VersionProbe {
        version: u32,
    }
    let probe: VersionProbe = serde_json::from_str(text)
        .map_err(|error| LoadError::Parse { path: path.to_path_buf(), reason: error.to_string() })?;
    Ok(probe.version)
}

/// Parses an older library file for an explicit upgrade, with the records validated and the version
/// checked by the caller before any byte is written.
pub(crate) fn parse_library_for_upgrade(text: &str, path: &Path) -> Result<Library, LoadError> {
    let wire: LibraryWire = serde_json::from_str(text)
        .map_err(|error| LoadError::Parse { path: path.to_path_buf(), reason: error.to_string() })?;
    wire.into_library(path)
}

impl LibraryWire {
    /// The records this file holds, validated as one library, with a refusal that names the record
    /// and the file a person has to open.
    pub(crate) fn into_library(self, path: &Path) -> Result<Library, LoadError> {
        let mut records = Vec::with_capacity(self.materials.len());
        for material in self.materials {
            let id = material.id;
            records.push(material.into_material().map_err(|error| LoadError::Record {
                path: path.to_path_buf(),
                material: Some(id),
                reason: error.to_string(),
            })?);
        }
        let mut library = Library::new(records).map_err(|error| LoadError::Record {
            path: path.to_path_buf(),
            material: None,
            reason: error.to_string(),
        })?;
        library = library.with_folders(self.folders).map_err(|error| LoadError::Record {
            path: path.to_path_buf(),
            material: None,
            reason: error.to_string(),
        })?;
        for map in self.procedural {
            let emboss = map.emboss.into_emboss().map_err(|error| LoadError::Record {
                path: path.to_path_buf(),
                material: None,
                reason: error.to_string(),
            })?;
            library = library.with_procedural(&map.name, emboss).map_err(|error| LoadError::Record {
                path: path.to_path_buf(),
                material: None,
                reason: error.to_string(),
            })?;
        }
        Ok(library)
    }
}

impl Library {
    /// This library as its file holds it.
    pub(crate) fn to_wire(&self) -> LibraryWire {
        LibraryWire {
            version: LIBRARY_VERSION,
            folders: self.folders().to_vec(),
            procedural: self
                .procedural()
                .iter()
                .map(|map| ProceduralWire { name: map.name().to_owned(), emboss: EmbossWire::of(map.emboss()) })
                .collect(),
            materials: self.records().map(Material::to_wire).collect(),
        }
    }
}

impl MaterialWire {
    /// The record this file holds, validated.
    pub(crate) fn into_material(self) -> Result<Material, MaterialError> {
        let light = self.light.map(LightWire::into_light).transpose()?;
        let material = match (self.kind, light) {
            (MaterialKind::Light, Some(light)) => {
                if self.base.is_some() || self.coat.is_some() {
                    return Err(MaterialError::LightShape);
                }
                Material::light(self.id, self.name, light)?
            }
            (MaterialKind::Light, None) => return Err(MaterialError::LightShape),
            (MaterialKind::Surface, Some(_)) => return Err(MaterialError::SurfaceWithLight),
            (MaterialKind::Surface, None) => {
                let base = self.base.map(BaseWire::into_base).transpose()?;
                let coat = self.coat.map(CoatWire::into_coat).transpose()?;
                let emboss = self.emboss.map(EmbossWire::into_emboss).transpose()?;
                Material::new(self.id, self.name, base, coat)?.with_emboss(emboss)?
            }
        };
        let material = match self.group {
            Some(group) => material.with_group(group)?,
            None => material,
        };
        Ok(material)
    }
}

impl EmbossWire {
    /// The emboss this wire describes, validated.
    fn into_emboss(self) -> Result<Emboss, MaterialError> {
        let kind = if self.kind.eq_ignore_ascii_case("custom") {
            let settings = self.settings.ok_or(MaterialError::EmbossSettingsMissing)?;
            // A placeholder refusal is replaced below by the settings' own validation.
            EmbossKind::Custom(Box::new(settings.into_settings()))
        } else {
            if self.settings.is_some() {
                // A preset carries its own row; a custom row beside a preset code is a mistake.
                return Err(MaterialError::EmbossKindConflict);
            }
            let preset = EmbossPreset::from_code(&self.kind).ok_or(MaterialError::EmbossKind { code: self.kind })?;
            EmbossKind::Preset(preset)
        };
        let (length, width) = match (self.length_um, self.width_um) {
            (Some(length), Some(width)) => (length, width),
            (None, None) => match self.scale_um {
                Some(scale) => (scale, scale),
                None => {
                    return Err(MaterialError::EmbossBoard { length: Length::ZERO, width: Length::ZERO });
                }
            },
            _ => {
                return Err(MaterialError::EmbossBoard {
                    length: Length::from_micrometres(self.length_um.unwrap_or(0)),
                    width: Length::from_micrometres(self.width_um.unwrap_or(0)),
                });
            }
        };
        let emboss = Emboss::new(kind)?
            .with_board(Length::from_micrometres(length), Length::from_micrometres(width))?
            .with_depth(Length::from_micrometres(self.depth_um))?
            .with_grain_angle(self.grain_angle)?
            .with_roughness(self.roughness)?
            .with_contrast(self.contrast)?
            .with_seed(self.seed);
        Ok(emboss)
    }

    fn of(emboss: &Emboss) -> Self {
        let (kind, settings) = match emboss.kind() {
            EmbossKind::Preset(preset) => (preset.code().to_owned(), None),
            EmbossKind::Custom(row) => ("custom".to_owned(), Some(EmbossSettingsWire::of(row))),
        };
        Self {
            kind,
            settings,
            length_um: Some(emboss.length().micrometres()),
            width_um: Some(emboss.width().micrometres()),
            scale_um: None,
            depth_um: emboss.depth().micrometres(),
            grain_angle: emboss.grain_angle(),
            seed: emboss.seed(),
            roughness: emboss.roughness(),
            contrast: emboss.contrast(),
        }
    }
}

impl EmbossSettingsWire {
    fn into_settings(self) -> EmbossSettings {
        let length = |um: i64| Length::from_micrometres(um);
        EmbossSettings {
            micro: self.micro,
            micro_size: self.micro_size,
            film: self.film,
            pebble: self.pebble,
            bands: self.bands,
            fine: self.fine,
            warp: self.warp,
            band: self.band,
            fine_weight: self.fine_weight,
            breaks: self.breaks,
            band_shape: self.band_shape,
            valley: self.valley,
            fibre: self.fibre,
            fibre_stretch: self.fibre_stretch,
            fibre_warp: self.fibre_warp,
            fibre_shape: self.fibre_shape,
            pores: self.pores,
            pore_length: length(self.pore_length_um),
            pore_width: length(self.pore_width_um),
            pore_depth: self.pore_depth,
            pore_jitter: self.pore_jitter,
            pore_shape: self.pore_shape,
            cracks: self.cracks,
            crack_length: length(self.crack_length_um),
            crack_width: length(self.crack_width_um),
            crack_depth: self.crack_depth,
            knots: self
                .knots
                .into_iter()
                .map(|knot| EmbossKnot {
                    u: knot.u,
                    v: knot.v,
                    radius: length(knot.radius_um),
                    depth: knot.depth,
                    swirl: knot.swirl,
                    rings: knot.rings,
                })
                .collect(),
            rough_micro: self.rough_micro,
        }
    }

    fn of(row: &EmbossSettings) -> Self {
        Self {
            micro: row.micro,
            micro_size: row.micro_size,
            film: row.film,
            pebble: row.pebble,
            bands: row.bands,
            fine: row.fine,
            warp: row.warp,
            band: row.band,
            fine_weight: row.fine_weight,
            breaks: row.breaks,
            band_shape: row.band_shape,
            valley: row.valley,
            fibre: row.fibre,
            fibre_stretch: row.fibre_stretch,
            fibre_warp: row.fibre_warp,
            fibre_shape: row.fibre_shape,
            pores: row.pores,
            pore_length_um: row.pore_length.micrometres(),
            pore_width_um: row.pore_width.micrometres(),
            pore_depth: row.pore_depth,
            pore_jitter: row.pore_jitter,
            pore_shape: row.pore_shape,
            cracks: row.cracks,
            crack_length_um: row.crack_length.micrometres(),
            crack_width_um: row.crack_width.micrometres(),
            crack_depth: row.crack_depth,
            knots: row
                .knots
                .iter()
                .map(|knot| EmbossKnotWire {
                    u: knot.u,
                    v: knot.v,
                    radius_um: knot.radius.micrometres(),
                    depth: knot.depth,
                    swirl: knot.swirl,
                    rings: knot.rings,
                })
                .collect(),
            rough_micro: row.rough_micro,
        }
    }
}

impl Material {
    /// This record as its file holds it.
    pub(crate) fn to_wire(&self) -> MaterialWire {
        MaterialWire {
            id: self.id(),
            name: self.name().to_owned(),
            kind: self.kind(),
            group: self.group().map(str::to_owned),
            base: self.base().map(BaseWire::of),
            coat: self.coat().map(CoatWire::of),
            light: self.light_block().map(LightWire::of),
            emboss: self.emboss().map(EmbossWire::of),
        }
    }
}

impl LightWire {
    /// The Light these controls describe, validated; a Light names its colour or its temperature,
    /// exactly one of the two.
    fn into_light(self) -> Result<Light, MaterialError> {
        let light = match (self.colour, self.temperature_k) {
            (Some(colour), None) => Light::colour(colour, self.intensity)?,
            (None, Some(kelvin)) => Light::temperature(kelvin, self.intensity)?,
            (Some(_), Some(_)) => return Err(MaterialError::LightColourBoth),
            (None, None) => return Err(MaterialError::LightColourNone),
        };
        light
            .with_mask(self.mask)?
            .with_spread(self.spread)?
            .with_near_fade(
                Length::from_micrometres(self.near_fade_um[0]),
                Length::from_micrometres(self.near_fade_um[1]),
            )
            .map(|light| light.with_two_sided(self.two_sided))
    }

    fn of(light: &Light) -> Self {
        let mode = light.colour_mode();
        let near = light.near_fade();
        Self {
            colour: mode.colour(),
            temperature_k: mode.kelvin(),
            intensity: light.intensity(),
            mask: light.mask().map(str::to_owned),
            spread: light.spread(),
            near_fade_um: [near[0].micrometres(), near[1].micrometres()],
            two_sided: light.two_sided(),
        }
    }
}

impl BaseWire {
    fn into_base(self) -> Result<Base, MaterialError> {
        let decor = self.decor.map(DecorWire::into_decor).transpose()?;
        let decor_mapping = decor
            .as_ref()
            .map(|decor| (decor.width(), decor.height(), decor.offset(), decor.direction(), decor.projection()));
        let base =
            Base::new(self.colour, decor, self.roughness, self.metallic, self.ior, self.transmission, self.absorption)?
                .with_specular(self.specular)?
                .with_emission(self.emission, self.emission_strength)?
                .with_sheen(self.sheen, self.sheen_roughness, self.sheen_tint)?
                .with_bump(self.bump)?;
        let base = match self.normal {
            Some(normal) => {
                let (default_width, default_height, default_offset, default_direction, default_projection) =
                    decor_mapping.unwrap_or((
                        Length::from_micrometres(600_000),
                        Length::from_micrometres(600_000),
                        [Length::ZERO; 2],
                        DecorDirection::AlongLength,
                        DecorProjection::Planar,
                    ));
                let width = normal.width_um.map(Length::from_micrometres).unwrap_or(default_width);
                let height = normal.height_um.map(Length::from_micrometres).unwrap_or(default_height);
                let offset = normal
                    .offset_um
                    .map(|[x, y]| [Length::from_micrometres(x), Length::from_micrometres(y)])
                    .unwrap_or(default_offset);
                let direction = normal.direction.unwrap_or(default_direction);
                let projection = normal.projection.map(DecorProjection::from).unwrap_or(default_projection);
                let mapped =
                    NormalMap::mapped(normal.picture, normal.strength, width, height, offset, direction, projection)?;
                base.with_normal(mapped)
            }
            None => base,
        };
        let base = match self.roughness_noise {
            Some(noise) => base.with_roughness_noise(
                noise.pattern.into(),
                noise.strength,
                Length::from_micrometres(noise.scale_um),
            )?,
            None => base,
        };
        base.with_subsurface(self.subsurface)?
            .with_subsurface_radius(match self.subsurface_radius_um {
                Some(um) => Length::from_micrometres(um),
                None => crate::material::DEFAULT_SUBSURFACE_RADIUS,
            })?
            .with_anisotropy(self.anisotropy)?
            .with_dispersion(self.dispersion)
    }

    fn of(base: &Base) -> Self {
        Self {
            colour: base.colour(),
            decor: base.decor().map(DecorWire::of),
            roughness: base.roughness(),
            metallic: base.metallic(),
            ior: base.ior(),
            transmission: base.transmission(),
            absorption: base.absorption(),
            specular: base.specular(),
            emission: base.emission(),
            emission_strength: base.emission_strength(),
            sheen: base.sheen(),
            sheen_roughness: base.sheen_roughness(),
            sheen_tint: base.sheen_tint(),
            bump: base.bump(),
            normal: base.normal_map().map(|normal| NormalWire {
                picture: normal.picture().to_owned(),
                strength: normal.strength(),
                width_um: Some(normal.width().micrometres()),
                height_um: Some(normal.height().micrometres()),
                offset_um: Some([normal.offset()[0].micrometres(), normal.offset()[1].micrometres()]),
                projection: Some(ProjectionWire::from(normal.projection())),
                direction: Some(normal.direction()),
            }),
            roughness_noise: base.roughness_noise().map(|noise| RoughnessNoiseWire {
                pattern: noise.pattern().into(),
                strength: noise.strength(),
                scale_um: noise.scale().micrometres(),
            }),
            subsurface: base.subsurface(),
            subsurface_radius_um: (base.subsurface_radius() != crate::material::DEFAULT_SUBSURFACE_RADIUS)
                .then(|| base.subsurface_radius().micrometres()),
            anisotropy: base.anisotropy(),
            dispersion: base.dispersion(),
        }
    }
}

impl DecorWire {
    fn into_decor(self) -> Result<Decor, MaterialError> {
        let direction = match self.direction {
            Some(direction) => direction,
            None => {
                let turns = self.turns.unwrap_or(0);
                let turns = Turns::new(turns).ok_or(MaterialError::Turns { turns })?;
                direction_of_turns(turns)
            }
        };
        let decor = Decor::directed(
            self.picture,
            Length::from_micrometres(self.width_um),
            Length::from_micrometres(self.height_um),
            [Length::from_micrometres(self.offset_um[0]), Length::from_micrometres(self.offset_um[1])],
            direction,
            self.projection.into(),
        )?;
        Ok(decor.with_fibre(self.fibre))
    }

    fn of(decor: &Decor) -> Self {
        let offset = decor.offset();
        Self {
            picture: decor.picture().to_owned(),
            width_um: decor.width().micrometres(),
            height_um: decor.height().micrometres(),
            offset_um: [offset[0].micrometres(), offset[1].micrometres()],
            turns: None,
            projection: decor.projection().into(),
            direction: Some(decor.direction()),
            fibre: decor.fibre(),
        }
    }
}

impl CoatWire {
    fn into_coat(self) -> Result<Coat, MaterialError> {
        Coat::new(self.weight, self.gloss, self.ior)?.with_tint(self.tint)?.with_anisotropy(self.anisotropy)
    }

    fn of(coat: &Coat) -> Self {
        Self {
            weight: coat.weight(),
            gloss: coat.gloss(),
            ior: coat.ior(),
            tint: coat.tint(),
            anisotropy: coat.anisotropy(),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    /// A record with every channel away from its default, so the round trip proves each one.
    fn full() -> Material {
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let decor =
            Decor::mapped("textures/oak.png", mm(600), mm(300), [mm(12), mm(-7)], Turns::ACROSS, DecorProjection::Box)
                .expect("a decor")
                .with_fibre(FibreAxis::Height);
        let base = Base::new([0.62, 0.42, 0.22], Some(decor), 0.7, 1.0, 1.9, 0.4, [0.5, 1.5, 2.5])
            .expect("a metal")
            .with_specular(0.35)
            .expect("a specular level")
            .with_emission([0.2, 0.3, 0.4], 3.5)
            .expect("an emission")
            .with_sheen(0.4, 0.3, [0.9, 0.8, 0.7])
            .expect("a sheen")
            .with_bump(0.25)
            .expect("a bump")
            .with_normal_map("textures/oak-normal.png", 0.8)
            .expect("a normal map")
            .with_roughness_noise(crate::RoughnessPattern::Brushed, 0.15, Length::from_millimetres(8).expect("a scale"))
            .expect("a roughness noise")
            .with_subsurface(0.4)
            .expect("a subsurface weight")
            .with_subsurface_radius(Length::from_millimetres(3).expect("a radius"))
            .expect("a subsurface radius")
            .with_anisotropy(0.6)
            .expect("an anisotropy")
            .with_dispersion(0.05)
            .expect("a dispersion");
        let coat = Coat::new(0.75, 70.0, 1.62)
            .expect("a coat")
            .with_tint([0.9, 0.8, 0.7])
            .expect("a tint")
            .with_anisotropy(0.5)
            .expect("a coat anisotropy");
        Material::new(id(3), "Oak, 70 % lacquer", Some(base), Some(coat))
            .expect("a record")
            .with_group("Wood")
            .expect("a folder")
    }

    #[test]
    fn every_channel_survives_the_written_form() {
        let material = full();
        let text = serde_json::to_string(&material.to_wire()).expect("serialise");
        let read: MaterialWire = serde_json::from_str(&text).expect("parse");
        assert_eq!(read.into_material().expect("a record"), material);
        // The file writes a length in micrometres and a turn as its count, not as a newtype.
        assert!(text.contains("\"width_um\":600000"), "{text}");
        assert!(text.contains("\"height_um\":300000"), "{text}");
        assert!(text.contains("\"direction\":\"along_width\""), "{text}");
        assert!(!text.contains("\"turns\""), "the new file writes one direction field and no quarter turns");
        assert!(text.contains("\"projection\":\"box\""), "{text}");
        assert!(text.contains("\"fibre\":\"height\""), "{text}");
        assert!(text.contains("\"pattern\":\"brushed\""), "{text}");
        assert!(text.contains("\"scale_um\":8000"), "{text}");
        assert!(text.contains("\"subsurface\":0.4"), "{text}");
        assert!(text.contains("\"subsurface_radius_um\":3000"), "{text}");
        assert!(text.contains("\"anisotropy\":0.6"), "{text}");
        assert!(text.contains("\"dispersion\":0.05"), "{text}");
        assert!(text.contains("\"group\":\"Wood\""), "{text}");
    }

    #[test]
    fn a_file_that_names_no_roughness_is_a_matte_board_and_not_a_hole() {
        let material = MaterialWire::into_material(MaterialWire {
            id: id(1),
            name: "White".to_owned(),
            kind: MaterialKind::Surface,
            group: None,
            base: Some(BaseWire {
                colour: [0.9, 0.9, 0.9],
                decor: None,
                roughness: MATTE_ROUGHNESS,
                metallic: 0.0,
                ior: GLASS_IOR,
                transmission: 0.0,
                absorption: [0.0; 3],
                specular: 0.0,
                emission: [0.0; 3],
                emission_strength: 0.0,
                sheen: 0.0,
                sheen_roughness: 0.5,
                sheen_tint: [1.0; 3],
                bump: 0.0,
                normal: None,
                roughness_noise: None,
                subsurface: 0.0,
                subsurface_radius_um: None,
                anisotropy: 0.0,
                dispersion: 0.0,
            }),
            coat: None,
            light: None,
            emboss: None,
        })
        .expect("a board");
        let base = material.base().expect("a base");
        assert_eq!((base.roughness(), base.metallic(), base.ior()), (1.0, 0.0, 1.5));
        let text =
            r#"{ "version": 6, "materials": [ { "id": 1, "name": "White", "base": { "colour": [0.9, 0.9, 0.9] } } ] }"#;
        let wire: LibraryWire = serde_json::from_str(text).expect("the omitted channels are the defaults");
        let library = wire.into_library(Path::new("library.json")).expect("a library");
        assert_eq!(library.get(id(1)).and_then(Material::base).map(Base::roughness), Some(1.0));
    }

    #[test]
    fn a_missing_fibre_is_width_and_an_unknown_axis_is_refused_by_the_file() {
        let old = r#"{ "version": 6, "materials": [ { "id": 1, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3], "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 600000 } } } ] }"#;
        let wire: LibraryWire = serde_json::from_str(old).expect("a decor without a fibre parses");
        let library = wire.into_library(Path::new("library.json")).expect("a library");
        let decor = library.get(id(1)).and_then(Material::base).and_then(Base::decor).expect("a decor");
        assert_eq!(decor.fibre(), FibreAxis::Width, "a file written before the field has its fibre along U");
        let bad = r#"{ "version": 6, "materials": [ { "id": 1, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3], "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 600000, "fibre": "diagonal" } } } ] }"#;
        assert!(serde_json::from_str::<LibraryWire>(bad).is_err(), "an unknown fibre axis is refused");
    }

    #[test]
    fn an_unknown_key_and_a_past_turn_are_refused() {
        let unknown = r#"{ "version": 6, "materials": [ { "id": 1, "name": "Oak", "shininess": 4 } ] }"#;
        assert!(serde_json::from_str::<LibraryWire>(unknown).is_err(), "an unknown channel is a mistake");
        let turns = r#"{ "version": 6, "materials": [ { "id": 1, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3], "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 600000, "turns": 7 } } } ] }"#;
        let wire: LibraryWire = serde_json::from_str(turns).expect("the file parses");
        let refusal = wire.into_library(Path::new("library.json")).expect_err("seven quarter turns");
        assert!(refusal.to_string().contains("material 1") && refusal.to_string().contains("7"), "{refusal}");
        let zero = r#"{ "version": 6, "materials": [ { "id": 0, "name": "Oak" } ] }"#;
        assert!(serde_json::from_str::<LibraryWire>(zero).is_err(), "zero names no material");
    }
    #[test]
    fn a_decor_direction_round_trips_and_a_bad_angle_is_refused_by_the_file() {
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a size"), Turns::ALONG)
            .expect("a decor")
            .with_direction(DecorDirection::angle(units::Degrees::from_millidegrees(45_000)).expect("45 degrees"));
        let base = Base::new([0.6, 0.45, 0.25], Some(decor), 1.0, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let text = serde_json::to_string(&record.to_wire()).expect("serialise");
        assert!(text.contains("\"angle\":45000"), "{text}");
        let read: MaterialWire = serde_json::from_str(&text).expect("parse");
        assert_eq!(read.into_material().expect("a record"), record);
        let back = record.base().and_then(Base::decor).expect("a decor");
        assert_eq!(back.direction(), DecorDirection::Angle(units::Degrees::from_millidegrees(45_000)));
        let bad = r#"{ "version": 6, "materials": [ { "id": 1, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3], "decor": { "picture": "textures/oak.png", "width_um": 600000, "height_um": 600000, "direction": { "angle": 360000 } } } } ] }"#;
        let error = serde_json::from_str::<LibraryWire>(bad).expect_err("a full turn is refused");
        assert!(error.to_string().contains("360000"), "{error}");
    }

    #[test]
    fn a_light_kind_and_folders_survive_the_written_form_and_schema_six_upgrades() {
        let light = Material::light(
            id(2),
            "Warm light",
            Light::colour([1.0, 0.9, 0.75], 4.0).expect("a light").with_two_sided(true),
        )
        .expect("a light")
        .with_group("Light/Warm")
        .expect("group");
        let library = Library::new([light]).expect("one record").with_folder("Light/Warm/Extra").expect("a folder");
        let text = serde_json::to_string_pretty(&library.to_wire()).expect("serialise");
        assert!(text.contains("\"kind\": \"light\""), "{text}");
        assert!(text.contains("\"folders\""), "{text}");
        assert!(text.contains("\"light\""), "{text}");
        let wire: LibraryWire = serde_json::from_str(&text).expect("parse");
        let back = wire.into_library(Path::new("library.json")).expect("a library");
        assert_eq!(back, library, "the kind and the folders round-trip");
        let old = r#"{ "version": 6, "materials": [ { "id": 1, "name": "Oak", "group": "Wood", "base": { "colour": [0.5, 0.4, 0.3] } } ] }"#;
        let wire: LibraryWire = serde_json::from_str(old).expect("a schema-6 layout parses");
        let upgraded = wire.into_library(Path::new("library.json")).expect("upgrades");
        assert_eq!(upgraded.folders(), ["Wood".to_owned()], "a schema-6 group becomes a folder");
        assert_eq!(upgraded.get(id(1)).map(Material::kind), Some(MaterialKind::Surface));
    }

    #[test]
    fn a_light_carries_every_emission_control_and_one_colour_mode() {
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let light = Light::temperature(3000.0, 6.5)
            .expect("a lamp")
            .with_mask(Some("textures/emblem.png"))
            .expect("a mask")
            .with_spread(0.6)
            .expect("a directionality")
            .with_near_fade(mm(30), mm(300))
            .expect("a near fade")
            .with_two_sided(true);
        let material = Material::light(id(4), "Lamp", light).expect("a Light record");
        assert_eq!(material.kind(), MaterialKind::Light);
        assert!(material.base().is_none() && material.coat().is_none(), "emission-only: no base and no coat");
        let text = serde_json::to_string(&material.to_wire()).expect("serialise");
        assert!(text.contains("\"temperature_k\":3000.0"), "{text}");
        assert!(text.contains("\"mask\":\"textures/emblem.png\""), "{text}");
        assert!(text.contains("\"near_fade_um\":[30000,300000]"), "{text}");
        assert!(text.contains("\"two_sided\":true"), "{text}");
        let read: MaterialWire = serde_json::from_str(&text).expect("parse");
        assert_eq!(read.into_material().expect("a record"), material);
        // A file naming both a colour and a temperature, or neither, is refused by name.
        let both = r#"{ "id": 4, "name": "Lamp", "kind": "light", "light": { "colour": [1, 1, 1], "temperature_k": 3000, "intensity": 2 } }"#;
        let refusal = record_from_value(serde_json::from_str(both).expect("a value")).expect_err("two colours");
        assert!(refusal.to_string().contains("colour") || refusal.to_string().contains("temperature"), "{refusal}");
        let neither = r#"{ "id": 4, "name": "Lamp", "kind": "light", "light": { "intensity": 2 } }"#;
        assert!(record_from_value(serde_json::from_str(neither).expect("a value")).is_err(), "no colour at all");
        // A Surface that carries a light block, and a Light with no block, are both refused.
        let surface_light = r#"{ "id": 4, "name": "Lamp", "base": { "colour": [0.5, 0.5, 0.5] }, "light": { "colour": [1, 1, 1], "intensity": 2 } }"#;
        assert!(record_from_value(serde_json::from_str(surface_light).expect("a value")).is_err());
        let light_none = r#"{ "id": 4, "name": "Lamp", "kind": "light" }"#;
        assert!(record_from_value(serde_json::from_str(light_none).expect("a value")).is_err());
    }

    #[test]
    fn a_schema_seven_decor_upgrades_its_turns_to_one_grain_direction() {
        for (turns, expected) in [
            (0, DecorDirection::AlongLength),
            (1, DecorDirection::AlongWidth),
            (2, DecorDirection::Angle(units::Degrees::from_millidegrees(180_000))),
            (3, DecorDirection::Angle(units::Degrees::from_millidegrees(270_000))),
        ] {
            let old = format!(
                r#"{{ "version": 7, "materials": [ {{ "id": 1, "name": "Oak", "base": {{ "colour": [0.5, 0.4, 0.3], "decor": {{ "picture": "textures/oak.png", "width_um": 600000, "height_um": 600000, "turns": {turns} }} }} }} ] }}"#
            );
            let wire: LibraryWire = serde_json::from_str(&old).expect("a schema-7 layout parses for upgrade");
            let library = wire.into_library(Path::new("library.json")).expect("the record upgrades");
            let decor = library.get(id(1)).and_then(Material::base).and_then(Base::decor).expect("a decor");
            assert_eq!(decor.direction(), expected, "turns {turns} becomes one direction");
        }
        // A continuous angle round-trips through the wire as the one direction field.
        let angle = DecorDirection::angle(units::Degrees::from_millidegrees(37_500)).expect("37.5 degrees");
        let decor = Decor::directed(
            "textures/oak.png",
            Length::from_millimetres(600).expect("a width"),
            Length::from_millimetres(300).expect("a height"),
            [Length::ZERO; 2],
            angle,
            DecorProjection::Planar,
        )
        .expect("a decor");
        let record = Material::of_base(
            id(2),
            "Angled oak",
            Base::new([0.6, 0.45, 0.25], Some(decor), 0.8, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board"),
        )
        .expect("a record");
        let text = serde_json::to_string(&record.to_wire()).expect("serialise");
        assert!(text.contains("\"direction\":{\"angle\":37500}"), "{text}");
        assert!(!text.contains("\"turns\""), "{text}");
        let read: MaterialWire = serde_json::from_str(&text).expect("parse");
        assert_eq!(read.into_material().expect("a record"), record);
    }

    #[test]
    fn an_emboss_preset_and_a_custom_row_round_trip_and_a_bad_one_is_refused_by_name() {
        let base = Base::matte([0.6, 0.45, 0.25]).expect("a board");
        let preset = Material::of_base(id(1), "Oak ST10", base.clone())
            .expect("a record")
            .with_emboss(Some(
                Emboss::preset(EmbossPreset::St10)
                    .expect("a preset")
                    .with_grain_angle(Degrees::from_millidegrees(45_000))
                    .expect("an angle"),
            ))
            .expect("an emboss");
        let text = serde_json::to_string(&preset.to_wire()).expect("serialise");
        assert!(text.contains("\"kind\":\"st10\""), "{text}");
        assert!(text.contains("\"length_um\":2800000"), "{text}");
        assert!(text.contains("\"width_um\":1200000"), "{text}");
        assert!(!text.contains("\"scale_um\""), "the square tile field is never written by schema 12: {text}");
        assert!(text.contains("\"depth_um\":240"), "{text}");
        assert!(text.contains("\"grain_angle\":45000"), "{text}");
        let read: MaterialWire = serde_json::from_str(&text).expect("parse");
        assert_eq!(read.into_material().expect("a record"), preset, "the preset emboss round-trips");

        let settings = EmbossPreset::St28.settings();
        let custom = Material::of_base(id(2), "Oak custom", base)
            .expect("a record")
            .with_emboss(Some(Emboss::custom(settings.clone()).expect("a custom emboss")))
            .expect("an emboss");
        let text = serde_json::to_string(&custom.to_wire()).expect("serialise");
        assert!(text.contains("\"kind\":\"custom\""), "{text}");
        assert!(text.contains("\"bands\":22"), "{text}");
        assert!(text.contains("\"knots\":"), "{text}");
        let read: MaterialWire = serde_json::from_str(&text).expect("parse");
        let back = read.into_material().expect("a record");
        assert_eq!(back, custom, "the custom row round-trips");
        assert_eq!(back.emboss().expect("an emboss").kind().settings().bands, 22);
        assert_eq!(back.emboss().expect("an emboss").kind().settings().fibre_stretch, 20.0);

        let unknown = r#"{ "id": 3, "name": "Bad", "base": { "colour": [0.5, 0.4, 0.3] }, "emboss": { "kind": "st99", "scale_um": 240000, "depth_um": 100, "roughness": 0.5 } }"#;
        let refusal = record_from_value(serde_json::from_str(unknown).expect("a value")).expect_err("no such code");
        assert!(refusal.to_string().contains("st99"), "{refusal}");
        let both = r#"{ "id": 3, "name": "Bad", "base": { "colour": [0.5, 0.4, 0.3] }, "emboss": { "kind": "st10", "settings": { "bands": 4 }, "scale_um": 240000, "depth_um": 100, "roughness": 0.5 } }"#;
        assert!(record_from_value(serde_json::from_str(both).expect("a value")).is_err(), "preset and settings");
        let missing = r#"{ "id": 3, "name": "Bad", "base": { "colour": [0.5, 0.4, 0.3] }, "emboss": { "kind": "custom", "scale_um": 240000, "depth_um": 100, "roughness": 0.5 } }"#;
        assert!(record_from_value(serde_json::from_str(missing).expect("a value")).is_err(), "custom without a row");
        let range = r#"{ "id": 3, "name": "Bad", "base": { "colour": [0.5, 0.4, 0.3] }, "emboss": { "kind": "custom", "settings": { "band_shape": 12.0 }, "scale_um": 240000, "depth_um": 100, "roughness": 0.5 } }"#;
        let refusal = record_from_value(serde_json::from_str(range).expect("a value")).expect_err("bad setting");
        assert!(refusal.to_string().contains("band shape"), "{refusal}");
        // A Light refuses an emboss: it emits and does not shade.
        let light = Material::light(id(4), "Lamp", Light::warm()).expect("a Light");
        assert!(light.with_emboss(Some(Emboss::custom(EmbossSettings::FLAT).expect("flat"))).is_err());
    }

    #[test]
    fn one_record_round_trips_through_the_scene_and_recipe_shape() {
        let record = full();
        let value = record_to_value(&record).expect("the record as a value");
        let read = record_from_value(value.clone()).expect("the record reads back");
        assert_eq!(read, record);
        assert!(value.to_string().contains("\"roughness\":0.7"), "the f32 keeps its shortest decimal: {value}");
        let list = serde_json::Value::Array(vec![value]);
        let library = records_from_value(&list).expect("a one-record list");
        assert_eq!(library.get(id(3)), Some(&record));
        assert_eq!(records_to_value(&library).expect("written back"), list);
        let unknown = serde_json::json!({ "id": 1, "name": "Oak", "shininess": 4 });
        let error = record_from_value(unknown).expect_err("an unknown channel is refused");
        assert!(error.to_string().contains("shininess"), "{error}");
        let bad =
            serde_json::json!({ "id": 1, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3], "roughness": 2.0 } });
        let error = record_from_value(bad).expect_err("a roughness past one is refused");
        assert!(error.to_string().contains("base roughness") && error.to_string().contains("2"), "{error}");
    }
    #[test]
    fn schema_ten_normal_maps_inherit_the_decor_placement_and_schema_twelve_round_trips() {
        let old = r#"{
            "version": 10,
            "materials": [{
                "id": 1, "name": "Oak",
                "base": {
                    "colour": [0.5, 0.4, 0.3],
                    "decor": {
                        "picture": "textures/oak.png",
                        "width_um": 300000, "height_um": 200000,
                        "offset_um": [1000, 2000],
                        "projection": "box",
                        "direction": { "angle": 45000 },
                        "fibre": "height"
                    },
                    "normal": { "picture": "textures/oak-n.png", "strength": 0.8 }
                }
            }]
        }"#;
        let upgraded = parse_library_for_upgrade(old, Path::new("library.json")).expect("schema 10 upgrades");
        let normal = upgraded
            .get(MaterialId::new(1).expect("an id"))
            .and_then(|record| record.base())
            .and_then(Base::normal_map)
            .expect("the normal map survives");
        assert_eq!(normal.width(), Length::from_micrometres(300_000), "the decor tile is copied");
        assert_eq!(normal.height(), Length::from_micrometres(200_000));
        assert_eq!(normal.offset(), [Length::from_micrometres(1000), Length::from_micrometres(2000)]);
        assert_eq!(normal.direction(), DecorDirection::Angle(Degrees::from_millidegrees(45_000)));
        assert_eq!(normal.projection(), DecorProjection::Box);
        let text = serde_json::to_string(&upgraded.to_wire()).expect("serialise");
        assert!(text.contains("\"version\":13"), "written in the current schema: {text}");
        assert!(text.contains("\"width_um\":300000"), "the normal map now carries its own mapping: {text}");
        let read = parse_library_text(&text, Path::new("library.json")).expect("the current schema reads");
        assert_eq!(
            read.get(MaterialId::new(1).expect("an id")),
            upgraded.get(MaterialId::new(1).expect("an id")),
            "the mapped normal map round-trips"
        );
    }

    #[test]
    fn schema_eleven_emboss_tile_upgrades_to_a_square_board() {
        let old = r#"{ "version": 11, "materials": [ { "id": 1, "name": "Oak", "base": { "colour": [0.5, 0.4, 0.3] },
            "emboss": { "kind": "st10", "scale_um": 300000, "depth_um": 400, "roughness": 0.56, "contrast": 0.25 } } ] }"#;
        let upgraded = parse_library_for_upgrade(old, Path::new("library.json")).expect("schema 11 upgrades");
        let emboss = upgraded
            .get(MaterialId::new(1).expect("an id"))
            .and_then(|record| record.emboss())
            .expect("the emboss survives");
        assert_eq!(emboss.length(), Length::from_micrometres(300_000), "the old tile becomes the board length");
        assert_eq!(emboss.width(), Length::from_micrometres(300_000), "and the board width");
        let text = serde_json::to_string(&upgraded.to_wire()).expect("serialise");
        assert!(text.contains("\"length_um\":300000"), "{text}");
        assert!(text.contains("\"width_um\":300000"), "{text}");
        assert!(!text.contains("\"scale_um\""), "the old tile field is not written: {text}");
        let missing = r#"{ "id": 2, "name": "Bad", "base": { "colour": [0.5, 0.4, 0.3] }, "emboss": { "kind": "st10", "depth_um": 100, "roughness": 0.5 } }"#;
        let refusal = record_from_value(serde_json::from_str(missing).expect("a value")).expect_err("no board");
        assert!(refusal.to_string().contains("emboss board"), "{refusal}");
    }

    #[test]
    fn schema_twelve_upgrades_with_the_neutral_finish_channels() {
        let old = r#"{ "version": 12, "materials": [ { "id": 1, "name": "Old board",
            "base": { "colour": [0.5, 0.4, 0.3], "roughness": 0.6 },
            "coat": { "weight": 0.5, "gloss": 50.0 } } ] }"#;
        let upgraded = parse_library_for_upgrade(old, Path::new("library.json")).expect("schema 12 upgrades");
        let record = upgraded.get(MaterialId::new(1).expect("an id")).expect("the record");
        let base = record.base().expect("the base");
        assert_eq!(base.subsurface(), 0.0);
        assert_eq!(base.subsurface_radius(), crate::DEFAULT_SUBSURFACE_RADIUS);
        assert_eq!(base.anisotropy(), 0.0);
        assert_eq!(base.dispersion(), 0.0);
        assert_eq!(record.coat().map(Coat::anisotropy), Some(0.0));
        let text = serde_json::to_string(&upgraded.to_wire()).expect("serialise");
        assert!(text.contains("\"version\":13"), "{text}");
        assert!(!text.contains("\"subsurface\":"), "the neutral defaults stay out of the written form: {text}");
        assert!(!text.contains("\"anisotropy\":"), "{text}");
        assert!(!text.contains("\"dispersion\":"), "{text}");
        assert!(!text.contains("\"subsurface_radius_um\":"), "{text}");
        let read = parse_library_text(&text, Path::new("library.json")).expect("the current schema reads");
        assert_eq!(read.get(MaterialId::new(1).expect("an id")), Some(record));
    }

    #[test]
    fn new_finish_channels_refuse_hostile_values_by_name() {
        let board = Base::matte([0.5; 3]).expect("a board");
        let weight = board.clone().with_subsurface(1.5).expect_err("past one");
        assert!(matches!(weight, MaterialError::Field { field: "base subsurface", .. }), "{weight:?}");
        let radius = board
            .clone()
            .with_subsurface_radius(Length::from_millimetres(101).expect("a length"))
            .expect_err("past the radius cap");
        assert!(matches!(radius, MaterialError::LengthField { field: "base subsurface radius", .. }), "{radius:?}");
        let aniso = board.clone().with_anisotropy(-0.1).expect_err("negative");
        assert!(matches!(aniso, MaterialError::Field { field: "base anisotropy", .. }), "{aniso:?}");
        let glass = board.clone().with_dispersion(0.75).expect_err("past the dispersion cap");
        assert!(matches!(glass, MaterialError::Field { field: "base dispersion", .. }), "{glass:?}");
        let coat = Coat::new(1.0, 50.0, 1.5).expect("a coat").with_anisotropy(2.0).expect_err("past one");
        assert!(matches!(coat, MaterialError::Field { field: "coat anisotropy", .. }), "{coat:?}");
    }

    #[test]
    fn saved_procedural_maps_round_trip_in_the_library_wire() {
        let library = Library::new(std::iter::empty::<Material>())
            .expect("an empty library")
            .with_procedural("Shop relief", Emboss::preset(EmbossPreset::St28).expect("a preset"))
            .expect("a saved map");
        let text = serde_json::to_string(&library.to_wire()).expect("serialise");
        assert!(text.contains("\"name\":\"Shop relief\""), "{text}");
        assert!(text.contains("\"kind\":\"st28\""), "{text}");
        let read = parse_library_text(&text, Path::new("library.json")).expect("the library reads");
        assert_eq!(
            read.procedural_named("Shop relief").map(|emboss| emboss.kind().preset()),
            Some(Some(EmbossPreset::St28)),
            "the saved procedural map comes back"
        );
        let without = read.without_procedural("Shop relief");
        assert!(without.procedural().is_empty(), "delete removes it");
    }
}
