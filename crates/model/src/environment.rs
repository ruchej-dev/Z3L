//! The scene-level lighting environment: an HDRI picture or a physical sky.
//!
//! A scene has at most one environment, and it is document data: a saved scene renders the same
//! picture from the window, the command line and the assistant (Y32). The record stores what the
//! author chose, never a loaded picture: the shell resolves the HDRI path and hands the tracer its
//! texels, and the physical sky is evaluated analytically by the same helper the frame carries.
//!
//! Refuses: an empty or over-long path, a path with control characters, a rotation outside one
//! turn either way, a non-finite or out-of-range intensity, and sky numbers outside their ranges.
//! The ranges are readable sentences naming the field, not a clamp that silently changes a choice.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::Degrees;

/// The longest HDRI path a document accepts, in bytes.
pub const MAX_HDRI_PATH: usize = 1024;

/// The prefix that names a bundled standard HDRI map in a document's HDRI path (Y53).
pub const BUILTIN_HDRI_PREFIX: &str = "builtin:";

/// Which standard set a bundled HDRI map belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinHdriSet {
    /// The eight basic lighting environments.
    Lighting,
    /// The six reflection and material studio environments.
    Studio,
}

/// A bundled standard equirectangular HDRI map (Y53).
///
/// The document still stores a path string: a built-in map's path is `builtin:<file name>`, and
/// every ordinary file path keeps its old meaning. The bytes live in the application binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinHdri {
    /// Neutral bright daylight.
    BrightDaylight,
    /// Soft overcast light.
    OvercastSoft,
    /// Warm sunrise.
    WarmSunrise,
    /// Blue-hour dusk.
    BlueHour,
    /// Dark studio with softboxes.
    DarkStudioSoftboxes,
    /// High-key light studio.
    HighKeyStudio,
    /// Warm window light.
    GoldenWindowLight,
    /// Rainy cool daylight.
    RainyCoolDay,
    /// Vertical strip reflections.
    VerticalStripReflections,
    /// Horizontal strip reflections.
    HorizontalStripReflections,
    /// Overhead softbox with side fill.
    OverheadSoftboxAndSides,
    /// Four-corner reflection studio.
    FourCornerReflectionStudio,
    /// Warm and cool split studio.
    WarmCoolSplitStudio,
    /// Satin material studio.
    SatinMaterialStudio,
}

impl BuiltinHdri {
    /// Every bundled map in the picker's order: basic lighting first, then studio.
    pub const ALL: [Self; 14] = [
        Self::BrightDaylight,
        Self::OvercastSoft,
        Self::WarmSunrise,
        Self::BlueHour,
        Self::DarkStudioSoftboxes,
        Self::HighKeyStudio,
        Self::GoldenWindowLight,
        Self::RainyCoolDay,
        Self::VerticalStripReflections,
        Self::HorizontalStripReflections,
        Self::OverheadSoftboxAndSides,
        Self::FourCornerReflectionStudio,
        Self::WarmCoolSplitStudio,
        Self::SatinMaterialStudio,
    ];

    /// The asset file name under `assets/hdr/`.
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::BrightDaylight => "01_bright_daylight.hdr",
            Self::OvercastSoft => "02_overcast_soft.hdr",
            Self::WarmSunrise => "03_warm_sunrise.hdr",
            Self::BlueHour => "04_blue_hour.hdr",
            Self::DarkStudioSoftboxes => "05_dark_studio_softboxes.hdr",
            Self::HighKeyStudio => "06_high_key_studio.hdr",
            Self::GoldenWindowLight => "07_golden_window_light.hdr",
            Self::RainyCoolDay => "08_rainy_cool_day.hdr",
            Self::VerticalStripReflections => "09_vertical_strip_reflections.hdr",
            Self::HorizontalStripReflections => "10_horizontal_strip_reflections.hdr",
            Self::OverheadSoftboxAndSides => "11_overhead_softbox_and_sides.hdr",
            Self::FourCornerReflectionStudio => "12_four_corner_reflection_studio.hdr",
            Self::WarmCoolSplitStudio => "13_warm_cool_split_studio.hdr",
            Self::SatinMaterialStudio => "14_satin_material_studio.hdr",
        }
    }

    /// The stable document path of this bundled map (`builtin:<file name>`).
    pub const fn path(self) -> &'static str {
        match self {
            Self::BrightDaylight => "builtin:01_bright_daylight.hdr",
            Self::OvercastSoft => "builtin:02_overcast_soft.hdr",
            Self::WarmSunrise => "builtin:03_warm_sunrise.hdr",
            Self::BlueHour => "builtin:04_blue_hour.hdr",
            Self::DarkStudioSoftboxes => "builtin:05_dark_studio_softboxes.hdr",
            Self::HighKeyStudio => "builtin:06_high_key_studio.hdr",
            Self::GoldenWindowLight => "builtin:07_golden_window_light.hdr",
            Self::RainyCoolDay => "builtin:08_rainy_cool_day.hdr",
            Self::VerticalStripReflections => "builtin:09_vertical_strip_reflections.hdr",
            Self::HorizontalStripReflections => "builtin:10_horizontal_strip_reflections.hdr",
            Self::OverheadSoftboxAndSides => "builtin:11_overhead_softbox_and_sides.hdr",
            Self::FourCornerReflectionStudio => "builtin:12_four_corner_reflection_studio.hdr",
            Self::WarmCoolSplitStudio => "builtin:13_warm_cool_split_studio.hdr",
            Self::SatinMaterialStudio => "builtin:14_satin_material_studio.hdr",
        }
    }

    /// The standard set this map belongs to.
    pub const fn set(self) -> BuiltinHdriSet {
        match self {
            Self::BrightDaylight
            | Self::OvercastSoft
            | Self::WarmSunrise
            | Self::BlueHour
            | Self::DarkStudioSoftboxes
            | Self::HighKeyStudio
            | Self::GoldenWindowLight
            | Self::RainyCoolDay => BuiltinHdriSet::Lighting,
            Self::VerticalStripReflections
            | Self::HorizontalStripReflections
            | Self::OverheadSoftboxAndSides
            | Self::FourCornerReflectionStudio
            | Self::WarmCoolSplitStudio
            | Self::SatinMaterialStudio => BuiltinHdriSet::Studio,
        }
    }

    /// The bundled map a document path names, or `None` for a custom path or unknown id.
    pub fn from_path(path: &str) -> Option<Self> {
        let name = path.strip_prefix(BUILTIN_HDRI_PREFIX)?;
        Self::ALL.into_iter().find(|map| map.file_name() == name)
    }
}

/// The largest intensity multiplier of an HDRI environment or a physical sky.
pub const MAX_ENVIRONMENT_INTENSITY: f32 = 1_000.0;

/// The smallest and largest turbidity of the physical sky model.
pub const MIN_TURBIDITY: f32 = 1.0;
/// The largest turbidity of the physical sky model.
pub const MAX_TURBIDITY: f32 = 20.0;

/// The smallest sun elevation the physical sky accepts, in millidegrees (`-10°`).
pub const MIN_SUN_ELEVATION_MILLIDEGREES: i64 = -10_000;
/// The largest sun elevation the physical sky accepts, in millidegrees (`90°`).
pub const MAX_SUN_ELEVATION_MILLIDEGREES: i64 = 90_000;

/// One turn in millidegrees.
const FULL_TURN_MILLIDEGREES: i64 = 360_000;

/// An HDRI environment map image-based light.
///
/// The path names an equirectangular Radiance `.hdr` picture: the shell resolves and loads it once
/// for a final render. The rotation turns the picture about the world's `+Z` (up), in millidegrees,
/// and the intensity multiplies its radiance after it is decoded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HdriEnvironment {
    path: String,
    rotation: Degrees,
    intensity: f32,
}

impl HdriEnvironment {
    /// Creates an HDRI environment after checking its path, rotation and intensity.
    pub fn new(path: impl Into<String>, rotation: Degrees, intensity: f32) -> Result<Self, EnvironmentError> {
        let environment = Self { path: path.into(), rotation, intensity };
        environment.validate()?;
        Ok(environment)
    }

    /// Creates an HDRI environment naming one bundled standard map.
    pub fn builtin(map: BuiltinHdri, rotation: Degrees, intensity: f32) -> Result<Self, EnvironmentError> {
        Self::new(map.path(), rotation, intensity)
    }

    /// The path of the equirectangular HDRI picture, as the author spelled it.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The angle the picture is turned about the world's up axis.
    pub const fn rotation(&self) -> Degrees {
        self.rotation
    }

    /// The radiance multiplier of the picture.
    pub const fn intensity(&self) -> f32 {
        self.intensity
    }

    /// Checks the path, rotation and intensity; the one rule the constructor and the loader share.
    pub fn validate(&self) -> Result<(), EnvironmentError> {
        if !valid_hdri_path(&self.path) {
            return Err(EnvironmentError::InvalidPath);
        }
        if self.path.starts_with(BUILTIN_HDRI_PREFIX) && BuiltinHdri::from_path(&self.path).is_none() {
            return Err(EnvironmentError::UnknownBuiltin);
        }
        if !(-FULL_TURN_MILLIDEGREES..=FULL_TURN_MILLIDEGREES).contains(&self.rotation.millidegrees()) {
            return Err(EnvironmentError::InvalidRotation);
        }
        if !self.intensity.is_finite() || !(0.0..=MAX_ENVIRONMENT_INTENSITY).contains(&self.intensity) {
            return Err(EnvironmentError::InvalidIntensity);
        }
        Ok(())
    }
}

/// A physical sky: the sun's position, the atmosphere's turbidity and a radiance multiplier.
///
/// The sun's azimuth is measured anticlockwise from world `+X` towards `+Y`, and its elevation is
/// measured above the horizon. The analytic model itself lives in `scene::Sky`, so the frame and
/// the tracer evaluate the same closed form.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SkyEnvironment {
    sun_elevation: Degrees,
    sun_azimuth: Degrees,
    turbidity: f32,
    intensity: f32,
}

impl SkyEnvironment {
    /// Creates a physical sky after checking its sun angles, turbidity and intensity.
    pub fn new(
        sun_elevation: Degrees,
        sun_azimuth: Degrees,
        turbidity: f32,
        intensity: f32,
    ) -> Result<Self, EnvironmentError> {
        let sky = Self { sun_elevation, sun_azimuth, turbidity, intensity };
        sky.validate()?;
        Ok(sky)
    }

    /// The sun's elevation above the horizon.
    pub const fn sun_elevation(&self) -> Degrees {
        self.sun_elevation
    }

    /// The sun's azimuth, anticlockwise from world `+X`.
    pub const fn sun_azimuth(&self) -> Degrees {
        self.sun_azimuth
    }

    /// The atmosphere's turbidity, `1..=20`.
    pub const fn turbidity(&self) -> f32 {
        self.turbidity
    }

    /// The radiance multiplier of the sky dome.
    pub const fn intensity(&self) -> f32 {
        self.intensity
    }

    /// Checks every field; the one rule the constructor and the loader share.
    pub fn validate(&self) -> Result<(), EnvironmentError> {
        if !(MIN_SUN_ELEVATION_MILLIDEGREES..=MAX_SUN_ELEVATION_MILLIDEGREES)
            .contains(&self.sun_elevation.millidegrees())
        {
            return Err(EnvironmentError::InvalidSunElevation);
        }
        if !(0..=FULL_TURN_MILLIDEGREES).contains(&self.sun_azimuth.millidegrees()) {
            return Err(EnvironmentError::InvalidSunAzimuth);
        }
        if !self.turbidity.is_finite() || !(MIN_TURBIDITY..=MAX_TURBIDITY).contains(&self.turbidity) {
            return Err(EnvironmentError::InvalidTurbidity);
        }
        if !self.intensity.is_finite() || !(0.0..=MAX_ENVIRONMENT_INTENSITY).contains(&self.intensity) {
            return Err(EnvironmentError::InvalidIntensity);
        }
        Ok(())
    }
}

/// The scene's lighting environment: none, an HDRI picture or a physical sky.
///
/// The tag is what the wire and the command schema carry (`none`, `hdri` or `sky`), so a file from
/// another build naming a mode this one does not know is a readable error instead of silence.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Environment {
    /// No environment: the uniform studio radiance the render setting carries fills escaped rays.
    #[default]
    None,
    /// An equirectangular HDRI picture, rotated and scaled.
    Hdri(HdriEnvironment),
    /// An analytic physical sky with the sun at a chosen position.
    Sky(SkyEnvironment),
}

impl Environment {
    /// An HDRI environment of `path`, turned by `rotation` and scaled by `intensity`.
    pub fn hdri(path: impl Into<String>, rotation: Degrees, intensity: f32) -> Result<Self, EnvironmentError> {
        Ok(Self::Hdri(HdriEnvironment::new(path, rotation, intensity)?))
    }

    /// An HDRI environment naming one bundled standard map, turned by `rotation` and scaled.
    pub fn builtin(map: BuiltinHdri, rotation: Degrees, intensity: f32) -> Result<Self, EnvironmentError> {
        Ok(Self::Hdri(HdriEnvironment::builtin(map, rotation, intensity)?))
    }

    /// A physical sky with the sun at `sun_elevation` and `sun_azimuth`, turbidity and intensity.
    pub fn sky(
        sun_elevation: Degrees,
        sun_azimuth: Degrees,
        turbidity: f32,
        intensity: f32,
    ) -> Result<Self, EnvironmentError> {
        Ok(Self::Sky(SkyEnvironment::new(sun_elevation, sun_azimuth, turbidity, intensity)?))
    }

    /// Whether this is the empty environment of a scene that chooses none.
    pub const fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Checks the active variant's fields.
    pub fn validate(&self) -> Result<(), EnvironmentError> {
        match self {
            Self::None => Ok(()),
            Self::Hdri(hdri) => hdri.validate(),
            Self::Sky(sky) => sky.validate(),
        }
    }
}

/// Whether an HDRI path is a usable file path: non-empty, bounded and free of control characters.
fn valid_hdri_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= MAX_HDRI_PATH && !path.trim().is_empty() && !path.chars().any(char::is_control)
}

/// Why an environment choice was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum EnvironmentError {
    /// The HDRI path is empty, too long or carries a control character.
    #[error("an HDRI environment path must be 1 to {MAX_HDRI_PATH} characters without control characters")]
    InvalidPath,
    /// The HDRI path uses the built-in prefix but names no bundled map.
    #[error("an HDRI environment path names an unknown built-in map")]
    UnknownBuiltin,
    /// The rotation is outside one turn either way.
    #[error("an HDRI environment rotation must be inside -360..=360 degrees")]
    InvalidRotation,
    /// The intensity is not finite or outside its range.
    #[error("an environment intensity must be finite and inside 0..=1000")]
    InvalidIntensity,
    /// The sun elevation is outside its range.
    #[error("the sun's elevation must be inside -10..=90 degrees")]
    InvalidSunElevation,
    /// The sun azimuth is outside its range.
    #[error("the sun's azimuth must be inside 0..=360 degrees")]
    InvalidSunAzimuth,
    /// The turbidity is not finite or outside its range.
    #[error("the sky's turbidity must be finite and inside 1..=20")]
    InvalidTurbidity,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn an_hdri_and_a_sky_validate_and_refuse_hostile_numbers_by_name() {
        let hdri = Environment::hdri("studio.hdr", Degrees::from_millidegrees(45_000), 1.5).expect("a studio picture");
        assert_eq!(
            hdri,
            Environment::Hdri(HdriEnvironment {
                path: "studio.hdr".to_owned(),
                rotation: Degrees::from_millidegrees(45_000),
                intensity: 1.5,
            })
        );
        assert!(Environment::hdri("", Degrees::ZERO, 1.0).is_err());
        assert_eq!(
            Environment::hdri("a\nb.hdr", Degrees::ZERO, 1.0),
            Err(EnvironmentError::InvalidPath),
            "a control character is named as the path"
        );
        assert_eq!(
            Environment::hdri("ok.hdr", Degrees::from_millidegrees(400_000), 1.0),
            Err(EnvironmentError::InvalidRotation)
        );
        for bad in [f32::NAN, f32::INFINITY, -1.0, MAX_ENVIRONMENT_INTENSITY + 1.0] {
            assert_eq!(Environment::hdri("ok.hdr", Degrees::ZERO, bad), Err(EnvironmentError::InvalidIntensity));
        }

        let sky = Environment::sky(Degrees::from_millidegrees(35_000), Degrees::from_millidegrees(90_000), 2.5, 1.0)
            .expect("a sky");
        assert!(!sky.is_none());
        assert_eq!(
            Environment::sky(Degrees::from_millidegrees(-11_000), Degrees::ZERO, 2.0, 1.0),
            Err(EnvironmentError::InvalidSunElevation)
        );
        assert_eq!(
            Environment::sky(Degrees::ZERO, Degrees::from_millidegrees(361_000), 2.0, 1.0),
            Err(EnvironmentError::InvalidSunAzimuth)
        );
        assert_eq!(Environment::sky(Degrees::ZERO, Degrees::ZERO, 0.5, 1.0), Err(EnvironmentError::InvalidTurbidity));
        assert_eq!(Environment::sky(Degrees::ZERO, Degrees::ZERO, 2.0, -1.0), Err(EnvironmentError::InvalidIntensity));
        assert!(Environment::None.is_none());
    }

    #[test]
    fn every_bundled_hdri_map_has_a_unique_stable_path_and_an_unknown_builtin_is_refused() {
        assert_eq!(BuiltinHdri::ALL.len(), 14);
        let lighting = BuiltinHdri::ALL.iter().filter(|map| map.set() == BuiltinHdriSet::Lighting).count();
        assert_eq!(lighting, 8);
        assert_eq!(BuiltinHdri::ALL.len() - lighting, 6);
        let mut paths: Vec<&str> = BuiltinHdri::ALL.iter().map(|map| map.path()).collect();
        paths.sort_unstable();
        paths.dedup();
        assert_eq!(paths.len(), 14, "every map has one unique path");
        for map in BuiltinHdri::ALL {
            assert_eq!(BuiltinHdri::from_path(map.path()), Some(map));
            let environment =
                Environment::builtin(map, Degrees::from_millidegrees(15_000), 1.25).expect("a bundled map");
            let Environment::Hdri(hdri) = &environment else { panic!("builtin builds HDRI") };
            assert_eq!(hdri.path(), map.path());
            let text = serde_json::to_string(&environment).expect("serialize");
            let back: Environment = serde_json::from_str(&text).expect("read back");
            assert_eq!(back, environment, "a built-in map round-trips as its path string");
        }
        assert_eq!(BuiltinHdri::from_path("studio.hdr"), None);
        assert_eq!(
            Environment::hdri("builtin:99_missing.hdr", Degrees::ZERO, 1.0),
            Err(EnvironmentError::UnknownBuiltin),
            "a reserved builtin prefix must name a bundled map"
        );
    }

    #[test]
    fn an_environment_round_trips_with_its_tag_and_refuses_an_unknown_mode() {
        let sky = Environment::sky(Degrees::from_millidegrees(20_000), Degrees::from_millidegrees(45_000), 3.0, 2.0)
            .expect("a sky");
        let text = serde_json::to_string(&sky).expect("serialize");
        assert!(text.contains("\"kind\":\"sky\""), "the tag is readable in the wire: {text}");
        let back: Environment = serde_json::from_str(&text).expect("round trip");
        assert_eq!(back, sky);

        let unknown = text.replace("\"kind\":\"sky\"", "\"kind\":\"aurora\"");
        assert_ne!(unknown, text);
        let error = serde_json::from_str::<Environment>(&unknown).expect_err("unknown mode");
        assert!(error.to_string().contains("aurora"), "{error}");

        let picky = text.replace("{\"kind\":\"sky\"", "{\"kind\":\"sky\",\"extra\":1");
        assert!(serde_json::from_str::<Environment>(&picky).is_err(), "unknown fields are refused");
    }

    #[test]
    fn an_unvalidated_deserialized_environment_is_refused_by_validate() {
        let bad: Environment = serde_json::from_str(r#"{"kind":"hdri","path":"","rotation":0,"intensity":1.0}"#)
            .expect("the shape parses");
        assert_eq!(bad.validate(), Err(EnvironmentError::InvalidPath));
    }
}
