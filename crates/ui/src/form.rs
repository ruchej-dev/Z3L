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

use egui::{Align, Label, Layout, TextWrapMode, Ui, vec2};

use crate::scrub::FIELD_HEIGHT;

/// The width of the label column every inspector row shares, in points.
///
/// The product card's own column, so the two numeric surfaces line up and a Russian label as long
/// as «Передний» keeps its air (U112).
pub(crate) const LABEL_WIDTH: f32 = 96.0;

/// Draws one row: the label in the shared column and `add` beside it.
///
/// The label is left aligned and vertically centred, and the control after it starts at the same x
/// on every row.
pub(crate) fn labeled<R>(ui: &mut Ui, label: impl Into<egui::WidgetText>, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        // The label takes the whole column even though its word is shorter: a reserved box is what
        // puts every control on one x, and the box is what the next row measures from.
        // The label's own box is as wide as its word, so the rest of the column is reserved by
        // hand: without it every control starts where its label ended, which is the ladder the
        // owner saw (U136, U145). The word itself stands on the column's left edge.
        let used = ui
            .allocate_ui_with_layout(vec2(LABEL_WIDTH, FIELD_HEIGHT), Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(label).wrap_mode(TextWrapMode::Truncate).halign(Align::LEFT));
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
}
