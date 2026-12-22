//! Contact planes and the host binding of an interior asset (H3, ADR 0362; U215, ADR 0383).
//!
//! A [`ContactPlane`] is one local contact frame of a body or part document: a stable id, the point
//! on the body that touches a host, the outward unit normal pointing into the host, the tangent
//! frame `(u, v)` in the plane, an optional support outline, an optional cutline contour and the
//! optional primary flag. One node carries a [`ContactPlanes`] set, so a cube can expose a top, a
//! bottom and a side plane at once.
//!
//! A [`ContactHost`] is the scene binding of an item to a target plane on a host node: the host
//! node, the source plane id on the item, the target plane id on the host, the host-local face
//! normal, the contact point in the face's 2D coordinates and the item's rotation in the host's
//! frame, so moving the host carries the item with it. The mate math of a pair (source plane, target
//! plane) lives in [`mate_planes`] and is shared by the attachment, the preview and the mate tool.
//!
//! Every persisted value keeps whole micrometres through [`Length`] and a unit direction for the
//! normal and tangent; validation is total, so a hostile file or command is a readable error, never
//! a panic.

use geom::{DQuat, DVec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::contour::{MAX_CONTOUR_COORDINATE, Path};

/// Largest angle between an item's contact normal and the opposing host face normal, in
/// millidegrees.
pub const MAX_CONTACT_TILT_MILLIDEGREES: i64 = 15_000;

/// Largest distance an attached contact point may sit off the host face plane, in millimetres.
pub const CONTACT_PLANE_TOLERANCE_MM: f64 = 0.05;

/// The largest number of contact planes one node may carry.
pub const MAX_CONTACT_PLANES: usize = 32;

/// Why a contact plane, frame, host binding or contact placement is not valid.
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
    /// The tangent frame has no valid unit `u` axis perpendicular to the normal.
    #[error("a contact tangent needs a finite unit direction perpendicular to the normal")]
    InvalidTangent,
    /// The optional support outline has fewer than three points.
    #[error("a contact support outline needs at least three points")]
    SupportTooFew,
    /// The optional cutline is not a closed valid contour.
    #[error("the contact cutline is not a closed valid contour: {0}")]
    InvalidCutline(String),
    /// A plane id repeats inside one body's set.
    #[error("contact plane id {plane} appears twice on one body")]
    DuplicatePlaneId {
        /// The repeated id.
        plane: ContactPlaneId,
    },
    /// A body carries more planes than the set admits.
    #[error("a body may carry at most {limit} contact planes")]
    TooManyPlanes {
        /// The admitted maximum.
        limit: usize,
    },
    /// More than one plane of one body is flagged primary.
    #[error("only one contact plane on a body may be primary")]
    MultiplePrimary,
    /// The named contact plane is not on the node.
    #[error("node {node} carries no contact plane {plane}")]
    PlaneNotFound {
        /// The node whose set was searched.
        node: Id,
        /// The plane id that was not found.
        plane: ContactPlaneId,
    },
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

/// A node-local contact plane on a body or part document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "ContactPlaneWire", into = "ContactPlaneWire")]
pub struct ContactPlane {
    id: ContactPlaneId,
    origin: [Length; 3],
    normal: DVec3,
    u: DVec3,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support: Option<Vec<[Length; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cutline: Option<Path>,
    #[serde(default)]
    primary: bool,
}

/// Serialized form of [`ContactPlane`]; validation happens in its `TryFrom` implementation.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ContactPlaneWire {
    id: ContactPlaneId,
    origin: [Length; 3],
    normal: [f64; 3],
    u: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    support: Option<Vec<[Length; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cutline: Option<Path>,
    #[serde(default)]
    primary: bool,
}

impl ContactPlane {
    /// Builds a contact plane at `origin` with outward `normal`, using the deterministic tangent
    /// frame of that normal.
    pub fn new(id: ContactPlaneId, origin: [Length; 3], normal: DVec3) -> Result<Self, ContactError> {
        Self::with_parts(id, origin, normal, None, None)
    }

    /// Builds a contact plane with an optional support outline and cutline contour.
    pub fn with_parts(
        id: ContactPlaneId,
        origin: [Length; 3],
        normal: DVec3,
        support: Option<Vec<[Length; 2]>>,
        cutline: Option<Path>,
    ) -> Result<Self, ContactError> {
        let normal = unit(normal).ok_or(ContactError::InvalidNormal)?;
        let (u, _) = face_basis(normal);
        Self::with_frame(id, origin, normal, u, support, cutline)
    }

    /// Builds a contact plane with an explicit tangent frame (`u` axis; `v = normal × u`).
    pub fn with_frame(
        id: ContactPlaneId,
        origin: [Length; 3],
        normal: DVec3,
        u: DVec3,
        support: Option<Vec<[Length; 2]>>,
        cutline: Option<Path>,
    ) -> Result<Self, ContactError> {
        let normal = unit(normal).ok_or(ContactError::InvalidNormal)?;
        let u = unit(u).ok_or(ContactError::InvalidTangent)?;
        if u.dot(normal).abs() > 1.0e-6 {
            return Err(ContactError::InvalidTangent);
        }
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
        Ok(Self { id, origin, normal, u, support, cutline, primary: false })
    }

    /// The same plane with its primary flag set as given.
    pub const fn with_primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    /// The stable id of this plane inside its body's set.
    pub const fn id(&self) -> ContactPlaneId {
        self.id
    }

    /// The local contact point on the body, in its own frame.
    pub const fn origin(&self) -> [Length; 3] {
        self.origin
    }

    /// The outward unit normal of the contact plane, in the body's local frame.
    pub const fn normal(&self) -> DVec3 {
        self.normal
    }

    /// The `u` tangent axis of the contact frame, in the body's local frame.
    pub const fn u(&self) -> DVec3 {
        self.u
    }

    /// The `v` tangent axis of the contact frame (`normal × u`), in the body's local frame.
    pub fn v(&self) -> DVec3 {
        self.normal.cross(self.u).normalize_or_zero()
    }

    /// Whether this plane is the body's primary contact plane.
    pub const fn primary(&self) -> bool {
        self.primary
    }

    /// The optional support outline in the local contact plane.
    pub fn support(&self) -> Option<&[[Length; 2]]> {
        self.support.as_deref()
    }

    /// The optional cutline contour in the local contact plane.
    pub const fn cutline(&self) -> Option<&Path> {
        self.cutline.as_ref()
    }

    /// The same plane moved and turned by a rigid relative placement, keeping its id, frame,
    /// support, cutline and primary flag.
    pub fn transformed(&self, placement: Placement) -> Result<Self, ContactError> {
        let origin_mm = placement.transform_point(self.origin_mm());
        let origin = [length_mm(origin_mm.x)?, length_mm(origin_mm.y)?, length_mm(origin_mm.z)?];
        let normal = placement.rotation() * self.normal;
        let u = placement.rotation() * self.u;
        let mut plane = Self::with_frame(self.id, origin, normal, u, self.support.clone(), self.cutline.clone())?;
        plane.primary = self.primary;
        Ok(plane)
    }

    /// The world placement of this body contacted on a host face with outward `host_normal` at
    /// `point_world`, aligning the plane normal to oppose the host normal.
    ///
    /// The shortest turn from the local plane normal keeps the body's canonical yaw; an explicit
    /// pair mate uses [`mate_planes`] instead.
    pub fn placement_on(&self, point_world: DVec3, host_normal: DVec3) -> Option<Placement> {
        let host_normal = unit(host_normal)?;
        let target = -host_normal;
        let turn = align_to(self.normal, self.u, target)?;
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
        let mut plane = Self::with_frame(
            wire.id,
            wire.origin,
            DVec3::from_array(wire.normal),
            DVec3::from_array(wire.u),
            wire.support,
            wire.cutline,
        )?;
        plane.primary = wire.primary;
        Ok(plane)
    }
}

impl From<ContactPlane> for ContactPlaneWire {
    fn from(plane: ContactPlane) -> Self {
        Self {
            id: plane.id,
            origin: plane.origin,
            normal: plane.normal.to_array(),
            u: plane.u.to_array(),
            support: plane.support,
            cutline: plane.cutline,
            primary: plane.primary,
        }
    }
}

/// The ordered set of contact planes one node carries.
///
/// Ids are unique inside the set and stable across edits; at most one plane is flagged primary.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "ContactPlanesWire", into = "ContactPlanesWire")]
pub struct ContactPlanes {
    planes: Vec<ContactPlane>,
}

/// Serialized form of [`ContactPlanes`].
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ContactPlanesWire {
    planes: Vec<ContactPlane>,
}

impl ContactPlanes {
    /// Builds a validated plane set.
    pub fn new(planes: Vec<ContactPlane>) -> Result<Self, ContactError> {
        if planes.len() > MAX_CONTACT_PLANES {
            return Err(ContactError::TooManyPlanes { limit: MAX_CONTACT_PLANES });
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut primary = 0usize;
        for plane in &planes {
            if !seen.insert(plane.id) {
                return Err(ContactError::DuplicatePlaneId { plane: plane.id });
            }
            if plane.primary {
                primary += 1;
            }
        }
        if primary > 1 {
            return Err(ContactError::MultiplePrimary);
        }
        Ok(Self { planes })
    }

    /// Whether the set carries no plane.
    pub fn is_empty(&self) -> bool {
        self.planes.is_empty()
    }

    /// How many planes the set carries.
    pub fn len(&self) -> usize {
        self.planes.len()
    }

    /// Every plane, in the stable order they were added.
    pub fn planes(&self) -> &[ContactPlane] {
        &self.planes
    }

    /// The planes moved out of the set.
    pub fn into_planes(self) -> Vec<ContactPlane> {
        self.planes
    }

    /// The plane with `id`, when the set carries it.
    pub fn get(&self, id: ContactPlaneId) -> Option<&ContactPlane> {
        self.planes.iter().find(|plane| plane.id == id)
    }

    /// The plane flagged primary, when one is flagged.
    pub fn primary(&self) -> Option<&ContactPlane> {
        self.planes.iter().find(|plane| plane.primary)
    }

    /// The primary plane, or the first plane when none is flagged.
    pub fn primary_or_first(&self) -> Option<&ContactPlane> {
        self.primary().or_else(|| self.planes.first())
    }

    /// The next unused plane id in this set.
    pub fn next_id(&self) -> Option<ContactPlaneId> {
        let highest = self.planes.iter().map(|plane| plane.id.get()).max().unwrap_or(0);
        highest.checked_add(1).and_then(ContactPlaneId::new)
    }

    /// The same set with `plane` added, making it primary when the set had none.
    pub fn with_added(&self, mut plane: ContactPlane) -> Result<Self, ContactError> {
        if self.get(plane.id).is_some() {
            return Err(ContactError::DuplicatePlaneId { plane: plane.id });
        }
        if self.planes.len() >= MAX_CONTACT_PLANES {
            return Err(ContactError::TooManyPlanes { limit: MAX_CONTACT_PLANES });
        }
        if plane.primary && self.primary().is_some() {
            return Err(ContactError::MultiplePrimary);
        }
        if !plane.primary && self.primary().is_none() {
            plane.primary = true;
        }
        let mut planes = self.planes.clone();
        planes.push(plane);
        Self::new(planes)
    }

    /// The same set with the plane carrying `plane.id` replaced.
    pub fn with_replaced(&self, node: Id, plane: ContactPlane) -> Result<Self, ContactError> {
        let index = self
            .planes
            .iter()
            .position(|existing| existing.id == plane.id)
            .ok_or(ContactError::PlaneNotFound { node, plane: plane.id })?;
        let mut planes = self.planes.clone();
        if plane.primary {
            for (at, existing) in planes.iter_mut().enumerate() {
                if at != index {
                    existing.primary = false;
                }
            }
        }
        if let Some(slot) = planes.get_mut(index) {
            *slot = plane;
        }
        Self::new(planes)
    }

    /// The same set with `id` removed; when the primary went the first remaining plane takes over.
    pub fn with_removed(&self, id: ContactPlaneId) -> Option<Self> {
        let mut planes: Vec<ContactPlane> = self.planes.iter().filter(|plane| plane.id != id).cloned().collect();
        if planes.len() == self.planes.len() {
            return None;
        }
        if !planes.is_empty()
            && planes.iter().all(|plane| !plane.primary)
            && let Some(first) = planes.first_mut()
        {
            first.primary = true;
        }
        Self::new(planes).ok()
    }

    /// The same set with `id` flagged primary and every other flag cleared.
    pub fn with_primary(&self, node: Id, id: ContactPlaneId) -> Result<Self, ContactError> {
        if self.get(id).is_none() {
            return Err(ContactError::PlaneNotFound { node, plane: id });
        }
        let mut planes = self.planes.clone();
        for plane in &mut planes {
            plane.primary = plane.id == id;
        }
        Self::new(planes)
    }
}

impl TryFrom<ContactPlanesWire> for ContactPlanes {
    type Error = ContactError;

    fn try_from(wire: ContactPlanesWire) -> Result<Self, Self::Error> {
        Self::new(wire.planes)
    }
}

impl From<ContactPlanes> for ContactPlanesWire {
    fn from(set: ContactPlanes) -> Self {
        Self { planes: set.planes }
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

/// The persistent binding of an item to one target plane on a host node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "ContactHostWire", into = "ContactHostWire")]
pub struct ContactHost {
    host: Id,
    source_plane: ContactPlaneId,
    target_plane: ContactPlaneId,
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
    source_plane: ContactPlaneId,
    target_plane: ContactPlaneId,
    face: [f64; 3],
    offset: Length,
    u: Length,
    v: Length,
    rotation: [f64; 4],
}

impl ContactHost {
    /// Builds a host binding from the host, the source and target plane ids, the host-local target
    /// face normal, the local 2D contact point and the item's rotation in the host's frame.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        host: Id,
        source_plane: ContactPlaneId,
        target_plane: ContactPlaneId,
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
        Ok(Self { host, source_plane, target_plane, face, offset, u, v, rotation: rotation.normalize() })
    }

    /// The host node the item is attached to.
    pub const fn host(&self) -> Id {
        self.host
    }

    /// The source plane id on the item.
    pub const fn source_plane(&self) -> ContactPlaneId {
        self.source_plane
    }

    /// The target plane id on the host node.
    pub const fn target_plane(&self) -> ContactPlaneId {
        self.target_plane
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
        Self::new(self.host, self.source_plane, self.target_plane, self.face, self.offset, u, v, rotation)
    }
}

impl TryFrom<ContactHostWire> for ContactHost {
    type Error = ContactError;

    fn try_from(wire: ContactHostWire) -> Result<Self, Self::Error> {
        let rotation = DQuat::from_xyzw(wire.rotation[0], wire.rotation[1], wire.rotation[2], wire.rotation[3]);
        Self::new(
            wire.host,
            wire.source_plane,
            wire.target_plane,
            DVec3::from_array(wire.face),
            wire.offset,
            wire.u,
            wire.v,
            rotation,
        )
    }
}

impl From<ContactHost> for ContactHostWire {
    fn from(binding: ContactHost) -> Self {
        Self {
            host: binding.host,
            source_plane: binding.source_plane,
            target_plane: binding.target_plane,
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
use crate::ids::{ContactPlaneId, Id};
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

/// The deterministic tangent frame of a local outward normal.
///
/// The first tangent is the local axis least aligned with the normal, so a box face lands on whole
/// local axes; the second closes the right-handed basis.
pub(crate) fn face_basis(normal: DVec3) -> (DVec3, DVec3) {
    let axis = [DVec3::X, DVec3::Y, DVec3::Z]
        .into_iter()
        .min_by(|a, b| a.dot(normal).abs().total_cmp(&b.dot(normal).abs()))
        .unwrap_or(DVec3::X);
    let e1 = (axis - normal * axis.dot(normal)).try_normalize().unwrap_or(DVec3::X);
    let e2 = normal.cross(e1).try_normalize().unwrap_or(DVec3::Y);
    (e1, e2)
}

/// The rotation that takes `normal` to `target`: the shortest arc normally, and half a turn about
/// the plane's `u` tangent when the two directions are opposite.
pub(crate) fn align_to(normal: DVec3, tangent: DVec3, target: DVec3) -> Option<DQuat> {
    let normal = unit(normal)?;
    let target = unit(target)?;
    let dot = normal.dot(target).clamp(-1.0, 1.0);
    if dot > 1.0 - 1.0e-9 {
        return Some(DQuat::IDENTITY);
    }
    if dot < -1.0 + 1.0e-9 {
        let tangent = unit(tangent)?;
        if tangent.dot(normal).abs() > 1.0e-6 {
            return None;
        }
        return Some(DQuat::from_axis_angle(tangent, std::f64::consts::PI));
    }
    Some(DQuat::from_rotation_arc(normal, target).normalize())
}

/// The world placement of `source_world`'s body whose source plane mates a target plane on
/// `target_world`'s body.
///
/// The source normal is turned anti-parallel to the target normal (`n_source -> -n_target`): a
/// same-direction pair flips half a turn about the source plane's `u` axis, any other pair takes
/// the shortest arc. The source origin coincides the target origin plus `slide` along the target
/// plane's `u`/`v` axes, and `spin` turns the body about its mated outward normal. The rotation is
/// deterministic, so the preview and the commit derive the same frame.
pub fn mate_planes(
    source_world: Placement,
    source: &ContactPlane,
    target_world: Placement,
    target: &ContactPlane,
    slide: [Length; 2],
    spin: Degrees,
) -> Result<Placement, ContactError> {
    let source_normal = unit(source_world.rotation() * source.normal()).ok_or(ContactError::InvalidNormal)?;
    let source_u = unit(source_world.rotation() * source.u()).ok_or(ContactError::InvalidTangent)?;
    let target_normal = unit(target_world.rotation() * target.normal()).ok_or(ContactError::InvalidNormal)?;
    let target_u = unit(target_world.rotation() * target.u()).ok_or(ContactError::InvalidTangent)?;
    let target_v = unit(target_world.rotation() * target.v()).ok_or(ContactError::InvalidTangent)?;
    let wanted = -target_normal;
    let turn = align_to(source_normal, source_u, wanted).ok_or(ContactError::InvalidTangent)?;
    let spin_turn = DQuat::from_axis_angle(wanted, spin.radians_f64());
    let rotation = (spin_turn * turn * source_world.rotation()).normalize();
    let target_point = target_world.transform_point(target.origin_mm())
        + target_u * slide[0].millimetres_f64()
        + target_v * slide[1].millimetres_f64();
    let origin = target_point - rotation * source.origin_mm();
    Placement::new(origin, rotation).map_err(|_| ContactError::NonFinite)
}

/// Whether `first` and `second` are within the contact tilt tolerance of exact opposition.
pub(crate) fn opposes(first: DVec3, second: DVec3) -> bool {
    let tolerance = (MAX_CONTACT_TILT_MILLIDEGREES as f64 / 1000.0).to_radians().cos();
    first.dot(second) >= tolerance
}

/// A finite millimetre coordinate as a document length.
pub(crate) fn length_mm(value: f64) -> Result<Length, ContactError> {
    if !value.is_finite() {
        return Err(ContactError::NonFinite);
    }
    Length::from_millimetres_f64(value).ok_or(ContactError::CoordinateOutOfRange)
}
