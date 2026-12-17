//! The card over the scene that edits one operation's parameters (U146).
//!
//! The inspector's rule is short information plus a button that opens the numbers a person edits
//! (ADR 0292): a card that grew its own combo and two fields pushed the whole inspector sideways, and
//! every parametric treatment that follows would push it further. So one host draws the surface — the
//! title, the close, the confirm, and the Escape that cancels — and the operation's own module draws
//! the rows inside it.
//!
//! The card is floating chrome, not a dialog: an [`Area`] on `Order::Middle` over the scene, anchored
//! to the control that opened it, so a press inside it never becomes a pick or a camera gesture. Its
//! rectangle is the shell's to read every frame and hand to `Chrome::covers` (ADR 0080). It is not a
//! modal: the model stays visible behind it, which is what a person compares the number against.
//!
//! It writes nothing itself. The body draws the operation's draft, the host reports the button, and
//! the operation's module dispatches exactly one command — one undo entry — when it is confirmed.
//! Escape, the close and *Cancel* all leave the document as it was.
//!
//! Changes when: a second surface asks for a parameter card that is not an operation, or the confirm
//! grows a state the caller needs (a busy command, an inline error).

use egui::{Align2, Context, Key, Margin, Modifiers, Order, Rect, RichText, Stroke};
use text::Message;

use crate::theme;

/// The gap between the card and the control that opened it, in points.
const GAP: f32 = 8.0;

/// The card's width in points.
///
/// Fixed, so the card standing beside the inspector reads as one column and the fields inside it do
/// not move when a label changes length.
const WIDTH: f32 = 248.0;

/// What the card asked for on the frame it was drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing was pressed.
    #[default]
    None,
    /// The confirm button was pressed: the caller writes its one command.
    Confirmed,
    /// Escape, the close or *Cancel*: the caller writes nothing.
    Cancelled,
}

/// The open parameter card of one operation, and where it stands.
///
/// The operation owns its draft and its command; this owns only the surface: whether it is up, where
/// it was anchored when it opened, and the rectangle it covered on the last frame it drew.
#[derive(Debug, Default)]
pub(crate) struct OperationCard {
    /// Where the card's top-right corner stands, or `None` while it is closed.
    ///
    /// Taken once, when the card opens: scrolling the inspector behind it moves the control, and a
    /// card that followed would travel under the hand reading it.
    at: Option<egui::Pos2>,
    /// The rectangle the card covered on the last frame it was up.
    rect: Option<Rect>,
}

impl OperationCard {
    /// Opens the card beside `anchor`, the control that asked for it.
    ///
    /// The card grows to the left of the anchor, so a control in the right-hand inspector opens it
    /// over the scene rather than over the fields it belongs to.
    pub(crate) fn open_at(&mut self, anchor: Rect) {
        self.at = Some(egui::pos2(anchor.left() - GAP, anchor.top()));
        self.rect = None;
    }

    /// Whether the card is up.
    pub(crate) const fn is_open(&self) -> bool {
        self.at.is_some()
    }

    /// The rectangle the card covered on the last frame it drew, for `Chrome::covers`.
    pub(crate) const fn rect(&self) -> Option<Rect> {
        self.rect
    }

    /// Closes the card without asking the caller anything.
    pub(crate) fn close(&mut self) {
        self.at = None;
        self.rect = None;
    }

    /// Draws the card and answers what its confirm, its close or Escape asked.
    ///
    /// `body` draws the operation's own rows. The host owns the title row, the two buttons and the
    /// key, so every operation that asks for a parameter card cancels the same way (ADR 0292).
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        viewport: Rect,
        title: impl Into<String>,
        body: impl FnOnce(&mut egui::Ui),
    ) -> Outcome {
        let Some(at) = self.at else {
            self.rect = None;
            return Outcome::None;
        };
        // A layer created in a pass is painted by the next one, so a card that just opened asks for
        // the frame that shows it instead of waiting for the pointer to move.
        if self.rect.is_none() {
            ctx.request_repaint();
        }
        let lang = crate::language(ctx);
        // Escape answers before anything inside the card does: a field keeps the key while its text
        // is being typed, and the card is what the press closes when it is not.
        let escaped =
            !ctx.text_edit_focused() && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        let entered = !ctx.text_edit_focused() && ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        let title = title.into();
        let mut pressed = Outcome::None;
        let drawn = egui::Area::new(egui::Id::unique("operation_card"))
            .order(Order::Middle)
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(at)
            .constrain_to(viewport)
            .show(ctx, |ui| {
                let frame = egui::Frame::new()
                    // The card carries fields, so it is opaque like a window and not a wash over the
                    // model: a number read through the scene is a number misread.
                    .fill(theme::surface(ui))
                    .stroke(Stroke::new(1.0, theme::line(ui)))
                    .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                    .inner_margin(Margin::same(theme::STEP as i8 * 2));
                frame.show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(title).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::icons::icon_button(ui, crate::icons::actions::DISMISS, Message::Close.text(lang))
                                .clicked()
                            {
                                pressed = Outcome::Cancelled;
                            }
                        });
                    });
                    ui.separator();
                    ui.add_space(theme::STEP);
                    body(ui);
                    ui.add_space(theme::STEP);
                    ui.separator();
                    ui.horizontal(|ui| {
                        // Right to left, so the confirm stands where a hand expects the last press of
                        // a form and the way out stands beside it.
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(Message::Apply.text(lang)).clicked() {
                                pressed = Outcome::Confirmed;
                            }
                            if ui.button(Message::Cancel.text(lang)).clicked() {
                                pressed = Outcome::Cancelled;
                            }
                        });
                    });
                });
            });
        self.rect = Some(drawn.response.rect);
        if escaped {
            self.close();
            return Outcome::Cancelled;
        }
        if pressed == Outcome::Cancelled {
            self.close();
            return Outcome::Cancelled;
        }
        if entered && pressed == Outcome::None {
            pressed = Outcome::Confirmed;
        }
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text a frame painted.
    fn drawn(output: &egui::FullOutput) -> Vec<String> {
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

    fn screen() -> egui::Rect {
        egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))
    }

    /// The middle of the accessibility node labelled `label`.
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

    fn press(at: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// Runs one frame of an open card and returns what it painted and what it asked for.
    fn frame(
        ctx: &egui::Context,
        card: &mut OperationCard,
        events: Vec<egui::Event>,
        rows: &mut u32,
    ) -> (egui::FullOutput, Outcome) {
        let mut outcome = Outcome::None;
        let mut output =
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen()), events, ..Default::default() }, |_ui| {
                outcome = card.show(ctx, screen(), "Operation", |ui| {
                    *rows += 1;
                    ui.label("the operation's own row");
                });
            });
        output.textures_delta.clear();
        (output, outcome)
    }

    #[test]
    fn probe_surface() {
        let ctx = egui::Context::default();
        crate::theme::install(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            println!(
                "window_fill={:?} panel_fill={:?} floating={:?}",
                ui.visuals().window_fill,
                ui.visuals().panel_fill,
                theme::floating(ui)
            );
        })
        .drop_without_applying_deltas();
    }

    #[test]
    fn a_closed_card_draws_nothing_and_asks_nothing() {
        let ctx = egui::Context::default();
        let mut card = OperationCard::default();
        let mut rows = 0;
        let (output, outcome) = frame(&ctx, &mut card, Vec::new(), &mut rows);
        assert_eq!(outcome, Outcome::None);
        assert_eq!(rows, 0, "a closed card runs no body");
        assert!(drawn(&output).is_empty(), "and paints nothing: {:?}", drawn(&output));
        assert_eq!(card.rect(), None);
    }

    #[test]
    fn the_card_draws_its_body_and_its_two_buttons_beside_the_anchor() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let mut card = OperationCard::default();
        card.open_at(egui::Rect::from_min_size(egui::pos2(700.0, 100.0), egui::vec2(90.0, 20.0)));
        let mut rows = 0;
        let (_, outcome) = frame(&ctx, &mut card, Vec::new(), &mut rows);
        assert_eq!(outcome, Outcome::None);
        // The layer a new area lives on is painted by the pass after the one that made it.
        let (output, _) = frame(&ctx, &mut card, Vec::new(), &mut rows);
        assert!(rows > 0, "the open card draws the operation's rows");
        let texts = drawn(&output);
        for word in ["Operation", "Apply", "Cancel", "the operation's own row"] {
            assert!(texts.iter().any(|text| text == word), "the card draws {word:?}: {texts:?}");
        }
        let rect = card.rect().expect("the card took a rectangle");
        assert!(rect.right() < 700.0, "the card grows to the left of its anchor: {rect:?}");
        assert!(rect.top() >= 100.0 - 0.5, "and stands at the control's own line: {rect:?}");
        assert!(screen().contains_rect(rect), "and stays on screen: {rect:?}");
    }

    #[test]
    fn the_confirm_answers_and_the_cancel_closes_without_one() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        for (button, outcome, stays_open) in
            [(Message::Apply, Outcome::Confirmed, true), (Message::Cancel, Outcome::Cancelled, false)]
        {
            let mut card = OperationCard::default();
            card.open_at(egui::Rect::from_min_size(egui::pos2(700.0, 100.0), egui::vec2(90.0, 20.0)));
            let mut rows = 0;
            frame(&ctx, &mut card, Vec::new(), &mut rows);
            let (output, asked) = frame(&ctx, &mut card, Vec::new(), &mut rows);
            assert_eq!(asked, Outcome::None);
            let at = node_center(&output, button.text(crate::Lang::En)).expect("the card publishes its buttons");
            frame(&ctx, &mut card, vec![egui::Event::PointerMoved(at)], &mut rows);
            frame(&ctx, &mut card, vec![press(at, true)], &mut rows);
            let (_, asked) = frame(&ctx, &mut card, vec![press(at, false)], &mut rows);
            assert_eq!(asked, outcome, "`{}` asks for its answer", button.text(crate::Lang::En));
            assert_eq!(card.is_open(), stays_open, "`{}` and the card's state", button.text(crate::Lang::En));
        }
    }

    #[test]
    fn escape_closes_the_card_and_says_so() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let mut card = OperationCard::default();
        card.open_at(egui::Rect::from_min_size(egui::pos2(700.0, 100.0), egui::vec2(90.0, 20.0)));
        let mut rows = 0;
        frame(&ctx, &mut card, Vec::new(), &mut rows);
        frame(&ctx, &mut card, Vec::new(), &mut rows);
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let (_, asked) = frame(&ctx, &mut card, vec![escape], &mut rows);
        assert_eq!(asked, Outcome::Cancelled, "Escape is the card's own answer");
        assert!(!card.is_open(), "and the card is down");
        assert_eq!(card.rect(), None, "with no rectangle left for the chrome to cover");
    }

    #[test]
    fn the_close_at_the_top_is_the_way_out() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        crate::set_language(&ctx, crate::Lang::En);
        let mut card = OperationCard::default();
        card.open_at(egui::Rect::from_min_size(egui::pos2(700.0, 100.0), egui::vec2(90.0, 20.0)));
        let mut rows = 0;
        frame(&ctx, &mut card, Vec::new(), &mut rows);
        let (output, _) = frame(&ctx, &mut card, Vec::new(), &mut rows);
        let at = node_center(&output, Message::Close.text(crate::Lang::En)).expect("the card publishes its close");
        frame(&ctx, &mut card, vec![egui::Event::PointerMoved(at)], &mut rows);
        frame(&ctx, &mut card, vec![press(at, true)], &mut rows);
        let (_, asked) = frame(&ctx, &mut card, vec![press(at, false)], &mut rows);
        assert_eq!(asked, Outcome::Cancelled, "the close asks for nothing");
        assert!(!card.is_open(), "and takes the card down");
    }
}
