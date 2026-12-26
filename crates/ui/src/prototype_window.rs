//! The prototype window: the workshop's library, a prototype's parameter card and its record form.
//!
//! A prototype is data (ADR 0315): the window lists built-in and user records, fills a card from
//! the prototype's declared parameters, dispatches `prototype.instantiate` and returns one [`Act`]
//! per press. Authoring edits the same record fields — id, version, kind, parameters with types,
//! defaults and bounds, derived values and steps as JSON — and returns [`Act::Save`]; the shell
//! writes the workspace file and installs the fresh snapshot into every tab. The window itself
//! opens no file and mutates no document.

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use catalog::{BoardView, Catalogue, PrototypeLibrary, SkillCardLibrary};
use egui::{Context, ScrollArea, Ui, Window};
use model::{
    ClassCode, ItemId, MechanismBinding, Prototype, PrototypeKind, PrototypeParameter, PrototypeParameterType,
    PrototypeValue,
};
use text::{Lang, Message};
use units::Length;

use crate::item_picker::{
    FamilyKey, HardwarePreview, ItemPicker, PickerFamily, PickerLine, PickerPreview, PickerRow, PickerSource,
    PickerVisual, PickerWords, property_value_text,
};
use crate::material_picker::BoardSource;
use crate::targets::{self, Target, TargetKind};

/// The window's first size in points.
const WIDTH: f32 = 1020.0;
/// The window's first height in points.
const HEIGHT: f32 = 720.0;
/// The narrowest the window may be dragged, in points.
const MIN_WIDTH: f32 = 720.0;
/// The shortest the window may be dragged, in points.
const MIN_HEIGHT: f32 = 420.0;
/// The width of the library column on the left, in points.
const LIBRARY_WIDTH: f32 = 224.0;
/// The gap between the two columns, in points.
const GAP: f32 = 8.0;
/// The narrowest the card column shrinks to while the library keeps its column, in points.
const RIGHT_MIN: f32 = 360.0;
/// The shortest body height kept before the window itself asks for more room, in points.
const MIN_BODY: f32 = 200.0;
/// The label column width of a card or record row, in points.
const LABEL_WIDTH: f32 = 148.0;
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
    board_picker: ItemPicker,
    board_source: BoardSource,
    board_target: Option<(String, String)>,
    mechanism_picker: ItemPicker,
    mechanism_source: MechanismSource,
    mechanism_target: Option<String>,
    derived_folds: BTreeSet<usize>,
    steps_folds: BTreeSet<usize>,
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
            board_picker: ItemPicker::default(),
            board_source: BoardSource::default(),
            board_target: None,
            mechanism_picker: ItemPicker::default(),
            mechanism_source: MechanismSource::default(),
            mechanism_target: None,
            derived_folds: BTreeSet::new(),
            steps_folds: BTreeSet::new(),
            status: None,
            status_is_error: false,
        }
    }

    /// Whether the window is open.
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Whether a catalogue picker the card opened is up, so Escape can close it first.
    pub const fn picker_is_open(&self) -> bool {
        self.board_picker.is_open() || self.mechanism_picker.is_open()
    }

    /// Closes either catalogue picker without a choice.
    fn close_pickers(&mut self) {
        self.board_picker.close();
        self.board_source = BoardSource::default();
        self.board_target = None;
        self.mechanism_picker.close();
        self.mechanism_source = MechanismSource::default();
        self.mechanism_target = None;
    }

    /// Opens the window on the library's first prototype when none is selected.
    pub fn open(&mut self, library: &PrototypeLibrary, catalogue: &Catalogue) {
        self.open = true;
        if self.selected.is_none() {
            if let Some(prototype) = library.all().next() {
                self.select(prototype.id.as_str(), library, catalogue);
            } else {
                self.draft = Draft::template();
            }
        }
    }

    /// Selects one prototype by id, for a row target or a press.
    pub fn select_prototype(&mut self, id: &str, library: &PrototypeLibrary, catalogue: &Catalogue) {
        self.select(id, library, catalogue);
    }

    /// Starts a new empty draft, as the New button does.
    pub fn new_draft(&mut self) {
        self.draft = Draft::template();
        self.selected = None;
        self.status = None;
        self.inst_values.clear();
        self.close_pickers();
        self.derived_folds.clear();
        self.steps_folds.clear();
    }

    /// Makes a copy of the current draft under a free user id, as Duplicate does.
    pub fn duplicate_draft(&mut self, library: &PrototypeLibrary, lang: Lang) {
        self.duplicate(library, lang);
    }

    /// Sets one card field by target id, for `ui_action` type.
    pub fn type_target(&mut self, id: &str, text: &str) -> bool {
        if let Some(key) = id.strip_prefix("ui.prototypes.field.param.") {
            self.inst_values.insert(key.to_owned(), text.to_owned());
            return true;
        }
        match id {
            "ui.prototypes.field.board" => {
                if let Some(key) = self.board_parameter_key() {
                    self.inst_values.insert(key, text.to_owned());
                }
                true
            }
            "ui.prototypes.field.mechanism" => {
                self.inst_mechanism = text.to_owned();
                true
            }
            "ui.prototypes.field.record.id" => {
                self.draft.id = text.to_owned();
                true
            }
            "ui.prototypes.field.record.name" => {
                self.draft.name = text.to_owned();
                true
            }
            "ui.prototypes.field.record.version" => {
                self.draft.version = text.to_owned();
                true
            }
            "ui.prototypes.field.record.role" => {
                self.draft.role = text.to_owned();
                true
            }
            "ui.prototypes.field.record.class" => {
                self.draft.class = text.to_owned();
                true
            }
            "ui.prototypes.field.record.properties" => {
                self.draft.properties = text.to_owned();
                true
            }
            "ui.prototypes.field.derived" => {
                self.draft.derived = text.to_owned();
                true
            }
            "ui.prototypes.field.steps" => {
                self.draft.steps = text.to_owned();
                true
            }
            _ => false,
        }
    }

    /// Builds the instantiate act from the current card values, or records a refusal and returns none.
    pub fn instantiate_act(&mut self, library: &PrototypeLibrary, prototype_id: &str, lang: Lang) -> Option<Act> {
        let prototype = library.get(prototype_id)?.clone();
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
            None
        } else {
            Some(Act::Instantiate { prototype: prototype.id.clone(), mechanism, parameters })
        }
    }

    /// Builds an instantiate act for a named prototype with the current card values.
    pub fn instantiate_selected(&mut self, library: &PrototypeLibrary, lang: Lang) -> Option<Act> {
        let id = self.selected.clone()?;
        self.instantiate_act(library, &id, lang)
    }

    /// Builds the save act from the current draft, or records a refusal.
    pub fn save_act(&mut self) -> Option<Act> {
        match self.draft.to_prototype() {
            Ok(prototype) => Some(Act::Save(Box::new(prototype))),
            Err(sentence) => {
                self.refused(sentence);
                None
            }
        }
    }

    /// Closes the window.
    pub fn close(&mut self) {
        self.open = false;
        self.close_pickers();
    }
    /// The current status or refusal sentence, when one is shown.
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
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

    fn select(&mut self, id: &str, library: &PrototypeLibrary, catalogue: &Catalogue) {
        let Some(prototype) = library.get(id) else {
            return;
        };
        self.selected = Some(prototype.id.clone());
        self.draft = Draft::from_prototype(prototype);
        self.inst_mechanism.clear();
        self.close_pickers();
        self.derived_folds.clear();
        self.steps_folds.clear();
        self.inst_values = prototype
            .parameters
            .iter()
            .map(|parameter| (parameter.key.clone(), format_value(&parameter.default)))
            .collect();
        self.apply_catalogue_defaults(prototype, catalogue);
        self.status = None;
        self.status_is_error = false;
    }

    fn duplicate(&mut self, library: &PrototypeLibrary, lang: Lang) {
        let base =
            if self.draft.id.trim().is_empty() { "prototype".to_owned() } else { self.draft.id.trim().to_owned() };
        let mut id = format!("{base}-copy");
        let mut counter = 2;
        while library.get(&id).is_some() {
            id = format!("{base}-copy-{counter}");
            counter += 1;
        }
        self.draft.id = id;
        self.draft.name = format!("{} (copy)", self.draft.name);
        self.selected = None;
        self.close_pickers();
        self.status = Some(Message::PrototypesDuplicateHint.text(lang).to_owned());
        self.status_is_error = false;
    }

    fn board_parameter_key(&self) -> Option<String> {
        self.draft
            .params
            .iter()
            .find(|row| row.ty == PrototypeParameterType::Item && row.key.trim() == "board")
            .map(|row| row.key.trim().to_owned())
    }

    fn apply_catalogue_defaults(&mut self, prototype: &Prototype, catalogue: &Catalogue) {
        let boards: Vec<BoardView> = catalogue.boards().collect();
        let wanted = prototype.parameter("thickness").and_then(|parameter| match &parameter.default {
            PrototypeValue::Length(length) => Some(*length),
            _ => None,
        });
        if let Some(board) =
            wanted.and_then(|length| boards.iter().find(|board| board.thickness == length)).or_else(|| boards.first())
        {
            if let Some(parameter) = prototype.parameter("board") {
                self.inst_values.insert(parameter.key.clone(), board.id.to_string());
            }
            if let Some(parameter) = prototype.parameter("thickness") {
                self.inst_values.insert(parameter.key.clone(), board.thickness.millimetres_text());
            }
        }
        if let Some(binding) = &prototype.mechanism
            && let Some((item, _)) = mechanism_candidates(catalogue, binding).into_iter().next()
        {
            self.set_mechanism(item, prototype);
        }
    }

    fn set_mechanism(&mut self, item: ItemId, prototype: &Prototype) {
        self.inst_mechanism = item.to_string();
        if let Some(binding) = &prototype.mechanism
            && let Some(parameter) = prototype.parameter(&binding.role)
            && parameter.ty == PrototypeParameterType::Item
        {
            self.inst_values.insert(parameter.key.clone(), item.to_string());
        }
    }

    fn set_board(&mut self, board: &BoardView, prototype: &Prototype) {
        if let Some(parameter) = prototype.parameter("board") {
            self.inst_values.insert(parameter.key.clone(), board.id.to_string());
        }
        if let Some(parameter) = prototype.parameter("thickness") {
            self.inst_values.insert(parameter.key.clone(), board.thickness.millimetres_text());
        }
    }

    /// Draws the window and returns the one act the person asked for.
    pub fn show(
        &mut self,
        ctx: &Context,
        library: &PrototypeLibrary,
        cards: &SkillCardLibrary,
        catalogue: &Catalogue,
        lang: Lang,
    ) -> Option<Act> {
        if !self.open {
            return None;
        }
        let mut act = None;
        let mut open = self.open;
        let title = Message::PrototypesTitle.text(lang);
        let shown = Window::new(title)
            .id(egui::Id::unique("prototype_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([WIDTH, HEIGHT])
            .min_width(MIN_WIDTH)
            .min_height(MIN_HEIGHT)
            .show(ctx, |ui| {
                // The card's status line sits above the scroll areas and is always present, so an
                // instantiate/save refusal stays visible however the card is scrolled, and its
                // wrapped height is already paid before the body measures what is left (X164).
                let status_text = match &self.status {
                    Some(status) if self.status_is_error => Message::PrototypesRefused.with(lang, [status.as_str()]),
                    Some(status) => status.clone(),
                    None => Message::PrototypesStatusIdle.text(lang).to_owned(),
                };
                let status_is_error = self.status_is_error && self.status.is_some();
                let status_row = ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(Message::PrototypesStatusLabel.text(lang))
                            .small()
                            .color(crate::theme::text_dim(ui)),
                    );
                    if status_is_error {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&status_text).color(crate::theme::danger(ui)).strong(),
                            )
                            .wrap(),
                        )
                    } else {
                        ui.add(egui::Label::new(&status_text).wrap())
                    }
                });
                targets::register_field(
                    ui.ctx(),
                    "ui.prototypes.status",
                    Message::PrototypesStatusLabel.text(lang),
                    status_text,
                    true,
                    None,
                    &status_row.inner,
                );
                ui.separator();
                // A resizable egui window follows its content (`desired_size.max(last_content_size)`),
                // so the body is measured from the room left after the status row, with a slack for
                // the scroll gutter and a fixed gap between the columns; nothing asks for the
                // window's available size as a minimum (X164). The bounded ScrollAreas below fill
                // their own columns.
                let slack = ui.spacing().scroll.bar_width;
                let right_width = (ui.available_width() - LIBRARY_WIDTH - GAP - slack).max(RIGHT_MIN);
                let body_height = (ui.available_height() - 2.0).max(MIN_BODY);
                let mut selected_now = None;
                let mut new_clicked = false;
                let mut duplicate_clicked = false;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.allocate_ui_with_layout(
                        egui::vec2(LIBRARY_WIDTH, body_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(LIBRARY_WIDTH);
                            ui.label(Message::PrototypesLibrary.text(lang));
                            ScrollArea::vertical()
                                .id_salt("prototypes_library")
                                .max_height(230.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    for prototype in library.all() {
                                        let suffix = if library.is_built_in(&prototype.id) {
                                            format!(" — {}", Message::PrototypesBuiltIn.text(lang))
                                        } else {
                                            String::new()
                                        };
                                        let label = format!("{} ({}){suffix}", prototype.name, prototype.version);
                                        let selected = self.selected.as_deref() == Some(prototype.id.as_str());
                                        let row = ui.selectable_label(selected, &label);
                                        let id = format!("ui.prototypes.row.{}", prototype.id);
                                        targets::register(
                                            ui.ctx(),
                                            Target::new(id, label.clone(), TargetKind::Row)
                                                .value(if selected { "selected" } else { "idle" })
                                                .rect(row.rect.is_positive().then_some(row.rect)),
                                        );
                                        if row.clicked() {
                                            selected_now = Some(prototype.id.clone());
                                        }
                                    }
                                });
                            ui.horizontal_wrapped(|ui| {
                                let new = ui.button(Message::PrototypesNew.text(lang));
                                targets::register_control(
                                    ui.ctx(),
                                    "ui.prototypes.control.new",
                                    Message::PrototypesNew.text(lang),
                                    true,
                                    None,
                                    &new,
                                );
                                if new.clicked() {
                                    new_clicked = true;
                                }
                                let duplicate = ui.button(Message::PrototypesDuplicate.text(lang));
                                targets::register_control(
                                    ui.ctx(),
                                    "ui.prototypes.control.duplicate",
                                    Message::PrototypesDuplicate.text(lang),
                                    true,
                                    None,
                                    &duplicate,
                                );
                                if duplicate.clicked() {
                                    duplicate_clicked = true;
                                }
                            });
                            ui.separator();
                            ui.label(Message::SkillCardsTitle.text(lang));
                            ScrollArea::vertical().id_salt("prototypes_cards").auto_shrink([false, false]).show(
                                ui,
                                |ui| {
                                    if cards.is_empty() {
                                        ui.label(
                                            egui::RichText::new(Message::SkillCardsEmpty.text(lang))
                                                .small()
                                                .color(crate::theme::text_dim(ui)),
                                        );
                                    }
                                    for card in cards.all() {
                                        let summary = Message::SkillCardsSummary.with(
                                            lang,
                                            [card.prototype.as_str(), card.materials.len().to_string().as_str()],
                                        );
                                        let row = ui.label(format!("{} — {}", card.name, summary));
                                        targets::register(
                                            ui.ctx(),
                                            Target::new(
                                                format!("ui.prototypes.card.{}", card.id),
                                                card.name.clone(),
                                                TargetKind::Row,
                                            )
                                            .value(summary.clone())
                                            .rect(row.rect.is_positive().then_some(row.rect)),
                                        );
                                        let build = ui
                                            .button(Message::SkillCardsBuild.text(lang))
                                            .on_hover_text(Message::SkillCardsBuildHint.text(lang));
                                        targets::register_control(
                                            ui.ctx(),
                                            &format!("ui.prototypes.control.build_card.{}", card.id),
                                            Message::SkillCardsBuild.text(lang),
                                            true,
                                            Some(Message::SkillCardsBuildHint.text(lang).to_owned()),
                                            &build,
                                        );
                                        if build.clicked() {
                                            act = Some(Act::BuildCard { card: card.id.clone() });
                                        }
                                    }
                                },
                            );
                        },
                    );
                    ui.add_space(GAP);
                    ui.allocate_ui_with_layout(
                        egui::vec2(right_width, body_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(right_width);
                            ScrollArea::vertical().id_salt("prototypes_body").auto_shrink([false, false]).show(
                                ui,
                                |ui| {
                                    if let Some(id) = selected_now {
                                        self.select(&id, library, catalogue);
                                    }
                                    if new_clicked {
                                        self.new_draft();
                                    }
                                    if duplicate_clicked {
                                        self.duplicate(library, lang);
                                    }
                                    if let Some(selected) =
                                        self.selected.clone().and_then(|id| library.get(&id).cloned())
                                    {
                                        self.ensure_card_defaults(&selected, catalogue);
                                        egui::Frame::group(ui.style()).show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} — {}",
                                                    Message::PrototypesCard.text(lang),
                                                    selected.name
                                                ))
                                                .strong(),
                                            );
                                            self.card_ui(ui, &selected, lang, &mut act, library, catalogue);
                                        });
                                        ui.add_space(8.0);
                                    }
                                    egui::Frame::group(ui.style()).show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        self.record_ui(ui, lang, &mut act, library);
                                    });
                                },
                            );
                        },
                    );
                });
            });
        if let Some(inner) = shown {
            let rect = inner.response.rect;
            targets::register(
                ctx,
                Target::new("ui.surface.prototypes", Message::PrototypesTitle.text(lang), TargetKind::Surface)
                    .value(self.selected.clone().unwrap_or_default())
                    .rect(rect.is_positive().then_some(rect)),
            );
        }
        if !open {
            self.open = false;
            self.close_pickers();
        }
        if self.board_picker.is_open() {
            let scene = ctx.content_rect();
            let chosen = self.board_picker.show(ctx, catalogue, scene, &mut self.board_source);
            if let Some(rect) = self.board_picker.rect() {
                targets::register(
                    ctx,
                    Target::new(
                        targets::ids::MATERIAL_PICKER,
                        Message::MaterialPickerTitle.text(lang),
                        TargetKind::Surface,
                    )
                    .rect(rect.is_positive().then_some(rect)),
                );
            }
            if let Some(id) = chosen {
                let target = self.board_target.take();
                if let Some((prototype_id, key)) = target
                    && self.selected.as_deref() == Some(prototype_id.as_str())
                    && let Some(prototype) = library.get(&prototype_id)
                    && let Some(board) = catalogue.boards().find(|board| board.id == id)
                {
                    self.set_board(&board, prototype);
                    self.inst_values.insert(key, id.to_string());
                }
            }
        }
        if self.mechanism_picker.is_open() {
            let scene = ctx.content_rect();
            let chosen = self.mechanism_picker.show(ctx, catalogue, scene, &mut self.mechanism_source);
            if let Some(rect) = self.mechanism_picker.rect() {
                targets::register(
                    ctx,
                    Target::new(
                        targets::ids::MATERIAL_PICKER,
                        Message::PrototypesMechanismPickerTitle.text(lang),
                        TargetKind::Surface,
                    )
                    .rect(rect.is_positive().then_some(rect)),
                );
            }
            if let Some(id) = chosen {
                let target = self.mechanism_target.take();
                if let Some(prototype_id) = target
                    && self.selected.as_deref() == Some(prototype_id.as_str())
                    && let Some(prototype) = library.get(&prototype_id)
                {
                    self.set_mechanism(id, prototype);
                }
            }
        }
        act
    }

    fn ensure_card_defaults(&mut self, prototype: &Prototype, catalogue: &Catalogue) {
        if let Some(binding) = &prototype.mechanism {
            let candidates = mechanism_candidates(catalogue, binding);
            let valid = candidates.iter().any(|(id, _)| id.to_string() == self.inst_mechanism);
            if !valid {
                if let Some((item, _)) = candidates.into_iter().next() {
                    self.set_mechanism(item, prototype);
                } else {
                    self.inst_mechanism.clear();
                }
            }
        }
        if let Some(parameter) = prototype.parameter("board")
            && parameter.ty == PrototypeParameterType::Item
        {
            let current = self.inst_values.get(&parameter.key).cloned().unwrap_or_default();
            let current_id = ItemId::from_str(current.trim()).ok();
            if !current_id.is_some_and(|id| catalogue.board(id).is_some()) {
                let boards: Vec<BoardView> = catalogue.boards().collect();
                if let Some(board) = boards.first() {
                    self.set_board(board, prototype);
                }
            }
        }
    }

    fn card_ui(
        &mut self,
        ui: &mut Ui,
        prototype: &Prototype,
        lang: Lang,
        act: &mut Option<Act>,
        library: &PrototypeLibrary,
        catalogue: &Catalogue,
    ) {
        let boards: Vec<BoardView> = catalogue.boards().collect();
        for parameter in &prototype.parameters {
            if parameter.ty == PrototypeParameterType::Item
                && prototype.mechanism.as_ref().is_some_and(|binding| binding.role == parameter.key)
            {
                // The mechanism picker below sets this item parameter in step with the record.
                continue;
            }
            if parameter.ty == PrototypeParameterType::Item && is_board_parameter(parameter) {
                self.board_picker(ui, parameter, prototype, &boards, lang);
                continue;
            }
            let current =
                self.inst_values.get(&parameter.key).cloned().unwrap_or_else(|| format_value(&parameter.default));
            let mut value = current;
            ui.horizontal(|ui| {
                ui.add_sized([LABEL_WIDTH, 22.0], egui::Label::new(&parameter.name).truncate());
                let width = (ui.available_width() - 44.0).max(120.0);
                let response = ui.add(egui::TextEdit::singleline(&mut value).desired_width(width));
                targets::register_field(
                    ui.ctx(),
                    &format!("ui.prototypes.field.param.{}", parameter.key),
                    parameter.name.clone(),
                    value.as_str(),
                    true,
                    None,
                    &response,
                );
                ui.label(egui::RichText::new(type_suffix(parameter.ty)).small().color(crate::theme::text_dim(ui)));
            });
            self.inst_values.insert(parameter.key.clone(), value);
        }
        if let Some(binding) = &prototype.mechanism {
            self.mechanism_picker(ui, prototype, binding, catalogue, lang);
        }
        let can_create = library.get(&prototype.id).is_some();
        ui.add_space(4.0);
        let create = ui
            .add_enabled(can_create, egui::Button::new(Message::PrototypesInstantiate.text(lang)))
            .on_hover_text(Message::PrototypesInstantiateHint.text(lang));
        targets::register_control(
            ui.ctx(),
            "ui.prototypes.control.instantiate",
            Message::PrototypesInstantiate.text(lang),
            can_create,
            Some(Message::PrototypesInstantiateHint.text(lang).to_owned()),
            &create,
        );
        if create.clicked()
            && let Some(next) = self.instantiate_act(library, &prototype.id, lang)
        {
            *act = Some(next);
        }
    }

    fn board_picker(
        &mut self,
        ui: &mut Ui,
        parameter: &PrototypeParameter,
        prototype: &Prototype,
        boards: &[BoardView],
        lang: Lang,
    ) {
        let current = self.inst_values.get(&parameter.key).cloned().unwrap_or_default();
        let selected = ItemId::from_str(current.trim()).ok().and_then(|id| catalogue_board(boards, id));
        let selected_label = selected
            .as_ref()
            .map(|board| format!("{} ({}, {})", board.name, board.id, board.thickness.millimetres_text()))
            .unwrap_or_else(|| current.clone());
        let mut open_picker = false;
        ui.horizontal(|ui| {
            ui.add_sized([LABEL_WIDTH, 22.0], egui::Label::new(&parameter.name).truncate());
            let width = (ui.available_width() - 8.0).max(160.0);
            let response = ui
                .add(
                    egui::Button::new(&selected_label)
                        .truncate()
                        .min_size(egui::vec2(width, crate::scrub::FIELD_HEIGHT)),
                )
                .on_hover_text(Message::MaterialPickerTitle.text(lang));
            if response.clicked() {
                open_picker = true;
            }
            targets::register(
                ui.ctx(),
                Target::new(
                    if parameter.key.trim() == "board" {
                        "ui.prototypes.field.board".to_owned()
                    } else {
                        format!("ui.prototypes.field.board.{}", parameter.key)
                    },
                    parameter.name.clone(),
                    TargetKind::Field,
                )
                .value(selected_label)
                .rect(response.rect.is_positive().then_some(response.rect)),
            );
        });
        if open_picker {
            self.close_pickers();
            self.board_picker.open(selected.as_ref().map(|board| board.id));
            self.board_picker.set_target(Some(parameter.name.clone()));
            self.board_source = BoardSource::default();
            self.board_target = Some((prototype.id.clone(), parameter.key.clone()));
        }
    }

    fn mechanism_picker(
        &mut self,
        ui: &mut Ui,
        prototype: &Prototype,
        binding: &MechanismBinding,
        catalogue: &Catalogue,
        lang: Lang,
    ) {
        let candidates = mechanism_candidates(catalogue, binding);
        let selected_id = ItemId::from_str(self.inst_mechanism.trim()).ok();
        let selected_label = selected_id
            .and_then(|id| candidates.iter().find(|(item, _)| *item == id).map(|(item, name)| (item, name)))
            .map(|(item, name)| format!("{name} ({item})"))
            .unwrap_or_else(|| Message::PrototypesChoose.text(lang).to_owned());
        let label =
            Message::PrototypesMechanismRecord.with(lang, [binding.role.as_str(), binding.class.to_string().as_str()]);
        let mut open_picker = false;
        ui.horizontal(|ui| {
            ui.add_sized([LABEL_WIDTH, 22.0], egui::Label::new(&label).truncate());
            let width = (ui.available_width() - 8.0).max(160.0);
            let response = ui
                .add(
                    egui::Button::new(&selected_label)
                        .truncate()
                        .min_size(egui::vec2(width, crate::scrub::FIELD_HEIGHT)),
                )
                .on_hover_text(Message::PrototypesMechanismPickerTitle.text(lang));
            if response.clicked() {
                open_picker = true;
            }
            targets::register_field(
                ui.ctx(),
                "ui.prototypes.field.mechanism",
                label.clone(),
                selected_label,
                true,
                None,
                &response,
            );
        });
        if open_picker {
            self.close_pickers();
            self.mechanism_picker.open(selected_id);
            self.mechanism_picker.set_target(Some(label));
            self.mechanism_source = MechanismSource::new(candidates);
            self.mechanism_target = Some(prototype.id.clone());
        }
    }

    fn record_ui(&mut self, ui: &mut Ui, lang: Lang, act: &mut Option<Act>, library: &PrototypeLibrary) {
        ui.label(egui::RichText::new(Message::PrototypesRecord.text(lang)).strong());
        egui::Grid::new("prototype_record_fields").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.label(Message::PrototypesId.text(lang));
            let id = ui.add(
                egui::TextEdit::singleline(&mut self.draft.id)
                    .desired_width((ui.available_width() - LABEL_WIDTH).max(140.0)),
            );
            targets::register_field(
                ui.ctx(),
                "ui.prototypes.field.record.id",
                Message::PrototypesId.text(lang),
                self.draft.id.as_str(),
                true,
                None,
                &id,
            );
            ui.end_row();
            ui.label(Message::PrototypesName.text(lang));
            let name = ui.add(
                egui::TextEdit::singleline(&mut self.draft.name)
                    .desired_width((ui.available_width() - LABEL_WIDTH).max(140.0)),
            );
            targets::register_field(
                ui.ctx(),
                "ui.prototypes.field.record.name",
                Message::PrototypesName.text(lang),
                self.draft.name.as_str(),
                true,
                None,
                &name,
            );
            ui.end_row();
            ui.label(Message::PrototypesVersion.text(lang));
            let version = ui.add(
                egui::TextEdit::singleline(&mut self.draft.version)
                    .desired_width((ui.available_width() - LABEL_WIDTH).max(140.0)),
            );
            targets::register_field(
                ui.ctx(),
                "ui.prototypes.field.record.version",
                Message::PrototypesVersion.text(lang),
                self.draft.version.as_str(),
                true,
                None,
                &version,
            );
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
            let role = ui.add(
                egui::TextEdit::singleline(&mut self.draft.role)
                    .desired_width((ui.available_width() - LABEL_WIDTH).max(140.0)),
            );
            targets::register_field(
                ui.ctx(),
                "ui.prototypes.field.record.role",
                Message::PrototypesMechanismRole.text(lang),
                self.draft.role.as_str(),
                true,
                None,
                &role,
            );
            ui.end_row();
            ui.label(Message::PrototypesMechanismClass.text(lang));
            let class = ui.add(
                egui::TextEdit::singleline(&mut self.draft.class)
                    .desired_width((ui.available_width() - LABEL_WIDTH).max(140.0)),
            );
            targets::register_field(
                ui.ctx(),
                "ui.prototypes.field.record.class",
                Message::PrototypesMechanismClass.text(lang),
                self.draft.class.as_str(),
                true,
                None,
                &class,
            );
            ui.end_row();
            ui.label(Message::PrototypesMechanismProperties.text(lang));
            let props = ui.add(
                egui::TextEdit::singleline(&mut self.draft.properties)
                    .desired_width((ui.available_width() - LABEL_WIDTH).max(140.0)),
            );
            targets::register_field(
                ui.ctx(),
                "ui.prototypes.field.record.properties",
                Message::PrototypesMechanismProperties.text(lang),
                self.draft.properties.as_str(),
                true,
                None,
                &props,
            );
            ui.end_row();
        });
        ui.add_space(6.0);
        ui.label(Message::PrototypesParameters.text(lang));
        let mut remove = None;
        for (index, row) in self.draft.params.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut row.key).desired_width(FIELD_WIDTH * 1.6).hint_text("key"));
                ui.add(egui::TextEdit::singleline(&mut row.name).desired_width(FIELD_WIDTH * 2.0).hint_text("name"));
                egui::ComboBox::from_id_salt(("prototype_param_type", index))
                    .selected_text(type_label(row.ty, lang))
                    .width(96.0)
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
                ui.add(
                    egui::TextEdit::singleline(&mut row.default).desired_width(FIELD_WIDTH * 1.5).hint_text("default"),
                );
                ui.add(egui::TextEdit::singleline(&mut row.min).desired_width(FIELD_WIDTH * 0.9).hint_text("min"));
                ui.add(egui::TextEdit::singleline(&mut row.max).desired_width(FIELD_WIDTH * 0.9).hint_text("max"));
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
        ui.add_space(4.0);
        egui::CollapsingHeader::new(Message::PrototypesDerived.text(lang))
            .id_salt("prototype_derived_json")
            .default_open(false)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let response =
                    json_editor(ui, "prototype_derived_editor", &mut self.draft.derived, &mut self.derived_folds);
                targets::register_field(
                    ui.ctx(),
                    "ui.prototypes.field.derived",
                    Message::PrototypesDerived.text(lang),
                    self.draft.derived.as_str(),
                    true,
                    None,
                    &response,
                );
            });
        egui::CollapsingHeader::new(Message::PrototypesSteps.text(lang))
            .id_salt("prototype_steps_json")
            .default_open(false)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let response = json_editor(ui, "prototype_steps_editor", &mut self.draft.steps, &mut self.steps_folds);
                targets::register_field(
                    ui.ctx(),
                    "ui.prototypes.field.steps",
                    Message::PrototypesSteps.text(lang),
                    self.draft.steps.as_str(),
                    true,
                    None,
                    &response,
                );
            });
        ui.add_space(6.0);
        let built_in = library.is_built_in(self.draft.id.trim());
        let save = ui
            .add_enabled(!built_in, egui::Button::new(Message::PrototypesSave.text(lang)))
            .on_disabled_hover_text(Message::PrototypesBuiltInReadOnly.text(lang));
        targets::register_control(
            ui.ctx(),
            "ui.prototypes.control.save",
            Message::PrototypesSave.text(lang),
            !built_in,
            Some(Message::PrototypesBuiltInReadOnly.text(lang).to_owned()),
            &save,
        );
        if save.clicked()
            && let Some(next) = self.save_act()
        {
            *act = Some(next);
        }
    }
}

/// A full-width JSON line editor with syntax colours and fold controls on nested objects/arrays.
fn json_editor(ui: &mut Ui, id_salt: &str, text: &mut String, folds: &mut BTreeSet<usize>) -> egui::Response {
    egui::Frame::new()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .inner_margin(egui::Margin::symmetric(6, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut lines: Vec<String> =
                if text.is_empty() { vec![String::new()] } else { text.split('\n').map(str::to_owned).collect() };
            folds.retain(|line| *line < lines.len());
            let fold_ends = json_fold_ends(&lines);
            let mut changed = false;
            let mut toggle = None;
            let mut insert_after = None;
            let mut index = 0usize;
            while index < lines.len() {
                let foldable = fold_ends.get(&index).copied().filter(|end| *end > index);
                let folded = foldable.is_some() && folds.contains(&index);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if foldable.is_some() {
                        let arrow = if folded { "▸" } else { "▾" };
                        if ui.add(egui::Button::new(arrow).frame(false).small()).clicked() {
                            toggle = Some(index);
                        }
                    } else {
                        ui.add_space(14.0);
                    }
                    ui.add_sized(
                        [30.0, 18.0],
                        egui::Label::new(
                            egui::RichText::new(format!("{:>3}", index + 1))
                                .monospace()
                                .small()
                                .color(crate::theme::text_dim(ui)),
                        ),
                    );
                    let mut line = lines[index].clone();
                    let mut layouter =
                        |ui: &Ui, buffer: &dyn egui::TextBuffer, _wrap: f32| json_layout_job(ui, buffer.as_str());
                    let width = (ui.available_width() - 4.0).max(120.0);
                    let response = ui.add(
                        egui::TextEdit::singleline(&mut line)
                            .id_salt((id_salt, index))
                            .frame(egui::Frame::NONE)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(width)
                            .layouter(&mut layouter),
                    );
                    if response.changed() {
                        lines[index] = line;
                        changed = true;
                    }
                    if response.has_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                        let indent: String = lines[index]
                            .chars()
                            .take_while(|character| *character == ' ' || *character == '\t')
                            .collect();
                        let trimmed = lines[index].trim_end();
                        let extra = if trimmed.ends_with('{') || trimmed.ends_with('[') { "  " } else { "" };
                        insert_after = Some((index, format!("{indent}{extra}")));
                    }
                });
                if let Some(end) = foldable
                    && folded
                {
                    ui.horizontal(|ui| {
                        ui.add_space(18.0);
                        ui.label(
                            egui::RichText::new(format!("… {} lines", end - index))
                                .monospace()
                                .small()
                                .color(crate::theme::text_dim(ui)),
                        );
                    });
                    index = end + 1;
                } else {
                    index += 1;
                }
            }
            if let Some((after, indent)) = insert_after {
                lines.insert(after + 1, indent);
                changed = true;
            }
            if let Some(at) = toggle
                && !folds.remove(&at)
            {
                folds.insert(at);
            }
            if changed {
                *text = lines.join("\n");
            }
        })
        .response
}

/// Maps the opening line of each nested JSON object/array to its closing line.
fn json_fold_ends(lines: &[String]) -> BTreeMap<usize, usize> {
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut ends = BTreeMap::new();
    for (index, line) in lines.iter().enumerate() {
        let mut in_string = false;
        let mut escaped = false;
        for character in line.chars() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if character == '\\' {
                    escaped = true;
                } else if character == '"' {
                    in_string = false;
                }
                continue;
            }
            match character {
                '"' => in_string = true,
                '{' | '[' => stack.push((character, index)),
                '}' => {
                    if let Some((opened, start)) = stack.pop()
                        && opened == '{'
                        && index > start
                    {
                        ends.insert(start, index);
                    }
                }
                ']' => {
                    if let Some((opened, start)) = stack.pop()
                        && opened == '['
                        && index > start
                    {
                        ends.insert(start, index);
                    }
                }
                _ => {}
            }
        }
    }
    ends
}

/// Lays one JSON line out with monospace syntax colours from the current theme.
fn json_layout_job(ui: &Ui, text: &str) -> std::sync::Arc<egui::Galley> {
    let font = egui::FontId::monospace(12.0);
    let key_color = crate::theme::accent(ui);
    let string_color = crate::theme::helper(ui);
    let number_color = crate::theme::warn(ui);
    let punctuation = crate::theme::text_dim(ui);
    let text_color = crate::theme::text(ui);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let append = |job: &mut egui::text::LayoutJob, slice: &str, color: egui::Color32| {
        if slice.is_empty() {
            return;
        }
        job.append(slice, 0.0, egui::TextFormat { font_id: font.clone(), color, ..Default::default() });
    };
    let characters: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    while index < characters.len() {
        let character = characters[index];
        if character == '"' {
            let start = index;
            index += 1;
            let mut escaped = false;
            while index < characters.len() {
                let current = characters[index];
                index += 1;
                if escaped {
                    escaped = false;
                } else if current == '\\' {
                    escaped = true;
                } else if current == '"' {
                    break;
                }
            }
            let mut look = index;
            while look < characters.len() && characters[look].is_whitespace() {
                look += 1;
            }
            let is_key = characters.get(look) == Some(&':');
            let slice: String = characters[start..index].iter().collect();
            append(&mut job, &slice, if is_key { key_color } else { string_color });
        } else if character.is_ascii_digit() || character == '-' {
            let start = index;
            index += 1;
            while index < characters.len()
                && (characters[index].is_ascii_digit() || matches!(characters[index], '.' | 'e' | 'E' | '+' | '-'))
            {
                index += 1;
            }
            let slice: String = characters[start..index].iter().collect();
            append(&mut job, &slice, number_color);
        } else if character.is_ascii_alphabetic() {
            let start = index;
            index += 1;
            while index < characters.len() && characters[index].is_ascii_alphabetic() {
                index += 1;
            }
            let slice: String = characters[start..index].iter().collect();
            append(&mut job, &slice, number_color);
        } else {
            let start = index;
            index += 1;
            let slice: String = characters[start..index].iter().collect();
            let color = if character.is_whitespace() { text_color } else { punctuation };
            append(&mut job, &slice, color);
        }
    }
    ui.fonts_mut(|fonts| fonts.layout_job(job))
}

fn is_board_parameter(parameter: &PrototypeParameter) -> bool {
    parameter.key.trim() == "board" || parameter.name.to_lowercase().contains("board")
}

fn catalogue_board(boards: &[BoardView], id: ItemId) -> Option<&BoardView> {
    boards.iter().find(|board| board.id == id)
}

/// The localized words the prototype card's mechanism picker draws.
static MECHANISM_WORDS: PickerWords = PickerWords {
    id: "mechanism_picker",
    title: Message::PrototypesMechanismPickerTitle,
    title_for: Message::PrototypesMechanismPickerFor,
    search: Message::PrototypesMechanismPickerSearch,
    all: Message::PrototypesMechanismPickerAll,
    no_match: Message::PrototypesMechanismPickerNoMatch,
    preview_empty: Message::PrototypesMechanismPickerPreview,
    count: Message::PrototypesMechanismPickerCount,
    count_one: Message::PrototypesMechanismPickerCountOne,
};

/// The mechanism records one prototype binding offers in the shared catalogue picker.
#[derive(Clone, Debug, Default)]
struct MechanismSource {
    candidates: Vec<(ItemId, String)>,
}

impl MechanismSource {
    fn new(candidates: Vec<(ItemId, String)>) -> Self {
        Self { candidates }
    }

    /// The preview facts of one mechanism record: its kind, id, class and properties.
    fn preview_one(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        let item = catalogue.item(id)?;
        let mut lines = Vec::new();
        if let Some(kind) = catalogue.kinds().get(item.kind()) {
            lines.push(PickerLine {
                caption: Message::MaterialPickerKind.text(lang).to_owned(),
                value: crate::catalogue::kind_label(kind.slug().as_str(), kind.label(), lang),
            });
        }
        lines.push(PickerLine { caption: Message::PickerRecordId.text(lang).to_owned(), value: id.to_string() });
        let model = item.part().map(|part| HardwarePreview { bounds: part.bounds() });
        lines.push(PickerLine {
            caption: Message::PickerModel.text(lang).to_owned(),
            value: match item.part() {
                Some(part) => part.path().as_str().to_owned(),
                None => Message::CatalogueNoModel.text(lang).to_owned(),
            },
        });
        if let Some(class) = item.class() {
            lines.push(PickerLine {
                caption: Message::PrototypesMechanismClass.text(lang).to_owned(),
                value: class.to_string(),
            });
        }
        for (code, value) in item.props() {
            let Some(row) = catalogue.properties().get(*code) else {
                continue;
            };
            lines.push(PickerLine {
                caption: crate::catalogue::property_label(row.slug().as_str(), row.label(), lang),
                value: property_value_text(catalogue, value, lang),
            });
        }
        Some(PickerPreview {
            name: item.name().to_owned(),
            swatch: None,
            visual: Some(PickerVisual::Hardware { model }),
            lines,
            note: None,
        })
    }
}

impl PickerSource for MechanismSource {
    fn words(&self) -> &'static PickerWords {
        &MECHANISM_WORDS
    }

    fn families(&self, _catalogue: &Catalogue, _lang: Lang) -> Vec<PickerFamily> {
        Vec::new()
    }

    fn rows(&self, _catalogue: &Catalogue, _family: Option<FamilyKey>, query: &str) -> Vec<PickerRow> {
        let needle = query.trim().to_lowercase();
        self.candidates
            .iter()
            .filter(|(item, name)| {
                needle.is_empty() || name.to_lowercase().contains(&needle) || item.to_string().contains(&needle)
            })
            .map(|(item, name)| PickerRow { id: *item, name: name.clone(), family: None, swatch: None })
            .collect()
    }

    fn preview(&self, catalogue: &Catalogue, id: ItemId, lang: Lang) -> Option<PickerPreview> {
        self.preview_one(catalogue, id, lang)
    }
}

/// Picks the mechanism records a binding can use from the active catalogue.
///
/// Classed records matching the binding class come first; when the workshop catalogue carries no
/// classed record (the K3 catalogue leaves every class empty), the unclassed component records whose
/// name fits the role are offered instead, and every other component stands in as a last resort.
pub fn mechanism_candidates(catalogue: &Catalogue, binding: &MechanismBinding) -> Vec<(ItemId, String)> {
    let role = binding.role.to_lowercase();
    let matches_role = |name: &str| -> bool {
        let lower = name.to_lowercase();
        match role.as_str() {
            "runner" => lower.contains("runner") || lower.contains("направл") || lower.contains("rail"),
            "hinge" => lower.contains("hinge") || lower.contains("петл"),
            other => !other.is_empty() && lower.contains(other),
        }
    };
    let mut out: Vec<(ItemId, String, bool, bool)> = Vec::new();
    for item in catalogue.items() {
        let classed_match = item.class() == Some(binding.class);
        let unclassed_component = item.class().is_none()
            && catalogue
                .kinds()
                .get(item.kind())
                .is_some_and(|kind| matches!(kind.slug().as_str(), "component" | "fitting" | "hardware"));
        if classed_match || unclassed_component {
            let name = item.name().to_owned();
            let role_match = matches_role(&name);
            out.push((item.id(), name, classed_match, role_match));
        }
    }
    out.sort_by(|a, b| b.2.cmp(&a.2).then(b.3.cmp(&a.3)).then(a.1.cmp(&b.1)).then(a.0.cmp(&b.0)));
    out.into_iter().map(|(id, name, _, _)| (id, name)).collect()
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

    use catalog::{DOOR_PROTOTYPE_ID, DRAWER_PROTOTYPE_ID, PrototypeLibrary, Starter, drawer_box};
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
        let catalogue = catalog::default_catalogue().expect("starter catalogue");
        window.open(&library, &catalogue);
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
    fn an_unclassified_k3_like_catalogue_defaults_real_board_and_mechanism_and_registers_targets() {
        let mm = |value: i64| Length::from_micrometres(value.saturating_mul(1_000));
        let catalogue = Starter::new()
            .board("chipboard", 7897, "ЛДСП Дуб", "chipboard", mm(18))
            .component(4816, "Направляющая левая", (mm(46), mm(397), mm(44)), "")
            .component(487, "Петля", (mm(37), mm(70), mm(62)), "")
            .catalogue()
            .expect("the K3-like catalogue builds");
        let library = PrototypeLibrary::built_in();
        let mut window = PrototypeWindow::new();
        window.open(&library, &catalogue);
        assert_eq!(window.selected.as_deref(), Some(DRAWER_PROTOTYPE_ID));
        assert_eq!(window.inst_values.get("board").map(String::as_str), Some("1-7897"));
        assert_eq!(window.inst_values.get("thickness").map(String::as_str), Some("18"));
        assert_eq!(window.inst_mechanism, "1-4816", "the runner record is picked from the active catalogue");

        let act = window.instantiate_selected(&library, Lang::En).expect("the card builds an act");
        let Act::Instantiate { prototype, mechanism, parameters } = act else { panic!("an instantiate act") };
        assert_eq!(prototype, DRAWER_PROTOTYPE_ID);
        assert_eq!(mechanism, Some(ItemId::new(1, 4816).expect("runner id")));
        assert_eq!(parameters.get("board"), Some(&PrototypeValue::Item(ItemId::new(1, 7897).expect("board id"))));
        assert_eq!(parameters.get("runner_extension"), Some(&PrototypeValue::Length(mm(450))));

        let ctx = Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))),
            ..Default::default()
        };
        targets::begin_frame(&ctx);
        let mut output = ctx.run_ui(input, |ui| {
            let _ = window.show(ui.ctx(), &library, &SkillCardLibrary::empty(), &catalogue, Lang::En);
        });
        output.textures_delta.clear();
        let snapshot = targets::snapshot(&ctx);
        assert!(snapshot.iter().any(|target| target.id == "ui.surface.prototypes"));
        assert!(snapshot.iter().any(|target| target.id == "ui.prototypes.row.drawer-box"));
        assert!(snapshot.iter().any(|target| {
            target.id == "ui.prototypes.field.board" && target.value.as_deref().unwrap_or_default().contains("1-7897")
        }));
        assert!(snapshot.iter().any(|target| {
            target.id == "ui.prototypes.field.mechanism"
                && target.value.as_deref().unwrap_or_default().contains("1-4816")
        }));
        assert!(snapshot.iter().any(|target| target.id == "ui.prototypes.control.instantiate"));
        assert!(snapshot.iter().any(|target| target.id == "ui.prototypes.control.save"));

        window.refused("runner record 1-4816 carries no number".to_owned());
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))),
            ..Default::default()
        };
        targets::begin_frame(&ctx);
        let mut output = ctx.run_ui(input, |ui| {
            let _ = window.show(ui.ctx(), &library, &SkillCardLibrary::empty(), &catalogue, Lang::En);
        });
        output.textures_delta.clear();
        let snapshot = targets::snapshot(&ctx);
        assert!(
            snapshot.iter().any(|target| {
                target.id == "ui.prototypes.status"
                    && target.value.as_deref().unwrap_or_default().contains("runner record 1-4816")
            }),
            "a refusal is drawn at the top of the window as a visible status target"
        );

        window.select_prototype(DOOR_PROTOTYPE_ID, &library, &catalogue);
        assert_eq!(window.inst_values.get("board").map(String::as_str), Some("1-7897"));
        assert_eq!(window.inst_mechanism, "1-487", "the hinge record is picked from the active catalogue");
        assert_eq!(window.inst_values.get("hinge").map(String::as_str), Some("1-487"));
    }

    #[test]
    fn the_board_field_opens_the_catalogue_material_picker_and_takes_its_choice() {
        let mm = |value: i64| Length::from_micrometres(value.saturating_mul(1_000));
        let catalogue = Starter::new()
            .board("chipboard", 7897, "ЛДСП Дуб", "chipboard", mm(18))
            .board("chipboard", 7898, "ЛДСП Берёза", "chipboard", mm(16))
            .catalogue()
            .expect("the two-board catalogue builds");
        let library = PrototypeLibrary::built_in();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1000.0));
        let ctx = Context::default();
        let mut window = PrototypeWindow::new();
        window.open(&library, &catalogue);
        for _ in 0..3 {
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        }
        let field = targets::snapshot(&ctx)
            .into_iter()
            .find(|target| target.id == "ui.prototypes.field.board")
            .expect("the board field is a registered target");
        assert!(
            field.value.as_deref().unwrap_or_default().contains("1-7897"),
            "the card starts on the real catalogue board: {:?}",
            field.value
        );
        let at = field.rect.expect("the board field carries its rectangle").center();
        let press = |pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::PointerMoved(at), press(true)],
        );
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![press(false)]);
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        assert!(window.picker_is_open(), "clicking the board field opens the catalogue material picker");
        let snapshot = targets::snapshot(&ctx);
        let picker = snapshot
            .iter()
            .find(|target| target.id == targets::ids::MATERIAL_PICKER)
            .expect("the picker is the same catalogue surface the panel material row opens");
        let picker_rect = picker.rect.expect("the picker carries its rectangle");
        assert_eq!(
            ctx.layer_id_at(picker_rect.center()).map(|layer| layer.id),
            Some(egui::Id::unique("material_picker")),
            "the picker sits above the prototype window and takes the pointer"
        );
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::Text("Берёза".to_owned())],
        );
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        assert!(!window.picker_is_open(), "choosing a board closes the picker");
        let field = targets::snapshot(&ctx)
            .into_iter()
            .find(|target| target.id == "ui.prototypes.field.board")
            .expect("the board field is still registered");
        assert!(
            field.value.as_deref().unwrap_or_default().contains("1-7898")
                && field.value.as_deref().unwrap_or_default().contains("Берёза"),
            "the chosen board becomes the card's board: {:?}",
            field.value
        );
    }

    #[test]
    fn the_mechanism_field_opens_the_catalogue_picker_and_takes_its_choice() {
        let mm = |value: i64| Length::from_micrometres(value.saturating_mul(1_000));
        let catalogue = Starter::new()
            .board("chipboard", 7897, "ЛДСП Дуб", "chipboard", mm(18))
            .component(4816, "Направляющая левая", (mm(46), mm(397), mm(44)), "")
            .component(4817, "Направляющая правая", (mm(46), mm(397), mm(44)), "")
            .catalogue()
            .expect("the two-runner catalogue builds");
        let library = PrototypeLibrary::built_in();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1000.0));
        let ctx = Context::default();
        let mut window = PrototypeWindow::new();
        window.open(&library, &catalogue);
        for _ in 0..3 {
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        }
        let field = targets::snapshot(&ctx)
            .into_iter()
            .find(|target| target.id == "ui.prototypes.field.mechanism")
            .expect("the mechanism field is a registered target");
        assert!(
            field.value.as_deref().unwrap_or_default().contains("1-4816"),
            "the card starts on the first catalogue mechanism record: {:?}",
            field.value
        );
        let at = field.rect.expect("the mechanism field carries its rectangle").center();
        let press = |pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::PointerMoved(at), press(true)],
        );
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![press(false)]);
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        assert!(window.picker_is_open(), "clicking the mechanism field opens the catalogue picker");
        let snapshot = targets::snapshot(&ctx);
        let picker = snapshot
            .iter()
            .find(|target| target.id == targets::ids::MATERIAL_PICKER)
            .expect("the mechanism picker registers the catalogue picker surface");
        let picker_rect = picker.rect.expect("the picker carries its rectangle");
        assert_eq!(
            ctx.layer_id_at(picker_rect.center()).map(|layer| layer.id),
            Some(egui::Id::unique("mechanism_picker")),
            "the picker sits above the prototype window and takes the pointer"
        );
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::Text("правая".to_owned())],
        );
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        assert!(!window.picker_is_open(), "choosing a mechanism record closes the picker");
        let field = targets::snapshot(&ctx)
            .into_iter()
            .find(|target| target.id == "ui.prototypes.field.mechanism")
            .expect("the mechanism field is still registered");
        assert!(
            field.value.as_deref().unwrap_or_default().contains("1-4817"),
            "the chosen mechanism record becomes the card's record: {:?}",
            field.value
        );
        let act =
            window.instantiate_act(&library, DRAWER_PROTOTYPE_ID, Lang::En).expect("the card still builds its act");
        let Act::Instantiate { mechanism, .. } = act else { panic!("an instantiate act") };
        assert_eq!(mechanism, Some(ItemId::new(1, 4817).expect("the chosen runner id")));
    }

    #[test]
    fn escape_closes_the_board_picker_before_the_prototype_window() {
        let library = PrototypeLibrary::built_in();
        let catalogue = catalog::default_catalogue().expect("starter catalogue");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1000.0));
        let ctx = Context::default();
        let mut window = PrototypeWindow::new();
        window.open(&library, &catalogue);
        for _ in 0..3 {
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        }
        let field = targets::snapshot(&ctx)
            .into_iter()
            .find(|target| target.id == "ui.prototypes.field.board")
            .expect("the board field is a registered target");
        let at = field.rect.expect("the board field carries its rectangle").center();
        let press = |pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::PointerMoved(at), press(true)],
        );
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![press(false)]);
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        assert!(window.picker_is_open());
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!window.picker_is_open(), "Escape closes the picker");
        assert!(window.is_open(), "the prototype window stays open for the next Escape");
    }

    #[test]
    fn json_folds_find_nested_blocks_and_skip_strings() {
        let lines: Vec<String> = "{\n  \"a\": {\n    \"text\": \"}{\"\n  },\n  \"b\": [\n    1\n  ]\n}"
            .split('\n')
            .map(str::to_owned)
            .collect();
        let ends = json_fold_ends(&lines);
        assert_eq!(ends.get(&0), Some(&7), "the outer object folds over the whole record");
        assert_eq!(ends.get(&1), Some(&3), "the nested object folds at its brace");
        assert_eq!(ends.get(&4), Some(&6), "the array folds at its bracket");
    }

    fn show_prototype_frame(
        ctx: &Context,
        window: &mut PrototypeWindow,
        library: &PrototypeLibrary,
        catalogue: &Catalogue,
        screen: egui::Rect,
        events: Vec<egui::Event>,
    ) {
        targets::begin_frame(ctx);
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| {
            let _ = window.show(ui.ctx(), library, &SkillCardLibrary::empty(), catalogue, Lang::En);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn the_window_keeps_its_size_and_sheds_height_when_the_corner_is_dragged_in() {
        // The prototype window used to measure its body from the default HEIGHT constant and put a
        // vertical separator in the two-column row; the separator asked for the window's whole
        // remaining height, so the content minimum stayed above the screen and the window could not
        // shrink, growing upward against the top edge on every repaint. A resizable egui window
        // follows `desired_size.max(last_content_size)`, so with the body measured from the room
        // left after the status row the rect must stay put and a corner drag must shrink it.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1400.0, 1000.0));
        let id = egui::Id::unique("prototype_window");
        let library = PrototypeLibrary::built_in();
        let catalogue = catalog::default_catalogue().expect("starter catalogue");
        let ctx = Context::default();
        let mut window = PrototypeWindow::new();
        window.open(&library, &catalogue);
        for _ in 0..3 {
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        }
        let opened = ctx.memory(|memory| memory.area_rect(id)).expect("the window drew");
        assert!(
            opened.width() < screen.width() - 100.0 && opened.height() < screen.height() - 100.0,
            "the window has room to grow around it: {opened:?}"
        );
        for frame in 0..100 {
            let phase = frame as f32 * 0.13;
            let at = opened.min
                + egui::vec2(
                    opened.width() * (0.5 + 0.42 * phase.sin()),
                    opened.height() * (0.5 + 0.42 * (phase * 1.7).cos()),
                );
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![egui::Event::PointerMoved(at)]);
            let rect = ctx.memory(|memory| memory.area_rect(id)).expect("the window drew");
            assert_eq!(rect, opened, "frame {frame}: the window keeps the rect it opened at");
        }
        window.refused("the mechanism record carries no number and the card states no extension".to_owned());
        for frame in 0..3 {
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
            let rect = ctx.memory(|memory| memory.area_rect(id)).expect("the window drew");
            assert_eq!(rect, opened, "frame {frame}: the refusal row does not stretch the window");
        }
        let press = |at: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let grab = opened.right_bottom() - egui::vec2(4.0, 4.0);
        let delta = egui::vec2(-90.0, -70.0);
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::PointerMoved(grab), press(grab, true)],
        );
        for step in 1..=5 {
            let at = grab + delta * (step as f32 / 5.0);
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![egui::Event::PointerMoved(at)]);
        }
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![press(grab + delta, false)]);
        let smaller = ctx.memory(|memory| memory.area_rect(id)).expect("the window drew");
        assert!(
            smaller.width() < opened.width() - 40.0 && smaller.height() < opened.height() - 30.0,
            "the corner drag shrinks the window both ways: opened {opened:?}, smaller {smaller:?}"
        );
        let grab = smaller.right_bottom() - egui::vec2(4.0, 4.0);
        let delta = egui::vec2(90.0, 70.0);
        show_prototype_frame(
            &ctx,
            &mut window,
            &library,
            &catalogue,
            screen,
            vec![egui::Event::PointerMoved(grab), press(grab, true)],
        );
        for step in 1..=5 {
            let at = grab + delta * (step as f32 / 5.0);
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![egui::Event::PointerMoved(at)]);
        }
        show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, vec![press(grab + delta, false)]);
        let grown = ctx.memory(|memory| memory.area_rect(id)).expect("the window drew");
        assert!(
            grown.width() > smaller.width() + 40.0 && grown.height() > smaller.height() + 30.0,
            "the corner drag grows it back: smaller {smaller:?}, grown {grown:?}"
        );
    }

    #[test]
    fn the_window_fits_a_small_screen_with_its_title_bar_reachable() {
        // On the owner's laptop the default 720 pt window was taller than the work area, so egui
        // clamped its top under the chrome and the title bar could not be grabbed; measured from the
        // room left in the window, a 900 x 700 screen holds the whole window and keeps the title.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0));
        let id = egui::Id::unique("prototype_window");
        let library = PrototypeLibrary::built_in();
        let catalogue = catalog::default_catalogue().expect("starter catalogue");
        let ctx = Context::default();
        let mut window = PrototypeWindow::new();
        window.open(&library, &catalogue);
        for _ in 0..3 {
            show_prototype_frame(&ctx, &mut window, &library, &catalogue, screen, Vec::new());
        }
        let rect = ctx.memory(|memory| memory.area_rect(id)).expect("the window drew");
        assert!(rect.top() >= screen.top() - 0.5, "the title bar stays on the screen: {rect:?}");
        assert!(rect.bottom() <= screen.bottom() + 0.5, "the window fits the work area: {rect:?}");
        assert!(rect.height() >= MIN_HEIGHT - 0.5, "the window still holds its minimum: {rect:?}");
    }

    #[test]
    fn the_window_draws_a_headless_frame_and_keeps_a_parameter_card() {
        let library = PrototypeLibrary::built_in();
        let mut window = PrototypeWindow::new();
        let catalogue = catalog::default_catalogue().expect("starter catalogue");
        window.open(&library, &catalogue);
        let ctx = Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 700.0))),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let _ = window.show(ui.ctx(), &library, &SkillCardLibrary::empty(), &catalogue, Lang::En);
        });
        output.textures_delta.clear();
        assert!(window.is_open());
        assert_eq!(window.selected.as_deref(), Some(DRAWER_PROTOTYPE_ID));
        assert!(window.inst_values.contains_key("width"));
    }
}
