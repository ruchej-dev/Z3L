//! The prototype window: the workshop's library, a prototype's parameter card and its record form.
//!
//! A prototype is data (ADR 0315): the window lists built-in and user records, fills a card from
//! the prototype's declared parameters, dispatches `prototype.instantiate` and returns one [`Act`]
//! per press. Authoring edits the same record fields — id, version, kind, parameters with types,
//! defaults and bounds, derived values and steps as JSON — and returns [`Act::Save`]; the shell
//! writes the workspace file and installs the fresh snapshot into every tab. The window itself
//! opens no file and mutates no document.

use std::collections::BTreeMap;
use std::str::FromStr;

use catalog::{PrototypeLibrary, SkillCardLibrary};
use egui::{Context, ScrollArea, Ui, Window};
use model::{ClassCode, ItemId, Prototype, PrototypeKind, PrototypeParameter, PrototypeParameterType, PrototypeValue};
use text::{Lang, Message};
use units::Length;

/// The window's first size in points.
const WIDTH: f32 = 760.0;
/// The window's first height in points.
const HEIGHT: f32 = 640.0;
/// The width of a parameter row's numeric field.
const FIELD_WIDTH: f32 = 64.0;

/// What the window asks the shell to do once per press.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Validate and write this record into the workshop's user library.
    Save(Box<Prototype>),
    /// Build the recorded prototype through a skill card into the active scene.
    BuildCard {
        /// The skill card id.
        card: String,
    },
    /// Instantiate a saved prototype into the active scene.
    Instantiate {
        /// The prototype id.
        prototype: String,
        /// The mechanism record that dictates the numbers, when one is chosen.
        mechanism: Option<ItemId>,
        /// The card values overriding the defaults.
        parameters: BTreeMap<String, PrototypeValue>,
    },
}

/// One editable parameter definition row.
#[derive(Clone, Debug)]
struct ParamDraft {
    key: String,
    name: String,
    ty: PrototypeParameterType,
    default: String,
    min: String,
    max: String,
}

/// The authoring form of one prototype record.
#[derive(Clone, Debug)]
struct Draft {
    id: String,
    name: String,
    version: String,
    kind: PrototypeKind,
    role: String,
    class: String,
    properties: String,
    params: Vec<ParamDraft>,
    derived: String,
    steps: String,
}

impl Draft {
    fn from_prototype(prototype: &Prototype) -> Self {
        Self {
            id: prototype.id.clone(),
            name: prototype.name.clone(),
            version: prototype.version.to_string(),
            kind: prototype.kind,
            role: prototype.mechanism.as_ref().map(|m| m.role.clone()).unwrap_or_default(),
            class: prototype.mechanism.as_ref().map(|m| m.class.to_string()).unwrap_or_default(),
            properties: prototype.mechanism.as_ref().map(|m| m.properties.join(", ")).unwrap_or_default(),
            params: prototype
                .parameters
                .iter()
                .map(|parameter| ParamDraft {
                    key: parameter.key.clone(),
                    name: parameter.name.clone(),
                    ty: parameter.ty,
                    default: format_value(&parameter.default),
                    min: parameter.min.as_ref().map(format_value).unwrap_or_default(),
                    max: parameter.max.as_ref().map(format_value).unwrap_or_default(),
                })
                .collect(),
            derived: serde_json::to_string_pretty(&prototype.derived).unwrap_or_else(|_| "[]".to_owned()),
            steps: serde_json::to_string_pretty(&prototype.steps).unwrap_or_else(|_| "[]".to_owned()),
        }
    }

    fn template() -> Self {
        Self {
            id: "my-prototype".to_owned(),
            name: "My prototype".to_owned(),
            version: "1".to_owned(),
            kind: PrototypeKind::Assembly,
            role: String::new(),
            class: String::new(),
            properties: String::new(),
            params: Vec::new(),
            derived: "[]".to_owned(),
            steps: "[\n  {\n    \"name\": \"root\",\n    \"command\": \"assembly.create\",\n    \"params\": {\n      \"parent\": {\"$parent\": true},\n      \"name\": \"Assembly\",\n      \"placement\": {\"translation\": [0.0, 0.0, 0.0], \"rotation\": [0.0, 0.0, 0.0, 1.0]}\n    }\n  }\n]".to_owned(),
        }
    }

    fn to_prototype(&self) -> Result<Prototype, String> {
        let version = self
            .version
            .trim()
            .parse::<u32>()
            .map_err(|_| Message::PrototypesInvalid.with(Lang::En, ["version must be a positive whole number"]))?;
        let class = self.class.trim();
        let mechanism = if class.is_empty() && self.role.trim().is_empty() {
            None
        } else {
            let role = self.role.trim();
            if role.is_empty() || class.is_empty() {
                return Err(Message::PrototypesInvalid.with(Lang::En, ["mechanism needs both a role and a class"]));
            }
            let class = ClassCode::from_str(class)
                .map_err(|error| Message::PrototypesInvalid.with(Lang::En, [format!("mechanism class: {error}")]))?;
            let properties =
                self.properties.split(',').map(str::trim).filter(|word| !word.is_empty()).map(str::to_owned).collect();
            Some(model::MechanismBinding { role: role.to_owned(), class, properties })
        };
        let mut parameters = Vec::with_capacity(self.params.len());
        for row in &self.params {
            let default = parse_value(row.ty, &row.default, row.key.trim())?;
            let min =
                if row.min.trim().is_empty() { None } else { Some(parse_value(row.ty, &row.min, row.key.trim())?) };
            let max =
                if row.max.trim().is_empty() { None } else { Some(parse_value(row.ty, &row.max, row.key.trim())?) };
            parameters.push(PrototypeParameter {
                key: row.key.trim().to_owned(),
                name: row.name.trim().to_owned(),
                ty: row.ty,
                default,
                min,
                max,
                group: None,
            });
        }
        let derived = serde_json::from_str(&self.derived)
            .map_err(|error| Message::PrototypesInvalid.with(Lang::En, [format!("derived values: {error}")]))?;
        let steps = serde_json::from_str(&self.steps)
            .map_err(|error| Message::PrototypesInvalid.with(Lang::En, [format!("steps: {error}")]))?;
        let prototype = Prototype {
            schema: model::PROTOTYPE_SCHEMA,
            id: self.id.trim().to_owned(),
            version,
            kind: self.kind,
            name: self.name.trim().to_owned(),
            mechanism,
            parameters,
            derived,
            steps,
        };
        prototype.validate().map_err(|error| Message::PrototypesInvalid.with(Lang::En, [error.to_string()]))?;
        Ok(prototype)
    }
}

/// The prototype window's own state: open flag, selection, card values and authoring draft.
#[derive(Clone, Debug)]
pub struct PrototypeWindow {
    open: bool,
    selected: Option<String>,
    draft: Draft,
    inst_values: BTreeMap<String, String>,
    inst_mechanism: String,
    status: Option<String>,
    status_is_error: bool,
}

impl Default for PrototypeWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl PrototypeWindow {
    /// A closed window with an empty template draft.
    pub fn new() -> Self {
        Self {
            open: false,
            selected: None,
            draft: Draft::template(),
            inst_values: BTreeMap::new(),
            inst_mechanism: String::new(),
            status: None,
            status_is_error: false,
        }
    }

    /// Whether the window is open.
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Opens the window on the library's first prototype when none is selected.
    pub fn open(&mut self, library: &PrototypeLibrary) {
        self.open = true;
        if self.selected.is_none() {
            if let Some(prototype) = library.all().next() {
                self.select(prototype.id.as_str(), library);
            } else {
                self.draft = Draft::template();
            }
        }
    }

    /// Closes the window.
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Shows a refusal sentence in the window's status line.
    pub fn refused(&mut self, sentence: String) {
        self.status = Some(sentence);
        self.status_is_error = true;
    }

    /// Confirms a save and selects the saved record.
    pub fn saved(&mut self, id: &str) {
        self.selected = Some(id.to_owned());
        self.status = Some(Message::PrototypesSaved.text(Lang::En).to_owned());
        self.status_is_error = false;
    }

    fn select(&mut self, id: &str, library: &PrototypeLibrary) {
        let Some(prototype) = library.get(id) else {
            return;
        };
        self.selected = Some(prototype.id.clone());
        self.draft = Draft::from_prototype(prototype);
        self.inst_mechanism.clear();
        self.inst_values = prototype
            .parameters
            .iter()
            .map(|parameter| (parameter.key.clone(), format_value(&parameter.default)))
            .collect();
        self.status = None;
        self.status_is_error = false;
    }

    /// Draws the window and returns the one act the person asked for.
    pub fn show(
        &mut self,
        ctx: &Context,
        library: &PrototypeLibrary,
        cards: &SkillCardLibrary,
        lang: Lang,
    ) -> Option<Act> {
        if !self.open {
            return None;
        }
        let mut act = None;
        let mut open = self.open;
        Window::new(Message::PrototypesTitle.text(lang))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([WIDTH, HEIGHT])
            .show(ctx, |ui| {
                ScrollArea::vertical().max_height(HEIGHT - 48.0).show(ui, |ui| {
                    let mut selected_now = None;
                    let mut new_clicked = false;
                    let mut duplicate_clicked = false;
                    ui.label(Message::PrototypesLibrary.text(lang));
                    for prototype in library.all() {
                        let suffix = if library.is_built_in(&prototype.id) {
                            format!(" — {}", Message::PrototypesBuiltIn.text(lang))
                        } else {
                            String::new()
                        };
                        let label = format!("{} ({}){suffix}", prototype.name, prototype.version);
                        if ui.selectable_label(self.selected.as_deref() == Some(prototype.id.as_str()), label).clicked()
                        {
                            selected_now = Some(prototype.id.clone());
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button(Message::PrototypesNew.text(lang)).clicked() {
                            new_clicked = true;
                        }
                        if ui.button(Message::PrototypesDuplicate.text(lang)).clicked() {
                            duplicate_clicked = true;
                        }
                    });
                    if let Some(id) = selected_now {
                        self.select(&id, library);
                    }
                    if new_clicked {
                        self.draft = Draft::template();
                        self.selected = None;
                        self.status = None;
                        self.inst_values.clear();
                    }
                    if duplicate_clicked {
                        let base = if self.draft.id.trim().is_empty() {
                            "prototype".to_owned()
                        } else {
                            self.draft.id.trim().to_owned()
                        };
                        let mut id = format!("{base}-copy");
                        let mut counter = 2;
                        while library.get(&id).is_some() {
                            id = format!("{base}-copy-{counter}");
                            counter += 1;
                        }
                        self.draft.id = id;
                        self.draft.name = format!("{} (copy)", self.draft.name);
                        self.selected = None;
                        self.status = Some(Message::PrototypesDuplicateHint.text(lang).to_owned());
                        self.status_is_error = false;
                    }

                    ui.separator();
                    ui.label(Message::SkillCardsTitle.text(lang));
                    if cards.is_empty() {
                        ui.label(
                            egui::RichText::new(Message::SkillCardsEmpty.text(lang))
                                .small()
                                .color(crate::theme::text_dim(ui)),
                        );
                    }
                    for card in cards.all() {
                        ui.horizontal(|ui| {
                            let summary = Message::SkillCardsSummary
                                .with(lang, [card.prototype.as_str(), card.materials.len().to_string().as_str()]);
                            ui.label(format!("{} — {}", card.name, summary));
                            if ui
                                .button(Message::SkillCardsBuild.text(lang))
                                .on_hover_text(Message::SkillCardsBuildHint.text(lang))
                                .clicked()
                            {
                                act = Some(Act::BuildCard { card: card.id.clone() });
                            }
                        });
                    }
                    ui.separator();
                    if let Some(selected) = self.selected.as_deref().and_then(|id| library.get(id)) {
                        let saved = selected.clone();
                        ui.label(format!("{} — {}", Message::PrototypesCard.text(lang), saved.name));
                        self.card_ui(ui, &saved, lang, &mut act, library);
                        ui.separator();
                    }

                    self.record_ui(ui, lang, &mut act, library);
                    if let Some(status) = &self.status {
                        ui.separator();
                        if self.status_is_error {
                            ui.label(Message::PrototypesRefused.with(lang, [status.as_str()]));
                        } else {
                            ui.label(status);
                        }
                    }
                });
            });
        if !open {
            self.open = false;
        }
        act
    }

    fn card_ui(
        &mut self,
        ui: &mut Ui,
        prototype: &Prototype,
        lang: Lang,
        act: &mut Option<Act>,
        library: &PrototypeLibrary,
    ) {
        for parameter in &prototype.parameters {
            let current =
                self.inst_values.get(&parameter.key).cloned().unwrap_or_else(|| format_value(&parameter.default));
            let mut value = current;
            ui.horizontal(|ui| {
                ui.label(&parameter.name);
                ui.add(egui::TextEdit::singleline(&mut value).desired_width(FIELD_WIDTH * 2.0));
                ui.label(type_suffix(parameter.ty));
            });
            self.inst_values.insert(parameter.key.clone(), value);
        }
        if let Some(mechanism) = &prototype.mechanism {
            ui.horizontal(|ui| {
                ui.label(
                    Message::PrototypesMechanismRecord
                        .with(lang, [mechanism.role.as_str(), mechanism.class.to_string().as_str()]),
                );
                ui.add(egui::TextEdit::singleline(&mut self.inst_mechanism).desired_width(FIELD_WIDTH * 2.0));
            });
        }
        if ui
            .button(Message::PrototypesInstantiate.text(lang))
            .on_hover_text(Message::PrototypesInstantiateHint.text(lang))
            .clicked()
        {
            let mut parameters = BTreeMap::new();
            let mut error = None;
            for parameter in &prototype.parameters {
                let text = self.inst_values.get(&parameter.key).cloned().unwrap_or_default();
                match parse_value(parameter.ty, &text, &parameter.key) {
                    Ok(value) => {
                        parameters.insert(parameter.key.clone(), value);
                    }
                    Err(sentence) => {
                        error = Some(sentence);
                        break;
                    }
                }
            }
            let mechanism = if prototype.mechanism.is_some() {
                let text = self.inst_mechanism.trim();
                if text.is_empty() {
                    None
                } else {
                    match ItemId::from_str(text) {
                        Ok(id) => Some(id),
                        Err(id_error) => {
                            error = Some(Message::PrototypesInvalid.with(lang, [id_error.to_string()]));
                            None
                        }
                    }
                }
            } else {
                None
            };
            if let Some(sentence) = error {
                self.refused(sentence);
            } else if library.get(&prototype.id).is_some() {
                *act = Some(Act::Instantiate { prototype: prototype.id.clone(), mechanism, parameters });
            }
        }
    }

    fn record_ui(&mut self, ui: &mut Ui, lang: Lang, act: &mut Option<Act>, library: &PrototypeLibrary) {
        ui.label(Message::PrototypesRecord.text(lang));
        egui::Grid::new("prototype_record_fields").num_columns(2).show(ui, |ui| {
            ui.label(Message::PrototypesId.text(lang));
            ui.text_edit_singleline(&mut self.draft.id);
            ui.end_row();
            ui.label(Message::PrototypesName.text(lang));
            ui.text_edit_singleline(&mut self.draft.name);
            ui.end_row();
            ui.label(Message::PrototypesVersion.text(lang));
            ui.text_edit_singleline(&mut self.draft.version);
            ui.end_row();
            ui.label(Message::PrototypesKind.text(lang));
            egui::ComboBox::from_id_salt("prototype_kind").selected_text(kind_label(self.draft.kind, lang)).show_ui(
                ui,
                |ui| {
                    for kind in PrototypeKind::ALL {
                        ui.selectable_value(&mut self.draft.kind, kind, kind_label(kind, lang));
                    }
                },
            );
            ui.end_row();
            ui.label(Message::PrototypesMechanismRole.text(lang));
            ui.text_edit_singleline(&mut self.draft.role);
            ui.end_row();
            ui.label(Message::PrototypesMechanismClass.text(lang));
            ui.text_edit_singleline(&mut self.draft.class);
            ui.end_row();
            ui.label(Message::PrototypesMechanismProperties.text(lang));
            ui.text_edit_singleline(&mut self.draft.properties);
            ui.end_row();
        });
        ui.label(Message::PrototypesParameters.text(lang));
        let mut remove = None;
        for (index, row) in self.draft.params.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut row.key).desired_width(FIELD_WIDTH * 1.6));
                ui.add(egui::TextEdit::singleline(&mut row.name).desired_width(FIELD_WIDTH * 1.8));
                egui::ComboBox::from_id_salt(("prototype_param_type", index))
                    .selected_text(type_label(row.ty, lang))
                    .show_ui(ui, |ui| {
                        for ty in [
                            PrototypeParameterType::Length,
                            PrototypeParameterType::Number,
                            PrototypeParameterType::Count,
                            PrototypeParameterType::Bool,
                            PrototypeParameterType::Text,
                            PrototypeParameterType::Item,
                        ] {
                            ui.selectable_value(&mut row.ty, ty, type_label(ty, lang));
                        }
                    });
                ui.add(egui::TextEdit::singleline(&mut row.default).desired_width(FIELD_WIDTH * 1.4));
                ui.add(egui::TextEdit::singleline(&mut row.min).desired_width(FIELD_WIDTH));
                ui.add(egui::TextEdit::singleline(&mut row.max).desired_width(FIELD_WIDTH));
                if ui.button(Message::PrototypesRemove.text(lang)).clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = remove
            && index < self.draft.params.len()
        {
            self.draft.params.remove(index);
        }
        if ui.button(Message::PrototypesAddParameter.text(lang)).clicked() {
            self.draft.params.push(ParamDraft {
                key: "width".to_owned(),
                name: "Width".to_owned(),
                ty: PrototypeParameterType::Length,
                default: "0".to_owned(),
                min: String::new(),
                max: String::new(),
            });
        }
        ui.label(Message::PrototypesDerived.text(lang));
        ui.add(egui::TextEdit::multiline(&mut self.draft.derived).desired_rows(3).code_editor());
        ui.label(Message::PrototypesSteps.text(lang));
        ui.add(egui::TextEdit::multiline(&mut self.draft.steps).desired_rows(7).code_editor());
        let built_in = library.is_built_in(self.draft.id.trim());
        let save = ui
            .add_enabled(!built_in, egui::Button::new(Message::PrototypesSave.text(lang)))
            .on_disabled_hover_text(Message::PrototypesBuiltInReadOnly.text(lang));
        if save.clicked() {
            match self.draft.to_prototype() {
                Ok(prototype) => *act = Some(Act::Save(Box::new(prototype))),
                Err(sentence) => self.refused(sentence),
            }
        }
    }
}

fn kind_label(kind: PrototypeKind, lang: Lang) -> String {
    match kind {
        PrototypeKind::Case => Message::PrototypesKindCase.text(lang).to_owned(),
        PrototypeKind::Fitout => Message::PrototypesKindFitout.text(lang).to_owned(),
        PrototypeKind::Assembly => Message::PrototypesKindAssembly.text(lang).to_owned(),
    }
}

fn type_label(ty: PrototypeParameterType, lang: Lang) -> String {
    let message = match ty {
        PrototypeParameterType::Length => Message::PrototypesTypeLength,
        PrototypeParameterType::Number => Message::PrototypesTypeNumber,
        PrototypeParameterType::Count => Message::PrototypesTypeCount,
        PrototypeParameterType::Bool => Message::PrototypesTypeBool,
        PrototypeParameterType::Text => Message::PrototypesTypeText,
        PrototypeParameterType::Item => Message::PrototypesTypeItem,
    };
    message.text(lang).to_owned()
}

fn type_suffix(ty: PrototypeParameterType) -> &'static str {
    match ty {
        PrototypeParameterType::Length => "mm",
        PrototypeParameterType::Number | PrototypeParameterType::Count => "",
        PrototypeParameterType::Bool => "true/false",
        PrototypeParameterType::Text => "text",
        PrototypeParameterType::Item => "record id",
    }
}

fn format_value(value: &PrototypeValue) -> String {
    match value {
        PrototypeValue::Length(length) => length.millimetres_text(),
        PrototypeValue::Number(number) => number.to_string(),
        PrototypeValue::Count(count) => count.to_string(),
        PrototypeValue::Bool(flag) => flag.to_string(),
        PrototypeValue::Text(text) => text.clone(),
        PrototypeValue::Item(item) => item.to_string(),
    }
}

fn parse_value(ty: PrototypeParameterType, text: &str, field: &str) -> Result<PrototypeValue, String> {
    let invalid = |reason: String| Message::PrototypesInvalid.with(Lang::En, [format!("{field}: {reason}")]);
    match ty {
        PrototypeParameterType::Length => {
            Length::parse_millimetres(text).map(PrototypeValue::Length).map_err(|error| invalid(error.to_string()))
        }
        PrototypeParameterType::Number => text
            .trim()
            .parse::<i64>()
            .map(PrototypeValue::Number)
            .map_err(|_| invalid("enter a whole number".to_owned())),
        PrototypeParameterType::Count => text
            .trim()
            .parse::<u64>()
            .map(PrototypeValue::Count)
            .map_err(|_| invalid("enter a non-negative whole number".to_owned())),
        PrototypeParameterType::Bool => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Ok(PrototypeValue::Bool(true)),
            "false" | "0" | "no" => Ok(PrototypeValue::Bool(false)),
            _ => Err(invalid("enter true or false".to_owned())),
        },
        PrototypeParameterType::Text => Ok(PrototypeValue::Text(text.to_owned())),
        PrototypeParameterType::Item => {
            ItemId::from_str(text.trim()).map(PrototypeValue::Item).map_err(|error| invalid(error.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use catalog::{DRAWER_PROTOTYPE_ID, PrototypeLibrary, drawer_box};
    use egui::Context;

    use super::*;

    #[test]
    fn the_drawer_draft_round_trips_to_the_built_in_record() {
        let original = drawer_box();
        let draft = Draft::from_prototype(&original);
        let rebuilt = draft.to_prototype().expect("the draft validates");
        assert_eq!(rebuilt.id, original.id);
        assert_eq!(rebuilt.parameters.len(), original.parameters.len());
        assert_eq!(rebuilt.steps.len(), original.steps.len());
        assert_eq!(rebuilt.kind, PrototypeKind::Assembly);
    }

    #[test]
    fn an_invalid_draft_refuses_with_a_sentence() {
        let mut draft = Draft::from_prototype(&drawer_box());
        draft.id = "Bad Id".to_owned();
        let error = draft.to_prototype().expect_err("bad id");
        assert!(!error.trim().is_empty());
        let mut draft = Draft::from_prototype(&drawer_box());
        draft.steps = "not json".to_owned();
        assert!(draft.to_prototype().is_err());
    }

    #[test]
    fn a_new_user_record_saves_and_instantiates_as_a_second_prototype() {
        let library = PrototypeLibrary::built_in();
        let mut window = PrototypeWindow::new();
        window.open(&library);
        let mut draft = Draft::from_prototype(&drawer_box());
        draft.id = "my-drawer".to_owned();
        draft.name = "My drawer".to_owned();
        let mut raw = draft.steps.clone();
        assert!(raw.contains("panel.create"));
        raw = raw.replace("Drawer side L", "Left side");
        draft.steps = raw;
        let prototype = draft.to_prototype().expect("valid edited prototype");
        assert_eq!(prototype.id, "my-drawer");
        assert!(prototype.steps.iter().any(|step| step.params.to_string().contains("Left side")));
        assert!(library.get(DRAWER_PROTOTYPE_ID).is_some());
    }

    #[test]
    fn the_window_draws_a_headless_frame_and_keeps_a_parameter_card() {
        let library = PrototypeLibrary::built_in();
        let mut window = PrototypeWindow::new();
        window.open(&library);
        let ctx = Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let _ = window.show(ui.ctx(), &library, &SkillCardLibrary::empty(), Lang::En);
        });
        output.textures_delta.clear();
        assert!(window.is_open());
        assert_eq!(window.selected.as_deref(), Some(DRAWER_PROTOTYPE_ID));
        assert!(window.inst_values.contains_key("width"));
    }
}
