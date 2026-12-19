//! The frames of a sweep: a closed section carried along an open 3D guide.
//!
//! A guide is an ordered list of stations in millimetres, each joined to the next by a straight
//! run or by the circular arc through a `via` point. Each station names the section's scale and
//! twist there; both are interpolated linearly along the developed length between stations. The
//! frames are carried by a rotation-minimising rule: each station's `x` is the previous `x` made
//! perpendicular to the new tangent with no added turn, so a bend never flips the section. One
//! fixed tangent angle tilts the section plane from the perpendicular about the frame's own `x`
//! axis (ADR 0353).
//!
//! This is the one definition of the frame rule: the document's measured box, the parametric mesh
//! builder and the geometry kernel all read their stations from here.
//!
//! Changes when: the frame rule, the arc sampling or the trim rule changes.

use std::f64::consts::{FRAC_PI_2, TAU};

use thiserror::Error;

use crate::DVec3;

/// Largest turn between two sampled stations of one circular arc, in radians (5°).
pub const MAX_ARC_STEP: f64 = 5.0 * std::f64::consts::PI / 180.0;

/// Largest number of sampled stations one guide may carry.
pub const MAX_SAMPLED_STATIONS: usize = 2_048;

/// Smallest length one leg or the trimmed sweep may have, in millimetres (one micrometre).
pub const MIN_SWEEP_STEP_MM: f64 = 1.0e-3;

/// Smallest distance at which two non-adjacent parts of a guide may pass, in millimetres.
pub const SELF_CROSSING_MM: f64 = 1.0e-3;

/// How the guide runs from one station to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GuideLeg {
    /// A straight run to the next station.
    Line,
    /// The circular arc from this station to the next, passing through `via`.
    Arc {
        /// A point the arc passes through between the two stations, in millimetres.
        via: DVec3,
    },
}

/// One station of a sweep guide: where the section stands, its scale and its twist there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepStation {
    /// The station's point in the body's local frame, in millimetres.
    pub at: DVec3,
    /// Scale of the section at this station, `1.0` is the section as drawn.
    pub scale: f64,
    /// Twist of the section about the guide tangent at this station, in radians.
    pub twist: f64,
    /// The leg that runs from this station to the next; `None` on the last station.
    pub leg: Option<GuideLeg>,
}

/// How one end of a sweep closes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SweepEnd {
    /// The end ring is capped with its own face.
    #[default]
    Cap,
    /// The section closes to the station's point: an apex with no cap face.
    Collapse,
}

/// How the two ends of a sweep close.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepEnds {
    /// The treatment of the guide's first station.
    pub start: SweepEnd,
    /// The treatment of the guide's last station.
    pub end: SweepEnd,
}

/// One sampled station of a sweep: where the section stands and how it is turned and scaled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepFrame {
    /// The origin of the section plane in the body's local frame, in millimetres.
    pub origin: DVec3,
    /// Unit `X` axis of the section plane (after the station's twist and the tangent angle).
    pub x: DVec3,
    /// Unit `Y` axis of the section plane (after the station's twist and the tangent angle).
    pub y: DVec3,
    /// Unit normal of the section plane, `x × y`.
    pub z: DVec3,
    /// The guide's unit tangent at this station, before the tangent angle.
    pub tangent: DVec3,
    /// Scale of the section at this station; zero marks a collapsed end.
    pub scale: f64,
    /// The developed distance from the guide's first station, in millimetres.
    pub station: f64,
}

impl SweepFrame {
    /// Where the section point `(u, v)` stands in the body's local frame, in millimetres.
    pub fn section_point(&self, u: f64, v: f64) -> DVec3 {
        self.origin + self.x * (u * self.scale) + self.y * (v * self.scale)
    }
}

/// Why a guide does not describe a sweep.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SweepError {
    /// The guide holds fewer than two stations.
    #[error("a sweep guide needs at least two stations")]
    TooFewStations,
    /// A station's point, scale or twist is not a finite number.
    #[error("sweep station {index} is not finite")]
    NonFiniteStation {
        /// Position of the rejected station.
        index: usize,
    },
    /// A station's scale is not positive.
    #[error("sweep station {index} needs a positive scale")]
    InvalidScale {
        /// Position of the rejected station.
        index: usize,
    },
    /// The leg to a station has no length.
    #[error("the guide leg to station {index} has no length")]
    ZeroLengthLeg {
        /// Position of the station the empty leg arrives at.
        index: usize,
    },
    /// An arc leg's three points do not lie on one circle.
    #[error("the arc from station {from} to station {to} through its via point is degenerate")]
    DegenerateArc {
        /// Position of the leg's first station.
        from: usize,
        /// Position of the leg's last station.
        to: usize,
    },
    /// The guide doubles back on itself, so the frame has no tangent.
    #[error("the guide turns straight back on itself at station {index}")]
    Reversal {
        /// Position of the station with no tangent.
        index: usize,
    },
    /// Two non-adjacent parts of the guide pass closer than one micrometre.
    #[error("the sweep guide crosses itself near station {index}")]
    SelfCrossing {
        /// Position of the station whose leg meets another part of the guide.
        index: usize,
    },
    /// The fixed tangent angle reaches a right angle.
    #[error("the tangent angle must stay below 90° in absolute value")]
    TangentAngle,
    /// The trimmed sweep leaves no length.
    #[error("the sweep has no length between the ends of the guide")]
    NoLength,
    /// The guide samples to more stations than the budget holds.
    #[error("the guide samples to more than {max} stations")]
    TooManyStations {
        /// The accepted maximum.
        max: usize,
    },
}

/// One unsliced sample of the guide's centreline.
#[derive(Clone, Copy, Debug)]
struct Sample {
    at: DVec3,
    tangent: DVec3,
    scale: f64,
    twist: f64,
    station: f64,
}

/// Samples a guide into the frames of the section along it.
///
/// `tangent_angle` is the fixed angle from the perpendicular section plane to the tangent, in
/// radians; zero keeps the section square to the guide and the modulus must stay below 90°.
/// `span` trims the sweep to a range of the guide's developed length in millimetres; outside
/// `0..=length` the guide continues straight along its end tangent. `ends` says whether either end
/// closes to an apex instead of a cap, in which case that end's scale is taken as zero.
pub fn sweep_frames(
    stations: &[SweepStation],
    tangent_angle: f64,
    span: Option<(f64, f64)>,
    ends: SweepEnds,
) -> Result<Vec<SweepFrame>, SweepError> {
    if stations.len() < 2 {
        return Err(SweepError::TooFewStations);
    }
    if !tangent_angle.is_finite() || tangent_angle.abs() >= FRAC_PI_2 {
        return Err(SweepError::TangentAngle);
    }
    for (index, station) in stations.iter().enumerate() {
        if !station.at.is_finite() || !station.scale.is_finite() || !station.twist.is_finite() {
            return Err(SweepError::NonFiniteStation { index });
        }
        if station.scale <= 0.0 {
            return Err(SweepError::InvalidScale { index });
        }
    }
    // A collapsed end shrinks its station to a point: the scale there is zero, so the stations
    // before it taper into the tip along the last leg (ADR 0353).
    let mut stations: Vec<SweepStation> = stations.to_vec();
    if ends.start == SweepEnd::Collapse
        && let Some(first) = stations.first_mut()
    {
        first.scale = 0.0;
    }
    if ends.end == SweepEnd::Collapse
        && let Some(last) = stations.last_mut()
    {
        last.scale = 0.0;
    }

    let samples = sample_guide(&stations)?;
    check_self_crossing(&samples)?;
    let total = samples.last().map_or(0.0, |sample| sample.station);
    let (start, end) = span.unwrap_or((0.0, total));
    if !start.is_finite() || !end.is_finite() || end - start <= MIN_SWEEP_STEP_MM {
        return Err(SweepError::NoLength);
    }
    let mut cuts: Vec<Sample> = Vec::with_capacity(samples.len() + 2);
    let first = sample_at(&samples, start);
    cuts.push(first);
    for sample in &samples {
        if sample.station > start + MIN_SWEEP_STEP_MM && sample.station < end - MIN_SWEEP_STEP_MM {
            cuts.push(*sample);
        }
    }
    let last = sample_at(&samples, end);
    cuts.push(last);

    frames_from_samples(&cuts, tangent_angle)
}

/// Samples the guide's centreline into points along its developed length.
fn sample_guide(stations: &[SweepStation]) -> Result<Vec<Sample>, SweepError> {
    let first = stations[0];
    let mut samples =
        vec![Sample { at: first.at, tangent: DVec3::Z, scale: first.scale, twist: first.twist, station: 0.0 }];
    let mut station = 0.0;
    for (index, pair) in stations.windows(2).enumerate() {
        let from = pair[0];
        let to = pair[1];
        let arrival = index + 1;
        match from.leg.unwrap_or(GuideLeg::Line) {
            GuideLeg::Line => {
                let delta = to.at - from.at;
                let length = delta.length();
                if !length.is_finite() || length <= MIN_SWEEP_STEP_MM {
                    return Err(SweepError::ZeroLengthLeg { index: arrival });
                }
                let start_station = station;
                station += length;
                // A twist that changes along a straight leg turns the section as it goes, so the
                // leg is split into steps of at most the arc's own angular step; a ring at each end
                // alone would only morph the vertices and lose the turn.
                let twist_steps = twist_steps(from.twist, to.twist);
                for step in 1..=twist_steps {
                    let fraction = step as f64 / twist_steps as f64;
                    samples.push(Sample {
                        at: from.at + delta * fraction,
                        tangent: DVec3::Z,
                        scale: lerp(from.scale, to.scale, fraction),
                        twist: lerp(from.twist, to.twist, fraction),
                        station: start_station + length * fraction,
                    });
                }
            }
            GuideLeg::Arc { via } => {
                if (to.at - from.at).length() <= MIN_SWEEP_STEP_MM {
                    return Err(SweepError::ZeroLengthLeg { index: arrival });
                }
                let points = sample_arc(from.at, via, to.at, index, arrival, twist_steps(from.twist, to.twist))?;
                let length = points.last().map_or(0.0, |(_, _, distance)| *distance);
                if !length.is_finite() || length <= MIN_SWEEP_STEP_MM {
                    return Err(SweepError::ZeroLengthLeg { index: arrival });
                }
                for (at, fraction, distance) in points {
                    samples.push(Sample {
                        at,
                        tangent: DVec3::Z,
                        scale: lerp(from.scale, to.scale, fraction),
                        twist: lerp(from.twist, to.twist, fraction),
                        station: station + distance,
                    });
                }
                station += length;
            }
        }
        if samples.len() > MAX_SAMPLED_STATIONS {
            return Err(SweepError::TooManyStations { max: MAX_SAMPLED_STATIONS });
        }
    }
    // Tangents from the sampled chords: the ends use their single chord's direction and an
    // interior station the bisector of the two chords it joins. A straight run gives its exact
    // direction; a sampled arc gives a direction within a fraction of a degree of its tangent.
    let count = samples.len();
    if count < 2 {
        return Err(SweepError::TooFewStations);
    }
    let mut directions = Vec::with_capacity(count - 1);
    for pair in samples.windows(2) {
        let delta = pair[1].at - pair[0].at;
        let length = delta.length();
        if !length.is_finite() || length <= 1.0e-12 {
            return Err(SweepError::ZeroLengthLeg { index: samples.len() });
        }
        directions.push(delta / length);
    }
    for index in 0..count {
        let tangent = if index == 0 {
            directions[0]
        } else if index + 1 == count {
            directions[count - 2]
        } else {
            let sum = directions[index - 1] + directions[index];
            if sum.length() <= 1.0e-6 {
                return Err(SweepError::Reversal { index });
            }
            sum.normalize()
        };
        samples[index].tangent = tangent;
    }
    Ok(samples)
}

/// Samples one circular arc from `from` through `via` to `to` into `(point, fraction, distance)`
/// triples, excluding `from` and including `to`.
fn sample_arc(
    from: DVec3,
    via: DVec3,
    to: DVec3,
    from_index: usize,
    to_index: usize,
    min_steps: usize,
) -> Result<Vec<(DVec3, f64, f64)>, SweepError> {
    let u = via - from;
    let v = to - from;
    let normal = u.cross(v);
    let normal_squared = normal.length_squared();
    let scale = u.length().max(v.length()).max(1.0);
    if !normal.is_finite() || normal_squared <= (1.0e-9 * scale * scale).powi(2) {
        return Err(SweepError::DegenerateArc { from: from_index, to: to_index });
    }
    // The circumcentre relative to `from`: (|u|² (v × n) + |v|² (n × u)) / (2 |n|²).
    let offset = (v.cross(normal) * u.length_squared() + normal.cross(u) * v.length_squared()) / (2.0 * normal_squared);
    let center = from + offset;
    let radius = offset.length();
    if !center.is_finite() || !radius.is_finite() || radius <= MIN_SWEEP_STEP_MM {
        return Err(SweepError::DegenerateArc { from: from_index, to: to_index });
    }
    let axis = normal / normal_squared.sqrt();
    let e1 = -offset / radius;
    let e2 = axis.cross(e1);
    let angle_of = |point: DVec3| -> f64 {
        let radial = point - center;
        let x = radial.dot(e1) / radius;
        let y = radial.dot(e2) / radius;
        y.atan2(x)
    };
    let via_angle = angle_of(via);
    if via_angle.abs() <= 1.0e-9 {
        return Err(SweepError::DegenerateArc { from: from_index, to: to_index });
    }
    let to_angle = angle_of(to);
    let normalize = |angle: f64| -> f64 {
        if angle > 0.0 {
            angle
        } else if angle <= 0.0 {
            angle + TAU
        } else {
            0.0
        }
    };
    // The arc runs the way that passes through `via`: positive (counter-clockwise about the
    // plane normal, towards `+e2`) when the via lies before `to` in that direction, negative
    // otherwise.
    let via_positive = normalize(via_angle);
    let to_positive = normalize(to_angle);
    let sweep = if via_positive < to_positive { to_positive } else { to_positive - TAU };
    if !sweep.is_finite() || sweep.abs() <= 1.0e-6 || sweep.abs() >= TAU {
        return Err(SweepError::DegenerateArc { from: from_index, to: to_index });
    }
    let arc_length = radius * sweep.abs();
    let steps = ((sweep.abs() / MAX_ARC_STEP).ceil() as usize)
        .clamp(1, MAX_SAMPLED_STATIONS)
        .max(min_steps.clamp(1, MAX_SAMPLED_STATIONS));
    let mut points = Vec::with_capacity(steps);
    for step in 1..=steps {
        let fraction = step as f64 / steps as f64;
        let angle = sweep * fraction;
        let (sin, cos) = angle.sin_cos();
        let point = if step == steps { to } else { center + (e1 * cos + e2 * sin) * radius };
        points.push((point, fraction, arc_length * fraction));
    }
    Ok(points)
}

/// Refuses two non-adjacent chords of the sampled guide that pass closer than a micrometre.
fn check_self_crossing(samples: &[Sample]) -> Result<(), SweepError> {
    let count = samples.len();
    if count < 4 {
        return Ok(());
    }
    for i in 0..count - 1 {
        let a0 = samples[i].at;
        let a1 = samples[i + 1].at;
        let a_length = (a1 - a0).length();
        for j in i + 2..count - 1 {
            let b0 = samples[j].at;
            let b1 = samples[j + 1].at;
            let b_length = (b1 - b0).length();
            // A cheap lower bound: the distance between the two start points cannot exceed the
            // walk from one segment's start to the other's end.
            if (a0 - b0).length() > a_length + b_length + SELF_CROSSING_MM {
                continue;
            }
            if segment_distance(a0, a1, b0, b1) < SELF_CROSSING_MM {
                return Err(SweepError::SelfCrossing { index: j + 1 });
            }
        }
    }
    Ok(())
}

/// The smallest distance between two line segments in three dimensions.
fn segment_distance(p1: DVec3, q1: DVec3, p2: DVec3, q2: DVec3) -> f64 {
    let d1 = q1 - p1;
    let d2 = q2 - p2;
    let r = p1 - p2;
    let a = d1.dot(d1);
    let e = d2.dot(d2);
    let f = d2.dot(r);
    let (s, t);
    if a <= 1.0e-18 && e <= 1.0e-18 {
        return r.length();
    }
    if a <= 1.0e-18 {
        s = 0.0;
        t = (f / e).clamp(0.0, 1.0);
    } else {
        let c = d1.dot(r);
        if e <= 1.0e-18 {
            t = 0.0;
            s = (-c / a).clamp(0.0, 1.0);
        } else {
            let b = d1.dot(d2);
            let denominator = a * e - b * b;
            let mut s_raw = if denominator.abs() > 1.0e-18 { (b * f - c * e) / denominator } else { 0.0 };
            s_raw = s_raw.clamp(0.0, 1.0);
            let t_raw = (b * s_raw + f) / e;
            if t_raw < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t_raw > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            } else {
                t = t_raw;
                s = s_raw;
            }
        }
    }
    ((p1 + d1 * s) - (p2 + d2 * t)).length()
}

/// How many steps a leg needs so its twist turns by at most one angular step between rings.
fn twist_steps(from: f64, to: f64) -> usize {
    let delta = (to - from).abs();
    if !delta.is_finite() || delta <= MAX_ARC_STEP {
        return 1;
    }
    ((delta / MAX_ARC_STEP).ceil() as usize).clamp(1, MAX_SAMPLED_STATIONS)
}

/// The sampled point, tangent, scale and twist at one developed station, continuing straight along
/// the end tangent outside `0..=length`.
fn sample_at(samples: &[Sample], station: f64) -> Sample {
    let first = samples[0];
    let last = samples[samples.len() - 1];
    if station <= first.station {
        return Sample {
            at: first.at + first.tangent * (station - first.station),
            tangent: first.tangent,
            scale: first.scale,
            twist: first.twist,
            station,
        };
    }
    if station >= last.station {
        return Sample {
            at: last.at + last.tangent * (station - last.station),
            tangent: last.tangent,
            scale: last.scale,
            twist: last.twist,
            station,
        };
    }
    let upper = samples.partition_point(|sample| sample.station <= station).clamp(1, samples.len() - 1);
    let a = samples[upper - 1];
    let b = samples[upper];
    let span = b.station - a.station;
    let fraction = if span > 0.0 { (station - a.station) / span } else { 0.0 };
    let tangent = (a.tangent + (b.tangent - a.tangent) * fraction).normalize_or_zero();
    Sample {
        at: a.at + (b.at - a.at) * fraction,
        tangent: if tangent.length_squared() > 0.5 { tangent } else { a.tangent },
        scale: lerp(a.scale, b.scale, fraction),
        twist: lerp(a.twist, b.twist, fraction),
        station,
    }
}

/// Carries the section along the sampled centreline with the rotation-minimising frame rule.
fn frames_from_samples(samples: &[Sample], tangent_angle: f64) -> Result<Vec<SweepFrame>, SweepError> {
    let first = samples[0];
    let z0 = first.tangent;
    let mut x = project_reference(z0).ok_or(SweepError::Reversal { index: 0 })?;
    let mut frames = Vec::with_capacity(samples.len());
    for (index, sample) in samples.iter().enumerate() {
        let tangent = sample.tangent;
        if index > 0 {
            let projected = x - tangent * x.dot(tangent);
            let length = projected.length();
            if !length.is_finite() || length <= 1.0e-6 {
                return Err(SweepError::Reversal { index });
            }
            x = projected / length;
        }
        let base_y = tangent.cross(x);
        // The station's twist turns the section about the outward tangent: `+X` turns toward
        // `+Y` by a positive angle.
        let (twist_sin, twist_cos) = sample.twist.sin_cos();
        let twisted_x = x * twist_cos + base_y * twist_sin;
        let twisted_y = base_y * twist_cos - x * twist_sin;
        // The fixed tangent angle tilts the section plane about its own `x` axis: the section's
        // `y` climbs toward the tangent and its normal leans away from it, so the section keeps the
        // same obliqueness along the whole curve.
        let (tilt_sin, tilt_cos) = tangent_angle.sin_cos();
        let y = twisted_y * tilt_cos + tangent * tilt_sin;
        let z = tangent * tilt_cos - twisted_y * tilt_sin;
        frames.push(SweepFrame {
            origin: sample.at,
            x: twisted_x,
            y,
            z,
            tangent,
            scale: sample.scale,
            station: sample.station,
        });
    }
    Ok(frames)
}

/// The world `+X` axis made perpendicular to `tangent`, or world `+Y` when the tangent runs along
/// `±X`. `None` when the tangent is not a unit, finite direction.
fn project_reference(tangent: DVec3) -> Option<DVec3> {
    if !tangent.is_finite() || (tangent.length() - 1.0).abs() > 1.0e-6 {
        return None;
    }
    let projected = DVec3::X - tangent * DVec3::X.dot(tangent);
    if projected.length() > 1.0e-6 {
        return Some(projected.normalize());
    }
    let projected = DVec3::Y - tangent * DVec3::Y.dot(tangent);
    if projected.length() > 1.0e-6 { Some(projected.normalize()) } else { None }
}

/// Linear interpolation between two values.
fn lerp(a: f64, b: f64, fraction: f64) -> f64 {
    a + (b - a) * fraction
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn millimetres(x: f64, y: f64, z: f64) -> DVec3 {
        DVec3::new(x, y, z)
    }

    fn straight(length: f64) -> Vec<SweepStation> {
        vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(0.0, 0.0, length), scale: 1.0, twist: 0.0, leg: None },
        ]
    }

    #[test]
    fn a_straight_guide_reproduces_the_local_xy_frame_along_z() {
        let frames = sweep_frames(&straight(100.0), 0.0, None, SweepEnds::default()).expect("frames");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].origin, DVec3::ZERO);
        assert!((frames[0].x - DVec3::X).length() < 1.0e-12);
        assert!((frames[0].y - DVec3::Y).length() < 1.0e-12);
        assert!((frames[0].z - DVec3::Z).length() < 1.0e-12);
        assert!((frames[1].origin - millimetres(0.0, 0.0, 100.0)).length() < 1.0e-9);
        assert!((frames[1].x - DVec3::X).length() < 1.0e-12);
        assert!((frames[1].station - 100.0).abs() < 1.0e-9);
    }

    #[test]
    fn an_arc_stays_perpendicular_to_its_tangent_and_never_flips() {
        // A quarter arc in the XZ plane from +Z toward +X through a 45° point.
        let radius = 50.0;
        let from = DVec3::ZERO;
        let to = millimetres(radius, 0.0, radius);
        let via = millimetres(
            radius * (1.0 - std::f64::consts::FRAC_1_SQRT_2),
            0.0,
            radius * std::f64::consts::FRAC_1_SQRT_2,
        );
        let stations = vec![
            SweepStation { at: from, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Arc { via }) },
            SweepStation { at: to, scale: 1.0, twist: 0.0, leg: None },
        ];
        let frames = sweep_frames(&stations, 0.0, None, SweepEnds::default()).expect("frames");
        assert!(frames.len() > 4, "the arc is sampled into steps");
        for frame in &frames {
            assert!(frame.x.dot(frame.tangent).abs() < 1.0e-9, "the section stays perpendicular");
            assert!(frame.x.dot(frame.y).abs() < 1.0e-9);
            assert!((frame.x.cross(frame.y) - frame.z).length() < 1.0e-9);
            assert!((frame.z - frame.tangent).length() < 1.0e-9, "a perpendicular sweep keeps z on the tangent");
            // The arc lies in the XZ plane, so the carried +Y stays world +Y and the section never
            // flips: every frame's x keeps the same sign of Y (zero) and turns smoothly toward +X.
            assert!((frame.y - DVec3::Y).length() < 1.0e-9, "the plane's normal never turns");
        }
        let last = frames.last().expect("a frame");
        assert!((last.origin - to).length() < 1.0e-9);
        assert!(last.tangent.x > 0.999, "the arc ends heading +X: {:?}", last.tangent);
        // The developed length of the quarter arc is pi/2 * r.
        let expected = radius * std::f64::consts::FRAC_PI_2;
        assert!((last.station - expected).abs() < 0.2, "station {} vs {expected}", last.station);
        assert!(frames.windows(2).all(|pair| pair[1].station > pair[0].station), "stations advance");
        assert!(frames.windows(2).all(|pair| pair[0].x.dot(pair[1].x) > 0.99), "x never flips");
    }

    #[test]
    fn scale_and_twist_interpolate_along_the_guide_and_turn_the_section() {
        let stations = vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation {
                at: millimetres(0.0, 0.0, 100.0),
                scale: 0.5,
                twist: std::f64::consts::FRAC_PI_2,
                leg: None,
            },
        ];
        let frames = sweep_frames(&stations, 0.0, None, SweepEnds::default()).expect("frames");
        assert!((frames[0].scale - 1.0).abs() < 1.0e-12);
        assert!(frames.len() > 2, "a turning twist is sampled along the leg");
        let last = frames.last().expect("a frame");
        assert!((last.scale - 0.5).abs() < 1.0e-12);
        // Halfway along the leg the scale and the turn are halfway between the stations.
        let middle = frames[frames.len() / 2];
        assert!((middle.scale - 0.75).abs() < 0.02, "the taper is linear: {}", middle.scale);
        // A +90° twist about +Z turns the section's +X toward +Y.
        assert!((last.x - DVec3::Y).length() < 1.0e-9, "x became y: {:?}", last.x);
        assert!((last.y + DVec3::X).length() < 1.0e-9, "y became -x: {:?}", last.y);
        let point = last.section_point(10.0, 0.0);
        assert!((point - millimetres(0.0, 5.0, 100.0)).length() < 1.0e-6, "scale 0.5 and a quarter turn: {point}");
    }

    #[test]
    fn the_fixed_tangent_angle_keeps_the_section_oblique_along_the_whole_curve() {
        let stations = vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(0.0, 0.0, 100.0), scale: 1.0, twist: 0.0, leg: None },
        ];
        let angle = 30.0_f64.to_radians();
        let frames = sweep_frames(&stations, angle, None, SweepEnds::default()).expect("frames");
        for frame in &frames {
            let slant = frame.z.dot(frame.tangent);
            assert!((slant - angle.cos()).abs() < 1.0e-9, "the normal leans by the same angle everywhere");
            assert!((frame.z.length() - 1.0).abs() < 1.0e-9);
            assert!((frame.x.cross(frame.y) - frame.z).length() < 1.0e-9);
        }
        assert!((frames[0].z - (DVec3::Z * angle.cos() - DVec3::Y * angle.sin())).length() < 1.0e-9);
    }

    #[test]
    fn a_right_angle_or_past_it_is_refused() {
        let stations = straight(10.0);
        assert!(matches!(
            sweep_frames(&stations, FRAC_PI_2, None, SweepEnds::default()),
            Err(SweepError::TangentAngle)
        ));
        assert!(sweep_frames(&stations, -FRAC_PI_2 - 0.1, None, SweepEnds::default()).is_err());
    }

    #[test]
    fn a_zero_length_leg_a_degenerate_arc_and_a_reversal_are_refused() {
        let zero = vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: None },
        ];
        assert!(matches!(sweep_frames(&zero, 0.0, None, SweepEnds::default()), Err(SweepError::ZeroLengthLeg { .. })));

        let collinear = vec![
            SweepStation {
                at: DVec3::ZERO,
                scale: 1.0,
                twist: 0.0,
                leg: Some(GuideLeg::Arc { via: millimetres(5.0, 0.0, 0.0) }),
            },
            SweepStation { at: millimetres(10.0, 0.0, 0.0), scale: 1.0, twist: 0.0, leg: None },
        ];
        assert!(matches!(
            sweep_frames(&collinear, 0.0, None, SweepEnds::default()),
            Err(SweepError::DegenerateArc { .. })
        ));

        let reversal = vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(0.0, 0.0, 10.0), scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: None },
        ];
        assert!(matches!(sweep_frames(&reversal, 0.0, None, SweepEnds::default()), Err(SweepError::Reversal { .. })));
    }

    #[test]
    fn a_guide_that_crosses_itself_is_refused() {
        let stations = vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(100.0, 0.0, 0.0), scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(100.0, 100.0, 0.0), scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(0.0, 100.0, 0.0), scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(0.0, -20.0, 0.0), scale: 1.0, twist: 0.0, leg: None },
        ];
        assert!(matches!(
            sweep_frames(&stations, 0.0, None, SweepEnds::default()),
            Err(SweepError::SelfCrossing { .. })
        ));
    }

    #[test]
    fn a_trim_slices_the_guide_and_outside_it_continues_straight() {
        let stations = straight(100.0);
        let frames = sweep_frames(&stations, 0.0, Some((10.0, 90.0)), SweepEnds::default()).expect("trimmed frames");
        assert_eq!(frames.len(), 2);
        assert!((frames[0].origin.z - 10.0).abs() < 1.0e-9);
        assert!((frames[1].origin.z - 90.0).abs() < 1.0e-9);
        let extra = sweep_frames(&stations, 0.0, Some((-20.0, 120.0)), SweepEnds::default()).expect("extended frames");
        assert!((extra[0].origin.z + 20.0).abs() < 1.0e-9, "the guide continues straight behind its start");
        assert!((extra.last().expect("a frame").origin.z - 120.0).abs() < 1.0e-9);
        assert!(matches!(
            sweep_frames(&stations, 0.0, Some((50.0, 50.0)), SweepEnds::default()),
            Err(SweepError::NoLength)
        ));
    }

    #[test]
    fn a_collapsed_end_tapers_to_zero_scale() {
        let stations = vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(0.0, 0.0, 100.0), scale: 0.4, twist: 0.0, leg: None },
        ];
        let ends = SweepEnds { start: SweepEnd::Cap, end: SweepEnd::Collapse };
        let frames = sweep_frames(&stations, 0.0, None, ends).expect("frames");
        assert!((frames[0].scale - 1.0).abs() < 1.0e-12);
        assert_eq!(frames.last().expect("a frame").scale, 0.0, "a collapsed end closes to its point");
    }

    #[test]
    fn a_four_station_s_curve_is_deterministic_and_carries_the_frame_along() {
        let stations = vec![
            SweepStation { at: DVec3::ZERO, scale: 1.0, twist: 0.0, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(30.0, 0.0, 60.0), scale: 0.8, twist: 0.2, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(0.0, 20.0, 120.0), scale: 0.6, twist: -0.3, leg: Some(GuideLeg::Line) },
            SweepStation { at: millimetres(-20.0, 40.0, 180.0), scale: 0.3, twist: 0.5, leg: None },
        ];
        let frames = sweep_frames(&stations, 0.0, None, SweepEnds::default()).expect("frames");
        assert!(frames.len() >= 4, "every station is a frame and a turning twist adds steps");
        for frame in &frames {
            assert!(frame.x.dot(frame.tangent).abs() < 1.0e-9);
            assert!(frame.y.dot(frame.tangent).abs() < 1.0e-9);
        }
        // The frame never flips: neighbouring x axes keep a positive dot product at the undirected
        // bend and the carried section stays continuous.
        assert!(frames.windows(2).all(|pair| pair[0].x.dot(pair[1].x) > 0.5));
        assert!(frames.last().expect("a frame").station > 180.0);
    }
}
