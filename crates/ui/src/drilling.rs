//! The drill a maker places by hand: two clicks name the mouth and the axis, and the card names the
//! bores.
//!
//! A drilling is authored the way K3 authors one (ADR 0272, ADR 0274): a segment whose first point is
//! the start both bores are measured from, whose direction is the axis, and whose card holds two
//! bores — the **main** one, which runs forward along the line, and the **response** one, which runs
//! backwards from the same start. This module is the gesture before the command: the two snapped
//! points, the numbers the card holds, and what they name once both clicks have landed. It writes
//! nothing; `Editor::commit_drilling` is the one command that stores the segment.
//!
//! The numbers start as K3's own card does — a five millimetre bore that leaves the material it meets,
//! and no second bore — so the shortest useful hole is one click pair and no typing. A bore switched
//! from *through* to *blind* starts at ten millimetres, because a blind bore's depth is a number a
//! person must give and a zero would be a refusal (ADR 0272).
//!
//! A click on a surface needs no second click to name the axis: the face under the hand is a face or
//! an end, the document knows which, and the line runs into the material along that face's normal for
//! the main bore's depth (U132). That is the **phantom**: the first click names the plane and the
//! mouth, the hand slides the mouth on the plane while the card prints the mouth's offsets from the
//! face's two edges, and the second click commits. The free two-click segment stays for an angled
//! hole, and `R` turns a phantom round.
//!
//! Refuses a click that repeats the one before it and a second click that leaves the draft short; the
//! engine refuses a segment whose axis crosses no panel, because that is a question only the document
//! can answer.
//!
//! Changes when: the drill gesture, its defaults or what the card stores changes.

use geom::{DQuat, DVec3};
use model::{Bore, BoreDepth, DrillingSegment, MAX_BORE_DEPTH, MAX_BORE_DIAMETER, MAX_LINE_LENGTH, Placement};
use text::{Lang, Message};
use units::Length;

use crate::point_fields::FieldLabel;
use crate::tool_card::{ToolChoice, ToolCommit, ToolParam, ToolRow, ToolView};

/// The diameter a freshly armed drill names: five millimetres.
///
/// K3's own card example is a through five millimetre bore (`docs/domain/k3-file.md` › Drilling as
/// K3 authors it), so the shortest useful hole needs no typing at all.
pub const DEFAULT_DIAMETER: Length = Length::from_micrometres(5_000);

/// The depth a bore takes the moment it is switched from *through* to *blind*: ten millimetres.
///
/// A blind bore's depth is a number a person gives, so the switch has to start somewhere a board can
/// hold; a through bore stores no number at all ([`BoreDepth::Through`]).
pub const DEFAULT_DEPTH: Length = Length::from_micrometres(10_000);

/// Which of the three states a bore of the card is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoreKind {
    /// The bore is not wanted: the panel it would cross receives nothing.
    Absent,
    /// A blind bore: the depth is the number on the card.
    Blind,
    /// The bore leaves the material it meets, so the crossed panel's own thickness is its depth.
    Through,
}

impl BoreKind {
    /// Every state, in the order the card's chips draw them.
    pub const ALL: [Self; 3] = [Self::Absent, Self::Blind, Self::Through];

    /// The chip that names this state.
    pub const fn label(self) -> Message {
        match self {
            Self::Absent => Message::BoreAbsent,
            Self::Blind => Message::BoreBlind,
            Self::Through => Message::BoreThrough,
        }
    }

    /// The state a chip index names, or `None` for an index the card does not draw.
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Absent),
            1 => Some(Self::Blind),
            2 => Some(Self::Through),
            _ => None,
        }
    }

    /// The chip this state sits on.
    pub const fn index(self) -> usize {
        match self {
            Self::Absent => 0,
            Self::Blind => 1,
            Self::Through => 2,
        }
    }

    /// How the bore travels: a number for a blind bore, the material for a through one.
    pub const fn depth(self, depth: Length) -> BoreDepth {
        match self {
            Self::Blind => BoreDepth::Blind(depth),
            Self::Absent | Self::Through => BoreDepth::Through,
        }
    }
}

/// One bore as the card holds it: whether it is wanted, how wide and how deep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoreDraft {
    kind: BoreKind,
    diameter: Length,
    depth: Length,
}

impl BoreDraft {
    /// A bore in one of the card's states, five millimetres across and ten deep when it is blind.
    pub const fn new(kind: BoreKind) -> Self {
        Self { kind, diameter: DEFAULT_DIAMETER, depth: DEFAULT_DEPTH }
    }

    /// The state the card's chips show.
    pub const fn kind(self) -> BoreKind {
        self.kind
    }

    /// The diameter the card holds.
    pub const fn diameter(self) -> Length {
        self.diameter
    }

    /// The blind depth the card holds; a through bore stores none of it.
    pub const fn depth(self) -> Length {
        self.depth
    }

    /// Switches the bore's state, keeping the numbers it already holds.
    pub fn set_kind(&mut self, kind: BoreKind) {
        self.kind = kind;
    }

    /// Stores the diameter the field committed, refusing one the document cannot hold.
    pub fn set_diameter(&mut self, diameter: Length) -> Result<(), DrillingDraftError> {
        if !diameter.is_positive() || diameter.micrometres() > MAX_BORE_DIAMETER.micrometres() {
            return Err(DrillingDraftError::Bore);
        }
        self.diameter = diameter;
        Ok(())
    }

    /// Stores the blind depth the field committed, refusing one the document cannot hold.
    pub fn set_depth(&mut self, depth: Length) -> Result<(), DrillingDraftError> {
        if !depth.is_positive() || depth.micrometres() > MAX_BORE_DEPTH.micrometres() {
            return Err(DrillingDraftError::Bore);
        }
        self.depth = depth;
        Ok(())
    }

    /// The draft of a bore the document already holds, so the card edits what is stored.
    ///
    /// A through bore keeps the default depth beside it: the number is not stored, and switching the
    /// bore to blind must not start from zero.
    pub fn of(bore: Option<Bore>) -> Self {
        match bore {
            None => Self::new(BoreKind::Absent),
            Some(bore) => {
                let (kind, depth) = match bore.depth() {
                    BoreDepth::Blind(depth) => (BoreKind::Blind, depth),
                    BoreDepth::Through => (BoreKind::Through, DEFAULT_DEPTH),
                };
                Self { kind, diameter: bore.diameter(), depth }
            }
        }
    }

    /// The bore the segment stores, or `None` when it is not wanted.
    pub fn bore(self) -> Result<Option<Bore>, DrillingDraftError> {
        match self.kind {
            BoreKind::Absent => Ok(None),
            kind => Ok(Some(Bore::new(self.diameter, kind.depth(self.depth))?)),
        }
    }
}

/// Why the two clicks name no segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DrillingDraftError {
    /// The draft needs both points before it names an axis.
    #[error("a drilling needs a start and an end point")]
    NotEnoughPoints,
    /// The second click repeats the first, so the axis has no direction.
    #[error("the end point repeats the start point")]
    NoAxis,
    /// The card names no bore at all, so the segment would drill nothing.
    #[error("a drilling needs at least one bore")]
    NoBore,
    /// The card's numbers are outside what the document holds.
    #[error("the bore's numbers are out of range")]
    Bore,
    /// The document refused the segment's frame.
    #[error("the drilling's frame is not a rigid placement")]
    Placement,
}

impl DrillingDraftError {
    /// The sentence the tool card shows, in the language the caller draws in.
    pub const fn message(self) -> Message {
        match self {
            Self::NotEnoughPoints | Self::NoAxis => Message::DrillingNeedTwoPoints,
            Self::NoBore => Message::DrillingNoBore,
            Self::Bore | Self::Placement => Message::DrillingUnusable,
        }
    }
}

impl From<model::DrillingError> for DrillingDraftError {
    fn from(_: model::DrillingError) -> Self {
        Self::Bore
    }
}

/// How far one arrow press moves the phantom along the face's own edge, in millimetres.
pub const EDGE_STEP: Length = Length::from_micrometres(1_000);

/// How far an arrow press moves it with Shift held: the system pitch of a cabinet.
pub const EDGE_STEP_LARGE: Length = Length::from_micrometres(32_000);

/// The face a click named: the direction into the material and the two edges the mouth is measured
/// from (U132).
///
/// The document decides whether the face under the hand is a plate or an end, so the maker is asked
/// nothing: the plane's normal is the direction into the material, and the two in-plane directions
/// are the panel's own edges, so the offsets the card prints are the coordinates a shop thinks in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrillPlane {
    /// The unit direction into the material, in world millimetres.
    normal: DVec3,
    /// The unit direction of the first edge the offsets are measured from, in world millimetres.
    across: DVec3,
    /// The unit direction of the second edge, in world millimetres.
    along: DVec3,
    /// The world point both offsets are measured from: the face's own zero corner.
    corner: DVec3,
    /// The panel's local axes the two offsets are measured along, 0 to 2.
    axes: [usize; 2],
}

impl DrillPlane {
    /// The plane a face names, or `None` when its frame is not one a hole can be measured in.
    ///
    /// The normal points into the material and the two edge directions run from the face's zero
    /// corner; a caller that cannot give all three a direction gets no phantom rather than a plane
    /// made up here.
    pub fn new(normal: DVec3, across: DVec3, along: DVec3, corner: DVec3, axes: [usize; 2]) -> Option<Self> {
        let normal = normal.try_normalize()?;
        let across = across.try_normalize()?;
        let along = along.try_normalize()?;
        if !corner.is_finite() || axes.iter().any(|axis| *axis > 2) || axes[0] == axes[1] {
            return None;
        }
        Some(Self { normal, across, along, corner, axes })
    }

    /// The unit direction into the material, in world millimetres.
    pub const fn normal(self) -> DVec3 {
        self.normal
    }

    /// The panel's local axes the two offsets are measured along.
    pub const fn axes(self) -> [usize; 2] {
        self.axes
    }

    /// The same plane with the line running out of the material instead of into it.
    pub fn flipped(self) -> Self {
        Self { normal: -self.normal, ..self }
    }

    /// The mouth on this plane nearest `point`: the point itself flattened onto the face.
    pub fn mouth(self, point: DVec3) -> Option<[Length; 3]> {
        if !point.is_finite() {
            return None;
        }
        let flat = point - self.normal * (point - self.corner).dot(self.normal);
        store(flat)
    }

    /// Where the line ends when it runs `length` into the material from `mouth`.
    pub fn end(self, mouth: [Length; 3], length: Length) -> Option<[Length; 3]> {
        let start = world(mouth);
        let end = start + self.normal * length.millimetres_f64();
        store(end)
    }

    /// The mouth's distance from the face's two edges, in the order [`Self::axes`] names them.
    pub fn offsets(self, mouth: [Length; 3]) -> [Length; 2] {
        let from = world(mouth) - self.corner;
        [
            Length::from_millimetres_f64(from.dot(self.across)).unwrap_or_default(),
            Length::from_millimetres_f64(from.dot(self.along)).unwrap_or_default(),
        ]
    }

    /// The mouth moved by `delta` along one of the two edges, or `None` for a third axis.
    pub fn stepped(self, mouth: [Length; 3], axis: usize, delta: Length) -> Option<[Length; 3]> {
        let direction = match axis {
            0 => self.across,
            1 => self.along,
            _ => return None,
        };
        store(world(mouth) + direction * delta.millimetres_f64())
    }
}

/// A point back in document lengths, or nothing when it is not a representable micrometre value.
fn store(point: DVec3) -> Option<[Length; 3]> {
    let [x, y, z] = point.to_array();
    Some([Length::from_millimetres_f64(x)?, Length::from_millimetres_f64(y)?, Length::from_millimetres_f64(z)?])
}

/// The segment being drawn: its two points, its two bores and the refusal of the last click.
#[derive(Clone, Debug, PartialEq)]
pub struct DrillingDraft {
    points: Vec<[Length; 3]>,
    near: BoreDraft,
    far: BoreDraft,
    /// How long the line is drawn; born as long as the main bore is deep.
    length: Length,
    refusal: Option<Message>,
    /// The face the first click named, while the hand slides the mouth on it (U132).
    plane: Option<DrillPlane>,
}

impl DrillingDraft {
    /// An empty draft with the card's defaults: a through five millimetre **main** bore, no response.
    ///
    /// The main bore is the one the line runs forward into, so the default hole is the one the maker
    /// is aiming at; the response is the panel behind the start and is named only when it exists.
    pub fn new() -> Self {
        Self {
            points: Vec::new(),
            near: BoreDraft::new(BoreKind::Absent),
            far: BoreDraft::new(BoreKind::Through),
            length: DEFAULT_DEPTH,
            refusal: None,
            plane: None,
        }
    }

    /// The points placed so far: the mouth, then a point along the axis.
    pub fn points(&self) -> &[[Length; 3]] {
        &self.points
    }

    /// The near bore as the card holds it.
    pub const fn near(&self) -> BoreDraft {
        self.near
    }

    /// The far bore as the card holds it.
    pub const fn far(&self) -> BoreDraft {
        self.far
    }

    /// The line's own length, which the card edits beside the bores.
    pub const fn length(&self) -> Length {
        self.length
    }

    /// Stores the line's length, refusing one that is no segment.
    pub fn set_length(&mut self, length: Length) -> Result<(), DrillingDraftError> {
        if !length.is_positive() || length.micrometres() > MAX_LINE_LENGTH.micrometres() {
            return Err(DrillingDraftError::Bore);
        }
        self.length = length;
        self.refresh_axis();
        Ok(())
    }

    /// The face the first click named, or `None` while the tool is the free two-click segment.
    pub const fn plane(&self) -> Option<DrillPlane> {
        self.plane
    }

    /// Starts the phantom: the click named the mouth and the face, so the axis is the face's own
    /// inward normal and the second click is the commit (U132).
    pub fn start_phantom(&mut self, mouth: [Length; 3], plane: DrillPlane) {
        self.plane = Some(plane);
        self.points.clear();
        self.points.push(mouth);
        self.refusal = None;
        self.refresh_axis();
    }

    /// Slides the phantom's mouth to the place the hand names on the same face.
    pub fn follow(&mut self, mouth: [Length; 3]) {
        if self.plane.is_none() {
            return;
        }
        self.points.truncate(1);
        if let Some(slot) = self.points.first_mut() {
            *slot = mouth;
        }
        self.refresh_axis();
    }

    /// Moves the mouth one step along one of the two edges the card prints; false when it did not.
    pub fn step(&mut self, axis: usize, delta: Length) -> bool {
        let (Some(plane), Some(mouth)) = (self.plane, self.points.first().copied()) else {
            return false;
        };
        let Some(moved) = plane.stepped(mouth, axis, delta) else {
            return false;
        };
        self.follow(moved);
        true
    }

    /// Turns the phantom round: the line runs out of the material instead of into it (`R`).
    pub fn flip(&mut self) -> bool {
        let Some(plane) = self.plane else {
            return false;
        };
        self.plane = Some(plane.flipped());
        self.refresh_axis();
        true
    }

    /// Where the mouth stands on the face: its distance from the two edges, in the card's order.
    pub fn offsets(&self) -> Option<[Length; 2]> {
        let plane = self.plane?;
        let mouth = self.points.first().copied()?;
        Some(plane.offsets(mouth))
    }

    /// The panel's local axes the two offsets are measured along, for the card's letters.
    pub const fn offset_axes(&self) -> Option<[usize; 2]> {
        match self.plane {
            Some(plane) => Some(plane.axes()),
            None => None,
        }
    }

    /// Stores a typed offset, moving the mouth by the difference; false when it names no offset.
    pub fn set_offset(&mut self, axis: usize, value: Length) -> bool {
        let Some(held) = self.offsets().and_then(|offsets| offsets.get(axis).copied()) else {
            return false;
        };
        let delta = Length::from_micrometres(value.micrometres().saturating_sub(held.micrometres()));
        self.step(axis, delta)
    }

    /// How long the phantom's line is: the main bore's own depth when it is blind, and the line's
    /// own length when the bore leaves the material (U132).
    pub fn axis_length(&self) -> Length {
        match self.far.kind() {
            BoreKind::Blind => self.far.depth(),
            BoreKind::Absent | BoreKind::Through => self.length,
        }
    }

    /// Draws the phantom's line again from the mouth, because the length or the face changed.
    ///
    /// The card's numbers are the draft's own, so a bore switched to blind or a typed length moves
    /// the line without a second click; a free segment has no axis to refresh.
    pub fn refresh_axis(&mut self) {
        let (Some(plane), Some(mouth)) = (self.plane, self.points.first().copied()) else {
            return;
        };
        let Some(end) = plane.end(mouth, self.axis_length()) else {
            return;
        };
        self.points.truncate(1);
        self.points.push(end);
    }

    /// Sets the state of the bore the card's row `row` names, or reports that it names none.
    ///
    /// The card draws the **main** bore first and the response second, because the main one is the
    /// hole the line drills forward and the one a maker is aiming at; the mapping lives here so a
    /// surface never re-derives it from the drawing order (U131).
    pub fn set_kind_by_row(&mut self, row: usize, kind: BoreKind) -> bool {
        match row {
            0 => self.far.set_kind(kind),
            1 => self.near.set_kind(kind),
            _ => return false,
        }
        self.refresh_axis();
        true
    }

    /// The near bore for mutation, which the card's chips and fields write.
    pub fn near_mut(&mut self) -> &mut BoreDraft {
        &mut self.near
    }

    /// The far bore for mutation, which the card's chips and fields write.
    pub fn far_mut(&mut self) -> &mut BoreDraft {
        &mut self.far
    }

    /// The refusal of the last click, until the next point lands or the tool is dropped.
    pub const fn refusal(&self) -> Option<Message> {
        self.refusal
    }

    /// The step the draft waits for, in the maker's words and with the keys it takes (U133).
    ///
    /// It reads the draft's own state: the face a click named and the mouth it placed are the whole
    /// difference between the three sentences, so the bar never keeps a second machine beside this one.
    pub fn hint(&self) -> Message {
        if self.plane.is_some() {
            Message::DrillingStepFace
        } else if self.points.is_empty() {
            Message::DrillingStepMouth
        } else {
            Message::DrillingStepAxis
        }
    }

    /// Whether both points have landed, which is the click the segment commits on.
    ///
    /// A phantom is finished the moment it is born — the face named the axis — so its points never
    /// make it finished: its own second click is the commit.
    pub fn is_finished(&self) -> bool {
        self.plane.is_none() && self.points.len() >= 2
    }

    /// Adds a clicked point, or refuses it and says why.
    ///
    /// A repeat of the point before it names no axis and is dropped again, so the draft keeps the
    /// mouth the maker already placed; a third click changes nothing, because a segment is two
    /// points and the commit takes the second one.
    pub fn push(&mut self, point: [Length; 3]) -> Result<(), DrillingDraftError> {
        if self.plane.is_some() {
            // A click on a live phantom is its commit, which the caller takes before this: the
            // phantom's axis was named by the face and never by a second point.
            return Ok(());
        }
        if self.points.last() == Some(&point) {
            self.refusal = Some(Message::DrillingNeedTwoPoints);
            return Err(DrillingDraftError::NoAxis);
        }
        if self.is_finished() {
            return Ok(());
        }
        self.points.push(point);
        self.refusal = None;
        Ok(())
    }

    /// Drops the axis point, so the next click names the direction again and the mouth stands.
    ///
    /// The editor calls this when the document refused the commit: the mouth and the card's numbers
    /// are what the maker keeps, and the axis is what has to be re-aimed. Without it a refused
    /// commit would leave a finished draft, and every further click would change nothing (K10).
    /// Returns whether a point was dropped.
    pub fn reopen(&mut self) -> bool {
        if self.plane.is_some() {
            // A refused phantom keeps the face and the mouth: the maker slides it to a place that
            // crosses a panel instead of naming the plane again (U132).
            return false;
        }
        let was_finished = self.is_finished();
        self.points.truncate(1);
        was_finished
    }

    /// The frame the two points name: the mouth as the origin and the segment's direction as `+Z`.
    ///
    /// A placement is the document's one way to store a rigid frame (ADR 0024), so the axis needs no
    /// field of its own: the origin is the hole's centre and the rotation takes the local `+Z` to the
    /// direction the second click named.
    pub fn placement(&self) -> Result<Placement, DrillingDraftError> {
        let (Some(first), Some(second)) = (self.points.first(), self.points.get(1)) else {
            return Err(DrillingDraftError::NotEnoughPoints);
        };
        let origin = world(*first);
        let axis = world(*second) - origin;
        if !axis.is_finite() || axis.length() <= 1.0e-6 {
            return Err(DrillingDraftError::NoAxis);
        }
        let rotation = DQuat::from_rotation_arc(DVec3::Z, axis.normalize());
        Placement::new(origin, rotation).map_err(|_| DrillingDraftError::Placement)
    }

    /// The two bores the segment stores, or why the card names none.
    pub fn bores(&self) -> Result<(Option<Bore>, Option<Bore>), DrillingDraftError> {
        let near = self.near.bore()?;
        let far = self.far.bore()?;
        if near.is_none() && far.is_none() {
            return Err(DrillingDraftError::NoBore);
        }
        Ok((near, far))
    }

    /// The segment's frame and bores in one reading, which the commit and the ghost share.
    pub fn figure(&self) -> Result<(Placement, Option<Bore>, Option<Bore>), DrillingDraftError> {
        let placement = self.placement()?;
        let (near, far) = self.bores()?;
        Ok((placement, near, far))
    }
}

impl DrillingDraft {
    /// The card of a segment the document already holds: its two bores and no points to place.
    ///
    /// The inspector edits a stored drilling through the same rows the tool draws before the click,
    /// so the number at the hand and the number in the panel are one reading (ADR 0119, K10).
    pub fn of_segment(segment: &DrillingSegment) -> Self {
        Self {
            points: Vec::new(),
            near: BoreDraft::of(segment.near()),
            far: BoreDraft::of(segment.far()),
            length: segment.length(),
            refusal: None,
            plane: None,
        }
    }

    /// The card both surfaces draw: a row of chips per bore and a number for what each one holds.
    ///
    /// A bore that is not wanted draws its chips and no number, and a through bore draws no depth at
    /// all, because it stores none: the crossed panel's own thickness is the number (ADR 0272). The
    /// title is the caller's — the tool's name before the click, the node's own in the inspector.
    pub fn view(&self, title: Message, lang: Lang) -> ToolView {
        let mut rows = Vec::new();
        // The card names the main bore first: it is the one the line drills forward, and the response
        // is the panel behind the start (U131).
        for (bore, (diameter, diameter_label, depth, depth_label)) in [
            (
                self.far,
                (ToolParam::FarDiameter, Message::DrillingFarDiameter, ToolParam::FarDepth, Message::DrillingFarDepth),
            ),
            (
                self.near,
                (
                    ToolParam::NearDiameter,
                    Message::DrillingNearDiameter,
                    ToolParam::NearDepth,
                    Message::DrillingNearDepth,
                ),
            ),
        ] {
            if bore.kind() == BoreKind::Absent {
                continue;
            }
            rows.push(bore_row(diameter, diameter_label, bore.diameter(), MAX_BORE_DIAMETER));
            if bore.kind() == BoreKind::Blind {
                rows.push(bore_row(depth, depth_label, bore.depth(), MAX_BORE_DEPTH));
            }
        }
        // A phantom prints where its mouth stands on the face: the two offsets a shop names, in the
        // panel's own axes, so the arrows and the typed number move the same place (U132).
        if let (Some(offsets), Some(axes)) = (self.offsets(), self.offset_axes()) {
            for (index, (offset, axis)) in offsets.into_iter().zip(axes).enumerate() {
                let param = if index == 0 { ToolParam::FirstOffset } else { ToolParam::SecondOffset };
                rows.push(offset_row(param, axis, offset));
            }
        }
        rows.push(bore_row(ToolParam::LineLength, Message::DrillingLineLength, self.length, MAX_BORE_DEPTH));
        ToolView {
            title: Some(title),
            choices: vec![
                self.choice(Message::DrillingFarBore, self.far),
                self.choice(Message::DrillingNearBore, self.near),
            ],
            records: None,
            rows,
            toggle: None,
            commit: ToolCommit::Gesture,
            note: self.refusal.map(|message| message.text(lang).to_owned()),
        }
    }

    /// The chips of one bore: not wanted, blind, or through.
    fn choice(&self, label: Message, bore: BoreDraft) -> ToolChoice {
        ToolChoice {
            label: Some(label),
            options: BoreKind::ALL.map(BoreKind::label).to_vec(),
            chosen: bore.kind().index(),
        }
    }
}

/// One offset of the drill's card: the mouth's distance from an edge, lettered by the panel's own
/// axis so a card and a workshop drawing name the same direction.
fn offset_row(param: ToolParam, axis: usize, value: Length) -> ToolRow {
    let symbol = match axis {
        0 => "x",
        1 => "y",
        _ => "z",
    };
    ToolRow {
        param,
        label: Some(FieldLabel::Symbol(symbol)),
        value: value.millimetres_f64(),
        unit: "mm",
        range: 0.0..=MAX_LINE_LENGTH.millimetres_f64(),
        decimals: 1,
        locked: false,
        disabled: false,
        centre: false,
    }
}

/// One number of the drill's card: a whole millimetre, named by the bore it belongs to.
fn bore_row(param: ToolParam, label: Message, value: Length, max: Length) -> ToolRow {
    ToolRow {
        param,
        label: Some(FieldLabel::Word(label)),
        value: value.millimetres_f64(),
        unit: "mm",
        range: 1.0..=max.millimetres_f64(),
        decimals: 1,
        locked: false,
        disabled: false,
        centre: false,
    }
}

impl Default for DrillingDraft {
    fn default() -> Self {
        Self::new()
    }
}

/// A snapped point in whole millimetres, the frame a placement is stored in.
fn world(point: [Length; 3]) -> DVec3 {
    DVec3::new(point[0].millimetres_f64(), point[1].millimetres_f64(), point[2].millimetres_f64())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn point(x: i64, y: i64, z: i64) -> [Length; 3] {
        [x, y, z].map(|value| Length::from_millimetres(value).unwrap_or_default())
    }

    fn mm(value: i64) -> Length {
        Length::from_millimetres(value).unwrap_or_default()
    }

    #[test]
    fn two_points_name_a_mouth_and_an_axis_and_the_default_is_one_through_bore() {
        let mut draft = DrillingDraft::new();
        assert_eq!(draft.placement(), Err(DrillingDraftError::NotEnoughPoints), "one point is no axis");
        draft.push(point(100, 100, 0)).expect("the mouth");
        assert!(!draft.is_finished(), "the mouth alone names no axis");
        draft.push(point(100, 100, 40)).expect("a point along the axis");
        assert!(draft.is_finished());
        let placement = draft.placement().expect("a placed segment");
        assert_eq!(placement.translation(), DVec3::new(100.0, 100.0, 0.0), "the mouth is the origin");
        let axis = placement.transform_vector(DVec3::Z);
        assert!(axis.abs_diff_eq(DVec3::Z, 1.0e-9), "the second click is straight down the axis: {axis:?}");
        let (near, far) = draft.bores().expect("the default bores");
        assert_eq!(far.map(Bore::diameter), Some(DEFAULT_DIAMETER), "the main bore is the one the line drills");
        assert_eq!(far.map(Bore::depth), Some(BoreDepth::Through), "one click pair drills a through hole");
        assert!(near.is_none(), "the response bore is behind the start and is asked for when it exists");
    }

    #[test]
    fn the_draft_names_the_step_it_waits_for_in_each_of_its_three_states() {
        // U133: one sentence per step, owned by the draft, so the status bar follows the gesture
        // instead of keeping a second machine beside it.
        let mut draft = DrillingDraft::new();
        assert_eq!(draft.hint(), Message::DrillingStepMouth, "an empty drill wants the mouth");
        draft.push(point(100, 100, 0)).expect("the mouth");
        assert_eq!(draft.hint(), Message::DrillingStepAxis, "a mouth alone wants the axis");
        draft.push(point(100, 100, 40)).expect("a point along the axis");
        assert_eq!(draft.hint(), Message::DrillingStepAxis, "a finished segment still names one click pair");
        let plane = DrillPlane::new(DVec3::NEG_X, DVec3::Y, DVec3::Z, DVec3::new(700.0, 0.0, 0.0), [1, 2])
            .expect("an end's plane");
        draft.start_phantom(point(700, 120, 9), plane);
        assert_eq!(
            draft.hint(),
            Message::DrillingStepFace,
            "a face named the axis, so the next click places the mouth"
        );
    }

    #[test]
    fn a_face_names_the_axis_and_the_phantom_runs_into_the_material_for_the_main_bores_depth() {
        // The click names the plane, and the program answers the question the maker would have been
        // asked: an end's inward normal is the axis, and the main bore's depth is the line (U132).
        let plane = DrillPlane::new(DVec3::NEG_X, DVec3::Y, DVec3::Z, DVec3::new(700.0, 0.0, 0.0), [1, 2])
            .expect("an end's plane");
        let mut draft = DrillingDraft::new();
        draft.far_mut().set_kind(BoreKind::Blind);
        draft.far_mut().set_depth(mm(30)).expect("a depth");
        draft.start_phantom(point(700, 120, 9), plane);
        assert!(!draft.is_finished(), "the face named the axis, so the next click is the commit");
        assert_eq!(draft.points().len(), 2, "the line is drawn from the mouth already");
        assert_eq!(world(draft.points()[1]), DVec3::new(670.0, 120.0, 9.0), "thirty millimetres into the board");
        assert_eq!(draft.offsets(), Some([mm(120), mm(9)]), "the mouth's place from the face's two edges");
        assert_eq!(draft.offset_axes(), Some([1, 2]), "an end is measured along the panel's y and its thickness");

        // The card prints the offsets the arrows step, so the hand and the field name one place.
        let view = draft.view(Message::ToolDrill, Lang::En);
        let printed = |param: ToolParam| view.rows.iter().find(|row| row.param == param).map(|row| row.value);
        assert_eq!(printed(ToolParam::FirstOffset), Some(120.0));
        assert_eq!(printed(ToolParam::SecondOffset), Some(9.0));

        // The arrows step one millimetre, or thirty-two with Shift, along the face's own edges.
        assert!(draft.step(0, EDGE_STEP));
        assert_eq!(draft.offsets(), Some([mm(121), mm(9)]));
        assert!(draft.step(0, EDGE_STEP_LARGE));
        assert_eq!(draft.offsets(), Some([mm(153), mm(9)]), "Shift steps the system pitch");
        assert!(draft.set_offset(1, mm(20)), "a typed offset moves the mouth too");
        assert_eq!(draft.offsets(), Some([mm(153), mm(20)]));
        assert_eq!(world(draft.points()[1]), DVec3::new(670.0, 153.0, 20.0), "and the line moves with it");

        // `R` turns the line round: the same mouth, the opposite direction.
        assert!(draft.flip());
        assert_eq!(world(draft.points()[1]), DVec3::new(730.0, 153.0, 20.0), "the line runs out of the material");
        assert!(!draft.step(2, EDGE_STEP), "a third edge names no direction");
    }

    #[test]
    fn a_repeated_point_is_refused_and_the_draft_keeps_its_mouth() {
        let mut draft = DrillingDraft::new();
        draft.push(point(0, 0, 0)).expect("the mouth");
        assert_eq!(draft.push(point(0, 0, 0)), Err(DrillingDraftError::NoAxis));
        assert_eq!(draft.points().len(), 1, "the refused click is not kept");
        assert_eq!(draft.refusal(), Some(Message::DrillingNeedTwoPoints));
    }

    #[test]
    fn the_cards_first_row_is_the_main_bore_and_the_second_the_response() {
        // The card draws the main bore first, so the row a person presses and the bore it changes must
        // not disagree — the defect that made a main bore unswitchable (U131).
        let mut draft = DrillingDraft::new();
        assert!(draft.set_kind_by_row(0, BoreKind::Blind), "row 0 is a bore");
        assert_eq!(draft.far().kind(), BoreKind::Blind, "the main bore took the press");
        assert_eq!(draft.near().kind(), BoreKind::Absent, "and the response did not");
        assert!(draft.set_kind_by_row(1, BoreKind::Through));
        assert_eq!(draft.near().kind(), BoreKind::Through, "row 1 is the response bore");
        assert_eq!(draft.far().kind(), BoreKind::Blind, "and the main one keeps its own state");
        assert!(!draft.set_kind_by_row(2, BoreKind::Through), "a third row names no bore");
    }

    #[test]
    fn a_reopened_draft_keeps_its_mouth_and_asks_for_the_axis_again() {
        // The editor re-opens the axis when the document refused the commit: the mouth and the card's
        // numbers are the makers, and the direction is what has to be named again (K10).
        let mut draft = DrillingDraft::new();
        draft.push(point(100, 100, 0)).expect("the mouth");
        assert!(!draft.reopen(), "a draft with no axis has nothing to re-open");
        draft.push(point(100, 100, 40)).expect("a point along the axis");
        let held = draft.near();
        assert!(draft.reopen(), "the finished draft gives its axis back");
        assert_eq!(draft.points(), [point(100, 100, 0)], "the mouth stays where it was clicked");
        assert!(!draft.is_finished(), "and the next click names the direction again");
        assert_eq!(draft.near(), held, "the card's numbers are the maker's and are untouched");
        draft.push(point(100, 120, 0)).expect("a new direction");
        assert!(draft.is_finished());
    }

    #[test]
    fn a_third_click_changes_nothing_because_the_commit_takes_the_second() {
        let mut draft = DrillingDraft::new();
        draft.push(point(0, 0, 0)).expect("the mouth");
        draft.push(point(0, 0, 30)).expect("the axis");
        draft.push(point(200, 200, 30)).expect("a click the tool ignores");
        assert_eq!(draft.points().len(), 2);
        assert_eq!(draft.placement().expect("the segment").translation(), DVec3::ZERO);
    }

    #[test]
    fn the_two_bore_states_store_their_numbers_and_the_absent_one_stores_nothing() {
        let mut draft = DrillingDraft::new();
        draft.near_mut().set_kind(BoreKind::Blind);
        draft.near_mut().set_diameter(Length::from_millimetres(8).expect("8 mm")).expect("a diameter");
        draft.near_mut().set_depth(Length::from_millimetres(12).expect("12 mm")).expect("a depth");
        draft.far_mut().set_kind(BoreKind::Through);
        draft.far_mut().set_diameter(Length::from_millimetres(3).expect("3 mm")).expect("a diameter");
        let (near, far) = draft.bores().expect("two bores");
        assert_eq!(near.map(Bore::depth), Some(BoreDepth::Blind(Length::from_millimetres(12).expect("12 mm"))));
        assert_eq!(
            far.map(Bore::diameter),
            Some(Length::from_millimetres(3).expect("3 mm")),
            "through stores no depth"
        );

        draft.near_mut().set_kind(BoreKind::Absent);
        draft.far_mut().set_kind(BoreKind::Absent);
        assert_eq!(draft.bores(), Err(DrillingDraftError::NoBore), "a segment that drills nothing is refused");
    }

    #[test]
    fn a_number_outside_the_document_is_refused_and_the_bore_keeps_the_one_it_had() {
        let mut draft = DrillingDraft::new();
        let held = draft.near().diameter();
        assert_eq!(draft.near_mut().set_diameter(Length::ZERO), Err(DrillingDraftError::Bore));
        assert_eq!(draft.near().diameter(), held, "a refused number changes nothing");
        let too_wide = Length::from_micrometres(MAX_BORE_DIAMETER.micrometres().saturating_add(1));
        assert_eq!(draft.near_mut().set_diameter(too_wide), Err(DrillingDraftError::Bore));
        let too_deep = Length::from_micrometres(MAX_BORE_DEPTH.micrometres().saturating_add(1));
        assert_eq!(draft.near_mut().set_depth(too_deep), Err(DrillingDraftError::Bore));
    }
}
