//! The milling section of the panel card.
//!
//! A milling is a cutter following the panel's outline: the tool's radius is the radius the outline
//! comes back with, which is why the record names a catalogue cutter and not a size. The section
//! edits the pass's depth and the offset its axis runs at, and picks the cutter from the park — the
//! directory's tool query is what tells the card which records are router bits at all.

use catalog::{Catalogue, ToolView};
use egui::{Button, RichText, Ui};
use model::Milling;
use text::Message;

use crate::panel_card::{millimetre_field_hinted, positive_length};
use crate::theme;

/// What the milling section wants after one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct MillingEdit {
    /// Replacement parameters when a field committed a change.
    pub(crate) params: Option<Milling>,
    /// Whether the cutter button asked to open the park's router-bit browser.
    pub(crate) open_cutter: bool,
}

/// Draws the milling body and reports edited parameters or an open-cutter request.
///
/// The cutter is a button that names the record the milling follows with and opens the shared
/// park browser narrowed to router bits (U260); a record whose cutter left the park keeps its id
/// as the button's text and says so, so the picker can replace it without the number disappearing
/// from the card (`docs/domain/technology.md` §4).
pub(crate) fn show(ui: &mut Ui, milling: &Milling, catalogue: &Catalogue) -> MillingEdit {
    let lang = crate::language(ui.ctx());
    let cutter = milling.cutter();
    let mut offset = milling.offset();
    let mut committed = false;
    let mut open_cutter = false;
    let radius = catalogue.tool(cutter).and_then(|tool| tool.radius());
    let selected = match catalogue.tool(cutter) {
        Some(tool) => cutter_label(&tool, lang),
        None => Message::CutterMissing.with(lang, [cutter.to_string()]),
    };
    ui.label(Message::FieldCutter.text(lang));
    let button = ui.add(
        Button::new(RichText::new(selected.clone()))
            .truncate()
            .min_size(egui::vec2(ui.available_width().max(120.0), crate::scrub::FIELD_HEIGHT)),
    );
    if button.on_hover_text(Message::ToolPickerTitle.text(lang)).clicked() {
        open_cutter = true;
    }
    ui.horizontal(|ui| {
        ui.label(Message::ToolOffset.text(lang));
        // The pass reaches the outline only while its axis stays within the cutter's own radius, so
        // that radius is where the field ends: a larger offset would cut the outer band free.
        let limit = radius.map_or(10_000.0, |radius| radius.millimetres_f64().max(0.1));
        let invalid = radius.is_some_and(|radius| offset > radius);
        let hint = match radius {
            Some(radius) => Message::MillingOffsetLimit.with(lang, [radius.millimetres_text()]),
            None => Message::MillingCutterRadiusUnknown.text(lang).to_owned(),
        };
        let (value, _) = millimetre_field_hinted(ui, offset, 0.0..=limit, invalid, Some(&hint));
        if let Some(value) = value.and_then(positive_length) {
            offset = value;
            committed = true;
        }
    });
    let hint = match radius {
        Some(radius) => Message::MillingOffsetLimit.with(lang, [radius.millimetres_text()]),
        None => Message::MillingCutterRadiusUnknown.text(lang).to_owned(),
    };
    let color = if radius.is_some() { theme::text_dim(ui) } else { theme::warn(ui) };
    ui.add(egui::Label::new(RichText::new(hint).color(color)).wrap());
    if let Some(radius) = radius
        && offset > radius
    {
        ui.add(
            egui::Label::new(
                RichText::new(Message::MillingOffsetTooLarge.with(lang, [radius.millimetres_text()]))
                    .color(theme::danger(ui)),
            )
            .wrap(),
        );
    }
    let params = committed.then(|| Milling::new(cutter, offset)).filter(|params| params != milling);
    MillingEdit { params, open_cutter }
}

/// A cutter's name with the diameter it cuts, or its name alone when the record states no size.
fn cutter_label(tool: &ToolView, lang: crate::Lang) -> String {
    match tool.diameter {
        Some(diameter) => Message::CutterWithSize.with(lang, [tool.name.clone(), diameter.to_string()]),
        None => tool.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use catalog::ToolClass;
    use model::ItemId;
    use units::Length;

    #[test]
    fn a_cutter_is_named_with_the_diameter_it_cuts() {
        let tool = ToolView {
            id: ItemId::new(1, 202).expect("an id"),
            name: "6 mm straight bit".to_owned(),
            class: ToolClass::Router,
            kerf: None,
            diameter: Some(Length::from_millimetres(6).expect("a diameter")),
            cutting_length: Some(Length::from_millimetres(18).expect("a cutting length")),
            point_angle: None,
        };
        assert_eq!(cutter_label(&tool, crate::Lang::En), "6 mm straight bit · ⌀6 mm");
        let sizeless = ToolView { diameter: None, ..tool };
        assert_eq!(cutter_label(&sizeless, crate::Lang::En), "6 mm straight bit", "no size, no diameter mark");
    }
}
