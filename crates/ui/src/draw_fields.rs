//! The numbers of the point a drawing tool is placing, and the point they place.
//!
//! A sketch point is not one number: a line has a length and an angle, a rectangle a width and a
//! height on their own sides, a circle a radius or a diameter, an arc drawn from its start, end and
//! radius one radius measured from that start. This module answers one question per frame — *what
//! would the next click place, and which plates name it?* — for every drawing tool, so the shell
//! only maps work-plane points to the screen and hands the numbers to
//! [`FieldSet`](crate::FieldSet).
//!
//! A node being moved measures the same pair as a segment being drawn: the length from where the
//! node was and the angle from `+X` of the node's own plane ([`PointState::moved`]). The old
//! position is the anchor, its dashed chord is the construction line and the arc's radius is the
//! distance moved, so a moved corner is read with the grammar of a placed point (ADR 0129).
//!
//! The pointer drives every number, and a number the person typed replaces the one the pointer
//! gives: [`PointState::live`] reads what the pointer alone produces, [`PointState::placed`] reads
//! the same with every lock of a [`FieldSet`] applied, so a typed length survives a snap and a
//! typed `0` is an ordinary locked number; emptying the plate is what gives the parameter back.
//!
//! **Half a turn per side.** A segment's angle is read from one end of the X axis: the upper
//! half-plane reads from +X, the lower one from −X, so the plate shows at most half a turn and the
//! guide arc keeps its side until the sweep passes 180 degrees (ADR 0134). The sweep is signed —
//! positive counter-clockwise. A typed number is a direction from +X, so a value above 180 flips the
//! reference to −X, which is the same rule read the other way round.
//!
//! It writes nothing: a draft is view state and the commit is one `object.path.create` elsewhere.
//!
//! Changes when: a drawing tool's numbers, the smaller-angle rule or a stage's guides change.

use core::f64::consts::PI;

use geom::DVec2;
use model::MAX_CONTOUR_COORDINATE;
use units::Length;

use crate::draw::{DrawDraft, DrawTool};
use crate::point_fields::{FieldParam, FieldRow, FieldSet};

/// The largest coordinate a drawing point may name, in millimetres.
const MAX_COORDINATE_MM: f64 = MAX_CONTOUR_COORDINATE.micrometres() as f64 / 1_000.0;

/// Which end of the X axis an angle is read from: the nearer one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XEnd {
    /// The positive end, `+X`.
    Plus,
    /// The negative end, `−X`.
    Minus,
}

impl XEnd {
    /// The direction of the end, in radians from +X, counter-clockwise.
    pub fn radians(self) -> f64 {
        if self == Self::Plus { 0.0 } else { PI }
    }
}

/// An angle as a sketch shows it: the nearer X end and the short sweep from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SketchAngle {
    /// The end of the X axis the sweep is read from.
    pub end: XEnd,
    /// The sweep from that end to the segment, in degrees; positive is counter-clockwise.
    pub sweep: f64,
}

impl SketchAngle {
    /// The number a plate shows: the smaller angle, in degrees, never negative.
    pub fn shown(self) -> f64 {
        self.sweep.abs()
    }

    /// The direction the sweep ends at, in radians from +X, counter-clockwise.
    pub fn direction(self) -> f64 {
        self.end.radians() + self.sweep.to_radians()
    }

    /// The direction halfway along the sweep, in radians: where the angle's plate sits.
    pub fn middle(self) -> f64 {
        self.end.radians() + self.sweep.to_radians() / 2.0
    }
}

/// The angle a direction shows: a sweep from one end of the X axis, never over half a turn.
///
/// The end is chosen by the half-plane the direction lies in — the upper one reads from `+X`, the
/// lower one from `−X` — so the auxiliary arc and its number keep one side until the sweep passes
/// 180, and a pointer that wobbles across the vertical axis does not make the guide jump to the
/// other end at 90 (ADR 0134). A zero vector has no direction and reads as `0` from `+X`, which is
/// the one place a sketch falls back to a direction the pointer did not name.
pub fn sketch_angle(vector: DVec2) -> SketchAngle {
    let degrees = vector.y.atan2(vector.x).to_degrees();
    if (0.0..=180.0).contains(&degrees) {
        SketchAngle { end: XEnd::Plus, sweep: degrees }
    } else {
        // Below `+X`: read from `−X`, which brings the angle back into (0, 180).
        SketchAngle { end: XEnd::Minus, sweep: if degrees < 0.0 { degrees + 180.0 } else { degrees - 180.0 } }
    }
}

/// One plate of the point being placed: the number, and the work-plane point it sits beside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointRow {
    /// The parameter the plate edits.
    pub param: FieldParam,
    /// The live number, in the parameter's own unit.
    pub value: f64,
    /// The point of the work plane the plate belongs to, in millimetres.
    pub anchor: DVec2,
}

/// The reference guide: the X end the angle is read from and the sweep to the pointer.
///
/// The radius of both the axis and the arc is the length of the segment being placed, so the guide
/// is the same size as the thing it measures (ADR 0127). The guide is geometry of the work plane,
/// not of the screen: [`Reference::samples`] gives the points the tool projects with its camera, so
/// a plane seen at an angle draws the ellipse it really is (ADR 0133).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reference {
    /// The point the axis starts at, in work-plane millimetres.
    pub anchor: DVec2,
    /// The radius of the axis and of the arc, in millimetres.
    pub radius: f64,
    /// The direction of the X end, in radians from +X, counter-clockwise.
    pub from: f64,
    /// The direction being placed, in radians from +X, counter-clockwise.
    pub to: f64,
}

impl Reference {
    /// The axis and the sweep as work-plane points: the axis is its two ends, the sweep is a
    /// polyline of one sample per degree of the short turn.
    ///
    /// The samples are in the plane, so a caller that projects each of them sees the axis point the
    /// way the view turns it and the arc as the ellipse the plane projects to. One sample per degree
    /// follows any projected curve at a screen size the viewport can show.
    pub fn samples(self) -> (Vec<DVec2>, Vec<DVec2>) {
        if !self.anchor.is_finite()
            || !self.radius.is_finite()
            || self.radius <= 0.0
            || !self.from.is_finite()
            || !self.to.is_finite()
        {
            return (Vec::new(), Vec::new());
        }
        let reach = |angle: f64| self.anchor + DVec2::new(angle.cos(), angle.sin()) * self.radius;
        let sweep = self.to - self.from;
        let steps = sweep_steps(sweep);
        let mut arc = Vec::with_capacity(steps.saturating_add(1));
        for step in 0..=steps {
            let fraction = step as f64 / steps as f64;
            arc.push(reach(self.from + sweep * fraction));
        }
        (vec![self.anchor, reach(self.from)], arc)
    }
}

/// How many segments a sweep is sampled into: one per degree, bounded at both ends.
fn sweep_steps(sweep: f64) -> usize {
    const MIN_STEPS: usize = 8;
    const MAX_STEPS: usize = 360;
    if !sweep.is_finite() {
        return MIN_STEPS;
    }
    let degrees = sweep.abs().to_degrees();
    if !degrees.is_finite() {
        return MIN_STEPS;
    }
    (degrees.ceil() as usize).clamp(MIN_STEPS, MAX_STEPS)
}

/// The point the next click would place, with the plates and guides that name it.
#[derive(Clone, Debug, PartialEq)]
pub struct PointState {
    /// The point itself, in whole micrometres: what a click places.
    pub point: [Length; 2],
    /// The same point on the work plane, in millimetres.
    pub at: DVec2,
    /// The plates, in the order the tool declares them.
    pub rows: Vec<PointRow>,
    /// The chord being measured, when the figure has a second fixed point to measure from.
    pub construction: Option<[DVec2; 2]>,
    /// The lines the figure is built against: the two lines of a corner, drawn past the clicks that
    /// named them. Every other tool has none.
    pub legs: Vec<[DVec2; 2]>,
    /// The X axis and the sweep the angle is read from.
    pub reference: Option<Reference>,
}

/// The measurement the next point of a tool is read from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// The point itself: X and Y.
    Position,
    /// A length and an angle from the anchor.
    Segment,
    /// A direction from the anchor and nothing else: the point's distance is not a number the figure
    /// reads, so only the angle is a plate (ADR 0131).
    Direction,
    /// A rectangle's two sides from the anchor: `centred` when the anchor is its middle.
    Sides { centred: bool },
    /// A radius from the anchor, and the direction of the rim point when `turned`.
    Radius { turned: bool },
    /// A diameter from the anchor: the rim point stands half of it away.
    Diameter,
    /// The apothem of a circumscribed polygon: the distance from the anchor to a side, with the
    /// direction of that side's midpoint.
    Apothem,
    /// A rectangle standing on a base edge `base` long: the height square to it, on the pointer's side.
    Rise { base: f64 },
    /// A direction at a radius the earlier point fixed.
    Sweep { radius: f64 },
    /// The centre of a circle tangent to two lines, named by the pointer on the wedge's bisector.
    ///
    /// `first` and `second` are the two legs from the corner the lines meet at, so the wedge the
    /// pointer is in chooses its own bisector and the radius is the distance from the centre it
    /// places to either line.
    Tangent { first: DVec2, second: DVec2 },
}

/// What the next point of `draft` measures, and where it is measured from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stage {
    /// The work-plane point the numbers are measured from, in millimetres.
    anchor: DVec2,
    /// The numbers the point takes.
    shape: Shape,
    /// The angle the rectangle's sides are turned to, in radians; zero for every other shape.
    turn: f64,
    /// The side count of the polygon being built, on the stage that shapes it.
    ///
    /// The count is the figure's own number rather than the point's: the plate writes the draft, so it
    /// is carried here and not read back out of the placed point.
    sides: Option<u32>,
}

impl PointState {
    /// What the pointer alone places at the running draft's next point.
    pub fn live(draft: &DrawDraft, pointer: DVec2) -> Option<Self> {
        Self::measure(draft, pointer, None)
    }

    /// What the plates place: the pointer with every number the person typed in its place.
    pub fn placed(draft: &DrawDraft, pointer: DVec2, fields: &FieldSet) -> Option<Self> {
        Self::measure(draft, pointer, Some(fields))
    }

    /// The point a moved node takes: the delta from where it was, as a length and an angle.
    ///
    /// `anchor` is the node's old position in its own plane, so the numbers are what the person
    /// moved it by rather than where it landed: `Length` runs from the old position and `Angle` is
    /// a direction from `+X`, read with the smaller-angle rule. `fields` applies the typed locks and
    /// `None` reads the pointer alone. The chord from the old position to the point is the
    /// construction line, exactly as it is for the chord of an arc (ADR 0127, 0129).
    pub fn moved(anchor: DVec2, pointer: DVec2, fields: Option<&FieldSet>) -> Option<Self> {
        let mut state =
            Self::at_stage(Stage { anchor, shape: Shape::Segment, turn: 0.0, sides: None }, pointer, fields)?;
        state.construction = Some([anchor, state.at]);
        Some(state)
    }

    /// The point `draft` would place with `pointer`, and the plates that name it.
    fn measure(draft: &DrawDraft, pointer: DVec2, fields: Option<&FieldSet>) -> Option<Self> {
        let stage = stage(draft, pointer)?;
        let mut state = Self::at_stage(stage, pointer, fields)?;
        state.construction = construction(draft, state.at);
        state.legs = legs(draft, state.at);
        Some(state)
    }

    /// The point one stage places, and the plates and the reference that name it.
    fn at_stage(stage: Stage, pointer: DVec2, fields: Option<&FieldSet>) -> Option<Self> {
        let read = |param: FieldParam, live: f64| -> f64 {
            match fields {
                Some(fields) if fields.is_locked(param) => fields.value(param).unwrap_or(live),
                _ => live,
            }
        };
        let locked = |param: FieldParam| fields.is_some_and(|fields| fields.is_locked(param));
        let mut rows = Vec::new();
        let mut reference = None;
        let at = match stage.shape {
            Shape::Position => {
                let at = DVec2::new(read(FieldParam::X, pointer.x), read(FieldParam::Y, pointer.y));
                rows.push(PointRow { param: FieldParam::X, value: at.x, anchor: at });
                rows.push(PointRow { param: FieldParam::Y, value: at.y, anchor: at });
                at
            }
            Shape::Segment | Shape::Direction | Shape::Sweep { .. } => {
                let offset = pointer - stage.anchor;
                // A typed angle is a direction from +X; an untyped one is the pointer's own.
                let (direction, angle) = if locked(FieldParam::Angle) {
                    let typed = from_degrees(read(FieldParam::Angle, 0.0));
                    (typed, sketch_angle(typed))
                } else {
                    (offset, sketch_angle(offset))
                };
                // A direction is the one stage whose length the figure does not read: typing it would
                // move a construction point and change nothing, so it has no plate and keeps the
                // pointer's own distance (ADR 0131).
                let length = match stage.shape {
                    Shape::Sweep { radius } => radius,
                    Shape::Direction => offset.length(),
                    _ => read(FieldParam::Length, offset.length()),
                };
                let at = stage.anchor + unit_or_x(direction) * length;
                if matches!(stage.shape, Shape::Segment) {
                    rows.push(PointRow {
                        param: FieldParam::Length,
                        value: length,
                        anchor: stage.anchor + (at - stage.anchor) / 2.0,
                    });
                }
                rows.push(PointRow {
                    param: FieldParam::Angle,
                    value: angle.shown(),
                    anchor: arc_anchor(stage.anchor, length, angle),
                });
                reference = Some(Reference {
                    anchor: stage.anchor,
                    radius: length,
                    from: angle.end.radians(),
                    to: angle.direction(),
                });
                at
            }
            Shape::Sides { centred } => {
                let local = to_local(pointer - stage.anchor, stage.turn);
                let sign_x = if local.x < 0.0 { -1.0 } else { 1.0 };
                let sign_y = if local.y < 0.0 { -1.0 } else { 1.0 };
                let live = |extent: f64| if centred { 2.0 * extent.abs() } else { extent.abs() };
                let width = read(FieldParam::Width, live(local.x));
                let height = read(FieldParam::Height, live(local.y));
                // A typed size keeps the quadrant the pointer is in: the corner (or the half
                // extents) is the typed number on the pointer's side of the anchor.
                let reach = if centred {
                    DVec2::new(width / 2.0 * sign_x, height / 2.0 * sign_y)
                } else {
                    DVec2::new(width * sign_x, height * sign_y)
                };
                let at = stage.anchor + to_world(reach, stage.turn);
                // The plates sit at the outer midpoint of their own side, so each number is beside
                // the edge it measures.
                let side = if centred { 0.0 } else { 0.5 };
                let width_row = DVec2::new(reach.x * side, reach.y);
                let height_row = DVec2::new(reach.x, reach.y * side);
                rows.push(PointRow {
                    param: FieldParam::Width,
                    value: width,
                    anchor: stage.anchor + to_world(width_row, stage.turn),
                });
                rows.push(PointRow {
                    param: FieldParam::Height,
                    value: height,
                    anchor: stage.anchor + to_world(height_row, stage.turn),
                });
                at
            }
            Shape::Diameter => {
                let offset = pointer - stage.anchor;
                let direction = unit_or_x(offset);
                let diameter = read(FieldParam::Diameter, offset.length() * 2.0);
                let at = stage.anchor + direction * (diameter / 2.0);
                // The plate sits on the radius line, halfway out, exactly where the radius plate of
                // the same circle would sit: the number is the whole diameter, its place is the
                // stretch the pointer is drawing.
                rows.push(PointRow {
                    param: FieldParam::Diameter,
                    value: diameter,
                    anchor: stage.anchor + direction * (diameter / 4.0),
                });
                at
            }
            // A circumscribed polygon is read exactly like an inscribed one with the number the person
            // types moved onto the side: the click is the distance to a side, and its direction is the
            // side's midpoint, so the plate and the guide are the radius pair with another term.
            Shape::Apothem => {
                let offset = pointer - stage.anchor;
                let apothem = read(FieldParam::Apothem, offset.length());
                let direction =
                    if locked(FieldParam::Rotation) { from_degrees(read(FieldParam::Rotation, 0.0)) } else { offset };
                let rim = unit_or_x(direction);
                let at = stage.anchor + rim * apothem;
                rows.push(PointRow {
                    param: FieldParam::Apothem,
                    value: apothem,
                    anchor: stage.anchor + rim * (apothem / 2.0),
                });
                let angle = sketch_angle(direction);
                rows.push(PointRow {
                    param: FieldParam::Rotation,
                    value: degrees_or_zero(direction),
                    anchor: arc_anchor(stage.anchor, apothem, angle),
                });
                reference = Some(Reference {
                    anchor: stage.anchor,
                    radius: apothem,
                    from: angle.end.radians(),
                    to: angle.direction(),
                });
                at
            }
            // A rectangle on a base edge has its width already: the edge was clicked. Only the height
            // is left, and it is measured square to the edge on the side the pointer is on.
            Shape::Rise { base } => {
                let local = to_local(pointer - stage.anchor, stage.turn);
                let sign = if local.y < 0.0 { -1.0 } else { 1.0 };
                let height = read(FieldParam::Height, local.y.abs());
                let reach = DVec2::new(base, height * sign);
                let at = stage.anchor + to_world(reach, stage.turn);
                rows.push(PointRow {
                    param: FieldParam::Height,
                    value: height,
                    anchor: stage.anchor + to_world(DVec2::new(base / 2.0, reach.y), stage.turn),
                });
                at
            }
            Shape::Radius { turned } => {
                let offset = pointer - stage.anchor;
                let radius = read(FieldParam::Radius, offset.length());
                let direction = if turned && locked(FieldParam::Rotation) {
                    from_degrees(read(FieldParam::Rotation, 0.0))
                } else {
                    offset
                };
                let rim = unit_or_x(direction);
                let at = stage.anchor + rim * radius;
                rows.push(PointRow {
                    param: FieldParam::Radius,
                    value: radius,
                    anchor: stage.anchor + rim * (radius / 2.0),
                });
                if turned {
                    let angle = sketch_angle(direction);
                    rows.push(PointRow {
                        param: FieldParam::Rotation,
                        value: degrees_or_zero(direction),
                        anchor: arc_anchor(stage.anchor, radius, angle),
                    });
                    reference = Some(Reference {
                        anchor: stage.anchor,
                        radius,
                        from: angle.end.radians(),
                        to: angle.direction(),
                    });
                }
                at
            }
            // A circle tangent to two lines is read from the corner: the pointer names the centre on
            // the bisector of the wedge it is in, and the plate names the radius, the distance from
            // that centre to either line. The plate sits halfway from the centre to the point the
            // circle touches, where the radius of any circle is read.
            Shape::Tangent { first, second } => {
                let reach = pointer - stage.anchor;
                let wedge = Wedge::at(first, second, reach)?;
                let radius = read(FieldParam::Radius, reach.dot(wedge.bisector) * wedge.half.sin());
                let at = stage.anchor + wedge.bisector * (radius / wedge.half.sin());
                let touch = stage.anchor + wedge.first * (radius / wedge.half.tan());
                rows.push(PointRow { param: FieldParam::Radius, value: radius, anchor: at + (touch - at) / 2.0 });
                at
            }
        };
        // The side count belongs to the figure, not to the point: it is on every stage of a polygon and
        // its plate writes the draft, so the number of sides is one value however many clicks the
        // method takes (ADR 0131).
        if let Some(sides) = stage.sides {
            rows.push(PointRow { param: FieldParam::Sides, value: f64::from(sides), anchor: stage.anchor });
        }
        Some(Self { point: to_lengths(at)?, at, construction: None, legs: Vec::new(), rows, reference })
    }
}

/// The chord a figure draws, when it has one to measure from.
///
/// An arc's chord is its start to the point being placed, and a pending arc's chord is the segment
/// it will close: both are a second fixed point the person can see the number against (ADR 0127).
///
/// A three-point arc draws that chord on both of its clicks: the start anchors every stage, so the
/// length plate measures a line from the very first point, and the arc that would stand under it
/// does not exist yet when the through point is being placed (X51).
fn construction(draft: &DrawDraft, at: DVec2) -> Option<[DVec2; 2]> {
    let start = draft.points().first().map(|point| plane_point(*point))?;
    let end = draft.points().get(1).map(|point| plane_point(*point));
    // The chord of an arc drawn from its radius, and the base edge of a rectangle drawn on one, are
    // fixed by the two clicks: the third stage measures its number against that line rather than
    // against the pointer (ADR 0127).
    if matches!(draft.tool(), DrawTool::ArcByRadius | DrawTool::RectangleTilted) {
        return match end {
            Some(end) if draft.points().len() == 2 => Some([start, end]),
            _ => None,
        };
    }
    let chord = match draft.tool() {
        // One click or two: the arc's start is the anchor of every stage, so the chord runs to the
        // point this click would place in both of them.
        DrawTool::Arc => !draft.points().is_empty(),
        DrawTool::Polyline => draft.pending_arc().is_some(),
        _ => false,
    };
    chord.then_some([start, at])
}

/// The wedge two crossing lines bound on the pointer's side: the leg its sweep starts from, its
/// bisector and half its angle.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wedge {
    /// The unit direction of the bounding leg the sweep starts from.
    first: DVec2,
    /// The unit direction of the internal bisector.
    bisector: DVec2,
    /// Half the angle between the two bounds, in radians.
    half: f64,
}

impl Wedge {
    /// The wedge two crossing lines bound which holds `reach`, or `None` when the pointer names no
    /// wedge.
    ///
    /// Two lines cross in four wedges and the pointer says which one the circle is built in: each leg
    /// is signed to the pointer's side, and the pair whose counter-clockwise sweep holds the pointer
    /// is the wedge. A pointer on the corner itself names no side, and two legs on one line leave no
    /// wedge to hold anything.
    fn at(first: DVec2, second: DVec2, reach: DVec2) -> Option<Self> {
        let first = unit_or_x(first);
        let second = unit_or_x(second);
        if reach.length() <= 0.0 {
            return None;
        }
        // A wedge is named by the pair of rays that bound it *and the order they are swept in*: a pair
        // spans one wedge counter-clockwise and the rest of the turn the other way, so each pair is
        // read in both orders and only the sweep under half a turn is a wedge.
        for (sign_first, sign_second) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            let start = first * sign_first;
            let end = second * sign_second;
            for (start, end) in [(start, end), (end, start)] {
                let sweep = cross(start, end);
                if sweep <= 0.0 || cross(start, reach) < 0.0 || cross(reach, end) < 0.0 {
                    continue;
                }
                return Some(Self {
                    first: start,
                    bisector: unit_or_x(start + end),
                    half: sweep.atan2(start.dot(end)) / 2.0,
                });
            }
        }
        None
    }
}

/// The crossing product of two plane vectors: positive when `b` is counter-clockwise from `a`.
fn cross(a: DVec2, b: DVec2) -> f64 {
    a.x * b.y - a.y * b.x
}

/// The lines a figure is built against: the two lines of a tangent circle's corner.
///
/// They are the clicks the person has already placed plus, while the second line is being named, the
/// direction under the pointer. Each runs past the point that named it, so the line reads as a line
/// and the circle that follows can leave the wedge on either side of the click. Every other tool
/// has none.
fn legs(draft: &DrawDraft, at: DVec2) -> Vec<[DVec2; 2]> {
    if draft.tool() != DrawTool::CircleTangent {
        return Vec::new();
    }
    let points = draft.points();
    let Some(corner) = points.first().copied().map(plane_point) else {
        return Vec::new();
    };
    // Both lines are fixed once the corner and a point on each are placed; until then the line being
    // named is the one the pointer is on.
    let live = (points.len() < 3).then_some(at);
    let mut rays = Vec::new();
    for point in points.iter().skip(1).copied().map(plane_point).chain(live) {
        let direction = point - corner;
        let length = direction.length();
        if !length.is_finite() || length <= 0.0 {
            continue;
        }
        rays.push([corner, corner + direction / length * (length * 1.5)]);
    }
    rays
}

/// What the next point of `draft` measures, or `None` when the tool takes no further point.
fn stage(draft: &DrawDraft, pointer: DVec2) -> Option<Stage> {
    let points = draft.points();
    let Some(first) = points.first().copied().map(plane_point) else {
        // Before the first click there is nothing to measure from: the point is X and Y of itself.
        return Some(Stage { anchor: pointer, shape: Shape::Position, turn: 0.0, sides: None });
    };
    let last = draft.last_end().map(plane_point).unwrap_or(first);
    let (anchor, shape, turn) = match draft.tool() {
        // A line, however its pair is named, is a length and an angle from its start.
        DrawTool::Line | DrawTool::LineByAngle | DrawTool::Polyline => (last, Shape::Segment, 0.0),
        // The chord of a three-point arc runs from its start, so the angle has a fixed reference
        // and the chord can be drawn as a construction line.
        DrawTool::Arc => (first, Shape::Segment, 0.0),
        DrawTool::ArcFromCenter => {
            if let Some(start) = points.get(1).copied().map(plane_point) {
                (first, Shape::Sweep { radius: (start - first).length() }, 0.0)
            } else {
                (first, Shape::Segment, 0.0)
            }
        }
        // The third click of an arc-by-radius names its radius, measured from the arc's start, and
        // the side of the chord its centre sits on: the radius plate is the one a circle takes.
        DrawTool::ArcByRadius => {
            if points.len() >= 2 {
                (first, Shape::Radius { turned: false }, 0.0)
            } else {
                (first, Shape::Segment, 0.0)
            }
        }
        DrawTool::Rectangle => (first, Shape::Sides { centred: false }, 0.0),
        DrawTool::RectangleFromCenter => (first, Shape::Sides { centred: true }, 0.0),
        // The second click of a directed rectangle only names an axis, so the stage takes the angle and
        // not a length; the third reads the two sides in the frame that axis turns.
        DrawTool::RectangleFromCenterDirected => {
            if let Some(direction) = points.get(1).copied().map(plane_point) {
                let axis = direction - first;
                (first, Shape::Sides { centred: true }, axis.y.atan2(axis.x))
            } else {
                (first, Shape::Direction, 0.0)
            }
        }
        // A base edge is the width already: the next click is only the height, square to the edge the
        // person drew, on the side the pointer is on.
        DrawTool::RectangleTilted => {
            if let Some(end) = points.get(1).copied().map(plane_point) {
                let edge = end - first;
                (first, Shape::Rise { base: edge.length() }, edge.y.atan2(edge.x))
            } else {
                (first, Shape::Segment, 0.0)
            }
        }
        DrawTool::Circle => (first, Shape::Radius { turned: false }, 0.0),
        DrawTool::CircleDiameter => (first, Shape::Diameter, 0.0),
        // A sphere is read exactly as the circle it is built around: the plate names the radius
        // (or the diameter) of the round, and the phantom stands the ball on it (ADR 0139).
        DrawTool::Sphere | DrawTool::Cone => (first, Shape::Radius { turned: false }, 0.0),
        DrawTool::SphereDiameter | DrawTool::ConeDiameter => (first, Shape::Diameter, 0.0),
        // Every point of a three-point circle rings the same way: each is a distance and an angle
        // from the one before it. A sphere or a cone through three points is the same ring.
        DrawTool::CircleThreePoints | DrawTool::SphereThreePoints | DrawTool::ConeThreePoints => {
            (last, Shape::Segment, 0.0)
        }
        // A circle tangent to two lines is clicked at the corner where they meet and then at one
        // point on each line: those two clicks name the lines the way a direction does, and the last
        // click names the centre of the ring.
        DrawTool::CircleTangent => match (points.get(1), points.get(2)) {
            (Some(&on_first), Some(&on_second)) => {
                let corner = first;
                let shape =
                    Shape::Tangent { first: plane_point(on_first) - corner, second: plane_point(on_second) - corner };
                (corner, shape, 0.0)
            }
            _ => (first, Shape::Direction, 0.0),
        },
        DrawTool::RegularPolygon => (first, Shape::Radius { turned: true }, 0.0),
        // A circumscribed polygon is clicked on a side, so the pair is the apothem and a direction.
        DrawTool::PolygonApothem => (first, Shape::Apothem, 0.0),
        // A polygon by its edge starts at one of its corners: the second corner is a length and an
        // angle from the first, exactly like a segment.
        DrawTool::PolygonByEdge => (first, Shape::Segment, 0.0),
    };
    // The three polygon methods shape their ring on the same second stage: every one of them shows the
    // side count there, so the count is live while the figure is being built (ADR 0131).
    let sides = match draft.tool() {
        DrawTool::RegularPolygon | DrawTool::PolygonApothem | DrawTool::PolygonByEdge => Some(draft.sides()),
        _ => None,
    };
    Some(Stage { anchor, shape, turn, sides })
}

/// The sketch point a plate sits at while an angle is drawn: on the arc, halfway along the sweep.
fn arc_anchor(anchor: DVec2, radius: f64, angle: SketchAngle) -> DVec2 {
    let middle = angle.middle();
    let reach = DVec2::new(middle.cos(), middle.sin()) * radius;
    anchor + reach
}

/// A direction as a unit vector, with `+X` for a point that has no direction at all.
fn unit_or_x(vector: DVec2) -> DVec2 {
    let length = vector.length();
    if length.is_finite() && length > 0.0 { vector / length } else { DVec2::X }
}

/// The unit vector of an angle read from +X, in degrees, counter-clockwise.
fn from_degrees(degrees: f64) -> DVec2 {
    let radians = degrees.to_radians();
    DVec2::new(radians.cos(), radians.sin())
}

/// The direction of a vector in degrees from +X, counter-clockwise, in `0..360`.
fn degrees_or_zero(vector: DVec2) -> f64 {
    let degrees = vector.y.atan2(vector.x).to_degrees();
    if degrees.is_finite() { degrees.rem_euclid(360.0) } else { 0.0 }
}

/// A work-plane point in whole micrometres, or `None` when it lies outside the drawing range.
fn to_lengths(point: DVec2) -> Option<[Length; 2]> {
    let x = micrometres(point.x)?;
    let y = micrometres(point.y)?;
    Some([x, y])
}

/// One coordinate in whole micrometres, or `None` when it is not a coordinate the document takes.
fn micrometres(millimetres: f64) -> Option<Length> {
    if !millimetres.is_finite() || millimetres.abs() > MAX_COORDINATE_MM {
        return None;
    }
    let micrometres = (millimetres * 1_000.0).round();
    if !micrometres.is_finite() || micrometres.abs() > i64::MAX as f64 {
        return None;
    }
    Some(Length::from_micrometres(micrometres as i64))
}

/// A document point in work-plane millimetres.
fn plane_point(point: [Length; 2]) -> DVec2 {
    DVec2::new(point[0].millimetres_f64(), point[1].millimetres_f64())
}

/// A rectangle's offset turned back into its own axes.
fn to_local(offset: DVec2, turn: f64) -> DVec2 {
    let (sin, cos) = turn.sin_cos();
    DVec2::new(offset.x * cos + offset.y * sin, -offset.x * sin + offset.y * cos)
}

/// A rectangle's own offset turned into the work plane.
fn to_world(offset: DVec2, turn: f64) -> DVec2 {
    let (sin, cos) = turn.sin_cos();
    DVec2::new(offset.x * cos - offset.y * sin, offset.x * sin + offset.y * cos)
}

/// The parameters a stage declares, for the test that every tool names its numbers.
#[cfg(test)]
fn params(state: &PointState) -> Vec<FieldParam> {
    state.rows.iter().map(|row| row.param).collect()
}

/// The plate `row` draws, at its screen anchor.
pub fn field_row(row: PointRow, anchor: egui::Pos2) -> FieldRow {
    FieldRow::for_param(row.param, row.value, anchor)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use egui::pos2;

    use super::*;
    use crate::DrawDraftError;
    use model::ContourSegment;

    fn millimetres(x: i64, y: i64) -> DVec2 {
        DVec2::new(x as f64, y as f64)
    }

    /// One coordinate as a length, for the points a draft stores.
    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).expect("a whole millimetre")
    }

    fn draft(tool: DrawTool, points: &[(i64, i64)]) -> DrawDraft {
        let mut draft = DrawDraft::with_sides(tool, 6);
        for (x, y) in points {
            draft.push([Length::from_micrometres(*x * 1_000), Length::from_micrometres(*y * 1_000)]).expect("a point");
        }
        draft
    }

    /// The plates of `draft` under `pointer`, as (parameter, value) pairs.
    fn plates(draft: &DrawDraft, pointer: DVec2) -> Vec<(FieldParam, f64)> {
        PointState::live(draft, pointer)
            .expect("the tool takes a point")
            .rows
            .iter()
            .map(|row| (row.param, (row.value * 10.0).round() / 10.0))
            .collect()
    }

    #[test]
    fn the_angle_keeps_one_side_until_the_sweep_passes_half_a_turn() {
        // One row per quadrant: the end the sweep is read from and the angle it shows. The upper
        // half of the plane always reads from +X and the lower from −X, so the guide and its number
        // change side once per turn and not twice.
        let table = [
            (millimetres(100, 0), XEnd::Plus, 0.0),
            (millimetres(100, 100), XEnd::Plus, 45.0),
            (millimetres(-100, 100), XEnd::Plus, 135.0),
            (millimetres(-100, 0), XEnd::Plus, 180.0),
            (millimetres(-100, -100), XEnd::Minus, 45.0),
            (millimetres(100, -100), XEnd::Minus, 135.0),
            (millimetres(-100, 20), XEnd::Plus, 168.7),
            (millimetres(-100, -20), XEnd::Minus, 11.3),
        ];
        for (vector, end, shown) in table {
            let angle = sketch_angle(vector);
            assert_eq!(angle.end, end, "{vector:?} reads from {end:?}");
            assert!((angle.shown() - shown).abs() < 0.05, "{vector:?} shows {shown}");
            assert!(angle.shown() <= 180.0, "no angle shows more than half a turn");
            // The sweep points back at the vector, so the guide arc and the plate agree.
            let back = DVec2::new(angle.direction().cos(), angle.direction().sin());
            let direct = vector.normalize();
            assert!((back - direct).length() < 1e-9, "{vector:?} keeps its own direction");
        }
    }

    #[test]
    fn every_shipped_tool_declares_its_numbers() {
        // The first point of every tool is the point itself.
        for tool in [
            DrawTool::Line,
            DrawTool::LineByAngle,
            DrawTool::Polyline,
            DrawTool::Arc,
            DrawTool::ArcFromCenter,
            DrawTool::ArcByRadius,
            DrawTool::Rectangle,
            DrawTool::RectangleFromCenter,
            DrawTool::RectangleFromCenterDirected,
            DrawTool::RectangleTilted,
            DrawTool::Circle,
            DrawTool::CircleDiameter,
            DrawTool::CircleThreePoints,
            DrawTool::CircleTangent,
            DrawTool::RegularPolygon,
            DrawTool::PolygonApothem,
            DrawTool::PolygonByEdge,
            DrawTool::Sphere,
            DrawTool::SphereDiameter,
            DrawTool::SphereThreePoints,
            DrawTool::Cone,
            DrawTool::ConeDiameter,
            DrawTool::ConeThreePoints,
        ] {
            let fresh = DrawDraft::with_sides(tool, 6);
            let state = PointState::live(&fresh, millimetres(50, 25)).expect("a first point");
            assert_eq!(params(&state), vec![FieldParam::X, FieldParam::Y], "{tool:?} starts with a point");
        }

        /// A tool, the points it already holds and the numbers its next point takes.
        type Case = (DrawTool, Vec<(i64, i64)>, Vec<FieldParam>);
        let cases: Vec<Case> = vec![
            (DrawTool::Line, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::LineByAngle, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::Polyline, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::Arc, vec![(0, 0), (100, 50)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::ArcFromCenter, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::ArcFromCenter, vec![(0, 0), (100, 0)], vec![FieldParam::Angle]),
            (DrawTool::ArcByRadius, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::ArcByRadius, vec![(0, 0), (100, 0)], vec![FieldParam::Radius]),
            (DrawTool::Rectangle, vec![(0, 0)], vec![FieldParam::Width, FieldParam::Height]),
            (DrawTool::RectangleFromCenter, vec![(0, 0)], vec![FieldParam::Width, FieldParam::Height]),
            // A directed rectangle's second click only names an axis, so it takes the angle and not a
            // length the figure would ignore (ADR 0131).
            (DrawTool::RectangleFromCenterDirected, vec![(0, 0)], vec![FieldParam::Angle]),
            (
                DrawTool::RectangleFromCenterDirected,
                vec![(0, 0), (100, 0)],
                vec![FieldParam::Width, FieldParam::Height],
            ),
            (DrawTool::RectangleTilted, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::RectangleTilted, vec![(0, 0), (100, 0)], vec![FieldParam::Height]),
            (DrawTool::Circle, vec![(0, 0)], vec![FieldParam::Radius]),
            (DrawTool::CircleDiameter, vec![(0, 0)], vec![FieldParam::Diameter]),
            (DrawTool::CircleThreePoints, vec![(0, 0), (100, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            // A tangent circle names each line by a point on it, and the last click only the radius:
            // the corner and the two legs are already placed.
            (DrawTool::CircleTangent, vec![(0, 0)], vec![FieldParam::Angle]),
            (DrawTool::CircleTangent, vec![(0, 0), (200, 0)], vec![FieldParam::Angle]),
            (DrawTool::CircleTangent, vec![(0, 0), (200, 0), (0, 200)], vec![FieldParam::Radius]),
            (DrawTool::RegularPolygon, vec![(0, 0)], vec![FieldParam::Radius, FieldParam::Rotation, FieldParam::Sides]),
            (
                DrawTool::PolygonApothem,
                vec![(0, 0)],
                vec![FieldParam::Apothem, FieldParam::Rotation, FieldParam::Sides],
            ),
            (DrawTool::PolygonByEdge, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle, FieldParam::Sides]),
            // A sphere reads its round exactly as a circle does: the radius, the diameter, or a
            // distance and an angle for each of the three points on its rim (ADR 0139).
            (DrawTool::Sphere, vec![(0, 0)], vec![FieldParam::Radius]),
            (DrawTool::SphereDiameter, vec![(0, 0)], vec![FieldParam::Diameter]),
            (DrawTool::SphereThreePoints, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::SphereThreePoints, vec![(0, 0), (100, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            // A cone reads its base circle exactly as a sphere reads its equator; the height and the
            // top circle are picked on the pull the commit hands over to (ADR 0141).
            (DrawTool::Cone, vec![(0, 0)], vec![FieldParam::Radius]),
            (DrawTool::ConeDiameter, vec![(0, 0)], vec![FieldParam::Diameter]),
            (DrawTool::ConeThreePoints, vec![(0, 0)], vec![FieldParam::Length, FieldParam::Angle]),
            (DrawTool::ConeThreePoints, vec![(0, 0), (100, 0)], vec![FieldParam::Length, FieldParam::Angle]),
        ];
        for (tool, points, expected) in cases {
            let draft = draft(tool, &points);
            let state = PointState::live(&draft, millimetres(300, 400)).expect("a next point");
            assert_eq!(params(&state), expected, "{tool:?} after {points:?}");
        }
    }

    #[test]
    fn a_segment_shows_its_length_and_the_pointers_angle() {
        let line = draft(DrawTool::Line, &[(0, 0)]);
        assert_eq!(plates(&line, millimetres(600, 0)), vec![(FieldParam::Length, 600.0), (FieldParam::Angle, 0.0)]);
        // A direction below the axis reads from -X, so a point 30 degrees below +X shows 150.
        let below = DVec2::new(600.0 * 30f64.to_radians().cos(), -300.0);
        assert_eq!(plates(&line, below), vec![(FieldParam::Length, 600.0), (FieldParam::Angle, 150.0)]);
        // The guide's radius is the segment's own length, and it starts at the anchor.
        let state = PointState::live(&line, millimetres(0, 600)).expect("a point");
        let reference = state.reference.expect("a segment has a reference");
        assert_eq!(reference.anchor, DVec2::ZERO);
        assert_eq!(reference.radius, 600.0);
        assert_eq!(reference.from, XEnd::Plus.radians());
        assert!((reference.to - PI / 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_rectangle_puts_each_number_on_its_own_side() {
        let rectangle = draft(DrawTool::Rectangle, &[(0, 0)]);
        let state = PointState::live(&rectangle, millimetres(600, 400)).expect("a point");
        assert_eq!(state.point, [Length::from_micrometres(600_000), Length::from_micrometres(400_000)]);
        let width = state.rows.iter().find(|row| row.param == FieldParam::Width).expect("width");
        assert_eq!(width.value, 600.0);
        assert_eq!(width.anchor, millimetres(300, 400), "the width sits on the far horizontal side");
        let height = state.rows.iter().find(|row| row.param == FieldParam::Height).expect("height");
        assert_eq!(height.value, 400.0);
        assert_eq!(height.anchor, millimetres(600, 200), "the height sits on the far vertical side");

        // A rectangle from its centre measures twice the offset and puts its plates on the sides.
        let centred = draft(DrawTool::RectangleFromCenter, &[(0, 0)]);
        let state = PointState::live(&centred, millimetres(300, 200)).expect("a point");
        assert_eq!(
            plates(&centred, millimetres(300, 200)),
            vec![(FieldParam::Width, 600.0), (FieldParam::Height, 400.0)]
        );
        assert_eq!(state.rows.first().map(|row| row.anchor), Some(millimetres(0, 200)));
        assert_eq!(state.rows.get(1).map(|row| row.anchor), Some(millimetres(300, 0)));
    }

    #[test]
    fn a_circle_and_a_polygon_take_a_radius() {
        let circle = draft(DrawTool::Circle, &[(100, 100)]);
        assert_eq!(plates(&circle, millimetres(130, 140)), vec![(FieldParam::Radius, 50.0)]);
        let state = PointState::live(&circle, millimetres(130, 140)).expect("a point");
        assert!(state.reference.is_none(), "a circle has no angle to read");
        assert_eq!(state.rows.first().map(|row| row.anchor), Some(millimetres(115, 120)), "on the radius line");

        let polygon = draft(DrawTool::RegularPolygon, &[(0, 0)]);
        assert_eq!(
            plates(&polygon, millimetres(0, 100)),
            vec![(FieldParam::Radius, 100.0), (FieldParam::Rotation, 90.0), (FieldParam::Sides, 6.0)]
        );
        assert!(PointState::live(&polygon, millimetres(0, 100)).expect("a point").reference.is_some());
    }

    #[test]
    fn a_circumscribed_polygon_reads_the_apothem_its_side_stands_on() {
        // The click lands on a side's midpoint, so the number is the distance to the side and the
        // direction is that side's own: the plate pair is the radius pair with the other term.
        let polygon = draft(DrawTool::PolygonApothem, &[(0, 0)]);
        let state = PointState::live(&polygon, millimetres(0, 100)).expect("a side");
        assert_eq!(state.point, [Length::ZERO, mm(100)], "the point is the side");
        assert_eq!(
            params(&state),
            vec![FieldParam::Apothem, FieldParam::Rotation, FieldParam::Sides],
            "an apothem, the direction of the side and the count"
        );
        assert_eq!(state.rows[0].value, 100.0, "the apothem the pointer stands at");
        assert_eq!(state.rows[1].value, 90.0, "the side faces the pointer");
        assert_eq!(state.rows[2].value, 6.0, "the count the draft holds");
        assert!(state.reference.is_some(), "the direction is read from an arc");

        // The same click builds the polygon round that circle: a vertex stands `apothem / cos(pi/n)`
        // away, and a side of the hexagon closes across the clicked direction.
        let mut drawn = polygon.clone();
        drawn.push(state.point).expect("the side");
        let path = drawn.to_path().expect("a hexagon");
        assert_eq!(path.entries().len(), 6);
        let (min, max) = path.bounds_micrometres();
        assert_eq!(max[1], 100_000, "the top side is the apothem the person named");
        // cos(30) * 100 = 86.6 and the two top vertices stand 57.7 either side of the centre.
        assert_eq!((min[0], max[0]), (-115_470, 115_470), "the rim is the apothem over cos(pi/6)");
    }

    #[test]
    fn a_polygon_by_edge_reads_the_corner_its_edge_ends_at() {
        let polygon = draft(DrawTool::PolygonByEdge, &[(0, 0)]);
        assert_eq!(
            plates(&polygon, millimetres(100, 0)),
            vec![(FieldParam::Length, 100.0), (FieldParam::Angle, 0.0), (FieldParam::Sides, 6.0)],
            "one corner is the anchor, the other is a length and an angle, and the count is the figure's"
        );
        // The edge is the first side of the ring, so the polygon grows on the left of A to B: a hexagon
        // whose second vertex is the click and whose other four lie above.
        let mut drawn = polygon.clone();
        drawn.push([mm(100), Length::ZERO]).expect("the second corner");
        let path = drawn.to_path().expect("a hexagon");
        assert_eq!(path.entries().len(), 6);
        let (min, max) = path.bounds_micrometres();
        assert_eq!((min[0], max[0]), (-50_000, 150_000), "the edge is one side and the ring grows left");
        let apex = 100.0 * 3f64.sqrt();
        let top = max[1] as f64 / 1_000.0;
        assert!((top - apex).abs() < 0.002, "the ring stands {apex:.1} mm tall on the left of the edge: {top}");
    }

    #[test]
    fn a_rectangle_on_its_edge_reads_only_the_height() {
        // The edge was clicked, so its length is already the width; the third click is the height and
        // nothing else, measured square to the edge on the side the pointer is on.
        let rectangle = draft(DrawTool::RectangleTilted, &[(0, 0), (100, 0)]);
        let state = PointState::live(&rectangle, millimetres(50, 60)).expect("a height");
        assert_eq!(params(&state), vec![FieldParam::Height]);
        assert_eq!(state.rows[0].value, 60.0);
        assert_eq!(state.point, [mm(100), mm(60)], "the far corner");
        assert_eq!(state.rows[0].anchor, millimetres(50, 60), "the plate sits on the far side");
        assert_eq!(
            state.construction,
            Some([DVec2::ZERO, millimetres(100, 0)]),
            "the base edge is the line the height is measured against"
        );

        // The pointer below the edge puts the same board on that half, and the number stays positive.
        let below = PointState::live(&rectangle, millimetres(50, -60)).expect("a height");
        assert_eq!(below.rows[0].value, 60.0);
        assert_eq!(below.point, [mm(100), mm(-60)]);

        // A turned edge turns the height with it: the corner stays square to the edge the person drew.
        let slanted = draft(DrawTool::RectangleTilted, &[(0, 0), (0, 100)]);
        let state = PointState::live(&slanted, millimetres(60, 50)).expect("a height");
        assert_eq!(state.rows[0].value, 60.0, "the height is the pointer's distance from the edge's line");
        assert!((state.at - DVec2::new(60.0, 100.0)).length() < 1e-6, "{:?} is square to the edge", state.at);
    }

    #[test]
    fn the_side_count_is_a_number_of_the_figure_not_of_the_point() {
        // The count is on the stage that shapes the ring and nowhere else: the first click of a polygon
        // is still a point, and a tool that is not a polygon never carries the number.
        for tool in [DrawTool::RegularPolygon, DrawTool::PolygonApothem, DrawTool::PolygonByEdge] {
            let mut shaped = DrawDraft::with_sides(tool, 9);
            let first = PointState::live(&shaped, millimetres(10, 10)).expect("a first point");
            assert_eq!(params(&first), vec![FieldParam::X, FieldParam::Y], "{tool:?} starts with a point");
            shaped.push([Length::ZERO, Length::ZERO]).expect("the first click");
            let state = PointState::live(&shaped, millimetres(100, 0)).expect("a figure");
            assert_eq!(state.rows.last().map(|row| row.param), Some(FieldParam::Sides), "{tool:?}");
            assert_eq!(state.rows.last().map(|row| row.value), Some(9.0), "{tool:?} shows the draft's count");
        }
        let rectangle = draft(DrawTool::Rectangle, &[(0, 0)]);
        let state = PointState::live(&rectangle, millimetres(100, 100)).expect("a corner");
        assert!(state.rows.iter().all(|row| row.param != FieldParam::Sides), "a rectangle has no side count");
    }

    /// The plates a segment stage declares, for a set built by hand.
    fn segment_rows() -> Vec<FieldRow> {
        vec![
            FieldRow::for_param(FieldParam::Length, 0.0, pos2(0.0, 0.0)),
            FieldRow::for_param(FieldParam::Angle, 0.0, pos2(0.0, 0.0)),
        ]
    }

    #[test]
    fn a_circle_by_diameter_shows_twice_the_radius_it_draws() {
        let circle = draft(DrawTool::CircleDiameter, &[(100, 100)]);
        let state = PointState::live(&circle, millimetres(130, 140)).expect("a point");
        // The pointer stands 50 mm from the centre, so the plate reads 100.
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].param, FieldParam::Diameter);
        assert_eq!(state.rows[0].value, 100.0);
        assert_eq!(state.point, [Length::from_micrometres(130_000), Length::from_micrometres(140_000)]);
        assert_eq!(state.rows[0].anchor, millimetres(115, 120), "on the radius line, halfway out");
        assert!(state.reference.is_none(), "a circle has no angle to read");

        // A typed diameter places the rim point half of it from the centre, and the draft turns
        // that point into the radius the document stores.
        let rows = vec![FieldRow::for_param(FieldParam::Diameter, 0.0, pos2(0.0, 0.0))];
        let fields = FieldSet::with_typed(rows, &[(FieldParam::Diameter, 200.0)]).expect("one plate");
        let placed = PointState::placed(&circle, millimetres(300, 100), &fields).expect("a placed point");
        assert_eq!(placed.point, [Length::from_micrometres(200_000), Length::from_micrometres(100_000)]);
        let mut drawn = circle.clone();
        drawn.push(placed.point).expect("the rim point");
        let path = drawn.to_path().expect("a circle");
        let ContourSegment::Arc { radius, .. } = path.entries()[0].segment() else {
            panic!("a circle is four arcs");
        };
        assert_eq!(radius, Length::from_micrometres(100_000), "a 200 mm diameter is a 100 mm radius");
    }

    #[test]
    fn a_tangent_circle_reads_the_radius_and_places_the_centre_on_the_bisector() {
        // A 45 degree wedge with the pointer inside it: the radius is the pointer's distance to the
        // first line, and the centre stands on the bisector far enough that both lines are that far
        // away. The plate sits halfway from the centre to the point the circle touches.
        let corner = draft(DrawTool::CircleTangent, &[(0, 0), (200, 0), (200, 200)]);
        let state = PointState::live(&corner, DVec2::new(200.0, 100.0)).expect("a centre");
        assert_eq!(params(&state), vec![FieldParam::Radius]);
        let radius = state.rows[0].value;
        assert!((radius - 85.36).abs() < 0.01, "the pointer stands 85.36 mm above the first line: {radius}");
        let center = state.at;
        assert!((center.y - radius).abs() < 0.01, "the first line is one radius away: {center:?}");
        assert!(((center.x - center.y) / 2f64.sqrt() - radius).abs() < 0.01, "and so is the second: {center:?}");
        let touch = DVec2::new(radius / (PI / 8.0).tan(), 0.0);
        let plate = state.rows[0].anchor;
        assert!(
            (plate - (center + touch) / 2.0).length() < 1e-6,
            "the plate is halfway from the centre to the point the circle touches: {plate:?}"
        );

        // A typed radius places the centre the same way, so the number survives the pointer.
        let rows = vec![FieldRow::for_param(FieldParam::Radius, 0.0, pos2(0.0, 0.0))];
        let fields = FieldSet::with_typed(rows, &[(FieldParam::Radius, 50.0)]).expect("one plate");
        let placed = PointState::placed(&corner, DVec2::new(300.0, 100.0), &fields).expect("a placed centre");
        assert!((placed.at.y - 50.0).abs() < 1e-6, "a 50 mm radius puts the centre 50 mm from the first line");
        assert!(((placed.at.x - placed.at.y) / 2f64.sqrt() - 50.0).abs() < 1e-6, "and from the second");
        assert_eq!(params(&placed), vec![FieldParam::Radius]);
    }

    #[test]
    fn a_tangent_circle_draws_the_two_lines_it_is_built_against() {
        // The corner and the line the pointer is naming, then both lines once each is clicked: the
        // sketch shows what it measures against, and no other tool draws such a line.
        let corner = draft(DrawTool::CircleTangent, &[(0, 0)]);
        let state = PointState::live(&corner, millimetres(200, 100)).expect("a point on the first line");
        assert_eq!(state.legs.len(), 1, "the line being named");
        assert_eq!(state.legs[0][0], DVec2::ZERO, "a line starts at the corner");
        assert!(state.legs[0][1].x > 200.0, "and runs past the click that named it");

        let two = draft(DrawTool::CircleTangent, &[(0, 0), (200, 0)]);
        let state = PointState::live(&two, millimetres(0, 300)).expect("a point on the second line");
        assert_eq!(state.legs.len(), 2, "both lines are drawn");
        assert_eq!(state.legs[1][0], DVec2::ZERO);
        assert!((state.legs[1][1].y - 450.0).abs() < 1e-6);

        let circle = draft(DrawTool::Circle, &[(100, 100)]);
        assert!(PointState::live(&circle, millimetres(200, 100)).expect("a rim").legs.is_empty());
    }

    #[test]
    fn an_arc_by_radius_measures_from_its_start_and_draws_the_chord() {
        let arc = draft(DrawTool::ArcByRadius, &[(0, 0), (100, 0)]);
        let state = PointState::live(&arc, millimetres(0, 100)).expect("a point");
        assert_eq!(state.rows.len(), 1);
        assert_eq!(state.rows[0].param, FieldParam::Radius);
        assert_eq!(state.rows[0].value, 100.0, "the radius is the distance from the arc's start");
        assert_eq!(state.point, [Length::ZERO, Length::from_micrometres(100_000)]);
        assert_eq!(state.construction, Some([DVec2::ZERO, millimetres(100, 0)]), "the chord is the guide");
        assert!(state.reference.is_none(), "a radius has no angle to read");
    }

    #[test]
    fn the_by_angle_line_commits_the_segment_its_plates_name() {
        // The row the line list calls *By angle* is the line read from two numbers: the start is
        // clicked, the pair is typed, and the committed figure is one open line of that length and
        // that direction, whatever the pointer is doing (X53).
        let start = [mm(0), mm(0)];
        let mut draft = draft(DrawTool::LineByAngle, &[(0, 0)]);
        let fields = FieldSet::with_typed(segment_rows(), &[(FieldParam::Length, 600.0), (FieldParam::Angle, 30.0)])
            .expect("two plates");
        let state = PointState::placed(&draft, millimetres(123, 456), &fields).expect("a point");
        draft.push(state.point).expect("the typed point");
        assert!(draft.is_complete());
        assert_eq!(draft.tool(), DrawTool::LineByAngle);

        let path = draft.to_path().expect("one line");
        assert!(!path.is_closed(), "a line is open");
        let segments = path.segments().collect::<Vec<_>>();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].start().expect("a start"), start);
        assert_eq!(segments[0].end().expect("an end"), state.point);
        assert_eq!(
            (draft.push([mm(1), mm(1)]), draft.close()),
            (
                Err(DrawDraftError::Complete { tool: DrawTool::LineByAngle }),
                Err(DrawDraftError::NotClosable { tool: DrawTool::LineByAngle })
            ),
            "the pair completes the line and it never closes"
        );
    }

    #[test]
    fn a_typed_length_and_angle_place_the_point_exactly() {
        let line = draft(DrawTool::Line, &[(0, 0)]);
        let fields = FieldSet::with_typed(segment_rows(), &[(FieldParam::Length, 600.0), (FieldParam::Angle, 30.0)])
            .expect("two plates");
        // The pointer is somewhere else entirely: the typed numbers win.
        let state = PointState::placed(&line, millimetres(123, 456), &fields).expect("a point");
        let expected = DVec2::new(600.0 * 30f64.to_radians().cos(), 600.0 * 30f64.to_radians().sin());
        assert!((state.at - expected).length() < 1e-3, "{:?} is 600 mm at 30 degrees", state.at);
        assert_eq!(state.point[0], Length::from_micrometres(519_615));
        assert_eq!(state.point[1], Length::from_micrometres(300_000));
    }

    #[test]
    fn a_typed_number_outranks_the_snap_and_a_typed_zero_is_locked() {
        let line = draft(DrawTool::Line, &[(0, 0)]);
        let typed = FieldSet::with_typed(segment_rows(), &[(FieldParam::Length, 300.0)]).expect("two plates");
        // The pointer snaps to a 500 mm grid point; the promise holds.
        let state = PointState::placed(&line, millimetres(500, 0), &typed).expect("a point");
        assert_eq!(state.point, [Length::from_micrometres(300_000), Length::ZERO]);

        // A typed zero is an ordinary locked length: the point stays at the anchor, not the pointer.
        let zero = FieldSet::with_typed(segment_rows(), &[(FieldParam::Length, 0.0)]).expect("two plates");
        let state = PointState::placed(&line, millimetres(500, 0), &zero).expect("a point");
        assert_eq!(state.point, [Length::ZERO, Length::ZERO], "zero length is locked, not released");
    }

    #[test]
    fn a_pending_arc_draws_its_chord_and_an_arc_tool_its_own() {
        let mut polyline = draft(DrawTool::Polyline, &[(0, 0), (300, 0)]);
        assert!(PointState::live(&polyline, millimetres(300, 200)).expect("a point").construction.is_none());
        polyline.push_arc_through([Length::from_micrometres(300_000), Length::from_micrometres(200_000)]).expect("arm");
        let state = PointState::live(&polyline, millimetres(0, 200)).expect("a point");
        assert_eq!(state.construction, Some([DVec2::ZERO, millimetres(0, 200)]));

        let arc = draft(DrawTool::Arc, &[(0, 0), (50, 50)]);
        let state = PointState::live(&arc, millimetres(100, 0)).expect("a point");
        assert_eq!(state.construction, Some([DVec2::ZERO, millimetres(100, 0)]));
        // The chord is measured from the arc's start, not from its middle point.
        assert_eq!(state.reference.map(|reference| reference.anchor), Some(DVec2::ZERO));
    }

    #[test]
    fn the_through_point_of_an_arc_is_drawn_as_the_chord_its_plate_measures() {
        // X51: with one click placed the arc itself cannot be drawn yet, so the length plate would
        // name a distance with no line under it. The chord from the start to the through point is
        // the line the plate measures, so the guide and the number are one object.
        let arc = draft(DrawTool::Arc, &[(0, 0)]);
        for pointer in [millimetres(100, 0), millimetres(60, 80), millimetres(-40, 120), millimetres(0, -50)] {
            let state = PointState::live(&arc, pointer).expect("a through point");
            let [from, to] = state.construction.expect("the chord is drawn");
            assert_eq!(from, DVec2::ZERO, "{pointer:?}: the chord starts at the arc's start");
            assert!((to - state.at).length() < 1e-9, "{pointer:?}: it ends at the point this click places");
            let length = (to - from).length();
            let plate = state.rows.iter().find(|row| row.param == FieldParam::Length).expect("a length plate");
            assert!((plate.value - length).abs() < 1e-9, "{pointer:?}: the plate reads the chord");
            assert!(
                (plate.anchor - (from + to) / 2.0).length() < 1e-9,
                "{pointer:?}: the plate sits on the chord it measures"
            );
            assert!(state.reference.is_some(), "{pointer:?}: the angle is still read from the start");
        }
    }

    #[test]
    fn a_moved_node_measures_the_delta_from_its_old_position() {
        // A node taken from (10, 20) to (110, 20): a 100 mm move along +X.
        let anchor = millimetres(10, 20);
        let state = PointState::moved(anchor, millimetres(110, 20), None).expect("a moved point");
        assert_eq!(state.point, [Length::from_micrometres(110_000), Length::from_micrometres(20_000)]);
        assert_eq!(params(&state), vec![FieldParam::Length, FieldParam::Angle], "a move is a delta");
        assert_eq!(state.rows[0].value, 100.0, "the length is the distance moved");
        assert_eq!(state.rows[1].value, 0.0, "a move along +X reads zero");
        // The construction line starts at the old position, and so does the reference.
        assert_eq!(state.construction, Some([anchor, millimetres(110, 20)]));
        let reference = state.reference.expect("a move has a reference");
        assert_eq!(reference.anchor, anchor, "the reference is read from the old position");
        assert_eq!(reference.radius, 100.0, "the arc's radius is the distance moved");
        assert_eq!(reference.from, 0.0, "the axis is +X");
        assert_eq!(state.rows[1].anchor, millimetres(110, 20), "the angle's plate sits on the arc");
        assert_eq!(state.rows[0].anchor, millimetres(60, 20), "the length's plate sits on the chord");
    }

    #[test]
    fn a_typed_distance_and_angle_move_the_node_by_them() {
        let fields = FieldSet::with_typed(segment_rows(), &[(FieldParam::Length, 50.0), (FieldParam::Angle, 120.0)])
            .expect("two plates");
        // The pointer is somewhere else entirely: the typed numbers win.
        let state = PointState::moved(DVec2::ZERO, millimetres(10, 10), Some(&fields)).expect("a moved point");
        let expected = DVec2::new(50.0 * 120f64.to_radians().cos(), 50.0 * 120f64.to_radians().sin());
        assert!((state.at - expected).length() < 1e-3, "{:?} is 50 mm at 120 degrees", state.at);
        // The reference keeps +X while the direction stays in the upper half of the plane, so 120
        // is read from +X; only a direction below the axis flips the end to -X (ADR 0134).
        let reference = state.reference.expect("a reference");
        assert_eq!(reference.radius, 50.0, "the arc follows the typed distance");
        assert_eq!(reference.from, 0.0, "120 degrees reads from +X");
        assert_eq!(state.construction, Some([DVec2::ZERO, state.at]), "the chord runs to the placed point");
    }

    #[test]
    fn the_reference_is_sampled_on_the_work_plane() {
        // The guide's geometry is the plane's: an axis of one radius and a sweep sampled along the
        // circle, so every point a caller projects lies on the figure the view has to draw (ADR 0133).
        let reference =
            Reference { anchor: DVec2::new(10.0, -20.0), radius: 120.0, from: 0.0, to: core::f64::consts::FRAC_PI_2 };
        let (axis, arc) = reference.samples();
        assert_eq!(axis[0], reference.anchor, "the axis starts at the anchor");
        assert!((axis[1] - DVec2::new(130.0, -20.0)).length() < 1e-9, "the axis reaches one radius along +X");
        assert_eq!(arc.len(), 91, "a quarter turn is sampled once per degree");
        for point in &arc {
            assert!(((*point - reference.anchor).length() - 120.0).abs() < 1e-9, "{point:?} is on the circle");
        }
        let first = arc.first().copied().expect("the sweep starts");
        let last = arc.last().copied().expect("the sweep ends");
        assert!((first - axis[1]).length() < 1e-9, "the sweep starts on the X end");
        assert!((last - DVec2::new(10.0, 100.0)).length() < 1e-9, "a quarter turn ends one radius up");

        // A hostile reference draws nothing rather than a non-finite path.
        for hostile in [
            Reference { from: f64::NAN, ..reference },
            Reference { to: f64::INFINITY, ..reference },
            Reference { radius: 0.0, ..reference },
            Reference { anchor: DVec2::new(f64::NAN, 0.0), ..reference },
        ] {
            let (axis, arc) = hostile.samples();
            assert!(axis.is_empty(), "a hostile reference draws no axis: {hostile:?}");
            assert!(arc.is_empty(), "a hostile reference draws no sweep: {hostile:?}");
        }
    }

    #[test]
    fn a_hostile_pointer_places_nothing() {
        let line = draft(DrawTool::Line, &[(0, 0)]);
        for pointer in [DVec2::new(f64::NAN, 0.0), DVec2::new(0.0, f64::INFINITY), millimetres(2_000_000, 0)] {
            assert!(PointState::live(&line, pointer).is_none(), "{pointer:?} places no point");
        }
    }
}
