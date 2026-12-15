//! One label column for the inspector's number rows.
//!
//! A card draws its rows through [`labeled`], so every box starts on the same x whatever the word
//! in front of it: a column of scrubbing fields reads down one edge instead of stepping in and out
//! with the width of each label (the defect the owner reported as a ladder, U136). The width is the
//! one the product card already uses for its three sides, so the two numeric surfaces agree.
//!
//! A row is a label and whatever the caller adds beside it: the shared scrub field, a button, a
//! text box. The label never wraps — it is a word, not a sentence — and the row is one field high,
//! so a label and its box sit on the same line.
//!
//! Changes when: the inspector's label column width or the row height changes.

use egui::{Align, Label, Layout, TextStyle, TextWrapMode, Ui, WidgetText, vec2};

use crate::scrub::FIELD_HEIGHT;

/// The width of the label column every inspector row shares, in points.
///
/// The product card's own column, so the two numeric surfaces line up and a Russian label as long
/// as «Передний» keeps its air (U112).
pub(crate) const LABEL_WIDTH: f32 = 96.0;

/// Draws one row whose label stands at the left of the shared column.
///
/// The label is left aligned and vertically centred, and the control after it starts at the same x
/// on every row.
pub(crate) fn labeled<R>(ui: &mut Ui, label: impl Into<egui::WidgetText>, add: impl FnOnce(&mut Ui) -> R) -> R {
    labeled_hover(ui, label, None, add)
}

/// Draws one row whose label carries a hover word, such as a panel end's product name (U140).
pub(crate) fn labeled_hover<R>(
    ui: &mut Ui,
    label: impl Into<egui::WidgetText>,
    hover: Option<String>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        // The label takes the whole column even though its word is shorter: a reserved box is what
        // puts every control on one x, and the box is what the next row measures from.
        // The label's own box is as wide as its word, so the rest of the column is reserved by
        // hand: without it every control starts where its label ended, which is the ladder the
        // owner saw (U136, U145). The word itself stands on the column's left edge.
        let used = ui
            .allocate_ui_with_layout(vec2(LABEL_WIDTH, FIELD_HEIGHT), Layout::left_to_right(Align::Center), |ui| {
                let response = ui.add(Label::new(label).wrap_mode(TextWrapMode::Truncate).halign(Align::LEFT));
                if let Some(hover) = hover {
                    response.on_hover_text(hover);
                }
            })
            .response
            .rect
            .width();
        if used < LABEL_WIDTH {
            ui.add_space(LABEL_WIDTH - used);
        }
        add(ui)
    })
    .inner
}

/// Draws one row whose label stands against its field instead of at the column's edge.
///
/// An axis letter names the box beside it and nothing else, so a word stranded at the far side of a
/// 96 pt column reads as a heading rather than as the field's name: here the column is still
/// reserved, so the fields keep one x, and the word sits at the column's right edge, one row's
/// spacing from the box it names (U149).
pub(crate) fn labeled_against<R>(ui: &mut Ui, label: impl Into<WidgetText>, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        // A right-aligned label knows where it ends and not where it starts, so the word is laid out
        // first and the rest of the column is reserved in front of it.
        let galley = label.into().into_galley(ui, Some(TextWrapMode::Truncate), LABEL_WIDTH, TextStyle::Body);
        let used = galley.size().x;
        if used < LABEL_WIDTH {
            ui.add_space(LABEL_WIDTH - used);
        }
        ui.add(Label::new(galley));
        add(ui)
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_rows_start_their_controls_on_one_x() {
        let mut starts = Vec::new();
        egui::__run_test_ui(|ui| {
            for word in ["X", "Length", "A much longer label"] {
                let response =
                    labeled(ui, word, |ui| ui.add(egui::Button::new("field").min_size(vec2(40.0, FIELD_HEIGHT))));
                starts.push(response.rect.left());
            }
        });
        let first = starts.first().copied().expect("a row");
        for start in &starts {
            assert!((start - first).abs() < f32::EPSILON, "the controls share one column: {starts:?}");
        }
    }

    #[test]
    fn a_row_is_one_field_high() {
        let mut height = 0.0;
        egui::__run_test_ui(|ui| {
            height = labeled(ui, "X", |ui| {
                ui.allocate_exact_size(vec2(40.0, FIELD_HEIGHT), egui::Sense::hover()).0.height()
            });
        });
        assert!((height - FIELD_HEIGHT).abs() < f32::EPSILON, "a row is one field high: {height}");
    }

    /// Every text one draw writes, with the rect it occupies.
    fn texts_and_boxes(
        context: &egui::Context,
        draw: impl FnMut(&mut Ui),
    ) -> (Vec<(String, egui::Rect)>, Vec<egui::Rect>) {
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(300.0, 200.0))),
                ..Default::default()
            },
            draw,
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
    fn an_axis_label_stands_against_its_field() {
        // U149: the letter ends one row's spacing before its box, and the box still starts where
        // every other row's control starts.
        let context = egui::Context::default();
        crate::theme::install(&context);
        let mut spacing = 0.0;
        let mut starts = Vec::new();
        let (texts, _) = texts_and_boxes(&context, |ui| {
            spacing = ui.spacing().item_spacing.x;
            let against =
                labeled_against(ui, "X", |ui| ui.add(egui::Button::new("field").min_size(vec2(40.0, FIELD_HEIGHT))));
            let beside =
                labeled(ui, "Length", |ui| ui.add(egui::Button::new("field").min_size(vec2(40.0, FIELD_HEIGHT))));
            starts.push(against.rect.left());
            starts.push(beside.rect.left());
        });
        assert!((starts[0] - starts[1]).abs() < f32::EPSILON, "both rows share the column: {starts:?}");
        let label = texts.iter().find(|(text, _)| text == "X").map(|(_, rect)| *rect).expect("the letter is drawn");
        let gap = starts[0] - label.right();
        assert!(
            (gap - spacing).abs() < 0.5,
            "the letter ends one row's spacing before its box: {gap} against {spacing}"
        );
    }
}
