//! Procedural decor pictures: tileable PNG albedo textures generated in Rust for the material library.
//!
//! A workshop look often has no supplier scan — a light veined marble, a 600 mm porcelain tile with
//! grout, an orange or lemon skin, a batch of boards — and the material library holds pictures, not
//! generators. This module generates a **tileable** eight-bit sRGB RGBA picture from named physical
//! numbers: the picture size in texels, the physical sheet size a tile spans in millimetres, the
//! internal repeat scale, a seed and a palette. Every family is built from periodic value noise on
//! the sheet's torus, so opposite edges meet with the same statistics as any two neighbouring pixels.
//!
//! Families:
//!
//! - **wood**: grain bands stretched along the picture's width, fine fibres, and knots at a
//!   requested physical size; knots are placed in one internal repeat cell and repeated with it.
//! - **parquet** and **laminate**: boards laid on a torus by whole-cycle frequency vectors, so the
//!   requested plank angle, width and length stay seamless at every angle; every board carries its
//!   own grain seed and tone.
//! - **marble**: warped ridged veins on a light and dark palette.
//! - **ceramic**: square physical tiles with a continuous grout band on the sheet's wrap; the
//!   sheet is divided into `repeat` tiles across its width, rows following the physical aspect.
//! - **fruit**: a mottled organic skin with pores and dark speckles.
//!
//! `repeat` is the internal repeat scale: for wood, marble and fruit one base cell covers
//! `1/repeat` of the sheet in both axes and repeats exactly; for ceramic it is the number of tiles
//! across the sheet's width; for the board families it scales the grain frequency inside each board
//! while the board layout covers the whole sheet (so no board repeats).
//!
//! Refuses: a picture size, tile size, repeat, palette, knot, plank or grout value outside its
//! range is a [`TextureError`] naming the field; generation itself is finite and deterministic.

use std::collections::HashSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use units::{Degrees, Length};

use crate::picture::{Picture, PictureError};

/// The smallest generated picture side in texels.
pub const MIN_TEXTURE_SIDE: u32 = 32;
/// The largest generated picture side in texels: four million texels of work for one sheet.
pub const MAX_TEXTURE_SIDE: u32 = 2048;
/// The picture side a generator starts with.
pub const DEFAULT_TEXTURE_SIDE: u32 = 512;
/// The smallest physical sheet size, in millimetres.
pub const MIN_TILE: Length = Length::from_micrometres(10_000);
/// The largest physical sheet size, in millimetres (six metres, like an emboss board).
pub const MAX_TILE: Length = Length::from_micrometres(6_000_000);
/// The physical sheet size a generator starts with: 600 mm square.
pub const DEFAULT_TILE: Length = Length::from_micrometres(600_000);
/// The fewest internal repeats a sheet may carry.
pub const MIN_REPEAT: u32 = 1;
/// The most internal repeats a sheet may carry.
pub const MAX_REPEAT: u32 = 8;
/// The internal repeat scale a generator starts with.
pub const DEFAULT_REPEAT: u32 = 1;
/// The most wood knots one internal repeat cell may carry.
pub const MAX_KNOT_FREQUENCY: u32 = 64;
/// The wood knots a generator starts with.
pub const DEFAULT_KNOT_FREQUENCY: u32 = 6;
/// The smallest knot diameter a wood sheet may name.
pub const MIN_KNOT_SIZE: Length = Length::from_micrometres(2_000);
/// The largest knot diameter a wood sheet may name.
pub const MAX_KNOT_SIZE: Length = Length::from_micrometres(500_000);
/// The knot diameter a wood sheet starts with: 60 mm.
pub const DEFAULT_KNOT_SIZE: Length = Length::from_micrometres(60_000);
/// The narrowest plank a parquet sheet may carry.
pub const MIN_PLANK_WIDTH: Length = Length::from_micrometres(10_000);
/// The widest plank a parquet sheet may carry.
pub const MAX_PLANK_WIDTH: Length = Length::from_micrometres(1_000_000);
/// The plank width a board generator starts with: 120 mm.
pub const DEFAULT_PLANK_WIDTH: Length = Length::from_micrometres(120_000);
/// The shortest plank a parquet sheet may carry.
pub const MIN_PLANK_LENGTH: Length = Length::from_micrometres(50_000);
/// The longest plank a parquet sheet may carry.
pub const MAX_PLANK_LENGTH: Length = Length::from_micrometres(6_000_000);
/// The plank length a board generator starts with: 1200 mm.
pub const DEFAULT_PLANK_LENGTH: Length = Length::from_micrometres(1_200_000);
/// The narrowest grout band a ceramic sheet may carry.
pub const MIN_GROUT: Length = Length::from_micrometres(500);
/// The widest grout band a ceramic sheet may carry.
pub const MAX_GROUT: Length = Length::from_micrometres(20_000);
/// The grout width a ceramic sheet starts with: 3 mm.
pub const DEFAULT_GROUT: Length = Length::from_micrometres(3_000);
/// The fewest palette stops a generated texture accepts.
pub const MIN_PALETTE_STOPS: usize = 2;
/// The most palette stops a generated texture accepts.
pub const MAX_PALETTE_STOPS: usize = 4;

const TAU: f64 = std::f64::consts::TAU;

/// The named procedure families a generated decor can come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextureFamily {
    /// Wood grain with fibres and knots.
    Wood,
    /// Parquet built from staggered boards of unique grain.
    Parquet,
    /// Laminate built from long boards of unique grain and a subtler bevel.
    Laminate,
    /// Veined marble.
    Marble,
    /// Square ceramic tiles with a grout band.
    Ceramic,
    /// A simple organic fruit skin with pores.
    Fruit,
}

impl TextureFamily {
    /// Every family, in the order a picker lists them.
    pub const ALL: [Self; 6] = [Self::Wood, Self::Parquet, Self::Laminate, Self::Marble, Self::Ceramic, Self::Fruit];

    /// The stable word the operation report and the CLI spell.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Wood => "wood",
            Self::Parquet => "parquet",
            Self::Laminate => "laminate",
            Self::Marble => "marble",
            Self::Ceramic => "ceramic",
            Self::Fruit => "fruit",
        }
    }

    /// The family a CLI word names, without case.
    pub fn from_word(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|family| family.word().eq_ignore_ascii_case(text.trim()))
    }

    /// The default file stem of a generated sheet of this family.
    pub const fn default_name(self) -> &'static str {
        match self {
            Self::Wood => "wood",
            Self::Parquet => "parquet",
            Self::Laminate => "laminate",
            Self::Marble => "marble",
            Self::Ceramic => "ceramic",
            Self::Fruit => "fruit",
        }
    }

    /// The linear-RGB palette a sheet starts with when the request names none.
    pub const fn default_palette(self) -> &'static [[f32; 3]] {
        match self {
            Self::Wood => &[[0.72, 0.55, 0.34], [0.36, 0.22, 0.10]],
            Self::Parquet => &[[0.66, 0.47, 0.27], [0.53, 0.36, 0.19], [0.33, 0.20, 0.09]],
            Self::Laminate => &[[0.78, 0.76, 0.72], [0.62, 0.59, 0.53], [0.50, 0.47, 0.42]],
            Self::Marble => &[[0.91, 0.89, 0.85], [0.73, 0.71, 0.68], [0.36, 0.35, 0.34]],
            Self::Ceramic => &[[0.83, 0.81, 0.77], [0.62, 0.60, 0.56], [0.34, 0.33, 0.32]],
            Self::Fruit => &[[0.93, 0.62, 0.16], [0.86, 0.35, 0.09], [0.62, 0.16, 0.06]],
        }
    }
}

/// The numbers one generated decor sheet is made from.
///
/// Lengths and angles are the crate's own ([`Length`] in micrometres, [`Degrees`] in
/// millidegrees); the palette, when present, is 2 to 4 linear-RGB colours in `0..=1`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextureSettings {
    /// The named procedure family.
    pub family: TextureFamily,
    /// The picture width in texels, 32..=2048.
    #[serde(default = "default_side")]
    pub width: u32,
    /// The picture height in texels, 32..=2048.
    #[serde(default = "default_side")]
    pub height: u32,
    /// The physical width one sheet spans in the material, 10..=6000 mm.
    #[serde(default = "default_tile")]
    pub tile_width: Length,
    /// The physical height one sheet spans in the material, 10..=6000 mm.
    #[serde(default = "default_tile")]
    pub tile_height: Length,
    /// The internal repeat scale, 1..=8.
    #[serde(default = "default_repeat")]
    pub repeat: u32,
    /// The generator seed: one seed is one sheet, whatever the machine.
    #[serde(default)]
    pub seed: u64,
    /// Linear-RGB palette, 2 to 4 colours, or the family's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<Vec<[f32; 3]>>,
    /// Wood knots per internal repeat cell, 0..=64.
    #[serde(default = "default_knot_frequency")]
    pub knot_frequency: u32,
    /// How far wood knots scatter from their regular grid, 0..=1.
    #[serde(default = "default_knot_scatter")]
    pub knot_scatter: f32,
    /// The nominal wood knot diameter, 2..=500 mm.
    #[serde(default = "default_knot_size")]
    pub knot_size: Length,
    /// The plank angle off the picture's X axis, `0..<360°`.
    #[serde(default)]
    pub plank_angle: Degrees,
    /// The physical width of one plank, 10..=1000 mm.
    #[serde(default = "default_plank_width")]
    pub plank_width: Length,
    /// The physical length of one plank, 50..=6000 mm.
    #[serde(default = "default_plank_length")]
    pub plank_length: Length,
    /// The ceramic grout band width, 0.5..=20 mm.
    #[serde(default = "default_grout")]
    pub grout: Length,
}

fn default_side() -> u32 {
    DEFAULT_TEXTURE_SIDE
}
fn default_tile() -> Length {
    DEFAULT_TILE
}
fn default_repeat() -> u32 {
    DEFAULT_REPEAT
}
fn default_knot_frequency() -> u32 {
    DEFAULT_KNOT_FREQUENCY
}
fn default_knot_scatter() -> f32 {
    0.5
}
fn default_knot_size() -> Length {
    DEFAULT_KNOT_SIZE
}
fn default_plank_width() -> Length {
    DEFAULT_PLANK_WIDTH
}
fn default_plank_length() -> Length {
    DEFAULT_PLANK_LENGTH
}
fn default_grout() -> Length {
    DEFAULT_GROUT
}

impl TextureSettings {
    /// The settings of one family with every other field at its start value.
    pub fn of_family(family: TextureFamily) -> Self {
        Self {
            family,
            width: DEFAULT_TEXTURE_SIDE,
            height: DEFAULT_TEXTURE_SIDE,
            tile_width: DEFAULT_TILE,
            tile_height: DEFAULT_TILE,
            repeat: DEFAULT_REPEAT,
            seed: 0,
            palette: None,
            knot_frequency: DEFAULT_KNOT_FREQUENCY,
            knot_scatter: 0.5,
            knot_size: DEFAULT_KNOT_SIZE,
            plank_angle: Degrees::from_millidegrees(0),
            plank_width: DEFAULT_PLANK_WIDTH,
            plank_length: DEFAULT_PLANK_LENGTH,
            grout: DEFAULT_GROUT,
        }
    }
}

impl Default for TextureSettings {
    fn default() -> Self {
        Self::of_family(TextureFamily::Wood)
    }
}

/// Why a procedural sheet was refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum TextureError {
    /// A parameter outside its range, named with both ends.
    #[error("texture {field} is {value}, outside {min} to {max}; nothing was generated")]
    Range {
        /// The parameter's wire name.
        field: &'static str,
        /// The value the request carried.
        value: String,
        /// The smallest legal value.
        min: String,
        /// The largest legal value.
        max: String,
    },
    /// A palette with too few or too many colours.
    #[error("texture palette holds {count} colour(s); give {min} to {max} colours; nothing was generated")]
    PaletteCount {
        /// How many colours arrived.
        count: usize,
        /// The fewest colours accepted.
        min: usize,
        /// The most colours accepted.
        max: usize,
    },
    /// A palette channel outside linear zero to one or not a number.
    #[error("texture palette colour {index} channel {channel} is {value}, outside 0 to 1; nothing was generated")]
    PaletteChannel {
        /// The colour's one-based position.
        index: usize,
        /// The channel's one-based position.
        channel: usize,
        /// The value that was refused.
        value: f32,
    },
    /// Encoding the generated picture failed.
    #[error(transparent)]
    Picture(#[from] PictureError),
}

/// One generated wood knot on the full sheet, in normalised sheet coordinates and millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnotInfo {
    /// The knot centre's position across the sheet, `0..1`.
    pub u: f64,
    /// The knot centre's position down the sheet, `0..1`.
    pub v: f64,
    /// The knot's own radius in millimetres.
    pub radius_mm: f64,
}

/// One generated board on the sheet: its lattice class and its unique grain seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoardInfo {
    /// The canonical lattice row in the periodic board grid.
    pub row: i64,
    /// The canonical lattice column in the periodic board grid.
    pub column: i64,
    /// The board's own grain seed.
    pub seed: u64,
}

/// One generated decor: the picture and what was placed on it (knots or boards).
#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedTexture {
    picture: Picture,
    knots: Vec<KnotInfo>,
    boards: Vec<BoardInfo>,
}

impl GeneratedTexture {
    /// The generated picture, ready to encode as PNG.
    pub const fn picture(&self) -> &Picture {
        &self.picture
    }

    /// The wood knots on the sheet, in sheet coordinates; empty for other families.
    pub fn knots(&self) -> &[KnotInfo] {
        &self.knots
    }

    /// The boards of a parquet or laminate sheet, each with a unique seed; empty for other families.
    pub fn boards(&self) -> &[BoardInfo] {
        &self.boards
    }
}

fn fail(field: &'static str, value: impl ToString, min: impl ToString, max: impl ToString) -> TextureError {
    TextureError::Range { field, value: value.to_string(), min: min.to_string(), max: max.to_string() }
}

fn check_side(field: &'static str, value: u32) -> Result<(), TextureError> {
    if (MIN_TEXTURE_SIDE..=MAX_TEXTURE_SIDE).contains(&value) {
        Ok(())
    } else {
        Err(fail(field, value, MIN_TEXTURE_SIDE, MAX_TEXTURE_SIDE))
    }
}

fn check_bounded(field: &'static str, value: Length, min: Length, max: Length) -> Result<(), TextureError> {
    let um = value.micrometres();
    if (min.micrometres()..=max.micrometres()).contains(&um) {
        Ok(())
    } else {
        Err(fail(
            field,
            format!("{} mm", um as f64 / 1000.0),
            format!("{} mm", min.micrometres() as f64 / 1000.0),
            format!("{} mm", max.micrometres() as f64 / 1000.0),
        ))
    }
}

fn check_unit(field: &'static str, value: f32) -> Result<(), TextureError> {
    if value.is_finite() && (0.0..=1.0).contains(&value) { Ok(()) } else { Err(fail(field, value, 0.0, 1.0)) }
}

/// Checks every parameter of `settings`, naming the first field outside its range.
pub fn validate(settings: &TextureSettings) -> Result<(), TextureError> {
    check_side("width", settings.width)?;
    check_side("height", settings.height)?;
    check_bounded("tile_width", settings.tile_width, MIN_TILE, MAX_TILE)?;
    check_bounded("tile_height", settings.tile_height, MIN_TILE, MAX_TILE)?;
    if !(MIN_REPEAT..=MAX_REPEAT).contains(&settings.repeat) {
        return Err(fail("repeat", settings.repeat, MIN_REPEAT, MAX_REPEAT));
    }
    if settings.knot_frequency > MAX_KNOT_FREQUENCY {
        return Err(fail("knot_frequency", settings.knot_frequency, 0, MAX_KNOT_FREQUENCY));
    }
    check_unit("knot_scatter", settings.knot_scatter)?;
    check_bounded("knot_size", settings.knot_size, MIN_KNOT_SIZE, MAX_KNOT_SIZE)?;
    let angle = settings.plank_angle.millidegrees();
    if !(0..360_000).contains(&angle) {
        return Err(fail("plank_angle", format!("{:.3}°", angle as f64 / 1000.0), "0°", "360°"));
    }
    check_bounded("plank_width", settings.plank_width, MIN_PLANK_WIDTH, MAX_PLANK_WIDTH)?;
    check_bounded("plank_length", settings.plank_length, MIN_PLANK_LENGTH, MAX_PLANK_LENGTH)?;
    check_bounded("grout", settings.grout, MIN_GROUT, MAX_GROUT)?;
    if let Some(palette) = &settings.palette {
        if !(MIN_PALETTE_STOPS..=MAX_PALETTE_STOPS).contains(&palette.len()) {
            return Err(TextureError::PaletteCount {
                count: palette.len(),
                min: MIN_PALETTE_STOPS,
                max: MAX_PALETTE_STOPS,
            });
        }
        for (colour_index, colour) in palette.iter().enumerate() {
            for (channel, value) in colour.iter().enumerate() {
                if !value.is_finite() || !(0.0..=1.0).contains(value) {
                    return Err(TextureError::PaletteChannel {
                        index: colour_index + 1,
                        channel: channel + 1,
                        value: *value,
                    });
                }
            }
        }
    }
    Ok(())
}

fn resolved_palette(settings: &TextureSettings) -> Vec<[f64; 3]> {
    let source: Vec<[f32; 3]> = match &settings.palette {
        Some(palette) => palette.clone(),
        None => settings.family.default_palette().to_vec(),
    };
    source.into_iter().map(|colour| colour.map(f64::from)).collect()
}

/// Interpolates a palette's stops evenly over `t` in `0..=1`.
fn palette_at(stops: &[[f64; 3]], t: f64) -> [f64; 3] {
    if stops.is_empty() {
        return [0.5; 3];
    }
    if stops.len() == 1 {
        return stops[0];
    }
    let t = t.clamp(0.0, 1.0) * (stops.len() - 1) as f64;
    let index = (t.floor() as usize).min(stops.len() - 2);
    let f = t - index as f64;
    let a = stops[index];
    let b = stops[index + 1];
    [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f, a[2] + (b[2] - a[2]) * f]
}

fn clip01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if (edge1 - edge0).abs() < 1.0e-12 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = clip01((x - edge0) / (edge1 - edge0));
    t * t * (3.0 - 2.0 * t)
}

fn frac(value: f64) -> f64 {
    value - value.floor()
}

fn wrap_delta(delta: f64) -> f64 {
    delta - delta.round()
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn hash01(seed: u64, x: i64, y: i64) -> f64 {
    let mixed = seed ^ (x as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (y as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    let bits = splitmix64(mixed) >> 11;
    bits as f64 / (1u64 << 53) as f64
}

fn lattice_wrap(index: i64, cells: u32) -> i64 {
    let m = i64::from(cells.max(1));
    index.rem_euclid(m)
}

fn periodic_value_noise(u: f64, v: f64, cells_u: u32, cells_v: u32, seed: u64) -> f64 {
    let px = u * f64::from(cells_u);
    let py = v * f64::from(cells_v);
    let x0 = px.floor() as i64;
    let y0 = py.floor() as i64;
    let fx = px - x0 as f64;
    let fy = py - y0 as f64;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let x0w = lattice_wrap(x0, cells_u);
    let x1w = lattice_wrap(x0 + 1, cells_u);
    let y0w = lattice_wrap(y0, cells_v);
    let y1w = lattice_wrap(y0 + 1, cells_v);
    let a = hash01(seed, x0w, y0w);
    let b = hash01(seed, x1w, y0w);
    let c = hash01(seed, x0w, y1w);
    let d = hash01(seed, x1w, y1w);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

fn periodic_fbm(u: f64, v: f64, cells_u: u32, cells_v: u32, seed: u64, octaves: u32) -> f64 {
    let mut amplitude = 1.0;
    let mut total = 0.0;
    let mut norm = 0.0;
    for octave in 0..octaves {
        let frequency = 1u32 << octave;
        total += amplitude
            * periodic_value_noise(
                u,
                v,
                cells_u.saturating_mul(frequency),
                cells_v.saturating_mul(frequency),
                seed.wrapping_add(u64::from(octave) * 0x9e37_79b9),
            );
        norm += amplitude;
        amplitude *= 0.5;
    }
    if norm > 0.0 { total / norm } else { 0.5 }
}

fn value_noise(x: f64, y: f64, seed: u64) -> f64 {
    let x0 = x.floor() as i64;
    let y0 = y.floor() as i64;
    let fx = x - x0 as f64;
    let fy = y - y0 as f64;
    let sx = fx * fx * (3.0 - 2.0 * fx);
    let sy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash01(seed, x0, y0);
    let b = hash01(seed, x0 + 1, y0);
    let c = hash01(seed, x0, y0 + 1);
    let d = hash01(seed, x0 + 1, y0 + 1);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

fn encode_srgb(linear: f64) -> u8 {
    let value = clip01(linear);
    let encoded = if value <= 0.003_130_8 { 12.92 * value } else { 1.055 * value.powf(1.0 / 2.4) - 0.055 };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

fn rgba_of(colour: [f64; 3], out: &mut Vec<u8>) {
    out.push(encode_srgb(colour[0]));
    out.push(encode_srgb(colour[1]));
    out.push(encode_srgb(colour[2]));
    out.push(255);
}

struct BaseKnot {
    u: f64,
    v: f64,
    radius_mm: f64,
}

fn wood_base_knots(settings: &TextureSettings, palette_seed: u64) -> Vec<BaseKnot> {
    let count = settings.knot_frequency as usize;
    if count == 0 {
        return Vec::new();
    }
    let cols = (count as f64).sqrt().ceil() as usize;
    let rows = count.div_ceil(cols.max(1));
    let scatter = f64::from(settings.knot_scatter).clamp(0.0, 1.0);
    let size_mm = settings.knot_size.micrometres() as f64 / 1000.0;
    let mut knots = Vec::with_capacity(count);
    for index in 0..count {
        let gx = index % cols;
        let gy = index / cols;
        let grid_u = (gx as f64 + 0.5) / cols as f64;
        let grid_v = (gy as f64 + 0.5) / rows as f64;
        let random_u = hash01(palette_seed ^ 0x1111_2222, index as i64, 0);
        let random_v = hash01(palette_seed ^ 0x3333_4444, index as i64, 1);
        let u = frac(grid_u * (1.0 - scatter) + random_u * scatter);
        let v = frac(grid_v * (1.0 - scatter) + random_v * scatter);
        let radius_factor = 0.4 + 0.2 * hash01(palette_seed ^ 0x5555_6666, index as i64, 2);
        knots.push(BaseKnot { u, v, radius_mm: size_mm * radius_factor });
    }
    knots
}

fn wood_colour(
    u: f64,
    v: f64,
    palette: &[[f64; 3]],
    knots: &[BaseKnot],
    seed: u64,
    cell_w_mm: f64,
    cell_h_mm: f64,
) -> [f64; 3] {
    let warp = periodic_fbm(u, v, 1, 2, seed ^ 0xa1, 4) - 0.5;
    let flow = periodic_fbm(u, v, 1, 3, seed ^ 0xb2, 3) - 0.5;
    let band_coord = v + 0.20 * warp + 0.06 * flow;
    let band = 0.5 + 0.5 * (TAU * band_coord + 0.8 * flow).sin();
    let fibres = periodic_fbm(u, v, 2, 24, seed ^ 0xc3, 4);
    let coarse = periodic_fbm(u, v, 2, 6, seed ^ 0xd4, 3);
    let mut t = 0.42 * band + 0.30 * clip01((fibres - 0.5) * 2.2 + 0.5) + 0.28 * coarse;
    let mut knot_dark: f64 = 0.0;
    for knot in knots {
        let dx = wrap_delta(u - knot.u) * cell_w_mm;
        let dy = wrap_delta(v - knot.v) * cell_h_mm;
        let distance = (dx * dx + dy * dy).sqrt();
        let radius = knot.radius_mm.max(0.1);
        if distance < radius * 2.0 {
            let soften = 1.0 - smoothstep(radius * 0.6, radius * 2.0, distance);
            t += 0.18 * soften * (TAU * distance / radius).sin();
            let core = 1.0 - smoothstep(radius * 0.35, radius * 1.05, distance);
            knot_dark = knot_dark.max(core);
        }
    }
    let t = clip01(t);
    let mut colour = palette_at(palette, t);
    if knot_dark > 0.0 {
        let dark = palette_at(palette, 0.04);
        let knot_colour =
            [dark[0] * 0.65 + colour[0] * 0.35, dark[1] * 0.65 + colour[1] * 0.35, dark[2] * 0.65 + colour[2] * 0.35];
        let blend = clip01(knot_dark * 0.9);
        colour = [
            colour[0] + (knot_colour[0] - colour[0]) * blend,
            colour[1] + (knot_colour[1] - colour[1]) * blend,
            colour[2] + (knot_colour[2] - colour[2]) * blend,
        ];
    }
    colour
}

fn marble_colour(u: f64, v: f64, palette: &[[f64; 3]], seed: u64) -> [f64; 3] {
    let warp_a = periodic_fbm(u, v, 2, 2, seed ^ 0xa1, 4) - 0.5;
    let warp_b = periodic_fbm(u, v, 3, 1, seed ^ 0xb2, 4) - 0.5;
    let vein_a = (TAU * (u + v + 0.55 * warp_a)).sin().abs();
    let vein_b = (TAU * (2.0 * u - v + 0.75 * warp_b)).sin().abs();
    let fine = periodic_fbm(u, v, 4, 4, seed ^ 0xc3, 5);
    let dark_a = (1.0 - vein_a).powf(6.0);
    let dark_b = (1.0 - vein_b).powf(9.0);
    let mottle = clip01(0.25 + 0.55 * fine + 0.22 * periodic_fbm(u, v, 1, 1, seed ^ 0xd4, 2));
    let t = clip01(0.18 * mottle + 0.62 * dark_a + 0.34 * dark_b);
    palette_at(palette, t)
}

fn fruit_colour(u: f64, v: f64, palette: &[[f64; 3]], seed: u64) -> [f64; 3] {
    let mottle = periodic_fbm(u, v, 1, 1, seed ^ 0xa1, 3);
    let blotch = periodic_fbm(u, v, 2, 3, seed ^ 0xb2, 4);
    let pores = periodic_value_noise(u, v, 28, 28, seed ^ 0xc3);
    let speckle = periodic_value_noise(u, v, 14, 14, seed ^ 0xd4);
    let mut t = clip01(0.20 + 0.55 * mottle + 0.35 * blotch);
    if pores > 0.78 {
        t = clip01(t + (pores - 0.78) * 2.2);
    }
    if speckle < 0.09 {
        t = clip01(t + 0.30);
    }
    palette_at(palette, t)
}

fn ceramic_colour(x_norm: f64, y_norm: f64, settings: &TextureSettings, palette: &[[f64; 3]], seed: u64) -> [f64; 3] {
    let cols = settings.repeat.max(1);
    let tile_width_mm = settings.tile_width.micrometres() as f64 / 1000.0;
    let tile_height_mm = settings.tile_height.micrometres() as f64 / 1000.0;
    let rows = ((cols as f64 * tile_height_mm / tile_width_mm).round() as i64).max(1) as u32;
    let cell_w_mm = tile_width_mm / f64::from(cols);
    let cell_h_mm = tile_height_mm / f64::from(rows);
    let gu = x_norm * f64::from(cols);
    let gv = y_norm * f64::from(rows);
    let cu = gu.floor() as i64;
    let cv = gv.floor() as i64;
    let fu = gu - cu as f64;
    let fv = gv - cv as f64;
    let grout_mm = settings.grout.micrometres() as f64 / 1000.0;
    let margin_u = (grout_mm * 0.5 / cell_w_mm).clamp(0.0, 0.49);
    let margin_v = (grout_mm * 0.5 / cell_h_mm).clamp(0.0, 0.49);
    let edge_u = fu.min(1.0 - fu);
    let edge_v = fv.min(1.0 - fv);
    let in_grout = edge_u < margin_u || edge_v < margin_v;
    let grout_colour = palette_at(palette, 1.0);
    if in_grout {
        let grain = (periodic_value_noise(x_norm, y_norm, 64, 64, seed ^ 0x99) - 0.5) * 0.10;
        return [clip01(grout_colour[0] + grain), clip01(grout_colour[1] + grain), clip01(grout_colour[2] + grain)];
    }
    let tile_hash = hash01(seed ^ 0x55aa, cu.rem_euclid(cols as i64), cv.rem_euclid(rows as i64));
    let bevel = clip01(1.0 - (edge_u / (margin_u * 3.0).max(0.015)).min(edge_v / (margin_v * 3.0).max(0.015)));
    let glaze = periodic_fbm(x_norm, y_norm, cols.saturating_mul(2), rows.saturating_mul(2), seed ^ 0x77, 3);
    let tile_t = clip01((tile_hash - 0.5) * 0.16 + 0.5 + (glaze - 0.5) * 0.55);
    let base_stop = if palette.len() >= 2 { palette_at(&palette[..palette.len() - 1], tile_t) } else { palette[0] };
    let shadow = 1.0 - 0.22 * bevel * bevel;
    [clip01(base_stop[0] * shadow), clip01(base_stop[1] * shadow), clip01(base_stop[2] * shadow)]
}

/// The integer torus frequency vector nearest to `(target_u, target_v)` in direction and length.
///
/// The board grid must be periodic on the sheet, so its phase is an integer cycle count per sheet;
/// the requested physical plank size and angle become the nearest whole-cycle vector (a few percent
/// of rounding at normal sheet sizes, exact at 0°/90° and divided sizes).
fn integer_cycles(target_u: f64, target_v: f64) -> (i64, i64) {
    let magnitude = (target_u * target_u + target_v * target_v).sqrt();
    if !magnitude.is_finite() || magnitude < 1.0e-9 {
        return (1, 0);
    }
    let ux = target_u / magnitude;
    let uy = target_v / magnitude;
    let search = ((magnitude.ceil() as i64) * 2).clamp(6, 18);
    let mut best = (1i64, 0i64);
    let mut best_score = f64::INFINITY;
    for a in -search..=search {
        for b in -search..=search {
            if a == 0 && b == 0 {
                continue;
            }
            let length = ((a * a + b * b) as f64).sqrt();
            let dot = (a as f64 * ux + b as f64 * uy) / length;
            if dot <= 0.1 {
                continue;
            }
            let angle_error = 1.0 - dot;
            let length_error = ((length - magnitude) / magnitude.max(0.25)).abs();
            let score = angle_error * 8.0 + length_error;
            if score < best_score {
                best_score = score;
                best = (a, b);
            }
        }
    }
    best
}

fn extended_gcd(a: i64, b: i64) -> (i64, i64, i64) {
    let (mut old_r, mut r) = (a, b);
    let (mut old_s, mut s) = (1i64, 0i64);
    let (mut old_t, mut t) = (0i64, 1i64);
    while r != 0 {
        let q = old_r / r;
        let new_r = old_r - q * r;
        old_r = r;
        r = new_r;
        let new_s = old_s - q * s;
        old_s = s;
        s = new_s;
        let new_t = old_t - q * t;
        old_t = t;
        t = new_t;
    }
    if old_r < 0 { (-old_r, -old_s, -old_t) } else { (old_r, old_s, old_t) }
}

struct BoardSample {
    key: (i64, i64),
    across: f64,
    along: f64,
    seam_mm: f64,
    seed: u64,
}

struct BoardLayout {
    m: i64,
    n: i64,
    p: i64,
    q: i64,
    d1: i64,
    c1: i64,
    c2: i64,
    row_period: i64,
    inv_width_mm: f64,
    inv_length_mm: f64,
    seam_mm: f64,
    contrast: f64,
    tone_range: f64,
    family_salt: u64,
}

impl BoardLayout {
    fn new(settings: &TextureSettings, family: TextureFamily) -> Self {
        let tile_width_mm = settings.tile_width.micrometres() as f64 / 1000.0;
        let tile_height_mm = settings.tile_height.micrometres() as f64 / 1000.0;
        let plank_width_mm = settings.plank_width.micrometres() as f64 / 1000.0;
        let plank_length_mm = settings.plank_length.micrometres() as f64 / 1000.0;
        let angle = settings.plank_angle.millidegrees() as f64 / 1000.0 * std::f64::consts::PI / 180.0;
        let (sin, cos) = angle.sin_cos();
        let across_target = (-tile_width_mm * sin / plank_width_mm, tile_height_mm * cos / plank_width_mm);
        let along_target = (tile_width_mm * cos / plank_length_mm, tile_height_mm * sin / plank_length_mm);
        let (m, n) = integer_cycles(across_target.0, across_target.1);
        let (mut p, mut q) = integer_cycles(along_target.0, along_target.1);
        let mut determinant = m * q - n * p;
        if determinant == 0 {
            // The two target vectors are orthogonal, so this only happens when both rounded to
            // tiny collinear directions; nudge the along vector to the nearest independent one.
            let mut best = (p, q);
            let mut best_score = f64::INFINITY;
            for dp in -1i64..=1 {
                for dq in -1i64..=1 {
                    let (np, nq) = (p + dp, q + dq);
                    let d = m * nq - n * np;
                    if d == 0 {
                        continue;
                    }
                    let score = f64::from((dp * dp + dq * dq) as u32);
                    if score < best_score {
                        best_score = score;
                        best = (np, nq);
                    }
                }
            }
            p = best.0;
            q = best.1;
            determinant = m * q - n * p;
        }
        if determinant == 0 {
            // Last resort: an axis-aligned board grid, which is always independent.
            p = 1;
            q = 0;
            determinant = -n;
        }
        let (d1, ca, cb) = extended_gcd(m.abs(), n.abs());
        let d1 = d1.max(1);
        // a*m + b*n = d1 for the signed Bezout coefficients.
        let a = if m < 0 { -ca } else { ca };
        let b = if n < 0 { -cb } else { cb };
        let c1 = a * p + b * q;
        let c2 = determinant / d1;
        let c2 = if c2 == 0 { 1 } else { c2 };
        let row_period = if m == 0 && n == 0 { 1 } else { gcd_i64(m.abs(), n.abs()).max(1) };
        let grad_a = ((m as f64 / tile_width_mm).powi(2) + (n as f64 / tile_height_mm).powi(2)).sqrt();
        let grad_b = ((p as f64 / tile_width_mm).powi(2) + (q as f64 / tile_height_mm).powi(2)).sqrt();
        let (seam_mm, contrast, tone_range, family_salt) = match family {
            TextureFamily::Parquet => (1.2, 0.62, 0.20, 0x5041_5251),
            _ => (0.8, 0.44, 0.14, 0x4c41_4d49),
        };
        Self {
            m,
            n,
            p,
            q,
            d1,
            c1,
            c2,
            row_period,
            inv_width_mm: grad_a.max(1.0e-9),
            inv_length_mm: grad_b.max(1.0e-9),
            seam_mm,
            contrast,
            tone_range,
            family_salt,
        }
    }

    fn canonical(&self, row: i64, column: i64) -> (i64, i64) {
        let modulus = self.c2.abs().max(1);
        let mut r = row;
        let mut c = column;
        // Reduce row modulo d1, shifting the column by the coupled basis vector.
        let k = r.div_euclid(self.d1);
        r -= k * self.d1;
        c -= k * self.c1;
        // Reduce column modulo the pure-column basis vector.
        c = c.rem_euclid(modulus);
        (r, c)
    }

    /// Samples the board at sheet coordinates `(u, v)` in `0..1`: the canonical key, the within-board
    /// coordinates and the distance to the nearest seam in millimetres.
    fn sample(&self, u: f64, v: f64, seed: u64) -> BoardSample {
        let a = self.m as f64 * u + self.n as f64 * v;
        let row = a.floor() as i64;
        let across = a - row as f64;
        let row_offset = hash01(seed ^ 0xabcdef, row.rem_euclid(self.row_period), 0x55);
        let b = self.p as f64 * u + self.q as f64 * v + row_offset;
        let column = b.floor() as i64;
        let along = b - column as f64;
        let key = self.canonical(row, column);
        let across_mm = across.min(1.0 - across) / self.inv_width_mm;
        let along_mm = along.min(1.0 - along) / self.inv_length_mm;
        let seam_mm = across_mm.min(along_mm);
        let board_seed = splitmix64(
            seed ^ self.family_salt
                ^ (key.0 as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (key.1 as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9),
        );
        BoardSample { key, across, along, seam_mm, seed: board_seed }
    }
}

fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.abs()
}

fn board_colour(layout: &BoardLayout, sample: &BoardSample, palette: &[[f64; 3]], repeat: u32) -> [f64; 3] {
    let grain_cells = f64::from(repeat.max(1)) * 2.0;
    let board_seed = sample.seed;
    let g1 = value_noise(sample.across * 5.0 * grain_cells, sample.along * 1.2, board_seed);
    let g2 = value_noise(sample.across * 22.0 * grain_cells, sample.along * 3.0, board_seed ^ 0x77);
    let g3 = value_noise(sample.across * 3.0, sample.along * 6.0, board_seed ^ 0x99);
    let grain = 0.55 * g1 + 0.30 * g2 + 0.15 * g3;
    let tone = (hash01(board_seed ^ 0x1234, 1, 2) - 0.5) * layout.tone_range;
    let t = clip01(0.5 + tone + (grain - 0.5) * layout.contrast);
    let colour = palette_at(palette, t);
    let seam = 1.0 - smoothstep(0.0, layout.seam_mm, sample.seam_mm);
    let shade = 1.0 - 0.42 * seam;
    [clip01(colour[0] * shade), clip01(colour[1] * shade), clip01(colour[2] * shade)]
}

fn knots_full_sheet(base: &[BaseKnot], repeat: u32) -> Vec<KnotInfo> {
    let repeat = repeat.max(1);
    let mut knots = Vec::with_capacity(base.len() * (repeat * repeat) as usize);
    for ry in 0..repeat {
        for rx in 0..repeat {
            for knot in base {
                knots.push(KnotInfo {
                    u: (f64::from(rx) + knot.u) / f64::from(repeat),
                    v: (f64::from(ry) + knot.v) / f64::from(repeat),
                    radius_mm: knot.radius_mm,
                });
            }
        }
    }
    knots
}

/// Generates one decor sheet from `settings`, or refuses a hostile value by name.
pub fn generate(settings: &TextureSettings) -> Result<GeneratedTexture, TextureError> {
    validate(settings)?;
    let palette = resolved_palette(settings);
    let width = settings.width;
    let height = settings.height;
    let repeat = settings.repeat.max(1);
    let repeat_f = f64::from(repeat);
    let seed = settings.seed;
    let tile_width_mm = settings.tile_width.micrometres() as f64 / 1000.0;
    let tile_height_mm = settings.tile_height.micrometres() as f64 / 1000.0;
    let cell_w_mm = tile_width_mm / repeat_f;
    let cell_h_mm = tile_height_mm / repeat_f;
    let base_knots = if settings.family == TextureFamily::Wood { wood_base_knots(settings, seed) } else { Vec::new() };
    let layout = match settings.family {
        TextureFamily::Parquet | TextureFamily::Laminate => Some(BoardLayout::new(settings, settings.family)),
        _ => None,
    };
    let mut boards_seen: HashSet<(i64, i64)> = HashSet::new();
    let mut rgba = Vec::with_capacity((width as usize).saturating_mul(height as usize).saturating_mul(4));
    for y in 0..height {
        let y_norm = (f64::from(y) + 0.5) / f64::from(height);
        for x in 0..width {
            let x_norm = (f64::from(x) + 0.5) / f64::from(width);
            let colour = match settings.family {
                TextureFamily::Wood => {
                    let u = frac(x_norm * repeat_f);
                    let v = frac(y_norm * repeat_f);
                    wood_colour(u, v, &palette, &base_knots, seed, cell_w_mm, cell_h_mm)
                }
                TextureFamily::Marble => {
                    let u = frac(x_norm * repeat_f);
                    let v = frac(y_norm * repeat_f);
                    marble_colour(u, v, &palette, seed)
                }
                TextureFamily::Fruit => {
                    let u = frac(x_norm * repeat_f);
                    let v = frac(y_norm * repeat_f);
                    fruit_colour(u, v, &palette, seed)
                }
                TextureFamily::Ceramic => ceramic_colour(x_norm, y_norm, settings, &palette, seed),
                TextureFamily::Parquet | TextureFamily::Laminate => {
                    if let Some(layout) = layout.as_ref() {
                        let sample = layout.sample(x_norm, y_norm, seed);
                        boards_seen.insert(sample.key);
                        board_colour(layout, &sample, &palette, repeat)
                    } else {
                        palette[0]
                    }
                }
            };
            rgba_of(colour, &mut rgba);
        }
    }
    let picture = Picture::from_rgba8(width, height, rgba)?;
    let knots = knots_full_sheet(&base_knots, repeat);
    let mut boards: Vec<BoardInfo> = boards_seen
        .into_iter()
        .map(|(row, column)| BoardInfo {
            row,
            column,
            seed: splitmix64(
                seed ^ 0x5041_5242
                    ^ (row as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
                    ^ (column as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9),
            ),
        })
        .collect();
    boards.sort_by_key(|board| (board.row, board.column));
    Ok(GeneratedTexture { picture, knots, boards })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn settings(family: TextureFamily) -> TextureSettings {
        let mut settings = TextureSettings::of_family(family);
        settings.width = 64;
        settings.height = 64;
        settings.tile_width = Length::from_millimetres(600).expect("a length");
        settings.tile_height = Length::from_millimetres(600).expect("a length");
        settings.seed = 7;
        settings
    }

    fn flatness(picture: &Picture) -> f64 {
        let bytes = picture.rgba8();
        let mut sum = 0.0;
        let mut count = 0.0;
        for pixel in bytes.as_chunks::<4>().0 {
            sum += f64::from(pixel[0]) + f64::from(pixel[1]) + f64::from(pixel[2]);
            count += 3.0;
        }
        let mean = sum / count;
        let mut variance = 0.0;
        for pixel in bytes.as_chunks::<4>().0 {
            for value in &pixel[..3] {
                let d = f64::from(*value) - mean;
                variance += d * d;
            }
        }
        (variance / count).sqrt()
    }

    fn seam_max_ratio(picture: &Picture) -> (f64, f64) {
        let (w, h) = (picture.width(), picture.height());
        let mut seam_sum = 0.0;
        let mut seam_n = 0.0;
        let mut seam_max: f64 = 0.0;
        for y in 0..h {
            let a = picture.texel(0, y).expect("texel");
            let b = picture.texel(w - 1, y).expect("texel");
            let mut diff = 0.0;
            for c in 0..3 {
                diff += (f64::from(a[c]) - f64::from(b[c])).abs();
            }
            seam_sum += diff;
            seam_n += 1.0;
            seam_max = seam_max.max(diff);
        }
        for x in 0..w {
            let a = picture.texel(x, 0).expect("texel");
            let b = picture.texel(x, h - 1).expect("texel");
            let mut diff = 0.0;
            for c in 0..3 {
                diff += (f64::from(a[c]) - f64::from(b[c])).abs();
            }
            seam_sum += diff;
            seam_n += 1.0;
            seam_max = seam_max.max(diff);
        }
        let mut interior_sum = 0.0;
        let mut interior_n = 0.0;
        let mut interior_max: f64 = 0.0;
        for y in 0..h {
            for x in 0..w {
                let a = picture.texel(x, y).expect("texel");
                let b = picture.texel((x + 1) % w, y).expect("texel");
                let mut diff = 0.0;
                for c in 0..3 {
                    diff += (f64::from(a[c]) - f64::from(b[c])).abs();
                }
                interior_sum += diff;
                interior_n += 1.0;
                interior_max = interior_max.max(diff);
            }
        }
        ((seam_sum / seam_n) / (interior_sum / interior_n).max(1.0e-9), seam_max / interior_max.max(1.0e-9))
    }

    #[test]
    fn every_family_generates_the_requested_size_is_not_flat_and_wraps_without_a_seam() {
        for family in TextureFamily::ALL {
            let settings = settings(family);
            let generated = generate(&settings).expect("the family generates");
            let picture = generated.picture();
            assert_eq!((picture.width(), picture.height()), (64, 64), "{family:?}");
            assert!(flatness(picture) > 2.0, "{family:?} is not flat: {}", flatness(picture));
            let (_, max_ratio) = seam_max_ratio(picture);
            assert!(max_ratio < 1.2, "{family:?} wraps without a seam: {max_ratio}");
        }
    }

    #[test]
    fn wood_knots_follow_the_requested_count_scatter_size_and_internal_scale() {
        let mut settings = settings(TextureFamily::Wood);
        settings.width = 64;
        settings.height = 64;
        settings.repeat = 2;
        settings.knot_frequency = 3;
        settings.knot_scatter = 0.0;
        settings.knot_size = Length::from_millimetres(60).expect("a size");
        let generated = generate(&settings).expect("wood generates");
        assert_eq!(generated.knots().len(), 3 * 4, "three knots in each of four repeat cells");
        for knot in generated.knots() {
            assert!((0.0..=1.0).contains(&knot.u) && (0.0..=1.0).contains(&knot.v));
            assert!((24.0..=36.0).contains(&knot.radius_mm), "radius {} stays in the size range", knot.radius_mm);
        }

        // Scatter 0 places knots on the regular grid; scatter 1 moves them off it.
        settings.repeat = 1;
        settings.knot_scatter = 1.0;
        let scattered = generate(&settings).expect("scattered wood generates");
        assert_ne!(generated.knots()[..3], scattered.knots()[..3], "scatter moves the knots");

        // The sheet repeats at the internal scale (half the sheet) and not at half of that.
        let picture = generated.picture();
        let (w, h) = (picture.width(), picture.height());
        let half_x = w / 2;
        let half_y = h / 2;
        for y in 0..h {
            for x in 0..w {
                let a = picture.texel(x, y).expect("texel");
                let b = picture.texel((x + half_x) % w, y).expect("texel");
                assert_eq!(a, b, "the repeat cell matches horizontally");
                let c = picture.texel(x, (y + half_y) % h).expect("texel");
                assert_eq!(a, c, "the repeat cell matches vertically");
            }
        }
        let mut differs = 0;
        for y in 0..h {
            for x in 0..w {
                if picture.texel(x, y) != picture.texel((x + w / 4) % w, y) {
                    differs += 1;
                }
            }
        }
        assert!(differs > w * h / 4, "no smaller repeat at a quarter sheet: {differs} pixels differ");
    }

    #[test]
    fn parquet_and_laminate_boards_each_have_their_own_seed_and_never_repeat() {
        for family in [TextureFamily::Parquet, TextureFamily::Laminate] {
            let mut settings = settings(family);
            settings.plank_angle = Degrees::from_millidegrees(30_000);
            settings.plank_width = Length::from_millimetres(120).expect("a width");
            settings.plank_length = Length::from_millimetres(600).expect("a length");
            let generated = generate(&settings).expect("boards generate");
            assert!(generated.boards().len() >= 4, "{family:?} lays several boards: {}", generated.boards().len());
            let mut seeds = HashSet::new();
            let mut keys = HashSet::new();
            for board in generated.boards() {
                assert!(seeds.insert(board.seed), "{family:?} board seed is unique");
                assert!(keys.insert((board.row, board.column)), "{family:?} board key is unique");
            }
            let (_, ratio) = seam_max_ratio(generated.picture());
            assert!(ratio < 1.2, "{family:?} at 30 degrees wraps without a seam: {ratio}");
        }
    }

    #[test]
    fn a_hostile_parameter_is_refused_by_name_and_nothing_generates() {
        let base = settings(TextureFamily::Marble);
        for (name, mutate) in [
            ("width", Box::new(|s: &mut TextureSettings| s.width = 8) as Box<dyn Fn(&mut TextureSettings)>),
            ("height", Box::new(|s: &mut TextureSettings| s.height = MAX_TEXTURE_SIDE + 1)),
            (
                "tile_width",
                Box::new(|s: &mut TextureSettings| s.tile_width = Length::from_millimetres(1).expect("a length")),
            ),
            ("repeat", Box::new(|s: &mut TextureSettings| s.repeat = 0)),
            ("knot_frequency", Box::new(|s: &mut TextureSettings| s.knot_frequency = MAX_KNOT_FREQUENCY + 1)),
            ("knot_scatter", Box::new(|s: &mut TextureSettings| s.knot_scatter = 1.5)),
            (
                "knot_size",
                Box::new(|s: &mut TextureSettings| s.knot_size = Length::from_millimetres(1).expect("a length")),
            ),
            ("plank_angle", Box::new(|s: &mut TextureSettings| s.plank_angle = Degrees::from_millidegrees(360_000))),
            (
                "plank_width",
                Box::new(|s: &mut TextureSettings| s.plank_width = Length::from_millimetres(2).expect("a length")),
            ),
            (
                "plank_length",
                Box::new(|s: &mut TextureSettings| s.plank_length = Length::from_millimetres(10).expect("a length")),
            ),
            ("grout", Box::new(|s: &mut TextureSettings| s.grout = Length::from_micrometres(200))),
        ] {
            let mut broken = base.clone();
            mutate(&mut broken);
            let error = match generate(&broken) {
                Ok(_) => panic!("{name}: the hostile value was accepted"),
                Err(error) => error,
            };
            assert!(error.to_string().contains(name), "{name}: {error}");
        }
        let mut palette = base.clone();
        palette.palette = Some(vec![[0.5, 0.5, 0.5]]);
        let error = generate(&palette).expect_err("one palette colour is refused");
        assert!(error.to_string().contains("palette"), "{error}");
        palette.palette = Some(vec![[0.5, 0.5, 0.5], [1.4, 0.2, 0.1]]);
        let error = generate(&palette).expect_err("a channel past one is refused");
        assert!(error.to_string().contains("palette") && error.to_string().contains("1.4"), "{error}");
    }
}
