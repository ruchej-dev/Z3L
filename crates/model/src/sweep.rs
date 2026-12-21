//! A swept body: a closed section carried along an ordered 3D guide (F1, ADR 0353).
//!
//! The section is the constructive body's own closed `Path` in its local `XY` plane. A [`Sweep`]
//! stores the guide as an ordered list of stations, each a point in the local frame with the
//! section's scale and twist there and an optional `via` point that turns the leg into a circular
//! arc; one fixed angle from the perpendicular section plane to the guide tangent; and how each
//! end closes. The frame rule that carries the section along the guide without flipping is
//! `geom::sweep::sweep_frames`, the one definition the measured box, the mesh and the kernel read.
//!
//! Changes when: the sweep's stored data, its validation or the coordinate ceiling changes.

use geom::DVec2;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use units::{Degrees, Length};

use crate::contour::{MAX_CONTOUR_COORDINATE, Path};

/// Smallest number of guide stations a sweep may carry.
pub const MIN_SWEEP_STATIONS: usize = 2;

/// Largest number of guide stations a sweep may carry.
pub const MAX_SWEEP_STATIONS: usize = 16;

/// Scale of a section as drawn (1:1), in permille.
pub const DEFAULT_SWEEP_SCALE: u32 = 1_000;

/// Smallest accepted station scale, in permille.
pub const MIN_SWEEP_SCALE: u32 = 1;

/// Largest accepted station scale, in permille (ten times the drawn section).
pub const MAX_SWEEP_SCALE: u32 = 10_000;

/// Largest accepted absolute tangent angle, in millidegrees: at ninety degrees the section plane
/// contains the guide tangent and the body has no thickness.
pub const MAX_SWEEP_TANGENT_MILLIDEGREES: i64 = 89_000;

/// Largest twist magnitude a station may carry, in millidegrees.
pub const MAX_SWEEP_TWIST_MILLIDEGREES: i64 = 360_000;

/// Largest number of triangles the swept shell may hold.
///
/// The geometry kernel builds its solid from the swept shell, and one mesh body holds at most
/// 16 384 triangles, so a sweep that would exceed that is refused when its guide or section is
/// stored rather than failing to become a boolean operand later.
pub const MAX_SWEEP_TRIANGLES: usize = 16_384;

/// Chord tolerance of the sampled section contour, in micrometres.
pub const SWEEP_SECTION_TOLERANCE_UM: f64 = 100.0;

/// One station of a sweep guide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SweepStation {
    /// The station's point in the object's local frame, in micrometres.
    pub at: [Length; 3],
    /// The point the circular arc from the previous station passes through; a straight run when
    /// absent. Refused on the first station.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<[Length; 3]>,
    /// Scale of the section at this station in permille of the section as drawn (1000 is 1:1).
    #[serde(default = "default_scale")]
    pub scale: u32,
    /// Twist of the section about the guide tangent at this station.
    #[serde(default)]
    pub twist: Degrees,
}

/// The scale a station carries when none is named: the section as drawn.
const fn default_scale() -> u32 {
    DEFAULT_SWEEP_SCALE
}

impl SweepStation {
    /// A station at `at` with a straight leg arriving, the section as drawn and no twist.
    pub const fn at(at: [Length; 3]) -> Self {
        Self { at, via: None, scale: DEFAULT_SWEEP_SCALE, twist: Degrees::ZERO }
    }
}

/// How one end of a sweep closes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SweepEnd {
    /// The section is capped with its own face at the station.
    #[default]
    Cap,
    /// The section closes to the station's point: a flame tip or a spike, with no cap face.
    Collapse,
}

/// How the two ends of a sweep close.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SweepEnds {
    /// The treatment of the guide's first station.
    #[serde(default)]
    pub start: SweepEnd,
    /// The treatment of the guide's last station.
    #[serde(default)]
    pub end: SweepEnd,
}

impl SweepEnds {
    /// Both ends capped.
    pub const NONE: Self = Self { start: SweepEnd::Cap, end: SweepEnd::Cap };
}

/// A swept body's feature: the guide the section travels, its orientation to the tangent and how
/// its ends close.
#[derive(Clone, Debug, PartialEq)]
pub struct Sweep {
    stations: Vec<SweepStation>,
    orientation: Degrees,
    ends: SweepEnds,
}

/// Serialized form of [`Sweep`]; validation happens in its `TryFrom` implementation.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SweepWire {
    stations: Vec<SweepStation>,
    #[serde(default)]
    orientation: Degrees,
    #[serde(default)]
    ends: SweepEnds,
}

/// Why a sweep does not describe a body that can be swept.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SweepError {
    /// The guide holds fewer or more stations than a sweep accepts.
    #[error("a sweep guide needs between {min} and {max} stations, got {count}")]
    StationCount {
        /// The supplied station count.
        count: usize,
        /// The smallest accepted count.
        min: usize,
        /// The largest accepted count.
        max: usize,
    },
    /// A station point lies outside the document's coordinate range.
    #[error("sweep station {index} lies outside the supported coordinate range")]
    CoordinateOutOfRange {
        /// Position of the rejected station.
        index: usize,
    },
    /// The first station names an arc via point it cannot have.
    #[error("the first sweep station has no previous point to arrive from, so it cannot name an arc via")]
    ViaOnFirstStation,
    /// A station's scale is outside the accepted permille range.
    #[error("sweep station {index} needs a scale between {min} and {max} permille, got {scale}")]
    ScaleOutOfRange {
        /// Position of the rejected station.
        index: usize,
        /// The rejected scale.
        scale: u32,
        /// The smallest accepted scale.
        min: u32,
        /// The largest accepted scale.
        max: u32,
    },
    /// A station's twist is outside the accepted range.
    #[error("sweep station {index} twists by {twist}, past ±360°")]
    TwistOutOfRange {
        /// Position of the rejected station.
        index: usize,
        /// The rejected twist.
        twist: Degrees,
    },
    /// The station index is outside the guide.
    #[error("sweep station {index} is outside a guide of {count} stations")]
    StationIndex {
        /// The rejected index.
        index: usize,
        /// The number of stations the guide holds.
        count: usize,
    },
    /// The tangent orientation reaches a right angle.
    #[error("the sweep tangent angle must stay below 90°, got {angle}")]
    TangentAngleOutOfRange {
        /// The rejected angle.
        angle: Degrees,
    },
    /// The guide itself cannot be swept.
    #[error(transparent)]
    Guide(#[from] geom::sweep::SweepError),
    /// The section's outline is not a closed ring the document accepts.
    #[error("the sweep section is not a valid contour: {0}")]
    SectionInvalid(String),
    /// The section encloses no area or has too few points.
    #[error("the sweep section encloses no area")]
    SectionEmpty,
    /// The section's ring crosses itself.
    #[error("the sweep section's ring crosses itself")]
    SectionSelfCrossing,
    /// The section carries an outline hole a swept shell cannot hold.
    #[error("a swept section carries no hole")]
    SectionHole,
    /// The guide, the section and the arc sampling together need more triangles than a swept
    /// shell may hold.
    #[error(
        "the sweep needs {triangles} triangles, more than the {max} a swept body holds; use fewer stations or a coarser section"
    )]
    TooDetailed {
        /// The triangles the swept shell would hold.
        triangles: usize,
        /// The largest accepted count.
        max: usize,
    },
}

impl Sweep {
    /// Validates the guide, the tangent orientation and the two ends and stores them.
    pub fn new(stations: Vec<SweepStation>, orientation: Degrees, ends: SweepEnds) -> Result<Self, SweepError> {
        let sweep = Self { stations, orientation, ends };
        sweep.validate_guide()?;
        Ok(sweep)
    }

    /// The ordered guide stations, at least two.
    pub fn stations(&self) -> &[SweepStation] {
        &self.stations
    }

    /// The fixed angle of the section plane to the guide tangent; zero is perpendicular.
    pub const fn orientation(&self) -> Degrees {
        self.orientation
    }

    /// How the two ends close.
    pub const fn ends(&self) -> SweepEnds {
        self.ends
    }

    /// Replaces the guide stations and validates the new guide.
    pub fn set_stations(&mut self, stations: Vec<SweepStation>) -> Result<(), SweepError> {
        let next = Self { stations, ..self.clone() };
        next.validate_guide()?;
        self.stations = next.stations;
        Ok(())
    }

    /// Replaces one station's section scale, in permille.
    pub fn set_station_scale(&mut self, index: usize, scale: u32) -> Result<(), SweepError> {
        let count = self.stations.len();
        let station = self.stations.get_mut(index).ok_or(SweepError::StationIndex { index, count })?;
        let previous = station.scale;
        station.scale = scale;
        if let Err(error) = self.validate_guide() {
            if let Some(station) = self.stations.get_mut(index) {
                station.scale = previous;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Replaces one station's section twist about the guide tangent.
    pub fn set_station_twist(&mut self, index: usize, twist: Degrees) -> Result<(), SweepError> {
        let count = self.stations.len();
        let station = self.stations.get_mut(index).ok_or(SweepError::StationIndex { index, count })?;
        let previous = station.twist;
        station.twist = twist;
        if let Err(error) = self.validate_guide() {
            if let Some(station) = self.stations.get_mut(index) {
                station.twist = previous;
            }
            return Err(error);
        }
        Ok(())
    }

    /// Replaces the fixed angle of the section plane to the guide tangent.
    pub fn set_orientation(&mut self, orientation: Degrees) -> Result<(), SweepError> {
        let previous = self.orientation;
        self.orientation = orientation;
        if let Err(error) = self.validate_guide() {
            self.orientation = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Replaces the treatment of the two ends.
    pub fn set_ends(&mut self, ends: SweepEnds) -> Result<(), SweepError> {
        self.ends = ends;
        Ok(())
    }

    /// Checks the station count, the coordinate range, the scales, the twists, the tangent angle
    /// and the guide's own sampling.
    fn validate_guide(&self) -> Result<(), SweepError> {
        let count = self.stations.len();
        if !(MIN_SWEEP_STATIONS..=MAX_SWEEP_STATIONS).contains(&count) {
            return Err(SweepError::StationCount { count, min: MIN_SWEEP_STATIONS, max: MAX_SWEEP_STATIONS });
        }
        for (index, station) in self.stations.iter().enumerate() {
            if index == 0 && station.via.is_some() {
                return Err(SweepError::ViaOnFirstStation);
            }
            let outside = |point: &[Length; 3]| {
                point
                    .iter()
                    .any(|value| value.micrometres().unsigned_abs() > MAX_CONTOUR_COORDINATE.micrometres() as u64)
            };
            if outside(&station.at) || station.via.as_ref().is_some_and(outside) {
                return Err(SweepError::CoordinateOutOfRange { index });
            }
            if !(MIN_SWEEP_SCALE..=MAX_SWEEP_SCALE).contains(&station.scale) {
                return Err(SweepError::ScaleOutOfRange {
                    index,
                    scale: station.scale,
                    min: MIN_SWEEP_SCALE,
                    max: MAX_SWEEP_SCALE,
                });
            }
            if station.twist.millidegrees().abs() > MAX_SWEEP_TWIST_MILLIDEGREES {
                return Err(SweepError::TwistOutOfRange { index, twist: station.twist });
            }
        }
        if self.orientation.millidegrees().abs() > MAX_SWEEP_TANGENT_MILLIDEGREES {
            return Err(SweepError::TangentAngleOutOfRange { angle: self.orientation });
        }
        // The frame rule itself refuses a zero-length leg, a degenerate arc, a reversal and a
        // self-crossing guide; running it here keeps a stored sweep sweepable.
        geom::sweep::sweep_frames(&self.geom_stations(), self.orientation.radians_f64(), None, self.geom_ends())?;
        Ok(())
    }

    /// The stations in the geometry layer's millimetre form, with each station's leg built from
    /// the next station's `via` point.
    pub fn geom_stations(&self) -> Vec<geom::sweep::SweepStation> {
        let count = self.stations.len();
        self.stations
            .iter()
            .enumerate()
            .map(|(index, station)| {
                let leg = if index + 1 < count {
                    Some(match self.stations.get(index + 1).and_then(|next| next.via) {
                        Some(via) => geom::sweep::GuideLeg::Arc { via: point_mm(via) },
                        None => geom::sweep::GuideLeg::Line,
                    })
                } else {
                    None
                };
                geom::sweep::SweepStation {
                    at: point_mm(station.at),
                    scale: station.scale as f64 / 1000.0,
                    twist: station.twist.radians_f64(),
                    leg,
                }
            })
            .collect()
    }

    /// The ends in the geometry layer's form.
    pub fn geom_ends(&self) -> geom::sweep::SweepEnds {
        geom::sweep::SweepEnds {
            start: match self.ends.start {
                SweepEnd::Cap => geom::sweep::SweepEnd::Cap,
                SweepEnd::Collapse => geom::sweep::SweepEnd::Collapse,
            },
            end: match self.ends.end {
                SweepEnd::Cap => geom::sweep::SweepEnd::Cap,
                SweepEnd::Collapse => geom::sweep::SweepEnd::Collapse,
            },
        }
    }

    /// Checks that a section contour can be swept along this guide.
    ///
    /// The section must be closed, enclose a non-zero area, not cross itself, carry no holes and
    /// leave a shell inside the sweep's triangle budget together with the guide's arc sampling.
    pub(crate) fn validate_section(&self, section: &Path, holes: &[Path]) -> Result<(), SweepError> {
        if !holes.is_empty() {
            return Err(SweepError::SectionHole);
        }
        let points = sampled_section(section)?;
        let ring: Vec<DVec2> = points.iter().map(|point| DVec2::new(point[0], point[1])).collect();
        if ring.len() < 3 || signed_area(&ring).abs() <= 1.0e-6 {
            return Err(SweepError::SectionEmpty);
        }
        if ring_crosses_itself(&ring) {
            return Err(SweepError::SectionSelfCrossing);
        }
        let frames =
            geom::sweep::sweep_frames(&self.geom_stations(), self.orientation.radians_f64(), None, self.geom_ends())?;
        // Every ring is one quad per section edge (two triangles) and each cap adds n - 2.
        let side = frames.len().saturating_sub(1).saturating_mul(ring.len()).saturating_mul(2);
        let caps = ring.len().saturating_sub(2).saturating_mul(match (self.ends.start, self.ends.end) {
            (SweepEnd::Cap, SweepEnd::Cap) => 2,
            (SweepEnd::Cap, SweepEnd::Collapse) | (SweepEnd::Collapse, SweepEnd::Cap) => 1,
            (SweepEnd::Collapse, SweepEnd::Collapse) => 0,
        });
        let triangles = side.saturating_add(caps);
        if triangles > MAX_SWEEP_TRIANGLES {
            return Err(SweepError::TooDetailed { triangles, max: MAX_SWEEP_TRIANGLES });
        }
        Ok(())
    }

    /// The measured local box of the swept body in millimetres, or `None` when the section
    /// cannot be sampled or the sweep does not build.
    pub(crate) fn bounds_mm(&self, section: &Path) -> Option<(geom::DVec3, geom::DVec3)> {
        let points = sampled_section(section).ok()?;
        let frames =
            geom::sweep::sweep_frames(&self.geom_stations(), self.orientation.radians_f64(), None, self.geom_ends())
                .ok()?;
        let mut min = geom::DVec3::splat(f64::INFINITY);
        let mut max = geom::DVec3::splat(f64::NEG_INFINITY);
        for frame in &frames {
            for point in &points {
                let placed = frame.section_point(point[0], point[1]);
                min = min.min(placed);
                max = max.max(placed);
            }
        }
        if min.is_finite() && max.is_finite() { Some((min, max)) } else { None }
    }
}

impl TryFrom<SweepWire> for Sweep {
    type Error = SweepError;

    fn try_from(wire: SweepWire) -> Result<Self, Self::Error> {
        Self::new(wire.stations, wire.orientation, wire.ends)
    }
}

impl Serialize for Sweep {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SweepWire { stations: self.stations.clone(), orientation: self.orientation, ends: self.ends }
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Sweep {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        SweepWire::deserialize(deserializer)?.try_into().map_err(serde::de::Error::custom)
    }
}

/// Converts a document point to geometry millimetres.
pub(crate) fn point_mm(point: [Length; 3]) -> geom::DVec3 {
    geom::DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64())
}

/// Samples a closed section contour into its ring in millimetres, in the order it is drawn.
pub(crate) fn sampled_section(section: &Path) -> Result<Vec<[f64; 2]>, SweepError> {
    let contour = section.to_contour().map_err(|error| SweepError::SectionInvalid(error.to_string()))?;
    let points = contour
        .sampled_points(SWEEP_SECTION_TOLERANCE_UM)
        .map_err(|error| SweepError::SectionInvalid(error.to_string()))?;
    Ok(points.iter().map(|point| [point[0].millimetres_f64(), point[1].millimetres_f64()]).collect())
}

/// The signed area of a ring in square millimetres; positive for a counter-clockwise ring.
fn signed_area(ring: &[DVec2]) -> f64 {
    let mut twice = 0.0;
    for (index, point) in ring.iter().enumerate() {
        let next = ring.get((index + 1) % ring.len()).copied().unwrap_or(*point);
        twice += point.x * next.y - next.x * point.y;
    }
    twice * 0.5
}

/// Whether two non-adjacent edges of a closed ring meet.
fn ring_crosses_itself(ring: &[DVec2]) -> bool {
    let count = ring.len();
    if count < 4 {
        return false;
    }
    let edge = |index: usize| (ring[index], ring[(index + 1) % count]);
    let boxes =
        |(a, b): (DVec2, DVec2)| (DVec2::new(a.x.min(b.x), a.y.min(b.y)), DVec2::new(a.x.max(b.x), a.y.max(b.y)));
    for i in 0..count {
        let first = edge(i);
        let (first_min, first_max) = boxes(first);
        for j in i + 1..count {
            // Adjacent edges share a vertex by construction; the closing edge touches the first.
            if j == i + 1 || (i == 0 && j + 1 == count) {
                continue;
            }
            let second = edge(j);
            let (second_min, second_max) = boxes(second);
            if first_max.x < second_min.x
                || second_max.x < first_min.x
                || first_max.y < second_min.y
                || second_max.y < first_min.y
            {
                continue;
            }
            if segments_intersect(first.0, first.1, second.0, second.1) {
                return true;
            }
        }
    }
    false
}

/// Whether two 2D segments cross or touch.
fn segments_intersect(a0: DVec2, a1: DVec2, b0: DVec2, b1: DVec2) -> bool {
    let cross = |u: DVec2, v: DVec2| u.x * v.y - u.y * v.x;
    let r = a1 - a0;
    let s = b1 - b0;
    let denominator = cross(r, s);
    let offset = b0 - a0;
    if denominator.abs() <= 1.0e-12 {
        // Parallel: only a collinear overlap counts, which two touching adjacent edges never form
        // here because adjacent edges are skipped.
        if cross(offset, r).abs() > 1.0e-9 {
            return false;
        }
        let r_length = r.length_squared();
        if r_length <= 1.0e-18 {
            return false;
        }
        let t0 = offset.dot(r) / r_length;
        let t1 = (b1 - a0).dot(r) / r_length;
        let (low, high) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
        return high > 1.0e-9 && low < 1.0 - 1.0e-9;
    }
    let t = cross(offset, s) / denominator;
    let u = cross(offset, r) / denominator;
    (-1.0e-9..=1.0 + 1.0e-9).contains(&t) && (-1.0e-9..=1.0 + 1.0e-9).contains(&u)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use units::Length;

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a length")
    }

    fn point(x: i64, y: i64, z: i64) -> [Length; 3] {
        [mm(x), mm(y), mm(z)]
    }

    fn rectangle() -> Path {
        Path::rectangle([Length::ZERO, Length::ZERO], [mm(20), mm(10)]).expect("a rectangle")
    }

    #[test]
    fn a_sweep_validates_its_stations_and_orientation() {
        let stations = vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 100))];
        let sweep = Sweep::new(stations, Degrees::ZERO, SweepEnds::NONE).expect("a valid sweep");
        assert_eq!(sweep.stations().len(), 2);
        assert!(sweep.validate_section(&rectangle(), &[]).is_ok());

        let one = vec![SweepStation::at(point(0, 0, 0))];
        assert!(matches!(
            Sweep::new(one, Degrees::ZERO, SweepEnds::NONE),
            Err(SweepError::StationCount { count: 1, .. })
        ));
        let zero_length = vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 0))];
        assert!(matches!(
            Sweep::new(zero_length, Degrees::ZERO, SweepEnds::NONE),
            Err(SweepError::Guide(geom::sweep::SweepError::ZeroLengthLeg { .. }))
        ));
        let mut via_first = vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 100))];
        via_first[0].via = Some(point(5, 0, 10));
        assert_eq!(Sweep::new(via_first, Degrees::ZERO, SweepEnds::NONE), Err(SweepError::ViaOnFirstStation));
        let mut bad_scale = vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 100))];
        bad_scale[1].scale = 0;
        assert!(matches!(
            Sweep::new(bad_scale, Degrees::ZERO, SweepEnds::NONE),
            Err(SweepError::ScaleOutOfRange { index: 1, .. })
        ));
        let stations = vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 100))];
        assert!(matches!(
            Sweep::new(stations, Degrees::from_millidegrees(90_000), SweepEnds::NONE),
            Err(SweepError::TangentAngleOutOfRange { .. })
        ));
    }

    #[test]
    fn a_section_must_be_closed_enclosing_and_simple() {
        let sweep = Sweep::new(
            vec![SweepStation::at(point(0, 0, 0)), SweepStation::at(point(0, 0, 100))],
            Degrees::ZERO,
            SweepEnds::NONE,
        )
        .expect("sweep");
        let open = Path::polyline(vec![[Length::ZERO, Length::ZERO], [mm(10), Length::ZERO]], false).expect("open");
        assert!(matches!(sweep.validate_section(&open, &[]), Err(SweepError::SectionInvalid(_))));

        // A crossing ring is refused when the contour reads it.
        let bow = Path::polyline(
            vec![[Length::ZERO, Length::ZERO], [mm(20), mm(10)], [mm(20), Length::ZERO], [Length::ZERO, mm(6)]],
            true,
        )
        .expect("a bow tie");
        assert!(matches!(sweep.validate_section(&bow, &[]), Err(SweepError::SectionInvalid(_))));

        // A single collinear ring encloses nothing.
        let flat =
            Path::polyline(vec![[Length::ZERO, Length::ZERO], [mm(10), Length::ZERO], [mm(20), Length::ZERO]], true)
                .expect("flat ring");
        assert!(matches!(
            sweep.validate_section(&flat, &[]),
            Err(SweepError::SectionEmpty | SweepError::SectionInvalid(_))
        ));

        let holes = vec![rectangle()];
        assert_eq!(sweep.validate_section(&rectangle(), &holes), Err(SweepError::SectionHole));
    }

    #[test]
    fn a_sweep_bounds_follow_the_guide_scale_and_twist() {
        let stations = vec![
            SweepStation::at(point(0, 0, 0)),
            SweepStation { at: point(0, 0, 100), via: None, scale: 500, twist: Degrees::from_millidegrees(90_000) },
        ];
        let sweep = Sweep::new(stations, Degrees::ZERO, SweepEnds::NONE).expect("sweep");
        let (min, max) = sweep.bounds_mm(&rectangle()).expect("bounds");
        // The section is 20 x 10 in XY. Along the guide it turns a quarter turn about Z while it
        // halves, so it spreads past x = 0 as it turns and still reaches x = 20 at the start, and
        // z reaches 100.
        assert!(min.x < -4.0 && min.x > -11.0, "the turning section reaches past x = 0: {}", min.x);
        assert!((max.x - 20.0).abs() < 1e-6, "max x {}", max.x);
        assert!(min.y > -1.0, "min y {}", min.y);
        assert!(max.y > 10.0 && max.y < 21.0, "the turning section spreads in y: {}", max.y);
        assert!((max.z - 100.0).abs() < 1e-6);
    }

    #[test]
    fn a_sweep_round_trips_through_its_wire_form() {
        let mut sweep = Sweep::new(
            vec![
                SweepStation::at(point(0, 0, 0)),
                SweepStation {
                    at: point(10, 0, 80),
                    via: Some(point(8, 0, 40)),
                    scale: 750,
                    twist: Degrees::from_millidegrees(120_000),
                },
            ],
            Degrees::from_millidegrees(15_000),
            SweepEnds { start: SweepEnd::Collapse, end: SweepEnd::Cap },
        )
        .expect("a sweep");
        let text = serde_json::to_string(&sweep).expect("serialize");
        let decoded: Sweep = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(decoded, sweep);
        let mut restored = sweep.clone();
        restored.set_station_scale(1, 800).expect("set scale");
        assert_ne!(restored, sweep);
        sweep.set_station_scale(1, 800).expect("set scale");
        assert_eq!(restored, sweep);
        assert!(sweep.set_station_scale(9, 800).is_err(), "an index outside the guide is refused");
    }
}
