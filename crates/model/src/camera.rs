//! Authored camera objects: projection, clipping range and the active camera link.
//!
//! A camera is document data, not a viewport: the user adds one, places it and chooses it as the
//! active camera. The viewport keeps its own navigation state ([ADR 0036]).
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md

use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::{Id, PivotLocal, Placement, Properties, PropertyError, PropertyValue};

/// How an authored camera projects the scene.
///
/// A perspective camera stores its vertical field of view; an orthographic camera stores the
/// visible height in its local frame. Both are document data: switching projection is a property
/// of the camera object, not of the viewport ([ADR 0036]).
///
/// [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CameraProjection {
    /// A perspective view with a vertical field of view.
    Perspective {
        /// Vertical field of view, validated to 1°–179°.
        fov_y: Degrees,
    },
    /// An orthographic view showing a fixed height.
    Orthographic {
        /// Visible height in the camera's local frame, positive.
        height: Length,
    },
}

impl CameraProjection {
    /// The default perspective projection: 50° vertically.
    pub const DEFAULT: Self = Self::Perspective { fov_y: Degrees::from_millidegrees(50_000) };

    /// Whether the projection parameters are inside their accepted ranges.
    pub fn is_valid(&self) -> bool {
        match *self {
            Self::Perspective { fov_y } => (CameraNode::MIN_FOV.millidegrees()..=CameraNode::MAX_FOV.millidegrees())
                .contains(&fov_y.millidegrees()),
            Self::Orthographic { height } => {
                height.is_positive() && height.micrometres() <= CameraNode::MAX_ORTHOGRAPHIC_HEIGHT.micrometres()
            }
        }
    }
}

/// The pixel frame an authored camera carries: the width and height the render place resets its
/// picture size to, and the frame a saved scene remembers.
///
/// The limits are the final render's own (16 to 8192 pixels a side and at most 16 megapixels), written
/// here so a camera cannot hold a frame the renderer refuses; the model is the document's validator
/// and does not depend on the renderer crate (`AGENTS.md` §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraSize {
    width: u32,
    height: u32,
}

impl CameraSize {
    /// Smallest accepted side, in pixels.
    pub const MIN_SIDE: u32 = 16;
    /// Largest accepted side, in pixels.
    pub const MAX_SIDE: u32 = 8192;
    /// Largest accepted frame, in pixels.
    pub const MAX_PIXELS: u64 = 16_000_000;
    /// The frame a camera is born with: full high definition, the screen a maker works on.
    pub const DEFAULT: Self = Self { width: 1920, height: 1080 };

    /// Creates a frame after checking both sides and the pixel cap.
    pub fn new(width: u32, height: u32) -> Result<Self, CameraError> {
        let size = Self { width, height };
        if !size.is_valid() {
            return Err(CameraError::InvalidSize);
        }
        Ok(size)
    }

    /// Whether both sides are inside their range and the pixel count inside its cap.
    pub fn is_valid(self) -> bool {
        (Self::MIN_SIDE..=Self::MAX_SIDE).contains(&self.width)
            && (Self::MIN_SIDE..=Self::MAX_SIDE).contains(&self.height)
            && u64::from(self.width) * u64::from(self.height) <= Self::MAX_PIXELS
    }

    /// The frame's width, in pixels.
    pub const fn width(self) -> u32 {
        self.width
    }

    /// The frame's height, in pixels.
    pub const fn height(self) -> u32 {
        self.height
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CameraProjectionWire {
    kind: ProjectionKindWire,
    #[serde(default)]
    fov_y: Option<Degrees>,
    #[serde(default)]
    height: Option<Length>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ProjectionKindWire {
    Perspective,
    Orthographic,
}

impl<'de> Deserialize<'de> for CameraProjection {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = CameraProjectionWire::deserialize(deserializer)?;
        match (wire.kind, wire.fov_y, wire.height) {
            (ProjectionKindWire::Perspective, Some(fov_y), None) => Ok(Self::Perspective { fov_y }),
            (ProjectionKindWire::Orthographic, None, Some(height)) => Ok(Self::Orthographic { height }),
            (ProjectionKindWire::Perspective, _, _) => {
                Err(de::Error::custom("a perspective camera needs exactly the field `fov_y`"))
            }
            (ProjectionKindWire::Orthographic, _, _) => {
                Err(de::Error::custom("an orthographic camera needs exactly the field `height`"))
            }
        }
    }
}

/// The lens an authored camera carries, or the pinhole it is born with.
///
/// A camera in a photograph is its lens: the aperture decides how much of the picture is sharp, and
/// the focus distance decides where. Both are the document's own lengths, so a saved scene renders
/// the picture its author framed, from the window, the command line and the assistant alike
/// (ADR 0249). A radius of zero is a pinhole — the camera every scene had before there was a lens —
/// and then the focus is a number nothing reads. The sensor height is the film the lens forms the
/// picture on: the renderer needs only the aperture and the field of view, and the height lets the
/// card show focal length and f-stop beside them (ADR 0350).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraLens {
    /// The radius of the aperture in the document's units; zero is a pinhole.
    aperture: Length,
    /// The distance from the eye to the plane the lens focuses on, in the document's units.
    focus: Length,
    /// The vertical film height in the document's units that focal length is read against.
    sensor_height: Length,
}

impl CameraLens {
    /// A pinhole: no aperture, the default focus and full-frame film height.
    pub const PINHOLE: Self = Self {
        aperture: Length::ZERO,
        focus: CameraNode::DEFAULT_FOCUS,
        sensor_height: CameraNode::DEFAULT_SENSOR_HEIGHT,
    };

    /// Creates a lens with full-frame film height, checking the aperture and the focus.
    pub fn new(aperture: Length, focus: Length) -> Result<Self, CameraError> {
        Self::with_sensor_height(aperture, focus, CameraNode::DEFAULT_SENSOR_HEIGHT)
    }

    /// Creates a lens after checking the aperture, the focus and the film height.
    pub fn with_sensor_height(aperture: Length, focus: Length, sensor_height: Length) -> Result<Self, CameraError> {
        if !valid_aperture(aperture) || !valid_focus(focus) || !valid_sensor(sensor_height) {
            return Err(CameraError::InvalidLens);
        }
        Ok(Self { aperture, focus, sensor_height })
    }

    /// The aperture radius in the document's units; zero is a pinhole.
    pub const fn aperture(self) -> Length {
        self.aperture
    }

    /// The distance the lens focuses at, in the document's units.
    pub const fn focus(self) -> Length {
        self.focus
    }

    /// The vertical film height focal length is read against, in the document's units.
    pub const fn sensor_height(self) -> Length {
        self.sensor_height
    }

    /// Whether the lens is a pinhole, which renders everything sharp.
    pub const fn is_pinhole(self) -> bool {
        self.aperture.micrometres() <= 0
    }
}

/// Whether a lens is inside its ranges, which the project's command reads too.
pub(crate) fn valid_lens(lens: CameraLens) -> bool {
    valid_aperture(lens.aperture) && valid_focus(lens.focus) && valid_sensor(lens.sensor_height)
}

fn valid_aperture(aperture: Length) -> bool {
    (Length::ZERO..=CameraNode::MAX_APERTURE).contains(&aperture)
}

fn valid_focus(focus: Length) -> bool {
    (CameraNode::MIN_FOCUS..=CameraNode::MAX_FOCUS).contains(&focus)
}

fn valid_sensor(sensor_height: Length) -> bool {
    (CameraNode::MIN_SENSOR_HEIGHT..=CameraNode::MAX_SENSOR_HEIGHT).contains(&sensor_height)
}

/// A named camera or phone lens preset: the photographic numbers a maker starts from.
///
/// The table is plain data, not document state: applying a preset writes the camera's own
/// projection, lens and frame size through the existing commands, and a different manual value
/// simply stops matching any row. The numbers are rounded public photographic facts (full-frame,
/// APS-C, phone-class sensors and their common focal lengths), written here rather than copied from
/// any catalogue or asset (U228).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPreset {
    /// Stable slug used by tests and search keywords, never shown as a label.
    pub id: &'static str,
    /// The user-visible model and lens name (a product noun, kept in its own spelling).
    pub name: &'static str,
    /// Extra search words: format, lens and brand family.
    pub keywords: &'static str,
    /// The vertical film height in the document's units.
    pub sensor_height: Length,
    /// The lens focal length in the document's units.
    pub focal_length: Length,
    /// The aperture f-number (`N = f / (2a)`), dimensionless and positive.
    pub fstop: f64,
    /// The default subject distance the preset focuses at, in the document's units.
    pub focus: Length,
    /// The frame width in pixels, validated by [`CameraSize`].
    pub width: u32,
    /// The frame height in pixels, validated by [`CameraSize`].
    pub height: u32,
}

impl CameraPreset {
    /// The perspective projection this preset's focal length and sensor form.
    pub fn projection(&self) -> Result<CameraProjection, CameraError> {
        let sensor = self.sensor_height.millimetres_f64();
        let focal = self.focal_length.millimetres_f64();
        if !focal.is_finite() || focal <= 0.0 || !sensor.is_finite() || sensor <= 0.0 {
            return Err(CameraError::InvalidProjection);
        }
        let degrees = 2.0 * (sensor * 0.5 / focal).atan().to_degrees();
        if !degrees.is_finite() || !(1.0..=179.0).contains(&degrees) {
            return Err(CameraError::InvalidProjection);
        }
        let projection =
            CameraProjection::Perspective { fov_y: Degrees::from_millidegrees((degrees * 1_000.0).round() as i64) };
        projection.is_valid().then_some(projection).ok_or(CameraError::InvalidProjection)
    }

    /// The lens this preset's f-stop, focal length, sensor and focus form.
    pub fn lens(&self) -> Result<CameraLens, CameraError> {
        if !self.fstop.is_finite() || self.fstop <= 0.0 {
            return Err(CameraError::InvalidLens);
        }
        let aperture = Length::from_millimetres_f64(self.focal_length.millimetres_f64() / (2.0 * self.fstop))
            .ok_or(CameraError::InvalidLens)?;
        CameraLens::with_sensor_height(aperture, self.focus, self.sensor_height)
    }

    /// The pixel frame the preset renders at.
    pub fn size(&self) -> Result<CameraSize, CameraError> {
        CameraSize::new(self.width, self.height)
    }
}

/// Builds a length in whole millimetres for the preset table.
const fn preset_mm(millimetres: i64) -> Length {
    Length::from_micrometres(millimetres * 1_000)
}

/// The built-in camera and phone lens presets, in the order the card lists them.
///
/// The values are rounded to the nearest whole millimetre for lengths and one decimal for the
/// f-number; each is checked by [`CameraPreset::projection`], [`CameraPreset::lens`] and
/// [`CameraPreset::size`] in the tests below, so a preset never leaves the model's bounds.
pub const PRESETS: &[CameraPreset] = &[
    CameraPreset {
        id: "sony-a7-iv-50",
        name: "Sony A7 IV · 50 mm f/1.8",
        keywords: "sony full frame mirrorless standard",
        sensor_height: preset_mm(24),
        focal_length: preset_mm(50),
        fstop: 1.8,
        focus: preset_mm(1_200),
        width: 4_500,
        height: 3_000,
    },
    CameraPreset {
        id: "sony-a7-iv-85",
        name: "Sony A7 IV · 85 mm f/1.8",
        keywords: "sony full frame mirrorless portrait",
        sensor_height: preset_mm(24),
        focal_length: preset_mm(85),
        fstop: 1.8,
        focus: preset_mm(1_500),
        width: 4_500,
        height: 3_000,
    },
    CameraPreset {
        id: "canon-r6-24",
        name: "Canon EOS R6 · 24 mm f/2.8",
        keywords: "canon full frame mirrorless wide",
        sensor_height: preset_mm(24),
        focal_length: preset_mm(24),
        fstop: 2.8,
        focus: preset_mm(1_200),
        width: 4_500,
        height: 3_000,
    },
    CameraPreset {
        id: "nikon-z7-35",
        name: "Nikon Z7 II · 35 mm f/1.8",
        keywords: "nikon full frame mirrorless reportage",
        sensor_height: preset_mm(24),
        focal_length: preset_mm(35),
        fstop: 1.8,
        focus: preset_mm(1_200),
        width: 4_500,
        height: 3_000,
    },
    CameraPreset {
        id: "fujifilm-xt5-35",
        name: "Fujifilm X-T5 · 35 mm f/1.4",
        keywords: "fujifilm aps-c mirrorless",
        sensor_height: preset_mm(16),
        focal_length: preset_mm(35),
        fstop: 1.4,
        focus: preset_mm(1_200),
        width: 4_500,
        height: 3_000,
    },
    CameraPreset {
        id: "micro-four-thirds-25",
        name: "Micro Four Thirds · 25 mm f/1.8",
        keywords: "m43 micro four thirds mirrorless",
        sensor_height: preset_mm(13),
        focal_length: preset_mm(25),
        fstop: 1.8,
        focus: preset_mm(1_200),
        width: 4_500,
        height: 3_375,
    },
    CameraPreset {
        id: "medium-format-80",
        name: "Medium format · 80 mm f/2.8",
        keywords: "medium format studio portrait",
        sensor_height: preset_mm(33),
        focal_length: preset_mm(80),
        fstop: 2.8,
        focus: preset_mm(1_200),
        width: 4_500,
        height: 3_375,
    },
    CameraPreset {
        id: "iphone-15-main-26",
        name: "iPhone 15 · 26 mm f/1.6",
        keywords: "phone apple iphone main wide",
        sensor_height: preset_mm(10),
        focal_length: preset_mm(7),
        fstop: 1.6,
        focus: preset_mm(1_000),
        width: 4_000,
        height: 3_000,
    },
    CameraPreset {
        id: "iphone-15-ultrawide-13",
        name: "iPhone 15 · 13 mm f/2.4",
        keywords: "phone apple iphone ultra wide ultrawide",
        sensor_height: preset_mm(10),
        focal_length: preset_mm(2),
        fstop: 2.4,
        focus: preset_mm(1_000),
        width: 4_000,
        height: 3_000,
    },
    CameraPreset {
        id: "iphone-15-tele-77",
        name: "iPhone 15 · 77 mm f/2.8",
        keywords: "phone apple iphone telephoto zoom",
        sensor_height: preset_mm(10),
        focal_length: preset_mm(21),
        fstop: 2.8,
        focus: preset_mm(1_500),
        width: 4_000,
        height: 3_000,
    },
    CameraPreset {
        id: "pixel-8-main-25",
        name: "Google Pixel 8 · 25 mm f/1.7",
        keywords: "phone google pixel main wide",
        sensor_height: preset_mm(10),
        focal_length: preset_mm(10),
        fstop: 1.7,
        focus: preset_mm(1_000),
        width: 4_000,
        height: 3_000,
    },
    CameraPreset {
        id: "gopro-hero-12",
        name: "GoPro HERO12 · 12 mm f/2.8",
        keywords: "action camera gopro wide sport",
        sensor_height: preset_mm(5),
        focal_length: preset_mm(3),
        fstop: 2.8,
        focus: preset_mm(1_000),
        width: 4_000,
        height: 2_250,
    },
];

/// The preset with `id`, or `None` when no row carries that slug.
pub fn preset(id: &str) -> Option<&'static CameraPreset> {
    PRESETS.iter().find(|preset| preset.id == id)
}

/// The smallest accepted coefficient of a camera look's colour matrix.
pub const LOOK_MATRIX_MIN: f32 = -2.0;
/// The largest accepted coefficient of a camera look's colour matrix.
pub const LOOK_MATRIX_MAX: f32 = 2.0;
/// The number of control points in a camera look's tone curve.
pub const LOOK_TONE_POINTS: usize = 5;
/// The largest accepted start radius of a camera look's vignette, in normalised frame radius.
pub const LOOK_VIGNETTE_RADIUS_MAX: f32 = 0.95;
/// The smallest accepted falloff exponent of a camera look's vignette.
pub const LOOK_VIGNETTE_FALLOFF_MIN: f32 = 0.5;
/// The largest accepted falloff exponent of a camera look's vignette.
pub const LOOK_VIGNETTE_FALLOFF_MAX: f32 = 4.0;
/// The largest accepted luminance grain amplitude of a camera look.
pub const LOOK_GRAIN_LUMINANCE_MAX: f32 = 0.2;
/// The largest accepted chroma grain amplitude of a camera look.
pub const LOOK_GRAIN_CHROMA_MAX: f32 = 0.2;
/// The smallest accepted grain cell size of a camera look.
pub const LOOK_GRAIN_SIZE_MIN: f32 = 0.25;
/// The largest accepted grain cell size of a camera look.
pub const LOOK_GRAIN_SIZE_MAX: f32 = 4.0;
/// The largest accepted label length of a camera look, in characters.
pub const LOOK_LABEL_MAX_CHARS: usize = 64;

const fn identity_matrix() -> [f32; 9] {
    [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
}

const fn identity_tone() -> [f32; LOOK_TONE_POINTS] {
    [0.0, 0.25, 0.5, 0.75, 1.0]
}

const fn unit_transmission() -> f32 {
    1.0
}

const fn default_grain_size() -> f32 {
    1.0
}

/// A camera look's radial vignette, in normalised frame radius from the centre to a corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraLookVignette {
    #[serde(default)]
    strength: f32,
    #[serde(default = "default_vignette_radius")]
    radius: f32,
    #[serde(default = "default_vignette_falloff")]
    falloff: f32,
}

const fn default_vignette_radius() -> f32 {
    0.5
}

const fn default_vignette_falloff() -> f32 {
    2.0
}

impl Default for CameraLookVignette {
    fn default() -> Self {
        Self { strength: 0.0, radius: 0.5, falloff: 2.0 }
    }
}

impl CameraLookVignette {
    /// The neutral vignette: no falloff.
    pub const NONE: Self = Self { strength: 0.0, radius: 0.5, falloff: 2.0 };

    /// Creates a vignette after checking its strength, start radius and falloff.
    pub fn new(strength: f32, radius: f32, falloff: f32) -> Result<Self, CameraError> {
        let vignette = Self { strength, radius, falloff };
        if !vignette.is_valid() {
            return Err(CameraError::InvalidLook);
        }
        Ok(vignette)
    }

    /// Whether every number is finite and inside its range.
    pub fn is_valid(self) -> bool {
        self.strength.is_finite()
            && (0.0..=1.0).contains(&self.strength)
            && self.radius.is_finite()
            && (0.0..=LOOK_VIGNETTE_RADIUS_MAX).contains(&self.radius)
            && self.falloff.is_finite()
            && (LOOK_VIGNETTE_FALLOFF_MIN..=LOOK_VIGNETTE_FALLOFF_MAX).contains(&self.falloff)
    }

    /// The vignette strength, zero to one.
    pub const fn strength(self) -> f32 {
        self.strength
    }

    /// The normalised radius where the falloff starts.
    pub const fn radius(self) -> f32 {
        self.radius
    }

    /// The falloff exponent.
    pub const fn falloff(self) -> f32 {
        self.falloff
    }
}

/// A camera look's deterministic sensor grain, applied in display-referred values after denoise.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraLookGrain {
    #[serde(default)]
    luminance: f32,
    #[serde(default)]
    chroma: f32,
    #[serde(default = "default_grain_size")]
    size: f32,
}

impl Default for CameraLookGrain {
    fn default() -> Self {
        Self { luminance: 0.0, chroma: 0.0, size: 1.0 }
    }
}

impl CameraLookGrain {
    /// The neutral grain: no noise.
    pub const NONE: Self = Self { luminance: 0.0, chroma: 0.0, size: 1.0 };

    /// Creates grain after checking its amplitudes and cell size.
    pub fn new(luminance: f32, chroma: f32, size: f32) -> Result<Self, CameraError> {
        let grain = Self { luminance, chroma, size };
        if !grain.is_valid() {
            return Err(CameraError::InvalidLook);
        }
        Ok(grain)
    }

    /// Whether every number is finite and inside its range.
    pub fn is_valid(self) -> bool {
        self.luminance.is_finite()
            && (0.0..=LOOK_GRAIN_LUMINANCE_MAX).contains(&self.luminance)
            && self.chroma.is_finite()
            && (0.0..=LOOK_GRAIN_CHROMA_MAX).contains(&self.chroma)
            && self.size.is_finite()
            && (LOOK_GRAIN_SIZE_MIN..=LOOK_GRAIN_SIZE_MAX).contains(&self.size)
    }

    /// The luminance grain amplitude, zero to 0.2.
    pub const fn luminance(self) -> f32 {
        self.luminance
    }

    /// The chroma grain amplitude, zero to 0.2.
    pub const fn chroma(self) -> f32 {
        self.chroma
    }

    /// The grain cell size in pixels.
    pub const fn size(self) -> f32 {
        self.size
    }
}

/// The optional physical body/lens look of an authored camera (U241).
///
/// The look is a finishing layer kept separate from the camera's optical geometry: a colour matrix
/// (CFA/body rendering bias), a five-point tone curve, a radial vignette, a lens transmission ratio
/// `tau` (T-stop = f / sqrt(tau), never affecting depth of field) and deterministic display-referred
/// grain. The default is the identity look, so a camera without a look renders the picture it always
/// did. All values are the scene's own data; the built-in profiles are generic clean-room looks, not
/// manufacturer tables.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraLook {
    #[serde(default = "identity_matrix")]
    matrix: [f32; 9],
    #[serde(default = "identity_tone")]
    tone: [f32; LOOK_TONE_POINTS],
    #[serde(default)]
    vignette: CameraLookVignette,
    #[serde(default = "unit_transmission")]
    transmission: f32,
    #[serde(default)]
    grain: CameraLookGrain,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
}

impl Default for CameraLook {
    fn default() -> Self {
        Self {
            matrix: identity_matrix(),
            tone: identity_tone(),
            vignette: CameraLookVignette::NONE,
            transmission: 1.0,
            grain: CameraLookGrain::NONE,
            label: None,
        }
    }
}

impl CameraLook {
    /// The identity look: every stage is neutral and the render is unchanged.
    pub const IDENTITY: Self = Self {
        matrix: identity_matrix(),
        tone: identity_tone(),
        vignette: CameraLookVignette::NONE,
        transmission: 1.0,
        grain: CameraLookGrain::NONE,
        label: None,
    };

    /// Creates a look after checking every channel.
    pub fn new(
        matrix: [f32; 9],
        tone: [f32; LOOK_TONE_POINTS],
        vignette: CameraLookVignette,
        transmission: f32,
        grain: CameraLookGrain,
    ) -> Result<Self, CameraError> {
        let look = Self { matrix, tone, vignette, transmission, grain, label: None };
        look.validate()?;
        Ok(look)
    }

    /// The same look with a provenance label (the generic profile slug it was applied from).
    pub fn with_label(mut self, label: impl Into<String>) -> Result<Self, CameraError> {
        self.label = Some(label.into());
        self.validate()?;
        Ok(self)
    }

    /// Checks every channel and the optional label.
    pub fn validate(&self) -> Result<(), CameraError> {
        if self.matrix.iter().any(|value| !value.is_finite() || !(LOOK_MATRIX_MIN..=LOOK_MATRIX_MAX).contains(value)) {
            return Err(CameraError::InvalidLook);
        }
        if self.tone.iter().any(|value| !value.is_finite() || !(0.0..=1.0).contains(value)) {
            return Err(CameraError::InvalidLook);
        }
        if self.tone.windows(2).any(|pair| pair[1] < pair[0]) {
            return Err(CameraError::InvalidLook);
        }
        if !self.vignette.is_valid() || !self.grain.is_valid() {
            return Err(CameraError::InvalidLook);
        }
        if !self.transmission.is_finite() || self.transmission <= 0.0 || self.transmission > 1.0 {
            return Err(CameraError::InvalidLook);
        }
        if let Some(label) = &self.label {
            let trimmed = label.trim();
            if trimmed.is_empty()
                || trimmed.chars().count() > LOOK_LABEL_MAX_CHARS
                || trimmed.chars().any(char::is_control)
            {
                return Err(CameraError::InvalidLook);
            }
        }
        Ok(())
    }

    /// Whether the look is valid.
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }

    /// Whether every stage is neutral, which is the identity path.
    pub fn is_identity(&self) -> bool {
        self.matrix == identity_matrix()
            && self.tone == identity_tone()
            && self.vignette == CameraLookVignette::NONE
            && self.transmission == 1.0
            && self.grain == CameraLookGrain::NONE
    }

    /// The linear colour matrix, row-major.
    pub const fn matrix(&self) -> [f32; 9] {
        self.matrix
    }

    /// The five-point tone curve, sampled at 0, 0.25, 0.5, 0.75 and 1.
    pub const fn tone(&self) -> [f32; LOOK_TONE_POINTS] {
        self.tone
    }

    /// The radial vignette.
    pub const fn vignette(&self) -> CameraLookVignette {
        self.vignette
    }

    /// The lens transmission ratio `tau`, in `(0, 1]`.
    pub const fn transmission(&self) -> f32 {
        self.transmission
    }

    /// The deterministic sensor grain.
    pub const fn grain(&self) -> CameraLookGrain {
        self.grain
    }

    /// The provenance label, when the look came from a generic profile.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }

    /// The T-stop at `fstop`: `N / sqrt(tau)`, or `None` for a pinhole or invalid f-stop.
    pub fn t_stop(&self, fstop: f64) -> Option<f64> {
        if !fstop.is_finite() || fstop <= 0.0 || !self.transmission.is_finite() || self.transmission <= 0.0 {
            return None;
        }
        Some(fstop / f64::from(self.transmission).sqrt())
    }
}

/// A built-in generic look profile: a named starting point, not a manufacturer table.
///
/// The values are our own clean-room generic looks (U241), built from public colour-science
/// reasoning and rounded by hand; no camera maker's matrix, DCP, LUT or film-stock table is copied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraLookPreset {
    /// Stable slug used by tests and the label stored with an applied look.
    pub id: &'static str,
    /// The generic English name; the interface localizes it by id.
    pub name: &'static str,
    /// Extra search words.
    pub keywords: &'static str,
    /// Row-major linear colour matrix.
    pub matrix: [f32; 9],
    /// Five-point tone curve.
    pub tone: [f32; LOOK_TONE_POINTS],
    /// Radial vignette.
    pub vignette: CameraLookVignette,
    /// Lens transmission ratio.
    pub transmission: f32,
    /// Deterministic grain.
    pub grain: CameraLookGrain,
}

impl CameraLookPreset {
    /// The look value this profile writes, labelled with its slug.
    pub fn look(&self) -> Result<CameraLook, CameraError> {
        CameraLook::new(self.matrix, self.tone, self.vignette, self.transmission, self.grain)
            .and_then(|look| look.with_label(self.id))
    }
}

const fn look_vignette(strength: f32, radius: f32, falloff: f32) -> CameraLookVignette {
    CameraLookVignette { strength, radius, falloff }
}

const fn look_grain(luminance: f32, chroma: f32, size: f32) -> CameraLookGrain {
    CameraLookGrain { luminance, chroma, size }
}

/// The built-in generic look profiles, in the order the camera card lists them.
pub const LOOK_PRESETS: &[CameraLookPreset] = &[
    CameraLookPreset {
        id: "natural",
        name: "Natural",
        keywords: "natural standard neutral daylight",
        matrix: [1.04, 0.0, 0.0, 0.0, 1.02, 0.0, 0.0, 0.0, 0.98],
        tone: [0.0, 0.25, 0.51, 0.76, 1.0],
        vignette: look_vignette(0.12, 0.55, 2.0),
        transmission: 0.97,
        grain: look_grain(0.008, 0.004, 1.0),
    },
    CameraLookPreset {
        id: "warm-print",
        name: "Warm print",
        keywords: "warm print portrait tungsten",
        matrix: [1.08, 0.02, 0.0, 0.01, 1.0, 0.0, 0.0, 0.0, 0.92],
        tone: [0.0, 0.24, 0.5, 0.77, 1.0],
        vignette: look_vignette(0.22, 0.5, 2.0),
        transmission: 0.93,
        grain: look_grain(0.016, 0.008, 1.0),
    },
    CameraLookPreset {
        id: "cool-clear",
        name: "Cool clear",
        keywords: "cool clear daylight landscape",
        matrix: [0.96, 0.0, 0.0, 0.0, 1.01, 0.02, 0.0, 0.02, 1.08],
        tone: [0.0, 0.25, 0.5, 0.76, 1.0],
        vignette: look_vignette(0.14, 0.55, 2.0),
        transmission: 0.97,
        grain: look_grain(0.01, 0.005, 1.0),
    },
    CameraLookPreset {
        id: "high-contrast",
        name: "High contrast",
        keywords: "high contrast punchy studio",
        matrix: [1.06, 0.0, 0.0, 0.0, 1.04, 0.0, 0.0, 0.0, 1.0],
        tone: [0.0, 0.21, 0.5, 0.8, 1.0],
        vignette: look_vignette(0.25, 0.5, 2.2),
        transmission: 0.96,
        grain: look_grain(0.02, 0.01, 1.0),
    },
    CameraLookPreset {
        id: "muted-matte",
        name: "Muted matte",
        keywords: "muted matte soft pastel",
        matrix: [0.9, 0.06, 0.02, 0.04, 0.92, 0.04, 0.02, 0.06, 0.9],
        tone: [0.04, 0.27, 0.5, 0.73, 0.96],
        vignette: look_vignette(0.18, 0.5, 2.0),
        transmission: 0.95,
        grain: look_grain(0.024, 0.012, 1.0),
    },
    CameraLookPreset {
        id: "monochrome",
        name: "Monochrome",
        keywords: "monochrome black white grayscale",
        matrix: [0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722, 0.2126, 0.7152, 0.0722],
        tone: [0.0, 0.22, 0.5, 0.79, 1.0],
        vignette: look_vignette(0.3, 0.45, 2.0),
        transmission: 0.96,
        grain: look_grain(0.022, 0.0, 1.0),
    },
];

/// The built-in generic look profile with `id`, or `None`.
pub fn look_preset(id: &str) -> Option<&'static CameraLookPreset> {
    LOOK_PRESETS.iter().find(|preset| preset.id == id)
}

/// A camera the user authored.
///
/// The built-in viewport camera is a default, not a node. An authored camera is a scene object:
/// it has a parent, a placement, typed properties, selection and undo, and the document may name
/// one of them as its active camera ([ADR 0036]).
///
/// The camera's local frame is `+X` right, `+Y` up and `-Z` the direction it looks; its placement
/// orients that frame in the parent. The viewport draws the camera as a depth-tested wireframe in
/// that frame, and an active authored camera renders along the same view direction.
///
/// [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CameraNode {
    id: Id,
    name: String,
    placement: Placement,
    #[serde(default)]
    pivot_local: PivotLocal,
    #[serde(default)]
    properties: Properties,
    projection: CameraProjection,
    lens: CameraLens,
    size: CameraSize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<CameraLook>,
}

impl CameraNode {
    /// Smallest accepted vertical field of view: one degree.
    pub const MIN_FOV: Degrees = Degrees::from_millidegrees(1_000);
    /// Largest accepted vertical field of view: 179 degrees.
    pub const MAX_FOV: Degrees = Degrees::from_millidegrees(179_000);
    /// Largest accepted orthographic height: one kilometre.
    pub const MAX_ORTHOGRAPHIC_HEIGHT: Length = Length::from_micrometres(1_000_000_000);
    /// Largest accepted aperture radius: half a metre, which is the renderer's own cap.
    pub const MAX_APERTURE: Length = Length::from_micrometres(500_000);
    /// Smallest accepted focus distance: a millimetre in front of the eye.
    pub const MIN_FOCUS: Length = Length::from_micrometres(1_000);
    /// Largest accepted focus distance: a kilometre, which is infinity for a furniture scene.
    pub const MAX_FOCUS: Length = Length::from_micrometres(1_000_000_000);
    /// The focus a camera is born with: a metre and a fifth, the distance the default view orbits at.
    pub const DEFAULT_FOCUS: Length = Length::from_micrometres(1_200_000);
    /// Smallest accepted vertical film height: one millimetre.
    pub const MIN_SENSOR_HEIGHT: Length = Length::from_micrometres(1_000);
    /// Largest accepted vertical film height: one metre, which is a large-format back and then some.
    pub const MAX_SENSOR_HEIGHT: Length = Length::from_micrometres(1_000_000);
    /// The film height a camera is born with: 24 mm, the height of 35 mm full frame (36 by 24).
    pub const DEFAULT_SENSOR_HEIGHT: Length = Length::from_micrometres(24_000);

    /// Creates a camera after validating its projection.
    pub fn new(
        id: Id,
        name: impl Into<String>,
        placement: Placement,
        projection: CameraProjection,
    ) -> Result<Self, CameraError> {
        if !projection.is_valid() {
            return Err(CameraError::InvalidProjection);
        }
        Ok(Self {
            id,
            name: name.into(),
            placement,
            pivot_local: PivotLocal::ZERO,
            properties: Properties::new(),
            projection,
            lens: CameraLens::PINHOLE,
            size: CameraSize::DEFAULT,
            look: None,
        })
    }

    /// The stable camera id.
    pub const fn id(&self) -> Id {
        self.id
    }

    /// The user-visible name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The placement relative to the parent frame.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// The manipulation pivot in the camera's own frame.
    pub const fn pivot_local(&self) -> PivotLocal {
        self.pivot_local
    }

    /// The projection parameters.
    pub const fn projection(&self) -> CameraProjection {
        self.projection
    }

    /// Replaces the projection after validating it.
    pub fn set_projection(&mut self, projection: CameraProjection) -> Result<(), CameraError> {
        if !projection.is_valid() {
            return Err(CameraError::InvalidProjection);
        }
        self.projection = projection;
        Ok(())
    }

    /// The lens the camera carries: its aperture radius and the distance it focuses at.
    pub const fn lens(&self) -> CameraLens {
        self.lens
    }

    /// The same camera with `lens`, or the refusal it would answer.
    pub fn with_lens(mut self, lens: CameraLens) -> Result<Self, CameraError> {
        self.set_lens(lens)?;
        Ok(self)
    }

    /// Replaces the lens after validating it.
    pub fn set_lens(&mut self, lens: CameraLens) -> Result<(), CameraError> {
        if !valid_lens(lens) {
            return Err(CameraError::InvalidLens);
        }
        self.lens = lens;
        Ok(())
    }

    /// The pixel frame the camera carries.
    pub const fn size(&self) -> CameraSize {
        self.size
    }

    /// The same camera with `size`, or the refusal it would answer.
    pub fn with_size(mut self, size: CameraSize) -> Result<Self, CameraError> {
        self.set_size(size)?;
        Ok(self)
    }

    /// Replaces the pixel frame after validating it.
    pub fn set_size(&mut self, size: CameraSize) -> Result<(), CameraError> {
        if !size.is_valid() {
            return Err(CameraError::InvalidSize);
        }
        self.size = size;
        Ok(())
    }

    /// The optional physical look profile the camera carries.
    pub const fn look(&self) -> Option<&CameraLook> {
        self.look.as_ref()
    }

    /// The same camera with `look`, or the refusal it would answer.
    pub fn with_look(mut self, look: Option<CameraLook>) -> Result<Self, CameraError> {
        self.set_look(look)?;
        Ok(self)
    }

    /// Replaces or clears the look after validating it.
    pub fn set_look(&mut self, look: Option<CameraLook>) -> Result<(), CameraError> {
        if let Some(look) = &look {
            look.validate()?;
        }
        self.look = look;
        Ok(())
    }

    /// Replaces the user-visible name; the caller has already rejected a blank one.
    pub(crate) fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// Replaces the placement relative to the parent container.
    pub(crate) fn set_placement(&mut self, placement: Placement) {
        self.placement = placement;
    }

    /// Replaces the stored manipulation pivot.
    pub(crate) fn set_pivot(&mut self, pivot_local: PivotLocal) {
        self.pivot_local = pivot_local;
    }

    /// Replaces the stable id when a subtree is copied.
    pub(crate) fn set_node_id(&mut self, id: Id) {
        self.id = id;
    }

    /// The typed properties of this camera.
    pub const fn properties(&self) -> &Properties {
        &self.properties
    }

    /// The typed properties for mutation inside the crate.
    ///
    /// A copy of a subtree rewrites the document references inside its bags, which is the one place a
    /// property is changed without the validated setter: the value was valid where it came from
    /// (`Properties::remap_references`).
    pub(crate) fn properties_mut(&mut self) -> &mut Properties {
        &mut self.properties
    }

    /// Stores one validated property.
    pub fn set_property(&mut self, key: &str, value: PropertyValue) -> Result<(), PropertyError> {
        self.properties.insert(key, value).map(|_| ())
    }

    /// Removes one property; returns whether it was present.
    pub fn clear_property(&mut self, key: &str) -> bool {
        self.properties.remove(key).is_some()
    }
}

/// A serialization failure of a camera node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum CameraError {
    /// The field of view or the orthographic height is outside its range.
    #[error("camera projection is outside its accepted range")]
    InvalidProjection,
    /// The aperture radius, the focus distance or the film height is outside its range.
    #[error(
        "a camera's lens takes an aperture of 0 to 500 mm of radius, a focus of 1 mm to 1 km and a film height of 1 to 1000 mm"
    )]
    InvalidLens,
    /// The frame's width, height or pixel count is outside its range.
    #[error("a camera's frame takes sides of 16 to 8192 pixels and at most 16 megapixels")]
    InvalidSize,
    /// A look channel is outside its range or not a number, or its tone curve is not monotone.
    #[error(
        "a camera look takes a colour matrix of -2 to 2, a monotone tone curve in 0 to 1, a vignette strength of 0 to 1 with radius 0 to 0.95 and falloff 0.5 to 4, a transmission ratio in (0, 1] and grain amplitudes of 0 to 0.2 with size 0.25 to 4"
    )]
    InvalidLook,
}

/// Serialized form of [`CameraNode`]; validation happens in its `TryFrom` implementation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CameraNodeWire {
    id: Id,
    name: String,
    placement: Placement,
    #[serde(default)]
    pivot_local: PivotLocal,
    #[serde(default)]
    properties: Properties,
    projection: CameraProjection,
    lens: CameraLens,
    size: CameraSize,
    #[serde(default)]
    look: Option<CameraLook>,
}

impl TryFrom<CameraNodeWire> for CameraNode {
    type Error = CameraError;

    fn try_from(wire: CameraNodeWire) -> Result<Self, Self::Error> {
        if !wire.projection.is_valid() {
            return Err(CameraError::InvalidProjection);
        }
        if !valid_lens(wire.lens) {
            return Err(CameraError::InvalidLens);
        }
        if !wire.size.is_valid() {
            return Err(CameraError::InvalidSize);
        }
        if let Some(look) = &wire.look {
            look.validate()?;
        }
        Ok(Self {
            id: wire.id,
            name: wire.name,
            placement: wire.placement,
            pivot_local: wire.pivot_local,
            properties: wire.properties,
            projection: wire.projection,
            lens: wire.lens,
            size: wire.size,
            look: wire.look,
        })
    }
}

impl<'de> Deserialize<'de> for CameraNode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        CameraNodeWire::deserialize(deserializer)?.try_into().map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    use crate::fixtures::*;
    use geom::{DQuat, DVec3};

    #[test]
    fn every_camera_preset_is_inside_the_camera_bounds_and_has_a_unique_id() {
        use std::collections::BTreeSet;
        let mut ids = BTreeSet::new();
        for preset in PRESETS {
            assert!(ids.insert(preset.id), "the preset id {} is repeated", preset.id);
            assert!(!preset.name.trim().is_empty(), "a preset has no name");
            let projection = preset.projection().expect("a preset projection");
            assert!(projection.is_valid(), "{} projection is valid", preset.id);
            let lens = preset.lens().expect("a preset lens");
            assert!(!lens.is_pinhole(), "{} opens the aperture", preset.id);
            assert!(lens.sensor_height() == preset.sensor_height, "{} keeps its sensor", preset.id);
            let size = preset.size().expect("a preset frame");
            assert!(size.is_valid(), "{} frame is valid", preset.id);
        }
        assert_eq!(preset("sony-a7-iv-50").map(|p| p.name), Some("Sony A7 IV · 50 mm f/1.8"));
        assert_eq!(preset("unknown-camera"), None, "an unknown slug answers None");
        assert!(!PRESETS.is_empty());
    }

    #[test]
    fn every_generic_look_profile_is_valid_and_its_channels_stay_inside_their_ranges() {
        use std::collections::BTreeSet;
        let mut ids = BTreeSet::new();
        for preset in LOOK_PRESETS {
            assert!(ids.insert(preset.id), "the look profile id {} is repeated", preset.id);
            assert!(!preset.name.trim().is_empty(), "a look profile has a name");
            let look = preset.look().expect("a built-in look profile is valid");
            assert_eq!(look.label(), Some(preset.id));
            assert!(!look.is_identity(), "{} is a deliberate look", preset.id);
            assert!(look.is_valid());
        }
        assert!(look_preset("warm-print").is_some());
        assert!(look_preset("no-such-look").is_none());
        // Bounds: every hostile channel is refused by value, by the node and on the wire.
        assert!(CameraLook::default().is_identity());
        assert!(CameraLook::IDENTITY.validate().is_ok());
        let bad_matrix =
            CameraLook::new([9.0; 9], identity_tone(), CameraLookVignette::NONE, 1.0, CameraLookGrain::NONE);
        assert_eq!(bad_matrix, Err(CameraError::InvalidLook));
        let bad_tone = CameraLook::new(
            identity_matrix(),
            [0.0, 0.6, 0.5, 0.75, 1.0],
            CameraLookVignette::NONE,
            1.0,
            CameraLookGrain::NONE,
        );
        assert_eq!(bad_tone, Err(CameraError::InvalidLook), "a non-monotone tone curve is refused");
        assert_eq!(CameraLookVignette::new(1.2, 0.5, 2.0), Err(CameraError::InvalidLook));
        assert_eq!(CameraLookVignette::new(0.2, 0.96, 2.0), Err(CameraError::InvalidLook));
        assert_eq!(CameraLookVignette::new(0.2, 0.5, 5.0), Err(CameraError::InvalidLook));
        assert_eq!(CameraLookGrain::new(0.3, 0.0, 1.0), Err(CameraError::InvalidLook));
        assert_eq!(CameraLookGrain::new(0.0, 0.3, 1.0), Err(CameraError::InvalidLook));
        assert_eq!(CameraLookGrain::new(0.0, 0.0, 5.0), Err(CameraError::InvalidLook));
        for tau in [0.0, -0.1, 1.1, f32::NAN] {
            assert_eq!(
                CameraLook::new(
                    identity_matrix(),
                    identity_tone(),
                    CameraLookVignette::NONE,
                    tau,
                    CameraLookGrain::NONE
                ),
                Err(CameraError::InvalidLook),
                "transmission {tau} is refused"
            );
        }
        let labelled = CameraLook::IDENTITY.with_label("   ").expect_err("a blank label is refused");
        assert_eq!(labelled, CameraError::InvalidLook);
        // T-stop is f / sqrt(tau), and a pinhole or invalid f-stop has none.
        let half =
            CameraLook::new(identity_matrix(), identity_tone(), CameraLookVignette::NONE, 0.25, CameraLookGrain::NONE)
                .expect("tau 0.25");
        assert!((half.t_stop(2.8).expect("a T-stop") - 5.6).abs() < 1.0e-9);
        assert_eq!(half.t_stop(0.0), None);
        assert_eq!(CameraLook::IDENTITY.t_stop(2.8), Some(2.8));
    }

    #[test]
    fn a_camera_look_round_trips_inline_and_is_refused_when_hostile() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        assert!(project.camera(camera).expect("camera").look().is_none(), "a camera is born with no look");
        let text = serde_json::to_string(&project).expect("serialize");
        assert!(!text.contains("\"look\""), "an absent look is not written: {text}");

        let look = look_preset("warm-print").expect("a profile").look().expect("a look");
        let before = project.revision();
        let after = project.set_camera_look(camera, Some(look.clone())).expect("look on a camera");
        assert_eq!(after, before.checked_next().expect("one revision"), "a look is one edit");
        assert_eq!(project.camera(camera).expect("camera").look(), Some(&look));
        let text = serde_json::to_string(&project).expect("serialize");
        assert!(text.contains("\"look\":{"), "the look is inline on the camera: {text}");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded.camera(camera).expect("camera").look(), Some(&look));

        // A hostile channel on disk is refused, and clearing writes nothing but the clear.
        let mut broken: serde_json::Value = serde_json::from_str(&text).expect("json");
        broken["root"]["children"][0]["camera"]["look"]["transmission"] = serde_json::json!(2.0);
        assert!(serde_json::from_value::<Project>(broken).is_err(), "transmission above one is refused on load");
        project.set_camera_look(camera, None).expect("clear the look");
        assert!(project.camera(camera).expect("camera").look().is_none());
    }

    #[test]
    fn camera_and_light_nodes_round_trip_in_the_document() {
        let mut project =
            Project::new(Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new()))
                .expect("valid project");
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        let light = project
            .add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0, 0.9, 0.8], 2.0))
            .expect("add light");

        assert_eq!(project.camera(camera).expect("camera").name(), "Camera");
        assert_eq!(project.light(light).expect("light").kind(), LightKind::Sun);
        assert_eq!(project.camera(light), None, "a light is not a camera");
        assert_eq!(project.query(&NodeQuery::any().with_kind(StructuralKind::Camera)), vec![camera]);
        assert_eq!(project.query(&NodeQuery::any().with_kind(StructuralKind::Light)), vec![light]);

        let text = serde_json::to_string(&project).expect("serialize");
        assert!(text.contains("\"camera\":{"));
        assert!(text.contains("\"light\":{"));
        assert!(!text.contains("active_camera"), "an unset active camera is not written");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, project);
    }

    #[test]
    fn a_camera_is_born_a_pinhole_and_keeps_a_lens_inside_the_range() {
        // A camera without a lens is the camera this tree always had, and the lens is the document's
        // own pair of lengths, so a saved scene renders the picture its author framed (ADR 0249).
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        let node = project.camera(camera).expect("the camera");
        assert_eq!(node.lens(), CameraLens::PINHOLE);
        assert!(node.lens().is_pinhole());
        assert_eq!(node.lens().aperture(), Length::ZERO);
        assert_eq!(node.lens().focus(), CameraNode::DEFAULT_FOCUS, "a pinhole still carries a focus");

        assert_eq!(node.lens().sensor_height(), CameraNode::DEFAULT_SENSOR_HEIGHT, "and full-frame film");
        let millimetres = |value: i64| Length::from_millimetres(value).expect("a length");
        let lens =
            CameraLens::with_sensor_height(millimetres(45), millimetres(2_000), millimetres(36)).expect("a lens");
        let before = project.revision();
        project.set_camera_lens(camera, lens).expect("a lens on a camera");
        assert_eq!(project.revision(), before.checked_next().expect("one revision"), "a lens is one edit");
        assert_eq!(project.camera(camera).expect("the camera").lens(), lens);
        // The lens survives the wire and an unchanged camera round-trips whole.
        let text = serde_json::to_string(&project).expect("serialize");
        assert!(text.contains("\"lens\":{"), "the lens is written: {text}");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded.camera(camera).expect("the camera").lens(), lens);

        // Both ends are accepted and just outside them is a sentence, on the value and on the file.
        assert!(CameraLens::new(CameraNode::MAX_APERTURE, millimetres(1)).is_ok());
        assert!(CameraLens::new(CameraNode::MAX_APERTURE, millimetres(1_000_000)).is_ok());
        assert!(
            CameraLens::with_sensor_height(millimetres(45), millimetres(2_000), CameraNode::MIN_SENSOR_HEIGHT).is_ok()
        );
        assert!(
            CameraLens::with_sensor_height(millimetres(45), millimetres(2_000), CameraNode::MAX_SENSOR_HEIGHT).is_ok()
        );
        for (aperture, focus) in [
            (millimetres(-1), millimetres(2_000)),
            (millimetres(501), millimetres(2_000)),
            (millimetres(45), Length::ZERO),
            (millimetres(45), millimetres(1_000_001)),
        ] {
            assert_eq!(CameraLens::new(aperture, focus), Err(CameraError::InvalidLens), "{aperture:?} at {focus:?}");
        }
        for sensor in [Length::ZERO, millimetres(1_001)] {
            assert_eq!(
                CameraLens::with_sensor_height(millimetres(45), millimetres(2_000), sensor),
                Err(CameraError::InvalidLens),
                "a film height of {sensor:?} is outside 1 mm to 1 m"
            );
        }
        // The node refuses it too, so a document built in memory cannot hold what the wire refuses.
        let mut node =
            CameraNode::new(Id::new(9).expect("id"), "Camera", Placement::IDENTITY, CameraProjection::DEFAULT)
                .expect("a camera");
        let too_wide =
            CameraLens { aperture: millimetres(900), focus: millimetres(2_000), sensor_height: millimetres(24) };
        assert_eq!(node.set_lens(too_wide), Err(CameraError::InvalidLens));
        assert_eq!(node.lens(), CameraLens::PINHOLE, "a refusal writes nothing");
        // A broken lens on disk is a readable error and leaves the document's own lens alone.
        let mut broken: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        broken["root"]["children"][0]["camera"]["lens"]["aperture"] = serde_json::json!(-5);
        assert!(serde_json::from_value::<Project>(broken).is_err(), "a negative aperture is refused");
        let mut bad_film: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        bad_film["root"]["children"][0]["camera"]["lens"]["sensor_height"] = serde_json::json!(0);
        assert!(serde_json::from_value::<Project>(bad_film).is_err(), "a zero film height is refused on load");
        assert_eq!(project.camera(camera).expect("the camera").lens(), lens);
        assert_eq!(lens.sensor_height(), millimetres(36), "the film height survives the wire");
    }

    #[test]
    fn a_camera_carries_its_frames_size_as_document_data() {
        // U167: a camera's frame is its own width and height in pixels, written with the camera and
        // validated against the same side and pixel caps the final render refuses.
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        assert_eq!(project.camera(camera).expect("the camera").size(), CameraSize::DEFAULT);
        assert_eq!(CameraSize::DEFAULT, CameraSize::new(1920, 1080).expect("full high definition"));

        let size = CameraSize::new(2560, 1440).expect("a wide screen");
        let before = project.revision();
        let after = project.set_camera_size(camera, size).expect("a frame on a camera");
        assert_eq!(after, before.checked_next().expect("one revision"), "a frame is one edit");
        assert_eq!(project.camera(camera).expect("the camera").size(), size);
        let text = serde_json::to_string(&project).expect("serialize");
        assert!(text.contains("\"size\":{"), "the frame is written: {text}");
        let decoded: Project = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded.camera(camera).expect("the camera").size(), size);

        // Every end of the range is refused by the value, by the node and by the wire.
        for (width, height) in [(0, 1080), (16, 16), (8192, 8192), (8193, 1080), (1080, 0)] {
            let valid = CameraSize::new(width, height).is_ok();
            assert_eq!(valid, (width, height) == (16, 16), "{width} × {height}");
        }
        assert_eq!(CameraSize::new(4096, 4096), Err(CameraError::InvalidSize), "the pixel cap refuses 16.7 MP");
        assert!(CameraSize::new(4096, 3900).is_ok(), "under 16 MP is accepted");
        let mut broken: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        broken["root"]["children"][0]["camera"]["size"]["width"] = serde_json::json!(9000);
        assert!(serde_json::from_value::<Project>(broken).is_err(), "a 9000-pixel side is refused on load");
    }

    #[test]
    fn a_camera_and_a_light_move_and_hold_properties() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        let light =
            project.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("add light");
        let moved = Placement::new(DVec3::new(100.0, 0.0, 0.0), DQuat::IDENTITY).expect("placement");

        let before = project.revision();
        let after = project.set_node_placements(&[(camera, moved), (light, moved)]).expect("a camera and a light move");
        assert_eq!(after, before.checked_next().expect("revision"), "a batch is one revision");
        assert_eq!(project.camera(camera).expect("camera").placement(), moved);
        assert_eq!(project.light(light).expect("light").placement(), moved);

        let text = PropertyValue::Text { value: "presentation".to_owned() };
        let property_revision = project.set_property(camera, "shot", text.clone()).expect("a camera holds properties");
        assert_eq!(property_revision, after.checked_next().expect("revision"));
        assert_eq!(project.properties(camera).and_then(|properties| properties.get("shot")), Some(&text));
    }

    #[test]
    fn the_active_camera_must_be_a_camera_and_is_cleared_with_it() {
        let mut project = sample_project();
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        let panel = Id::new(2).expect("panel");

        assert_eq!(project.set_active_camera(Some(panel)), Err(ProjectError::CameraNotFound { id: panel }));
        assert_eq!(
            project.set_active_camera(Some(Id::new(99).expect("id"))),
            Err(ProjectError::CameraNotFound { id: Id::new(99).expect("id") })
        );
        project.set_active_camera(Some(camera)).expect("activate the camera");
        assert_eq!(project.active_camera(), Some(camera));

        let text = serde_json::to_string(&project).expect("serialize");
        assert!(text.contains("\"active_camera\":"));
        let decoded: Project = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded.active_camera(), Some(camera));

        // A placement or pivot edit keeps the camera active; deleting it falls back to the built-in.
        project.set_node_placement(camera, Placement::IDENTITY).expect("move the camera");
        assert_eq!(project.active_camera(), Some(camera));

        // Nesting is allowed; deleting the container that holds the camera clears the reference too.
        let drawer = Id::new(3).expect("id");
        let nested = project
            .add_camera(drawer, "Nested", Placement::IDENTITY, CameraProjection::DEFAULT)
            .expect("add a nested camera");
        project.set_active_camera(Some(nested)).expect("still a camera below the drawer");
        project.remove_node(drawer).expect("delete the drawer");
        assert_eq!(project.active_camera(), None);
        assert_eq!(project.camera(nested), None);
        assert!(project.camera(camera).is_some(), "a sibling camera is untouched");
    }

    #[test]
    fn a_duplicated_camera_gets_fresh_ids_and_keeps_the_active_one() {
        let mut project =
            Project::new(Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new()))
                .expect("valid project");
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        project.set_active_camera(Some(camera)).expect("active camera");

        let copy = project.duplicate_node(camera).expect("duplicate");
        assert_ne!(copy, camera);
        assert_eq!(project.camera(copy).expect("copy").name(), "Camera copy");
        assert_eq!(project.active_camera(), Some(camera), "a duplicate does not become active");
    }

    #[test]
    fn a_camera_projection_outside_its_range_is_rejected_on_build_and_load() {
        let id = Id::new(5).expect("id");
        assert_eq!(
            CameraNode::new(id, "Camera", Placement::IDENTITY, CameraProjection::Perspective { fov_y: Degrees::ZERO }),
            Err(CameraError::InvalidProjection)
        );
        assert_eq!(
            CameraNode::new(id, "Camera", Placement::IDENTITY, CameraProjection::Orthographic { height: Length::ZERO }),
            Err(CameraError::InvalidProjection)
        );

        let camera = CameraNode::new(id, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("camera");
        let text = serde_json::to_string(&camera).expect("serialize");
        let too_narrow = text.replace("\"fov_y\":50000", "\"fov_y\":0");
        assert_ne!(too_narrow, text);
        assert!(serde_json::from_str::<CameraNode>(&too_narrow).is_err());

        let extra_field = text.replace("\"fov_y\":50000", "\"fov_y\":50000,\"height\":1000");
        assert_ne!(extra_field, text);
        assert!(serde_json::from_str::<CameraNode>(&extra_field).is_err(), "a projection carries one parameter set");
    }

    #[test]
    fn camera_projection_and_light_params_change_in_one_revision() {
        let mut project =
            Project::new(Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new()))
                .expect("valid project");
        let root = project.root().id();
        let camera =
            project.add_camera(root, "Camera", Placement::IDENTITY, CameraProjection::DEFAULT).expect("add camera");
        let light =
            project.add_light(root, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("add light");
        let not_a_camera = project.root().id();

        let before = project.revision();
        let orthographic = CameraProjection::Orthographic { height: Length::from_millimetres(2_000).expect("height") };
        let after = project.set_camera_projection(camera, orthographic).expect("projection");
        assert_eq!(after, before.checked_next().expect("revision"));
        assert_eq!(project.camera(camera).expect("camera").projection(), orthographic);

        // A refused value changes neither the projection nor the revision.
        project
            .set_camera_projection(camera, CameraProjection::Perspective { fov_y: Degrees::ZERO })
            .expect_err("a zero field of view is invalid");
        assert_eq!(project.camera(camera).expect("camera").projection(), orthographic);
        assert_eq!(project.revision(), after);
        assert_eq!(
            project.set_camera_projection(not_a_camera, CameraProjection::DEFAULT),
            Err(ProjectError::CameraNotFound { id: not_a_camera })
        );

        project.set_light_params(light, LightSpec::point([0.5, 0.4, 0.3], 4.0)).expect("light params");
        let light_node = project.light(light).expect("light");
        assert_eq!(light_node.kind(), LightKind::Point);
        assert_eq!(light_node.color(), [0.5, 0.4, 0.3]);
        assert_eq!(light_node.intensity(), 4.0);
        assert_eq!(
            project.set_light_params(light, LightSpec::point([2.0; 3], 1.0)),
            Err(ProjectError::Light(LightError::InvalidColor))
        );
        assert_eq!(
            project.set_light_params(camera, LightSpec::point([1.0; 3], 1.0)),
            Err(ProjectError::LightNotFound { id: camera })
        );
    }
}
