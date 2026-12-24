//! Analytical surfaces of a linearly extruded profile.
//!
//! An extrusion is a pair of planar caps and one exact ruled side surface per boundary edge. For a
//! straight extrusion along `frame.z` every side surface is planar too: its two rails are the
//! bottom and top edge, and its ruling at any parameter `u` is the straight line joining them. The
//! representation keeps those rails exact, so a point, the outward normal and the physical `(u, v)`
//! coordinates in millimetres are closed-form answers with no tessellation approximation.
//!
//! The normalized components the surfaces were built from travel with the value: the kernel builds
//! its solid from the same components, so the analytic answer and the solid cannot disagree.

use geom::{DVec2, DVec3, Frame};

use crate::{KernelError, Profile, Result};

/// One exact ruled side surface between a bottom rail and a top rail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RuledSurface {
    bottom_start: DVec3,
    bottom_end: DVec3,
    top_start: DVec3,
    top_end: DVec3,
}

impl RuledSurface {
    /// Builds a ruled surface from its two rails.
    pub fn new(bottom_start: DVec3, bottom_end: DVec3, top_start: DVec3, top_end: DVec3) -> Result<Self> {
        for point in [bottom_start, bottom_end, top_start, top_end] {
            if !point.is_finite() {
                return Err(KernelError::InvalidInput("a ruled surface point is not finite".into()));
            }
        }
        let surface = Self { bottom_start, bottom_end, top_start, top_end };
        if (bottom_end - bottom_start).length_squared() <= 1.0e-18
            || (top_end - top_start).length_squared() <= 1.0e-18
            || surface.raw_normal(0.5, 0.5).length_squared() <= 1.0e-18
        {
            return Err(KernelError::InvalidInput("a ruled surface is degenerate".into()));
        }
        Ok(surface)
    }

    /// The start of the bottom rail.
    pub const fn bottom_start(self) -> DVec3 {
        self.bottom_start
    }

    /// The end of the bottom rail.
    pub const fn bottom_end(self) -> DVec3 {
        self.bottom_end
    }

    /// The start of the top rail.
    pub const fn top_start(self) -> DVec3 {
        self.top_start
    }

    /// The end of the top rail.
    pub const fn top_end(self) -> DVec3 {
        self.top_end
    }

    /// The exact ruling at parameter `u`: the pair of points where the line `v` starts and ends.
    pub fn ruling(&self, u: f64) -> (DVec3, DVec3) {
        let bottom = self.bottom_start + (self.bottom_end - self.bottom_start) * u;
        let top = self.top_start + (self.top_end - self.top_start) * u;
        (bottom, top)
    }

    /// The surface point at parameters `u` along the rails and `v` along the ruling, both `0..=1`.
    pub fn point(&self, u: f64, v: f64) -> DVec3 {
        let bottom = self.bottom_start + (self.bottom_end - self.bottom_start) * u;
        let top = self.top_start + (self.top_end - self.top_start) * u;
        bottom + (top - bottom) * v
    }

    fn raw_normal(&self, u: f64, v: f64) -> DVec3 {
        let du = (self.bottom_end - self.bottom_start) * (1.0 - v) + (self.top_end - self.top_start) * v;
        let dv = (self.top_start - self.bottom_start) * (1.0 - u) + (self.top_end - self.bottom_end) * u;
        du.cross(dv)
    }

    /// The unit normal at `(u, v)`, following the material-left winding of the profile edge.
    pub fn normal(&self, u: f64, v: f64) -> DVec3 {
        let normal = self.raw_normal(u, v);
        let length = normal.length();
        if length.is_finite() && length > 1.0e-12 { normal / length } else { DVec3::ZERO }
    }

    /// Physical UV coordinates in millimetres: `u` along the bottom rail, `v` up the ruling.
    pub fn uv(&self, u: f64, v: f64) -> DVec2 {
        let bottom_length = (self.bottom_end - self.bottom_start).length();
        let (low, high) = self.ruling(u);
        DVec2::new(u * bottom_length, v * (high - low).length())
    }
}

/// One planar cap surface with its own right-handed in-plane axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlanarSurface {
    origin: DVec3,
    u_axis: DVec3,
    v_axis: DVec3,
    normal: DVec3,
}

impl PlanarSurface {
    /// Builds a planar surface from an origin and two orthonormal axes; its normal is `u × v`.
    pub fn new(origin: DVec3, u_axis: DVec3, v_axis: DVec3) -> Result<Self> {
        if !origin.is_finite() || !u_axis.is_finite() || !v_axis.is_finite() {
            return Err(KernelError::InvalidInput("a planar surface point is not finite".into()));
        }
        let normal = u_axis.cross(v_axis);
        if (u_axis.length() - 1.0).abs() > 1.0e-9
            || (v_axis.length() - 1.0).abs() > 1.0e-9
            || u_axis.dot(v_axis).abs() > 1.0e-9
            || normal.length() <= 0.5
        {
            return Err(KernelError::InvalidInput("planar surface axes are not orthonormal".into()));
        }
        Ok(Self { origin, u_axis, v_axis, normal })
    }

    /// The plane origin.
    pub const fn origin(self) -> DVec3 {
        self.origin
    }

    /// The in-plane U axis.
    pub const fn u_axis(self) -> DVec3 {
        self.u_axis
    }

    /// The in-plane V axis.
    pub const fn v_axis(self) -> DVec3 {
        self.v_axis
    }

    /// The outward unit normal.
    pub const fn normal(self) -> DVec3 {
        self.normal
    }

    /// The point at in-plane coordinates `u`, `v` in millimetres.
    pub fn point(&self, u: f64, v: f64) -> DVec3 {
        self.origin + self.u_axis * u + self.v_axis * v
    }

    /// The physical UV coordinates of a point on the plane, in millimetres.
    pub fn uv_at(&self, point: DVec3) -> DVec2 {
        let relative = point - self.origin;
        DVec2::new(relative.dot(self.u_axis), relative.dot(self.v_axis))
    }
}

/// The analytical surfaces of one extrusion: normalized components, ruled sides and two caps.
#[derive(Clone, Debug, PartialEq)]
pub struct ExtrusionSurfaces {
    components: Vec<Profile>,
    sides: Vec<RuledSurface>,
    bottom: PlanarSurface,
    top: PlanarSurface,
}

impl ExtrusionSurfaces {
    pub(crate) fn of_components(components: Vec<Profile>, frame: Frame, height: f64) -> Self {
        let top_offset = frame.z * height;
        let mut sides = Vec::new();
        for component in &components {
            for ring in std::iter::once(&component.outer).chain(component.holes.iter()) {
                for index in 0..ring.len() {
                    let Some(&start) = ring.get(index) else { continue };
                    let Some(&end) = ring.get((index + 1) % ring.len()) else { continue };
                    let bottom_start = frame.point(start.x, start.y);
                    let bottom_end = frame.point(end.x, end.y);
                    sides.push(RuledSurface {
                        bottom_start,
                        bottom_end,
                        top_start: bottom_start + top_offset,
                        top_end: bottom_end + top_offset,
                    });
                }
            }
        }
        // Bottom normal is `u × v = x × (-y) = -z`, top keeps `x × y = z`.
        let bottom = PlanarSurface { origin: frame.origin, u_axis: frame.x, v_axis: -frame.y, normal: -frame.z };
        let top =
            PlanarSurface { origin: frame.origin + top_offset, u_axis: frame.x, v_axis: frame.y, normal: frame.z };
        Self { components, sides, bottom, top }
    }

    /// The normalized components the extrusion is built from.
    pub fn components(&self) -> &[Profile] {
        &self.components
    }

    /// The ruled side surfaces, one per boundary edge, wound with material on the left.
    pub fn sides(&self) -> &[RuledSurface] {
        &self.sides
    }

    /// The bottom cap surface, facing `-frame.z`.
    pub const fn bottom(&self) -> PlanarSurface {
        self.bottom
    }

    /// The top cap surface, facing `+frame.z`.
    pub const fn top(&self) -> PlanarSurface {
        self.top
    }
}
