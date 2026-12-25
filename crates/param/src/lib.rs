//! Parametric evaluation: document features become concrete kernel operations.
//!
//! Every body is described by a domain-free [`solid::SolidPlan`] first: a base extrusion followed
//! by boolean steps, each owning a tool plan. The plan is derived and never serialized; the
//! document keeps the feature parameters and rebuilds it. [`solid::evaluate`] drives the geometry
//! kernel, while a plan with one extrusion can also be answered analytically, which is how
//! `object.collapse` produces the same mesh the viewport shows.
//!
//! Panels are built in their local frame: the profile lies in the XY plane and the extrusion runs
//! along `+Z`, so the panel occupies `z` from `0` (face `B`) to its thickness (face `A`). The frame
//! is anchored at the nominal minimum corner. The core and bands are placed relative to the
//! resolved core origin so included banding fills the nominal edge; cutouts stay in the nominal
//! panel frame and do not move with the core.
//! Panel-owned cutouts are subtracted as extruded tool bodies — a rectangle or a sampled contour
//! ring — with blind cuts starting at the named entry face. Placement into an assembly is a later
//! concern and never happens here.
//!
//! Reports validation errors as typed results; never panics on a broken parametric graph.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use geom::{ContourError, DVec2, DVec3, Frame, Region, RegionError, Segment};
use kernel::{BodyId, BooleanOp, KernelError, Profile, SolidKernel};
use model::{
    BandingSpec, ContourSegmentId, Cutout, CutoutDepth, CutoutShape, EdgeBanding, EdgeBevel, EdgeId, EdgeProfile,
    EdgeRef, FaceSide, Groove, GrooveSpan, ItemId, MachiningId, MachiningStage, Milling, Panel, PanelContourError,
    PanelGeometry, ProfileTarget, SegmentSource, VertexId,
};
use thiserror::Error;
use units::Length;

mod bend;
mod constructive;
mod content;
mod loft;
mod machining;
mod primitive;
mod profile;
mod profile_member;
mod solid;
mod solve;
mod sweep;

pub use bend::deform_bent_mesh;
pub use constructive::{build_constructive_mesh, constructive_plan, evaluate_constructive_body};
pub use content::{ContentCache, ContentDigest, ContentHasher};
pub use loft::build_loft_mesh;
pub use machining::{CompileMachining, CompiledMachining, OpEffect, PanelPlan};
pub use primitive::{build_primitive_mesh, evaluate_primitive_body, primitive_plan};
pub use profile_member::build_profile_member_mesh;
pub use solve::{MeshBoolean, NoMeshBoolean, RESULT_DEFLECTION_MM, boolean_mesh, boolean_plan, mesh_from_data};
pub use sweep::build_sweep_mesh;

use solid::{PlanBuilder, SolidPlan};

/// Extra millimetres added to a cutting tool so booleans do not depend on coincident faces.
const TOOL_OVERSHOOT_MM: f64 = 0.001;
/// How far a mesh cutter grows past its own surface, in millimetres.
///
/// One micrometre, the document's own resolution: a ball drawn on the face it cuts touches that
/// face at one point, and a body that only touches another is the case the kernel answers with
/// nothing at all.
const CUTTER_OVERSHOOT_MM: f64 = 0.001;
/// Largest distance a band end may reach past its own segment, in millimetres.
const MAX_JOINT_EXTENSION_MM: f64 = 50.0;
/// Tolerance for two points at a joint that should coincide, in millimetres.
const JOINT_TOLERANCE_MM: f64 = 1.0e-6;

/// An error raised while evaluating a parametric feature.
#[derive(Debug, Error)]
pub enum ParamError {
    /// The geometry kernel rejected or failed the operation.
    #[error(transparent)]
    Kernel(#[from] KernelError),
    /// The bend record does not describe an arc of the panel's developed length.
    #[error(transparent)]
    Bend(#[from] model::BendError),
    /// A profile member's section, guide or ends cannot be swept.
    #[error(transparent)]
    ProfileMember(#[from] model::MemberError),
    /// A sweep body's guide or section cannot be swept.
    #[error(transparent)]
    Sweep(#[from] model::SweepError),
    /// The mesh of a sweep body cannot be built.
    #[error("invalid swept body mesh: {0}")]
    SweepMesh(String),
    /// A loft body's sections cannot be lofted.
    #[error(transparent)]
    Loft(#[from] model::LoftError),
    /// The mesh of a loft body cannot be built.
    #[error("invalid lofted body mesh: {0}")]
    LoftMesh(String),
    /// The mesh of a profile member cannot be built.
    #[error("invalid profile member mesh: {0}")]
    ProfileMesh(String),
    /// Banding refers to an edge outside the rectangular panel outline.
    #[error("edge banding on unsupported edge {edge}")]
    UnsupportedEdge {
        /// The rejected edge.
        edge: EdgeId,
    },
    /// The nominal contour cannot be built.
    #[error(transparent)]
    Contour(#[from] PanelContourError),
    /// The contour cannot be sampled for the polygon-only kernel profile.
    #[error(transparent)]
    ContourSampling(#[from] ContourError),
    /// The contour of a constructive object is invalid.
    #[error("a document contour is invalid: {0}")]
    DocumentContour(#[from] model::ContourError),
    /// The path of a constructive object is not a ring.
    #[error("a constructive path is not a ring: {0}")]
    ConstructivePath(#[from] model::PathError),
    /// The outline of a constructive object is not a valid one.
    #[error("a constructive outline is invalid: {0}")]
    ConstructiveOutline(#[from] model::ConstructiveError),
    /// The derived mesh of a primitive shape is not a mesh the document accepts.
    #[error("invalid primitive mesh: {0}")]
    Mesh(#[from] model::MeshError),
    /// A coordinate of a derived primitive mesh cannot be a document length or an index.
    #[error("invalid primitive mesh: {0}")]
    PrimitiveMesh(String),
    /// A rectangle a profile would be built from has no positive extent.
    #[error(transparent)]
    Region(#[from] RegionError),
    /// The operation cannot be built from the anchor the record carries.
    #[error("machining {machining} cannot be built from its anchor")]
    MachiningAnchorUnsupported {
        /// The record with the wrong anchor.
        machining: MachiningId,
    },
    /// A groove's numbers do not describe a slot the panel can hold.
    #[error("groove on {on} cannot be built into the panel")]
    GrooveNotBuildable {
        /// The end the record names.
        on: EdgeRef,
    },
    /// A groove follows a ring segment, so its cross-section is not a straight run.
    #[error("groove on {on} follows an arc")]
    GrooveNotStraight {
        /// The end the record names.
        on: EdgeRef,
    },
    /// A milling cannot be built from the panel and the cutter it names.
    #[error("milling with cutter {cutter} cannot be built into the panel")]
    MillingNotBuildable {
        /// The cutter the record names.
        cutter: ItemId,
    },
    /// The operation applies in a stage this build does not evaluate.
    #[error("this build does not evaluate machining at the {stage:?} stage")]
    UnsupportedMachiningStage {
        /// The reserved stage.
        stage: MachiningStage,
    },
    /// A shape-stage effect left no single connected piece of core.
    #[error("the panel core is not one connected region after its shape-stage machining")]
    CoreNotOneRegion,
    /// The constructive history has a feature this build cannot evaluate.
    #[error("this build evaluates a constructive object with exactly one extrusion")]
    UnsupportedConstructive,
    /// A bevel names an outline segment that is not a straight line.
    #[error("the bevel on {on} has no straight segment to tilt an end face about")]
    BevelNotStraight {
        /// The outline edge the bevel names.
        on: EdgeRef,
    },
    /// A bevel's setback does not fit a length.
    #[error("the bevel on {on} is too steep for the panel thickness")]
    BevelTooSteep {
        /// The outline edge the bevel names.
        on: EdgeRef,
    },
    /// An end profile's radii together do not fit the panel thickness.
    #[error("the end profile on {target} has radii totalling {radius} over the panel thickness {thickness}")]
    ProfileRadiusTooLarge {
        /// The target the profile names.
        target: ProfileTarget,
        /// The radii together, or the offending radius.
        radius: Length,
        /// The resolved panel thickness.
        thickness: Length,
    },
    /// An end profile names a target or edge this build cannot cut.
    #[error("the end profile on {target} cannot be built into the panel")]
    ProfileNotBuildable {
        /// The target the profile names.
        target: ProfileTarget,
    },
    /// An end profile targets a cutout contour, which this build records but does not cut yet.
    #[error("the end profile on {target} is recorded; cutting a cutout contour is not built yet")]
    ProfileTargetUnsupported {
        /// The unsupported target.
        target: ProfileTarget,
    },
    /// The contour samples to more points than one extrusion cap can hold.
    #[error(
        "the contour samples to {points} points but one extrusion cap holds at most {max}; use fewer or wider arcs"
    )]
    ContourTooDetailed {
        /// The number of points the contour sampled to.
        points: usize,
        /// The largest cap the document mesh can store.
        max: usize,
    },
}

/// Checks that a contour can become a renderable extrusion, without building the mesh.
///
/// The cap of a single extrusion is one document face and its vertices are the sampled ring, so a
/// contour that samples to more points than [`model::MAX_FACE_VERTICES`] can never be
/// drawn. A command that stores a ring calls this before it mutates the document, so an object
/// never ends up with a contour that evaluates to nothing.
pub fn validate_extrusion_contour(contour: &model::Contour) -> Result<(), ParamError> {
    profile::profile_of_document_contour(contour).map(|_| ())
}

/// The radius of each cutter the directory carries, resolved by the caller.
///
/// `param` never reaches the catalogue: the shell resolves a milling's cutter and passes the answer
/// here, exactly as it resolves an edge band's cross-section. A cutter the catalogue no longer
/// carries is `None`, and the record is left out of the body — the document keeps its numbers, the
/// frame draws what it can, and the panel's diagnostic names the tool it could not find.
pub type CutterRadius<'a> = &'a dyn Fn(ItemId) -> Option<Length>;

/// A resolver for a body built from records that name no cutter.
pub const NO_CUTTERS: &dyn Fn(ItemId) -> Option<Length> = &|_| None;

/// Builds the solid body of a panel in its local frame.
///
/// The panel frame is anchored at the nominal minimum corner. The core is the resolved region, so
/// a rectangle, a shaped outline and a stored contour ring extrude the same way, with its length
/// along `+X`, its width along `+Y` and its thickness along `+Z`. Panel-owned cutouts are nominal
/// panel-local, so their tool bodies are placed directly at the stored coordinates without a
/// core-origin translation. A through cutout removes the full thickness, while a blind cutout
/// removes material from its entry face. The caller owns the returned handle and must eventually
/// release it through [`SolidKernel::clear`].
pub fn build_panel(
    kernel: &mut dyn SolidKernel,
    panel: &Panel,
    geometry: &PanelGeometry,
    cutter: CutterRadius<'_>,
) -> Result<BodyId, ParamError> {
    let plan = PanelPlan::of_panel(panel, geometry, cutter)?.solid()?;
    Ok(solid::evaluate(&plan, kernel)?)
}

/// What a band body covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandSource {
    /// The band follows an edge path; the edge is the first edge in that path.
    Edge(EdgeId),
    /// The band follows a lone chamfer.
    Corner(VertexId),
    /// The band follows one segment of a contour ring.
    Ring(ContourSegmentId),
}

/// One evaluated banding body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BandPart {
    source: BandSource,
    body: BodyId,
}

impl BandPart {
    /// The edge, chamfer or ring segment this band covers.
    pub const fn source(self) -> BandSource {
        self.source
    }

    /// The kernel body for this band.
    pub const fn body(self) -> BodyId {
        self.body
    }
}

/// The evaluated body and bands of one panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelParts {
    body: BodyId,
    bands: Vec<BandPart>,
}

impl PanelParts {
    /// The panel body with included bands trimmed out.
    pub const fn body(&self) -> BodyId {
        self.body
    }

    /// The band bodies, in application order.
    pub fn bands(&self) -> &[BandPart] {
        &self.bands
    }
}

/// The resolved cross-section of an edge band.
///
/// The engine resolves this from the session catalogue before evaluation; [`build_panel_parts_with`]
/// falls back to the profile stored with the banding when no catalogue is available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeBandProfile {
    thickness: Length,
    width: Length,
}

impl EdgeBandProfile {
    /// Creates a profile from a band thickness and a band width.
    pub const fn new(thickness: Length, width: Length) -> Self {
        Self { thickness, width }
    }

    /// The fallback profile stored in a shared banding spec.
    pub fn from_spec(spec: &BandingSpec) -> Self {
        Self { thickness: spec.last_known_thickness(), width: spec.last_known_width() }
    }

    /// The thickness across the panel edge.
    pub const fn thickness(self) -> Length {
        self.thickness
    }

    /// The width of the band face.
    pub const fn width(self) -> Length {
        self.width
    }
}

/// Builds one extruded body per rectangular banding in application order.
///
/// Each band is a rectangle in the panel plane, extruded across the panel thickness. A band is
/// trimmed across the thickness when its profile is wider than the panel. At a right-angle corner,
/// a band extends by the thickness of an earlier band on the adjacent edge and covers the corner;
/// a band with no earlier neighbour ends flush with the core.
fn build_rect_bands_with<F>(
    kernel: &mut dyn SolidKernel,
    panel: &Panel,
    geometry: &PanelGeometry,
    band_profile: F,
) -> Result<Vec<BandPart>, ParamError>
where
    F: Fn(&EdgeBanding) -> EdgeBandProfile,
{
    let bands = panel.edge_banding();
    let mut parts = Vec::with_capacity(bands.len());
    for (index, band) in bands.iter().enumerate() {
        // A profile trims its edge's strip: the band record is dropped by the command and a file
        // that still carries both does not draw the strip past the rounded corner (X159).
        if panel.profile_at(EdgeRef::Rect { edge: band.edge() }).is_some() {
            continue;
        }
        let rect = band_rect(geometry, bands, index, band, &band_profile)?;
        let profile = Profile::new(
            vec![
                DVec2::new(rect.x0, rect.y0),
                DVec2::new(rect.x1, rect.y0),
                DVec2::new(rect.x1, rect.y1),
                DVec2::new(rect.x0, rect.y1),
            ],
            Vec::new(),
        )?;
        let visible_width = band_profile(band).width().min(geometry.thickness());
        let panel_thickness = geometry.thickness().millimetres_f64();
        let visible_width = visible_width.millimetres_f64();
        let core_x = geometry.core_x().millimetres_f64();
        let core_y = geometry.core_y().millimetres_f64();
        let frame =
            Frame { origin: DVec3::new(core_x, core_y, (panel_thickness - visible_width) * 0.5), ..Frame::WORLD };
        let plan = extrusion_plan(profile, frame, visible_width)?;
        let body = solid::evaluate(&plan, kernel)?;
        parts.push(BandPart { source: BandSource::Edge(band.edge()), body });
    }
    Ok(parts)
}

/// Builds the panel body and its bands with catalogue-resolved profiles.
///
/// Rectangular panels keep the v1 band rectangles and corner extension order. Shaped panels,
/// including a contour-ring panel, build a core outline from per-segment offsets and one strip per
/// tangent-continuous path, so the body and the visible band share the same resolved thickness
/// without a boolean.
pub fn build_panel_parts_with<F>(
    kernel: &mut dyn SolidKernel,
    panel: &Panel,
    geometry: &PanelGeometry,
    band_profile: F,
    cutter: CutterRadius<'_>,
) -> Result<PanelParts, ParamError>
where
    F: Fn(&BandingSpec) -> EdgeBandProfile,
{
    let body = build_panel(kernel, panel, geometry, cutter)?;
    if panel.has_shaped_outline() {
        let bands = build_shaped_bands(kernel, panel, geometry, &band_profile)?;
        return Ok(PanelParts { body, bands });
    }

    let bands = build_rect_bands_with(kernel, panel, geometry, |band| band_profile(&band.spec()))?;
    Ok(PanelParts { body, bands })
}

/// Wraps one extrusion into a plan.
pub(crate) fn extrusion_plan(profile: Profile, frame: Frame, height: f64) -> Result<SolidPlan, ParamError> {
    Ok(PlanBuilder::new().extrude(profile, frame, height)?.build()?)
}

/// Builds one strip per banded path of a shaped or contour outline.
fn build_shaped_bands<F>(
    kernel: &mut dyn SolidKernel,
    panel: &Panel,
    geometry: &PanelGeometry,
    band_profile: &F,
) -> Result<Vec<BandPart>, ParamError>
where
    F: Fn(&BandingSpec) -> EdgeBandProfile,
{
    let panel_thickness = geometry.thickness();
    let segments = panel.nominal_segments()?;
    let core = panel.core_segments_with(|spec| band_profile(spec).thickness())?;
    let mut parts = Vec::new();
    let mut solids = Vec::new();
    for (order_index, source) in panel.band_order().iter().enumerate() {
        if let SegmentSource::Edge(edge) = *source
            && panel.profile_at(EdgeRef::Rect { edge }).is_some()
        {
            continue;
        }
        let Some(segment_index) = segments.iter().position(|(_, candidate)| candidate == source) else {
            continue;
        };
        let Some(spec) = panel.segment_banding(*source) else {
            continue;
        };
        let Some((nominal, _)) = segments.get(segment_index).copied() else {
            continue;
        };
        let profile = band_profile(&spec);
        let strip = shaped_band_strip(
            panel,
            &segments,
            &core,
            segment_index,
            nominal,
            spec,
            profile,
            order_index,
            band_profile,
        )?;
        let visible_width = profile.width().min(panel_thickness).millimetres_f64();
        let panel_thickness_mm = panel_thickness.millimetres_f64();
        let z = (panel_thickness_mm - visible_width) * 0.5;
        let frame = Frame { origin: DVec3::new(0.0, 0.0, z), ..Frame::WORLD };
        let plan = extrusion_plan(strip.clone(), frame, visible_width)?;
        let body = solid::evaluate(&plan, kernel)?;
        solids.push(BandSolid { profile: strip, z, height: visible_width });
        parts.push(BandPart { source: band_source(*source), body });
    }
    trim_overlaps(kernel, &mut parts, &solids)?;
    Ok(parts)
}

/// The planar profile and extrusion of one band, kept for order trimming.
struct BandSolid {
    profile: Profile,
    z: f64,
    height: f64,
}

/// Builds one band strip.
///
/// A strip lies between two boundary segments: an included band between its nominal segment and
/// the core offset, a non-included band between the outward offset and its nominal segment. Both
/// ends are cut by a straight connector at the two boundary points.
#[allow(clippy::too_many_arguments)]
fn shaped_band_strip<F>(
    panel: &Panel,
    segments: &[(Segment, SegmentSource)],
    core: &[(Segment, SegmentSource)],
    segment_index: usize,
    nominal: Segment,
    spec: BandingSpec,
    profile: EdgeBandProfile,
    order_index: usize,
    band_profile: &F,
) -> Result<Profile, ParamError>
where
    F: Fn(&BandingSpec) -> EdgeBandProfile,
{
    let included = spec.included_in_size();
    let thickness = profile.thickness().millimetres_f64();
    let (outer, inner) = if included {
        let core_segment = core.get(segment_index).map(|(segment, _)| *segment);
        (nominal, core_segment.ok_or(ParamError::Contour(PanelContourError::Geometry(ContourError::Degenerate)))?)
    } else {
        (nominal.offset(-thickness)?, nominal)
    };
    let joint = BandJoint {
        panel,
        segments,
        segment_index,
        order_index,
        included,
        outward: if included { 0.0 } else { thickness },
    };
    let start = joint.end_points(nominal, false, outer, inner, band_profile);
    let end = joint.end_points(nominal, true, outer, inner, band_profile);
    let outer = outer.trimmed(start.0, end.0)?;
    let inner = inner.trimmed(start.1, end.1)?;
    // One chord for both boundaries, taken from the strip's own extent so its two arcs agree.
    let points = profile::strip_points(&outer, &inner)?;
    Ok(Profile::new(points, Vec::new())?)
}

/// What one band end needs to know about its neighbours.
struct BandJoint<'a> {
    panel: &'a Panel,
    segments: &'a [(Segment, SegmentSource)],
    segment_index: usize,
    order_index: usize,
    included: bool,
    outward: f64,
}

impl BandJoint<'_> {
    /// The two cut points of one band end, on the outer and the inner boundary.
    ///
    /// A later band first tries to reach an earlier neighbour's outer face. An included band then
    /// keeps a radial butt joint, while a non-included band is mitred against the adjacent nominal
    /// segment. Without a usable mitre both boundaries keep their own endpoints.
    fn end_points<F>(
        &self,
        nominal: Segment,
        at_end: bool,
        outer: Segment,
        inner: Segment,
        band_profile: &F,
    ) -> (DVec2, DVec2)
    where
        F: Fn(&BandingSpec) -> EdgeBandProfile,
    {
        let anchor = if at_end { nominal.end() } else { nominal.start() };
        if let Some(face) = self.extension_face(at_end, band_profile)
            && let Some(points) = extended_end_points(outer, inner, face, anchor, at_end)
        {
            return points;
        }
        if self.included {
            return (anchor, if at_end { inner.end() } else { inner.start() });
        }
        if let Some(adjacent) = self.adjacent(at_end)
            && let Some(point) = mitre_point(outer, adjacent, anchor, at_end)
        {
            return (point, anchor);
        }
        (if at_end { outer.end() } else { outer.start() }, anchor)
    }

    /// The adjacent nominal segment, if the contour has one.
    fn adjacent(&self, at_end: bool) -> Option<Segment> {
        let index = neighbour_index(self.segments.len(), self.segment_index, at_end)?;
        self.segments.get(index).map(|(segment, _)| *segment)
    }

    /// The outer face of an earlier neighbouring band that a later band reaches over.
    fn extension_face<F>(&self, at_end: bool, band_profile: &F) -> Option<Segment>
    where
        F: Fn(&BandingSpec) -> EdgeBandProfile,
    {
        if !joint_is_sharp(self.segments, self.segment_index, at_end) {
            return None;
        }
        let adjacent_index = neighbour_index(self.segments.len(), self.segment_index, at_end)?;
        let adjacent_source = self.segments.get(adjacent_index)?.1;
        let adjacent_spec = self.panel.segment_banding(adjacent_source)?;
        let adjacent_order = self.panel.band_order().iter().position(|candidate| *candidate == adjacent_source)?;
        if adjacent_order >= self.order_index {
            return None;
        }
        let adjacent_profile = band_profile(&adjacent_spec);
        let adjacent_out =
            if adjacent_spec.included_in_size() { 0.0 } else { adjacent_profile.thickness().millimetres_f64() };
        if self.outward + 1.0e-9 >= adjacent_out {
            return None;
        }
        self.segments.get(adjacent_index)?.0.offset(-adjacent_out).ok()
    }
}

fn neighbour_index(count: usize, index: usize, at_end: bool) -> Option<usize> {
    if count < 2 {
        return None;
    }
    Some(if at_end { (index + 1) % count } else { (index + count - 1) % count })
}

/// Cuts both boundaries of a band end at an earlier neighbouring band's outer face.
fn extended_end_points(
    outer: Segment,
    inner: Segment,
    face: Segment,
    anchor: DVec2,
    at_end: bool,
) -> Option<(DVec2, DVec2)> {
    let outer_point = forward_meeting(outer, face, anchor, at_end)?;
    let inner_point = forward_meeting(inner, face, anchor, at_end)?;
    Some((outer_point, inner_point))
}

/// The nearest intersection that extends a boundary beyond its own end.
fn forward_meeting(boundary: Segment, face: Segment, anchor: DVec2, at_end: bool) -> Option<DVec2> {
    boundary
        .intersections_with(face)
        .into_iter()
        .flatten()
        .filter(|point| face_covers(face, *point))
        .filter(|point| (point - anchor).length() <= MAX_JOINT_EXTENSION_MM)
        .filter(|point| extends(boundary, *point, at_end))
        .min_by(|first, second| (first - anchor).length().total_cmp(&(second - anchor).length()))
}

/// The nearest intersection of a non-included band's outer boundary with the adjacent segment.
fn mitre_point(outer: Segment, adjacent: Segment, anchor: DVec2, at_end: bool) -> Option<DVec2> {
    outer
        .intersections_with(adjacent)
        .into_iter()
        .flatten()
        .filter(|point| face_covers(adjacent, *point))
        .filter(|point| outer.trimmed_to(*point, at_end).is_ok())
        .min_by(|first, second| (first - anchor).length().total_cmp(&(second - anchor).length()))
}

/// Whether a candidate point lies on the face's own span.
///
/// A line face is treated as its supporting line, as the joint rule has always done. An arc face is
/// finite, so a point on the far side of its circle is rejected.
fn face_covers(face: Segment, point: DVec2) -> bool {
    match face {
        Segment::Line(_) => true,
        Segment::Arc(arc) => arc.contains_point(point, JOINT_TOLERANCE_MM),
    }
}

/// Whether `point` lies beyond the boundary's own end, so a cut there lengthens the strip.
fn extends(boundary: Segment, point: DVec2, at_end: bool) -> bool {
    match boundary {
        Segment::Line(line) => {
            let (anchor, along) = if at_end {
                (line.end(), line.end() - line.start())
            } else {
                (line.start(), line.start() - line.end())
            };
            (point - anchor).dot(along) > JOINT_TOLERANCE_MM
        }
        Segment::Arc(arc) => {
            let extended = if at_end { arc.with_end_point(point) } else { arc.with_start_point(point) };
            extended.is_ok_and(|segment| segment.sweep_angle().abs() > arc.sweep_angle().abs() + 1.0e-12)
        }
    }
}

fn joint_is_sharp(segments: &[(Segment, SegmentSource)], index: usize, at_end: bool) -> bool {
    let count = segments.len();
    let (incoming, outgoing) = if at_end {
        (segments[index].0, segments[(index + 1) % count].0)
    } else {
        (segments[(index + count - 1) % count].0, segments[index].0)
    };
    incoming.tangent_at_end().dot(outgoing.tangent_at_start()).clamp(-1.0, 1.0).acos() > 1.0e-6
}

fn trim_overlaps(kernel: &mut dyn SolidKernel, parts: &mut [BandPart], solids: &[BandSolid]) -> Result<(), ParamError> {
    for later in 1..parts.len() {
        for earlier in 0..later {
            let (Some(later_solid), Some(earlier_solid)) = (solids.get(later), solids.get(earlier)) else {
                continue;
            };
            if !profile_boxes_overlap(&earlier_solid.profile, &later_solid.profile) {
                continue;
            }
            let target = parts[earlier].body;
            if target == parts[later].body {
                continue;
            }
            let frame = Frame { origin: DVec3::new(0.0, 0.0, later_solid.z - TOOL_OVERSHOOT_MM), ..Frame::WORLD };
            let plan =
                extrusion_plan(later_solid.profile.clone(), frame, later_solid.height + 2.0 * TOOL_OVERSHOOT_MM)?;
            let tool = solid::evaluate(&plan, kernel)?;
            match kernel.boolean(BooleanOp::Difference, target, tool) {
                Ok(body) => parts[earlier].body = body,
                Err(_) => {
                    // The boolean may consume the target even when it finds no solid to keep.
                    // Rebuild the band so the caller still gets a valid body.
                    let frame = Frame { origin: DVec3::new(0.0, 0.0, earlier_solid.z), ..Frame::WORLD };
                    let plan = extrusion_plan(earlier_solid.profile.clone(), frame, earlier_solid.height)?;
                    parts[earlier].body = solid::evaluate(&plan, kernel)?;
                }
            }
        }
    }
    Ok(())
}

fn profile_boxes_overlap(a: &Profile, b: &Profile) -> bool {
    let bounds = |profile: &Profile| {
        profile
            .outer
            .iter()
            .fold((DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)), |(min, max), point| {
                (min.min(*point), max.max(*point))
            })
    };
    let (a_min, a_max) = bounds(a);
    let (b_min, b_max) = bounds(b);
    a_min.x < b_max.x - 1.0e-6 && b_min.x < a_max.x - 1.0e-6 && a_min.y < b_max.y - 1.0e-6 && b_min.y < a_max.y - 1.0e-6
}

fn band_source(source: SegmentSource) -> BandSource {
    match source {
        SegmentSource::Edge(edge) => BandSource::Edge(edge),
        SegmentSource::Corner(corner) => BandSource::Corner(corner),
        SegmentSource::Ring(segment) => BandSource::Ring(segment),
    }
}

struct BandRect {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

fn band_rect<F>(
    geometry: &PanelGeometry,
    bands: &[EdgeBanding],
    index: usize,
    band: &EdgeBanding,
    band_profile: &F,
) -> Result<BandRect, ParamError>
where
    F: Fn(&EdgeBanding) -> EdgeBandProfile,
{
    let length = geometry.core_length().millimetres_f64();
    let width = geometry.core_width().millimetres_f64();
    let thickness = band_profile(band).thickness().millimetres_f64();
    let (start_edge, end_edge) = match band.edge().get() {
        1 => (4, 2),
        2 => (1, 3),
        3 => (2, 4),
        4 => (3, 1),
        _ => return Err(ParamError::UnsupportedEdge { edge: band.edge() }),
    };
    let start = earlier_thickness(bands, index, start_edge, band_profile);
    let end = earlier_thickness(bands, index, end_edge, band_profile);
    let start = start.millimetres_f64();
    let end = end.millimetres_f64();
    let rect = match band.edge().get() {
        1 => BandRect { x0: -start, y0: -thickness, x1: length + end, y1: 0.0 },
        2 => BandRect { x0: length, y0: -start, x1: length + thickness, y1: width + end },
        3 => BandRect { x0: -end, y0: width, x1: length + start, y1: width + thickness },
        4 => BandRect { x0: -thickness, y0: -end, x1: 0.0, y1: width + start },
        _ => return Err(ParamError::UnsupportedEdge { edge: band.edge() }),
    };
    Ok(rect)
}

fn earlier_thickness<F>(bands: &[EdgeBanding], index: usize, edge: u32, band_profile: &F) -> Length
where
    F: Fn(&EdgeBanding) -> EdgeBandProfile,
{
    bands
        .get(..index)
        .and_then(|earlier| earlier.iter().find(|band| band.edge().get() == edge))
        .map_or(Length::ZERO, |band| band_profile(band).thickness())
}

/// The plan of one cutout tool, in nominal panel-local coordinates.
/// Builds the wedge one end bevel removes from the panel body.
///
/// The outline is the edge on face `B` (`z = 0`), so the cutter is the section between the outline
/// edge and the edge face `A` keeps: `0 <= u <= z * tan(angle)` across the edge, over the whole
/// thickness. Its frame puts local X across the panel towards the middle, local Y along the
/// thickness and local Z along the segment, so subtracting it from the extruded core leaves the
/// tilted end face. The only cutter face inside the body is the tilted plane itself: the profile is
/// closed outside the panel on the other three sides, so no cutter face is coplanar with a panel
/// face (which is what makes a coincident-face boolean unreliable), and the extrusion runs past both
/// segment ends by the tool overshoot.
pub(crate) fn build_bevel_tool(
    panel: &Panel,
    bevel: EdgeBevel,
    geometry: &PanelGeometry,
) -> Result<SolidPlan, ParamError> {
    let on = bevel.source();
    let thickness = geometry.thickness().millimetres_f64();
    let setback = bevel.setback(geometry.thickness()).ok_or(ParamError::BevelTooSteep { on })?.millimetres_f64();
    if thickness <= 0.0 || setback <= 0.0 || !thickness.is_finite() || !setback.is_finite() {
        return Err(ParamError::BevelTooSteep { on });
    }
    let want = match on {
        EdgeRef::Rect { edge } => SegmentSource::Edge(edge),
        EdgeRef::Ring { segment } => SegmentSource::Ring(segment),
    };
    let segments = panel.nominal_segments()?;
    let Some((segment, _)) = segments.iter().find(|(_, source)| *source == want) else {
        return Err(ParamError::BevelNotStraight { on });
    };
    let Segment::Line(line) = *segment else {
        return Err(ParamError::BevelNotStraight { on });
    };
    let (start, end) = (line.start(), line.end());
    let length = (end - start).length();
    if !length.is_finite() || length <= 0.0 {
        return Err(ParamError::BevelNotStraight { on });
    }
    let direction = line.direction();
    let inward = line.left_normal();
    let origin = DVec3::new(start.x, start.y, 0.0) - DVec3::new(direction.x, direction.y, 0.0) * TOOL_OVERSHOOT_MM;
    let frame = Frame::from_origin_axes(origin, DVec3::new(inward.x, inward.y, 0.0), DVec3::Z)
        .ok_or(ParamError::BevelNotStraight { on })?;

    // The tilted edge runs from the outline at `(0, 0)` to `(setback, thickness)`. A plane exactly
    // through the outline edge is tangent to the panel's own edge there, and the kernel's boolean
    // answers such a cut with nothing, so the plane is offset one micrometre outside the material:
    // face `B` keeps its exact outline and the end face is off by less than the document's own
    // resolution. Every other profile edge lies outside the panel.
    let slope = setback / thickness;
    let over = TOOL_OVERSHOOT_MM;
    let offset = -over;
    let foot = DVec2::new(offset - over * slope, -over);
    let crest = DVec2::new(offset + setback + over * slope, thickness + over);
    let far = -(setback + thickness) - 1.0;
    let points = vec![foot, crest, DVec2::new(far, thickness + over), DVec2::new(far, -over)];
    let profile = Profile::new(points, Vec::new())?;
    extrusion_plan(profile, frame, length + 2.0 * TOOL_OVERSHOOT_MM)
}

/// Which side of a level a profile inset is evaluated on.
///
/// A section whose band does not touch a face has a horizontal shelf at each end of the band: the
/// side wall below the shelf is the lower limit and the side wall above it the upper limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LevelSide {
    /// The limit from below the level's `z`.
    Lower,
    /// The limit from above the level's `z`.
    Upper,
}

/// One cross-section height and the side its inset is evaluated on.
#[derive(Clone, Copy, Debug)]
struct ProfileLevel {
    z: f64,
    side: LevelSide,
}

/// One piece of the outline boundary with the profile (if any) that moves it.
#[derive(Clone, Copy, Debug)]
struct ProfilePiece {
    base: Segment,
    base_index: usize,
    /// The parameter range of the base segment this piece covers, in `0..=1`.
    u0: f64,
    u1: f64,
    /// Interior sampling count along an arc; a line needs only its two ends.
    steps: usize,
    profile: Option<EdgeProfile>,
}

/// One height's boundary points, one list per piece and one joint decision per piece start.
struct ProfileRing {
    z: f64,
    pieces: Vec<Vec<DVec2>>,
    /// `joints[i]` is the shared point between piece `i - 1` and piece `i` when the joint is a
    /// mitre or a coincident meeting; `None` means the two endpoints are a connector step.
    joints: Vec<Option<DVec2>>,
}

/// A welded vertex buffer for the analytic profile mesh.
///
/// Points that coincide within a tenth of a micrometre are one vertex, so adjacent strips and
/// shelves share their edge indices without a topology map of their own.
struct MeshBuilder {
    positions: Vec<DVec3>,
    triangles: Vec<[u32; 3]>,
    index: std::collections::HashMap<(i64, i64, i64), u32>,
}

impl MeshBuilder {
    fn new() -> Self {
        Self { positions: Vec::new(), triangles: Vec::new(), index: std::collections::HashMap::new() }
    }

    fn vertex(&mut self, point: DVec2, z: f64) -> Result<u32, ParamError> {
        let point = DVec3::new(point.x, point.y, z);
        if !point.is_finite() {
            return Err(ParamError::ProfileNotBuildable { target: ProfileTarget::WholeContour });
        }
        const SCALE: f64 = 1_000.0;
        const WELD_MM: f64 = 0.002;
        let key = |value: f64| -> i64 { (value * SCALE).round() as i64 };
        let (kx, ky, kz) = (key(point.x), key(point.y), key(point.z));
        if let Some(index) = self.index.get(&(kx, ky, kz)) {
            return Ok(*index);
        }
        for dx in -2..=2 {
            for dy in -2..=2 {
                for dz in -2..=2 {
                    if let Some(index) = self.index.get(&(kx + dx, ky + dy, kz + dz))
                        && let Some(existing) = self.positions.get(*index as usize)
                        && (*existing - point).length() <= WELD_MM
                    {
                        return Ok(*index);
                    }
                }
            }
        }
        let index = u32::try_from(self.positions.len())
            .map_err(|_| ParamError::Kernel(KernelError::InvalidInput("profile mesh is too large".into())))?;
        self.positions.push(point);
        self.index.insert((kx, ky, kz), index);
        Ok(index)
    }

    fn face(&mut self, a: (DVec2, f64), b: (DVec2, f64), c: (DVec2, f64)) -> Result<(), ParamError> {
        let pa = DVec3::new(a.0.x, a.0.y, a.1);
        let pb = DVec3::new(b.0.x, b.0.y, b.1);
        let pc = DVec3::new(c.0.x, c.0.y, c.1);
        let area = (pb - pa).cross(pc - pa).length() * 0.5;
        if !area.is_finite() || area <= 1.0e-9 {
            return Ok(());
        }
        let ia = self.vertex(a.0, a.1)?;
        let ib = self.vertex(b.0, b.1)?;
        let ic = self.vertex(c.0, c.1)?;
        if ia == ib || ib == ic || ia == ic {
            return Ok(());
        }
        self.triangles.push([ia, ib, ic]);
        Ok(())
    }

    fn quad(&mut self, a: (DVec2, f64), b: (DVec2, f64), c: (DVec2, f64), d: (DVec2, f64)) -> Result<(), ParamError> {
        self.face(a, b, c)?;
        self.face(a, c, d)
    }

    /// Splits every triangle edge that passes through another mesh vertex.
    ///
    /// A shelf transition slides a corner joint along an unprofiled neighbour edge at one height,
    /// so the vertical strip below ends on the full edge while the strip above starts on the part
    /// past the joint. The joint's vertex already lies on the lower edge; splitting it keeps the
    /// side wall one closed manifold instead of two faces sharing a T-junction.
    fn split_t_junctions(&mut self) -> Result<(), ParamError> {
        const TOLERANCE: f64 = 1.0e-5;
        let positions = &self.positions;
        let mut triangles = self.triangles.clone();
        let mut changed = true;
        let mut guard = 0usize;
        let limit = triangles.len().saturating_mul(8).saturating_add(1024);
        while changed && guard < limit {
            changed = false;
            guard += 1;
            let mut next = Vec::with_capacity(triangles.len());
            for triangle in &triangles {
                let [ia, ib, ic] = *triangle;
                let mut split: Option<[u32; 3]> = None;
                for (start, end, other) in [(ia, ib, ic), (ib, ic, ia), (ic, ia, ib)] {
                    let (Some(pa), Some(pb)) =
                        (positions.get(start as usize).copied(), positions.get(end as usize).copied())
                    else {
                        continue;
                    };
                    let direction = pb - pa;
                    let length_squared = direction.length_squared();
                    if !length_squared.is_finite() || length_squared <= 1.0e-18 {
                        continue;
                    }
                    for (index, point) in positions.iter().enumerate() {
                        let index = index as u32;
                        if index == ia || index == ib || index == ic {
                            continue;
                        }
                        let offset = *point - pa;
                        let along = offset.dot(direction) / length_squared;
                        if !(1.0e-7..=1.0 - 1.0e-7).contains(&along) {
                            continue;
                        }
                        let closest = pa + direction * along;
                        if (*point - closest).length() <= TOLERANCE {
                            split = Some([start, index, other]);
                            // The second half is (index, end, other).
                            let second = [index, end, other];
                            next.push([start, index, other]);
                            next.push(second);
                            break;
                        }
                    }
                    if split.is_some() {
                        break;
                    }
                }
                if split.is_none() {
                    next.push(*triangle);
                }
            }
            if next.len() != triangles.len() {
                changed = true;
            }
            triangles = next;
        }
        if changed {
            return Err(ParamError::Kernel(KernelError::InvalidInput("profile mesh has too many T-junctions".into())));
        }
        self.triangles = triangles;
        Ok(())
    }
}

/// The inset depth of a profile's band at one height.
///
/// The band's height is `top_radius + bottom_radius`; `shift` slides it from face `A` (`z = thickness`)
/// at zero to face `B` (`z = 0`) at one. The top arc cuts the band's upper corner and the bottom
/// arc its lower corner, so a face-`A` roundover is `shift = 0` with no bottom radius.
fn profile_inset(profile: EdgeProfile, level: ProfileLevel, thickness: f64) -> Result<f64, ParamError> {
    const EPS: f64 = 1.0e-7;
    let target = profile.target();
    let top = profile.top_radius().millimetres_f64();
    let bottom = profile.bottom_radius().millimetres_f64();
    if !top.is_finite()
        || !bottom.is_finite()
        || top < 0.0
        || bottom < 0.0
        || !thickness.is_finite()
        || thickness <= 0.0
    {
        return Err(ParamError::ProfileRadiusTooLarge {
            target,
            radius: profile.top_radius(),
            thickness: Length::from_millimetres_f64(thickness).unwrap_or(Length::ZERO),
        });
    }
    let height = top + bottom;
    if height <= 0.0 || height > thickness + EPS {
        return Err(ParamError::ProfileRadiusTooLarge {
            target,
            radius: profile.total_radius().unwrap_or(profile.top_radius()),
            thickness: Length::from_millimetres_f64(thickness).unwrap_or(Length::ZERO),
        });
    }
    let shift = profile.shift().fraction().clamp(0.0, 1.0);
    let z_high = thickness - shift * (thickness - height);
    let z_low = z_high - height;
    let z = level.z;
    if z < z_low - EPS || z > z_high + EPS {
        return Ok(0.0);
    }
    if (z - z_low).abs() <= EPS {
        return Ok(if level.side == LevelSide::Lower { 0.0 } else { bottom });
    }
    if (z - z_high).abs() <= EPS {
        return Ok(if level.side == LevelSide::Upper { 0.0 } else { top });
    }
    if bottom > 0.0 && z >= z_low && z <= z_low + bottom {
        let rise = z - (z_low + bottom);
        let remaining = (bottom * bottom - rise * rise).max(0.0).sqrt();
        return Ok(bottom - remaining);
    }
    if top > 0.0 && z >= z_high - top && z <= z_high {
        let fall = z - (z_high - top);
        let remaining = (top * top - fall * fall).max(0.0).sqrt();
        return Ok(top - remaining);
    }
    Ok(0.0)
}

/// The height levels a set of profiles needs, with both limits at every horizontal shelf.
fn profile_levels(profiles: &[EdgeProfile], thickness: f64) -> Vec<ProfileLevel> {
    const ARC_STEPS: usize = 16;
    const EPS: f64 = 1.0e-9;
    let mut levels =
        vec![ProfileLevel { z: 0.0, side: LevelSide::Upper }, ProfileLevel { z: thickness, side: LevelSide::Lower }];
    for profile in profiles {
        let top = profile.top_radius().millimetres_f64();
        let bottom = profile.bottom_radius().millimetres_f64();
        let height = top + bottom;
        if !height.is_finite() || height <= 0.0 || height > thickness + 1.0e-7 {
            continue;
        }
        let shift = profile.shift().fraction().clamp(0.0, 1.0);
        let z_high = thickness - shift * (thickness - height);
        let z_low = z_high - height;
        if z_low > EPS && bottom > 0.0 {
            levels.push(ProfileLevel { z: z_low, side: LevelSide::Lower });
            levels.push(ProfileLevel { z: z_low, side: LevelSide::Upper });
        }
        if bottom > 0.0 {
            for step in 1..=ARC_STEPS {
                let theta = std::f64::consts::FRAC_PI_2 * step as f64 / ARC_STEPS as f64;
                let z = z_low + bottom * (1.0 - theta.cos());
                let side = if (z - z_high).abs() <= EPS { LevelSide::Lower } else { LevelSide::Upper };
                levels.push(ProfileLevel { z, side });
            }
        }
        if top > 0.0 {
            for step in 0..=ARC_STEPS {
                let theta = std::f64::consts::FRAC_PI_2 * step as f64 / ARC_STEPS as f64;
                let z = z_high - top + top * theta.sin();
                levels.push(ProfileLevel { z, side: LevelSide::Lower });
            }
            if z_high < thickness - EPS {
                levels.push(ProfileLevel { z: z_high, side: LevelSide::Lower });
                levels.push(ProfileLevel { z: z_high, side: LevelSide::Upper });
            }
        }
    }
    levels.sort_by(|left, right| {
        left.z.total_cmp(&right.z).then_with(|| match (left.side, right.side) {
            (LevelSide::Lower, LevelSide::Upper) => std::cmp::Ordering::Less,
            (LevelSide::Upper, LevelSide::Lower) => std::cmp::Ordering::Greater,
            _ => std::cmp::Ordering::Equal,
        })
    });
    let mut deduped: Vec<ProfileLevel> = Vec::with_capacity(levels.len());
    for level in levels {
        if let Some(last) = deduped.last()
            && (last.z - level.z).abs() <= EPS
            && last.side == level.side
        {
            continue;
        }
        deduped.push(level);
    }
    deduped
}

/// Splits a nominal outline into pieces by the partial spans of its profiles.
fn profile_pieces(
    panel: &Panel,
    geometry: &PanelGeometry,
    profiles: &[EdgeProfile],
) -> Result<Vec<ProfilePiece>, ParamError> {
    for profile in profiles {
        match profile.target() {
            ProfileTarget::Cutout { .. } => {
                return Err(ParamError::ProfileTargetUnsupported { target: profile.target() });
            }
            ProfileTarget::Edge { .. } | ProfileTarget::WholeContour => {}
        }
    }
    let nominal = panel.nominal_segments()?;
    let core = geometry.core_region().outer();
    let segments: Vec<Segment> = if core.segments().len() == nominal.len() {
        core.segments().to_vec()
    } else {
        nominal.iter().map(|(segment, _)| *segment).collect()
    };
    let sources: Vec<SegmentSource> = nominal.iter().map(|(_, source)| *source).collect();
    let whole = profiles.iter().copied().find(|profile| profile.target() == ProfileTarget::WholeContour);
    let find_edge = |source: SegmentSource| -> Option<EdgeProfile> {
        profiles.iter().copied().find(|profile| match profile.target() {
            ProfileTarget::Edge { source: EdgeRef::Rect { edge } } => SegmentSource::Edge(edge) == source,
            ProfileTarget::Edge { source: EdgeRef::Ring { segment } } => SegmentSource::Ring(segment) == source,
            _ => false,
        })
    };
    let mut pieces = Vec::new();
    for (index, (segment, source)) in segments.iter().zip(&sources).enumerate() {
        let length = segment.length();
        if !length.is_finite() || length <= 0.0 {
            continue;
        }
        let arc = matches!(segment, Segment::Arc(_));
        let arc_sweep = match segment {
            Segment::Arc(arc) => arc.sweep_angle().abs(),
            Segment::Line(_) => 0.0,
        };
        let own = find_edge(*source);
        let profile = own.or(whole);
        let mut push = |u0: f64, u1: f64, profile: Option<EdgeProfile>| {
            if u1 - u0 <= 1.0e-9 {
                return;
            }
            let steps = if arc {
                let sweep = arc_sweep * (u1 - u0);
                ((sweep / (std::f64::consts::PI / 32.0)).ceil() as usize).clamp(1, 256)
            } else {
                1
            };
            pieces.push(ProfilePiece { base: *segment, base_index: index, u0, u1, steps, profile });
        };
        let Some(profile) = profile else {
            push(0.0, 1.0, None);
            continue;
        };
        if profile.is_partial() {
            let edge_length = Length::from_millimetres_f64(length)
                .ok_or(ParamError::ProfileNotBuildable { target: profile.target() })?;
            let (start, end) = profile
                .span_along(edge_length)
                .map_err(|_| ParamError::ProfileNotBuildable { target: profile.target() })?;
            let u0 = (start.millimetres_f64() / length).clamp(0.0, 1.0);
            let u1 = (end.millimetres_f64() / length).clamp(0.0, 1.0);
            push(0.0, u0, None);
            push(u0, u1, Some(profile));
            push(u1, 1.0, None);
        } else {
            push(0.0, 1.0, Some(profile));
        }
    }
    if pieces.is_empty() {
        return Err(ParamError::Kernel(KernelError::InvalidInput("a profiled panel has no outline".into())));
    }
    Ok(pieces)
}

/// Evaluates the boundary of all pieces at one height, mitring line-line corners and leaving a
/// connector step at a partial-profile split or a tangent arc joint.
fn profile_ring(pieces: &[ProfilePiece], level: ProfileLevel, thickness: f64) -> Result<ProfileRing, ParamError> {
    struct Raw {
        points: Vec<DVec2>,
        offset: Segment,
        d: f64,
    }
    let mut raw: Vec<Raw> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        let d = match piece.profile {
            Some(profile) => profile_inset(profile, level, thickness)?,
            None => 0.0,
        };
        let offset = piece.base.offset(d).map_err(|_| ParamError::ProfileNotBuildable {
            target: piece.profile.map_or(ProfileTarget::WholeContour, EdgeProfile::target),
        })?;
        let count = piece.steps.max(1);
        let mut points = Vec::with_capacity(count.saturating_add(1));
        for step in 0..=count {
            let fraction = step as f64 / count as f64;
            let u = (piece.u0 + (piece.u1 - piece.u0) * fraction).clamp(0.0, 1.0);
            let point = offset.point_at(u).ok_or(ParamError::ProfileNotBuildable {
                target: piece.profile.map_or(ProfileTarget::WholeContour, EdgeProfile::target),
            })?;
            points.push(point);
        }
        raw.push(Raw { points, offset, d });
    }
    let count = raw.len();
    let mut joints: Vec<Option<DVec2>> = vec![None; count];
    for index in 0..count {
        let previous = (index + count - 1) % count;
        let end = raw.get(previous).and_then(|piece| piece.points.last()).copied();
        let start = raw.get(index).and_then(|piece| piece.points.first()).copied();
        let (Some(end), Some(start)) = (end, start) else { continue };
        if pieces.get(previous).is_none_or(|piece| piece.base_index == pieces[index].base_index) {
            continue;
        }
        let (Some(left), Some(right)) = (raw.get(previous), raw.get(index)) else { continue };
        let distance = (end - start).length();
        let joint = if matches!(left.offset, Segment::Line(_)) && matches!(right.offset, Segment::Line(_)) {
            left.offset.intersections_with(right.offset).first().copied().flatten().filter(|point| {
                point.is_finite() && (*point - end).length() <= (thickness.max(1.0) + left.d.max(right.d)) * 8.0
            })
        } else if distance <= 1.0e-5 {
            Some((end + start) * 0.5)
        } else {
            None
        };
        if let Some(point) = joint {
            joints[index] = Some(point);
        }
    }
    let mut pieces_points: Vec<Vec<DVec2>> = Vec::with_capacity(count);
    for (index, piece) in raw.into_iter().enumerate() {
        let mut points = piece.points;
        if let Some(point) = joints[index]
            && let Some(first) = points.first_mut()
        {
            *first = point;
        }
        let next = (index + 1) % count;
        if let Some(point) = joints[next]
            && let Some(last) = points.last_mut()
        {
            *last = point;
        }
        pieces_points.push(points);
    }
    Ok(ProfileRing { z: level.z, pieces: pieces_points, joints })
}

/// The ordered boundary loop of one ring at its height, with consecutive repeats removed.
fn profile_loop(ring: &ProfileRing) -> Vec<DVec2> {
    const EPS: f64 = 1.0e-7;
    let mut points: Vec<DVec2> = Vec::new();
    let count = ring.pieces.len();
    for (index, piece) in ring.pieces.iter().enumerate() {
        for point in piece {
            if points.last().is_none_or(|last| (*last - *point).length() > EPS) {
                points.push(*point);
            }
        }
        if let Some(next) = ring.pieces.get((index + 1) % count).and_then(|piece| piece.first())
            && points.last().is_none_or(|last| (*last - *next).length() > EPS)
        {
            points.push(*next);
        }
    }
    if points.len() > 1
        && let (Some(first), Some(last)) = (points.first().copied(), points.last().copied())
        && (first - last).length() <= EPS
    {
        points.pop();
    }
    points
}

/// Ear-clips one cap of a profiled panel while keeping every boundary vertex.
///
/// The generic triangulator drops a collinear boundary point, which is right for a drawing; a cap
/// owns a side wall that still ends at that point, so the point must stay in a triangle. A ring
/// point on an ear's edge blocks the ear, and every boundary vertex ends up joined.
fn triangulate_profile_loop(points: &[DVec2]) -> Result<Vec<[u32; 3]>, ParamError> {
    const AREA_EPSILON: f64 = 1.0e-9;
    if points.len() < 3 {
        return Err(ParamError::Kernel(KernelError::InvalidInput("a profile cap has too few points".into())));
    }
    let mut doubled = 0.0;
    for index in 0..points.len() {
        let current = points[index];
        let next = points[(index + 1) % points.len()];
        doubled += current.perp_dot(next);
    }
    if doubled.abs() * 0.5 <= AREA_EPSILON {
        return Err(ParamError::Kernel(KernelError::InvalidInput("a profile cap covers no area".into())));
    }
    let orientation = doubled.signum();
    let corner = |a: DVec2, b: DVec2, c: DVec2| -> f64 { (b - a).perp_dot(c - b) * orientation };
    let inside = |a: DVec2, b: DVec2, c: DVec2, p: DVec2| -> bool {
        let ab = (b - a).perp_dot(p - a) * orientation;
        let bc = (c - b).perp_dot(p - b) * orientation;
        let ca = (a - c).perp_dot(p - c) * orientation;
        ab >= -AREA_EPSILON && bc >= -AREA_EPSILON && ca >= -AREA_EPSILON
    };
    let mut ring: Vec<usize> = (0..points.len()).collect();
    let mut triangles = Vec::with_capacity(points.len().saturating_sub(2));
    let limit = points.len().saturating_mul(points.len()).saturating_add(1);
    let mut guard = 0usize;
    while ring.len() > 3 {
        guard += 1;
        if guard > limit {
            return Err(ParamError::Kernel(KernelError::InvalidInput("a profile cap crosses itself".into())));
        }
        let mut clipped = None;
        for position in 0..ring.len() {
            let count = ring.len();
            let (Some(previous), Some(current), Some(next)) = (
                ring.get((position + count - 1) % count).copied(),
                ring.get(position).copied(),
                ring.get((position + 1) % count).copied(),
            ) else {
                continue;
            };
            let (Some(&a), Some(&b), Some(&c)) = (points.get(previous), points.get(current), points.get(next)) else {
                continue;
            };
            if corner(a, b, c) <= AREA_EPSILON {
                continue;
            }
            let blocked = ring.iter().any(|candidate| {
                *candidate != previous
                    && *candidate != current
                    && *candidate != next
                    && points.get(*candidate).is_some_and(|point| inside(a, b, c, *point))
            });
            if !blocked {
                clipped = Some((position, previous, current, next));
                break;
            }
        }
        let Some((position, previous, current, next)) = clipped else {
            return Err(ParamError::Kernel(KernelError::InvalidInput("a profile cap crosses itself".into())));
        };
        triangles.push([previous as u32, current as u32, next as u32]);
        ring.remove(position);
    }
    let (Some(&a), Some(&b), Some(&c)) = (ring.first(), ring.get(1), ring.get(2)) else {
        return Err(ParamError::Kernel(KernelError::InvalidInput("a profile cap crosses itself".into())));
    };
    let (Some(&pa), Some(&pb), Some(&pc)) = (points.get(a), points.get(b), points.get(c)) else {
        return Err(ParamError::Kernel(KernelError::InvalidInput("a profile cap crosses itself".into())));
    };
    if corner(pa, pb, pc).abs() <= AREA_EPSILON {
        return Err(ParamError::Kernel(KernelError::InvalidInput("a profile cap ends ahead of itself".into())));
    }
    triangles.push([a as u32, b as u32, c as u32]);
    Ok(triangles)
}

/// Checks that a panel's end profiles compile into a body, without a kernel or a machining plan.
///
/// Diagnostics call this so a refused profile is reported beside the panel instead of making the
/// panel disappear from the scene (X176, X177).
pub fn validate_profile_body(panel: &Panel, geometry: &PanelGeometry) -> Result<(), ParamError> {
    let profiles = panel.edge_profiles();
    if profiles.is_empty() {
        return Ok(());
    }
    build_profile_body(panel, profiles, geometry).map(|_| ())
}

/// Builds the panel body with sampled roundovers on its profiled main-contour pieces.
///
/// The body is a stacked cross-section mesh: each height offsets every boundary piece by the inset
/// its profile gives at that height, a face-`A` and face-`B` arc is sampled with sixteen chords,
/// adjacent line pieces mitre at their corner, and a horizontal shelf closes an interior band. The
/// nominal outline, size and thickness never move and the arc is in the mesh, not a chord pair.
pub(crate) fn build_profile_body(
    panel: &Panel,
    profiles: &[EdgeProfile],
    geometry: &PanelGeometry,
) -> Result<kernel::MeshBody, ParamError> {
    let thickness_length = geometry.thickness();
    let thickness = thickness_length.millimetres_f64();
    if !thickness.is_finite() || thickness <= 0.0 {
        return Err(ParamError::Kernel(KernelError::InvalidInput(
            "a profiled panel needs a positive thickness".into(),
        )));
    }
    let pieces = profile_pieces(panel, geometry, profiles)?;
    let levels = profile_levels(profiles, thickness);
    let mut rings = Vec::with_capacity(levels.len());
    for level in &levels {
        rings.push(profile_ring(&pieces, *level, thickness)?);
    }
    let mut mesh = MeshBuilder::new();
    let point_at = |p: DVec2, z: f64| -> (DVec2, f64) { (p, z) };
    for pair in rings.windows(2) {
        let (Some(lo), Some(hi)) = (pair.first(), pair.get(1)) else { continue };
        for index in 0..pieces.len() {
            let (Some(low), Some(high)) = (lo.pieces.get(index), hi.pieces.get(index)) else { continue };
            for step in 0..low.len().saturating_sub(1) {
                let (Some(a), Some(b)) = (low.get(step), low.get(step + 1)) else { continue };
                let (Some(c), Some(d)) = (high.get(step + 1), high.get(step)) else { continue };
                mesh.quad(point_at(*a, lo.z), point_at(*b, lo.z), point_at(*c, hi.z), point_at(*d, hi.z))?;
            }
        }
        // A connector closes the step between two pieces whose endpoints did not meet.
        for index in 0..pieces.len() {
            let previous = (index + pieces.len() - 1) % pieces.len();
            let (Some(low_prev), Some(low_cur), Some(high_prev), Some(high_cur)) = (
                lo.pieces.get(previous).and_then(|points| points.last()),
                lo.pieces.get(index).and_then(|points| points.first()),
                hi.pieces.get(previous).and_then(|points| points.last()),
                hi.pieces.get(index).and_then(|points| points.first()),
            ) else {
                continue;
            };
            if lo.joints.get(index).is_some_and(Option::is_some) && hi.joints.get(index).is_some_and(Option::is_some) {
                continue;
            }
            mesh.quad(
                point_at(*low_prev, lo.z),
                point_at(*low_cur, lo.z),
                point_at(*high_cur, hi.z),
                point_at(*high_prev, hi.z),
            )?;
        }
    }
    let caps = [(0usize, false), (rings.len().saturating_sub(1), true)];
    for (ring_index, top) in caps {
        let Some(ring) = rings.get(ring_index) else { continue };
        let loop_points = profile_loop(ring);
        if loop_points.len() < 3 {
            return Err(ParamError::Kernel(KernelError::InvalidInput("a profiled panel has no face".into())));
        }
        let triangles = triangulate_profile_loop(&loop_points)?;
        for [a, b, c] in triangles {
            let (Some(pa), Some(pb), Some(pc)) = (
                loop_points.get(a as usize).copied(),
                loop_points.get(b as usize).copied(),
                loop_points.get(c as usize).copied(),
            ) else {
                continue;
            };
            let (pa, pb, pc) = (point_at(pa, ring.z), point_at(pb, ring.z), point_at(pc, ring.z));
            if top {
                mesh.face(pa, pb, pc)?;
            } else {
                mesh.face(pa, pc, pb)?;
            }
        }
    }
    mesh.split_t_junctions()?;
    for triangle in &mesh.triangles {
        let a = mesh.positions.get(triangle[0] as usize).copied().ok_or_else(|| {
            ParamError::Kernel(KernelError::InvalidInput("profile triangle names a missing vertex".into()))
        })?;
        let b = mesh.positions.get(triangle[1] as usize).copied().ok_or_else(|| {
            ParamError::Kernel(KernelError::InvalidInput("profile triangle names a missing vertex".into()))
        })?;
        let c = mesh.positions.get(triangle[2] as usize).copied().ok_or_else(|| {
            ParamError::Kernel(KernelError::InvalidInput("profile triangle names a missing vertex".into()))
        })?;
        let area = (b - a).cross(c - a).length() * 0.5;
        if !area.is_finite() || area <= 1.0e-9 {
            return Err(ParamError::Kernel(KernelError::InvalidInput(format!(
                "profile triangle is collinear: {a:?} {b:?} {c:?}"
            ))));
        }
    }
    kernel::MeshBody::new(mesh.positions, mesh.triangles).map_err(ParamError::Kernel)
}

pub(crate) fn build_cutout_tool(
    geometry: &PanelGeometry,
    cutout: &Cutout,
    entry: FaceSide,
) -> Result<SolidPlan, ParamError> {
    let thickness = geometry.thickness().millimetres_f64();
    let (z, height) = match cutout.depth() {
        CutoutDepth::Through => (-TOOL_OVERSHOOT_MM, thickness + 2.0 * TOOL_OVERSHOOT_MM),
        CutoutDepth::Blind { depth } => {
            let depth = depth.millimetres_f64();
            match entry {
                FaceSide::A => (thickness - depth, depth + TOOL_OVERSHOOT_MM),
                FaceSide::B => (-TOOL_OVERSHOOT_MM, depth + TOOL_OVERSHOOT_MM),
            }
        }
    };
    // A rectangle tool is placed at its own minimum corner; a contour ring is already in the
    // nominal panel frame, so it extrudes from the frame origin.
    let (profile, origin) = match cutout.shape() {
        CutoutShape::Rectangle(rect) => (
            profile::profile_of_rectangle(rect.width().millimetres_f64(), rect.height().millimetres_f64())?,
            DVec3::new(rect.x().millimetres_f64(), rect.y().millimetres_f64(), z),
        ),
        CutoutShape::Contour(contour) => (profile::profile_of_document_contour(contour)?, DVec3::new(0.0, 0.0, z)),
    };
    extrusion_plan(profile, Frame { origin, ..Frame::WORLD }, height)
}

/// The body of one groove: a slot in the end, running along its edge.
///
/// The tool is a box whose cross-section lies in the edge's own plane — the depth inwards, the width
/// across the thickness, the offset from face B — extruded along the edge. Both the open end and a
/// face the slot touches are overshot by a micrometre, because a tool face exactly on the body's own
/// face is tangent to it and the kernel answers such a cut with nothing (ADR 0107, T10).
pub(crate) fn build_groove_tool(
    panel: &Panel,
    geometry: &PanelGeometry,
    groove: &Groove,
    edge: EdgeRef,
) -> Result<SolidPlan, ParamError> {
    let thickness = geometry.thickness().millimetres_f64();
    let width = groove.width().millimetres_f64();
    let depth = groove.depth().millimetres_f64();
    let offset = groove.offset().millimetres_f64();
    if !(width > 0.0 && depth > 0.0 && offset >= 0.0) || offset + width > thickness {
        return Err(ParamError::GrooveNotBuildable { on: edge });
    }
    let want = match edge {
        EdgeRef::Rect { edge } => SegmentSource::Edge(edge),
        EdgeRef::Ring { segment } => SegmentSource::Ring(segment),
    };
    let segments = panel.nominal_segments()?;
    let Some((segment, _)) = segments.iter().find(|(_, source)| *source == want) else {
        return Err(ParamError::GrooveNotBuildable { on: edge });
    };
    let Segment::Line(line) = *segment else {
        return Err(ParamError::GrooveNotStraight { on: edge });
    };
    let (start, end) = (line.start(), line.end());
    let length = (end - start).length();
    if !length.is_finite() || length <= 0.0 {
        return Err(ParamError::GrooveNotBuildable { on: edge });
    }
    let (span, far_over) = match groove.span() {
        GrooveSpan::Through => (length, TOOL_OVERSHOOT_MM),
        GrooveSpan::Bounded { length: run } => {
            let run = run.millimetres_f64();
            if !run.is_finite() || run <= 0.0 || run > length {
                return Err(ParamError::GrooveNotBuildable { on: edge });
            }
            (run, 0.0)
        }
    };
    let direction = line.direction();
    let inward = line.left_normal();
    let over = TOOL_OVERSHOOT_MM;
    // The profile is (in from the end, across the thickness): `x` runs inwards from the open end and
    // `y` runs up the thickness from the slot's own floor, which the frame origin carries.
    let y0 = if offset <= 0.0 { -over } else { 0.0 };
    let y1 = if offset + width >= thickness { width + over } else { width };
    let profile = Profile::new(
        vec![DVec2::new(-over, y0), DVec2::new(depth, y0), DVec2::new(depth, y1), DVec2::new(-over, y1)],
        Vec::new(),
    )?;
    let origin = DVec3::new(start.x, start.y, offset) - DVec3::new(direction.x, direction.y, 0.0) * over;
    let frame = Frame::from_origin_axes(origin, DVec3::new(inward.x, inward.y, 0.0), DVec3::Z)
        .ok_or(ParamError::GrooveNotBuildable { on: edge })?;
    extrusion_plan(profile, frame, span + over + far_over)
}

/// The band one milling takes out of the panel, as the material the core loses.
///
/// The cutter's axis runs `offset` inside the outline, so it sweeps everything within its radius of
/// that path: the band between the outline inset by `offset - radius` and the one inset by
/// `offset + radius`. The pass is through the panel, so the part that is left is the outline inset by
/// `offset + radius` — cut the whole width of the band, and the outer sliver comes free with it.
///
/// The inset is [`geom::Contour::offset_rounded`], which is what makes a notch come back with the
/// cutter's radius. Two records answer with no cut at all, and the panel's diagnostics name each:
/// a cutter whose axis runs further inside the outline than its own radius, because the band outside
/// it would be a loose ring, and an inset the outline cannot hold.
pub(crate) fn build_milling_cut(
    geometry: &PanelGeometry,
    milling: &Milling,
    radius: Length,
) -> Result<Option<Region>, ParamError> {
    let offset = milling.offset().millimetres_f64();
    let radius = radius.millimetres_f64();
    if !(offset >= 0.0 && radius > 0.0) || offset - radius > 0.0 {
        return Ok(None);
    }
    let core = geometry.core_region();
    let inner = core
        .outer()
        .offset_rounded(offset + radius)
        .map_err(|_| ParamError::MillingNotBuildable { cutter: milling.cutter() })?;
    let inner = Region::new(inner, Vec::new())?;
    let mut bands = geom::subtract_regions(std::slice::from_ref(core), std::slice::from_ref(&inner))?;
    Ok(bands.pop())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use geom::{Arc, DVec2};
    use kernel::{BooleanOp, Measure, TessOptions};
    use kernel_truck::TruckKernel;
    use model::{
        Constructive, Container, Contour, CornerBanding, CornerFeature, CornerFeatureKind, EdgeBanding, EdgeBow,
        EdgeId, Groove, GrooveSpan, Id, ItemId, MachiningAnchor, MachiningParams, Mesh, Milling, PanelNominalSize,
        PanelRect, Placement, Project, RectCorner, RectEdge, RingBanding,
    };
    use testkit::millimetres;
    use units::Length;

    use super::*;
    use crate::NO_CUTTERS;

    #[derive(Default)]
    struct RecordingKernel {
        profile: Option<Profile>,
        profiles: Vec<Profile>,
        frame: Option<Frame>,
        height: Option<f64>,
        fail: bool,
    }

    impl SolidKernel for RecordingKernel {
        fn extrude(&mut self, profile: &Profile, frame: &Frame, height: f64) -> kernel::Result<BodyId> {
            self.profile = Some(profile.clone());
            self.profiles.push(profile.clone());
            self.frame = Some(*frame);
            self.height = Some(height);
            if self.fail {
                return Err(KernelError::Failed("recording kernel was asked to fail".into()));
            }
            Ok(BodyId::from_raw(7))
        }

        fn boolean(&mut self, _op: BooleanOp, target: BodyId, _tool: BodyId) -> kernel::Result<BodyId> {
            Ok(target)
        }

        fn sweep(&mut self, _profile: &Profile, _sweep: &kernel::Sweep) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("recording kernel does not build swept bodies"))
        }

        fn loft(&mut self, _loft: &kernel::Loft) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("recording kernel does not build lofted bodies"))
        }

        fn mesh(&mut self, _body: &kernel::MeshBody) -> kernel::Result<BodyId> {
            Err(KernelError::Unsupported("recording kernel does not build mesh bodies"))
        }
        fn bishop_frames(&self, _path: &[geom::DVec3], _closed: bool) -> kernel::Result<Vec<kernel::BishopFrame>> {
            Err(KernelError::Unsupported("recording kernel does not propagate Bishop frames"))
        }

        fn sweep_surfaces(&self, _profile: &Profile, _sweep: &kernel::Sweep) -> kernel::Result<kernel::SweepSurfaces> {
            Err(KernelError::Unsupported("recording kernel does not build sweep surfaces"))
        }

        fn resample_contour(
            &self,
            _contour: &kernel::LoftContour,
            _samples: usize,
        ) -> kernel::Result<Vec<geom::DVec3>> {
            Err(KernelError::Unsupported("recording kernel does not resample contours"))
        }

        fn align_contour(
            &self,
            _reference: &[geom::DVec3],
            _contour: &mut [geom::DVec3],
            _closed: bool,
        ) -> kernel::Result<()> {
            Err(KernelError::Unsupported("recording kernel does not align contours"))
        }

        fn loft_surfaces(
            &self,
            _sections: &[kernel::LoftContour],
            _options: &kernel::LoftOptions,
        ) -> kernel::Result<kernel::LoftSurfaces> {
            Err(KernelError::Unsupported("recording kernel does not build loft surfaces"))
        }

        fn coons_surface(
            &self,
            _boundary: &kernel::CoonsBoundary,
            _continuity: kernel::LoftContinuity,
        ) -> kernel::Result<kernel::NurbsSurface> {
            Err(KernelError::Unsupported("recording kernel does not build Coons surfaces"))
        }

        fn tessellate(&self, _body: BodyId, _options: &TessOptions) -> kernel::Result<geom::MeshData> {
            Err(KernelError::Unsupported("recording kernel does not implement tessellation"))
        }

        fn measure(&self, _body: BodyId) -> kernel::Result<Measure> {
            Err(KernelError::Unsupported("recording kernel does not implement measurement"))
        }

        fn clear(&mut self) {
            self.profile = None;
            self.profiles.clear();
            self.frame = None;
            self.height = None;
        }
    }

    fn panel_size() -> PanelNominalSize {
        PanelNominalSize::new(millimetres(700), millimetres(500)).expect("valid panel size")
    }

    fn sample_panel() -> Panel {
        Panel::new(Id::new(1).expect("id"), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("valid panel")
    }

    /// The sample panel with one machining record anchored as the caller says.
    fn panel_with(anchor: MachiningAnchor, params: MachiningParams) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        project.add_machining(panel_id, anchor, params).expect("add machining");
        project.panel(panel_id).expect("panel").clone()
    }

    /// The body volume of a panel plan, measured by the truck kernel.
    fn plan_volume(plan: &PanelPlan) -> f64 {
        let mut kernel = TruckKernel::new();
        let body = crate::solid::evaluate(&plan.solid().expect("solid plan"), &mut kernel).expect("body");
        kernel.measure(body).expect("measure").volume
    }

    #[test]
    fn a_milling_cuts_the_part_out_of_the_board_with_the_cutter_s_radius_at_every_corner() {
        // The pass goes through 18 mm of board with a 6 mm bit whose axis runs on the outline, so the
        // part is the outline inset by the bit's radius at every side and corner: no boolean, the core
        // itself is the smaller rectangle.
        let cutter = ItemId::new(1, 202).expect("a cutter");
        let edge = |offset: i64| Milling::new(cutter, millimetres(offset));
        let radius = |id: ItemId| (id == cutter).then(|| millimetres(3));
        let plan = |offset: i64| {
            let panel = panel_with(MachiningAnchor::face(FaceSide::A), MachiningParams::Milling(edge(offset)));
            let geometry = panel.geometry_with_fallbacks().expect("geometry");
            PanelPlan::of_panel(&panel, &geometry, &radius).expect("panel plan")
        };

        let on_the_outline = plan(0);
        assert!(on_the_outline.steps().is_empty(), "a through pass is not a boolean step");
        let expected = (700.0 - 6.0) * (500.0 - 6.0) * 18.0;
        let measured = plan_volume(&on_the_outline);
        assert!((measured - expected).abs() < 1.0, "volume was {measured}, expected {expected}");

        // A 3 mm offset puts the axis on its own radius from the outline, so the band reaches from the
        // edge to 6 mm in and the part is inset by the whole six.
        let expected = (700.0 - 12.0) * (500.0 - 12.0) * 18.0;
        let measured = plan_volume(&plan(3));
        assert!((measured - expected).abs() < 1.0, "volume was {measured}, expected {expected}");
    }

    #[test]
    fn a_milling_that_does_not_reach_the_outline_cuts_nothing() {
        // An axis 6 mm in with a 3 mm bit leaves a 3 mm rim outside the band, which the pass would cut
        // free: the record keeps its numbers, the panel is the plain board, and the diagnostic says so.
        let cutter = ItemId::new(1, 202).expect("a cutter");
        let milling = Milling::new(cutter, millimetres(6));
        let panel = panel_with(MachiningAnchor::face(FaceSide::A), MachiningParams::Milling(milling));
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        let radius = |id: ItemId| (id == cutter).then(|| millimetres(3));
        let plan = PanelPlan::of_panel(&panel, &geometry, &radius).expect("panel plan");
        assert!(plan.steps().is_empty() && plan.core_region() == geometry.core_region());
        assert!((plan_volume(&plan) - 6_300_000.0).abs() < 1.0);
    }

    #[test]
    fn a_groove_cuts_a_slot_in_the_end_and_overshoots_the_open_face() {
        // The 4 mm kerf of a back panel, 8 mm in from the bottom end, along the whole 700 mm edge, on
        // a board whose slot sits 7 mm above face B: the tool is the slot and nothing more.
        let groove = Groove::new(millimetres(4), millimetres(8), millimetres(7), GrooveSpan::Through);
        let edge = EdgeRef::Rect { edge: RectEdge::Bottom.id() };
        let panel = panel_with(MachiningAnchor::edge(edge), MachiningParams::Groove(groove));
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        let plan = PanelPlan::of_panel(&panel, &geometry, NO_CUTTERS).expect("panel plan");
        let expected = 6_300_000.0 - 700.0 * 8.0 * 4.0;
        let measured = plan_volume(&plan);
        assert!((measured - expected).abs() < 1.0, "volume was {measured}, expected {expected}");

        // A bounded run stops where it says: the rest of the end stands.
        let bounded = Groove::new(
            millimetres(4),
            millimetres(8),
            millimetres(7),
            GrooveSpan::Bounded { length: millimetres(100) },
        );
        let panel = panel_with(MachiningAnchor::edge(edge), MachiningParams::Groove(bounded));
        let geometry = panel.geometry_with_fallbacks().expect("geometry");
        let plan = PanelPlan::of_panel(&panel, &geometry, NO_CUTTERS).expect("panel plan");
        let expected = 6_300_000.0 - 100.0 * 8.0 * 4.0;
        let measured = plan_volume(&plan);
        assert!((measured - expected).abs() < 1.0, "volume was {measured}, expected {expected}");
    }

    /// The L-shaped ring shared by the contour-panel tests.
    fn contour_ring() -> Contour {
        Contour::from_polygon(vec![
            [Length::ZERO, Length::ZERO],
            [millimetres(400), Length::ZERO],
            [millimetres(400), millimetres(200)],
            [millimetres(700), millimetres(200)],
            [millimetres(700), millimetres(500)],
            [Length::ZERO, millimetres(500)],
        ])
        .expect("L-shaped ring")
    }

    /// A 700 x 500 panel whose ring is L-shaped, so its bounds differ from its area.
    fn contour_panel() -> Panel {
        Panel::new_contour(Id::new(1).expect("id"), "Ring", contour_ring(), None, millimetres(18), Placement::IDENTITY)
            .expect("valid contour panel")
    }

    fn panel_with_corner(kind: CornerFeatureKind) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let feature = CornerFeature::new(RectCorner::BottomRight.id(), kind).expect("corner feature");
        project.set_corner_feature(panel_id, feature).expect("set corner");
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_radius_and_cutout(cutout: Option<CutoutShape>) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        if let Some(shape) = cutout {
            project.add_cutout(panel_id, shape, CutoutDepth::Through, FaceSide::A).expect("add cutout");
        }
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(RectCorner::BottomRight.id(), CornerFeatureKind::Radius { radius: millimetres(25) })
                    .expect("radius"),
            )
            .expect("set corner");
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_radius_and_band(included: bool) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(RectCorner::BottomRight.id(), CornerFeatureKind::Radius { radius: millimetres(25) })
                    .expect("radius"),
            )
            .expect("set corner");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Right.id(), edge_material(), included, millimetres(2), millimetres(22))
                    .expect("band"),
            )
            .expect("set band");
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_bottom_band_and_chamfer_corner() -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Bottom.id(), edge_material(), false, millimetres(2), millimetres(22))
                    .expect("band"),
            )
            .expect("band the bottom edge");
        let corner = RectCorner::BottomRight.id();
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(
                    corner,
                    CornerFeatureKind::Chamfer { incoming: millimetres(20), outgoing: millimetres(10) },
                )
                .expect("chamfer"),
            )
            .expect("set chamfer");
        project
            .set_corner_banding(
                panel_id,
                CornerBanding::new(corner, edge_material(), true, millimetres(2), millimetres(22))
                    .expect("corner band"),
            )
            .expect("band the chamfer");
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_chamfer_and_end_bands(
        bottom_included: bool,
        right_included: bool,
        chamfer_included: Option<bool>,
    ) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(
                    RectEdge::Bottom.id(),
                    edge_material(),
                    bottom_included,
                    millimetres(2),
                    millimetres(22),
                )
                .expect("bottom band"),
            )
            .expect("band the bottom edge");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(
                    RectEdge::Right.id(),
                    edge_material(),
                    right_included,
                    millimetres(2),
                    millimetres(22),
                )
                .expect("right band"),
            )
            .expect("band the right edge");
        let corner = RectCorner::BottomRight.id();
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(
                    corner,
                    CornerFeatureKind::Chamfer { incoming: millimetres(20), outgoing: millimetres(5) },
                )
                .expect("chamfer"),
            )
            .expect("set chamfer");
        if let Some(included) = chamfer_included {
            project
                .set_corner_banding(
                    panel_id,
                    CornerBanding::new(corner, edge_material(), included, millimetres(2), millimetres(22))
                        .expect("corner band"),
                )
                .expect("band the chamfer");
        }
        project.panel(panel_id).expect("panel").clone()
    }

    fn assert_profile_point(profile: &Profile, x: f64, y: f64) {
        assert!(
            profile.outer.iter().any(|point| (*point - DVec2::new(x, y)).length() < 1.0e-6),
            "expected ({x}, {y}) in {:?}",
            profile.outer
        );
    }

    #[test]
    fn included_end_bands_fill_a_bare_chamfer_join() {
        let panel = panel_with_chamfer_and_end_bands(true, true, None);
        let mut kernel = RecordingKernel::default();
        let parts = build_shaped_bands(&mut kernel, &panel, &geometry(&panel), &EdgeBandProfile::from_spec)
            .expect("shaped bands");
        assert_eq!(parts.len(), 2);
        assert_eq!(kernel.profiles.len(), 2);
        let bottom = &kernel.profiles[0];
        let right = &kernel.profiles[1];
        assert_profile_point(bottom, 680.0, 0.0);
        assert_profile_point(bottom, 688.0, 2.0);
        assert_profile_point(right, 700.0, 5.0);
        assert_profile_point(right, 698.0, 4.5);
    }

    #[test]
    fn non_included_end_bands_are_cut_flush_with_a_bare_chamfer() {
        let panel = panel_with_chamfer_and_end_bands(false, false, None);
        let mut kernel = RecordingKernel::default();
        let parts = build_shaped_bands(&mut kernel, &panel, &geometry(&panel), &EdgeBandProfile::from_spec)
            .expect("shaped bands");
        assert_eq!(parts.len(), 2);
        let bottom = &kernel.profiles[0];
        let right = &kernel.profiles[1];
        assert_profile_point(bottom, 672.0, -2.0);
        assert_profile_point(bottom, 680.0, 0.0);
        assert_profile_point(right, 700.0, 5.0);
        assert_profile_point(right, 702.0, 5.5);
    }

    #[test]
    fn included_bands_meet_a_banded_chamfer_without_gaps_or_overlaps() {
        let panel = panel_with_chamfer_and_end_bands(true, true, Some(true));
        let nominal_volume = panel.nominal_contour().expect("contour").signed_area().expect("area") * 18.0;
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("banded chamfer parts");
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume: f64 =
            parts.bands().iter().map(|part| kernel.measure(part.body()).expect("band measure").volume).sum();
        assert!(
            (body_volume + band_volume - nominal_volume).abs() < nominal_volume * 1.0e-3,
            "body {body_volume} + bands {band_volume} vs nominal {nominal_volume}"
        );
        kernel.clear();
    }

    fn panel_with_chamfer_band(included: bool) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let corner = RectCorner::BottomRight.id();
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(
                    corner,
                    CornerFeatureKind::Chamfer { incoming: millimetres(20), outgoing: millimetres(10) },
                )
                .expect("chamfer"),
            )
            .expect("set corner");
        project
            .set_corner_banding(
                panel_id,
                CornerBanding::new(corner, edge_material(), included, millimetres(2), millimetres(22))
                    .expect("corner band"),
            )
            .expect("set corner band");
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_mixed_bands() -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Bottom.id(), edge_material(), true, millimetres(2), millimetres(22))
                    .expect("bottom band"),
            )
            .expect("band bottom");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Right.id(), edge_material(), false, millimetres(2), millimetres(22))
                    .expect("right band"),
            )
            .expect("band right");
        let corner = RectCorner::BottomLeft.id();
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(
                    corner,
                    CornerFeatureKind::Chamfer { incoming: millimetres(30), outgoing: millimetres(30) },
                )
                .expect("chamfer"),
            )
            .expect("set chamfer");
        project
            .set_corner_banding(
                panel_id,
                CornerBanding::new(corner, edge_material(), true, millimetres(2), millimetres(22))
                    .expect("corner band"),
            )
            .expect("band chamfer");
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_bow(sagitta: Length) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let bow = EdgeBow::new(RectEdge::Bottom.id(), sagitta).expect("bow");
        project.set_edge_bow(panel_id, bow).expect("set bow");
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_bow_and_bands(sagitta: Length, bands: &[(RectEdge, bool, i64)]) -> Panel {
        panel_with_bows_and_bands(&[(RectEdge::Bottom, sagitta)], bands)
    }

    fn panel_with_bows_and_bands(bows: &[(RectEdge, Length)], bands: &[(RectEdge, bool, i64)]) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        for (edge, sagitta) in bows {
            project.set_edge_bow(panel_id, EdgeBow::new(edge.id(), *sagitta).expect("bow")).expect("set bow");
        }
        for (edge, included, thickness) in bands {
            project
                .set_edge_banding(
                    panel_id,
                    EdgeBanding::new(edge.id(), edge_material(), *included, millimetres(*thickness), millimetres(22))
                        .expect("band"),
                )
                .expect("set banding");
        }
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_radius_corner_band(included: bool) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        let corner = RectCorner::BottomRight.id();
        project
            .set_corner_feature(
                panel_id,
                CornerFeature::new(corner, CornerFeatureKind::Radius { radius: millimetres(25) }).expect("radius"),
            )
            .expect("set radius");
        project
            .set_corner_banding(
                panel_id,
                CornerBanding::new(corner, edge_material(), included, millimetres(2), millimetres(22))
                    .expect("corner band"),
            )
            .expect("band the radius");
        project.panel(panel_id).expect("panel").clone()
    }

    fn nominal_arc(panel: &Panel, edge: RectEdge) -> Option<Arc> {
        let path = panel.path_containing_edge(edge.id()).ok().flatten()?;
        match path.contour().segments() {
            [Segment::Arc(arc)] => Some(*arc),
            _ => None,
        }
    }

    fn geometry(panel: &Panel) -> PanelGeometry {
        panel.geometry_with_fallbacks().expect("resolved panel geometry")
    }

    fn cutout_rect(x: i64, y: i64, width: i64, height: i64) -> PanelRect {
        PanelRect::new(millimetres(x), millimetres(y), millimetres(width), millimetres(height))
            .expect("valid cutout rectangle")
    }

    fn panel_with_cutout(shape: CutoutShape, depth: CutoutDepth, entry: FaceSide) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        project.add_cutout(panel_id, shape, depth, entry).expect("add cutout");
        project.panel(panel_id).expect("panel exists").clone()
    }

    fn panel_with_cutouts(cutouts: &[(CutoutShape, CutoutDepth)]) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        for (shape, depth) in cutouts {
            project.add_cutout(panel_id, shape.clone(), *depth, FaceSide::A).expect("add cutout");
        }
        project.panel(panel_id).expect("panel exists").clone()
    }

    fn edge_material() -> ItemId {
        ItemId::new(1, 101).expect("material id")
    }

    fn panel_with_bands(bands: &[(u32, bool)], band_width: Length) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        for (edge, included) in bands {
            let band = EdgeBanding::new(
                EdgeId::new(*edge).expect("edge id"),
                edge_material(),
                *included,
                millimetres(2),
                band_width,
            )
            .expect("banding");
            project.set_edge_banding(panel_id, band).expect("set banding");
        }
        project.panel(panel_id).expect("panel").clone()
    }

    fn panel_with_bands_and_cutout(bands: &[(u32, bool)], shape: CutoutShape) -> Panel {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        for (edge, included) in bands {
            let band = EdgeBanding::new(
                EdgeId::new(*edge).expect("edge id"),
                edge_material(),
                *included,
                millimetres(2),
                millimetres(22),
            )
            .expect("banding");
            project.set_edge_banding(panel_id, band).expect("set banding");
        }
        project.add_cutout(panel_id, shape, CutoutDepth::Through, FaceSide::A).expect("add cutout");
        project.panel(panel_id).expect("panel").clone()
    }

    fn band_volumes(panel: &Panel) -> Vec<f64> {
        band_volumes_with(panel, EdgeBandProfile::from_spec)
    }

    fn band_volumes_with<F>(panel: &Panel, band_profile: F) -> Vec<f64>
    where
        F: Fn(&BandingSpec) -> EdgeBandProfile,
    {
        let mut kernel = TruckKernel::new();
        let parts = build_panel_parts_with(&mut kernel, panel, &geometry(panel), band_profile, NO_CUTTERS)
            .expect("panel parts");
        let volumes =
            parts.bands().iter().map(|part| kernel.measure(part.body()).expect("band measure").volume).collect();
        kernel.clear();
        volumes
    }

    #[test]
    fn included_and_non_included_bands_meet_at_a_sharp_joint() {
        let panel = panel_with_mixed_bands();
        let nominal_volume = panel.nominal_contour().expect("contour").signed_area().expect("area") * 18.0;
        let right_band_volume = 2.0 * 500.0 * 18.0;
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("mixed panel parts");
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume: f64 =
            parts.bands().iter().map(|part| kernel.measure(part.body()).expect("band measure").volume).sum();
        let expected = nominal_volume + right_band_volume;
        assert!(
            (body_volume + band_volume - expected).abs() < expected * 1.0e-3,
            "body {body_volume} + bands {band_volume} vs expected {expected}"
        );
        kernel.clear();
    }

    #[test]
    fn build_panel_samples_the_nominal_contour_for_a_shaped_panel() {
        let mut kernel = RecordingKernel::default();
        let panel = panel_with_corner(CornerFeatureKind::Radius { radius: millimetres(25) });
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("shaped panel body");

        assert_eq!(body, BodyId::from_raw(7));
        let profile = kernel.profile.as_ref().expect("recorded profile");
        assert!(profile.outer.len() > 4);
        assert!(profile.outer.iter().all(|point| *point != DVec2::new(700.0, 0.0)));
        assert!(profile.holes.is_empty());
        assert_eq!(kernel.frame, Some(Frame::WORLD));
        assert_eq!(kernel.height, Some(18.0));
    }

    #[test]
    fn truck_kernel_builds_a_chamfered_panel_with_the_cut_corner_removed() {
        let mut kernel = TruckKernel::new();
        let panel =
            panel_with_corner(CornerFeatureKind::Chamfer { incoming: millimetres(20), outgoing: millimetres(10) });
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("shaped panel body");

        let measure = kernel.measure(body).expect("panel measure");
        let expected = (700.0 * 500.0 - 0.5 * 20.0 * 10.0) * 18.0;
        assert!((measure.volume - expected).abs() < 1.0, "volume was {}, expected {expected}", measure.volume);
    }

    #[test]
    fn build_panel_extrudes_the_contour_ring_not_its_bounds() {
        let panel = contour_panel();
        let mut kernel = TruckKernel::new();
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("ring body");
        let volume = kernel.measure(body).expect("body measure").volume;
        let expected = (700.0 * 500.0 - 300.0 * 200.0) * 18.0;
        assert!((volume - expected).abs() < expected * 1.0e-6, "volume was {volume}, expected {expected}");
        kernel.clear();
    }

    #[test]
    fn a_ring_band_builds_its_strip_and_trims_the_core() {
        let ring = contour_ring();
        let segment = ring.entries().first().expect("segment").id();
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel_contour(project.root().id(), "Ring", &ring, None, millimetres(18), Placement::IDENTITY)
            .expect("contour panel");
        project
            .set_ring_banding(
                panel_id,
                RingBanding::new(segment, ItemId::new(1, 1).expect("material"), true, millimetres(2), millimetres(20))
                    .expect("ring band"),
            )
            .expect("set ring banding");
        let panel = project.panel(panel_id).expect("panel").clone();
        assert_eq!(panel.band_order(), &[SegmentSource::Ring(segment)]);
        let nominal_volume = panel.nominal_contour().expect("contour").signed_area().expect("area") * 18.0;
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("ring panel parts");
        assert_eq!(parts.bands().len(), 1);
        assert_eq!(parts.bands()[0].source(), BandSource::Ring(segment));
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume = kernel.measure(parts.bands()[0].body()).expect("band measure").volume;
        assert!(body_volume < nominal_volume, "the included ring band did not trim the core");
        assert!(
            (body_volume + band_volume - nominal_volume).abs() < nominal_volume * 1.0e-3,
            "body {body_volume} + band {band_volume} vs nominal {nominal_volume}"
        );
        kernel.clear();
    }

    #[test]
    fn an_edge_band_produces_one_strip_on_its_segment() {
        let panel = panel_with_radius_and_band(false);
        assert_eq!(panel.edge_banding().len(), 1);
        let mut kernel = RecordingKernel::default();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("rounded panel parts");
        assert_eq!(parts.bands().len(), 1);
        assert_eq!(parts.bands()[0].source(), BandSource::Edge(RectEdge::Right.id()));
    }

    #[test]
    fn a_later_chamfer_band_reaches_an_earlier_edge_band_outer_face() {
        let panel = panel_with_bottom_band_and_chamfer_corner();
        assert_eq!(
            panel.band_order(),
            &[SegmentSource::Edge(RectEdge::Bottom.id()), SegmentSource::Corner(RectCorner::BottomRight.id())]
        );
        let mut kernel = RecordingKernel::default();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("panel parts");
        assert_eq!(parts.bands().len(), 2);
        let strip = kernel.profile.as_ref().expect("the chamfer strip is the last extrusion");
        let min_y = strip.outer.iter().map(|point| point.y).fold(f64::INFINITY, f64::min);
        assert!(min_y <= -1.99, "the chamfer band must reach the bottom band outer face, min y {min_y}");
    }

    #[test]
    fn included_band_on_a_rounded_path_fills_the_trimmed_core() {
        let panel = panel_with_radius_and_band(true);
        let nominal_area = panel.nominal_contour().expect("contour").signed_area().expect("area");
        let nominal_volume = nominal_area * 18.0;
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("rounded panel parts");
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume: f64 =
            parts.bands().iter().map(|part| kernel.measure(part.body()).expect("band measure").volume).sum();
        assert!(body_volume < nominal_volume, "included band did not trim the core");
        assert!(
            (body_volume + band_volume - nominal_volume).abs() < nominal_volume * 1.0e-3,
            "body {body_volume} + band {band_volume} vs nominal {nominal_volume}"
        );
        kernel.clear();
    }

    #[test]
    fn a_non_included_band_on_a_rounded_path_stays_outside_the_body() {
        let panel = panel_with_radius_and_band(false);
        let nominal_area = panel.nominal_contour().expect("contour").signed_area().expect("area");
        let nominal_volume = nominal_area * 18.0;
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("rounded panel parts");
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume: f64 =
            parts.bands().iter().map(|part| kernel.measure(part.body()).expect("band measure").volume).sum();
        assert!((body_volume - nominal_volume).abs() < nominal_volume * 1.0e-3);
        assert!(band_volume > 0.0);
        kernel.clear();
    }

    #[test]
    fn a_non_included_band_on_a_bowed_edge_is_mitred_against_its_neighbours() {
        let panel = panel_with_bow_and_bands(millimetres(10), &[(RectEdge::Bottom, false, 2)]);
        let mut kernel = RecordingKernel::default();
        let parts = build_shaped_bands(&mut kernel, &panel, &geometry(&panel), &EdgeBandProfile::from_spec)
            .expect("bowed band");
        assert_eq!(parts.len(), 1);
        let profile = kernel.profile.as_ref().expect("band profile");
        let arc = nominal_arc(&panel, RectEdge::Bottom).expect("bottom bow");

        let radius = arc.radius() + 2.0;
        let outer_at = |x: f64| arc.center().y - (radius * radius - (x - arc.center().x) * (x - arc.center().x)).sqrt();
        let start_y = outer_at(0.0);
        let end_y = outer_at(700.0);
        assert!(start_y < -2.0 && start_y > -2.1, "start y {start_y}");
        assert!((start_y - end_y).abs() < 1.0e-9, "a symmetric bow has symmetric mitres: {start_y} vs {end_y}");
        assert_profile_point(profile, 0.0, start_y);
        assert_profile_point(profile, 700.0, end_y);
        assert_profile_point(profile, 0.0, 0.0);
        assert_profile_point(profile, 700.0, 0.0);
    }

    #[test]
    fn an_included_band_reaches_an_earlier_band_outer_face_across_a_bowed_joint() {
        let panel =
            panel_with_bow_and_bands(millimetres(10), &[(RectEdge::Bottom, false, 10), (RectEdge::Left, true, 2)]);
        let mut kernel = RecordingKernel::default();
        let parts = build_shaped_bands(&mut kernel, &panel, &geometry(&panel), &EdgeBandProfile::from_spec)
            .expect("bowed joint bands");
        assert_eq!(parts.len(), 2);
        let left = kernel.profile.as_ref().expect("left band profile");
        let face = nominal_arc(&panel, RectEdge::Bottom).expect("bottom bow");
        let face_radius = face.radius() + 10.0;

        let mut mouth: Vec<DVec2> = left
            .outer
            .iter()
            .copied()
            .filter(|point| point.y < -1.0 && ((*point - face.center()).length() - face_radius).abs() < 1.0e-6)
            .collect();
        mouth.sort_by(|first, second| first.x.total_cmp(&second.x));
        assert_eq!(mouth.len(), 2, "the left band did not reach the bottom band face: {:?}", left.outer);
        assert!((mouth[0].x - 0.0).abs() < 1.0e-6, "outer boundary must stay nominal: {:?}", mouth[0]);
        assert!((mouth[1].x - 2.0).abs() < 1.0e-6, "inner boundary must stay on the core: {:?}", mouth[1]);
        assert!(mouth.iter().all(|point| point.y < -9.9), "the cut is not on the face: {mouth:?}");
    }

    #[test]
    fn a_later_band_trimmed_off_the_earlier_one_keeps_the_total_volume() {
        let bottom_band = panel_with_bow_and_bands(millimetres(10), &[(RectEdge::Bottom, false, 10)]);
        let both_bands =
            panel_with_bow_and_bands(millimetres(10), &[(RectEdge::Bottom, false, 10), (RectEdge::Left, true, 2)]);
        let mut kernel = TruckKernel::new();
        let reference = build_panel_parts_with(
            &mut kernel,
            &bottom_band,
            &geometry(&bottom_band),
            EdgeBandProfile::from_spec,
            NO_CUTTERS,
        )
        .expect("reference parts");
        let reference_volume = kernel.measure(reference.body()).expect("body measure").volume
            + kernel.measure(reference.bands()[0].body()).expect("band measure").volume;

        let parts = build_panel_parts_with(
            &mut kernel,
            &both_bands,
            &geometry(&both_bands),
            EdgeBandProfile::from_spec,
            NO_CUTTERS,
        )
        .expect("both band parts");
        let total = kernel.measure(parts.body()).expect("body measure").volume
            + parts.bands().iter().map(|part| kernel.measure(part.body()).expect("band measure").volume).sum::<f64>();
        assert!(
            (total - reference_volume).abs() < reference_volume * 1.0e-3,
            "total {total} vs reference {reference_volume}: the later band changed the volume"
        );
        kernel.clear();
    }

    #[test]
    fn an_included_band_reaches_an_earlier_band_outer_face_across_an_arc_joint() {
        let panel = panel_with_bows_and_bands(
            &[(RectEdge::Bottom, millimetres(10)), (RectEdge::Left, millimetres(10))],
            &[(RectEdge::Bottom, false, 10), (RectEdge::Left, true, 2)],
        );
        let mut kernel = RecordingKernel::default();
        let parts = build_shaped_bands(&mut kernel, &panel, &geometry(&panel), &EdgeBandProfile::from_spec)
            .expect("arc joint bands");
        assert_eq!(parts.len(), 2);
        let left = kernel.profile.as_ref().expect("left band profile");
        let face = nominal_arc(&panel, RectEdge::Bottom).expect("bottom bow");
        let face_radius = face.radius() + 10.0;

        let on_face: Vec<DVec2> = left
            .outer
            .iter()
            .copied()
            .filter(|point| ((*point - face.center()).length() - face_radius).abs() < 1.0e-6)
            .collect();
        assert_eq!(on_face.len(), 2, "the left band did not reach the bottom band face: {:?}", left.outer);
        assert!(on_face.iter().all(|point| point.y < -1.0), "the cut stayed at the corner: {on_face:?}");
    }

    #[test]
    fn included_bands_around_a_bowed_edge_rebuild_the_nominal_volume() {
        let panel = panel_with_bow_and_bands(
            millimetres(10),
            &[
                (RectEdge::Bottom, true, 2),
                (RectEdge::Right, true, 2),
                (RectEdge::Top, true, 2),
                (RectEdge::Left, true, 2),
            ],
        );
        let nominal_volume = panel.nominal_contour().expect("contour").signed_area().expect("area") * 18.0;
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("bowed panel parts");
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume: f64 =
            parts.bands().iter().map(|part| kernel.measure(part.body()).expect("band measure").volume).sum();
        assert!(
            (body_volume + band_volume - nominal_volume).abs() < nominal_volume * 1.0e-3,
            "body {body_volume} + bands {band_volume} vs nominal {nominal_volume}"
        );
        kernel.clear();
    }

    #[test]
    fn a_radius_corner_band_is_one_arc_strip() {
        let included = panel_with_radius_corner_band(true);
        let radius = 25.0;
        let angle = std::f64::consts::FRAC_PI_2;
        let nominal_volume = included.nominal_contour().expect("contour").signed_area().expect("area") * 18.0;
        let mut kernel = TruckKernel::new();
        let parts = build_panel_parts_with(
            &mut kernel,
            &included,
            &geometry(&included),
            EdgeBandProfile::from_spec,
            NO_CUTTERS,
        )
        .expect("included radius band");
        assert_eq!(parts.bands().len(), 1);
        assert_eq!(parts.bands()[0].source(), BandSource::Corner(RectCorner::BottomRight.id()));
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume = kernel.measure(parts.bands()[0].body()).expect("band measure").volume;
        assert!(
            (body_volume + band_volume - nominal_volume).abs() < nominal_volume * 1.0e-3,
            "body {body_volume} + band {band_volume} vs nominal {nominal_volume}"
        );

        let outside = panel_with_radius_corner_band(false);
        let parts =
            build_panel_parts_with(&mut kernel, &outside, &geometry(&outside), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("non-included radius band");
        let band_volume = kernel.measure(parts.bands()[0].body()).expect("band measure").volume;
        let expected_area = 0.5 * ((radius + 2.0) * (radius + 2.0) - radius * radius) * angle;
        let expected = expected_area * 18.0;
        assert!(
            (band_volume - expected).abs() < expected * 0.02,
            "radius band volume {band_volume}, expected {expected}"
        );
        kernel.clear();
    }

    #[test]
    fn a_non_included_band_that_consumes_a_bow_radius_is_rejected() {
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(
                project.root().id(),
                "Panel",
                PanelNominalSize::new(millimetres(100), millimetres(60)).expect("size"),
                None,
                millimetres(18),
                Placement::IDENTITY,
            )
            .expect("add panel");
        project
            .set_edge_bow(panel_id, EdgeBow::new(RectEdge::Bottom.id(), millimetres(-20)).expect("bow"))
            .expect("set bow");
        project
            .set_edge_banding(
                panel_id,
                EdgeBanding::new(RectEdge::Bottom.id(), edge_material(), false, millimetres(2), millimetres(22))
                    .expect("band"),
            )
            .expect("set banding");
        let panel = project.panel(panel_id).expect("panel").clone();

        let mut kernel = RecordingKernel::default();
        let error = build_shaped_bands(&mut kernel, &panel, &geometry(&panel), &|_| {
            EdgeBandProfile::new(millimetres(80), millimetres(22))
        })
        .expect_err("the outgoing offset consumes the bow radius");
        assert!(
            matches!(error, ParamError::ContourSampling(ContourError::CollapsedRadius)),
            "unexpected error {error:?}"
        );
    }

    #[test]
    fn a_chamfer_corner_band_is_its_own_strip() {
        let panel = panel_with_chamfer_band(true);
        let nominal_area = panel.nominal_contour().expect("contour").signed_area().expect("area");
        let nominal_volume = nominal_area * 18.0;
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("chamfer panel parts");
        assert_eq!(parts.bands().len(), 1);
        assert_eq!(parts.bands()[0].source(), BandSource::Corner(RectCorner::BottomRight.id()));
        let body_volume = kernel.measure(parts.body()).expect("body measure").volume;
        let band_volume = kernel.measure(parts.bands()[0].body()).expect("band measure").volume;
        assert!(body_volume < nominal_volume);
        assert!(
            (body_volume + band_volume - nominal_volume).abs() < nominal_volume * 1.0e-3,
            "body {body_volume} + band {band_volume} vs nominal {nominal_volume}"
        );
        kernel.clear();
    }

    #[test]
    fn outward_bow_extends_the_extruded_profile_outside_the_nominal_frame() {
        let mut kernel = RecordingKernel::default();
        let panel = panel_with_bow(millimetres(10));
        build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("bowed panel body");
        let profile = kernel.profile.as_ref().expect("recorded profile");
        let min_y = profile.outer.iter().map(|point| point.y).fold(f64::INFINITY, f64::min);
        assert!((min_y + 10.0).abs() < 0.1, "min y was {min_y}");
    }

    #[test]
    fn build_panel_maps_dimensions_to_a_world_frame_extrusion() {
        let mut kernel = RecordingKernel::default();
        let panel = sample_panel();
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("panel body");

        assert_eq!(body, BodyId::from_raw(7));
        let profile = kernel.profile.as_ref().expect("recorded profile");
        // The region sampler may start the ring at any vertex; compare it as a closed cycle.
        let mut outer = profile.outer.clone();
        let start = outer.iter().position(|point| *point == DVec2::new(0.0, 0.0)).expect("origin corner");
        outer.rotate_left(start);
        assert_eq!(
            outer,
            vec![DVec2::new(0.0, 0.0), DVec2::new(700.0, 0.0), DVec2::new(700.0, 500.0), DVec2::new(0.0, 500.0),]
        );
        assert!(profile.holes.is_empty());
        assert_eq!(kernel.frame, Some(Frame::WORLD));
        assert_eq!(kernel.height, Some(18.0));
    }

    #[test]
    fn build_panel_places_an_included_bottom_core_inside_the_nominal_frame() {
        let mut kernel = RecordingKernel::default();
        let panel = panel_with_bands(&[(1, true)], millimetres(22));
        let geometry = &geometry(&panel);
        assert_eq!(geometry.core_y(), millimetres(2));

        build_panel(&mut kernel, &panel, geometry, NO_CUTTERS).expect("panel body");

        // The core region is already in panel-local coordinates, so the extrusion frame is the
        // world frame and the profile starts at the moved core origin.
        assert_eq!(kernel.frame, Some(Frame::WORLD));
        let profile = kernel.profile.as_ref().expect("recorded profile");
        let mut outer = profile.outer.clone();
        let start = outer.iter().position(|point| *point == DVec2::new(0.0, 2.0)).expect("core origin corner");
        outer.rotate_left(start);
        assert_eq!(
            outer,
            vec![DVec2::new(0.0, 2.0), DVec2::new(700.0, 2.0), DVec2::new(700.0, 500.0), DVec2::new(0.0, 500.0),]
        );
    }

    #[test]
    fn included_bands_are_translated_with_the_core_origin() {
        let mut kernel = RecordingKernel::default();
        let bottom = panel_with_bands(&[(1, true)], millimetres(22));
        build_panel_parts_with(&mut kernel, &bottom, &geometry(&bottom), EdgeBandProfile::from_spec, NO_CUTTERS)
            .expect("band");
        assert_eq!(kernel.frame, Some(Frame { origin: DVec3::new(0.0, 2.0, 0.0), ..Frame::WORLD }));
        let profile = kernel.profile.as_ref().expect("recorded band profile");
        assert_eq!(
            profile.outer,
            vec![DVec2::new(0.0, -2.0), DVec2::new(700.0, -2.0), DVec2::new(700.0, 0.0), DVec2::new(0.0, 0.0),]
        );

        let mut kernel = RecordingKernel::default();
        let left = panel_with_bands(&[(4, true)], millimetres(22));
        build_panel_parts_with(&mut kernel, &left, &geometry(&left), EdgeBandProfile::from_spec, NO_CUTTERS)
            .expect("band");
        assert_eq!(kernel.frame, Some(Frame { origin: DVec3::new(2.0, 0.0, 0.0), ..Frame::WORLD }));
        let profile = kernel.profile.as_ref().expect("recorded band profile");
        assert_eq!(
            profile.outer,
            vec![DVec2::new(-2.0, 0.0), DVec2::new(0.0, 0.0), DVec2::new(0.0, 500.0), DVec2::new(-2.0, 500.0),]
        );
    }

    #[test]
    fn through_cutout_keeps_its_nominal_position_when_included_bands_move_the_core() {
        let mut kernel = TruckKernel::new();
        let shape = CutoutShape::Rectangle(cutout_rect(10, 10, 10, 10));
        let root = Container::new(Id::new(1).expect("id"), "Root", Placement::IDENTITY, Vec::new());
        let mut project = Project::new(root).expect("valid project");
        let panel_id = project
            .add_panel(project.root().id(), "Panel", panel_size(), None, millimetres(18), Placement::IDENTITY)
            .expect("add panel");
        for edge in [1, 4] {
            let band = EdgeBanding::new(
                EdgeId::new(edge).expect("edge id"),
                edge_material(),
                true,
                millimetres(2),
                millimetres(22),
            )
            .expect("banding");
            project.set_edge_banding(panel_id, band).expect("set banding");
        }
        project.add_cutout(panel_id, shape, CutoutDepth::Through, FaceSide::A).expect("add cutout");
        let panel = project.panel(panel_id).expect("panel").clone();
        let geometry = &geometry(&panel);
        assert_eq!(geometry.core_x(), millimetres(2));
        assert_eq!(geometry.core_y(), millimetres(2));

        let body = build_panel(&mut kernel, &panel, geometry, NO_CUTTERS).expect("panel body");
        let measure = kernel.measure(body).expect("panel measure");
        let expected = 698.0 * 498.0 * 18.0 - 10.0 * 10.0 * 18.0;
        assert!((measure.volume - expected).abs() < 1.0, "volume was {}, expected {expected}", measure.volume);
    }

    #[test]
    fn cutout_tool_stays_at_the_nominal_panel_origin_when_the_core_moves() {
        let panel =
            panel_with_bands_and_cutout(&[(1, true), (4, true)], CutoutShape::Rectangle(cutout_rect(10, 20, 30, 40)));
        let geometry = &geometry(&panel);
        assert_eq!(geometry.core_x(), millimetres(2));
        assert_eq!(geometry.core_y(), millimetres(2));
        let machining = &panel.machining()[0];
        let entry = machining.anchor().as_face().expect("a face anchor");
        let cutout = machining.cutout().expect("a cutout record");

        let plan = build_cutout_tool(geometry, cutout, entry).expect("cutout tool");
        assert!(plan.steps().is_empty(), "a cutout tool is one extrusion");
        let frame = plan.base().extrude().expect("an extrusion").frame();
        assert_eq!(frame.origin.x, 10.0);
        assert_eq!(frame.origin.y, 20.0);
    }

    /// A 100 x 50 ring at `(100, 100)` in nominal panel-local millimetres.
    fn cutout_ring() -> Contour {
        Contour::from_polygon(vec![
            [millimetres(100), millimetres(100)],
            [millimetres(200), millimetres(100)],
            [millimetres(200), millimetres(150)],
            [millimetres(100), millimetres(150)],
        ])
        .expect("cutout ring")
    }

    #[test]
    fn contour_cutout_tool_extrudes_the_sampled_ring_from_the_nominal_origin() {
        let panel = panel_with_cutout(CutoutShape::Contour(cutout_ring()), CutoutDepth::Through, FaceSide::A);
        let geometry = &geometry(&panel);
        let machining = &panel.machining()[0];
        let entry = machining.anchor().as_face().expect("a face anchor");
        let cutout = machining.cutout().expect("a cutout record");

        let plan = build_cutout_tool(geometry, cutout, entry).expect("contour cutout tool");
        assert!(plan.steps().is_empty(), "a cutout tool is one extrusion");
        let extrude = plan.base().extrude().expect("an extrusion");
        assert_eq!(extrude.frame(), Frame { origin: DVec3::new(0.0, 0.0, -TOOL_OVERSHOOT_MM), ..Frame::WORLD });
        assert_eq!(extrude.height(), 18.0 + 2.0 * TOOL_OVERSHOOT_MM);
        let profile = extrude.profile();
        assert!(profile.holes.is_empty());
        assert_eq!(
            profile.outer,
            vec![
                DVec2::new(100.0, 100.0),
                DVec2::new(200.0, 100.0),
                DVec2::new(200.0, 150.0),
                DVec2::new(100.0, 150.0),
            ]
        );
    }

    #[test]
    fn through_contour_cutout_removes_its_volume() {
        let mut kernel = TruckKernel::new();
        let panel = panel_with_cutout(CutoutShape::Contour(cutout_ring()), CutoutDepth::Through, FaceSide::A);
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("panel body");

        let measure = kernel.measure(body).expect("panel measure");
        let expected = 6_300_000.0 - 100.0 * 50.0 * 18.0;
        assert!((measure.volume - expected).abs() < 1.0, "volume was {}, expected {expected}", measure.volume);
    }

    #[test]
    fn build_panel_propagates_kernel_errors() {
        let mut kernel = RecordingKernel { fail: true, ..RecordingKernel::default() };
        let panel = sample_panel();
        let error = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect_err("kernel failure");
        assert!(matches!(error, ParamError::Kernel(KernelError::Failed(_))));
    }

    #[test]
    fn truck_kernel_builds_a_panel_with_the_expected_volume() {
        let mut kernel = TruckKernel::new();
        let panel = sample_panel();
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("panel body");

        let measure = kernel.measure(body).expect("panel measure");
        assert!((measure.volume - 6_300_000.0).abs() < 1.0, "volume was {}", measure.volume);
        assert_eq!(kernel.body_count(), 1);

        kernel.clear();
        assert_eq!(kernel.body_count(), 0);
    }

    #[test]
    fn through_cutout_removes_its_volume() {
        let mut kernel = TruckKernel::new();
        let shape = CutoutShape::Rectangle(cutout_rect(100, 100, 100, 50));
        let panel = panel_with_cutout(shape, CutoutDepth::Through, FaceSide::A);
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("panel body");

        let measure = kernel.measure(body).expect("panel measure");
        let expected = 6_300_000.0 - 100.0 * 50.0 * 18.0;
        assert!((measure.volume - expected).abs() < 1.0, "volume was {}, expected {expected}", measure.volume);
    }

    #[test]
    fn shaped_panel_subtracts_cutouts() {
        let mut kernel = TruckKernel::new();
        let shape = CutoutShape::Rectangle(cutout_rect(100, 100, 100, 50));
        let shaped = panel_with_radius_and_cutout(Some(shape));
        let body = build_panel(&mut kernel, &shaped, &geometry(&shaped), NO_CUTTERS).expect("shaped body with cutout");
        let with_cutout = kernel.measure(body).expect("shaped measure").volume;

        let reference = panel_with_radius_and_cutout(None);
        let reference_body =
            build_panel(&mut kernel, &reference, &geometry(&reference), NO_CUTTERS).expect("shaped reference");
        let without_cutout = kernel.measure(reference_body).expect("reference measure").volume;

        let removed = without_cutout - with_cutout;
        let expected = 100.0 * 50.0 * 18.0;
        assert!((removed - expected).abs() < 1.0, "removed {removed}, expected {expected}");
    }

    #[test]
    fn overlapping_through_cutouts_remove_their_union_volume() {
        let mut kernel = TruckKernel::new();
        let panel = panel_with_cutouts(&[
            (CutoutShape::Rectangle(cutout_rect(100, 100, 100, 50)), CutoutDepth::Through),
            (CutoutShape::Rectangle(cutout_rect(150, 120, 100, 50)), CutoutDepth::Through),
        ]);
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("panel body");

        let measure = kernel.measure(body).expect("panel measure");
        // The rectangles overlap on 50 x 30 mm, so the union removes 8500 mm^2.
        let expected = 6_300_000.0 - 8500.0 * 18.0;
        assert!((measure.volume - expected).abs() < 1.0, "volume was {}, expected {expected}", measure.volume);
    }

    #[test]
    fn a_cutout_across_the_edge_opens_a_notch() {
        let mut kernel = TruckKernel::new();
        let panel =
            panel_with_cutouts(&[(CutoutShape::Rectangle(cutout_rect(650, 10, 100, 50)), CutoutDepth::Through)]);
        let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("panel body");

        let measure = kernel.measure(body).expect("panel measure");
        // The 700 mm core keeps only the 50 mm of the cutout that reaches inside it.
        let expected = 6_300_000.0 - 50.0 * 50.0 * 18.0;
        assert!((measure.volume - expected).abs() < 1.0, "volume was {}, expected {expected}", measure.volume);
    }

    #[test]
    fn blind_cutout_removes_its_volume_from_either_face() {
        for entry in [FaceSide::A, FaceSide::B] {
            let mut kernel = TruckKernel::new();
            let shape = CutoutShape::Rectangle(cutout_rect(100, 100, 100, 50));
            let depth = CutoutDepth::Blind { depth: millimetres(5) };
            let panel = panel_with_cutout(shape, depth, entry);
            let body = build_panel(&mut kernel, &panel, &geometry(&panel), NO_CUTTERS).expect("panel body");

            let measure = kernel.measure(body).expect("panel measure");
            let expected = 6_300_000.0 - 100.0 * 50.0 * 5.0;
            assert!(
                (measure.volume - expected).abs() < 1.0,
                "volume for entry {entry:?} was {}, expected {expected}",
                measure.volume
            );
        }
    }
    #[test]
    fn edge_bands_are_trimmed_across_the_panel_thickness() {
        let wide = panel_with_bands(&[(1, false)], millimetres(22));
        let volumes = band_volumes(&wide);
        assert_eq!(volumes.len(), 1);
        assert!((volumes[0] - 700.0 * 2.0 * 18.0).abs() < 1.0, "wide band volume {}", volumes[0]);

        let narrow = panel_with_bands(&[(1, false)], millimetres(10));
        let volumes = band_volumes(&narrow);
        assert!((volumes[0] - 700.0 * 2.0 * 10.0).abs() < 1.0, "narrow band volume {}", volumes[0]);
    }

    #[test]
    fn edge_bands_use_caller_resolved_profiles() {
        let panel = panel_with_bands(&[(1, false), (2, false)], millimetres(22));
        let volumes = band_volumes_with(&panel, |_| EdgeBandProfile::new(millimetres(4), millimetres(10)));
        let expected = [700.0 * 4.0 * 10.0, (500.0 + 4.0) * 4.0 * 10.0];
        assert_eq!(volumes.len(), expected.len());
        for (index, (volume, expected)) in volumes.iter().zip(expected).enumerate() {
            assert!((volume - expected).abs() < 1.0, "band {index} volume {volume}, expected {expected}");
        }
    }

    #[test]
    fn edge_bands_extend_into_corners_in_application_order() {
        let panel = panel_with_bands(&[(1, false), (2, false), (3, false), (4, false)], millimetres(22));
        let volumes = band_volumes(&panel);
        assert_eq!(volumes.len(), 4);
        let expected = [
            700.0 * 2.0 * 18.0,
            (500.0 + 2.0) * 2.0 * 18.0,
            (700.0 + 2.0) * 2.0 * 18.0,
            (500.0 + 2.0 + 2.0) * 2.0 * 18.0,
        ];
        for (index, (volume, expected)) in volumes.iter().zip(expected).enumerate() {
            assert!((volume - expected).abs() < 1.0, "band {index} volume {volume}, expected {expected}");
        }
    }

    #[test]
    fn a_single_edge_band_does_not_extend_into_an_unbanded_corner() {
        let panel = panel_with_bands(&[(4, false)], millimetres(22));
        let volumes = band_volumes(&panel);
        assert!((volumes[0] - 500.0 * 2.0 * 18.0).abs() < 1.0, "left band volume {}", volumes[0]);
    }

    #[test]
    fn panel_parts_return_no_bands_without_banding() {
        let panel = sample_panel();
        let mut kernel = TruckKernel::new();
        let parts =
            build_panel_parts_with(&mut kernel, &panel, &geometry(&panel), EdgeBandProfile::from_spec, NO_CUTTERS)
                .expect("panel parts");
        assert!(parts.bands().is_empty());
        assert_eq!(kernel.body_count(), 1);
    }

    fn rectangle_contour(width: Length, height: Length, clockwise: bool) -> Contour {
        let mut points =
            vec![[Length::ZERO, Length::ZERO], [width, Length::ZERO], [width, height], [Length::ZERO, height]];
        if clockwise {
            points.reverse();
        }
        Contour::from_polygon(points).expect("contour")
    }

    /// Signed volume of a polygon mesh through the divergence theorem; positive for outward faces.
    fn signed_volume(mesh: &Mesh) -> f64 {
        let point = |index: u32| {
            let position = mesh.positions()[index as usize];
            DVec3::new(position[0].millimetres_f64(), position[1].millimetres_f64(), position[2].millimetres_f64())
        };
        let mut total = 0.0;
        for face in mesh.faces() {
            for corner in 1..face.len().saturating_sub(1) {
                let a = point(face[0]);
                let b = point(face[corner]);
                let c = point(face[corner + 1]);
                total += a.dot(b.cross(c)) / 6.0;
            }
        }
        total
    }

    #[test]
    fn an_extrusion_builds_two_caps_and_one_quad_per_edge() {
        for clockwise in [false, true] {
            let constructive = Constructive::extrude(
                rectangle_contour(millimetres(100), millimetres(50), clockwise).into(),
                millimetres(18),
            )
            .expect("constructive");
            let mesh = build_constructive_mesh(&constructive).expect("mesh");
            assert_eq!(mesh.positions().len(), 8);
            assert_eq!(mesh.faces().len(), 6);
            assert!(mesh.faces().iter().all(|face| face.len() == 4), "no triangles and no n-gon caps");
            assert!(
                (signed_volume(&mesh) - 100.0 * 50.0 * 18.0).abs() < 1.0e-6,
                "the volume is area times height and the faces point outward"
            );
        }
    }

    #[test]
    fn a_contour_with_a_round_corner_extrudes_with_the_disc_area() {
        // A quarter disc of radius 100 mm: the arc sweeps 90 degrees about the origin and two lines
        // close the ring along the axes, so the area is pi r^2 / 4.
        use model::ContourSegment;
        use units::Degrees;

        let arc = ContourSegment::arc(
            [Length::ZERO, Length::ZERO],
            millimetres(100),
            Degrees::ZERO,
            Degrees::from_millidegrees(90_000),
        )
        .expect("quarter arc");
        let contour = Contour::new(vec![
            arc,
            ContourSegment::line([Length::ZERO, millimetres(100)], [Length::ZERO, Length::ZERO]).expect("line"),
            ContourSegment::line([Length::ZERO, Length::ZERO], [millimetres(100), Length::ZERO]).expect("line"),
        ])
        .expect("a quarter disc");
        let constructive = Constructive::extrude(contour.into(), millimetres(10)).expect("constructive");
        let mesh = build_constructive_mesh(&constructive).expect("mesh");
        assert!(mesh.positions().len() > 6, "the arc contributes interior points");
        let expected = std::f64::consts::PI * 100.0 * 100.0 / 4.0 * 10.0;
        assert!(
            (signed_volume(&mesh) - expected).abs() < expected * 1.0e-3,
            "volume was {}, expected about {expected}",
            signed_volume(&mesh)
        );
    }

    #[test]
    fn a_ring_closed_by_a_rounded_arc_end_still_extrudes() {
        // The same ring the drawing tools now accept: a two-line chain closed by a 600 mm arc whose
        // derived end misses the first point by 5 µm. It reaches a contour and a solid (ADR 0072).
        use model::{ContourSegment, Path};
        use units::Degrees;

        let arc = ContourSegment::arc(
            [Length::ZERO, Length::ZERO],
            millimetres(600),
            Degrees::ZERO,
            Degrees::from_millidegrees(60_000),
        )
        .expect("a 60 degree arc of 600 mm");
        let end = arc.end().expect("a derived end");
        let start = [Length::from_micrometres(end[0].micrometres() + 5), end[1]];
        let path = Path::new(
            vec![
                arc,
                ContourSegment::line(start, [Length::ZERO, Length::ZERO]).expect("the chord"),
                ContourSegment::line([Length::ZERO, Length::ZERO], [millimetres(600), Length::ZERO]).expect("the base"),
            ],
            true,
        )
        .expect("the rounded arc end closes the ring");
        let constructive = Constructive::extrude(path, millimetres(10)).expect("constructive");
        let mesh = build_constructive_mesh(&constructive).expect("mesh");
        assert!(mesh.positions().len() > 6, "the arc contributes interior points");
        let expected = std::f64::consts::PI * 600.0 * 600.0 / 6.0 * 10.0;
        assert!(
            (signed_volume(&mesh) - expected).abs() < expected * 1.0e-2,
            "volume was {}, expected about {expected}",
            signed_volume(&mesh)
        );
    }
}
