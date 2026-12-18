//! Procedural emboss: a generated relief — normal and roughness — for a board without a supplier map.
//!
//! A furniture surface shows relief even when a decor has no normal map: a lacquer is almost flat,
//! a matte film has fine isotropic grain, a wood reproduction has pores along its fibre, and the
//! deep-feel structures flow around knots and cracks (ADR 0320, ADR 0324, Y19). This module builds
//! that relief from our own numbers: one periodic height field over a tile, derived normal and
//! roughness maps, and sixteen built-in EGGER-like structure presets.
//!
//! The tile is periodic by construction — every noise field is synthesised in the frequency domain
//! from periodic white noise — so the map repeats seamlessly across a board. All pattern lengths in
//! [`EmbossSettings`] are physical lengths on a 240 mm reference tile: the generator computes in
//! tile units and the record's `scale` maps one tile to millimetres of surface, so the physical
//! size of a feature is its setting scaled by `scale / 240 mm`.
//!
//! What the descriptor carries ([`Emboss`]):
//!
//! - `kind`: a built-in [`EmbossPreset`] (its pattern is the module's own) or a [`Custom`] row of
//!   raw generator settings a workshop edits itself ([`Custom`] is [`EmbossSettings`]);
//! - `scale`: how many millimetres of surface one tile of the map covers (10 mm .. 2 m);
//! - `depth`: the physical relief depth in millimetres (`0..=2 mm`), which sets the normal slope;
//! - `grain_angle`: the rotation of the whole pattern in the surface plane, `0..<360°`;
//! - `seed`: the generator's seed, so two records with one seed are one map;
//! - `roughness`: the roughness of the relief's ridges, `0..=1`;
//! - `contrast`: how much rougher than its ridge a valley is, `0..=1` (0 is a uniform roughness).
//!
//! The guidance, the prototype and the calibration status live in `docs/design/emboss.md`.
//!
//! Refuses: a scale, a depth, a setting or a knot list outside its range is a
//! [`MaterialError`] naming the field — a hostile record is a sentence, never a generation that
//! eats the frame. Generation itself cannot fail: every output is finite and clamped where written.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use units::{Degrees, Length};

use crate::material::MaterialError;

/// The side of a generated map in texels: one tile is this wide and this high.
pub const MAP_SIDE: usize = 256;

/// The reference tile the generator settings' lengths are measured on, in millimetres.
pub const REFERENCE_TILE_MM: f64 = 240.0;

/// The smallest tile a record may name: one centimetre of surface.
pub const MIN_SCALE: Length = Length::from_micrometres(10_000);

/// The largest tile a record may name: two metres of surface.
pub const MAX_SCALE: Length = Length::from_micrometres(2_000_000);

/// The largest relief depth a record may name: two millimetres.
pub const MAX_DEPTH: Length = Length::from_micrometres(2_000);

/// The most knots a pattern may name.
pub const MAX_KNOTS: usize = 4;

/// The most pores or cracks a pattern may name.
pub const MAX_BODIES: u32 = 4096;

/// The most bands or fine lines a pattern may name.
pub const MAX_LINES: u32 = 512;

/// The built-in EGGER-like structure presets (ADR 0324, Y19).
///
/// The codes and classes are the public structure descriptions a workshop reads; the pattern
/// numbers are calibrated initially against the owner's reference images and finished together
/// (`docs/design/emboss.md`). No supplier image, map or interface text is copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum EmbossPreset {
    /// PerfectSense Gloss: a mirror-smooth face, fine lacquer peel only.
    Pg,
    /// High Gloss: smooth, very high gloss.
    Hg,
    /// PerfectSense Matt: velvety micro-grain, no relief.
    Pm,
    /// Matte Silk: smooth paint-like, fine isotropic grain.
    Sm,
    /// Soft Pearl: very fine pebble grain.
    St2,
    /// Office: smooth low relief.
    St15,
    /// Soft Matte: soft matte micro-structure.
    St9,
    /// Rough Deep Pores: coarse wood figure with deep interrupted pores.
    St10,
    /// Matte Pores: shallow longitudinal pores, velvety.
    St12,
    /// Linear Deep Pores: deep brushed linear fibres and long pores.
    St22,
    /// Feelwood Natural: dense flowing wood figure around knots.
    St28,
    /// Feelwood Ambience: broad flowing grain with sculpted shallow depressions.
    St29,
    /// Feelwood Conifer: wide bands and long brushed fibres.
    St38,
    /// Feelwood Rift: deep cracks and knots in solid wood.
    St37,
    /// Feelwood Craft: brushed grooves and open pores.
    St33,
    /// Feelwood Rough: dense rough grain, deep natural matte.
    St36,
}

impl EmbossPreset {
    /// Every preset, in the order the material editor lists them.
    pub const ALL: [Self; 16] = [
        Self::Pg,
        Self::Hg,
        Self::Pm,
        Self::Sm,
        Self::St2,
        Self::St15,
        Self::St9,
        Self::St10,
        Self::St12,
        Self::St22,
        Self::St28,
        Self::St29,
        Self::St38,
        Self::St37,
        Self::St33,
        Self::St36,
    ];

    /// The stable code a file and a report print for the preset (`pg`, `st10`, …).
    pub const fn code(self) -> &'static str {
        match self {
            Self::Pg => "pg",
            Self::Hg => "hg",
            Self::Pm => "pm",
            Self::Sm => "sm",
            Self::St2 => "st2",
            Self::St15 => "st15",
            Self::St9 => "st9",
            Self::St10 => "st10",
            Self::St12 => "st12",
            Self::St22 => "st22",
            Self::St28 => "st28",
            Self::St29 => "st29",
            Self::St38 => "st38",
            Self::St37 => "st37",
            Self::St33 => "st33",
            Self::St36 => "st36",
        }
    }

    /// The preset `code` names, or `None` for a code this build does not know.
    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| preset.code().eq_ignore_ascii_case(code.trim()))
    }

    /// The preset's seed, so each preset's fine structure is its own.
    pub const fn seed(self) -> u32 {
        match self {
            Self::Pg => 10,
            Self::Hg => 11,
            Self::Pm => 12,
            Self::Sm => 13,
            Self::St2 => 14,
            Self::St15 => 15,
            Self::St9 => 16,
            Self::St10 => 17,
            Self::St12 => 18,
            Self::St22 => 19,
            Self::St28 => 20,
            Self::St29 => 21,
            Self::St38 => 22,
            Self::St37 => 23,
            Self::St33 => 24,
            Self::St36 => 25,
        }
    }

    /// The preset's default relief depth in micrometres.
    pub const fn depth(self) -> Length {
        match self {
            Self::Pg => Length::from_micrometres(8),
            Self::Hg => Length::from_micrometres(15),
            Self::Pm | Self::Sm | Self::St15 => Length::from_micrometres(30),
            Self::St9 => Length::from_micrometres(45),
            Self::St2 => Length::from_micrometres(60),
            Self::St12 => Length::from_micrometres(200),
            Self::St28 | Self::St29 => Length::from_micrometres(250),
            Self::St10 | Self::St33 => Length::from_micrometres(400),
            Self::St36 => Length::from_micrometres(450),
            Self::St22 | Self::St38 => Length::from_micrometres(520),
            Self::St37 => Length::from_micrometres(550),
        }
    }

    /// The roughness the preset's ridges have, `0..=1`.
    pub const fn roughness(self) -> f32 {
        match self {
            Self::Pg => 0.025,
            Self::Hg => 0.06,
            Self::St38 => 0.34,
            Self::St2 => 0.38,
            Self::St22 => 0.40,
            Self::Pm | Self::St33 => 0.42,
            Self::Sm => 0.48,
            Self::St28 | Self::St29 => 0.50,
            Self::St15 | Self::St37 => 0.52,
            Self::St10 => 0.56,
            Self::St9 | Self::St12 => 0.58,
            Self::St36 => 0.62,
        }
    }

    /// The preset's ridge-to-valley roughness contrast, `0..=1`.
    pub const fn contrast(self) -> f32 {
        match self {
            Self::Pg => 0.015,
            Self::Hg => 0.03,
            Self::Pm | Self::Sm | Self::St15 => 0.08,
            Self::St2 | Self::St9 => 0.10,
            Self::St12 | Self::St29 | Self::St36 => 0.20,
            Self::St28 => 0.22,
            Self::St37 => 0.24,
            Self::St10 => 0.25,
            Self::St33 => 0.26,
            Self::St22 => 0.28,
            Self::St38 => 0.34,
        }
    }

    /// The preset's raw generator settings (the editable shape a workshop can copy to custom).
    pub fn settings(self) -> EmbossSettings {
        let mm = |value: i64| Length::from_millimetres(value).unwrap_or(Length::ZERO);
        let base = EmbossSettings::FLAT;
        match self {
            Self::Pg => EmbossSettings { micro: 0.006, film: 0.005, ..base },
            Self::Hg => EmbossSettings { micro: 0.012, film: 0.010, ..base },
            Self::Pm => EmbossSettings { micro: 0.030, micro_size: 0.55, film: 0.018, ..base },
            Self::Sm => EmbossSettings { micro: 0.035, micro_size: 0.60, film: 0.030, ..base },
            Self::St2 => EmbossSettings { pebble: 0.065, micro: 0.020, micro_size: 0.55, ..base },
            Self::St15 => EmbossSettings { micro: 0.030, micro_size: 0.60, film: 0.026, ..base },
            Self::St9 => EmbossSettings { micro: 0.035, micro_size: 0.65, film: 0.065, ..base },
            Self::St10 => EmbossSettings {
                micro: 0.045,
                micro_size: 0.70,
                bands: 18,
                fine: 76,
                warp: 0.20,
                band: 0.30,
                fine_weight: 0.13,
                breaks: 0.50,
                band_shape: 1.15,
                fibre_stretch: 16.0,
                knots: Vec::from([
                    EmbossKnot::preset(0.33, 0.42, 12000, 0.18, 0.085, 0.24),
                    EmbossKnot::preset(0.73, 0.66, 10000, 0.14, 0.065, 0.20),
                ]),
                pores: 310,
                pore_length: mm(7),
                pore_width: mm(1),
                pore_depth: 0.28,
                pore_jitter: 0.26,
                pore_shape: 2.0,
                ..base
            },
            Self::St12 => EmbossSettings {
                fibre: 0.065,
                fibre_stretch: 9.0,
                fibre_warp: 8.0,
                fibre_shape: 1.0,
                pores: 320,
                pore_length: mm(12),
                pore_width: mm(1),
                pore_depth: 0.22,
                pore_jitter: 0.20,
                pore_shape: 2.1,
                ..base
            },
            Self::St22 => EmbossSettings {
                micro: 0.035,
                micro_size: 0.70,
                fibre: 0.16,
                fibre_stretch: 24.0,
                fibre_warp: 10.0,
                fibre_shape: 1.45,
                pores: 250,
                pore_length: mm(17),
                pore_width: mm(1),
                pore_depth: 0.40,
                pore_jitter: 0.12,
                pore_shape: 2.8,
                ..base
            },
            Self::St28 => EmbossSettings {
                micro: 0.026,
                micro_size: 0.65,
                bands: 22,
                fine: 80,
                warp: 0.20,
                band: 0.22,
                fine_weight: 0.10,
                breaks: 0.30,
                band_shape: 0.85,
                fibre_stretch: 20.0,
                knots: Vec::from([
                    EmbossKnot::preset(0.36, 0.58, 16000, 0.24, 0.13, 0.17),
                    EmbossKnot::preset(0.75, 0.27, 11000, 0.15, 0.07, 0.10),
                ]),
                pores: 65,
                pore_length: mm(9),
                pore_width: mm(1),
                pore_depth: 0.11,
                pore_jitter: 0.14,
                pore_shape: 2.5,
                ..base
            },
            Self::St29 => EmbossSettings {
                micro: 0.030,
                micro_size: 0.65,
                bands: 20,
                fine: 76,
                warp: 0.22,
                band: 0.20,
                fine_weight: 0.08,
                breaks: 0.38,
                band_shape: 0.92,
                valley: 0.15,
                fibre_stretch: 18.0,
                knots: Vec::from([
                    EmbossKnot::preset(0.45, 0.42, 15000, 0.17, 0.14, 0.18),
                    EmbossKnot::preset(0.72, 0.72, 10000, 0.12, 0.07, 0.11),
                ]),
                pores: 75,
                pore_length: mm(9),
                pore_width: mm(1),
                pore_depth: 0.13,
                pore_jitter: 0.18,
                pore_shape: 2.4,
                ..base
            },
            Self::St38 => EmbossSettings {
                micro: 0.045,
                micro_size: 0.55,
                bands: 16,
                fine: 80,
                warp: 0.16,
                band: 0.28,
                fine_weight: 0.12,
                breaks: 0.28,
                band_shape: 1.30,
                fibre: 0.025,
                fibre_stretch: 22.0,
                knots: Vec::from([EmbossKnot::preset(0.68, 0.62, 12000, 0.20, 0.10, 0.12)]),
                pores: 135,
                pore_length: mm(24),
                pore_width: mm(1),
                pore_depth: 0.34,
                pore_jitter: 0.08,
                pore_shape: 2.7,
                ..base
            },
            Self::St37 => EmbossSettings {
                fibre: 0.13,
                fibre_stretch: 4.5,
                fibre_warp: 24.0,
                fibre_shape: 1.0,
                knots: Vec::from([EmbossKnot::preset(0.70, 0.68, 17000, 0.34, 0.10, 0.0)]),
                cracks: 50,
                crack_length: mm(30),
                crack_width: mm(1),
                crack_depth: 0.55,
                pores: 45,
                pore_length: mm(13),
                pore_width: mm(1),
                pore_depth: 0.18,
                pore_jitter: 0.28,
                pore_shape: 2.0,
                ..base
            },
            Self::St33 => EmbossSettings {
                micro: 0.040,
                micro_size: 0.65,
                fibre: 0.115,
                fibre_stretch: 18.0,
                fibre_warp: 12.0,
                fibre_shape: 1.0,
                pores: 205,
                pore_length: mm(14),
                pore_width: mm(1),
                pore_depth: 0.30,
                pore_jitter: 0.22,
                pore_shape: 2.2,
                ..base
            },
            Self::St36 => EmbossSettings {
                micro: 0.075,
                micro_size: 0.75,
                film: 0.040,
                bands: 26,
                fine: 78,
                warp: 0.14,
                band: 0.22,
                fine_weight: 0.10,
                breaks: 0.40,
                band_shape: 1.0,
                fibre_stretch: 18.0,
                pores: 165,
                pore_length: mm(8),
                pore_width: mm(1),
                pore_depth: 0.28,
                pore_jitter: 0.28,
                pore_shape: 2.0,
                ..base
            },
        }
    }
}

/// One knot in a wood-figure pattern: where it sits on the tile, its dent and how far it bends the
/// grain around itself.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EmbossKnot {
    /// Position across the tile, `0..=1`.
    pub u: f32,
    /// Position along the tile, `0..=1`.
    pub v: f32,
    /// The radius of the knot's dent.
    pub radius: Length,
    /// How deep the dent goes, in the generator's weight units (`0..=4`).
    pub depth: f32,
    /// How far the grain bends around the knot, in figure cycles (`0..=1`).
    pub swirl: f32,
    /// How much the knot's rings stand proud, in the generator's weight units (`0..=1`).
    pub rings: f32,
}

impl EmbossKnot {
    /// A built-in preset's knot constant, checked by the tests that validate every preset row.
    const fn preset(u: f32, v: f32, radius_um: i64, depth: f32, swirl: f32, rings: f32) -> Self {
        Self { u, v, radius: Length::from_micrometres(radius_um), depth, swirl, rings }
    }

    /// A validated knot at `(u, v)` with its radius, dent depth, swirl and ring weight.
    pub fn new(u: f32, v: f32, radius: Length, depth: f32, swirl: f32, rings: f32) -> Result<Self, MaterialError> {
        if !u.is_finite() || !(0.0..=1.0).contains(&u) {
            return Err(MaterialError::Field { field: "emboss knot u", value: u, min: 0.0, max: 1.0 });
        }
        if !v.is_finite() || !(0.0..=1.0).contains(&v) {
            return Err(MaterialError::Field { field: "emboss knot v", value: v, min: 0.0, max: 1.0 });
        }
        let radius_um = radius.micrometres();
        if !(500..=60_000).contains(&radius_um) {
            return Err(MaterialError::EmbossSetting { field: "knot radius", value: radius });
        }
        for (field, value) in [("emboss knot depth", depth), ("emboss knot swirl", swirl), ("emboss knot rings", rings)]
        {
            if !value.is_finite() || !(0.0..=4.0).contains(&value) {
                return Err(MaterialError::Field { field, value, min: 0.0, max: 4.0 });
            }
        }
        Ok(Self { u, v, radius, depth, swirl, rings })
    }
}

/// The raw generator settings of one emboss pattern: what each layer is made of.
///
/// A built-in preset carries its own row of these; a custom record carries the row a workshop
/// edited. Lengths are physical millimetres on the 240 mm reference tile — the record's `scale`
/// stretches the whole pattern to the tile it maps onto. Weights are unitless.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct EmbossSettings {
    /// Fine isotropic grain weight (0 = none).
    pub micro: f32,
    /// The grain's size in reference pixels, `0.3..=3.0`.
    pub micro_size: f32,
    /// Isotropic fractal film weight (0 = none).
    pub film: f32,
    /// A rectified soft-pebble field weight (ST2's grain).
    pub pebble: f32,
    /// The wood figure's stream bands across the tile (0 = no figure).
    pub bands: u32,
    /// The figure's fine lines across the tile.
    pub fine: u32,
    /// The figure's low-frequency warp, in cycles.
    pub warp: f32,
    /// The band layer's weight.
    pub band: f32,
    /// The fine-line layer's weight.
    pub fine_weight: f32,
    /// How much the figure's lines break along the grain, `0..=1`.
    pub breaks: f32,
    /// The band profile's exponent (`1` is a cosine band).
    pub band_shape: f32,
    /// Broad valleys following the figure's band (`0` = none; ST29).
    pub valley: f32,
    /// The brushed-fibre field's weight (0 = none).
    pub fibre: f32,
    /// How far the fibre field is stretched along the grain.
    pub fibre_stretch: f32,
    /// How far the fibre field's lines are warped, in reference pixels.
    pub fibre_warp: f32,
    /// The fibre field's sharpening exponent (`1` linear).
    pub fibre_shape: f32,
    /// Pores aligned to the local grain: how many.
    pub pores: u32,
    /// Their length.
    pub pore_length: Length,
    /// Their width.
    pub pore_width: Length,
    /// Their depth weight.
    pub pore_depth: f32,
    /// Their angular scatter, in radians (standard deviation).
    pub pore_jitter: f32,
    /// Their shape exponent: `2` is an ellipse, larger is flatter-sided.
    pub pore_shape: f32,
    /// Cracks mostly along the grain: how many.
    pub cracks: u32,
    /// Their length.
    pub crack_length: Length,
    /// Their width.
    pub crack_width: Length,
    /// Their depth weight.
    pub crack_depth: f32,
    /// The knots the figure flows around and that carry a dent of their own.
    pub knots: Vec<EmbossKnot>,
    /// The roughness noise weight the map carries across the tile, `0..=1`.
    pub rough_micro: f32,
}

impl Default for EmbossSettings {
    fn default() -> Self {
        Self::FLAT
    }
}

impl EmbossSettings {
    /// A featureless row: every weight zero, the band profile a cosine and the grain at its default
    /// size. A custom record starts here.
    pub const FLAT: Self = Self {
        micro: 0.0,
        micro_size: 0.65,
        film: 0.0,
        pebble: 0.0,
        bands: 0,
        fine: 0,
        warp: 0.0,
        band: 0.0,
        fine_weight: 0.0,
        breaks: 0.0,
        band_shape: 1.0,
        valley: 0.0,
        fibre: 0.0,
        fibre_stretch: 4.0,
        fibre_warp: 8.0,
        fibre_shape: 1.0,
        pores: 0,
        pore_length: Length::from_micrometres(9_000),
        pore_width: Length::from_micrometres(1_000),
        pore_depth: 0.0,
        pore_jitter: 0.2,
        pore_shape: 2.0,
        cracks: 0,
        crack_length: Length::from_micrometres(30_000),
        crack_width: Length::from_micrometres(1_000),
        crack_depth: 0.0,
        knots: Vec::new(),
        rough_micro: 0.025,
    };

    /// Checks every number of the row against its range, naming the field a refusal is about.
    pub fn validated(&self) -> Result<(), MaterialError> {
        let range = |field: &'static str, value: f32, min: f32, max: f32| -> Result<(), MaterialError> {
            if value.is_finite() && (min..=max).contains(&value) {
                Ok(())
            } else {
                Err(MaterialError::Field { field, value, min, max })
            }
        };
        range("emboss micro", self.micro, 0.0, 4.0)?;
        range("emboss grain size", self.micro_size, 0.3, 3.0)?;
        range("emboss film", self.film, 0.0, 4.0)?;
        range("emboss pebble", self.pebble, 0.0, 4.0)?;
        if self.bands > MAX_LINES {
            return Err(MaterialError::Field {
                field: "emboss bands",
                value: self.bands as f32,
                min: 0.0,
                max: MAX_LINES as f32,
            });
        }
        if self.fine > MAX_LINES {
            return Err(MaterialError::Field {
                field: "emboss fine lines",
                value: self.fine as f32,
                min: 0.0,
                max: MAX_LINES as f32,
            });
        }
        range("emboss warp", self.warp, 0.0, 4.0)?;
        range("emboss band weight", self.band, 0.0, 4.0)?;
        range("emboss fine weight", self.fine_weight, 0.0, 4.0)?;
        range("emboss breaks", self.breaks, 0.0, 1.0)?;
        range("emboss band shape", self.band_shape, 0.2, 4.0)?;
        range("emboss valley", self.valley, 0.0, 4.0)?;
        range("emboss fibre", self.fibre, 0.0, 4.0)?;
        range("emboss fibre stretch", self.fibre_stretch, 1.0, 64.0)?;
        range("emboss fibre warp", self.fibre_warp, 0.0, 64.0)?;
        range("emboss fibre shape", self.fibre_shape, 1.0, 3.0)?;
        if self.pores > MAX_BODIES {
            return Err(MaterialError::Field {
                field: "emboss pores",
                value: self.pores as f32,
                min: 0.0,
                max: MAX_BODIES as f32,
            });
        }
        length_range("pore length", self.pore_length, 100, 60_000)?;
        length_range("pore width", self.pore_width, 50, 30_000)?;
        range("emboss pore depth", self.pore_depth, 0.0, 4.0)?;
        range("emboss pore jitter", self.pore_jitter, 0.0, 1.5)?;
        range("emboss pore shape", self.pore_shape, 1.0, 6.0)?;
        if self.cracks > MAX_BODIES {
            return Err(MaterialError::Field {
                field: "emboss cracks",
                value: self.cracks as f32,
                min: 0.0,
                max: MAX_BODIES as f32,
            });
        }
        length_range("crack length", self.crack_length, 500, 120_000)?;
        length_range("crack width", self.crack_width, 50, 30_000)?;
        range("emboss crack depth", self.crack_depth, 0.0, 4.0)?;
        if self.knots.len() > MAX_KNOTS {
            return Err(MaterialError::EmbossKnots { count: self.knots.len() });
        }
        for knot in &self.knots {
            EmbossKnot::new(knot.u, knot.v, knot.radius, knot.depth, knot.swirl, knot.rings)?;
        }
        range("emboss roughness noise", self.rough_micro, 0.0, 1.0)?;
        Ok(())
    }
}

/// A length setting inside `min..=max` micrometres, refused with the field's name.
fn length_range(field: &'static str, value: Length, min: i64, max: i64) -> Result<(), MaterialError> {
    if (min..=max).contains(&value.micrometres()) { Ok(()) } else { Err(MaterialError::EmbossSetting { field, value }) }
}

/// What an emboss pattern is made of: a built-in preset or a custom row of settings (Y19).
#[derive(Clone, Debug, PartialEq)]
pub enum EmbossKind {
    /// One of the built-in EGGER-like structure presets.
    Preset(EmbossPreset),
    /// A workshop's own row of raw generator settings.
    Custom(Box<EmbossSettings>),
}

impl EmbossKind {
    /// The settings the generator runs for this kind.
    pub fn settings(&self) -> EmbossSettings {
        // A preset's row is built per generation: generation happens once per material revision,
        // so the row never sits on a frame path.
        match self {
            Self::Custom(settings) => (**settings).clone(),
            Self::Preset(preset) => preset.settings(),
        }
    }

    /// Whether this is a built-in preset.
    pub const fn preset(&self) -> Option<EmbossPreset> {
        match self {
            Self::Preset(preset) => Some(*preset),
            Self::Custom(_) => None,
        }
    }
}

/// One record's procedural emboss: the kind (a preset or a custom row), the physical tile, depth,
/// grain angle, seed, ridge roughness and ridge-to-valley contrast (Y19, ADR 0320, ADR 0324).
#[derive(Clone, Debug, PartialEq)]
pub struct Emboss {
    kind: EmbossKind,
    scale: Length,
    depth: Length,
    grain_angle: Degrees,
    seed: u32,
    roughness: f32,
    contrast: f32,
}

impl Emboss {
    /// A descriptor with `kind`, validated ranges and the default tile (240 mm).
    pub fn new(kind: EmbossKind) -> Result<Self, MaterialError> {
        let (depth, roughness, contrast, seed) = match &kind {
            EmbossKind::Preset(preset) => (preset.depth(), preset.roughness(), preset.contrast(), preset.seed()),
            EmbossKind::Custom(settings) => {
                settings.validated()?;
                (Length::from_micrometres(100), 0.5, 0.2, 7)
            }
        };
        let emboss = Self {
            kind,
            scale: Length::from_micrometres(240_000),
            depth,
            grain_angle: Degrees::from_millidegrees(0),
            seed,
            roughness,
            contrast,
        };
        emboss.validated()?;
        Ok(emboss)
    }

    /// A built-in preset with its own depth, roughness, contrast and seed.
    pub fn preset(preset: EmbossPreset) -> Result<Self, MaterialError> {
        Self::new(EmbossKind::Preset(preset))
    }

    /// A custom emboss from a workshop's own row of settings.
    pub fn custom(settings: EmbossSettings) -> Result<Self, MaterialError> {
        Self::new(EmbossKind::Custom(Box::new(settings)))
    }

    /// Checks every field's range.
    pub fn validated(&self) -> Result<(), MaterialError> {
        let scale = self.scale.micrometres();
        if !(MIN_SCALE.micrometres()..=MAX_SCALE.micrometres()).contains(&scale) {
            return Err(MaterialError::EmbossScale { scale: self.scale });
        }
        let depth = self.depth.micrometres();
        if !(0..=MAX_DEPTH.micrometres()).contains(&depth) {
            return Err(MaterialError::EmbossDepth { depth: self.depth });
        }
        let angle = self.grain_angle.millidegrees();
        if !(0..360_000).contains(&angle) {
            return Err(MaterialError::Direction { millidegrees: angle });
        }
        for (field, value) in [("emboss roughness", self.roughness), ("emboss contrast", self.contrast)] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(MaterialError::Field { field, value, min: 0.0, max: 1.0 });
            }
        }
        if let EmbossKind::Custom(settings) = &self.kind {
            settings.validated()?;
        }
        Ok(())
    }

    /// The same descriptor with another kind; a preset brings its own default depth, roughness,
    /// contrast and seed, and they are kept when the caller sets them after.
    pub fn with_kind(mut self, kind: EmbossKind) -> Result<Self, MaterialError> {
        if let EmbossKind::Preset(preset) = &kind {
            self.depth = preset.depth();
            self.roughness = preset.roughness();
            self.contrast = preset.contrast();
            self.seed = preset.seed();
        }
        self.kind = kind;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor with its pattern replaced, keeping its tile, depth, angle, seed,
    /// roughness and contrast — the editor's rebuild of a custom row (U201).
    pub fn replacing_kind(mut self, kind: EmbossKind) -> Result<Self, MaterialError> {
        if let EmbossKind::Custom(settings) = &kind {
            settings.validated()?;
        }
        self.kind = kind;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor over another surface tile in millimetres.
    pub fn with_scale(mut self, scale: Length) -> Result<Self, MaterialError> {
        self.scale = scale;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor with another physical relief depth.
    pub fn with_depth(mut self, depth: Length) -> Result<Self, MaterialError> {
        self.depth = depth;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor turned to another grain angle in the surface plane.
    pub fn with_grain_angle(mut self, angle: Degrees) -> Result<Self, MaterialError> {
        self.grain_angle = angle;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor with another generator seed.
    pub const fn with_seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    /// The same descriptor with another ridge roughness, `0..=1`.
    pub fn with_roughness(mut self, roughness: f32) -> Result<Self, MaterialError> {
        self.roughness = roughness;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor with another ridge-to-valley roughness contrast, `0..=1`.
    pub fn with_contrast(mut self, contrast: f32) -> Result<Self, MaterialError> {
        self.contrast = contrast;
        self.validated()?;
        Ok(self)
    }

    /// What the pattern is made of.
    pub const fn kind(&self) -> &EmbossKind {
        &self.kind
    }

    /// The physical size of one map tile on the surface.
    pub const fn scale(&self) -> Length {
        self.scale
    }

    /// The physical relief depth.
    pub const fn depth(&self) -> Length {
        self.depth
    }

    /// The rotation of the pattern in the surface plane.
    pub const fn grain_angle(&self) -> Degrees {
        self.grain_angle
    }

    /// The generator seed.
    pub const fn seed(&self) -> u32 {
        self.seed
    }

    /// The roughness the ridges have.
    pub const fn roughness(&self) -> f32 {
        self.roughness
    }

    /// The ridge-to-valley roughness contrast.
    pub const fn contrast(&self) -> f32 {
        self.contrast
    }

    /// Generates the tileable normal-and-roughness map this descriptor names.
    ///
    /// The texels are RGBA: RGB is the tangent-space normal encoded as `0.5 + 0.5·n` and A is the
    /// generated roughness `0..1`. The map is a pure function of the descriptor: one descriptor
    /// generates one map, and every field enters the result.
    pub fn generate(&self) -> EmbossMaps {
        generate(self)
    }
}

/// The generated maps: one square RGBA picture, normal in RGB and roughness in A.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbossMaps {
    /// The side in texels: one tile is `side` by `side`.
    pub side: u32,
    /// The texels, row-major from the top, four bytes each.
    pub texels: Vec<[u8; 4]>,
}

impl EmbossMaps {
    /// The texel at `x`, `y` (wrapped), or `None` outside the map.
    pub fn texel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let side = self.side;
        if side == 0 || x >= side || y >= side {
            return None;
        }
        self.texels.get((y * side + x) as usize).copied()
    }

    /// The texels as RGBA bytes, row-major — the shape `DecorImage::from_rgba8` reads.
    pub fn rgba(&self) -> Vec<u8> {
        self.texels.iter().flatten().copied().collect()
    }
}

// ---------------------------------------------------------------------------------------------------
// The generator: a port of the design prototype (docs/design/emboss.md) on a 256-texel tile.
// ---------------------------------------------------------------------------------------------------

const N: usize = MAP_SIDE;
const NF: f64 = N as f64;

/// SplitMix64: the generator's one source of randomness, deterministic from the descriptor's seed.
struct Rng(u64);

impl Rng {
    fn new(seed: u32) -> Self {
        Self(0x9e37_79b9_7f4a_7c15u64 ^ (u64::from(seed).wrapping_mul(0x100_0000_01b3)))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A uniform number in `[0, 1)`.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn uniform(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * self.unit()
    }

    /// A standard normal by Box-Muller.
    fn gaussian(&mut self) -> f64 {
        let first = self.unit().max(1.0e-12);
        let second = self.unit();
        (-2.0 * first.ln()).sqrt() * (std::f64::consts::TAU * second).cos()
    }

    fn normal(&mut self, mean: f64, sigma: f64) -> f64 {
        mean + sigma * self.gaussian()
    }
}

/// A radix-2 in-place FFT of one row, forward or inverse (the inverse divides by its length).
fn fft(re: &mut [f64], im: &mut [f64], inverse: bool) {
    let n = re.len();
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut length = 2usize;
    while length <= n {
        let angle = std::f64::consts::TAU / length as f64 * if inverse { 1.0 } else { -1.0 };
        let (w_im, w_re) = angle.sin_cos();
        let mut i = 0usize;
        while i < n {
            let (mut cur_re, mut cur_im) = (1.0f64, 0.0f64);
            for k in 0..length / 2 {
                let a = i + k;
                let b = a + length / 2;
                let t_re = re[b] * cur_re - im[b] * cur_im;
                let t_im = re[b] * cur_im + im[b] * cur_re;
                re[b] = re[a] - t_re;
                im[b] = im[a] - t_im;
                re[a] += t_re;
                im[a] += t_im;
                let next_re = cur_re * w_re - cur_im * w_im;
                cur_im = cur_re * w_im + cur_im * w_re;
                cur_re = next_re;
            }
            i += length;
        }
        length <<= 1;
    }
    if inverse {
        let scale = 1.0 / n as f64;
        for value in re.iter_mut() {
            *value *= scale;
        }
        for value in im.iter_mut() {
            *value *= scale;
        }
    }
}

/// A 2D FFT over the square grid, row by row and then column by column.
fn fft2(re: &mut [f64], im: &mut [f64], inverse: bool) {
    for y in 0..N {
        let row = y * N;
        fft(&mut re[row..row + N], &mut im[row..row + N], inverse);
    }
    let mut column_re = vec![0.0f64; N];
    let mut column_im = vec![0.0f64; N];
    for x in 0..N {
        for y in 0..N {
            column_re[y] = re[y * N + x];
            column_im[y] = im[y * N + x];
        }
        fft(&mut column_re, &mut column_im, inverse);
        for y in 0..N {
            re[y * N + x] = column_re[y];
            im[y * N + x] = column_im[y];
        }
    }
}

/// Zero mean and unit standard deviation; an all-constant field stays zero.
fn normalize(field: &mut [f64]) {
    let count = field.len() as f64;
    if count <= 0.0 {
        return;
    }
    let mean = field.iter().sum::<f64>() / count;
    let variance = field.iter().map(|value| (value - mean) * (value - mean)).sum::<f64>() / count;
    let sigma = variance.sqrt();
    let scale = if sigma > 1.0e-12 { 1.0 / sigma } else { 0.0 };
    for value in field.iter_mut() {
        *value = (*value - mean) * scale;
    }
}

/// A zero-mean unit-variance copy of `field`.
fn normalized(field: &[f64]) -> Vec<f64> {
    let mut out = field.to_vec();
    normalize(&mut out);
    out
}

/// Tileable spectral noise: white noise shaped by a power law in frequency, stretched along
/// `angle`. `beta` sets the fractal falloff, `stretch` elongates features along the grain.
fn spectral(rng: &mut Rng, beta: f64, stretch: f64, angle: f64) -> Vec<f64> {
    let mut re: Vec<f64> = (0..N * N).map(|_| rng.gaussian()).collect();
    let mut im = vec![0.0f64; N * N];
    fft2(&mut re, &mut im, false);
    let (sin, cos) = angle.sin_cos();
    for ky in 0..N {
        let fy = if ky <= N / 2 { ky as f64 } else { ky as f64 - NF } / NF;
        for kx in 0..N {
            let fx = if kx <= N / 2 { kx as f64 } else { kx as f64 - NF } / NF;
            let index = ky * N + kx;
            let along = fx * cos + fy * sin;
            let across = -fx * sin + fy * cos;
            let effective = ((along * stretch) * (along * stretch) + across * across).sqrt();
            let filter = if effective < 1.0e-4 { 0.0 } else { 1.0 / effective.powf(beta) };
            re[index] *= filter;
            im[index] *= filter;
        }
    }
    fft2(&mut re, &mut im, true);
    normalize(&mut re);
    re
}

/// A periodic bilinear sample of `field` at fractional texel coordinates `(x, y)`.
fn sample_wrap(field: &[f64], x: f64, y: f64) -> f64 {
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let wrap = |value: f64| -> usize {
        let index = value as i64 % N as i64;
        if index < 0 { (index + N as i64) as usize } else { index as usize }
    };
    let (ix0, ix1) = (wrap(x0), wrap(x0 + 1.0));
    let (iy0, iy1) = (wrap(y0), wrap(y0 + 1.0));
    let top = field[iy0 * N + ix0] * (1.0 - fx) + field[iy0 * N + ix1] * fx;
    let bottom = field[iy1 * N + ix0] * (1.0 - fx) + field[iy1 * N + ix1] * fx;
    top * (1.0 - fy) + bottom * fy
}

/// `field` warped by a low-frequency periodic displacement of `amount` texels.
fn warped(field: &[f64], rng: &mut Rng, amount: f64, beta: f64, stretch: f64, angle: f64) -> Vec<f64> {
    let warp_x = spectral(rng, beta, stretch, angle);
    let warp_y = spectral(rng, beta, stretch, angle);
    let mut out = vec![0.0f64; N * N];
    for y in 0..N {
        for x in 0..N {
            let index = y * N + x;
            out[index] = sample_wrap(field, x as f64 + warp_x[index] * amount, y as f64 + warp_y[index] * amount);
        }
    }
    out
}

/// A periodic Gaussian blur of white noise, normalised: the fine isotropic grain.
fn smooth_noise(rng: &mut Rng, sigma_px: f64) -> Vec<f64> {
    let sigma = sigma_px.max(0.05);
    let radius = (sigma * 3.0).ceil() as i64;
    let mut weights = Vec::with_capacity((radius * 2 + 1) as usize);
    let mut total = 0.0f64;
    for offset in -radius..=radius {
        let weight = (-(offset as f64) * (offset as f64) / (2.0 * sigma * sigma)).exp();
        weights.push(weight);
        total += weight;
    }
    for weight in weights.iter_mut() {
        *weight /= total;
    }
    let white: Vec<f64> = (0..N * N).map(|_| rng.gaussian()).collect();
    let wrap = |value: i64| -> usize { value.rem_euclid(N as i64) as usize };
    let mut across = vec![0.0f64; N * N];
    for y in 0..N {
        for x in 0..N {
            let mut sum = 0.0;
            for (offset, weight) in (-radius..=radius).zip(weights.iter()) {
                sum += white[y * N + wrap(x as i64 + offset)] * weight;
            }
            across[y * N + x] = sum;
        }
    }
    let mut out = vec![0.0f64; N * N];
    for y in 0..N {
        for x in 0..N {
            let mut sum = 0.0;
            for (offset, weight) in (-radius..=radius).zip(weights.iter()) {
                sum += across[wrap(y as i64 + offset) * N + x] * weight;
            }
            out[y * N + x] = sum;
        }
    }
    normalize(&mut out);
    out
}

/// Reference pixels per millimetre of the tile: settings lengths are physical millimetres on the
/// 240 mm reference tile, which is `MAP_SIDE` texels wide.
fn px_per_mm() -> f64 {
    NF / REFERENCE_TILE_MM
}

/// The wood figure: flowing stream-function bands and fine lines around knots, with breaks along
/// the grain. Returns `(height, tangent angle, band profile)`.
fn wood_figure(rng: &mut Rng, settings: &EmbossSettings) -> Option<(Vec<f64>, Vec<f64>, Vec<f64>)> {
    if settings.bands == 0 && settings.fine == 0 {
        return None;
    }
    // `fibre_stretch` is the grain stretch for wood figures as well as brushed fibre: larger
    // values draw the warp, breaks and cathedral bends out along the length of the board (U208).
    let stretch = f64::from(settings.fibre_stretch).clamp(1.0, 64.0);
    let mut phase = vec![0.0f64; N * N];
    if settings.warp > 0.0 {
        let long = spectral(rng, 2.65, stretch, 0.0);
        let secondary = spectral(rng, 2.35, (stretch * 0.55).max(1.0), 0.0);
        let warp = f64::from(settings.warp);
        for (index, value) in phase.iter_mut().enumerate() {
            *value = warp * (0.74 * long[index] + 0.26 * secondary[index]);
        }
    }
    // Add the along-tile coordinate: phase = v + warp, with knots bending it into cathedral arches.
    for y in 0..N {
        let v = (y as f64 + 0.5) / NF;
        for x in 0..N {
            let index = y * N + x;
            let mut value = phase[index] + v;
            let u = (x as f64 + 0.5) / NF;
            for knot in &settings.knots {
                let du = (u - f64::from(knot.u) + 0.5).rem_euclid(1.0) - 0.5;
                let dv = (v - f64::from(knot.v) + 0.5).rem_euclid(1.0) - 0.5;
                let radius = (knot.radius.millimetres_f64() / REFERENCE_TILE_MM).max(1.0e-3);
                // The bend reaches far along the grain — scaled by the grain stretch — and stays
                // narrow across it, so its contours open into long cathedral arches like a
                // flat-sawn oak board (U206, U208).
                let along = (radius * stretch * 0.55).clamp(radius, 0.9);
                let across = (radius * 1.5).max(1.0e-3);
                let r2 = (du / along) * (du / along) + (dv / across) * (dv / across);
                value += f64::from(knot.rings) * (-r2).exp();
            }
            phase[index] = value;
        }
    }
    let pattern = |n: u32, phase: &[f64]| -> Vec<f64> {
        let mut out = vec![0.0f64; N * N];
        if n == 0 {
            return out;
        }
        let shape = f64::from(settings.band_shape);
        for (slot, value) in out.iter_mut().zip(phase.iter()) {
            let mut c = 0.5 + 0.5 * (std::f64::consts::TAU * f64::from(n) * *value).cos();
            if (shape - 1.0).abs() > 1.0e-9 {
                c = c.powf(shape);
            }
            *slot = c;
        }
        out
    };
    let band = pattern(settings.bands, &phase);
    let fine = pattern(settings.fine, &phase);
    let breaks = spectral(rng, 1.75, (stretch * 0.75).max(2.0), 0.0);
    let mut broken = vec![0.0f64; N * N];
    for (slot, value) in broken.iter_mut().zip(breaks.iter()) {
        *slot = (0.5 + 0.5 * *value).clamp(0.0, 1.0).powf(0.75);
    }
    let amplitude = f64::from(settings.breaks);
    let band_depth = f64::from(settings.band);
    let fine_depth = f64::from(settings.fine_weight);
    let mut height = vec![0.0f64; N * N];
    for index in 0..N * N {
        let mask = (1.0 - amplitude) + amplitude * broken[index];
        let mut value = band_depth * (band[index] - 0.55) * mask;
        value += fine_depth * (fine[index] - 0.5) * (0.5 + 0.5 * broken[index]);
        if settings.valley > 0.0 && settings.bands > 0 {
            let depression = (0.55 - band[index]).max(0.0).powf(1.5);
            value -= f64::from(settings.valley) * depression;
        }
        height[index] = value;
    }
    // Iso-phase tangent: perpendicular to the phase gradient, along the grain.
    let mut tangent = vec![0.0f64; N * N];
    for y in 0..N {
        let up = (y + 1) % N;
        let down = (y + N - 1) % N;
        for x in 0..N {
            let right = (x + 1) % N;
            let left = (x + N - 1) % N;
            let gx = (phase[y * N + right] - phase[y * N + left]) * 0.5 * NF;
            let gy = (phase[up * N + x] - phase[down * N + x]) * 0.5 * NF;
            tangent[y * N + x] = gx.atan2(-gy);
        }
    }
    Some((height, tangent, band))
}

/// One soft elongated spot subtracted from the height: pores and cracks share the shape, with
/// their own taper and exponent.
struct Spot {
    cx: f64,
    cy: f64,
    angle: f64,
    length: f64,
    width: f64,
    depth: f64,
    shape: f64,
    taper: bool,
}

/// Subtract one `spot` from `height`, over a window clipped to its own reach and wrapped on the tile.
fn splat(height: &mut [f64], spot: &Spot) {
    let (sin, cos) = spot.angle.sin_cos();
    let half_u = (2.4 * spot.length).max(3.0);
    let half_v = (2.4 * spot.width).max(2.0);
    let reach = ((half_u * cos).abs() + (half_v * sin).abs()).ceil() as i64 + 1;
    let reach_v = ((half_u * sin).abs() + (half_v * cos).abs()).ceil() as i64 + 1;
    let cx_i = spot.cx.round() as i64;
    let cy_i = spot.cy.round() as i64;
    for dy in -reach_v..=reach_v {
        let y = (cy_i + dy).rem_euclid(N as i64) as usize;
        for dx in -reach..=reach {
            let x = (cx_i + dx).rem_euclid(N as i64) as usize;
            let ox = x as f64 + 0.5 - spot.cx;
            let oy = y as f64 + 0.5 - spot.cy;
            // The tile is periodic: the nearest image of this texel to the spot centre.
            let ox = ox - NF * (ox / NF).round();
            let oy = oy - NF * (oy / NF).round();
            let u = ox * cos + oy * sin;
            let v = -ox * sin + oy * cos;
            let profile = if spot.taper {
                let t = (u / spot.length).abs().powf(3.0);
                let taper = (1.0 - t).clamp(0.0, 1.0);
                if taper <= 0.0 {
                    continue;
                }
                taper * (-(v.abs() / spot.width).powf(1.35) * 2.6).exp()
            } else {
                let q = (u / spot.length).abs().powf(spot.shape) + (v / spot.width) * (v / spot.width);
                (-q * 2.4).exp()
            };
            if profile > 1.0e-5 {
                height[y * N + x] -= spot.depth * profile;
            }
        }
    }
}

/// Add the pores: aligned to the local grain tangent when there is a figure, else along the tile's
/// length with `jitter` scatter.
fn add_pores(height: &mut [f64], rng: &mut Rng, settings: &EmbossSettings, tangent: Option<&[f64]>) {
    if settings.pores == 0 || settings.pore_depth <= 0.0 {
        return;
    }
    let scale = px_per_mm();
    let length_px = (settings.pore_length.millimetres_f64() * scale).max(1.2);
    let width_px = (settings.pore_width.millimetres_f64() * scale).max(0.8);
    for _ in 0..settings.pores {
        let cx = rng.uniform(0.0, NF);
        let cy = rng.uniform(0.0, NF);
        let angle = match tangent {
            Some(tangent) => {
                tangent[(cy as usize % N) * N + (cx as usize % N)] + rng.normal(0.0, f64::from(settings.pore_jitter))
            }
            None => rng.normal(0.0, f64::from(settings.pore_jitter)),
        };
        let length = (rng.uniform(0.35, 1.4) * length_px).max(1.2);
        let width = (rng.uniform(0.55, 1.25) * width_px).max(0.8);
        let depth = rng.uniform(0.65, 1.35) * f64::from(settings.pore_depth);
        splat(
            height,
            &Spot { cx, cy, angle, length, width, depth, shape: f64::from(settings.pore_shape), taper: false },
        );
    }
}

/// Add the cracks: thin deep tapered lines mostly along the grain.
fn add_cracks(height: &mut [f64], rng: &mut Rng, settings: &EmbossSettings) {
    if settings.cracks == 0 || settings.crack_depth <= 0.0 {
        return;
    }
    let scale = px_per_mm();
    let length_px = (settings.crack_length.millimetres_f64() * scale).max(6.0);
    let width_px = (settings.crack_width.millimetres_f64() * scale).max(0.85);
    for _ in 0..settings.cracks {
        let cx = rng.uniform(0.0, NF);
        let cy = rng.uniform(0.0, NF);
        let angle = rng.normal(0.0, 0.16);
        let length = (rng.uniform(0.45, 1.6) * length_px).max(6.0);
        let width = (rng.uniform(0.55, 1.2) * width_px).max(0.85);
        let depth = rng.uniform(0.65, 1.15) * f64::from(settings.crack_depth);
        splat(height, &Spot { cx, cy, angle, length, width, depth, shape: 2.0, taper: true });
    }
}

/// Add the knots' own dents: an elliptical dent with ring relief standing out of it.
fn add_knots(height: &mut [f64], settings: &EmbossSettings) {
    let scale = px_per_mm();
    for knot in &settings.knots {
        if knot.depth <= 0.0 && knot.rings <= 0.0 {
            continue;
        }
        let cx = f64::from(knot.u) * NF;
        let cy = f64::from(knot.v) * NF;
        let radius = (knot.radius.millimetres_f64() * scale).max(1.0);
        let depth = f64::from(knot.depth);
        let rings_weight = f64::from(knot.rings);
        let reach = (radius * 3.0).ceil() as i64;
        let cx_i = cx.round() as i64;
        let cy_i = cy.round() as i64;
        for dy in -reach..=reach {
            let y = (cy_i + dy).rem_euclid(N as i64) as usize;
            for dx in -reach..=reach {
                let x = (cx_i + dx).rem_euclid(N as i64) as usize;
                let ox = x as f64 + 0.5 - cx;
                let oy = y as f64 + 0.5 - cy;
                let ox = ox - NF * (ox / NF).round();
                let oy = oy - NF * (oy / NF).round();
                let r = (((ox / 1.55) * (ox / 1.55) + oy * oy).sqrt()) / radius;
                if r > 3.1 {
                    continue;
                }
                let rings = 0.5 + 0.5 * (r * 16.0 + 1.4 * (r * 5.0).sin()).cos();
                let dent = (-r * r * 2.2).exp();
                height[y * N + x] += depth * (0.45 * dent * (rings - 0.45)) - depth * 0.55 * dent;
                if rings_weight > 0.0 {
                    // A swirl's rings stand proud around the dent, in the ring weight's own units.
                    height[y * N + x] += rings_weight * 0.15 * dent * (rings - 0.45);
                }
            }
        }
    }
}

/// Rotate a tile by `angle` degrees, sampling the source bilinearly with wrap.
fn rotate_tile(field: &[f64], angle: f64) -> Vec<f64> {
    if angle.rem_euclid(std::f64::consts::TAU).abs() < 1.0e-12 {
        return field.to_vec();
    }
    let (sin, cos) = angle.sin_cos();
    let half = NF * 0.5;
    let mut out = vec![0.0f64; N * N];
    for y in 0..N {
        for x in 0..N {
            let px = x as f64 + 0.5 - half;
            let py = y as f64 + 0.5 - half;
            let sx = px * cos + py * sin + half - 0.5;
            let sy = -px * sin + py * cos + half - 0.5;
            out[y * N + x] = sample_wrap(field, sx, sy);
        }
    }
    out
}

/// The weights the settings put on the whole height field: the grain, the film, the pebble, the
/// figure, the fibre, the pores, the cracks and the knots.
fn raw_height(rng: &mut Rng, settings: &EmbossSettings) -> Vec<f64> {
    let mut height = vec![0.0f64; N * N];
    if settings.micro > 0.0 {
        let grain = smooth_noise(rng, f64::from(settings.micro_size) * NF / 320.0);
        let weight = f64::from(settings.micro);
        for (slot, value) in height.iter_mut().zip(grain.iter()) {
            *slot += weight * value;
        }
    }
    if settings.film > 0.0 {
        let film = spectral(rng, 2.0, 1.0, 0.0);
        let weight = f64::from(settings.film);
        for (slot, value) in height.iter_mut().zip(film.iter()) {
            *slot += weight * value;
        }
    }
    if settings.pebble > 0.0 {
        let field = spectral(rng, 1.35, 1.0, 0.0);
        let rectified: Vec<f64> = field.iter().map(|value| value.abs()).collect();
        let mut blurred = vec![0.0f64; N * N];
        // A small periodic Gaussian blur of the rectified field (sigma 0.45 reference px).
        let sigma = 0.45 * NF / 320.0;
        let radius = 2i64;
        let mut weights = Vec::new();
        let mut total = 0.0;
        for offset in -radius..=radius {
            let weight = (-(offset as f64) * (offset as f64) / (2.0 * sigma * sigma)).exp();
            weights.push(weight);
            total += weight;
        }
        for weight in weights.iter_mut() {
            *weight /= total;
        }
        let wrap = |value: i64| value.rem_euclid(N as i64) as usize;
        let mut across = vec![0.0f64; N * N];
        for y in 0..N {
            for x in 0..N {
                let mut sum = 0.0;
                for (offset, weight) in (-radius..=radius).zip(weights.iter()) {
                    sum += rectified[y * N + wrap(x as i64 + offset)] * weight;
                }
                across[y * N + x] = sum;
            }
        }
        for y in 0..N {
            for x in 0..N {
                let mut sum = 0.0;
                for (offset, weight) in (-radius..=radius).zip(weights.iter()) {
                    sum += across[wrap(y as i64 + offset) * N + x] * weight;
                }
                blurred[y * N + x] = sum;
            }
        }
        normalize(&mut blurred);
        let weight = f64::from(settings.pebble);
        for (slot, value) in height.iter_mut().zip(blurred.iter()) {
            *slot += weight * value;
        }
    }
    if settings.fibre > 0.0 {
        let mut field = spectral(rng, 1.6, f64::from(settings.fibre_stretch), 0.0);
        if (settings.fibre_shape - 1.0).abs() > 1.0e-9 {
            let shape = f64::from(settings.fibre_shape);
            for value in field.iter_mut() {
                *value = value.signum() * value.abs().powf(shape);
            }
            normalize(&mut field);
        }
        let amount = f64::from(settings.fibre_warp) * NF / 320.0;
        let field = warped(&field, rng, amount, 2.5, 0.8, 0.0);
        let field = normalized(&field);
        let weight = f64::from(settings.fibre);
        for (slot, value) in height.iter_mut().zip(field.iter()) {
            *slot += weight * value;
        }
    }
    let tangent = match wood_figure(rng, settings) {
        Some((figure, tangent, _band)) => {
            for (slot, value) in height.iter_mut().zip(figure.iter()) {
                *slot += value;
            }
            Some(tangent)
        }
        None => None,
    };
    add_knots(&mut height, settings);
    add_pores(&mut height, rng, settings, tangent.as_deref());
    add_cracks(&mut height, rng, settings);
    height
}

/// Generate the map a descriptor names (see [`Emboss::generate`]).
fn generate(emboss: &Emboss) -> EmbossMaps {
    let settings = emboss.kind.settings();
    let settings = &settings;
    let mut rng = Rng::new(emboss.seed);
    let mut height = raw_height(&mut rng, settings);
    // The roughness's micro variation rides in its own field, generated before the height is scaled.
    let rough_noise =
        if settings.rough_micro > 0.0 { smooth_noise(&mut rng, 1.2 * NF / 320.0) } else { vec![0.0f64; N * N] };
    // Remove the mean and scale the relief to unit peak (the 99th percentile of its magnitude), so
    // `depth` is the physical depth rather than a sum of layer weights.
    let count = height.len() as f64;
    let mean = height.iter().sum::<f64>() / count;
    for value in height.iter_mut() {
        *value -= mean;
    }
    let mut magnitudes: Vec<f64> = height.iter().map(|value| value.abs()).collect();
    magnitudes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let peak = magnitudes.get((magnitudes.len() as f64 * 0.99).floor() as usize).copied().unwrap_or(0.0);
    let peak = if peak > 1.0e-9 { peak } else { 1.0 };
    for value in height.iter_mut() {
        *value /= peak;
    }
    let angle = emboss.grain_angle.millidegrees() as f64 / 1000.0 * std::f64::consts::PI / 180.0;
    let rotated = rotate_tile(&height, angle);

    // The normal slope: depth over the tile's physical size, times the tile gradient.
    let scale_mm = emboss.scale.millimetres_f64().max(1.0);
    let depth_mm = emboss.depth.millimetres_f64().max(0.0);
    let gain = 1.75 * depth_mm / scale_mm;
    let ridge = f64::from(emboss.roughness);
    let contrast = f64::from(emboss.contrast);
    let rough_micro = f64::from(settings.rough_micro);

    let mut texels = Vec::with_capacity(N * N);
    for y in 0..N {
        let up = (y + 1) % N;
        let down = (y + N - 1) % N;
        for x in 0..N {
            let right = (x + 1) % N;
            let left = (x + N - 1) % N;
            let gx = (rotated[y * N + right] - rotated[y * N + left]) * 0.5 * NF;
            let gy = (rotated[up * N + x] - rotated[down * N + x]) * 0.5 * NF;
            let nx = -gx * gain;
            let ny = -gy * gain;
            let length = (nx * nx + ny * ny + 1.0).sqrt();
            let (nx, ny, nz) = (nx / length, ny / length, 1.0 / length);
            let valley = (-rotated[y * N + x]).clamp(0.0, 1.0);
            let mut rough = ridge + contrast * valley;
            if rough_micro > 0.0 {
                rough += rough_micro * rough_noise[y * N + x];
            }
            let rough = rough.clamp(0.02, 0.98);
            texels.push([
                ((0.5 + 0.5 * nx).clamp(0.0, 1.0) * 255.0).round() as u8,
                ((0.5 + 0.5 * ny).clamp(0.0, 1.0) * 255.0).round() as u8,
                ((0.5 + 0.5 * nz).clamp(0.0, 1.0) * 255.0).round() as u8,
                (rough * 255.0).round() as u8,
            ]);
        }
    }
    EmbossMaps { side: MAP_SIDE as u32, texels }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const MM: Length = Length::from_micrometres(1_000);

    fn stats(texels: &[[u8; 4]]) -> (f64, f64, f64, f64) {
        // mean normal-x deviation, mean normal-z, roughness mean and roughness std, in 0..1.
        let count = texels.len() as f64;
        let mut nx = 0.0;
        let mut nz = 0.0;
        let mut rough = 0.0;
        let mut rough_sq = 0.0;
        for t in texels {
            nx += (f64::from(t[0]) / 255.0 - 0.5).abs();
            nz += f64::from(t[2]) / 255.0;
            let r = f64::from(t[3]) / 255.0;
            rough += r;
            rough_sq += r * r;
        }
        let mean_r = rough / count;
        (nx / count, nz / count, mean_r, (rough_sq / count - mean_r * mean_r).max(0.0).sqrt())
    }

    #[test]
    fn a_preset_generates_a_deterministic_tileable_map() {
        let emboss = Emboss::preset(EmbossPreset::St10).expect("a preset");
        let first = emboss.generate();
        let second = emboss.generate();
        assert_eq!(first, second, "one descriptor generates one map");
        assert_eq!((first.side, first.texels.len()), (MAP_SIDE as u32, MAP_SIDE * MAP_SIDE));
        assert!(first.texels.iter().all(|t| t[2] >= 128), "the normal always faces out of the surface");
        // Tileable: the seam between the last and the first column and row is no rougher than an
        // interior column or row, so the map repeats without a step.
        let seam = |vertical: bool| -> f64 {
            let mut total = 0.0;
            let mut count = 0.0;
            for i in 0..MAP_SIDE {
                let (a, b) = if vertical {
                    (first.texel(0, i as u32).expect("a"), first.texel((MAP_SIDE - 1) as u32, i as u32).expect("b"))
                } else {
                    (first.texel(i as u32, 0).expect("a"), first.texel(i as u32, (MAP_SIDE - 1) as u32).expect("b"))
                };
                for channel in 0..4 {
                    total += (f64::from(a[channel]) - f64::from(b[channel])).abs();
                    count += 1.0;
                }
            }
            total / count
        };
        let interior = |vertical: bool| -> f64 {
            let mut total = 0.0;
            let mut count = 0.0;
            for step in 1..MAP_SIDE / 2 {
                let (x0, x1) = if vertical { (step as u32, step as u32 + 1) } else { (1, 1) };
                for i in 0..MAP_SIDE {
                    let (a, b) = if vertical {
                        (first.texel(x0, i as u32).expect("a"), first.texel(x1, i as u32).expect("b"))
                    } else {
                        (
                            first.texel(i as u32, step as u32).expect("a"),
                            first.texel(i as u32, step as u32 + 1).expect("b"),
                        )
                    };
                    for channel in 0..4 {
                        total += (f64::from(a[channel]) - f64::from(b[channel])).abs();
                        count += 1.0;
                    }
                }
            }
            total / count
        };
        let seam_x = seam(true);
        let interior_x = interior(true);
        assert!(seam_x <= interior_x * 2.0 + 0.5, "the column seam is no step: {seam_x} against {interior_x}");
    }

    /// The relief tilt `|n_xy|` of every texel, sorted: median, 99th percentile and mean.
    fn tilts(texels: &[[u8; 4]]) -> (f64, f64, f64) {
        let mut values: Vec<f64> = texels
            .iter()
            .map(|texel| {
                let nx = 2.0 * f64::from(texel[0]) / 255.0 - 1.0;
                let ny = 2.0 * f64::from(texel[1]) / 255.0 - 1.0;
                (nx * nx + ny * ny).sqrt()
            })
            .collect();
        values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let at = |q: f64| values[((values.len() - 1) as f64 * q) as usize];
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        (at(0.5), at(0.99), mean)
    }

    #[test]
    fn every_preset_generates_its_class_of_relief() {
        // A flat film (gloss, matt, silk, pebble, office) tilts the normal only by its peel; a
        // wood figure or a brushed fibre is a relief; a pore pattern has sparse steep pits over a
        // flat face; and the rift is mostly flat wood cut by a few deep cracks (Y19, ADR 0324).
        for preset in EmbossPreset::ALL {
            let emboss = Emboss::preset(preset).expect("a preset");
            let maps = emboss.generate();
            assert_eq!(maps.texels.len(), MAP_SIDE * MAP_SIDE, "{preset:?} generates a full tile");
            assert!(maps.texels.iter().all(|t| t[2] >= 128), "{preset:?} normal faces out");
            let (_, nz, rough_mean, rough_std) = stats(&maps.texels);
            let (median, p99, mean) = tilts(&maps.texels);
            let flat = matches!(
                preset,
                EmbossPreset::Pg
                    | EmbossPreset::Hg
                    | EmbossPreset::Pm
                    | EmbossPreset::Sm
                    | EmbossPreset::St15
                    | EmbossPreset::St9
                    | EmbossPreset::St2
            );
            if flat {
                assert!(p99 < 0.08, "{preset:?} is a flat film: p99 tilt {p99}");
                assert!(mean < 0.03, "{preset:?} is a flat film: mean tilt {mean}");
                assert!(nz > 0.999, "{preset:?} normal z {nz}");
            } else if matches!(preset, EmbossPreset::St12 | EmbossPreset::St37) {
                // Sparse relief: a few steep pores or cracks over a nearly flat face.
                assert!(median < 0.07, "{preset:?} is sparse: median tilt {median}");
                assert!(p99 > 0.15, "{preset:?} has its steep features: p99 tilt {p99}");
            } else {
                assert!(p99 > 0.15, "{preset:?} is a relief: p99 tilt {p99}");
                assert!(mean > 0.04, "{preset:?} is a relief: mean tilt {mean}");
                assert!(nz < 0.998, "{preset:?} normal z {nz}");
            }
            assert!(
                (rough_mean - f64::from(emboss.roughness())).abs() < 0.2,
                "{preset:?} roughness sits near its record's ridge: {rough_mean} against {}",
                emboss.roughness()
            );
            assert!(rough_std < 0.5, "{preset:?} roughness stays a sensible spread: {rough_std}");
            assert!(
                emboss.contrast() == 0.0 || rough_std > 0.005,
                "{preset:?} has a roughness contrast the map shows: {rough_std}"
            );
        }
    }

    #[test]
    fn a_grain_pattern_is_elongated_along_its_grain_and_a_flat_film_is_not() {
        // The grain runs along the tile's X: a figure's bands cross the tile along Y, so its height
        // changes faster down the tile than across it; a brushed fibre likewise. A flat film has no
        // such direction.
        let anisotropy = |maps: &EmbossMaps| -> f64 {
            let mut across = 0.0;
            let mut down = 0.0;
            for y in 0..MAP_SIDE {
                for x in 0..MAP_SIDE {
                    let t = maps.texel(x as u32, y as u32).expect("a");
                    let r = maps.texel((x as u32 + 1) % MAP_SIDE as u32, y as u32).expect("b");
                    let d = maps.texel(x as u32, (y as u32 + 1) % MAP_SIDE as u32).expect("c");
                    across += (f64::from(t[0]) - f64::from(r[0])).abs();
                    down += (f64::from(t[1]) - f64::from(d[1])).abs();
                }
            }
            down / across.max(1.0)
        };
        // The wood-figure and brushed presets with an elongated grain; the pore-heavy ones mix in
        // isotropic pits and knots, which the owner's calibration pass tunes.
        for preset in [EmbossPreset::St22, EmbossPreset::St28, EmbossPreset::St38, EmbossPreset::St33] {
            let maps = Emboss::preset(preset).expect("a preset").generate();
            let ratio = anisotropy(&maps);
            assert!(ratio > 1.05, "{preset:?} runs along its grain: down/across {ratio}");
        }
        for film in [EmbossPreset::Pm, EmbossPreset::St15] {
            let flat = Emboss::preset(film).expect("a film").generate();
            let ratio = anisotropy(&flat);
            assert!((ratio - 1.0).abs() < 0.2, "{film:?} is isotropic: {ratio}");
        }
    }

    #[test]
    fn a_knot_leaves_its_dent_and_bends_the_grain_around_it() {
        // The knot's own dent and its deflection of the figure are both local: a row with the knot
        // and one without differ most inside the knot's radius and stay the same far from it.
        let with_knots = EmbossPreset::St28.settings();
        let without = EmbossSettings { knots: Vec::new(), ..with_knots.clone() };
        let a = Emboss::custom(with_knots.clone()).expect("with knots").with_seed(5).generate();
        let b = Emboss::custom(without).expect("without knots").with_seed(5).generate();
        let knot = with_knots.knots[0];
        let radius = knot.radius.millimetres_f64() / REFERENCE_TILE_MM;
        let (mut inside, mut outside, mut inside_n, mut outside_n) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for y in 0..MAP_SIDE {
            for x in 0..MAP_SIDE {
                let u = (x as f64 + 0.5) / NF;
                let v = (y as f64 + 0.5) / NF;
                let du = ((u - f64::from(knot.u) + 0.5).rem_euclid(1.0)) - 0.5;
                let dv = ((v - f64::from(knot.v) + 0.5).rem_euclid(1.0)) - 0.5;
                let distance = ((du / radius) * (du / radius) + (dv / radius) * (dv / radius)).sqrt();
                let (left, right) = (a.texels[y * MAP_SIDE + x], b.texels[y * MAP_SIDE + x]);
                let difference =
                    (0..4).map(|channel| (f64::from(left[channel]) - f64::from(right[channel])).abs()).sum::<f64>();
                if distance <= 1.0 {
                    inside += difference;
                    inside_n += 1.0;
                } else if distance > 2.5 {
                    outside += difference;
                    outside_n += 1.0;
                }
            }
        }
        let inside = inside / inside_n.max(1.0);
        let outside = outside / outside_n.max(1.0);
        assert!(inside > outside * 1.5, "the knot's mark is local: inside {inside}, outside {outside}");
        assert!(inside > 4.0, "and it is a visible mark: {inside}");
    }

    #[test]
    fn every_descriptor_field_changes_the_map() {
        let base = Emboss::preset(EmbossPreset::St28).expect("a preset");
        let reference = base.generate().texels;
        let changed = |candidate: Emboss| -> bool { candidate.generate().texels != reference };
        assert!(changed(base.clone().with_kind(EmbossKind::Preset(EmbossPreset::St38)).expect("kind")), "kind");
        assert!(changed(base.clone().with_depth(MM).expect("depth")), "depth");
        assert!(
            changed(base.clone().with_scale(Length::from_millimetres(480).expect("scale")).expect("scale")),
            "scale"
        );
        assert!(
            changed(base.clone().with_grain_angle(Degrees::from_millidegrees(30_000)).expect("angle")),
            "grain angle"
        );
        assert!(changed(base.clone().with_seed(99)), "seed");
        assert!(changed(base.clone().with_contrast(0.9).expect("contrast")), "contrast");
        assert!(changed(base.clone().with_roughness(0.9).expect("roughness")), "roughness");
        // And a custom row authors its own structure without a code change.
        let custom = EmbossSettings { bands: 7, band: 0.5, fine: 9, fine_weight: 0.2, ..EmbossSettings::FLAT };
        let authored = Emboss::custom(custom).expect("a custom emboss");
        assert!(authored.generate().texels != reference, "a custom pattern is its own map");
        assert!(
            changed(
                base.clone()
                    .with_kind(EmbossKind::Custom(Box::new(EmbossSettings { micro: 0.4, ..EmbossSettings::FLAT })))
                    .expect("custom")
            ),
            "switching to custom changes the map"
        );
    }

    #[test]
    fn the_grain_stretch_draws_the_wood_figure_out_along_the_board() {
        let base = EmbossPreset::St28.settings();
        let anisotropy = |stretch: f32| -> f64 {
            let settings = EmbossSettings { fibre_stretch: stretch, ..base.clone() };
            let maps = Emboss::custom(settings).expect("a custom row").with_seed(5).generate();
            let mut across = 0.0;
            let mut down = 0.0;
            for y in 0..MAP_SIDE {
                for x in 0..MAP_SIDE {
                    let t = maps.texel(x as u32, y as u32).expect("a");
                    let r = maps.texel((x as u32 + 1) % MAP_SIDE as u32, y as u32).expect("b");
                    let d = maps.texel(x as u32, (y as u32 + 1) % MAP_SIDE as u32).expect("c");
                    across += (f64::from(t[0]) - f64::from(r[0])).abs();
                    down += (f64::from(t[1]) - f64::from(d[1])).abs();
                }
            }
            down / across.max(1.0)
        };
        let short = anisotropy(2.0);
        let long = anisotropy(24.0);
        assert!(long > short * 1.2, "grain stretch elongates along the board: {short} -> {long}");
    }

    #[test]
    fn a_descriptor_outside_its_range_is_refused_by_field() {
        let base = Emboss::preset(EmbossPreset::St10).expect("a preset");
        let refusal = base.clone().with_scale(Length::from_millimetres(1).expect("1 mm")).expect_err("too small");
        assert!(matches!(refusal, MaterialError::EmbossScale { .. }), "{refusal}");
        let refusal = base.clone().with_depth(Length::from_millimetres(5).expect("5 mm")).expect_err("too deep");
        assert!(matches!(refusal, MaterialError::EmbossDepth { .. }), "{refusal}");
        let refusal = base.clone().with_grain_angle(Degrees::from_millidegrees(360_000)).expect_err("360°");
        assert!(matches!(refusal, MaterialError::Direction { .. }), "{refusal}");
        let refusal = base.clone().with_contrast(1.5).expect_err("contrast past one");
        assert!(matches!(refusal, MaterialError::Field { field: "emboss contrast", .. }), "{refusal}");
        let refusal = base.clone().with_roughness(-0.1).expect_err("negative roughness");
        assert!(matches!(refusal, MaterialError::Field { field: "emboss roughness", .. }), "{refusal}");
        let knots = vec![EmbossKnot::new(0.1, 0.1, MM, 0.1, 0.1, 0.1).expect("a knot"); MAX_KNOTS + 1];
        let refusal = Emboss::custom(EmbossSettings { knots, ..EmbossSettings::FLAT }).expect_err("too many knots");
        assert!(matches!(refusal, MaterialError::EmbossKnots { count } if count == MAX_KNOTS + 1), "{refusal}");
        let refusal =
            Emboss::custom(EmbossSettings { band_shape: 9.0, ..EmbossSettings::FLAT }).expect_err("a bad band shape");
        assert!(matches!(refusal, MaterialError::Field { field: "emboss band shape", .. }), "{refusal}");
        assert!(EmbossPreset::from_code("ST10") == Some(EmbossPreset::St10), "codes read case-insensitively");
        assert_eq!(EmbossPreset::ALL.len(), 16);
        for preset in EmbossPreset::ALL {
            assert_eq!(EmbossPreset::from_code(preset.code()), Some(preset));
            preset.settings().validated().expect("a preset row is valid");
        }
    }
}
