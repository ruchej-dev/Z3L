//! The origin card shared by every node kind.
//!
//! The coordinates are the origin local to the parent container and are entered in millimetres.
//! Rotation is shown as intrinsic XYZ Euler angles in degrees; the document keeps a unit
//! quaternion, so the angles are only a view of it. Every field is a scrub: a drag shows the running
//! number and commits it once on release, so the whole gesture is one command and one undo entry;
//! typed text lands after a short debounce, and Escape during a drag puts the value back. Each field
//! changes its own component and leaves the other five exactly as the document holds them, so a
//! translation edit keeps the stored quaternion bit-for-bit and a rotation edit keeps the stored
//! translation.
//!
//! A drag moves a coordinate by one millimetre per point of travel and prints whole millimetres: a
//! place in the workshop is a whole number, and a fraction per point made a piece creep (U137,
//! ADR 0278). An angle keeps its fraction of a degree. A number typed into any field is read as it
//! is written, however fine, so a measured 12.5 still lands where it was measured.
//!
//! While a gizmo drags the node, the card shows the placement that gesture would write instead of the
//! one the document still holds: a drag previews and writes nothing until its release, so the shell
//! hands the live placement in and the fields follow the hand (U137, ADR 0278).

use std::ops::RangeInclusive;

use egui::{RichText, Ui};
use engine::node_cmds::NODE_PLACEMENT_SET_ID;
use engine::{
    EditScope, NODE_ARRAY_BAKE_ID, NODE_ARRAY_CREATE_ID, NODE_ARRAY_SET_ID, NodeArrayBake, NodeArrayCreate,
    NodeArraySet, NodePlacementSet, Session,
};
use model::{ArrayMode, ArrayRecord, Id, Placement};
use text::{Lang, Message};
use units::Length;

use crate::command::{dispatch, dispatch_in, json};
use crate::form::labeled_against;
use crate::scrub::{self, CommitPolicy, Parse, Scrub};
use crate::section::section;
use crate::theme;

/// The three axis rows, in the order the array card draws them.
const ARRAY_AXES: [(&str, usize); 3] = [("X", 0), ("Y", 1), ("Z", 2)];

/// Persistent state of the placement card.
#[derive(Debug, Default)]
pub(crate) struct PlacementCard {
    draft: Option<Draft>,
    error: Option<String>,
    array_draft: Option<ArrayDraft>,
    array_error: Option<String>,
}

/// The array settings as the fields show them and the record they were read from.
#[derive(Clone, Debug, PartialEq)]
struct ArrayDraft {
    node: Id,
    base_counts: [u32; 3],
    base_spacing: [Length; 3],
    base_mode: ArrayMode,
    counts: [u32; 3],
    spacing: [f64; 3],
    mode: ArrayMode,
}

impl ArrayDraft {
    fn new(node: Id, record: &ArrayRecord) -> Self {
        let spacing = record.spacing().map(Length::millimetres_f64);
        Self {
            node,
            base_counts: record.counts(),
            base_spacing: record.spacing(),
            base_mode: record.mode(),
            counts: record.counts(),
            spacing,
            mode: record.mode(),
        }
    }

    fn matches(&self, record: &ArrayRecord) -> bool {
        self.base_counts == record.counts() && self.base_spacing == record.spacing() && self.base_mode == record.mode()
    }

    fn changed(&self) -> bool {
        self.counts != self.base_counts
            || self.mode != self.base_mode
            || self.spacing != self.base_spacing.map(Length::millimetres_f64)
    }
}

/// The placement as the fields show it, and the document placement it was read from.
///
/// `base` detects a change made elsewhere, for example by undo or the viewport: the card re-reads
/// the document instead of letting a stale draft overwrite a restored placement. The numbers are
/// millimetres and degrees because that is what a field scrubs; the document keeps micrometres and a
/// unit quaternion, and the card converts at the command boundary.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    node: Id,
    base: Placement,
    x: f64,
    y: f64,
    z: f64,
    rx: f64,
    ry: f64,
    rz: f64,
}

impl Draft {
    fn new(node: Id, base: Placement) -> Option<Self> {
        let [x, y, z] = base.translation_lengths()?;
        let rotation = base.rotation_euler();
        Some(Self {
            node,
            base,
            x: x.millimetres_f64(),
            y: y.millimetres_f64(),
            z: z.millimetres_f64(),
            rx: rotation.x.degrees_f64(),
            ry: rotation.y.degrees_f64(),
            rz: rotation.z.degrees_f64(),
        })
    }

    /// The component one field edits.
    fn axis(&mut self, axis: Axis) -> &mut f64 {
        match axis {
            Axis::X => &mut self.x,
            Axis::Y => &mut self.y,
            Axis::Z => &mut self.z,
            Axis::Rx => &mut self.rx,
            Axis::Ry => &mut self.ry,
            Axis::Rz => &mut self.rz,
        }
    }
}

/// One component of the placement: a translation axis in millimetres or a rotation axis in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    X,
    Y,
    Z,
    Rx,
    Ry,
    Rz,
}

impl Axis {
    /// The three translation fields, in the order the card draws them.
    const TRANSLATION: [Self; 3] = [Self::X, Self::Y, Self::Z];

    /// The three rotation fields, in the order the card draws them.
    const ROTATION: [Self; 3] = [Self::Rx, Self::Ry, Self::Rz];

    fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
            Self::Rx => "X",
            Self::Ry => "Y",
            Self::Rz => "Z",
        }
    }

    /// The unit drawn beside the field, never inside it.
    fn unit(self) -> &'static str {
        match self {
            Self::X | Self::Y | Self::Z => "mm",
            Self::Rx | Self::Ry | Self::Rz => "°",
        }
    }

    /// How far one point of a drag moves the number, and the digits the field prints it with.
    ///
    /// A coordinate is a place in the workshop, and the hand that moves a piece reads it in whole
    /// millimetres: one point of travel is one millimetre, so a drag of ten points puts the piece
    /// 10 mm away and the field prints `10` (U137, ADR 0278). An angle keeps its fraction of a
    /// degree: a board turned by hand is rarely turned by a whole one, and a millidegree is what
    /// the document stores. Typing is unaffected either way — a fraction typed into any field is
    /// what the document takes, and only the drag rounds.
    fn step(self) -> (f64, usize) {
        match self {
            Self::X | Self::Y | Self::Z => (1.0, 0),
            Self::Rx | Self::Ry | Self::Rz => (0.5, 3),
        }
    }

    /// How the typed text becomes a number: a length or an angle, both with the document's precision.
    fn parse(self) -> Parse {
        match self {
            Self::X | Self::Y | Self::Z => scrub::parse_millimetres,
            Self::Rx | Self::Ry | Self::Rz => scrub::parse_degrees,
        }
    }

    /// The range a drag stays inside; the command validates what the field allows.
    fn range(self) -> RangeInclusive<f64> {
        match self {
            Self::X | Self::Y | Self::Z => -1_000_000.0..=1_000_000.0,
            Self::Rx | Self::Ry | Self::Rz => -360_000.0..=360_000.0,
        }
    }

    /// The index of a translation axis inside a three-component vector.
    fn index(self) -> Option<usize> {
        match self {
            Self::X => Some(0),
            Self::Y => Some(1),
            Self::Z => Some(2),
            Self::Rx | Self::Ry | Self::Rz => None,
        }
    }
}

impl PlacementCard {
    /// Draws the local placement of `node` and dispatches an accepted edit.
    ///
    /// `live` is the placement a drag in flight would write, when the shell is carrying this node:
    /// a drag previews and writes nothing until it ends, so this is the only way the fields can
    /// follow the hand. The card shows that placement and an edit is written from it, so the number
    /// on screen is the number the field edits whatever moved the piece (U137).
    ///
    /// The root container defines the world frame and has no placement, so it never reaches here.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, node: Id, live: Option<Placement>) -> Option<Id> {
        self.show_with(ui, session, node, live, true)
    }

    /// Draws the placement card without the shared Array section, for a product frame (U221).
    ///
    /// U222 moves the Array tool out of every node card; until then the frame card omits it because
    /// its envelope is the product's own dimension rather than an arrayable part.
    pub(crate) fn show_without_array(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        node: Id,
        live: Option<Placement>,
    ) -> Option<Id> {
        self.show_with(ui, session, node, live, false)
    }

    fn show_with(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        node: Id,
        live: Option<Placement>,
        array: bool,
    ) -> Option<Id> {
        // One token per frame for the six transform fields and the array fields: the edit that
        // takes it owns one undo entry.
        let fresh = session.edit_scope();
        let Some(current) = live.or_else(|| session.project().node(node).map(|node| node.placement())) else {
            self.draft = None;
            self.error = None;
            return None;
        };
        if self.draft.as_ref().is_none_or(|draft| draft.node != node || draft.base != current) {
            self.error = None;
            self.draft = Draft::new(node, current);
        }

        let lang = crate::language(ui.ctx());

        let Some(draft) = self.draft.as_mut() else {
            ui.colored_label(theme::danger(ui), Message::OriginOutOfRange.text(crate::language(ui.ctx())));
            return None;
        };

        let mut edits: Vec<(Axis, f64, EditScope)> = Vec::new();
        let mut cancelled: Vec<EditScope> = Vec::new();
        let mut refused: Option<Message> = None;

        // The transform folds like Blender's, and is open by default because it is the live
        // readout of a carried piece (U137). Its two captions and their rows sit in the one column
        // the section body gives every card (U136, U145).
        section(ui, "placement.transform", Message::Transform.text(lang), true, |ui| {
            ui.label(RichText::new(Message::Location.text(lang)).strong());
            for axis in Axis::TRANSLATION {
                labeled_against(ui, axis.label(), |ui| {
                    let outcome = draw_axis(ui, axis, draft.axis(axis), fresh);
                    if outcome.commit
                        && let Some(scope) = outcome.scope
                    {
                        edits.push((axis, *draft.axis(axis), scope));
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            }
            ui.add_space(theme::STEP);
            ui.label(RichText::new(Message::Rotation.text(lang)).strong());
            for axis in Axis::ROTATION {
                labeled_against(ui, axis.label(), |ui| {
                    let outcome = draw_axis(ui, axis, draft.axis(axis), fresh);
                    if outcome.commit
                        && let Some(scope) = outcome.scope
                    {
                        edits.push((axis, *draft.axis(axis), scope));
                    }
                    refused = refused.or(outcome.error);
                    cancelled.extend(outcome.cancelled);
                });
            }
        });
        if let Some(message) = refused {
            ui.colored_label(theme::danger(ui), message.text(lang));
        }

        for scope in cancelled {
            session.cancel_edit(scope);
        }

        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
        if !edits.is_empty() {
            for (axis, value, scope) in edits {
                match apply_axis(session, node, current, axis, value, scope, lang) {
                    Ok(()) => self.error = None,
                    Err(error) => self.error = Some(error),
                }
            }
            self.draft = None;
            ui.ctx().request_repaint();
        }
        if array {
            self.show_array(ui, session, node, fresh, lang)
        } else {
            self.array_draft = None;
            self.array_error = None;
            None
        }
    }

    /// Draws the Array section: a creation button for an eligible node, or the settings and bake
    /// button for an array controller. Returns the controller id when a creation just landed.
    fn show_array(&mut self, ui: &mut Ui, session: &mut Session, node: Id, fresh: EditScope, lang: Lang) -> Option<Id> {
        if let Some(record) = session.project().array_record(node) {
            if self.array_draft.as_ref().is_none_or(|draft| draft.node != node || !draft.matches(&record)) {
                self.array_error = None;
                self.array_draft = Some(ArrayDraft::new(node, &record));
            }
            let mut draft = self.array_draft.take()?;
            let mut field_scope = None;
            let mut cancelled = Vec::new();
            let mut refused: Option<String> = None;
            let mut mode_changed = false;
            let mut bake = false;
            section(ui, "array", Message::SectionArray.text(lang), false, |ui| {
                ui.label(RichText::new(Message::ArrayCounts.text(lang)).strong());
                let count_max = u32::try_from(model::MAX_ARRAY_MEMBERS).unwrap_or(u32::MAX);
                for (label, index) in ARRAY_AXES {
                    labeled_against(ui, label, |ui| {
                        let outcome = Scrub::new(&mut draft.counts[index])
                            .speed(0.05)
                            .range(1..=count_max)
                            .decimals(0)
                            .policy(CommitPolicy::Live)
                            .edit(fresh)
                            .show(ui);
                        if outcome.commit
                            && let Some(scope) = outcome.scope
                        {
                            field_scope = Some(scope);
                        }
                        if let Some(message) = outcome.error {
                            refused.get_or_insert_with(|| message.text(lang).to_owned());
                        }
                        cancelled.extend(outcome.cancelled);
                    });
                }
                ui.add_space(theme::STEP);
                ui.label(RichText::new(Message::ArraySpacing.text(lang)).strong());
                for (label, index) in ARRAY_AXES {
                    labeled_against(ui, label, |ui| {
                        let outcome = Scrub::new(&mut draft.spacing[index])
                            .speed(0.5)
                            .range(-1_000_000.0..=1_000_000.0)
                            .decimals(3)
                            .unit("mm")
                            .parse(scrub::parse_millimetres)
                            .policy(CommitPolicy::Live)
                            .edit(fresh)
                            .show(ui);
                        if outcome.commit
                            && let Some(scope) = outcome.scope
                        {
                            field_scope = Some(scope);
                        }
                        if let Some(message) = outcome.error {
                            refused.get_or_insert_with(|| message.text(lang).to_owned());
                        }
                        cancelled.extend(outcome.cancelled);
                    });
                }
                ui.add_space(theme::STEP);
                labeled_against(ui, Message::ArrayMode.text(lang), |ui| {
                    ui.selectable_value(&mut draft.mode, ArrayMode::Copies, Message::ArrayModeCopies.text(lang));
                    ui.selectable_value(&mut draft.mode, ArrayMode::Linked, Message::ArrayModeLinked.text(lang));
                });
                if draft.mode != draft.base_mode {
                    mode_changed = true;
                }
                ui.add_space(theme::STEP);
                if ui.button(Message::CmdBakeArray.text(lang)).clicked() {
                    bake = true;
                }
            });
            if let Some(message) = refused {
                self.array_error = Some(message);
            }
            for scope in cancelled {
                session.cancel_edit(scope);
            }
            if bake {
                let params = match json(&NodeArrayBake { node }) {
                    Ok(params) => Some(params),
                    Err(error) => {
                        self.array_error = Some(error);
                        None
                    }
                };
                if let Some(params) = params {
                    match dispatch(session, NODE_ARRAY_BAKE_ID, &params) {
                        Ok(_) => {
                            self.array_draft = None;
                            self.array_error = None;
                            ui.ctx().request_repaint();
                        }
                        Err(error) => self.array_error = Some(error),
                    }
                }
                if let Some(error) = &self.array_error {
                    ui.colored_label(theme::danger(ui), error);
                }
                return None;
            }
            if draft.changed() && (field_scope.is_some() || mode_changed) {
                let mut spacing = [Length::ZERO; 3];
                let mut valid = true;
                for (axis, value) in draft.spacing.iter().enumerate() {
                    if let Some(length) = scrub::millimetres(*value) {
                        if let Some(slot) = spacing.get_mut(axis) {
                            *slot = length;
                        }
                    } else {
                        valid = false;
                    }
                }
                if !valid {
                    self.array_error = Some(Message::LengthErrorOutOfRange.text(lang).to_owned());
                    self.array_draft = Some(draft);
                    ui.colored_label(theme::danger(ui), Message::LengthErrorOutOfRange.text(lang));
                    return None;
                }
                let params = json(&NodeArraySet { node, counts: draft.counts, spacing, mode: draft.mode });
                let outcome = params.and_then(|params| match field_scope {
                    Some(scope) => dispatch_in(Some(scope), session, NODE_ARRAY_SET_ID, &params),
                    None => dispatch(session, NODE_ARRAY_SET_ID, &params),
                });
                match outcome {
                    Ok(_) => {
                        self.array_draft = None;
                        self.array_error = None;
                        ui.ctx().request_repaint();
                    }
                    Err(error) => {
                        self.array_error = Some(error);
                        self.array_draft = None;
                    }
                }
                if let Some(error) = &self.array_error {
                    ui.colored_label(theme::danger(ui), error);
                }
                return None;
            }
            if draft.changed() {
                self.array_draft = Some(draft);
            } else {
                self.array_draft = None;
            }
        } else if session.project().can_create_array(node) {
            self.array_draft = None;
            let mut create = false;
            section(ui, "array", Message::SectionArray.text(lang), false, |ui| {
                if ui
                    .button(Message::CmdCreateArray.text(lang))
                    .on_hover_text(Message::ArrayCreateHint.text(lang))
                    .clicked()
                {
                    create = true;
                }
            });
            if create {
                let defaults = session.project().default_array(node);
                let params = defaults.map_err(|error| error.to_string()).and_then(|(counts, spacing)| {
                    json(&NodeArrayCreate { node, counts, spacing, mode: ArrayMode::Copies })
                });
                match params.and_then(|params| dispatch(session, NODE_ARRAY_CREATE_ID, &params)) {
                    Ok(outcome) => {
                        self.array_error = None;
                        ui.ctx().request_repaint();
                        return outcome.created_id();
                    }
                    Err(error) => self.array_error = Some(error),
                }
            }
        } else {
            self.array_draft = None;
            self.array_error = None;
        }
        if let Some(error) = &self.array_error {
            ui.colored_label(theme::danger(ui), error);
        }
        None
    }
}

/// Draws one axis field and hands back what it reported.
fn draw_axis(ui: &mut Ui, axis: Axis, value: &mut f64, fresh: EditScope) -> crate::scrub::FieldOutcome {
    let (speed, decimals) = axis.step();
    Scrub::new(value)
        .speed(speed)
        .range(axis.range())
        .decimals(decimals)
        // The one box width every number in the inspector draws at: the transform's fields are the
        // panel's size fields, not a second column of their own (U149).
        .width(crate::scrub::FIELD_WIDTH)
        .unit(axis.unit())
        .parse(axis.parse())
        .policy(CommitPolicy::OnRelease)
        .edit(fresh)
        .show(ui)
}

/// Writes one component of `current` and leaves the rest of the placement exactly as it holds it.
fn apply_axis(
    session: &mut Session,
    node: Id,
    current: Placement,
    axis: Axis,
    value: f64,
    scope: EditScope,
    lang: Lang,
) -> Result<(), String> {
    let mut placement = current;
    if let Some(index) = axis.index() {
        let mut translation = current.translation_lengths().ok_or_else(|| {
            Message::FieldWithError.with(lang, [axis.label(), Message::LengthErrorOutOfRange.text(lang)])
        })?;
        let Some(length) = scrub::millimetres(value) else {
            return Err(Message::FieldWithError.with(lang, [axis.label(), Message::LengthErrorOutOfRange.text(lang)]));
        };
        if let Some(slot) = translation.get_mut(index) {
            *slot = length;
        }
        if current.translation_lengths() != Some(translation) {
            placement = placement
                .with_translation(translation[0], translation[1], translation[2])
                .map_err(|error| error.to_string())?;
        }
    } else {
        let Some(angle) = scrub::degrees(value) else {
            return Err(Message::FieldWithError.with(lang, [axis.label(), Message::DegreesErrorOutOfRange.text(lang)]));
        };
        let mut rotation = current.rotation_euler();
        match axis {
            Axis::Rx => rotation.x = angle,
            Axis::Ry => rotation.y = angle,
            _ => rotation.z = angle,
        }
        if rotation.wrapped() != current.rotation_euler() {
            placement = placement.with_rotation_euler(rotation).map_err(|error| error.to_string())?;
        }
    }
    if placement.same_transform(current) {
        return Ok(());
    }
    let params = json(&NodePlacementSet { node, placement, unmeasured: false })?;
    session.dispatch_in(scope, NODE_PLACEMENT_SET_ID, &params).map(|_| ()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use testkit::{sample_catalog, sample_project};
    use units::{Degrees, Length};

    use crate::command::dispatch;

    use super::*;

    fn set_placement(session: &mut Session, node: Id, placement: Placement) {
        let params = json(&NodePlacementSet { node, placement, unmeasured: false }).expect("command parameters");
        dispatch(session, NODE_PLACEMENT_SET_ID, &params).expect("set placement");
    }

    /// Every text and every painted box one draw writes, in draw order.
    fn drawn(context: &egui::Context, mut draw: impl FnMut(&mut Ui)) -> (Vec<(String, egui::Rect)>, Vec<egui::Rect>) {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                ui.set_max_width(300.0);
                draw(ui);
            },
        );
        output.textures_delta.clear();
        use egui::epaint::Shape;
        fn walk(shape: &Shape, texts: &mut Vec<(String, egui::Rect)>, boxes: &mut Vec<egui::Rect>) {
            match shape {
                Shape::Text(text) => {
                    texts
                        .push((text.galley.text().to_owned(), egui::Rect::from_min_size(text.pos, text.galley.size())));
                }
                Shape::Rect(rect) => boxes.push(rect.rect),
                Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts, boxes);
                    }
                }
                _ => {}
            }
        }
        let (mut texts, mut boxes) = (Vec::new(), Vec::new());
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts, &mut boxes);
        }
        (texts, boxes)
    }

    #[test]
    fn every_axis_letter_stands_against_its_box_and_the_boxes_share_one_width() {
        // U149, the owner's report: X, Y and Z stood at the far side of the label column, and the
        // transform's boxes were wider than the panel size fields'.
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let mut spacing = 0.0;
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let (texts, boxes) = drawn(&context, |ui| {
            spacing = ui.spacing().item_spacing.x;
            let _ = PlacementCard::default().show(ui, &mut session, panel, None);
        });
        // A field paints its fill and its outline, so the same box arrives twice; one box is one row.
        let mut fields: Vec<egui::Rect> = Vec::new();
        for rect in boxes.into_iter().filter(|rect| {
            (rect.height() - crate::scrub::FIELD_HEIGHT).abs() < 0.5
                && (rect.width() - crate::scrub::FIELD_WIDTH).abs() < 0.5
        }) {
            let seen =
                fields.iter().any(|kept| (kept.min - rect.min).length() < 0.5 && (kept.max - rect.max).length() < 0.5);
            if !seen {
                fields.push(rect);
            }
        }
        assert_eq!(fields.len(), 6, "one box per axis, translation and rotation: {fields:?}");
        for field in &fields {
            assert!((field.width() - crate::scrub::FIELD_WIDTH).abs() < 0.5, "the box is the shared width: {field:?}");
        }
        let letters: Vec<&(String, egui::Rect)> =
            texts.iter().filter(|(text, _)| matches!(text.as_str(), "X" | "Y" | "Z")).collect();
        assert_eq!(letters.len(), 6, "three letters, drawn twice: {texts:?}");
        for (letter, field) in letters.iter().zip(fields.iter()) {
            let gap = field.left() - letter.1.right();
            assert!(
                (gap - spacing).abs() < 0.5,
                "{} ends one row's spacing before its box: {gap} against {spacing}",
                letter.0
            );
        }
    }

    /// Places `node` one axis at a time inside one edit, as a drag does.
    fn drag(session: &mut Session, node: Id, axis: Axis, values: &[f64]) {
        let scope = session.edit_scope();
        for value in values {
            let current = session.project().node(node).map(|node| node.placement()).expect("the node");
            apply_axis(session, node, current, axis, *value, scope, Lang::En).expect("axis edit");
        }
        session.end_edit();
    }

    #[test]
    fn an_axis_edit_moves_the_node_as_one_undo_step() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::X, &[10.0]);
        let placement = session.project().panel(panel).expect("panel").placement();
        assert_eq!(
            placement.translation_lengths(),
            Some([Length::from_micrometres(10_000), Length::ZERO, Length::ZERO])
        );
        assert_eq!(placement.rotation(), Placement::IDENTITY.rotation());

        session.undo().expect("undo the move");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert!(!session.can_undo(), "a move must be exactly one undo entry");
    }

    #[test]
    fn a_drag_that_writes_every_frame_is_one_undo_step() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::Y, &[1.0, 2.0, 3.0, 4.0]);
        assert_eq!(
            session.project().panel(panel).expect("panel").placement().translation_lengths(),
            Some([Length::ZERO, Length::from_micrometres(4_000), Length::ZERO])
        );
        session.undo().expect("undo the whole drag");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert!(!session.can_undo(), "a drag is one undo entry, whatever number of frames it took");
    }

    #[test]
    fn a_rotation_edit_is_one_undo_step_and_keeps_the_translation() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::Rx, &[90.0]);
        drag(&mut session, panel, Axis::Rz, &[45.0]);
        let placement = session.project().panel(panel).expect("panel").placement();
        assert_eq!(placement.translation(), Placement::IDENTITY.translation());
        let angles = placement.rotation_euler();
        assert_eq!(angles.x, Degrees::from_millidegrees(90_000));
        assert_eq!(angles.y, Degrees::ZERO);
        assert_eq!(angles.z, Degrees::from_millidegrees(45_000));

        session.undo().expect("undo the second turn");
        session.undo().expect("undo the first turn");
        assert_eq!(session.project().panel(panel).expect("panel").placement(), Placement::IDENTITY);
        assert!(!session.can_undo());
    }

    #[test]
    fn a_post_reads_zero_and_typing_ninety_in_y_writes_the_placement_directly() {
        // U139: a post is born with an identity placement and its type stands its stance, so the
        // card reads 0/0/0; typing 90 in Y writes the stored quaternion itself, and undo restores it.
        let mut project = model::Project::new(model::Container::new(
            Id::new(1).expect("a root id"),
            "Root",
            Placement::IDENTITY,
            Vec::new(),
        ))
        .expect("an empty project");
        let root = project.root().id();
        let size = model::PanelNominalSize::new(
            Length::from_millimetres(600).expect("a length"),
            Length::from_millimetres(400).expect("a width"),
        )
        .expect("a size");
        let post = project
            .add_panel_of_kind(
                root,
                "Post",
                size,
                None,
                Length::from_millimetres(18).expect("a thickness"),
                Placement::IDENTITY,
                model::PanelType::Post,
            )
            .expect("a post");
        let mut session = Session::with_directory(project, sample_catalog());
        let stored = session.project().panel(post).expect("the post").placement();
        let draft = Draft::new(post, stored).expect("representable translation");
        assert_eq!((draft.rx, draft.ry, draft.rz), (0.0, 0.0, 0.0), "a fresh post reads 0/0/0");
        assert_eq!(stored.rotation(), Placement::IDENTITY.rotation(), "and stores no turn");

        let scope = session.edit_scope();
        apply_axis(&mut session, post, stored, Axis::Ry, 90.0, scope, Lang::En).expect("turn the post");
        session.end_edit();
        let after = session.project().panel(post).expect("the post").placement();
        assert_eq!(after.translation(), stored.translation(), "the turn keeps the translation");
        assert_eq!(after.rotation_euler().y, Degrees::from_millidegrees(90_000), "the stored placement reads 90 in Y");
        let expected = geom::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        assert!(
            after.rotation().dot(expected).abs() > 1.0 - 1.0e-9,
            "the field writes the stored quaternion directly: {:?}",
            after.rotation()
        );

        session.undo().expect("one undo restores it");
        assert_eq!(session.project().panel(post).expect("the post").placement(), stored);
    }

    #[test]
    fn an_unchanged_value_does_not_touch_history() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        drag(&mut session, panel, Axis::X, &[0.0]);
        drag(&mut session, panel, Axis::Rx, &[0.0]);
        assert!(!session.can_undo());
    }

    #[test]
    fn a_full_turn_or_a_wrapped_angle_does_not_touch_history() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");

        drag(&mut session, panel, Axis::Rx, &[360.0]);
        drag(&mut session, panel, Axis::Ry, &[-720.0]);
        assert!(!session.can_undo(), "a full turn is not a change");
    }

    #[test]
    fn a_hostile_value_is_refused_without_touching_the_document() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let scope = session.edit_scope();

        let at = Placement::IDENTITY;
        let error = apply_axis(&mut session, panel, at, Axis::X, f64::INFINITY, scope, Lang::En)
            .expect_err("an infinite length");
        assert!(error.starts_with("X: "), "error was {error}");
        let error = apply_axis(&mut session, panel, at, Axis::Rx, f64::NAN, scope, Lang::En).expect_err("a NaN angle");
        assert!(error.starts_with("X: "), "error was {error}");
        assert!(!session.can_undo());

        // A node that left the tree between the card's read and its write is refused by the
        // command's own gate, and the field's text is that sentence (U137).
        let missing = Id::new(999).expect("id");
        let error = apply_axis(&mut session, missing, at, Axis::X, 10.0, scope, Lang::En).expect_err("missing node");
        assert!(error.contains("not found"), "error was {error}");
    }

    #[test]
    fn a_rotation_edit_keeps_the_exact_translation() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let placement: Placement = serde_json::from_value(serde_json::json!({
            "translation": [1.234567, -0.0004, 5.5],
            "rotation": [0.0, 0.0, 0.0, 1.0]
        }))
        .expect("placement");
        set_placement(&mut session, panel, placement);

        drag(&mut session, panel, Axis::Rx, &[45.0]);

        let after = session.project().panel(panel).expect("panel").placement();
        assert_eq!(after.translation(), placement.translation());
        assert_eq!(after.rotation_euler().x, Degrees::from_millidegrees(45_000));
    }

    #[test]
    fn a_translation_edit_keeps_the_exact_quaternion() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel id");
        let angle: f64 = 0.123_456;
        let placement: Placement = serde_json::from_value(serde_json::json!({
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, (angle / 2.0).sin(), (angle / 2.0).cos()]
        }))
        .expect("placement");
        set_placement(&mut session, panel, placement);

        drag(&mut session, panel, Axis::X, &[10.0]);

        let after = session.project().panel(panel).expect("panel").placement();
        assert_eq!(after.rotation(), placement.rotation());
        assert_eq!(after.translation_lengths(), Some([Length::from_micrometres(10_000), Length::ZERO, Length::ZERO]));
    }

    #[test]
    fn the_draft_prefills_from_the_document_without_units() {
        let mut project = sample_project();
        let panel = Id::new(2).expect("panel id");
        let placement: Placement = serde_json::from_value(serde_json::json!({
            "translation": [12.5, -7.0, 0.125],
            "rotation": [0.0, 0.0, 0.0, 1.0]
        }))
        .expect("placement");
        project.set_node_placement(panel, placement).expect("place the panel");

        let draft = Draft::new(panel, placement).expect("representable translation");
        assert_eq!((draft.x, draft.y, draft.z), (12.5, -7.0, 0.125));
        assert_eq!((draft.rx, draft.ry, draft.rz), (0.0, 0.0, 0.0));
        assert_eq!(draft.base, placement);
    }

    #[test]
    fn a_hostile_translation_is_refused_before_a_draft() {
        // U193: the placement itself refuses a translation past the 1 km scene bound, naming both
        // millimetres and micrometres, so no card can prefill a hostile number.
        let refused: Result<Placement, _> = serde_json::from_value(serde_json::json!({
            "translation": [1e300, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0]
        }));
        let error = refused.expect_err("a 1e300 mm translation is past the physical bound");
        let text = error.to_string();
        assert!(text.contains("millimetres") && text.contains("micrometres"), "{text}");
        let node = Id::new(2).expect("id");
        assert!(Draft::new(node, Placement::IDENTITY).is_some(), "a valid placement still makes a draft");
    }
    /// The centre of an accessibility node with `label`, for a headless press.
    fn node_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.label() != Some(label) {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    fn press_event(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn collect_texts(output: &egui::FullOutput) -> Vec<String> {
        let mut texts = Vec::new();
        fn walk(shape: &egui::Shape, texts: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, texts);
                    }
                }
                _ => {}
            }
        }
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        texts
    }

    #[test]
    fn the_array_section_creates_a_controller_from_its_button_and_selects_it() {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 900.0));
        let mut card = PlacementCard::default();
        let mut created = None;
        let output = crate::section::opening::card(&context, screen, |ui| {
            if let Some(id) = card.show(ui, &mut session, panel, None) {
                created = Some(id);
            }
        });
        let at = node_center(&output, Message::CmdCreateArray.text(crate::Lang::En))
            .expect("the Array section draws the Create array button");
        for events in
            [vec![egui::Event::PointerMoved(at)], vec![press_event(at, true)], vec![press_event(at, false)], Vec::new()]
        {
            let output =
                context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    if let Some(id) = card.show(ui, &mut session, panel, None) {
                        created = Some(id);
                    }
                });
            output.drop_without_applying_deltas();
        }
        let controller = created.expect("pressing the button returns the controller id");
        assert_eq!(session.project().parent_of(panel), Some(controller));
        assert_eq!(session.project().array_record(controller).expect("record").counts(), [2, 1, 1]);
        assert_eq!(session.project().revision().get(), 1, "one command, one revision");
        session.undo().expect("one undo takes the whole array back");
        assert!(session.project().array_record(controller).is_none());
    }

    #[test]
    fn the_array_controller_card_shows_its_rows_and_switches_mode_and_bakes() {
        use engine::NodeArrayCreate;
        use model::ArrayMode;

        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel");
        let params = json(&NodeArrayCreate {
            node: panel,
            counts: [2, 3, 1],
            spacing: [
                Length::from_millimetres(800).expect("x"),
                Length::from_millimetres(600).expect("y"),
                Length::ZERO,
            ],
            mode: ArrayMode::Copies,
        })
        .expect("params");
        let controller =
            dispatch(&mut session, NODE_ARRAY_CREATE_ID, &params).expect("create").created_id().expect("controller");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 900.0));
        let mut card = PlacementCard::default();
        let output = crate::section::opening::card(&context, screen, |ui| {
            let _ = card.show(ui, &mut session, controller, None);
        });
        let texts = collect_texts(&output);
        for word in [
            Message::SectionArray.text(crate::Lang::En),
            Message::ArrayCounts.text(crate::Lang::En),
            Message::ArraySpacing.text(crate::Lang::En),
            Message::ArrayMode.text(crate::Lang::En),
            Message::ArrayModeCopies.text(crate::Lang::En),
            Message::ArrayModeLinked.text(crate::Lang::En),
            Message::CmdBakeArray.text(crate::Lang::En),
        ] {
            assert!(texts.iter().any(|text| text == word), "the card draws `{word}`: {texts:?}");
        }
        let linked =
            node_center(&output, Message::ArrayModeLinked.text(crate::Lang::En)).expect("the Linked choice is drawn");
        for events in [
            vec![egui::Event::PointerMoved(linked)],
            vec![press_event(linked, true)],
            vec![press_event(linked, false)],
            Vec::new(),
        ] {
            let output =
                context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    let _ = card.show(ui, &mut session, controller, None);
                });
            output.drop_without_applying_deltas();
        }
        assert_eq!(
            session.project().array_record(controller).expect("record").mode(),
            ArrayMode::Linked,
            "the Linked choice dispatches the set command"
        );
        let bake = node_center(&output, Message::CmdBakeArray.text(crate::Lang::En)).expect("the Bake button");
        for events in [
            vec![egui::Event::PointerMoved(bake)],
            vec![press_event(bake, true)],
            vec![press_event(bake, false)],
            Vec::new(),
        ] {
            let output =
                context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    let _ = card.show(ui, &mut session, controller, None);
                });
            output.drop_without_applying_deltas();
        }
        assert!(session.project().array_record(controller).is_none(), "Bake removes the controller record");
        assert!(session.project().container(controller).is_none(), "and flattens the controller");
        session.undo().expect("one undo restores the controller");
        assert!(session.project().array_record(controller).is_some());
    }

    #[test]
    fn typing_a_count_in_the_array_card_updates_the_members_as_one_undo_entry() {
        use engine::NodeArrayCreate;
        use model::ArrayMode;

        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let panel = Id::new(2).expect("panel");
        let params = json(&NodeArrayCreate {
            node: panel,
            counts: [2, 3, 1],
            spacing: [
                Length::from_millimetres(800).expect("x"),
                Length::from_millimetres(600).expect("y"),
                Length::ZERO,
            ],
            mode: ArrayMode::Copies,
        })
        .expect("params");
        let controller =
            dispatch(&mut session, NODE_ARRAY_CREATE_ID, &params).expect("create").created_id().expect("controller");
        let context = egui::Context::default();
        context.enable_accesskit();
        crate::theme::install(&context);
        crate::set_language(&context, crate::Lang::En);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 900.0));
        let mut card = PlacementCard::default();
        let output = crate::section::opening::card(&context, screen, |ui| {
            let _ = card.show(ui, &mut session, controller, None);
        });
        let update = output.platform_output.accesskit_update.as_ref().expect("accessibility is on");
        let at = update
            .nodes
            .iter()
            .find_map(|(_, node)| {
                if node.role() != egui::accesskit::Role::SpinButton {
                    return None;
                }
                if (node.numeric_value()? - 2.0).abs() > 1.0e-6 {
                    return None;
                }
                let bounds = node.bounds()?;
                Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
            })
            .expect("the X count field shows 2");
        let mut draw = |events: Vec<egui::Event>| {
            let output =
                context.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    let _ = card.show(ui, &mut session, controller, None);
                });
            output.drop_without_applying_deltas();
        };
        draw(vec![egui::Event::PointerMoved(at)]);
        draw(vec![press_event(at, true)]);
        draw(vec![press_event(at, false)]);
        draw(vec![egui::Event::Text("4".to_owned())]);
        draw(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(
            session.project().array_record(controller).expect("record").counts(),
            [4, 3, 1],
            "the typed count landed"
        );
        assert_eq!(session.project().container(controller).expect("controller").children().len(), 12);
        assert_eq!(session.project().revision().get(), 2, "creation and one typed edit only");
        session.undo().expect("the typed count is one undo entry");
        assert_eq!(session.project().array_record(controller).expect("record").counts(), [2, 3, 1]);
        session.undo().expect("creation is the earlier entry");
        assert!(session.project().array_record(controller).is_none());
        assert!(!session.can_undo());
    }
}
