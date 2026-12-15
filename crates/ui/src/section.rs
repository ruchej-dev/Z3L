//! Collapsible property sections shared by the inspector cards.
//!
//! A section groups related properties by meaning, like the Transform panel in Blender: the header
//! names the group, and the properties inside can be folded away when the user does not need them.
//! Whether a section is open is view state stored in egui memory; it is never written to the
//! document. The key is explicit so two cards that happen to use the same title do not share a fold
//! state by accident.

use egui::collapsing_header::CollapsingState;
use egui::{CollapsingHeader, RichText, Ui};

/// Draws a collapsible section and runs `body` only while it is open.
///
/// `key` is the stable identity of the fold state, `title` is what the user reads. A closed section
/// does not run its body, so a hidden property cannot dispatch an edit.
pub(crate) fn section<R>(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    title: impl Into<RichText>,
    default_open: bool,
    body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    CollapsingHeader::new(title.into().strong()).id_salt(key).default_open(default_open).show(ui, body).body_returned
}

/// Draws one collapsible section with a control in its header row, beside the title (U147).
///
/// The title stays a disclosure header in the accessibility tree, so a screen reader and a test
/// open it the same way as the plain sections; `action` draws the header's own button before the
/// body runs. It is the one place a section's header carries a control of its own.
pub(crate) fn section_action<R>(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    title: impl Into<RichText>,
    default_open: bool,
    action: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let title = title.into();
    let label_text = title.text().to_owned();
    let id = ui.make_persistent_id(key);
    let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, default_open);
    let open = state.is_open();
    let header = ui.horizontal(|ui| {
        let toggle = state.show_toggle_button(ui, egui::collapsing_header::paint_default_icon);
        let label = ui.add(egui::Label::new(title.strong()).sense(egui::Sense::click()));
        label.widget_info(|| {
            egui::WidgetInfo::labeled(egui::accesskit::Role::DisclosureTriangle, ui.is_enabled(), label_text.clone())
        });
        ui.ctx().accesskit_node_builder(label.id, |node| node.set_expanded(open));
        if label.clicked() {
            state.toggle(ui);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| action(ui));
        toggle
    });
    state.store(ui.ctx());
    state.show_body_indented(&header.response, ui, body).map(|inner| inner.inner)
}

/// Test support: a section starts folded (U143), so a test that reads a body presses its disclosure
/// header the way a person does instead of reaching into egui's memory.
#[cfg(test)]
pub(crate) mod opening {
    use egui::accesskit::Role;
    use egui::{Context, Event, FullOutput, Modifiers, PointerButton, RawInput, Rect, Ui};

    /// How many headers one card may offer before the helper calls the drawing a runaway.
    const MAX_HEADERS: usize = 32;

    /// Draws `draw` in frames until every disclosure header it draws is open, and answers the last
    /// frame.
    ///
    /// Fold state lives in the context's memory, so the caller keeps one [`Context`] across these
    /// frames and the reads that follow. A header that stays folded after its press is a failure
    /// that names it, rather than a test that silently reads an empty card.
    pub(crate) fn card(ctx: &Context, screen: Rect, mut draw: impl FnMut(&mut Ui)) -> FullOutput {
        ctx.enable_accesskit();
        // A test reads the body, it does not watch the fold animate.
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut output = frame(ctx, screen, Vec::new(), &mut draw);
        for _ in 0..MAX_HEADERS {
            let Some((at, title)) = folded_header(&output) else {
                return frame(ctx, screen, Vec::new(), &mut draw);
            };
            for events in [vec![Event::PointerMoved(at)], vec![press(at, true)], vec![press(at, false)]] {
                let _ = frame(ctx, screen, events, &mut draw);
            }
            // The press lands on the release, so the body is drawn by the frame after it.
            output = frame(ctx, screen, Vec::new(), &mut draw);
            if folded_header(&output).is_some_and(|(_, still)| still == title) {
                panic!("the disclosure header {title:?} did not open when it was pressed");
            }
        }
        panic!("the card drew more than {MAX_HEADERS} disclosure headers");
    }

    /// One frame of the card with `events`, drawn inside `screen`.
    fn frame(ctx: &Context, screen: Rect, events: Vec<Event>, draw: &mut impl FnMut(&mut Ui)) -> FullOutput {
        let mut output =
            ctx.run_ui(RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| draw(ui));
        output.textures_delta.clear();
        output
    }

    /// The centre and the title of the first disclosure header that is still folded.
    fn folded_header(output: &FullOutput) -> Option<(egui::Pos2, String)> {
        let update = output.platform_output.accesskit_update.as_ref()?;
        update.nodes.iter().find_map(|(_, node)| {
            if node.role() != Role::DisclosureTriangle || node.is_expanded() != Some(false) {
                return None;
            }
            let bounds = node.bounds()?;
            let centre = egui::pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32);
            Some((centre, node.label().unwrap_or_default().to_owned()))
        })
    }

    fn press(at: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_section_runs_its_body_and_returns_its_value() {
        egui::__run_test_ui(|ui| {
            let mut ran = false;
            let returned = section(ui, "test.open", "Section", true, |_| {
                ran = true;
                7
            });
            assert!(ran, "an open section must draw its body");
            assert_eq!(returned, Some(7));
        });
    }

    #[test]
    fn a_closed_section_does_not_run_its_body() {
        egui::__run_test_ui(|ui| {
            let mut ran = false;
            let returned = section(ui, "test.closed", "Section", false, |_| {
                ran = true;
                7
            });
            assert!(!ran, "a closed section must not draw its body");
            assert_eq!(returned, None);
        });
    }

    #[test]
    fn a_press_on_the_header_opens_the_section() {
        // U143: every section starts folded, so the tests that read a body open it the way a person
        // does. The helper presses the disclosure header itself and draws until the body runs.
        let ctx = egui::Context::default();
        let mut ran = 0;
        let output = opening::card(&ctx, egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 400.0)), |ui| {
            section(ui, "test.pressed", "Pressed", false, |ui| {
                ran += 1;
                ui.label("the body");
            });
        });
        let mut texts = Vec::new();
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
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts);
        }
        assert!(ran > 0, "the press opened the section");
        assert!(texts.iter().any(|text| text == "the body"), "and its body is drawn: {texts:?}");
        assert!(texts.iter().any(|text| text == "Pressed"), "with its header above it: {texts:?}");
    }
}
