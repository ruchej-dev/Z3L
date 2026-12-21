//! The decor a surface is faced with: the board's picture, the size it covers and the way it runs.
//!
//! One value for both consumers. A viewport uploads the image as a texture and multiplies it into the
//! fragment's colour; the final render carries the same image into the tracer and does the same
//! arithmetic in its own shader. A material the viewport and the render disagree about is two
//! materials, and a shop that chooses a decor would see the two disagree.
//!
//! The picture is sRGB-encoded eight-bit RGBA, row-major from the top, one texel per four bytes: it is
//! what a PNG carries and what a decor scan is. The shader turns it into linear light where it samples
//! it, so the value never holds a second colour space that a reader could mistake for the first.
//!
//! The size is the board's, not the image's: a decor is a scan of a sample, and `covers` says how many
//! millimetres of board one image width spans. Texels are square, so the height follows from the
//! image's own aspect — an anisotropic decor would shear every grain it drew.
//!
//! Refuses: an image with no texel, a side of zero, a side past [`MAX_DECOR_SIDE`] (a hostile record
//! must not become an allocation), and a size that covers no board at all.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use geom::{DVec2, DVec3};
use units::{Degrees, Length};

use crate::{EmbossMap, EmissionMask};

/// The longest side one decor may have, and therefore the most texels it may hold.
///
/// A decor is a picture of a board sample: 4096 texels a side covers a 1.2 m sample at 0.3 mm per
/// texel, finer than any shop scans, and the square is 64 MB of eight-bit RGBA. The cap is what a
/// frame refuses, not what a shop may not want.
pub const MAX_DECOR_SIDE: u32 = 4096;

/// Why a decor was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecorError {
    /// A side of zero, or an image with no texel at all.
    #[error("a decor image is {width} by {height}: every side must be at least one texel")]
    Empty {
        /// The width that was asked for.
        width: u32,
        /// The height that was asked for.
        height: u32,
    },
    /// A side past [`MAX_DECOR_SIDE`].
    #[error("a decor image is {width} by {height}: a side is longer than {MAX_DECOR_SIDE} texels")]
    TooWide {
        /// The width that was asked for.
        width: u32,
        /// The height that was asked for.
        height: u32,
    },
    /// A byte count that is not one texel per four bytes.
    #[error("a decor image of {width} by {height} carries {bytes} bytes instead of {texels} texels")]
    Length {
        /// The width that was asked for.
        width: u32,
        /// The height that was asked for.
        height: u32,
        /// How many texels the size multiplies out to.
        texels: u64,
        /// How many bytes arrived.
        bytes: usize,
    },
    /// A size that covers no board.
    #[error("a decor covers {covers:?}: it must cover more than nothing")]
    Covers {
        /// The length the record named.
        covers: Length,
    },
}

/// A stable name for one decor image, so a device cache uploads it once and not once per frame.
///
/// The number belongs to whoever built the frame — the shell, for a material that names a file — and
/// two frames that name the same decor file with one number are describing the same texture. It is
/// never derived from a pointer: a cache keyed by address would re-upload a decor every time a frame
/// was rebuilt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DecorId(u64);

impl DecorId {
    /// The decor `value`, or `None` for zero, which no decor is.
    pub const fn new(value: u64) -> Option<Self> {
        if value == 0 { None } else { Some(Self(value)) }
    }

    /// The number itself.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for DecorId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "decor {}", self.0)
    }
}

/// How a decor picture is projected onto a surface: onto its own `XY` plane or along the dominant
/// axis of the face normal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DecorProjection {
    /// Project flat onto the surface's local `XY` plane.
    #[default]
    Planar,
    /// Project along the dominant axis of the face normal, so every face of a solid reads the picture.
    Box,
}

/// Which axis of a decor picture the board's fibre runs along (U185).
///
/// A portrait scan has its grain along the picture's height (`V`) while a square or landscape scan
/// has it along its width (`U`). The direction names the panel axis the fibre lies along, and this
/// value says which picture axis that fibre is. A record written before the field carries `Width`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FibreAxis {
    /// The fibre runs along the picture's width, its `U` axis.
    #[default]
    Width,
    /// The fibre runs along the picture's height, its `V` axis.
    Height,
}

impl FibreAxis {
    /// The rotation the fibre axis adds to a direction angle, in radians: zero for a width fibre and
    /// a negative quarter turn for a height fibre, so a direction at `0°` places the fibre along `+X`.
    pub const fn base_radians(self) -> f64 {
        match self {
            Self::Width => 0.0,
            Self::Height => -std::f64::consts::FRAC_PI_2,
        }
    }
}

/// How a decor picture is oriented on a surface: along its length, along its width, or at an angle
/// measured anticlockwise from the length (U183).
///
/// `0°` is along the surface's local `+X` (a panel's length), `90°` along its local `+Y` (its
/// width), and an angle is accepted from `0°` up to, and not including, `360°`. The direction
/// replaces the quarter-turn rotation as one rotation; the quarter-turn mapping stays the default
/// when neither the node nor its record names a direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecorDirection {
    /// The picture's grain runs along the surface's length, local `+X`.
    AlongLength,
    /// The picture's grain runs along the surface's width, local `+Y`.
    AlongWidth,
    /// The picture's grain runs at this angle anticlockwise from the length, in `0..360°`.
    Angle(Degrees),
}

impl DecorDirection {
    /// The rotation the direction names, in radians anticlockwise from local `+X`.
    pub fn radians(self) -> f64 {
        match self {
            Self::AlongLength => 0.0,
            Self::AlongWidth => std::f64::consts::FRAC_PI_2,
            Self::Angle(degrees) => degrees.radians_f64(),
        }
    }
}

/// Quarter turns the picture is turned by around the surface's normal, `0..=3`.
///
/// A decor has a grain, and a piece of board is cut along it or across it. The document does not store
/// a grain direction yet (`PROJECT.md`, "Grain"), so the turn arrives with the material and the shell
/// decides what a record says; a tracer never reads a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Turns(u8);

impl Turns {
    /// The picture as its own file has it: its width runs along the surface's local `+X`.
    pub const ALONG: Self = Self(0);
    /// A quarter turn: the picture's width — its grain — runs along the surface's local `+Y`.
    pub const ACROSS: Self = Self(1);

    /// `turns` quarter turns, counted modulo four, so a hostile count is a repaired decor and never a
    /// refused frame.
    pub const fn new(turns: u8) -> Self {
        Self(turns % 4)
    }

    /// How many quarter turns.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl Default for Turns {
    fn default() -> Self {
        Self::ALONG
    }
}

/// Where a drawable puts its picture on itself: a scale, an offset and a quarter turn (Y15).
///
/// The document's own mapping, stated in the terms this crate works in. A material's record says how
/// much board its picture covers and how its grain runs, and every board cut from that record
/// inherits both; this value overrides them for one drawable — the door's grain along its height
/// while the shelf's runs along its width, a small part at a finer scale than a large one.
///
/// The picture stays one texture whatever the mapping says: these three numbers change the
/// coordinate a vertex carries, never the texels the device holds. A quiet node carries no mapping
/// at all and draws exactly the record's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecorMapping {
    scale: Length,
    offset: [Length; 2],
    turns: Turns,
}

impl DecorMapping {
    /// The mapping that spans `scale` of board per picture width, shifts the picture by `offset`
    /// along the drawable's own `X` and `Y`, and turns it by `turns` beyond the record's own.
    pub const fn new(scale: Length, offset: [Length; 2], turns: Turns) -> Self {
        Self { scale, offset, turns }
    }

    /// How much board one picture width spans.
    pub const fn scale(self) -> Length {
        self.scale
    }

    /// The shift of the picture along the drawable's own `X` and `Y`, in millimetres of board.
    pub const fn offset(self) -> [Length; 2] {
        self.offset
    }

    /// The quarter turns this mapping adds to the record's own.
    pub const fn turns(self) -> Turns {
        self.turns
    }
}

/// A drawable's picture with the node's own placement of it, as a vertex builder reads them.
///
/// The two travel together because one without the other is a coordinate that two frames would
/// compute differently: the viewport bakes it into a vertex and the tracer writes it onto a face, and
/// both call [`Faced::uv`].
#[derive(Clone, Copy, Debug)]
pub struct Faced<'a> {
    decor: &'a Decor,
    mapping: Option<DecorMapping>,
    direction: Option<DecorDirection>,
}

impl<'a> Faced<'a> {
    /// The picture `decor`, placed by `mapping` or by the record's own numbers.
    pub const fn new(decor: &'a Decor, mapping: Option<DecorMapping>) -> Self {
        Self { decor, mapping, direction: None }
    }

    /// The same faced picture with the node's own texture direction, overriding the record's.
    pub const fn with_direction(mut self, direction: Option<DecorDirection>) -> Self {
        self.direction = direction;
        self
    }

    /// The node's own texture direction, or `None` for the record's default.
    pub const fn direction(&self) -> Option<DecorDirection> {
        self.direction
    }

    /// The picture itself, which is what a device uploads once per id.
    pub const fn decor(&self) -> &'a Decor {
        self.decor
    }

    /// The node's placement, or `None` for the record's own numbers.
    pub const fn mapping(&self) -> Option<DecorMapping> {
        self.mapping
    }

    /// The texture coordinate of `local`, a point in the drawable's own frame in millimetres.
    pub fn uv(&self, local: DVec2) -> [f32; 2] {
        self.decor.uv_with(local, self.mapping, self.direction)
    }

    /// The texture coordinate of a local point with its face normal, for a box projection.
    pub fn uv3(&self, local: DVec3, normal: DVec3) -> [f32; 2] {
        self.decor.uv3_with(local, normal, self.mapping, self.direction)
    }
}

/// The texels of one decor image, eight-bit sRGB RGBA, row-major from the top.
#[derive(Clone, Debug)]
pub struct DecorImage {
    width: u32,
    height: u32,
    texels: Vec<[u8; 4]>,
}

impl DecorImage {
    /// The image of `width` by `height` texels, one entry per texel.
    ///
    /// The count is checked before the buffer is believed, so a size that does not multiply out is a
    /// refusal naming both numbers rather than a shifted picture.
    pub fn new(width: u32, height: u32, texels: Vec<[u8; 4]>) -> Result<Self, DecorError> {
        if width == 0 || height == 0 {
            return Err(DecorError::Empty { width, height });
        }
        if width > MAX_DECOR_SIDE || height > MAX_DECOR_SIDE {
            return Err(DecorError::TooWide { width, height });
        }
        let expected = u64::from(width) * u64::from(height);
        if usize::try_from(expected) != Ok(texels.len()) {
            return Err(DecorError::Length { width, height, texels: expected, bytes: texels.len() });
        }
        Ok(Self { width, height, texels })
    }

    /// An image read from the bytes a PNG decodes to: eight-bit RGBA, row-major from the top.
    pub fn from_rgba8(width: u32, height: u32, bytes: &[u8]) -> Result<Self, DecorError> {
        let expected = u64::from(width) * u64::from(height);
        if usize::try_from(expected.saturating_mul(4)).ok() != Some(bytes.len()) {
            return Err(DecorError::Length { width, height, texels: expected, bytes: bytes.len() });
        }
        let (rows, _) = bytes.as_chunks::<4>();
        let texels = rows.to_vec();
        Self::new(width, height, texels)
    }

    /// The image's width in texels.
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The image's height in texels.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Every texel, row-major from the top.
    pub fn texels(&self) -> &[[u8; 4]] {
        &self.texels
    }

    /// The texel at `x`, `y`, or `None` outside the image.
    pub fn texel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = usize::try_from(u64::from(y) * u64::from(self.width) + u64::from(x)).ok()?;
        self.texels.get(index).copied()
    }
}

/// One decor: the picture, the board it covers and the way its grain runs.
///
/// Two decors are the same decor when they are the same record — the id, the size and the turns — and
/// not when their bytes match: a frame asks whether it changed, and comparing a megabyte of texels to
/// answer that would be the frame's cost instead of the decor's.
#[derive(Clone, Debug)]
pub struct Decor {
    id: DecorId,
    image: std::sync::Arc<DecorImage>,
    width: Length,
    height: Length,
    offset: [Length; 2],
    turns: Turns,
    projection: DecorProjection,
    /// The record's default texture direction, when it names one (U183).
    direction: Option<DecorDirection>,
    /// Which axis of the picture the board's fibre runs along (U185).
    fibre: FibreAxis,
}

impl Decor {
    /// The decor `id` of `image`, repeating every `covers` millimetres across, with its height
    /// following the image's own aspect, turned by `turns`.
    pub fn new(
        id: DecorId,
        image: std::sync::Arc<DecorImage>,
        covers: Length,
        turns: Turns,
    ) -> Result<Self, DecorError> {
        let aspect = f64::from(image.height()) / f64::from(image.width().max(1));
        let millimetres = covers.millimetres_f64() * aspect;
        let height = Length::from_micrometres((millimetres * 1_000.0).round() as i64);
        Self::sized(id, image, covers, height, [Length::ZERO; 2], turns, DecorProjection::Planar)
    }

    /// The decor `id` of `image` with its tile width and height, offset, turn and projection stated.
    #[allow(clippy::too_many_arguments)]
    pub fn sized(
        id: DecorId,
        image: std::sync::Arc<DecorImage>,
        width: Length,
        height: Length,
        offset: [Length; 2],
        turns: Turns,
        projection: DecorProjection,
    ) -> Result<Self, DecorError> {
        for size in [width, height] {
            if size.millimetres_f64() <= 0.0 {
                return Err(DecorError::Covers { covers: size });
            }
        }
        Ok(Self { id, image, width, height, offset, turns, projection, direction: None, fibre: FibreAxis::Width })
    }

    /// The decor's stable name.
    pub const fn id(&self) -> DecorId {
        self.id
    }

    /// The picture's texels.
    pub fn image(&self) -> &DecorImage {
        &self.image
    }

    /// How many millimetres of board one image width spans.
    pub const fn width(&self) -> Length {
        self.width
    }

    /// How many millimetres of board one image height spans.
    pub const fn height(&self) -> Length {
        self.height
    }

    /// The width of one image tile, kept as the older name for [`Self::width`].
    pub const fn covers(&self) -> Length {
        self.width
    }

    /// The shift of the picture along the surface's local X and Y, in millimetres of board.
    pub const fn offset(&self) -> [Length; 2] {
        self.offset
    }

    /// The quarter turns the picture is turned by.
    pub const fn turns(&self) -> Turns {
        self.turns
    }

    /// How the picture is projected onto a surface.
    pub const fn projection(&self) -> DecorProjection {
        self.projection
    }

    /// The default texture direction the record names, or `None` when the turns decide (U183).
    pub const fn direction(&self) -> Option<DecorDirection> {
        self.direction
    }

    /// The same decor with a default texture direction.
    pub const fn with_direction(mut self, direction: DecorDirection) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Which axis of the picture the board's fibre runs along.
    pub const fn fibre(&self) -> FibreAxis {
        self.fibre
    }

    /// The same decor with its fibre along `fibre`.
    pub const fn with_fibre(mut self, fibre: FibreAxis) -> Self {
        self.fibre = fibre;
        self
    }

    /// The local direction the board's fibre runs on a face with `local_normal`, in the drawable's
    /// own frame (Y34).
    ///
    /// It is the gradient of the coordinate the picture's fibre follows under the same direction,
    /// fibre-axis and projection rules as [`Self::uv3_with`]: the grain runs along the local
    /// direction a `0°` direction names (`local +X` for a panel face) and turns by the direction
    /// angle or the record's quarter turns. The result is not yet projected onto the face plane.
    pub fn grain_axis(
        &self,
        local_normal: DVec3,
        mapping: Option<DecorMapping>,
        direction: Option<DecorDirection>,
    ) -> DVec3 {
        let turns = match mapping {
            Some(mapping) => Turns::new(self.turns.get().wrapping_add(mapping.turns.get())),
            None => self.turns,
        };
        let theta = match direction.or(self.direction) {
            Some(direction) => direction.radians(),
            None => f64::from(turns.get()) * std::f64::consts::FRAC_PI_2,
        };
        grain_axis_of(local_normal, self.projection, theta)
    }

    /// The texture coordinate of `local`, a point in the drawable's own frame in millimetres.
    ///
    /// The picture is projected flat onto the drawable's own `XY` plane, which is the panel's frame
    /// (`ADR 0004`: the zero corner at the minimum, faces `A` and `B` at `z = thickness` and `z = 0`).
    /// The record's width spans the image's width and its height spans the image's height, so a
    /// square pixel scan keeps its proportions and a stretched tile is the person's own choice.
    ///
    /// With a `mapping`, the node's own scale replaces the record's width, its offset shifts the
    /// picture along the drawable's `X` and `Y`, and its turns are added to the record's. One
    /// projection, one division: a node that says nothing is the record's numbers and nothing else
    /// (Y15).
    ///
    /// A coordinate past the picture is not clamped: the renderer's sampler repeats the image, which
    /// is what a board's decor does — a sample is a window onto a repeating print.
    pub fn uv(&self, local: DVec2, mapping: Option<DecorMapping>) -> [f32; 2] {
        self.uv_with(local, mapping, None)
    }

    /// The texture coordinate of `local` with the node's own direction overriding the record's.
    pub fn uv_with(&self, local: DVec2, mapping: Option<DecorMapping>, direction: Option<DecorDirection>) -> [f32; 2] {
        self.uv3_with(DVec3::new(local.x, local.y, 0.0), DVec3::Z, mapping, direction)
    }

    /// The texture coordinate of `local` with the face's normal, choosing the projection the record
    /// names: planar `XY` or box along the dominant normal axis.
    pub fn uv3(&self, local: DVec3, normal: DVec3, mapping: Option<DecorMapping>) -> [f32; 2] {
        self.uv3_with(local, normal, mapping, None)
    }

    /// The texture coordinate of `local` with the face's normal and the node's own direction
    /// overriding the record's (U183).
    ///
    /// The coordinate is the local projection less the node's offset, rotated by the node's
    /// direction when it names one, else by the record's direction when it names one, else by the
    /// quarter turns; then divided by the tile width and height. One rotation, one division.
    pub fn uv3_with(
        &self,
        local: DVec3,
        normal: DVec3,
        mapping: Option<DecorMapping>,
        direction: Option<DecorDirection>,
    ) -> [f32; 2] {
        let (width, height, offset, turns) = match mapping {
            Some(mapping) => {
                let width = mapping.scale;
                let ratio = self.height.millimetres_f64() / self.width.millimetres_f64().max(1.0e-9);
                let height = Length::from_micrometres((width.millimetres_f64() * ratio * 1_000.0).round() as i64);
                (width, height, mapping.offset, Turns::new(self.turns.get().wrapping_add(mapping.turns.get())))
            }
            None => (self.width, self.height, self.offset, self.turns),
        };
        let across = width.millimetres_f64();
        let down = height.millimetres_f64();
        if across <= 0.0 || down <= 0.0 {
            return [0.0, 0.0];
        }
        let (u, v) = match self.projection {
            DecorProjection::Planar => planar_axes(local, normal),
            DecorProjection::Box => {
                let n = if normal.is_finite() { normal } else { DVec3::Z };
                let absolute = DVec3::new(n.x.abs(), n.y.abs(), n.z.abs());
                if absolute.x >= absolute.y && absolute.x >= absolute.z {
                    (local.y, local.z)
                } else if absolute.y >= absolute.x && absolute.y >= absolute.z {
                    (local.x, local.z)
                } else {
                    (local.x, local.y)
                }
            }
        };
        let x = u - offset[0].millimetres_f64();
        let y = v - offset[1].millimetres_f64();
        // The fibre axis turns the picture's own frame by a quarter turn when the grain is along `V`,
        // so a direction of `0°` always puts the fibre along the panel's local `+X`. Without a
        // direction the record's quarter turns still rotate the picture as they always did.
        let (x, y) = match direction.or(self.direction) {
            Some(direction) => match (self.fibre, direction) {
                (FibreAxis::Width, DecorDirection::AlongLength) => (x, y),
                (FibreAxis::Width, DecorDirection::AlongWidth) => (y, -x),
                (FibreAxis::Height, DecorDirection::AlongLength) => (-y, x),
                (FibreAxis::Height, DecorDirection::AlongWidth) => (x, y),
                (FibreAxis::Width, DecorDirection::Angle(degrees)) => rotate(x, y, degrees.radians_f64()),
                (FibreAxis::Height, DecorDirection::Angle(degrees)) => {
                    rotate(x, y, degrees.radians_f64() - std::f64::consts::FRAC_PI_2)
                }
            },
            None => {
                let (x, y) = match turns.get() {
                    1 => (y, -x),
                    2 => (-x, -y),
                    3 => (-y, x),
                    _ => (x, y),
                };
                match self.fibre {
                    FibreAxis::Width => (x, y),
                    FibreAxis::Height => (-y, x),
                }
            }
        };
        [(x / across) as f32, (y / down) as f32]
    }
}

impl NormalMap {
    /// The local direction the map's grain runs on a face with `local_normal` (Y34).
    ///
    /// A normal map has a direction and projection of its own; its fibre is the picture's width,
    /// matching the default a decor without a fibre axis carries.
    pub fn grain_axis(&self, local_normal: DVec3) -> DVec3 {
        grain_axis_of(local_normal, self.projection, self.direction.radians())
    }
}

/// The local gradient of the grain coordinate on a face with `local_normal` for `projection` and
/// grain angle `theta` in radians anticlockwise from local `+X`.
fn grain_axis_of(local_normal: DVec3, projection: DecorProjection, theta: f64) -> DVec3 {
    let (gu, gv) = (theta.cos(), theta.sin());
    let n = if local_normal.is_finite() && local_normal.length() > 1.0e-9 { local_normal } else { DVec3::Z };
    let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
    match projection {
        DecorProjection::Planar => {
            if az >= ax && az >= ay {
                DVec3::new(gu, gv, 0.0)
            } else {
                let horizontal = ax + ay;
                if horizontal <= 1.0e-9 {
                    DVec3::new(gu, 0.0, gv)
                } else {
                    DVec3::new(gu * ay / horizontal, gu * ax / horizontal, gv)
                }
            }
        }
        DecorProjection::Box => {
            if ax >= ay && ax >= az {
                DVec3::new(0.0, gu, gv)
            } else if ay >= ax && ay >= az {
                DVec3::new(gu, 0.0, gv)
            } else {
                DVec3::new(gu, gv, 0.0)
            }
        }
    }
}

/// The tile size of an emission mask on a surface that is not faced with a decor: one picture
/// width spans one metre of the surface (Y18).
pub const MASK_TILE_MM: f64 = 1000.0;

/// The coordinate of `local` in the surface's own frame, one tile covering `tile_mm` millimetres.
///
/// This is the planar projection a bare embossed face reads: the generated map covers its tile's
/// millimetres of surface, so a tile of 240 mm divides the surface's own axes by 240.
pub fn tile_uv(local: DVec3, normal: DVec3, tile_mm: f64) -> [f32; 2] {
    let tile = if tile_mm.is_finite() && tile_mm > 1.0e-6 { tile_mm } else { 1.0 };
    let (u, v) = planar_axes(local, normal);
    [(u / tile) as f32, (v / tile) as f32]
}

/// The coordinate of `local` in the surface's own frame, one board of `length_mm` by `width_mm`
/// covering the whole map once.
pub fn board_uv(local: DVec3, normal: DVec3, length_mm: f64, width_mm: f64) -> [f32; 2] {
    let across = if length_mm.is_finite() && length_mm > 1.0e-6 { length_mm } else { 1.0 };
    let down = if width_mm.is_finite() && width_mm > 1.0e-6 { width_mm } else { 1.0 };
    let (u, v) = planar_axes(local, normal);
    // The board is centred on the surface origin: a panel's zero corner reads the middle of the
    // board, and a centred object or preview board never crosses the wrap seam.
    [(u / across + 0.5) as f32, (v / down + 0.5) as f32]
}

/// The mask coordinate of `local` in the surface's own frame, in tiles of [`MASK_TILE_MM`].
///
/// An emitting face reads its mask at the decor coordinate when it is also faced with a decor; a
/// bare light panel has no decor, so this is the planar projection of its own frame, one image per
/// metre, which is the coordinate a material with a mask and no decor uses.
pub fn mask_uv(local: DVec3, normal: DVec3) -> [f32; 2] {
    let (u, v) = planar_axes(local, normal);
    [(u / MASK_TILE_MM) as f32, (v / MASK_TILE_MM) as f32]
}

/// The picture coordinate `(x, y)` turned by `angle` radians anticlockwise around the surface normal.
fn rotate(x: f64, y: f64, angle: f64) -> (f64, f64) {
    let (sin, cos) = angle.sin_cos();
    (x * cos + y * sin, -x * sin + y * cos)
}

/// The two local coordinates a planar decor reads on a face.
///
/// On a panel's broad faces the face normal is `Z` and the board reads as its own `XY`; on a side
/// face — a worktop edge or a rounded-over end — the picture runs along the edge's length and
/// across the thickness, not as a single smeared line of the top picture. The dominant horizontal
/// normal chooses which horizontal coordinate runs along the edge, and the vertical normal keeps
/// the broad face's own `XY` plane.
fn planar_axes(local: DVec3, normal: DVec3) -> (f64, f64) {
    let n = if normal.is_finite() && normal.length() > 1.0e-9 { normal } else { DVec3::Z };
    let (ax, ay, az) = (n.x.abs(), n.y.abs(), n.z.abs());
    if az >= ax && az >= ay {
        return (local.x, local.y);
    }
    let horizontal = ax + ay;
    if horizontal <= 1.0e-9 {
        return (local.x, local.z);
    }
    // A side face reads the picture along its edge's own horizontal tangent and across the
    // thickness. Blending the two horizontal axes by the normal's own components keeps the
    // coordinate continuous around a curved plan edge, and lands on the old `x` or `y` on a face
    // square to the axis.
    let along = (local.x * ay + local.y * ax) / horizontal;
    (along, local.z)
}

impl PartialEq for Decor {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.width == other.width
            && self.height == other.height
            && self.offset == other.offset
            && self.turns == other.turns
            && self.projection == other.projection
            && self.direction == other.direction
            && self.fibre == other.fibre
    }
}

/// The picture and the board it covers, as the material library answers a decor.
///
/// The value is what a frame build hands [`Decors`] for one record: the texels already as one shared
/// image, the size the record names and the way its grain runs. It says nothing about where the
/// picture came from, so nothing here depends on the library's file format.
#[derive(Clone, Debug)]
pub struct Picture {
    image: Arc<DecorImage>,
    width: Length,
    height: Length,
    offset: [Length; 2],
    turns: Turns,
    projection: DecorProjection,
    direction: Option<DecorDirection>,
    fibre: FibreAxis,
}

impl Picture {
    /// The picture `image` repeating every `covers` millimetres across, its height following the
    /// image's aspect, turned by `turns`.
    pub fn new(image: Arc<DecorImage>, covers: Length, turns: Turns) -> Self {
        let aspect = f64::from(image.height()) / f64::from(image.width().max(1));
        let height = Length::from_micrometres((covers.millimetres_f64() * aspect * 1_000.0).round() as i64);
        Self::sized(image, covers, height, [Length::ZERO; 2], turns, DecorProjection::Planar)
    }

    /// The picture with its tile width and height, offset, turn and projection stated.
    pub fn sized(
        image: Arc<DecorImage>,
        width: Length,
        height: Length,
        offset: [Length; 2],
        turns: Turns,
        projection: DecorProjection,
    ) -> Self {
        Self { image, width, height, offset, turns, projection, direction: None, fibre: FibreAxis::Width }
    }

    /// The texels, shared with every drawable faced with this decor.
    pub fn image(&self) -> &Arc<DecorImage> {
        &self.image
    }

    /// How many millimetres of board one image width spans.
    pub const fn width(&self) -> Length {
        self.width
    }

    /// How many millimetres of board one image height spans.
    pub const fn height(&self) -> Length {
        self.height
    }

    /// How many millimetres of board one image width spans.
    pub const fn covers(&self) -> Length {
        self.width
    }

    /// The shift of the picture along the surface's own X and Y.
    pub const fn offset(&self) -> [Length; 2] {
        self.offset
    }

    /// The quarter turns the picture is turned by.
    pub const fn turns(&self) -> Turns {
        self.turns
    }

    /// How the picture is projected onto a surface.
    pub const fn projection(&self) -> DecorProjection {
        self.projection
    }

    /// The default texture direction the record names, when it names one (U183).
    pub const fn direction(&self) -> Option<DecorDirection> {
        self.direction
    }

    /// The same picture with a default texture direction.
    pub const fn with_direction(mut self, direction: DecorDirection) -> Self {
        self.direction = Some(direction);
        self
    }

    /// Which axis of the picture the board's fibre runs along.
    pub const fn fibre(&self) -> FibreAxis {
        self.fibre
    }

    /// The same picture with its fibre along `fibre`.
    pub const fn with_fibre(mut self, fibre: FibreAxis) -> Self {
        self.fibre = fibre;
        self
    }
}

/// The tangent-space normal map a drawable is faced with, beside its picture and its own placement.
///
/// A normal map is its own picture with its own tile width, height, offset, direction and
/// projection (U205): its RGB channels bend the surface normal in the tangent frame built from
/// that placement, not from a decor's coordinate. Its strength is a multiplier, `0..=2`, and the
/// picture's id is a stable name in the same space as a decor's so a device uploads it once.
#[derive(Clone, Debug)]
pub struct NormalMap {
    id: DecorId,
    image: Arc<DecorImage>,
    strength: f32,
    width: Length,
    height: Length,
    offset: [Length; 2],
    direction: DecorDirection,
    projection: DecorProjection,
}

impl NormalMap {
    /// The normal map `id` of `image`, bending the surface normal by `strength`, in the default
    /// 600 mm planar placement.
    pub fn new(id: DecorId, image: Arc<DecorImage>, strength: f32) -> Self {
        let strength = if strength.is_finite() { strength.clamp(0.0, 2.0) } else { 0.0 };
        Self {
            id,
            image,
            strength,
            width: Length::from_micrometres(600_000),
            height: Length::from_micrometres(600_000),
            offset: [Length::ZERO; 2],
            direction: DecorDirection::AlongLength,
            projection: DecorProjection::Planar,
        }
    }

    /// The same map placed with its record's tile size, offset, direction and projection (U205).
    pub fn with_mapping(
        mut self,
        width: Length,
        height: Length,
        offset: [Length; 2],
        direction: DecorDirection,
        projection: DecorProjection,
    ) -> Self {
        self.width = width;
        self.height = height;
        self.offset = offset;
        self.direction = direction;
        self.projection = projection;
        self
    }

    /// The stable name the device keeps the picture under.
    pub const fn id(&self) -> DecorId {
        self.id
    }

    /// The picture's texels.
    pub fn image(&self) -> &DecorImage {
        &self.image
    }

    /// How strongly the map bends the normal.
    pub const fn strength(&self) -> f32 {
        self.strength
    }

    /// How many millimetres of surface one map width spans.
    pub const fn width(&self) -> Length {
        self.width
    }

    /// How many millimetres of surface one map height spans.
    pub const fn height(&self) -> Length {
        self.height
    }

    /// The shift of the map along the surface's local X and Y, in millimetres.
    pub const fn offset(&self) -> [Length; 2] {
        self.offset
    }

    /// The map's direction in the surface plane.
    pub const fn direction(&self) -> DecorDirection {
        self.direction
    }

    /// How the map is projected onto a surface.
    pub const fn projection(&self) -> DecorProjection {
        self.projection
    }

    /// The map coordinate of `local` with the face normal (U205).
    pub fn uv3(&self, local: DVec3, normal: DVec3) -> [f32; 2] {
        let across = self.width.millimetres_f64();
        let down = self.height.millimetres_f64();
        if across <= 0.0 || down <= 0.0 {
            return [0.0, 0.0];
        }
        let (u, v) = match self.projection {
            DecorProjection::Planar => planar_axes(local, normal),
            DecorProjection::Box => {
                let n = if normal.is_finite() { normal } else { DVec3::Z };
                let absolute = DVec3::new(n.x.abs(), n.y.abs(), n.z.abs());
                if absolute.x >= absolute.y && absolute.x >= absolute.z {
                    (local.y, local.z)
                } else if absolute.y >= absolute.x && absolute.y >= absolute.z {
                    (local.x, local.z)
                } else {
                    (local.x, local.y)
                }
            }
        };
        let x = u - self.offset[0].millimetres_f64();
        let y = v - self.offset[1].millimetres_f64();
        let (x, y) = rotate(x, y, self.direction.radians());
        [(x / across) as f32, (y / down) as f32]
    }
}

impl PartialEq for NormalMap {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.strength.to_bits() == other.strength.to_bits()
            && self.width == other.width
            && self.height == other.height
            && self.offset == other.offset
            && self.direction == other.direction
            && self.projection == other.projection
    }
}

/// The decors one frame's build has read, kept so three boards of one material share one picture.
///
/// A material is a record a shop names once; a cabinet of forty boards cut from it is one picture,
/// one set of texels and one texture on the device. The set is keyed by the library's number for the
/// material, and it answers one shared [`Decor`] per record — a drawable clones the value, which
/// shares its texels and copies nothing (`AGENTS.md` §4.2: a derived picture is not document data).
///
/// The set belongs to a build and not to a document: [`Decors::follow`] is what tells it the library
/// moved. Every decor it makes takes a **new** [`DecorId`], never a derived one, because the
/// renderer and the tracer keep a texture under that number until the frame stops naming it — a
/// picture a person replaced must therefore arrive under a number nothing has drawn before.
#[derive(Debug, Default)]
pub struct Decors {
    /// The library's revision the entries were read from.
    generation: u64,
    /// The next decor id, which is never reused.
    next: u64,
    /// One entry per material: its decor, or `None` when the record names none.
    entries: BTreeMap<u64, Option<Arc<Decor>>>,
    /// One entry per material: its normal map, or `None` when the record names none.
    normals: BTreeMap<u64, Option<NormalMap>>,
    /// One entry per material: the emission mask a Light names, or `None` (Y18).
    masks: BTreeMap<u64, Option<EmissionMask>>,
    /// One entry per material: the generated relief map a Surface emboss names, or `None` (Y19).
    embosses: BTreeMap<u64, Option<EmbossMap>>,
}

impl Decors {
    /// An empty set, ready for the first frame.
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a build from the library at `generation`: a moved generation drops every decor.
    ///
    /// Dropping them is what makes a replaced picture reach the screen: the next frame asks for the
    /// decor again, reads the new texels and allocates a new id, so the renderer cannot draw the
    /// picture it kept from the previous generation. The counter itself is not reset, so no id is
    /// ever handed out twice.
    pub fn follow(&mut self, generation: u64) {
        if generation == self.generation {
            return;
        }
        self.generation = generation;
        self.entries.clear();
        self.normals.clear();
        self.masks.clear();
        self.embosses.clear();
    }

    /// The decor the material `key` names, reading it with `load` the first time it is asked for.
    ///
    /// `None` means the record has no decor — a flat colour — and it is remembered like a picture,
    /// so a banded board does not walk the library once per drawable. A load that refuses is a
    /// missing decor for this frame and is not remembered: the next build tries again.
    pub fn decor(&mut self, key: u64, load: impl FnOnce() -> Option<Picture>) -> Option<&Decor> {
        if !self.entries.contains_key(&key) {
            let entry = load().and_then(|picture| {
                self.next = self.next.wrapping_add(1);
                let id = DecorId::new(self.next)?;
                let decor = Decor::sized(
                    id,
                    picture.image,
                    picture.width,
                    picture.height,
                    picture.offset,
                    picture.turns,
                    picture.projection,
                )
                .ok()?;
                let decor = decor.with_fibre(picture.fibre);
                let decor = match picture.direction {
                    Some(direction) => decor.with_direction(direction),
                    None => decor,
                };
                Some(Arc::new(decor))
            });
            self.entries.insert(key, entry);
        }
        self.entries.get(&key).and_then(|entry| entry.as_deref())
    }

    /// The normal map the material `key` names, reading it with `load` the first time it is asked.
    pub fn normal(&mut self, key: u64, load: impl FnOnce() -> Option<(Arc<DecorImage>, f32)>) -> Option<NormalMap> {
        if !self.normals.contains_key(&key) {
            let entry = load().and_then(|(image, strength)| {
                self.next = self.next.wrapping_add(1);
                let id = DecorId::new(self.next)?;
                Some(NormalMap::new(id, image, strength))
            });
            self.normals.insert(key, entry);
        }
        self.normals.get(&key).and_then(Clone::clone)
    }

    /// The emission mask the material `key` names, reading it with `load` the first time (Y18).
    pub fn mask(&mut self, key: u64, load: impl FnOnce() -> Option<Arc<DecorImage>>) -> Option<EmissionMask> {
        if !self.masks.contains_key(&key) {
            let entry = load().and_then(|image| {
                self.next = self.next.wrapping_add(1);
                let id = DecorId::new(self.next)?;
                Some(EmissionMask::new(id, image))
            });
            self.masks.insert(key, entry);
        }
        self.masks.get(&key).and_then(Clone::clone)
    }

    /// The generated relief map the material `key` names, generating it with `load` the first time
    /// (Y19). The map is cached for the library generation, so one record generates once.
    pub fn emboss(
        &mut self,
        key: u64,
        load: impl FnOnce() -> Option<(Arc<DecorImage>, Length, Length)>,
    ) -> Option<EmbossMap> {
        if !self.embosses.contains_key(&key) {
            let entry = load().and_then(|(image, length, width)| {
                self.next = self.next.wrapping_add(1);
                let id = DecorId::new(self.next)?;
                Some(EmbossMap::new(id, image, length, width))
            });
            self.embosses.insert(key, entry);
        }
        self.embosses.get(&key).and_then(Clone::clone)
    }

    /// How many records this set has answered.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the set has answered no record yet.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32) -> std::sync::Arc<DecorImage> {
        let texels = vec![[255, 0, 0, 255]; usize::try_from(width * height).unwrap_or(0)];
        std::sync::Arc::new(DecorImage::new(width, height, texels).expect("a small image"))
    }

    fn decor(turns: Turns) -> Decor {
        let id = DecorId::new(7).expect("a non-zero decor");
        let covers = Length::from_millimetres(600).expect("600 mm");
        // Eight by four texels: the image is twice as wide as it is tall.
        Decor::new(id, image(8, 4), covers, turns).expect("a decor")
    }

    #[test]
    fn a_decor_covers_the_board_size_it_names_with_square_texels() {
        let decor = decor(Turns::ALONG);
        // 600 mm across the image's eight texels is 75 mm per texel; its four rows cover 300 mm.
        assert_eq!(decor.uv(DVec2::new(0.0, 0.0), None), [0.0, 0.0]);
        assert_eq!(decor.uv(DVec2::new(300.0, 0.0), None), [0.5, 0.0]);
        assert_eq!(decor.uv(DVec2::new(0.0, 150.0), None), [0.0, 0.5]);
        // One whole repeat is one whole picture in both directions.
        assert_eq!(decor.uv(DVec2::new(600.0, 300.0), None), [1.0, 1.0]);
        // Texels stay square: 600 mm of board is two pictures tall, not one.
        assert_eq!(decor.uv(DVec2::new(0.0, 600.0), None), [0.0, 2.0]);
    }

    #[test]
    fn a_turned_decor_runs_its_grain_the_other_way() {
        let along = decor(Turns::ALONG);
        let across = decor(Turns::ACROSS);
        // The grain is the picture's own width; a point along the board's length is a point along the
        // grain until the decor is turned, and across it afterwards.
        assert_eq!(along.uv(DVec2::new(300.0, 0.0), None), [0.5, 0.0]);
        // Turned once, the picture's 600 mm width runs along the board's height and its 300 mm height
        // along the board's length, so the same point is one whole picture down the grain.
        assert_eq!(across.uv(DVec2::new(300.0, 0.0), None), [0.0, -1.0]);
        assert_eq!(across.uv(DVec2::new(0.0, 150.0), None), [0.25, 0.0]);
        // Two quarter turns are the picture upside down, and three are the mirror of one.
        assert_eq!(decor(Turns::new(2)).uv(DVec2::new(300.0, 150.0), None), [-0.5, -0.5]);
        assert_eq!(decor(Turns::new(3)).uv(DVec2::new(300.0, 150.0), None), [-0.25, 1.0]);
        assert_eq!(Turns::new(5), Turns::ACROSS, "a count is a count modulo four");
    }

    #[test]
    fn a_nodes_own_mapping_moves_the_coordinate_the_record_gave() {
        let picture = decor(Turns::ALONG);
        let millimetres = |value: i64| Length::from_millimetres(value).expect("whole millimetres");
        // Half the board per picture: the same 600 mm picture now repeats every 300 mm, so the point
        // 300 mm along the grain is one whole picture instead of half of one.
        let finer = DecorMapping::new(millimetres(300), [Length::ZERO; 2], Turns::ALONG);
        assert_eq!(picture.uv(DVec2::new(300.0, 0.0), Some(finer)), [1.0, 0.0]);
        // The picture's own aspect still rules the other axis: 300 mm across is 150 mm down.
        assert_eq!(picture.uv(DVec2::new(0.0, 150.0), Some(finer)), [0.0, 1.0]);
        // An offset moves the picture along the board: 150 mm to the right starts the picture there.
        let shifted = DecorMapping::new(millimetres(600), [millimetres(150), millimetres(-75)], Turns::ALONG);
        assert_eq!(picture.uv(DVec2::new(150.0, -75.0), Some(shifted)), [0.0, 0.0]);
        assert_eq!(picture.uv(DVec2::new(450.0, 75.0), Some(shifted)), [0.5, 0.5]);
        // A turn adds to the record's own, so the same number means the same thing on every board.
        let turned = DecorMapping::new(millimetres(600), [Length::ZERO; 2], Turns::ACROSS);
        assert_eq!(picture.uv(DVec2::new(300.0, 0.0), Some(turned)), [0.0, -1.0]);
        let twice = DecorMapping::new(millimetres(600), [Length::ZERO; 2], Turns::new(3));
        assert_eq!(
            picture.uv(DVec2::new(300.0, 0.0), Some(twice)),
            decor(Turns::new(3)).uv(DVec2::new(300.0, 0.0), None),
            "the record's turn and the node's add, so three of them is not two"
        );
        // A mapping that covers nothing is a coordinate at the picture's origin, never a NaN.
        let collapsed = DecorMapping::new(Length::ZERO, [Length::ZERO; 2], Turns::ALONG);
        assert_eq!(picture.uv(DVec2::new(300.0, 150.0), Some(collapsed)), [0.0, 0.0]);
    }

    #[test]
    fn an_image_is_refused_before_it_is_believed() {
        assert_eq!(DecorImage::new(0, 4, Vec::new()).err(), Some(DecorError::Empty { width: 0, height: 4 }));
        assert_eq!(
            DecorImage::new(MAX_DECOR_SIDE + 1, 1, Vec::new()).err(),
            Some(DecorError::TooWide { width: MAX_DECOR_SIDE + 1, height: 1 })
        );
        assert_eq!(
            DecorImage::new(MAX_DECOR_SIDE, MAX_DECOR_SIDE + 1, Vec::new()).err(),
            Some(DecorError::TooWide { width: MAX_DECOR_SIDE, height: MAX_DECOR_SIDE + 1 })
        );
        // A size that multiplies out past its buffer is a refusal naming both, not a shifted picture.
        let short = DecorImage::new(4, 4, vec![[0, 0, 0, 255]; 15]);
        assert_eq!(short.err(), Some(DecorError::Length { width: 4, height: 4, texels: 16, bytes: 15 }));
    }

    #[test]
    fn an_image_reads_from_the_bytes_a_png_decodes_to() {
        let bytes = [1u8, 2, 3, 255, 4, 5, 6, 255];
        let image = DecorImage::from_rgba8(2, 1, &bytes).expect("two texels");
        assert_eq!(image.texel(0, 0), Some([1, 2, 3, 255]));
        assert_eq!(image.texel(1, 0), Some([4, 5, 6, 255]));
        assert_eq!(image.texel(2, 0), None);
        // Three bytes per texel is not what a decoder hands over.
        assert!(DecorImage::from_rgba8(2, 1, &bytes[..7]).is_err());
    }

    #[test]
    fn a_planar_decor_on_a_side_face_runs_along_the_edge_and_across_the_thickness() {
        let decor = decor(Turns::ALONG);
        // The broad face keeps XY.
        assert_eq!(
            decor.uv3_with(DVec3::new(300.0, 150.0, 8.0), DVec3::Z, None, None),
            decor.uv(DVec2::new(300.0, 150.0), None)
        );
        // A face normal to Y (an edge running along X) reads X along the edge and Z across thickness.
        let along_x = decor.uv3_with(DVec3::new(300.0, 0.0, 8.0), DVec3::new(0.0, -1.0, 0.0), None, None);
        assert_eq!(along_x, decor.uv(DVec2::new(300.0, 8.0), None));
        // A face normal to X (an edge running along Y) reads Y along the edge and Z across thickness.
        let along_y = decor.uv3_with(DVec3::new(800.0, 150.0, 8.0), DVec3::new(-1.0, 0.0, 0.0), None, None);
        assert_eq!(along_y, decor.uv(DVec2::new(150.0, 8.0), None));
        assert_ne!(along_y[0], decor.uv(DVec2::new(800.0, 8.0), None)[0], "the end face is not one smeared line");
    }

    #[test]
    fn a_planar_decor_keeps_its_side_coordinate_continuous_around_a_curve() {
        let decor = decor(Turns::ALONG);
        let point = DVec3::new(300.0, 150.0, 8.0);
        let first = DVec3::new(1.0, -1.0, 0.0).normalize();
        let second = DVec3::new(1.02, -1.0, 0.0).normalize();
        let a = decor.uv3_with(point, first, None, None)[0];
        let b = decor.uv3_with(point, second, None, None)[0];
        assert!((a - b).abs() < 0.02, "the coordinate does not jump between two neighbouring normals: {a} vs {b}");
    }

    #[test]
    fn a_decor_that_covers_nothing_is_refused() {
        let id = DecorId::new(1).expect("one");
        let covers = Length::from_millimetres(0).expect("zero millimetres");
        assert_eq!(Decor::new(id, image(2, 2), covers, Turns::ALONG).err(), Some(DecorError::Covers { covers }));
        assert_eq!(DecorId::new(0), None, "no decor is number zero");
    }

    fn picture(texel: [u8; 4]) -> Picture {
        Picture::new(image_of(vec![texel]), Length::from_millimetres(600).expect("600 mm"), Turns::ALONG)
    }

    fn image_of(texels: Vec<[u8; 4]>) -> Arc<DecorImage> {
        Arc::new(DecorImage::new(1, 1, texels).expect("a one-texel image"))
    }

    #[test]
    fn three_boards_of_one_material_share_one_picture_and_one_record() {
        let mut decors = Decors::new();
        let mut reads = 0;
        let mut board = |decors: &mut Decors| {
            decors
                .decor(7, || {
                    reads += 1;
                    Some(picture([200, 100, 50, 255]))
                })
                .cloned()
                .expect("the record names a decor")
        };
        let first = board(&mut decors);
        let second = board(&mut decors);
        let third = board(&mut decors);
        assert_eq!(reads, 1, "the picture is read once, not once per board");
        assert_eq!(decors.len(), 1, "one entry for one record");
        assert!(std::ptr::eq(first.image(), second.image()), "the texels are one allocation");
        assert!(std::ptr::eq(second.image(), third.image()));
        let ids = [first.id(), second.id(), third.id()];
        assert_eq!(ids[0], ids[1], "and they share the id the renderer keeps the texture under");
        assert_eq!(ids[1], ids[2]);
    }

    #[test]
    fn a_moved_library_reads_a_replaced_picture_under_a_new_id() {
        let mut decors = Decors::new();
        decors.follow(0);
        let before = decors.decor(4, || Some(picture([255, 0, 0, 255]))).cloned().expect("a decor");
        assert_eq!(before.image().texel(0, 0), Some([255, 0, 0, 255]));

        // The shop replaced the scan: the library moved, so the frame reads the picture again.
        decors.follow(1);
        assert!(decors.is_empty(), "a moved generation drops what the old pictures said");
        let after = decors.decor(4, || Some(picture([0, 0, 255, 255]))).cloned().expect("a decor");
        assert_eq!(after.image().texel(0, 0), Some([0, 0, 255, 255]), "the new texels are what the frame draws");
        assert_ne!(after.id(), before.id(), "a replaced picture never reuses the id the renderer kept");
    }

    #[test]
    fn a_record_with_no_picture_is_remembered_as_flat() {
        let mut decors = Decors::new();
        let mut reads = 0;
        for _ in 0..3 {
            assert!(
                decors
                    .decor(9, || {
                        reads += 1;
                        None
                    })
                    .is_none()
            );
        }
        assert_eq!(reads, 1, "a flat board does not walk the library once per drawable");
        assert_eq!(decors.len(), 1);
    }

    #[test]
    fn two_decors_are_one_decor_when_they_are_one_record() {
        let id = DecorId::new(9).expect("nine");
        let covers = Length::from_millimetres(1200).expect("1200 mm");
        let first = Decor::new(id, image(4, 4), covers, Turns::ALONG).expect("a decor");
        let second = Decor::new(id, image(2, 2), covers, Turns::ALONG).expect("a decor");
        assert_eq!(first, second, "the id names the decor, not the bytes");
        let turned = Decor::new(id, image(4, 4), covers, Turns::ACROSS).expect("a decor");
        assert_ne!(first, turned, "a turn is a different decor");
    }

    fn portrait(height_fibre: FibreAxis) -> Decor {
        let width = Length::from_millimetres(600).expect("600 mm");
        let height = Length::from_millimetres(1200).expect("1200 mm");
        let id = DecorId::new(11).expect("eleven");
        Decor::sized(id, image(1, 2), width, height, [Length::ZERO; 2], Turns::ALONG, DecorProjection::Planar)
            .expect("a portrait decor")
            .with_fibre(height_fibre)
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    #[test]
    fn a_height_fibre_with_along_length_puts_the_grain_on_the_x_axis() {
        let decor = portrait(FibreAxis::Height);
        // Moving along local +Y crosses the grain, so U changes; moving along local +X does not.
        let origin = decor.uv_with(DVec2::new(0.0, 0.0), None, Some(DecorDirection::AlongLength));
        let across = decor.uv_with(DVec2::new(0.0, 100.0), None, Some(DecorDirection::AlongLength));
        let along = decor.uv_with(DVec2::new(100.0, 0.0), None, Some(DecorDirection::AlongLength));
        assert!(close(origin, [0.0, 0.0]));
        assert!((across[0] - (-100.0 / 600.0)).abs() < 1e-5, "U varies across local Y: {across:?}");
        assert!(across[1].abs() < 1e-5);
        assert!((along[1] - 100.0 / 1200.0).abs() < 1e-5, "V runs along local X: {along:?}");
        assert!(along[0].abs() < 1e-5);
    }

    #[test]
    fn a_height_fibre_with_along_width_puts_the_grain_on_the_y_axis() {
        let decor = portrait(FibreAxis::Height);
        let across = decor.uv_with(DVec2::new(100.0, 0.0), None, Some(DecorDirection::AlongWidth));
        let along = decor.uv_with(DVec2::new(0.0, 100.0), None, Some(DecorDirection::AlongWidth));
        assert!((across[0] - 100.0 / 600.0).abs() < 1e-5, "U varies across local X: {across:?}");
        assert!((along[1] - 100.0 / 1200.0).abs() < 1e-5, "V runs along local Y: {along:?}");
        assert!(along[0].abs() < 1e-5);
    }

    #[test]
    fn a_square_width_fibre_decor_keeps_its_old_coordinate_and_clearing_returns_to_the_record_default() {
        let width = Length::from_millimetres(600).expect("600 mm");
        let id = DecorId::new(12).expect("twelve");
        let square =
            Decor::sized(id, image(1, 1), width, width, [Length::ZERO; 2], Turns::ALONG, DecorProjection::Planar)
                .expect("a square decor");
        let point = DVec2::new(300.0, 150.0);
        let old = square.uv(point, None);
        assert!(close(old, [0.5, 0.25]), "the width-fibre square keeps U along X and V along Y: {old:?}");
        let turned =
            Decor::sized(id, image(1, 1), width, width, [Length::ZERO; 2], Turns::ACROSS, DecorProjection::Planar)
                .expect("a turned square");
        assert!(close(turned.uv(point, None), [0.25, -0.5]), "the old quarter-turn mapping stays");
        let defaulted = portrait(FibreAxis::Height).with_direction(DecorDirection::AlongWidth);
        let cleared = defaulted.uv_with(DVec2::new(0.0, 100.0), None, None);
        assert!(cleared[0].abs() < 1e-5 && (cleared[1] - 100.0 / 1200.0).abs() < 1e-5, "{cleared:?}");
        let chosen = defaulted.uv_with(DVec2::new(0.0, 100.0), None, Some(DecorDirection::AlongLength));
        assert!((chosen[0] + 100.0 / 600.0).abs() < 1e-5, "the panel direction overrides it: {chosen:?}");
    }
    #[test]
    fn the_grain_axis_of_a_decor_is_the_gradient_of_its_fibre_direction() {
        let whole = DVec3::Z;
        let decor = portrait(FibreAxis::Width);
        let along_length = decor.clone().with_direction(DecorDirection::AlongLength);
        let axis = along_length.grain_axis(whole, None, None);
        assert!((axis - DVec3::X).length() < 1.0e-9, "{axis:?}");
        let along_width = decor.clone().with_direction(DecorDirection::AlongWidth);
        let axis = along_width.grain_axis(whole, None, None);
        assert!((axis - DVec3::Y).length() < 1.0e-9, "{axis:?}");
        let angled = decor.with_direction(DecorDirection::Angle(units::Degrees::from_millidegrees(45_000)));
        let axis = angled.grain_axis(whole, None, None);
        let expected = DVec3::new(0.5f64.sqrt(), 0.5f64.sqrt(), 0.0);
        assert!((axis - expected).length() < 1.0e-9, "{axis:?}");
        // The fibre axis does not flip the direction the record names: Height and Width agree.
        let height = portrait(FibreAxis::Height).with_direction(DecorDirection::AlongLength);
        assert!((height.grain_axis(whole, None, None) - DVec3::X).length() < 1.0e-9);
        // A quarter turn without a direction turns the grain from X to Y, and a side face projects
        // the planar gradient onto the face's own axes.
        let turned = Decor::sized(
            DecorId::new(11).expect("eleven"),
            image(1, 2),
            Length::from_millimetres(600).expect("600 mm"),
            Length::from_millimetres(1200).expect("1200 mm"),
            [Length::ZERO; 2],
            Turns::ACROSS,
            DecorProjection::Planar,
        )
        .expect("a turned decor");
        assert!((turned.grain_axis(whole, None, None) - DVec3::Y).length() < 1.0e-9);
        let side = along_length.grain_axis(DVec3::X, None, None);
        assert!((side - DVec3::Y).length() < 1.0e-9, "on an X-normal side face planar U runs along local Y: {side:?}");
    }

    #[test]
    fn a_normal_map_has_its_own_placement_even_with_no_decor() {
        let width = Length::from_millimetres(300).expect("300 mm");
        let height = Length::from_millimetres(200).expect("200 mm");
        let map = NormalMap::new(DecorId::new(7).expect("seven"), image(2, 1), 1.0).with_mapping(
            width,
            height,
            [Length::from_millimetres(30).expect("30 mm"), Length::ZERO],
            DecorDirection::AlongLength,
            DecorProjection::Planar,
        );
        let uv = map.uv3(DVec3::new(180.0, 200.0, 0.0), DVec3::Z);
        assert!(close(uv, [0.5, 1.0]), "the map subtracts its offset and divides by its own tile: {uv:?}");
        let turned =
            map.with_mapping(width, height, [Length::ZERO; 2], DecorDirection::AlongWidth, DecorProjection::Planar);
        let uv = turned.uv3(DVec3::new(300.0, 0.0, 0.0), DVec3::Z);
        assert!(uv[0].abs() < 1.0e-5 && (uv[1] + 1.5).abs() < 1.0e-5, "AlongWidth turns the map: {uv:?}");
    }
}
