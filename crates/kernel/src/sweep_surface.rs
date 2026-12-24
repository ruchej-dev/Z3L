//! Rotation-minimising frames and NURBS side surfaces of a trajectory sweep.
//!
//! A trajectory sweep carries a closed section along a sequence of stations. This module holds
//! the port's own description of both pieces the adapter answers with:
//!
//! * [`BishopFrame`] — a rotation-minimising frame produced by the double-reflection rule, with a
//!   closed-path closure that distributes the loop's residual twist evenly over every segment so
//!   the seam has no jump.
//! * [`SweepSurfaces`] — one tensor-product [`NurbsSurface`] per section ring, parameterised along
//!   the closed ring and along the sampled frames, so evaluation, the analytic normal and the
//!   tessellation all read the same surface.

use geom::DVec3;

use crate::{NurbsSurface, Profile};

/// One rotation-minimising frame at a point of a sweep trajectory.
///
/// `x` and `y` span the section plane perpendicular to `tangent`, with `y = tangent × x`. `origin`
/// is the trajectory point in millimetres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BishopFrame {
    /// The point on the trajectory, in millimetres.
    pub origin: DVec3,
    /// The unit tangent of the trajectory at this point.
    pub tangent: DVec3,
    /// The carried first axis of the section plane, perpendicular to `tangent`.
    pub x: DVec3,
    /// The carried second axis, `tangent × x`.
    pub y: DVec3,
}

/// The tensor-product NURBS side surfaces of one swept profile.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepSurfaces {
    components: Vec<Profile>,
    sides: Vec<NurbsSurface>,
    closed_path: bool,
}

impl SweepSurfaces {
    /// Wraps the normalized components and their side surfaces.
    pub fn new(components: Vec<Profile>, sides: Vec<NurbsSurface>, closed_path: bool) -> Self {
        Self { components, sides, closed_path }
    }

    /// The normalized profile components the sides were built from.
    pub fn components(&self) -> &[Profile] {
        &self.components
    }

    /// One tensor-product surface per boundary ring, outer rings and holes alike.
    pub fn sides(&self) -> &[NurbsSurface] {
        &self.sides
    }

    /// True when the sampled frames repeat their first station at the end, closing the path.
    pub const fn is_closed_path(&self) -> bool {
        self.closed_path
    }
}
