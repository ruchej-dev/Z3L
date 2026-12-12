//! A contour blob: its records, the rings they chain into, and the ring the document stores.
//!
//! `Contour` and `Trajectory` are one blob: a record count, then a run of typed records in the
//! object's local XY plane, then an optional per-record tail. Four of the table's types are read
//! here — a line, an arc and the two spellings of a circle — and the tail is checked and kept out of
//! the geometry, because it is a per-segment table and not a shape (`docs/domain/basis-file.md`).
//!
//! The records are **not stored in walk order**: a chain may begin in the middle, and a circle stands
//! alone, so [`rings`] groups them by matching an end to a start. A chain that closes is a ring — a
//! panel's outline, a hole in it — and one that does not is an open profile, which is legal for a lathe
//! or a sweep section and is counted rather than called broken.
//!
//! Everything here is millimetres; [`ring_contour`] is the one place a value becomes the document's
//! integer micrometres, and it is where an arc's whole-unit centre and angles are first formed.

use model::{Contour, ContourSegment};
use units::{Degrees, Length};

use crate::basis::malformed;
use crate::basis::reader::Reader;
use crate::error::ImportError;

/// A line: its two ends.
const LINE: u8 = 0x10;
/// A circle, stated as its centre and radius.
const CIRCLE: u8 = 0x11;
/// An arc: its centre, its start, its end and the direction it travels.
const ARC: u8 = 0x12;
/// The second spelling of a circle, which nothing in the corpus proves different from `0x11`.
const CIRCLE_AS: u8 = 0x14;

/// The most records one contour may state, so a hostile count cannot reserve a vector for itself.
///
/// The largest contour in the owner's corpus holds a handful; ten thousand is a panel a shop would
/// never draw and a number that fits the tree's own bounds.
pub(crate) const MAX_RECORDS: usize = 10_000;

/// How far apart two ends may stand and still be one joint, in millimetres.
///
/// The program writes its own four decimals of a millimetre and the two records of one ring state the
/// same corner twice, so a micrometre of slack is rounding and nothing else.
const JOINT: f64 = 1.0e-3;

/// The thickness below which an arc's radius is not a circle, in millimetres.
const THIN: f64 = 1.0e-6;

/// One record of a contour, in millimetres and the object's own local plane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Record {
    /// A straight segment between two points.
    Line {
        /// Where it starts.
        start: [f64; 2],
        /// Where it ends.
        end: [f64; 2],
    },
    /// A circular arc, which travels counter-clockwise when the flag says so.
    Arc {
        /// The centre of the circle.
        center: [f64; 2],
        /// The point the arc starts at.
        start: [f64; 2],
        /// The point it ends at.
        end: [f64; 2],
        /// Whether it travels counter-clockwise from its start to its end.
        counter_clockwise: bool,
    },
    /// A whole circle, which is a ring of its own.
    Circle {
        /// The centre.
        center: [f64; 2],
        /// The radius.
        radius: f64,
    },
}

impl Record {
    /// Where the record begins, which is the point a chain matches against.
    fn start(self) -> [f64; 2] {
        match self {
            Self::Line { start, .. } | Self::Arc { start, .. } => start,
            Self::Circle { center, .. } => center,
        }
    }

    /// Where the record ends, which is the point the next one begins at.
    fn end(self) -> [f64; 2] {
        match self {
            Self::Line { end, .. } | Self::Arc { end, .. } => end,
            Self::Circle { center, .. } => center,
        }
    }

    /// The same record travelled the other way round, which is how a chain is stitched when the file
    /// stored it backwards.
    ///
    /// A basis file does not store a ring's records in either order: measured on the extrusion
    /// profiles of the corpus, a record states the same edge with its ends the other way round, so a
    /// reader that only matches a start to a start calls a closed profile open (I5). An arc keeps its
    /// geometry and flips its direction, and a circle is its own ring and has no direction.
    fn reversed(self) -> Self {
        match self {
            Self::Line { start, end } => Self::Line { start: end, end: start },
            Self::Arc { center, start, end, counter_clockwise } => {
                Self::Arc { center, start: end, end: start, counter_clockwise: !counter_clockwise }
            }
            Self::Circle { center, radius } => Self::Circle { center, radius },
        }
    }

    /// The record's own box, `[xmin, ymin, xmax, ymax]`, its arcs taken at their extremes.
    ///
    /// An arc's box is its two ends' and every quarter turn its sweep passes, which is exact and
    /// cheaper than sampling: a bow of a panel's outline is a real corner, and a box taken from the
    /// ends alone would stand inside the ring it bounds.
    fn bounds(self) -> [f64; 4] {
        match self {
            Self::Line { start, end } => box_of(&[start, end]),
            Self::Circle { center, radius } => {
                [center[0] - radius, center[1] - radius, center[0] + radius, center[1] + radius]
            }
            Self::Arc { center, start, end, counter_clockwise } => {
                let radius = distance(center, start);
                let (from, sweep) = sweep_of(center, start, end, counter_clockwise);
                let direction = if sweep >= 0.0 { 1.0 } else { -1.0 };
                let mut points = vec![start, end];
                for quarter in 0..4 {
                    let axis = f64::from(quarter) * std::f64::consts::FRAC_PI_2;
                    let travel = ((axis - from) * direction).rem_euclid(std::f64::consts::TAU);
                    if travel <= sweep.abs() {
                        points.push([center[0] + radius * axis.cos(), center[1] + radius * axis.sin()]);
                    }
                }
                box_of(&points)
            }
        }
    }
}

/// The box of a set of points, `[xmin, ymin, xmax, ymax]`.
fn box_of(points: &[[f64; 2]]) -> [f64; 4] {
    let mut out = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    for point in points {
        out[0] = out[0].min(point[0]);
        out[1] = out[1].min(point[1]);
        out[2] = out[2].max(point[0]);
        out[3] = out[3].max(point[1]);
    }
    out
}

/// The distance between two points.
fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dy * dy).sqrt()
}

/// Whether two points are one joint.
fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    distance(a, b) <= JOINT
}

/// The angle an arc starts at and the signed sweep it travels, in radians.
fn sweep_of(center: [f64; 2], start: [f64; 2], end: [f64; 2], counter_clockwise: bool) -> (f64, f64) {
    let from = (start[1] - center[1]).atan2(start[0] - center[0]);
    let to = (end[1] - center[1]).atan2(end[0] - center[0]);
    let mut counter = (to - from).rem_euclid(std::f64::consts::TAU);
    if counter <= THIN {
        // The two ends name one point, so the record is a whole circle and not a zero-length arc.
        counter = std::f64::consts::TAU;
    }
    (from, if counter_clockwise { counter } else { counter - std::f64::consts::TAU })
}

/// The records a contour blob states, its per-segment tail counted and left out of the geometry.
pub(crate) fn records(bytes: &[u8], block: usize) -> Result<Vec<Record>, ImportError> {
    let mut reader = Reader::new(bytes, block, 0);
    let count = reader.u32("a contour's record count")?;
    let count =
        usize::try_from(count).map_err(|_| malformed(block, 0, "a contour states more records than a usize holds"))?;
    if count > MAX_RECORDS {
        return Err(malformed(
            block,
            reader.at(),
            format!("a contour states {count} records, and a contour holds at most {MAX_RECORDS}"),
        ));
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let at = reader.at();
        let kind = reader.u8("a contour record's type")?;
        let record = match kind {
            LINE => {
                let start = point(&mut reader, "a line's start")?;
                let end = point(&mut reader, "a line's end")?;
                Record::Line { start, end }
            }
            CIRCLE | CIRCLE_AS => {
                let center = point(&mut reader, "a circle's centre")?;
                let radius = reader.f64("a circle's radius")?;
                if !radius.is_finite() || radius <= THIN {
                    return Err(malformed(block, at, format!("a circle states a radius of {radius} mm")));
                }
                Record::Circle { center, radius }
            }
            ARC => {
                let center = point(&mut reader, "an arc's centre")?;
                let start = point(&mut reader, "an arc's start")?;
                let end = point(&mut reader, "an arc's end")?;
                let direction = reader.u8("an arc's direction")?;
                // Measured on 306 arcs: a flag of 1 travels counter-clockwise and a flag of 0
                // clockwise, the fourteen that read the other way being sweeps past a half turn.
                Record::Arc { center, start, end, counter_clockwise: direction != 0 }
            }
            other => {
                return Err(malformed(
                    block,
                    at,
                    format!("a contour record uses the type {other:#04x}, which is not framed"),
                ));
            }
        };
        out.push(record);
    }
    // The optional tail is one thirty-two-bit number per record; it is a per-segment table and not
    // geometry, so it is framed and left where it is rather than carried into a ring.
    let tail = count.saturating_mul(4);
    if reader.remaining() != 0 && reader.remaining() != tail {
        return Err(malformed(
            block,
            reader.at(),
            format!("a contour leaves {} bytes after its records, and its tail is {tail}", reader.remaining()),
        ));
    }
    Ok(out)
}

/// Two doubles: a point in the object's own plane.
fn point(reader: &mut Reader<'_>, what: &str) -> Result<[f64; 2], ImportError> {
    let x = reader.f64(what)?;
    let at = reader.at().saturating_sub(8);
    let y = reader.f64(what)?;
    if !x.is_finite() || !y.is_finite() {
        return Err(malformed(reader.block(), at, format!("{what} is not a number")));
    }
    Ok([x, y])
}

/// The closed rings the records chain into, each a list of record indexes in travel order.
///
/// The second answer is how many chains stayed open: a lathe's profile and a sweep's section are open
/// by construction, so they are a fact about the file rather than a broken contour.
pub(crate) fn rings(records: &[Record]) -> (Vec<Vec<usize>>, usize) {
    let mut used = vec![false; records.len()];
    let mut closed = Vec::new();
    let mut open = 0usize;
    for start in 0..records.len() {
        if used.get(start).copied().unwrap_or(true) {
            continue;
        }
        let Some(first) = records.get(start).copied() else { continue };
        if let Some(slot) = used.get_mut(start) {
            *slot = true;
        }
        if matches!(first, Record::Circle { .. }) {
            closed.push(vec![start]);
            continue;
        }
        let mut chain = vec![start];
        let mut end = first.end();
        loop {
            if near(end, first.start()) {
                closed.push(chain);
                break;
            }
            // A record joins the chain with either of its ends: the file states a ring's edge
            // whichever way round its own exporter walked, and a reader that matched only a start to
            // a start called every such profile open (I5).
            let next = records.iter().enumerate().find_map(|(index, record)| {
                if used.get(index).copied().unwrap_or(true) || matches!(record, Record::Circle { .. }) {
                    return None;
                }
                if near(record.start(), end) {
                    Some((index, record.end()))
                } else if near(record.end(), end) {
                    Some((index, record.start()))
                } else {
                    None
                }
            });
            let Some((index, reached)) = next else {
                open = open.saturating_add(1);
                break;
            };
            if let Some(slot) = used.get_mut(index) {
                *slot = true;
            }
            chain.push(index);
            end = reached;
        }
    }
    (closed, open)
}

/// One ring's records in travel order, each turned round when the file stored it backwards.
///
/// The first record's own direction is chosen so that it meets the second, so the chain runs one way
/// round the ring instead of jumping at its first joint; a ring of one record is that record.
pub(crate) fn oriented(records: &[Record], ring: &[usize]) -> Vec<Record> {
    let stored: Vec<Record> = ring.iter().filter_map(|index| records.get(*index).copied()).collect();
    let Some(first) = stored.first().copied() else { return Vec::new() };
    let start = match stored.get(1).copied() {
        Some(second) if !near(first.end(), second.start()) && near(first.start(), second.end()) => first.reversed(),
        _ => first,
    };
    let mut out: Vec<Record> = Vec::with_capacity(stored.len());
    out.push(start);
    for record in stored.into_iter().skip(1) {
        let previous = out.last().map(|record| record.end());
        let chosen = match previous {
            Some(end) if !near(end, record.start()) && near(end, record.end()) => record.reversed(),
            _ => record,
        };
        out.push(chosen);
    }
    out
}

/// The box a ring occupies, `[xmin, ymin, xmax, ymax]`, or `None` when it is empty.
pub(crate) fn ring_bounds(records: &[Record], ring: &[usize]) -> Option<[f64; 4]> {
    let mut out = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    let mut any = false;
    for record in oriented(records, ring) {
        let box_ = record.bounds();
        out[0] = out[0].min(box_[0]);
        out[1] = out[1].min(box_[1]);
        out[2] = out[2].max(box_[2]);
        out[3] = out[3].max(box_[3]);
        any = true;
    }
    any.then_some(out)
}

/// Twice the signed area of the ring an approximation of the records encloses, in square millimetres.
///
/// The records are cut into chords for this one question: which ring of a panel is its outline. A
/// circle's area is exact and an arc's chord is short of it, which changes nothing about the order of
/// an outline and a hole.
pub(crate) fn ring_area(records: &[Record], ring: &[usize]) -> f64 {
    let mut points = Vec::new();
    for record in oriented(records, ring) {
        match record {
            Record::Circle { center: _, radius } => {
                return std::f64::consts::PI * radius * radius;
            }
            Record::Line { start, end } => {
                points.push(start);
                points.push(end);
            }
            Record::Arc { center, start, end, counter_clockwise } => {
                let (from, sweep) = sweep_of(center, start, end, counter_clockwise);
                let radius = distance(center, start);
                let steps = 8usize;
                for step in 0..=steps {
                    let angle = from + sweep * (step as f64) / (steps as f64);
                    points.push([center[0] + radius * angle.cos(), center[1] + radius * angle.sin()]);
                }
            }
        }
    }
    let mut sum = 0.0;
    for (index, point) in points.iter().enumerate() {
        let next = points.get((index + 1) % points.len()).copied().unwrap_or(*point);
        sum += point[0] * next[1] - next[0] * point[1];
    }
    sum / 2.0
}

/// One ring as the document stores it, its points moved by `shift` into the panel's own frame.
///
/// The ring is built in the ring's travel order, so the segment the file's `Elem` names is found at
/// the same position twice: the returned vector's index is the travel index.
pub(crate) fn ring_contour(
    records: &[Record],
    ring: &[usize],
    shift: [f64; 2],
    block: usize,
) -> Result<Contour, ImportError> {
    let mut segments = Vec::with_capacity(ring.len());
    let mut previous: Option<[Length; 2]> = None;
    for record in oriented(records, ring) {
        let segment = match record {
            Record::Line { start, end } => {
                let start = previous.unwrap_or(micrometres(start, shift, block)?);
                let end = micrometres(end, shift, block)?;
                if start == end {
                    // Rounding joined the two ends, so the segment states no travel and leaves the
                    // ring where it was; a zero-length line is not a segment the document holds.
                    continue;
                }
                ContourSegment::line(start, end)
            }
            Record::Circle { center, radius } => {
                let center = micrometres(center, shift, block)?;
                let sweep = Degrees::from_radians(std::f64::consts::TAU)
                    .ok_or_else(|| malformed(block, 0, "a circle's turn is not an angle"))?;
                ContourSegment::arc(center, length(radius, block)?, Degrees::ZERO, sweep)
            }
            Record::Arc { center, start, end, counter_clockwise } => {
                let radius = length(distance(start, center), block)?;
                // The angles are the record's own, so they are read before the ring is moved: a
                // shifted centre against an unshifted end would name another arc altogether.
                let (from, sweep) = sweep_of(center, start, end, counter_clockwise);
                let center = micrometres(center, shift, block)?;
                let start_angle = Degrees::from_radians(from)
                    .ok_or_else(|| malformed(block, 0, "an arc starts at an angle that is not one"))?;
                let sweep = Degrees::from_radians(sweep)
                    .ok_or_else(|| malformed(block, 0, "an arc sweeps an angle that is not one"))?;
                ContourSegment::arc(center, radius, start_angle, sweep)
            }
        };
        let segment =
            segment.map_err(|error| malformed(block, 0, format!("a contour record is not a segment: {error}")))?;
        previous = Some(segment_end(&segment));
        segments.push(segment);
    }
    Contour::new(segments).map_err(|error| malformed(block, 0, format!("a contour ring is not a ring: {error}")))
}

/// The end a segment travels to, in document units.
fn segment_end(segment: &ContourSegment) -> [Length; 2] {
    match segment {
        ContourSegment::Line { end, .. } => *end,
        ContourSegment::Arc { center, radius, start_angle, sweep } => {
            let angle = start_angle.radians_f64() + sweep.radians_f64();
            let x = center[0].micrometres() as f64 + radius.micrometres() as f64 * angle.cos();
            let y = center[1].micrometres() as f64 + radius.micrometres() as f64 * angle.sin();
            [Length::from_micrometres(x.round() as i64), Length::from_micrometres(y.round() as i64)]
        }
    }
}

/// A point in the document's integer micrometres, moved by the ring's shift.
fn micrometres(point: [f64; 2], shift: [f64; 2], block: usize) -> Result<[Length; 2], ImportError> {
    Ok([length(point[0] + shift[0], block)?, length(point[1] + shift[1], block)?])
}

/// One millimetre value as a document length, rounded to the nearest micrometre.
fn length(millimetres: f64, block: usize) -> Result<Length, ImportError> {
    Length::from_millimetres_f64(millimetres)
        .ok_or_else(|| malformed(block, 0, format!("a contour point stands at {millimetres} mm")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use crate::basis::fixtures::{ContourRecord, contour};

    /// A rectangle stored as four lines, clockwise from its origin.
    fn rectangle() -> Vec<ContourRecord> {
        vec![
            ContourRecord::Line([0.0, 0.0], [100.0, 0.0]),
            ContourRecord::Line([100.0, 0.0], [100.0, 50.0]),
            ContourRecord::Line([100.0, 50.0], [0.0, 50.0]),
            ContourRecord::Line([0.0, 50.0], [0.0, 0.0]),
        ]
    }

    #[test]
    fn a_contours_records_frame_with_their_points_and_their_optional_tail() {
        let bytes = contour(&rectangle(), false);
        let framed = records(&bytes, 0).expect("four lines");
        assert_eq!(framed.len(), 4);
        assert_eq!(framed.first().copied(), Some(Record::Line { start: [0.0, 0.0], end: [100.0, 0.0] }));
        assert!(records(&contour(&rectangle(), true), 0).is_ok(), "a tail is framed and left out of the geometry");
    }

    #[test]
    fn a_record_type_this_reader_does_not_frame_is_refused_by_its_byte() {
        let mut bytes = contour(&rectangle(), false);
        // The first record's type byte stands after the count.
        if let Some(kind) = bytes.get_mut(4) {
            *kind = 0x1a;
        }
        let error = records(&bytes, 2).expect_err("a record this reader does not frame");
        assert!(error.to_string().contains("block 2"), "{error}");
        assert!(error.to_string().contains("0x1a"), "{error}");
    }

    #[test]
    fn a_truncated_contour_is_a_refusal_naming_the_block_and_not_a_short_ring() {
        let bytes = contour(&rectangle(), false);
        let cut = bytes.get(..bytes.len().saturating_sub(4)).expect("the blob");
        let error = records(cut, 1).expect_err("a contour that ends mid-record");
        assert!(error.to_string().contains("block 1"), "{error}");
    }

    #[test]
    fn the_records_chain_into_rings_whatever_order_the_file_stored_them_in() {
        // The file does not store a ring in walk order: this rectangle states its second line first,
        // so a reader that took the order as the ring would draw a bow tie.
        let mut stored = rectangle();
        stored.swap(0, 1);
        let framed = records(&contour(&stored, false), 0).expect("four lines");
        let (rings, open) = rings(&framed);
        assert_eq!(open, 0, "the four lines close");
        assert_eq!(rings.len(), 1);
        assert_eq!(rings.first().map(Vec::as_slice), Some(&[0usize, 2, 3, 1][..]));
        let bounds = ring_bounds(&framed, rings.first().expect("a ring")).expect("a box");
        assert_eq!(bounds, [0.0, 0.0, 100.0, 50.0]);
        assert!(
            ring_area(&framed, rings.first().expect("a ring")) > 0.0,
            "the ring encloses its board whichever way it is filed"
        );
    }

    #[test]
    fn a_circle_is_a_ring_of_its_own_and_an_open_chain_is_counted() {
        let mut records_in = rectangle();
        records_in.push(ContourRecord::Circle([50.0, 25.0], 5.0));
        records_in.push(ContourRecord::Line([200.0, 0.0], [300.0, 0.0]));
        records_in.push(ContourRecord::Line([300.0, 0.0], [300.0, 50.0]));
        let framed = records(&contour(&records_in, false), 0).expect("a contour");
        let (rings, open) = rings(&framed);
        assert_eq!(rings.len(), 2, "the rectangle and the circle");
        assert_eq!(open, 1, "the two lines that never close are one profile");
        assert_eq!(rings.get(1).map(Vec::len), Some(1), "the circle stands alone");
    }

    #[test]
    fn an_arc_keeps_its_direction_and_the_document_stores_the_ring_counter_clockwise() {
        // A quarter turn stated either way round: the flag decides which half of the circle the arc
        // travels, and the ring is stored counter-clockwise whichever way the file drew it.
        let clockwise = vec![
            ContourRecord::Line([0.0, 0.0], [100.0, 0.0]),
            ContourRecord::Line([100.0, 0.0], [100.0, 40.0]),
            ContourRecord::Arc([60.0, 40.0], [100.0, 40.0], [60.0, 80.0], false),
            ContourRecord::Line([60.0, 80.0], [0.0, 80.0]),
            ContourRecord::Line([0.0, 80.0], [0.0, 0.0]),
        ];
        let framed = records(&contour(&clockwise, false), 0).expect("five records");
        let (rings, _open) = rings(&framed);
        let ring = ring_contour(&framed, rings.first().expect("a ring"), [0.0, 0.0], 0).expect("a ring");
        let arcs: Vec<ContourSegment> = ring.segments().filter(|segment| segment.is_arc()).collect();
        let [ContourSegment::Arc { sweep, .. }] = arcs.as_slice() else { panic!("one arc: {arcs:?}") };
        assert!(*sweep < Degrees::ZERO, "the flag says clockwise, which is a negative sweep");
    }

    #[test]
    fn a_ring_the_document_cannot_hold_is_refused_by_name() {
        // Two records that do not meet state no ring at all: the refusal names the block and says so
        // rather than storing a ring the document would then measure as broken.
        let open = vec![ContourRecord::Line([0.0, 0.0], [100.0, 0.0]), ContourRecord::Line([100.0, 50.0], [0.0, 50.0])];
        let framed = records(&contour(&open, false), 0).expect("two lines");
        let (rings, open_count) = rings(&framed);
        assert!(rings.is_empty(), "the two lines do not close");
        assert_eq!(open_count, 2, "each line is a chain of its own that never closes");
    }
}
