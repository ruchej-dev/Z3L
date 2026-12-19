//! Procedural emboss: a generated relief — normal and roughness — for a board without a supplier map.
//!
//! A furniture surface shows relief even when a decor has no normal map: a lacquer is almost flat,
//! a matte film has fine isotropic grain, a wood reproduction has pores along its fibre, and the
//! deep-feel structures flow around knots and cracks (ADR 0320, ADR 0324, Y19). This module builds
//! that relief from our own numbers: one height field over the board, derived normal and
//! roughness maps, and sixteen built-in EGGER-like structure presets.
//!
//! The map covers the whole board (length along the grain and width across it) once: the
//! generator evaluates non-periodic noise in the board's own physical coordinates, so no small
//! tile repeats across a panel. All pattern lengths in [`EmbossSettings`] are physical lengths on
//! a 240 mm reference tile, so their physical size stays the same whatever board is named.
//!
//! What the descriptor carries ([`Emboss`]):
//!
//! - `kind`: a built-in [`EmbossPreset`] (its pattern is the module's own) or a [`Custom`] row of
//!   raw generator settings a workshop edits itself ([`Custom`] is [`EmbossSettings`]);
//! - `length` and `width`: the physical board the map covers, 10 mm .. 6 m each (default 2800 ×
//!   1200 mm);
//! - `depth`: the physical relief depth in millimetres (`0..=2 mm`), which sets the normal slope;
//! - `grain_angle`: the rotation of the whole pattern in the surface plane, `0..<360°`;
//! - `seed`: the generator's seed, so two records with one seed are one map;
//! - `roughness`: the roughness of the relief's ridges, `0..=1`;
//! - `contrast`: how much rougher than its ridge a valley is, `0..=1` (0 is a uniform roughness).
//!
//! The guidance, the prototype and the calibration status live in `docs/design/emboss.md`.
//!
//! Refuses: a board size, a depth, a setting or a knot list outside its range is a
//! [`MaterialError`] naming the field — a hostile record is a sentence, never a generation that
//! eats the frame. Generation itself cannot fail: every output is finite and clamped where written.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use units::{Degrees, Length};

use crate::material::MaterialError;

/// The longest side of a generated board map, in texels; the short side follows the board's
/// aspect ratio and the total count stays under [`MAX_MAP_TEXELS`].
pub const MAX_MAP_SIDE: usize = 2048;

/// The most texels a generated board map may hold: about two million, 8 MB of RGBA.
pub const MAX_MAP_TEXELS: usize = 2_097_152;

/// The reference tile the generator settings' lengths are measured on, in millimetres.
pub const REFERENCE_TILE_MM: f64 = 240.0;

/// The smallest board side a record may name: one centimetre of surface.
pub const MIN_BOARD: Length = Length::from_micrometres(10_000);

/// The largest board side a record may name: six metres of surface.
pub const MAX_BOARD: Length = Length::from_micrometres(6_000_000);

/// The starting board length along the grain, in millimetres.
pub const DEFAULT_BOARD_LENGTH: Length = Length::from_micrometres(2_800_000);

/// The starting board width across the grain, in millimetres.
pub const DEFAULT_BOARD_WIDTH: Length = Length::from_micrometres(1_200_000);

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
            Self::St12 => Length::from_micrometres(140),
            Self::St28 | Self::St29 => Length::from_micrometres(200),
            Self::St10 | Self::St33 => Length::from_micrometres(240),
            Self::St36 => Length::from_micrometres(280),
            Self::St22 | Self::St38 => Length::from_micrometres(240),
            Self::St37 => Length::from_micrometres(320),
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
                fine: 54,
                warp: 0.160,
                band: 0.30,
                fine_weight: 0.13,
                breaks: 0.50,
                band_shape: 1.15,
                fibre_stretch: 16.0,
                knots: Vec::from([
                    EmbossKnot::preset(0.33, 0.42, 12000, 0.18, 0.085, 0.24),
                    EmbossKnot::preset(0.73, 0.66, 10000, 0.14, 0.065, 0.20),
                ]),
                pores: 28,
                pore_length: mm(7),
                pore_width: mm(1),
                pore_depth: 0.24,
                pore_jitter: 0.26,
                pore_shape: 2.0,
                ..base
            },
            Self::St12 => EmbossSettings {
                fibre: 0.085,
                fibre_stretch: 12.0,
                fibre_warp: 4.0,
                fibre_shape: 1.0,
                pores: 16,
                pore_length: mm(10),
                pore_width: mm(1),
                pore_depth: 0.18,
                pore_jitter: 0.20,
                pore_shape: 2.1,
                ..base
            },
            Self::St22 => EmbossSettings {
                micro: 0.035,
                micro_size: 0.70,
                fibre: 0.17,
                fibre_stretch: 60.0,
                fibre_warp: 7.0,
                fibre_shape: 1.25,
                pores: 18,
                pore_length: mm(8),
                pore_width: mm(1),
                pore_depth: 0.22,
                pore_jitter: 0.12,
                pore_shape: 2.8,
                ..base
            },
            Self::St28 => EmbossSettings {
                micro: 0.026,
                micro_size: 0.65,
                bands: 22,
                fine: 56,
                warp: 0.240,
                band: 0.22,
                fine_weight: 0.10,
                breaks: 0.30,
                band_shape: 0.85,
                fibre_stretch: 20.0,
                knots: Vec::from([
                    EmbossKnot::preset(0.36, 0.58, 16000, 0.24, 0.13, 0.17),
                    EmbossKnot::preset(0.75, 0.27, 11000, 0.15, 0.07, 0.10),
                ]),
                pores: 8,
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
                fine: 54,
                warp: 0.200,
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
                pores: 9,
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
                fine: 54,
                warp: 0.160,
                band: 0.28,
                fine_weight: 0.12,
                breaks: 0.28,
                band_shape: 1.30,
                fibre: 0.025,
                fibre_stretch: 22.0,
                knots: Vec::from([EmbossKnot::preset(0.68, 0.62, 12000, 0.20, 0.10, 0.12)]),
                pores: 14,
                pore_length: mm(18),
                pore_width: mm(1),
                pore_depth: 0.34,
                pore_jitter: 0.08,
                pore_shape: 2.7,
                ..base
            },
            Self::St37 => EmbossSettings {
                fibre: 0.06,
                fibre_stretch: 10.0,
                fibre_warp: 6.0,
                fibre_shape: 1.0,
                knots: Vec::from([EmbossKnot::preset(0.70, 0.68, 17000, 0.34, 0.10, 0.0)]),
                cracks: 16,
                crack_length: mm(26),
                crack_width: mm(1),
                crack_depth: 0.65,
                pores: 8,
                pore_length: mm(10),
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
                fibre_stretch: 36.0,
                fibre_warp: 5.0,
                fibre_shape: 1.0,
                pores: 16,
                pore_length: mm(12),
                pore_width: mm(1),
                pore_depth: 0.24,
                pore_jitter: 0.22,
                pore_shape: 2.2,
                ..base
            },
            Self::St36 => EmbossSettings {
                micro: 0.075,
                micro_size: 0.75,
                film: 0.040,
                bands: 26,
                fine: 54,
                warp: 0.140,
                band: 0.22,
                fine_weight: 0.10,
                breaks: 0.40,
                band_shape: 1.0,
                fibre_stretch: 28.0,
                pores: 14,
                pore_length: mm(7),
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
            return Err(MaterialError::LengthField {
                field: "knot radius",
                value: radius.micrometres(),
                min: 500,
                max: 60_000,
            });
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
    if (min..=max).contains(&value.micrometres()) {
        Ok(())
    } else {
        Err(MaterialError::LengthField { field, value: value.micrometres(), min, max })
    }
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

/// One record's procedural emboss: the kind (a preset or a custom row), the board it covers, depth,
/// grain angle, seed, ridge roughness and ridge-to-valley contrast (Y19, ADR 0320, ADR 0324).
#[derive(Clone, Debug, PartialEq)]
pub struct Emboss {
    kind: EmbossKind,
    length: Length,
    width: Length,
    depth: Length,
    grain_angle: Degrees,
    seed: u32,
    roughness: f32,
    contrast: f32,
}

impl Emboss {
    /// A descriptor with `kind`, validated ranges and the default board (2800 × 1200 mm).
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
            length: DEFAULT_BOARD_LENGTH,
            width: DEFAULT_BOARD_WIDTH,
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
        let length = self.length.micrometres();
        let width = self.width.micrometres();
        if !(MIN_BOARD.micrometres()..=MAX_BOARD.micrometres()).contains(&length)
            || !(MIN_BOARD.micrometres()..=MAX_BOARD.micrometres()).contains(&width)
        {
            return Err(MaterialError::EmbossBoard { length: self.length, width: self.width });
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

    /// The same descriptor with its pattern replaced, keeping its board, depth, angle, seed,
    /// roughness and contrast — the editor's rebuild of a custom row (U201).
    pub fn replacing_kind(mut self, kind: EmbossKind) -> Result<Self, MaterialError> {
        if let EmbossKind::Custom(settings) = &kind {
            settings.validated()?;
        }
        self.kind = kind;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor over another board length along the grain, in millimetres.
    pub fn with_length(mut self, length: Length) -> Result<Self, MaterialError> {
        self.length = length;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor over another board width across the grain, in millimetres.
    pub fn with_width(mut self, width: Length) -> Result<Self, MaterialError> {
        self.width = width;
        self.validated()?;
        Ok(self)
    }

    /// The same descriptor over another board rectangle, in millimetres.
    pub fn with_board(mut self, length: Length, width: Length) -> Result<Self, MaterialError> {
        self.length = length;
        self.width = width;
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

    /// The physical board length along the grain that the map covers.
    pub const fn length(&self) -> Length {
        self.length
    }

    /// The physical board width across the grain that the map covers.
    pub const fn width(&self) -> Length {
        self.width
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

    /// Generates the board-sized normal-and-roughness map this descriptor names.
    ///
    /// The texels are RGBA: RGB is the tangent-space normal encoded as `0.5 + 0.5·n` and A is the
    /// generated roughness `0..1`. The map is a pure function of the descriptor: one descriptor
    /// generates one map, and every field enters the result. The board is mapped once; no smaller
    /// tile repeats inside it.
    pub fn generate(&self) -> EmbossMaps {
        generate(self)
    }
}

/// The generated maps: one rectangular RGBA picture, normal in RGB and roughness in A.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbossMaps {
    /// The width in texels along the board length.
    pub width: u32,
    /// The height in texels across the board width.
    pub height: u32,
    /// The texels, row-major from the top, four bytes each.
    pub texels: Vec<[u8; 4]>,
}

impl EmbossMaps {
    /// The texel at `x`, `y`, or `None` outside the map.
    pub fn texel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if self.width == 0 || self.height == 0 || x >= self.width || y >= self.height {
            return None;
        }
        self.texels.get((u64::from(y) * u64::from(self.width) + u64::from(x)) as usize).copied()
    }

    /// The texels as RGBA bytes, row-major — the shape `DecorImage::from_rgba8` reads.
    pub fn rgba(&self) -> Vec<u8> {
        self.texels.iter().flatten().copied().collect()
    }
}

// ---------------------------------------------------------------------------------------------------
// The generator: analytic non-periodic noise evaluated in the board's own millimetres.
// ---------------------------------------------------------------------------------------------------

/// The board a map covers, its output grid and the physical size of one texel.
#[derive(Clone, Copy)]
struct Board {
    nx: usize,
    ny: usize,
    length_mm: f64,
    width_mm: f64,
    mm_x: f64,
    mm_y: f64,
}

impl Board {
    fn new(length_mm: f64, width_mm: f64) -> Self {
        let length_mm = length_mm.max(1.0);
        let width_mm = width_mm.max(1.0);
        let (nx, ny) = map_dimensions(length_mm, width_mm);
        Self { nx, ny, length_mm, width_mm, mm_x: length_mm / nx as f64, mm_y: width_mm / ny as f64 }
    }

    fn len(&self) -> usize {
        self.nx.saturating_mul(self.ny)
    }

    fn at(&self, x_mm: f64, y_mm: f64) -> (usize, usize) {
        let ix = ((x_mm / self.mm_x).floor() as i64).clamp(0, self.nx.saturating_sub(1) as i64) as usize;
        let iy = ((y_mm / self.mm_y).floor() as i64).clamp(0, self.ny.saturating_sub(1) as i64) as usize;
        (ix, iy)
    }
}

/// The output grid for a board: long side up to [`MAX_MAP_SIDE`], keeping the board's aspect
/// ratio while the whole map stays under [`MAX_MAP_TEXELS`].
fn map_dimensions(length_mm: f64, width_mm: f64) -> (usize, usize) {
    // About one texel per millimetre of board, with the long side capped at MAX_MAP_SIDE and the
    // total count capped at MAX_MAP_TEXELS, so a board-sized map stays sharp without an unbounded
    // allocation.
    let mut nx = (length_mm.round() as i64).clamp(8, 1_000_000) as usize;
    let mut ny = (width_mm.round() as i64).clamp(8, 1_000_000) as usize;
    let long = nx.max(ny) as f64;
    if long > MAX_MAP_SIDE as f64 {
        let scale = MAX_MAP_SIDE as f64 / long;
        nx = ((nx as f64 * scale).round() as usize).max(4);
        ny = ((ny as f64 * scale).round() as usize).max(4);
    }
    if nx.saturating_mul(ny) > MAX_MAP_TEXELS {
        let scale = (MAX_MAP_TEXELS as f64 / (nx as f64 * ny as f64)).sqrt();
        nx = ((nx as f64 * scale).floor() as usize).max(4);
        ny = ((ny as f64 * scale).floor() as usize).max(4);
    }
    (nx.max(4), ny.max(4))
}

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

/// A deterministic seed for one noise field of one emboss seed.
fn field_seed(seed: u32, slot: u64) -> u64 {
    let mut value = 0x243f_6a88_85a3_08d3u64
        ^ slot.wrapping_mul(0x9e37_79b9_7f4a_7c15)
        ^ u64::from(seed).wrapping_mul(0xd1b5_4a32_d192_ed03);
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// One lattice corner of a value noise field, in `-1..=1`.
fn lattice(x: i64, y: i64, seed: u64) -> f64 {
    let mut value = seed
        .wrapping_add((x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add((y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^= value >> 31;
    let unit = (value >> 11) as f64 / (1u64 << 53) as f64;
    unit * 2.0 - 1.0
}

/// Smooth two-dimensional value noise in `-1..=1`; non-periodic by construction.
fn value_noise(x: f64, y: f64, seed: u64) -> f64 {
    if !x.is_finite() || !y.is_finite() {
        return 0.0;
    }
    let x = x.clamp(-1.0e12, 1.0e12);
    let y = y.clamp(-1.0e12, 1.0e12);
    let x0 = x.floor();
    let y0 = y.floor();
    let fx = x - x0;
    let fy = y - y0;
    let sx = fx * fx * fx * (fx * (fx * 6.0 - 15.0) + 10.0);
    let sy = fy * fy * fy * (fy * (fy * 6.0 - 15.0) + 10.0);
    let ix = x0 as i64;
    let iy = y0 as i64;
    let a = lattice(ix, iy, seed);
    let b = lattice(ix + 1, iy, seed);
    let c = lattice(ix, iy + 1, seed);
    let d = lattice(ix + 1, iy + 1, seed);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    (top + (bottom - top) * sy).clamp(-1.0, 1.0)
}

/// Fractal sum of value noise with `octaves` octaves at two-to-one frequency and half amplitude.
fn fbm(x: f64, y: f64, seed: u64, octaves: u32) -> f64 {
    let mut total = 0.0;
    let mut amplitude = 1.0;
    let mut frequency = 1.0;
    let mut norm = 0.0;
    for octave in 0..octaves.max(1) {
        total += amplitude * value_noise(x * frequency, y * frequency, seed.wrapping_add(u64::from(octave)));
        norm += amplitude;
        amplitude *= 0.5;
        frequency *= 2.0;
    }
    total / norm.max(1.0e-9)
}

/// One soft elongated spot subtracted from the height: pores and cracks share the shape, in
/// millimetres of the board.
struct Spot {
    cx_mm: f64,
    cy_mm: f64,
    angle: f64,
    length_mm: f64,
    width_mm: f64,
    depth: f64,
    shape: f64,
    taper: bool,
}

fn splat(height: &mut [f64], board: &Board, spot: &Spot) {
    let (sin, cos) = spot.angle.sin_cos();
    let half_u = (2.4 * spot.length_mm).max(1.0);
    let half_v = (2.4 * spot.width_mm).max(0.5);
    let reach_x = (half_u * cos).abs() + (half_v * sin).abs();
    let reach_y = (half_u * sin).abs() + (half_v * cos).abs();
    let x0 = ((spot.cx_mm - reach_x) / board.mm_x).floor() as i64 - 1;
    let x1 = ((spot.cx_mm + reach_x) / board.mm_x).ceil() as i64 + 1;
    let y0 = ((spot.cy_mm - reach_y) / board.mm_y).floor() as i64 - 1;
    let y1 = ((spot.cy_mm + reach_y) / board.mm_y).ceil() as i64 + 1;
    let x0 = x0.clamp(0, board.nx.saturating_sub(1) as i64) as usize;
    let x1 = x1.clamp(0, board.nx.saturating_sub(1) as i64) as usize;
    let y0 = y0.clamp(0, board.ny.saturating_sub(1) as i64) as usize;
    let y1 = y1.clamp(0, board.ny.saturating_sub(1) as i64) as usize;
    for iy in y0..=y1 {
        let y_mm = (iy as f64 + 0.5) * board.mm_y;
        let oy = y_mm - spot.cy_mm;
        for ix in x0..=x1 {
            let x_mm = (ix as f64 + 0.5) * board.mm_x;
            let ox = x_mm - spot.cx_mm;
            let u = ox * cos + oy * sin;
            let v = -ox * sin + oy * cos;
            let profile = if spot.taper {
                let t = (u / spot.length_mm).abs().powf(3.0);
                let taper = (1.0 - t).clamp(0.0, 1.0);
                if taper <= 0.0 {
                    continue;
                }
                taper * (-(v.abs() / spot.width_mm).powf(1.35) * 2.6).exp()
            } else {
                let q = (u / spot.length_mm).abs().powf(spot.shape) + (v / spot.width_mm) * (v / spot.width_mm);
                (-q * 2.4).exp()
            };
            if profile > 1.0e-5
                && let Some(slot) = height.get_mut(iy * board.nx + ix)
            {
                *slot -= spot.depth * profile;
            }
        }
    }
}

fn body_count(setting: u32, board: &Board) -> u32 {
    if setting == 0 {
        return 0;
    }
    let ratio = board.length_mm * board.width_mm / (REFERENCE_TILE_MM * REFERENCE_TILE_MM);
    let scaled = (f64::from(setting) * ratio).round();
    if !scaled.is_finite() || scaled < 1.0 {
        return 1;
    }
    scaled.min(f64::from(MAX_BODIES)) as u32
}

fn tangent_at(board: &Board, phase: &[f64], x: f64, y: f64) -> f64 {
    let (ix, iy) = board.at(x, y);
    let left = ix.saturating_sub(1);
    let right = (ix + 1).min(board.nx.saturating_sub(1));
    let down = iy.saturating_sub(1);
    let up = (iy + 1).min(board.ny.saturating_sub(1));
    let pickup = |x2: usize, y2: usize| -> f64 { phase.get(y2 * board.nx + x2).copied().unwrap_or(0.0) };
    let dx_cells = right.saturating_sub(left).max(1) as f64;
    let dy_cells = up.saturating_sub(down).max(1) as f64;
    let gx = (pickup(right, iy) - pickup(left, iy)) / (dx_cells * board.mm_x.max(1.0e-6));
    let gy = (pickup(ix, up) - pickup(ix, down)) / (dy_cells * board.mm_y.max(1.0e-6));
    gx.atan2(-gy)
}

fn add_pores(height: &mut [f64], rng: &mut Rng, settings: &EmbossSettings, board: &Board, phase: Option<&[f64]>) {
    if settings.pores == 0 || settings.pore_depth <= 0.0 {
        return;
    }
    let count = body_count(settings.pores, board);
    let length_mm = settings.pore_length.millimetres_f64().max(0.2);
    let width_mm = settings.pore_width.millimetres_f64().max(0.1);
    for _ in 0..count {
        let cx_mm = rng.uniform(0.0, board.length_mm);
        let cy_mm = rng.uniform(0.0, board.width_mm);
        let angle = match phase {
            Some(phase) => tangent_at(board, phase, cx_mm, cy_mm) + rng.normal(0.0, f64::from(settings.pore_jitter)),
            None => rng.normal(0.0, f64::from(settings.pore_jitter)),
        };
        let length = (rng.uniform(0.35, 1.4) * length_mm).max(0.2);
        let width = (rng.uniform(0.55, 1.25) * width_mm).max(0.1);
        let depth = rng.uniform(0.65, 1.35) * f64::from(settings.pore_depth);
        splat(
            height,
            board,
            &Spot {
                cx_mm,
                cy_mm,
                angle,
                length_mm: length,
                width_mm: width,
                depth,
                shape: f64::from(settings.pore_shape),
                taper: false,
            },
        );
    }
}

fn add_cracks(height: &mut [f64], rng: &mut Rng, settings: &EmbossSettings, board: &Board) {
    if settings.cracks == 0 || settings.crack_depth <= 0.0 {
        return;
    }
    let count = body_count(settings.cracks, board);
    let length_mm = settings.crack_length.millimetres_f64().max(1.0);
    let width_mm = settings.crack_width.millimetres_f64().max(0.1);
    for _ in 0..count {
        let cx_mm = rng.uniform(0.0, board.length_mm);
        let cy_mm = rng.uniform(0.0, board.width_mm);
        let angle = rng.normal(0.0, 0.16);
        let length = (rng.uniform(0.45, 1.6) * length_mm).max(1.0);
        let width = (rng.uniform(0.55, 1.2) * width_mm).max(0.1);
        let depth = rng.uniform(0.65, 1.15) * f64::from(settings.crack_depth);
        splat(
            height,
            board,
            &Spot { cx_mm, cy_mm, angle, length_mm: length, width_mm: width, depth, shape: 2.0, taper: true },
        );
    }
}

/// The raw height of the board and, when the pattern has a wood figure, its stream phase.
fn raw_height(
    rng: &mut Rng,
    settings: &EmbossSettings,
    board: &Board,
    angle: f64,
    seed: u32,
) -> (Vec<f64>, Option<Vec<f64>>) {
    let mut height = vec![0.0; board.len()];
    let has_wood = settings.bands > 0 || settings.fine > 0;
    let mut phase_out = if has_wood { Some(vec![0.0; board.len()]) } else { None };
    let stretch = f64::from(settings.fibre_stretch).clamp(1.0, 64.0);
    let micro = f64::from(settings.micro);
    let film = f64::from(settings.film);
    let pebble = f64::from(settings.pebble);
    let fibre = f64::from(settings.fibre);
    let bands = f64::from(settings.bands);
    let fine = f64::from(settings.fine);
    let warp = f64::from(settings.warp);
    let band_weight = f64::from(settings.band);
    let fine_weight = f64::from(settings.fine_weight);
    let breaks_amp = f64::from(settings.breaks);
    let band_shape = f64::from(settings.band_shape);
    let valley = f64::from(settings.valley);
    let fibre_shape = f64::from(settings.fibre_shape);
    let fibre_warp = f64::from(settings.fibre_warp);
    let (sin_a, cos_a) = angle.sin_cos();
    let half_length = board.length_mm * 0.5;
    let half_width = board.width_mm * 0.5;
    // Every pattern cell is physical millimetres on the board, measured at the 240 mm reference
    // tile's own scale rather than stretched to the board: a 2800 × 1300 mm map then shows the
    // same fine grain spacing as a real 1300 × 2800 mm decor scan (U209, U210).
    let micro_cell = (f64::from(settings.micro_size) * 4.0).max(1.8);
    let pebble_cell = 5.0;
    let fibre_across_cell = 2.0;
    let fibre_along_cell = (fibre_across_cell * stretch * 1.5).max(fibre_across_cell);
    for iy in 0..board.ny {
        let y_mm = (iy as f64 + 0.5) * board.mm_y;
        for ix in 0..board.nx {
            let x_mm = (ix as f64 + 0.5) * board.mm_x;
            let index = iy * board.nx + ix;
            let (px, py) = if angle.abs() < 1.0e-12 {
                (x_mm - half_length, y_mm - half_width)
            } else {
                let dx = x_mm - half_length;
                let dy = y_mm - half_width;
                (dx * cos_a + dy * sin_a, -dx * sin_a + dy * cos_a)
            };
            // The wood figure is evaluated at the 240 mm reference tile's physical scale, so its
            // band and fine-line spacing stays the same on every board instead of growing with the
            // board width (U210). The map is still non-periodic across the whole board (U209).
            let figure_scale = REFERENCE_TILE_MM;
            let prx = px / figure_scale;
            let pry = py / figure_scale;
            let mut value = 0.0;
            if has_wood {
                let warp1 = value_noise(prx / (stretch * 0.55).max(0.02), pry / 0.55, field_seed(seed, 1));
                let warp2 = value_noise(prx / (stretch * 0.28).max(0.02), pry / 0.28, field_seed(seed, 2));
                let warp3 = value_noise(prx / (stretch * 0.95).max(0.02), pry / 0.95, field_seed(seed, 3));
                let flow = 0.62 * warp1 + 0.26 * warp2 + 0.12 * warp3;
                let mut phase = pry + warp * flow * 1.35;
                for knot in &settings.knots {
                    let kx = (f64::from(knot.u) - 0.5) * board.length_mm;
                    let ky = (f64::from(knot.v) - 0.5) * board.width_mm;
                    let du = (px - kx) / figure_scale;
                    let dv = (py - ky) / figure_scale;
                    let radius = (knot.radius.millimetres_f64() / REFERENCE_TILE_MM).max(1.0e-3);
                    let along = (radius * stretch * 0.55).clamp(radius, 0.9);
                    let across = (radius * 1.5).max(1.0e-3);
                    let r2 = (du / along) * (du / along) + (dv / across) * (dv / across);
                    phase += f64::from(knot.rings) * (-r2).exp();
                }
                if let Some(phase_grid) = phase_out.as_mut()
                    && let Some(slot) = phase_grid.get_mut(index)
                {
                    *slot = phase;
                }
                let band = 0.5 + 0.5 * (std::f64::consts::TAU * bands * phase).cos();
                let band = if (band_shape - 1.0).abs() > 1.0e-9 { band.powf(band_shape) } else { band };
                let fine_wave = 0.5 + 0.5 * (std::f64::consts::TAU * fine * phase).cos();
                let break_a = value_noise(prx / (stretch * 0.25).max(0.02), pry / 0.20, field_seed(seed, 4));
                let break_b = value_noise(prx / (stretch * 0.11).max(0.02), pry / 0.09, field_seed(seed, 5));
                let broken = (0.5 + 0.5 * (0.75 * break_a + 0.25 * break_b)).clamp(0.0, 1.0).powf(0.75);
                let mask = (1.0 - breaks_amp) + breaks_amp * broken;
                let mut wood = band_weight * (band - 0.55) * mask;
                wood += fine_weight * (fine_wave - 0.5) * (0.5 + 0.5 * broken);
                if valley > 0.0 && settings.bands > 0 {
                    let depression = (0.55 - band).max(0.0).powf(1.5);
                    wood -= valley * depression;
                }
                value += wood;
            }
            for knot in &settings.knots {
                if knot.depth <= 0.0 && knot.rings <= 0.0 {
                    continue;
                }
                let kx = (f64::from(knot.u) - 0.5) * board.length_mm;
                let ky = (f64::from(knot.v) - 0.5) * board.width_mm;
                let ox = px - kx;
                let oy = py - ky;
                let radius = knot.radius.millimetres_f64().max(0.1);
                let along = radius * stretch * 0.25;
                let r = ((ox / along) * (ox / along) + (oy / radius) * (oy / radius)).sqrt();
                if r > 3.1 {
                    continue;
                }
                let rings = 0.5 + 0.5 * (r * 16.0 + 1.4 * (r * 5.0).sin()).cos();
                let dent = (-r * r * 2.2).exp();
                let depth = f64::from(knot.depth);
                let rings_weight = f64::from(knot.rings);
                value += depth * (0.45 * dent * (rings - 0.45)) - depth * 0.55 * dent;
                if rings_weight > 0.0 {
                    value += rings_weight * 0.15 * dent * (rings - 0.45);
                }
            }
            if micro > 0.0 {
                value += micro * value_noise(px / micro_cell, py / micro_cell, field_seed(seed, 6));
            }
            if film > 0.0 {
                let film_cell = 90.0;
                value += film * 0.65 * fbm(px / film_cell, py / film_cell, field_seed(seed, 7), 3);
            }
            if pebble > 0.0 {
                value += pebble * value_noise(px / pebble_cell, py / pebble_cell, field_seed(seed, 8)).abs();
            }
            if fibre > 0.0 {
                let warp_mm = fibre_warp * 0.75;
                let bending = value_noise(px / (fibre_along_cell * 2.5).max(1.0), py / 32.0, field_seed(seed, 9));
                let across = py + warp_mm * bending;
                let grain = value_noise(px / fibre_along_cell, across / fibre_across_cell, field_seed(seed, 10));
                let shaped = grain.signum() * grain.abs().powf(fibre_shape);
                value += fibre * shaped;
            }
            if let Some(slot) = height.get_mut(index) {
                *slot = value;
            }
        }
    }
    let _ = rng;
    (height, phase_out)
}

/// Generate the map a descriptor names (see [`Emboss::generate`]).
fn generate(emboss: &Emboss) -> EmbossMaps {
    let settings = emboss.kind.settings();
    let settings = &settings;
    let board = Board::new(emboss.length.millimetres_f64(), emboss.width.millimetres_f64());
    let angle = emboss.grain_angle.millidegrees() as f64 / 1000.0 * std::f64::consts::PI / 180.0;
    let mut rng = Rng::new(emboss.seed);
    let (mut height, phase) = raw_height(&mut rng, settings, &board, angle, emboss.seed);
    add_pores(&mut height, &mut rng, settings, &board, phase.as_deref());
    add_cracks(&mut height, &mut rng, settings, &board);
    // Remove the mean and scale the relief to unit peak (the 99th percentile of its magnitude), so
    // `depth` is the physical depth rather than a sum of layer weights.
    let count = height.len() as f64;
    let mean = height.iter().sum::<f64>() / count.max(1.0);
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
    let depth_mm = emboss.depth.millimetres_f64().max(0.0);
    let slope_gain = 1.75 * depth_mm;
    let ridge = f64::from(emboss.roughness);
    let contrast = f64::from(emboss.contrast);
    let rough_micro = f64::from(settings.rough_micro);
    let rough_cell = 3.0;
    let mut texels = Vec::with_capacity(board.len());
    for iy in 0..board.ny {
        let down = iy.saturating_sub(1);
        let up = (iy + 1).min(board.ny.saturating_sub(1));
        let dy_cells = up.saturating_sub(down).max(1) as f64;
        let y_mm = (iy as f64 + 0.5) * board.mm_y;
        for ix in 0..board.nx {
            let left = ix.saturating_sub(1);
            let right = (ix + 1).min(board.nx.saturating_sub(1));
            let dx_cells = right.saturating_sub(left).max(1) as f64;
            let at = |x: usize, y: usize| -> f64 { height.get(y * board.nx + x).copied().unwrap_or(0.0) };
            let gx = (at(right, iy) - at(left, iy)) / (dx_cells * board.mm_x.max(1.0e-6));
            let gy = (at(ix, up) - at(ix, down)) / (dy_cells * board.mm_y.max(1.0e-6));
            let nx = -gx * slope_gain;
            let ny = -gy * slope_gain;
            let length = (nx * nx + ny * ny + 1.0).sqrt();
            let (nx, ny, nz) = (nx / length, ny / length, 1.0 / length);
            let valley = (-at(ix, iy)).clamp(0.0, 1.0);
            let mut rough = ridge + contrast * valley;
            if rough_micro > 0.0 {
                let x_mm = (ix as f64 + 0.5) * board.mm_x;
                rough += rough_micro * value_noise(x_mm / rough_cell, y_mm / rough_cell, field_seed(emboss.seed, 11));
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
    EmbossMaps { width: board.nx as u32, height: board.ny as u32, texels }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    const MM: Length = Length::from_micrometres(1_000);

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    /// A small board for the property tests, so the preset matrix stays fast; the default
    /// 2800 × 1200 mm board has its own dimension test.
    fn quick(preset: EmbossPreset) -> Emboss {
        Emboss::preset(preset).expect("a preset").with_board(mm(600), mm(400)).expect("a board")
    }

    fn stats(texels: &[[u8; 4]]) -> (f64, f64, f64, f64) {
        let count = texels.len().max(1) as f64;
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

    /// The dominant across-grain wavelength of a map, in millimetres, averaged over columns.
    fn across_grain_wavelength_mm(maps: &EmbossMaps, width_mm: f64) -> f64 {
        let mut crossings = 0.0f64;
        let mut columns = 0.0f64;
        for x in 0..maps.width {
            let column: Vec<f64> =
                (0..maps.height).map(|y| f64::from(maps.texel(x, y).expect("a texel")[1]) / 255.0 - 0.5).collect();
            let mean = column.iter().sum::<f64>() / column.len().max(1) as f64;
            let column: Vec<f64> = column.into_iter().map(|value| value - mean).collect();
            for pair in column.windows(2) {
                if pair[0] * pair[1] < 0.0 {
                    crossings += 1.0;
                }
            }
            columns += 1.0;
        }
        let per_column = (crossings / columns.max(1.0)).max(1.0);
        2.0 * width_mm / per_column
    }

    #[test]
    fn the_grain_scale_stays_the_same_on_a_small_and_a_large_board() {
        // U210: the grain cell is physical millimetres, so a node's board size changes the crop
        // and the map resolution, not the width of its grain lines.
        for preset in [EmbossPreset::St10, EmbossPreset::St22] {
            let small = Emboss::preset(preset)
                .expect("a preset")
                .with_board(mm(600), mm(300))
                .expect("a small board")
                .generate();
            let large = Emboss::preset(preset)
                .expect("a preset")
                .with_board(mm(1800), mm(900))
                .expect("a large board")
                .generate();
            let small_wl = across_grain_wavelength_mm(&small, 300.0);
            let large_wl = across_grain_wavelength_mm(&large, 900.0);
            let ratio = small_wl / large_wl;
            assert!(
                (0.75..=1.25).contains(&ratio),
                "{preset:?} grain spacing is physical, not scaled with board width: {small_wl:.2} mm vs {large_wl:.2} mm (ratio {ratio:.3})"
            );
        }
    }

    #[test]
    fn a_preset_generates_a_deterministic_board_map() {
        let emboss = Emboss::preset(EmbossPreset::St10).expect("a preset");
        let first = emboss.generate();
        assert_eq!((first.width, first.height), (2048, 878), "the default 2800 × 1200 mm board fills 2048 px");
        assert_eq!(first.texels.len(), (first.width * first.height) as usize);
        assert!(first.texels.iter().all(|t| t[2] >= 128), "the normal always faces out of the surface");

        let small = Emboss::preset(EmbossPreset::St10).expect("a preset").with_board(mm(240), mm(240)).expect("board");
        let a = small.generate();
        assert_eq!((a.width, a.height), (240, 240), "a 240 mm board is 240 texels a side");
        assert_eq!(a, small.generate(), "one descriptor generates one map");
        let default_board = Emboss::preset(EmbossPreset::St10).expect("a preset").generate();
        assert_ne!(
            default_board.width, default_board.height,
            "the map follows the board aspect instead of a square tile"
        );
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
        let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
        (at(0.5), at(0.99), mean)
    }

    #[test]
    fn every_preset_generates_its_class_of_relief() {
        for preset in EmbossPreset::ALL {
            let emboss = quick(preset);
            let maps = emboss.generate();
            assert_eq!(maps.texels.len(), (maps.width * maps.height) as usize, "{preset:?} generates a full map");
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
        let anisotropy = |maps: &EmbossMaps| -> f64 {
            let mut across = 0.0;
            let mut down = 0.0;
            for y in 0..maps.height {
                for x in 0..maps.width {
                    let t = maps.texel(x, y).expect("a");
                    let r = maps.texel((x + 1).min(maps.width - 1), y).expect("b");
                    let d = maps.texel(x, (y + 1).min(maps.height - 1)).expect("c");
                    across += (f64::from(t[0]) - f64::from(r[0])).abs();
                    down += (f64::from(t[1]) - f64::from(d[1])).abs();
                }
            }
            down / across.max(1.0)
        };
        for preset in [EmbossPreset::St22, EmbossPreset::St28, EmbossPreset::St38, EmbossPreset::St33] {
            let ratio = anisotropy(&quick(preset).generate());
            assert!(ratio > 1.05, "{preset:?} runs along its grain: down/across {ratio}");
        }
        for film in [EmbossPreset::Pm, EmbossPreset::St15] {
            let ratio = anisotropy(&quick(film).generate());
            assert!((ratio - 1.0).abs() < 0.2, "{film:?} is isotropic: {ratio}");
        }
    }

    #[test]
    fn a_knot_leaves_its_dent_and_bends_the_grain_around_it() {
        let with_knots = EmbossPreset::St28.settings();
        let without = EmbossSettings { knots: Vec::new(), ..with_knots.clone() };
        let board = (mm(600), mm(400));
        let a = Emboss::custom(with_knots.clone())
            .expect("with knots")
            .with_board(board.0, board.1)
            .expect("board ")
            .with_seed(5)
            .generate();
        let b = Emboss::custom(without)
            .expect("without knots")
            .with_board(board.0, board.1)
            .expect("board")
            .with_seed(5)
            .generate();
        let knot = with_knots.knots[0];
        let (mut inside, mut outside, mut inside_n, mut outside_n) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for y in 0..a.height {
            for x in 0..a.width {
                let u = (f64::from(x) + 0.5) / f64::from(a.width);
                let v = (f64::from(y) + 0.5) / f64::from(a.height);
                let du = (u - f64::from(knot.u)) * board.0.millimetres_f64();
                let dv = (v - f64::from(knot.v)) * board.1.millimetres_f64();
                let radius = knot.radius.millimetres_f64();
                let distance = ((du / 1.55) * (du / 1.55) + dv * dv).sqrt() / radius;
                let (left, right) = (a.texels[(y * a.width + x) as usize], b.texels[(y * b.width + x) as usize]);
                let difference =
                    (0..4).map(|channel| (f64::from(left[channel]) - f64::from(right[channel])).abs()).sum::<f64>();
                if distance <= 1.0 {
                    inside += difference;
                    inside_n += 1.0;
                } else if distance > 3.0 {
                    outside += difference;
                    outside_n += 1.0;
                }
            }
        }
        let inside = inside / inside_n.max(1.0);
        let outside = outside / outside_n.max(1.0);
        assert!(inside > outside * 1.2, "the knot's mark is local: inside {inside}, outside {outside}");
        assert!(inside > 2.0, "and it is a visible mark: {inside}");
    }

    #[test]
    fn every_descriptor_field_changes_the_map() {
        let base = quick(EmbossPreset::St28);
        let reference = base.generate();
        let changed = |candidate: &Emboss| -> bool {
            let maps = candidate.generate();
            maps.width != reference.width || maps.height != reference.height || maps.texels != reference.texels
        };
        assert!(changed(&base.clone().with_kind(EmbossKind::Preset(EmbossPreset::St38)).expect("kind")), "kind");
        assert!(changed(&base.clone().with_depth(MM).expect("depth")), "depth");
        assert!(changed(&base.clone().with_length(mm(700)).expect("length")), "length");
        assert!(changed(&base.clone().with_width(mm(500)).expect("width")), "width");
        assert!(
            changed(&base.clone().with_grain_angle(Degrees::from_millidegrees(30_000)).expect("angle")),
            "grain angle"
        );
        assert!(changed(&base.clone().with_seed(99)), "seed");
        assert!(changed(&base.clone().with_contrast(0.9).expect("contrast")), "contrast");
        assert!(changed(&base.clone().with_roughness(0.9).expect("roughness")), "roughness");
        let custom = EmbossSettings { bands: 7, band: 0.5, fine: 9, fine_weight: 0.2, ..EmbossSettings::FLAT };
        let authored = Emboss::custom(custom).expect("a custom emboss").with_board(mm(600), mm(400)).expect("board");
        assert_ne!(authored.generate().texels, reference.texels, "a custom pattern is its own map");
        assert!(
            changed(
                &base
                    .clone()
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
            let maps = Emboss::custom(settings)
                .expect("a custom row")
                .with_board(mm(600), mm(400))
                .expect("board")
                .with_seed(5)
                .generate();
            let mut across = 0.0;
            let mut down = 0.0;
            for y in 0..maps.height {
                for x in 0..maps.width {
                    let t = maps.texel(x, y).expect("a");
                    let r = maps.texel((x + 1).min(maps.width - 1), y).expect("b");
                    let d = maps.texel(x, (y + 1).min(maps.height - 1)).expect("c");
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
        let refusal = base.clone().with_length(mm(1)).expect_err("too short");
        assert!(matches!(refusal, MaterialError::EmbossBoard { .. }), "{refusal}");
        let refusal = base.clone().with_width(mm(10_000)).expect_err("too wide");
        assert!(matches!(refusal, MaterialError::EmbossBoard { .. }), "{refusal}");
        let refusal = base.clone().with_depth(mm(5)).expect_err("too deep");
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
