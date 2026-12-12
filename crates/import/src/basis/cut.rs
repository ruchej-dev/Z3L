//! A panel's `Cuts` records: the geometry a cut states, and the operation this build holds for it.
//!
//! A Basis cut is one shape in two parts: a **section** (`Contour`) and the **run** it is carried
//! along (`Trajectory`). Measured on the owner's collection (580 records; `docs/domain/basis-file.md`),
//! the section is a profile in the plane perpendicular to the run, and its two axes are
//!
//! - `x` — the signed distance across the run, positive to the left of the travel direction;
//! - `y` — the position across the board's thickness, from face `B` (`0`) to face `A` (`Thickness`).
//!
//! The frame is right-handed, `(left normal, +Z, run)`, which is what fixes `y` to the panel's own
//! thickness axis: a run the file stores the other way round carries its section mirrored in `x` and
//! still measures `y` from the same face.
//!
//! The program itself calls all of these «паз», and our model keeps them apart, so the reader
//! recognises the operation from the geometry rather than from the file's name (the owner's ruling of
//! 2026-12-13, I6):
//!
//! - a section that **opens at the run line** and spans part or all of the thickness is a slot cut
//!   into one end — our [`crate::plan::PlannedMachining::EndGroove`], which is a `Groove`;
//! - a section that is **closed to the run line** and opens at exactly one face is a channel cut
//!   into that face — a blind cutout of the band it sweeps (`FaceChannel`);
//! - a triangular section whose full thickness stands on the run line and which tapers inwards is an
//!   end mitre with face `A` set back — our end bevel (`EndBevel`).
//!
//! Everything else — a countersink around a hole, a rounded corner, a milled recess, a mitre of the
//! other face — is a shape this build has no operation for, and it is counted and named rather than
//! guessed into a board the shop would cut wrong (§4.9).

use geom::{DVec2, Region};
use model::{Contour, ContourSegment, FaceSide, GrooveSpan, RectEdge};
use units::{Degrees, Length};

use crate::basis::contour::{self, Record};
use crate::basis::{Node, malformed};
use crate::error::ImportError;
use crate::plan::{PlannedEdge, PlannedMachining};

/// How far a number may stand from where a shape needs it and still be that shape, in millimetres.
///
/// The program writes four decimals of a millimetre and the same corner is stated twice, so a
/// micrometre is rounding and nothing else.
const TOLERANCE: f64 = 1.0e-3;

/// A point in the panel's own frame, in millimetres.
type Point = [f64; 2];

/// What reading one `Cut` record answered.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Reading {
    /// The operation the file's geometry is, stated exactly.
    Carried(PlannedMachining),
    /// A shape this build has no operation for, under the words the report counts it by.
    Uncarried(&'static str),
}

/// Reads one `Cut` of a panel's `Cuts`, `ring` being the panel's outline in its own frame.
///
/// `shift` moves the file's numbers to the panel's zero corner, exactly as it moves the outline, and
/// `thickness` is the board the record belongs to. A record whose geometry is not one of the three
/// operations above answers the words to count it by; it is never refused as a malformed file,
/// because a cut this build cannot make is not a broken file.
pub(crate) fn read(
    cut: &Node,
    seats: &[Seat],
    outline: Option<&Region>,
    shift: [f64; 2],
    thickness: Length,
    block: usize,
) -> Result<Reading, ImportError> {
    // One profile, and it has to be a ring: an open chain is a profile swept by a run this build has
    // no operation for, and a section of several rings is a shape no cut of the corpus states.
    let Some(bytes) = cut.blob("Contour") else { return Ok(Reading::Uncarried("a cut with no profile")) };
    let records = contour::records(bytes, block)?;
    let (rings, open) = contour::rings(&records);
    if rings.len() != 1 || open != 0 {
        return Ok(Reading::Uncarried("a cut whose profile is not one closed ring"));
    }
    let Some(profile) = rings.first() else { return Ok(Reading::Uncarried("a cut whose profile is empty")) };
    let mut points = Vec::new();
    for record in contour::oriented(&records, profile) {
        match record {
            Record::Line { start, .. } => points.push(start),
            Record::Arc { .. } | Record::Circle { .. } => {
                // A cone around a hole, a rounded corner: a curved profile is a shape of its own kind.
                return Ok(Reading::Uncarried("a cut profile with an arc in it"));
            }
        }
    }
    let Some(section) = Section::of(&points) else {
        return Ok(Reading::Uncarried("a cut profile this build cannot measure"));
    };
    let thickness_mm = thickness.millimetres_f64();
    if section.min_y < -TOLERANCE || section.max_y > thickness_mm + TOLERANCE {
        // A profile that stands outside the board is not a board's cut: it is a shape of the other
        // side of the thickness axis, and cutting it here would cut the wrong face.
        return Ok(Reading::Uncarried("a cut profile that leaves the board's thickness"));
    }

    // The run: one straight line, which is what every operation of ours cuts along.
    let Some(bytes) = cut.blob("Trajectory") else { return Ok(Reading::Uncarried("a cut with no run")) };
    let records = contour::records(bytes, block)?;
    let Some((start, end)) = records.first().copied().and_then(line_of) else {
        return Ok(Reading::Uncarried("a cut whose run is not one straight line"));
    };
    if records.len() != 1 {
        return Ok(Reading::Uncarried("a cut whose run turns a corner"));
    }
    let run = (shifted(start, shift), shifted(end, shift));
    let Some(direction) = unit(run.0, run.1) else {
        return Ok(Reading::Uncarried("a cut whose run has no length"));
    };
    // `n` is the left of the travel direction: the section's `x` runs along it.
    let across = [-direction[1], direction[0]];

    // Where the run lies on the outline: an end of the board is an outline segment, and both an end
    // slot and an end mitre are anchored to one.
    let seat = seat_of(seats, run);

    // A section that crosses the line its run follows, on a run that lies along an end of the
    // board, is cut into that end face; every other section sweeps a band beside the run, wherever
    // the run goes, and the band opens at the face it touches.
    let crosses = section.min_x <= TOLERANCE && section.max_x >= -TOLERANCE;
    if seat.is_none() || !crosses {
        // Closed to the run line, or carried along a line the board's outline does not have: the
        // section sweeps a band beside the run and opens at the face it touches. A band that touches
        // neither face is a channel under the surface, which no blind cutout can hold; one that
        // spans both is a slot through the board.
        let (opens_at, depth) = match (near(section.min_y, 0.0), near(section.max_y, thickness_mm)) {
            (true, true) => return Ok(Reading::Uncarried("a cut that spans the whole board")),
            (true, false) => (FaceSide::B, section.max_y),
            (false, true) => (FaceSide::A, thickness_mm - section.min_y),
            (false, false) => return Ok(Reading::Uncarried("a channel under a face")),
        };
        if depth <= TOLERANCE {
            return Ok(Reading::Uncarried("a channel of no depth"));
        }
        if !section.rectangular {
            // A cutout removes a prism: a section that tapers, steps or curves is a shape of another
            // kind, and a band built from its box would cut material the file keeps.
            return Ok(Reading::Uncarried("a cut profile this build cannot cut"));
        }
        let Some(band) = band(run, across, section.min_x, section.max_x, block)? else {
            return Ok(Reading::Uncarried("a channel of no width"));
        };
        if let Some(outline) = outline
            && !inside(outline, &band)
        {
            // The band reaches past the board's own outline: the program draws the cutter's path
            // over the blank, and a channel that is not material is not ours to cut.
            return Ok(Reading::Uncarried("a channel that runs past the edge of the board"));
        }
        let Some(depth) = Length::from_millimetres_f64(depth) else {
            return Ok(Reading::Uncarried("a channel this build cannot measure"));
        };
        return Ok(Reading::Carried(PlannedMachining::FaceChannel { ring: band, depth, side: opens_at }));
    }

    // The section opens at the run line, so it is cut into the end the run follows. Which side of the
    // line is the material's follows from the outline segment, not from the file's travel direction.
    let Some(seat) = seat else { return Ok(Reading::Uncarried("an end cut that runs on no straight end")) };
    let sign = if inward_side(seat, across) > 0.0 { 1.0 } else { -1.0 };
    let inward: Vec<Point> = points.iter().map(|point| [sign * point[0], point[1]]).collect();
    // How far the section reaches into the board, measured from the end face it opens at.
    let outer = if sign > 0.0 { section.max_x } else { -section.min_x };
    if outer <= TOLERANCE {
        return Ok(Reading::Uncarried("an end cut of no depth"));
    }

    // A rectangular section is a slot; a triangle standing on the run line with its full thickness
    // is a mitre of the end.
    if section.rectangular && !(near(section.min_y, 0.0) && near(section.max_y, thickness_mm)) {
        let Some(span) = span_of(seat, run) else {
            return Ok(Reading::Uncarried("a groove that starts inside its end"));
        };
        let Some(width) = Length::from_millimetres_f64(section.max_y - section.min_y) else {
            return Ok(Reading::Uncarried("a groove this build cannot measure"));
        };
        let Some(depth) = Length::from_millimetres_f64(outer) else {
            return Ok(Reading::Uncarried("a groove this build cannot measure"));
        };
        let Some(offset) = Length::from_millimetres_f64(section.min_y.max(0.0)) else {
            return Ok(Reading::Uncarried("a groove this build cannot measure"));
        };
        return Ok(Reading::Carried(PlannedMachining::EndGroove { edge: seat.edge, width, depth, offset, span }));
    }
    if section.rectangular {
        // A rectangle spanning the whole thickness is a slot cut right through the end.
        let Some(span) = span_of(seat, run) else {
            return Ok(Reading::Uncarried("a groove that starts inside its end"));
        };
        let Some(width) = Length::from_millimetres_f64(thickness_mm) else {
            return Ok(Reading::Uncarried("a groove this build cannot measure"));
        };
        let Some(depth) = Length::from_millimetres_f64(outer) else {
            return Ok(Reading::Uncarried("a groove this build cannot measure"));
        };
        return Ok(Reading::Carried(PlannedMachining::EndGroove {
            edge: seat.edge,
            width,
            depth,
            offset: Length::ZERO,
            span,
        }));
    }
    // The mitre this build bevels: the full thickness standing on the run line, and the far corner
    // on face A — the wedge our end bevel removes, with face B's edge left where the outline is.
    let holds = |corner: Point| inward.iter().any(|point| near(point[0], corner[0]) && near(point[1], corner[1]));
    let keeps_b = near(section.min_y, 0.0)
        && near(section.max_y, thickness_mm)
        && inward.len() == 3
        && holds([0.0, 0.0])
        && holds([0.0, thickness_mm])
        && holds([outer, thickness_mm]);
    if keeps_b {
        let Some(angle) = Degrees::from_radians((outer / thickness_mm).atan()) else {
            return Ok(Reading::Uncarried("an end mitre this build cannot measure"));
        };
        if angle > Degrees::ZERO {
            return Ok(Reading::Carried(PlannedMachining::EndBevel { edge: seat.edge, angle }));
        }
    }
    Ok(Reading::Uncarried("an end profile this build cannot cut"))
}

/// One section's own numbers: the box it occupies in the frame its run gives it.
#[derive(Clone, Copy, Debug)]
struct Section {
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
    /// Whether the profile is an axis-aligned rectangle, which is the only shape a slot or a band is.
    rectangular: bool,
}

impl Section {
    /// Measures a closed profile of lines, or `None` when it has no extent.
    fn of(points: &[Point]) -> Option<Self> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for point in points {
            if !point[0].is_finite() || !point[1].is_finite() {
                return None;
            }
            min_x = min_x.min(point[0]);
            min_y = min_y.min(point[1]);
            max_x = max_x.max(point[0]);
            max_y = max_y.max(point[1]);
        }
        if max_x <= min_x || max_y <= min_y {
            return None;
        }
        // A rectangle states its four corners and nothing else: any fifth vertex is a step or a
        // profile, and a rectangle's corners are the box's own.
        let mut rectangular = points.len() == 4;
        if rectangular {
            for point in points {
                let on_x = near(point[0], min_x) || near(point[0], max_x);
                let on_y = near(point[1], min_y) || near(point[1], max_y);
                if !(on_x && on_y) {
                    rectangular = false;
                }
            }
        }
        Some(Self { min_x, max_x, min_y, max_y, rectangular })
    }
}

/// One end of the board an operation can be anchored to.
///
/// The line is the end as the document measures it — a rectangle's edge from its own start vertex
/// round the board, or a ring segment in travel order — so a slot's span, which a `Groove` measures
/// from the start of its end, means the same thing whichever of the two the board has.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seat {
    /// The end itself.
    pub(crate) edge: PlannedEdge,
    /// Where the end starts, in the panel's own frame, in millimetres.
    start: Point,
    /// Where it ends.
    end: Point,
}

/// The ends a board has, in the order its outline visits them.
///
/// A board whose outline is the plain rectangle is born as the nominal rectangle, and its four ends
/// are the document's own `Bottom`, `Right`, `Top` and `Left`, each measured from its own corner;
/// any other board is born as the ring the file drew, and every segment is an end of its own. The
/// answer is `None` when at least one ring segment is not one of the four sides of the panel's own
/// rectangle, which is what a shaped board is.
pub(crate) fn seats_of(ring: &Contour, length: f64, width: f64) -> Option<Vec<Seat>> {
    let corners: [Point; 4] = [[0.0, 0.0], [length, 0.0], [length, width], [0.0, width]];
    let sides = [RectEdge::Bottom, RectEdge::Right, RectEdge::Top, RectEdge::Left];
    let corner =
        |point: Point| corners.iter().position(|corner| near(corner[0], point[0]) && near(corner[1], point[1]));
    let mut seats = Vec::with_capacity(4);
    for segment in ring.segments() {
        let ContourSegment::Line { start, end } = segment else { return None };
        let (first, second) = (corner(start.map(Length::millimetres_f64))?, corner(end.map(Length::millimetres_f64))?);
        // The segment has to be one side of the rectangle, stored either way round: its two ends are
        // neighbouring corners, and the side is the one that runs from the lower of them.
        let index = if second == (first + 1) % 4 {
            first
        } else if first == (second + 1) % 4 {
            second
        } else {
            return None;
        };
        seats.push(Seat { edge: PlannedEdge::End(sides[index]), start: corners[index], end: corners[(index + 1) % 4] });
    }
    let mut seen = [false; 4];
    for seat in &seats {
        let PlannedEdge::End(edge) = seat.edge else { return None };
        let index = sides.iter().position(|side| *side == edge)?;
        if std::mem::replace(seen.get_mut(index)?, true) {
            return None;
        }
    }
    (seats.len() == 4).then_some(seats)
}

/// The ends of a board whose outline is the ring the file drew: one per segment, in travel order.
pub(crate) fn ring_seats(ring: &Contour) -> Vec<Seat> {
    ring.segments()
        .enumerate()
        .map(|(index, segment)| match segment {
            ContourSegment::Line { start, end } => Seat {
                edge: PlannedEdge::Segment(index),
                start: start.map(Length::millimetres_f64),
                end: end.map(Length::millimetres_f64),
            },
            ContourSegment::Arc { center, radius, start_angle, sweep } => {
                // An arc is an end too — the card names it, and a slot refuses it further on — so
                // its seat is its own chord, which is enough to say "not a line".
                let to = |angle: f64| {
                    let x = center[0].millimetres_f64() + radius.millimetres_f64() * angle.cos();
                    let y = center[1].millimetres_f64() + radius.millimetres_f64() * angle.sin();
                    [x, y]
                };
                let from = start_angle.radians_f64();
                Seat { edge: PlannedEdge::Segment(index), start: to(from), end: to(from + sweep.radians_f64()) }
            }
        })
        .collect()
}

/// The end the run lies on, when it lies on one.
///
/// A run that follows an end of the board is collinear with exactly one straight end; a run along a
/// line the board does not have — a groove across a face, the tool's own path — answers nothing, and
/// the operations that need an end say so.
fn seat_of(seats: &[Seat], run: (Point, Point)) -> Option<Seat> {
    for seat in seats {
        let Some(along) = unit(seat.start, seat.end) else { continue };
        let Some(length) = distance(seat.start, seat.end) else { continue };
        if !on_line(run.0, seat.start, along) || !on_line(run.1, seat.start, along) {
            continue;
        }
        let near = |point: Point| along[0] * (point[0] - seat.start[0]) + along[1] * (point[1] - seat.start[1]);
        let (low, high) = (near(run.0).min(near(run.1)), near(run.0).max(near(run.1)));
        if low < -TOLERANCE || high > length + TOLERANCE {
            continue;
        }
        return Some(*seat);
    }
    None
}

/// How much of the end a groove runs along, when it starts at the end's own start.
fn span_of(seat: Seat, run: (Point, Point)) -> Option<GrooveSpan> {
    let along = unit(seat.start, seat.end)?;
    let length = distance(seat.start, seat.end)?;
    let near = |point: Point| along[0] * (point[0] - seat.start[0]) + along[1] * (point[1] - seat.start[1]);
    let (low, high) = (near(run.0).min(near(run.1)), near(run.0).max(near(run.1)));
    if low > TOLERANCE {
        // The ring's spans are measured from the end's start only, and this run begins inside it.
        return None;
    }
    if high >= length - TOLERANCE {
        return Some(GrooveSpan::Through);
    }
    let run = Length::from_millimetres_f64(high)?;
    if run.is_positive() { Some(GrooveSpan::Bounded { length: run }) } else { None }
}

/// How far the material stands on the run's left, from the outline segment the run follows.
///
/// The ring is stored counter-clockwise, so its segments' left normal points into the board. A run
/// drawn the other way round states its mirror image, and this is where the two are told apart: the
/// answer is positive when the section's own `x` grows into the material.
fn inward_side(seat: Seat, across: Point) -> f64 {
    let Some(along) = unit(seat.start, seat.end) else { return 0.0 };
    let inward = [-along[1], along[0]];
    inward[0] * across[0] + inward[1] * across[1]
}

/// The band a section sweeps along its run, as the ring a blind cutout removes.
///
/// The band is the run moved `from` and `to` across it, joined into one closed ring: the four corners
/// are the run's two ends on each side. The panel's own outline is the only thing that decides
/// whether the band fits, and the command measures it when the import is applied.
fn band(run: (Point, Point), across: Point, from: f64, to: f64, block: usize) -> Result<Option<Contour>, ImportError> {
    let corner = |point: Point, offset: f64| -> Result<Point, ImportError> {
        let x = point[0] + across[0] * offset;
        let y = point[1] + across[1] * offset;
        if !x.is_finite() || !y.is_finite() {
            return Err(malformed(block, 0, "a channel's band stands at no point"));
        }
        Ok([x, y])
    };
    let points = [corner(run.0, from)?, corner(run.1, from)?, corner(run.1, to)?, corner(run.0, to)?];
    let mut converted = Vec::with_capacity(4);
    for point in points {
        let Some(x) = Length::from_millimetres_f64(point[0]) else { return Ok(None) };
        let Some(y) = Length::from_millimetres_f64(point[1]) else { return Ok(None) };
        converted.push([x, y]);
    }
    // A band with no width is a zero-area ring, which the document refuses; the callers count it.
    let Some(width) = distance(points[0], points[3]) else { return Ok(None) };
    let Some(length) = distance(points[0], points[1]) else { return Ok(None) };
    if width <= TOLERANCE || length <= TOLERANCE {
        return Ok(None);
    }
    match Contour::from_polygon(converted) {
        Ok(ring) => Ok(Some(ring)),
        Err(_) => Ok(None),
    }
}

/// The two ends of a record when it is one straight line.
fn line_of(record: Record) -> Option<(Point, Point)> {
    match record {
        Record::Line { start, end } => Some((start, end)),
        Record::Arc { .. } | Record::Circle { .. } => None,
    }
}

/// A file's point moved to the panel's own zero corner.
fn shifted(point: Point, shift: [f64; 2]) -> Point {
    [point[0] + shift[0], point[1] + shift[1]]
}

/// The unit vector from `from` to `to`, or `None` when they are one point.
fn unit(from: Point, to: Point) -> Option<Point> {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let length = (dx * dx + dy * dy).sqrt();
    if length.is_finite() && length > TOLERANCE { Some([dx / length, dy / length]) } else { None }
}

/// The distance between two points, or `None` when it is not a number.
fn distance(from: Point, to: Point) -> Option<f64> {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let length = (dx * dx + dy * dy).sqrt();
    length.is_finite().then_some(length)
}

/// Whether `point` stands on the line through `start` with `along`.
fn on_line(point: Point, start: Point, along: Point) -> bool {
    let dx = point[0] - start[0];
    let dy = point[1] - start[1];
    (dx * -along[1] + dy * along[0]).abs() <= TOLERANCE
}

/// Whether two numbers are the same within the file's own precision.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= TOLERANCE
}

/// Whether the band a channel sweeps lies in the panel's own material.
///
/// A channel that runs from one end of the board to the other has its corners exactly on the
/// outline, and containment is a test of the inside, so each corner is asked one micrometre towards
/// the band's own middle: a corner on the edge is material, and one past it stays out however little
/// it is moved.
fn inside(outline: &Region, band: &Contour) -> bool {
    let mut corners = Vec::new();
    for segment in band.segments() {
        let ContourSegment::Line { start, .. } = segment else { continue };
        corners.push(start.map(Length::millimetres_f64));
    }
    if corners.len() < 3 {
        return false;
    }
    let count = corners.len() as f64;
    let middle = [
        corners.iter().map(|point| point[0]).sum::<f64>() / count,
        corners.iter().map(|point| point[1]).sum::<f64>() / count,
    ];
    for point in corners {
        let dx = middle[0] - point[0];
        let dy = middle[1] - point[1];
        let length = (dx * dx + dy * dy).sqrt();
        let nudge = if length > 0.0 { 1.0e-3 / length } else { 0.0 };
        if !outline.contains(DVec2::new(point[0] + dx * nudge, point[1] + dy * nudge)) {
            return false;
        }
    }
    true
}
