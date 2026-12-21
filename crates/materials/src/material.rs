//! One material: the base a part is made of and, at most, the one coat over it.
//!
//! The channels are the renderer's own vocabulary and nothing else: a colour, the decor it is faced
//! with, roughness, metallic, ior, transmission and absorption for the base, and a weight, a gloss
//! and an ior for the coat (ADR 0243). A field nothing draws is not written here, so a record cannot
//! promise a picture that no shader reads.
//!
//! Every number is validated where the record is built, and a refusal names the field and the range:
//! a hostile file is a sentence a person can act on, never a surface that shades itself.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use units::{Degrees, Length};

use crate::emboss::Emboss;
use crate::id::MaterialId;
use crate::light::Light;
use crate::roughness::{RoughnessNoise, RoughnessPattern};

/// The longest name a record may carry, in characters: a card prints it on one line.
pub const MAX_NAME_CHARS: usize = 120;

/// The longest folder a record may name, in characters.
pub const MAX_GROUP_CHARS: usize = 60;

/// The longest relative path a decor may name, in characters.
pub const MAX_PICTURE_CHARS: usize = 240;

/// The highest index of refraction a record may name (diamond is 2.42).
pub const MAX_IOR: f32 = 4.0;

/// The strongest absorption a record may name, per millimetre, in linear RGB.
///
/// A metre of it attenuates by `e^-4096`, which is opaque in any beam the tracer traces; past this
/// the number describes nothing a picture could show.
pub const MAX_ABSORPTION: f32 = 4096.0;

/// The strongest emission a record may name.
///
/// Emission is a radiance multiplier added to the surface's outgoing light. A number past this is a
/// lamp rather than a material and is refused where the record is built.
pub const MAX_EMISSION_STRENGTH: f32 = 1000.0;

/// The largest strength a normal map may name.
///
/// Blender's Normal Map strength is a multiplier of the tangent-space XY; two is a strong bump and
/// past it a flat board turns into noise, so the record refuses the outer end.
pub const MAX_NORMAL_STRENGTH: f32 = 2.0;

/// The default mean penetration depth of subsurface scattering: one millimetre.
pub const DEFAULT_SUBSURFACE_RADIUS: Length = Length::from_micrometres(1_000);

/// The largest mean penetration depth a record may name: one hundred millimetres.
///
/// A subsurface radius past that describes no furniture finish; the record refuses it by name
/// rather than letting a hostile file carry an unbounded number into the tracer.
pub const MAX_SUBSURFACE_RADIUS: Length = Length::from_micrometres(100_000);

/// The largest per-channel index offset glass dispersion may name.
///
/// Real flint glass is a few hundredths; half an index is an extreme prism and past it a channel
/// would sit at or below a vacuum, so the record refuses the value by name.
pub const MAX_DISPERSION: f32 = 0.5;

/// The largest width or height one decor tile may span: a hundred metres of board.
///
/// A tile bigger than that is a picture nobody can read and a number that would overflow a frame's
/// coordinate range; the record refuses it rather than letting a hostile file carry it into a render.
pub const MAX_DECOR_SIZE: Length = Length::from_micrometres(100_000_000);

/// How a decor picture is projected onto a surface.
///
/// `Planar` projects it onto the surface's own `XY` plane, which is the panel frame a board is cut
/// in. `Box` picks the two axes perpendicular to the face, so a sphere, a cube and the side faces of
/// a panel read the picture without collapsing to a line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecorProjection {
    /// Project onto the surface's local `XY` plane.
    #[default]
    Planar,
    /// Project along the dominant axis of the face normal.
    Box,
}

/// What a render material asset is for (ADR 0319): a shaded surface or an emission-only light.
///
/// The type is chosen when the asset is created and is stored with the record, so an inspector
/// never switches it. `Surface` is the shaded PBR material; `Light` is the emission-only asset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaterialKind {
    /// A shaded surface: a board, a veneer, a paint, a metal, a lacquer, glass.
    #[default]
    Surface,
    /// An emission-only asset, created as Light and never switched from Surface.
    Light,
}

impl MaterialKind {
    /// Both kinds, in the order the creation menu lists them.
    pub const ALL: [Self; 2] = [Self::Surface, Self::Light];

    /// The stable word a file and a report print for the kind.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Surface => "surface",
            Self::Light => "light",
        }
    }

    /// Whether this is the shaded surface kind.
    pub const fn is_surface(self) -> bool {
        matches!(self, Self::Surface)
    }
}

/// Why a record, or a library of them, was refused.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum MaterialError {
    /// A record names nothing.
    #[error("a material has no name")]
    NameEmpty,
    /// A name past [`MAX_NAME_CHARS`].
    #[error("the name `{name}` is longer than {MAX_NAME_CHARS} characters")]
    NameTooLong {
        /// The name that was given.
        name: String,
    },
    /// A folder name past [`MAX_GROUP_CHARS`].
    #[error("the folder `{group}` is longer than {MAX_GROUP_CHARS} characters")]
    GroupTooLong {
        /// The folder that was given.
        group: String,
    },
    /// A record is neither a base nor a coat: it describes no surface at all.
    #[error("a material has neither a base (the board) nor a coat (the finish)")]
    NoSurface,
    /// A channel outside the range the tracer reads.
    #[error("`{field}` is {value}, which is not a number inside {min}..={max}")]
    Field {
        /// The channel, as the file writes it (`base.roughness`, `coat.gloss`).
        field: &'static str,
        /// The value the file carried.
        value: f32,
        /// The smallest value the channel takes.
        min: f32,
        /// The largest value the channel takes.
        max: f32,
    },
    /// A length channel outside its range, named in the micrometres a request carries (X167).
    ///
    /// A `Length` on the wire is an integer count of micrometres, so a refusal that printed
    /// millimetres without saying so made `scale: 400` read as `0.4` and invited the caller to
    /// suppose 400 mm. The sentence states the unit of value and bounds together.
    #[error("`{field}` is {value} µm, which is not a length inside {min}..={max} µm")]
    LengthField {
        /// The channel, as the request names it (`roughness noise scale`).
        field: &'static str,
        /// The value the request carried, in micrometres.
        value: i64,
        /// The smallest value the channel takes, in micrometres.
        min: i64,
        /// The largest value the channel takes, in micrometres.
        max: i64,
    },
    /// A decor that names no picture.
    #[error("a decor names no picture file")]
    PictureEmpty,
    /// A picture past [`MAX_PICTURE_CHARS`].
    #[error("the decor picture `{picture}` is a path longer than {MAX_PICTURE_CHARS} characters")]
    PictureTooLong {
        /// The path that was given.
        picture: String,
    },
    /// A picture path that leaves the folder the library owns.
    #[error("the decor picture `{picture}` is not a path inside the textures folder: it must be relative")]
    PictureOutside {
        /// The path that was given.
        picture: String,
    },
    /// A decor that covers no board.
    #[error("a decor size or offset of {covers} is outside the accepted range: it must cover more than nothing")]
    Covers {
        /// The length the record named.
        covers: Length,
    },
    /// A quarter-turn count past three.
    #[error("{turns} quarter turns is not a decor turn: the file names 0, 1, 2 or 3")]
    Turns {
        /// The count that was given.
        turns: u8,
    },
    /// A texture direction angle outside `0°` up to, and not including, `360°`.
    #[error(
        "a texture direction angle of {millidegrees} millidegrees is outside the accepted range 0 to 360000 \
         (0° up to, not including, 360°)"
    )]
    Direction {
        /// The rejected angle in millidegrees.
        millidegrees: i64,
    },
    /// A folder path that is empty, too long or has an empty segment.
    #[error("`{folder}` is not a folder path: use names separated by `/`, at most {MAX_GROUP_CHARS} characters")]
    FolderName {
        /// The folder path that was given.
        folder: String,
    },
    /// A folder a move or rename named does not exist.
    #[error("the folder `{folder}` does not exist in the library")]
    FolderMissing {
        /// The folder path that was given.
        folder: String,
    },
    /// A folder the destination already holds.
    #[error("the folder `{folder}` already exists in the library")]
    FolderExists {
        /// The folder path that was given.
        folder: String,
    },
    /// A Light material without its light block, or with a base or a coat.
    #[error("a Light material is emission-only: it carries a light block and no base or coat")]
    LightShape,
    /// A record whose kind and blocks disagree: a Surface carrying a light block.
    #[error("a Surface material carries a base or a coat and no light block")]
    SurfaceWithLight,
    /// An emission mask that names no picture.
    #[error("an emission mask names no picture file")]
    MaskEmpty,
    /// An emission mask past [`MAX_PICTURE_CHARS`].
    #[error("the emission mask `{picture}` is a path longer than {MAX_PICTURE_CHARS} characters")]
    MaskTooLong {
        /// The path that was given.
        picture: String,
    },
    /// An emission mask path that leaves the folder the library owns.
    #[error("the emission mask `{picture}` is not a path inside the textures folder: it must be relative")]
    MaskOutside {
        /// The path that was given.
        picture: String,
    },
    /// A near fade whose end is before its start or past the accepted distance.
    #[error("a near fade from {start} to {end} must run from zero to at most 10 m, with its start before its end")]
    NearFade {
        /// The start distance the record named.
        start: Length,
        /// The end distance the record named.
        end: Length,
    },
    /// An emboss on a Light, which emits and does not shade.
    #[error("a Light material is emission-only and carries no emboss")]
    EmbossOnLight,
    /// An emboss preset code this build does not know.
    #[error("`{code}` is not an emboss preset code this build knows")]
    EmbossKind {
        /// The code the record named.
        code: String,
    },
    /// An emboss that names a preset and carries custom settings at once.
    #[error("an emboss names a preset or custom settings: it is one or the other")]
    EmbossKindConflict,
    /// A custom emboss with no generator settings row.
    #[error("a custom emboss needs its generator settings row")]
    EmbossSettingsMissing,
    /// An emboss board outside the accepted size.
    #[error("an emboss board of {length} × {width} is outside the accepted range 10 mm to 6 m per side")]
    EmbossBoard {
        /// The board length the record named.
        length: Length,
        /// The board width the record named.
        width: Length,
    },
    /// An emboss relief depth outside the accepted range.
    #[error("an emboss depth of {depth} is outside the accepted range 0 to 2 mm")]
    EmbossDepth {
        /// The relief depth the record named.
        depth: Length,
    },
    /// More knots than an emboss pattern may carry.
    #[error("an emboss names {count} knots: at most four are accepted")]
    EmbossKnots {
        /// How many knots were named.
        count: usize,
    },
    /// A Light naming both a colour and a temperature.
    #[error("a Light names a colour or a temperature, one at a time, not both")]
    LightColourBoth,
    /// A Light naming neither a colour nor a temperature.
    #[error("a Light needs a colour or a temperature to emit")]
    LightColourNone,
    /// An id two records claim.
    #[error("the library holds material {id} twice: an id is one record")]
    Duplicate {
        /// The id both records named.
        id: MaterialId,
    },
    /// Two records of one library with one name, which a person cannot tell apart.
    #[error("the library holds a second material named `{name}`: pick another name")]
    DuplicateName {
        /// The name both records carried.
        name: String,
    },
}

/// Why a base and a finish cannot make one surface.
///
/// Every variant names the record a person has to open: the base the library lacks, the base that
/// is only a coat, the finish the library lacks, or the finish that carries no coat (O18).
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ComposeError {
    /// The library holds no record under the base's number.
    #[error("the base material {base} is not in the library")]
    MissingBase {
        /// The number the base reference named.
        base: MaterialId,
    },
    /// The base reference names a record that is only a coat.
    #[error("material {base} (`{name}`) is a finish and has no base group")]
    BaseIsFinish {
        /// The record wrongly named as a base.
        base: MaterialId,
        /// The record's name, so the sentence is one a person recognises.
        name: String,
    },
    /// The library holds no record under the finish's number.
    #[error("the finish material {finish} is not in the library")]
    MissingFinish {
        /// The number the finish reference named.
        finish: MaterialId,
    },
    /// The finish reference names a record with no coat group.
    #[error("material {finish} (`{name}`) is named as a finish but has no coat")]
    FinishHasNoCoat {
        /// The record wrongly named as a finish.
        finish: MaterialId,
        /// The record's name.
        name: String,
    },
    /// The base reference names a Light, which emits and does not shade.
    #[error("material {base} (`{name}`) is an emission-only Light and cannot be a base")]
    BaseIsLight {
        /// The record wrongly named as a base.
        base: MaterialId,
        /// The record's name.
        name: String,
    },
    /// A reference read as zero, which names no material at all.
    #[error("material 0 names no material")]
    Zero,
}

/// A channel that must be finite and inside `min..=max`.
fn channel(field: &'static str, value: f32, min: f32, max: f32) -> Result<f32, MaterialError> {
    if value.is_finite() && (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(MaterialError::Field { field, value, min, max })
    }
}

/// Three channels that must be finite and inside `min..=max`.
fn channels(field: &'static str, value: [f32; 3], min: f32, max: f32) -> Result<[f32; 3], MaterialError> {
    for component in value {
        channel(field, component, min, max)?;
    }
    Ok(value)
}

/// How many quarter turns a decor picture is turned by around the surface's normal, `0..=3`.
///
/// The same number [`scene::Decor`] carries, stated here so the renderer's library owns its own
/// vocabulary: a decor has a grain, and a piece of board is cut along it or across it.
///
/// [`scene::Decor`]: https://docs.rs/scene
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Turns(u8);

impl Turns {
    /// The picture as its own file has it: its width runs along the surface's local `+X`.
    pub const ALONG: Self = Self(0);

    /// A quarter turn: the picture's width — its grain — runs along the surface's local `+Y`.
    pub const ACROSS: Self = Self(1);

    /// `turns` quarter turns, or `None` past three, which is the count a file may name.
    pub const fn new(turns: u8) -> Option<Self> {
        if turns < 4 { Some(Self(turns)) } else { None }
    }

    /// How many quarter turns.
    pub const fn get(self) -> u8 {
        self.0
    }
}

/// Which axis of a decor picture the board's fibre runs along (U185).
///
/// A scan of a board sample has its grain along one picture axis: a landscape scan along its width
/// (the picture's `U`) and a portrait scan along its height (the picture's `V`). The direction a
/// panel or a record names orients that fibre axis, never a fixed picture axis; a record written
/// before this field carries `Width`, which is the axis the old quarter-turn mapping assumed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FibreAxis {
    /// The fibre runs along the picture's width, its `U` axis.
    #[default]
    Width,
    /// The fibre runs along the picture's height, its `V` axis.
    Height,
}

impl FibreAxis {
    /// The quarter turn a direction adds to the picture's own frame: zero for a width fibre, and a
    /// negative quarter turn for a height fibre, so `0°` puts the grain along the surface's `+X`.
    pub const fn base_radians(self) -> f64 {
        match self {
            Self::Width => 0.0,
            Self::Height => -std::f64::consts::FRAC_PI_2,
        }
    }
}

/// How a material's picture is oriented on a surface: along its length, along its width, or at an
/// angle measured anticlockwise from the length (U183).
///
/// A record may name a default direction for an anisotropic decor; a panel's own direction
/// overrides it, and a panel that names none returns to this default. `0°` is along the local `+X`
/// (the length), `90°` along the local `+Y` (the width), and an angle is accepted from `0°` up to,
/// and not including, `360°`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DecorDirection {
    /// The picture's grain runs along the surface's length, local `+X`.
    AlongLength,
    /// The picture's grain runs along the surface's width, local `+Y`.
    AlongWidth,
    /// The picture's grain runs at this angle anticlockwise from the length, in `0..360°`.
    Angle(Degrees),
}

/// The wire form of [`DecorDirection`], with the angle checked on the way in.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DecorDirectionWire {
    AlongLength,
    AlongWidth,
    Angle(Degrees),
}

impl<'de> Deserialize<'de> for DecorDirection {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = DecorDirectionWire::deserialize(deserializer)?;
        match wire {
            DecorDirectionWire::AlongLength => Ok(Self::AlongLength),
            DecorDirectionWire::AlongWidth => Ok(Self::AlongWidth),
            DecorDirectionWire::Angle(degrees) => Self::angle(degrees).map_err(serde::de::Error::custom),
        }
    }
}

impl DecorDirection {
    /// The angle this direction names, anticlockwise from the surface's local `+X`.
    pub fn degrees(self) -> Degrees {
        match self {
            Self::AlongLength => Degrees::from_millidegrees(0),
            Self::AlongWidth => Degrees::from_millidegrees(90_000),
            Self::Angle(degrees) => degrees,
        }
    }

    /// The continuous grain angle in degrees, `0..360`.
    pub fn grain(self) -> Degrees {
        self.degrees()
    }

    /// The direction at `degrees` anticlockwise from the length, refused outside `0..360°`.
    pub fn angle(degrees: Degrees) -> Result<Self, MaterialError> {
        let millidegrees = degrees.millidegrees();
        if (0..360_000).contains(&millidegrees) {
            Ok(Self::Angle(degrees))
        } else {
            Err(MaterialError::Direction { millidegrees })
        }
    }
}

/// The grain direction a legacy quarter-turn count stands for, `0` along the length, `1` along the
/// width, `2` at 180° and `3` at 270°.
pub(crate) fn direction_of_turns(turns: Turns) -> DecorDirection {
    match turns.get() % 4 {
        1 => DecorDirection::AlongWidth,
        2 => DecorDirection::Angle(Degrees::from_millidegrees(180_000)),
        3 => DecorDirection::Angle(Degrees::from_millidegrees(270_000)),
        _ => DecorDirection::AlongLength,
    }
}

/// The picture a base is faced with, how much board it covers and the way its grain runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decor {
    picture: String,
    width: Length,
    height: Length,
    offset: [Length; 2],
    /// The one continuous grain direction, `0..360°`: replaces the old quarter-turn count (U200).
    direction: DecorDirection,
    projection: DecorProjection,
    /// Which axis of the picture the board's fibre runs along.
    fibre: FibreAxis,
}

impl Decor {
    /// The decor `picture` repeats every `covers` millimetres of board, turned by `turns`.
    ///
    /// The picture is a path relative to the library's folder — `textures/oak.png` — because the
    /// textures folder travels with the file and an absolute path would pin one machine's disk. The
    /// file itself is read when a frame first asks for the decor ([`crate::Store::picture`]), so a
    /// person replaces a scan without touching the library.
    pub fn new(picture: impl Into<String>, covers: Length, turns: Turns) -> Result<Self, MaterialError> {
        Self::mapped(picture, covers, covers, [Length::ZERO; 2], turns, DecorProjection::Planar)
    }

    /// A decor picture with its tile size, offset, turn and projection stated.
    ///
    /// `width` is how many millimetres of board one image width spans and `height` how many one
    /// image height spans. `offset` shifts the picture along the surface's own X and Y in millimetres
    /// of board. A width or height past [`MAX_DECOR_SIZE`] is refused like a zero one.
    #[allow(clippy::too_many_arguments)]
    pub fn mapped(
        picture: impl Into<String>,
        width: Length,
        height: Length,
        offset: [Length; 2],
        turns: Turns,
        projection: DecorProjection,
    ) -> Result<Self, MaterialError> {
        let picture = picture.into();
        let trimmed = picture.trim();
        if trimmed.is_empty() {
            return Err(MaterialError::PictureEmpty);
        }
        if trimmed.chars().count() > MAX_PICTURE_CHARS {
            return Err(MaterialError::PictureTooLong { picture });
        }
        let path = std::path::Path::new(trimmed);
        if path.is_absolute()
            || path
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir))
        {
            return Err(MaterialError::PictureOutside { picture });
        }
        for size in [width, height] {
            if size.micrometres() <= 0 || size > MAX_DECOR_SIZE {
                return Err(MaterialError::Covers { covers: size });
            }
        }
        for shift in offset {
            if shift.micrometres().unsigned_abs() > MAX_DECOR_SIZE.micrometres().unsigned_abs() {
                return Err(MaterialError::Covers { covers: shift });
            }
        }
        Ok(Self {
            picture,
            width,
            height,
            offset,
            direction: direction_of_turns(turns),
            projection,
            fibre: FibreAxis::Width,
        })
    }

    /// A decor with its continuous grain direction stated directly, in `0..360°`.
    #[allow(clippy::too_many_arguments)]
    pub fn directed(
        picture: impl Into<String>,
        width: Length,
        height: Length,
        offset: [Length; 2],
        direction: DecorDirection,
        projection: DecorProjection,
    ) -> Result<Self, MaterialError> {
        let mut decor = Self::mapped(picture, width, height, offset, Turns::ALONG, projection)?;
        decor.direction = direction;
        Ok(decor)
    }

    /// The picture, as a path relative to the library's folder.
    pub fn picture(&self) -> &str {
        &self.picture
    }

    /// The same decor faced with another picture, keeping its size, offset, direction and orientation.
    pub fn with_picture(&self, picture: impl Into<String>) -> Result<Self, MaterialError> {
        let built = Self::directed(picture, self.width, self.height, self.offset, self.direction, self.projection)?;
        Ok(built.with_fibre(self.fibre))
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

    /// The shift of the picture along the surface's own X and Y, in millimetres of board.
    pub const fn offset(&self) -> [Length; 2] {
        self.offset
    }

    /// How the picture is projected onto a surface.
    pub const fn projection(&self) -> DecorProjection {
        self.projection
    }

    /// The one continuous grain direction of the record (U200).
    pub const fn direction(&self) -> DecorDirection {
        self.direction
    }

    /// The grain angle in degrees, `0..360`.
    pub fn grain_degrees(&self) -> Degrees {
        self.direction.degrees()
    }

    /// The record with its continuous grain direction.
    pub const fn with_direction(mut self, direction: DecorDirection) -> Self {
        self.direction = direction;
        self
    }

    /// Which axis of the picture the board's fibre runs along.
    pub const fn fibre(&self) -> FibreAxis {
        self.fibre
    }

    /// The record with the given fibre axis.
    pub const fn with_fibre(mut self, fibre: FibreAxis) -> Self {
        self.fibre = fibre;
        self
    }
}

/// The tangent-space normal map a surface is faced with, how strongly it bends the normal and how
/// the map is placed on the surface (U205).
///
/// The picture is a PNG beside the library, named by the same relative path rule a decor uses. Its
/// RGB channels are the standard tangent-space normal: `x` along the surface's U, `y` along V with
/// `+Y` up (OpenGL convention), and `z` out of the surface, remapped from `-1..=1` to `0..=1`.
/// The map has its own tile width, height, offset, direction and projection like V-Ray's per-map
/// UVW transform, so a normal map does not need a decor picture to be sampled and does not share a
/// decor tile it was not drawn for.
#[derive(Clone, Debug, PartialEq)]
pub struct NormalMap {
    picture: String,
    strength: f32,
    width: Length,
    height: Length,
    offset: [Length; 2],
    direction: DecorDirection,
    projection: DecorProjection,
}

/// The default tile size of a normal map that names no mapping: one 600 mm square.
const DEFAULT_NORMAL_SIZE: Length = Length::from_micrometres(600_000);

impl NormalMap {
    /// The normal map `picture` with its bend `strength` in `0..=2`, in the default 600 mm planar
    /// placement.
    pub fn new(picture: impl Into<String>, strength: f32) -> Result<Self, MaterialError> {
        Self::mapped(
            picture,
            strength,
            DEFAULT_NORMAL_SIZE,
            DEFAULT_NORMAL_SIZE,
            [Length::ZERO; 2],
            DecorDirection::AlongLength,
            DecorProjection::Planar,
        )
    }

    /// A normal map with its own tile size, offset, direction and projection.
    #[allow(clippy::too_many_arguments)]
    pub fn mapped(
        picture: impl Into<String>,
        strength: f32,
        width: Length,
        height: Length,
        offset: [Length; 2],
        direction: DecorDirection,
        projection: DecorProjection,
    ) -> Result<Self, MaterialError> {
        let picture = picture.into();
        let trimmed = picture.trim();
        if trimmed.is_empty() {
            return Err(MaterialError::PictureEmpty);
        }
        if trimmed.chars().count() > MAX_PICTURE_CHARS {
            return Err(MaterialError::PictureTooLong { picture });
        }
        let path = std::path::Path::new(trimmed);
        if path.is_absolute()
            || path
                .components()
                .any(|part| !matches!(part, std::path::Component::Normal(_) | std::path::Component::CurDir))
        {
            return Err(MaterialError::PictureOutside { picture });
        }
        if !strength.is_finite() || !(0.0..=MAX_NORMAL_STRENGTH).contains(&strength) {
            return Err(MaterialError::Field {
                field: "normal strength",
                value: strength,
                min: 0.0,
                max: MAX_NORMAL_STRENGTH,
            });
        }
        for size in [width, height] {
            if size.micrometres() <= 0 || size > MAX_DECOR_SIZE {
                return Err(MaterialError::Covers { covers: size });
            }
        }
        for shift in offset {
            if shift.micrometres().unsigned_abs() > MAX_DECOR_SIZE.micrometres().unsigned_abs() {
                return Err(MaterialError::Covers { covers: shift });
            }
        }
        if let DecorDirection::Angle(degrees) = direction {
            let millidegrees = degrees.millidegrees();
            if !(0..360_000).contains(&millidegrees) {
                return Err(MaterialError::Direction { millidegrees });
            }
        }
        Ok(Self { picture, strength, width, height, offset, direction, projection })
    }

    /// The picture, as a path relative to the library's folder.
    pub fn picture(&self) -> &str {
        &self.picture
    }

    /// How strongly the map bends the surface normal.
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

    /// The shift of the map along the surface's own X and Y, in millimetres.
    pub const fn offset(&self) -> [Length; 2] {
        self.offset
    }

    /// The continuous direction of the map, `0..<360°`.
    pub const fn direction(&self) -> DecorDirection {
        self.direction
    }

    /// The grain angle in degrees, `0..<360`.
    pub fn grain_degrees(&self) -> Degrees {
        self.direction.degrees()
    }

    /// How the map is projected onto a surface.
    pub const fn projection(&self) -> DecorProjection {
        self.projection
    }
}

/// The base: what the part is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Base {
    colour: [f32; 3],
    decor: Option<Decor>,
    roughness: f32,
    metallic: f32,
    ior: f32,
    transmission: f32,
    absorption: [f32; 3],
    specular: f32,
    emission: [f32; 3],
    emission_strength: f32,
    sheen: f32,
    sheen_roughness: f32,
    sheen_tint: [f32; 3],
    bump: f32,
    normal: Option<NormalMap>,
    roughness_noise: Option<RoughnessNoise>,
    subsurface: f32,
    subsurface_radius: Length,
    anisotropy: f32,
    dispersion: f32,
}

impl Base {
    /// A base with every channel stated.
    ///
    /// A record's roughness, metallic, ior, transmission and absorption name their ranges in
    /// [`Base::matte`]; a value outside one is a [`MaterialError::Field`].
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        colour: [f32; 3],
        decor: Option<Decor>,
        roughness: f32,
        metallic: f32,
        ior: f32,
        transmission: f32,
        absorption: [f32; 3],
    ) -> Result<Self, MaterialError> {
        Ok(Self {
            colour: channels("base colour", colour, 0.0, 1.0)?,
            decor,
            roughness: channel("base roughness", roughness, 0.0, 1.0)?,
            metallic: channel("base metallic", metallic, 0.0, 1.0)?,
            ior: channel("base ior", ior, 1.0, MAX_IOR)?,
            transmission: channel("base transmission", transmission, 0.0, 1.0)?,
            absorption: channels("base absorption", absorption, 0.0, MAX_ABSORPTION)?,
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
            subsurface_radius: DEFAULT_SUBSURFACE_RADIUS,
            anisotropy: 0.0,
            dispersion: 0.0,
        })
    }

    /// The same base with another linear RGB albedo.
    pub fn with_colour(mut self, colour: [f32; 3]) -> Result<Self, MaterialError> {
        self.colour = channels("base colour", colour, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with another microfacet roughness, `0..=1` (U194).
    pub fn with_roughness(mut self, roughness: f32) -> Result<Self, MaterialError> {
        self.roughness = channel("base roughness", roughness, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with another metallic level, `0..=1` (U194).
    pub fn with_metallic(mut self, metallic: f32) -> Result<Self, MaterialError> {
        self.metallic = channel("base metallic", metallic, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with another index of refraction (U194).
    pub fn with_ior(mut self, ior: f32) -> Result<Self, MaterialError> {
        self.ior = channel("base ior", ior, 1.0, MAX_IOR)?;
        Ok(self)
    }

    /// The same base with another transmission share, `0..=1` (J34).
    pub fn with_transmission(mut self, transmission: f32) -> Result<Self, MaterialError> {
        self.transmission = channel("base transmission", transmission, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with another per-millimetre absorption, linear RGB (J34).
    pub fn with_absorption(mut self, absorption: [f32; 3]) -> Result<Self, MaterialError> {
        self.absorption = channels("base absorption", absorption, 0.0, MAX_ABSORPTION)?;
        Ok(self)
    }

    /// The same base faced with `decor`, or with none for the flat colour alone (U194).
    pub fn with_decor(mut self, decor: Option<Decor>) -> Self {
        self.decor = decor;
        self
    }

    /// The same base with its dielectric specular level, `0..=1`.
    pub fn with_specular(mut self, specular: f32) -> Result<Self, MaterialError> {
        self.specular = channel("base specular", specular, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with an emission colour and strength.
    pub fn with_emission(mut self, colour: [f32; 3], strength: f32) -> Result<Self, MaterialError> {
        self.emission = channels("base emission", colour, 0.0, 1.0)?;
        self.emission_strength = channel("base emission strength", strength, 0.0, MAX_EMISSION_STRENGTH)?;
        Ok(self)
    }

    /// The same base with a sheen layer: weight, roughness and tint.
    pub fn with_sheen(mut self, weight: f32, roughness: f32, tint: [f32; 3]) -> Result<Self, MaterialError> {
        self.sheen = channel("base sheen", weight, 0.0, 1.0)?;
        self.sheen_roughness = channel("base sheen roughness", roughness, 0.0, 1.0)?;
        self.sheen_tint = channels("base sheen tint", tint, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with a bump strength, `0..=1`, read from the decor's luminance.
    pub fn with_bump(mut self, strength: f32) -> Result<Self, MaterialError> {
        self.bump = channel("base bump", strength, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base faced with a tangent-space normal map.
    pub fn with_normal_map(mut self, picture: impl Into<String>, strength: f32) -> Result<Self, MaterialError> {
        self.normal = Some(NormalMap::new(picture, strength)?);
        Ok(self)
    }

    /// The same base faced with an already validated normal map, keeping its own placement (U205).
    pub fn with_normal(mut self, normal: NormalMap) -> Self {
        self.normal = Some(normal);
        self
    }

    /// The same base without its tangent-space normal map (J34).
    pub fn without_normal_map(mut self) -> Self {
        self.normal = None;
        self
    }

    /// The same base with a procedural variation of its roughness.
    ///
    /// The tracer moves the base roughness by up to `strength` of itself across a value-noise
    /// pattern whose cells are `scale` wide; no picture is read.
    pub fn with_roughness_noise(
        mut self,
        pattern: RoughnessPattern,
        strength: f32,
        scale: Length,
    ) -> Result<Self, MaterialError> {
        self.roughness_noise = Some(RoughnessNoise::new(pattern, strength, scale)?);
        Ok(self)
    }

    /// The same base without its procedural roughness variation (J34).
    pub fn without_roughness_noise(mut self) -> Self {
        self.roughness_noise = None;
        self
    }

    /// The procedural variation of the roughness, when the base names one.
    pub const fn roughness_noise(&self) -> Option<RoughnessNoise> {
        self.roughness_noise
    }

    /// The same base with its subsurface scattering weight, `0..=1`.
    pub fn with_subsurface(mut self, subsurface: f32) -> Result<Self, MaterialError> {
        self.subsurface = channel("base subsurface", subsurface, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with its subsurface mean penetration depth, `0..=100 mm`.
    pub fn with_subsurface_radius(mut self, radius: Length) -> Result<Self, MaterialError> {
        if radius < Length::ZERO || radius > MAX_SUBSURFACE_RADIUS {
            return Err(MaterialError::LengthField {
                field: "base subsurface radius",
                value: radius.micrometres(),
                min: 0,
                max: MAX_SUBSURFACE_RADIUS.micrometres(),
            });
        }
        self.subsurface_radius = radius;
        Ok(self)
    }

    /// The same base with its GGX metal anisotropy, `0..=1`.
    pub fn with_anisotropy(mut self, anisotropy: f32) -> Result<Self, MaterialError> {
        self.anisotropy = channel("base anisotropy", anisotropy, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same base with its glass dispersion per-channel index offset, `0..=0.5`.
    pub fn with_dispersion(mut self, dispersion: f32) -> Result<Self, MaterialError> {
        self.dispersion = channel("base dispersion", dispersion, 0.0, MAX_DISPERSION)?;
        Ok(self)
    }

    /// The subsurface scattering weight, `0..=1`.
    pub const fn subsurface(&self) -> f32 {
        self.subsurface
    }

    /// The subsurface mean penetration depth.
    pub const fn subsurface_radius(&self) -> Length {
        self.subsurface_radius
    }

    /// The GGX metal anisotropy, `0..=1`.
    pub const fn anisotropy(&self) -> f32 {
        self.anisotropy
    }

    /// The glass per-channel index offset, `0..=0.5`.
    pub const fn dispersion(&self) -> f32 {
        self.dispersion
    }

    /// Painted or veneered board: opaque, dielectric, as rough as a sample gets.
    ///
    /// The five channels a record usually leaves out are the tracer's own defaults — matte, not
    /// metal, a 1.5 glass index, opaque, and no absorption — so a file that names a colour and a
    /// picture describes a board and not a hole in its own defaults.
    pub fn matte(colour: [f32; 3]) -> Result<Self, MaterialError> {
        Self::new(colour, None, 1.0, 0.0, 1.5, 0.0, [0.0; 3])
    }

    /// The linear RGB albedo the decor multiplies.
    pub const fn colour(&self) -> [f32; 3] {
        self.colour
    }

    /// The picture the base is faced with, or `None` for the flat colour alone.
    pub const fn decor(&self) -> Option<&Decor> {
        self.decor.as_ref()
    }

    /// Microfacet roughness of the base, `0..=1`.
    pub const fn roughness(&self) -> f32 {
        self.roughness
    }

    /// `0` for a dielectric, `1` for a metal.
    pub const fn metallic(&self) -> f32 {
        self.metallic
    }

    /// Index of refraction of the dielectric.
    pub const fn ior(&self) -> f32 {
        self.ior
    }

    /// How much of the beam crosses the base, `0..=1`.
    pub const fn transmission(&self) -> f32 {
        self.transmission
    }

    /// Beer-Lambert extinction inside the base, per millimetre, linear RGB.
    pub const fn absorption(&self) -> [f32; 3] {
        self.absorption
    }

    /// Dielectric specular level, `0..=1`.
    pub const fn specular(&self) -> f32 {
        self.specular
    }

    /// The linear RGB colour the surface emits.
    pub const fn emission(&self) -> [f32; 3] {
        self.emission
    }

    /// The multiplier on [`Self::emission`], `0..=1000`.
    pub const fn emission_strength(&self) -> f32 {
        self.emission_strength
    }

    /// Sheen layer weight, `0..=1`.
    pub const fn sheen(&self) -> f32 {
        self.sheen
    }

    /// Sheen layer roughness, `0..=1`.
    pub const fn sheen_roughness(&self) -> f32 {
        self.sheen_roughness
    }

    /// Sheen layer tint, linear RGB.
    pub const fn sheen_tint(&self) -> [f32; 3] {
        self.sheen_tint
    }

    /// Bump strength read from the decor's luminance, `0..=1`.
    pub const fn bump(&self) -> f32 {
        self.bump
    }

    /// The tangent-space normal map, when the base names one.
    pub const fn normal_map(&self) -> Option<&NormalMap> {
        self.normal.as_ref()
    }
}

/// The coat: one clear dielectric layer over the base, which is what a lacquer is (ADR 0243).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coat {
    weight: f32,
    gloss: f32,
    ior: f32,
    tint: [f32; 3],
    anisotropy: f32,
}

impl Coat {
    /// The default index of refraction of a clear coat: the glass index a lacquer reads as.
    pub const IOR: f32 = 1.5;

    /// A coat of `weight` in `0..=1`, glossed `gloss` percent, with its own `ior`.
    ///
    /// The gloss is the number a workshop says — 90 % is a lacquer, 50 % is a satin — and the
    /// renderer derives its roughness from it once, where a record becomes a frame, so the shader
    /// never sees a percent (ADR 0243).
    pub fn new(weight: f32, gloss: f32, ior: f32) -> Result<Self, MaterialError> {
        Ok(Self {
            weight: channel("coat weight", weight, 0.0, 1.0)?,
            gloss: channel("coat gloss", gloss, 0.0, 100.0)?,
            ior: channel("coat ior", ior, 1.0, MAX_IOR)?,
            tint: [1.0; 3],
            anisotropy: 0.0,
        })
    }

    /// The same coat with another weight, `0..=1` (U194).
    pub fn with_weight(mut self, weight: f32) -> Result<Self, MaterialError> {
        self.weight = channel("coat weight", weight, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same coat with another gloss in percent, `0..=100` (U194).
    pub fn with_gloss(mut self, gloss: f32) -> Result<Self, MaterialError> {
        self.gloss = channel("coat gloss", gloss, 0.0, 100.0)?;
        Ok(self)
    }

    /// The same coat with another index of refraction (U194).
    pub fn with_ior(mut self, ior: f32) -> Result<Self, MaterialError> {
        self.ior = channel("coat ior", ior, 1.0, MAX_IOR)?;
        Ok(self)
    }

    /// The same coat with its tint in linear RGB, `0..=1` per channel.
    pub fn with_tint(mut self, tint: [f32; 3]) -> Result<Self, MaterialError> {
        self.tint = channels("coat tint", tint, 0.0, 1.0)?;
        Ok(self)
    }

    /// The same coat with its GGX anisotropy, `0..=1`.
    pub fn with_anisotropy(mut self, anisotropy: f32) -> Result<Self, MaterialError> {
        self.anisotropy = channel("coat anisotropy", anisotropy, 0.0, 1.0)?;
        Ok(self)
    }

    /// A full coat at `gloss` percent and the default index.
    pub fn glossed(gloss: f32) -> Result<Self, MaterialError> {
        Self::new(1.0, gloss, Self::IOR)
    }

    /// How much of the surface the coat covers, `0..=1`.
    pub const fn weight(&self) -> f32 {
        self.weight
    }

    /// The gloss in percent, `0..=100`.
    pub const fn gloss(&self) -> f32 {
        self.gloss
    }

    /// The coat's own index of refraction.
    pub const fn ior(&self) -> f32 {
        self.ior
    }

    /// The coat's linear RGB tint.
    pub const fn tint(&self) -> [f32; 3] {
        self.tint
    }

    /// The coat's GGX anisotropy, `0..=1`.
    pub const fn anisotropy(&self) -> f32 {
        self.anisotropy
    }
}

/// One material: a stable id, the name a person reads, and the surface it describes.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    id: MaterialId,
    name: String,
    kind: MaterialKind,
    group: Option<String>,
    base: Option<Base>,
    coat: Option<Coat>,
    light: Option<Light>,
    emboss: Option<Emboss>,
}

impl Material {
    /// The material `id` named `name`, made of `base` and at most one `coat`.
    ///
    /// A record with neither is refused: it would draw nothing, and a shop that names a material
    /// expects to see it. A coat alone is a finish — a lacquer — and a base alone is a veneer, a
    /// paint or a metal (ADR 0243, O18).
    pub fn new(
        id: MaterialId,
        name: impl Into<String>,
        base: Option<Base>,
        coat: Option<Coat>,
    ) -> Result<Self, MaterialError> {
        let name = name.into();
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(MaterialError::NameEmpty);
        }
        if trimmed.chars().count() > MAX_NAME_CHARS {
            return Err(MaterialError::NameTooLong { name });
        }
        if base.is_none() && coat.is_none() {
            return Err(MaterialError::NoSurface);
        }
        Ok(Self { id, name, kind: MaterialKind::Surface, group: None, base, coat, light: None, emboss: None })
    }

    /// A Light asset under `name`: an emission-only material carrying `light` and no base or coat
    /// (ADR 0319, Y18).
    pub fn light(id: MaterialId, name: impl Into<String>, light: Light) -> Result<Self, MaterialError> {
        let name = name.into();
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(MaterialError::NameEmpty);
        }
        if trimmed.chars().count() > MAX_NAME_CHARS {
            return Err(MaterialError::NameTooLong { name });
        }
        Ok(Self {
            id,
            name,
            kind: MaterialKind::Light,
            group: None,
            base: None,
            coat: None,
            light: Some(light),
            emboss: None,
        })
    }

    /// The procedural emboss the record's surface carries, or `None` (Y19).
    pub const fn emboss(&self) -> Option<&Emboss> {
        self.emboss.as_ref()
    }

    /// The same record with `emboss` over its surface, or without one when `None`; a Light refuses
    /// an emboss because it emits and does not shade (Y19).
    pub fn with_emboss(mut self, emboss: Option<Emboss>) -> Result<Self, MaterialError> {
        if emboss.is_some() && self.is_light() {
            return Err(MaterialError::EmbossOnLight);
        }
        if let Some(emboss) = &emboss {
            emboss.validated()?;
        }
        self.emboss = emboss;
        Ok(self)
    }

    /// The emission controls of a Light asset, or `None` for a shaded Surface.
    pub const fn light_block(&self) -> Option<&Light> {
        self.light.as_ref()
    }

    /// Whether this record is the emission-only Light type.
    pub const fn is_light(&self) -> bool {
        matches!(self.kind, MaterialKind::Light)
    }

    /// The record's asset type, chosen at creation and never switched in an inspector.
    pub const fn kind(&self) -> MaterialKind {
        self.kind
    }

    /// The same record renamed; an empty or blank name is refused as for a new record.
    pub fn with_name(mut self, name: impl Into<String>) -> Result<Self, MaterialError> {
        let name = name.into();
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(MaterialError::NameEmpty);
        }
        if trimmed.chars().count() > MAX_NAME_CHARS {
            return Err(MaterialError::NameTooLong { name });
        }
        self.name = trimmed.to_owned();
        Ok(self)
    }

    /// The same record over another base, validating that a surface remains.
    pub fn with_base(mut self, base: Option<Base>) -> Result<Self, MaterialError> {
        if base.is_none() && self.coat.is_none() && self.light.is_none() {
            return Err(MaterialError::NoSurface);
        }
        self.base = base;
        Ok(self)
    }

    /// The same record with another light block; only a Light record carries one.
    pub fn with_light(mut self, light: Light) -> Result<Self, MaterialError> {
        if self.kind != MaterialKind::Light {
            return Err(MaterialError::SurfaceWithLight);
        }
        self.light = Some(light);
        Ok(self)
    }

    /// The same record as `kind`; a Light record needs its light block and carries no base or coat.
    pub fn with_kind(mut self, kind: MaterialKind) -> Result<Self, MaterialError> {
        match kind {
            MaterialKind::Light => {
                if self.light.is_none() || self.base.is_some() || self.coat.is_some() {
                    return Err(MaterialError::LightShape);
                }
            }
            MaterialKind::Surface => {
                if self.light.is_some() {
                    return Err(MaterialError::SurfaceWithLight);
                }
            }
        }
        self.kind = kind;
        Ok(self)
    }

    /// The base alone, under `name`: a board, a paint, a metal or a patina.
    pub fn of_base(id: MaterialId, name: impl Into<String>, base: Base) -> Result<Self, MaterialError> {
        Self::new(id, name, Some(base), None)
    }

    /// The same record under another id, for the catalog's merged view of several libraries.
    pub(crate) fn renumbered(&self, id: MaterialId) -> Self {
        let mut copy = self.clone();
        copy.id = id;
        copy
    }

    /// The library's stable name.
    pub const fn id(&self) -> MaterialId {
        self.id
    }

    /// The name a person reads.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The folder this record is listed under, or `None` when it has none.
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    /// The same record filed under `group`; an empty or blank name clears the folder.
    pub fn with_group(mut self, group: impl Into<String>) -> Result<Self, MaterialError> {
        let group = group.into();
        let trimmed = group.trim();
        if trimmed.is_empty() {
            self.group = None;
            return Ok(self);
        }
        if trimmed.chars().count() > MAX_GROUP_CHARS {
            return Err(MaterialError::GroupTooLong { group });
        }
        self.group = Some(trimmed.to_owned());
        Ok(self)
    }

    /// What the part is made of, or `None` for a finish that is only a coat.
    pub const fn base(&self) -> Option<&Base> {
        self.base.as_ref()
    }

    /// The coat over the base, or `None` for a surface with no finish.
    pub const fn coat(&self) -> Option<&Coat> {
        self.coat.as_ref()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)]

    use super::*;

    fn id(value: u32) -> MaterialId {
        MaterialId::new(value).expect("a non-zero id")
    }

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    #[test]
    fn a_decor_must_cover_a_board_and_stay_inside_its_folder() {
        let covers = millimetres(600);
        let decor = Decor::new("textures/oak.png", covers, Turns::ACROSS).expect("a decor");
        assert_eq!(decor.covers(), covers);
        assert_eq!(decor.direction(), DecorDirection::AlongWidth);
        assert_eq!(Decor::new("  ", covers, Turns::ALONG).err(), Some(MaterialError::PictureEmpty));
        assert_eq!(
            Decor::new("../elsewhere/oak.png", covers, Turns::ALONG).err(),
            Some(MaterialError::PictureOutside { picture: "../elsewhere/oak.png".to_owned() })
        );
        assert_eq!(
            Decor::new("/abs/oak.png", covers, Turns::ALONG).err(),
            Some(MaterialError::PictureOutside { picture: "/abs/oak.png".to_owned() })
        );
        assert_eq!(
            Decor::new("textures/oak.png", millimetres(0), Turns::ALONG).err(),
            Some(MaterialError::Covers { covers: millimetres(0) })
        );
        assert_eq!(Turns::new(4), None, "a file names a turn, not a count modulo four");
        assert_eq!(Turns::new(3).map(Turns::get), Some(3));
    }

    #[test]
    fn a_channel_outside_its_range_names_the_field_and_the_range() {
        let error = Base::new([0.5; 3], None, 2.5, 0.0, 1.5, 0.0, [0.0; 3]).expect_err("roughness past one");
        assert_eq!(error, MaterialError::Field { field: "base roughness", value: 2.5, min: 0.0, max: 1.0 });
        let text = error.to_string();
        assert!(text.contains("base roughness") && text.contains("2.5"), "the sentence is for a person: {text}");
        // Not a number is not a value either.
        assert!(Base::matte([f32::NAN, 0.0, 0.0]).is_err());
        assert!(Base::new([0.5; 3], None, 0.5, 0.0, 0.8, 0.0, [0.0; 3]).is_err(), "an index below air");
        assert!(Coat::new(1.0, 120.0, 1.5).is_err(), "a gloss is a percent");
        assert_eq!(Coat::glossed(90.0).map(|coat| coat.gloss()), Ok(90.0));
        assert!(Base::new([0.5; 3], None, 0.5, 0.0, 1.5, 0.0, [-1.0; 3]).is_err(), "absorption cannot be negative");
    }

    #[test]
    fn each_surface_channel_refuses_an_out_of_range_value_by_field_name() {
        let base = || Base::matte([0.5; 3]).expect("a board");
        let ior = base().with_ior(0.5).expect_err("ior below one");
        assert!(matches!(ior, MaterialError::Field { field: "base ior", .. }), "{ior}");
        let specular = base().with_specular(1.5).expect_err("specular past one");
        assert!(matches!(specular, MaterialError::Field { field: "base specular", .. }), "{specular}");
        let bump = base().with_bump(-0.1).expect_err("negative bump");
        assert!(matches!(bump, MaterialError::Field { field: "base bump", .. }), "{bump}");
        let sheen = base().with_sheen(1.5, 0.5, [1.0; 3]).expect_err("sheen past one");
        assert!(matches!(sheen, MaterialError::Field { field: "base sheen", .. }), "{sheen}");
        let normal = base().with_normal_map("textures/n.png", 2.5).expect_err("normal strength past two");
        assert!(matches!(normal, MaterialError::Field { field: "normal strength", .. }), "{normal}");
        assert!(Base::new([0.5; 3], None, 0.5, 0.0, 1.5, 0.0, [-0.5, 0.0, 0.0]).is_err(), "negative absorption");
        let coat = Coat::new(1.0, 70.0, 0.8).expect_err("coat ior below one");
        assert!(matches!(coat, MaterialError::Field { field: "coat ior", .. }), "{coat}");
        let direction = DecorDirection::angle(Degrees::from_millidegrees(360_000)).expect_err("360 is out");
        assert!(matches!(direction, MaterialError::Direction { millidegrees: 360_000 }), "{direction}");
    }

    #[test]
    fn a_record_that_describes_no_surface_is_refused() {
        assert_eq!(Material::new(id(1), "Oak", None, None).err(), Some(MaterialError::NoSurface));
        assert_eq!(
            Material::new(id(1), "  ", None, Some(Coat::glossed(90.0).expect("a coat"))).err(),
            Some(MaterialError::NameEmpty)
        );
        let lacquer = Material::new(id(2), "Lacquer 90", None, Some(Coat::glossed(90.0).expect("a coat")));
        assert!(lacquer.is_ok(), "a finish is a coat and no base");
        let veneer = Material::of_base(id(3), "Veneer oak", Base::matte([0.6, 0.45, 0.25]).expect("a board"));
        assert!(veneer.is_ok(), "a veneer is a base and no coat");
    }
}
