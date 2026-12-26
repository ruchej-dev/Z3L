//! The selected array object's card: source, counts, spacing, mode and conversion.
//!
//! N49 makes an array its own node kind; this card is always up while an array is selected, so its
//! parameters are editable at any time rather than only from the armed tool. Each field gesture
//! dispatches one `node.array.set` inside the field's edit scope, so a drag is one undo entry and
//! the members update with it. *Convert to objects* runs `node.array.convert_to_objects`, which
//! dissolves the array node into its ordinary member nodes at unchanged world placements.

use egui::{RichText, Ui};
use engine::{EditScope, NODE_ARRAY_CONVERT_TO_OBJECTS_ID, NODE_ARRAY_SET_ID, NodeArraySet, Session};
use model::{ArrayMode, ArrayNode, ArrayRecord, Id};
use text::{Lang, Message};
use units::Length;

use crate::command::{dispatch, dispatch_in, json};
use crate::form::labeled_against;
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::section::section;
use crate::theme;

/// The per-axis labels the count and spacing rows use.
const COUNT_LABELS: [Message; 3] = [Message::ArrayCountX, Message::ArrayCountY, Message::ArrayCountZ];
const SPACING_LABELS: [Message; 3] = [Message::ArraySpacingX, Message::ArraySpacingY, Message::ArraySpacingZ];

/// Persistent state of the array card.
#[derive(Debug, Default)]
pub(crate) struct ArrayCard {
    draft: Option<ArrayDraft>,
    error: Option<String>,
}

/// The array settings the fields show and the record they were read from.
#[derive(Clone, Debug, PartialEq)]
struct ArrayDraft {
    node: Id,
    base: ArrayRecord,
    counts: [f64; 3],
    spacing_mm: [f64; 3],
    mode: ArrayMode,
}

impl ArrayDraft {
    fn new(node: Id, base: &ArrayRecord) -> Self {
        let counts = base.counts().map(f64::from);
        let spacing_mm = base.spacing().map(Length::millimetres_f64);
        Self { node, base: base.clone(), counts, spacing_mm, mode: base.mode() }
    }

    /// The three-axis settings this draft holds, as the command takes them.
    fn settings(&self, lang: Lang) -> Result<([u32; 3], [Length; 3], ArrayMode), String> {
        let mut counts = [1u32; 3];
        for (index, value) in self.counts.iter().copied().enumerate() {
            let rounded = value.round();
            if !rounded.is_finite() || rounded < 1.0 || rounded > 512.0 {
                return Err(Message::ArrayCountRange.text(lang).to_owned());
            }
            let Ok(count) = u32::try_from(rounded as i64) else {
                return Err(Message::ArrayCountRange.text(lang).to_owned());
            };
            if let Some(slot) = counts.get_mut(index) {
                *slot = count;
            }
        }
        let mut spacing = [Length::ZERO; 3];
        for (index, value) in self.spacing_mm.iter().copied().enumerate() {
            let Some(length) = scrub::millimetres(value) else {
                return Err(Message::LengthErrorOutOfRange.text(lang).to_owned());
            };
            if let Some(slot) = spacing.get_mut(index) {
                *slot = length;
            }
        }
        Ok((counts, spacing, self.mode))
    }
}

impl ArrayCard {
    /// Draws the card for the selected array node and dispatches the edits it makes.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, node: Id) -> Option<Id> {
        let Some(record) = session.project().node(node).and_then(model::Node::as_array).map(ArrayNode::record).cloned()
        else {
            self.draft = None;
            self.error = None;
            return None;
        };
        if self.draft.as_ref().is_none_or(|draft| draft.node != node || draft.base != record) {
            self.draft = Some(ArrayDraft::new(node, &record));
            self.error = None;
        }
        let lang = crate::language(ui.ctx());
        let draft = self.draft.as_mut()?;
        let fresh = session.edit_scope();
        let source = record.source();
        let source_name = session
            .project()
            .node(source)
            .map_or_else(|| Message::ArraySourceMissing.text(lang).to_owned(), |node| node.name().to_owned());

        let mut commits: Vec<(EditScope, [u32; 3], [Length; 3], ArrayMode)> = Vec::new();
        let mut cancelled: Vec<EditScope> = Vec::new();
        let mut refused: Option<String> = None;
        let mut mode_pick: Option<ArrayMode> = None;
        let mut convert = false;

        section(ui, "array.settings", Message::SectionArray.text(lang), true, |ui| {
            labeled_against(ui, Message::ArraySource.text(lang), |ui| {
                ui.add(egui::Label::new(RichText::new(source_name.clone())).truncate());
            });
            for index in 0..3 {
                let label = COUNT_LABELS.get(index).copied().unwrap_or(Message::ArrayCountX).text(lang);
                labeled_against(ui, label, |ui| {
                    let Some(value) = draft.counts.get_mut(index) else { return };
                    let outcome = Scrub::new(value)
                        .speed(0.1)
                        .range(1.0..=512.0)
                        .decimals(0)
                        .unit("")
                        .width(scrub::FIELD_WIDTH)
                        .policy(CommitPolicy::OnRelease)
                        .edit(fresh)
                        .show(ui);
                    if refused.is_none()
                        && let Some(error) = outcome.error
                    {
                        refused = Some(error.text(lang).to_owned());
                    }
                    cancelled.extend(outcome.cancelled);
                    if outcome.commit
                        && let Some(scope) = outcome.scope
                        && let Ok((counts, spacing, mode)) = draft.settings(lang)
                    {
                        commits.push((scope, counts, spacing, mode));
                    }
                });
            }
            for index in 0..3 {
                let label = SPACING_LABELS.get(index).copied().unwrap_or(Message::ArraySpacingX).text(lang);
                labeled_against(ui, label, |ui| {
                    let Some(value) = draft.spacing_mm.get_mut(index) else { return };
                    let outcome = Scrub::new(value)
                        .speed(1.0)
                        .range(-1_000_000.0..=1_000_000.0)
                        .decimals(3)
                        .unit("mm")
                        .width(scrub::FIELD_WIDTH)
                        .policy(CommitPolicy::OnRelease)
                        .edit(fresh)
                        .show(ui);
                    if refused.is_none()
                        && let Some(error) = outcome.error
                    {
                        refused = Some(error.text(lang).to_owned());
                    }
                    cancelled.extend(outcome.cancelled);
                    if outcome.commit
                        && let Some(scope) = outcome.scope
                        && let Ok((counts, spacing, mode)) = draft.settings(lang)
                    {
                        commits.push((scope, counts, spacing, mode));
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label(Message::ArrayMode.text(lang));
                let mut chosen = draft.mode;
                ui.selectable_value(&mut chosen, ArrayMode::Copies, Message::ArrayModeCopies.text(lang));
                ui.selectable_value(&mut chosen, ArrayMode::Linked, Message::ArrayModeLinked.text(lang));
                if chosen != draft.mode {
                    draft.mode = chosen;
                    mode_pick = Some(chosen);
                }
            });
            if ui.button(Message::CmdConvertArrayToObjects.text(lang)).clicked() {
                convert = true;
            }
        });

        for scope in cancelled {
            session.cancel_edit(scope);
        }
        if let Some(error) = refused {
            self.error = Some(error);
        }
        if !commits.is_empty() {
            let mut failed = None;
            for (scope, counts, spacing, mode) in commits {
                let params = json(&NodeArraySet { node, counts, spacing, mode });
                let result =
                    params.and_then(|params| dispatch_in(Some(scope), session, NODE_ARRAY_SET_ID, &params).map(|_| ()));
                if let Err(error) = result {
                    failed = Some(error);
                }
            }
            self.error = failed;
            self.draft = None;
            ui.ctx().request_repaint();
        }
        if let Some(mode) = mode_pick {
            let result = match draft_state(session, node) {
                Some((counts, spacing)) => {
                    let params = json(&NodeArraySet { node, counts, spacing, mode });
                    params.and_then(|params| dispatch(session, NODE_ARRAY_SET_ID, &params).map(|_| ()))
                }
                None => Err(Message::ArrayNeedsSource.text(lang).to_owned()),
            };
            match result {
                Ok(()) => {
                    self.draft = None;
                    self.error = None;
                    ui.ctx().request_repaint();
                }
                Err(error) => self.error = Some(error),
            }
        }
        if convert {
            let params = json(&engine::NodeArrayConvertToObjects { node });
            match params.and_then(|params| dispatch(session, NODE_ARRAY_CONVERT_TO_OBJECTS_ID, &params).map(|_| ())) {
                Ok(()) => {
                    self.draft = None;
                    self.error = None;
                    ui.ctx().request_repaint();
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
        None
    }
}

/// The current record's counts and spacing, for a mode pick.
fn draft_state(session: &Session, node: Id) -> Option<([u32; 3], [Length; 3])> {
    let array = session.project().node(node)?.as_array()?;
    Some((array.record().counts(), array.record().spacing()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use engine::NodeArrayCreate;
    use testkit::{millimetres, sample_catalog, sample_project};
    use units::Length;

    use super::*;

    fn array_session() -> (Session, Id) {
        let mut session = Session::with_directory(sample_project(), sample_catalog());
        let shell = Id::new(2).expect("the sample shelf");
        let params = json(&NodeArrayCreate {
            node: shell,
            counts: [2, 1, 1],
            spacing: [millimetres(800), Length::ZERO, Length::ZERO],
            mode: ArrayMode::Copies,
        })
        .expect("params");
        let controller = session
            .dispatch(engine::NODE_ARRAY_CREATE_ID, &params)
            .expect("create the array")
            .created_id()
            .expect("an array id");
        (session, controller)
    }

    fn screen() -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(340.0, 900.0))
    }

    fn run(card: &mut ArrayCard, session: &mut Session, node: Id, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        ctx.enable_accesskit();
        let mut output =
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() }, |ui| {
                ui.set_max_width(320.0);
                card.show(ui, session, node);
            });
        output.textures_delta.clear();
        output
    }

    fn texts(output: &egui::FullOutput) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut out);
        }
        out
    }

    fn node_center(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.label() != Some(label) {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::Pos2::new(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    fn value_center(output: &egui::FullOutput, value: f64) -> Option<egui::Pos2> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.role() != egui::accesskit::Role::SpinButton {
                return None;
            }
            if (node.numeric_value()? - value).abs() > 1.0e-6 {
                return None;
            }
            let bounds = node.bounds()?;
            Some(egui::Pos2::new(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
        })
    }

    #[test]
    fn the_array_card_draws_its_source_parameters_and_conversion() {
        let (mut session, controller) = array_session();
        let mut card = ArrayCard::default();
        let output = run(&mut card, &mut session, controller, Vec::new());
        let drawn = texts(&output);
        for expected in [
            "Array",
            "Source",
            "Shelf",
            "Count X",
            "Count Y",
            "Count Z",
            "Spacing X",
            "Spacing Y",
            "Spacing Z",
            "Copies",
            "Linked",
            "Convert to objects",
        ] {
            assert!(drawn.iter().any(|text| text == expected), "the card draws `{expected}`: {drawn:?}");
        }
        for absent in ["Group", "Component", "Add child", "Create inside"] {
            assert!(drawn.iter().all(|text| text != absent), "the array card is not a container card: `{absent}`");
        }
    }

    #[test]
    fn the_array_card_edits_counts_mode_and_converts_in_one_undo_entry_each() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        ctx.enable_accesskit();
        let (mut session, controller) = array_session();
        let mut card = ArrayCard::default();
        let draw = |card: &mut ArrayCard, session: &mut Session, events: Vec<egui::Event>| {
            let mut output =
                ctx.run_ui(egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() }, |ui| {
                    ui.set_max_width(320.0);
                    card.show(ui, session, controller);
                });
            output.textures_delta.clear();
            output
        };
        let mut output = draw(&mut card, &mut session, Vec::new());
        let count_two = value_center(&output, 2.0).expect("the count X field shows 2");
        let press = |pressed, pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        for events in [
            vec![egui::Event::PointerMoved(count_two)],
            vec![press(true, count_two)],
            vec![press(false, count_two)],
            vec![egui::Event::Text("3".to_owned())],
            vec![key(egui::Key::Enter)],
            Vec::new(),
        ] {
            let _ = draw(&mut card, &mut session, events);
        }
        let record = session.project().array_record(controller).expect("record");
        assert_eq!(record.counts(), [3, 1, 1], "typing a count updates the array");
        assert_eq!(session.project().container(controller).expect("array").children().len(), 3);
        session.undo().expect("one undo restores the count");
        assert_eq!(session.project().array_record(controller).expect("record").counts(), [2, 1, 1]);

        // Mode: click Linked.
        output = draw(&mut card, &mut session, Vec::new());
        let linked = node_center(&output, "Linked").expect("the Linked choice is drawn");
        for events in
            [vec![egui::Event::PointerMoved(linked)], vec![press(true, linked)], vec![press(false, linked)], Vec::new()]
        {
            let _ = draw(&mut card, &mut session, events);
        }
        assert_eq!(session.project().array_record(controller).expect("record").mode(), ArrayMode::Linked);
        session.undo().expect("one undo restores the mode");
        assert_eq!(session.project().array_record(controller).expect("record").mode(), ArrayMode::Copies);

        // Convert to objects: the array node dissolves and undo restores it.
        output = draw(&mut card, &mut session, Vec::new());
        let convert = node_center(&output, "Convert to objects").expect("the Convert button is drawn");
        for events in [
            vec![egui::Event::PointerMoved(convert)],
            vec![press(true, convert)],
            vec![press(false, convert)],
            Vec::new(),
        ] {
            let _ = draw(&mut card, &mut session, events);
        }
        assert!(!session.project().is_array(controller), "the array node is dissolved");
        assert!(session.project().node(controller).is_none(), "no parametric array object remains");
        session.undo().expect("one undo restores the array object");
        assert!(session.project().is_array(controller), "the array node comes back");
    }
}
