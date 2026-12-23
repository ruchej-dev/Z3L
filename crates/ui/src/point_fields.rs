//! The numbers of the point being placed: one plate per parameter, its focus and its typed locks.
//!
//! A sketch point has more than one number and the numbers do not belong in one box: a segment's
//! length sits on the segment while its angle sits outside the arc that measures it, and a
//! rectangle's width and height sit on their own sides. A [`FieldSet`] therefore draws one plate per
//! parameter at the anchor its tool gives it, and owns the grammar that makes several plates one
//! point:
//!
//! - every plate shows the live value the pointer produces until the person types in it;
//! - a typed number locks its parameter and outranks the pointer: [`FieldSet::set_live`] never
//!   overwrites a locked row;
//! - one plate holds the keyboard, Tab moves it; a typed `0` locks its parameter like any other
//!   number, and emptying a plate and confirming with Enter or blur releases only that parameter
//!   back to the pointer;
//! - Enter places the point with every plate; Escape drops the locks first and cancels the tool
//!   second, so one key never means two things at once.
//!
//! Keys are read here because the point being placed writes nothing: the plates are view state, the
//! commit is the caller's, and no edit scope is minted. The plate is the shared [`Scrub`] of ADR 0092
//! with its unit outside the box, floating over the scene under the chrome (ADR 0123).
//!
//! Changes when: the grammar of a placed number, the plate's placement or the guide anchors change.

use core::ops::RangeInclusive;

use egui::{
    Align, Align2, Context, CornerRadius, Id, Key, Margin, Modifiers, Pos2, Rect, RichText, Stroke, Vec2, pos2,
};
use model::{MAX_CONTOUR_COORDINATE, MAX_POLYGON_SIDES, MIN_POLYGON_SIDES};

use crate::scrub::Scrub;
use crate::theme;
use crate::{Lang, Message, language};

/// The clearance between a plate and the point it belongs to, in points.
const PLATE_GAP: f32 = 16.0;

/// The air kept between two plates of the same point, in points.
const PLATE_SPACING: f32 = 4.0;

/// The air kept between a plate and the pointer, in points.
///
/// The pointer is one more thing a plate may not cover. A plate the pointer reaches steps to the
/// other side of its anchor, and one the stacking rule pushes onto the pointer steps past it: a
/// field that settles under the cursor stops the pointer from steering and makes the sketch feel
/// stuck, which is the defect this clearance exists to prevent.
pub const CURSOR_CLEARANCE: f32 = 12.0;

/// The size assumed for a plate the last frame did not measure, in points.
///
/// The plate is a frame around the fixed 76 x 22 field plus its label. The estimate is larger than
/// the widest plate a sketch declares, so the first frame of a new stage already keeps its rows
/// apart; the measured rectangle takes over as soon as one frame has drawn them.
const PLATE_ESTIMATE: Vec2 = Vec2::new(168.0, 32.0);

/// The plate's opacity over the scene, in percent.
const PLATE_OPACITY: u32 = 96;

/// How many frames a plate asks for the keyboard before it leaves the keys alone.
const FOCUS_REQUESTS: u8 = 2;

/// The largest coordinate a drawing point may name, in millimetres.
const MAX_COORDINATE_MM: f64 = MAX_CONTOUR_COORDINATE.micrometres() as f64 / 1_000.0;

/// One number of the point being placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldParam {
    /// The point's abscissa on the work plane, in millimetres.
    X,
    /// The point's ordinate on the work plane, in millimetres.
    Y,
    /// A segment's length, or an arc's chord, in millimetres.
    Length,
    /// A direction from +X in the node's local plane, in degrees.
    Angle,
    /// The width of a rectangle, in millimetres.
    Width,
    /// The height of a rectangle, in millimetres.
    Height,
    /// A circle's or a polygon's radius, in millimetres.
    Radius,
    /// The apothem of a circumscribed polygon: the distance from its centre to a side, in millimetres.
    Apothem,
    /// A circle's diameter, in millimetres.
    Diameter,
    /// A regular polygon's side count.
    Sides,
    /// A polygon's rotation: the angle of its second point from the first, in degrees.
    Rotation,
}

/// What a plate writes before its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldLabel {
    /// A word, drawn in the workspace language.
    Word(Message),
    /// A symbol the drawing uses (`R`, `W`, `∠`); notation is not translated.
    Symbol(&'static str),
}

impl FieldParam {
    /// The symbol a plate writes before its number: notation, so it is never translated.
    pub const fn label(self) -> FieldLabel {
        match self {
            Self::X => FieldLabel::Symbol("X"),
            Self::Y => FieldLabel::Symbol("Y"),
            Self::Length => FieldLabel::Symbol("L"),
            Self::Angle | Self::Rotation => FieldLabel::Symbol("∠"),
            Self::Width => FieldLabel::Symbol("W"),
            Self::Height => FieldLabel::Symbol("H"),
            Self::Radius => FieldLabel::Symbol("R"),
            Self::Apothem => FieldLabel::Symbol("a"),
            Self::Diameter => FieldLabel::Symbol("Ø"),
            Self::Sides => FieldLabel::Symbol("N"),
        }
    }

    /// The unit a parameter is measured in: millimetres, degrees, or none for a side count.
    ///
    /// A sketch plate does not draw it — its symbol already names the quantity — but the number a
    /// tool prints elsewhere and the test that reads a plate back are in this unit.
    pub const fn unit(self) -> &'static str {
        match self {
            Self::X
            | Self::Y
            | Self::Length
            | Self::Width
            | Self::Height
            | Self::Radius
            | Self::Apothem
            | Self::Diameter => "mm",
            Self::Angle | Self::Rotation => "°",
            Self::Sides => "",
        }
    }

    /// The range the plate keeps its number inside, in the unit it shows.
    pub fn range(self) -> RangeInclusive<f64> {
        match self {
            Self::X | Self::Y => -MAX_COORDINATE_MM..=MAX_COORDINATE_MM,
            Self::Length | Self::Width | Self::Height | Self::Radius | Self::Apothem | Self::Diameter => {
                0.0..=MAX_COORDINATE_MM
            }
            // An angle is typed as a direction from 0 to 360: a value above 180 flips the side of
            // the reference, which is the smaller-angle rule the plate and the guide share.
            Self::Angle | Self::Rotation => 0.0..=360.0,
            Self::Sides => f64::from(MIN_POLYGON_SIDES)..=f64::from(MAX_POLYGON_SIDES),
        }
    }

    /// The digits after the decimal point: a length to 0.1 mm, an angle to 0.1°, a count whole.
    pub const fn decimals(self) -> usize {
        match self {
            Self::Sides => 0,
            _ => 1,
        }
    }
}

/// A side count is a whole number inside the model's polygon range; anything else is refused so
/// the plate names the typo instead of silently clamping the figure.
fn parse_sides(text: &str) -> Result<f64, Message> {
    let sides: u32 = text.trim().parse().map_err(|_| Message::NumberInvalid)?;
    if (MIN_POLYGON_SIDES..=MAX_POLYGON_SIDES).contains(&sides) {
        Ok(f64::from(sides))
    } else {
        Err(Message::NumberInvalid)
    }
}

/// One plate: what it edits, where it sits and what it shows.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldRow {
    /// The parameter the plate edits.
    pub param: FieldParam,
    /// What the plate writes before the number, when it writes anything.
    pub label: Option<FieldLabel>,
    /// The number the plate shows, in `unit`.
    pub value: f64,
    /// The unit, drawn dim outside the box.
    pub unit: &'static str,
    /// The range the field keeps the number inside.
    pub range: RangeInclusive<f64>,
    /// The digits after the decimal point; `0` draws a whole number.
    pub decimals: usize,
    /// The point on screen the plate belongs to: a segment's midpoint, its arc, the first point.
    pub anchor: Pos2,
}

impl FieldRow {
    /// A plate for `param` at `anchor`.
    pub const fn new(
        param: FieldParam,
        label: Option<FieldLabel>,
        value: f64,
        unit: &'static str,
        range: RangeInclusive<f64>,
        decimals: usize,
        anchor: Pos2,
    ) -> Self {
        Self { param, label, value, unit, range, decimals, anchor }
    }

    /// The plate `param` draws, showing `value` at `anchor`.
    ///
    /// A parameter knows its own label, range and digits, so a tool that declares its numbers never
    /// repeats the presentation of one of them. A sketch plate carries no unit: the symbol in front
    /// of the number (`L`, `W`, `H`, `R`, `Ø`, `∠`) already says what the number is, and the sketch
    /// inputs stay as small as the number they hold (the unit stays on the cards, where a field is
    /// read on its own).
    pub fn for_param(param: FieldParam, value: f64, anchor: Pos2) -> Self {
        Self::new(param, Some(param.label()), value, "", param.range(), param.decimals(), anchor)
    }
}

/// The number one plate committed this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldEdit {
    /// The parameter the number belongs to.
    pub param: FieldParam,
    /// The number the person typed.
    pub value: f64,
}

/// What the plates asked the caller to do this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FieldAction {
    /// A number was typed and now locks its parameter.
    pub edit: Option<FieldEdit>,
    /// Enter: the point is placed with every plate's number.
    pub commit: bool,
    /// Escape dropped every lock, or an emptied plate released its parameter: the pointer drives
    /// that parameter (or every parameter after Escape) again.
    pub released: bool,
    /// Escape with nothing locked: the caller cancels its tool.
    pub cancel: bool,
}

impl FieldAction {
    /// Whether the frame asked for nothing at all.
    pub fn is_none(&self) -> bool {
        self.edit.is_none() && !self.commit && !self.released && !self.cancel
    }
}

/// The fields of one point stage, their focus and their typed locks.
#[derive(Clone, Debug)]
pub struct FieldSet {
    rows: Vec<FieldRow>,
    /// One flag per row: the person typed there, so the pointer may not overwrite it.
    locked: Vec<bool>,
    /// The row that holds the keyboard.
    focus: usize,
    /// How many frames the focused plate still asks for the keyboard.
    ///
    /// A plate lives in its own `Area`, and egui grants the focus a pass after the request: asking
    /// once leaves the field unfocused, asking twice settles it without stealing the keys back from
    /// a panel the person clicks later.
    request: u8,
    /// A plate held the keyboard last frame, so Tab belongs to the set.
    holding: bool,
    /// The rectangle of every plate after the last draw.
    rects: Vec<Rect>,
    /// The union of every plate's rectangle, for the caller's chrome hit test.
    rect: Rect,
    /// Why the last typed number was refused, for the status line.
    error: Option<Message>,
}

impl FieldSet {
    /// The plates of one point, the first of them holding the keyboard.
    ///
    /// `None` when there is no row: a set with no number is not a field set, and the caller must not
    /// draw an empty plate.
    pub fn new(rows: Vec<FieldRow>) -> Option<Self> {
        if rows.is_empty() {
            return None;
        }
        let locked = vec![false; rows.len()];
        let rects = vec![Rect::NOTHING; rows.len()];
        Some(Self {
            rows,
            locked,
            focus: 0,
            request: FOCUS_REQUESTS,
            holding: false,
            rects,
            rect: Rect::NOTHING,
            error: None,
        })
    }

    /// The plates, in the order the tool declared them.
    pub fn rows(&self) -> &[FieldRow] {
        &self.rows
    }

    /// The number in `param`'s plate, locked or live.
    pub fn value(&self, param: FieldParam) -> Option<f64> {
        self.index(param).map(|index| self.rows[index].value)
    }

    /// Whether the person typed `param`, so the pointer no longer drives it.
    pub fn is_locked(&self, param: FieldParam) -> bool {
        self.index(param).is_some_and(|index| self.locked[index])
    }

    /// Whether any parameter is locked.
    pub fn locked_any(&self) -> bool {
        self.locked.iter().any(|locked| *locked)
    }

    /// Whether a plate holds the keyboard, so the tool's own key reader stands aside (ADR 0126).
    pub fn is_holding(&self) -> bool {
        self.holding
    }

    /// The parameter that holds the keyboard.
    pub fn focus(&self) -> Option<FieldParam> {
        self.rows.get(self.focus).map(|row| row.param)
    }

    /// The rectangle of `param`'s plate after the last draw, for a press on chrome.
    pub fn plate_rect(&self, param: FieldParam) -> Option<Rect> {
        self.index(param).and_then(|index| self.rects.get(index).copied())
    }

    /// The union of every plate's rectangle after the last draw.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Whether `point` lies on one of the plates, which are chrome and never the scene.
    ///
    /// The union of two plates is not one surface: a press between a length and its angle belongs
    /// to the scene, so the hit test asks every plate and not the box around them.
    pub fn contains(&self, point: Pos2) -> bool {
        self.rects.iter().any(|rect| rect.contains(point))
    }

    /// Why the last typed number was refused, if it was.
    pub fn error(&self) -> Option<Message> {
        self.error
    }

    /// Writes the pointer's live value into `param`, unless the person typed there.
    pub fn set_live(&mut self, param: FieldParam, value: f64) {
        if let Some(index) = self.index(param)
            && !self.locked[index]
        {
            self.rows[index].value = value;
        }
    }

    /// Moves `param`'s plate to `anchor`, for a field that follows the pointer.
    pub fn set_anchor(&mut self, param: FieldParam, anchor: Pos2) {
        if let Some(index) = self.index(param) {
            self.rows[index].anchor = anchor;
        }
    }

    /// Moves the keyboard to the next plate and back to the first.
    pub fn focus_next(&mut self) {
        if self.rows.is_empty() {
            return;
        }
        self.focus = (self.focus + 1) % self.rows.len();
        self.request = FOCUS_REQUESTS;
    }

    /// Drops every lock, so the pointer drives every parameter again.
    pub fn reset(&mut self) {
        self.locked.fill(false);
        self.request = FOCUS_REQUESTS;
    }

    /// Draws every plate and reads the keys the set owns.
    ///
    /// The plates float inside `viewport` and are placed beside their anchors, on the side that
    /// leaves the point itself uncovered. A press inside a plate is chrome: `rect` reports what the
    /// caller must keep from the pointer.
    pub fn show(&mut self, ctx: &Context, viewport: Rect) -> FieldAction {
        let lang = language(ctx);
        let cursor = ctx.pointer_latest_pos();
        let mut action = FieldAction::default();
        // Tab moves the keyboard before the plates draw, so the next plate takes it this frame.
        if self.holding && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Tab)) {
            self.focus_next();
        }
        self.error = None;
        let asking = self.request > 0;
        let mut focused = None;
        let mut union = Rect::NOTHING;
        let layout = self.plate_layout(viewport, cursor);
        for (index, slot) in layout.into_iter().enumerate() {
            let request = asking && index == self.focus;
            let Some(result) = self.row_plate(ctx, index, slot, request, lang) else {
                continue;
            };
            if let Some(rect) = self.rects.get(index).copied() {
                union = union.union(rect);
            }
            if result.focused {
                focused = Some(index);
            }
            if let Some(error) = result.error {
                self.error = Some(error);
            }
            if result.cleared {
                // Emptying this plate gives only its parameter back to the pointer; the other
                // plates keep their typed promises.
                self.locked[index] = false;
                action.released = true;
            } else if result.commit {
                let param = self.rows[index].param;
                self.rows[index].value = result.value;
                self.locked[index] = true;
                action.edit = Some(FieldEdit { param, value: result.value });
            }
        }
        self.rect = union;
        if asking {
            self.request = self.request.saturating_sub(1);
        }
        let held = focused.or_else(|| self.holding.then_some(self.focus));
        self.holding = focused.is_some();
        if let Some(index) = held {
            if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter)) {
                action.commit = true;
            } else if ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
                // Any lock is a promise to drop, whichever plate holds the keyboard: the first
                // Escape gives the whole point back to the pointer, the second ends the tool.
                let lock = self.locked.iter().any(|locked| *locked);
                if lock {
                    self.reset();
                    // The keyboard goes back to the tool until a plate is clicked again, so the
                    // next Escape is the tool's and not a second release of locks that are gone.
                    self.request = 0;
                    action.released = true;
                } else {
                    action.cancel = true;
                }
                self.release_keyboard(ctx, index);
            }
        }
        action
    }

    /// Hands the keyboard back to the tool, so the next Escape is not read twice.
    fn release_keyboard(&mut self, ctx: &Context, index: usize) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let id = Id::unique(("point-field", row.param));
        ctx.memory_mut(|memory| memory.surrender_focus(id));
        self.holding = false;
    }

    /// Where every plate of the set sits, so no plate of one point covers another or the pointer.
    ///
    /// A row starts at the corner its own anchor leaves free, exactly as a lone plate would. Two
    /// numbers of one point can name the same anchor — X and Y of the first click do — or anchors
    /// close enough for their plates to touch, so the rows are one layout: a row that collides with
    /// a rectangle already placed moves away from the point past that rectangle until it clears.
    /// The pointer is one more rectangle in that set: a plate it reaches first steps to the other
    /// side of its anchor, and one the stacking rule pushes onto it steps past it. The size is the
    /// rectangle the last frame measured; a stage that has not drawn yet uses [`PLATE_ESTIMATE`],
    /// which is large enough for the widest plate, so even its first frame is laid out without an
    /// overlap.
    fn plate_layout(&self, viewport: Rect, cursor: Option<Pos2>) -> Vec<PlateSlot> {
        let mut placed: Vec<Rect> = Vec::with_capacity(self.rows.len().saturating_add(1));
        let mut layout: Vec<PlateSlot> = Vec::with_capacity(self.rows.len());
        if let Some(cursor) = cursor {
            placed.push(Rect::from_center_size(cursor, Vec2::splat(CURSOR_CLEARANCE * 2.0)));
        }
        for (index, row) in self.rows.iter().enumerate() {
            let size =
                self.rects.get(index).copied().filter(Rect::is_positive).map_or(PLATE_ESTIMATE, |rect| rect.size());
            let (mut align, mut position) = plate_corner(row.anchor, viewport);
            let mut rect = fitted(align.anchor_size(position, size), viewport);
            // The plate the pointer has reached moves to the other side of its anchor, where the
            // pointer is not: the mirrored plate stands a whole [`PLATE_GAP`] away on the far side,
            // so a pointer that stands on the anchor cannot land on it either. This is what keeps
            // the field out of the pointer's way without a state machine for which side it is on.
            if let Some(cursor) = cursor
                && rect.expand(CURSOR_CLEARANCE).contains(cursor)
            {
                (align, position) = mirrored(align, position, row.anchor);
                rect = fitted(align.anchor_size(position, size), viewport);
            }
            // The plates stack away from the point, in the direction `plate_corner` already leaves
            // it by: down for an anchor in the upper half of the view, up for one in the lower.
            let away = if align.y() == Align::Min { 1.0 } else { -1.0 };
            // Move past the rectangle that was hit rather than by a whole plate: the anchors can be
            // offset by any amount, so one plate height can still leave a sliver of overlap. The
            // guard ends the walk if the estimate and the scene disagree about a plate's size.
            let mut guard = self.rows.len().saturating_mul(2).saturating_add(1);
            while guard > 0 {
                let Some(hit) = placed.iter().find(|other| rect.expand(PLATE_SPACING / 2.0).intersects(**other)) else {
                    break;
                };
                let shift = if away > 0.0 {
                    hit.bottom() + PLATE_SPACING - rect.top()
                } else {
                    hit.top() - PLATE_SPACING - rect.bottom()
                };
                position.y += shift;
                rect = fitted(align.anchor_size(position, size), viewport);
                guard = guard.saturating_sub(1);
            }
            placed.push(rect);
            layout.push(PlateSlot { align, position: pivot(rect, align), viewport });
        }
        layout
    }

    /// Draws one plate and reports what its field said this frame.
    fn row_plate(
        &mut self,
        ctx: &Context,
        index: usize,
        slot: PlateSlot,
        request: bool,
        lang: Lang,
    ) -> Option<PlateResult> {
        let row = self.rows.get_mut(index)?;
        let mut result = None;
        let rect = egui::Area::new(Id::unique(("point-field", row.param)))
            .order(egui::Order::Middle)
            .pivot(slot.align)
            .fixed_pos(slot.position)
            .constrain_to(slot.viewport)
            .show(ctx, |ui| {
                let fill = theme::at_opacity(theme::floating(ui), PLATE_OPACITY);
                egui::Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0, theme::line(ui)))
                    .corner_radius(CornerRadius::same(theme::RADIUS))
                    .inner_margin(Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            match row.label {
                                Some(FieldLabel::Word(message)) => {
                                    ui.label(RichText::new(message.text(lang)).small().color(theme::text_dim(ui)));
                                }
                                Some(FieldLabel::Symbol(symbol)) => {
                                    ui.label(RichText::new(symbol).small().color(theme::text_dim(ui)));
                                }
                                None => {}
                            }
                            let mut value = row.value;
                            let mut scrub = Scrub::new(&mut value)
                                .range(row.range.clone())
                                .decimals(row.decimals)
                                .unit(row.unit)
                                .focus(request);
                            if row.param == FieldParam::Sides {
                                scrub = scrub.parse(parse_sides);
                            }
                            let field = scrub.release_empty(true).show(ui);
                            if let Some(error) = field.error {
                                ui.label(RichText::new(error.text(lang)).small().color(theme::danger(ui)));
                            }
                            result = Some(PlateResult {
                                value,
                                commit: field.commit,
                                cleared: field.cleared,
                                focused: field.response.has_focus(),
                                error: field.error,
                            });
                        });
                    });
            })
            .response
            .rect;
        if let Some(slot) = self.rects.get_mut(index) {
            *slot = rect;
        }
        result
    }

    /// The position of `param`'s plate in `self.rows`.
    fn index(&self, param: FieldParam) -> Option<usize> {
        self.rows.iter().position(|row| row.param == param)
    }
}

#[cfg(test)]
impl FieldSet {
    /// A set with `typed` already entered and locked, for the tests of the tools that read it.
    ///
    /// Typing arrives through a text field, which needs a whole frame and a pointer a unit test has
    /// no reason to fake; what the consumers of a set need to prove is the rule, so the rule is
    /// reachable without the widget.
    pub(crate) fn with_typed(rows: Vec<FieldRow>, typed: &[(FieldParam, f64)]) -> Option<Self> {
        let mut set = Self::new(rows)?;
        for (param, value) in typed {
            if let Some(index) = set.index(*param) {
                set.rows[index].value = *value;
                set.locked[index] = true;
            }
        }
        Some(set)
    }
}

/// Where one plate of the set is drawn: its pivot, its corner and the view it must stay inside.
#[derive(Clone, Copy, Debug)]
struct PlateSlot {
    /// The corner of the plate that `position` names.
    align: Align2,
    /// The screen point the named corner sits at.
    position: Pos2,
    /// The rectangle every plate is kept inside.
    viewport: Rect,
}

/// What one plate's field said this frame.
#[derive(Clone, Copy, Debug)]
struct PlateResult {
    /// The number the field now holds.
    value: f64,
    /// The field committed a number (typed text or a drag).
    commit: bool,
    /// The field was emptied and confirmed, releasing its parameter.
    cleared: bool,
    /// The field holds the keyboard.
    focused: bool,
    /// Why the typed text was refused.
    error: Option<Message>,
}

/// Where a plate sits relative to the point it belongs to: away from the point, towards the room.
///
/// The plate keeps a diagonal clearance from its anchor, so it never covers the point being placed,
/// and it leaves the view through the side with less room, which keeps it on screen at an edge.
fn plate_corner(anchor: Pos2, viewport: Rect) -> (Align2, Pos2) {
    let right = anchor.x < viewport.center().x;
    let down = anchor.y < viewport.center().y;
    let align = match (right, down) {
        (true, true) => Align2::LEFT_TOP,
        (false, true) => Align2::RIGHT_TOP,
        (true, false) => Align2::LEFT_BOTTOM,
        (false, false) => Align2::RIGHT_BOTTOM,
    };
    let dx = if right { PLATE_GAP } else { -PLATE_GAP };
    let dy = if down { PLATE_GAP } else { -PLATE_GAP };
    (align, anchor + egui::vec2(dx, dy))
}

/// `rect` moved by the smallest step that keeps it inside `viewport`.
///
/// The plate is fitted here rather than by egui's `constrain_to`, because the layout must know the
/// rectangle it actually draws: a plate egui puts back inside at the edge would otherwise be checked
/// for collisions and for the pointer at a position it does not occupy.
fn fitted(rect: Rect, viewport: Rect) -> Rect {
    let mut shift = Vec2::ZERO;
    if rect.width() <= viewport.width() {
        if rect.left() < viewport.left() {
            shift.x = viewport.left() - rect.left();
        } else if rect.right() > viewport.right() {
            shift.x = viewport.right() - rect.right();
        }
    }
    if rect.height() <= viewport.height() {
        if rect.top() < viewport.top() {
            shift.y = viewport.top() - rect.top();
        } else if rect.bottom() > viewport.bottom() {
            shift.y = viewport.bottom() - rect.bottom();
        }
    }
    rect.translate(shift)
}

/// The same corner and pivot on the other side of `anchor`.
///
/// A plate placed `LEFT_TOP` of its anchor becomes one placed `RIGHT_BOTTOM` of it, at the mirrored
/// point, so the plate keeps its size and its clearance but stands where the pointer is not.
fn mirrored(align: Align2, position: Pos2, anchor: Pos2) -> (Align2, Pos2) {
    let flip = |side: Align| if side == Align::Min { Align::Max } else { Align::Min };
    let mirrored = Align2::new(flip(align.x()), flip(align.y()));
    let point = pos2(anchor.x - (position.x - anchor.x), anchor.y - (position.y - anchor.y));
    (mirrored, point)
}

/// The pivot a plate with `align` takes when its rectangle is `rect`.
fn pivot(rect: Rect, align: Align2) -> Pos2 {
    let x = if align.x() == Align::Min { rect.left() } else { rect.right() };
    let y = if align.y() == Align::Min { rect.top() } else { rect.bottom() };
    pos2(x, y)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use egui::{Event, Key, Modifiers, RawInput, pos2};

    use super::*;

    const VIEWPORT: Rect = Rect { min: pos2(0.0, 0.0), max: pos2(800.0, 600.0) };

    fn set() -> FieldSet {
        let rows = vec![
            FieldRow::new(FieldParam::Length, None, 500.0, "mm", 0.0..=10_000.0, 1, pos2(200.0, 200.0)),
            FieldRow::new(FieldParam::Angle, None, 30.0, "°", -360.0..=360.0, 1, pos2(260.0, 240.0)),
        ];
        FieldSet::new(rows).expect("two plates")
    }

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    /// Draws one frame of the set and returns what it asked for.
    fn frame(ctx: &egui::Context, set: &mut FieldSet, events: Vec<Event>) -> FieldAction {
        let input = RawInput { screen_rect: Some(VIEWPORT), events, ..Default::default() };
        let mut action = FieldAction::default();
        let output = ctx.run_ui(input, |ui| {
            action = set.show(ui.ctx(), VIEWPORT);
        });
        output.drop_without_applying_deltas();
        action
    }

    fn ctx() -> egui::Context {
        let ctx = egui::Context::default();
        crate::set_language(&ctx, crate::Lang::En);
        ctx
    }

    #[test]
    fn a_typed_number_locks_its_parameter_and_the_pointer_cannot_overwrite_it() {
        let mut set = set();
        set.set_live(FieldParam::Length, 600.0);
        assert_eq!(set.value(FieldParam::Length), Some(600.0));
        // A typed number arrives through the field; the lock itself is the set's rule.
        set.locked[0] = true;
        set.set_live(FieldParam::Length, 700.0);
        assert_eq!(set.value(FieldParam::Length), Some(600.0), "a locked number is a promise");
        assert!(set.is_locked(FieldParam::Length));

        set.set_live(FieldParam::Angle, 45.0);
        assert_eq!(set.value(FieldParam::Angle), Some(45.0), "an unlocked number follows the pointer");

        set.reset();
        set.set_live(FieldParam::Length, 700.0);
        assert_eq!(set.value(FieldParam::Length), Some(700.0), "a reset gives the parameter back");
    }

    #[test]
    fn tab_moves_the_keyboard_to_the_next_plate() {
        let ctx = ctx();
        let mut set = set();
        assert_eq!(set.focus(), Some(FieldParam::Length));
        for _ in 0..3 {
            frame(&ctx, &mut set, Vec::new());
        }
        frame(&ctx, &mut set, vec![key(Key::Tab)]);
        assert_eq!(set.focus(), Some(FieldParam::Angle), "Tab moves the keyboard to the second plate");
        frame(&ctx, &mut set, vec![key(Key::Tab)]);
        assert_eq!(set.focus(), Some(FieldParam::Length), "and wraps back to the first");
    }

    #[test]
    fn typing_a_length_locks_it_and_enter_places_the_point() {
        let ctx = ctx();
        let mut set = set();
        // The first plate holds the keyboard, so the person types without reaching for the mouse:
        // the number is selected when the plate takes the focus, and typing replaces it.
        for _ in 0..3 {
            frame(&ctx, &mut set, Vec::new());
        }
        frame(&ctx, &mut set, vec![Event::Text("600".to_owned())]);
        let enter = frame(&ctx, &mut set, vec![key(Key::Enter)]);
        assert_eq!(enter.edit, Some(FieldEdit { param: FieldParam::Length, value: 600.0 }));
        assert!(enter.commit, "Enter places the point");
        assert_eq!(set.value(FieldParam::Length), Some(600.0));
        assert!(set.is_locked(FieldParam::Length));
        set.set_live(FieldParam::Length, 250.0);
        assert_eq!(set.value(FieldParam::Length), Some(600.0), "the pointer cannot move a typed number");
    }

    #[test]
    fn escape_drops_the_lock_first_and_cancels_the_tool_second() {
        let ctx = ctx();
        let mut set = set();
        // The keyboard sits on the second plate and the promise is on the first: one Escape drops
        // every lock, not only the focused one.
        set.locked[0] = true;
        set.focus_next();
        frame(&ctx, &mut set, Vec::new());
        frame(&ctx, &mut set, Vec::new());
        let first = frame(&ctx, &mut set, vec![key(Key::Escape)]);
        assert!(first.released, "Escape drops the locks");
        assert!(!first.cancel, "and does not also cancel the tool");
        assert!(!set.locked_any(), "every parameter follows the pointer again");

        // The keyboard went back to the tool and no plate asks for it again, so the second Escape
        // reaches the tool instead of releasing locks that are already gone.
        let second = frame(&ctx, &mut set, vec![key(Key::Escape)]);
        assert!(second.is_none(), "the second Escape is not the atom's: {second:?}");
        assert!(!set.is_holding(), "the atom handed the keyboard back");
    }

    #[test]
    fn a_typed_zero_locks_its_parameter_like_any_number() {
        let ctx = ctx();
        let mut set = set();
        for _ in 0..3 {
            frame(&ctx, &mut set, Vec::new());
        }
        frame(&ctx, &mut set, vec![Event::Text("0".to_owned())]);
        let action = frame(&ctx, &mut set, vec![key(Key::Enter)]);
        assert_eq!(action.edit, Some(FieldEdit { param: FieldParam::Length, value: 0.0 }));
        assert!(!action.released, "zero is not a release");
        assert!(set.is_locked(FieldParam::Length));
        set.set_live(FieldParam::Length, 250.0);
        assert_eq!(set.value(FieldParam::Length), Some(0.0), "the pointer cannot overwrite a typed zero");
    }

    #[test]
    fn clearing_a_plate_with_enter_releases_only_that_parameter() {
        let ctx = ctx();
        let mut set = set();
        set.locked[0] = true;
        set.locked[1] = true;
        for _ in 0..3 {
            frame(&ctx, &mut set, Vec::new());
        }
        frame(&ctx, &mut set, vec![key(Key::Backspace)]);
        let action = frame(&ctx, &mut set, vec![key(Key::Enter)]);
        assert!(action.released, "an empty plate confirmed by Enter releases its parameter");
        assert_eq!(action.edit, None, "an emptied field writes no number");
        assert!(!set.is_locked(FieldParam::Length), "only the cleared parameter is free");
        assert!(set.is_locked(FieldParam::Angle), "the other plate keeps its typed lock");
    }

    #[test]
    fn clearing_a_plate_then_tabbing_releases_only_that_parameter() {
        let ctx = ctx();
        let mut set = set();
        set.locked[0] = true;
        set.locked[1] = true;
        for _ in 0..3 {
            frame(&ctx, &mut set, Vec::new());
        }
        frame(&ctx, &mut set, vec![key(Key::Backspace)]);
        let action = frame(&ctx, &mut set, vec![key(Key::Tab)]);
        assert!(action.released, "losing the keyboard confirms the empty plate as a release");
        assert_eq!(action.edit, None);
        assert!(!set.is_locked(FieldParam::Length));
        assert!(set.is_locked(FieldParam::Angle), "and the next plate keeps its lock");
        assert_eq!(set.focus(), Some(FieldParam::Angle), "Tab still moves to the next parameter");
    }

    #[test]
    fn a_plate_clears_its_anchor_and_stays_in_the_view() {
        for anchor in [pos2(20.0, 20.0), pos2(780.0, 580.0), pos2(400.0, 300.0)] {
            let (_, position) = plate_corner(anchor, VIEWPORT);
            assert!(
                (position.x - anchor.x).abs() >= PLATE_GAP - f32::EPSILON
                    || (position.y - anchor.y).abs() >= PLATE_GAP - f32::EPSILON,
                "the plate keeps its clearance from {anchor:?}"
            );
        }
    }

    /// Every plate of `set` after a few frames, with the parameters that own them.
    fn drawn_plates(ctx: &egui::Context, set: &mut FieldSet) -> Vec<(FieldParam, Rect)> {
        for _ in 0..3 {
            frame(ctx, set, Vec::new());
        }
        set.rows().iter().filter_map(|row| set.plate_rect(row.param).map(|rect| (row.param, rect))).collect()
    }

    /// Every declared row drew a plate, inside the view and clear of every other plate.
    fn assert_plates_apart(set: &FieldSet, plates: &[(FieldParam, Rect)]) {
        assert_eq!(plates.len(), set.rows().len(), "every declared row is drawn");
        for (param, rect) in plates {
            assert!(rect.is_positive(), "{param:?} is drawn: {rect:?}");
            assert!(VIEWPORT.contains_rect(*rect), "{param:?} stays inside the view: {rect:?}");
        }
        for (index, (param, rect)) in plates.iter().enumerate() {
            for (other, other_rect) in &plates[index + 1..] {
                assert!(!rect.intersects(*other_rect), "{param:?} covers {other:?}: {rect:?} vs {other_rect:?}");
            }
        }
    }

    #[test]
    fn the_plates_of_one_point_never_cover_each_other() {
        // The first click of every sketch tool is one point read as X and Y, so both rows name the
        // same anchor. Every stage of every tool is a set of one to three rows whose anchors can
        // also be close together — a segment's midpoint and its angle arc are one example. A set is
        // one layout: a row that would collide stacks away from the point.
        let cases: Vec<Vec<FieldRow>> = vec![
            // The same anchor twice, which is X and Y of the first point.
            [FieldParam::X, FieldParam::Y]
                .into_iter()
                .map(|param| FieldRow::for_param(param, 0.0, pos2(400.0, 300.0)))
                .collect(),
            // Two anchors 12 points apart: the length plate and the angle plate of a short segment.
            vec![
                FieldRow::for_param(FieldParam::Length, 300.0, pos2(400.0, 300.0)),
                FieldRow::for_param(FieldParam::Angle, 30.0, pos2(412.0, 312.0)),
            ],
            // Three rows on one anchor: the radius, the rotation and the side count of a polygon.
            [FieldParam::Radius, FieldParam::Rotation, FieldParam::Sides]
                .into_iter()
                .map(|param| FieldRow::for_param(param, 6.0, pos2(400.0, 300.0)))
                .collect(),
            // A stage at each corner of the view, where the plate has to stay on screen.
            vec![
                FieldRow::for_param(FieldParam::Width, 600.0, pos2(20.0, 20.0)),
                FieldRow::for_param(FieldParam::Height, 400.0, pos2(28.0, 28.0)),
            ],
            vec![
                FieldRow::for_param(FieldParam::Apothem, 100.0, pos2(780.0, 580.0)),
                FieldRow::for_param(FieldParam::Rotation, 30.0, pos2(772.0, 572.0)),
                FieldRow::for_param(FieldParam::Sides, 6.0, pos2(780.0, 580.0)),
            ],
        ];
        let ctx = ctx();
        for rows in cases {
            let mut set = FieldSet::new(rows).expect("a point has plates");
            let plates = drawn_plates(&ctx, &mut set);
            assert_plates_apart(&set, &plates);
        }
    }

    #[test]
    fn the_first_frame_of_a_stage_already_keeps_its_plates_apart() {
        // A new stage replaces the set, so no measured rectangle exists yet. The estimate is large
        // enough that the very first frame the person sees is laid out, which is what stops X and Y
        // from sharing one rectangle.
        let rows = [FieldParam::X, FieldParam::Y]
            .into_iter()
            .map(|param| FieldRow::for_param(param, 0.0, pos2(400.0, 300.0)))
            .collect();
        let ctx = ctx();
        let mut set = FieldSet::new(rows).expect("two plates");
        // The first pass sizes an egui area, so the plate the person sees is the second frame's;
        // the estimate is what that frame is laid out with, before any rectangle was measured.
        frame(&ctx, &mut set, Vec::new());
        frame(&ctx, &mut set, Vec::new());
        let plates: Vec<(FieldParam, Rect)> =
            set.rows().iter().filter_map(|row| set.plate_rect(row.param).map(|rect| (row.param, rect))).collect();
        assert_plates_apart(&set, &plates);
        assert!(plates.iter().any(|(param, _)| *param == FieldParam::X), "X is one of the two");
        assert!(plates.iter().any(|(param, _)| *param == FieldParam::Y), "Y is the other");
    }
}
