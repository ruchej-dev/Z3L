//! The selected-container card.
//!
//! A container is either an ordinary group or a furniture component. The difference is data, not a
//! separate node kind: a component carries a non-zero `class`, a `prototype.id` or
//! `component = true`. Both own children and are renamed through `node.rename`. Grouping and
//! ungrouping live in the scene tree so the same action covers several selected nodes.
//!
//! The card is also where the arm that receives the next creation lives: a container is armed from
//! here and disarmed from here, so the chip that named it in the status bar is gone and the state
//! belongs to the card of the node it acts on (U115, ADR 0056).

use egui::{RichText, Ui};
use engine::product_cmds::{PRODUCT_ENVELOPE_SET_ID, ProductEnvelopeSet};
use engine::{EditScope, Session};
use model::{Envelope, Id, Project};
use text::{Lang, Message};

use crate::command::{dispatch_in, json};
use crate::form::labeled_against;
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::section::section;
use crate::theme;

/// Persistent state of the container card.
#[derive(Debug, Default)]
pub(crate) struct ContainerCard {
    error: Option<String>,
    frame: Option<FrameDraft>,
}

/// The three envelope sides of one product frame, as the fields show them and the box they came from.
#[derive(Clone, Debug, PartialEq)]
struct FrameDraft {
    node: Id,
    base: Envelope,
    width: f64,
    depth: f64,
    height: f64,
}

impl FrameDraft {
    fn new(node: Id, envelope: &Envelope) -> Self {
        let [width, depth, height] = envelope.components().map(|side| side.millimetres_f64());
        Self { node, base: envelope.clone(), width, depth, height }
    }

    fn axis(&mut self, axis: FrameAxis) -> &mut f64 {
        match axis {
            FrameAxis::Width => &mut self.width,
            FrameAxis::Depth => &mut self.depth,
            FrameAxis::Height => &mut self.height,
        }
    }
}

/// One side of the frame envelope, in the product card's own order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameAxis {
    Width,
    Depth,
    Height,
}

impl FrameAxis {
    const ALL: [Self; 3] = [Self::Width, Self::Depth, Self::Height];

    const fn label(self) -> Message {
        match self {
            Self::Width => Message::Width,
            Self::Depth => Message::Depth,
            Self::Height => Message::Height,
        }
    }
}

/// The largest side the field offers, matching the product card's range.
fn max_side_mm() -> f64 {
    Envelope::MAX_SIDE.micrometres() as f64 / 1_000.0
}

/// What the container card asks the editor to do beyond the edits it dispatches itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ContainerAction {
    /// Nothing was pressed.
    #[default]
    None,
    /// Arm this container so the next created node lands inside it.
    AddChild,
    /// Disarm this container, so the next created node lands at the scene root again.
    ClearChild,
}

/// A container's role for display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ContainerKind {
    Component,
    Group,
}

impl ContainerKind {
    const fn label(self) -> Message {
        match self {
            Self::Component => Message::ContainerRoleComponent,
            Self::Group => Message::ContainerRoleGroup,
        }
    }

    const fn description(self) -> Message {
        match self {
            Self::Component => Message::ContainerComponentDescription,
            Self::Group => Message::ContainerGroupDescription,
        }
    }
}

fn container_summary(project: &Project, id: Id) -> Option<(ContainerKind, &str, usize)> {
    let container = project.container(id)?;
    let kind = if project.is_component(id) { ContainerKind::Component } else { ContainerKind::Group };
    Some((kind, container.name(), container.children().len()))
}

impl ContainerCard {
    /// Draws the card for the selected container and dispatches accepted edits.
    ///
    /// Returns the creation request separately: arming a container is editor view state, so the
    /// card asks the editor to hold it instead of touching the document.
    ///
    /// `armed` is the editor's view state: this container is the one the next creation lands in, so
    /// the card offers to disarm it instead of arming it again (U115).
    pub(crate) fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        container_id: Id,
        armed: bool,
    ) -> ContainerAction {
        let lang = crate::language(ui.ctx());
        let Some((kind, name, children)) = container_summary(session.project(), container_id) else {
            self.error = None;
            self.frame = None;
            ui.label(Message::SelectNodeInTree.text(lang));
            return ContainerAction::None;
        };
        let name = name.to_owned();
        let is_root = container_id == session.project().root().id();
        if !is_root && session.project().container(container_id).is_some_and(model::Container::is_product) {
            self.show_frame(ui, session, container_id, lang);
            return ContainerAction::None;
        }
        self.frame = None;
        let mut action = ContainerAction::None;
        section(ui, "container.summary", Message::SectionContainer.text(lang), false, |ui| {
            ui.label(RichText::new(kind.label().text(lang)).strong());
            ui.label(if is_root {
                Message::RootDescription.text(lang).to_owned()
            } else {
                kind.description().text(lang).to_owned()
            });
            ui.label(Message::ChildrenCount.with(lang, [children]));
        });

        if !is_root {
            ui.separator();
            let lang = crate::language(ui.ctx());
            section(ui, "container.creation", Message::SectionCreateInside.text(lang), false, |ui| {
                if armed {
                    // The arm is sticky across creations, so the card says where the next node lands
                    // and offers the one way out of it: a container armed much earlier must never
                    // keep receiving parts without a place that says so (ADR 0056, U115).
                    ui.label(Message::AddingTo.with(lang, [&name]));
                    if ui
                        .button(Message::CreateAtRoot.text(lang))
                        .on_hover_text(Message::CreateAtRootHint.text(lang))
                        .clicked()
                    {
                        action = ContainerAction::ClearChild;
                    }
                } else if ui
                    .button(Message::TreeAddChild.text(lang))
                    .on_hover_text(Message::AddChildHint.text(lang))
                    .clicked()
                {
                    action = ContainerAction::AddChild;
                }
            });
        }

        if let Some(error) = &self.error {
            ui.separator();
            ui.colored_label(theme::danger(ui), error);
        }
        action
    }

    /// Draws a product frame's authored envelope as three editable sides.
    ///
    /// A frame is a product envelope, not a generic container: the card shows the three sides that
    /// bound it (the same `product.envelope.set` the viewport grips drive), keeps the footprint the
    /// frame was born with and dispatches one edit per gesture through the field's undo scope.
    fn show_frame(&mut self, ui: &mut Ui, session: &mut Session, node: Id, lang: Lang) {
        let fresh = session.edit_scope();
        let Some(envelope) = session.project().container(node).and_then(|container| container.envelope()).cloned()
        else {
            self.frame = None;
            ui.label(Message::SelectNodeInTree.text(lang));
            return;
        };
        if self.frame.as_ref().is_none_or(|draft| draft.node != node || draft.base != envelope) {
            self.error = None;
            self.frame = Some(FrameDraft::new(node, &envelope));
        }
        let Some(draft) = self.frame.as_mut() else { return };
        let mut edits: Vec<EditScope> = Vec::new();
        let mut cancelled = Vec::new();
        let mut refused: Option<String> = None;
        ui.label(RichText::new(Message::SectionDimensions.text(lang)).strong());
        for axis in FrameAxis::ALL {
            labeled_against(ui, axis.label().text(lang), |ui| {
                let outcome = Scrub::new(draft.axis(axis))
                    .speed(0.5)
                    .range(1.0..=max_side_mm())
                    .decimals(0)
                    .unit("mm")
                    .policy(CommitPolicy::OnRelease)
                    .edit(fresh)
                    .show(ui);
                if outcome.commit
                    && let Some(scope) = outcome.scope
                {
                    edits.push(scope);
                }
                if let Some(message) = outcome.error {
                    refused = Some(message.text(lang).to_owned());
                }
                cancelled.extend(outcome.cancelled);
            });
        }
        for scope in cancelled {
            session.cancel_edit(scope);
        }
        if let Some(message) = refused {
            self.error = Some(message);
        }
        if !edits.is_empty() {
            let sides = [draft.width, draft.depth, draft.height].map(scrub::millimetres);
            let mut lengths = [units::Length::ZERO; 3];
            let mut valid = true;
            for (index, side) in sides.into_iter().enumerate() {
                match side {
                    Some(length) => {
                        if let Some(slot) = lengths.get_mut(index) {
                            *slot = length;
                        }
                    }
                    None => valid = false,
                }
            }
            let built = if valid {
                Envelope::with_footprint(lengths[0], lengths[1], lengths[2], draft.base.footprint().clone())
                    .map_err(|error| error.to_string())
            } else {
                Err(Message::LengthErrorOutOfRange.text(lang).to_owned())
            };
            match built {
                Ok(envelope) => {
                    let params = json(&ProductEnvelopeSet { node, envelope });
                    let result = params.and_then(|params| {
                        let scope = edits.first().copied();
                        dispatch_in(scope, session, PRODUCT_ENVELOPE_SET_ID, &params)
                    });
                    match result {
                        Ok(_) => {
                            self.frame = None;
                            self.error = None;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(theme::danger(ui), error);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use testkit::{sample_catalog, sample_project};

    use super::*;

    /// The middle of the accessibility node labelled `label`, so a test can aim at a button.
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

    #[test]
    fn the_container_card_arms_and_disarms_the_next_creation() {
        // U115: the chip and the cross that cleared it left the status bar, so the card of the node
        // the arm acts on holds both halves — *Add child* arms it, and an armed container names
        // itself and offers the way back to the scene root (ADR 0056).
        for (armed, button, expected) in [
            (false, Message::TreeAddChild, ContainerAction::AddChild),
            (true, Message::CreateAtRoot, ContainerAction::ClearChild),
        ] {
            let ctx = egui::Context::default();
            crate::theme::install(&ctx);
            ctx.enable_accesskit();
            crate::set_language(&ctx, crate::Lang::En);
            let mut session = Session::with_directory(sample_project(), sample_catalog());
            let container = Id::new(3).expect("container id");
            let mut card = ContainerCard::default();
            let mut action = ContainerAction::None;
            let mut asked = None;
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 1200.0));
            // U143: the section starts folded, so the helper presses its header before the button
            // inside it can be aimed at.
            let mut output = crate::section::opening::card(&ctx, screen, |ui| {
                action = card.show(ui, &mut session, container, armed);
            });
            let at = node_center(&output, button.text(crate::Lang::En));
            assert!(at.is_some(), "the card draws `{}`", button.text(crate::Lang::En));
            let at = at.unwrap_or_default();
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut texts = Vec::new();
            for events in [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)], Vec::new()] {
                output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                    action = card.show(ui, &mut session, container, armed)
                });
                if action != ContainerAction::None {
                    asked = Some(action);
                }
                texts = Vec::new();
                collect_shape_text(&output.shapes, &mut texts);
                output.drop_without_applying_deltas();
            }
            if armed {
                let named = Message::AddingTo.with(crate::Lang::En, ["Drawer"]);
                assert!(texts.contains(&named), "the armed container names itself: {texts:?}");
            }
            assert_eq!(asked, Some(expected), "`{}` asks for its arm", button.text(crate::Lang::En));
        }
    }

    /// Every text the frame painted.
    fn collect_shape_text(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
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
        for clipped in shapes {
            walk(&clipped.shape, out);
        }
    }

    #[test]
    fn the_frame_card_shows_and_edits_its_envelope_without_container_controls() {
        let (project, product) = testkit::sample_product_project();
        let mut session = Session::with_directory(project, sample_catalog());
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        ctx.enable_accesskit();
        let mut card = ContainerCard::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 800.0));
        let output = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            card.show(ui, &mut session, product, false);
        });
        let mut texts = Vec::new();
        collect_shape_text(&output.shapes, &mut texts);
        for expected in ["Dimensions", "Width", "Depth", "Height", "600", "560", "720"] {
            assert!(texts.iter().any(|text| text == expected), "the frame card draws `{expected}`: {texts:?}");
        }
        for removed in ["Container", "Create inside", "Array", "Contact planes"] {
            assert!(texts.iter().all(|text| text != removed), "the frame card drops `{removed}`: {texts:?}");
        }
        let at = output
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|update| {
                update.nodes.iter().find_map(|(_, node)| {
                    if node.role() != egui::accesskit::Role::SpinButton {
                        return None;
                    }
                    if (node.numeric_value()? - 600.0).abs() > 1.0e-6 {
                        return None;
                    }
                    let bounds = node.bounds()?;
                    Some(egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
                })
            })
            .expect("the width field shows 600 mm");
        output.drop_without_applying_deltas();
        let press = |pressed, pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let revision = session.project().revision();
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![press(true, at)],
            vec![press(false, at)],
            vec![egui::Event::Text("900".to_owned())],
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            Vec::new(),
        ] {
            let drawn = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                card.show(ui, &mut session, product, false);
            });
            drawn.drop_without_applying_deltas();
        }
        let envelope = session.project().container(product).and_then(|container| container.envelope()).expect("frame");
        assert_eq!(envelope.components()[0].millimetres_f64(), 900.0, "the typed width lands in the envelope");
        assert_eq!(session.project().revision(), revision.checked_next().expect("one revision"));
        session.undo().expect("one undo restores the frame");
        let envelope = session.project().container(product).and_then(|container| container.envelope()).expect("frame");
        assert_eq!(envelope.components()[0].millimetres_f64(), 600.0, "the whole edit is one undo entry");
    }

    #[test]
    fn an_unmarked_container_shows_as_a_group() {
        let session = Session::with_directory(sample_project(), sample_catalog());
        let root = session.project().root().id();
        assert_eq!(container_summary(session.project(), root).expect("summary").0, ContainerKind::Group);
    }
}
