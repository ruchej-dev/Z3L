//! One edit to an existing library record, as a command line, an MCP tool or a recipe names it.
//!
//! A look is tuned one channel at a time: the roughness of a board, the gloss of its coat, the axis
//! its decor's fibre runs along, a Light's mask or a procedural emboss. The edit names only the
//! channels it changes and keeps every other channel of the record it was given, so setting one
//! number never rewrites the rest of a shop's record. Every channel goes through the same validation
//! the record itself uses, so a value out of range is refused with the field and the range it
//! crossed.
//!
//! On the JSON wire every `Length` field is an integer count of micrometres (`scale: 400` is
//! 0.4 mm), every `Degrees` field is integer millidegrees, and every colour channel is linear RGB
//! in `0..=1`.
//!
//! The Surface and Light asset types are immutable (ADR 0319): a Light edit on a Surface is refused
//! naming the record, and a base or coat channel on a Light is refused the same way.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use units::{Degrees, Length};

use crate::emboss::{Emboss, EmbossPreset, EmbossSettings};
use crate::id::MaterialId;
#[cfg(test)]
use crate::light::Light;
use crate::light::LightColour;
use crate::material::{
    Base, Coat, Decor, DecorDirection, DecorProjection, FibreAxis, Material, MaterialError, NormalMap,
};
use crate::roughness::RoughnessPattern;

/// A change to a record's decor picture and its placement on the surface.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecorEdit {
    /// The new picture path relative to the library, or an empty string to clear the decor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// One image width in micrometres (the wire Length is an integer count of micrometres).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<Length>,
    /// One image height in micrometres (the wire Length is an integer count of micrometres).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<Length>,
    /// The shift along the surface's own X and Y, in micrometres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[Length; 2]>,
    /// The continuous grain direction, `0..<360°`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<DecorDirection>,
    /// How the picture is projected onto a surface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<DecorProjection>,
    /// Which axis of the picture the board's fibre runs along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fibre: Option<FibreAxis>,
}

/// A change to the tangent-space normal map.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NormalEdit {
    /// The normal map picture, or an empty string to clear the map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// How strongly the map bends the surface normal, `0..=2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
    /// One map width in micrometres (an integer wire Length).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<Length>,
    /// One map height in micrometres (an integer wire Length).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<Length>,
    /// The shift along the surface's own X and Y, in micrometres.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[Length; 2]>,
    /// The continuous grain direction of the map, `0..<360°`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<DecorDirection>,
    /// How the map is projected onto a surface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<DecorProjection>,
}

/// A change to the procedural roughness noise.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoughnessNoiseEdit {
    /// The noise pattern.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<RoughnessPattern>,
    /// The share of the base roughness the noise moves it by, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<f32>,
    /// The physical size of one noise cell, in micrometres (1000..=10,000,000, the wire Length).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<Length>,
}

/// A change to the procedural emboss of a Surface record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmbossEdit {
    /// A built-in preset code (`pg`, `st10`, …) to replace the pattern with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<EmbossPreset>,
    /// A custom row of raw generator settings to replace the pattern with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<EmbossSettings>,
    /// Turn an existing preset's own row into an editable custom row, keeping its descriptor.
    #[serde(default)]
    pub copy_to_custom: bool,
    /// The board length along the grain in micrometres (an integer wire Length).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<Length>,
    /// The board width across the grain in micrometres (an integer wire Length).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<Length>,
    /// The physical relief depth in micrometres (an integer wire Length, 0..=2000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<Length>,
    /// The rotation of the pattern in the surface plane, `0..<360°`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain_angle: Option<Degrees>,
    /// The generator seed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    /// The roughness the relief's ridges have, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    /// The ridge-to-valley roughness contrast, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contrast: Option<f32>,
}

/// A change to the emission controls of a Light record.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightEdit {
    /// A linear RGB emission colour, `0..=1` per channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[f32; 3]>,
    /// A blackbody temperature in kelvin, `1700..=25000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    /// The multiplier on the emitted radiance, `0..=1000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intensity: Option<f32>,
    /// The emission mask picture, or an empty string to clear it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<String>,
    /// The directionality, `0..=1`: `0` a diffuser, `1` a column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spread: Option<f32>,
    /// The near fade's start and end distances in micrometres (`0..=10,000,000`), with start before end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near_fade: Option<[Length; 2]>,
    /// Whether the Light emits from both sides of its faces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub two_sided: Option<bool>,
}

/// The channels one edit changes on a record; every field left `None` keeps the record's own value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialEdit {
    /// A new name for the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The folder the record is filed under; an empty string clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The base's linear RGB albedo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<[f32; 3]>,
    /// The base's microfacet roughness, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f32>,
    /// The base's metallic level, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f32>,
    /// The base's index of refraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ior: Option<f32>,
    /// How much of the beam crosses the base, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transmission: Option<f32>,
    /// The base's Beer-Lambert extinction per millimetre, linear RGB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption: Option<[f32; 3]>,
    /// The base's dielectric specular level, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specular: Option<f32>,
    /// The base's emitted colour, linear RGB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission: Option<[f32; 3]>,
    /// The base's emission multiplier, `0..=1000`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emission_strength: Option<f32>,
    /// The base's sheen layer weight, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheen: Option<f32>,
    /// The base's sheen layer roughness, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheen_roughness: Option<f32>,
    /// The base's sheen layer tint, linear RGB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheen_tint: Option<[f32; 3]>,
    /// The base's bump strength, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bump: Option<f32>,
    /// The base's subsurface scattering weight, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subsurface: Option<f32>,
    /// The base's subsurface mean penetration depth in micrometres (a wire Length).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subsurface_radius: Option<Length>,
    /// The base's GGX metal anisotropy, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anisotropy: Option<f32>,
    /// The base's glass per-channel index offset, `0..=0.5`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispersion: Option<f32>,
    /// Which axis of the decor picture the board's fibre runs along.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fibre_axis: Option<FibreAxis>,
    /// The decor picture and its placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decor: Option<DecorEdit>,
    /// Remove the decor from the base.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_decor: bool,
    /// The tangent-space normal map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal: Option<NormalEdit>,
    /// Remove the normal map.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_normal: bool,
    /// The procedural roughness noise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness_noise: Option<RoughnessNoiseEdit>,
    /// Remove the procedural roughness noise.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_roughness_noise: bool,
    /// The coat's weight, `0..=1`; a record without a coat gains one with the default gloss.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coat_weight: Option<f32>,
    /// The coat's gloss in percent, `0..=100`; a record without a coat gains one at full weight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coat_gloss: Option<f32>,
    /// The coat's own index of refraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coat_ior: Option<f32>,
    /// The coat's linear RGB tint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coat_tint: Option<[f32; 3]>,
    /// The coat's GGX anisotropy, `0..=1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coat_anisotropy: Option<f32>,
    /// Remove the coat.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_coat: bool,
    /// The procedural emboss of a Surface record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emboss: Option<EmbossEdit>,
    /// Remove the procedural emboss.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clear_emboss: bool,
    /// The emission controls of a Light record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<LightEdit>,
}

const fn is_false(value: &bool) -> bool {
    !*value
}

/// Why an edit was refused: nothing was named, a channel has no group on this record, or a value
/// crossed its range.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum EditError {
    /// The edit named no channel at all.
    #[error("no channel was named, so the record would stay as it is")]
    Empty,
    /// A base channel on a record that is only a coat (a finish).
    #[error("{id} (`{name}`) is a finish with no base group, so `{field}` has nothing to change")]
    NoBase {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
        /// The base channel the edit named.
        field: &'static str,
    },
    /// A base, coat or emboss channel on a Light record, which emits and does not shade.
    #[error("{id} (`{name}`) is an emission-only Light, so `{field}` has nothing to change")]
    LightField {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
        /// The surface channel the edit named.
        field: &'static str,
    },
    /// A Light channel on a Surface record.
    #[error("{id} (`{name}`) is a Surface, not a Light, so it has no light controls to change")]
    NotLight {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// A decor channel on a record with no decor to orient.
    #[error("{id} (`{name}`) has no decor, so it has no fibre axis or decor channel to set")]
    NoDecor {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// A normal-map strength on a record with no normal map.
    #[error("{id} (`{name}`) has no normal map, so it has no strength to change; name a picture first")]
    NoNormal {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// An emboss descriptor change on a record with no emboss.
    #[error("{id} (`{name}`) has no emboss to change; name a preset or a custom row first")]
    NoEmboss {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// A channel and its own clear flag were named together.
    #[error("{id} (`{name}`): `{field}` and its clear flag name two different edits; name one")]
    ClearConflict {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
        /// The channel named twice.
        field: &'static str,
    },
    /// An emboss edit named a preset and a custom row at once.
    #[error("{id} (`{name}`): an emboss names a preset or a custom row, not both")]
    EmbossChoice {
        /// The record's id.
        id: MaterialId,
        /// The record's name.
        name: String,
    },
    /// A Light named both a colour and a temperature in one edit.
    #[error("a Light names a colour or a temperature, one at a time, not both")]
    LightColourBoth,
    /// A channel value or the new name the record refused.
    #[error(transparent)]
    Material(#[from] MaterialError),
}

fn default_tile() -> Length {
    Length::from_micrometres(600_000)
}

fn default_noise_scale() -> Length {
    Length::from_micrometres(10_000)
}

impl DecorEdit {
    fn changed(&self) -> bool {
        self.picture.is_some()
            || self.width.is_some()
            || self.height.is_some()
            || self.offset.is_some()
            || self.direction.is_some()
            || self.projection.is_some()
            || self.fibre.is_some()
    }
}

impl NormalEdit {
    fn changed(&self) -> bool {
        self.picture.is_some()
            || self.strength.is_some()
            || self.width.is_some()
            || self.height.is_some()
            || self.offset.is_some()
            || self.direction.is_some()
            || self.projection.is_some()
    }
}

impl RoughnessNoiseEdit {
    fn changed(&self) -> bool {
        self.pattern.is_some() || self.strength.is_some() || self.scale.is_some()
    }
}

impl EmbossEdit {
    fn changed(&self) -> bool {
        self.preset.is_some()
            || self.custom.is_some()
            || self.copy_to_custom
            || self.length.is_some()
            || self.width.is_some()
            || self.depth.is_some()
            || self.grain_angle.is_some()
            || self.seed.is_some()
            || self.roughness.is_some()
            || self.contrast.is_some()
    }
}

impl LightEdit {
    fn changed(&self) -> bool {
        self.colour.is_some()
            || self.temperature.is_some()
            || self.intensity.is_some()
            || self.mask.is_some()
            || self.spread.is_some()
            || self.near_fade.is_some()
            || self.two_sided.is_some()
    }
}

impl MaterialEdit {
    /// Whether the edit names no channel.
    pub fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.group.is_none()
            && self.colour.is_none()
            && self.roughness.is_none()
            && self.metallic.is_none()
            && self.ior.is_none()
            && self.transmission.is_none()
            && self.absorption.is_none()
            && self.specular.is_none()
            && self.emission.is_none()
            && self.emission_strength.is_none()
            && self.sheen.is_none()
            && self.sheen_roughness.is_none()
            && self.sheen_tint.is_none()
            && self.bump.is_none()
            && self.subsurface.is_none()
            && self.subsurface_radius.is_none()
            && self.anisotropy.is_none()
            && self.dispersion.is_none()
            && self.fibre_axis.is_none()
            && self.decor.as_ref().is_none_or(|decor| !decor.changed())
            && !self.clear_decor
            && self.normal.as_ref().is_none_or(|normal| !normal.changed())
            && !self.clear_normal
            && self.roughness_noise.as_ref().is_none_or(|noise| !noise.changed())
            && !self.clear_roughness_noise
            && self.coat_weight.is_none()
            && self.coat_gloss.is_none()
            && self.coat_ior.is_none()
            && self.coat_tint.is_none()
            && self.coat_anisotropy.is_none()
            && !self.clear_coat
            && self.emboss.as_ref().is_none_or(|emboss| !emboss.changed())
            && !self.clear_emboss
            && self.light.as_ref().is_none_or(|light| !light.changed())
    }

    /// Whether any base channel is named (decor, normal and noise belong to the base).
    fn touches_base(&self) -> bool {
        self.colour.is_some()
            || self.roughness.is_some()
            || self.metallic.is_some()
            || self.ior.is_some()
            || self.transmission.is_some()
            || self.absorption.is_some()
            || self.specular.is_some()
            || self.emission.is_some()
            || self.emission_strength.is_some()
            || self.sheen.is_some()
            || self.sheen_roughness.is_some()
            || self.sheen_tint.is_some()
            || self.bump.is_some()
            || self.subsurface.is_some()
            || self.subsurface_radius.is_some()
            || self.anisotropy.is_some()
            || self.dispersion.is_some()
            || self.fibre_axis.is_some()
            || self.decor.as_ref().is_some_and(DecorEdit::changed)
            || self.clear_decor
            || self.normal.as_ref().is_some_and(NormalEdit::changed)
            || self.clear_normal
            || self.roughness_noise.as_ref().is_some_and(RoughnessNoiseEdit::changed)
            || self.clear_roughness_noise
    }

    /// Whether any coat channel is named.
    fn touches_coat(&self) -> bool {
        self.coat_weight.is_some()
            || self.coat_gloss.is_some()
            || self.coat_ior.is_some()
            || self.coat_tint.is_some()
            || self.coat_anisotropy.is_some()
            || self.clear_coat
    }

    /// The first channel this edit names, for the sentence a finish or a Light refuses.
    fn first_field(&self) -> &'static str {
        if self.colour.is_some() {
            "base colour"
        } else if self.roughness.is_some() {
            "base roughness"
        } else if self.metallic.is_some() {
            "base metallic"
        } else if self.ior.is_some() {
            "base ior"
        } else if self.transmission.is_some() {
            "base transmission"
        } else if self.absorption.is_some() {
            "base absorption"
        } else if self.specular.is_some() {
            "base specular"
        } else if self.emission.is_some() {
            "base emission"
        } else if self.emission_strength.is_some() {
            "base emission strength"
        } else if self.sheen.is_some() {
            "base sheen"
        } else if self.sheen_roughness.is_some() {
            "base sheen roughness"
        } else if self.sheen_tint.is_some() {
            "base sheen tint"
        } else if self.bump.is_some() {
            "base bump"
        } else if self.subsurface.is_some() {
            "base subsurface"
        } else if self.subsurface_radius.is_some() {
            "base subsurface radius"
        } else if self.anisotropy.is_some() {
            "base anisotropy"
        } else if self.dispersion.is_some() {
            "base dispersion"
        } else if self.decor.as_ref().is_some_and(DecorEdit::changed) || self.clear_decor {
            "decor"
        } else if self.normal.as_ref().is_some_and(NormalEdit::changed) || self.clear_normal {
            "normal map"
        } else if self.roughness_noise.as_ref().is_some_and(RoughnessNoiseEdit::changed) || self.clear_roughness_noise {
            "roughness noise"
        } else if self.emboss.as_ref().is_some_and(EmbossEdit::changed) || self.clear_emboss {
            "emboss"
        } else if self.touches_coat() {
            "coat"
        } else {
            "decor fibre axis"
        }
    }

    /// The channels this edit names, in the order a person reads them, for a readback line.
    pub fn channels(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        let mut push = |present: bool, name: &'static str| {
            if present {
                names.push(name);
            }
        };
        push(self.name.is_some(), "name");
        push(self.group.is_some(), "group");
        push(self.colour.is_some(), "base.colour");
        push(self.roughness.is_some(), "base.roughness");
        push(self.metallic.is_some(), "base.metallic");
        push(self.ior.is_some(), "base.ior");
        push(self.transmission.is_some(), "base.transmission");
        push(self.absorption.is_some(), "base.absorption");
        push(self.specular.is_some(), "base.specular");
        push(self.emission.is_some(), "base.emission");
        push(self.emission_strength.is_some(), "base.emission_strength");
        push(self.sheen.is_some(), "base.sheen");
        push(self.sheen_roughness.is_some(), "base.sheen_roughness");
        push(self.sheen_tint.is_some(), "base.sheen_tint");
        push(self.bump.is_some(), "base.bump");
        push(self.subsurface.is_some(), "base.subsurface");
        push(self.subsurface_radius.is_some(), "base.subsurface_radius");
        push(self.anisotropy.is_some(), "base.anisotropy");
        push(self.dispersion.is_some(), "base.dispersion");
        push(self.decor.as_ref().is_some_and(DecorEdit::changed) || self.clear_decor, "decor");
        push(self.fibre_axis.is_some(), "decor.fibre");
        push(self.normal.as_ref().is_some_and(NormalEdit::changed) || self.clear_normal, "normal_map");
        push(
            self.roughness_noise.as_ref().is_some_and(RoughnessNoiseEdit::changed) || self.clear_roughness_noise,
            "roughness_noise",
        );
        push(self.coat_weight.is_some(), "coat.weight");
        push(self.coat_gloss.is_some(), "coat.gloss");
        push(self.coat_ior.is_some(), "coat.ior");
        push(self.coat_tint.is_some(), "coat.tint");
        push(self.coat_anisotropy.is_some(), "coat.anisotropy");
        push(self.clear_coat, "coat.clear");
        push(self.emboss.as_ref().is_some_and(EmbossEdit::changed) || self.clear_emboss, "emboss");
        push(
            self.light.as_ref().is_some_and(LightEdit::changed)
                || (self.emission.is_some() && self.light.is_none())
                || (self.emission_strength.is_some() && self.light.is_none()),
            "light",
        );
        names
    }

    /// Applies the edit to `record`, keeping every channel the edit did not name.
    ///
    /// A record with no coat gains one with the window's defaults (full weight, 70 % gloss, glass
    /// index) before a coat channel is written, so a board can be given a satin finish in one act.
    /// A base channel on a coat-only record, a base channel on a Light, a Light control on a
    /// Surface, or a decor channel on a record with no decor is refused with the record named.
    pub fn apply(&self, record: &Material) -> Result<Material, EditError> {
        if self.is_empty() {
            return Err(EditError::Empty);
        }
        let id = record.id();
        let name = self.name.clone().unwrap_or_else(|| record.name().to_owned());
        if record.is_light() {
            return self.apply_light(record, name);
        }
        if self.light.as_ref().is_some_and(LightEdit::changed) {
            return Err(EditError::NotLight { id, name: record.name().to_owned() });
        }
        let base = if self.touches_base() {
            let Some(existing) = record.base() else {
                return Err(EditError::NoBase { id, name: record.name().to_owned(), field: self.first_field() });
            };
            Some(self.apply_base(existing.clone(), id, record.name())?)
        } else {
            record.base().cloned()
        };
        let coat = if self.clear_coat {
            if self.coat_weight.is_some()
                || self.coat_gloss.is_some()
                || self.coat_ior.is_some()
                || self.coat_tint.is_some()
                || self.coat_anisotropy.is_some()
            {
                return Err(EditError::ClearConflict { id, name: record.name().to_owned(), field: "coat" });
            }
            None
        } else if self.touches_coat() {
            let mut coat = match record.coat() {
                Some(coat) => *coat,
                None => Coat::new(1.0, 70.0, Coat::IOR)?,
            };
            if let Some(weight) = self.coat_weight {
                coat = coat.with_weight(weight)?;
            }
            if let Some(gloss) = self.coat_gloss {
                coat = coat.with_gloss(gloss)?;
            }
            if let Some(ior) = self.coat_ior {
                coat = coat.with_ior(ior)?;
            }
            if let Some(tint) = self.coat_tint {
                coat = coat.with_tint(tint)?;
            }
            if let Some(anisotropy) = self.coat_anisotropy {
                coat = coat.with_anisotropy(anisotropy)?;
            }
            Some(coat)
        } else {
            record.coat().copied()
        };
        let emboss = if self.clear_emboss {
            if self.emboss.as_ref().is_some_and(EmbossEdit::changed) {
                return Err(EditError::ClearConflict { id, name: record.name().to_owned(), field: "emboss" });
            }
            None
        } else if self.emboss.as_ref().is_some_and(EmbossEdit::changed) {
            Some(self.apply_emboss(record, id)?)
        } else {
            record.emboss().cloned()
        };
        let material = Material::new(id, name, base, coat)?.with_emboss(emboss)?;
        match &self.group {
            Some(group) => Ok(material.with_group(group.clone())?),
            None => match record.group() {
                Some(group) => Ok(material.with_group(group)?),
                None => Ok(material),
            },
        }
    }

    fn apply_light(&self, record: &Material, name: String) -> Result<Material, EditError> {
        let id = record.id();
        if self.touches_coat() || self.touches_base() && !(self.emission.is_some() || self.emission_strength.is_some())
        {
            return Err(EditError::LightField { id, name: record.name().to_owned(), field: self.first_field() });
        }
        let Some(existing) = record.light_block() else {
            return Err(EditError::LightField { id, name: record.name().to_owned(), field: self.first_field() });
        };
        let mut light = existing.clone();
        let mut colour_mode_set = false;
        if let Some(edit) = &self.light {
            if edit.colour.is_some() && edit.temperature.is_some() {
                return Err(EditError::LightColourBoth);
            }
            if let Some(colour) = edit.colour {
                light = light.with_colour(LightColour::Colour(colour))?;
                colour_mode_set = true;
            }
            if let Some(kelvin) = edit.temperature {
                light = light.with_colour(LightColour::Temperature(kelvin))?;
                colour_mode_set = true;
            }
            if let Some(intensity) = edit.intensity {
                light = light.with_intensity(intensity)?;
            }
            if let Some(mask) = &edit.mask {
                let trimmed = mask.trim();
                if trimmed.is_empty() {
                    light = light.with_mask(None::<String>)?;
                } else {
                    light = light.with_mask(Some(trimmed.to_owned()))?;
                }
            }
            if let Some(spread) = edit.spread {
                light = light.with_spread(spread)?;
            }
            if let Some([start, end]) = edit.near_fade {
                light = light.with_near_fade(start, end)?;
            }
            if let Some(two_sided) = edit.two_sided {
                light = light.with_two_sided(two_sided);
            }
        }
        if let Some(colour) = self.emission {
            if colour_mode_set {
                return Err(EditError::LightColourBoth);
            }
            light = light.with_colour(LightColour::Colour(colour))?;
        }
        if let Some(strength) = self.emission_strength
            && self.light.as_ref().is_none_or(|edit| edit.intensity.is_none())
        {
            light = light.with_intensity(strength)?;
        }
        let material = Material::light(id, name, light)?;
        match &self.group {
            Some(group) => Ok(material.with_group(group.clone())?),
            None => match record.group() {
                Some(group) => Ok(material.with_group(group)?),
                None => Ok(material),
            },
        }
    }

    fn apply_base(&self, base: Base, id: MaterialId, record_name: &str) -> Result<Base, EditError> {
        let mut base = base;
        if let Some(colour) = self.colour {
            base = base.with_colour(colour)?;
        }
        if let Some(roughness) = self.roughness {
            base = base.with_roughness(roughness)?;
        }
        if let Some(metallic) = self.metallic {
            base = base.with_metallic(metallic)?;
        }
        if let Some(ior) = self.ior {
            base = base.with_ior(ior)?;
        }
        if let Some(transmission) = self.transmission {
            base = base.with_transmission(transmission)?;
        }
        if let Some(absorption) = self.absorption {
            base = base.with_absorption(absorption)?;
        }
        if let Some(specular) = self.specular {
            base = base.with_specular(specular)?;
        }
        if self.emission.is_some() || self.emission_strength.is_some() {
            let colour = self.emission.unwrap_or_else(|| base.emission());
            let strength = self.emission_strength.unwrap_or_else(|| base.emission_strength());
            base = base.with_emission(colour, strength)?;
        }
        if self.sheen.is_some() || self.sheen_roughness.is_some() || self.sheen_tint.is_some() {
            let weight = self.sheen.unwrap_or_else(|| base.sheen());
            let roughness = self.sheen_roughness.unwrap_or_else(|| base.sheen_roughness());
            let tint = self.sheen_tint.unwrap_or_else(|| base.sheen_tint());
            base = base.with_sheen(weight, roughness, tint)?;
        }
        if let Some(bump) = self.bump {
            base = base.with_bump(bump)?;
        }
        if let Some(subsurface) = self.subsurface {
            base = base.with_subsurface(subsurface)?;
        }
        if let Some(radius) = self.subsurface_radius {
            base = base.with_subsurface_radius(radius)?;
        }
        if let Some(anisotropy) = self.anisotropy {
            base = base.with_anisotropy(anisotropy)?;
        }
        if let Some(dispersion) = self.dispersion {
            base = base.with_dispersion(dispersion)?;
        }
        if self.clear_decor {
            if self.decor.as_ref().is_some_and(DecorEdit::changed) {
                return Err(EditError::ClearConflict { id, name: record_name.to_owned(), field: "decor" });
            }
            base = base.with_decor(None);
        } else if let Some(decor_edit) = &self.decor
            && decor_edit.changed()
        {
            base = apply_decor(base, decor_edit, self.fibre_axis, id, record_name)?;
        } else if let Some(fibre) = self.fibre_axis {
            let Some(decor) = base.decor().cloned() else {
                return Err(EditError::NoDecor { id, name: record_name.to_owned() });
            };
            base = base.with_decor(Some(decor.with_fibre(fibre)));
        }
        if self.clear_normal {
            if self.normal.as_ref().is_some_and(NormalEdit::changed) {
                return Err(EditError::ClearConflict { id, name: record_name.to_owned(), field: "normal map" });
            }
            base = base.without_normal_map();
        } else if let Some(normal_edit) = &self.normal
            && normal_edit.changed()
        {
            apply_normal(&mut base, normal_edit, id, record_name)?;
        }
        if self.clear_roughness_noise {
            if self.roughness_noise.as_ref().is_some_and(RoughnessNoiseEdit::changed) {
                return Err(EditError::ClearConflict { id, name: record_name.to_owned(), field: "roughness noise" });
            }
            base = base.without_roughness_noise();
        } else if let Some(noise_edit) = &self.roughness_noise
            && noise_edit.changed()
        {
            let current = base.roughness_noise();
            let pattern = noise_edit.pattern.or(current.map(|noise| noise.pattern())).unwrap_or(RoughnessPattern::Fine);
            let strength = noise_edit.strength.or(current.map(|noise| noise.strength())).unwrap_or(0.15);
            let scale = noise_edit.scale.or(current.map(|noise| noise.scale())).unwrap_or_else(default_noise_scale);
            base = base.with_roughness_noise(pattern, strength, scale)?;
        }
        Ok(base)
    }

    fn apply_emboss(&self, record: &Material, id: MaterialId) -> Result<Emboss, EditError> {
        let edit = self.emboss.as_ref().ok_or(EditError::Empty)?;
        if edit.preset.is_some() && edit.custom.is_some() {
            return Err(EditError::EmbossChoice { id, name: record.name().to_owned() });
        }
        let existing = record.emboss().cloned();
        let mut emboss = if let Some(preset) = edit.preset {
            Emboss::preset(preset)?
        } else if let Some(custom) = &edit.custom {
            Emboss::custom(custom.clone())?
        } else {
            let Some(old) = existing else {
                return Err(EditError::NoEmboss { id, name: record.name().to_owned() });
            };
            if edit.copy_to_custom && old.kind().preset().is_some() {
                let settings = old.kind().settings();
                Emboss::custom(settings)?
                    .with_board(old.length(), old.width())?
                    .with_depth(old.depth())?
                    .with_grain_angle(old.grain_angle())?
                    .with_seed(old.seed())
                    .with_roughness(old.roughness())?
                    .with_contrast(old.contrast())?
            } else {
                old
            }
        };
        if let Some(length) = edit.length {
            emboss = emboss.with_length(length)?;
        }
        if let Some(width) = edit.width {
            emboss = emboss.with_width(width)?;
        }
        if let Some(depth) = edit.depth {
            emboss = emboss.with_depth(depth)?;
        }
        if let Some(angle) = edit.grain_angle {
            emboss = emboss.with_grain_angle(angle)?;
        }
        if let Some(seed) = edit.seed {
            emboss = emboss.with_seed(seed);
        }
        if let Some(roughness) = edit.roughness {
            emboss = emboss.with_roughness(roughness)?;
        }
        if let Some(contrast) = edit.contrast {
            emboss = emboss.with_contrast(contrast)?;
        }
        emboss.validated()?;
        Ok(emboss)
    }
}

fn apply_decor(
    base: Base,
    edit: &DecorEdit,
    fibre_axis: Option<FibreAxis>,
    id: MaterialId,
    record_name: &str,
) -> Result<Base, EditError> {
    let existing = base.decor().cloned();
    let clears = edit.picture.as_deref().is_some_and(|picture| picture.trim().is_empty());
    if clears {
        return Ok(base.with_decor(None));
    }
    let decor = if let Some(picture) = edit.picture.as_deref() {
        let picture = picture.trim();
        match &existing {
            Some(old) => {
                let width = edit.width.unwrap_or(old.width());
                let height = edit.height.unwrap_or(old.height());
                let offset = edit.offset.unwrap_or(old.offset());
                let direction = edit.direction.unwrap_or(old.direction());
                let projection = edit.projection.unwrap_or(old.projection());
                let fibre = edit.fibre.or(fibre_axis).unwrap_or(old.fibre());
                Decor::directed(picture, width, height, offset, direction, projection)?.with_fibre(fibre)
            }
            None => {
                let width = edit.width.unwrap_or_else(default_tile);
                let height = edit.height.unwrap_or(width);
                let offset = edit.offset.unwrap_or([Length::ZERO; 2]);
                let direction = edit.direction.unwrap_or(DecorDirection::AlongLength);
                let projection = edit.projection.unwrap_or(DecorProjection::Planar);
                let fibre = edit.fibre.or(fibre_axis).unwrap_or(FibreAxis::Width);
                Decor::directed(picture, width, height, offset, direction, projection)?.with_fibre(fibre)
            }
        }
    } else {
        let Some(old) = existing else {
            return Err(EditError::NoDecor { id, name: record_name.to_owned() });
        };
        let width = edit.width.unwrap_or(old.width());
        let height = edit.height.unwrap_or(old.height());
        let offset = edit.offset.unwrap_or(old.offset());
        let direction = edit.direction.unwrap_or(old.direction());
        let projection = edit.projection.unwrap_or(old.projection());
        let fibre = edit.fibre.or(fibre_axis).unwrap_or(old.fibre());
        Decor::directed(old.picture(), width, height, offset, direction, projection)?.with_fibre(fibre)
    };
    Ok(base.with_decor(Some(decor)))
}

fn apply_normal(base: &mut Base, edit: &NormalEdit, id: MaterialId, record_name: &str) -> Result<(), EditError> {
    let current = base.normal_map().cloned();
    if edit.picture.as_deref().is_some_and(|picture| picture.trim().is_empty()) {
        *base = base.clone().without_normal_map();
        return Ok(());
    }
    let decor = base.decor().cloned();
    let width = edit
        .width
        .or_else(|| current.as_ref().map(NormalMap::width))
        .or_else(|| decor.as_ref().map(Decor::width))
        .unwrap_or(Length::from_micrometres(600_000));
    let height = edit
        .height
        .or_else(|| current.as_ref().map(NormalMap::height))
        .or_else(|| decor.as_ref().map(Decor::height))
        .unwrap_or(Length::from_micrometres(600_000));
    let offset = edit
        .offset
        .or_else(|| current.as_ref().map(NormalMap::offset))
        .or_else(|| decor.as_ref().map(Decor::offset))
        .unwrap_or([Length::ZERO; 2]);
    let direction = edit
        .direction
        .or_else(|| current.as_ref().map(NormalMap::direction))
        .or_else(|| decor.as_ref().map(Decor::direction))
        .unwrap_or(DecorDirection::AlongLength);
    let projection = edit
        .projection
        .or_else(|| current.as_ref().map(NormalMap::projection))
        .or_else(|| decor.as_ref().map(Decor::projection))
        .unwrap_or(DecorProjection::Planar);
    let picture = match edit.picture.as_deref() {
        Some(picture) => picture.trim().to_owned(),
        None => match current.as_ref() {
            Some(old) => old.picture().to_owned(),
            None => return Err(EditError::NoNormal { id, name: record_name.to_owned() }),
        },
    };
    let strength = edit.strength.or_else(|| current.as_ref().map(NormalMap::strength)).unwrap_or(1.0);
    let normal = NormalMap::mapped(picture, strength, width, height, offset, direction, projection)?;
    *base = base.clone().with_normal(normal);
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use units::Length;

    use super::*;
    use crate::emboss::{EmbossPreset, EmbossSettings};
    use crate::material::{Base, Decor, Material, MaterialKind, Turns};

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn board() -> Material {
        let decor = Decor::new("textures/oak.png", Length::from_millimetres(600).expect("a length"), Turns::ALONG)
            .expect("a decor");
        let base = Base::new([0.6, 0.4, 0.2], Some(decor), 0.9, 0.0, 1.5, 0.0, [0.0; 3]).expect("a board");
        Material::of_base(id(1), "Oak", base).expect("a record")
    }

    fn lamp() -> Material {
        Material::light(id(2), "Warm lamp", Light::warm()).expect("a light")
    }

    #[test]
    fn one_channel_changes_and_the_rest_of_the_record_stays() {
        let edited = MaterialEdit { roughness: Some(0.35), ..MaterialEdit::default() }
            .apply(&board())
            .expect("the edit applies");
        let base = edited.base().expect("a board");
        assert_eq!(base.roughness(), 0.35);
        assert_eq!(base.colour(), [0.6, 0.4, 0.2]);
        assert_eq!(base.decor().map(Decor::picture), Some("textures/oak.png"));
        assert_eq!(edited.name(), "Oak");
    }

    #[test]
    fn a_finish_gloss_adds_a_coat_and_keeps_the_board_under_it() {
        let edited = MaterialEdit { coat_gloss: Some(50.0), ..MaterialEdit::default() }
            .apply(&board())
            .expect("the edit applies");
        let coat = edited.coat().expect("a coat appeared");
        assert_eq!(coat.weight(), 1.0);
        assert_eq!(coat.gloss(), 50.0);
        assert_eq!(edited.base().map(Base::roughness), Some(0.9));
        let reweighed = MaterialEdit { coat_weight: Some(0.4), ..MaterialEdit::default() }
            .apply(&edited)
            .expect("the weight changes");
        assert_eq!(reweighed.coat().map(Coat::gloss), Some(50.0));
        assert_eq!(reweighed.coat().map(Coat::weight), Some(0.4));
    }

    #[test]
    fn the_fibre_axis_turns_the_decor_and_a_record_without_one_refuses() {
        let edited = MaterialEdit { fibre_axis: Some(FibreAxis::Height), ..MaterialEdit::default() }
            .apply(&board())
            .expect("the edit applies");
        assert_eq!(edited.base().and_then(Base::decor).map(Decor::fibre), Some(FibreAxis::Height));
        let plain = Material::of_base(id(2), "Paint", Base::matte([0.9; 3]).expect("a board")).expect("a record");
        let error = MaterialEdit { fibre_axis: Some(FibreAxis::Height), ..MaterialEdit::default() }
            .apply(&plain)
            .expect_err("no decor, no fibre axis");
        assert!(matches!(error, EditError::NoDecor { .. }), "{error}");
    }

    #[test]
    fn a_value_out_of_range_names_the_field_and_the_range() {
        let error = MaterialEdit { roughness: Some(1.5), ..MaterialEdit::default() }
            .apply(&board())
            .expect_err("roughness past one");
        let text = error.to_string();
        assert!(text.contains("base roughness") && text.contains("1.5"), "{text}");
        let empty = MaterialEdit::default().apply(&board()).expect_err("nothing named");
        assert_eq!(empty, EditError::Empty);
    }

    #[test]
    fn a_base_channel_on_a_finish_record_is_refused_naming_the_record() {
        let finish =
            Material::new(id(9), "Lacquer", None, Some(Coat::glossed(90.0).expect("a coat"))).expect("a finish record");
        let error = MaterialEdit { roughness: Some(0.4), ..MaterialEdit::default() }
            .apply(&finish)
            .expect_err("a finish has no base");
        let text = error.to_string();
        assert!(text.contains("Lacquer") && text.contains("base roughness"), "{text}");
    }

    #[test]
    fn every_surface_channel_round_trips_through_one_edit() {
        let edited = MaterialEdit {
            colour: Some([0.1, 0.2, 0.3]),
            roughness: Some(0.5),
            metallic: Some(0.2),
            ior: Some(1.6),
            transmission: Some(0.4),
            absorption: Some([0.05, 0.1, 0.2]),
            specular: Some(0.3),
            emission: Some([0.9, 0.8, 0.7]),
            emission_strength: Some(2.0),
            sheen: Some(0.25),
            sheen_roughness: Some(0.4),
            sheen_tint: Some([0.8, 0.9, 1.0]),
            bump: Some(0.15),
            decor: Some(DecorEdit {
                width: Some(Length::from_millimetres(1200).expect("a length")),
                height: Some(Length::from_millimetres(2800).expect("a length")),
                offset: Some([Length::from_millimetres(5).expect("a length"), Length::ZERO]),
                direction: Some(DecorDirection::AlongWidth),
                projection: Some(DecorProjection::Box),
                fibre: Some(FibreAxis::Height),
                picture: None,
            }),
            normal: Some(NormalEdit {
                picture: Some("textures/oak_n.png".to_owned()),
                strength: Some(0.6),
                ..NormalEdit::default()
            }),
            roughness_noise: Some(RoughnessNoiseEdit {
                pattern: Some(RoughnessPattern::Grain),
                strength: Some(0.2),
                scale: Some(Length::from_millimetres(2).expect("a length")),
            }),
            coat_weight: Some(0.8),
            coat_gloss: Some(90.0),
            coat_ior: Some(1.55),
            coat_tint: Some([1.0, 0.9, 0.8]),
            group: Some("Wood/Oak".to_owned()),
            emboss: Some(EmbossEdit {
                preset: Some(EmbossPreset::St10),
                length: Some(Length::from_millimetres(2800).expect("a length")),
                width: Some(Length::from_millimetres(1200).expect("a length")),
                ..EmbossEdit::default()
            }),
            ..MaterialEdit::default()
        };
        let record = edited.apply(&board()).expect("every channel applies");
        let base = record.base().expect("base");
        assert_eq!(base.transmission(), 0.4);
        assert_eq!(base.absorption(), [0.05, 0.1, 0.2]);
        assert_eq!(base.sheen(), 0.25);
        assert_eq!(base.decor().map(Decor::projection), Some(DecorProjection::Box));
        assert_eq!(base.decor().map(Decor::fibre), Some(FibreAxis::Height));
        assert_eq!(base.normal_map().map(|normal| normal.strength()), Some(0.6));
        assert_eq!(base.roughness_noise().map(|noise| noise.strength()), Some(0.2));
        assert_eq!(record.coat().map(Coat::gloss), Some(90.0));
        assert_eq!(record.group(), Some("Wood/Oak"));
        assert_eq!(record.emboss().and_then(|emboss| emboss.kind().preset()), Some(EmbossPreset::St10));
        assert_eq!(
            record.emboss().map(|emboss| emboss.length()),
            Some(Length::from_millimetres(2800).expect("a length"))
        );
        assert_eq!(
            record.emboss().map(|emboss| emboss.width()),
            Some(Length::from_millimetres(1200).expect("a length"))
        );
    }

    #[test]
    fn clearing_channels_removes_them_and_a_conflicting_edit_is_refused() {
        let with_extras = MaterialEdit {
            normal: Some(NormalEdit {
                picture: Some("textures/n.png".to_owned()),
                strength: Some(1.0),
                ..NormalEdit::default()
            }),
            roughness_noise: Some(RoughnessNoiseEdit {
                pattern: Some(RoughnessPattern::Fine),
                ..RoughnessNoiseEdit::default()
            }),
            coat_gloss: Some(60.0),
            emboss: Some(EmbossEdit { preset: Some(EmbossPreset::Pm), ..EmbossEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&board())
        .expect("extras apply");
        let cleared = MaterialEdit {
            clear_decor: true,
            clear_normal: true,
            clear_roughness_noise: true,
            clear_coat: true,
            clear_emboss: true,
            ..MaterialEdit::default()
        }
        .apply(&with_extras)
        .expect("everything clears");
        let base = cleared.base().expect("base");
        assert!(base.decor().is_none() && base.normal_map().is_none() && base.roughness_noise().is_none());
        assert!(cleared.coat().is_none() && cleared.emboss().is_none());
        let conflict = MaterialEdit { clear_coat: true, coat_gloss: Some(50.0), ..MaterialEdit::default() }
            .apply(&with_extras)
            .expect_err("a clear and a value together");
        assert!(matches!(conflict, EditError::ClearConflict { .. }), "{conflict}");
    }

    #[test]
    fn a_light_edit_changes_every_light_channel_and_refuses_surface_channels() {
        let km = |value: i64| Length::from_millimetres(value).expect("a length");
        let edited = MaterialEdit {
            light: Some(LightEdit {
                temperature: Some(3000.0),
                intensity: Some(8.0),
                mask: Some("textures/mask.png".to_owned()),
                spread: Some(0.75),
                near_fade: Some([km(20), km(200)]),
                two_sided: Some(true),
                colour: None,
            }),
            group: Some("Lamps".to_owned()),
            ..MaterialEdit::default()
        }
        .apply(&lamp())
        .expect("the Light edit applies");
        assert_eq!(edited.kind(), MaterialKind::Light);
        let light = edited.light_block().expect("light");
        assert_eq!(light.colour_mode().kelvin(), Some(3000.0));
        assert_eq!(light.intensity(), 8.0);
        assert_eq!(light.mask(), Some("textures/mask.png"));
        assert_eq!(light.spread(), 0.75);
        assert_eq!(light.near_fade(), [km(20), km(200)]);
        assert!(light.two_sided());
        assert_eq!(edited.group(), Some("Lamps"));

        let both = MaterialEdit {
            light: Some(LightEdit { colour: Some([1.0; 3]), temperature: Some(3000.0), ..LightEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&lamp())
        .expect_err("colour and temperature together");
        assert_eq!(both, EditError::LightColourBoth);
        let not_light = MaterialEdit {
            light: Some(LightEdit { intensity: Some(2.0), ..LightEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&board())
        .expect_err("a surface has no light controls");
        assert!(matches!(not_light, EditError::NotLight { .. }), "{not_light}");
        let light_base = MaterialEdit { colour: Some([1.0; 3]), ..MaterialEdit::default() }
            .apply(&lamp())
            .expect_err("a light has no base colour");
        assert!(matches!(light_base, EditError::LightField { .. }), "{light_base}");
    }

    #[test]
    fn a_preset_emboss_can_become_a_custom_row_and_a_custom_row_is_validated() {
        let preset = MaterialEdit {
            emboss: Some(EmbossEdit { preset: Some(EmbossPreset::St10), ..EmbossEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&board())
        .expect("a preset applies");
        let custom = MaterialEdit {
            emboss: Some(EmbossEdit { copy_to_custom: true, ..EmbossEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&preset)
        .expect("the preset row becomes custom");
        assert!(custom.emboss().is_some_and(|emboss| emboss.kind().preset().is_none()));
        let row = EmbossSettings { bands: 12, ..EmbossSettings::FLAT };
        let direct = MaterialEdit {
            emboss: Some(EmbossEdit { custom: Some(row), ..EmbossEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&board())
        .expect("a custom row applies");
        assert!(direct.emboss().is_some_and(|emboss| emboss.kind().preset().is_none()));
        let missing = MaterialEdit {
            emboss: Some(EmbossEdit { seed: Some(3), ..EmbossEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&board())
        .expect_err("no emboss to change");
        assert!(matches!(missing, EditError::NoEmboss { .. }), "{missing}");
    }

    #[test]
    fn an_edit_round_trips_through_json_with_unknown_keys_refused() {
        let edit = MaterialEdit {
            light: Some(LightEdit { intensity: Some(4.0), ..LightEdit::default() }),
            ..MaterialEdit::default()
        };
        let text = serde_json::to_string(&edit).expect("serialize");
        let read: MaterialEdit = serde_json::from_str(&text).expect("parse");
        assert_eq!(read, edit);
        assert!(serde_json::from_str::<MaterialEdit>(r#"{"bogus": 1}"#).is_err());
    }
    #[test]
    fn a_normal_edit_sets_its_own_placement_and_keeps_it_when_only_strength_changes() {
        let base = Base::matte([0.5, 0.4, 0.3]).expect("a board");
        let record = Material::of_base(id(1), "Oak", base).expect("a record");
        let mm = |value: i64| Length::from_millimetres(value).expect("a length");
        let edit = MaterialEdit {
            normal: Some(NormalEdit {
                picture: Some("textures/n.png".to_owned()),
                strength: Some(0.8),
                width: Some(mm(300)),
                height: Some(mm(200)),
                offset: Some([mm(10), mm(20)]),
                direction: Some(DecorDirection::AlongWidth),
                projection: Some(DecorProjection::Box),
            }),
            ..MaterialEdit::default()
        };
        let edited = edit.apply(&record).expect("the edit applies");
        let normal = edited.base().and_then(Base::normal_map).expect("a normal map");
        assert_eq!(normal.picture(), "textures/n.png");
        assert_eq!(normal.strength(), 0.8);
        assert_eq!(normal.width(), mm(300));
        assert_eq!(normal.height(), mm(200));
        assert_eq!(normal.offset(), [mm(10), mm(20)]);
        assert_eq!(normal.direction(), DecorDirection::AlongWidth);
        assert_eq!(normal.projection(), DecorProjection::Box);
        let restrength = MaterialEdit {
            normal: Some(NormalEdit { strength: Some(1.2), ..NormalEdit::default() }),
            ..MaterialEdit::default()
        }
        .apply(&edited)
        .expect("a strength-only edit applies");
        let normal = restrength.base().and_then(Base::normal_map).expect("a normal map");
        assert_eq!(normal.strength(), 1.2);
        assert_eq!(normal.width(), mm(300), "the placement is kept");
        assert_eq!(normal.offset(), [mm(10), mm(20)]);
        assert_eq!(normal.projection(), DecorProjection::Box);
    }
}
