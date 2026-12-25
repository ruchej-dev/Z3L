//! Smooth surface lofting through ordered open or closed contours.
//!
//! The port describes the sections and the requested smoothness; the adapter turns them into a
//! tensor-product [`NurbsSurface`]. A closed section is a periodic curve in `u`, an open section a
//! clamped curve, and the sections are interpolated in `v` with a quadratic (`C1`) or natural
//! cubic (`C2`) spline so consecutive sections join tangentially or with matching curvature.
//! Closed sections also carry one triangulated planar cap at each end.

use geom::{DVec3, MeshData};

use crate::{KernelError, NurbsSurface, Result};

/// Fewest sections a surface loft accepts.
pub const MIN_LOFT_CONTOURS: usize = 2;

/// Most sections a surface loft accepts.
pub const MAX_LOFT_CONTOURS: usize = 32;

/// Default number of arc-length samples along every section.
pub const DEFAULT_LOFT_SAMPLES: usize = 32;

/// Fewest samples a surface loft accepts per section.
pub const MIN_LOFT_SAMPLES: usize = 4;

/// Most samples a surface loft accepts per section.
pub const MAX_LOFT_SAMPLES: usize = 512;

/// One open or closed 3D contour of a surface loft.
#[derive(Clone, Debug, PartialEq)]
pub struct LoftContour {
    points: Vec<DVec3>,
    closed: bool,
}

impl LoftContour {
    /// A closed contour; the last point connects back to the first.
    pub fn closed(points: Vec<DVec3>) -> Result<Self> {
        Self::new(points, true)
    }

    /// An open contour running from its first point to its last.
    pub fn open(points: Vec<DVec3>) -> Result<Self> {
        Self::new(points, false)
    }

    fn new(points: Vec<DVec3>, closed: bool) -> Result<Self> {
        let minimum = if closed { 3 } else { 2 };
        if points.len() < minimum {
            return Err(KernelError::InvalidInput(format!(
                "a {} loft contour needs at least {minimum} points, got {}",
                if closed { "closed" } else { "open" },
                points.len()
            )));
        }
        for (index, point) in points.iter().enumerate() {
            if !point.is_finite() || point.abs().max_element() > crate::MAX_MESH_COORDINATE {
                return Err(KernelError::InvalidInput(format!(
                    "loft contour point {index} is not finite inside the supported range"
                )));
            }
        }
        let segment_count = if closed { points.len() } else { points.len() - 1 };
        let mut total = 0.0;
        for index in 0..segment_count {
            let start = points.get(index).copied().unwrap_or(DVec3::ZERO);
            let end = points.get((index + 1) % points.len()).copied().unwrap_or(DVec3::ZERO);
            let length = (end - start).length();
            if !length.is_finite() {
                return Err(KernelError::InvalidInput(format!("loft contour segment {index} has a non-finite length")));
            }
            total += length;
        }
        if !total.is_finite() || total <= 1.0e-9 {
            return Err(KernelError::InvalidInput("a loft contour has no length".into()));
        }
        Ok(Self { points, closed })
    }

    /// The contour points in order; a closed contour does not repeat its first point.
    pub fn points(&self) -> &[DVec3] {
        &self.points
    }

    /// True when the last point connects back to the first.
    pub const fn is_closed(&self) -> bool {
        self.closed
    }
}

/// Requested smoothness across the sections of a loft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoftContinuity {
    /// Tangent continuity: quadratic interpolation across sections.
    C1,
    /// Curvature continuity: natural cubic spline interpolation across sections.
    C2,
}

/// Options for building a smooth loft surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoftOptions {
    /// Number of equal-arc-length samples taken along each section contour.
    pub samples: usize,
    /// Smoothness across the section stations.
    pub continuity: LoftContinuity,
}

impl Default for LoftOptions {
    fn default() -> Self {
        Self { samples: DEFAULT_LOFT_SAMPLES, continuity: LoftContinuity::C2 }
    }
}

impl LoftOptions {
    /// Creates options after checking the sample budget.
    pub fn new(samples: usize, continuity: LoftContinuity) -> Result<Self> {
        if !(MIN_LOFT_SAMPLES..=MAX_LOFT_SAMPLES).contains(&samples) {
            return Err(KernelError::InvalidInput(format!(
                "a loft surface needs {MIN_LOFT_SAMPLES}..={MAX_LOFT_SAMPLES} samples per section, got {samples}"
            )));
        }
        Ok(Self { samples, continuity })
    }
}

/// The smooth loft surface through ordered sections, with its resolved contours and caps.
#[derive(Clone, Debug, PartialEq)]
pub struct LoftSurfaces {
    sections: Vec<Vec<DVec3>>,
    surface: NurbsSurface,
    closed: bool,
    continuity: LoftContinuity,
    caps: Vec<MeshData>,
}

impl LoftSurfaces {
    /// Wraps the resolved sections, the lofted surface and the end caps.
    pub fn new(
        sections: Vec<Vec<DVec3>>,
        surface: NurbsSurface,
        closed: bool,
        continuity: LoftContinuity,
        caps: Vec<MeshData>,
    ) -> Self {
        Self { sections, surface, closed, continuity, caps }
    }

    /// The aligned, arc-length-uniform section samples in the body's local frame.
    pub fn sections(&self) -> &[Vec<DVec3>] {
        &self.sections
    }

    /// The tensor-product surface through the section samples.
    pub fn surface(&self) -> &NurbsSurface {
        &self.surface
    }

    /// True when the section contours are closed rings.
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// The smoothness requested across sections.
    pub const fn continuity(&self) -> LoftContinuity {
        self.continuity
    }

    /// One triangulated cap per closed end; empty for an open contour loft.
    pub fn caps(&self) -> &[MeshData] {
        &self.caps
    }
}

/// The four boundary curves of a Coons patch, each sampled from corner to corner.
///
/// `bottom` and `top` run in `u` from left to right at `v = 0` and `v = 1`; `left` and `right`
/// run in `v` from bottom to top at `u = 0` and `u = 1`. Adjacent curves must share their corner
/// within one micrometre, otherwise the patch has no closed boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct CoonsBoundary {
    /// Curve along `u` at `v = 0`, from the lower-left corner to the lower-right corner.
    pub bottom: Vec<DVec3>,
    /// Curve along `u` at `v = 1`, from the upper-left corner to the upper-right corner.
    pub top: Vec<DVec3>,
    /// Curve along `v` at `u = 0`, from the lower-left corner to the upper-left corner.
    pub left: Vec<DVec3>,
    /// Curve along `v` at `u = 1`, from the lower-right corner to the upper-right corner.
    pub right: Vec<DVec3>,
}

impl CoonsBoundary {
    /// Validates the four boundary curves and that adjacent corners agree.
    pub fn new(bottom: Vec<DVec3>, top: Vec<DVec3>, left: Vec<DVec3>, right: Vec<DVec3>) -> Result<Self> {
        for (name, curve) in [("bottom", &bottom), ("top", &top), ("left", &left), ("right", &right)] {
            if curve.len() < 2 {
                return Err(KernelError::InvalidInput(format!(
                    "a Coons {name} boundary curve needs at least two points"
                )));
            }
            if curve.iter().any(|point| !point.is_finite() || point.abs().max_element() > crate::MAX_MESH_COORDINATE) {
                return Err(KernelError::InvalidInput(format!(
                    "a Coons {name} boundary curve has a point outside the supported finite range"
                )));
            }
        }
        let tolerance = 1.0e-3;
        let corners = [
            (bottom.first(), left.first(), "bottom start and left start"),
            (bottom.last(), right.first(), "bottom end and right start"),
            (top.first(), left.last(), "top start and left end"),
            (top.last(), right.last(), "top end and right end"),
        ];
        for (a, b, name) in corners {
            let (Some(a), Some(b)) = (a, b) else {
                return Err(KernelError::InvalidInput("a Coons boundary curve lost its corner".into()));
            };
            if (*a - *b).length() > tolerance {
                return Err(KernelError::InvalidInput(format!(
                    "Coons boundary corners disagree: {name} differ by {} mm",
                    (*a - *b).length()
                )));
            }
        }
        Ok(Self { bottom, top, left, right })
    }
}
