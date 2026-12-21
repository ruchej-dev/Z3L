//! One drawing tool's work in progress: the chain it builds and the path it commits.
//!
//! A [`DrawDraft`] holds work-plane clicks, undoes the last action, previews the next segment and
//! closes the chain. It is view state: it runs no command and bumps no revision until the drawing
//! is committed as one `object.path.create`. Everything is whole micrometres, so a draft becomes a
//! document [`Path`] without a float entering the document (ADR 0048).
//!
//! A fixed tool stops at its own point count; a polyline takes points until the ring cap, and Tab
//! switches its next segment between a line and an arc (ADR 0076). A path may touch or cross
//! itself — the ring rules run only when it becomes a contour — and the closing joint is judged
//! with the drawing tolerance, so a rounded arc end that lands beside the first point still closes
//! the ring (ADR 0072). A pending arc is the closing segment once the chain has its two straight
//! runs (ADR 0077), and *Close* closes and commits in one operation (ADR 0052).
//!
//! It refuses a repeat of the previous point, a coordinate outside the document range, a point past
//! the ring cap, a corner whose two lines lie on one line and a close that cannot form a path; each
//! is a [`DrawDraftError`] and leaves the draft editable.
//!
//! What a commit becomes is the draft's intent, not the tool's: the same circle stages draw a sketch
//! circle, a cylinder's rim, the round a sphere is built around or the base circle of a cone, and
//! `DrawIntent` names which. A sphere's or a cone's figure is read back as a centre and a radius
//! rather than stored, because their parameters are the shape's own (ADR 0139, 0141).
//!
//! It does not choose the work plane, create the node or hold the editor's tool selection: the
//! caller passes the plane's placement to [`DrawDraft::commit`].
//!
//! Changes when: a drawing tool, its point grammar, the closing rule or what a commit becomes
//! changes.

use core::f64::consts::PI;

use engine::object_cmds::OBJECT_PATH_CREATE_ID;
use engine::{EditScope, ObjectPathCreate, Session};
use geom::DVec2;
use model::{
    ContourSegment, ContourSegmentError, Id, MAX_CONTOUR_COORDINATE, MAX_CONTOUR_SEGMENTS, MAX_POLYGON_SIDES,
    MIN_POLYGON_SIDES, Path, PathError, Placement, PrimitiveKind,
};
use text::{Lang, Message};
use thiserror::Error;
use units::Length;

use crate::command::{dispatch, json};

/// What a committed draft becomes.
///
/// One draft serves four cells: a sketch tool commits the figure as a path object of its own, the
/// *Panel from contour* cell cuts a board to the same ring and leaves no path behind, the box and
/// cylinder cells draw a body's profile, which the shell then pulls into a solid (ADR 0138), and a
/// sphere cell draws the figure the sphere is built around (ADR 0139). The intent is view state, like
/// the tool, and never reaches the document.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawIntent {
    /// One `object.path.create`: the figure the user drew, editable as a path.
    #[default]
    Path,
    /// One `panel.create` carrying the closed ring as its outline (ADR 0042, 0114).
    Panel,
    /// One `object.path.create` whose path the shell extrudes at once: the profile of a solid body.
    ///
    /// The figure is a path for the length of the pull and becomes one constructive object when the
    /// height is accepted, so the drawn profile and the body it builds are one node and one undo
    /// entry (ADR 0138).
    Body,
    /// One `object.primitive.create`: the figure is the round the primitive is built around.
    ///
    /// The drawn circle is not stored: its centre is the primitive's origin and its radius is the
    /// primitive's own number, so the sphere a maker draws is a parameter set from the first frame
    /// and its card edits the radius, the side count and the bands (ADR 0139).
    Primitive(PrimitiveKind),
    /// The base outline of a product frame: the closed ring becomes the frame's footprint and the
    /// height is then pulled from it.
    ///
    /// Nothing is written when the ring closes: the ring is a draft like the frame's base rectangle,
    /// and the pull's one `product.create` stores it with its height (ADR 0159).
    Product,
    /// The base rectangle of a product frame: the figure becomes the frame's own box and the height is
    /// pulled from it.
    ///
    /// A frame and a solid are drawn by one tool (ADR 0101), so the draft is the sketch draft again
    /// and only the owner of the commit differs: a drawn rectangle reserves a plain box whose corner
    /// grips edit the envelope, where a drawn profile is swept on Z (ADR 0138). Nothing is written
    /// before the pull's one `product.create`.
    ProductBox,
    /// One cutout cut into the panel with this id: the closed ring drawn on its face becomes one
    /// `panel.cutout.cut` record (H4, ADR 0365). The drawing is view state until that commit.
    Cutout(Id),
}

/// The tool a drawing draft is building with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawTool {
    /// Two points make one open line.
    Line,
    /// A start point, then a length and an angle typed in the plates, make the same one open line.
    ///
    /// The measurement is the line's own: the second point is a length and an angle read from the
    /// first one with the half-turn rule of ADR 0134. The method is a tool of its own only because
    /// the ribbon files one kind in one cell — the line list names the typed pair beside the pair of
    /// clicks — and the figure it commits is a line, named as one.
    LineByAngle,
    /// Two or more points make an open chain, or a closed ring on request. Tab switches each
    /// segment between a straight line and an arc.
    #[default]
    Polyline,
    /// Three points make one open arc through the middle point.
    Arc,
    /// A centre, a start and an end point make one open arc of that radius and sweep.
    ArcFromCenter,
    /// A start, an end and a radius make one open arc: the third point names the side the centre
    /// sits on and stands a radius away from the start.
    ArcByRadius,
    /// Two opposite corners make one closed rectangle.
    Rectangle,
    /// A centre and a corner make one closed rectangle of twice that offset.
    RectangleFromCenter,
    /// A centre, a side direction and a corner make one closed rectangle at any angle.
    RectangleFromCenterDirected,
    /// Two corners of a base edge and a height make one closed rectangle: the edge sets one side and
    /// the third point sets the other, square to it, on the pointer's own side.
    RectangleTilted,
    /// A centre and a rim point make one closed circle.
    Circle,
    /// A centre and a rim point make one closed circle the same way, but the number the person types
    /// is the diameter rather than the radius.
    CircleDiameter,
    /// Three points on the rim make one closed circle.
    CircleThreePoints,
    /// A corner and one point on each of the two lines through it make one closed circle tangent to
    /// both: a fourth click names its centre on the wedge's bisector, and the radius is the distance
    /// from that centre to either line.
    CircleTangent,
    /// A centre and a rim point make one closed regular polygon; the side count comes from the
    /// ribbon.
    RegularPolygon,
    /// A centre and a point on a side make one closed regular polygon: the number the person types is
    /// the apothem, the distance from the centre to a side, so the rim point is `apothem / cos(pi/n)`
    /// away and the polygon wraps a circle of that radius.
    PolygonApothem,
    /// Two corners of one side make one closed regular polygon: the edge fixes both the rim and the
    /// phase, and the rest of the ring follows counter-clockwise, so the polygon grows on the left of
    /// the edge the person drew.
    PolygonByEdge,
    /// A centre and a rim point make one circle, and the sphere the figure is built around.
    ///
    /// The click is described exactly as a circle's, because the sphere a maker draws is the circle
    /// turned about its own diameter: the plate names the radius and the phantom stands the ball on
    /// the plane (ADR 0139). The circle itself is not stored — its radius becomes the primitive's.
    Sphere,
    /// A centre and a rim point make the same sphere, but the number the person types is the
    /// diameter rather than the radius.
    SphereDiameter,
    /// Three points make the sphere whose equator is the circle through them.
    ///
    /// The points may be picked as tangencies on a face plane: the tangency places a point, so the
    /// method takes three points and knows nothing about how each one was found.
    SphereThreePoints,
    /// A centre and a rim point make the base circle a cone stands on.
    ///
    /// The drawn round is the cone's base, not its outline: the body rises from it, and the height
    /// and the top circle are chosen on the pull that follows the commit (ADR 0141).
    Cone,
    /// A centre and a rim point make the same base circle, but the number the person types is the
    /// diameter rather than the radius.
    ConeDiameter,
    /// Three points make the base circle of a cone.
    ConeThreePoints,
}

impl DrawTool {
    /// How many points the tool needs to produce its path, or `None` for an open-ended polyline.
    ///
    /// A fixed tool stops taking points at this count; a polyline produces a path as soon as it has
    /// two points and takes as many more as the ring cap allows.
    pub const fn points(self) -> Option<usize> {
        match self {
            Self::Line
            | Self::LineByAngle
            | Self::Rectangle
            | Self::RectangleFromCenter
            | Self::Circle
            | Self::CircleDiameter
            | Self::Sphere
            | Self::SphereDiameter
            | Self::Cone
            | Self::ConeDiameter
            | Self::RegularPolygon
            | Self::PolygonApothem
            | Self::PolygonByEdge => Some(2),
            Self::Arc
            | Self::ArcFromCenter
            | Self::ArcByRadius
            | Self::CircleThreePoints
            | Self::SphereThreePoints
            | Self::ConeThreePoints
            | Self::RectangleFromCenterDirected
            | Self::RectangleTilted => Some(3),
            Self::CircleTangent => Some(4),
            Self::Polyline => None,
        }
    }

    /// Whether the tool can close its chain into a ring; only a polyline may.
    pub const fn closes(self) -> bool {
        matches!(self, Self::Polyline)
    }

    /// Whether the path is closed by the tool itself, without a close action.
    pub const fn is_closed(self) -> bool {
        matches!(
            self,
            Self::Rectangle
                | Self::RectangleFromCenter
                | Self::RectangleFromCenterDirected
                | Self::RectangleTilted
                | Self::Circle
                | Self::CircleDiameter
                | Self::CircleThreePoints
                | Self::CircleTangent
                | Self::Sphere
                | Self::SphereDiameter
                | Self::SphereThreePoints
                | Self::Cone
                | Self::ConeDiameter
                | Self::ConeThreePoints
                | Self::RegularPolygon
                | Self::PolygonApothem
                | Self::PolygonByEdge
        )
    }

    /// The primitive this tool places, or `None` when it draws a figure rather than a parameter set.
    ///
    /// A sphere or a cone cell carries the circle methods, so the draft is the sketch draft and only
    /// what its commit becomes differs; the kind is what the commit hands `object.primitive.create`
    /// (ADR 0139, 0141).
    pub const fn primitive_kind(self) -> Option<PrimitiveKind> {
        match self {
            Self::Sphere | Self::SphereDiameter | Self::SphereThreePoints => Some(PrimitiveKind::Sphere),
            Self::Cone | Self::ConeDiameter | Self::ConeThreePoints => Some(PrimitiveKind::Cone),
            _ => None,
        }
    }

    /// A short user-visible name.
    ///
    /// The name is the figure, not the method: a circle drawn by its diameter is still a circle, and
    /// an arc from its radius is still an arc, so the words a cell shows live in the ribbon's map and
    /// the object the draft becomes carries the shape's own name.
    pub const fn label(self) -> Message {
        match self {
            Self::Line | Self::LineByAngle => Message::ToolLine,
            Self::Polyline => Message::ToolPolyline,
            Self::Arc => Message::ToolArc,
            Self::ArcFromCenter => Message::ToolArcFromCentre,
            Self::ArcByRadius => Message::ToolArc,
            Self::Rectangle => Message::ToolRectangle,
            Self::RectangleFromCenter => Message::ToolRectangleFromCentre,
            Self::RectangleFromCenterDirected => Message::ToolRectangleFromCentreDirected,
            Self::Circle => Message::ToolCircle,
            Self::CircleDiameter => Message::ToolCircle,
            Self::CircleThreePoints => Message::ToolCircleThreePoints,
            Self::CircleTangent => Message::ToolCircle,
            Self::Sphere | Self::SphereDiameter | Self::SphereThreePoints => Message::ToolSphere,
            Self::Cone | Self::ConeDiameter | Self::ConeThreePoints => Message::ToolCone,
            Self::RegularPolygon => Message::ToolRegularPolygon,
            Self::PolygonApothem | Self::PolygonByEdge => Message::ToolRegularPolygon,
            Self::RectangleTilted => Message::ToolRectangle,
        }
    }
}

/// One drawing tool's chain of work-plane segments.
///
/// A polyline holds the segments it has built rather than the points it was given, because an arc
/// ends where the stored arc ends — its rounded centre and angle can miss the clicked point — and
/// the next segment must start there. A fixed tool keeps its clicked points and builds its one curve
/// on demand. Everything is whole micrometres, so a draft becomes a document [`Path`] without a
/// float entering the document. A draft is view state: it runs no command and bumps no revision
/// until the drawing is committed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawDraft {
    tool: DrawTool,
    /// The chain a polyline has built, in travel order.
    segments: Vec<ContourSegment>,
    /// The clicks, in order. A fixed tool builds its curve from these; a polyline uses them for the
    /// first anchor and to know the count a fixed tool needs.
    points: Vec<[Length; 2]>,
    /// An arc through a clicked point, waiting for the point that ends it.
    pending_arc: Option<[Length; 2]>,
    /// Whether a polyline's next segment is an arc; Tab flips it.
    arc_mode: bool,
    /// The side count a regular polygon uses, from the ribbon.
    sides: u32,
    closed: bool,
}

/// The side count a regular polygon starts with before the ribbon names another.
pub const DEFAULT_POLYGON_SIDES: u32 = 6;

impl Default for DrawDraft {
    fn default() -> Self {
        Self::new(DrawTool::Polyline)
    }
}

impl DrawDraft {
    /// An empty, open draft for `tool`.
    pub const fn new(tool: DrawTool) -> Self {
        Self::with_sides(tool, DEFAULT_POLYGON_SIDES)
    }

    /// An empty, open draft for `tool`, with the side count a regular polygon uses.
    ///
    /// The count is clamped to the model's accepted range, so a bad ribbon value can never build a
    /// polygon the document refuses.
    pub const fn with_sides(tool: DrawTool, sides: u32) -> Self {
        Self {
            tool,
            segments: Vec::new(),
            points: Vec::new(),
            pending_arc: None,
            arc_mode: false,
            sides: clamp_sides(sides),
            closed: false,
        }
    }

    /// The tool this draft belongs to.
    pub const fn tool(&self) -> DrawTool {
        self.tool
    }

    /// Whether the next polyline segment is an arc.
    pub const fn arc_mode(&self) -> bool {
        self.arc_mode
    }

    /// Flips a polyline between straight and arc input; other tools have no second mode.
    ///
    /// Returns the mode after the call, so the status line can name it.
    pub fn toggle_arc_mode(&mut self) -> bool {
        self.set_arc_mode(!self.arc_mode)
    }

    /// Chooses whether the next polyline segment is an arc; other tools have no second mode.
    ///
    /// The right-click menu names the kind it wants instead of flipping a switch, so a click on
    /// "arc" is an arc even when the draft is already there. Returns the mode after the call.
    pub fn set_arc_mode(&mut self, arc: bool) -> bool {
        if self.tool == DrawTool::Polyline {
            self.arc_mode = arc;
        }
        self.arc_mode
    }

    /// The side count of the regular polygon this draft would build.
    pub const fn sides(&self) -> u32 {
        self.sides
    }

    /// Chooses the side count the polygon is built with, clamped to the model's range.
    ///
    /// The ribbon fills the same slot when the tool is armed, so a number typed at the cursor and a
    /// pinned count are one value: the plate writes the draft, never the document. Returns the count
    /// the draft now holds.
    pub fn set_sides(&mut self, sides: u32) -> u32 {
        self.sides = clamp_sides(sides);
        self.sides
    }

    /// The chain built so far, in travel order.
    pub fn segments(&self) -> &[ContourSegment] {
        &self.segments
    }

    /// The clicks, in the order they happened.
    ///
    /// A polyline starts each new segment at the stored end of the previous one, so a click is where
    /// the user meant the segment to go, not necessarily where a rounded arc actually put its end.
    pub fn points(&self) -> &[[Length; 2]] {
        &self.points
    }

    /// The step sentence the status bar prints while this draft is open (U224): which point the
    /// next click names, how many remain, and how to cancel.
    pub fn step_hint(&self, lang: crate::Lang) -> String {
        let name = self.tool.label().text(lang);
        if let Some(need) = self.tool.points() {
            let next = self.points.len().saturating_add(1).min(need).to_string();
            let need = need.to_string();
            Message::DrawStepFixed.with(lang, [next.as_str(), need.as_str(), name])
        } else {
            let placed = self.points.len().to_string();
            Message::DrawStepPolyline.with(lang, [name, placed.as_str()])
        }
    }

    /// The stored end of the last segment: where the next one starts.
    pub fn last_end(&self) -> Option<[Length; 2]> {
        self.segments.last().and_then(|segment| segment.end().ok()).or_else(|| self.points.last().copied())
    }

    /// The point a pending arc passes through, or `None` when no arc waits for its end.
    pub const fn pending_arc(&self) -> Option<[Length; 2]> {
        self.pending_arc
    }

    /// Whether the user closed the chain.
    ///
    /// A rectangle or a circle produces a closed path by itself; that is a property of the tool, not
    /// of this flag, and the draft only counts as closed once the tool has all its points.
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// Whether the draft holds no segment and no click yet.
    ///
    /// A polyline keeps the click that anchors its first segment, so that one click alone is still
    /// an empty draft.
    pub fn is_empty(&self) -> bool {
        if self.tool.closes() { self.segments.is_empty() && self.points.len() <= 1 } else { self.points.is_empty() }
    }

    /// The number of segments built so far.
    pub fn len(&self) -> usize {
        self.segments.len()
    }

    /// Whether the tool has every point it needs to produce a path.
    pub fn is_complete(&self) -> bool {
        if self.pending_arc.is_some() {
            return false;
        }
        match self.tool.points() {
            Some(need) => self.points.len() == need,
            None => !self.segments.is_empty(),
        }
    }

    /// Whether the chain can close into a ring right now.
    ///
    /// Two segments are enough: a straight close adds the third, and a pending arc *is* the closing
    /// segment, so a chain of two lines with an arc waiting can finish the ring. This is the same
    /// predicate the ribbon's *Close* cell and the first-node highlight read, so a closure the
    /// document accepts is never greyed out by the chrome (U115).
    pub fn can_close(&self) -> bool {
        self.tool.closes() && !self.closed && self.segments.len() >= 2
    }

    /// Whether the tool is done with this drawing and it should be committed.
    ///
    /// A fixed tool finishes on its last point; a polyline finishes when the user closes the chain;
    /// an open polyline is committed explicitly, because a chain is a valid drawing. A pending arc
    /// never finishes a chain by itself — it still waits for the click that ends it — but a chain
    /// the user already closed through that arc is finished, because the closing segment is derived
    /// from the pending midpoint (ADR 0077).
    pub fn is_finished(&self) -> bool {
        self.closed || (self.pending_arc.is_none() && self.tool.points().is_some_and(|need| self.points.len() >= need))
    }

    /// Appends a click, which becomes a straight segment on a polyline and one point on a fixed tool.
    ///
    /// A path may touch or cross itself — the ring rules run only when it becomes a contour — but two
    /// equal neighbours would make a zero-length segment the document cannot store. A click that
    /// completes a fixed figure is judged against the figure before anything is stored, so a refused
    /// last point leaves the draft editable.
    pub fn push(&mut self, point: [Length; 2]) -> Result<(), DrawDraftError> {
        if self.closed {
            return Err(DrawDraftError::AlreadyClosed);
        }
        if let Some(through) = self.pending_arc {
            return self.finish_arc(through, point);
        }
        if let Some(need) = self.tool.points()
            && self.points.len() >= need
        {
            return Err(DrawDraftError::Complete { tool: self.tool });
        }
        if self.segments.len() >= MAX_CONTOUR_SEGMENTS || self.points.len() >= MAX_CONTOUR_SEGMENTS {
            return Err(DrawDraftError::Full);
        }
        if !point_in_range(point) {
            return Err(DrawDraftError::PointOutOfRange);
        }
        if !self.tool.closes() {
            if self.points.last() == Some(&point) {
                return Err(DrawDraftError::DuplicatePoint);
            }
            // A click that completes a fixed figure is validated before it is stored, exactly as a
            // close is: a figure the document refuses — three points on one line, an arc whose radius
            // cannot reach both ends — leaves the points that can still be corrected in place.
            if self.tool.points().is_some_and(|need| self.points.len() + 1 >= need) {
                self.path_with(Some(point), false)?;
            }
            self.points.push(point);
            return Ok(());
        }
        let Some(&previous) = self.points.last() else {
            self.points.push(point);
            return Ok(());
        };
        if previous == point && self.segments.is_empty() {
            return Err(DrawDraftError::DuplicatePoint);
        }
        let start = self.last_end().ok_or(DrawDraftError::TooFewPoints { need: 2, got: 0 })?;
        if start == point {
            return Err(DrawDraftError::DuplicatePoint);
        }
        self.segments.push(ContourSegment::line(start, point)?);
        self.points.push(point);
        Ok(())
    }

    /// Starts an arc at the chain's last end through `through`, waiting for the point that ends it.
    ///
    /// The arc is completed by the next [`DrawDraft::push`], and the following segment starts at its
    /// stored end rather than at the clicked one. The first click of a drawing only sets the start,
    /// exactly as it does for a straight segment.
    pub fn push_arc_through(&mut self, through: [Length; 2]) -> Result<(), DrawDraftError> {
        if self.pending_arc.is_some() {
            return Err(DrawDraftError::ArcInProgress);
        }
        if self.closed {
            return Err(DrawDraftError::AlreadyClosed);
        }
        if !self.tool.closes() && self.tool != DrawTool::Arc {
            return Err(DrawDraftError::NotClosable { tool: self.tool });
        }
        if self.segments.len() >= MAX_CONTOUR_SEGMENTS || self.points.len() >= MAX_CONTOUR_SEGMENTS {
            return Err(DrawDraftError::Full);
        }
        if !point_in_range(through) {
            return Err(DrawDraftError::PointOutOfRange);
        }
        if self.points.is_empty() || self.tool == DrawTool::Arc {
            // The Arc tool keeps three points and builds its one arc on demand, like every other
            // fixed tool; only a polyline grows a chain.
            if self.last_end() == Some(through) {
                return Err(DrawDraftError::DuplicatePoint);
            }
            self.points.push(through);
            return Ok(());
        }
        if self.last_end() == Some(through) {
            return Err(DrawDraftError::DuplicatePoint);
        }
        self.pending_arc = Some(through);
        Ok(())
    }

    /// Removes the last action: a close, then a pending arc, then the last segment.
    ///
    /// A closed draft is opened first, because a close that used a pending arc keeps that arc
    /// waiting: taking the arc before reopening would drop the closing segment and leave the chain
    /// looking straight. Returns `false` for an empty, open draft.
    pub fn undo(&mut self) -> bool {
        if self.closed {
            self.closed = false;
            return true;
        }
        if self.pending_arc.take().is_some() {
            return true;
        }
        if self.tool.closes() && self.segments.pop().is_some() {
            self.points.pop();
            if self.segments.is_empty() {
                // The anchor alone is not a drawing, so undoing the first segment clears it too.
                self.points.clear();
            }
            return true;
        }
        self.points.pop().is_some()
    }

    /// Closes the chain back to its first point.
    ///
    /// Only a polyline can close; a rectangle and a circle are closed by their constructors and a
    /// line and an arc stay open. A ring needs three segments, so a shorter chain is refused. A
    /// pending arc is the closing segment: it runs from the last stored end through its waiting
    /// midpoint to the first start, so a chain the user has already curved is finished by the arc
    /// they were drawing instead of demanding one more click (ADR 0077). The closed chain is
    /// validated before the state changes, so a draft that cannot become a path — for example
    /// because its last point repeats the first or its closing arc is degenerate — stays open and
    /// editable. The arc keeps waiting on the closed draft so `to_path` derives the same closing
    /// segment and undo can reopen the chain with the arc still there; a click on a closed draft is
    /// ignored, so the waiting arc cannot append a second one. Whether the ring is simple and
    /// non-degenerate is a ring rule that runs when the path becomes a contour.
    pub fn close(&mut self) -> Result<(), DrawDraftError> {
        if !self.tool.closes() {
            return Err(DrawDraftError::NotClosable { tool: self.tool });
        }
        if self.closed {
            return Err(DrawDraftError::AlreadyClosed);
        }
        let closing = self.closing_segment()?;
        let count = self.segments.len().saturating_add(usize::from(closing.is_some()));
        if count < 3 {
            return Err(DrawDraftError::TooFewPoints { need: 3, got: count });
        }
        let mut segments = self.segments.clone();
        if let Some(segment) = closing {
            segments.push(segment);
        }
        Path::new(segments, true).map_err(DrawDraftError::from)?;
        self.closed = true;
        Ok(())
    }

    /// The path these segments describe, if the tool has all of them.
    pub fn to_path(&self) -> Result<Path, DrawDraftError> {
        self.path_with(None, self.closed)
    }

    /// The path the draft would have if `next` were appended, or `None` when the draft already
    /// holds everything the tool takes.
    ///
    /// This is the preview: a rectangle shows its fourth side and a circle its whole rim while the
    /// pointer still moves, and a pending arc previews the arc it will become.
    pub fn preview_path(&self, next: [Length; 2]) -> Option<Path> {
        self.preview(next).ok().flatten()
    }

    /// The preview, with the reason a click at `next` cannot extend the draft.
    ///
    /// The caller keeps the last valid preview when this is an error, so a chain never blinks out
    /// at an intermediate click; the reason goes to the status line instead.
    pub fn preview(&self, next: [Length; 2]) -> Result<Option<Path>, DrawDraftError> {
        if self.closed || !point_in_range(next) {
            return Ok(None);
        }
        if self.pending_arc.is_none()
            && let Some(need) = self.tool.points()
            && self.points.len() >= need
        {
            return Ok(None);
        }
        if self.segments.len() >= MAX_CONTOUR_SEGMENTS {
            return Ok(None);
        }
        if self.last_end() == Some(next) {
            return Ok(None);
        }
        match self.path_with(Some(next), false) {
            Ok(path) => Ok(Some(path)),
            // A figure still short of its points is not a refusal: there is nothing to preview yet,
            // and a warning on the status line would name a click the person has not made.
            Err(DrawDraftError::TooFewPoints { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The one segment that runs from the last stored end back to the first stored start.
    ///
    /// A closed chain adds it only when the two ends do not already meet within the drawing joint
    /// tolerance, so a rounded arc end that lands on the first point closes the ring without a
    /// sliver segment in front of it (ADR 0072). A pending arc is that closing segment: it runs
    /// from the stored end through the midpoint the user already placed to the first start, so the
    /// chain is finished by the arc the user was drawing rather than by a straight tie (ADR 0077).
    fn closing_segment(&self) -> Result<Option<ContourSegment>, DrawDraftError> {
        let (Some(first), Some(last)) = (self.segments.first(), self.segments.last()) else {
            return Ok(None);
        };
        closing_segment(*first, *last, self.pending_arc)
    }

    /// The path with an optional extra click, built by the draft's tool.
    ///
    /// Every segment after an arc starts at the stored end of the previous one, so a chain the
    /// viewport drew is a chain the ring assembler accepts.
    fn path_with(&self, next: Option<[Length; 2]>, closed: bool) -> Result<Path, DrawDraftError> {
        if self.tool.closes() {
            let mut segments = self.segments.clone();
            if let Some(segment) = self.next_segment(next)? {
                segments.push(segment);
            }
            if segments.is_empty() {
                return Err(DrawDraftError::TooFewPoints { need: 2, got: 0 });
            }
            if closed {
                let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: segments.len() });
                };
                // A last end that already meets the first start within the drawing tolerance is the
                // closing joint itself; the same rule and the same pending arc as `close` build the
                // closing segment, so the validated ring and the committed path are one chain.
                if let Some(segment) = closing_segment(*first, *last, self.pending_arc)? {
                    segments.push(segment);
                }
            }
            return Path::new(segments, closed).map_err(DrawDraftError::from);
        }
        let mut points = self.points.clone();
        if let Some(next) = next {
            points.push(next);
        }
        let need = self.tool.points().unwrap_or(2);
        if points.len() < need {
            return Err(DrawDraftError::TooFewPoints { need, got: points.len() });
        }
        match self.tool {
            // The by-angle method places the same two points, so it commits the same line.
            DrawTool::Line | DrawTool::LineByAngle => Path::polyline(points, false).map_err(DrawDraftError::from),
            DrawTool::Arc => {
                let (Some(&start), Some(&through), Some(&end)) = (points.first(), points.get(1), points.get(2)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: points.len() });
                };
                Path::arc_through(start, through, end).map_err(DrawDraftError::from)
            }
            DrawTool::ArcFromCenter => {
                let (Some(&center), Some(&start), Some(&end)) = (points.first(), points.get(1), points.get(2)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: points.len() });
                };
                Path::arc_from_center(center, start, end).map_err(DrawDraftError::from)
            }
            // The third click stands one radius away from the start on the side the centre takes, so
            // the draft reads the number the plate showed back out of the point it placed.
            DrawTool::ArcByRadius => {
                let (Some(&start), Some(&end), Some(&side)) = (points.first(), points.get(1), points.get(2)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: points.len() });
                };
                let radius = distance(start, side)?;
                Path::arc_from_chord(start, end, radius, side).map_err(DrawDraftError::from)
            }
            DrawTool::Rectangle => {
                let (Some(&first), Some(&second)) = (points.first(), points.get(1)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() });
                };
                Path::rectangle(first, second).map_err(DrawDraftError::from)
            }
            DrawTool::RectangleFromCenter => {
                let (Some(&center), Some(&corner)) = (points.first(), points.get(1)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() });
                };
                Path::rectangle_from_center(center, corner).map_err(DrawDraftError::from)
            }
            DrawTool::RectangleFromCenterDirected => {
                let (Some(&center), Some(&direction), Some(&corner)) = (points.first(), points.get(1), points.get(2))
                else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: points.len() });
                };
                Path::rectangle_from_center_directed(center, direction, corner).map_err(DrawDraftError::from)
            }
            // A diameter tool clicks the same centre and rim point; the two differ only in the number
            // the plates let the person type, which the placed point already carries.
            DrawTool::Circle | DrawTool::CircleDiameter => {
                let (Some(&center), Some(&rim)) = (points.first(), points.get(1)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() });
                };
                Path::circle_through(center, rim).map_err(DrawDraftError::from)
            }
            DrawTool::CircleThreePoints => {
                let (Some(&first), Some(&second), Some(&third)) = (points.first(), points.get(1), points.get(2)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: points.len() });
                };
                Path::circle_three_points(first, second, third).map_err(DrawDraftError::from)
            }
            // A sphere and a cone are the round their figure encloses: the draft builds the circle a
            // sketch click would, which gives the preview, the plates and the radius the commit reads.
            DrawTool::Sphere | DrawTool::SphereDiameter | DrawTool::Cone | DrawTool::ConeDiameter => {
                let (Some(&center), Some(&rim)) = (points.first(), points.get(1)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() });
                };
                Path::circle_through(center, rim).map_err(DrawDraftError::from)
            }
            DrawTool::SphereThreePoints | DrawTool::ConeThreePoints => {
                let (Some(&first), Some(&second), Some(&third)) = (points.first(), points.get(1), points.get(2)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: points.len() });
                };
                Path::circle_three_points(first, second, third).map_err(DrawDraftError::from)
            }
            // A circle tangent to two lines is still a circle: the corner and one point on each line
            // fix the two lines, the fourth point is the centre the plates placed on the wedge's
            // bisector, and the radius is that centre's distance to either line.
            DrawTool::CircleTangent => {
                let (Some(&corner), Some(&first), Some(&second), Some(&center)) =
                    (points.first(), points.get(1), points.get(2), points.get(3))
                else {
                    return Err(DrawDraftError::TooFewPoints { need: 4, got: points.len() });
                };
                let (center, rim) = tangent_circle(corner, first, second, center)?;
                Path::circle_through(center, rim).map_err(DrawDraftError::from)
            }
            DrawTool::RectangleTilted => {
                let (Some(&corner), Some(&end), Some(&side)) = (points.first(), points.get(1), points.get(2)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 3, got: points.len() });
                };
                Path::rectangle_from_edge(corner, end, side).map_err(DrawDraftError::from)
            }
            DrawTool::RegularPolygon => {
                let (Some(&center), Some(&rim)) = (points.first(), points.get(1)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() });
                };
                Path::regular_polygon(center, rim, self.sides).map_err(DrawDraftError::from)
            }
            // Both other methods are the same regular polygon: the click names another point of the
            // figure, and the rim — radius and phase — is read out of it before the model sees it.
            DrawTool::PolygonApothem => {
                let (Some(&center), Some(&side)) = (points.first(), points.get(1)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() });
                };
                let rim = apothem_rim(center, side, self.sides)?;
                Path::regular_polygon(center, rim, self.sides).map_err(DrawDraftError::from)
            }
            DrawTool::PolygonByEdge => {
                let (Some(&corner), Some(&end)) = (points.first(), points.get(1)) else {
                    return Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() });
                };
                let (center, rim) = edge_rim(corner, end, self.sides)?;
                Path::regular_polygon(center, rim, self.sides).map_err(DrawDraftError::from)
            }
            DrawTool::Polyline => Err(DrawDraftError::TooFewPoints { need: 2, got: points.len() }),
        }
    }

    /// Completes the pending arc through `through` at `point` and clears the waiting state.
    fn finish_arc(&mut self, through: [Length; 2], point: [Length; 2]) -> Result<(), DrawDraftError> {
        if !point_in_range(point) {
            return Err(DrawDraftError::PointOutOfRange);
        }
        if self.segments.len() >= MAX_CONTOUR_SEGMENTS || self.points.len() >= MAX_CONTOUR_SEGMENTS {
            return Err(DrawDraftError::Full);
        }
        let Some(&anchor) = self.points.last() else {
            return Err(DrawDraftError::TooFewPoints { need: 3, got: 0 });
        };
        let start = self.segments.last().and_then(|segment| segment.end().ok()).unwrap_or(anchor);
        if start == point || through == point {
            return Err(DrawDraftError::DuplicatePoint);
        }
        let arc = ContourSegment::arc_through(start, through, point).map_err(|error| match error {
            ContourSegmentError::DegenerateArc => DrawDraftError::DuplicatePoint,
            other => DrawDraftError::Segment(other),
        })?;
        self.pending_arc = None;
        self.segments.push(arc);
        self.points.push(point);
        // An arc that ends on the chain's first start closes the ring, which is the one way a
        // closing click in arc mode can make a ring. The stored arc end is derived, so the joint is
        // judged with the drawing tolerance rather than exact equality; `close` validates the whole
        // ring before the draft becomes closed. A ring needs three segments; a shorter chain stays
        // open so the next click can still extend it.
        let meets_first = match self.segments.first() {
            Some(first) => arc.end_meets(*first)?,
            None => false,
        };
        if self.tool.closes() && meets_first && self.segments.len() >= 3 {
            self.close()?;
        }
        Ok(())
    }

    /// The segment a click would add to a polyline, or the arc a pending one would complete.
    fn next_segment(&self, next: Option<[Length; 2]>) -> Result<Option<ContourSegment>, DrawDraftError> {
        let Some(next) = next else {
            return Ok(None);
        };
        if let Some(through) = self.pending_arc {
            let Some(&anchor) = self.points.last() else {
                return Err(DrawDraftError::TooFewPoints { need: 3, got: 0 });
            };
            let start = self.segments.last().and_then(|segment| segment.end().ok()).unwrap_or(anchor);
            return Ok(Some(ContourSegment::arc_through(start, through, next)?));
        }
        let Some(start) = self.last_end() else {
            return Ok(None);
        };
        if start == next {
            return Err(DrawDraftError::DuplicatePoint);
        }
        Ok(Some(ContourSegment::line(start, next)?))
    }
}

/// Whether a point lies inside the coordinate range the document accepts.
fn point_in_range(point: [Length; 2]) -> bool {
    let max = MAX_CONTOUR_COORDINATE.micrometres();
    point.iter().all(|coordinate| {
        let value = coordinate.micrometres();
        (-max..=max).contains(&value)
    })
}

/// The whole-micrometre distance between two drawing points: the radius a plate measured.
///
/// Both points are already inside the document's range, so the difference fits a `f64` exactly
/// enough to round; a value that does not round is a point outside the range, which every caller
/// has already refused.
fn distance(from: [Length; 2], to: [Length; 2]) -> Result<Length, DrawDraftError> {
    let dx = (i128::from(to[0].micrometres()) - i128::from(from[0].micrometres())) as f64;
    let dy = (i128::from(to[1].micrometres()) - i128::from(from[1].micrometres())) as f64;
    let span = dx.hypot(dy);
    if !span.is_finite() || span > i64::MAX as f64 {
        return Err(DrawDraftError::PointOutOfRange);
    }
    Ok(Length::from_micrometres(span.round() as i64))
}

/// The segment that closes a chain from the end of `last` back to the start of `first`.
///
/// The two ends meeting within the drawing joint tolerance is the closing joint itself, so no
/// segment is added: a rounded arc end that lands on the first point closes the ring without a
/// sliver in front of it (ADR 0072). A pending arc becomes that closing segment — it runs from the
/// stored end through `through` to the first start — so a chain can finish on the arc the user was
/// drawing instead of a straight tie (ADR 0077). A straight close runs the other way round, from
/// the stored end to the first start. Both `close` and `to_path` call this one rule, so the ring
/// that was validated and the ring that is committed are the same chain.
fn closing_segment(
    first: ContourSegment,
    last: ContourSegment,
    through: Option<[Length; 2]>,
) -> Result<Option<ContourSegment>, DrawDraftError> {
    if last.end_meets(first)? {
        return Ok(None);
    }
    let start = last.end()?;
    let end = first.start()?;
    Ok(Some(match through {
        Some(through) => ContourSegment::arc_through(start, through, end)?,
        None => ContourSegment::line(start, end)?,
    }))
}

/// The side count a polygon is built with, kept inside the model's own range.
///
/// Every path into the draft's count — the ribbon's default, a pinned setting, a number typed at the
/// cursor — comes through here, so the document never receives a count it refuses.
const fn clamp_sides(sides: u32) -> u32 {
    if sides < MIN_POLYGON_SIDES {
        MIN_POLYGON_SIDES
    } else if sides > MAX_POLYGON_SIDES {
        MAX_POLYGON_SIDES
    } else {
        sides
    }
}

/// The rim point a circumscribed polygon's apothem names, in whole micrometres.
///
/// The click stands on a side's midpoint, `apothem` from the centre, and the polygon wraps the circle
/// of that radius: a vertex is `apothem / cos(pi/sides)` away, half a step counter-clockwise from the
/// clicked direction, so the side the person pointed at closes between two vertices. The point is
/// rounded once, exactly as the rim point of the inscribed method is, and the model recomputes every
/// vertex from it.
fn apothem_rim(center: [Length; 2], side: [Length; 2], sides: u32) -> Result<[Length; 2], DrawDraftError> {
    let apothem = distance(center, side)?.millimetres_f64();
    let offset = offset_from(center, side);
    let half_step = PI / f64::from(clamp_sides(sides));
    let radius = apothem / half_step.cos();
    if !radius.is_finite() {
        return Err(DrawDraftError::PointOutOfRange);
    }
    let angle = offset.y.atan2(offset.x) + half_step;
    point_from_millimetres(center, [angle.cos() * radius, angle.sin() * radius])
}

/// The centre and the rim point of a regular polygon drawn by one of its edges.
///
/// The edge runs from `corner` to `end` and is one side of the ring, so the polygon turns
/// counter-clockwise from it and its centre stands half a step off the edge's midpoint on the left,
/// `edge / (2 tan(pi/sides))` away. The rim point is the corner that was clicked: the model builds the
/// vertices from it, and the two clicked ends can miss their own clicks by a micrometre the way every
/// rounded figure in a path can.
fn edge_rim(corner: [Length; 2], end: [Length; 2], sides: u32) -> Result<([Length; 2], [Length; 2]), DrawDraftError> {
    let step = PI / f64::from(clamp_sides(sides));
    let edge = distance(corner, end)?.millimetres_f64();
    let offset = offset_from(corner, end);
    let span = offset.length();
    if !span.is_finite() || span <= 0.0 {
        return Err(DrawDraftError::DuplicatePoint);
    }
    let apothem = edge / (2.0 * step.tan());
    let rim = edge / (2.0 * step.sin());
    let left = DVec2::new(-offset.y / span, offset.x / span);
    // The offset is micrometres and the edge is millimetres: the midpoint is the edge's own length
    // along its direction, so the two readings meet in the apothem's unit.
    let middle = offset / span * (edge / 2.0);
    let center = point_from_millimetres(corner, [middle.x + left.x * apothem, middle.y + left.y * apothem])?;
    let to_corner = offset_from(center, corner);
    let reach = to_corner.length();
    if !reach.is_finite() || reach <= 0.0 {
        return Err(DrawDraftError::DuplicatePoint);
    }
    let rim_point = point_from_millimetres(center, [to_corner.x / reach * rim, to_corner.y / reach * rim])?;
    Ok((center, rim_point))
}

/// The centre and a rim point of the circle tangent to the two lines of a corner.
///
/// The corner is the point both lines pass through, `first` and `second` name one line each, and
/// `center` is the draft's own placed point on the wedge's bisector — the plates put it there, so a
/// typed radius is read back out of it instead of being remembered beside the points. The radius is
/// the perpendicular distance from that centre to the first line; the second line lies the same
/// distance away, because the legs and the placed centre come from one wedge. The whole figure is
/// whole micrometres, so the ring is a [`Path::circle_through`] of the placed centre and a rim point
/// one radius away, and a stored circle may miss exact tangency by the rounding every figure takes.
fn tangent_circle(
    corner: [Length; 2],
    first: [Length; 2],
    second: [Length; 2],
    center: [Length; 2],
) -> Result<([Length; 2], [Length; 2]), DrawDraftError> {
    let along = offset_from(corner, first);
    let other = offset_from(corner, second);
    if !wedge_between(along, other) {
        return Err(DrawDraftError::NoWedge);
    }
    let span = along.length();
    let to_center = offset_from(corner, center);
    let cross = along.x * to_center.y - along.y * to_center.x;
    // The legs are read in micrometres and the circle is built in the unit a placed point carries,
    // so the perpendicular distance is divided back into millimetres once.
    let radius = cross.abs() / span / 1_000.0;
    let rim = point_from_millimetres(center, [radius, 0.0])?;
    Ok((center, rim))
}

/// Whether two legs from one corner bound a wedge with an interior.
///
/// Two legs on one line — the same direction or the opposite one — have no bisector and no circle
/// that touches both, which is the one input this figure cannot take. The floor is a millionth of the
/// legs' own product, so a wedge narrower than any figure the document holds is one line.
fn wedge_between(along: DVec2, other: DVec2) -> bool {
    let spans = along.length() * other.length();
    if !spans.is_finite() || spans <= 0.0 {
        return false;
    }
    let sine = (along.x * other.y - along.y * other.x) / spans;
    sine.is_finite() && sine.abs() > 1.0e-6
}

/// The vector from `from` to `to`, in millimetres.
///
/// Both points are inside the document's range, so the difference fits a `f64` exactly enough to
/// round: the same reading [`distance`] takes of the same pair.
fn offset_from(from: [Length; 2], to: [Length; 2]) -> DVec2 {
    let x = i128::from(to[0].micrometres()) - i128::from(from[0].micrometres());
    let y = i128::from(to[1].micrometres()) - i128::from(from[1].micrometres());
    DVec2::new(x as f64, y as f64)
}

/// `anchor` moved by a millimetre offset, in whole micrometres, or a refusal outside the range.
///
/// The draft is view state, so a figure is constructed in millimetres here and crosses into `Length`
/// once, exactly where a click already crosses.
fn point_from_millimetres(anchor: [Length; 2], offset: [f64; 2]) -> Result<[Length; 2], DrawDraftError> {
    let max = MAX_CONTOUR_COORDINATE.micrometres() as f64;
    let mut point = [Length::ZERO; 2];
    for (index, slot) in point.iter_mut().enumerate() {
        let at = anchor.get(index).copied().ok_or(DrawDraftError::PointOutOfRange)?;
        let by = offset.get(index).copied().ok_or(DrawDraftError::PointOutOfRange)?;
        let value = at.micrometres() as f64 + by * 1_000.0;
        if !value.is_finite() || value.abs() > max {
            return Err(DrawDraftError::PointOutOfRange);
        }
        *slot = Length::from_micrometres(value.round() as i64);
    }
    Ok(point)
}

/// Why a drawing draft refused an edit.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum DrawDraftError {
    /// No drawing is in progress.
    #[error("no drawing is in progress")]
    NotStarted,
    /// A point lies outside the coordinate range the document accepts.
    #[error("the point is outside the drawing range")]
    PointOutOfRange,
    /// The point repeats the previous one, so the segment would have no length.
    #[error("a drawing point must differ from the previous one")]
    DuplicatePoint,
    /// The draft already holds the largest chain one contour ring can take.
    #[error("a drawing holds at most {MAX_CONTOUR_SEGMENTS} points")]
    Full,
    /// The draft needs more points for this action.
    #[error("the drawing needs at least {need} points, it has {got}")]
    TooFewPoints {
        /// The smallest accepted count.
        need: usize,
        /// The current count.
        got: usize,
    },
    /// The chain is already closed.
    #[error("the drawing is already closed")]
    AlreadyClosed,
    /// A fixed tool already has every point it needs.
    #[error("the {} tool is complete", tool.label())]
    Complete {
        /// The tool that is complete.
        tool: DrawTool,
    },
    /// Only a polyline can be closed by the user.
    #[error("the {} tool cannot be closed", tool.label())]
    NotClosable {
        /// The tool that refused the close.
        tool: DrawTool,
    },
    /// The chain already has an arc waiting for the click that ends it.
    #[error("the arc is still waiting for its end point")]
    ArcInProgress,
    /// The two legs of a corner lie on one line, so no circle can touch both.
    #[error("the two lines of the corner are parallel, so no circle is tangent to both")]
    NoWedge,
    /// A segment itself is invalid, for example two coincident ends.
    #[error(transparent)]
    Segment(#[from] ContourSegmentError),
    /// The segments do not form a path.
    #[error(transparent)]
    Path(#[from] PathError),
}

/// A path committed to the document, with the tool that drew it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawnNode {
    /// The created node: a path object, or the panel a contour cell cut to its ring.
    pub object: Id,
    /// The tool that produced the draft.
    pub tool: DrawTool,
    /// What the draft became: a path of its own, or a board cut to its ring.
    pub intent: DrawIntent,
    /// The open edit scope when the node is a body's profile, so the extrusion it awaits joins the
    /// same undo entry and Escape takes the profile back. `None` for every other figure.
    pub scope: Option<EditScope>,
}

impl DrawDraft {
    /// Commits the drawing as one `object.path.create`.
    ///
    /// `placement` is the work plane's frame relative to the target container. The command moves the
    /// chain so its creation pivot becomes the object's local zero, and stores that pivot position
    /// as the placement; the coordinates of the drawn figure are not the stored ones. A fixed tool
    /// commits its finished path, a polyline commits what it has whether it was closed or not. On
    /// success the caller drops the draft; a rejected path leaves it intact so the user can undo or
    /// cancel.
    pub fn commit(&self, session: &mut Session, parent: Id, placement: Placement, lang: Lang) -> Result<Id, String> {
        self.commit_in(None, session, parent, placement, None, lang)
    }

    /// Commits the drawing as one step of an open edit scope.
    ///
    /// A body's profile enters the document now and becomes its solid when the height is accepted;
    /// the scope is what makes the two commands one undo entry and lets Escape take the profile back
    /// (ADR 0092, 0138). Every other caller passes no scope and gets the plain history entry.
    pub(crate) fn commit_in(
        &self,
        scope: Option<EditScope>,
        session: &mut Session,
        parent: Id,
        placement: Placement,
        name: Option<&str>,
        lang: Lang,
    ) -> Result<Id, String> {
        let path = self.to_path().map_err(|error| error.to_string())?;
        let name = name.map_or_else(|| Message::DrawingName.with(lang, [self.tool.label().text(lang)]), str::to_owned);
        let params = json(&ObjectPathCreate { parent, name, path, placement })?;
        let outcome = match scope {
            Some(scope) => {
                session.dispatch_in(scope, OBJECT_PATH_CREATE_ID, &params).map_err(|error| error.to_string())?
            }
            None => dispatch(session, OBJECT_PATH_CREATE_ID, &params)?,
        };
        outcome.created_id().ok_or_else(|| "the path command created no node".to_owned())
    }
}

#[cfg(test)]
#[path = "draw_tests.rs"]
mod tests;
