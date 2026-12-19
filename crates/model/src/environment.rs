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
