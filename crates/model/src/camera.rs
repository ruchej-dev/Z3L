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
        Ok(Self {
            id: wire.id,
            name: wire.name,
            placement: wire.placement,
            pivot_local: wire.pivot_local,
            properties: wire.properties,
            projection: wire.projection,
            lens: wire.lens,
            size: wire.size,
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
