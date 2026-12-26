//! Authored light objects: a sun, a point light or a rectangular emitter, with a colour and an
//! intensity.
//!
//! The built-in key light is a default, not a node. A light the user adds is document data with
//! undo, like a camera ([ADR 0036]).
//!
//! A rectangular emitter is the light a window is: a face of a given size in the light's own plane,
//! emitting along its local `-Z` the way a sun emits along its own (ADR 0247). The three kinds share
//! one colour and one intensity field — a multiplier for a sun, watts for the other two — and the
//! size is meaningful only for the rectangle, exactly as the watts are meaningless for the sun.
//!
//! [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md
//! [ADR 0247]: ../docs/decisions/0247-a-rectangular-light-is-a-face-at-watts.md

use schemars::JsonSchema;
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::{Id, IesError, IesProfile, PivotLocal, Placement, Properties, PropertyError, PropertyValue};

/// The kinds of light a scene can carry.
///
/// A sun lights the whole scene from a direction; a point light radiates from its placement. The
/// built-in key light is a default, not a node ([ADR 0036]).
///
/// [ADR 0036]: ../docs/decisions/0036-cameras-and-lights-are-scene-objects.md
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LightKind {
    /// A directional light, like the sun.
    Sun,
    /// A light radiating from a point.
    Point,
    /// A light radiating from a rectangle in its own plane, like a window.
    Area,
    /// A light radiating from a point inside a cone, like a downlight (Y96).
    Spot,
}

impl LightKind {
    /// Whether this kind carries a size: only a rectangle has one, and its watts spread over its
    /// face instead of over a sphere (ADR 0039, ADR 0247).
    ///
    /// [ADR 0039]: ../docs/decisions/0039-point-lights-use-watts-and-inverse-square-falloff.md
    /// [ADR 0247]: ../docs/decisions/0247-a-rectangular-light-is-a-face-at-watts.md
    pub const fn has_area(self) -> bool {
        matches!(self, Self::Area)
    }
}

/// The shape of an area light's emitting face (Y96).
///
/// In the settings model of this task every shape carries the light's two size sides; a later
/// render task samples the shape the way a tracer does. `Rectangle` is the default and reproduces
/// the face the renderer has always drawn, so a light saved before the shapes existed keeps its
/// look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AreaShape {
    /// A square face, one size for both sides.
    Square,
    /// A rectangular face with its own width and height.
    #[default]
    Rectangle,
    /// A circular disc.
    Disk,
    /// An elliptical face with its own width and height.
    Ellipse,
}

/// The size of a rectangular light's emitting face, in the light's own plane.
///
/// The face is centred on the light's origin and lies in its local `XY`, so a placement turns the
/// rectangle without moving its centre, and the light emits along local `-Z`. The size is carried
/// by every light — a sun and a point light read the default and never use it — because one wire
/// layout for the three kinds is what keeps a switch between them from losing an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightSize {
    /// The side along the light's local `X`.
    width: Length,
    /// The side along the light's local `Y`.
    height: Length,
}

impl LightSize {
    /// The smallest side a rectangle may have.
    pub const MIN: Length = Length::from_micrometres(10_000);

    /// The largest side a rectangle may have: ten metres is a shop window, not a mistake to accept.
    pub const MAX: Length = Length::from_micrometres(10_000_000);

    /// A metre by a metre, which is a window a maker replaces with the real one.
    pub const DEFAULT: Self =
        Self { width: Length::from_micrometres(1_000_000), height: Length::from_micrometres(1_000_000) };

    /// Creates a size after checking that both sides are inside [`LightSize::MIN`]..=[`LightSize::MAX`].
    pub fn new(width: Length, height: Length) -> Result<Self, LightError> {
        if !valid_light_side(width) || !valid_light_side(height) {
            return Err(LightError::InvalidSize);
        }
        Ok(Self { width, height })
    }

    /// The side along the light's local `X`.
    pub const fn width(self) -> Length {
        self.width
    }

    /// The side along the light's local `Y`.
    pub const fn height(self) -> Length {
        self.height
    }
}

impl Default for LightSize {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// One light a bulk create adds in a single revision (U177).
///
/// The draft a preset rig lays out before the tree moves: name, placement and the validated
/// specification of kind, colour, power and face size.
#[derive(Clone, Debug, PartialEq)]
pub struct LightDraft {
    /// User-visible name of the light.
    pub name: String,
    /// Placement relative to the parent container.
    pub placement: Placement,
    /// Kind, colour, intensity and face size.
    pub spec: LightSpec,
}

/// A light the user authored.
///
/// Like a camera it is a scene object with a parent, placement, properties, selection and undo. The
/// built-in key light is used when the scene has no light node.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LightNode {
    id: Id,
    name: String,
    placement: Placement,
    #[serde(default)]
    pivot_local: PivotLocal,
    #[serde(default)]
    properties: Properties,
    kind: LightKind,
    color: [f32; 3],
    intensity: f32,
    size: LightSize,
    #[serde(default = "default_temperature")]
    temperature: f32,
    #[serde(default)]
    use_temperature: bool,
    #[serde(default)]
    exposure: f32,
    #[serde(default = "default_true")]
    cast_shadow: bool,
    #[serde(default = "default_one")]
    diffuse_factor: f32,
    #[serde(default = "default_one")]
    specular_factor: f32,
    #[serde(default = "default_one")]
    volume_factor: f32,
    #[serde(default = "default_true")]
    volume_scatter: bool,
    #[serde(default)]
    angle: Degrees,
    #[serde(default)]
    radius: Length,
    #[serde(default = "default_spot_size")]
    spot_size: Degrees,
    #[serde(default = "default_spot_blend")]
    spot_blend: f32,
    #[serde(default)]
    area_shape: AreaShape,
    #[serde(default = "default_spread")]
    spread: Degrees,
    #[serde(default)]
    normalize: bool,
    #[serde(default)]
    portal: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ies: Option<IesProfile>,
}

fn default_temperature() -> f32 {
    LightNode::DEFAULT_TEMPERATURE
}

fn default_true() -> bool {
    true
}

fn default_one() -> f32 {
    1.0
}

fn default_spot_size() -> Degrees {
    LightNode::DEFAULT_SPOT_SIZE
}

fn default_spot_blend() -> f32 {
    LightNode::DEFAULT_SPOT_BLEND
}

fn default_spread() -> Degrees {
    LightNode::DEFAULT_SPREAD
}

/// What a light is: its kind, colour, intensity and the size of a rectangle's face.
///
/// The four travel together because they are edited together — one command sets a light's kind,
/// colour, watts and size, and a light that took them one at a time could be caught half switched.
/// The size is a [`LightSize::DEFAULT`] for the two kinds that have no face.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LightSpec {
    /// Directional sun, point light, rectangular emitter or spot.
    pub kind: LightKind,
    /// Linear RGB colour, each component inside `0.0..=1.0`.
    pub color: [f32; 3],
    /// A sun's strength in W/m², or a point, area or spot light's radiant power in watts.
    pub intensity: f32,
    /// The face of a rectangular emitter; the kinds without a face carry the default and ignore it.
    pub size: LightSize,
    /// Blackbody temperature in kelvin, [`LightNode::MIN_TEMPERATURE`]`..=`[`LightNode::MAX_TEMPERATURE`];
    /// read only when `use_temperature` is on.
    pub temperature: f32,
    /// Whether the light emits its temperature's colour instead of the stored RGB colour.
    pub use_temperature: bool,
    /// Exposure trim in stops, [`LightNode::MIN_EXPOSURE`]`..=`[`LightNode::MAX_EXPOSURE`].
    pub exposure: f32,
    /// Whether the light is blocked by geometry when a shadow ray runs.
    pub cast_shadow: bool,
    /// Scale on the diffuse lobe, `0.0..=1.0`.
    pub diffuse_factor: f32,
    /// Scale on the specular lobe, `0.0..=1.0`.
    pub specular_factor: f32,
    /// Scale on the volume-scattering lobe, `0.0..=1.0`.
    pub volume_factor: f32,
    /// Whether the light contributes to dust/volume scattering (Blender's Volume Scatter);
    /// off keeps its surface lighting and removes it from the dust shafts.
    pub volume_scatter: bool,
    /// The sun's angular diameter in degrees, `0..=180`; zero is today's exact delta sun.
    pub angle: Degrees,
    /// A point or spot light's emitting sphere radius; zero is today's exact delta lamp.
    pub radius: Length,
    /// A spot's full cone angle in degrees, [`LightNode::MIN_SPOT_SIZE`]`..=`[`LightNode::MAX_SPOT_SIZE`].
    pub spot_size: Degrees,
    /// A spot's cone edge blend, `0.0..=1.0`.
    pub spot_blend: f32,
    /// An area light's face shape.
    pub area_shape: AreaShape,
    /// An area light's spread in degrees, `0..=180`; 180 is the plain one-sided hemisphere.
    pub spread: Degrees,
    /// Whether an area light normalises its power by its face area.
    pub normalize: bool,
    /// Whether an area light is a manual portal.
    pub portal: bool,
}

impl LightSpec {
    /// A sun of `color` and `intensity` W/m² with the neutral model defaults (zero angle: a delta sun).
    pub const fn sun(color: [f32; 3], intensity: f32) -> Self {
        Self::with_defaults(LightKind::Sun, color, intensity, LightSize::DEFAULT)
    }

    /// A point light of `color` and `intensity` watts with the neutral model defaults (zero radius).
    pub const fn point(color: [f32; 3], intensity: f32) -> Self {
        Self::with_defaults(LightKind::Point, color, intensity, LightSize::DEFAULT)
    }

    /// A rectangle of `color`, `intensity` watts and `size`, facing along its own `-Z`.
    pub const fn area(color: [f32; 3], intensity: f32, size: LightSize) -> Self {
        Self::with_defaults(LightKind::Area, color, intensity, size)
    }

    /// A spot of `color`, `intensity` watts and the default 45° cone.
    pub const fn spot(color: [f32; 3], intensity: f32) -> Self {
        Self::with_defaults(LightKind::Spot, color, intensity, LightSize::DEFAULT)
    }

    /// A spec with every neutral model field filled in around the four basic ones.
    pub const fn with_defaults(kind: LightKind, color: [f32; 3], intensity: f32, size: LightSize) -> Self {
        Self {
            kind,
            color,
            intensity,
            size,
            temperature: LightNode::DEFAULT_TEMPERATURE,
            use_temperature: false,
            exposure: 0.0,
            cast_shadow: true,
            diffuse_factor: 1.0,
            specular_factor: 1.0,
            volume_factor: 1.0,
            volume_scatter: true,
            angle: Degrees::ZERO,
            radius: Length::ZERO,
            spot_size: LightNode::DEFAULT_SPOT_SIZE,
            spot_blend: LightNode::DEFAULT_SPOT_BLEND,
            area_shape: AreaShape::Rectangle,
            spread: LightNode::DEFAULT_SPREAD,
            normalize: false,
            portal: false,
        }
    }

    /// The same light of another kind, keeping its colour, watts, size and settings.
    pub const fn with_kind(mut self, kind: LightKind) -> Self {
        self.kind = kind;
        self
    }

    /// Validates every field of the spec, naming the first field that is out of range.
    pub fn validate(&self) -> Result<(), LightError> {
        validate_spec(self)
    }
}

impl Default for LightSpec {
    fn default() -> Self {
        Self::sun([1.0; 3], 1.0)
    }
}

impl LightNode {
    /// Largest accepted intensity.
    pub const MAX_INTENSITY: f32 = 1_000_000.0;

    /// The neutral temperature a light stores when it names no temperature, in kelvin.
    pub const DEFAULT_TEMPERATURE: f32 = 6500.0;
    /// The lowest accepted blackbody temperature, in kelvin.
    pub const MIN_TEMPERATURE: f32 = 1700.0;
    /// The highest accepted blackbody temperature, in kelvin.
    pub const MAX_TEMPERATURE: f32 = 25_000.0;
    /// The lowest accepted exposure trim, in stops.
    pub const MIN_EXPOSURE: f32 = -10.0;
    /// The highest accepted exposure trim, in stops.
    pub const MAX_EXPOSURE: f32 = 10.0;
    /// The largest accepted sun angle.
    pub const MAX_ANGLE: Degrees = Degrees::from_millidegrees(180_000);
    /// The sun angle a freshly created sun starts with: 0.526 degrees.
    pub const CREATION_ANGLE: Degrees = Degrees::from_millidegrees(526);
    /// The largest accepted point or spot radius.
    pub const MAX_RADIUS: Length = Length::from_micrometres(10_000_000);
    /// The radius a freshly created point or spot light starts with: 250 mm.
    pub const CREATION_RADIUS: Length = Length::from_micrometres(250_000);
    /// The smallest accepted spot cone angle.
    pub const MIN_SPOT_SIZE: Degrees = Degrees::from_millidegrees(1_000);
    /// The largest accepted spot cone angle.
    pub const MAX_SPOT_SIZE: Degrees = Degrees::from_millidegrees(180_000);
    /// The default spot cone angle.
    pub const DEFAULT_SPOT_SIZE: Degrees = Degrees::from_millidegrees(45_000);
    /// The default spot cone blend.
    pub const DEFAULT_SPOT_BLEND: f32 = 0.15;
    /// The default area spread: the whole one-sided hemisphere.
    pub const DEFAULT_SPREAD: Degrees = Degrees::from_millidegrees(180_000);
    /// The largest accepted area spread.
    pub const MAX_SPREAD: Degrees = Degrees::from_millidegrees(180_000);

    /// Creates a light after validating every field of its spec.
    pub fn new(id: Id, name: impl Into<String>, placement: Placement, spec: LightSpec) -> Result<Self, LightError> {
        validate_spec(&spec)?;
        Ok(Self {
            id,
            name: name.into(),
            placement,
            pivot_local: PivotLocal::ZERO,
            properties: Properties::new(),
            kind: spec.kind,
            color: spec.color,
            intensity: spec.intensity,
            size: spec.size,
            temperature: spec.temperature,
            use_temperature: spec.use_temperature,
            exposure: spec.exposure,
            cast_shadow: spec.cast_shadow,
            diffuse_factor: spec.diffuse_factor,
            specular_factor: spec.specular_factor,
            volume_factor: spec.volume_factor,
            volume_scatter: spec.volume_scatter,
            angle: spec.angle,
            radius: spec.radius,
            spot_size: spec.spot_size,
            spot_blend: spec.spot_blend,
            area_shape: spec.area_shape,
            spread: spec.spread,
            normalize: spec.normalize,
            portal: spec.portal,
            ies: None,
        })
    }

    /// The stable light id.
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

    /// The manipulation pivot in the light's own frame.
    pub const fn pivot_local(&self) -> PivotLocal {
        self.pivot_local
    }

    /// The light kind.
    pub const fn kind(&self) -> LightKind {
        self.kind
    }

    /// The linear RGB colour.
    pub const fn color(&self) -> [f32; 3] {
        self.color
    }

    /// The intensity multiplier, or the radiant power in watts for the two lights that radiate.
    pub const fn intensity(&self) -> f32 {
        self.intensity
    }

    /// The face of a rectangular emitter, in the light's own plane.
    pub const fn size(&self) -> LightSize {
        self.size
    }

    /// The light's kind, colour, intensity, size and full renderer settings, which is what a
    /// command writes.
    pub const fn spec(&self) -> LightSpec {
        LightSpec {
            kind: self.kind,
            color: self.color,
            intensity: self.intensity,
            size: self.size,
            temperature: self.temperature,
            use_temperature: self.use_temperature,
            exposure: self.exposure,
            cast_shadow: self.cast_shadow,
            diffuse_factor: self.diffuse_factor,
            specular_factor: self.specular_factor,
            volume_factor: self.volume_factor,
            volume_scatter: self.volume_scatter,
            angle: self.angle,
            radius: self.radius,
            spot_size: self.spot_size,
            spot_blend: self.spot_blend,
            area_shape: self.area_shape,
            spread: self.spread,
            normalize: self.normalize,
            portal: self.portal,
        }
    }

    /// The blackbody temperature in kelvin stored beside the colour.
    pub const fn temperature(&self) -> f32 {
        self.temperature
    }

    /// Whether the light emits its temperature's colour rather than its RGB colour.
    pub const fn use_temperature(&self) -> bool {
        self.use_temperature
    }

    /// The exposure trim in stops.
    pub const fn exposure(&self) -> f32 {
        self.exposure
    }

    /// Whether the light casts shadows.
    pub const fn cast_shadow(&self) -> bool {
        self.cast_shadow
    }

    /// Scale on the diffuse lobe.
    pub const fn diffuse_factor(&self) -> f32 {
        self.diffuse_factor
    }

    /// Scale on the specular lobe.
    pub const fn specular_factor(&self) -> f32 {
        self.specular_factor
    }

    /// Scale on the volume-scattering lobe.
    pub const fn volume_factor(&self) -> f32 {
        self.volume_factor
    }

    /// Whether the light contributes to dust/volume scattering.
    pub const fn volume_scatter(&self) -> bool {
        self.volume_scatter
    }

    /// The sun's angular diameter in degrees.
    pub const fn angle(&self) -> Degrees {
        self.angle
    }

    /// A point or spot light's emitting radius.
    pub const fn radius(&self) -> Length {
        self.radius
    }

    /// A spot's full cone angle in degrees.
    pub const fn spot_size(&self) -> Degrees {
        self.spot_size
    }

    /// A spot's cone edge blend.
    pub const fn spot_blend(&self) -> f32 {
        self.spot_blend
    }

    /// An area light's face shape.
    pub const fn area_shape(&self) -> AreaShape {
        self.area_shape
    }

    /// An area light's spread in degrees.
    pub const fn spread(&self) -> Degrees {
        self.spread
    }

    /// Whether an area light normalises its power by its face area.
    pub const fn normalize(&self) -> bool {
        self.normalize
    }

    /// Whether an area light is a manual portal.
    pub const fn portal(&self) -> bool {
        self.portal
    }

    /// The photometric profile that shapes this light's beam, or `None` for a bare emitter.
    ///
    /// The profile is candela against the light's own local directions, so it belongs to the lamp
    /// it describes and travels with the node (Y32). A profile on a sun is stored and unused: the
    /// sun is a parallel beam with no luminaire around it.
    pub fn ies(&self) -> Option<&IesProfile> {
        self.ies.as_ref()
    }

    /// Replaces the photometric profile, validating it before the node changes.
    pub fn set_ies(&mut self, ies: Option<IesProfile>) -> Result<(), IesError> {
        if let Some(profile) = &ies {
            profile.validate()?;
        }
        self.ies = ies;
        Ok(())
    }

    /// Replaces every field of the light's spec after validating them.
    pub fn set_params(&mut self, spec: LightSpec) -> Result<(), LightError> {
        validate_spec(&spec)?;
        self.kind = spec.kind;
        self.color = spec.color;
        self.intensity = spec.intensity;
        self.size = spec.size;
        self.temperature = spec.temperature;
        self.use_temperature = spec.use_temperature;
        self.exposure = spec.exposure;
        self.cast_shadow = spec.cast_shadow;
        self.diffuse_factor = spec.diffuse_factor;
        self.specular_factor = spec.specular_factor;
        self.volume_factor = spec.volume_factor;
        self.volume_scatter = spec.volume_scatter;
        self.angle = spec.angle;
        self.radius = spec.radius;
        self.spot_size = spec.spot_size;
        self.spot_blend = spec.spot_blend;
        self.area_shape = spec.area_shape;
        self.spread = spec.spread;
        self.normalize = spec.normalize;
        self.portal = spec.portal;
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

    /// The typed properties of this light.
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

pub(crate) fn valid_light_color(color: [f32; 3]) -> bool {
    color.iter().all(|value| value.is_finite() && (0.0..=1.0).contains(value))
}

pub(crate) fn valid_light_intensity(intensity: f32) -> bool {
    intensity.is_finite() && (0.0..=LightNode::MAX_INTENSITY).contains(&intensity)
}

fn valid_light_side(side: Length) -> bool {
    (LightSize::MIN..=LightSize::MAX).contains(&side)
}

pub(crate) fn valid_light_size(size: LightSize) -> bool {
    valid_light_side(size.width) && valid_light_side(size.height)
}

/// Whether a temperature is finite and inside its range.
pub(crate) fn valid_light_temperature(temperature: f32) -> bool {
    temperature.is_finite() && (LightNode::MIN_TEMPERATURE..=LightNode::MAX_TEMPERATURE).contains(&temperature)
}

/// Whether an exposure trim is finite and inside its range.
pub(crate) fn valid_light_exposure(exposure: f32) -> bool {
    exposure.is_finite() && (LightNode::MIN_EXPOSURE..=LightNode::MAX_EXPOSURE).contains(&exposure)
}

/// Whether a lobe scale is finite and inside `0..=1`.
pub(crate) fn valid_light_factor(factor: f32) -> bool {
    factor.is_finite() && (0.0..=1.0).contains(&factor)
}

/// Whether a sun angle is inside `0..=180` degrees.
pub(crate) fn valid_light_angle(angle: Degrees) -> bool {
    (Degrees::ZERO..=LightNode::MAX_ANGLE).contains(&angle)
}

/// Whether a point or spot radius is inside `0..=10 m`.
pub(crate) fn valid_light_radius(radius: Length) -> bool {
    (Length::ZERO..=LightNode::MAX_RADIUS).contains(&radius)
}

/// Whether a spot cone angle is inside `1..=180` degrees.
pub(crate) fn valid_light_spot_size(size: Degrees) -> bool {
    (LightNode::MIN_SPOT_SIZE..=LightNode::MAX_SPOT_SIZE).contains(&size)
}

/// Whether a spot cone blend is finite and inside `0..=1`.
pub(crate) fn valid_light_spot_blend(blend: f32) -> bool {
    blend.is_finite() && (0.0..=1.0).contains(&blend)
}

/// Whether an area spread is inside `0..=180` degrees.
pub(crate) fn valid_light_spread(spread: Degrees) -> bool {
    (Degrees::ZERO..=LightNode::MAX_SPREAD).contains(&spread)
}

/// Validates every field of a light spec, naming the first field that is out of range.
pub(crate) fn validate_spec(spec: &LightSpec) -> Result<(), LightError> {
    if !valid_light_color(spec.color) {
        return Err(LightError::InvalidColor);
    }
    if !valid_light_intensity(spec.intensity) {
        return Err(LightError::InvalidIntensity);
    }
    if !valid_light_size(spec.size) {
        return Err(LightError::InvalidSize);
    }
    if !valid_light_temperature(spec.temperature) {
        return Err(LightError::InvalidTemperature);
    }
    if !valid_light_exposure(spec.exposure) {
        return Err(LightError::InvalidExposure);
    }
    if !valid_light_factor(spec.diffuse_factor) {
        return Err(LightError::InvalidDiffuseFactor);
    }
    if !valid_light_factor(spec.specular_factor) {
        return Err(LightError::InvalidSpecularFactor);
    }
    if !valid_light_factor(spec.volume_factor) {
        return Err(LightError::InvalidVolumeFactor);
    }
    if !valid_light_angle(spec.angle) {
        return Err(LightError::InvalidAngle);
    }
    if !valid_light_radius(spec.radius) {
        return Err(LightError::InvalidRadius);
    }
    if !valid_light_spot_size(spec.spot_size) {
        return Err(LightError::InvalidSpotSize);
    }
    if !valid_light_spot_blend(spec.spot_blend) {
        return Err(LightError::InvalidSpotBlend);
    }
    if !valid_light_spread(spec.spread) {
        return Err(LightError::InvalidSpread);
    }
    Ok(())
}

/// A serialization failure of a light node.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum LightError {
    /// A colour component is not finite or outside `0.0..=1.0`.
    #[error("light colour must be finite and inside the unit range")]
    InvalidColor,
    /// The intensity is not finite or outside its range.
    #[error("light intensity must be finite and non-negative")]
    InvalidIntensity,
    /// A rectangle's side is outside its range.
    #[error("a light's face must be at least 10 mm and at most 10 000 mm a side")]
    InvalidSize,
    /// A colour temperature is outside its range.
    #[error("light temperature must be between 1700 K and 25000 K")]
    InvalidTemperature,
    /// The exposure trim is outside its range.
    #[error("light exposure must be between -10 and 10 stops")]
    InvalidExposure,
    /// The diffuse lobe scale is outside its range.
    #[error("light diffuse factor must be between 0 and 1")]
    InvalidDiffuseFactor,
    /// The specular lobe scale is outside its range.
    #[error("light specular factor must be between 0 and 1")]
    InvalidSpecularFactor,
    /// The volume lobe scale is outside its range.
    #[error("light volume factor must be between 0 and 1")]
    InvalidVolumeFactor,
    /// The sun angle is outside its range.
    #[error("a sun's angle must be between 0 and 180 degrees")]
    InvalidAngle,
    /// The point or spot radius is outside its range.
    #[error("a light's radius must be between 0 and 10 000 mm")]
    InvalidRadius,
    /// The spot cone angle is outside its range.
    #[error("a spot's size must be between 1 and 180 degrees")]
    InvalidSpotSize,
    /// The spot cone blend is outside its range.
    #[error("a spot's blend must be between 0 and 1")]
    InvalidSpotBlend,
    /// The area spread is outside its range.
    #[error("an area light's spread must be between 0 and 180 degrees")]
    InvalidSpread,
    /// The light's photometric profile is malformed.
    #[error(transparent)]
    Ies(#[from] IesError),
}

/// Serialized form of [`LightNode`]; validation happens in its `TryFrom` implementation.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LightNodeWire {
    id: Id,
    name: String,
    placement: Placement,
    #[serde(default)]
    pivot_local: PivotLocal,
    #[serde(default)]
    properties: Properties,
    kind: LightKind,
    color: [f32; 3],
    intensity: f32,
    size: LightSize,
    #[serde(default = "default_temperature")]
    temperature: f32,
    #[serde(default)]
    use_temperature: bool,
    #[serde(default)]
    exposure: f32,
    #[serde(default = "default_true")]
    cast_shadow: bool,
    #[serde(default = "default_one")]
    diffuse_factor: f32,
    #[serde(default = "default_one")]
    specular_factor: f32,
    #[serde(default = "default_one")]
    volume_factor: f32,
    #[serde(default = "default_true")]
    volume_scatter: bool,
    #[serde(default)]
    angle: Degrees,
    #[serde(default)]
    radius: Length,
    #[serde(default = "default_spot_size")]
    spot_size: Degrees,
    #[serde(default = "default_spot_blend")]
    spot_blend: f32,
    #[serde(default)]
    area_shape: AreaShape,
    #[serde(default = "default_spread")]
    spread: Degrees,
    #[serde(default)]
    normalize: bool,
    #[serde(default)]
    portal: bool,
    #[serde(default)]
    ies: Option<IesProfile>,
}

impl TryFrom<LightNodeWire> for LightNode {
    type Error = LightError;

    fn try_from(wire: LightNodeWire) -> Result<Self, Self::Error> {
        let spec = LightSpec {
            kind: wire.kind,
            color: wire.color,
            intensity: wire.intensity,
            size: wire.size,
            temperature: wire.temperature,
            use_temperature: wire.use_temperature,
            exposure: wire.exposure,
            cast_shadow: wire.cast_shadow,
            diffuse_factor: wire.diffuse_factor,
            specular_factor: wire.specular_factor,
            volume_factor: wire.volume_factor,
            volume_scatter: wire.volume_scatter,
            angle: wire.angle,
            radius: wire.radius,
            spot_size: wire.spot_size,
            spot_blend: wire.spot_blend,
            area_shape: wire.area_shape,
            spread: wire.spread,
            normalize: wire.normalize,
            portal: wire.portal,
        };
        validate_spec(&spec)?;
        if let Some(profile) = &wire.ies {
            profile.validate()?;
        }
        Ok(Self {
            id: wire.id,
            name: wire.name,
            placement: wire.placement,
            pivot_local: wire.pivot_local,
            properties: wire.properties,
            kind: wire.kind,
            color: wire.color,
            intensity: wire.intensity,
            size: wire.size,
            temperature: wire.temperature,
            use_temperature: wire.use_temperature,
            exposure: wire.exposure,
            cast_shadow: wire.cast_shadow,
            diffuse_factor: wire.diffuse_factor,
            specular_factor: wire.specular_factor,
            volume_factor: wire.volume_factor,
            volume_scatter: wire.volume_scatter,
            angle: wire.angle,
            radius: wire.radius,
            spot_size: wire.spot_size,
            spot_blend: wire.spot_blend,
            area_shape: wire.area_shape,
            spread: wire.spread,
            normalize: wire.normalize,
            portal: wire.portal,
            ies: wire.ies,
        })
    }
}

impl<'de> Deserialize<'de> for LightNode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        LightNodeWire::deserialize(deserializer)?.try_into().map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;

    #[test]
    fn a_light_colour_or_intensity_outside_its_range_is_rejected_on_build_and_load() {
        let id = Id::new(6).expect("id");
        assert_eq!(
            LightNode::new(id, "Key", Placement::IDENTITY, LightSpec::point([1.5, 0.0, 0.0], 1.0)),
            Err(LightError::InvalidColor)
        );
        assert_eq!(
            LightNode::new(id, "Key", Placement::IDENTITY, LightSpec::point([1.0, 1.0, 1.0], f32::NAN)),
            Err(LightError::InvalidIntensity)
        );
        assert_eq!(
            LightNode::new(id, "Key", Placement::IDENTITY, LightSpec::point([0.0; 3], -1.0)),
            Err(LightError::InvalidIntensity)
        );

        let light = LightNode::new(id, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("light");
        let text = serde_json::to_string(&light).expect("serialize");
        let too_bright = text.replace("\"intensity\":1.0", "\"intensity\":-2.0");
        assert_ne!(too_bright, text);
        assert!(serde_json::from_str::<LightNode>(&too_bright).is_err());
    }

    #[test]
    fn a_rectangle_carries_a_size_and_the_two_other_kinds_carry_the_default() {
        let id = Id::new(7).expect("id");
        let window =
            LightSize::new(Length::from_micrometres(1_200_000), Length::from_micrometres(1_400_000)).expect("a window");
        let light =
            LightNode::new(id, "Window", Placement::IDENTITY, LightSpec::area([1.0; 3], 40.0, window)).expect("light");
        assert_eq!(light.kind(), LightKind::Area);
        assert_eq!(light.size(), window);
        assert_eq!(light.spec(), LightSpec::area([1.0; 3], 40.0, window));
        let sun = LightNode::new(id, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("sun");
        assert_eq!(sun.size(), LightSize::DEFAULT);
        assert!(LightKind::Area.has_area());
        assert!(!LightKind::Sun.has_area() && !LightKind::Point.has_area());
    }

    #[test]
    fn a_kind_this_build_does_not_know_is_a_readable_load_error() {
        // ADR 0096: a file from a newer build is a sentence, never a silent reinterpretation, and the
        // sentence names the word the document carried.
        let id = Id::new(9).expect("id");
        let light = LightNode::new(id, "Key", Placement::IDENTITY, LightSpec::sun([1.0; 3], 1.0)).expect("light");
        let text = serde_json::to_string(&light).expect("serialize");
        let unknown = text.replace("\"kind\":\"sun\"", "\"kind\":\"laser\"");
        assert_ne!(unknown, text);
        let error = serde_json::from_str::<LightNode>(&unknown).expect_err("a laser is not a kind");
        assert!(error.to_string().contains("laser"), "{error}");
    }

    #[test]
    fn a_spot_and_all_new_light_settings_round_trip_and_validate_by_name() {
        let id = Id::new(11).expect("id");
        let mut spec = LightSpec::spot([1.0, 0.9, 0.8], 250.0);
        spec.temperature = 3200.0;
        spec.use_temperature = true;
        spec.exposure = 1.5;
        spec.cast_shadow = false;
        spec.diffuse_factor = 0.8;
        spec.specular_factor = 0.5;
        spec.volume_factor = 0.25;
        spec.volume_scatter = false;
        spec.radius = Length::from_millimetres(125).expect("radius");
        spec.spot_size = Degrees::from_millidegrees(30_000);
        spec.spot_blend = 0.4;
        spec.area_shape = AreaShape::Disk;
        spec.spread = Degrees::from_millidegrees(90_000);
        spec.normalize = true;
        spec.portal = true;
        let light = LightNode::new(id, "Downlight", Placement::IDENTITY, spec).expect("a spot");
        assert_eq!(light.kind(), LightKind::Spot);
        assert_eq!(light.spec(), spec);
        let text = serde_json::to_string(&light).expect("serialize");
        for key in [
            "temperature",
            "use_temperature",
            "exposure",
            "cast_shadow",
            "diffuse_factor",
            "specular_factor",
            "volume_factor",
            "volume_scatter",
            "angle",
            "radius",
            "spot_size",
            "spot_blend",
            "area_shape",
            "spread",
            "normalize",
            "portal",
        ] {
            assert!(text.contains(&format!("\"{key}\"")), "the wire carries `{key}`: {text}");
        }
        let back: LightNode = serde_json::from_str(&text).expect("load");
        assert_eq!(back, light);
        assert!(!back.volume_scatter(), "the volume-scatter switch survives save and load");

        // Each range is refused on build and load with a sentence that names the field.
        type Case = (&'static str, LightError, fn(&mut LightSpec));
        let cases: [Case; 10] = [
            ("temperature", LightError::InvalidTemperature, |s| s.temperature = 100.0),
            ("exposure", LightError::InvalidExposure, |s| s.exposure = 20.0),
            ("diffuse", LightError::InvalidDiffuseFactor, |s| s.diffuse_factor = 1.5),
            ("specular", LightError::InvalidSpecularFactor, |s| s.specular_factor = -0.1),
            ("volume", LightError::InvalidVolumeFactor, |s| s.volume_factor = 2.0),
            ("angle", LightError::InvalidAngle, |s| s.angle = Degrees::from_millidegrees(-1)),
            ("radius", LightError::InvalidRadius, |s| s.radius = Length::from_micrometres(-1)),
            ("spot", LightError::InvalidSpotSize, |s| s.spot_size = Degrees::ZERO),
            ("blend", LightError::InvalidSpotBlend, |s| s.spot_blend = 1.5),
            ("spread", LightError::InvalidSpread, |s| s.spread = Degrees::from_millidegrees(181_000)),
        ];
        for (word, expected, break_field) in cases {
            let mut broken = spec;
            break_field(&mut broken);
            assert_eq!(LightNode::new(id, "Bad", Placement::IDENTITY, broken), Err(expected.clone()));
            assert!(expected.to_string().contains(word), "`{word}`: {expected}");
        }
        let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
        value["spot_blend"] = serde_json::json!(2.0);
        assert!(serde_json::from_value::<LightNode>(value).is_err(), "a load refuses the same range");
    }

    #[test]
    fn a_bare_light_wire_takes_the_neutral_model_defaults() {
        let bare = r#"{
            "id": 12, "name": "Key", "placement": {"translation":[0,0,0],"rotation":[0,0,0,1]},
            "kind": "sun", "color": [1,1,1], "intensity": 1.0,
            "size": {"width": 1000000, "height": 1000000}
        }"#;
        let light: LightNode = serde_json::from_str(bare).expect("model defaults fill the absent fields");
        assert_eq!(light.angle(), Degrees::ZERO, "the model default is a delta sun");
        assert_eq!(light.radius(), Length::ZERO, "and a delta lamp");
        assert_eq!(light.temperature(), LightNode::DEFAULT_TEMPERATURE);
        assert!(light.cast_shadow());
        assert_eq!(light.spot_size(), LightNode::DEFAULT_SPOT_SIZE);
        assert_eq!(light.spot_blend(), LightNode::DEFAULT_SPOT_BLEND);
        assert_eq!(light.area_shape(), AreaShape::Rectangle);
        assert_eq!(light.spread(), LightNode::DEFAULT_SPREAD);
    }

    #[test]
    fn a_face_outside_its_range_is_refused_on_build_and_load() {
        let id = Id::new(8).expect("id");
        assert_eq!(
            LightSize::new(Length::from_micrometres(1_000), LightSize::DEFAULT.height()),
            Err(LightError::InvalidSize)
        );
        assert_eq!(
            LightSize::new(LightSize::DEFAULT.width(), Length::from_micrometres(20_000_000)),
            Err(LightError::InvalidSize)
        );
        assert_eq!(
            LightSize::new(Length::from_micrometres(-1_000_000), LightSize::DEFAULT.height()),
            Err(LightError::InvalidSize)
        );

        // Both extremes are inside the range, and a light of either survives the wire; a file whose
        // face is outside it is an error rather than a rectangle that gives no light.
        for size in [
            LightSize::new(LightSize::MIN, LightSize::MIN).expect("the smallest face"),
            LightSize::new(LightSize::MAX, LightSize::MAX).expect("the largest face"),
        ] {
            let light =
                LightNode::new(id, "Window", Placement::IDENTITY, LightSpec::area([1.0; 3], 1.0, size)).expect("light");
            let text = serde_json::to_string(&light).expect("serialize");
            let back: LightNode = serde_json::from_str(&text).expect("a face inside the range loads");
            assert_eq!(back.size(), size);
            let mut broken: serde_json::Value = serde_json::from_str(&text).expect("valid json");
            broken["size"]["width"] = serde_json::json!(0);
            assert!(serde_json::from_value::<LightNode>(broken).is_err(), "a face of no width is refused");
        }
    }
}
