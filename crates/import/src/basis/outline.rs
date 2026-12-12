//! A board's outline: the parametric panel our own features can draw, or the ring the file states.
//!
//! A Basis panel states its outline as a contour ring, and most of the corpus's rings are a plain
//! rectangle. That rectangle is what our *parametric* panel is — the nominal rectangle with corner
//! radii and chamfers, bowed edges and end bevels — so an imported board is born as one whenever our
//! own generator draws exactly the ring the file states (the owner's ruling of 2026-12-13, I6): a
//! board with a rounded corner is a nominal panel with a corner radius, not a shape whose every end
//! is a segment of its own.
//!
//! What decides it is the ring itself. The reader classifies every segment as **an edge of the
//! nominal rectangle** (a straight one, or a bowed one whose chord lies on the side) or **a corner
//! treatment** (a chamfer, whose line is not axis-aligned, or a radius, which is a quarter turn and
//! not a bowed side), reads the four sides and the four corners from them, and hands the candidate
//! to [`model::PanelOutline::ring_for`] to compare: the parametric panel is carried only when our own
//! features draw the file's ring back to the micrometre. Anything else — a notch, an L, an arc that
//! is neither a corner nor a bow — stays the ring the file drew.

use model::{
    Contour, ContourSegment, CornerFeature, CornerFeatureKind, EdgeBow, PanelNominalSize, PanelOutline, RectEdge,
    SegmentSource, VertexId,
};
use units::Length;

use crate::plan::PlannedEdge;

/// How far a point may stand from where a feature needs it and still be that feature, in millimetres.
///
/// The program writes four decimals of a millimetre and rounds its own corners, so a micrometre is
/// rounding and nothing else.
const TOLERANCE: f64 = 1.0e-3;

/// How far a regenerated ring may stand from the file's, in millimetres.
///
/// The document stores a ring in whole micrometres, so an arc's centre and radius are rounded and its
/// endpoints move by a few of them — a hundredth of a millimetre is two orders below any size a shop
/// cuts, and a treatment read wrongly moves a point by a millimetre or more.
const RING_TOLERANCE: f64 = 1.0e-2;

/// A point in the frame the ring was measured in, in millimetres.
type Point = [f64; 2];

/// The sides of the nominal rectangle in the order the panel draws them, counter-clockwise.
const CYCLE: [RectEdge; 4] = [RectEdge::Bottom, RectEdge::Right, RectEdge::Top, RectEdge::Left];

/// A board our parametric panel draws.
pub(crate) struct Parametric {
    /// The outline the panel is born with.
    pub(crate) outline: PanelOutline,
    /// The nominal rectangle's length and width.
    pub(crate) size: PanelNominalSize,
    /// The nominal rectangle's minimum corner, in the frame the ring was measured in: a bow may
    /// stand outside it, so the panel's own zero is this corner and not the ring's bounds.
    pub(crate) origin: Point,
}

/// One end of the board a band or a machining record can be anchored to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seat {
    /// The end itself: a rectangle's end, or the segment of the ring a shaped board was built from.
    pub(crate) edge: PlannedEdge,
    /// Where the end starts, in the panel's own frame, in millimetres.
    pub(crate) start: Point,
    /// Where it ends.
    pub(crate) end: Point,
}

/// The parametric panel a ring states, when our own features draw it back.
pub(crate) fn parametric(ring: &Contour) -> Option<Parametric> {
    let segments: Vec<ContourSegment> = ring.segments().collect();
    // Four sides and at most one treatment per corner.
    if segments.is_empty() || segments.len() > 8 {
        return None;
    }
    let mut edges: Vec<Option<(bool, f64, Option<f64>)>> = Vec::with_capacity(segments.len());
    for segment in &segments {
        edges.push(edge_of(*segment));
    }
    let sides: Vec<(usize, bool, f64, Option<f64>)> = edges
        .iter()
        .enumerate()
        .filter_map(|(at, edge)| edge.map(|(horizontal, line, bow)| (at, horizontal, line, bow)))
        .collect();
    if sides.len() != 4 {
        return None;
    }
    let horizontal: Vec<f64> =
        sides.iter().filter(|(_, is_horizontal, ..)| *is_horizontal).map(|(_, _, line, _)| *line).collect();
    let vertical: Vec<f64> =
        sides.iter().filter(|(_, is_horizontal, ..)| !*is_horizontal).map(|(_, _, line, _)| *line).collect();
    let (low_y, high_y) = pair(&horizontal)?;
    let (low_x, high_x) = pair(&vertical)?;
    let (length, width) = (high_x - low_x, high_y - low_y);
    let size =
        PanelNominalSize::new(Length::from_millimetres_f64(length)?, Length::from_millimetres_f64(width)?).ok()?;
    // The sides are the rectangle's four, in the ring's travel order — counter-clockwise, so
    // `Bottom`, `Right`, `Top`, `Left` is the only cycle they can make.
    let order: Vec<RectEdge> = sides
        .iter()
        .map(|(_, is_horizontal, line, _)| {
            if *is_horizontal {
                if (*line - low_y).abs() <= TOLERANCE { RectEdge::Bottom } else { RectEdge::Top }
            } else if (*line - low_x).abs() <= TOLERANCE {
                RectEdge::Left
            } else {
                RectEdge::Right
            }
        })
        .collect();
    let first = order.iter().position(|edge| *edge == RectEdge::Bottom)?;
    for (step, edge) in CYCLE.iter().enumerate() {
        if order.get((first + step) % 4).copied() != Some(*edge) {
            return None;
        }
    }

    // The four sides in the ring's travel order, each with the edge it is: from here on the walk
    // needs names, not coordinates.
    let named: Vec<(usize, RectEdge, f64, Option<f64>)> = (0..4)
        .map(|step| {
            let (at, _, line, bow) = *sides.get((first + step) % 4)?;
            Some((at, CYCLE[step], line, bow))
        })
        .collect::<Option<Vec<_>>>()?;
    let count = segments.len();
    let mut corner_features = Vec::with_capacity(4);
    let mut edge_bows = Vec::with_capacity(4);
    for step in 0..4 {
        let (at, edge, _, bow) = *named.get(step)?;
        if let Some(bow) = bow {
            edge_bows.push(EdgeBow::new(edge.id(), Length::from_millimetres_f64(bow)?).ok()?);
        }
        let (next_at, next_edge, next_line, _) = *named.get((step + 1) % 4)?;
        let (_, _, line, _) = *named.get(step)?;
        // The segments between this side and the next one are the treatments of the corner they
        // meet at; a corner with none is the sharp one.
        let corner = [2, 3, 4, 1].get(step).copied()?;
        let mut treatments = 0;
        let mut cursor = at;
        loop {
            cursor = (cursor + 1) % count;
            if cursor == next_at {
                break;
            }
            let feature = corner_feature(
                *segments.get(cursor)?,
                (edge == RectEdge::Bottom || edge == RectEdge::Top, line),
                (next_edge == RectEdge::Bottom || next_edge == RectEdge::Top, next_line),
            )?;
            corner_features.push(CornerFeature::new(VertexId::new(corner)?, feature).ok()?);
            treatments += 1;
            if treatments > 1 {
                return None;
            }
        }
    }
    let outline = PanelOutline::Rect { corner_features, edge_bows };
    // The file's ring, moved so that the nominal rectangle's corner is the panel's zero, has to be
    // the ring our own features draw: that is what makes this the parametric panel and not a shape
    // with the same bounds.
    let drawn = outline.ring_for(size).ok()?;
    let moved = moved(ring, [-low_x, -low_y])?;
    if !same_ring(&moved.to_geometry().ok()?, &drawn) {
        return None;
    }
    Some(Parametric { outline, size, origin: [low_x, low_y] })
}

/// The ends of a board, in the order its outline visits them.
///
/// A rectangle names its four ends — the stretches between its corner treatments — and a shaped
/// board names one end per segment of its ring. The list is the document's own: the model generates
/// the ring and the source of each segment, so an end is exactly what a band or a slot may name.
pub(crate) fn seats(outline: &PanelOutline, size: PanelNominalSize) -> Vec<Seat> {
    let Ok((drawn, sources)) = outline.ring_and_sources_for(size) else { return Vec::new() };
    let mut out = Vec::with_capacity(sources.len());
    for (position, (source, segment)) in sources.iter().zip(drawn.segments()).enumerate() {
        let (start, end) = (segment.start(), segment.end());
        if !start.is_finite() || !end.is_finite() {
            continue;
        }
        let (start, end) = ([start.x, start.y], [end.x, end.y]);
        let edge = match source {
            SegmentSource::Edge(edge) => PlannedEdge::End(*edge),
            SegmentSource::Ring(_) => PlannedEdge::Segment(position),
            SegmentSource::Corner(_) => continue,
        };
        out.push(Seat { edge, start, end });
    }
    out
}

/// One segment of the ring as the panel's own frame states it.
fn endpoints(segment: ContourSegment) -> Option<(Point, Point)> {
    let start = segment.start().ok()?.map(Length::millimetres_f64);
    let end = segment.end().ok()?.map(Length::millimetres_f64);
    (start[0].is_finite() && start[1].is_finite() && end[0].is_finite() && end[1].is_finite()).then_some((start, end))
}

/// The edge of the nominal rectangle a segment is: whether it is horizontal, its line, and the bow
/// it states (positive outward) or `None` for a straight edge.
///
/// An edge's chord is axis-aligned — a straight edge lies on the line, a bowed one starts and ends on
/// it — while a corner treatment runs between two edges and never is. That is the whole test, and it
/// is what tells a rounded corner from a bowed edge even though both are arcs.
fn edge_of(segment: ContourSegment) -> Option<(bool, f64, Option<f64>)> {
    let (start, end) = endpoints(segment)?;
    let horizontal = (start[1] - end[1]).abs() <= TOLERANCE;
    let vertical = (start[0] - end[0]).abs() <= TOLERANCE;
    if horizontal == vertical {
        return None;
    }
    let bow = match segment {
        ContourSegment::Line { .. } => None,
        ContourSegment::Arc { center, radius, start_angle, sweep } => {
            let center = center.map(Length::millimetres_f64);
            let radius = radius.millimetres_f64();
            // The bulge of the arc away from its chord, positive to the left of travel — which is
            // into the board, because the ring is stored counter-clockwise. A document sagitta bows
            // outward, so it is the negation of this one.
            let half = start_angle.radians_f64() + sweep.radians_f64() / 2.0;
            let middle = [center[0] + radius * half.cos(), center[1] + radius * half.sin()];
            let chord = [end[0] - start[0], end[1] - start[1]];
            let middle_of_chord = [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0];
            let to_middle = [middle[0] - middle_of_chord[0], middle[1] - middle_of_chord[1]];
            let length = chord[0].hypot(chord[1]);
            if length <= TOLERANCE {
                return None;
            }
            let bulge = (-chord[1] * to_middle[0] + chord[0] * to_middle[1]) / length;
            if !bulge.is_finite() || bulge.abs() <= TOLERANCE {
                return None;
            }
            Some(-bulge)
        }
    };
    Some((horizontal, if horizontal { start[1] } else { start[0] }, bow))
}

/// Two distinct coordinates, low and high.
fn pair(values: &[f64]) -> Option<(f64, f64)> {
    if values.len() != 2 {
        return None;
    }
    let first = values.first().copied()?;
    let second = values.get(1).copied()?;
    let (low, high) = if first < second { (first, second) } else { (second, first) };
    ((high - low).abs() > TOLERANCE).then_some((low, high))
}

/// The treatment a corner segment states: a chamfer's two setbacks, or a radius tangent to both edges.
///
/// The setbacks are measured from the nominal corner, which is where the two edges' lines cross — the
/// file's own segment starts and ends at them.
fn corner_feature(segment: ContourSegment, incoming: (bool, f64), outgoing: (bool, f64)) -> Option<CornerFeatureKind> {
    let (start, end) = endpoints(segment)?;
    let corner = match (incoming.0, outgoing.0) {
        (true, false) => [outgoing.1, incoming.1],
        (false, true) => [incoming.1, outgoing.1],
        _ => return None,
    };
    let setbacks = [distance(corner, start)?, distance(corner, end)?];
    match segment {
        ContourSegment::Line { .. } => {
            let incoming = Length::from_millimetres_f64(setbacks[0])?;
            let outgoing = Length::from_millimetres_f64(setbacks[1])?;
            if incoming.is_zero() || outgoing.is_zero() {
                return None;
            }
            Some(CornerFeatureKind::Chamfer { incoming, outgoing })
        }
        ContourSegment::Arc { radius, sweep, .. } => {
            let radius = radius.millimetres_f64();
            // A corner radius is a quarter turn tangent to both edges; any other arc is a shape of
            // its own and not a treatment this panel draws.
            if (sweep.radians_f64().abs() - std::f64::consts::FRAC_PI_2).abs() > TOLERANCE {
                return None;
            }
            if (setbacks[0] - radius).abs() > TOLERANCE || (setbacks[1] - radius).abs() > TOLERANCE {
                return None;
            }
            Some(CornerFeatureKind::Radius { radius: Length::from_millimetres_f64(radius)? })
        }
    }
}

/// The distance between two points, or `None` when it is not a number.
fn distance(from: Point, to: Point) -> Option<f64> {
    let length = (to[0] - from[0]).hypot(to[1] - from[1]);
    length.is_finite().then_some(length)
}

/// A ring moved by `by`, in the panel's own frame.
fn moved(ring: &Contour, by: [f64; 2]) -> Option<Contour> {
    let mut segments = Vec::with_capacity(ring.segments().count());
    for segment in ring.segments() {
        let moved = match segment {
            ContourSegment::Line { start, end } => ContourSegment::line(
                [shift(start[0], by[0])?, shift(start[1], by[1])?],
                [shift(end[0], by[0])?, shift(end[1], by[1])?],
            ),
            ContourSegment::Arc { center, radius, start_angle, sweep } => {
                ContourSegment::arc([shift(center[0], by[0])?, shift(center[1], by[1])?], radius, start_angle, sweep)
            }
        };
        segments.push(moved.ok()?);
    }
    Contour::new(segments).ok()
}

/// One coordinate moved by `by` and rounded to the document's micrometre.
fn shift(value: Length, by: f64) -> Option<Length> {
    Length::from_millimetres_f64(value.millimetres_f64() + by)
}

/// Whether two rings are the same shape, segment for segment.
///
/// Two segments with the same ends and the same middle are the same segment: an arc through three
/// points is one arc, so a bow that bulges the other way is caught here.
fn same_ring(left: &geom::Contour, right: &geom::Contour) -> bool {
    let (left, right) = (left.segments(), right.segments());
    if left.len() != right.len() {
        return false;
    }
    let same = |offset: usize| {
        left.iter().zip(right.iter().cycle().skip(offset)).all(|(one, other)| {
            one.start().distance(other.start()) <= RING_TOLERANCE
                && one.end().distance(other.end()) <= RING_TOLERANCE
                && one.point_at(0.5).zip(other.point_at(0.5)).is_some_and(|(a, b)| a.distance(b) <= RING_TOLERANCE)
        })
    };
    // A ring starts at whatever segment the file wrote first, so the same shape is the same ring
    // whatever its rotation.
    (0..left.len()).any(same)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn point(at: [f64; 2]) -> [Length; 2] {
        [Length::from_millimetres_f64(at[0]).expect("x"), Length::from_millimetres_f64(at[1]).expect("y")]
    }

    fn line(from: [f64; 2], to: [f64; 2]) -> ContourSegment {
        ContourSegment::line(point(from), point(to)).expect("a line")
    }

    fn rectangle(length: f64, width: f64) -> Contour {
        Contour::new(vec![
            line([0.0, 0.0], [length, 0.0]),
            line([length, 0.0], [length, width]),
            line([length, width], [0.0, width]),
            line([0.0, width], [0.0, 0.0]),
        ])
        .expect("a ring")
    }

    #[test]
    fn a_plain_rectangle_is_the_nominal_one() {
        let found = parametric(&rectangle(300.0, 200.0)).expect("a rectangle is a parametric panel");
        assert_eq!(found.size.length(), Length::from_millimetres(300).expect("300 mm"));
        assert_eq!(found.size.width(), Length::from_millimetres(200).expect("200 mm"));
        match found.outline {
            PanelOutline::Rect { corner_features, edge_bows } => {
                assert!(corner_features.is_empty() && edge_bows.is_empty());
            }
            PanelOutline::Contour { .. } => panic!("a rectangle is not a ring"),
        }
        assert_eq!(found.origin, [0.0, 0.0]);
    }

    #[test]
    fn a_generated_panel_is_recognised_from_its_own_ring() {
        // The strongest test there is: whatever our own features draw, the reader has to read back
        // as the same features — a radius, a chamfer of two different setbacks and a bowed edge.
        let radius = CornerFeature::new(
            VertexId::new(2).expect("corner 2"),
            CornerFeatureKind::Radius { radius: Length::from_millimetres(20).expect("20 mm") },
        )
        .expect("a radius");
        let chamfer = CornerFeature::new(
            VertexId::new(4).expect("corner 4"),
            CornerFeatureKind::Chamfer {
                incoming: Length::from_millimetres(10).expect("10 mm"),
                outgoing: Length::from_millimetres(25).expect("25 mm"),
            },
        )
        .expect("a chamfer");
        let bow = EdgeBow::new(RectEdge::Right.id(), Length::from_millimetres(6).expect("6 mm")).expect("a bow");
        let outline = PanelOutline::Rect { corner_features: vec![radius, chamfer], edge_bows: vec![bow] };
        let size = PanelNominalSize::new(
            Length::from_millimetres(300).expect("300 mm"),
            Length::from_millimetres(200).expect("200 mm"),
        )
        .expect("a size");
        let drawn = outline.ring_for(size).expect("the panel draws its ring");
        // The geometry layer is turned back into the document's own ring, which is what a file's
        // contour is: the reader never sees the geometry layer.
        let ring = Contour::new(
            drawn
                .segments()
                .iter()
                .map(|segment| ContourSegment::from_geom(*segment))
                .collect::<Result<Vec<_>, _>>()
                .expect("segments"),
        )
        .expect("a ring");
        let found = parametric(&ring).expect("our own ring reads back as the panel it came from");
        assert_eq!(found.size, size);
        match &found.outline {
            PanelOutline::Rect { corner_features, edge_bows } => {
                assert_eq!(corner_features, outline.corner_features());
                assert_eq!(edge_bows, outline.edge_bows());
            }
            PanelOutline::Contour { .. } => panic!("a parametrically drawn panel is not a ring"),
        }
        // The ends are the model's own: four stretches between the treatments, in travel order.
        assert_eq!(seats(&found.outline, size).len(), 4, "one end per side");
        assert!(matches!(seats(&found.outline, size)[0].edge, PlannedEdge::End(_)));
    }

    #[test]
    fn a_shape_with_a_notch_is_not_a_parametric_panel() {
        // A notch is not a corner treatment: a board with one keeps the ring the file drew.
        let notched = Contour::new(vec![
            line([0.0, 0.0], [40.0, 0.0]),
            line([40.0, 0.0], [40.0, 8.0]),
            line([40.0, 8.0], [60.0, 8.0]),
            line([60.0, 8.0], [60.0, 0.0]),
            line([60.0, 0.0], [100.0, 0.0]),
            line([100.0, 0.0], [100.0, 20.0]),
            line([100.0, 20.0], [0.0, 20.0]),
            line([0.0, 20.0], [0.0, 0.0]),
        ])
        .expect("a ring");
        assert!(parametric(&notched).is_none(), "a notch is a shape, not a treatment");
    }

    #[test]
    fn a_corner_arc_that_is_not_tangent_is_not_a_radius() {
        // A corner radius touches both edges one radius from the corner; an arc that meets them at
        // two different distances is a shape of its own and keeps the ring.
        let arc = ContourSegment::arc(
            point([90.0, 15.0]),
            Length::from_millimetres_f64(11.180_339_988_749_895).expect("the radius through both ends"),
            units::Degrees::from_radians((-5.0f64).atan2(10.0)).expect("start angle"),
            units::Degrees::from_radians(std::f64::consts::PI).expect("a half turn"),
        )
        .expect("an arc");
        let odd = Contour::new(vec![
            line([0.0, 0.0], [100.0, 0.0]),
            line([100.0, 0.0], [100.0, 10.0]),
            arc,
            line([80.0, 20.0], [0.0, 20.0]),
            line([0.0, 20.0], [0.0, 0.0]),
        ])
        .expect("a ring");
        assert!(parametric(&odd).is_none(), "an arc that is not tangent to both edges is not a radius");
    }
}
