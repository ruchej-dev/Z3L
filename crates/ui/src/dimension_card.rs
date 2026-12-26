//! The selected dimension's inspector card: placement, value, style and removal in one place.
//!
//! Every control edits the document through `dimension.set` or `dimension.remove` in one undo
//! entry. A scrubbed number previews with the shared numeric field and commits into that field's
//! own edit scope, so dragging one number is one step; choices and the reference switch dispatch
//! one command each.

use egui::{RichText, Ui};
use engine::{DIMENSION_REMOVE_ID, DIMENSION_SET_ID, DimensionRemove, DimensionSet, EditScope, Session};
use model::{
    Dimension, DimensionKind, DimensionMeasurement, DimensionPlacement, DimensionStyle, DimensionTerminators,
    DimensionUnit, LinearOrientation, MAX_DIMENSION_PRECISION,
};
use text::{Lang, Message};
use units::Length;

use crate::command::{dispatch, dispatch_in, json};
use crate::form::labeled;
use crate::scrub::{self, CommitPolicy, Scrub};
use crate::section::section;
use crate::theme;

/// The persistent refusal line of the dimension card.
#[derive(Debug, Default)]
pub(crate) struct DimensionCard {
    error: Option<String>,
}

/// One scrubbed number of the card.
#[derive(Clone, Copy)]
enum Number {
    Offset,
    TextOffset,
    LeaderAngle,
    TextHeight,
    Precision,
    OverrideLength(usize),
    OverrideAngle,
}

/// One numeric row of the card: its label, value target, range and unit.
struct NumberSpec {
    label: String,
    number: Number,
    range: std::ops::RangeInclusive<f64>,
    unit: &'static str,
    parse: scrub::Parse,
    decimals: usize,
}

/// The editable state copied from one dimension record for the controls.
struct Edit<'a> {
    session: &'a mut Session,
    record: Dimension,
    kind: DimensionKind,
    style: DimensionStyle,
    placement: DimensionPlacement,
    value_override: Option<DimensionMeasurement>,
}

impl<'a> Edit<'a> {
    fn dimension_set(&self) -> Result<DimensionSet, String> {
        Ok(DimensionSet {
            dimension: self.record.id(),
            kind: self.kind,
            anchors: self.record.anchors().to_vec(),
            style: self.style.clone(),
            placement: self.placement.clone(),
            value_override: self.value_override.clone(),
        })
    }

    fn write_now(&mut self) -> Result<(), String> {
        let params = json(&self.dimension_set()?)?;
        dispatch(self.session, DIMENSION_SET_ID, &params).map(|_| ())
    }

    fn write_scope(&mut self, scope: EditScope) -> Result<(), String> {
        let params = json(&self.dimension_set()?)?;
        dispatch_in(Some(scope), self.session, DIMENSION_SET_ID, &params).map(|_| ())
    }

    fn number(&self, number: Number) -> f64 {
        match number {
            Number::Offset => self.placement.offset.millimetres_f64(),
            Number::TextOffset => self.placement.text_offset.millimetres_f64(),
            Number::LeaderAngle => self.placement.leader_angle.degrees_f64(),
            Number::TextHeight => self.style.text_height.millimetres_f64(),
            Number::Precision => f64::from(self.style.precision),
            Number::OverrideLength(index) => match &self.value_override {
                Some(DimensionMeasurement::Length { values }) => {
                    values.get(index).map_or(0.0, |value| value.millimetres_f64())
                }
                _ => 0.0,
            },
            Number::OverrideAngle => match &self.value_override {
                Some(DimensionMeasurement::Degrees { value }) => value.degrees_f64(),
                _ => 0.0,
            },
        }
    }

    fn set_number(&mut self, number: Number, value: f64) -> Result<(), String> {
        match number {
            Number::Offset => {
                self.placement.offset =
                    Length::from_millimetres_f64(value).ok_or_else(|| "offset out of range".to_owned())?;
            }
            Number::TextOffset => {
                self.placement.text_offset =
                    Length::from_millimetres_f64(value).ok_or_else(|| "text position out of range".to_owned())?;
            }
            Number::LeaderAngle => {
                self.placement.leader_angle = units::Degrees::from_millidegrees((value * 1_000.0).round() as i64);
            }
            Number::TextHeight => {
                self.style.text_height =
                    Length::from_millimetres_f64(value).ok_or_else(|| "text height out of range".to_owned())?;
            }
            Number::Precision => {
                self.style.precision = value.clamp(0.0, f64::from(MAX_DIMENSION_PRECISION)).round() as u8;
            }
            Number::OverrideLength(index) => {
                let length = Length::from_millimetres_f64(value).ok_or_else(|| "value out of range".to_owned())?;
                if let Some(DimensionMeasurement::Length { values }) = self.value_override.as_mut()
                    && let Some(slot) = values.get_mut(index)
                {
                    *slot = length;
                }
            }
            Number::OverrideAngle => {
                if let Some(DimensionMeasurement::Degrees { value: angle }) = self.value_override.as_mut() {
                    *angle = units::Degrees::from_millidegrees((value * 1_000.0).round() as i64);
                }
            }
        }
        Ok(())
    }

    fn number_control(&mut self, ui: &mut Ui, lang: Lang, spec: NumberSpec) -> Option<String> {
        let mut value = self.number(spec.number);
        let before = value;
        let mut error = None;
        labeled(ui, spec.label, |ui| {
            let outcome = Scrub::new(&mut value)
                .speed(0.5)
                .range(spec.range)
                .decimals(spec.decimals)
                .unit(spec.unit)
                .parse(spec.parse)
                .policy(CommitPolicy::OnRelease)
                .edit(self.session.edit_scope())
                .show(ui);
            if outcome.commit
                && (value - before).abs() > f64::EPSILON
                && let Some(scope) = outcome.scope
                && let Err(message) = self.set_number(spec.number, value).and_then(|()| self.write_scope(scope))
            {
                error = Some(message);
            }
            if let Some(message) = outcome.error {
                error = Some(message.text(lang).to_owned());
            }
            if let Some(scope) = outcome.cancelled {
                self.session.cancel_edit(scope);
            }
        });
        error
    }
}

impl DimensionCard {
    /// Draws the card of `dimension` and dispatches its edits. Returns whether the record was removed.
    pub(crate) fn show(&mut self, ui: &mut Ui, session: &mut Session, dimension: model::Id) -> bool {
        let lang = crate::language(ui.ctx());
        let Some(record) = session.project().dimension(dimension).cloned() else {
            self.error = None;
            return false;
        };
        self.error = None;
        let mut removed = false;
        let title = format!("{} #{}", Message::DimensionCard.text(lang), dimension.get());
        section(ui, "dimension.card", title, true, |ui| {
            if let Err(error) = session.project().measure_dimension(&record) {
                ui.colored_label(theme::danger(ui), Message::DimensionStale.with(lang, [error.to_string()]));
            }
            let value_text = match session.project().dimension_value(&record) {
                Ok(measurement) => describe_measurement(&measurement, record.style(), record.kind()),
                Err(error) => error.to_string(),
            };
            ui.horizontal(|ui| {
                ui.label(Message::DimensionMeasured.text(lang));
                ui.label(RichText::new(value_text).strong());
            });
            ui.add_space(theme::STEP * 0.5);

            let mut edit = Edit {
                session,
                kind: record.kind(),
                style: record.style().clone(),
                placement: record.placement().clone(),
                value_override: record.value_override().cloned(),
                record,
            };
            let mut immediate = false;

            ui.label(RichText::new(Message::DimensionPlacement.text(lang)).strong());
            if let Some(error) = edit.number_control(
                ui,
                lang,
                NumberSpec {
                    label: Message::DimensionLineOffset.text(lang).to_owned(),
                    number: Number::Offset,
                    range: -1_000_000.0..=1_000_000.0,
                    unit: "mm",
                    parse: scrub::parse_millimetres,
                    decimals: 3,
                },
            ) {
                self.error = Some(error);
            }
            if matches!(edit.kind, DimensionKind::Linear { .. })
                && let Some(error) = edit.number_control(
                    ui,
                    lang,
                    NumberSpec {
                        label: Message::DimensionTextOffset.text(lang).to_owned(),
                        number: Number::TextOffset,
                        range: -1_000_000.0..=1_000_000.0,
                        unit: "mm",
                        parse: scrub::parse_millimetres,
                        decimals: 3,
                    },
                )
            {
                self.error = Some(error);
            }
            if matches!(edit.kind, DimensionKind::Radius | DimensionKind::Diameter)
                && let Some(error) = edit.number_control(
                    ui,
                    lang,
                    NumberSpec {
                        label: Message::DimensionLeaderAngle.text(lang).to_owned(),
                        number: Number::LeaderAngle,
                        range: -360_000.0..=360_000.0,
                        unit: "°",
                        parse: scrub::parse_degrees,
                        decimals: 3,
                    },
                )
            {
                self.error = Some(error);
            }
            if matches!(edit.kind, DimensionKind::Linear { .. } | DimensionKind::Ordinate { .. }) {
                let current = match edit.kind {
                    DimensionKind::Linear { orientation, .. } => orientation,
                    DimensionKind::Ordinate { orientation } => orientation,
                    _ => LinearOrientation::Horizontal,
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(Message::DimensionOrientation.text(lang));
                    for (orientation, label) in [
                        (LinearOrientation::Horizontal, Message::DimensionHorizontal),
                        (LinearOrientation::Vertical, Message::DimensionVertical),
                        (LinearOrientation::Aligned, Message::DimensionAligned),
                    ] {
                        if ui.selectable_label(current == orientation, label.text(lang)).clicked()
                            && current != orientation
                        {
                            edit.kind = match edit.kind {
                                DimensionKind::Linear { arrangement, .. } => {
                                    DimensionKind::Linear { orientation, arrangement }
                                }
                                DimensionKind::Ordinate { .. } => DimensionKind::Ordinate { orientation },
                                other => other,
                            };
                            immediate = true;
                        }
                    }
                });
            }

            ui.label(RichText::new(Message::DimensionStyle.text(lang)).strong());
            if let Some(error) = edit.number_control(
                ui,
                lang,
                NumberSpec {
                    label: Message::DimensionTextHeight.text(lang).to_owned(),
                    number: Number::TextHeight,
                    range: 0.001..=1_000_000.0,
                    unit: "mm",
                    parse: scrub::parse_millimetres,
                    decimals: 3,
                },
            ) {
                self.error = Some(error);
            }
            if let Some(error) = edit.number_control(
                ui,
                lang,
                NumberSpec {
                    label: Message::DimensionPrecision.text(lang).to_owned(),
                    number: Number::Precision,
                    range: 0.0..=f64::from(MAX_DIMENSION_PRECISION),
                    unit: "",
                    parse: scrub::parse_millimetres,
                    decimals: 0,
                },
            ) {
                self.error = Some(error);
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(Message::DimensionUnit.text(lang));
                for (unit, label) in [
                    (DimensionUnit::Millimetres, Message::DimensionUnitMillimetres),
                    (DimensionUnit::Centimetres, Message::DimensionUnitCentimetres),
                ] {
                    if ui.selectable_label(edit.style.unit == unit, label.text(lang)).clicked()
                        && edit.style.unit != unit
                    {
                        edit.style.unit = unit;
                        immediate = true;
                    }
                }
            });
            if ui.checkbox(&mut edit.style.reference, Message::DimensionReference.text(lang)).changed() {
                immediate = true;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(Message::DimensionTerminators.text(lang));
                for (terminators, label) in [
                    (DimensionTerminators::Arrows, Message::DimensionArrows),
                    (DimensionTerminators::Ticks, Message::DimensionTicks),
                ] {
                    if ui.selectable_label(edit.style.terminators == terminators, label.text(lang)).clicked()
                        && edit.style.terminators != terminators
                    {
                        edit.style.terminators = terminators;
                        immediate = true;
                    }
                }
            });

            ui.label(RichText::new(Message::DimensionOverride.text(lang)).strong());
            let mut overridden = edit.value_override.is_some();
            if ui.checkbox(&mut overridden, Message::DimensionOverride.text(lang)).changed() {
                if overridden {
                    edit.value_override = Some(
                        edit.session
                            .project()
                            .measure_dimension(&edit.record)
                            .unwrap_or_else(|_| default_measurement(edit.kind)),
                    );
                } else {
                    edit.value_override = None;
                }
                immediate = true;
            }
            match &edit.value_override {
                Some(DimensionMeasurement::Length { values }) => {
                    let count = values.len();
                    for index in 0..count {
                        let label = if index == 0 {
                            Message::DimensionValue.text(lang).to_owned()
                        } else {
                            format!("{} {}", Message::DimensionValue.text(lang), index + 1)
                        };
                        if let Some(error) = edit.number_control(
                            ui,
                            lang,
                            NumberSpec {
                                label,
                                number: Number::OverrideLength(index),
                                range: -1_000_000.0..=1_000_000.0,
                                unit: "mm",
                                parse: scrub::parse_millimetres,
                                decimals: 3,
                            },
                        ) {
                            self.error = Some(error);
                        }
                    }
                }
                Some(DimensionMeasurement::Degrees { .. }) => {
                    if let Some(error) = edit.number_control(
                        ui,
                        lang,
                        NumberSpec {
                            label: Message::DimensionValue.text(lang).to_owned(),
                            number: Number::OverrideAngle,
                            range: -360_000.0..=360_000.0,
                            unit: "°",
                            parse: scrub::parse_degrees,
                            decimals: 3,
                        },
                    ) {
                        self.error = Some(error);
                    }
                }
                None => {}
            }
            if immediate && let Err(error) = edit.write_now() {
                self.error = Some(error);
            }
            if let Some(error) = &self.error {
                ui.colored_label(theme::danger(ui), error);
            }
            let remove_label = Message::DimensionRemove.text(lang);
            if ui.button(remove_label).clicked() {
                let params = match json(&DimensionRemove { dimension }) {
                    Ok(params) => params,
                    Err(error) => {
                        self.error = Some(error);
                        return;
                    }
                };
                match dispatch(session, DIMENSION_REMOVE_ID, &params) {
                    Ok(_) => removed = true,
                    Err(error) => self.error = Some(error),
                }
            }
        });
        removed
    }
}

fn default_measurement(kind: DimensionKind) -> DimensionMeasurement {
    match kind {
        DimensionKind::Angular => DimensionMeasurement::Degrees { value: units::Degrees::ZERO },
        _ => DimensionMeasurement::Length { values: vec![Length::ZERO] },
    }
}

fn describe_measurement(measurement: &DimensionMeasurement, style: &DimensionStyle, kind: DimensionKind) -> String {
    match measurement {
        DimensionMeasurement::Length { values } => values
            .iter()
            .map(|value| model::format_measurement(&DimensionMeasurement::Length { values: vec![*value] }, style, kind))
            .collect::<Vec<_>>()
            .join(" / "),
        DimensionMeasurement::Degrees { .. } => model::format_measurement(measurement, style, kind),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use engine::{DimensionCreate, Session};

    use super::*;

    fn session_with_dimension() -> (Session, model::Id) {
        let mut session = Session::with_directory(testkit::sample_project(), testkit::sample_catalog());
        let params = json(&DimensionCreate {
            kind: DimensionKind::Linear {
                orientation: LinearOrientation::Horizontal,
                arrangement: model::LinearArrangement::Single,
            },
            anchors: vec![
                model::Anchor::Free { point: [Length::ZERO, Length::ZERO, Length::ZERO] },
                model::Anchor::Free {
                    point: [Length::from_millimetres(120).expect("a length"), Length::ZERO, Length::ZERO],
                },
            ],
            style: DimensionStyle::default(),
            placement: DimensionPlacement::default(),
            value_override: None,
        })
        .expect("params");
        let id = session
            .dispatch(engine::DIMENSION_CREATE_ID, &params)
            .expect("the dimension is created")
            .created_id()
            .expect("a dimension id");
        (session, id)
    }

    fn walk(shape: &egui::epaint::Shape, texts: &mut Vec<(String, egui::Rect)>, outside: &mut Vec<f32>, right: f32) {
        use egui::epaint::Shape;
        match shape {
            Shape::Text(text) => {
                let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                texts.push((text.galley.text().to_owned(), rect));
                if rect.right() > right + 0.5 {
                    outside.push(rect.right());
                }
            }
            Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, texts, outside, right);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn the_dimension_card_fits_the_narrow_inspector_in_both_languages_and_themes() {
        for preference in [egui::ThemePreference::Dark, egui::ThemePreference::Light] {
            for lang in [Lang::En, Lang::Ru] {
                let (mut session, id) = session_with_dimension();
                let context = egui::Context::default();
                context.enable_accesskit();
                crate::theme::install_with(&context, preference, crate::theme::ThemePreset::GraphiteCopper, None);
                crate::set_language(&context, lang);
                let mut texts = Vec::new();
                let mut outside = Vec::new();
                let mut used_width = 0.0;
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 900.0))),
                        ..Default::default()
                    },
                    |ui| {
                        ui.set_max_width(300.0);
                        let _ = DimensionCard::default().show(ui, &mut session, id);
                        used_width = ui.min_rect().width();
                    },
                );
                output.textures_delta.clear();
                let right = 300.0;
                for clipped in &output.shapes {
                    walk(&clipped.shape, &mut texts, &mut outside, right);
                }
                assert!(
                    outside.is_empty(),
                    "{lang:?}/{preference:?}: card paints past 300 pt: {outside:?}; texts {texts:?}"
                );
                assert!(used_width <= 300.5, "{lang:?}/{preference:?}: card used {used_width}");
                for label in [
                    Message::DimensionLineOffset,
                    Message::DimensionTextHeight,
                    Message::DimensionPrecision,
                    Message::DimensionReference,
                    Message::DimensionOverride,
                ] {
                    assert!(
                        texts.iter().any(|(text, _)| text == label.text(lang)),
                        "{lang:?}/{preference:?}: card misses `{}`: {texts:?}",
                        label.text(lang)
                    );
                }
            }
        }
    }

    #[test]
    fn the_dimension_card_shows_a_stale_anchor_diagnostic_readably() {
        use model::{Anchor, DimensionKind, LinearArrangement, LinearOrientation};
        let (mut session, id) = session_with_dimension();
        let missing = model::Id::new(999).expect("an id");
        let params = json(&DimensionSet {
            dimension: id,
            kind: DimensionKind::Linear {
                orientation: LinearOrientation::Horizontal,
                arrangement: LinearArrangement::Single,
            },
            anchors: vec![Anchor::NodeVertex { node: missing, vertex: 0 }, Anchor::Free { point: [Length::ZERO; 3] }],
            style: DimensionStyle::default(),
            placement: DimensionPlacement::default(),
            value_override: None,
        })
        .expect("params");
        // The dispatcher refuses a stale anchor, so the record only becomes stale when its node is
        // deleted after creation. Create it on the sample panel, then delete the panel.
        let panel = model::Id::new(2).expect("panel");
        let created = session
            .dispatch(
                engine::DIMENSION_CREATE_ID,
                &json(&DimensionCreate {
                    kind: DimensionKind::Linear {
                        orientation: LinearOrientation::Horizontal,
                        arrangement: LinearArrangement::Single,
                    },
                    anchors: vec![
                        Anchor::NodeVertex { node: panel, vertex: 0 },
                        Anchor::NodeVertex { node: panel, vertex: 1 },
                    ],
                    style: DimensionStyle::default(),
                    placement: DimensionPlacement::default(),
                    value_override: None,
                })
                .expect("params"),
            )
            .expect("associative dimension")
            .created_id()
            .expect("id");
        let _ = params;
        session
            .dispatch("node.delete", &json(&engine::NodeDelete { node: panel }).expect("params"))
            .expect("delete panel");
        let context = egui::Context::default();
        crate::theme::install(&context);
        crate::set_language(&context, Lang::En);
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = DimensionCard::default().show(ui, &mut session, created);
            },
        );
        output.textures_delta.clear();
        let mut texts = Vec::new();
        let mut outside = Vec::new();
        for clipped in &output.shapes {
            walk(&clipped.shape, &mut texts, &mut outside, 3000.0);
        }
        assert!(
            texts.iter().any(|(text, _)| text.contains("not in the document")),
            "the stale reason is readable in the card: {texts:?}"
        );
    }
}
