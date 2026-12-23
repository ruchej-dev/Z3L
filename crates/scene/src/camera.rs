//! The orbit camera, its projection and the basis a standard view uses.
//!
//! A camera looks at a target from a point on a sphere given by yaw and pitch; it is view state,
//! never document data, and an authored camera node pins it to an explicit basis instead (ADR 0029).
//!
//! The contract is millimetres and radians: the target, `distance`, the orthographic visible height
//! and the near and far planes are millimetres, the yaw, pitch, roll and field of view radians. The
//! near plane is a share of the orbit distance ([`Camera::near`]) and the far plane is
//! [`MAX_DISTANCE_MM`], both along the view axis, so [`Camera::project_ndc`] refuses a point at or
//! behind the near plane. A fixed near plane sliced the boards a person zoomed into, because a
//! pointer-anchored zoom can leave the eye less than a millimetre from a face (X145). Navigation is
//! total: a hostile delta is ignored, the pitch stays inside [`MIN_PITCH`]..=[`MAX_PITCH`], the distance
//! inside [`MIN_DISTANCE_MM`]..=[`MAX_DISTANCE_MM`], and the yaw and roll wrap into `0..TAU`.
//!
//! It refuses a non-finite target or a distance outside the supported range ([`CameraError`]), and
//! it refuses to move a camera pinned to an authored basis with [`Camera::looked_from`]: orbit,
//! pan, zoom and roll leave that camera alone.
//!
//! It does not own the frame, the grid or the picking result: [`Camera::ray_ndc`] produces a
//! [`Ray`], and picking itself lives in [`crate::ray`].
//!
//! The surface is over B6's 26 public items because it is one type's: a [`Camera`]'s constructor,
//! accessors, navigation calls and projection conversions change together with [`Projection`], and
//! every one of them is a question about the same value.
//!
//! Changes when: the orbit model, the projection or the authored basis changes.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_8, PI, TAU};

use geom::{DMat4, DVec2, DVec3};
use thiserror::Error;

use crate::ray::Ray;

/// The default vertical field of view, in radians (45 degrees).
pub const DEFAULT_FOV_Y: f64 = FRAC_PI_4;

/// Lowest camera pitch, in radians: a bottom view looks straight up the view plane.
pub const MIN_PITCH: f64 = -FRAC_PI_2;

/// Highest camera pitch, in radians: a top view looks straight down the view plane.
pub const MAX_PITCH: f64 = FRAC_PI_2;

/// How far outside the viewport a pointer ray is still accepted, in normalized device coordinates.
///
/// A drag can leave the viewport, so a little beyond ±1 is valid. The limit keeps a hostile or
/// accidental huge coordinate from turning the ray into an unusable vector.
const NDC_LIMIT: f64 = 16.0;
/// Below this horizontal length an eye direction counts as a pole, in millimetres.
///
/// A pole is a top or bottom view: the direction is parallel to `Z`, so it does not say which way
/// is up. The bound matches the one [`Camera::look_from`] uses to leave the yaw alone.
pub const POLE_TOLERANCE: f64 = 1.0e-9;

/// The canonical up of a standard view, as a world direction.
///
/// A top or bottom view looks along `±Z`, where a `+Z` up is parallel to the view and undefined, so
/// the elevation takes `+Y` up; every other view keeps `+Z` up. The shell passes this to
/// [`Camera::look_from_oriented`], so clicking the orientation widget and choosing a preset land on
/// the same basis.
pub fn canonical_up(direction: DVec3) -> DVec3 {
    if direction.x.abs() <= POLE_TOLERANCE && direction.y.abs() <= POLE_TOLERANCE { DVec3::Y } else { DVec3::Z }
}

/// Closest camera distance from its target, in millimetres.
pub const MIN_DISTANCE_MM: f64 = 10.0;

/// The narrowest field of view the render place's free camera zooms to, in radians.
///
/// A render view zooms by narrowing its lens rather than walking the eye toward the orbit target:
/// that target is a fixed point a metre ahead of an authored camera and a dolly toward it saturated
/// after a couple of times of zoom, so the wheel stopped (U167). A ten-thousandth of a radian is
/// about 0.006°, some eight thousand times narrower than the default field of view and far past
/// anything a furniture scene needs.
pub const RENDER_MIN_FOV: f64 = 1.0e-4;

/// Farthest camera distance from its target, in millimetres.
pub const MAX_DISTANCE_MM: f64 = 1.0e6;

/// How far in front of the eye the near plane sits, as a share of the orbit distance.
///
/// A thousandth is 10 µm at [`MIN_DISTANCE_MM`] and 1.2 mm at the default 1200 mm: close enough that
/// the boards a person zooms into are never sliced by the clip plane, and far enough that the depth
/// buffer keeps its resolution at the far side of the same view. A constant near plane was the slice
/// (X145).
const NEAR_RATIO: f64 = 1.0e-3;

/// The closest the near plane may sit to the eye, in millimetres.
///
/// A distance is validated on construction and clamped on every zoom, so the floor only ever answers
/// a broken value: no view this program can make stands at it.
const MIN_NEAR_MM: f64 = 1.0e-3;

/// The smallest height an orthographic view may show, in millimetres.
///
/// An orthographic zoom scales the visible height alone, so it needs its own floor: a view that
/// shows nothing at all is not a closer look at anything.
const MIN_HEIGHT_MM: f64 = 1.0e-3;

/// The tangent of half the default field of view: the one number a height and the distance that
/// shows it are a multiplication apart by ([`Camera::toggle_projection`]).
const HALF_FOV_TAN: f64 = 0.414_213_562_373_095_1;

/// The largest height an orthographic view may show, in millimetres.
///
/// The height the farthest camera shows at the default field of view, so a view wound out to the
/// widest frame still has a distance to stand at when it switches to perspective (X120, X146).
const MAX_HEIGHT_MM: f64 = 2.0 * MAX_DISTANCE_MM * HALF_FOV_TAN;

/// The distance a lens focuses at until a render names its own, in millimetres.
///
/// A metre and a fifth is the default camera's own distance, so a lens switched on over an untouched
/// view focuses on the point the viewport orbits: the frame a person is looking at (Y5).
pub const DEFAULT_FOCUS_MM: f64 = 1200.0;

/// How far past a distance limit a computed distance may sit and still count as the limit.
///
/// A visible height is a multiplication away from the distance that shows it, so a view wound out to
/// [`MAX_DISTANCE_MM`] asks for a distance a rounding step or two beyond it. A billionth is far
/// below what a viewport can show and far above what a double loses here (X120).
const DISTANCE_SLACK: f64 = 1.0e-9;

/// A reason why a camera could not be constructed.
#[derive(Clone, Copy, Debug, Error, PartialEq)]
pub enum CameraError {
    /// The orbit target contains a NaN or an infinity.
    #[error("camera target must be finite")]
    NonFiniteTarget,
    /// The distance is outside the supported range.
    #[error("camera distance must be finite and between 10 and 1,000,000 mm, got {distance}")]
    InvalidDistance {
        /// The rejected distance.
        distance: f64,
    },
    /// A lens radius or a focus distance is outside the supported range.
    #[error("a lens needs a radius of 0 to {MAX_APERTURE_MM} mm and a focus of 1 to {MAX_DISTANCE_MM} mm")]
    InvalidLens,
}

/// The largest lens radius a camera accepts, in millimetres.
///
/// Half a metre is a lens no camera has and a number a mistyped field can reach; past it the blur is
/// a smear of the whole frame and the answer is the sentence, not the picture.
pub const MAX_APERTURE_MM: f64 = 500.0;

/// How a camera projects the scene onto the viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// A perspective view with a vertical field of view in radians.
    Perspective {
        /// Vertical field of view in radians, strictly between zero and pi.
        fov_y: f64,
    },
    /// An orthographic view with a fixed visible height.
    Orthographic {
        /// Visible height in millimetres.
        height: f64,
    },
}

impl Projection {
    /// Whether the parameters are finite and inside their accepted range.
    pub fn is_valid(self) -> bool {
        match self {
            Self::Perspective { fov_y } => fov_y.is_finite() && fov_y > 1.0e-6 && fov_y < PI - 1.0e-6,
            Self::Orthographic { height } => height.is_finite() && height > 0.0,
        }
    }

    /// The world height this projection shows at `distance` millimetres from the eye.
    fn visible_height_at(self, distance: f64) -> f64 {
        match self {
            Self::Perspective { fov_y } => 2.0 * distance * (fov_y * 0.5).tan(),
            Self::Orthographic { height } => height,
        }
    }
}

/// What a projection switch did with the visible height it promises.
///
/// A switch keeps the frame the maker was looking at, or it does nothing and says why: a camera
/// that silently clamped its distance would show another frame than the one the toggle promised
/// (X120).
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use = "a switch with no height to keep is the caller's to repair, not a silent clamp"]
pub enum ProjectionToggle {
    /// The projection changed and the visible height at the target is the one the view had.
    Kept,
    /// The view is pinned to an authored basis, so the viewport may not switch it.
    Pinned,
    /// Perspective has no supported distance that shows this height, so nothing moved.
    ///
    /// The caller refits the view on the scene: a frame that holds the whole model is one every
    /// projection can show.
    NoDistance {
        /// The visible height the view had, in millimetres.
        height: f64,
    },
}

impl ProjectionToggle {
    /// Whether the switch happened.
    pub const fn kept(self) -> bool {
        matches!(self, Self::Kept)
    }

    /// Whether the view has to be refitted before the switch can happen at all.
    pub const fn needs_refit(self) -> bool {
        matches!(self, Self::NoDistance { .. })
    }
}

/// An explicit view basis supplied by an authored camera node.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FixedBasis {
    eye: DVec3,
    right: DVec3,
    up: DVec3,
    forward: DVec3,
}

/// An orbit camera in a right-handed, Z-up world.
///
/// The camera looks at `target` from a point on a sphere described by `yaw` (around world Z) and
/// `pitch` (above the XY plane). A `roll` turns the view about its own axis without moving the eye,
/// the target or the forward direction. Physical lengths are millimetres; the camera lives in view
/// state, never in the document. An authored camera pins an explicit basis with
/// [`Camera::looked_from`]; orbit, pan, zoom and `look_from` then leave it alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    target: DVec3,
    yaw: f64,
    pitch: f64,
    roll: f64,
    distance: f64,
    projection: Projection,
    fixed: Option<FixedBasis>,
    /// Lens radius in millimetres, zero for a pinhole.
    aperture: f64,
    /// Distance from the eye to the plane the lens focuses on, in millimetres.
    focus: f64,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: DVec3::ZERO,
            yaw: 2.8 * FRAC_PI_8,
            pitch: 30.0 * PI / 180.0,
            roll: 0.0,
            distance: 1200.0,
            projection: Projection::Perspective { fov_y: DEFAULT_FOV_Y },
            fixed: None,
            // The default camera is a pinhole: a viewport has no film, and a sharp picture is what a
            // catalogue image usually wants. A lens is the camera's own and the document's — this is
            // the frame's copy of it (Y11, ADR 0249).
            aperture: 0.0,
            focus: DEFAULT_FOCUS_MM,
        }
    }
}

impl Camera {
    /// Creates a camera looking at `target` from `distance` millimetres away.
    pub fn new(target: DVec3, distance: f64) -> Result<Self, CameraError> {
        if !target.is_finite() {
            return Err(CameraError::NonFiniteTarget);
        }
        if !distance.is_finite() || !(MIN_DISTANCE_MM..=MAX_DISTANCE_MM).contains(&distance) {
            return Err(CameraError::InvalidDistance { distance });
        }
        Ok(Self { target, distance, ..Self::default() })
    }

    /// The point the camera orbits around.
    pub const fn target(self) -> DVec3 {
        self.target
    }

    /// The horizontal orbit angle in radians.
    pub const fn yaw(self) -> f64 {
        self.yaw
    }

    /// The vertical orbit angle in radians.
    pub const fn pitch(self) -> f64 {
        self.pitch
    }

    /// The view roll about the camera's own forward axis, in radians, in `0..TAU`.
    ///
    /// A positive roll turns the image counter-clockwise. The roll is view state like yaw and
    /// pitch, never document data (ADR 0029, 0078).
    pub const fn roll(self) -> f64 {
        self.roll
    }

    /// The distance from the target in millimetres.
    pub const fn distance(self) -> f64 {
        self.distance
    }

    /// How close to the eye the view volume begins, in millimetres along the forward axis.
    ///
    /// A perspective view begins a thousandth of the orbit distance in front of the eye rather than at
    /// a constant, so a zoom into a board never slices it: a pointer-anchored zoom slides the target
    /// across the view plane, which can leave the eye half a millimetre from a face, and a plane fixed
    /// at one millimetre cut the model open there (X145). The share also keeps the depth buffer's
    /// resolution proportional to the zoom, because the far plane is a constant and the near plane
    /// sets that resolution.
    ///
    /// A navigable orthographic view begins a kilometre *behind* the eye. A parallel image has no eye
    /// to speak of — a point's depth along the view axis changes nothing on screen — so clipping at
    /// the eye would hide geometry that belongs in the picture: a view that a zoom or a projection
    /// switch left with its eye inside the cabinet lost the near half of it (X146). A pinned camera
    /// is a picture taken from a point and keeps its own planes.
    pub(crate) fn near(self) -> f64 {
        match self.projection {
            Projection::Orthographic { .. } if self.fixed.is_none() => -MAX_DISTANCE_MM,
            _ => (self.distance * NEAR_RATIO).max(MIN_NEAR_MM),
        }
    }

    /// How far from the eye the view volume ends, in millimetres along the forward axis.
    ///
    /// The far plane is the largest distance a camera may stand at, so no scene this program can
    /// show is beyond it. It does not follow the distance: a view zoomed into one detail would
    /// otherwise lose the rest of the scene, and the near plane alone sets the depth resolution.
    pub(crate) const fn far(self) -> f64 {
        MAX_DISTANCE_MM
    }

    /// How the camera projects the scene.
    pub const fn projection(self) -> Projection {
        self.projection
    }

    /// Pins the camera to an explicit eye position and orthonormal basis.
    ///
    /// Used for an authored camera node, whose orientation is document data rather than an orbit.
    /// Non-finite or non-orthogonal input leaves the orbit view unchanged instead of producing a
    /// broken matrix.
    pub fn looked_from(mut self, eye: DVec3, right: DVec3, up: DVec3, forward: DVec3) -> Self {
        if !eye.is_finite() || !right.is_finite() || !up.is_finite() || !forward.is_finite() {
            return self;
        }
        let (Some(forward), Some(right), Some(up)) =
            (forward.try_normalize(), right.try_normalize(), up.try_normalize())
        else {
            return self;
        };
        let orthogonal = right.dot(up).abs() < 0.01 && right.dot(forward).abs() < 0.01 && up.dot(forward).abs() < 0.01;
        if !orthogonal {
            return self;
        }
        self.fixed = Some(FixedBasis { eye, right, up, forward });
        self
    }

    /// Gives the camera a lens: a radius in millimetres and the distance it focuses at, both along
    /// the view's forward axis.
    ///
    /// A radius of zero is a pinhole, which is what every camera was before this existed. The document
    /// keeps the lens on its camera node ([`model::CameraLens`]) and the frame carries it here, so the
    /// tracer reads the picture the scene was authored with (Y11, ADR 0249).
    /// A radius or a focus outside the accepted range is [`CameraError::InvalidLens`].
    pub fn with_lens(mut self, aperture: f64, focus: f64) -> Result<Self, CameraError> {
        if !aperture.is_finite() || !(0.0..=MAX_APERTURE_MM).contains(&aperture) {
            return Err(CameraError::InvalidLens);
        }
        if !focus.is_finite() || !(1.0..=MAX_DISTANCE_MM).contains(&focus) {
            return Err(CameraError::InvalidLens);
        }
        self.aperture = aperture;
        self.focus = focus;
        Ok(self)
    }

    /// The lens radius in millimetres, zero for a pinhole.
    pub const fn aperture(&self) -> f64 {
        self.aperture
    }

    /// The distance from the eye to the plane the lens focuses on, in millimetres.
    pub const fn focus(&self) -> f64 {
        self.focus
    }

    /// Whether the camera is a pinhole.
    pub const fn is_pinhole(&self) -> bool {
        self.aperture <= 0.0
    }

    /// Replaces the projection when it is valid, keeping the current one otherwise.
    pub fn with_projection(mut self, projection: Projection) -> Self {
        if projection.is_valid() {
            self.projection = projection;
        }
        self
    }

    /// Follows a document projection change while keeping the zoom the view added on top of the
    /// projection it was synced from.
    ///
    /// `synced` is the document projection this camera last copied, so the ratio between the camera's
    /// current visible height and that baseline is the manual zoom; it is carried onto the new
    /// document projection. A camera never zoomed past its baseline adopts the document projection
    /// exactly, and a fresh baseline whose ratio is invalid falls back to the document projection
    /// rather than leaving a broken one (Y58).
    pub fn with_document_projection(mut self, document: Projection, synced: Projection) -> Self {
        if !document.is_valid() {
            return self;
        }
        if self.projection == synced {
            self.projection = document;
            return self;
        }
        let ratio = self.projection.visible_height_at(self.distance) / synced.visible_height_at(self.distance);
        let scaled = if ratio.is_finite() && ratio > 0.0 {
            match document {
                Projection::Perspective { fov_y } => {
                    let half = (fov_y * 0.5).tan() * ratio;
                    (half.is_finite() && half > 0.0).then(|| Projection::Perspective {
                        fov_y: (2.0 * half.atan()).clamp(RENDER_MIN_FOV, PI - RENDER_MIN_FOV),
                    })
                }
                Projection::Orthographic { height } => {
                    let scaled = height * ratio;
                    scaled
                        .is_finite()
                        .then(|| Projection::Orthographic { height: scaled.clamp(MIN_HEIGHT_MM, MAX_HEIGHT_MM) })
                }
            }
        } else {
            None
        };
        self.projection = scaled.unwrap_or(document);
        self
    }

    /// Makes the view orthographic without moving it.
    ///
    /// A perspective view becomes orthographic with the height it shows at the target plane, so the
    /// image keeps its size; an orthographic view keeps its visible height. The target, orbit angles
    /// and distance are untouched. An authored camera is pinned to its document projection and is
    /// left unchanged.
    pub fn set_orthographic(&mut self) {
        if self.fixed.is_some() {
            return;
        }
        if matches!(self.projection, Projection::Perspective { .. }) {
            self.projection = Projection::Orthographic { height: self.visible_height() };
        }
    }

    /// The world height the view shows at its target plane, in millimetres.
    ///
    /// The one number both projections agree on: a perspective view shows
    /// `2 · distance · tan(fov/2)` there and an orthographic view shows its own height, so a rule
    /// about how much of the scene a view shows needs no branch on the projection (X120).
    pub fn visible_height(self) -> f64 {
        match self.projection {
            Projection::Perspective { fov_y } => 2.0 * self.distance * (fov_y * 0.5).tan(),
            Projection::Orthographic { height } => height,
        }
    }

    /// Switches between a perspective and an orthographic view, keeping the height it promises.
    ///
    /// The visible height at the target is preserved: a perspective view becomes orthographic with
    /// the height it shows at the target plane, and an orthographic view becomes perspective with
    /// the default field of view and the distance that shows the same height. That distance has to
    /// be one the camera supports, so a height no supported distance can show leaves the camera as
    /// it was and says so in [`ProjectionToggle::NoDistance`] — clamping the distance silently would
    /// show another frame than the one the switch promised (X120). An authored camera is pinned to
    /// its document projection and is not the viewport's to switch.
    pub fn toggle_projection(&mut self) -> ProjectionToggle {
        if self.fixed.is_some() {
            return ProjectionToggle::Pinned;
        }
        match self.projection {
            Projection::Perspective { .. } => {
                self.set_orthographic();
                ProjectionToggle::Kept
            }
            Projection::Orthographic { height } => {
                let fov_y = DEFAULT_FOV_Y;
                let distance = height / (2.0 * (fov_y * 0.5).tan());
                // The height of a view at a limit was computed from that limit, so the two do not
                // round-trip exactly: a distance within a billionth of one is the limit, not a
                // reason to refuse the switch (X120).
                let low = MIN_DISTANCE_MM * (1.0 - DISTANCE_SLACK);
                let high = MAX_DISTANCE_MM * (1.0 + DISTANCE_SLACK);
                if !(low..=high).contains(&distance) {
                    return ProjectionToggle::NoDistance { height };
                }
                self.distance = distance.clamp(MIN_DISTANCE_MM, MAX_DISTANCE_MM);
                self.projection = Projection::Perspective { fov_y };
                ProjectionToggle::Kept
            }
        }
    }

    /// The camera position in world space.
    pub fn eye(self) -> DVec3 {
        if let Some(fixed) = self.fixed {
            return fixed.eye;
        }
        let horizontal = self.pitch.cos();
        let offset = DVec3::new(horizontal * self.yaw.cos(), horizontal * self.yaw.sin(), self.pitch.sin());
        self.target + offset * self.distance
    }

    /// The unit direction from the camera towards its target.
    pub fn forward(self) -> DVec3 {
        if let Some(fixed) = self.fixed {
            return fixed.forward;
        }
        (self.target - self.eye()).try_normalize().unwrap_or(-DVec3::Z)
    }

    /// The camera's right vector in world space.
    ///
    /// The base vector depends on yaw alone, so it is the exact limit of `forward × Z` and stays
    /// unit and horizontal at both poles, where the view direction is parallel to `Z`. The roll then
    /// turns it about `forward`, so a rolled view's right vector leaves the horizon while `up`
    /// stays `right × forward` (ADR 0078).
    pub fn right(self) -> DVec3 {
        if let Some(fixed) = self.fixed {
            return fixed.right;
        }
        let (sin, cos) = self.roll.sin_cos();
        let (base_right, base_up) = self.base_basis();
        base_right * cos - base_up * sin
    }

    /// The camera's up vector in world space.
    pub fn up(self) -> DVec3 {
        if let Some(fixed) = self.fixed {
            return fixed.up;
        }
        let (sin, cos) = self.roll.sin_cos();
        let (base_right, base_up) = self.base_basis();
        base_right * sin + base_up * cos
    }

    /// The unrolled right and up vectors, before the roll turns them about `forward`.
    fn base_basis(self) -> (DVec3, DVec3) {
        let right = DVec3::new(-self.yaw.sin(), self.yaw.cos(), 0.0);
        (right, right.cross(self.forward()))
    }

    /// The world-to-view matrix.
    pub fn view_matrix(self) -> DMat4 {
        let eye = self.eye();
        let forward = self.forward();
        let right = self.right();
        let up = self.up();
        DMat4::from_cols_array(&[
            right.x,
            up.x,
            -forward.x,
            0.0,
            right.y,
            up.y,
            -forward.y,
            0.0,
            right.z,
            up.z,
            -forward.z,
            0.0,
            -right.dot(eye),
            -up.dot(eye),
            forward.dot(eye),
            1.0,
        ])
    }

    /// The projection matrix for a viewport with the given aspect ratio.
    ///
    /// The matrix matches wgpu's clip-space convention: right-handed view space, depth in `0..1`.
    /// A broken aspect ratio falls back to `1.0` instead of producing NaNs.
    pub fn projection_matrix(self, aspect: f64) -> DMat4 {
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect.clamp(1.0e-4, 1.0e4) } else { 1.0 };
        let (near, far) = (self.near(), self.far());
        match self.projection {
            Projection::Perspective { fov_y } => {
                let f = 1.0 / (fov_y * 0.5).tan();
                DMat4::from_cols_array(&[
                    f / aspect,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    f,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    far / (near - far),
                    -1.0,
                    0.0,
                    0.0,
                    far * near / (near - far),
                    0.0,
                ])
            }
            Projection::Orthographic { height } => {
                let half_height = (height.max(1.0e-6)) * 0.5;
                let half_width = half_height * aspect;
                DMat4::from_cols_array(&[
                    1.0 / half_width,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    1.0 / half_height,
                    0.0,
                    0.0,
                    0.0,
                    0.0,
                    1.0 / (near - far),
                    0.0,
                    0.0,
                    0.0,
                    near / (near - far),
                    1.0,
                ])
            }
        }
    }

    /// The combined view-projection matrix.
    pub fn view_projection(self, aspect: f64) -> DMat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// Orbits the camera by the given deltas in radians.
    ///
    /// Yaw wraps into `0..TAU`; pitch is clamped to the poles, where a yaw delta still turns the
    /// view about the vertical axis. Non-finite deltas are ignored. A camera pinned to an authored
    /// view does not move.
    pub fn orbit(&mut self, delta_yaw: f64, delta_pitch: f64) {
        if self.fixed.is_some() || !delta_yaw.is_finite() || !delta_pitch.is_finite() {
            return;
        }
        self.yaw = (self.yaw + delta_yaw).rem_euclid(TAU);
        self.pitch = (self.pitch + delta_pitch).clamp(MIN_PITCH, MAX_PITCH);
    }

    /// Sets the view roll about the camera's own forward axis, in radians.
    ///
    /// The angle wraps into `0..TAU`; non-finite input is ignored, and a camera pinned to an
    /// authored view keeps its own basis and ignores the call, exactly as [`Camera::orbit`] does.
    pub fn roll_to(&mut self, roll: f64) {
        if self.fixed.is_some() || !roll.is_finite() {
            return;
        }
        self.roll = roll.rem_euclid(TAU);
    }

    /// Turns the view about its own forward axis by `delta` radians.
    ///
    /// Non-finite input is ignored and a pinned camera does not move; a multi-turn delta is
    /// normalised into `0..TAU`.
    pub fn roll_by(&mut self, delta: f64) {
        if !delta.is_finite() {
            return;
        }
        self.roll_to(self.roll + delta);
    }

    /// A world-space ray through normalized device coordinates.
    ///
    /// `(-1, -1)` is the bottom-left corner of the viewport and `(1, 1)` the top-right. Coordinates
    /// just outside the viewport are valid, so a drag can leave the viewport; extreme values are
    /// clamped to a sane range and non-finite coordinates fall back to the centre ray. The
    /// direction is unit length.
    pub fn ray_ndc(self, ndc_x: f64, ndc_y: f64, aspect: f64) -> Ray {
        let x = if ndc_x.is_finite() { ndc_x.clamp(-NDC_LIMIT, NDC_LIMIT) } else { 0.0 };
        let y = if ndc_y.is_finite() { ndc_y.clamp(-NDC_LIMIT, NDC_LIMIT) } else { 0.0 };
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.0 };
        let (origin, direction) = match self.projection {
            Projection::Perspective { fov_y } => {
                let half_height = (fov_y * 0.5).tan();
                (self.eye(), self.forward() + self.right() * (x * half_height * aspect) + self.up() * (y * half_height))
            }
            Projection::Orthographic { height } => {
                let half_height = (height.max(1.0e-6)) * 0.5;
                let half_width = half_height * aspect;
                (self.eye() + self.right() * (x * half_width) + self.up() * (y * half_height), self.forward())
            }
        };
        Ray::new(origin, direction).unwrap_or(Ray { origin, direction: self.forward() })
    }

    /// Projects a world point to normalized device coordinates.
    ///
    /// `(-1, -1)` is the bottom-left corner of the viewport and `(1, 1)` the top-right. Returns
    /// `None` for a non-finite point or a point at or behind the camera plane. A broken aspect
    /// ratio is treated as 1.
    pub fn project_ndc(self, point: DVec3, aspect: f64) -> Option<DVec2> {
        if !point.is_finite() {
            return None;
        }
        let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.0 };
        // An orthographic view has no perspective divide, so a point behind the camera still has a
        // finite clip position. The view-space depth rejects it explicitly.
        if matches!(self.projection, Projection::Orthographic { .. }) {
            let view = self.view_matrix() * point.extend(1.0);
            if !view.is_finite() || view.z > -self.near() {
                return None;
            }
        }
        let clip = self.view_projection(aspect) * point.extend(1.0);
        if !clip.is_finite() || clip.w <= 1.0e-9 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        let ndc = DVec2::new(ndc.x, ndc.y);
        ndc.is_finite().then_some(ndc)
    }

    /// Whether every one of `corners` lands inside the frame of a view `aspect` wide.
    ///
    /// This is the question the automatic fit asks before it moves a view nobody has framed: a
    /// camera that answers `false` no longer holds the model, because a corner is off the side of
    /// the picture, behind the near plane, or outside an orthographic view's own height (X119). An
    /// empty list is held by every camera, because there is nothing to hold.
    pub fn holds(self, corners: &[DVec3], aspect: f64) -> bool {
        corners
            .iter()
            .all(|corner| self.project_ndc(*corner, aspect).is_some_and(|ndc| ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0))
    }

    /// World millimetres covered by one viewport point at `depth` millimetres from the eye.
    ///
    /// A perspective view widens with depth; an orthographic one does not, so its value is the
    /// same everywhere. Broken input yields zero: a tolerance built from it can then only accept an
    /// exact hit instead of rejecting a valid one.
    pub fn world_per_point(self, depth: f64, viewport_height: f64) -> f64 {
        if !depth.is_finite() || !viewport_height.is_finite() || viewport_height <= 0.0 {
            return 0.0;
        }
        match self.projection {
            Projection::Perspective { fov_y } => 2.0 * depth.max(0.0) * (fov_y * 0.5).tan() / viewport_height,
            Projection::Orthographic { height } => height.max(1.0e-6) / viewport_height,
        }
    }

    /// Pans the target across the screen plane, in points.
    ///
    /// The world distance per point is measured at the target, so the scene follows the pointer.
    /// Non-finite input is ignored.
    pub fn pan_pixels(&mut self, delta_x: f64, delta_y: f64, viewport_height: f64) {
        if self.fixed.is_some() || !delta_x.is_finite() || !delta_y.is_finite() || !viewport_height.is_finite() {
            return;
        }
        let height = viewport_height.max(1.0);
        let world_per_point = match self.projection {
            Projection::Perspective { fov_y } => 2.0 * self.distance * (fov_y * 0.5).tan() / height,
            Projection::Orthographic { height: visible } => visible.max(1.0e-6) / height,
        };
        self.target += (-self.right() * delta_x + self.up() * delta_y) * world_per_point;
    }

    /// Points the camera at its target from the given world direction.
    ///
    /// `direction` is the offset from the target to the eye, not the viewing direction. A zero or
    /// non-finite direction leaves the camera unchanged. Pitch is clamped to the poles, so a top or
    /// bottom view looks straight down or up the view plane; at a pole the direction alone does not
    /// fix yaw, so the current yaw is kept. A valid direction resets the roll: a standard view is
    /// upright (ADR 0078).
    pub fn look_from(&mut self, direction: DVec3) {
        if self.fixed.is_some() || !direction.is_finite() {
            return;
        }
        let Some(direction) = direction.try_normalize() else {
            return;
        };
        if direction.x.hypot(direction.y) > POLE_TOLERANCE {
            self.yaw = direction.y.atan2(direction.x).rem_euclid(TAU);
        }
        self.pitch = direction.z.clamp(MIN_PITCH.sin(), MAX_PITCH.sin()).asin();
        self.roll = 0.0;
    }

    /// Points the camera at its target from `direction`, taking the roll at a pole from `up`.
    ///
    /// A non-pole direction fixes the yaw on its own, so `up` is ignored there and the rule stays
    /// the one [`Camera::look_from`] uses. A top or bottom view cannot be rolled by its direction:
    /// the yaw comes from the world direction `up` should point along, so the camera's own up is that
    /// direction projected onto the horizontal plane. A zero or non-finite `direction` leaves the
    /// camera unchanged; a `up` parallel to the view direction has no roll to offer, so the current
    /// yaw stays.
    pub fn look_from_oriented(&mut self, direction: DVec3, up: DVec3) {
        self.look_from(direction);
        if self.fixed.is_some() || !direction.is_finite() || !up.is_finite() {
            return;
        }
        let Some(direction) = direction.try_normalize() else {
            return;
        };
        if direction.x.hypot(direction.y) > POLE_TOLERANCE {
            return;
        }
        // `right = forward × up`, and `right = (-sin yaw, cos yaw, 0)`, so the requested up names the
        // one yaw that puts the camera's own up on it.
        let Some(right) = (-direction).cross(up).try_normalize() else {
            return;
        };
        if right.x.hypot(right.y) <= POLE_TOLERANCE {
            return;
        }
        self.yaw = (-right.x).atan2(right.y).rem_euclid(TAU);
    }

    /// Scales the view by `factor`.
    ///
    /// A factor below one zooms in; values outside the supported range are clamped and invalid
    /// factors are ignored. A perspective view zooms by moving the eye along its orbit distance. An
    /// orthographic view scales the height it shows and leaves the eye where it stands: a parallel
    /// image has no perspective, so walking the eye into the model changed nothing on screen and
    /// only moved the clip planes, which cut the near half of a cabinet away behind the camera
    /// (X146).
    pub fn zoom(&mut self, factor: f64) {
        if self.fixed.is_some() || !factor.is_finite() || factor <= 0.0 {
            return;
        }
        match self.projection {
            Projection::Perspective { .. } => {
                self.distance = (self.distance * factor).clamp(MIN_DISTANCE_MM, MAX_DISTANCE_MM);
            }
            Projection::Orthographic { height } => {
                let scaled = height * factor;
                if scaled.is_finite() {
                    self.projection = Projection::Orthographic { height: scaled.clamp(MIN_HEIGHT_MM, MAX_HEIGHT_MM) };
                }
            }
        }
    }

    /// Scales the render place's free camera by `factor` by narrowing or widening its lens.
    ///
    /// A perspective view shrinks the tangent of half its field of view, down to [`RENDER_MIN_FOV`]
    /// and up to the widest valid field of view; an orthographic view scales the height it shows.
    /// The eye and the orbit target stay where they are, so the zoom never runs out of travel at the
    /// target an authored camera's orbit was built around (U167). Only the render place uses this;
    /// the viewport's [`Self::zoom`] keeps its distance limits and every other view stays untouched.
    /// An authored, pinned camera is left alone; `factor <= 0` or a non-finite value is ignored.
    pub fn zoom_render(&mut self, factor: f64) {
        if self.fixed.is_some() || !factor.is_finite() || factor <= 0.0 {
            return;
        }
        match self.projection {
            Projection::Perspective { fov_y } => {
                let half = (fov_y * 0.5).tan() * factor;
                if !half.is_finite() || half <= 0.0 {
                    return;
                }
                let fov = (2.0 * half.atan()).clamp(RENDER_MIN_FOV, PI - RENDER_MIN_FOV);
                if fov.is_finite() {
                    self.projection = Projection::Perspective { fov_y: fov };
                }
            }
            Projection::Orthographic { height } => {
                let scaled = height * factor;
                if scaled.is_finite() {
                    self.projection = Projection::Orthographic { height: scaled.clamp(MIN_HEIGHT_MM, MAX_HEIGHT_MM) };
                }
            }
        }
    }

    /// Scales the view about a world point, which keeps that point where it is on screen.
    ///
    /// A plain [`Self::zoom`] scales everything about the target, so whatever the maker is looking at
    /// slides away from the pointer: a carried piece left the hand on every wheel step (X67). The
    /// target slides towards the anchor by the share the zoom did not take, in the view's own plane —
    /// the anchor's depth is the point's and not the view's, and a target that moved along the view
    /// direction would change the distance the maker just asked for.
    ///
    /// The point is taken on the plane through the target, which is where the projection's scale is
    /// exact; a point in front of or behind that plane moves a little, as it does in every program
    /// that zooms towards the pointer.
    pub fn zoom_about(&mut self, factor: f64, anchor: Option<DVec3>) {
        let Some(anchor) = anchor.filter(|anchor| anchor.is_finite()) else {
            self.zoom(factor);
            return;
        };
        if self.fixed.is_some() || !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let previous = self.visible_height();
        self.zoom(factor);
        let applied = self.visible_height() / previous;
        if !applied.is_finite() || applied <= 0.0 {
            return;
        }
        let offset = anchor - self.target;
        let forward = self.forward();
        let planar = offset - forward * offset.dot(forward);
        let shift = planar * (1.0 - applied);
        if shift.is_finite() {
            self.target += shift;
        }
    }
}

/// The diameter of the blur a point at `distance` gets from a lens, in millimetres of the world at
/// that distance.
///
/// Two rays from opposite sides of a lens of radius `a` converge on the focal plane and cross there, so
/// a point at `distance` is spread over `2 a |distance - focus| / focus`. It is the thin-lens circle of
/// confusion that both the final renderer and the viewport depth-of-field preview read (Y5, U240).
pub fn circle_of_confusion(aperture: f64, focus: f64, distance: f64) -> f64 {
    if !aperture.is_finite() || !focus.is_finite() || !distance.is_finite() || focus <= 0.0 || aperture <= 0.0 {
        return 0.0;
    }
    2.0 * aperture * (distance - focus).abs() / focus
}

/// The pixels-per-millimetre factor that turns [`circle_of_confusion`] at `distance` into image
/// pixels: `aperture / (focus · tan(fov/2)) · height`, the same number for every pixel of a
/// perspective view.
///
/// Zero for an orthographic view, a pinhole lens and a zero height, because those answer no blur.
pub fn confusion_scale(camera: Camera, height: u32) -> f64 {
    let Projection::Perspective { fov_y } = camera.projection() else {
        return 0.0;
    };
    if height == 0 || camera.is_pinhole() || !camera.focus().is_finite() || camera.focus() <= 0.0 {
        return 0.0;
    }
    let scale = camera.aperture() / (camera.focus() * (fov_y * 0.5).tan()) * f64::from(height);
    if scale.is_finite() && scale > 0.0 { scale } else { 0.0 }
}

/// The diameter of that blur measured in image pixels, which is what a picture shows.
///
/// The image covers `2 · distance · tan(fov/2)` millimetres at the point's own depth over `height`
/// pixels, so the world blur divided by that scale is the blur a person counts. An orthographic view
/// has no depth of field and answers zero.
pub fn confusion_in_pixels(camera: Camera, distance: f64, height: u32) -> f64 {
    if !distance.is_finite() || distance <= 0.0 {
        return 0.0;
    }
    let scale = confusion_scale(camera, height);
    if scale <= 0.0 {
        return 0.0;
    }
    let coc = scale * (distance - camera.focus()).abs() / distance;
    if coc.is_finite() { coc } else { 0.0 }
}

#[cfg(test)]
mod lens_tests {
    #![allow(clippy::expect_used)]

    use geom::DVec3;

    use super::*;

    #[test]
    fn the_shared_circle_of_confusion_matches_the_thin_lens_and_answers_sharp_for_pinhole_and_ortho() {
        assert_eq!(circle_of_confusion(100.0, 2_000.0, 1_000.0), 100.0);
        assert_eq!(circle_of_confusion(100.0, 2_000.0, 2_000.0), 0.0);
        assert_eq!(circle_of_confusion(0.0, 2_000.0, 1_000.0), 0.0);
        let camera = Camera::new(DVec3::ZERO, 3_000.0)
            .expect("camera")
            .with_projection(Projection::Perspective { fov_y: 2.0 * (0.5f64).atan() })
            .with_lens(100.0, 2_000.0)
            .expect("lens");
        assert!((confusion_in_pixels(camera, 1_000.0, 300) - 30.0).abs() < 1.0e-3);
        assert_eq!(confusion_in_pixels(camera, 2_000.0, 300), 0.0);
        let flat = camera.with_projection(Projection::Orthographic { height: 300.0 });
        assert_eq!(confusion_scale(flat, 300), 0.0);
        assert_eq!(confusion_in_pixels(flat, 1_000.0, 300), 0.0);
    }
}
