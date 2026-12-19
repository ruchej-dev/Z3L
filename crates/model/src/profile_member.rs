//! A profile linear member: a section contour swept along a straight or bent guide.
//!
//! This is K3-Mebel's profile (`cargo xtask k3 --page "Профили"`) as document data (ADR 0349): the
//! section is a closed contour in the local `XY` plane, the guide starts at the local origin and
//! runs along `+Z`, and the section may be mirrored, turned and offset before it is swept. A
//! straight guide is one run; a bent guide is two straight runs joined by a quarter-circle arc of
//! a signed radius whose axis stays parallel to local `Y`. Each end carries a trim and an optional
//! cut by width (about local `X`) or by height (about local `Y`).
//!
//! The module is named after the part and not after the workshop: `crate::profile` is
//! [`crate::WorkshopProfile`], the file of standards a shop configures, and that is not a part.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::contour::{MAX_CONTOUR_COORDINATE, Path};
use crate::ids::ItemId;

/// Largest number of points a sampled section may have.
///
/// The sweep builds one ring per station, so a hostile section would multiply a large sample by
/// every arc station and exhaust memory before any geometry is asked for.
pub const MAX_SECTION_POINTS: usize = 2_048;

/// Largest absolute end-cut angle, in millidegrees: at ninety degrees the cut plane lies parallel
/// to the guide and the end is unbounded.
pub const MAX_CUT_MILLIDEGREES: i64 = 89_000;

/// Sampling tolerance of a section contour, in micrometres.
pub const SECTION_TOLERANCE_UM: f64 = 100.0;

/// The shape of the line the section is swept along.
///
/// The local frame is the profile's own system: its origin is the beginning of the guide, the
/// section lies in `XY`, and the first run heads along `+Z`. A straight member is its own kind so
/// the card can offer two visible forms instead of a magic radius of zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProfileGuide {
    /// One straight run from the origin along `+Z`.
    Straight {
        /// Run length, positive.
        length: Length,
    },
    /// K3's bent long member: two straight runs joined by a quarter-circle arc.
    Bent {
        /// First straight run along `+Z`, positive.
        length_x: Length,
        /// Second straight run along the end tangent, zero or positive.
        length_y: Length,
        /// Signed radius of the quarter arc: positive turns toward `+X`, negative toward `-X`.
        radius: Length,
    },
}

impl ProfileGuide {
    /// Creates a straight guide.
    pub fn straight(length: Length) -> Result<Self, MemberError> {
        let guide = Self::Straight { length };
        guide.validate()?;
        Ok(guide)
    }

    /// Creates a bent guide.
    pub fn bent(length_x: Length, length_y: Length, radius: Length) -> Result<Self, MemberError> {
        let guide = Self::Bent { length_x, length_y, radius };
        guide.validate()?;
        Ok(guide)
    }

    /// Whether the guide is a straight run.
    pub const fn is_straight(self) -> bool {
        matches!(self, Self::Straight { .. })
    }

    /// The straight first run's length, or zero for a bent guide's second run alone.
    pub const fn first_run(self) -> Length {
        match self {
            Self::Straight { length } => length,
            Self::Bent { length_x, .. } => length_x,
        }
    }

    /// Total developed length of the guide in millimetres, arc included.
    pub fn developed_mm(self) -> f64 {
        match self {
            Self::Straight { length } => length.millimetres_f64(),
            Self::Bent { length_x, length_y, radius } => {
                length_x.millimetres_f64()
                    + length_y.millimetres_f64()
                    + radius.millimetres_f64().abs() * std::f64::consts::FRAC_PI_2
            }
        }
    }

    /// Total developed length rounded to the document's micrometre, or zero when it overflows.
    pub fn developed_length(self) -> Length {
        Length::from_millimetres_f64(self.developed_mm()).unwrap_or(Length::ZERO)
    }

    /// Refuses a guide whose runs or radius cannot sweep.
    pub fn validate(self) -> Result<(), MemberError> {
        match self {
            Self::Straight { length } => {
                if !length.is_positive() {
                    return Err(MemberError::GuideNotPositive { length });
                }
                if length.micrometres() > MAX_CONTOUR_COORDINATE.micrometres() {
                    return Err(MemberError::GuideTooLong { length, max: MAX_CONTOUR_COORDINATE });
                }
            }
            Self::Bent { length_x, length_y, radius } => {
                if !length_x.is_positive() {
                    return Err(MemberError::GuideNotPositive { length: length_x });
                }
                if length_y.micrometres() < 0 {
                    return Err(MemberError::SecondRunNegative { length: length_y });
                }
                if radius.is_zero() {
                    return Err(MemberError::BendRadiusZero);
                }
                let total = length_x
                    .micrometres()
                    .saturating_add(length_y.micrometres())
                    .saturating_add(radius.micrometres().saturating_abs());
                if total > MAX_CONTOUR_COORDINATE.micrometres() {
                    return Err(MemberError::GuideTooLong {
                        length: Length::from_micrometres(total),
                        max: MAX_CONTOUR_COORDINATE,
                    });
                }
            }
        }
        Ok(())
    }
}

/// Where the section contour stands in the profile's local `XY` plane.
///
/// K3's «Положение образующей»: mirrors in `X` and `Y`, a turn about the origin and an offset. The
/// order is fixed — mirror X, mirror Y, turn counter-clockwise, offset — so one record always
/// means one section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SectionPlacement {
    /// Mirror the section across the local `Y` axis (`x ↦ −x`).
    pub mirror_x: bool,
    /// Mirror the section across the local `X` axis (`y ↦ −y`).
    pub mirror_y: bool,
    /// Turn of the section around the local origin, counter-clockwise seen from `+Z`.
    pub turn: Degrees,
    /// Shift of the section along local `X`.
    pub offset_x: Length,
    /// Shift of the section along local `Y`.
    pub offset_y: Length,
}

impl SectionPlacement {
    /// The placement with no mirror, no turn and no offset.
    pub const IDENTITY: Self =
        Self { mirror_x: false, mirror_y: false, turn: Degrees::ZERO, offset_x: Length::ZERO, offset_y: Length::ZERO };

    /// Refuses a turn or an offset the document cannot hold.
    pub fn validate(self) -> Result<(), MemberError> {
        let turn = self.turn.millidegrees();
        if !(-360_000..=360_000).contains(&turn) {
            return Err(MemberError::TurnOutOfRange { turn: self.turn });
        }
        for offset in [self.offset_x, self.offset_y] {
            if offset.micrometres().abs() > MAX_CONTOUR_COORDINATE.micrometres() {
                return Err(MemberError::OffsetOutOfRange { offset });
            }
        }
        Ok(())
    }
}

/// How one end of the profile is cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EndCut {
    /// The end is the section plane itself, square to the guide.
    #[default]
    None,
    /// The section plane turned around local `X`: K3's cut by width.
    Width {
        /// Signed turn in degrees; a positive angle tilts the face toward `+Y`.
        angle: Degrees,
    },
    /// The section plane turned around local `Y`: K3's cut by height.
    Height {
        /// Signed turn in degrees; a positive angle tilts the face toward `−X`.
        angle: Degrees,
    },
}

impl EndCut {
    /// The cut's angle, or `None` for a square end.
    pub const fn angle(self) -> Option<Degrees> {
        match self {
            Self::None => None,
            Self::Width { angle } | Self::Height { angle } => Some(angle),
        }
    }

    /// Whether the cut is square.
    pub const fn is_none(self) -> bool {
        matches!(self, Self::None)
    }

    /// Refuses an angle at or past a right angle, where the cut plane has no end.
    pub fn validate(self) -> Result<(), MemberError> {
        if let Some(angle) = self.angle()
            && angle.millidegrees().abs() > MAX_CUT_MILLIDEGREES
        {
            return Err(MemberError::CutAngleOutOfRange { angle });
        }
        Ok(())
    }
}

/// How one end of the profile is trimmed and cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EndTreatment {
    /// Shortening (positive) or lengthening (negative) of this end, in the guide's developed
    /// length; the local frame stays at station zero.
    pub trim: Length,
    /// The cut plane at this end.
    pub cut: EndCut,
}

impl EndTreatment {
    /// Refuses a trim outside the document's coordinate range.
    pub fn validate(self) -> Result<(), MemberError> {
        if self.trim.micrometres().abs() > MAX_CONTOUR_COORDINATE.micrometres() {
            return Err(MemberError::TrimOutOfRange { trim: self.trim });
        }
        self.cut.validate()
    }
}

/// The treatment of the profile's two ends, in the guide's own orientation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProfileEnds {
    /// The treatment of the beginning of the guide (the local frame's end).
    pub start: EndTreatment,
    /// The treatment of the far end of the guide.
    pub end: EndTreatment,
}

impl ProfileEnds {
    /// Both ends square and untrimmed.
    pub const NONE: Self = Self {
        start: EndTreatment { trim: Length::ZERO, cut: EndCut::None },
        end: EndTreatment { trim: Length::ZERO, cut: EndCut::None },
    };

    /// Refuses an end treatment that cannot be stored or that leaves no body.
    pub fn validate(self, guide_length_mm: f64) -> Result<(), MemberError> {
        self.start.validate()?;
        self.end.validate()?;
        let body = guide_length_mm - self.start.trim.millimetres_f64() - self.end.trim.millimetres_f64();
        if body <= 1.0e-6 {
            return Err(MemberError::NoDevelopedLength {
                guide: Length::from_millimetres_f64(guide_length_mm).unwrap_or(Length::ZERO),
                trim_start: self.start.trim,
                trim_end: self.end.trim,
            });
        }
        Ok(())
    }
}

/// A profile long member: one closed section contour and the guide it is swept along (N44, ADR 0354).
///
/// The member is Z3L's furniture profile: its section is the contour in its own `XY` plane with a
/// placement, its guide is straight or K3's bent form, its `orientation` is the one fixed angle of
/// the section plane to the guide tangent (`0°` is perpendicular, refused at ±90°) and its ends
/// carry a trim and a cut plane. `param` compiles all of it into one sweep of the shared F1 sweep.
///
/// [ADR 0354]: ../docs/decisions/0354-a-furniture-profile-compiles-onto-the-shared-sweep.md
#[derive(Clone, Debug, PartialEq)]
pub struct ProfileMember {
    section: Path,
    record: Option<ItemId>,
    guide: ProfileGuide,
    placement: SectionPlacement,
    orientation: Degrees,
    ends: ProfileEnds,
}

/// Serialized form of [`ProfileMember`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileMemberWire {
    section: Path,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    record: Option<ItemId>,
    guide: ProfileGuide,
    #[serde(default)]
    placement: SectionPlacement,
    #[serde(default)]
    orientation: Degrees,
    #[serde(default)]
    ends: ProfileEnds,
}

/// Why a profile member does not describe a sweepable body.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum MemberError {
    /// The section ring is open, so it encloses no face to sweep.
    #[error("the profile section must be a closed contour")]
    OpenSection,
    /// The section contour itself is refused by the document.
    #[error("the profile section is not a valid contour: {reason}")]
    SectionInvalid {
        /// The contour's own sentence.
        reason: String,
    },
    /// The section's sampled ring has too few points or no area.
    #[error("the profile section encloses no area")]
    SectionEmpty,
    /// The section samples to more points than the sweep budget holds.
    #[error("the profile section samples to more than {max} points")]
    SectionTooDetailed {
        /// The point budget.
        max: usize,
    },
    /// A guide run is zero or negative.
    #[error("a profile guide length must be positive, got {length}")]
    GuideNotPositive {
        /// The rejected length.
        length: Length,
    },
    /// A bent guide's second run is negative.
    #[error("a bent profile's second run must not be negative, got {length}")]
    SecondRunNegative {
        /// The rejected length.
        length: Length,
    },
    /// A bent guide has a zero radius, which is a straight guide.
    #[error("a bent profile needs a non-zero bend radius; use a straight guide for a straight profile")]
    BendRadiusZero,
    /// The guide runs past the document's coordinate ceiling.
    #[error("the profile guide is {length}, past the {max} limit")]
    GuideTooLong {
        /// The rejected total length.
        length: Length,
        /// The largest coordinate the document holds.
        max: Length,
    },
    /// The section turn leaves the circle.
    #[error("a section turn must be between -360° and 360°, got {turn}")]
    TurnOutOfRange {
        /// The rejected turn.
        turn: Degrees,
    },
    /// A section offset lies outside the document's coordinate range.
    #[error("a section offset of {offset} is outside the supported range")]
    OffsetOutOfRange {
        /// The rejected offset.
        offset: Length,
    },
    /// An end trim lies outside the document's coordinate range.
    #[error("an end trim of {trim} is outside the supported range")]
    TrimOutOfRange {
        /// The rejected trim.
        trim: Length,
    },
    /// The end cut angle reaches a right angle, where the cut plane is unbounded.
    #[error("an end cut angle must be within ±89°, got {angle}")]
    CutAngleOutOfRange {
        /// The rejected angle.
        angle: Degrees,
    },
    /// The section's tangent orientation reaches a right angle, where the section plane contains
    /// the guide tangent and the body has no thickness.
    #[error("a profile's tangent angle must be within ±89°, got {angle}")]
    OrientationOutOfRange {
        /// The rejected angle.
        angle: Degrees,
    },
    /// The guide itself cannot be swept: a refusal of the sweep's own frame rule.
    #[error(transparent)]
    Guide(#[from] geom::sweep::SweepError),
    /// The two trims leave no length for the body.
    #[error("the trims {trim_start} and {trim_end} leave no length of the {guide} guide")]
    NoDevelopedLength {
        /// The guide length before trimming.
        guide: Length,
        /// The start trim.
        trim_start: Length,
        /// The end trim.
        trim_end: Length,
    },
}

impl ProfileMember {
    /// Creates a validated profile member from its inline section.
    pub fn new(
        section: Path,
        record: Option<ItemId>,
        guide: ProfileGuide,
        placement: SectionPlacement,
        ends: ProfileEnds,
    ) -> Result<Self, MemberError> {
        guide.validate()?;
        placement.validate()?;
        validate_section(&section)?;
        ends.validate(guide.developed_mm())?;
        Ok(Self { section, record, guide, placement, orientation: Degrees::ZERO, ends })
    }

    /// The closed section contour in its own `XY` plane, before the section placement.
    pub const fn section(&self) -> &Path {
        &self.section
    }

    /// The catalogue profile record the section came from, when it came from one.
    pub const fn record(&self) -> Option<ItemId> {
        self.record
    }

    /// The guide the section is swept along.
    pub const fn guide(&self) -> ProfileGuide {
        self.guide
    }

    /// Where the section stands in the local `XY` plane.
    pub const fn placement(&self) -> SectionPlacement {
        self.placement
    }

    /// The fixed angle of the section plane to the guide tangent; zero is perpendicular.
    pub const fn orientation(&self) -> Degrees {
        self.orientation
    }

    /// The treatment of the two ends.
    pub const fn ends(&self) -> ProfileEnds {
        self.ends
    }

    /// Total guide length before trims, rounded to the micrometre.
    pub fn guide_length(&self) -> Length {
        self.guide.developed_length()
    }

    /// The body's length after both trims, rounded to the micrometre, or zero when the trims leave
    /// nothing (which construction refuses).
    pub fn developed_length(&self) -> Length {
        let mm =
            self.guide.developed_mm() - self.ends.start.trim.millimetres_f64() - self.ends.end.trim.millimetres_f64();
        Length::from_millimetres_f64(mm).filter(|length| length.is_positive()).unwrap_or(Length::ZERO)
    }

    /// Replaces the guide, validating the trims against the new length.
    pub fn set_guide(&mut self, guide: ProfileGuide) -> Result<(), MemberError> {
        guide.validate()?;
        self.ends.validate(guide.developed_mm())?;
        self.guide = guide;
        Ok(())
    }

    /// Replaces the section placement in the local plane.
    pub fn set_placement(&mut self, placement: SectionPlacement) -> Result<(), MemberError> {
        placement.validate()?;
        self.placement = placement;
        Ok(())
    }

    /// Replaces the fixed angle of the section plane to the guide tangent, refusing ±90° and past.
    pub fn set_orientation(&mut self, orientation: Degrees) -> Result<(), MemberError> {
        if orientation.millidegrees().abs() > MAX_CUT_MILLIDEGREES {
            return Err(MemberError::OrientationOutOfRange { angle: orientation });
        }
        self.orientation = orientation;
        Ok(())
    }

    /// Replaces the treatment of both ends, validating the trims against the guide.
    pub fn set_ends(&mut self, ends: ProfileEnds) -> Result<(), MemberError> {
        ends.validate(self.guide.developed_mm())?;
        self.ends = ends;
        Ok(())
    }

    /// Replaces the section with the contour from a catalogue profile record's rectangle.
    pub fn set_section(&mut self, section: Path, record: Option<ItemId>) -> Result<(), MemberError> {
        validate_section(&section)?;
        self.section = section;
        self.record = record;
        Ok(())
    }
}

impl TryFrom<ProfileMemberWire> for ProfileMember {
    type Error = MemberError;

    fn try_from(wire: ProfileMemberWire) -> Result<Self, Self::Error> {
        let mut member = Self::new(wire.section, wire.record, wire.guide, wire.placement, wire.ends)?;
        member.set_orientation(wire.orientation)?;
        Ok(member)
    }
}

impl Serialize for ProfileMember {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ProfileMemberWire {
            section: self.section.clone(),
            record: self.record,
            guide: self.guide,
            placement: self.placement,
            orientation: self.orientation,
            ends: self.ends,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ProfileMember {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        ProfileMemberWire::deserialize(deserializer)?.try_into().map_err(serde::de::Error::custom)
    }
}

/// Checks that a section is a closed, sweepable contour within the sampling budget.
fn validate_section(section: &Path) -> Result<(), MemberError> {
    if !section.is_closed() {
        return Err(MemberError::OpenSection);
    }
    let contour = section.to_contour().map_err(|error| MemberError::SectionInvalid { reason: error.to_string() })?;
    let points = contour
        .sampled_points(SECTION_TOLERANCE_UM)
        .map_err(|error| MemberError::SectionInvalid { reason: error.to_string() })?;
    if points.len() > MAX_SECTION_POINTS {
        return Err(MemberError::SectionTooDetailed { max: MAX_SECTION_POINTS });
    }
    if points.len() < 3 {
        return Err(MemberError::SectionEmpty);
    }
    // The signed area in square micrometres, summed in 128 bits so a large section cannot wrap.
    let mut twice_area: i128 = 0;
    for (index, point) in points.iter().enumerate() {
        let next = points.get((index + 1) % points.len()).copied().unwrap_or(*point);
        twice_area += i128::from(point[0].micrometres()) * i128::from(next[1].micrometres())
            - i128::from(next[0].micrometres()) * i128::from(point[1].micrometres());
    }
    if twice_area == 0 {
        return Err(MemberError::SectionEmpty);
    }
    Ok(())
}

/// The guide's stations in the geometry layer's millimetre form: a straight run is two stations,
/// the bent guide is the line, the quarter arc through its middle point and the second run.
///
/// One definition of the member's guide: the measured box and the mesh both read it (ADR 0354).
pub fn guide_stations(guide: ProfileGuide) -> Result<Vec<geom::sweep::SweepStation>, MemberError> {
    use geom::DVec3;
    use geom::sweep::{GuideLeg, SweepStation};
    let mm = |value: Length| value.millimetres_f64();
    let point = |x: Length, y: Length, z: Length| DVec3::new(mm(x), mm(y), mm(z));
    let station = |at: DVec3| SweepStation { at, scale: 1.0, twist: 0.0, leg: None };
    let mut stations: Vec<SweepStation> = Vec::new();
    let mut push = |at: DVec3, via: Option<DVec3>| {
        if let Some(last) = stations.last_mut() {
            last.leg = Some(match via {
                Some(via) => GuideLeg::Arc { via },
                None => GuideLeg::Line,
            });
        }
        stations.push(station(at));
    };
    match guide {
        ProfileGuide::Straight { length } => {
            push(point(Length::ZERO, Length::ZERO, Length::ZERO), None);
            push(point(Length::ZERO, Length::ZERO, length), None);
        }
        ProfileGuide::Bent { length_x, length_y, radius } => {
            let magnitude = radius.micrometres().abs();
            let sign: i64 = if radius.micrometres() < 0 { -1 } else { 1 };
            let diagonal = (magnitude as f64 * std::f64::consts::FRAC_1_SQRT_2).round() as i64;
            let signed = Length::from_micrometres(sign.saturating_mul(magnitude));
            let arc_z = Length::from_micrometres(length_x.micrometres().saturating_add(magnitude));
            push(point(Length::ZERO, Length::ZERO, Length::ZERO), None);
            push(point(Length::ZERO, Length::ZERO, length_x), None);
            let middle = point(
                Length::from_micrometres(sign.saturating_mul(magnitude.saturating_sub(diagonal))),
                Length::ZERO,
                Length::from_micrometres(length_x.micrometres().saturating_add(diagonal)),
            );
            push(point(signed, Length::ZERO, arc_z), Some(middle));
            if length_y.is_positive() {
                let end_x = signed.micrometres().saturating_add(sign.saturating_mul(length_y.micrometres()));
                push(point(Length::from_micrometres(end_x), Length::ZERO, arc_z), None);
            }
        }
    }
    Ok(stations)
}

/// The placed section points in millimetres, after mirroring, turning and the section offset.
///
/// The one definition of the section placement: `param` builds its profile from this list and the
/// measured box reads the same points (ADR 0354).
pub fn placed_section_mm(member: &ProfileMember) -> Result<Vec<(f64, f64)>, MemberError> {
    let contour =
        member.section().to_contour().map_err(|error| MemberError::SectionInvalid { reason: error.to_string() })?;
    let points = contour
        .sampled_points(SECTION_TOLERANCE_UM)
        .map_err(|error| MemberError::SectionInvalid { reason: error.to_string() })?;
    let placement = member.placement();
    let turn = placement.turn.radians_f64();
    let (sin, cos) = turn.sin_cos();
    let mut out = Vec::with_capacity(points.len());
    for point in points {
        let mut x = point[0].millimetres_f64();
        let mut y = point[1].millimetres_f64();
        if placement.mirror_x {
            x = -x;
        }
        if placement.mirror_y {
            y = -y;
        }
        let rotated = (x * cos - y * sin, x * sin + y * cos);
        out.push((rotated.0 + placement.offset_x.millimetres_f64(), rotated.1 + placement.offset_y.millimetres_f64()));
    }
    Ok(out)
}

/// The sweep frames of the member's trimmed guide in geometry millimetres, with each end's cut
/// plane applied to its own frame.
///
/// This is the one description of the member as a sweep: the measured box and `param`'s mesh
/// builder both read it, and an end cut shears the end frame's `x` or `y` along its normal so the
/// cap plane tilts by the cut angle (ADR 0354).
pub fn member_frames(member: &ProfileMember) -> Result<Vec<geom::sweep::SweepFrame>, MemberError> {
    let total = member.guide().developed_mm();
    let start = member.ends().start.trim.millimetres_f64();
    let end = total - member.ends().end.trim.millimetres_f64();
    let stations = guide_stations(member.guide())?;
    let mut frames = geom::sweep::sweep_frames(
        &stations,
        member.orientation().radians_f64(),
        Some((start, end)),
        geom::sweep::SweepEnds::default(),
    )?;
    if let Some(first) = frames.first_mut() {
        apply_end_cut(first, member.ends().start.cut);
    }
    if let Some(last) = frames.last_mut() {
        apply_end_cut(last, member.ends().end.cut);
    }
    Ok(frames)
}

/// Tilts one end frame's section plane by the cut angle.
fn apply_end_cut(frame: &mut geom::sweep::SweepFrame, cut: EndCut) {
    let normal = frame.x.cross(frame.y);
    match cut {
        EndCut::None => {}
        EndCut::Width { angle } => frame.y += normal * angle.radians_f64().tan(),
        EndCut::Height { angle } => frame.x -= normal * angle.radians_f64().tan(),
    }
}

impl ProfileMember {
    /// The measured local box of the swept body, in millimetres, or `None` when the section or the
    /// guide cannot be sampled.
    pub(crate) fn bounds_mm(&self) -> Option<(geom::DVec3, geom::DVec3)> {
        let section = placed_section_mm(self).ok()?;
        let frames = member_frames(self).ok()?;
        let mut min = geom::DVec3::splat(f64::INFINITY);
        let mut max = geom::DVec3::splat(f64::NEG_INFINITY);
        for frame in &frames {
            for &(u, v) in &section {
                let point = frame.section_point(u, v);
                min = min.min(point);
                max = max.max(point);
            }
        }
        (min.is_finite() && max.is_finite()).then_some((min, max))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn millimetres(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn rectangle(width: i64, height: i64) -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [millimetres(width), millimetres(height)]).expect("rectangle")
    }

    fn section() -> Path {
        rectangle(40, 20)
    }

    #[test]
    fn a_straight_member_reports_its_guide_and_developed_length() {
        let member = ProfileMember::new(
            section(),
            None,
            ProfileGuide::straight(millimetres(600)).expect("guide"),
            SectionPlacement::IDENTITY,
            ProfileEnds::NONE,
        )
        .expect("member");
        assert_eq!(member.guide_length(), millimetres(600));
        assert_eq!(member.developed_length(), millimetres(600));
        assert!(member.guide().is_straight());
        assert_eq!(member.record(), None);
    }

    #[test]
    fn a_bent_member_adds_its_quarter_arc_to_the_developed_length() {
        let member = ProfileMember::new(
            section(),
            None,
            ProfileGuide::bent(millimetres(200), millimetres(100), millimetres(50)).expect("guide"),
            SectionPlacement::IDENTITY,
            ProfileEnds::NONE,
        )
        .expect("member");
        let expected = 200.0 + 100.0 + 50.0 * std::f64::consts::FRAC_PI_2;
        assert!((member.guide().developed_mm() - expected).abs() < 1e-9);
        // The signed radius is preserved, not folded to a magnitude.
        match member.guide() {
            ProfileGuide::Bent { radius, .. } => assert_eq!(radius, millimetres(50)),
            ProfileGuide::Straight { .. } => panic!("a bent guide stays bent"),
        }
    }

    #[test]
    fn a_trim_shortens_the_body_while_the_frame_stays_at_station_zero() {
        let guide = ProfileGuide::straight(millimetres(600)).expect("guide");
        let ends = ProfileEnds {
            start: EndTreatment { trim: millimetres(50), cut: EndCut::None },
            end: EndTreatment { trim: millimetres(25), cut: EndCut::None },
        };
        let member = ProfileMember::new(section(), None, guide, SectionPlacement::IDENTITY, ends).expect("member");
        assert_eq!(member.developed_length(), millimetres(525));
        assert_eq!(member.guide_length(), millimetres(600), "the guide length is untouched");
        // Negative trim lengthens the body past the guide's ends.
        let ends = ProfileEnds {
            start: EndTreatment { trim: millimetres(-50), cut: EndCut::None },
            end: EndTreatment { trim: Length::ZERO, cut: EndCut::None },
        };
        let longer = ProfileMember::new(section(), None, guide, SectionPlacement::IDENTITY, ends).expect("member");
        assert_eq!(longer.developed_length(), millimetres(650));
    }

    #[test]
    fn a_section_that_cannot_sweep_is_a_named_refusal() {
        let open = Path::polyline(vec![[Length::ZERO, Length::ZERO], [millimetres(10), Length::ZERO]], false)
            .expect("open path");
        let error = ProfileMember::new(
            open,
            None,
            ProfileGuide::straight(millimetres(100)).expect("guide"),
            SectionPlacement::IDENTITY,
            ProfileEnds::NONE,
        )
        .expect_err("an open section cannot sweep");
        assert!(matches!(error, MemberError::OpenSection), "{error}");

        let degenerate = Path::polyline(
            vec![[Length::ZERO, Length::ZERO], [millimetres(10), Length::ZERO], [millimetres(20), Length::ZERO]],
            true,
        )
        .expect("collinear ring");
        let error = ProfileMember::new(
            degenerate,
            None,
            ProfileGuide::straight(millimetres(100)).expect("guide"),
            SectionPlacement::IDENTITY,
            ProfileEnds::NONE,
        )
        .expect_err("a collinear section encloses no area");
        assert!(matches!(error, MemberError::SectionEmpty | MemberError::SectionInvalid { .. }), "{error}");
    }

    #[test]
    fn an_impossible_guide_or_trim_is_a_named_refusal() {
        assert!(matches!(ProfileGuide::straight(Length::ZERO), Err(MemberError::GuideNotPositive { .. })));
        assert!(matches!(
            ProfileGuide::bent(millimetres(100), Length::ZERO, Length::ZERO),
            Err(MemberError::BendRadiusZero)
        ));
        assert!(matches!(
            ProfileGuide::bent(millimetres(100), millimetres(-1), millimetres(10)),
            Err(MemberError::SecondRunNegative { .. })
        ));
        let guide = ProfileGuide::straight(millimetres(100)).expect("guide");
        let too_much = ProfileEnds {
            start: EndTreatment { trim: millimetres(80), cut: EndCut::None },
            end: EndTreatment { trim: millimetres(30), cut: EndCut::None },
        };
        let error = ProfileMember::new(section(), None, guide, SectionPlacement::IDENTITY, too_much)
            .expect_err("the trims leave nothing");
        assert!(matches!(error, MemberError::NoDevelopedLength { .. }), "{error}");
        let steep = EndCut::Width { angle: Degrees::from_millidegrees(90_000) };
        assert!(matches!(steep.validate(), Err(MemberError::CutAngleOutOfRange { .. })));
    }

    #[test]
    fn a_profile_member_round_trips_in_the_scene_wire() {
        let member = ProfileMember::new(
            section(),
            None,
            ProfileGuide::bent(millimetres(300), millimetres(120), Length::from_micrometres(-40_000)).expect("guide"),
            SectionPlacement {
                mirror_x: true,
                mirror_y: false,
                turn: Degrees::from_millidegrees(90_000),
                offset_x: millimetres(5),
                offset_y: millimetres(-3),
            },
            ProfileEnds {
                start: EndTreatment {
                    trim: millimetres(10),
                    cut: EndCut::Width { angle: Degrees::from_millidegrees(45_000) },
                },
                end: EndTreatment {
                    trim: Length::ZERO,
                    cut: EndCut::Height { angle: Degrees::from_millidegrees(-30_000) },
                },
            },
        )
        .expect("member");
        let text = serde_json::to_string(&member).expect("serialize");
        assert!(text.contains("\"guide\""), "{text}");
        assert!(text.contains("\"kind\":\"bent\""), "{text}");
        let decoded: ProfileMember = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, member);
    }
}
