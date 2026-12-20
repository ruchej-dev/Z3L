//! A contact plane and the host binding of an interior asset (H3, ADR 0362).
//!
//! A [`ContactPlane`] is the local contact geometry of an asset or part document: the point on the
//! asset that touches its host, the outward normal pointing from the asset into the host, an
//! optional support outline in the contact plane and an optional cutline contour. A [`ContactHost`]
//! is the scene binding: the host node, the host-local outward face normal, the contact point in
//! the face's 2D coordinates and the item's rotation in the host's frame, so moving the host carries
//! the item with it.
//!
//! Every persisted value keeps whole micrometres through [`Length`] and a unit direction for the
//! normal; validation is total, so a hostile file or command is a readable error, never a panic.

use geom::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use units::Length;

use crate::contour::{MAX_CONTOUR_COORDINATE, Path};

/// Largest angle between an item's contact normal and the opposing host face normal, in
/// millidegrees.
pub const MAX_CONTACT_TILT_MILLIDEGREES: i64 = 15_000;

/// Largest distance an attached contact point may sit off the host face plane, in millimetres.
pub const CONTACT_PLANE_TOLERANCE_MM: f64 = 0.05;

/// Why a contact plane, host binding or contact placement is not valid.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum ContactError {
    /// A coordinate or direction is not finite.
    #[error("a contact value is not finite")]
    NonFinite,
    /// The local origin or support outline lies outside the document range.
    #[error("the contact plane lies outside the supported coordinate range")]
    CoordinateOutOfRange,
    /// The contact normal has no direction.
    #[error("a contact normal needs a finite non-zero direction")]
    InvalidNormal,
    /// The optional support outline has fewer than three points.
    #[error("a contact support outline needs at least three points")]
    SupportTooFew,
    /// The optional cutline is not a closed valid contour.
    #[error("the contact cutline is not a closed valid contour: {0}")]
    InvalidCutline(String),
    /// The host face normal has no direction.
    #[error("a host face normal needs a finite non-zero direction")]
    InvalidFace,
    /// The host rotation is not a unit quaternion.
    #[error("a host binding rotation must be a unit quaternion")]
    InvalidRotation,
    /// The node named as host is the item itself.
    #[error("a node cannot be its own contact host")]
    SelfHost,
    /// The host is inside the item, which would bind a node to its own descendant.
    #[error("the host {host} is inside the item and cannot host it")]
    HostInsideItem {
        /// The rejected host.
        host: Id,
    },
    /// The node has no contact plane to attach.
    #[error("node {node} carries no contact plane")]
    NoContactPlane {
        /// The node without a plane.
        node: Id,
    },
    /// The item's class does not admit the host's class.
    #[error("the item's class may not sit in {host}")]
    HostNotAllowed {
        /// The rejected host class.
        host: ClassCode,
    },
    /// The item's contact normal does not oppose the host face normal within tolerance.
    #[error("the item's contact normal does not oppose the host face")]
    NonOpposing,
    /// The item was asked to move off its host face plane.
    #[error("the item's contact point is off its host face plane")]
    OffPlane,
    /// A contact cutline names a host that is not a panel, so there is no board to cut.
    #[error("the contact cutline needs a panel host, and node {host} is not a panel")]
    CutlineNotOnPanel {
        /// The host that cannot take a cutline cutout.
        host: Id,
    },
    /// A contact cutline lies on a panel face that is not one of its two large faces.
    #[error("the contact cutline on panel {host} does not lie on its large face")]
    CutlineNotOnFace {
        /// The panel whose face cannot carry the cutline.
        host: Id,
    },
    /// The node has no contact host binding.
    #[error("node {node} is not attached to a host")]
    NotAttached {
        /// The node without a binding.
        node: Id,
    },
}

/// A node-local contact plane on an asset or part document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "ContactPlaneWire", into = "ContactPlaneWire")]
pub struct ContactPlane {
    origin: [Length; 3],
    normal: DVec3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support: Option<Vec<[Length; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cutline: Option<Path>,
}

/// Serialized form of [`ContactPlane`]; validation happens in its `TryFrom` implementation.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ContactPlaneWire {
    origin: [Length; 3],
    normal: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support: Option<Vec<[Length; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cutline: Option<Path>,
}

impl ContactPlane {
    /// Builds a contact plane at `origin` with outward `normal`, normalised to a unit direction.
    pub fn new(origin: [Length; 3], normal: DVec3) -> Result<Self, ContactError> {
        Self::with_parts(origin, normal, None, None)
    }

    /// Builds a contact plane with an optional support outline and cutline contour.
    pub fn with_parts(
        origin: [Length; 3],
        normal: DVec3,
        support: Option<Vec<[Length; 2]>>,
        cutline: Option<Path>,
    ) -> Result<Self, ContactError> {
        let normal = unit(normal).ok_or(ContactError::InvalidNormal)?;
        check_point(origin)?;
        if let Some(points) = &support {
            if points.len() < 3 || points.len() > MAX_CONTOUR_SEGMENTS_FOR_SUPPORT {
                return Err(ContactError::SupportTooFew);
            }
            for point in points {
                check_point([point[0], point[1], Length::ZERO])?;
            }
        }
        if let Some(cutline) = &cutline {
            if !cutline.is_closed() {
                return Err(ContactError::InvalidCutline("the cutline is open".into()));
            }
            cutline.to_contour().map_err(|error| ContactError::InvalidCutline(error.to_string()))?;
        }
        Ok(Self { origin, normal, support, cutline })
    }

    /// The local contact point on the asset, in its own frame.
    pub const fn origin(&self) -> [Length; 3] {
        self.origin
    }

    /// The outward unit normal of the contact plane, in the asset's local frame.
    pub const fn normal(&self) -> DVec3 {
        self.normal
    }

    /// The optional support outline in the local contact plane.
    pub fn support(&self) -> Option<&[[Length; 2]]> {
        self.support.as_deref()
    }

    /// The optional cutline contour in the local contact plane.
    pub const fn cutline(&self) -> Option<&Path> {
        self.cutline.as_ref()
    }

    /// The world placement of this asset contacted on a host face with outward `host_normal` at
    /// `point_world`, aligning the plane normal to oppose the host normal.
    ///
    /// The shortest turn from the local plane normal keeps the asset's canonical yaw; a placement
    /// already in the scene may keep its own yaw through [`Project::contact_attachment`].
    pub fn placement_on(&self, point_world: DVec3, host_normal: DVec3) -> Option<Placement> {
        let host_normal = unit(host_normal)?;
        let target = -host_normal;
        let turn = align_normal(self.normal, target)?;
        let origin = point_world - turn * self.origin_mm();
        Placement::new(origin, turn).ok()
    }

    /// The local contact point in millimetres.
    pub fn origin_mm(&self) -> DVec3 {
        DVec3::new(self.origin[0].millimetres_f64(), self.origin[1].millimetres_f64(), self.origin[2].millimetres_f64())
    }
}

impl TryFrom<ContactPlaneWire> for ContactPlane {
    type Error = ContactError;

    fn try_from(wire: ContactPlaneWire) -> Result<Self, Self::Error> {
        Self::with_parts(wire.origin, DVec3::from_array(wire.normal), wire.support, wire.cutline)
    }
}

impl From<ContactPlane> for ContactPlaneWire {
    fn from(plane: ContactPlane) -> Self {
        Self { origin: plane.origin, normal: plane.normal.to_array(), support: plane.support, cutline: plane.cutline }
    }
}

/// The derived cutout a mounted contact cutline wrote on its host panel (H4, ADR 0365).
///
/// The property records only the link: the host panel and the machining record it owns. The record
/// itself is an ordinary through cutout on that panel, so the body, the diagnostics and the order
/// package read one cutout and not a second kind; the link is what lets a slide, a turn, a rehost
/// or a detach update or remove exactly that record.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DerivedCutout {
    host: Id,
    machining: crate::MachiningId,
}

impl DerivedCutout {
    /// Builds a link from an item's derived cutout to its host panel's machining record.
    pub const fn new(host: Id, machining: crate::MachiningId) -> Self {
        Self { host, machining }
    }

    /// The host panel that owns the derived cutout.
    pub const fn host(self) -> Id {
        self.host
    }

    /// The machining record the host panel owns for this item.
    pub const fn machining(self) -> crate::MachiningId {
        self.machining
    }
}

/// The persistent binding of an item to a host face.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "ContactHostWire", into = "ContactHostWire")]
pub struct ContactHost {
    host: Id,
    face: DVec3,
    offset: Length,
    u: Length,
    v: Length,
    rotation: DQuat,
}

/// Serialized form of [`ContactHost`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ContactHostWire {
    host: Id,
    face: [f64; 3],
    offset: Length,
    u: Length,
    v: Length,
    rotation: [f64; 4],
}

impl ContactHost {
    /// Builds a host binding from the host, its local outward face normal, the local 2D contact
    /// point and the item's rotation in the host's frame.
    pub fn new(
        host: Id,
        face: DVec3,
        offset: Length,
        u: Length,
        v: Length,
        rotation: DQuat,
    ) -> Result<Self, ContactError> {
        let face = unit(face).ok_or(ContactError::InvalidFace)?;
        if !rotation.is_finite() || (rotation.length() - 1.0).abs() > 1.0e-6 {
            return Err(ContactError::InvalidRotation);
        }
        if offset.micrometres().abs() > MAX_CONTOUR_COORDINATE.micrometres()
            || u.micrometres().abs() > MAX_CONTOUR_COORDINATE.micrometres()
            || v.micrometres().abs() > MAX_CONTOUR_COORDINATE.micrometres()
        {
            return Err(ContactError::CoordinateOutOfRange);
        }
        Ok(Self { host, face, offset, u, v, rotation: rotation.normalize() })
    }

    /// The host node the item is attached to.
    pub const fn host(&self) -> Id {
        self.host
    }

    /// The host-local outward face normal.
    pub const fn face(&self) -> DVec3 {
        self.face
    }

    /// The signed distance of the host face plane from the host origin along the face normal.
    pub const fn offset(&self) -> Length {
        self.offset
    }

    /// The contact point's local U coordinate on the face.
    pub const fn u(&self) -> Length {
        self.u
    }

    /// The contact point's local V coordinate on the face.
    pub const fn v(&self) -> Length {
        self.v
    }

    /// The item's rotation in the host's local frame.
    pub const fn rotation(&self) -> DQuat {
        self.rotation
    }

    /// The same binding with new local coordinates and rotation, validated by the constructor.
    pub fn moved(&self, u: Length, v: Length, rotation: DQuat) -> Result<Self, ContactError> {
        Self::new(self.host, self.face, self.offset, u, v, rotation)
    }
}

impl TryFrom<ContactHostWire> for ContactHost {
    type Error = ContactError;

    fn try_from(wire: ContactHostWire) -> Result<Self, Self::Error> {
        let rotation = DQuat::from_xyzw(wire.rotation[0], wire.rotation[1], wire.rotation[2], wire.rotation[3]);
        Self::new(wire.host, DVec3::from_array(wire.face), wire.offset, wire.u, wire.v, rotation)
    }
}

impl From<ContactHost> for ContactHostWire {
    fn from(binding: ContactHost) -> Self {
        Self {
            host: binding.host,
            face: binding.face.to_array(),
            offset: binding.offset,
            u: binding.u,
            v: binding.v,
            rotation: [binding.rotation.x, binding.rotation.y, binding.rotation.z, binding.rotation.w],
        }
    }
}

/// The placement a contact plane needs on a host face, computed without changing the document.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactAttachment {
    placement: Placement,
    host: ContactHost,
}

impl ContactAttachment {
    /// Stores the computed relative placement and host binding.
    pub const fn new(placement: Placement, host: ContactHost) -> Self {
        Self { placement, host }
    }

    /// The relative placement of the item in its parent frame.
    pub const fn placement(&self) -> Placement {
        self.placement
    }

    /// The host binding to persist beside the placement.
    pub const fn host(&self) -> &ContactHost {
        &self.host
    }
}

use crate::class::ClassCode;
use crate::ids::Id;
use crate::placement::Placement;

/// A document point in world millimetres.
pub fn world_point_mm(point: [Length; 3]) -> DVec3 {
    DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64())
}

/// A unit world normal from a command's numeric triple.
pub fn world_normal(normal: [f64; 3]) -> Result<DVec3, ContactError> {
    unit(DVec3::from_array(normal)).ok_or(ContactError::InvalidFace)
}

/// A finite non-zero direction normalised to a unit vector, or `None`.
pub(crate) fn unit(direction: DVec3) -> Option<DVec3> {
    if !direction.is_finite() {
        return None;
    }
    let length = direction.length();
    if !length.is_finite() || length <= 1.0e-9 {
        return None;
    }
    Some(direction / length)
}

/// The largest accepted point count of a support outline.
const MAX_CONTOUR_SEGMENTS_FOR_SUPPORT: usize = 256;

/// Rejects a point outside the document coordinate ceiling.
fn check_point(point: [Length; 3]) -> Result<(), ContactError> {
    let max = MAX_CONTOUR_COORDINATE.micrometres() as u64;
    if point.iter().any(|value| value.micrometres().unsigned_abs() > max) {
        return Err(ContactError::CoordinateOutOfRange);
    }
    Ok(())
}

/// The deterministic tangent frame of a host-local face normal.
///
/// The first tangent is the local axis least aligned with the normal, so a box face lands on whole
/// local axes; the second closes the right-handed basis.
pub(crate) fn face_basis(face: DVec3) -> (DVec3, DVec3) {
    let axis = [DVec3::X, DVec3::Y, DVec3::Z]
        .into_iter()
        .min_by(|a, b| a.dot(face).abs().total_cmp(&b.dot(face).abs()))
        .unwrap_or(DVec3::X);
    let e1 = (axis - face * axis.dot(face)).try_normalize().unwrap_or(DVec3::X);
    let e2 = face.cross(e1).try_normalize().unwrap_or(DVec3::Y);
    (e1, e2)
}

/// The rotation that takes `normal` to `target` by the shortest arc, keeping yaw about the normal.
pub(crate) fn align_normal(normal: DVec3, target: DVec3) -> Option<DQuat> {
    let normal = unit(normal)?;
    let target = unit(target)?;
    let dot = normal.dot(target).clamp(-1.0, 1.0);
    if dot > 1.0 - 1.0e-9 {
        return Some(DQuat::IDENTITY);
    }
    if dot < -1.0 + 1.0e-9 {
        // Opposite directions: turn half a circle about a stable tangent of the normal.
        let (e1, _) = face_basis(normal);
        return Some(DQuat::from_axis_angle(e1, std::f64::consts::PI));
    }
    Some(DQuat::from_rotation_arc(normal, target).normalize())
}

/// Whether `first` and `second` are within the contact tilt tolerance of exact opposition.
pub(crate) fn opposes(first: DVec3, second: DVec3) -> bool {
    let tolerance = (MAX_CONTACT_TILT_MILLIDEGREES as f64 / 1000.0).to_radians().cos();
    first.dot(second) >= tolerance
}
