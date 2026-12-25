//! The geometry kernel **port**.
//!
//! This crate defines what Z3L needs from solid geometry — profiles, opaque bodies,
//! extrusion, booleans, tessellation and measures — using only our own types. It deliberately
//! knows nothing about the third-party engine that implements it; `kernel-truck` is
//! the adapter. `model` and `param` depend on this port, never on the adapter.
//!
//! Coordinates in this crate are millimetres (`f64`). This is the geometry boundary: `param`
//! converts the document's `units::Length` values on the way in.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::collections::HashMap;

use geom::{DVec2, DVec3, Frame, MeshData, triangulate_face};

pub use geom::sweep::{SweepEnd, SweepEnds};
use thiserror::Error;

pub mod adaptive;
pub mod loft_surface;
pub mod mesh_clean;
pub mod nurbs;
pub mod polygon;
pub mod surface;
pub mod sweep_surface;

pub use adaptive::{AdaptiveMeshOptions, MAX_ADAPTIVE_VERTICES, tessellate_surface_adaptive};
pub use loft_surface::{
    CoonsBoundary, DEFAULT_LOFT_SAMPLES, LoftContinuity, LoftContour, LoftOptions, LoftSurfaces, MAX_LOFT_CONTOURS,
    MAX_LOFT_SAMPLES, MIN_LOFT_CONTOURS, MIN_LOFT_SAMPLES,
};
pub use mesh_clean::{MeshCleanOptions, MeshCleanReport, clean_triangles};
pub use nurbs::{MAX_NURBS_DEGREE, MAX_NURBS_DIVISIONS, MAX_NURBS_GRID, NurbsSurface, SurfaceJet};
pub use polygon::{FillRule, extrusion_surfaces, normalize_profile};
pub use surface::{ExtrusionSurfaces, PlanarSurface, RuledSurface};
pub use sweep_surface::{BishopFrame, SweepSurfaces};

/// A geometry error that a caller can report to the user.
#[derive(Clone, Debug, Error, PartialEq)]
pub enum KernelError {
    /// The input profile, frame, distance or body is not usable.
    #[error("invalid geometry input: {0}")]
    InvalidInput(String),
    /// This adapter does not implement the requested operation.
    #[error("geometry operation is not supported: {0}")]
    Unsupported(&'static str),
    /// The engine could not produce a valid result for a valid input.
    #[error("geometry operation failed: {0}")]
    Failed(String),
    /// The engine panicked; the panic was caught at the adapter boundary.
    #[error("geometry engine panicked: {0}")]
    Internal(String),
}

/// Result type used by the kernel port.
pub type Result<T> = std::result::Result<T, KernelError>;

/// A closed planar profile: one outer loop and zero or more holes.
///
/// The points form a closed polygon; the last point connects back to the first. Coordinates are
/// millimetres in the profile's local plane. The adapter normalises loop orientation.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// Outer boundary loop, at least three points.
    pub outer: Vec<DVec2>,
    /// Hole loops, each at least three points.
    pub holes: Vec<Vec<DVec2>>,
}

impl Profile {
    /// Creates and validates a profile.
    pub fn new(outer: Vec<DVec2>, holes: Vec<Vec<DVec2>>) -> Result<Profile> {
        let profile = Profile { outer, holes };
        profile.validate()?;
        Ok(profile)
    }

    /// A rectangle from `(0, 0)` to `(width, height)`, counter-clockwise.
    pub fn rectangle(width: f64, height: f64) -> Result<Profile> {
        if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Err(KernelError::InvalidInput("rectangle needs a positive finite width and height".into()));
        }
        Profile::new(
            vec![DVec2::new(0.0, 0.0), DVec2::new(width, 0.0), DVec2::new(width, height), DVec2::new(0.0, height)],
            Vec::new(),
        )
    }

    /// The signed area of the outer loop (positive for counter-clockwise).
    pub fn signed_area(&self) -> f64 {
        signed_area(&self.outer)
    }

    /// The area between the outer loop and the holes, in square millimetres.
    pub fn area(&self) -> f64 {
        self.signed_area().abs() - self.holes.iter().map(|hole| signed_area(hole).abs()).sum::<f64>()
    }

    /// Checks that every loop is finite, has three or more points and bounds a non-zero area.
    ///
    /// Self-intersection, hole containment and overlapping holes are not checked here; call
    /// [`normalize_profile`] (or `TruckKernel::extrude`, which normalizes before building) to
    /// resolve crossings and winding into simple components.
    pub fn validate(&self) -> Result<()> {
        if self.outer.len() < 3 {
            return Err(KernelError::InvalidInput("a profile needs at least three outer points".into()));
        }
        for (index, point) in self.outer.iter().enumerate() {
            if !point.is_finite() {
                return Err(KernelError::InvalidInput(format!("outer point {index} is not finite")));
            }
        }
        if self.signed_area().abs() <= 1e-9 {
            return Err(KernelError::InvalidInput("the outer loop has zero area".into()));
        }
        for (hole_index, hole) in self.holes.iter().enumerate() {
            if hole.len() < 3 {
                return Err(KernelError::InvalidInput(format!("hole {hole_index} needs at least three points")));
            }
            if hole.iter().any(|point| !point.is_finite()) {
                return Err(KernelError::InvalidInput(format!("hole {hole_index} has a non-finite point")));
            }
            if signed_area(hole).abs() <= 1e-9 {
                return Err(KernelError::InvalidInput(format!("hole {hole_index} has zero area")));
            }
        }
        Ok(())
    }

    /// Normalizes this profile with the non-zero fill rule into simple, correctly wound components.
    pub fn normalized(&self) -> Result<Vec<Profile>> {
        normalize_profile(self, FillRule::NonZero)
    }
}

/// Signed area of a closed polygon (shoelace formula).
pub fn signed_area(points: &[DVec2]) -> f64 {
    points.windows(2).map(|pair| pair[0].perp_dot(pair[1])).sum::<f64>() * 0.5
        + points.last().zip(points.first()).map_or(0.0, |(last, first)| last.perp_dot(*first) * 0.5)
}

/// A boolean operation between two bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BooleanOp {
    /// Keep the material of both bodies.
    Union,
    /// Remove the second body from the first.
    Difference,
    /// Keep only the shared material.
    Intersection,
}

/// An opaque handle to a body owned by a kernel adapter.
///
/// Handles are valid only for the adapter instance that created them, until [`SolidKernel::clear`],
/// or until a boolean consumes the body. Using a stale handle is an error, never a panic.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BodyId(u32);

impl BodyId {
    /// Creates a handle from its raw index. Adapters use this to mint handles.
    pub const fn from_raw(index: u32) -> BodyId {
        BodyId(index)
    }

    /// The raw index, for adapter-side storage.
    pub const fn index(self) -> u32 {
        self.0
    }
}

/// Largest coordinate a mesh body may name, in millimetres (ten kilometres).
pub const MAX_MESH_COORDINATE: f64 = 1.0e7;

/// Most triangles a mesh body may hold.
///
/// A boolean between bodies of this size costs the better part of a second, which a rebuild can
/// still hide once; past it the scene stalls, so the limit is a refusal with a sentence instead of
/// a frozen window (measured on `truck`: 960 triangles boolean in 22 ms, 3 968 in 100 ms, 16 128 in
/// 613 ms).
pub const MAX_MESH_BODY_TRIANGLES: usize = 16_384;

/// A closed triangle mesh in millimetres: a body that no extrusion describes.
///
/// This is the one way a shape built as polygons — a sphere, a cone, an imported part — becomes a
/// solid the kernel can cut and be cut by. The mesh must be a **closed, consistently wound**
/// surface, so it bounds a volume: every edge is used by exactly two triangles, once in each
/// direction. The kernel port validates that before an adapter sees it, because a triangle soup
/// from a file is hostile input and a broken shell makes a modelling engine misbehave, not fail.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshBody {
    positions: Vec<DVec3>,
    triangles: Vec<[u32; 3]>,
}

impl MeshBody {
    /// Validates a triangle soup and stores it as a body.
    pub fn new(positions: Vec<DVec3>, triangles: Vec<[u32; 3]>) -> Result<MeshBody> {
        if triangles.len() < 4 {
            return Err(KernelError::InvalidInput("a mesh body needs at least four triangles".into()));
        }
        if triangles.len() > MAX_MESH_BODY_TRIANGLES {
            return Err(KernelError::InvalidInput(format!(
                "a mesh body may hold at most {MAX_MESH_BODY_TRIANGLES} triangles, got {}",
                triangles.len()
            )));
        }
        if positions.is_empty() {
            return Err(KernelError::InvalidInput("a mesh body has no vertices".into()));
        }
        for (index, point) in positions.iter().enumerate() {
            if !point.is_finite() || point.abs().max_element() > MAX_MESH_COORDINATE {
                return Err(KernelError::InvalidInput(format!(
                    "mesh vertex {index} is not a finite coordinate inside the supported range"
                )));
            }
        }
        let count = positions.len();
        // Each undirected edge is counted with a sign: +1 for the direction it was first seen in,
        // and a second use must run the other way. A shell whose edges pair up is closed and
        // oriented, which is exactly what bounds a volume.
        let mut edges: HashMap<(u32, u32), i32> = HashMap::with_capacity(triangles.len().saturating_mul(3));
        for (index, triangle) in triangles.iter().enumerate() {
            for [a, b] in [[triangle[0], triangle[1]], [triangle[1], triangle[2]], [triangle[2], triangle[0]]] {
                if a as usize >= count || b as usize >= count {
                    return Err(KernelError::InvalidInput(format!(
                        "mesh triangle {index} names a vertex outside the mesh"
                    )));
                }
                if a == b {
                    return Err(KernelError::InvalidInput(format!("mesh triangle {index} is degenerate")));
                }
                let (low, high) = if a < b { (a, b) } else { (b, a) };
                let sign = if a < b { 1 } else { -1 };
                match edges.get_mut(&(low, high)) {
                    Some(seen) => {
                        if *seen == sign {
                            return Err(KernelError::InvalidInput(
                                "a mesh body's triangles wind the same way across one edge".into(),
                            ));
                        }
                        *seen += sign;
                    }
                    None => {
                        edges.insert((low, high), sign);
                    }
                }
            }
        }
        // A shell is closed when every undirected edge pairs up, so the edges that did not are the
        // count a person needs: one open edge is a facet the file left out, a few hundred is a
        // surface with a boundary, and the number says which of the two a supplier's file is.
        let open = edges.values().filter(|seen| **seen != 0).count();
        if open > 0 {
            let (low, high) =
                edges.iter().find(|(_, seen)| **seen != 0).map(|((low, high), _)| (*low, *high)).unwrap_or((0, 0));
            return Err(KernelError::InvalidInput(format!(
                "a mesh body is open: {open} edges have no second triangle, the first between vertex {low} and vertex {high}"
            )));
        }
        Ok(MeshBody { positions, triangles })
    }

    /// The vertex positions, in millimetres.
    pub fn positions(&self) -> &[DVec3] {
        &self.positions
    }

    /// The triangles, as three vertex indices each.
    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }
}

/// One section placement of a swept body.
///
/// A section point `(u, v)` stands at `origin + x * u + y * v`, in millimetres: `x` and `y` carry
/// the station's scale, its twist and the fixed tangent angle, so the one formula is all the shell
/// builder reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepFrame {
    /// Where the section's local origin stands, in millimetres.
    pub origin: DVec3,
    /// The vector a unit step of the section's `u` axis moves, in millimetres.
    pub x: DVec3,
    /// The vector a unit step of the section's `v` axis moves, in millimetres.
    pub y: DVec3,
}

/// A swept body: a closed section carried along sampled frames.
///
/// The frames are what [`geom::sweep::sweep_frames`] derives from a guide; the ends say whether
/// each end is capped with the section's own face or closes to the frame's origin.
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    frames: Vec<SweepFrame>,
    ends: SweepEnds,
}

impl Sweep {
    /// Validates the frames and stores them with the end treatments.
    pub fn new(frames: Vec<SweepFrame>, ends: SweepEnds) -> Result<Self> {
        if frames.len() < 2 {
            return Err(KernelError::InvalidInput("a sweep needs at least two section frames".into()));
        }
        for (index, frame) in frames.iter().enumerate() {
            for value in [frame.origin, frame.x, frame.y] {
                if !value.is_finite() || value.abs().max_element() > MAX_MESH_COORDINATE {
                    return Err(KernelError::InvalidInput(format!(
                        "sweep frame {index} is not a finite placement inside the supported range"
                    )));
                }
            }
        }
        Ok(Self { frames, ends })
    }

    /// The sampled section frames, in order along the guide.
    pub fn frames(&self) -> &[SweepFrame] {
        &self.frames
    }

    /// How each end closes.
    pub const fn ends(&self) -> SweepEnds {
        self.ends
    }
}

/// The closed triangle shell of a swept body: the one definition the viewport mesh and the solid
/// share.
///
/// The section is the profile's outer ring, made counter-clockwise in its own `uv` plane. Each
/// frame places one ring; a ring is capped at an end that closes with a cap and is a single apex at
/// an end that collapses. The side quads, apex fans and cap triangulations are wound outward, and
/// the answer is validated as a closed, consistently oriented surface before it is returned.
pub fn sweep_mesh(profile: &Profile, sweep: &Sweep) -> Result<MeshBody> {
    profile.validate()?;
    if !profile.holes.is_empty() {
        return Err(KernelError::InvalidInput("a swept section carries no hole".into()));
    }
    let mut outer = profile.outer.clone();
    if signed_area(&outer) < 0.0 {
        outer.reverse();
    }
    let count = outer.len();
    let frames = sweep.frames();
    let last = frames.len().saturating_sub(1);
    let collapsed = |index: usize| {
        (index == 0 && sweep.ends().start == SweepEnd::Collapse)
            || (index == last && sweep.ends().end == SweepEnd::Collapse)
    };
    let mut positions: Vec<DVec3> = Vec::new();
    let mut rings: Vec<(usize, bool)> = Vec::with_capacity(frames.len());
    for (index, frame) in frames.iter().enumerate() {
        let base = positions.len();
        if collapsed(index) {
            positions.push(frame.origin);
            rings.push((base, true));
        } else {
            for point in &outer {
                let placed = frame.origin + frame.x * point.x + frame.y * point.y;
                if !placed.is_finite() || placed.abs().max_element() > MAX_MESH_COORDINATE {
                    return Err(KernelError::InvalidInput(format!(
                        "sweep frame {index} places the section outside the supported range"
                    )));
                }
                positions.push(placed);
            }
            rings.push((base, false));
        }
        if positions.len() > u32::MAX as usize {
            return Err(KernelError::InvalidInput("a sweep has more vertices than an index can address".into()));
        }
    }
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let index = |base: usize, offset: usize| (base + offset) as u32;
    for pair in rings.windows(2) {
        let (a_base, a_apex) = pair[0];
        let (b_base, b_apex) = pair[1];
        match (a_apex, b_apex) {
            (true, true) => {
                return Err(KernelError::InvalidInput("a sweep with both ends collapsed has no side to build".into()));
            }
            (false, false) => {
                for vertex in 0..count {
                    let next = (vertex + 1) % count;
                    let a = index(a_base, vertex);
                    let b = index(a_base, next);
                    let c = index(b_base, next);
                    let d = index(b_base, vertex);
                    triangles.push([a, b, c]);
                    triangles.push([a, c, d]);
                }
            }
            (true, false) => {
                let apex = a_base as u32;
                for vertex in 0..count {
                    let next = (vertex + 1) % count;
                    triangles.push([apex, index(b_base, next), index(b_base, vertex)]);
                }
            }
            (false, true) => {
                let apex = b_base as u32;
                for vertex in 0..count {
                    let next = (vertex + 1) % count;
                    triangles.push([index(a_base, vertex), index(a_base, next), apex]);
                }
            }
        }
    }
    // The start cap faces backward, so it is triangulated on the reversed ring; the end cap keeps
    // the ring's own counter-clockwise order.
    if sweep.ends().start == SweepEnd::Cap {
        let (base, apex) = rings[0];
        if apex {
            return Err(KernelError::InvalidInput("a capped sweep end cannot be a collapsed apex".into()));
        }
        let points: Vec<DVec3> = (0..count).rev().map(|offset| positions[base + offset]).collect();
        let capped = triangulate_face(&points).map_err(|error| {
            KernelError::InvalidInput(format!("a sweep's start cap cannot be triangulated: {error}"))
        })?;
        for triangle in capped {
            let map =
                |local: u32| -> u32 { index(base, count.saturating_sub(1).saturating_sub(local as usize % count)) };
            triangles.push([map(triangle[0]), map(triangle[1]), map(triangle[2])]);
        }
    }
    if sweep.ends().end == SweepEnd::Cap {
        let (base, apex) = rings[rings.len() - 1];
        if apex {
            return Err(KernelError::InvalidInput("a capped sweep end cannot be a collapsed apex".into()));
        }
        let points: Vec<DVec3> = (0..count).map(|offset| positions[base + offset]).collect();
        let capped = triangulate_face(&points)
            .map_err(|error| KernelError::InvalidInput(format!("a sweep's end cap cannot be triangulated: {error}")))?;
        for triangle in capped {
            triangles.push([
                index(base, triangle[0] as usize),
                index(base, triangle[1] as usize),
                index(base, triangle[2] as usize),
            ]);
        }
    }
    MeshBody::new(positions, triangles)
}

/// A lofted body: two or more aligned closed section rings carried into one closed shell.
///
/// The rings are the placed, resampled section loops of `geom::loft::loft_rings`; the end closure
/// says whether each end takes the ring's own face (`Cap`) or closes to its centroid (`Collapse`).
#[derive(Clone, Debug, PartialEq)]
pub struct Loft {
    rings: Vec<Vec<DVec3>>,
    ends: SweepEnds,
}

impl Loft {
    /// Validates the aligned rings and stores them with the end treatments.
    pub fn new(rings: Vec<Vec<DVec3>>, ends: SweepEnds) -> Result<Self> {
        if rings.len() < geom::loft::MIN_SECTIONS {
            return Err(KernelError::InvalidInput(format!(
                "a loft needs at least {} section rings",
                geom::loft::MIN_SECTIONS
            )));
        }
        if rings.len() > geom::loft::MAX_SECTIONS {
            return Err(KernelError::InvalidInput(format!(
                "a loft holds at most {} section rings",
                geom::loft::MAX_SECTIONS
            )));
        }
        let count = rings.first().map_or(0, Vec::len);
        if count < 3 {
            return Err(KernelError::InvalidInput("a loft section ring needs at least three points".into()));
        }
        for (index, ring) in rings.iter().enumerate() {
            if ring.len() != count {
                return Err(KernelError::InvalidInput(format!(
                    "loft section {index} has {} points where the first has {count}",
                    ring.len()
                )));
            }
            for point in ring {
                if !point.is_finite() || point.abs().max_element() > MAX_MESH_COORDINATE {
                    return Err(KernelError::InvalidInput(format!(
                        "loft section {index} is not a finite placement inside the supported range"
                    )));
                }
            }
        }
        Ok(Self { rings, ends })
    }

    /// The aligned section rings, in order.
    pub fn rings(&self) -> &[Vec<DVec3>] {
        &self.rings
    }

    /// How each end closes.
    pub const fn ends(&self) -> SweepEnds {
        self.ends
    }
}

/// The closed triangle shell of a loft: the one definition the viewport mesh and the solid share.
///
/// The rings are the aligned sections of `geom::loft::loft_rings`; `geom::loft::loft_shell` builds
/// the side quads, the apex fans of a collapsed end and the triangulated caps, flips the surface
/// whole when the frames wind inward and validates that the result encloses a volume.
pub fn loft_mesh(loft: &Loft) -> Result<MeshBody> {
    let shell = geom::loft::loft_shell(&loft.rings, loft.ends)
        .map_err(|error| KernelError::InvalidInput(format!("a loft cannot be built: {error}")))?;
    MeshBody::new(shell.positions, shell.triangles)
}

/// Tessellation quality.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TessOptions {
    /// Maximum chordal deviation in millimetres.
    pub deflection: f64,
}

impl Default for TessOptions {
    fn default() -> Self {
        TessOptions { deflection: 0.05 }
    }
}

impl TessOptions {
    /// Creates options with the given deflection.
    pub fn new(deflection: f64) -> Result<TessOptions> {
        if !deflection.is_finite() || deflection <= 0.0 {
            return Err(KernelError::InvalidInput("tessellation deflection must be positive and finite".into()));
        }
        Ok(TessOptions { deflection })
    }
}

/// Derived measurements of a body.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measure {
    /// Enclosed volume in cubic millimetres.
    pub volume: f64,
}

/// What the rest of Z3L needs from a solid modelling engine.
///
/// The port is intentionally small and shape-driven: it exposes primitive operations, not
/// furniture features. `param` composes panels, pockets, chamfers and cutter paths from these;
/// linear extrusions are here now, curved sweeps come with panel machining.
pub trait SolidKernel {
    /// Extrudes `profile` from `frame` towards `frame.z` by `height` millimetres.
    fn extrude(&mut self, profile: &Profile, frame: &Frame, height: f64) -> Result<BodyId>;

    /// Builds a body by carrying `profile`'s outer ring along `sweep`'s section frames.
    ///
    /// A straight guide is the same operation with two frames, and the shell is [`sweep_mesh`]:
    /// the adapter builds its solid from that closed shell, so the body a boolean cuts is the
    /// shape the viewport draws.
    fn sweep(&mut self, profile: &Profile, sweep: &Sweep) -> Result<BodyId>;

    /// Builds a body from `loft`'s aligned section rings.
    ///
    /// The shell is [`loft_mesh`]: the adapter builds its solid from that closed shell, so the
    /// body a boolean cuts is the shape the viewport draws.
    fn loft(&mut self, loft: &Loft) -> Result<BodyId>;

    /// Propagates rotation-minimising (Bishop) frames along a trajectory with the
    /// double-reflection rule.
    ///
    /// An open path needs at least two points; a closed path joins its last point back to its
    /// first and distributes the loop's residual twist evenly so the seam has no twist jump.
    fn bishop_frames(&self, path: &[DVec3], closed: bool) -> Result<Vec<BishopFrame>>;

    /// Builds the tensor-product NURBS side surfaces of a swept profile.
    ///
    /// One surface is returned per normalized boundary ring, parameterised along the closed ring
    /// and along the sweep's sampled frames. A closed trajectory repeats its first frame at the
    /// end, so the surface's two v boundaries meet seamlessly.
    fn sweep_surfaces(&self, profile: &Profile, sweep: &Sweep) -> Result<SweepSurfaces>;

    /// Resamples one open or closed contour at uniform arc length.
    ///
    /// A closed contour returns `samples` points around the loop without repeating the first
    /// point; an open contour returns `samples` points including both endpoints.
    fn resample_contour(&self, contour: &LoftContour, samples: usize) -> Result<Vec<DVec3>>;

    /// Aligns one sampled contour to a reference sample set.
    ///
    /// A closed ring is rotated to the cyclic shift with the smallest squared distance to the
    /// reference; an open contour is reversed when running backwards pairs its points closer.
    /// Both contours must hold the same number of points.
    fn align_contour(&self, reference: &[DVec3], contour: &mut [DVec3], closed: bool) -> Result<()>;

    /// Builds a smooth Coons/Gordon NURBS loft through ordered open or closed sections.
    ///
    /// Every contour is resampled by uniform arc length and seam-aligned to the previous one, then
    /// interpolated in `v` with the requested continuity; closed contours are periodic in `u` and
    /// receive a planar cap at each end.
    fn loft_surfaces(&self, sections: &[LoftContour], options: &LoftOptions) -> Result<LoftSurfaces>;

    /// Builds a bilinearly blended Coons surface through four boundary curves.
    ///
    /// The boundary curves are resampled to a common grid and the Coons grid is interpolated with
    /// the requested smoothness, so the surface meets every boundary and stays smooth inside.
    fn coons_surface(&self, boundary: &CoonsBoundary, continuity: LoftContinuity) -> Result<NurbsSurface>;

    /// Builds a body from a closed triangle mesh.
    ///
    /// The mesh is already validated as the closed, oriented surface of one solid, so an adapter
    /// turns it into its own body type and reports a failure of its own engine as a typed error.
    fn mesh(&mut self, body: &MeshBody) -> Result<BodyId>;

    /// Applies a boolean operation to two bodies and returns the result.
    ///
    /// Both operands are consumed: their handles become invalid. The result is a new handle.
    fn boolean(&mut self, op: BooleanOp, target: BodyId, tool: BodyId) -> Result<BodyId>;

    /// Tessellates a body into an indexed triangle mesh.
    fn tessellate(&self, body: BodyId, options: &TessOptions) -> Result<MeshData>;

    /// Measures a body.
    fn measure(&self, body: BodyId) -> Result<Measure>;

    /// Drops every body. Called between evaluation passes.
    fn clear(&mut self);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangle_has_expected_area() {
        let profile = Profile::rectangle(700.0, 500.0).expect("rectangle");
        assert!((profile.area() - 350_000.0).abs() < 1e-6);
        assert!(profile.signed_area() > 0.0);
    }

    #[test]
    fn profile_with_hole_subtracts_area() {
        let hole = vec![DVec2::new(10.0, 10.0), DVec2::new(20.0, 10.0), DVec2::new(20.0, 20.0), DVec2::new(10.0, 20.0)];
        let profile =
            Profile::new(Profile::rectangle(100.0, 100.0).expect("outer").outer, vec![hole]).expect("profile");
        assert!((profile.area() - (10_000.0 - 100.0)).abs() < 1e-6);
    }

    #[test]
    fn degenerate_profiles_are_rejected() {
        assert!(Profile::new(Vec::new(), Vec::new()).is_err());
        assert!(Profile::new(vec![DVec2::ZERO, DVec2::X], Vec::new()).is_err());
        assert!(Profile::rectangle(0.0, 10.0).is_err());
        assert!(Profile::rectangle(f64::NAN, 10.0).is_err());
    }

    #[test]
    fn tessellation_options_are_validated() {
        assert!(TessOptions::new(0.05).is_ok());
        assert!(TessOptions::new(0.0).is_err());
        assert!(TessOptions::new(f64::INFINITY).is_err());
    }

    /// The four corners of a unit tetrahedron and its outward-wound triangles.
    fn tetrahedron() -> (Vec<DVec3>, Vec<[u32; 3]>) {
        let positions =
            vec![DVec3::ZERO, DVec3::new(10.0, 0.0, 0.0), DVec3::new(0.0, 10.0, 0.0), DVec3::new(0.0, 0.0, 10.0)];
        (positions, vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]])
    }

    #[test]
    fn a_closed_oriented_mesh_is_a_body() {
        let (positions, triangles) = tetrahedron();
        let body = MeshBody::new(positions, triangles).expect("a closed tetrahedron");
        assert_eq!(body.triangle_count(), 4);
    }

    #[test]
    fn a_mesh_that_is_not_a_closed_surface_is_refused() {
        let (positions, triangles) = tetrahedron();
        // The last triangle repeats one of the others instead of closing the fourth corner, so the
        // shell keeps a boundary edge.
        let open = MeshBody::new(positions.clone(), vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 1]])
            .expect_err("an open shell");
        assert!(open.to_string().contains("open"), "{open}");

        // Two triangles wound the same way across a shared edge fold the surface instead of closing
        // it, which is a shell no engine can tell inside from outside.
        let flipped = MeshBody::new(positions.clone(), vec![[0, 1, 2], [0, 1, 3], [1, 2, 3], [2, 0, 3]])
            .expect_err("a folded shell");
        assert!(flipped.to_string().contains("wind"), "{flipped}");

        let mut index = triangles.clone();
        index[0] = [0, 1, 9];
        assert!(MeshBody::new(positions.clone(), index).is_err(), "a vertex outside the mesh");

        let mut degenerate = triangles.clone();
        degenerate[0] = [0, 0, 1];
        assert!(MeshBody::new(positions.clone(), degenerate).is_err(), "a degenerate triangle");

        assert!(MeshBody::new(positions, triangles).is_ok(), "the same tetrahedron still builds");
    }

    #[test]
    fn an_open_shell_names_the_count_of_its_open_edges() {
        // A supplier's file that is a surface and not a solid is one sentence, and the number is
        // what tells a face the file left out from a model that is a plate: one square of two
        // triangles keeps its four boundary edges, so the refusal says four.
        let positions = vec![
            DVec3::new(5.0, 5.0, 0.0),
            DVec3::ZERO,
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
        ];
        let error = MeshBody::new(positions, vec![[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 1]])
            .expect_err("a sheet is not a solid");
        assert!(error.to_string().contains("4 edges have no second triangle"), "{error}");
    }

    #[test]
    fn a_mesh_body_beyond_the_boolean_budget_is_refused() {
        let (positions, triangles) = tetrahedron();
        let mut many = Vec::with_capacity(MAX_MESH_BODY_TRIANGLES + 1);
        for index in 0..=MAX_MESH_BODY_TRIANGLES {
            many.push([triangles[index % 4][0], triangles[index % 4][1], triangles[index % 4][2]]);
        }
        let error = MeshBody::new(positions, many).expect_err("a mesh past the budget");
        assert!(error.to_string().contains("at most"), "{error}");
    }
}
