//! The catalogue application's screen: one folder of nomenclature items, edited.
//!
//! The editor reads a catalogue and writes one record at a time (`docs/domain/nomenclature.md` §12,
//! §14, ADR 0158). It is not a second editor of the scene: it owns no document, it has no undo, and
//! its one write is a record plus the package's revision — the editor's undo history is untouched by
//! a catalogue revision (§13).
//!
//! Three facts shape the screen:
//!
//! - **it opens on a sentence, not on a failure.** A folder that does not read leaves the window open
//!   on what is wrong with it, because the person is holding a supplier's package and has to see the
//!   line the reader complains about.
//! - **the card shows the kind's rows, not the record's.** The fields come from the kind the item is
//!   of, so a package's own vocabulary arrives as fields and a workshop's property is editable the
//!   day its package declares it.
//! - **a save is one write and one sentence.** The card keeps a draft, the writer validates the
//!   candidate catalogue, and the package's revision moves last, so the editor applies the new rows
//!   at its next frame boundary without the maker restarting anything.
//!
//! What it is not: a 3D viewer (authoring a part is ordinary editor work on an empty document, ADR
//! 0149), a scene editor, or a place that writes a scene file.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use catalog::{
    Answer, Author, AxisDomain, AxisKey, AxisType, AxisValue, Catalogue, CatalogueSource, Column as CatalogueColumn,
    Currency, FieldType, FolderCode, FolderFilter, FolderSource, FolderWire, FolderWriter, KindCode, KindWire,
    MAX_AXES, MAX_CELLS, MAX_FIELDS, Money, NomenclatureItem, Pattern, PatternAlign, PatternCount, Price, Property,
    PropertyCode, PropertyType, PropertyTypeWire, PropertyValue, PropertyWire, Query, RecordFields, RecordOutcome,
    RecordRequest, RegistryWire, RuleAxis, RuleCell, RuleFamily, RuleField, RuleOwner, RuleTable, RuleTableParts,
    RuleValue, SetEntryWire, SetWire, Slug, Sort, Unit, UnitWire,
};
use egui::{Align, Layout, TextEdit, Ui, vec2};
use egui_extras::{Column as TableColumn, TableBuilder};
use model::{Appearance, ClassCode, ItemId};
use text::{Lang, Message};
use units::Length;

use crate::scrub::{CommitPolicy, Scrub};
use crate::theme;

/// The width of the navigator's column.
const NAVIGATOR_WIDTH: f32 = 210.0;
/// The room the status line keeps at the bottom.
const STATUS_HEIGHT: f32 = 36.0;
/// The narrowest the body may get before the columns give way.
const MIN_BODY: f32 = 240.0;
/// The filter bar and its separator above the Library body.
const FILTER_HEIGHT: f32 = 88.0;
/// The detail card's default width, its bounds, and the narrow bounds used at the 720 px window.
const CARD_DEFAULT: f32 = 360.0;
const CARD_MIN: f32 = 300.0;
const CARD_MAX: f32 = 520.0;
const CARD_NARROW: f32 = 300.0;
const TABLE_MIN: f32 = 240.0;
const TABLE_MIN_NARROW: f32 = 160.0;
/// The splitter between the table and the detail card.
const SPLITTER_WIDTH: f32 = 6.0;
/// The height of one row of the table.
const ROW_HEIGHT: f32 = 24.0;
/// How many refused rows the status line quotes: a list of forty lines is a report, not a sentence.
const REFUSALS_SHOWN: usize = 3;
/// The width of the card's label column, in points.
const CARD_LABEL_WIDTH: f32 = 92.0;
/// The label column of the registry editor, in points.
const REGISTRY_LABEL_WIDTH: f32 = 112.0;

/// The tab the window shows: one surface per tab, never one tab per kind (ADR 0257).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    /// The navigator, the table and the card.
    #[default]
    Library,
    /// The registries the records are read through.
    Registries,
    /// The packages the directory connects.
    Packages,
}

/// Which tree the navigator draws, and the order the table reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Navigator {
    /// The folder tree, with the records ordered by folder first.
    #[default]
    Folders,
    /// The kinds the packages declare, with the records grouped by kind.
    Kinds,
}

/// One package the catalogue connects: the folder it lives in and the number its items carry.
#[derive(Clone, Debug)]
struct PackageInfo {
    folder: String,
    id: u32,
    label: String,
    /// The workshop's content version the manifest declares.
    package_version: u32,
    /// The rule tables the package's manifest declares, so the window knows where one is written.
    rules: Vec<String>,
    /// How many records the connected directory holds for this package.
    records: usize,
    /// Whether the directory's own list marks the package read-only (ADR 0255).
    read_only: bool,
    /// The registry rows the package declares, as its file holds them.
    registry: catalog::RegistryWire,
}

/// A property's value while the person is typing it.
///
/// A length is held in millimetres because that is what the field shows and what the maker types; the
/// conversion to micrometres happens once, when the draft becomes a record (`AGENTS.md` §4.3).
#[derive(Clone, Debug, PartialEq)]
enum ValueDraft {
    /// A length in millimetres or a count.
    Number(f64),
    /// A price: the amount in minor units, and the record's price it was read from.
    ///
    /// The price keeps its currency and its provenance, so a card that rewrites the amount of an
    /// imported price keeps the currency the import wrote it in; the source turns into `Typed` only
    /// when the amount itself changes (`§11`).
    Money {
        /// The amount in whole minor units of the price's currency, kept exactly.
        minor: u64,
        /// The record's price, or `None` while the package names no currency to write one in.
        price: Option<Price>,
    },
    /// A text.
    Text(String),
    /// One slug of a closed list.
    Choice(String),
    /// One rule the package holds, or no choice yet.
    Rule(Option<String>),
    /// A value the card has no field for, kept exactly as the record holds it.
    Kept(PropertyValue),
}

/// The record being edited: everything the card shows, before it is a record again.
#[derive(Clone, Debug, PartialEq)]
struct Draft {
    id: ItemId,
    kind: KindCode,
    name: String,
    slug: String,
    archived: bool,
    /// The folder the record is filed in, when it is filed.
    folder: Option<FolderCode>,
    /// Whether the slug follows the name: a new record derives one until the person types their own.
    slug_follows_name: bool,
    /// One value per property the kind accepts.
    values: BTreeMap<PropertyCode, ValueDraft>,
    /// The render appearance the record wears, when it names one (O46).
    render_material: Option<Appearance>,
    /// Whether the record is not in the folder yet.
    is_new: bool,
}

/// One field of the card, used to mark and focus the field an inline refusal names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum FieldKey {
    Name,
    Slug,
    Property(PropertyCode),
    RenderMaterial,
}

/// Which registry row the Registries tab has open, by its package and code.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RegistryRow {
    Kind(u16),
    Set(u16),
    Property(u16),
    Unit(u16),
    Folder(u16),
}

/// Which control of the registry editor an inline refusal belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RegistryErrorField {
    Slug,
    Label,
    FieldType,
    Fields,
    Groups,
    Traits,
    Entries,
    Default(PropertyCode),
    Scale,
    Decimals,
    Parent,
}

/// The property type and its limits while a property row is edited.
#[derive(Clone, Debug, PartialEq, Eq)]
enum FieldTypeDraft {
    Length { min: String, max: String },
    Number { unit: String, min: String, max: String },
    Count { max: String },
    Text { max: String },
    Enum { values: Vec<String>, new_value: String },
    Bool,
    Money,
    Ref,
    Rule { family: RuleFamily },
    Date,
    Color,
    Asset,
}

/// One of the twelve property types, as the picker names them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldTypeChoice {
    Length,
    Number,
    Count,
    Text,
    Enum,
    Bool,
    Money,
    Ref,
    Rule,
    Date,
    Color,
    Asset,
}

impl FieldTypeChoice {
    const ALL: [Self; 12] = [
        Self::Length,
        Self::Number,
        Self::Count,
        Self::Text,
        Self::Enum,
        Self::Bool,
        Self::Money,
        Self::Ref,
        Self::Rule,
        Self::Date,
        Self::Color,
        Self::Asset,
    ];

    const fn label(self) -> Message {
        match self {
            Self::Length => Message::CatalogueTypeNameLength,
            Self::Number => Message::CatalogueTypeNameNumber,
            Self::Count => Message::CatalogueTypeNameCount,
            Self::Text => Message::CatalogueTypeNameText,
            Self::Enum => Message::CatalogueTypeNameEnum,
            Self::Bool => Message::CatalogueTypeNameBool,
            Self::Money => Message::CatalogueTypeNameMoney,
            Self::Ref => Message::CatalogueTypeNameRef,
            Self::Rule => Message::CatalogueTypeNameRule,
            Self::Date => Message::CatalogueTypeNameDate,
            Self::Color => Message::CatalogueTypeNameColor,
            Self::Asset => Message::CatalogueTypeNameAsset,
        }
    }

    const fn of(draft: &FieldTypeDraft) -> Self {
        match draft {
            FieldTypeDraft::Length { .. } => Self::Length,
            FieldTypeDraft::Number { .. } => Self::Number,
            FieldTypeDraft::Count { .. } => Self::Count,
            FieldTypeDraft::Text { .. } => Self::Text,
            FieldTypeDraft::Enum { .. } => Self::Enum,
            FieldTypeDraft::Bool => Self::Bool,
            FieldTypeDraft::Money => Self::Money,
            FieldTypeDraft::Ref => Self::Ref,
            FieldTypeDraft::Rule { .. } => Self::Rule,
            FieldTypeDraft::Date => Self::Date,
            FieldTypeDraft::Color => Self::Color,
            FieldTypeDraft::Asset => Self::Asset,
        }
    }

    fn draft(self) -> FieldTypeDraft {
        match self {
            Self::Length => FieldTypeDraft::Length { min: "1".to_owned(), max: "40".to_owned() },
            Self::Number => FieldTypeDraft::Number { unit: String::new(), min: "0".to_owned(), max: "100".to_owned() },
            Self::Count => FieldTypeDraft::Count { max: "10".to_owned() },
            Self::Text => FieldTypeDraft::Text { max: "64".to_owned() },
            Self::Enum => FieldTypeDraft::Enum { values: Vec::new(), new_value: String::new() },
            Self::Bool => FieldTypeDraft::Bool,
            Self::Money => FieldTypeDraft::Money,
            Self::Ref => FieldTypeDraft::Ref,
            Self::Rule => FieldTypeDraft::Rule { family: RuleFamily::Fastener },
            Self::Date => FieldTypeDraft::Date,
            Self::Color => FieldTypeDraft::Color,
            Self::Asset => FieldTypeDraft::Asset,
        }
    }
}

/// The value a new record starts at, while a set entry is edited.
#[derive(Clone, Debug, PartialEq, Eq)]
enum DefaultDraft {
    None,
    Length(String),
    Number(String),
    Count(String),
    Text(String),
    Enum(String),
    Bool(bool),
    /// A stored default of a type the window does not edit: kept byte for byte.
    Kept(PropertyValue),
}

/// One field a property group names, whether it is required and its default.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SetEntryDraft {
    property: PropertyCode,
    required: bool,
    default: DefaultDraft,
}

/// The row fields the registry editor is typing.
#[derive(Clone, Debug, PartialEq, Eq)]
enum RegistryFields {
    Kind {
        code: u16,
        slug: String,
        label: String,
        accepts: Vec<PropertyCode>,
        required: BTreeSet<PropertyCode>,
        sets: Vec<String>,
        traits: BTreeSet<catalog::Trait>,
    },
    Set {
        code: u16,
        slug: String,
        label: String,
        entries: Vec<SetEntryDraft>,
    },
    Property {
        code: u16,
        slug: String,
        label: String,
        ty: FieldTypeDraft,
        list: bool,
    },
    Unit {
        code: u16,
        slug: String,
        label: String,
        quantity: catalog::Quantity,
        scale: String,
        decimals: String,
    },
    Folder {
        code: u16,
        slug: String,
        label: String,
        parent: Option<FolderCode>,
    },
}

/// The registry row the Registries tab is editing, and the package it is written into.
#[derive(Clone, Debug)]
struct RegistryEdit {
    package: String,
    row: Option<RegistryRow>,
    fields: RegistryFields,
}

impl RegistryFields {
    fn kind(code: u16) -> Self {
        Self::Kind {
            code,
            slug: String::new(),
            label: String::new(),
            accepts: Vec::new(),
            required: BTreeSet::new(),
            sets: Vec::new(),
            traits: BTreeSet::new(),
        }
    }

    fn set(code: u16) -> Self {
        Self::Set { code, slug: String::new(), label: String::new(), entries: Vec::new() }
    }

    fn property(code: u16) -> Self {
        Self::Property {
            code,
            slug: String::new(),
            label: String::new(),
            ty: FieldTypeChoice::Length.draft(),
            list: false,
        }
    }

    fn unit(code: u16) -> Self {
        Self::Unit {
            code,
            slug: String::new(),
            label: String::new(),
            quantity: catalog::Quantity::Length,
            scale: "1".to_owned(),
            decimals: "0".to_owned(),
        }
    }

    fn folder(code: u16) -> Self {
        Self::Folder { code, slug: String::new(), label: String::new(), parent: None }
    }
}

/// A destructive bulk edit waiting for one confirmation.
#[derive(Clone, Debug)]
enum BulkConfirm {
    /// Archive every selected record.
    Archive,
    /// Write these property changes into every selected record.
    Values(Vec<(PropertyCode, PropertyValue)>),
}

/// An action an unsaved draft blocks until the person chooses Save, Discard or Cancel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Guarded {
    /// Open another record.
    Select(ItemId),
    /// Create a new record.
    NewItem,
    /// Read the folder again.
    Reload,
    /// Close the window.
    Close,
}

/// The catalogue application's state and its one screen.
///
/// The state is view state: which item is open, what the filter says, on which half of the column the
/// person is looking. Nothing here is a document, and nothing here is written to a scene file.
pub struct CatalogueEditor {
    root: PathBuf,
    source: FolderSource,
    packages: Vec<PackageInfo>,
    /// The directory as the last read left it, shared with the query worker when the shell runs one.
    catalogue: Option<Arc<Catalogue>>,
    /// Why the folder did not read, when it did not.
    refusal: Option<String>,
    /// The item the card shows.
    selection: Option<ItemId>,
    draft: Option<Draft>,
    /// The draft as it was loaded or saved, so an edit can be told from an untouched record.
    baseline: Option<Draft>,
    /// The action waiting for the person to save or discard the dirty draft.
    guard: Option<Guarded>,
    /// Whether the guard's Discard asked the shell to close the window.
    close_requested: bool,
    /// The package a new record goes into, as an index into [`CatalogueEditor::packages`].
    new_package: usize,
    /// Package folders under `packages/` whose manifest reads, connected or not.
    available: Vec<catalog::AvailablePackage>,
    /// The directory-wide revision the last read reported.
    revision: Option<u64>,
    /// The text the Registries tab narrows its directory rows by.
    registry_filter: String,
    /// Whether the next frame gives the active tab's search field the keyboard (Ctrl+F).
    focus_search: bool,
    /// The package waiting for the person to confirm its disconnect, by folder name.
    package_disconnect: Option<String>,
    /// Whether the person asked to import a hardware set and the window asks first.
    set_confirm: bool,
    /// The folder the person asked the shell to open in the system file manager.
    open_folder_requested: Option<PathBuf>,
    /// The tab the window shows.
    tab: Tab,
    /// What the filter bar says.
    filter: String,
    /// The kind the table is narrowed to, when the filter names one.
    kind: Option<KindCode>,
    /// The semantic class the table is narrowed to, when a chip names one.
    class: Option<ClassCode>,
    /// The width the detail card asks for, dragged by its splitter.
    detail_width: f32,
    /// The property template picked in the card.
    template_choice: Option<catalog::SetCode>,
    /// A template apply waiting for the overwrite confirmation.
    template_pending: Option<TemplatePending>,
    /// Whether the inline "save as template" name row is open.
    template_save_open: bool,
    /// The name typed for the new template.
    template_name: String,
    /// Inline refusal of the template name.
    template_error: Option<String>,
    /// The Model block's rectangle this frame, for a dropped file.
    model_drop_rect: Option<egui::Rect>,
    /// The table/list rectangle this frame, for a dropped file.
    list_drop_rect: Option<egui::Rect>,
    /// Whether files are hovering over the Model block or the list this frame.
    drop_hover: bool,
    /// The branch of the navigator that is open, which is also the table's folder filter.
    folder: FolderFilter,
    /// Whether retired records are listed beside the live ones.
    archived: bool,
    /// The column and the direction the table's header orders by.
    sort: Sort,
    /// Which tree the navigator draws.
    navigator: Navigator,
    /// The branches of the navigator the person opened.
    open: BTreeSet<FolderCode>,
    /// The row the keyboard walked to, as a position in the answer.
    cursor: Option<usize>,
    /// The last answer the directory gave, and the query it answers.
    answer: Option<(Query, Answer)>,
    /// The query the window has asked for and not been answered yet.
    pending: Option<Query>,
    /// The last thing the application said, and whether it is good news.
    status: Option<String>,
    /// Inline refusals of the open draft, keyed by the field they belong to.
    field_errors: BTreeMap<FieldKey, String>,
    /// Whether the next card frame scrolls to and focuses the first refused field.
    scroll_to_error: bool,
    /// Whether the person asked for a price list this frame; the shell takes it and asks for a file.
    import_requested: bool,
    /// Whether the person asked to choose a part model file for the open record (O41).
    model_requested: bool,
    /// Whether the person asked to import a hardware set folder (O42).
    set_requested: bool,
    /// The workshop's render library, for the record card's appearance row (O46).
    materials: materials::Catalog,
    /// Whether the directory is the bundled starter package, which the window never writes.
    read_only: bool,
    /// The rule table the Registries tab is editing.
    rule: Option<RuleDraft>,
    /// The registry row the Registries tab is editing, when one is open.
    registry_edit: Option<RegistryEdit>,
    /// Inline refusals of the open registry row, keyed by the control they belong to.
    registry_errors: BTreeMap<RegistryErrorField, String>,
    /// Whether the next registry frame scrolls to and focuses the first refused control.
    registry_scroll_error: bool,
    /// Whether the user opened the technical registry group in the directory.
    registry_technical_open: bool,
    /// Whether the user opened the workshop standards group in the directory.
    registry_standards_open: bool,
    /// The records the table has selected for a bulk edit, and the row a shift-click ranges from.
    selected: BTreeSet<ItemId>,
    anchor: Option<usize>,
    /// The common fields of the current selection, their drafts, and which drafts were touched.
    bulk_drafts: BTreeMap<PropertyCode, ValueDraft>,
    bulk_dirty: BTreeSet<PropertyCode>,
    /// The destructive bulk edit waiting for one confirmation, and how many records it touches.
    bulk_confirm: Option<(BulkConfirm, usize)>,
    /// The folder waiting for one delete confirmation.
    folder_delete: Option<FolderCode>,
    /// The preferred source the card lists first, read from the workspace settings (O24).
    preferred_source: Option<String>,
    /// A preferred-source choice the shell persists into the workspace settings (O51).
    preferred_source_requested: Option<Option<String>>,
    /// The quote or stock row being authored inline in the card.
    overlay_edit: Option<OverlayEdit>,
    /// The quote or stock row waiting for its one inline removal confirmation.
    overlay_remove: Option<OverlayRemoval>,
    /// Today, and the age past which a price is called stale, as the shell supplies them.
    ///
    /// The catalogue has no clock: the day a card judges a price against is the shell's, and the limit
    /// is the workshop's, so this window keeps neither rule of its own.
    price_aging: PriceAging,
}

/// How the card judges the age of a price: the day it is, and the workshop's limit in days.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct PriceAging {
    today: Option<catalog::Date>,
    max_age_days: Option<u32>,
}

impl PriceAging {
    /// How old a price is by this judgement, when both halves are known.
    #[cfg(test)]
    fn freshness(&self, price: &Price) -> Option<catalog::Freshness> {
        Some(price.freshness(self.today?, self.max_age_days?))
    }

    /// How old a measured date is by this judgement, when both halves are known.
    fn freshness_of_date(&self, date: catalog::Date) -> Option<catalog::Freshness> {
        let today = self.today?;
        let limit = self.max_age_days?;
        let elapsed = today.days_since_epoch().saturating_sub(date.days_since_epoch()).max(0);
        let days = u64::try_from(elapsed).unwrap_or(u64::MAX);
        let limit_days = u64::from(limit);
        Some(if days > limit_days {
            catalog::Freshness::Stale { days, limit_days }
        } else {
            catalog::Freshness::Fresh { days }
        })
    }
}

/// Which overlay a manual card edit is writing: a supplier quote or a stock count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayEditKind {
    Quote,
    Stock,
}

/// Which field of an overlay form an inline refusal belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum OverlayField {
    Source,
    Amount,
    Currency,
    Date,
    Count,
}

/// One quote or stock row being authored in the card.
#[derive(Clone, Debug, PartialEq)]
struct OverlayEdit {
    kind: OverlayEditKind,
    item: ItemId,
    /// The overlay file being edited, when the row already exists.
    overlay: Option<String>,
    source: String,
    amount: f64,
    currency: String,
    date: String,
    count: f64,
    errors: BTreeMap<OverlayField, String>,
    scroll_error: bool,
}

/// A property template waiting for the person to confirm overwriting differing values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TemplatePending {
    set: catalog::SetCode,
    blanks: usize,
    conflicts: usize,
}

/// A removal waiting for one inline confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OverlayRemoval {
    kind: OverlayEditKind,
    item: ItemId,
    overlay: String,
    source: String,
}

/// What the overlay controls did in one frame, to run after the card's borrow ends.
enum OverlayAction {
    Save(OverlayEdit),
    Remove(OverlayRemoval),
}

/// What the inline overlay form asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayFormAction {
    None,
    Save,
    Cancel,
}

/// A section heading in the record card.
fn card_section(ui: &mut Ui, title: Message, lang: Lang) {
    ui.add_space(8.0);
    ui.strong(title.text(lang));
}

/// A small helper sentence that wraps inside the card's column with a little right slack.
fn wrapped_small(ui: &mut Ui, sentence: &str) {
    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() - 8.0).max(40.0));
        ui.add(egui::Label::new(egui::RichText::new(sentence).small()).wrap());
    });
}

/// A wrapped inline refusal in danger ink.
fn wrapped_error(ui: &mut Ui, sentence: &str) {
    ui.scope(|ui| {
        ui.set_max_width((ui.available_width() - 8.0).max(40.0));
        ui.add(egui::Label::new(egui::RichText::new(sentence).small().color(theme::danger(ui))).wrap());
    });
}

/// One label cell of the card, truncated with the full label on hover.
fn card_label(ui: &mut Ui, label: &str, required: bool) {
    let text = if required { format!("{label} *") } else { label.to_owned() };
    ui.add_sized([CARD_LABEL_WIDTH, 20.0], egui::Label::new(egui::RichText::new(&text).small()).truncate())
        .on_hover_text(label);
}

/// Draws the inline refusal under a card row, and focuses the first refused field once.
fn card_error(ui: &mut Ui, error: Option<&String>, scroll: &mut bool, response: Option<&egui::Response>) {
    if let Some(sentence) = error {
        let label = ui.colored_label(theme::danger(ui), sentence);
        if *scroll {
            if let Some(response) = response {
                response.scroll_to_me(Some(egui::Align::Center));
                ui.ctx().memory_mut(|memory| memory.request_focus(response.id));
            } else {
                label.scroll_to_me(Some(egui::Align::Center));
            }
            *scroll = false;
        }
    }
}

/// What one property row needs to draw its control.
struct CardFieldCtx<'a> {
    catalogue: &'a Catalogue,
    kind: &'a catalog::Kind,
    lang: Lang,
    aging: PriceAging,
    price_unit: Option<&'a str>,
}

/// Draws one labelled property row with its required mark and inline error.
fn draw_property_row(
    ui: &mut Ui,
    ctx: &CardFieldCtx<'_>,
    draft: &mut Draft,
    code: PropertyCode,
    errors: &mut BTreeMap<FieldKey, String>,
    scroll: &mut bool,
) {
    let Some(row) = ctx.catalogue.properties().get(code) else { return };
    let label = property_label(row.slug().as_str(), row.label(), ctx.lang);
    let required = ctx.kind.required().contains(&code);
    let mut response = None;
    ui.horizontal(|ui| {
        card_label(ui, &label, required);
        let value = draft.values.get(&code).cloned();
        let rules = match row.ty() {
            PropertyType::Rule { family } => ctx.catalogue.rules_for(*family, draft.id),
            _ => Vec::new(),
        };
        let context = FieldContext {
            aging: ctx.aging,
            lang: ctx.lang,
            unit: number_unit(ctx.catalogue, row.ty()),
            rules: &rules,
            code,
            price_unit: ctx.price_unit,
            width: if ctx.price_unit.is_some() { 64.0 } else { crate::scrub::FIELD_WIDTH },
        };
        let output = field(ui, row.ty(), value, &context);
        response = output.response;
        if let Some(value) = output.written {
            draft.values.insert(code, value);
            errors.remove(&FieldKey::Property(code));
        }
    });
    let error = errors.get(&FieldKey::Property(code)).cloned();
    card_error(ui, error.as_ref(), scroll, response.as_ref());
}

/// Draws the decor fact separately from the render appearance, with its own swatch.
fn draw_decor_row(
    ui: &mut Ui,
    ctx: &CardFieldCtx<'_>,
    materials: &materials::Catalog,
    draft: &mut Draft,
    code: PropertyCode,
    errors: &mut BTreeMap<FieldKey, String>,
    scroll: &mut bool,
) {
    let Some(row) = ctx.catalogue.properties().get(code) else { return };
    let required = ctx.kind.required().contains(&code);
    let visual = draft_swatch(ui, ctx.catalogue, materials, draft);
    let mut response = None;
    ui.horizontal(|ui| {
        card_label(ui, Message::CatalogueDecorForCut.text(ctx.lang), required);
        draw_swatch(ui, &visual);
        let value = draft.values.get(&code).cloned();
        let context = FieldContext {
            aging: ctx.aging,
            lang: ctx.lang,
            unit: number_unit(ctx.catalogue, row.ty()),
            rules: &[],
            code,
            price_unit: None,
            width: crate::scrub::FIELD_WIDTH,
        };
        let output = field(ui, row.ty(), value, &context);
        response = output.response;
        if let Some(value) = output.written {
            draft.values.insert(code, value);
            errors.remove(&FieldKey::Property(code));
        }
    });
    let error = errors.get(&FieldKey::Property(code)).cloned();
    card_error(ui, error.as_ref(), scroll, response.as_ref());
}

/// Draws the sheet length and width on one row, `2800 × 2070 mm`.
fn draw_sheet_size_row(
    ui: &mut Ui,
    ctx: &CardFieldCtx<'_>,
    draft: &mut Draft,
    length_code: Option<PropertyCode>,
    width_code: Option<PropertyCode>,
    errors: &mut BTreeMap<FieldKey, String>,
    scroll: &mut bool,
) {
    let mut responses: Vec<(PropertyCode, Option<egui::Response>)> = Vec::new();
    ui.horizontal(|ui| {
        card_label(ui, Message::CatalogueSheetSize.text(ctx.lang), false);
        if let Some(code) = length_code {
            responses.push((code, draw_length_control(ui, ctx, draft, code, errors)));
        }
        if length_code.is_some() && width_code.is_some() {
            ui.small("×");
        }
        if let Some(code) = width_code {
            responses.push((code, draw_length_control(ui, ctx, draft, code, errors)));
        }
    });
    for (code, response) in responses {
        let error = errors.get(&FieldKey::Property(code)).cloned();
        card_error(ui, error.as_ref(), scroll, response.as_ref());
    }
}

/// One length scrub inside the sheet size row.
fn draw_length_control(
    ui: &mut Ui,
    ctx: &CardFieldCtx<'_>,
    draft: &mut Draft,
    code: PropertyCode,
    errors: &mut BTreeMap<FieldKey, String>,
) -> Option<egui::Response> {
    let row = ctx.catalogue.properties().get(code)?;
    let value = draft.values.get(&code).cloned();
    let context = FieldContext {
        aging: ctx.aging,
        lang: ctx.lang,
        unit: number_unit(ctx.catalogue, row.ty()),
        rules: &[],
        code,
        price_unit: None,
        width: 40.0,
    };
    let output = field(ui, row.ty(), value, &context);
    if let Some(value) = output.written {
        draft.values.insert(code, value);
        errors.remove(&FieldKey::Property(code));
    }
    output.response
}

impl CatalogueEditor {
    /// Opens the folder at `root`, reading it at once.
    ///
    /// A folder that does not read is not a failure to open the window: the editor keeps the sentence
    /// and shows it, so the person can fix the file the sentence names and press *Reload*.
    pub fn open(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let source = FolderSource::at(&root);
        let mut editor = Self {
            root,
            source,
            packages: Vec::new(),
            catalogue: None,
            refusal: None,
            selection: None,
            draft: None,
            baseline: None,
            guard: None,
            close_requested: false,
            new_package: 0,
            available: Vec::new(),
            revision: None,
            registry_filter: String::new(),
            focus_search: false,
            package_disconnect: None,
            set_confirm: false,
            open_folder_requested: None,
            tab: Tab::Library,
            filter: String::new(),
            kind: None,
            class: None,
            detail_width: CARD_DEFAULT,
            template_choice: None,
            template_pending: None,
            template_save_open: false,
            template_name: String::new(),
            template_error: None,
            model_drop_rect: None,
            list_drop_rect: None,
            drop_hover: false,
            folder: FolderFilter::Any,
            archived: false,
            sort: Sort::Kind,
            navigator: Navigator::Folders,
            open: BTreeSet::new(),
            cursor: None,
            answer: None,
            pending: None,
            status: None,
            field_errors: BTreeMap::new(),
            scroll_to_error: false,
            import_requested: false,
            model_requested: false,
            set_requested: false,
            materials: materials::Catalog::standard().unwrap_or_default(),
            read_only: false,
            rule: None,
            registry_edit: None,
            registry_errors: BTreeMap::new(),
            registry_scroll_error: false,
            registry_technical_open: false,
            registry_standards_open: false,
            selected: BTreeSet::new(),
            anchor: None,
            bulk_drafts: BTreeMap::new(),
            bulk_dirty: BTreeSet::new(),
            bulk_confirm: None,
            folder_delete: None,
            preferred_source: None,
            preferred_source_requested: None,
            overlay_edit: None,
            overlay_remove: None,
            price_aging: PriceAging::default(),
        };
        editor.reload();
        editor
    }

    /// The folder this application edits.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The catalogue as the last read left it, or `None` while it does not read.
    pub fn catalogue(&self) -> Option<&Catalogue> {
        self.catalogue.as_deref()
    }

    /// The same directory, for a worker that answers the window's queries off the frame path.
    ///
    /// The shell holds the value through an `Arc`, so a query thread never borrows the window and a
    /// reload swaps the whole directory beside it (ADR 0257).
    pub fn catalogue_shared(&self) -> Option<Arc<Catalogue>> {
        self.catalogue.clone()
    }

    /// The question the window's view state asks, as the directory answers it.
    pub fn query(&self) -> Query {
        Query {
            kind: self.kind,
            class: self.class,
            folder: self.folder,
            text: self.filter.clone(),
            archived: self.archived,
            sort: self.sort,
        }
    }

    /// The query the window is waiting for, once: the shell runs it on its worker.
    ///
    /// A window with no worker (a headless test) takes it too and answers through
    /// [`CatalogueEditor::set_answer`], which is the same path the shell walks.
    pub fn take_query(&mut self) -> Option<Query> {
        self.pending.take()
    }

    /// Files the answer the worker gave for `query`, and drops a cursor the answer does not hold.
    pub fn set_answer(&mut self, query: Query, answer: Answer) {
        if self.cursor.is_some_and(|cursor| cursor >= answer.len()) {
            self.cursor = None;
        }
        self.answer = Some((query, answer));
    }

    /// Asks for the answer the view state names, when the one held is not it.
    fn ask(&mut self) {
        if self.catalogue.is_none() {
            return;
        }
        let wanted = self.query();
        let answered = self.answer.as_ref().is_some_and(|(query, _)| *query == wanted);
        if answered || self.pending.as_ref() == Some(&wanted) {
            return;
        }
        self.pending = Some(wanted);
    }

    /// Why the folder did not read.
    pub fn refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// What the application last said, for the status line and for a test.
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// The record the card is editing.
    pub fn open_item(&self) -> Option<ItemId> {
        self.draft.as_ref().map(|draft| draft.id)
    }

    /// Whether the open record has edits that were not saved.
    ///
    /// A new record starts at its own baseline, so opening one and saving it untouched is not a
    /// dirty draft; every typed field, folder, kind, archived switch or appearance differs from it.
    pub fn is_dirty(&self) -> bool {
        match (&self.draft, &self.baseline) {
            (Some(draft), Some(baseline)) => draft != baseline,
            (Some(_), None) => true,
            _ => false,
        }
    }

    /// Asks the window to close the record's screen whenever the shell intercepts a close: answers
    /// whether the window must cancel the close and show the guard instead.
    pub fn request_close(&mut self) -> bool {
        if self.is_dirty() {
            self.guard = Some(Guarded::Close);
            true
        } else {
            false
        }
    }

    /// Takes the Discard-and-close request the guard produced, once.
    pub fn take_close_request(&mut self) -> bool {
        std::mem::take(&mut self.close_requested)
    }

    /// Reads the folder again, keeping the open record when it still resolves.
    ///
    /// This is what the *Reload* button and a supplier's copied folder both do; the editor's own
    /// watcher does the same thing at a frame boundary (`app/src/catalogue_watch.rs`). A dirty
    /// draft asks first and keeps its edits until the guard answers Save or Discard.
    pub fn reload(&mut self) {
        if self.is_dirty() {
            self.guard = Some(Guarded::Reload);
            return;
        }
        self.reload_now();
    }

    /// Reads the folder again and reloads the open record from it, dropping any draft edits.
    fn reload_now(&mut self) {
        self.packages.clear();
        self.available.clear();
        self.catalogue = None;
        self.refusal = None;
        self.read_only = false;
        self.revision = None;
        self.package_disconnect = None;
        let read_only = match self.source.read_only_packages() {
            Ok(names) => names,
            Err(error) => {
                self.refusal = Some(error.to_string());
                return;
            }
        };
        match self.source.packages() {
            Ok(names) => {
                for folder in names {
                    match self.source.manifest(&folder) {
                        Ok(manifest) => match self.source.registry(&folder) {
                            Ok(registry) => self.packages.push(PackageInfo {
                                read_only: read_only.iter().any(|name| name == &folder),
                                folder,
                                id: manifest.id,
                                label: manifest.name,
                                package_version: manifest.package_version,
                                rules: manifest.rules,
                                records: 0,
                                registry,
                            }),
                            Err(error) => {
                                self.refusal = Some(error.to_string());
                                return;
                            }
                        },
                        Err(error) => {
                            self.refusal = Some(error.to_string());
                            return;
                        }
                    }
                }
            }
            Err(error) => {
                self.refusal = Some(error.to_string());
                return;
            }
        }
        match self.source.snapshot() {
            Ok(catalogue) => self.catalogue = Some(Arc::new(catalogue)),
            Err(error) => self.refusal = Some(error.to_string()),
        }
        self.revision = self.source.revision().ok().map(catalog::Revision::get);
        if let Some(catalogue) = self.catalogue.as_deref() {
            for package in &mut self.packages {
                package.records = catalogue.items().filter(|item| item.id().package() == package.id).count();
            }
        }
        self.available = self.source.available_packages().unwrap_or_default();
        let writable: Vec<usize> = self
            .packages
            .iter()
            .enumerate()
            .filter(|(_, package)| !package.read_only)
            .map(|(index, _)| index)
            .collect();
        if !writable.contains(&self.new_package)
            && let Some(first) = writable.first()
        {
            self.new_package = *first;
        }
        self.new_package = self.new_package.min(self.packages.len().saturating_sub(1));
        // A folder that lists no package is the starter package (`docs/domain/nomenclature.md` §13):
        // the window needs rows to offer, and the bundled one is read-only (ADR 0148).
        if self.refusal.is_none() && self.packages.is_empty() {
            self.catalogue = catalog::default_catalogue().ok().map(Arc::new);
            self.read_only = true;
        }
        // The rows changed under the answer: the next frame asks for a new one.
        self.answer = None;
        self.pending = None;
        self.cursor = None;
        self.guard = None;
        self.folder_delete = None;
        self.field_errors.clear();
        self.scroll_to_error = false;
        if let Some(id) = self.selection
            && self.catalogue.as_ref().is_none_or(|catalogue| catalogue.item(id).is_none())
        {
            self.selection = None;
            self.draft = None;
            self.baseline = None;
        }
        if let Some(catalogue) = self.catalogue.clone() {
            self.selected.retain(|id| catalogue.item(*id).is_some());
        } else {
            self.selected.clear();
        }
        self.sync_bulk_drafts();
        if let Some(draft) = self.rule.as_ref()
            && self.catalogue.as_ref().is_none_or(|catalogue| catalogue.rule(&draft.id).is_none())
        {
            self.rule = None;
        }
        if let Some(registry) = self.registry_edit.as_ref()
            && !self.packages.iter().any(|package| package.folder == registry.package)
        {
            self.registry_edit = None;
        }
        // The open record is read from the fresh snapshot: the old draft must not outlive the
        // folder's revision, and a Discard-and-reload gets the saved values back.
        let refreshed = self.selection.and_then(|id| {
            let catalogue = self.catalogue.as_deref()?;
            let item = catalogue.item(id)?;
            Some(Draft::of(catalogue, item, false))
        });
        match refreshed {
            Some(draft) => {
                self.baseline = Some(draft.clone());
                self.draft = Some(draft);
            }
            None => {
                self.selection = None;
                self.draft = None;
                self.baseline = None;
            }
        }
    }

    /// Whether the directory is the bundled starter package, which the window never writes.
    pub const fn read_only(&self) -> bool {
        self.read_only
    }

    /// Whether `folder` may be written: the bundled fallback never is, and a package the directory
    /// lists as read-only refuses every write.
    fn package_writable(&self, folder: &str) -> bool {
        !self.read_only && !self.packages.iter().any(|package| package.folder == folder && package.read_only)
    }

    /// The sentence a read-only package shows beside its disabled controls, when it cannot write.
    fn package_read_only_reason(&self, folder: &str, lang: Lang) -> Option<String> {
        if self.package_writable(folder) {
            return None;
        }
        if self.read_only {
            Some(Message::CatalogueStarterReadOnly.text(lang).to_owned())
        } else if self.packages.iter().any(|package| package.folder == folder && package.read_only) {
            Some(Message::CataloguePackageReadOnly.with(lang, [folder]))
        } else {
            Some(Message::CatalogueNoWritablePackage.text(lang).to_owned())
        }
    }

    /// The package new rows, records and rules go into: the selected writable one, or the first
    /// writable package when the selected one is read-only.
    fn writable_new_package(&self) -> Option<&PackageInfo> {
        let selected = self.packages.get(self.new_package).filter(|package| !package.read_only);
        selected.or_else(|| self.packages.iter().find(|package| !package.read_only))
    }

    /// The sentence the creation controls show when no package can take a new row.
    fn no_writable_reason(&self, lang: Lang) -> String {
        if self.read_only {
            Message::CatalogueStarterReadOnly.text(lang).to_owned()
        } else if let Some(package) = self.packages.iter().find(|package| package.read_only) {
            Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()])
        } else {
            Message::CatalogueNoWritablePackage.text(lang).to_owned()
        }
    }

    /// The package that declares the folder row `code`, when a connected package does.
    fn folder_package(&self, code: FolderCode) -> Option<&PackageInfo> {
        self.packages.iter().find(|package| package.registry.folders.iter().any(|folder| folder.code == code.get()))
    }

    /// Gives the card the workshop's render library for its appearance row (O46).
    pub fn set_materials(&mut self, library: materials::Catalog) {
        self.materials = library;
    }

    /// Narrows the table to one kind, as the kind tree does (O49).
    pub fn set_kind_filter(&mut self, kind: Option<KindCode>) {
        self.kind = kind;
    }

    /// The render library the card reads.
    pub const fn materials(&self) -> &materials::Catalog {
        &self.materials
    }

    /// The rule table the Registries tab has open, for a test.
    pub fn open_rule(&self) -> Option<&str> {
        self.rule.as_ref().map(|draft| draft.id.as_str())
    }

    /// Opens one record in the card, guarding unsaved edits first.
    pub fn select(&mut self, id: ItemId) {
        if self.is_dirty() {
            self.guard = Some(Guarded::Select(id));
            return;
        }
        self.select_now(id);
    }

    /// Opens one record from the current snapshot and makes it the clean baseline.
    fn select_now(&mut self, id: ItemId) {
        self.overlay_edit = None;
        self.overlay_remove = None;
        self.template_pending = None;
        self.template_save_open = false;
        self.template_error = None;
        let Some(catalogue) = self.catalogue.clone() else { return };
        let Some(item) = catalogue.item(id) else { return };
        let draft = Draft::of(&catalogue, item, false);
        self.selection = Some(id);
        self.baseline = Some(draft.clone());
        self.draft = Some(draft);
        self.guard = None;
        self.status = None;
        self.field_errors.clear();
        self.scroll_to_error = false;
    }

    /// Opens a record the folder does not carry yet: the next free serial of the chosen package.
    ///
    /// The serial is the package's next free number rather than a guess at a name, because the id is
    /// what a scene stores and a rename must not move it (§18.1 the id block is the package's).
    pub fn new_item(&mut self, lang: Lang) {
        if self.read_only {
            let _ = self.refuse_read_only(lang);
            return;
        }
        if self.writable_new_package().is_none() {
            let sentence = self.no_writable_reason(lang);
            self.status = Some(sentence);
            return;
        }
        if self.is_dirty() {
            self.guard = Some(Guarded::NewItem);
            return;
        }
        self.new_item_now();
    }

    /// Creates the blank record draft now, without the dirty guard.
    fn new_item_now(&mut self) {
        self.overlay_edit = None;
        self.overlay_remove = None;
        self.template_pending = None;
        self.template_save_open = false;
        self.template_error = None;
        let Some(catalogue) = self.catalogue.clone() else { return };
        let Some(package) = self.writable_new_package().cloned() else { return };
        let serial = catalogue
            .items()
            .filter(|item| item.id().package() == package.id)
            .map(|item| item.id().serial())
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let Some(id) = ItemId::new(package.id, serial) else { return };
        let Some(kind) = catalogue.kinds().iter().next().map(|kind| kind.code()) else { return };
        let draft = Draft::new(id, kind, &catalogue);
        self.selection = None;
        self.baseline = Some(draft.clone());
        self.draft = Some(draft);
        self.guard = None;
        self.status = None;
        self.field_errors.clear();
        self.scroll_to_error = false;
    }

    /// Writes the open record into its package, and reads the folder again.
    ///
    /// One save is one record and one revision: the writer validates the whole candidate catalogue, so
    /// a value the reader would refuse is a sentence and an untouched folder, and the reader's stamp
    /// moves once, after the record is in place.
    pub fn save(&mut self, lang: Lang) -> Result<ItemId, String> {
        if self.read_only {
            return Err(self.refuse_read_only(lang));
        }
        if let (Some(draft), Some(catalogue)) = (self.draft.as_ref(), self.catalogue.as_deref()) {
            let problems = draft.validate(catalogue, &self.materials, lang);
            if let Some((_, first)) = problems.first() {
                let sentence = first.clone();
                self.field_errors = problems.into_iter().collect();
                self.scroll_to_error = true;
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        }
        let (id, package, read_only, request) = {
            let draft = self.draft.as_ref().ok_or_else(|| Message::CataloguePickItem.text(lang))?;
            let catalogue = self.catalogue.as_ref().ok_or_else(|| Message::CatalogueEmpty.text(lang))?;
            let fields = draft.to_fields(catalogue)?;
            let id = draft.id;
            let package = self
                .packages
                .iter()
                .find(|package| package.id == id.package())
                .map(|package| (package.folder.clone(), package.read_only))
                .ok_or_else(|| format!("no connected package carries the id {}", id.serial()))?;
            let request = if draft.is_new {
                RecordRequest::Create { package: package.0.clone(), kind: draft.kind, id: Some(id), fields }
            } else {
                RecordRequest::Edit { id, fields }
            };
            (id, package.0, package.1, request)
        };
        if read_only {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [package.clone()]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let outcome = {
            let library = &self.materials;
            Author::at(&self.root).perform(&request, |reference| {
                materials::MaterialId::new(reference.get()).is_some_and(|id| library.get(id).is_some())
            })
        };
        let id = match outcome {
            Ok(RecordOutcome::Written(item)) => item.id(),
            Ok(_) => id,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        let pending = self.guard.take();
        self.field_errors.clear();
        self.scroll_to_error = false;
        self.reload_now();
        self.select_now(id);
        if let Some(draft) = self.draft.as_mut() {
            draft.is_new = false;
            draft.slug_follows_name = false;
        }
        self.status = Some(Message::CatalogueSaved.text(lang).to_owned());
        if let Some(action) = pending {
            self.perform_action(action);
        }
        Ok(id)
    }

    /// Saves what the open tab edits: the rule table on the Registries tab, the record anywhere else.
    ///
    /// The window has one Save, and what it writes is the surface the person is looking at — the tab
    /// is a place, not a mode, so a key that wrote the record while a rule was open would be a second
    /// surprise for every press (`crates/ui/src/catalogue.rs`'s tabs, ADR 0257).
    pub fn save_active(&mut self, lang: Lang) -> Result<(), String> {
        if self.tab == Tab::Registries {
            if self.registry_edit.is_some() {
                return self.save_registry_edit(lang);
            }
            return self.save_rule(lang).map(|_| ());
        }
        self.save(lang).map(|_| ())
    }

    /// Saves the dirty record behind the guard and then continues the action it was blocking.
    fn guard_save(&mut self, lang: Lang) {
        let _ = self.save(lang);
    }

    /// Drops the dirty draft and continues the action the guard was blocking.
    fn discard_guard(&mut self) {
        let Some(action) = self.guard.take() else { return };
        match action {
            Guarded::Reload => {
                self.draft = None;
                self.baseline = None;
                self.perform_action(action);
            }
            Guarded::Close => {
                self.draft = None;
                self.baseline = None;
                self.close_requested = true;
            }
            other => self.perform_action(other),
        }
    }

    /// Continues the action the guard blocked, once the draft is clean or discarded.
    fn perform_action(&mut self, action: Guarded) {
        match action {
            Guarded::Select(id) => self.select_now(id),
            Guarded::NewItem => self.new_item_now(),
            Guarded::Reload => self.reload_now(),
            Guarded::Close => self.close_requested = true,
        }
    }

    /// The sentence a write into the bundled starter package is refused with, in the status line.
    fn refuse_read_only(&mut self, lang: Lang) -> String {
        let sentence = Message::CatalogueStarterReadOnly.text(lang).to_owned();
        self.status = Some(sentence.clone());
        sentence
    }

    /// Opens a new fastener rule for the package the toolbar names.
    ///
    /// A new table starts as the fastener shape the crate requires of that family — one thickness
    /// axis and the three results — because a table missing one is a save that can only be refused.
    /// The starter's numbers are in the fields; every one of them is the person's to change.
    pub fn new_rule(&mut self, lang: Lang) {
        if self.read_only || self.packages.is_empty() {
            let _ = self.refuse_read_only(lang);
            return;
        }
        let Some(package) = self.writable_new_package().map(|package| package.folder.clone()) else {
            let sentence = self.no_writable_reason(lang);
            self.status = Some(sentence);
            return;
        };
        self.registry_edit = None;
        self.rule = Some(RuleDraft::new(package));
        self.status = None;
    }

    /// Opens the rule table `id` in the editor, or says why the window cannot edit it.
    fn select_rule(&mut self, id: &str, lang: Lang) {
        let Some(catalogue) = self.catalogue.as_ref() else { return };
        let Some(table) = catalogue.rule(id) else { return };
        self.registry_edit = None;
        let package = self.rule_package(id).unwrap_or_default().to_owned();
        match RuleDraft::of(table, package, lang) {
            Ok(draft) => {
                self.rule = Some(draft);
                self.status = None;
            }
            Err(sentence) => {
                self.rule = None;
                self.status = Some(sentence);
            }
        }
    }

    /// The package whose manifest declares the rule table `id`.
    fn rule_package(&self, id: &str) -> Option<&str> {
        self.packages
            .iter()
            .find(|package| package.rules.iter().any(|listed| listed == id))
            .map(|package| package.folder.as_str())
    }

    /// Writes the open rule table and reads the folder again.
    ///
    /// One save is one table and one revision: the writer validates the whole candidate directory, so
    /// a table that answers nothing or claims an id twice is a sentence and an untouched folder, and
    /// the package's manifest — the stamp a window polls — moves last (`docs/domain/nomenclature.md`
    /// §13, §14).
    pub fn save_rule(&mut self, lang: Lang) -> Result<String, String> {
        if self.read_only {
            return Err(self.refuse_read_only(lang));
        }
        let Some(draft) = self.rule.as_mut() else {
            return Err(Message::CataloguePickRule.text(lang).to_owned());
        };
        if draft.is_new && self.catalogue.as_ref().is_some_and(|catalogue| catalogue.rule(&draft.id).is_some()) {
            let sentence = Message::CatalogueRuleExists.with(lang, [draft.id.clone()]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let table = match draft.table(lang) {
            Ok(table) => table,
            Err(sentence) => {
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        let package = draft.package.clone();
        if self.packages.iter().any(|info| info.folder == package && info.read_only) {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [package]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(refusal) = writer.save_rule(&package, &table) {
            let sentence = refusal.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        let id = table.id().to_string();
        self.reload_now();
        self.select_rule(&id, lang);
        let sentence = Message::CatalogueRuleSaved.text(lang).to_owned();
        self.status = Some(sentence.clone());
        Ok(sentence)
    }

    /// Sets the day a card judges a price against and the workshop's limit, in days.
    ///
    /// `None` in either half means "no verdict": a price is shown with its date and nothing is said
    /// about its age, because a rule the shell did not supply is not the card's to invent.
    /// Sets the source the card lists first in its *Where to buy* block.
    pub fn set_preferred_source(&mut self, source: Option<String>) {
        self.preferred_source = source;
    }

    /// The preferred source the maker chose in the card, for the shell to persist in the workspace
    /// settings: `Some(None)` clears the preference, `None` means nothing changed this frame.
    pub fn take_preferred_source_request(&mut self) -> Option<Option<String>> {
        self.preferred_source_requested.take()
    }

    /// The preferred source the card shows first, for a test.
    pub fn preferred_source(&self) -> Option<&str> {
        self.preferred_source.as_deref()
    }

    /// The package folder that carries overlay `name`, when a connected package does.
    fn overlay_package(&self, name: &str) -> Option<String> {
        self.packages
            .iter()
            .find(|package| {
                self.root.join("packages").join(&package.folder).join("overlays").join(format!("{name}.json")).is_file()
            })
            .map(|package| package.folder.clone())
    }

    /// Writes one manually authored quote or stock row as one validated overlay write.
    fn write_overlay_edit(&mut self, edit: OverlayEdit, lang: Lang) -> Result<String, String> {
        if self.read_only {
            return Err(self.refuse_read_only(lang));
        }
        if self.is_dirty() {
            let sentence = Message::CatalogueSaveRecordFirst.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let Some(catalogue) = self.catalogue.clone() else {
            let sentence = Message::CatalogueEmpty.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        };
        let mut edit = edit;
        edit.errors.clear();
        let source_text = edit.source.trim().to_owned();
        let source_ok =
            catalog::ExternalSystemId::new(source_text.clone()).ok().filter(|source| catalogue.systems().has(source));
        let source = match source_ok {
            Some(source) => source,
            None => {
                edit.errors.insert(OverlayField::Source, Message::CatalogueOverlaySourceRequired.text(lang).to_owned());
                let sentence = Message::CatalogueOverlaySourceRequired.text(lang).to_owned();
                self.status = Some(sentence.clone());
                self.overlay_edit = Some(edit);
                return Err(sentence);
            }
        };
        let date = match catalog::Date::parse(edit.date.trim()) {
            Ok(date) => date,
            Err(_) => {
                let sentence = Message::CatalogueOverlayDateInvalid.with(lang, [edit.date.trim()]);
                edit.errors.insert(OverlayField::Date, sentence.clone());
                self.status = Some(sentence.clone());
                self.overlay_edit = Some(edit);
                return Err(sentence);
            }
        };
        let item = edit.item;
        let (overlay_name, overlay) = match edit.kind {
            OverlayEditKind::Quote => {
                let code = edit.currency.trim().to_ascii_uppercase();
                let currency = match catalog::Currency::for_code(&code) {
                    Ok(currency) => currency,
                    Err(_) => {
                        let sentence = Message::CatalogueOverlayCurrencyInvalid.with(lang, [&code]);
                        edit.errors.insert(OverlayField::Currency, sentence.clone());
                        self.status = Some(sentence.clone());
                        self.overlay_edit = Some(edit);
                        return Err(sentence);
                    }
                };
                let scaled = edit.amount * f64::from(currency.minor_scale());
                if !edit.amount.is_finite() || edit.amount < 0.0 || (scaled - scaled.round()).abs() > 1.0e-4 {
                    let sentence = if edit.amount.is_finite() && edit.amount >= 0.0 {
                        Message::CatalogueOverlayAmountPrecision.with(lang, [currency.code()])
                    } else {
                        Message::CatalogueOverlayAmountInvalid.text(lang).to_owned()
                    };
                    edit.errors.insert(OverlayField::Amount, sentence.clone());
                    self.status = Some(sentence.clone());
                    self.overlay_edit = Some(edit);
                    return Err(sentence);
                }
                let Some(amount) = currency.minor_from_major(edit.amount) else {
                    let sentence = Message::CatalogueOverlayAmountInvalid.text(lang).to_owned();
                    edit.errors.insert(OverlayField::Amount, sentence.clone());
                    self.status = Some(sentence.clone());
                    self.overlay_edit = Some(edit);
                    return Err(sentence);
                };
                if edit.overlay.is_none()
                    && let Some(other) = catalogue.quotes(item).find(|quote| quote.source() == &source)
                {
                    let sentence = Message::CatalogueOverlayDuplicate.with(lang, [source.as_str(), other.overlay()]);
                    edit.errors.insert(OverlayField::Source, sentence.clone());
                    self.status = Some(sentence.clone());
                    self.overlay_edit = Some(edit);
                    return Err(sentence);
                }
                let overlay_name = edit.overlay.clone().unwrap_or_else(|| format!("prices-{}", source.as_str()));
                let mut rows: BTreeMap<ItemId, Money> = BTreeMap::new();
                if let Some(existing) = catalogue.overlays().iter().find(|held| held.name() == overlay_name)
                    && let catalog::Overlay::Prices(prices) = existing
                {
                    for (id, amount) in prices.rows() {
                        rows.insert(id, amount);
                    }
                }
                rows.insert(item, amount);
                let overlay = match catalog::PriceOverlay::new(overlay_name.clone(), source, date, currency, rows) {
                    Ok(overlay) => catalog::Overlay::Prices(overlay),
                    Err(error) => {
                        let sentence = error.to_string();
                        edit.errors.insert(OverlayField::Amount, sentence.clone());
                        self.status = Some(sentence.clone());
                        self.overlay_edit = Some(edit);
                        return Err(sentence);
                    }
                };
                (overlay_name, overlay)
            }
            OverlayEditKind::Stock => {
                if !edit.count.is_finite()
                    || edit.count < 0.0
                    || edit.count.fract().abs() > 1.0e-9
                    || edit.count > 9.0e15
                {
                    let sentence = Message::CatalogueOverlayCountInvalid.text(lang).to_owned();
                    edit.errors.insert(OverlayField::Count, sentence.clone());
                    self.status = Some(sentence.clone());
                    self.overlay_edit = Some(edit);
                    return Err(sentence);
                }
                if edit.overlay.is_none()
                    && let Some(other) = catalogue.stocks(item).find(|stock| stock.source() == &source)
                {
                    let sentence = Message::CatalogueOverlayDuplicate.with(lang, [source.as_str(), other.overlay()]);
                    edit.errors.insert(OverlayField::Source, sentence.clone());
                    self.status = Some(sentence.clone());
                    self.overlay_edit = Some(edit);
                    return Err(sentence);
                }
                let default_name = format!("stock-{}", source.as_str());
                let overlay_name = if let Some(name) = edit.overlay.clone() {
                    name
                } else if catalogue.overlays().iter().any(|held| held.name() == default_name) {
                    default_name.clone()
                } else if let Some(existing) = catalogue
                    .overlays()
                    .iter()
                    .find(|held| held.source() == &source && matches!(held, catalog::Overlay::Stock(_)))
                {
                    existing.name().to_owned()
                } else {
                    default_name.clone()
                };
                let mut rows: BTreeMap<ItemId, u64> = BTreeMap::new();
                if let Some(existing) = catalogue.overlays().iter().find(|held| held.name() == overlay_name)
                    && let catalog::Overlay::Stock(stock) = existing
                {
                    for (id, count) in stock.rows() {
                        rows.insert(id, count);
                    }
                }
                rows.insert(item, edit.count as u64);
                let overlay = match catalog::StockOverlay::new(overlay_name.clone(), source, date, rows) {
                    Ok(overlay) => catalog::Overlay::Stock(overlay),
                    Err(error) => {
                        let sentence = error.to_string();
                        edit.errors.insert(OverlayField::Source, sentence.clone());
                        self.status = Some(sentence.clone());
                        self.overlay_edit = Some(edit);
                        return Err(sentence);
                    }
                };
                (overlay_name, overlay)
            }
        };
        let package = self
            .overlay_package(&overlay_name)
            .or_else(|| {
                self.packages.iter().find(|package| package.id == item.package()).map(|package| package.folder.clone())
            })
            .ok_or_else(|| {
                let sentence = format!("no connected package carries the id {}", item.serial());
                sentence
            })?;
        if !self.package_writable(&package) {
            let sentence = self
                .package_read_only_reason(&package, lang)
                .unwrap_or_else(|| Message::CatalogueStarterReadOnly.text(lang).to_owned());
            self.status = Some(sentence.clone());
            self.overlay_edit = Some(edit);
            return Err(sentence);
        }
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                self.overlay_edit = Some(edit);
                return Err(sentence);
            }
        };
        if let Err(error) = writer.save_overlay(&package, &overlay) {
            let sentence = error.to_string();
            self.status = Some(sentence.clone());
            self.overlay_edit = Some(edit);
            return Err(sentence);
        }
        writer.close();
        self.overlay_edit = None;
        self.overlay_remove = None;
        self.reload_now();
        self.select_now(item);
        let sentence = match edit.kind {
            OverlayEditKind::Quote => Message::CatalogueQuoteSaved.text(lang),
            OverlayEditKind::Stock => Message::CatalogueStockSaved.text(lang),
        }
        .to_owned();
        self.status = Some(sentence.clone());
        Ok(sentence)
    }

    /// Confirms removing one quote or stock row; its last row removes the overlay file too.
    fn confirm_overlay_removal(&mut self, removal: OverlayRemoval, lang: Lang) -> Result<String, String> {
        if self.read_only {
            return Err(self.refuse_read_only(lang));
        }
        if self.is_dirty() {
            let sentence = Message::CatalogueSaveRecordFirst.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let Some(catalogue) = self.catalogue.clone() else {
            let sentence = Message::CatalogueEmpty.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        };
        let Some(existing) = catalogue.overlays().iter().find(|held| held.name() == removal.overlay).cloned() else {
            self.overlay_remove = None;
            let sentence = "the overlay is already gone".to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        };
        let package = self
            .overlay_package(&removal.overlay)
            .or_else(|| {
                self.packages
                    .iter()
                    .find(|package| package.id == removal.item.package())
                    .map(|package| package.folder.clone())
            })
            .ok_or_else(|| format!("no connected package carries the id {}", removal.item.serial()))?;
        if !self.package_writable(&package) {
            let sentence = self
                .package_read_only_reason(&package, lang)
                .unwrap_or_else(|| Message::CatalogueStarterReadOnly.text(lang).to_owned());
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        let mut empty = false;
        let result = match (removal.kind, existing) {
            (OverlayEditKind::Quote, catalog::Overlay::Prices(prices)) => {
                let rows: Vec<(ItemId, Money)> = prices.rows().filter(|(id, _)| *id != removal.item).collect();
                if rows.is_empty() {
                    empty = true;
                    writer.remove_overlay(&package, &removal.overlay)
                } else {
                    match catalog::PriceOverlay::new(
                        removal.overlay.clone(),
                        prices.source().clone(),
                        prices.date(),
                        prices.currency().clone(),
                        rows,
                    ) {
                        Ok(overlay) => writer.save_overlay(&package, &catalog::Overlay::Prices(overlay)).map(|_| ()),
                        Err(error) => {
                            let sentence = error.to_string();
                            self.status = Some(sentence.clone());
                            return Err(sentence);
                        }
                    }
                }
            }
            (OverlayEditKind::Stock, catalog::Overlay::Stock(stock)) => {
                let rows: Vec<(ItemId, u64)> = stock.rows().filter(|(id, _)| *id != removal.item).collect();
                if rows.is_empty() {
                    empty = true;
                    writer.remove_overlay(&package, &removal.overlay)
                } else {
                    match catalog::StockOverlay::new(
                        removal.overlay.clone(),
                        stock.source().clone(),
                        stock.date(),
                        rows,
                    ) {
                        Ok(overlay) => writer.save_overlay(&package, &catalog::Overlay::Stock(overlay)).map(|_| ()),
                        Err(error) => {
                            let sentence = error.to_string();
                            self.status = Some(sentence.clone());
                            return Err(sentence);
                        }
                    }
                }
            }
            _ => {
                let sentence = "the overlay is not the kind the row named".to_owned();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(error) = result {
            let sentence = error.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        let _ = empty;
        self.overlay_remove = None;
        self.overlay_edit = None;
        self.reload_now();
        self.select_now(removal.item);
        let sentence = match removal.kind {
            OverlayEditKind::Quote => Message::CatalogueQuoteRemoved.text(lang),
            OverlayEditKind::Stock => Message::CatalogueStockRemoved.text(lang),
        }
        .to_owned();
        self.status = Some(sentence.clone());
        Ok(sentence)
    }

    pub fn set_price_aging(&mut self, today: Option<catalog::Date>, max_age_days: Option<u32>) {
        self.price_aging = PriceAging { today, max_age_days };
    }

    /// Whether the person pressed *Import prices*, as a request the shell performs.
    ///
    /// The editor creates no dialog and asks no operating system for a path (ADR 0182): the shell owns
    /// the system file manager, hands the chosen file back to [`CatalogueEditor::import_prices`], and
    /// this flag is the one word between them.
    pub fn take_import_request(&mut self) -> bool {
        std::mem::take(&mut self.import_requested)
    }

    /// Whether the person pressed *Choose a model file…*, as a request the shell performs.
    pub fn take_model_request(&mut self) -> bool {
        std::mem::take(&mut self.model_requested)
    }

    /// Whether the person confirmed *Import hardware set*, as a request the shell performs.
    pub fn take_set_request(&mut self) -> bool {
        std::mem::take(&mut self.set_requested)
    }

    /// Whether the person asked the shell to show a package folder in the system file manager.
    pub fn take_open_folder_request(&mut self) -> Option<PathBuf> {
        self.open_folder_requested.take()
    }

    /// Connects `folder` under `packages/` after the writer validates the whole directory.
    pub fn connect_package(&mut self, folder: &str, lang: Lang) -> Result<(), String> {
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(refusal) = writer.connect(folder) {
            let sentence = refusal.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload_now();
        let sentence = Message::CataloguePackageConnected.with(lang, [folder]);
        self.status = Some(sentence);
        Ok(())
    }

    /// Disconnects `folder` from the directory; its folder stays where it is, and the writer refuses
    /// when another package requires it, naming both.
    pub fn disconnect_package(&mut self, folder: &str, lang: Lang) -> Result<(), String> {
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(refusal) = writer.disconnect(folder) {
            let sentence = refusal.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload_now();
        let sentence = Message::CataloguePackageDisconnected.with(lang, [folder]);
        self.status = Some(sentence);
        Ok(())
    }

    /// Checks model files dropped on the catalogue window and returns the one path the shell
    /// should read, parse and attach. One `.z3l` part on the Model block or the record list
    /// attaches to the open saved, writable record.
    pub fn dropped_model_path(
        &mut self,
        paths: &[PathBuf],
        pointer: Option<egui::Pos2>,
        lang: Lang,
    ) -> Result<PathBuf, String> {
        let refuse = |editor: &mut Self, sentence: String| -> Result<PathBuf, String> {
            editor.status = Some(sentence.clone());
            Err(sentence)
        };
        if paths.is_empty() {
            return Err(String::new());
        }
        if paths.len() != 1 {
            let sentence = Message::CatalogueDropOneFile.text(lang).to_owned();
            return refuse(self, sentence);
        }
        let Some(path) = paths.first().cloned() else { return Err(String::new()) };
        let is_z3l = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("z3l"));
        if !is_z3l {
            let sentence = Message::CatalogueDropWrongType.text(lang).to_owned();
            return refuse(self, sentence);
        }
        if let Some(pointer) = pointer {
            let inside_model = self.model_drop_rect.is_some_and(|rect| rect.contains(pointer));
            let inside_list = self.list_drop_rect.is_some_and(|rect| rect.contains(pointer));
            if !inside_model && !inside_list && (self.model_drop_rect.is_some() || self.list_drop_rect.is_some()) {
                let sentence = Message::CatalogueDropTarget.text(lang).to_owned();
                return refuse(self, sentence);
            }
        }
        if self.is_dirty() {
            let sentence = Message::CatalogueModelSaveFirst.text(lang).to_owned();
            return refuse(self, sentence);
        }
        let Some(catalogue) = self.catalogue.clone() else {
            let sentence = Message::CatalogueEmpty.text(lang).to_owned();
            return refuse(self, sentence);
        };
        let Some(draft) = self.draft.as_ref() else {
            let sentence = Message::CataloguePickItem.text(lang).to_owned();
            return refuse(self, sentence);
        };
        if draft.is_new {
            let sentence = Message::CatalogueModelSaveFirst.text(lang).to_owned();
            return refuse(self, sentence);
        }
        let kind_accepts = catalogue.kinds().get(draft.kind).is_some_and(|kind| kind.has(catalog::Trait::Expandable));
        let has_part = catalogue.item(draft.id).and_then(|item| item.part()).is_some();
        if !kind_accepts && !has_part {
            let sentence = Message::CatalogueDropNeedsPart.text(lang).to_owned();
            return refuse(self, sentence);
        }
        let Some(package) = self.packages.iter().find(|package| package.id == draft.id.package()) else {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [String::new()]);
            return refuse(self, sentence);
        };
        if package.read_only || self.read_only {
            let sentence = if self.read_only {
                Message::CatalogueStarterReadOnly.text(lang).to_owned()
            } else {
                Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()])
            };
            return refuse(self, sentence);
        }
        Ok(path)
    }

    /// Records the card's request for a model file; the card itself opens no dialog (ADR 0182).
    pub fn request_model(&mut self) {
        self.model_requested = true;
    }

    /// The sentence the shell reports through the status line.
    pub fn set_status(&mut self, sentence: String) {
        self.status = Some(sentence);
    }

    /// Attaches `bytes` (the chosen file `source`) as the open record's part model in one write.
    pub fn attach_model(&mut self, source: &Path, bytes: &[u8], lang: Lang) -> Result<ItemId, String> {
        if self.read_only {
            return Err(self.refuse_read_only(lang));
        }
        let Some(catalogue) = self.catalogue.as_ref() else {
            let sentence = Message::CatalogueEmpty.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        };
        let Some(draft) = self.draft.as_ref() else {
            let sentence = Message::CataloguePickItem.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        };
        if draft.is_new {
            let sentence = Message::CatalogueModelSaveFirst.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        if self.is_dirty() {
            let sentence = Message::CatalogueModelSaveFirst.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let item = match draft.to_item(catalogue) {
            Ok(item) => item,
            Err(sentence) => {
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        let id = item.id();
        let Some(package) = self.packages.iter().find(|package| package.id == id.package()).cloned() else {
            let sentence = format!("no connected package carries the id {}", id.serial());
            self.status = Some(sentence.clone());
            return Err(sentence);
        };
        if package.read_only {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(error) = writer.attach_part(&package.folder, &item, source, bytes) {
            let sentence = error.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload_now();
        self.select_now(id);
        let sentence = Message::CatalogueModelAttached.text(lang).to_owned();
        self.status = Some(sentence);
        Ok(id)
    }

    /// Saves the open record's current values as a new property set template in its package.
    pub fn save_template(&mut self, name: &str, lang: Lang) -> Result<String, String> {
        let refusal = |editor: &mut Self, sentence: String| -> Result<String, String> {
            editor.status = Some(sentence.clone());
            Err(sentence)
        };
        if self.read_only {
            let sentence = Message::CatalogueStarterReadOnly.text(lang).to_owned();
            return refusal(self, sentence);
        }
        let Some(catalogue) = self.catalogue.clone() else {
            return refusal(self, Message::CatalogueEmpty.text(lang).to_owned());
        };
        let Some(draft) = self.draft.as_ref() else {
            return refusal(self, Message::CataloguePickItem.text(lang).to_owned());
        };
        let Some(kind) = catalogue.kinds().get(draft.kind) else {
            return refusal(self, Message::CatalogueNoRegistry.text(lang).to_owned());
        };
        let name = name.trim();
        if name.is_empty() {
            return refusal(self, Message::CatalogueTemplateNameRequired.text(lang).to_owned());
        }
        let slug = slug_of(name);
        if Slug::new(&slug).is_err() {
            return refusal(self, Message::CatalogueSearchNameInvalid.text(lang).to_owned());
        }
        if catalogue.sets().by_slug(&slug).is_some() {
            return refusal(self, Message::CatalogueTemplateExists.with(lang, [&slug]));
        }
        let mut entries = Vec::new();
        for code in kind.accepts() {
            let Some(property) = catalogue.properties().get(*code) else { continue };
            let Some(value) = draft.values.get(code) else { continue };
            let unit = number_unit(&catalogue, property.ty());
            if template_blank(value, property.ty(), catalogue.currency(), unit) {
                continue;
            }
            let written = match value.to_value(property.ty(), unit) {
                Ok(written) => written,
                Err(reason) => return refusal(self, reason),
            };
            if let Err(reason) = property.check(&written) {
                return refusal(self, reason);
            }
            entries.push(SetEntryWire { property: code.get(), required: false, default: Some(written) });
        }
        if entries.is_empty() {
            return refusal(self, Message::CatalogueTemplateEmpty.text(lang).to_owned());
        }
        let Some(package) = self.packages.iter().find(|package| package.id == draft.id.package()).cloned() else {
            return refusal(self, format!("no connected package carries the id {}", draft.id.serial()));
        };
        if package.read_only {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]);
            return refusal(self, sentence);
        }
        let next = package.registry.sets.iter().map(|row| row.code).max().unwrap_or(0).checked_add(1);
        let Some(code) = next.filter(|code| *code != 0) else {
            return refusal(self, Message::CatalogueTemplateEmpty.text(lang).to_owned());
        };
        let mut registry = package.registry.clone();
        registry.sets.push(SetWire { code, slug: slug.clone(), label: name.to_owned(), entries });
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => return refusal(self, error.to_string()),
        };
        if let Err(error) = writer.save_registry(&package.folder, &registry) {
            return refusal(self, error.to_string());
        }
        writer.close();
        self.reload_now();
        if let Some(set) = self.catalogue.as_ref().and_then(|catalogue| catalogue.sets().by_slug(&slug)) {
            self.template_choice = Some(set.code());
        }
        self.template_save_open = false;
        self.template_name.clear();
        self.template_error = None;
        let sentence = Message::CatalogueTemplateSaved.with(lang, [name]);
        self.status = Some(sentence.clone());
        Ok(sentence)
    }

    /// Reads a supplier's price list and writes every row it applies as one revision per package.
    ///
    /// The batch plans in `catalog` and writes nothing: a row whose currency we cannot print, whose
    /// key names no record or whose price is not a number is refused with its line, and the rows that
    /// do resolve land in one write — one manifest bump per package, so a reader sees one change. The
    /// answer is the sentence the status line shows, and it is the error when nothing was written.
    pub fn import_prices(&mut self, path: &Path, lang: Lang) -> Result<String, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|error| Message::PriceListUnread.text(lang).replace("{}", &error.to_string()))?;
        let catalogue = self.catalogue.as_ref().ok_or_else(|| Message::CatalogueEmpty.text(lang))?;
        let batch = catalog::PriceBatch::read(&text, catalogue);
        let refused: Vec<String> =
            batch.refused().take(REFUSALS_SHOWN).map(|(line, reason)| format!("{line}: {reason}")).collect();
        let Some((first_id, first_price)) = batch.applied().next() else {
            let sentence = batch.sentence();
            let shown = if refused.is_empty() { String::new() } else { format!(" — {}", refused.join("; ")) };
            self.status = Some(format!("{sentence}{shown}"));
            return Err(sentence);
        };
        let source = first_price.source().system().map(|system| system.as_str().to_owned()).unwrap_or_default();
        let name = format!("prices-{source}");
        let Some(overlay) = batch.overlay(&name) else {
            let sentence = batch.sentence();
            self.status = Some(sentence.clone());
            return Err(sentence);
        };
        // One overlay, one write, one revision: the file lands in the package of the first record it
        // prices, and the manifest moves once after every row is in place.
        let folder = self
            .packages
            .iter()
            .find(|info| info.id == first_id.package())
            .map(|info| info.folder.clone())
            .ok_or_else(|| format!("no connected package carries the id prefix {}", first_id.package()))?;
        if self.packages.iter().any(|info| info.folder == folder && info.read_only) {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [folder]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut writer = FolderWriter::open(&self.root).map_err(|error| error.to_string())?;
        if let Err(error) = writer.save_overlay(&folder, &catalog::Overlay::Prices(overlay)) {
            let sentence = error.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload_now();
        let mut sentence = batch.sentence();
        if !refused.is_empty() {
            sentence.push_str(&format!(" — {}", refused.join("; ")));
        }
        self.status = Some(sentence.clone());
        Ok(sentence)
    }

    /// Draws the window's body into `ui`.
    ///
    /// The shell gives one `Ui` and the editor creates no host of its own: a panel, a window or an
    /// area belongs to `app/src/catalogue_app.rs`, which owns this screen's frame (`cargo xtask
    /// ui-rules`).
    pub fn show(&mut self, ui: &mut Ui) {
        let lang = crate::language(ui.ctx());
        let hovering = ui.ctx().input(|input| !input.raw.hovered_files.is_empty());
        self.drop_hover = hovering && (self.model_drop_rect.is_some() || self.list_drop_rect.is_some());
        if matches!(self.tab, Tab::Library | Tab::Registries)
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            self.focus_search = true;
        }
        let text_focused = ui.ctx().memory(|memory| memory.focused().is_some());
        if !text_focused && ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::N)) {
            self.new_item(lang);
        }
        if ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.overlay_edit.take().is_some() {
                // Escape closes the inline quote/stock form without a write.
            } else if self.overlay_remove.take().is_some() {
                // Escape cancels the inline removal confirmation.
            } else if let Some(id) = ui.ctx().memory(|memory| memory.focused()) {
                ui.ctx().memory_mut(|memory| memory.surrender_focus(id));
            } else if self.set_confirm {
                self.set_confirm = false;
            } else if self.package_disconnect.is_some() {
                self.package_disconnect = None;
            } else if self.tab == Tab::Registries && !self.registry_filter.trim().is_empty() {
                self.registry_filter.clear();
            } else if self.tab == Tab::Library
                && (!self.filter.trim().is_empty() || self.kind.is_some() || self.class.is_some() || self.archived)
            {
                self.filter.clear();
                self.kind = None;
                self.class = None;
                self.archived = false;
            }
        }
        self.keys(ui);
        self.toolbar(ui, lang);
        if self.guard.is_some() {
            self.guard_bar(ui, lang);
        }
        ui.separator();
        self.tabs(ui, lang);
        ui.separator();
        let chrome = if self.tab == Tab::Library { FILTER_HEIGHT } else { 0.0 };
        let body = (ui.available_height() - STATUS_HEIGHT - chrome).max(MIN_BODY);
        match self.tab {
            Tab::Library => self.library(ui, lang, body),
            Tab::Registries => self.registries(ui, lang, body),
            Tab::Packages => {
                egui::ScrollArea::vertical().id_salt("catalogue-packages").show(ui, |ui| self.packages(ui, lang));
            }
        }
        ui.separator();
        self.status_line(ui, lang);
        self.ask();
    }

    /// The keyboard walks the table: Up and Down move the row, Enter opens it in the card.
    ///
    /// A focused field keeps its own keys, so typing a name in the card does not walk the list.
    fn keys(&mut self, ui: &mut Ui) {
        if self.tab != Tab::Library || ui.ctx().memory(|memory| memory.focused().is_some()) {
            return;
        }
        let (up, down, enter, select_all) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::Enter),
                input.key_pressed(egui::Key::A) && (input.modifiers.command || input.modifiers.ctrl),
            )
        });
        if select_all {
            if let Some((_, answer)) = self.answer.as_ref() {
                let ids: Vec<ItemId> = answer.ids().to_vec();
                self.select_records(ids);
            }
            return;
        }
        if !(up || down || enter) {
            return;
        }
        let Some((_, answer)) = self.answer.as_ref() else { return };
        let len = answer.len();
        if len == 0 {
            self.cursor = None;
            return;
        }
        if down {
            self.cursor = Some(self.cursor.map_or(0, |cursor| (cursor + 1).min(len - 1)));
        }
        if up {
            self.cursor = Some(self.cursor.map_or(len - 1, |cursor| cursor.saturating_sub(1)));
        }
        let opened = if enter { self.cursor.and_then(|cursor| answer.ids().get(cursor)).copied() } else { None };
        if let Some(id) = opened {
            self.select(id);
        }
    }

    /// The document row, the action row, and the inline confirmations the window asks for.
    fn toolbar(&mut self, ui: &mut Ui, lang: Lang) {
        let writable = self.writable_new_package().is_some();
        let reason = self.no_writable_reason(lang);
        let save_writable = if self.read_only {
            false
        } else if let Some(package) =
            self.draft.as_ref().and_then(|draft| self.packages.iter().find(|package| package.id == draft.id.package()))
        {
            !package.read_only
        } else {
            writable
        };
        let save_reason = self
            .draft
            .as_ref()
            .and_then(|draft| {
                self.packages.iter().find(|package| package.id == draft.id.package() && package.read_only)
            })
            .map(|package| Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]))
            .unwrap_or_else(|| reason.clone());
        ui.horizontal(|ui| {
            ui.strong(Message::CatalogueTitle.text(lang));
            ui.separator();
            ui.small(Message::CatalogueFolder.text(lang));
            let path = self.root.to_string_lossy().into_owned();
            let reserved = 300.0;
            let width = (ui.available_width() - reserved).max(60.0);
            ui.add_sized([width, 18.0], egui::Label::new(egui::RichText::new(&path).monospace()).truncate())
                .on_hover_text(&path);
            if ui.button(Message::CatalogueReload.text(lang)).clicked() {
                self.reload();
            }
            if self.is_dirty() {
                ui.separator();
                ui.strong(Message::CatalogueDirty.text(lang));
            }
        });
        ui.horizontal(|ui| {
            let writable_packages: Vec<(usize, String)> = self
                .packages
                .iter()
                .enumerate()
                .filter(|(_, package)| !package.read_only)
                .map(|(index, package)| (index, package.label.clone()))
                .collect();
            if !writable_packages.is_empty() {
                ui.small(Message::CataloguePackage.text(lang));
                let selected = self.writable_new_package().map_or_else(String::new, |package| package.label.clone());
                egui::ComboBox::from_id_salt("catalogue-package").selected_text(selected).show_ui(ui, |ui| {
                    for (index, label) in &writable_packages {
                        ui.selectable_value(&mut self.new_package, *index, label.as_str());
                    }
                });
                ui.separator();
            }
            if action_button(ui, writable, Message::CatalogueNewItem.text(lang), &reason) {
                self.new_item(lang);
            }
            if action_button(ui, save_writable, Message::CatalogueSave.text(lang), &save_reason) {
                // The refusal is already the status line: the save writes its own sentence.
                let _ = self.save_active(lang);
            }
            let mut import_prices = false;
            let mut ask_set = false;
            ui.add_enabled_ui(writable, |ui| {
                egui::containers::menu::MenuButton::from_button(egui::Button::new("…")).ui(ui, |ui| {
                    if action_button(ui, writable, Message::CatalogueImportPrices.text(lang), &reason) {
                        import_prices = true;
                    }
                    if action_button(ui, writable, Message::CatalogueImportSet.text(lang), &reason) {
                        ask_set = true;
                    }
                });
            })
            .response
            .on_disabled_hover_text(&reason);
            if import_prices {
                // The shell owns the system file manager, so the press becomes a request it takes.
                self.import_requested = true;
            }
            if ask_set {
                self.set_confirm = true;
            }
        });
        if self.read_only {
            ui.small(&reason);
        } else if let Some(draft) = self.draft.as_ref()
            && let Some(package) =
                self.packages.iter().find(|package| package.id == draft.id.package() && package.read_only)
        {
            ui.small(Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]));
        }
        if self.set_confirm {
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                ui.small(Message::CatalogueImportSetConfirm.text(lang));
                if ui.button(Message::CatalogueConfirm.text(lang)).clicked() {
                    self.set_confirm = false;
                    // The shell walks the folder and converts its documents; the window only asks.
                    self.set_requested = true;
                }
                if ui.button(Message::Cancel.text(lang)).clicked() {
                    self.set_confirm = false;
                }
            });
        }
    }

    /// The inline question an unsaved draft raises before the action that would drop it.
    fn guard_bar(&mut self, ui: &mut Ui, lang: Lang) {
        if self.guard.is_none() {
            return;
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.small(Message::CatalogueUnsavedGuard.text(lang));
            if ui.button(Message::CatalogueSaveAndContinue.text(lang)).clicked() {
                self.guard_save(lang);
            }
            if ui.button(Message::CatalogueDiscard.text(lang)).clicked() {
                self.discard_guard();
            }
            if ui.button(Message::Cancel.text(lang)).clicked() {
                self.guard = None;
            }
        });
    }

    /// The three surfaces, and the only place that chooses between them.
    fn tabs(&mut self, ui: &mut Ui, lang: Lang) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.tab, Tab::Library, Message::CatalogueLibrary.text(lang));
            ui.selectable_value(&mut self.tab, Tab::Registries, Message::CatalogueRegistry.text(lang));
            ui.selectable_value(&mut self.tab, Tab::Packages, Message::CataloguePackages.text(lang));
        });
    }

    /// The library tab: the filter bar over the navigator, the table and the card.
    fn library(&mut self, ui: &mut Ui, lang: Lang, body: f32) {
        // The answer is taken out of the editor while it is drawn: the navigator and the header write
        // the view state, and the answer is not part of it.
        let answer = self.answer.take();
        let held = answer.as_ref().map(|(_, answer)| answer);
        self.filter_bar(ui, lang, held);
        ui.separator();
        let free = ui.available_width();
        let narrow = free < 860.0;
        let (navigator, card, table) = detail_columns(free, narrow, self.detail_width);
        let min_card = if narrow { CARD_NARROW } else { CARD_MIN };
        let max_card = (free - navigator - if narrow { TABLE_MIN_NARROW } else { TABLE_MIN } - (SPLITTER_WIDTH + 14.0))
            .clamp(min_card, CARD_MAX);
        let row_rect = egui::Rect::from_min_size(ui.cursor().min, vec2(free, body));
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(row_rect).layout(Layout::left_to_right(Align::Min)));
        row.set_clip_rect(row_rect.intersect(ui.clip_rect()));
        let nav_rect = egui::Rect::from_min_size(row.cursor().min, vec2(navigator, body));
        row.allocate_ui_with_layout(vec2(navigator, body), Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("catalogue-navigator")
                .max_height(body)
                .show(ui, |ui| self.navigator(ui, lang, held));
        });
        row.separator();
        let table_rect = egui::Rect::from_min_size(row.cursor().min, vec2(table, body));
        row.allocate_ui_with_layout(vec2(table, body), Layout::top_down(Align::Min), |ui| {
            self.table(ui, lang, held);
        });
        let mut drag = 0.0f32;
        row.allocate_ui_with_layout(vec2(SPLITTER_WIDTH, body), Layout::top_down(Align::Min), |ui| {
            let rect = ui.max_rect();
            let response =
                ui.interact(rect, ui.scope_id().with("catalogue-detail-splitter"), egui::Sense::click_and_drag());
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            ui.painter().vline(rect.center().x, rect.y_range(), egui::Stroke::new(1.0, theme::line(ui)));
            if response.dragged() {
                drag = response.drag_delta().x;
            }
        });
        if drag != 0.0 {
            self.detail_width = (card - drag).clamp(min_card, max_card);
        }
        row.allocate_ui_with_layout(vec2(card, body), Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt("catalogue-card").max_height(body).show(ui, |ui| {
                self.bulk_bar(ui, lang);
                self.card(ui, lang);
            });
        });
        self.list_drop_rect = Some(table_rect.union(nav_rect));
        ui.allocate_rect(row_rect, egui::Sense::hover());
        self.answer = answer;
    }

    /// The text, the retired rows, the quick kind/class chips and the count of matched records.
    fn filter_bar(&mut self, ui: &mut Ui, lang: Lang, answer: Option<&Answer>) {
        ui.horizontal(|ui| {
            let response = ui.add(
                TextEdit::singleline(&mut self.filter)
                    .id(egui::Id::unique("catalogue-filter"))
                    .hint_text(Message::CatalogueFilter.text(lang))
                    .desired_width(180.0),
            );
            if self.focus_search {
                response.request_focus();
                self.focus_search = false;
            }
            ui.checkbox(&mut self.archived, Message::CatalogueArchived.text(lang));
            if let Some(answer) = answer {
                ui.separator();
                let matched = answer.len().to_string();
                let total = answer.total().to_string();
                ui.small(Message::CatalogueMatchedOf.with(lang, [matched.as_str(), total.as_str()]));
            }
        });
        let Some(catalogue) = self.catalogue.clone() else { return };
        ui.horizontal_wrapped(|ui| {
            let all_active = self.kind.is_none() && self.class.is_none();
            let all_label =
                format!("{} ({})", Message::CatalogueChipAll.text(lang), answer.map_or(0, |answer| answer.total()));
            if ui.selectable_label(all_active, all_label).clicked() {
                self.kind = None;
                self.class = None;
            }
            for kind in catalogue.kinds().iter() {
                let active = self.kind == Some(kind.code());
                let name = kind_label(kind.slug().as_str(), kind.label(), lang);
                let count = answer.map_or(0, |answer| answer.of_kind(kind.code()));
                let label = format!("{name} ({count})");
                if ui.selectable_label(active, label).on_hover_text(kind.slug().as_str()).clicked() {
                    self.kind = if active { None } else { Some(kind.code()) };
                }
            }
            if let Some(answer) = answer {
                for (class, count) in answer.classes() {
                    let active = self.class == Some(class);
                    let name = class.row().map_or_else(|| class.to_string(), |row| row.label().text(lang).to_owned());
                    let slug = class.row().map_or("", |row| row.slug());
                    let label = format!("{name} ({count})");
                    let hint = format!("{class} · {slug}");
                    if ui.selectable_label(active, label).on_hover_text(hint).clicked() {
                        self.class = if active { None } else { Some(class) };
                    }
                }
            }
        });
    }

    /// The navigator: the by-folder/by-kind switch, and the tree with a count on every branch.
    fn navigator(&mut self, ui: &mut Ui, lang: Lang, answer: Option<&Answer>) {
        let Some(catalogue) = self.catalogue.clone() else {
            ui.small(self.refusal.clone().unwrap_or_else(|| Message::CatalogueEmpty.text(lang).to_owned()));
            return;
        };
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.navigator == Navigator::Folders, Message::CatalogueByFolder.text(lang))
                .clicked()
            {
                self.navigator = Navigator::Folders;
                self.sort = Sort::Folder;
            }
            if ui.selectable_label(self.navigator == Navigator::Kinds, Message::CatalogueByKind.text(lang)).clicked() {
                self.navigator = Navigator::Kinds;
                self.sort = Sort::Kind;
            }
        });
        ui.separator();
        match self.navigator {
            Navigator::Folders => self.folder_tree(ui, lang, &catalogue, answer),
            Navigator::Kinds => self.kind_tree(ui, lang, &catalogue, answer),
        }
    }

    /// The folder tree: the branches a package declares, each with the count it holds, and the
    /// records no branch holds under *Unfiled*.
    fn folder_tree(&mut self, ui: &mut Ui, lang: Lang, catalogue: &Catalogue, answer: Option<&Answer>) {
        let every = answer.map_or(0, Answer::len);
        let mut drop_on: Option<(ItemId, Option<FolderCode>)> = None;
        ui.horizontal(|ui| {
            if ui.selectable_label(self.folder == FolderFilter::Any, Message::CatalogueAllFolders.text(lang)).clicked()
            {
                self.folder = FolderFilter::Any;
            }
            ui.small(every.to_string());
        });
        let roots: Vec<FolderCode> =
            catalogue.folders().iter().filter(|folder| folder.parent().is_none()).map(|folder| folder.code()).collect();
        let mut stack: Vec<(FolderCode, u16)> = roots.into_iter().rev().map(|code| (code, 0)).collect();
        while let Some((code, depth)) = stack.pop() {
            let Some(folder) = catalogue.folders().get(code) else { continue };
            let children: Vec<FolderCode> = catalogue
                .folders()
                .iter()
                .filter(|child| child.parent() == Some(code))
                .map(|child| child.code())
                .collect();
            let count = answer.map_or(0, |answer| answer.in_folder(code));
            ui.horizontal(|ui| {
                ui.add_space(f32::from(depth) * 12.0);
                if children.is_empty() {
                    ui.add_space(16.0);
                } else {
                    let open = self.open.contains(&code);
                    if ui.small_button(if open { "\u{25be}" } else { "\u{25b8}" }).clicked() {
                        if open {
                            self.open.remove(&code);
                        } else {
                            self.open.insert(code);
                        }
                    }
                }
                let response = ui.selectable_label(self.folder == FolderFilter::Filed(code), folder.label());
                if response.clicked() {
                    self.folder = FolderFilter::Filed(code);
                }
                if let Some(id) = response.dnd_release_payload::<ItemId>() {
                    drop_on = Some((*id, Some(code)));
                }
                ui.small(count.to_string());
            });
            if self.open.contains(&code) {
                for child in children.into_iter().rev() {
                    stack.push((child, depth.saturating_add(1)));
                }
            }
        }
        let unfiled = answer.map_or(0, Answer::unfiled);
        ui.horizontal(|ui| {
            let response =
                ui.selectable_label(self.folder == FolderFilter::Unfiled, Message::CatalogueUnfiled.text(lang));
            if response.clicked() {
                self.folder = FolderFilter::Unfiled;
            }
            if let Some(id) = response.dnd_release_payload::<ItemId>() {
                drop_on = Some((*id, None));
            }
            ui.small(unfiled.to_string());
        });
        if let Some((id, folder)) = drop_on {
            let _ = self.file_record(id, folder, lang);
        }
        if let FolderFilter::Filed(code) = self.folder
            && let Some(folder) = catalogue.folders().get(code)
        {
            let folder_label = folder.label().to_owned();
            let reason = self
                .folder_package(code)
                .and_then(|package| self.package_read_only_reason(&package.folder, lang))
                .or_else(|| {
                    (self.read_only || self.folder_package(code).is_none()).then(|| self.no_writable_reason(lang))
                })
                .unwrap_or_default();
            let writable = reason.is_empty();
            ui.separator();
            ui.small(&folder_label);
            ui.horizontal_wrapped(|ui| {
                if action_button(ui, writable, Message::CatalogueNewSubfolder.text(lang), &reason) {
                    self.open_new_subfolder(code, lang);
                }
                if action_button(ui, writable, Message::CatalogueEditFolder.text(lang), &reason) {
                    self.open_registry_row(RegistryRow::Folder(code.get()));
                }
                if action_button(ui, writable, Message::CatalogueDeleteFolder.text(lang), &reason) {
                    self.folder_delete = Some(code);
                }
            });
            if !writable {
                ui.small(reason);
            }
            if self.folder_delete == Some(code) && writable {
                ui.small(Message::CatalogueConfirmDeleteFolder.with(lang, [folder_label.as_str()]));
                ui.horizontal(|ui| {
                    if ui.button(Message::CatalogueConfirm.text(lang)).clicked() {
                        self.folder_delete = None;
                        let _ = self.delete_folder(code, lang);
                    }
                    if ui.button(Message::Cancel.text(lang)).clicked() {
                        self.folder_delete = None;
                    }
                });
            }
        }
    }

    /// Files one record into `folder` (or unfiled) as one write and one revision.
    pub fn file_record(&mut self, id: ItemId, folder: Option<FolderCode>, lang: Lang) -> Result<(), String> {
        if self.read_only {
            let sentence = self.refuse_read_only(lang);
            return Err(sentence);
        }
        let Some(catalogue) = self.catalogue.clone() else {
            return Err(Message::CatalogueEmpty.text(lang).to_owned());
        };
        let Some(item) = catalogue.item(id).cloned() else {
            return Err(format!("no record `{id}`"));
        };
        let Some(package) = self.packages.iter().find(|package| package.id == id.package()).cloned() else {
            return Err(format!("no connected package carries the id prefix {}", id.package()));
        };
        if package.read_only {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let item = match folder {
            Some(code) => item.filed_in(code),
            None => item.unfiled(),
        };
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(error) = writer.save_item(&package.folder, &item) {
            let sentence = error.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload_now();
        self.select_now(id);
        let sentence = Message::CatalogueRecordFiled.text(lang).to_owned();
        self.status = Some(sentence);
        Ok(())
    }

    /// Opens a new subfolder draft under `parent` in the package that declares it.
    fn open_new_subfolder(&mut self, parent: FolderCode, lang: Lang) {
        let Some(package) = self
            .packages
            .iter()
            .find(|package| package.registry.folders.iter().any(|folder| folder.code == parent.get()))
            .cloned()
        else {
            return;
        };
        if let Some(reason) = self.package_read_only_reason(&package.folder, lang) {
            self.status = Some(reason);
            return;
        }
        let next = package.registry.folders.iter().map(|folder| folder.code).max().unwrap_or(0).saturating_add(1);
        let fields =
            RegistryFields::Folder { code: next, slug: String::new(), label: String::new(), parent: Some(parent) };
        self.registry_edit = Some(RegistryEdit { package: package.folder, row: None, fields });
        self.rule = None;
        self.registry_errors.clear();
        self.status = None;
    }

    /// Removes a folder row from its package: the writer refuses a folder that still has a child or a
    /// record, naming both, and leaves the folder untouched.
    fn delete_folder(&mut self, code: FolderCode, lang: Lang) -> Result<(), String> {
        let Some(package) = self
            .packages
            .iter()
            .find(|package| package.registry.folders.iter().any(|folder| folder.code == code.get()))
            .cloned()
        else {
            return Err(format!("no package declares folder {}", code.get()));
        };
        if package.read_only {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut registry = package.registry.clone();
        registry.folders.retain(|folder| folder.code != code.get());
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(error) = writer.save_registry(&package.folder, &registry) {
            let sentence = error.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload_now();
        if self.folder == FolderFilter::Filed(code) {
            self.folder = FolderFilter::Any;
        }
        let sentence = Message::CatalogueFolderDeleted.text(lang).to_owned();
        self.status = Some(sentence);
        Ok(())
    }

    /// The kinds the packages declare, each with the count it holds.
    fn kind_tree(&mut self, ui: &mut Ui, lang: Lang, catalogue: &Catalogue, answer: Option<&Answer>) {
        let every = answer.map_or(0, Answer::total);
        ui.horizontal(|ui| {
            if ui.selectable_label(self.kind.is_none(), Message::CatalogueAnyKind.text(lang)).clicked() {
                self.kind = None;
            }
            ui.small(every.to_string());
        });
        for kind in catalogue.kinds().iter() {
            let count = answer.map_or(0, |answer| answer.of_kind(kind.code()));
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        self.kind == Some(kind.code()),
                        kind_label(kind.slug().as_str(), kind.label(), lang),
                    )
                    .clicked()
                {
                    self.kind = Some(kind.code());
                }
                ui.small(count.to_string());
            });
        }
    }

    /// The table: the columns a record carries, drawn only for the rows inside the viewport.
    fn table(&mut self, ui: &mut Ui, lang: Lang, answer: Option<&Answer>) {
        let Some(catalogue) = self.catalogue.clone() else { return };
        let Some(answer) = answer else {
            ui.small(Message::CatalogueNothingMatched.text(lang));
            return;
        };
        if answer.is_empty() {
            ui.small(Message::CatalogueNothingMatched.text(lang));
            return;
        }
        let mut sort = self.sort;
        let mut opened = None;
        let modifiers = ui.input(|input| input.modifiers);
        let width = ui.available_width().max(160.0);
        let narrow = width < 380.0;
        let active_kind = self.kind.and_then(|code| catalogue.kinds().get(code));
        let headers = table_columns(&catalogue, active_kind, narrow);
        let shares: Vec<f32> = headers
            .iter()
            .map(|column| if narrow { narrow_column_width(*column) } else { column_width(*column).0 })
            .collect();
        let total_share: f32 = shares.iter().sum();
        let mut builder =
            TableBuilder::new(ui).id_salt("catalogue-table").striped(true).sense(egui::Sense::click_and_drag());
        for (column, share) in headers.iter().zip(shares) {
            let (_, least, _) = column_width(*column);
            let initial = if total_share > 0.0 { (width * share / total_share).max(least.min(18.0)) } else { 60.0 };
            builder = builder.column(TableColumn::initial(initial).at_least(18.0).clip(true));
        }
        builder
            .header(24.0, |mut header| {
                for column in &headers {
                    let column = *column;
                    header.col(|ui| {
                        let active = match self.sort {
                            Sort::Column { column: sorted, descending } if sorted == column => Some(descending),
                            _ => None,
                        };
                        let name = column_label(column, lang);
                        let label = match active {
                            Some(true) => format!("{name} ▼"),
                            Some(false) => format!("{name} ▲"),
                            None => name.clone(),
                        };
                        if ui.selectable_label(active.is_some(), label).on_hover_text(name).clicked() {
                            sort = Sort::Column { column, descending: active == Some(false) };
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(ROW_HEIGHT, answer.len(), |mut row| {
                    let index = row.index();
                    let Some(id) = answer.ids().get(index).copied() else { return };
                    let Some(item) = catalogue.item(id) else { return };
                    let selected = self.cursor == Some(index)
                        || self.selected.contains(&id)
                        || self.draft.as_ref().is_some_and(|draft| draft.id == id);
                    row.set_selected(selected);
                    let visual = item_swatch(&catalogue, &self.materials, item);
                    for column in &headers {
                        let column = *column;
                        row.col(|ui| {
                            let text = cell_in(
                                &catalogue,
                                item,
                                column,
                                lang,
                                self.preferred_source.as_deref(),
                                self.price_aging,
                            );
                            if column == CatalogueColumn::Name {
                                ui.horizontal(|ui| {
                                    draw_swatch(ui, &visual);
                                    let response = ui.add(
                                        egui::Label::new(text.clone()).truncate().sense(egui::Sense::click_and_drag()),
                                    );
                                    let response = response.on_hover_text(&text);
                                    response.dnd_set_drag_payload(id);
                                });
                            } else if column == CatalogueColumn::Decor && !text.is_empty() {
                                ui.horizontal(|ui| {
                                    draw_swatch(ui, &visual);
                                    let cell_response = ui.add(
                                        egui::Label::new(text.clone()).truncate().sense(egui::Sense::click_and_drag()),
                                    );
                                    let cell_response = cell_response.on_hover_text(&text);
                                    cell_response.dnd_set_drag_payload(id);
                                });
                            } else {
                                let cell_response = ui.add(
                                    egui::Label::new(text.clone()).truncate().sense(egui::Sense::click_and_drag()),
                                );
                                let cell_response =
                                    if text.is_empty() { cell_response } else { cell_response.on_hover_text(&text) };
                                cell_response.dnd_set_drag_payload(id);
                            }
                        });
                    }
                    let response = row.response();
                    if response.clicked() {
                        opened = Some((id, index, modifiers));
                    }
                });
            });
        if sort != self.sort {
            self.sort = sort;
        }
        if let Some((id, index, modifiers)) = opened {
            let ids: Vec<ItemId> = answer.ids().to_vec();
            self.cursor = Some(index);
            self.handle_row_click(id, index, &ids, modifiers);
            self.select(id);
        }
    }

    /// Click, shift-click and ctrl-click on a table row, as the selection the bulk bar edits.
    fn handle_row_click(&mut self, id: ItemId, index: usize, ids: &[ItemId], modifiers: egui::Modifiers) {
        if modifiers.ctrl || modifiers.command {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
            self.anchor = Some(index);
        } else if modifiers.shift
            && let Some(anchor) = self.anchor
        {
            let (from, to) = if anchor <= index { (anchor, index) } else { (index, anchor) };
            self.selected.clear();
            for id in ids.iter().skip(from).take(to.saturating_sub(from).saturating_add(1)) {
                self.selected.insert(*id);
            }
        } else {
            self.selected.clear();
            self.selected.insert(id);
            self.anchor = Some(index);
        }
        self.sync_bulk_drafts();
    }

    /// Replaces the selection with `ids`, as ctrl-A over the current query result does.
    pub fn select_records(&mut self, ids: impl IntoIterator<Item = ItemId>) {
        self.selected = ids.into_iter().collect();
        self.sync_bulk_drafts();
    }

    /// How many records are selected.
    pub fn selected_count(&self) -> usize {
        self.selected.len()
    }

    /// The property fields every selected kind accepts, in code order.
    pub fn bulk_fields(&self) -> Vec<PropertyCode> {
        let Some(catalogue) = self.catalogue.as_ref() else { return Vec::new() };
        self.bulk_codes(catalogue)
    }

    fn bulk_codes(&self, catalogue: &Catalogue) -> Vec<PropertyCode> {
        let mut common: Option<BTreeSet<PropertyCode>> = None;
        for id in &self.selected {
            let Some(item) = catalogue.item(*id) else { continue };
            let Some(kind) = catalogue.kinds().get(item.kind()) else { continue };
            let codes: BTreeSet<PropertyCode> = kind.accepts().iter().copied().collect();
            common = Some(match common {
                Some(held) => held.intersection(&codes).copied().collect(),
                None => codes,
            });
        }
        common.unwrap_or_default().into_iter().collect()
    }

    /// Keeps the bulk drafts to the common fields of the current selection, seeding a draft from
    /// the first selected record or the property's default.
    fn sync_bulk_drafts(&mut self) {
        let Some(catalogue) = self.catalogue.clone() else {
            self.bulk_drafts.clear();
            self.bulk_dirty.clear();
            return;
        };
        let codes = self.bulk_codes(&catalogue);
        let first = self.selected.iter().next().and_then(|id| catalogue.item(*id));
        let mut drafts = BTreeMap::new();
        for code in &codes {
            let Some(property) = catalogue.properties().get(*code) else { continue };
            let unit = number_unit(&catalogue, property.ty());
            let draft = self.bulk_drafts.get(code).cloned().unwrap_or_else(|| {
                first.and_then(|item| item.prop(*code)).map_or_else(
                    || ValueDraft::default_for(property.ty(), catalogue.currency(), unit),
                    |value| ValueDraft::of(property.ty(), value, unit),
                )
            });
            drafts.insert(*code, draft);
        }
        self.bulk_drafts = drafts;
        self.bulk_dirty.retain(|code| codes.contains(code));
    }

    /// Draws the count of selected records, the common fields and the apply/archive actions.
    fn bulk_bar(&mut self, ui: &mut Ui, lang: Lang) {
        let count = self.selected.len();
        if count == 0 {
            return;
        }
        let Some(catalogue) = self.catalogue.clone() else { return };
        ui.strong(Message::CatalogueSelected.with(lang, [count]));
        if let Some((confirm, touched)) = self.bulk_confirm.clone() {
            let sentence = match &confirm {
                BulkConfirm::Archive => Message::CatalogueConfirmArchive.with(lang, [touched]),
                BulkConfirm::Values(_) => Message::CatalogueConfirmValues.with(lang, [touched]),
            };
            ui.small(sentence);
            ui.horizontal(|ui| {
                if ui.button(Message::CatalogueConfirm.text(lang)).clicked() {
                    let _ = self.confirm_bulk(lang);
                }
                if ui.button(Message::Cancel.text(lang)).clicked() {
                    self.bulk_confirm = None;
                }
            });
            ui.separator();
            return;
        }
        let codes = self.bulk_codes(&catalogue);
        let first_id = self.selected.iter().next().copied();
        egui::Grid::new("catalogue-bulk").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
            for code in &codes {
                let Some(row) = catalogue.properties().get(*code) else { continue };
                let name = property_label(row.slug().as_str(), row.label(), lang);
                ui.label(name);
                let value = self.bulk_drafts.get(code).cloned();
                let mut written = None;
                let rules = match row.ty() {
                    PropertyType::Rule { family } => {
                        first_id.map_or_else(Vec::new, |id| catalogue.rules_for(*family, id))
                    }
                    _ => Vec::new(),
                };
                let context = FieldContext {
                    aging: self.price_aging,
                    lang,
                    unit: number_unit(&catalogue, row.ty()),
                    rules: &rules,
                    code: *code,
                    price_unit: None,
                    width: crate::scrub::FIELD_WIDTH,
                };
                ui.horizontal(|ui| written = field(ui, row.ty(), value, &context).written);
                if let Some(new_value) = written
                    && self.bulk_drafts.get(code) != Some(&new_value)
                {
                    self.bulk_drafts.insert(*code, new_value);
                    self.bulk_dirty.insert(*code);
                }
                ui.end_row();
            }
        });
        ui.horizontal(|ui| {
            if ui.button(Message::CatalogueBulkApply.text(lang)).clicked() {
                let _ = self.apply_bulk_drafts(lang);
            }
            if ui.button(Message::CatalogueArchiveSelected.text(lang)).clicked() {
                self.bulk_confirm = Some((BulkConfirm::Archive, count));
            }
        });
        ui.separator();
    }

    /// Turns the touched bulk drafts into one write across the selection.
    fn apply_bulk_drafts(&mut self, lang: Lang) -> Result<String, String> {
        let Some(catalogue) = self.catalogue.clone() else {
            return Err(Message::CatalogueEmpty.text(lang).to_owned());
        };
        let codes: Vec<PropertyCode> = self.bulk_dirty.iter().copied().collect();
        if codes.is_empty() {
            let sentence = "no bulk field was changed".to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut changes = Vec::new();
        for code in codes {
            let Some(row) = catalogue.properties().get(code) else { continue };
            let Some(draft) = self.bulk_drafts.get(&code) else { continue };
            match draft.to_value(row.ty(), number_unit(&catalogue, row.ty())) {
                Ok(value) => changes.push((code, value)),
                Err(sentence) => {
                    self.status = Some(sentence.clone());
                    return Err(sentence);
                }
            }
        }
        self.bulk_confirm = Some((BulkConfirm::Values(changes), self.selected.len()));
        Ok(String::new())
    }

    /// The one confirmation: writes the pending destructive change or the touched fields.
    pub fn confirm_bulk(&mut self, lang: Lang) -> Result<String, String> {
        let Some((confirm, _)) = self.bulk_confirm.take() else {
            return Err("nothing is waiting for confirmation".to_owned());
        };
        match confirm {
            BulkConfirm::Archive => self.write_bulk(&[], true, lang),
            BulkConfirm::Values(changes) => self.write_bulk(&changes, false, lang),
        }
    }

    /// Writes `changes` (and optionally archives) every selected record in one `save_items` call.
    pub fn apply_bulk_values(
        &mut self,
        changes: &[(PropertyCode, PropertyValue)],
        lang: Lang,
    ) -> Result<String, String> {
        self.write_bulk(changes, false, lang)
    }

    fn write_bulk(
        &mut self,
        changes: &[(PropertyCode, PropertyValue)],
        archive: bool,
        lang: Lang,
    ) -> Result<String, String> {
        if self.read_only {
            let sentence = self.refuse_read_only(lang);
            return Err(sentence);
        }
        let Some(catalogue) = self.catalogue.clone() else {
            return Err(Message::CatalogueEmpty.text(lang).to_owned());
        };
        if self.selected.is_empty() {
            let sentence = Message::CataloguePickItem.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut by_package: BTreeMap<u32, Vec<NomenclatureItem>> = BTreeMap::new();
        let count = self.selected.len();
        for id in &self.selected {
            let Some(item) = catalogue.item(*id) else { continue };
            let Some(kind) = catalogue.kinds().get(item.kind()) else { continue };
            let mut written = item.clone();
            for (code, value) in changes {
                if !kind.accepts().contains(code) {
                    let sentence = format!("record `{id}` does not accept `{code}`");
                    self.status = Some(sentence.clone());
                    return Err(sentence);
                }
                written = written.with_prop(*code, value.clone());
            }
            if archive {
                written = written.archived();
            }
            by_package.entry(id.package()).or_default().push(written);
        }
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        for (package, items) in &by_package {
            let Some(info) = self.packages.iter().find(|info| info.id == *package).cloned() else {
                let sentence = format!("no connected package carries the id prefix {package}");
                self.status = Some(sentence.clone());
                return Err(sentence);
            };
            if info.read_only {
                let sentence = Message::CataloguePackageReadOnly.with(lang, [info.folder.clone()]);
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
            if let Err(error) = writer.save_items(&info.folder, items) {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        }
        writer.close();
        self.reload_now();
        self.selected.clear();
        self.bulk_dirty.clear();
        self.bulk_confirm = None;
        self.sync_bulk_drafts();
        let sentence = Message::CatalogueBulkSaved.with(lang, [count]);
        self.status = Some(sentence.clone());
        Ok(sentence)
    }

    /// The connected packages with their facts and safe actions, and the package folders that can
    /// be connected. Disconnect asks inline first and leaves the folder on disk; there is no delete.
    fn packages(&mut self, ui: &mut Ui, lang: Lang) {
        let packages = self.packages.clone();
        let connected: Vec<String> = packages.iter().map(|package| package.folder.clone()).collect();
        let available: Vec<catalog::AvailablePackage> =
            self.available.iter().filter(|entry| !connected.contains(&entry.folder)).cloned().collect();
        let writable = !self.read_only;
        let reason = Message::CatalogueStarterReadOnly.text(lang).to_owned();
        let mut open_folder: Option<PathBuf> = None;
        let mut connect: Option<String> = None;
        let mut disconnect: Option<String> = None;
        let mut ask_disconnect: Option<String> = None;
        if self.read_only {
            ui.small(Message::CatalogueStarterReadOnly.text(lang));
            ui.separator();
        }
        if packages.is_empty() && !self.read_only {
            ui.small(Message::CatalogueEmpty.text(lang));
        } else if !packages.is_empty() {
            ui.strong(Message::CataloguePackageConnectedSection.text(lang));
            for package in &packages {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.strong(package.label.as_str());
                    ui.monospace(format!("{} {}", Message::CataloguePackage.text(lang), package.id));
                    let folder = format!("packages/{}", package.folder);
                    ui.add(egui::Label::new(egui::RichText::new(&folder).small()).truncate())
                        .on_hover_text(self.root.join("packages").join(&package.folder).display().to_string());
                    if package.read_only {
                        ui.small(format!("({})", Message::CatalogueReadOnly.text(lang)));
                    }
                });
                let version = Message::CataloguePackageVersion.with(lang, [&package.package_version.to_string()]);
                let rules = Message::CataloguePackageRulesCount.with(lang, [&package.rules.len().to_string()]);
                let records = Message::CataloguePackageRecords.with(lang, [&package.records.to_string()]);
                let updated = Message::CataloguePackageUpdated.text(lang);
                ui.small(format!("{version} · {rules} · {records} · {updated}"));
                ui.horizontal(|ui| {
                    if ui.button(Message::CataloguePackageOpenFolder.text(lang)).clicked() {
                        open_folder = Some(self.root.join("packages").join(&package.folder));
                    }
                    if action_button(ui, writable, Message::CataloguePackageDisconnect.text(lang), &reason) {
                        ask_disconnect = Some(package.folder.clone());
                    }
                });
                if self.package_disconnect.as_deref() == Some(package.folder.as_str()) {
                    ui.horizontal_wrapped(|ui| {
                        ui.small(Message::CatalogueConfirmDisconnect.with(lang, [&package.folder]));
                        if ui.button(Message::CatalogueConfirm.text(lang)).clicked() {
                            disconnect = Some(package.folder.clone());
                        }
                        if ui.button(Message::Cancel.text(lang)).clicked() {
                            ask_disconnect = None;
                            self.package_disconnect = None;
                        }
                    });
                }
            }
        }
        ui.separator();
        ui.strong(Message::CataloguePackageAvailable.text(lang));
        if available.is_empty() {
            ui.small(Message::CataloguePackageNoAvailable.text(lang));
        } else {
            for entry in &available {
                ui.horizontal(|ui| {
                    ui.strong(entry.manifest.name.as_str());
                    ui.monospace(format!("{} {}", Message::CataloguePackage.text(lang), entry.manifest.id));
                    let folder = format!("packages/{}", entry.folder);
                    ui.add(egui::Label::new(egui::RichText::new(&folder).small()).truncate())
                        .on_hover_text(self.root.join("packages").join(&entry.folder).display().to_string());
                });
                let version =
                    Message::CataloguePackageVersion.with(lang, [&entry.manifest.package_version.to_string()]);
                let rules = Message::CataloguePackageRulesCount.with(lang, [&entry.manifest.rules.len().to_string()]);
                let updated = Message::CataloguePackageUpdated.text(lang);
                ui.small(format!("{version} · {rules} · {updated}"));
                ui.horizontal(|ui| {
                    if ui.button(Message::CataloguePackageConnect.text(lang)).clicked() {
                        connect = Some(entry.folder.clone());
                    }
                });
            }
        }
        if let Some(folder) = open_folder {
            self.open_folder_requested = Some(folder);
        }
        if let Some(folder) = ask_disconnect {
            self.package_disconnect = Some(folder.clone());
            if disconnect.is_none() {
                // The press asks first: the confirmation row is drawn on the next frame.
            }
        }
        if let Some(folder) = disconnect {
            self.package_disconnect = None;
            let _ = self.disconnect_package(&folder, lang);
        }
        if let Some(folder) = connect {
            let _ = self.connect_package(&folder, lang);
        }
    }

    /// Opens the registry row named by `row` in the editor, pre-filled from its package's wire.
    fn open_registry_row(&mut self, row: RegistryRow) {
        let Some(package) = self.packages.iter().find(|package| has_registry_row(&package.registry, &row)).cloned()
        else {
            return;
        };
        let Some(catalogue) = self.catalogue.as_deref().cloned() else {
            return;
        };
        let fields = registry_fields(&package.registry, &row, &catalogue);
        self.registry_edit = Some(RegistryEdit { package: package.folder, row: Some(row), fields });
        self.registry_errors.clear();
        self.registry_scroll_error = false;
        self.rule = None;
        self.status = None;
    }

    /// Opens a blank editor for a new registry row in the package the toolbar names.
    fn new_registry_row(&mut self, fields: RegistryFields) {
        let Some(package) = self.writable_new_package().cloned() else {
            return;
        };
        let next = |codes: Vec<u16>| codes.into_iter().max().unwrap_or(0).saturating_add(1);
        let filled = match fields {
            RegistryFields::Kind { .. } => {
                let codes = package.registry.kinds.iter().map(|row| row.code).collect();
                RegistryFields::kind(next(codes))
            }
            RegistryFields::Set { .. } => {
                let codes = package.registry.sets.iter().map(|row| row.code).collect();
                RegistryFields::set(next(codes))
            }
            RegistryFields::Property { .. } => {
                let codes = package.registry.properties.iter().map(|row| row.code).collect();
                RegistryFields::property(next(codes))
            }
            RegistryFields::Unit { .. } => {
                let codes = package.registry.units.iter().map(|row| row.code).collect();
                RegistryFields::unit(next(codes))
            }
            RegistryFields::Folder { .. } => {
                let codes = package.registry.folders.iter().map(|row| row.code).collect();
                RegistryFields::folder(next(codes))
            }
        };
        self.registry_edit = Some(RegistryEdit { package: package.folder, row: None, fields: filled });
        self.registry_errors.clear();
        self.registry_scroll_error = false;
        self.rule = None;
        self.status = None;
    }

    /// The right column of the Registries tab: the registry row when one is open, the rule otherwise.
    fn registry_panel(&mut self, ui: &mut Ui, lang: Lang) {
        if self.registry_edit.is_some() {
            self.registry_editor(ui, lang);
        } else {
            self.rule_editor(ui, lang);
        }
    }

    /// The registry row editor: its fields and the one save that writes its package's registry.
    fn registry_editor(&mut self, ui: &mut Ui, lang: Lang) {
        let Some(mut edit) = self.registry_edit.take() else {
            return;
        };
        let Some(catalogue) = self.catalogue.clone() else {
            self.registry_edit = Some(edit);
            ui.small(Message::CatalogueEmpty.text(lang));
            return;
        };
        let catalogue = catalogue.as_ref();
        let errors = std::mem::take(&mut self.registry_errors);
        let mut scroll = self.registry_scroll_error;
        self.registry_scroll_error = false;
        let writable = self.package_read_only_reason(&edit.package, lang);
        let reason = writable.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            ui.small(format!("{}: {}", Message::CataloguePackage.text(lang), edit.package));
            if writable.is_some() {
                ui.small(format!("({})", Message::CatalogueReadOnly.text(lang)));
            }
        });
        ui.add_enabled_ui(writable.is_none(), |ui| match &mut edit.fields {
            RegistryFields::Kind { code, slug, label, accepts, required, sets, traits } => {
                registry_identity_fields(ui, lang, slug, label, &errors, &mut scroll);
                ui.add_space(6.0);
                ui.strong(Message::CatalogueProperties.text(lang));
                let mut remove_field = None;
                for property in accepts.iter() {
                    let Some(row) = catalogue.properties().get(*property) else {
                        ui.horizontal(|ui| {
                            ui.label(Message::CatalogueUnknownField.with(lang, [property.get()]));
                            if ui.small_button("×").on_hover_text(Message::CatalogueRemove.text(lang)).clicked() {
                                remove_field = Some(*property);
                            }
                        });
                        continue;
                    };
                    let name = property_label(row.slug().as_str(), row.label(), lang);
                    let hint = type_name(row.ty(), lang, number_unit(catalogue, row.ty()));
                    let mut is_required = required.contains(property);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut is_required, Message::CatalogueRequired.text(lang)).changed() {
                            if is_required {
                                required.insert(*property);
                            } else {
                                required.remove(property);
                            }
                        }
                        ui.label(name.as_str());
                        ui.small(hint.as_str());
                        if ui.small_button("×").on_hover_text(Message::CatalogueRemove.text(lang)).clicked() {
                            remove_field = Some(*property);
                        }
                    });
                }
                if let Some(property) = remove_field {
                    accepts.retain(|code| *code != property);
                    required.remove(&property);
                }
                let candidates: Vec<(PropertyCode, String)> = catalogue
                    .properties()
                    .iter()
                    .filter(|row| !accepts.contains(&row.code()))
                    .map(|row| (row.code(), property_label(row.slug().as_str(), row.label(), lang)))
                    .collect();
                if candidates.is_empty() {
                    ui.small(Message::CatalogueAllFieldsAdded.text(lang));
                } else {
                    let mut chosen = None;
                    egui::ComboBox::from_id_salt("catalogue-registry-kind-add-field")
                        .selected_text(Message::CatalogueAddFieldOption.text(lang))
                        .show_ui(ui, |ui| {
                            for (code, name) in &candidates {
                                if ui.selectable_label(false, name.as_str()).clicked() {
                                    chosen = Some(*code);
                                }
                            }
                        });
                    if let Some(code) = chosen {
                        accepts.push(code);
                    }
                }
                card_error(ui, errors.get(&RegistryErrorField::Fields), &mut scroll, None);
                ui.add_space(6.0);
                ui.strong(Message::CatalogueSets.text(lang));
                let mut remove_set = None;
                ui.horizontal_wrapped(|ui| {
                    for slug in sets.iter() {
                        let name = catalogue
                            .sets()
                            .by_slug(slug.as_str())
                            .map_or_else(|| slug.clone(), |set| set.label().to_owned());
                        if ui
                            .small_button(format!("{name}  ×"))
                            .on_hover_text(Message::CatalogueRemove.text(lang))
                            .clicked()
                        {
                            remove_set = Some(slug.clone());
                        }
                    }
                });
                if let Some(slug) = remove_set {
                    sets.retain(|entry| entry != &slug);
                }
                let group_candidates: Vec<(String, String)> = catalogue
                    .sets()
                    .iter()
                    .filter(|set| !sets.iter().any(|slug| slug == set.slug().as_str()))
                    .map(|set| {
                        let fields = Message::counted(
                            set.entries().len(),
                            Message::CatalogueFieldOne,
                            Message::CatalogueFieldFew,
                            Message::CatalogueFieldMany,
                        );
                        (set.slug().as_str().to_owned(), format!("{} · {}", set.label(), fields.text(lang)))
                    })
                    .collect();
                if group_candidates.is_empty() {
                    ui.small(Message::CatalogueAllGroupsAdded.text(lang));
                } else {
                    let mut chosen = None;
                    egui::ComboBox::from_id_salt("catalogue-registry-kind-add-set")
                        .selected_text(Message::CatalogueAddGroupOption.text(lang))
                        .show_ui(ui, |ui| {
                            for (slug, name) in &group_candidates {
                                if ui.selectable_label(false, name.as_str()).clicked() {
                                    chosen = Some(slug.clone());
                                }
                            }
                        });
                    if let Some(slug) = chosen {
                        sets.push(slug);
                    }
                }
                ui.small(Message::CatalogueFieldGroupHint.text(lang));
                card_error(ui, errors.get(&RegistryErrorField::Groups), &mut scroll, None);
                let mut from_groups = Vec::new();
                for slug in sets.iter() {
                    let Some(set) = catalogue.sets().by_slug(slug.as_str()) else { continue };
                    for entry in set.entries() {
                        if let Some(row) = catalogue.properties().get(entry.property()) {
                            let name = property_label(row.slug().as_str(), row.label(), lang);
                            if !from_groups.contains(&name) {
                                from_groups.push(name);
                            }
                        }
                    }
                }
                if !from_groups.is_empty() {
                    ui.small(Message::CatalogueFromGroups.with(lang, [from_groups.join(", ")]));
                }
                ui.add_space(6.0);
                ui.strong(Message::CatalogueTraits.text(lang));
                ui.horizontal_wrapped(|ui| {
                    for trait_name in catalog::Trait::ALL {
                        let selected = traits.contains(&trait_name);
                        let label = trait_label(trait_name, lang);
                        if ui.selectable_label(selected, label.as_str()).on_hover_text(label.as_str()).clicked() {
                            if selected {
                                traits.remove(&trait_name);
                            } else {
                                if is_price_trait(trait_name) {
                                    for price in PRICE_TRAITS {
                                        traits.remove(&price);
                                    }
                                }
                                traits.insert(trait_name);
                            }
                        }
                    }
                });
                card_error(ui, errors.get(&RegistryErrorField::Traits), &mut scroll, None);
                registry_number_summary(ui, lang, *code);
            }
            RegistryFields::Set { code, slug, label, entries } => {
                registry_identity_fields(ui, lang, slug, label, &errors, &mut scroll);
                ui.add_space(6.0);
                ui.strong(Message::CatalogueEntries.text(lang));
                let mut remove = None;
                for (index, entry) in entries.iter_mut().enumerate() {
                    let Some(property) = catalogue.properties().get(entry.property) else {
                        ui.horizontal(|ui| {
                            ui.label(Message::CatalogueUnknownField.with(lang, [entry.property.get()]));
                            if ui.small_button("×").on_hover_text(Message::CatalogueRemove.text(lang)).clicked() {
                                remove = Some(index);
                            }
                        });
                        continue;
                    };
                    let name = property_label(property.slug().as_str(), property.label(), lang);
                    let hint = type_name(property.ty(), lang, number_unit(catalogue, property.ty()));
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut entry.required, Message::CatalogueRequired.text(lang));
                        ui.label(name.as_str());
                        ui.small(hint.as_str());
                        if ui.small_button("×").on_hover_text(Message::CatalogueRemove.text(lang)).clicked() {
                            remove = Some(index);
                        }
                    });
                    set_default_editor(ui, lang, property.ty(), &mut entry.default);
                    card_error(ui, errors.get(&RegistryErrorField::Default(entry.property)), &mut scroll, None);
                }
                if let Some(index) = remove {
                    entries.remove(index);
                }
                let candidates: Vec<(PropertyCode, String)> = catalogue
                    .properties()
                    .iter()
                    .filter(|row| !entries.iter().any(|entry| entry.property == row.code()))
                    .map(|row| (row.code(), property_label(row.slug().as_str(), row.label(), lang)))
                    .collect();
                if candidates.is_empty() {
                    ui.small(Message::CatalogueAllFieldsAdded.text(lang));
                } else {
                    let mut chosen = None;
                    egui::ComboBox::from_id_salt("catalogue-registry-set-add-field")
                        .selected_text(Message::CatalogueAddFieldOption.text(lang))
                        .show_ui(ui, |ui| {
                            for (code, name) in &candidates {
                                if ui.selectable_label(false, name.as_str()).clicked() {
                                    chosen = Some(*code);
                                }
                            }
                        });
                    if let Some(property) = chosen {
                        entries.push(SetEntryDraft { property, required: false, default: DefaultDraft::None });
                    }
                }
                card_error(ui, errors.get(&RegistryErrorField::Entries), &mut scroll, None);
                registry_number_summary(ui, lang, *code);
            }
            RegistryFields::Property { code, slug, label, ty, list } => {
                registry_identity_fields(ui, lang, slug, label, &errors, &mut scroll);
                ui.add_space(6.0);
                let current = FieldTypeChoice::of(ty);
                let mut chosen = current;
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [REGISTRY_LABEL_WIDTH, 20.0],
                        egui::Label::new(egui::RichText::new(Message::CatalogueType.text(lang)).small()).truncate(),
                    )
                    .on_hover_text(Message::CatalogueType.text(lang));
                    egui::ComboBox::from_id_salt("catalogue-registry-property-type")
                        .selected_text(current.label().text(lang))
                        .show_ui(ui, |ui| {
                            for option in FieldTypeChoice::ALL {
                                ui.selectable_value(&mut chosen, option, option.label().text(lang));
                            }
                        });
                });
                if chosen != current {
                    *ty = chosen.draft();
                }
                field_type_editor(ui, lang, catalogue, ty, errors.get(&RegistryErrorField::FieldType), &mut scroll);
                ui.add_space(4.0);
                ui.checkbox(list, Message::CatalogueListOfValues.text(lang));
                registry_number_summary(ui, lang, *code);
            }
            RegistryFields::Unit { code, slug, label, quantity, scale, decimals } => {
                registry_identity_fields(ui, lang, slug, label, &errors, &mut scroll);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [REGISTRY_LABEL_WIDTH, 20.0],
                        egui::Label::new(egui::RichText::new(Message::CatalogueQuantity.text(lang)).small()).truncate(),
                    )
                    .on_hover_text(Message::CatalogueQuantity.text(lang));
                    let mut chosen = *quantity;
                    egui::ComboBox::from_id_salt("catalogue-registry-unit-quantity")
                        .selected_text(quantity_label(*quantity, lang))
                        .show_ui(ui, |ui| {
                            for option in catalog::Quantity::ALL {
                                ui.selectable_value(&mut chosen, option, quantity_label(option, lang));
                            }
                        });
                    *quantity = chosen;
                });
                registry_scrub_field(
                    ui,
                    lang,
                    Message::CatalogueScale,
                    scale,
                    0,
                    "",
                    80.0,
                    errors.get(&RegistryErrorField::Scale),
                    &mut scroll,
                );
                registry_scrub_field(
                    ui,
                    lang,
                    Message::CatalogueDecimals,
                    decimals,
                    0,
                    "",
                    50.0,
                    errors.get(&RegistryErrorField::Decimals),
                    &mut scroll,
                );
                registry_number_summary(ui, lang, *code);
            }
            RegistryFields::Folder { code, slug, label, parent } => {
                registry_identity_fields(ui, lang, slug, label, &errors, &mut scroll);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [REGISTRY_LABEL_WIDTH, 20.0],
                        egui::Label::new(egui::RichText::new(Message::CatalogueParent.text(lang)).small()).truncate(),
                    )
                    .on_hover_text(Message::CatalogueParent.text(lang));
                    let selected = parent
                        .and_then(|code| catalogue.folders().get(code))
                        .map_or_else(|| Message::CatalogueTopLevel.text(lang).to_owned(), |row| row.label().to_owned());
                    let mut chosen = *parent;
                    egui::ComboBox::from_id_salt("catalogue-registry-folder-parent").selected_text(selected).show_ui(
                        ui,
                        |ui| {
                            ui.selectable_value(&mut chosen, None, Message::CatalogueTopLevel.text(lang));
                            for (code, name) in folder_parent_choices(catalogue, *code) {
                                ui.selectable_value(&mut chosen, Some(code), name);
                            }
                        },
                    );
                    *parent = chosen;
                });
                card_error(ui, errors.get(&RegistryErrorField::Parent), &mut scroll, None);
                registry_number_summary(ui, lang, *code);
            }
        });
        ui.separator();
        let mut save = false;
        ui.horizontal(|ui| {
            if action_button(ui, writable.is_none(), Message::CatalogueSaveRegistry.text(lang), &reason) {
                save = true;
            }
        });
        if let Some(reason) = writable.as_ref() {
            ui.small(reason.as_str());
        }
        self.registry_edit = Some(edit);
        self.registry_errors = errors;
        self.registry_scroll_error = scroll;
        if save {
            let _ = self.save_registry_edit(lang);
        }
    }

    /// Whether any connected package is marked read-only in the directory's list.
    #[cfg(test)]
    fn read_only_packages(&self) -> bool {
        self.packages.iter().any(|package| package.read_only)
    }

    /// Saves a whole registry wire into `package`, used by tests that set up rows through the writer.
    #[cfg(test)]
    fn save_registry_from_wire(&mut self, package: &str, registry: &RegistryWire, lang: Lang) -> Result<(), String> {
        let mut writer = FolderWriter::open(&self.root).map_err(|error| error.to_string())?;
        writer.save_registry(package, registry).map_err(|error| error.to_string())?;
        writer.close();
        self.reload_now();
        if self.read_only {
            return Err(self.refuse_read_only(lang));
        }
        Ok(())
    }

    /// Writes the open registry row into its package, and reads the directory again.
    pub fn save_registry_edit(&mut self, lang: Lang) -> Result<(), String> {
        if self.read_only {
            let sentence = Message::CatalogueStarterReadOnly.text(lang).to_owned();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let Some(edit) = self.registry_edit.clone() else {
            return Err(Message::CataloguePickRow.text(lang).to_owned());
        };
        let Some(catalogue) = self.catalogue.clone() else {
            return Err(Message::CatalogueEmpty.text(lang).to_owned());
        };
        let Some(package) = self.packages.iter().find(|package| package.folder == edit.package).cloned() else {
            return Err(format!("no package `{}`", edit.package));
        };
        if package.read_only {
            let sentence = Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]);
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut registry = package.registry.clone();
        let problems = validate_registry_edit(&registry, &edit, &catalogue, lang);
        if let Some((_, first)) = problems.first() {
            let sentence = first.clone();
            self.registry_errors = problems.into_iter().collect();
            self.registry_scroll_error = true;
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        if let Err(sentence) = apply_registry_edit(&mut registry, &edit, &catalogue, lang) {
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        let mut writer = match FolderWriter::open(&self.root) {
            Ok(writer) => writer,
            Err(error) => {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        };
        if let Err(refusal) = writer.save_registry(&package.folder, &registry) {
            let sentence = refusal.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload_now();
        self.registry_edit = None;
        self.registry_errors.clear();
        self.registry_scroll_error = false;
        let sentence = Message::CatalogueRegistrySaved.text(lang).to_owned();
        self.status = Some(sentence);
        Ok(())
    }

    /// The registries tab: the directory on the left, the rule it opens on the right.
    ///
    /// One surface, no switch: the kinds, sets, properties, units, folders and rule tables of the
    /// package are one list, and the only thing to edit in it is a rule (`docs/domain/nomenclature.md`
    /// §12.1, ADR 0257).
    fn registries(&mut self, ui: &mut Ui, lang: Lang, body: f32) {
        let Some(catalogue) = self.catalogue.clone() else {
            ui.small(self.refusal.clone().unwrap_or_else(|| Message::CatalogueEmpty.text(lang).to_owned()));
            return;
        };
        let free = ui.available_width();
        let directory = (free * 0.42).clamp(220.0, 320.0);
        let editor = (free - directory - 16.0).max(220.0);
        let row_rect = egui::Rect::from_min_size(ui.cursor().min, vec2(free, body));
        let mut row = ui.new_child(egui::UiBuilder::new().max_rect(row_rect).layout(Layout::left_to_right(Align::Min)));
        row.set_clip_rect(row_rect.intersect(ui.clip_rect()));
        row.allocate_ui_with_layout(vec2(directory, body), Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("catalogue-directory")
                .max_height(body)
                .show(ui, |ui| self.directory(ui, lang, catalogue.as_ref()));
        });
        row.separator();
        row.allocate_ui_with_layout(vec2(editor, body), Layout::top_down(Align::Min), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("catalogue-rule")
                .max_height(body)
                .show(ui, |ui| self.registry_panel(ui, lang));
        });
        ui.allocate_rect(row_rect, egui::Sense::hover());
    }

    /// The directory: every row the connected packages declare, searchable by name or slug.
    fn directory(&mut self, ui: &mut Ui, lang: Lang, catalogue: &Catalogue) {
        let writable_reason =
            if self.writable_new_package().is_some() { String::new() } else { self.no_writable_reason(lang) };
        let writable = self.writable_new_package().is_some();
        let response = ui.add(
            TextEdit::singleline(&mut self.registry_filter)
                .id(egui::Id::unique("catalogue-registry-search"))
                .hint_text(Message::CatalogueRegistrySearch.text(lang))
                .desired_width(f32::INFINITY),
        );
        if self.focus_search {
            response.request_focus();
            self.focus_search = false;
        }
        let needle = self.registry_filter.trim().to_lowercase();
        let hit =
            |fields: &[&str]| needle.is_empty() || fields.iter().any(|field| field.to_lowercase().contains(&needle));
        let kinds: Vec<_> = catalogue
            .kinds()
            .iter()
            .filter(|kind| {
                let name = kind_label(kind.slug().as_str(), kind.label(), lang);
                hit(&[kind.label(), name.as_str(), kind.slug().as_str()])
            })
            .collect();
        let sets: Vec<_> = catalogue.sets().iter().filter(|set| hit(&[set.label(), set.slug().as_str()])).collect();
        let properties: Vec<_> = catalogue
            .properties()
            .iter()
            .filter(|row| {
                let name = property_label(row.slug().as_str(), row.label(), lang);
                hit(&[row.label(), name.as_str(), row.slug().as_str()])
            })
            .collect();
        let units: Vec<_> =
            catalogue.units().iter().filter(|unit| hit(&[unit.label(), unit.slug().as_str()])).collect();
        let folders: Vec<_> =
            catalogue.folders().iter().filter(|folder| hit(&[folder.label(), folder.slug().as_str()])).collect();
        let rules: Vec<_> =
            catalogue.rules().iter().filter(|table| hit(&[table.label(), table.id().as_str()])).collect();
        let total = catalogue.kinds().len()
            + catalogue.sets().len()
            + catalogue.properties().len()
            + catalogue.units().len()
            + catalogue.folders().len()
            + catalogue.rules().len();
        let matched = kinds.len() + sets.len() + properties.len() + units.len() + folders.len() + rules.len();
        if total > 0 {
            let matched_text = matched.to_string();
            let total_text = total.to_string();
            ui.small(Message::CatalogueRegistryMatched.with(lang, [matched_text.as_str(), total_text.as_str()]));
        }
        if !needle.is_empty() && matched == 0 {
            ui.small(Message::CatalogueRegistryNothingMatched.text(lang));
            return;
        }
        if self.read_only {
            ui.small(Message::CatalogueStarterReadOnly.text(lang));
            ui.separator();
        } else if !writable {
            ui.small(&writable_reason);
            ui.separator();
        }
        let searching = !needle.is_empty();
        let show_kinds = !kinds.is_empty() || needle.is_empty();
        let show_fields = !properties.is_empty() || needle.is_empty();
        if show_kinds || show_fields {
            ui.add_space(6.0);
            ui.strong(Message::CatalogueRegistryMain.text(lang));
        }
        if show_kinds {
            registry_section(ui, Message::CatalogueKinds, lang, kinds.len());
            if catalogue.kinds().is_empty() {
                ui.small(Message::CatalogueNoRegistry.text(lang));
            }
            for kind in &kinds {
                let name = kind_label(kind.slug().as_str(), kind.label(), lang);
                let open = self
                    .registry_edit
                    .as_ref()
                    .is_some_and(|edit| edit.row == Some(RegistryRow::Kind(kind.code().get())));
                let label = egui::Label::new(if open {
                    egui::RichText::new(&name).strong()
                } else {
                    egui::RichText::new(&name)
                })
                .truncate()
                .sense(egui::Sense::click_and_drag());
                if ui.add(label).on_hover_text(kind.slug().as_str()).clicked() {
                    self.open_registry_row(RegistryRow::Kind(kind.code().get()));
                }
                let fields = Message::counted(
                    kind.accepts().len(),
                    Message::CatalogueFieldOne,
                    Message::CatalogueFieldFew,
                    Message::CatalogueFieldMany,
                );
                let groups = Message::counted(
                    kind.sets().len(),
                    Message::CatalogueGroupOne,
                    Message::CatalogueGroupFew,
                    Message::CatalogueGroupMany,
                );
                ui.small(format!("{} · {}", fields.text(lang), groups.text(lang)));
            }
            if action_button(ui, writable, Message::CatalogueNewKind.text(lang), &writable_reason) {
                self.new_registry_row(RegistryFields::kind(0));
            }
        }
        if show_fields {
            registry_section(ui, Message::CatalogueProperties, lang, properties.len());
            for row in &properties {
                let name = property_label(row.slug().as_str(), row.label(), lang);
                let open = self
                    .registry_edit
                    .as_ref()
                    .is_some_and(|edit| edit.row == Some(RegistryRow::Property(row.code().get())));
                let label = egui::Label::new(if open {
                    egui::RichText::new(&name).strong()
                } else {
                    egui::RichText::new(&name)
                })
                .truncate()
                .sense(egui::Sense::click_and_drag());
                if ui.add(label).on_hover_text(row.slug().as_str()).clicked() {
                    self.open_registry_row(RegistryRow::Property(row.code().get()));
                }
                ui.small(type_name(row.ty(), lang, number_unit(catalogue, row.ty())));
            }
            if action_button(ui, writable, Message::CatalogueNewProperty.text(lang), &writable_reason) {
                self.new_registry_row(RegistryFields::property(0));
            }
        }

        let open_row_technical = matches!(
            self.registry_edit.as_ref().and_then(|edit| edit.row.as_ref()),
            Some(RegistryRow::Set(_) | RegistryRow::Unit(_) | RegistryRow::Folder(_))
        );
        let technical_forced =
            open_row_technical || (searching && !(sets.is_empty() && units.is_empty() && folders.is_empty()));
        let technical_open = self.registry_technical_open || technical_forced;
        if technical_open || needle.is_empty() {
            let header = egui::CollapsingHeader::new(Message::CatalogueRegistryTechnical.text(lang))
                .id_salt("catalogue-registry-technical-group")
                .default_open(false)
                .open(Some(technical_open))
                .show(ui, |ui| {
                    if !sets.is_empty() || needle.is_empty() {
                        registry_section(ui, Message::CatalogueSets, lang, sets.len());
                        for set in &sets {
                            let open = self
                                .registry_edit
                                .as_ref()
                                .is_some_and(|edit| edit.row == Some(RegistryRow::Set(set.code().get())));
                            let text = set.label();
                            let label = egui::Label::new(if open {
                                egui::RichText::new(text).strong()
                            } else {
                                egui::RichText::new(text)
                            })
                            .truncate()
                            .sense(egui::Sense::click_and_drag());
                            if ui.add(label).on_hover_text(set.slug().as_str()).clicked() {
                                self.open_registry_row(RegistryRow::Set(set.code().get()));
                            }
                            let fields = Message::counted(
                                set.entries().len(),
                                Message::CatalogueFieldOne,
                                Message::CatalogueFieldFew,
                                Message::CatalogueFieldMany,
                            );
                            ui.small(fields.text(lang));
                        }
                        if action_button(ui, writable, Message::CatalogueNewSet.text(lang), &writable_reason) {
                            self.new_registry_row(RegistryFields::set(0));
                        }
                    }
                    if !units.is_empty() || needle.is_empty() {
                        registry_section(ui, Message::CatalogueUnits, lang, units.len());
                        for unit in &units {
                            let open = self
                                .registry_edit
                                .as_ref()
                                .is_some_and(|edit| edit.row == Some(RegistryRow::Unit(unit.code().get())));
                            let text = unit.label();
                            let label = egui::Label::new(if open {
                                egui::RichText::new(text).strong()
                            } else {
                                egui::RichText::new(text)
                            })
                            .truncate()
                            .sense(egui::Sense::click_and_drag());
                            if ui.add(label).on_hover_text(unit.slug().as_str()).clicked() {
                                self.open_registry_row(RegistryRow::Unit(unit.code().get()));
                            }
                            ui.small(format!("×{}", unit.scale()));
                        }
                        if action_button(ui, writable, Message::CatalogueNewUnit.text(lang), &writable_reason) {
                            self.new_registry_row(RegistryFields::unit(0));
                        }
                    }
                    if !folders.is_empty() || needle.is_empty() {
                        registry_section(ui, Message::CatalogueFolders, lang, folders.len());
                        for folder in &folders {
                            let open = self
                                .registry_edit
                                .as_ref()
                                .is_some_and(|edit| edit.row == Some(RegistryRow::Folder(folder.code().get())));
                            let text = folder.label();
                            let label = egui::Label::new(if open {
                                egui::RichText::new(text).strong()
                            } else {
                                egui::RichText::new(text)
                            })
                            .truncate()
                            .sense(egui::Sense::click_and_drag());
                            if ui.add(label).on_hover_text(folder.slug().as_str()).clicked() {
                                self.open_registry_row(RegistryRow::Folder(folder.code().get()));
                            }
                        }
                        if action_button(ui, writable, Message::CatalogueNewFolder.text(lang), &writable_reason) {
                            self.new_registry_row(RegistryFields::folder(0));
                        }
                    }
                });
            if header.header_response.clicked() && !technical_forced {
                self.registry_technical_open = !self.registry_technical_open;
            }
        }

        let open_row_standards = self.rule.is_some();
        let standards_forced = open_row_standards || (searching && !rules.is_empty());
        let standards_open = self.registry_standards_open || standards_forced;
        if standards_open || needle.is_empty() || !rules.is_empty() {
            let header = egui::CollapsingHeader::new(Message::CatalogueRegistryStandards.text(lang))
                .id_salt("catalogue-registry-standards-group")
                .default_open(false)
                .open(Some(standards_open))
                .show(ui, |ui| {
                    if !rules.is_empty() || needle.is_empty() {
                        registry_section(ui, Message::CatalogueRules, lang, rules.len());
                        for table in &rules {
                            let open = self.rule.as_ref().is_some_and(|draft| draft.id == table.id().as_str());
                            let text = table.label();
                            let label = egui::Label::new(if open {
                                egui::RichText::new(text).strong()
                            } else {
                                egui::RichText::new(text)
                            })
                            .truncate()
                            .sense(egui::Sense::click_and_drag());
                            if ui.add(label).on_hover_text(table.id().as_str()).clicked() {
                                self.select_rule(table.id().as_str(), lang);
                            }
                            ui.small(format!(
                                "{} · {} → {}",
                                family_name(table.family(), lang),
                                table.axes().iter().map(|axis| axis.key().to_string()).collect::<Vec<_>>().join(" × "),
                                table
                                    .fields()
                                    .iter()
                                    .map(|field| field.key().to_string())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ));
                        }
                        if action_button(ui, writable, Message::CatalogueNewRule.text(lang), &writable_reason) {
                            self.new_rule(lang);
                        }
                    }
                });
            if header.header_response.clicked() && !standards_forced {
                self.registry_standards_open = !self.registry_standards_open;
            }
        }
    }

    /// The rule editor: its head, its axes, its result fields and one answer per combination.
    fn rule_editor(&mut self, ui: &mut Ui, lang: Lang) {
        let Some(mut draft) = self.rule.take() else {
            ui.small(Message::CataloguePickRule.text(lang));
            return;
        };
        let reason = self.package_read_only_reason(&draft.package, lang);
        let writable = reason.is_none();
        ui.horizontal(|ui| {
            ui.small(format!("{}: {}", Message::CataloguePackage.text(lang), draft.package));
            if !writable {
                ui.small(format!("({})", Message::CatalogueReadOnly.text(lang)));
            }
        });
        ui.add_enabled_ui(writable, |ui| {
            draft.head(ui, lang);
            ui.separator();
            draft.axes_ui(ui, lang);
            ui.separator();
            draft.fields_ui(ui, lang);
            ui.separator();
            draft.answers_ui(ui, lang);
        });
        ui.separator();
        self.rule = Some(draft);
        let mut save = false;
        let reason_text = reason.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            if action_button(ui, writable, Message::CatalogueSaveRule.text(lang), &reason_text) {
                save = true;
            }
        });
        if let Some(reason) = reason {
            ui.small(reason);
        }
        if save {
            // The refusal is the status line: `save_rule` writes its own sentence.
            let _ = self.save_rule(lang);
        }
    }

    /// The card: the open record, its kind's rows, and the one writing action.
    fn card(&mut self, ui: &mut Ui, lang: Lang) {
        let dirty = self.is_dirty();
        let Some(catalogue) = self.catalogue.clone() else {
            ui.small(self.refusal.clone().unwrap_or_else(|| Message::CatalogueEmpty.text(lang).to_owned()));
            return;
        };
        let catalogue = catalogue.as_ref();
        let Some(mut draft) = self.draft.take() else {
            ui.small(Message::CataloguePickItem.text(lang));
            if self.status.is_some() {
                ui.separator();
                ui.small(self.status.clone().unwrap_or_default());
            }
            return;
        };
        if dirty {
            ui.small(Message::CatalogueUnsaved.text(lang));
        }
        let mut errors = std::mem::take(&mut self.field_errors);
        let mut scroll_error = self.scroll_to_error;
        self.scroll_to_error = false;
        let card_reason = self
            .packages
            .iter()
            .find(|package| package.id == draft.id.package() && package.read_only)
            .map(|package| Message::CataloguePackageReadOnly.with(lang, [package.folder.clone()]))
            .or_else(|| self.read_only.then(|| Message::CatalogueStarterReadOnly.text(lang).to_owned()));
        let writable = card_reason.is_none();
        let materials = &self.materials;
        let aging = self.price_aging;
        let packages = &self.packages;
        let root = &self.root;
        let kinds: Vec<(KindCode, String)> = catalogue
            .kinds()
            .iter()
            .map(|kind| (kind.code(), kind_label(kind.slug().as_str(), kind.label(), lang)))
            .collect();
        let mut model_requested = false;
        let mut preferred_choice = self.preferred_source.clone();
        let mut preferred_changed = false;
        let mut overlay_edit = self.overlay_edit.take();
        let mut overlay_remove = self.overlay_remove.take();
        let mut overlay_action: Option<OverlayAction> = None;
        let mut template_choice = self.template_choice;
        let mut template_pending = self.template_pending.take();
        let mut template_save_open = self.template_save_open;
        let mut template_name = std::mem::take(&mut self.template_name);
        let mut template_error = self.template_error.take();
        let mut template_status: Option<String> = None;
        let mut template_save_requested = false;
        let mut model_rect_local = None;
        let card_drop_hover = self.drop_hover;
        ui.add_enabled_ui(writable, |ui| {
            let kind = catalogue.kinds().get(draft.kind);
            card_section(ui, Message::CatalogueSectionMain, lang);

            let name_visual = draft_swatch(ui, catalogue, materials, &draft);
            let mut name_response = None;
            ui.horizontal(|ui| {
                card_label(ui, Message::CatalogueName.text(lang), true);
                draw_swatch(ui, &name_visual);
                let response = ui.add(TextEdit::singleline(&mut draft.name));
                let response = if draft.name.is_empty() { response } else { response.on_hover_text(&draft.name) };
                if response.changed() {
                    errors.remove(&FieldKey::Name);
                    if draft.slug_follows_name {
                        draft.slug = slug_of(&draft.name);
                        errors.remove(&FieldKey::Slug);
                    }
                }
                name_response = Some(response);
            });
            let name_error = errors.get(&FieldKey::Name).cloned();
            card_error(ui, name_error.as_ref(), &mut scroll_error, name_response.as_ref());

            ui.horizontal(|ui| {
                card_label(ui, Message::CatalogueKind.text(lang), true);
                if draft.is_new {
                    let selected = kinds
                        .iter()
                        .find(|(code, _)| *code == draft.kind)
                        .map_or_else(String::new, |(_, label)| label.clone());
                    let mut chosen = draft.kind;
                    egui::ComboBox::from_id_salt("catalogue-kind").selected_text(selected).show_ui(ui, |ui| {
                        for (code, label) in &kinds {
                            ui.selectable_value(&mut chosen, *code, label);
                        }
                    });
                    if chosen != draft.kind {
                        draft.change_kind(chosen, catalogue);
                        errors.retain(|key, _| !matches!(key, FieldKey::Property(_)));
                    }
                } else if let Some(kind) = kind {
                    ui.label(kind_label(kind.slug().as_str(), kind.label(), lang));
                }
            });

            if let Some(kind) = kind {
                let article_code = property_code_for_kind(catalogue, kind, "article");
                if let Some(code) = article_code {
                    let ctx = CardFieldCtx { catalogue, kind, lang, aging, price_unit: None };
                    draw_property_row(ui, &ctx, &mut draft, code, &mut errors, &mut scroll_error);
                }

                ui.horizontal(|ui| {
                    card_label(ui, Message::CatalogueFolders.text(lang), false);
                    let selected = draft.folder.and_then(|code| catalogue.folders().get(code)).map_or_else(
                        || Message::CatalogueUnfiled.text(lang).to_owned(),
                        |folder| folder.label().to_owned(),
                    );
                    egui::ComboBox::from_id_salt("catalogue-item-folder").selected_text(selected).show_ui(ui, |ui| {
                        ui.selectable_value(&mut draft.folder, None, Message::CatalogueUnfiled.text(lang));
                        for folder in catalogue.folders().iter() {
                            ui.selectable_value(&mut draft.folder, Some(folder.code()), folder.label());
                        }
                    });
                });

                // Other required facts that are not dimensions, price or appearance (the fastener rule).
                for slug in ["layout-rule"] {
                    let Some(code) = property_code_for_kind(catalogue, kind, slug) else { continue };
                    let required = kind.required().contains(&code);
                    let present = draft.values.get(&code).is_some_and(|value| !draft_value_blank(value));
                    if required || present {
                        let ctx = CardFieldCtx { catalogue, kind, lang, aging, price_unit: None };
                        draw_property_row(ui, &ctx, &mut draft, code, &mut errors, &mut scroll_error);
                    }
                }

                // Dimensions: sheet size pair and the other accepted dimension slugs.
                let sheet_length = property_code_for_kind(catalogue, kind, catalog::SHEET_LENGTH_SLUG);
                let sheet_width = property_code_for_kind(catalogue, kind, catalog::SHEET_WIDTH_SLUG);
                let sheet_row = sheet_length.is_some() || sheet_width.is_some();
                let mut dimension_codes = Vec::new();
                for slug in [
                    catalog::THICKNESS_SLUG,
                    catalog::LENGTH_SLUG,
                    catalog::WIDTH_SLUG,
                    catalog::DEPTH_SLUG,
                    catalog::DIAMETER_SLUG,
                    catalog::KERF_SLUG,
                    catalog::CUTTING_LENGTH_SLUG,
                    "point-angle",
                    catalog::CUT_MULTIPLE_SLUG,
                    catalog::EXTENSION_SLUG,
                ] {
                    let Some(code) = property_code_for_kind(catalogue, kind, slug) else { continue };
                    let required = kind.required().contains(&code);
                    let present = draft.values.get(&code).is_some_and(|value| !draft_value_blank(value));
                    if required || present {
                        dimension_codes.push(code);
                    }
                }
                if sheet_row || !dimension_codes.is_empty() {
                    card_section(ui, Message::CatalogueSectionDimensions, lang);
                    let ctx = CardFieldCtx { catalogue, kind, lang, aging, price_unit: None };
                    let thickness_code = property_code_for_kind(catalogue, kind, catalog::THICKNESS_SLUG)
                        .filter(|code| dimension_codes.contains(code));
                    if let Some(code) = thickness_code {
                        draw_property_row(ui, &ctx, &mut draft, code, &mut errors, &mut scroll_error);
                    }
                    if sheet_row {
                        draw_sheet_size_row(
                            ui,
                            &ctx,
                            &mut draft,
                            sheet_length,
                            sheet_width,
                            &mut errors,
                            &mut scroll_error,
                        );
                    }
                    for code in dimension_codes {
                        if Some(code) == thickness_code {
                            continue;
                        }
                        draw_property_row(ui, &ctx, &mut draft, code, &mut errors, &mut scroll_error);
                    }
                }

                // Price and purchase: the record's own price, preferred source, and editable
                // supplier quote and on-hand stock lists (O51).
                let price_code = property_code_for_kind(catalogue, kind, "price");
                let group_code = property_code_for_kind(catalogue, kind, "group");
                let systems: Vec<(String, String)> = catalogue
                    .systems()
                    .iter()
                    .map(|system| (system.id().as_str().to_owned(), system.label().to_owned()))
                    .collect();
                let existing_item = catalogue.item(draft.id);
                let has_overlays = existing_item.is_some_and(|item| {
                    catalogue.quotes(item.id()).next().is_some() || catalogue.stocks(item.id()).next().is_some()
                });
                if price_code.is_some() || group_code.is_some() || !systems.is_empty() || has_overlays {
                    card_section(ui, Message::CatalogueSectionPrice, lang);
                    if let Some(code) = price_code {
                        let unit_label = kind.price_unit().map(|unit| price_unit_label(unit, lang));
                        let ctx = CardFieldCtx { catalogue, kind, lang, aging, price_unit: unit_label.as_deref() };
                        draw_property_row(ui, &ctx, &mut draft, code, &mut errors, &mut scroll_error);
                    }
                    if let Some(code) = group_code {
                        let ctx = CardFieldCtx { catalogue, kind, lang, aging, price_unit: None };
                        draw_property_row(ui, &ctx, &mut draft, code, &mut errors, &mut scroll_error);
                    }
                    ui.horizontal(|ui| {
                        card_label(ui, Message::CataloguePreferredSource.text(lang), false);
                        let selected = match &preferred_choice {
                            None => Message::CataloguePreferredNone.text(lang).to_owned(),
                            Some(id) => systems.iter().find(|(system, _)| system == id).map_or_else(
                                || Message::CataloguePreferredMissing.with(lang, [id]),
                                |(_, label)| label.clone(),
                            ),
                        };
                        egui::ComboBox::from_id_salt("catalogue-preferred-source").selected_text(selected).show_ui(
                            ui,
                            |ui| {
                                if ui
                                    .selectable_label(
                                        preferred_choice.is_none(),
                                        Message::CataloguePreferredNone.text(lang),
                                    )
                                    .clicked()
                                    && preferred_choice.is_some()
                                {
                                    preferred_choice = None;
                                    preferred_changed = true;
                                }
                                for (id, label) in &systems {
                                    let active = preferred_choice.as_deref() == Some(id.as_str());
                                    if ui.selectable_label(active, label.as_str()).clicked() && !active {
                                        preferred_choice = Some(id.clone());
                                        preferred_changed = true;
                                    }
                                }
                            },
                        );
                    });
                    wrapped_small(ui, Message::CataloguePreferredHint.text(lang));
                    if let Some(item) = existing_item {
                        let base_reason = if systems.is_empty() {
                            Message::CatalogueNoSupplierSystems.text(lang).to_owned()
                        } else if dirty {
                            Message::CatalogueSaveRecordFirst.text(lang).to_owned()
                        } else {
                            String::new()
                        };
                        let ready = base_reason.is_empty();
                        if !base_reason.is_empty() {
                            wrapped_small(ui, &base_reason);
                        }
                        let preferred_for_rows = preferred_choice.clone();
                        let rank = |source: &str| {
                            if preferred_for_rows.as_deref() == Some(source) { 0u8 } else { 1u8 }
                        };
                        let mut quotes: Vec<&catalog::Quote> = catalogue.quotes(item.id()).collect();
                        quotes.sort_by_key(|quote| (rank(quote.source().as_str()), quote.source().as_str().to_owned()));
                        let mut stocks: Vec<&catalog::OnHand> = catalogue.stocks(item.id()).collect();
                        stocks.sort_by_key(|stock| (rank(stock.source().as_str()), stock.source().as_str().to_owned()));
                        let mut columns: Vec<(String, String)> = systems.clone();
                        for quote in &quotes {
                            let id = quote.source().as_str().to_owned();
                            if !columns.iter().any(|(source, _)| *source == id) {
                                columns.push((id.clone(), id));
                            }
                        }
                        for stock in &stocks {
                            let id = stock.source().as_str().to_owned();
                            if !columns.iter().any(|(source, _)| *source == id) {
                                columns.push((id.clone(), id));
                            }
                        }
                        columns.sort_by_key(|(id, label)| (rank(id), label.to_lowercase(), id.clone()));
                        let quote_of =
                            |source: &str| quotes.iter().find(|quote| quote.source().as_str() == source).copied();
                        let stock_of =
                            |source: &str| stocks.iter().find(|stock| stock.source().as_str() == source).copied();
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if action_button(ui, ready, Message::CatalogueAddQuote.text(lang), &base_reason) {
                                overlay_edit = Some(quote_edit_form(catalogue, item, None, aging));
                                overlay_remove = None;
                            }
                            if action_button(ui, ready, Message::CatalogueAddStock.text(lang), &base_reason) {
                                overlay_edit = Some(stock_edit_form(catalogue, item, None, aging));
                                overlay_remove = None;
                            }
                        });
                        if columns.is_empty() {
                            ui.small(Message::CatalogueNoQuotes.text(lang));
                        } else {
                            egui::ScrollArea::horizontal()
                                .id_salt("catalogue-supplier-matrix")
                                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                                .show(ui, |ui| {
                                    egui::Grid::new("catalogue-supplier-grid")
                                        .num_columns(columns.len() + 1)
                                        .spacing([10.0, 4.0])
                                        .striped(true)
                                        .show(ui, |ui| {
                                            ui.label("");
                                            for (source, label) in &columns {
                                                ui.vertical(|ui| {
                                                    let preferred =
                                                        preferred_for_rows.as_deref() == Some(source.as_str());
                                                    let title = if preferred {
                                                        format!(
                                                            "{} · {}",
                                                            Message::CataloguePreferredBadge.text(lang),
                                                            label
                                                        )
                                                    } else {
                                                        label.clone()
                                                    };
                                                    ui.add(
                                                        egui::Label::new(egui::RichText::new(title).strong())
                                                            .truncate(),
                                                    )
                                                    .on_hover_text(source.as_str());
                                                    if quote_of(source).is_some() || stock_of(source).is_some() {
                                                        egui::containers::menu::MenuButton::from_button(
                                                            egui::Button::new("…").small(),
                                                        )
                                                        .ui(
                                                            ui,
                                                            |ui| {
                                                                if let Some(quote) = quote_of(source) {
                                                                    if action_button(
                                                                        ui,
                                                                        ready,
                                                                        Message::CatalogueEditQuote.text(lang),
                                                                        &base_reason,
                                                                    ) {
                                                                        overlay_edit = Some(quote_edit_form(
                                                                            catalogue,
                                                                            item,
                                                                            Some(quote),
                                                                            aging,
                                                                        ));
                                                                        overlay_remove = None;
                                                                    }
                                                                    if action_button(
                                                                        ui,
                                                                        ready,
                                                                        Message::CatalogueRemoveQuote.text(lang),
                                                                        &base_reason,
                                                                    ) {
                                                                        overlay_remove = Some(OverlayRemoval {
                                                                            kind: OverlayEditKind::Quote,
                                                                            item: item.id(),
                                                                            overlay: quote.overlay().to_owned(),
                                                                            source: source.clone(),
                                                                        });
                                                                    }
                                                                }
                                                                if let Some(stock) = stock_of(source) {
                                                                    if action_button(
                                                                        ui,
                                                                        ready,
                                                                        Message::CatalogueEditStock.text(lang),
                                                                        &base_reason,
                                                                    ) {
                                                                        overlay_edit = Some(stock_edit_form(
                                                                            catalogue,
                                                                            item,
                                                                            Some(stock),
                                                                            aging,
                                                                        ));
                                                                        overlay_remove = None;
                                                                    }
                                                                    if action_button(
                                                                        ui,
                                                                        ready,
                                                                        Message::CatalogueRemoveStock.text(lang),
                                                                        &base_reason,
                                                                    ) {
                                                                        overlay_remove = Some(OverlayRemoval {
                                                                            kind: OverlayEditKind::Stock,
                                                                            item: item.id(),
                                                                            overlay: stock.overlay().to_owned(),
                                                                            source: source.clone(),
                                                                        });
                                                                    }
                                                                }
                                                            },
                                                        );
                                                    }
                                                });
                                            }
                                            ui.end_row();
                                            ui.label(Message::CatalogueMatrixQuote.text(lang));
                                            for (source, _) in &columns {
                                                let text = match quote_of(source) {
                                                    Some(quote) => format!(
                                                        "{} {}",
                                                        quote.currency().format_money(quote.amount()),
                                                        quote.currency().code()
                                                    ),
                                                    None => "—".to_owned(),
                                                };
                                                let response = ui.label(text.clone());
                                                if text == "—" {
                                                    response.on_hover_text(Message::CatalogueMatrixEmpty.text(lang));
                                                }
                                            }
                                            ui.end_row();
                                            ui.label(Message::CatalogueStockOnHand.text(lang));
                                            for (source, _) in &columns {
                                                match stock_of(source) {
                                                    Some(stock) => {
                                                        ui.label(stock.count().to_string());
                                                    }
                                                    None => {
                                                        ui.label("—")
                                                            .on_hover_text(Message::CatalogueMatrixEmpty.text(lang));
                                                    }
                                                }
                                            }
                                            ui.end_row();
                                            ui.label(Message::CatalogueOverlayDate.text(lang));
                                            for (source, _) in &columns {
                                                let mut dates = Vec::new();
                                                if let Some(quote) = quote_of(source) {
                                                    dates.push(date_text(quote.date()));
                                                }
                                                if let Some(stock) = stock_of(source) {
                                                    let date = date_text(stock.date());
                                                    if !dates.contains(&date) {
                                                        dates.push(date);
                                                    }
                                                }
                                                if dates.is_empty() {
                                                    ui.label("—")
                                                        .on_hover_text(Message::CatalogueMatrixEmpty.text(lang));
                                                } else {
                                                    ui.label(dates.join(" / "));
                                                }
                                            }
                                            ui.end_row();
                                            ui.label(Message::CatalogueMatrixFreshness.text(lang));
                                            for (source, _) in &columns {
                                                let mut rows = Vec::new();
                                                let mut add = |date: catalog::Date| {
                                                    if let Some(freshness) = aging.freshness_of_date(date) {
                                                        let text = freshness_text(freshness, lang);
                                                        if !rows.contains(&text) {
                                                            rows.push(text);
                                                        }
                                                    }
                                                };
                                                if let Some(quote) = quote_of(source) {
                                                    add(quote.date());
                                                }
                                                if let Some(stock) = stock_of(source) {
                                                    add(stock.date());
                                                }
                                                if rows.is_empty() {
                                                    ui.label("—")
                                                        .on_hover_text(Message::CatalogueMatrixEmpty.text(lang));
                                                } else {
                                                    ui.label(rows.join(" / "));
                                                }
                                            }
                                            ui.end_row();
                                        });
                                });
                        }
                        let confirming = overlay_remove.as_ref().is_some_and(|removal| {
                            removal.item == item.id()
                                && match removal.kind {
                                    OverlayEditKind::Quote => quote_of(&removal.source)
                                        .is_some_and(|quote| quote.overlay() == removal.overlay),
                                    OverlayEditKind::Stock => stock_of(&removal.source)
                                        .is_some_and(|stock| stock.overlay() == removal.overlay),
                                }
                        });
                        if confirming && let Some(removal) = overlay_remove.clone() {
                            let sentence = match removal.kind {
                                OverlayEditKind::Quote => Message::CatalogueConfirmRemoveQuote
                                    .with(lang, [removal.source.as_str(), item.name()]),
                                OverlayEditKind::Stock => Message::CatalogueConfirmRemoveStock
                                    .with(lang, [removal.source.as_str(), item.name()]),
                            };
                            wrapped_small(ui, &sentence);
                            ui.horizontal(|ui| {
                                if ui.button(Message::CatalogueConfirm.text(lang)).clicked() {
                                    overlay_action = Some(OverlayAction::Remove(removal.clone()));
                                }
                                if ui.button(Message::Cancel.text(lang)).clicked() {
                                    overlay_remove = None;
                                }
                            });
                        }
                        let quote_form_open = overlay_edit
                            .as_ref()
                            .is_some_and(|form| form.kind == OverlayEditKind::Quote && form.item == item.id());
                        if quote_form_open {
                            let mut decision = OverlayFormAction::None;
                            let mut saved = None;
                            if let Some(form) = overlay_edit.as_mut() {
                                decision = show_overlay_form(ui, form, &systems, lang);
                                if decision == OverlayFormAction::Save {
                                    saved = Some(form.clone());
                                }
                            }
                            match decision {
                                OverlayFormAction::Save => {
                                    if let Some(form) = saved {
                                        overlay_action = Some(OverlayAction::Save(form));
                                    }
                                }
                                OverlayFormAction::Cancel => overlay_edit = None,
                                OverlayFormAction::None => {}
                            }
                        }
                        let stock_form_open = overlay_edit
                            .as_ref()
                            .is_some_and(|form| form.kind == OverlayEditKind::Stock && form.item == item.id());
                        if stock_form_open {
                            let mut decision = OverlayFormAction::None;
                            let mut saved = None;
                            if let Some(form) = overlay_edit.as_mut() {
                                decision = show_overlay_form(ui, form, &systems, lang);
                                if decision == OverlayFormAction::Save {
                                    saved = Some(form.clone());
                                }
                            }
                            match decision {
                                OverlayFormAction::Save => {
                                    if let Some(form) = saved {
                                        overlay_action = Some(OverlayAction::Save(form));
                                    }
                                }
                                OverlayFormAction::Cancel => overlay_edit = None,
                                OverlayFormAction::None => {}
                            }
                        }
                    } else {
                        ui.small(Message::CatalogueSaveRecordFirst.text(lang));
                    }
                }

                // Render look: the cutting decor and the render material stay two distinct facts.
                let appearance_kind = kind.has(catalog::Trait::Sheet)
                    || kind.has(catalog::Trait::Banded)
                    || kind.has(catalog::Trait::Linear);
                let color_code = property_code_for_kind(catalogue, kind, catalog::COLOR_SLUG);
                let color_present =
                    color_code.and_then(|code| draft.values.get(&code)).is_some_and(|value| !draft_value_blank(value));
                let decor_code = color_code.filter(|_| appearance_kind || color_present);
                let show_render = appearance_kind || draft.render_material.is_some();
                if decor_code.is_some() || show_render {
                    card_section(ui, Message::CatalogueSectionRender, lang);
                    let ctx = CardFieldCtx { catalogue, kind, lang, aging, price_unit: None };
                    if let Some(code) = decor_code {
                        draw_decor_row(ui, &ctx, materials, &mut draft, code, &mut errors, &mut scroll_error);
                    }
                    if show_render {
                        if let Some(changed) = crate::material_slot::appearance(ui, materials, draft.render_material) {
                            draft.render_material = changed;
                            errors.remove(&FieldKey::RenderMaterial);
                        }
                        let error = errors.get(&FieldKey::RenderMaterial).cloned();
                        card_error(ui, error.as_ref(), &mut scroll_error, None);
                    }
                }

                // Model only when the record is a part or its kind carries a part document.
                let part = existing_item.and_then(|item| item.part());
                if kind.has(catalog::Trait::Expandable) || part.is_some() {
                    let model_start = ui.cursor().min;
                    card_section(ui, Message::CatalogueSectionModel, lang);
                    match part {
                        Some(part) => {
                            ui.small(part.path().as_str());
                            let file = packages
                                .iter()
                                .find(|package| package.id == draft.id.package())
                                .map(|package| root.join("packages").join(&package.folder).join(part.path().as_str()));
                            let state = match file.as_ref().map(std::fs::read) {
                                Some(Ok(bytes)) => {
                                    if &catalog::ContentHash::of_bytes(&bytes) == part.hash() {
                                        Message::CatalogueModelLinked
                                    } else {
                                        Message::CatalogueModelChanged
                                    }
                                }
                                _ => Message::CatalogueModelGone,
                            };
                            ui.small(state.text(lang));
                        }
                        None => {
                            ui.small(Message::CatalogueNoModel.text(lang));
                        }
                    }
                    if card_drop_hover {
                        ui.label(
                            egui::RichText::new(Message::CatalogueModelDropHint.text(lang))
                                .strong()
                                .color(theme::accent(ui)),
                        );
                    } else {
                        wrapped_small(ui, Message::CatalogueModelDropHint.text(lang));
                    }
                    if ui.button(Message::CatalogueChooseModelFile.text(lang)).clicked() {
                        model_requested = true;
                    }
                    let rect = egui::Rect::from_min_max(model_start, ui.cursor().min.max(model_start + vec2(1.0, 1.0)));
                    if card_drop_hover {
                        ui.painter().rect_stroke(
                            rect.expand(2.0),
                            egui::CornerRadius::same(theme::RADIUS),
                            egui::Stroke::new(1.0, theme::accent(ui)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    model_rect_local = Some(rect);
                }

                // Property template: applies a set's defaults to the open draft, or saves the
                // current values as a new set row in the active writable package (O53).
                card_section(ui, Message::CatalogueSectionTemplate, lang);
                let mut candidates: Vec<(catalog::SetCode, String, bool)> = catalogue
                    .sets()
                    .iter()
                    .filter_map(|set| {
                        let useful = set
                            .entries()
                            .iter()
                            .any(|entry| kind.accepts().contains(&entry.property()) && entry.default().is_some());
                        if !useful {
                            return None;
                        }
                        let cited = kind.sets().iter().any(|slug| slug.as_str() == set.slug().as_str());
                        Some((set.code(), set.label().to_owned(), cited))
                    })
                    .collect();
                candidates.sort_by_key(|(_, label, cited)| (!*cited, label.to_lowercase()));
                if template_choice.is_some_and(|code| !candidates.iter().any(|(candidate, _, _)| *candidate == code)) {
                    template_choice = None;
                }
                let mut apply_set: Option<catalog::SetCode> = None;
                ui.horizontal_wrapped(|ui| {
                    card_label(ui, Message::CatalogueTemplate.text(lang), false);
                    let selected = template_choice
                        .and_then(|code| candidates.iter().find(|(candidate, _, _)| *candidate == code))
                        .map_or_else(
                            || Message::CatalogueTemplateNone.text(lang).to_owned(),
                            |(_, label, _)| label.clone(),
                        );
                    egui::ComboBox::from_id_salt("catalogue-template-choice").selected_text(selected).show_ui(
                        ui,
                        |ui| {
                            for (code, label, _) in &candidates {
                                ui.selectable_value(&mut template_choice, Some(*code), label.as_str());
                            }
                        },
                    );
                    if action_button(
                        ui,
                        template_choice.is_some(),
                        Message::CatalogueTemplateApply.text(lang),
                        Message::CatalogueTemplatePick.text(lang),
                    ) {
                        apply_set = template_choice;
                    }
                    if ui.button(Message::CatalogueTemplateSave.text(lang)).clicked() {
                        template_save_open = !template_save_open;
                        template_error = None;
                    }
                });
                wrapped_small(ui, Message::CatalogueTemplateHint.text(lang));
                if let Some(code) = apply_set
                    && let Some(set) = catalogue.sets().get(code)
                {
                    let mut blanks = 0usize;
                    let mut conflicts = 0usize;
                    for entry in set.entries() {
                        if !kind.accepts().contains(&entry.property()) {
                            continue;
                        }
                        let Some(default) = entry.default() else { continue };
                        let Some(property) = catalogue.properties().get(entry.property()) else { continue };
                        let unit = number_unit(catalogue, property.ty());
                        let desired = ValueDraft::of(property.ty(), default, unit);
                        let current = draft.values.get(&entry.property());
                        if current.is_none_or(|value| template_blank(value, property.ty(), catalogue.currency(), unit))
                        {
                            blanks += 1;
                        } else if current != Some(&desired) {
                            conflicts += 1;
                        }
                    }
                    if conflicts == 0 {
                        let (applied, skipped) = apply_template_to_draft(catalogue, kind, &mut draft, set, false);
                        template_status = Some(
                            Message::CatalogueTemplateApplied.with(lang, [&applied.to_string(), &skipped.to_string()]),
                        );
                        template_pending = None;
                    } else {
                        template_pending = Some(TemplatePending { set: code, blanks, conflicts });
                    }
                }
                if let Some(pending) = template_pending {
                    if let Some(set) = catalogue.sets().get(pending.set) {
                        wrapped_small(
                            ui,
                            &Message::CatalogueTemplateOverwriteConfirm
                                .with(lang, [&pending.blanks.to_string(), &pending.conflicts.to_string()]),
                        );
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(Message::CatalogueTemplateOverwrite.text(lang)).clicked() {
                                let (applied, _) = apply_template_to_draft(catalogue, kind, &mut draft, set, true);
                                template_status =
                                    Some(Message::CatalogueTemplateAppliedOverwrite.with(lang, [&applied.to_string()]));
                                template_pending = None;
                            }
                            if ui.button(Message::CatalogueTemplateFillEmpty.text(lang)).clicked() {
                                let (applied, skipped) =
                                    apply_template_to_draft(catalogue, kind, &mut draft, set, false);
                                template_status = Some(
                                    Message::CatalogueTemplateApplied
                                        .with(lang, [&applied.to_string(), &skipped.to_string()]),
                                );
                                template_pending = None;
                            }
                            if ui.button(Message::Cancel.text(lang)).clicked() {
                                template_pending = None;
                            }
                        });
                    } else {
                        template_pending = None;
                    }
                }
                if template_save_open {
                    ui.horizontal(|ui| {
                        card_label(ui, Message::CatalogueTemplateName.text(lang), true);
                        ui.add(TextEdit::singleline(&mut template_name).desired_width(170.0));
                    });
                    if let Some(error) = template_error.as_ref() {
                        wrapped_error(ui, error);
                    }
                    ui.horizontal(|ui| {
                        if ui.button(Message::CatalogueSave.text(lang)).clicked() {
                            template_save_requested = true;
                        }
                        if ui.button(Message::Cancel.text(lang)).clicked() {
                            template_save_open = false;
                            template_name.clear();
                            template_error = None;
                        }
                    });
                }

                // More: slug, id, archived and every accepted property the named groups did not take.
                let known = [
                    "article",
                    "layout-rule",
                    "thickness",
                    "sheet-length",
                    "sheet-width",
                    "length",
                    "width",
                    "depth",
                    "diameter",
                    "kerf",
                    "cutting-length",
                    "point-angle",
                    "cut-multiple",
                    "price",
                    "group",
                    "color",
                    "extension",
                ];
                let remaining: Vec<PropertyCode> = kind
                    .accepts()
                    .iter()
                    .copied()
                    .filter(|code| {
                        catalogue.properties().get(*code).is_some_and(|row| !known.contains(&row.slug().as_str()))
                    })
                    .collect();
                let advanced_open = remaining.iter().any(|code| kind.required().contains(code))
                    || errors.keys().any(|key| match key {
                        FieldKey::Slug => true,
                        FieldKey::Property(code) => remaining.contains(code),
                        _ => false,
                    });
                egui::CollapsingHeader::new(Message::CatalogueSectionAdvanced.text(lang))
                    .id_salt("catalogue-advanced")
                    .default_open(advanced_open)
                    .show(ui, |ui| {
                        let mut response = None;
                        ui.horizontal(|ui| {
                            card_label(ui, Message::CatalogueSlug.text(lang), true);
                            let field_response = ui.add(TextEdit::singleline(&mut draft.slug));
                            if field_response.changed() {
                                draft.slug_follows_name = false;
                                errors.remove(&FieldKey::Slug);
                            }
                            response = Some(field_response);
                        });
                        let error = errors.get(&FieldKey::Slug).cloned();
                        card_error(ui, error.as_ref(), &mut scroll_error, response.as_ref());
                        ui.horizontal(|ui| {
                            card_label(ui, Message::CatalogueIdentifier.text(lang), false);
                            ui.monospace(format!("{}", draft.id));
                        });
                        ui.checkbox(&mut draft.archived, Message::CatalogueArchived.text(lang));
                        let ctx = CardFieldCtx { catalogue, kind, lang, aging, price_unit: None };
                        for code in remaining {
                            draw_property_row(ui, &ctx, &mut draft, code, &mut errors, &mut scroll_error);
                        }
                    });
            }
        });
        if preferred_changed {
            self.preferred_source = preferred_choice.clone();
            self.preferred_source_requested = Some(preferred_choice);
        }
        self.overlay_edit = overlay_edit;
        self.overlay_remove = overlay_remove;
        self.template_choice = template_choice;
        self.template_pending = template_pending;
        self.template_save_open = template_save_open;
        self.template_name = template_name;
        self.template_error = template_error;
        self.model_drop_rect = model_rect_local;
        if draft.slug_follows_name && !draft.name.is_empty() {
            draft.slug = slug_of(&draft.name);
        }
        self.draft = Some(draft);
        self.field_errors = errors;
        if let Some(status) = template_status {
            self.status = Some(status);
        }
        if template_save_requested {
            let name = self.template_name.clone();
            if let Err(sentence) = self.save_template(&name, lang) {
                self.template_save_open = true;
                self.template_error = Some(sentence);
            }
        }
        if model_requested {
            self.model_requested = true;
        }
        if let Some(action) = overlay_action {
            match action {
                OverlayAction::Save(edit) => {
                    self.overlay_edit = None;
                    let _ = self.write_overlay_edit(edit, lang);
                }
                OverlayAction::Remove(removal) => {
                    let _ = self.confirm_overlay_removal(removal, lang);
                }
            }
        }
        if let Some(reason) = card_reason {
            ui.separator();
            ui.small(reason);
        }
    }

    /// The status line: where the folder is, and what the application last said.
    fn status_line(&self, ui: &mut Ui, lang: Lang) {
        ui.horizontal(|ui| {
            if let Some(package) = self.packages.first() {
                ui.small(format!("{}: {}", Message::CataloguePackage.text(lang), package.label));
                ui.separator();
            }
            if let Some(revision) = self.revision {
                ui.small(Message::CatalogueRevision.with(lang, [&revision.to_string()]));
                ui.separator();
            }
            let sentence = self
                .status
                .clone()
                .or_else(|| self.refusal.clone())
                .unwrap_or_else(|| Message::CatalogueNothingSaved.text(lang).to_owned());
            ui.small(sentence);
        });
    }
}

/// The Library workspace widths for the available room, the requested card width and the narrow mode.
///
/// The card is clamped to 300–520 px and always leaves at least 240 px (160 px narrow) for the table.
/// Returns (navigator, card, table).
fn detail_columns(free: f32, narrow: bool, desired: f32) -> (f32, f32, f32) {
    let navigator = if narrow { 160.0 } else { NAVIGATOR_WIDTH };
    let min_table = if narrow { TABLE_MIN_NARROW } else { TABLE_MIN };
    let min_card = if narrow { CARD_NARROW } else { CARD_MIN };
    let separators = SPLITTER_WIDTH + 14.0;
    let max_card = (free - navigator - min_table - separators).clamp(min_card, CARD_MAX);
    let requested = if narrow { CARD_NARROW } else { desired };
    let card = requested.clamp(min_card, max_card);
    let table = (free - navigator - card - separators).max(min_table);
    (navigator, card, table)
}

/// A button that stays in place when disabled, with the reason on its hover.
fn action_button(ui: &mut Ui, enabled: bool, label: &str, reason: &str) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    if enabled { response.clicked() } else { response.on_disabled_hover_text(reason).clicked() }
}

/// The price traits a kind may carry: one at most, because each names what one price buys.
const PRICE_TRAITS: [catalog::Trait; 4] =
    [catalog::Trait::PriceSheet, catalog::Trait::PriceMetre, catalog::Trait::PricePiece, catalog::Trait::PriceSet];

/// Whether `trait_name` is one of the price-unit traits.
fn is_price_trait(trait_name: catalog::Trait) -> bool {
    PRICE_TRAITS.contains(&trait_name)
}

/// A trait in the interface's language.
fn trait_label(trait_name: catalog::Trait, lang: Lang) -> String {
    let message = match trait_name {
        catalog::Trait::Sheet => Message::CatalogueTraitSheet,
        catalog::Trait::Linear => Message::CatalogueTraitLinear,
        catalog::Trait::Piece => Message::CatalogueTraitPiece,
        catalog::Trait::Banded => Message::CatalogueTraitBanded,
        catalog::Trait::Nestable => Message::CatalogueTraitNestable,
        catalog::Trait::Consumable => Message::CatalogueTraitConsumable,
        catalog::Trait::Bought => Message::CatalogueTraitBought,
        catalog::Trait::Shop => Message::CatalogueTraitShop,
        catalog::Trait::PriceSheet => Message::CatalogueTraitPriceSheet,
        catalog::Trait::PriceMetre => Message::CatalogueTraitPriceMetre,
        catalog::Trait::PricePiece => Message::CatalogueTraitPricePiece,
        catalog::Trait::PriceSet => Message::CatalogueTraitPriceSet,
        catalog::Trait::Expandable => Message::CatalogueTraitExpandable,
        catalog::Trait::Saw => Message::CatalogueTraitSaw,
        catalog::Trait::Router => Message::CatalogueTraitRouter,
        catalog::Trait::Drill => Message::CatalogueTraitDrill,
    };
    message.text(lang).to_owned()
}

/// A unit's quantity in the interface's language.
fn quantity_label(quantity: catalog::Quantity, lang: Lang) -> String {
    let message = match quantity {
        catalog::Quantity::Length => Message::CatalogueQuantityLength,
        catalog::Quantity::Area => Message::CatalogueQuantityArea,
        catalog::Quantity::Volume => Message::CatalogueQuantityVolume,
        catalog::Quantity::Mass => Message::CatalogueQuantityMass,
        catalog::Quantity::Density => Message::CatalogueQuantityDensity,
        catalog::Quantity::Angle => Message::CatalogueQuantityAngle,
        catalog::Quantity::Count => Message::CatalogueQuantityCount,
        catalog::Quantity::Time => Message::CatalogueQuantityTime,
    };
    message.text(lang).to_owned()
}

/// One labelled registry text field with its inline refusal.
fn registry_text_field(
    ui: &mut Ui,
    lang: Lang,
    caption: Message,
    value: &mut String,
    hint: Option<Message>,
    error: Option<&String>,
    scroll: &mut bool,
) {
    let mut response = None;
    ui.horizontal(|ui| {
        let label = ui.add_sized(
            [REGISTRY_LABEL_WIDTH, 20.0],
            egui::Label::new(egui::RichText::new(caption.text(lang)).small()).truncate(),
        );
        let _ = label.on_hover_text(caption.text(lang));
        let mut edit = TextEdit::singleline(value).desired_width(200.0);
        if let Some(hint) = hint {
            edit = edit.hint_text(hint.text(lang));
        }
        response = Some(ui.add(edit));
    });
    card_error(ui, error, scroll, response.as_ref());
}

/// The name and search-name rows shared by every registry row.
fn registry_identity_fields(
    ui: &mut Ui,
    lang: Lang,
    slug: &mut String,
    label: &mut String,
    errors: &BTreeMap<RegistryErrorField, String>,
    scroll: &mut bool,
) {
    registry_text_field(ui, lang, Message::CatalogueLabel, label, None, errors.get(&RegistryErrorField::Label), scroll);
    registry_text_field(
        ui,
        lang,
        Message::CatalogueSlug,
        slug,
        Some(Message::CatalogueSearchNameHint),
        errors.get(&RegistryErrorField::Slug),
        scroll,
    );
}

/// One number stored as text, edited through the shared scrub field.
fn scrub_text(ui: &mut Ui, text: &mut String, unit: &str, decimals: usize, width: f32) -> Option<egui::Response> {
    let mut value = text.trim().parse::<f64>().ok().filter(|value| value.is_finite()).unwrap_or(0.0);
    let outcome = Scrub::new(&mut value).decimals(decimals).unit(unit).width(width).policy(CommitPolicy::Live).show(ui);
    if outcome.commit {
        *text = number_text(value);
    }
    Some(outcome.response)
}

/// One labelled registry scrub field with its inline refusal.
#[allow(clippy::too_many_arguments)]
fn registry_scrub_field(
    ui: &mut Ui,
    lang: Lang,
    caption: Message,
    value: &mut String,
    decimals: usize,
    unit: &str,
    width: f32,
    error: Option<&String>,
    scroll: &mut bool,
) {
    let mut response = None;
    ui.horizontal(|ui| {
        let label = ui.add_sized(
            [REGISTRY_LABEL_WIDTH, 20.0],
            egui::Label::new(egui::RichText::new(caption.text(lang)).small()).truncate(),
        );
        let _ = label.on_hover_text(caption.text(lang));
        response = scrub_text(ui, value, unit, decimals, width);
    });
    card_error(ui, error, scroll, response.as_ref());
}

/// The registry number, read-only, under the collapsed Technical fold.
fn registry_number_summary(ui: &mut Ui, lang: Lang, code: u16) {
    ui.add_space(6.0);
    egui::CollapsingHeader::new(Message::CatalogueRegistryTechnical.text(lang))
        .id_salt("catalogue-registry-technical-number")
        .default_open(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.small(Message::CatalogueCode.text(lang));
                ui.monospace(code.to_string());
            });
        });
}

/// The controls that belong to one property type inside a property row.
fn field_type_editor(
    ui: &mut Ui,
    lang: Lang,
    catalogue: &Catalogue,
    ty: &mut FieldTypeDraft,
    error: Option<&String>,
    scroll: &mut bool,
) {
    let mut response: Option<egui::Response> = None;
    match ty {
        FieldTypeDraft::Length { min, max } => {
            let mut response_one = None;
            ui.horizontal(|ui| {
                let label = ui.add_sized(
                    [REGISTRY_LABEL_WIDTH, 20.0],
                    egui::Label::new(egui::RichText::new(Message::CatalogueMinimumMm.text(lang)).small()).truncate(),
                );
                let _ = label.on_hover_text(Message::CatalogueMinimumMm.text(lang));
                response_one = scrub_text(ui, min, "mm", 1, 70.0);
            });
            ui.horizontal(|ui| {
                let label = ui.add_sized(
                    [REGISTRY_LABEL_WIDTH, 20.0],
                    egui::Label::new(egui::RichText::new(Message::CatalogueMaximumMm.text(lang)).small()).truncate(),
                );
                let _ = label.on_hover_text(Message::CatalogueMaximumMm.text(lang));
                let response_two = scrub_text(ui, max, "mm", 1, 70.0);
                if response.is_none() {
                    response = response_one.take();
                }
                let _ = response_two;
            });
        }
        FieldTypeDraft::Number { unit, min, max } => {
            ui.horizontal(|ui| {
                let label = ui.add_sized(
                    [REGISTRY_LABEL_WIDTH, 20.0],
                    egui::Label::new(egui::RichText::new(Message::CatalogueUnit.text(lang)).small()).truncate(),
                );
                let _ = label.on_hover_text(Message::CatalogueUnit.text(lang));
                let selected = if unit.trim().is_empty() {
                    Message::CatalogueChooseUnit.text(lang).to_owned()
                } else {
                    catalogue
                        .units()
                        .by_slug(unit.trim())
                        .map_or_else(|| unit.clone(), |row| format!("{} ({})", row.label(), row.slug()))
                };
                egui::ComboBox::from_id_salt("catalogue-registry-property-unit").selected_text(selected).show_ui(
                    ui,
                    |ui| {
                        for row in catalogue.units().iter() {
                            if ui
                                .selectable_label(
                                    unit.trim() == row.slug().as_str(),
                                    format!("{} ({})", row.label(), row.slug()),
                                )
                                .clicked()
                            {
                                *unit = row.slug().as_str().to_owned();
                            }
                        }
                    },
                );
            });
            ui.horizontal(|ui| {
                let label = ui.add_sized(
                    [REGISTRY_LABEL_WIDTH, 20.0],
                    egui::Label::new(egui::RichText::new(Message::CatalogueMinimum.text(lang)).small()).truncate(),
                );
                let _ = label.on_hover_text(Message::CatalogueMinimum.text(lang));
                response = scrub_text(ui, min, "", 0, 70.0);
            });
            ui.horizontal(|ui| {
                let label = ui.add_sized(
                    [REGISTRY_LABEL_WIDTH, 20.0],
                    egui::Label::new(egui::RichText::new(Message::CatalogueMaximum.text(lang)).small()).truncate(),
                );
                let _ = label.on_hover_text(Message::CatalogueMaximum.text(lang));
                let _ = scrub_text(ui, max, "", 0, 70.0);
            });
        }
        FieldTypeDraft::Count { max } => {
            ui.horizontal(|ui| {
                let label = ui.add_sized(
                    [REGISTRY_LABEL_WIDTH, 20.0],
                    egui::Label::new(egui::RichText::new(Message::CatalogueMaximumCount.text(lang)).small()).truncate(),
                );
                let _ = label.on_hover_text(Message::CatalogueMaximumCount.text(lang));
                response = scrub_text(ui, max, "", 0, 70.0);
            });
        }
        FieldTypeDraft::Text { max } => {
            ui.horizontal(|ui| {
                let label = ui.add_sized(
                    [REGISTRY_LABEL_WIDTH, 20.0],
                    egui::Label::new(egui::RichText::new(Message::CatalogueMaximumChars.text(lang)).small()).truncate(),
                );
                let _ = label.on_hover_text(Message::CatalogueMaximumChars.text(lang));
                response = scrub_text(ui, max, "", 0, 70.0);
            });
        }
        FieldTypeDraft::Enum { values, new_value } => {
            ui.strong(Message::CatalogueValues.text(lang));
            let mut remove = None;
            let mut up = None;
            let mut down = None;
            let len = values.len();
            for (index, value) in values.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    response = Some(ui.add(TextEdit::singleline(value).desired_width(140.0)));
                    if index > 0 && ui.small_button("↑").on_hover_text(Message::CatalogueMoveUp.text(lang)).clicked()
                    {
                        up = Some(index);
                    }
                    if index + 1 < len
                        && ui.small_button("↓").on_hover_text(Message::CatalogueMoveDown.text(lang)).clicked()
                    {
                        down = Some(index);
                    }
                    if ui.small_button("×").on_hover_text(Message::CatalogueRemove.text(lang)).clicked() {
                        remove = Some(index);
                    }
                });
            }
            if let Some(index) = up {
                values.swap(index, index - 1);
            }
            if let Some(index) = down {
                values.swap(index, index + 1);
            }
            if let Some(index) = remove {
                values.remove(index);
            }
            ui.horizontal(|ui| {
                let add = ui.add(
                    TextEdit::singleline(new_value)
                        .hint_text(Message::CatalogueAddValue.text(lang))
                        .desired_width(140.0),
                );
                let entered = add.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if (ui.button(Message::CatalogueAddValue.text(lang)).clicked() || entered)
                    && !new_value.trim().is_empty()
                {
                    values.push(new_value.trim().to_owned());
                    new_value.clear();
                }
            });
        }
        FieldTypeDraft::Bool
        | FieldTypeDraft::Money
        | FieldTypeDraft::Ref
        | FieldTypeDraft::Rule { .. }
        | FieldTypeDraft::Date
        | FieldTypeDraft::Color
        | FieldTypeDraft::Asset => {
            if let FieldTypeDraft::Rule { family } = ty {
                ui.horizontal(|ui| {
                    let label = ui.add_sized(
                        [REGISTRY_LABEL_WIDTH, 20.0],
                        egui::Label::new(egui::RichText::new(Message::CatalogueRuleFamily.text(lang)).small())
                            .truncate(),
                    );
                    let _ = label.on_hover_text(Message::CatalogueRuleFamily.text(lang));
                    let mut chosen = *family;
                    egui::ComboBox::from_id_salt("catalogue-registry-property-rule-family")
                        .selected_text(family_name(*family, lang))
                        .show_ui(ui, |ui| {
                            for option in RuleFamily::ALL {
                                ui.selectable_value(&mut chosen, option, family_name(option, lang));
                            }
                        });
                    *family = chosen;
                });
            } else {
                ui.small(Message::CatalogueFieldNoParameters.text(lang));
            }
        }
    }
    card_error(ui, error, scroll, response.as_ref());
}

/// The default for a type that allows one; the rest have no default the window edits.
fn default_for_type(ty: &PropertyType) -> DefaultDraft {
    match ty {
        PropertyType::Length { .. } => DefaultDraft::Length("0".to_owned()),
        PropertyType::Number { .. } => DefaultDraft::Number("0".to_owned()),
        PropertyType::Count { .. } => DefaultDraft::Count("0".to_owned()),
        PropertyType::Text { .. } => DefaultDraft::Text(String::new()),
        PropertyType::Enum(options) => DefaultDraft::Enum(options.first().cloned().unwrap_or_default()),
        PropertyType::Bool => DefaultDraft::Bool(false),
        _ => DefaultDraft::None,
    }
}

/// One set entry's default value: editable for the six types that carry one, read-only otherwise.
fn set_default_editor(ui: &mut Ui, lang: Lang, ty: &PropertyType, default: &mut DefaultDraft) {
    let supported = matches!(
        ty,
        PropertyType::Length { .. }
            | PropertyType::Number { .. }
            | PropertyType::Count { .. }
            | PropertyType::Text { .. }
            | PropertyType::Enum(_)
            | PropertyType::Bool
    );
    if !supported {
        ui.horizontal(|ui| {
            ui.add_space(REGISTRY_LABEL_WIDTH);
            ui.small(Message::CatalogueNoDefaultForType.text(lang));
            if let DefaultDraft::Kept(value) = default {
                ui.monospace(describe(value));
            }
        });
        return;
    }
    let mut has = !matches!(default, DefaultDraft::None | DefaultDraft::Kept(_));
    ui.horizontal(|ui| {
        ui.add_space(REGISTRY_LABEL_WIDTH);
        if ui.checkbox(&mut has, Message::CatalogueDefaultValue.text(lang)).changed() {
            *default = if has { default_for_type(ty) } else { DefaultDraft::None };
        }
        if !has {
            return;
        }
        match (ty, default) {
            (PropertyType::Length { .. }, DefaultDraft::Length(text)) => {
                let _ = scrub_text(ui, text, "mm", 1, 70.0);
            }
            (PropertyType::Number { .. }, DefaultDraft::Number(text)) => {
                let _ = scrub_text(ui, text, "", 0, 70.0);
            }
            (PropertyType::Count { .. }, DefaultDraft::Count(text)) => {
                let _ = scrub_text(ui, text, "", 0, 60.0);
            }
            (PropertyType::Text { .. }, DefaultDraft::Text(text)) => {
                ui.add(TextEdit::singleline(text).desired_width(150.0));
            }
            (PropertyType::Enum(options), DefaultDraft::Enum(text)) => {
                let mut chosen = text.clone();
                egui::ComboBox::from_id_salt(("catalogue-registry-default-enum", options.len()))
                    .selected_text(chosen.as_str())
                    .show_ui(ui, |ui| {
                        for option in options {
                            ui.selectable_value(&mut chosen, option.clone(), option.as_str());
                        }
                    });
                *text = chosen;
            }
            (PropertyType::Bool, DefaultDraft::Bool(flag)) => {
                let label = if *flag { Message::CatalogueYes } else { Message::CatalogueNo };
                ui.checkbox(flag, label.text(lang));
            }
            _ => {
                ui.small(Message::CatalogueErrorDefault.text(lang));
            }
        }
    });
}

/// The folder choices a folder row's parent picker offers, without itself or its own subfolders.
fn folder_parent_choices(catalogue: &Catalogue, code: u16) -> Vec<(FolderCode, String)> {
    catalogue
        .folders()
        .iter()
        .filter(|folder| {
            if folder.code().get() == code {
                return false;
            }
            let mut current = Some(folder.code());
            let mut steps = 0u8;
            while let Some(ancestor) = current {
                if ancestor.get() == code {
                    return false;
                }
                if steps > 64 {
                    break;
                }
                steps = steps.saturating_add(1);
                current = catalogue.folders().get(ancestor).and_then(|row| row.parent());
            }
            true
        })
        .map(|folder| {
            let mut depth = 0usize;
            let mut current = folder.parent();
            let mut steps = 0u8;
            while let Some(ancestor) = current {
                depth = depth.saturating_add(1);
                if steps > 64 {
                    break;
                }
                steps = steps.saturating_add(1);
                current = catalogue.folders().get(ancestor).and_then(|row| row.parent());
            }
            (folder.code(), format!("{}{}", "  ".repeat(depth), folder.label()))
        })
        .collect()
}

/// A catalogue date in the shape a person reads it.
fn date_text(date: catalog::Date) -> String {
    format!("{}-{:02}-{:02}", date.year(), date.month(), date.day())
}

/// The default a kind's cited sets name for `code`, when one does (ADR 0255: a default is copied).
fn set_default<'a>(catalogue: &'a Catalogue, kind: &catalog::Kind, code: PropertyCode) -> Option<&'a PropertyValue> {
    for slug in kind.sets() {
        let Some(set) = catalogue.sets().by_slug(slug.as_str()) else { continue };
        for entry in set.entries() {
            if entry.property() == code
                && let Some(default) = entry.default()
            {
                return Some(default);
            }
        }
    }
    None
}

impl Draft {
    /// A record that is not in the folder yet, with one field per property its kind accepts.
    fn new(id: ItemId, kind: KindCode, catalogue: &Catalogue) -> Self {
        Self {
            id,
            kind,
            name: String::new(),
            slug: String::new(),
            archived: false,
            folder: None,
            slug_follows_name: true,
            values: Self::values_for(kind, catalogue, &BTreeMap::new()),
            render_material: None,
            is_new: true,
        }
    }

    /// The rows the card draws for `kind`, taking a value the draft already holds whenever the kind
    /// accepts the same code and a default for everything else.
    fn values_for(
        kind: KindCode,
        catalogue: &Catalogue,
        held: &BTreeMap<PropertyCode, ValueDraft>,
    ) -> BTreeMap<PropertyCode, ValueDraft> {
        let mut values = BTreeMap::new();
        let Some(row) = catalogue.kinds().get(kind) else { return values };
        for code in row.accepts() {
            let Some(property) = catalogue.properties().get(*code) else { continue };
            let value = match held.get(code) {
                Some(value) => value.clone(),
                None => match set_default(catalogue, row, *code) {
                    Some(default) => ValueDraft::of(property.ty(), default, number_unit(catalogue, property.ty())),
                    None => ValueDraft::default_for(
                        property.ty(),
                        catalogue.currency(),
                        number_unit(catalogue, property.ty()),
                    ),
                },
            };
            values.insert(*code, value);
        }
        values
    }

    /// The new record answers another kind: its rows are rebuilt from the kind it now is, and a
    /// value whose code the new kind also accepts survives the change.
    fn change_kind(&mut self, kind: KindCode, catalogue: &Catalogue) {
        let held = std::mem::take(&mut self.values);
        self.kind = kind;
        self.values = Self::values_for(kind, catalogue, &held);
    }

    /// The edit of a record the folder carries.
    fn of(catalogue: &Catalogue, item: &NomenclatureItem, is_new: bool) -> Self {
        let kind = item.kind();
        let mut values = BTreeMap::new();
        if let Some(row) = catalogue.kinds().get(kind) {
            for code in row.accepts() {
                let Some(property) = catalogue.properties().get(*code) else { continue };
                let unit = number_unit(catalogue, property.ty());
                let value = match item.prop(*code) {
                    Some(value) => ValueDraft::of(property.ty(), value, unit),
                    None => ValueDraft::default_for(property.ty(), catalogue.currency(), unit),
                };
                values.insert(*code, value);
            }
        }
        Self {
            id: item.id(),
            kind,
            name: item.name().to_owned(),
            slug: item.slug().as_str().to_owned(),
            archived: item.is_archived(),
            folder: item.folder(),
            slug_follows_name: false,
            values,
            render_material: item.appearance(),
            is_new,
        }
    }

    /// The fields this draft writes, or the sentence that says why they are not a record.
    fn to_fields(&self, catalogue: &Catalogue) -> Result<RecordFields, String> {
        let mut props = BTreeMap::new();
        for (code, value) in &self.values {
            let Some(row) = catalogue.properties().get(*code) else { continue };
            // A row left blank is no value at all: a property refuses an empty text, so writing the
            // untouched field would refuse the record over a row the person never filled, and a
            // required row still reaches the directory's check and is named there (O43).
            if matches!(value, ValueDraft::Text(text) if text.trim().is_empty()) {
                continue;
            }
            if matches!(value, ValueDraft::Rule(None)) {
                continue;
            }
            props.insert(*code, value.to_value(row.ty(), number_unit(catalogue, row.ty()))?);
        }
        let _ = Slug::new(&self.slug).map_err(|error| error.to_string())?;
        Ok(RecordFields {
            name: self.name.clone(),
            slug: self.slug.clone(),
            folder: self.folder,
            archived: self.archived,
            props,
            render_material: self.render_material,
        })
    }

    /// The record this draft writes, or the sentence that says why it cannot be one.
    fn to_item(&self, catalogue: &Catalogue) -> Result<NomenclatureItem, String> {
        let fields = self.to_fields(catalogue)?;
        let slug = Slug::new(&fields.slug).map_err(|error| error.to_string())?;
        let mut item = NomenclatureItem::new(self.id, self.kind, fields.name, slug, fields.props)
            .map_err(|error| error.to_string())?;
        if fields.archived {
            item = item.archived();
        }
        if let Some(folder) = fields.folder {
            item = item.filed_in(folder);
        }
        if let Some(appearance) = fields.render_material {
            item = item.with_appearance(appearance);
        }
        Ok(item)
    }

    /// Every field the card must mark when this draft cannot be written, in reading order.
    fn validate(&self, catalogue: &Catalogue, materials: &materials::Catalog, lang: Lang) -> Vec<(FieldKey, String)> {
        let mut problems = Vec::new();
        if self.name.trim().is_empty() {
            problems.push((FieldKey::Name, Message::CatalogueNameRequired.text(lang).to_owned()));
        }
        if let Err(error) = Slug::new(&self.slug) {
            problems.push((
                FieldKey::Slug,
                Message::CatalogueFieldInvalid
                    .with(lang, [Message::CatalogueSlug.text(lang), "slug", error.to_string().as_str()]),
            ));
        }
        if let Some(appearance) = self.render_material {
            if materials::MaterialId::new(appearance.base().get()).is_none_or(|id| materials.get(id).is_none()) {
                problems.push((
                    FieldKey::RenderMaterial,
                    Message::CatalogueRenderBaseMissing.with(lang, [appearance.base()]),
                ));
            }
            if let Some(finish) = appearance.finish()
                && materials::MaterialId::new(finish.get()).is_none_or(|id| materials.get(id).is_none())
            {
                problems.push((FieldKey::RenderMaterial, Message::CatalogueRenderFinishMissing.with(lang, [finish])));
            }
        }
        let Some(kind) = catalogue.kinds().get(self.kind) else { return problems };
        for code in kind.accepts() {
            let Some(row) = catalogue.properties().get(*code) else { continue };
            let label = property_label(row.slug().as_str(), row.label(), lang);
            let value = self.values.get(code);
            let blank = value.is_none_or(draft_value_blank);
            if blank {
                if kind.required().contains(code) {
                    problems.push((
                        FieldKey::Property(*code),
                        Message::CatalogueFieldRequired.with(lang, [label.as_str(), row.slug().as_str()]),
                    ));
                }
                continue;
            }
            let Some(value) = value else { continue };
            let unit = number_unit(catalogue, row.ty());
            match value.to_value(row.ty(), unit) {
                Err(reason) => problems.push((
                    FieldKey::Property(*code),
                    Message::CatalogueFieldInvalid.with(lang, [label.as_str(), row.slug().as_str(), reason.as_str()]),
                )),
                Ok(written) => {
                    if let Err(reason) = row.check(&written) {
                        problems.push((
                            FieldKey::Property(*code),
                            Message::CatalogueFieldInvalid
                                .with(lang, [label.as_str(), row.slug().as_str(), reason.as_str()]),
                        ));
                    }
                }
            }
        }
        problems
    }
}

/// Whether a draft value is the empty row a required check refuses or an optional row hides.
fn draft_value_blank(value: &ValueDraft) -> bool {
    match value {
        ValueDraft::Text(text) => text.trim().is_empty(),
        ValueDraft::Rule(None) => true,
        ValueDraft::Kept(PropertyValue::Text(text)) => text.trim().is_empty(),
        _ => false,
    }
}

/// Whether a card field still holds the untouched default of its type, which a template may fill.
fn template_blank(value: &ValueDraft, ty: &PropertyType, currency: Option<&Currency>, unit: Option<&Unit>) -> bool {
    draft_value_blank(value) || *value == ValueDraft::default_for(ty, currency, unit)
}

/// Copies the matching defaults of `set` into `draft`, returning (applied, skipped).
///
/// Empty fields are always filled; a differing filled field is skipped unless `overwrite` is set.
fn apply_template_to_draft(
    catalogue: &Catalogue,
    kind: &catalog::Kind,
    draft: &mut Draft,
    set: &catalog::Set,
    overwrite: bool,
) -> (usize, usize) {
    let mut applied = 0usize;
    let mut skipped = 0usize;
    for entry in set.entries() {
        let code = entry.property();
        if !kind.accepts().contains(&code) {
            continue;
        }
        let Some(default) = entry.default() else { continue };
        let Some(property) = catalogue.properties().get(code) else { continue };
        let unit = number_unit(catalogue, property.ty());
        let desired = ValueDraft::of(property.ty(), default, unit);
        let current = draft.values.get(&code);
        let blank = current.is_none_or(|value| template_blank(value, property.ty(), catalogue.currency(), unit));
        if blank {
            draft.values.insert(code, desired);
            applied += 1;
        } else if current == Some(&desired) {
            // Already the template's value: untouched, and neither applied nor skipped.
        } else if overwrite {
            draft.values.insert(code, desired);
            applied += 1;
        } else {
            skipped += 1;
        }
    }
    (applied, skipped)
}

impl ValueDraft {
    /// The value the card starts a row with when the record does not carry it.
    fn default_for(ty: &PropertyType, currency: Option<&Currency>, unit: Option<&Unit>) -> Self {
        match ty {
            PropertyType::Length { min, .. } => Self::Number(min.millimetres_f64()),
            PropertyType::Count { .. } => Self::Number(0.0),
            PropertyType::Money => {
                Self::Money { minor: 0, price: currency.map(|currency| Price::typed(Money::ZERO, currency.clone())) }
            }
            PropertyType::Text { .. } => Self::Text(String::new()),
            PropertyType::Enum(options) => Self::Choice(options.iter().next().cloned().unwrap_or_default()),
            PropertyType::Rule { .. } => Self::Rule(None),
            PropertyType::Number { min, .. } => Self::Number(shown(*min, unit)),
            PropertyType::Ref | PropertyType::Date | PropertyType::Color | PropertyType::Bool | PropertyType::Asset => {
                Self::Kept(PropertyValue::Text(String::new()))
            }
        }
    }

    /// The edit of a value the record already holds.
    fn of(ty: &PropertyType, value: &PropertyValue, unit: Option<&Unit>) -> Self {
        match (ty, value) {
            (PropertyType::Length { .. }, PropertyValue::Length(length)) => Self::Number(length.millimetres_f64()),
            (PropertyType::Count { .. }, PropertyValue::Count(count)) => Self::Number(*count as f64),
            (PropertyType::Money, PropertyValue::Money(price)) => {
                Self::Money { minor: price.value().minor(), price: Some(price.clone()) }
            }
            (PropertyType::Text { .. }, PropertyValue::Text(text)) => Self::Text(text.clone()),
            (PropertyType::Enum(_), PropertyValue::Enum(slug)) => Self::Choice(slug.clone()),
            (PropertyType::Rule { .. }, PropertyValue::Rule(rule)) => Self::Rule(Some(rule.clone())),
            (PropertyType::Number { .. }, PropertyValue::Number(number)) => Self::Number(shown(*number, unit)),
            _ => Self::Kept(value.clone()),
        }
    }

    /// The value this edit writes, or the sentence that says why it is not one.
    ///
    /// `unit` is the row a measured number is read in: a person types 118 degrees and the file holds
    /// the 118 000 millidegrees its unit scales to (`docs/domain/nomenclature.md` §5.4).
    fn to_value(&self, ty: &PropertyType, unit: Option<&Unit>) -> Result<PropertyValue, String> {
        match (ty, self) {
            (PropertyType::Length { .. }, Self::Number(millimetres)) => {
                let micrometres = (millimetres * 1_000.0).round();
                if !micrometres.is_finite() || micrometres.abs() > i64::MAX as f64 {
                    return Err("a length that is not a number of millimetres".to_owned());
                }
                Ok(PropertyValue::Length(Length::from_micrometres(micrometres as i64)))
            }
            (PropertyType::Count { .. }, Self::Number(count)) => {
                let count = count.max(0.0).round();
                if !count.is_finite() || count > u64::MAX as f64 {
                    return Err("a count that is not a whole number".to_owned());
                }
                Ok(PropertyValue::Count(count as u64))
            }
            (PropertyType::Money, Self::Money { minor, price }) => {
                let amount = Money::from_minor(*minor);
                match price {
                    // An untouched row keeps the price it was read from, provenance and all, so a
                    // card that only renames a record never restamps a supplier's number.
                    Some(price) if price.value() == amount => Ok(PropertyValue::Money(price.clone())),
                    Some(price) => Ok(PropertyValue::Money(Price::typed(amount, price.currency().clone()))),
                    None => Err("the package names no currency to write a price in".to_owned()),
                }
            }
            (PropertyType::Number { .. }, Self::Number(typed)) => {
                let base = match unit {
                    Some(unit) => stored(*typed, unit),
                    None => None,
                };
                base.map(PropertyValue::Number)
                    .ok_or_else(|| "a measured number without the unit its row declares".to_owned())
            }
            (PropertyType::Text { .. }, Self::Text(text)) => Ok(PropertyValue::Text(text.clone())),
            (PropertyType::Enum(_), Self::Choice(slug)) => Ok(PropertyValue::Enum(slug.clone())),
            (PropertyType::Rule { .. }, Self::Rule(Some(rule))) => Ok(PropertyValue::Rule(rule.clone())),
            (PropertyType::Rule { .. }, Self::Rule(None)) => Err("no rule is chosen".to_owned()),
            (_, Self::Kept(value)) => Ok(value.clone()),
            _ => Err("this row's value is not the type its registry declares".to_owned()),
        }
    }
}

/// Whether a package's registry wire carries the row the editor names.
fn has_registry_row(registry: &RegistryWire, row: &RegistryRow) -> bool {
    match row {
        RegistryRow::Kind(code) => registry.kinds.iter().any(|entry| entry.code == *code),
        RegistryRow::Set(code) => registry.sets.iter().any(|entry| entry.code == *code),
        RegistryRow::Property(code) => registry.properties.iter().any(|entry| entry.code == *code),
        RegistryRow::Unit(code) => registry.units.iter().any(|entry| entry.code == *code),
        RegistryRow::Folder(code) => registry.folders.iter().any(|entry| entry.code == *code),
    }
}

/// The editor fields of one registry row, read from its package's wire.
fn registry_fields(registry: &RegistryWire, row: &RegistryRow, catalogue: &Catalogue) -> RegistryFields {
    match row {
        RegistryRow::Kind(code) => match registry.kinds.iter().find(|entry| entry.code == *code) {
            Some(kind) => RegistryFields::Kind {
                code: kind.code,
                slug: kind.slug.clone(),
                label: kind.label.clone(),
                accepts: kind.accepts.iter().copied().filter_map(PropertyCode::new).collect(),
                required: kind
                    .required
                    .iter()
                    .copied()
                    .filter_map(PropertyCode::new)
                    .collect::<BTreeSet<PropertyCode>>(),
                sets: kind.sets.clone(),
                traits: kind.traits.iter().copied().collect(),
            },
            None => RegistryFields::kind(*code),
        },
        RegistryRow::Set(code) => match registry.sets.iter().find(|entry| entry.code == *code) {
            Some(set) => RegistryFields::Set {
                code: set.code,
                slug: set.slug.clone(),
                label: set.label.clone(),
                entries: set
                    .entries
                    .iter()
                    .filter_map(|entry| {
                        let property = PropertyCode::new(entry.property)?;
                        let ty = catalogue.properties().get(property).map(Property::ty);
                        Some(SetEntryDraft {
                            property,
                            required: entry.required,
                            default: default_draft(ty, entry.default.as_ref()),
                        })
                    })
                    .collect(),
            },
            None => RegistryFields::set(*code),
        },
        RegistryRow::Property(code) => match registry.properties.iter().find(|entry| entry.code == *code) {
            Some(row) => RegistryFields::Property {
                code: row.code,
                slug: row.slug.clone(),
                label: row.label.clone(),
                ty: field_type_draft(&row.ty),
                list: row.mode == catalog::PropertyMode::Set,
            },
            None => RegistryFields::property(*code),
        },
        RegistryRow::Unit(code) => match registry.units.iter().find(|entry| entry.code == *code) {
            Some(unit) => RegistryFields::Unit {
                code: unit.code,
                slug: unit.slug.clone(),
                label: unit.label.clone(),
                quantity: unit.quantity,
                scale: unit.scale.to_string(),
                decimals: unit.decimals.to_string(),
            },
            None => RegistryFields::unit(*code),
        },
        RegistryRow::Folder(code) => match registry.folders.iter().find(|entry| entry.code == *code) {
            Some(folder) => RegistryFields::Folder {
                code: folder.code,
                slug: folder.slug.clone(),
                label: folder.label.clone(),
                parent: folder.parent.and_then(FolderCode::new),
            },
            None => RegistryFields::folder(*code),
        },
    }
}

/// The draft of one property type row, read from the wire's tag.
fn field_type_draft(ty: &PropertyTypeWire) -> FieldTypeDraft {
    match ty {
        PropertyTypeWire::Length { min_um, max_um } => FieldTypeDraft::Length {
            min: number_text(*min_um as f64 / 1_000.0),
            max: number_text(*max_um as f64 / 1_000.0),
        },
        PropertyTypeWire::Number { unit, min, max } => {
            FieldTypeDraft::Number { unit: unit.clone(), min: min.to_string(), max: max.to_string() }
        }
        PropertyTypeWire::Count { max } => FieldTypeDraft::Count { max: max.to_string() },
        PropertyTypeWire::Text { max_chars } => FieldTypeDraft::Text { max: max_chars.to_string() },
        PropertyTypeWire::Enum { values } => FieldTypeDraft::Enum { values: values.clone(), new_value: String::new() },
        PropertyTypeWire::Bool => FieldTypeDraft::Bool,
        PropertyTypeWire::Asset => FieldTypeDraft::Asset,
        PropertyTypeWire::Money => FieldTypeDraft::Money,
        PropertyTypeWire::Ref => FieldTypeDraft::Ref,
        PropertyTypeWire::Rule { family } => FieldTypeDraft::Rule { family: *family },
        PropertyTypeWire::Date => FieldTypeDraft::Date,
        PropertyTypeWire::Color => FieldTypeDraft::Color,
    }
}

/// The default draft a set entry starts with, from the property's type and stored value.
fn default_draft(ty: Option<&PropertyType>, value: Option<&PropertyValue>) -> DefaultDraft {
    let Some(value) = value else { return DefaultDraft::None };
    match (ty, value) {
        (Some(PropertyType::Length { .. }), PropertyValue::Length(length)) => {
            DefaultDraft::Length(number_text(length.millimetres_f64()))
        }
        (Some(PropertyType::Number { .. }), PropertyValue::Number(number)) => DefaultDraft::Number(number.to_string()),
        (Some(PropertyType::Count { .. }), PropertyValue::Count(count)) => DefaultDraft::Count(count.to_string()),
        (Some(PropertyType::Text { .. }), PropertyValue::Text(text)) => DefaultDraft::Text(text.clone()),
        (Some(PropertyType::Enum(_)), PropertyValue::Enum(value)) => DefaultDraft::Enum(value.clone()),
        (Some(PropertyType::Bool), PropertyValue::Bool(value)) => DefaultDraft::Bool(*value),
        _ => DefaultDraft::Kept(value.clone()),
    }
}

/// A property type row from its draft, with the sentence that says why it is not one.
fn field_type_wire(ty: &FieldTypeDraft, catalogue: &Catalogue, lang: Lang) -> Result<PropertyTypeWire, String> {
    match ty {
        FieldTypeDraft::Length { min, max } => {
            let min = text_f64(min).ok_or_else(|| Message::CatalogueErrorNumber.text(lang).to_owned())?;
            let max = text_f64(max).ok_or_else(|| Message::CatalogueErrorNumber.text(lang).to_owned())?;
            if min > max {
                return Err(Message::CatalogueErrorRange.text(lang).to_owned());
            }
            let min_um = millimetres_checked(min).ok_or_else(|| Message::CatalogueErrorRange.text(lang).to_owned())?;
            let max_um = millimetres_checked(max).ok_or_else(|| Message::CatalogueErrorRange.text(lang).to_owned())?;
            Ok(PropertyTypeWire::Length { min_um, max_um })
        }
        FieldTypeDraft::Number { unit, min, max } => {
            let unit = unit.trim();
            if unit.is_empty() {
                return Err(Message::CatalogueErrorUnit.text(lang).to_owned());
            }
            if catalogue.units().by_slug(unit).is_none() {
                return Err(Message::CatalogueErrorUnitMissing.with(lang, [unit]));
            }
            let min = min.trim().parse::<i64>().map_err(|_| Message::CatalogueErrorNumber.text(lang).to_owned())?;
            let max = max.trim().parse::<i64>().map_err(|_| Message::CatalogueErrorNumber.text(lang).to_owned())?;
            if min > max {
                return Err(Message::CatalogueErrorRange.text(lang).to_owned());
            }
            Ok(PropertyTypeWire::Number { unit: unit.to_owned(), min, max })
        }
        FieldTypeDraft::Count { max } => {
            let max = max.trim().parse::<u64>().map_err(|_| Message::CatalogueErrorNumber.text(lang).to_owned())?;
            Ok(PropertyTypeWire::Count { max })
        }
        FieldTypeDraft::Text { max } => {
            let max = max.trim().parse::<usize>().map_err(|_| Message::CatalogueErrorNumber.text(lang).to_owned())?;
            Ok(PropertyTypeWire::Text { max_chars: max })
        }
        FieldTypeDraft::Enum { values, .. } => {
            let mut trimmed = Vec::new();
            let mut seen = BTreeSet::new();
            for value in values {
                let value = value.trim();
                if value.is_empty() {
                    continue;
                }
                if !seen.insert(value.to_owned()) {
                    return Err(Message::CatalogueErrorDuplicateValue.with(lang, [value]));
                }
                trimmed.push(value.to_owned());
            }
            if trimmed.is_empty() {
                return Err(Message::CatalogueErrorValues.text(lang).to_owned());
            }
            Ok(PropertyTypeWire::Enum { values: trimmed })
        }
        FieldTypeDraft::Bool => Ok(PropertyTypeWire::Bool),
        FieldTypeDraft::Money => Ok(PropertyTypeWire::Money),
        FieldTypeDraft::Ref => Ok(PropertyTypeWire::Ref),
        FieldTypeDraft::Rule { family } => Ok(PropertyTypeWire::Rule { family: *family }),
        FieldTypeDraft::Date => Ok(PropertyTypeWire::Date),
        FieldTypeDraft::Color => Ok(PropertyTypeWire::Color),
        FieldTypeDraft::Asset => Ok(PropertyTypeWire::Asset),
    }
}

/// A default value from a set entry draft, validated against the property's own row.
fn default_value_draft(
    entry: &SetEntryDraft,
    property: &Property,
    lang: Lang,
) -> Result<Option<PropertyValue>, String> {
    let value = match (&property.ty(), &entry.default) {
        (_, DefaultDraft::None) => return Ok(None),
        (_, DefaultDraft::Kept(value)) => return Ok(Some(value.clone())),
        (PropertyType::Length { .. }, DefaultDraft::Length(text)) => {
            let millimetres = text_f64(text).ok_or_else(|| Message::CatalogueErrorDefault.text(lang).to_owned())?;
            let micrometres =
                millimetres_checked(millimetres).ok_or_else(|| Message::CatalogueErrorDefault.text(lang).to_owned())?;
            PropertyValue::Length(Length::from_micrometres(micrometres))
        }
        (PropertyType::Number { .. }, DefaultDraft::Number(text)) => {
            let number =
                text.trim().parse::<i64>().map_err(|_| Message::CatalogueErrorDefault.text(lang).to_owned())?;
            PropertyValue::Number(number)
        }
        (PropertyType::Count { .. }, DefaultDraft::Count(text)) => {
            let count = text.trim().parse::<u64>().map_err(|_| Message::CatalogueErrorDefault.text(lang).to_owned())?;
            PropertyValue::Count(count)
        }
        (PropertyType::Text { .. }, DefaultDraft::Text(text)) => PropertyValue::Text(text.clone()),
        (PropertyType::Enum(_), DefaultDraft::Enum(text)) => PropertyValue::Enum(text.clone()),
        (PropertyType::Bool, DefaultDraft::Bool(flag)) => PropertyValue::Bool(*flag),
        _ => return Err(Message::CatalogueErrorDefault.text(lang).to_owned()),
    };
    property.check(&value).map_err(|_| Message::CatalogueErrorDefault.text(lang).to_owned())?;
    Ok(Some(value))
}

fn text_f64(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|value| value.is_finite())
}

fn millimetres_checked(millimetres: f64) -> Option<i64> {
    if !millimetres.is_finite() {
        return None;
    }
    let value = (millimetres * 1_000.0).round();
    if !value.is_finite() || value < i64::MIN as f64 || value > i64::MAX as f64 {
        return None;
    }
    Some(value as i64)
}

/// Every problem in one registry row, in reading order, in the interface's language.
fn validate_registry_edit(
    registry: &RegistryWire,
    edit: &RegistryEdit,
    catalogue: &Catalogue,
    lang: Lang,
) -> Vec<(RegistryErrorField, String)> {
    let mut problems = Vec::new();
    let check_slug = |slug: &str, taken: bool, problems: &mut Vec<(RegistryErrorField, String)>| {
        if Slug::new(slug.trim()).is_err() {
            problems.push((RegistryErrorField::Slug, Message::CatalogueSearchNameInvalid.text(lang).to_owned()));
        } else if taken {
            problems.push((RegistryErrorField::Slug, Message::CatalogueSearchNameTaken.with(lang, [slug.trim()])));
        }
    };
    match &edit.fields {
        RegistryFields::Kind { code, slug, label, accepts, required, sets, traits } => {
            if label.trim().is_empty() {
                problems.push((RegistryErrorField::Label, Message::CatalogueNameRequired.text(lang).to_owned()));
            }
            let taken = registry.kinds.iter().any(|row| row.code != *code && row.slug.trim() == slug.trim());
            check_slug(slug, taken, &mut problems);
            for property in accepts {
                if catalogue.properties().get(*property).is_none() {
                    problems.push((
                        RegistryErrorField::Fields,
                        Message::CatalogueErrorUnknownField.with(lang, [property.get()]),
                    ));
                }
            }
            for property in required {
                if !accepts.contains(property) || catalogue.properties().get(*property).is_none() {
                    problems.push((
                        RegistryErrorField::Fields,
                        Message::CatalogueErrorUnknownField.with(lang, [property.get()]),
                    ));
                }
            }
            for set in sets {
                if catalogue.sets().by_slug(set.trim()).is_none() {
                    problems.push((
                        RegistryErrorField::Groups,
                        Message::CatalogueErrorUnknownGroup.with(lang, [set.trim()]),
                    ));
                }
            }
            if traits.iter().filter(|trait_name| is_price_trait(**trait_name)).count() > 1 {
                problems.push((RegistryErrorField::Traits, Message::CatalogueErrorPriceTraits.text(lang).to_owned()));
            }
        }
        RegistryFields::Set { code, slug, label, entries } => {
            if label.trim().is_empty() {
                problems.push((RegistryErrorField::Label, Message::CatalogueNameRequired.text(lang).to_owned()));
            }
            let taken = registry.sets.iter().any(|row| row.code != *code && row.slug.trim() == slug.trim());
            check_slug(slug, taken, &mut problems);
            if entries.is_empty() {
                problems.push((RegistryErrorField::Entries, Message::CatalogueErrorEntriesEmpty.text(lang).to_owned()));
            }
            let mut seen = BTreeSet::new();
            for entry in entries {
                if !seen.insert(entry.property) {
                    let label = catalogue
                        .properties()
                        .get(entry.property)
                        .map(|row| property_label(row.slug().as_str(), row.label(), lang))
                        .unwrap_or_else(|| entry.property.get().to_string());
                    problems
                        .push((RegistryErrorField::Entries, Message::CatalogueErrorDuplicateField.with(lang, [label])));
                }
                let Some(property) = catalogue.properties().get(entry.property) else {
                    problems.push((
                        RegistryErrorField::Entries,
                        Message::CatalogueErrorUnknownField.with(lang, [entry.property.get()]),
                    ));
                    continue;
                };
                if let Err(sentence) = default_value_draft(entry, property, lang) {
                    problems.push((RegistryErrorField::Default(entry.property), sentence));
                }
            }
        }
        RegistryFields::Property { code, slug, label, ty, .. } => {
            if label.trim().is_empty() {
                problems.push((RegistryErrorField::Label, Message::CatalogueNameRequired.text(lang).to_owned()));
            }
            let taken = registry.properties.iter().any(|row| row.code != *code && row.slug.trim() == slug.trim());
            check_slug(slug, taken, &mut problems);
            if let Err(sentence) = field_type_wire(ty, catalogue, lang) {
                problems.push((RegistryErrorField::FieldType, sentence));
            }
        }
        RegistryFields::Unit { code, slug, label, scale, decimals, .. } => {
            if label.trim().is_empty() {
                problems.push((RegistryErrorField::Label, Message::CatalogueNameRequired.text(lang).to_owned()));
            }
            let taken = registry.units.iter().any(|row| row.code != *code && row.slug.trim() == slug.trim());
            check_slug(slug, taken, &mut problems);
            if scale.trim().parse::<u32>().map_or(true, |value| value == 0) {
                problems.push((RegistryErrorField::Scale, Message::CatalogueErrorScale.text(lang).to_owned()));
            }
            if decimals.trim().parse::<u8>().map_or(true, |value| value > catalog::MAX_DECIMALS) {
                problems.push((RegistryErrorField::Decimals, Message::CatalogueErrorDecimals.text(lang).to_owned()));
            }
        }
        RegistryFields::Folder { code, slug, label, parent } => {
            if label.trim().is_empty() {
                problems.push((RegistryErrorField::Label, Message::CatalogueNameRequired.text(lang).to_owned()));
            }
            let taken = registry.folders.iter().any(|row| row.code != *code && row.slug.trim() == slug.trim());
            check_slug(slug, taken, &mut problems);
            if let Some(parent) = parent {
                let mut current = Some(*parent);
                let mut steps = 0u8;
                let mut cycle = parent.get() == *code;
                while let Some(folder) = current {
                    if steps > 64 {
                        break;
                    }
                    steps = steps.saturating_add(1);
                    if folder.get() == *code {
                        cycle = true;
                        break;
                    }
                    current = catalogue.folders().get(folder).and_then(|row| row.parent());
                }
                if cycle || catalogue.folders().get(*parent).is_none() {
                    problems.push((RegistryErrorField::Parent, Message::CatalogueErrorParent.text(lang).to_owned()));
                }
            }
        }
    }
    problems
}

/// Applies one validated registry editor draft to a package's wire.
fn apply_registry_edit(
    registry: &mut RegistryWire,
    edit: &RegistryEdit,
    catalogue: &Catalogue,
    lang: Lang,
) -> Result<(), String> {
    match &edit.fields {
        RegistryFields::Kind { code, slug, label, accepts, required, sets, traits } => {
            let axes =
                registry.kinds.iter().find(|row| row.code == *code).map(|row| row.axes.clone()).unwrap_or_default();
            let row = KindWire {
                code: *code,
                slug: slug.trim().to_owned(),
                label: label.trim().to_owned(),
                accepts: accepts.iter().map(|code| code.get()).collect(),
                required: required.iter().map(|code| code.get()).collect(),
                sets: sets.iter().map(|set| set.trim().to_owned()).collect(),
                axes,
                traits: traits.iter().copied().collect(),
            };
            replace_row(&mut registry.kinds, kind_matches(*code), row);
        }
        RegistryFields::Set { code, slug, label, entries } => {
            let mut rows = Vec::with_capacity(entries.len());
            for entry in entries {
                let Some(property) = catalogue.properties().get(entry.property) else {
                    return Err(Message::CatalogueErrorUnknownField.with(lang, [entry.property.get()]));
                };
                rows.push(SetEntryWire {
                    property: entry.property.get(),
                    required: entry.required,
                    default: default_value_draft(entry, property, lang)?,
                });
            }
            let row =
                SetWire { code: *code, slug: slug.trim().to_owned(), label: label.trim().to_owned(), entries: rows };
            replace_row(&mut registry.sets, set_matches(*code), row);
        }
        RegistryFields::Property { code, slug, label, ty, list } => {
            let row = PropertyWire {
                code: *code,
                slug: slug.trim().to_owned(),
                label: label.trim().to_owned(),
                mode: if *list { catalog::PropertyMode::Set } else { catalog::PropertyMode::Single },
                ty: field_type_wire(ty, catalogue, lang)?,
            };
            replace_row(&mut registry.properties, property_matches(*code), row);
        }
        RegistryFields::Unit { code, slug, label, quantity, scale, decimals } => {
            let scale = scale.trim().parse::<u32>().map_err(|_| Message::CatalogueErrorScale.text(lang).to_owned())?;
            let decimals =
                decimals.trim().parse::<u8>().map_err(|_| Message::CatalogueErrorDecimals.text(lang).to_owned())?;
            let row = UnitWire {
                code: *code,
                slug: slug.trim().to_owned(),
                label: label.trim().to_owned(),
                quantity: *quantity,
                scale,
                decimals,
            };
            replace_row(&mut registry.units, unit_matches(*code), row);
        }
        RegistryFields::Folder { code, slug, label, parent } => {
            let row = FolderWire {
                code: *code,
                slug: slug.trim().to_owned(),
                label: label.trim().to_owned(),
                parent: parent.map(FolderCode::get),
            };
            replace_row(&mut registry.folders, folder_matches(*code), row);
        }
    }
    Ok(())
}

fn replace_row<T>(rows: &mut Vec<T>, matches: impl Fn(&T) -> bool, row: T) {
    if let Some(existing) = rows.iter_mut().find(|entry| matches(entry)) {
        *existing = row;
    } else {
        rows.push(row);
    }
}

fn kind_matches(code: u16) -> impl Fn(&KindWire) -> bool {
    move |row| row.code == code
}
fn set_matches(code: u16) -> impl Fn(&SetWire) -> bool {
    move |row| row.code == code
}
fn property_matches(code: u16) -> impl Fn(&PropertyWire) -> bool {
    move |row| row.code == code
}
fn unit_matches(code: u16) -> impl Fn(&UnitWire) -> bool {
    move |row| row.code == code
}
fn folder_matches(code: u16) -> impl Fn(&FolderWire) -> bool {
    move |row| row.code == code
}

/// The unit row a measured number is read in, from the registry the catalogue already carries.
///
/// A row is data, so the card holds no scale of its own: a drill's point angle is 118 in a box
/// because its package says a `degree` is a thousand millidegrees (`docs/domain/nomenclature.md` §5.4).
fn number_unit<'a>(catalogue: &'a Catalogue, ty: &PropertyType) -> Option<&'a Unit> {
    match ty {
        PropertyType::Number { unit, .. } => catalogue.units().by_slug(unit.as_str()),
        _ => None,
    }
}

/// A stored base integer as the number the field shows, and back again.
///
/// A value is stored in the base of its unit and typed in the unit itself, so the two conversions
/// live here and nowhere else; a number whose unit row is missing shows as it was stored.
fn shown(base: i64, unit: Option<&Unit>) -> f64 {
    match unit {
        Some(unit) => base as f64 / f64::from(unit.scale()),
        None => base as f64,
    }
}

/// The base integer a typed number is stored as, or `None` when it does not fit one.
fn stored(typed: f64, unit: &Unit) -> Option<i64> {
    let base = (typed * f64::from(unit.scale())).round();
    if !base.is_finite() || base.abs() > i64::MAX as f64 {
        return None;
    }
    Some(base as i64)
}

/// One property's field: the one number box for a number, a line of text for a text, a list for a
/// closed set, and a read-only value for the rows this build has no field for yet.
struct FieldContext<'a> {
    aging: PriceAging,
    lang: Lang,
    unit: Option<&'a Unit>,
    rules: &'a [String],
    code: PropertyCode,
    /// The localized "per sheet / per metre / per piece / per set" caption of a price row.
    price_unit: Option<&'a str>,
    /// The scrub box width in points; the card narrows it where two fields share a row.
    width: f32,
}

/// What one property control did this frame: the value it wrote and the response to focus.
struct FieldOutput {
    written: Option<ValueDraft>,
    response: Option<egui::Response>,
}

fn field(ui: &mut Ui, ty: &PropertyType, value: Option<ValueDraft>, context: &FieldContext<'_>) -> FieldOutput {
    let aging = context.aging;
    let lang = context.lang;
    let unit = context.unit;
    let mut written = None;
    let mut response = None;
    match (ty, value) {
        (PropertyType::Length { min, max }, Some(ValueDraft::Number(mut millimetres))) => {
            let range = min.millimetres_f64()..=max.millimetres_f64();
            let outcome = Scrub::new(&mut millimetres)
                .decimals(1)
                .unit("mm")
                .width(context.width)
                .range(range)
                .policy(CommitPolicy::Live)
                .show(ui);
            response = Some(outcome.response);
            if outcome.commit {
                written = Some(ValueDraft::Number(millimetres));
            }
        }
        (PropertyType::Count { max }, Some(ValueDraft::Number(mut count))) => {
            let outcome = Scrub::new(&mut count)
                .decimals(0)
                .width(context.width)
                .range(0.0..=*max as f64)
                .policy(CommitPolicy::Live)
                .show(ui);
            response = Some(outcome.response);
            if outcome.commit {
                written = Some(ValueDraft::Number(count));
            }
        }
        (PropertyType::Number { min, max, .. }, Some(ValueDraft::Number(mut typed))) => match unit {
            Some(unit) => {
                let scale = f64::from(unit.scale());
                let range = (*min as f64 / scale)..=(*max as f64 / scale);
                let outcome = Scrub::new(&mut typed)
                    .decimals(usize::from(unit.decimals()))
                    .unit(unit.slug().as_str())
                    .width(context.width)
                    .range(range)
                    .policy(CommitPolicy::Live)
                    .show(ui);
                response = Some(outcome.response);
                if outcome.commit {
                    written = Some(ValueDraft::Number(typed));
                }
            }
            None => {
                response = Some(ui.small(""));
            }
        },
        (PropertyType::Money, Some(ValueDraft::Money { minor, price })) => {
            ui.horizontal(|ui| match &price {
                Some(price) => {
                    let currency = price.currency();
                    let decimals = currency.decimals();
                    let mut major = currency.major(Money::from_minor(minor));
                    let max = u64::MAX as f64 / f64::from(currency.minor_scale());
                    let outcome = Scrub::new(&mut major)
                        .decimals(decimals)
                        .width(context.width)
                        .range(0.0..=max)
                        .policy(CommitPolicy::Live)
                        .show(ui);
                    response = Some(outcome.response);
                    let caption = match context.price_unit {
                        Some(unit) => format!("{} / {}", currency.code(), unit),
                        None => currency.code().to_owned(),
                    };
                    ui.small(caption);
                    let _ = aging;
                    if outcome.commit
                        && let Some(amount) = currency.minor_from_major(major)
                    {
                        written = Some(ValueDraft::Money { minor: amount.minor(), price: Some(price.clone()) });
                    }
                }
                None => {
                    response = Some(ui.small(Message::PriceNoCurrency.text(lang)));
                }
            });
        }
        (PropertyType::Text { .. }, Some(ValueDraft::Text(mut text))) => {
            let field_response = ui.add(TextEdit::singleline(&mut text));
            let field_response = if text.is_empty() { field_response } else { field_response.on_hover_text(&text) };
            if field_response.changed() {
                written = Some(ValueDraft::Text(text));
            }
            response = Some(field_response);
        }
        (PropertyType::Rule { .. }, Some(ValueDraft::Rule(mut chosen))) => {
            let original = chosen.clone();
            let label = chosen.clone().unwrap_or_else(|| Message::CatalogueNoRule.text(lang).to_owned());
            let combo = egui::ComboBox::from_id_salt(("catalogue-rule", context.code.get()))
                .selected_text(label)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, None, Message::CatalogueNoRule.text(lang));
                    for option in context.rules {
                        ui.selectable_value(&mut chosen, Some(option.clone()), option.as_str());
                    }
                });
            response = Some(combo.response);
            if chosen != original {
                written = Some(ValueDraft::Rule(chosen));
            }
        }
        (PropertyType::Enum(options), Some(ValueDraft::Choice(mut chosen))) => {
            let combo = egui::ComboBox::from_id_salt(format!("catalogue-enum-{chosen}"))
                .selected_text(chosen.clone())
                .show_ui(ui, |ui| {
                    for option in options {
                        ui.selectable_value(&mut chosen, option.clone(), option.clone());
                    }
                });
            response = Some(combo.response);
            written = Some(ValueDraft::Choice(chosen));
        }
        (_, Some(ValueDraft::Kept(value))) => {
            response = Some(ui.monospace(describe(&value)));
        }
        (_, None) => {}
        _ => {}
    }
    FieldOutput { written, response }
}

/// A value in the words a person reads, for the rows the card cannot edit yet.
fn describe(value: &PropertyValue) -> String {
    match value {
        PropertyValue::Length(length) => format!("{} mm", length.millimetres_f64()),
        PropertyValue::Count(count) => format!("{count}"),
        PropertyValue::Money(price) => {
            format!("{} {}", price.currency().format_money(price.value()), price.currency().code())
        }
        PropertyValue::Text(text) => text.clone(),
        PropertyValue::Enum(slug) => slug.clone(),
        PropertyValue::Rule(rule) => rule.clone(),
        PropertyValue::Number(number) => format!("{number}"),
        PropertyValue::Bool(flag) => format!("{flag}"),
        PropertyValue::Asset(asset) => format!("{} · {}", asset.path(), asset.hash()),
        PropertyValue::Set(values) => values.iter().map(describe).collect::<Vec<_>>().join(", "),
        PropertyValue::Ref(id) => format!("{id}"),
        PropertyValue::Date(date) => format!("{date:?}"),
        PropertyValue::Color(rgb) => format!("{} {} {}", rgb.red, rgb.green, rgb.blue),
    }
}

/// A small visual swatch: the fill colour and the initial letter when no colour is known.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SwatchVisual {
    fill: Option<egui::Color32>,
    initial: Option<String>,
}

/// The columns the table draws for the active kind, or the mixed set when no kind is chosen.
fn table_columns(catalogue: &Catalogue, active: Option<&catalog::Kind>, narrow: bool) -> Vec<CatalogueColumn> {
    let mut columns = vec![CatalogueColumn::Name];
    if let Some(kind) = active {
        let sheet = kind.has(catalog::Trait::Sheet);
        let banded = kind.has(catalog::Trait::Banded) && !sheet;
        let linear = kind.has(catalog::Trait::Linear);
        let appearance = sheet || banded || linear;
        let has = |slug: &str| kind_accepts_slug(catalogue, kind, slug);
        if narrow {
            let key = if sheet && has("sheet-length") && has("sheet-width") {
                CatalogueColumn::SheetSize
            } else if has("thickness") {
                CatalogueColumn::Thickness
            } else {
                CatalogueColumn::Dimensions
            };
            columns.push(key);
            if has("price") || kind_has_overlays(catalogue, Some(kind.code())) {
                columns.push(CatalogueColumn::Price);
            }
            if has("article") {
                columns.push(CatalogueColumn::Article);
            } else {
                columns.push(CatalogueColumn::Kind);
            }
        } else {
            columns.push(CatalogueColumn::Kind);
            if has("article") {
                columns.push(CatalogueColumn::Article);
            }
            if appearance && has("color") {
                columns.push(CatalogueColumn::Decor);
            }
            if has("thickness") {
                columns.push(CatalogueColumn::Thickness);
            }
            if has("sheet-length") && has("sheet-width") {
                columns.push(CatalogueColumn::SheetSize);
            }
            if [
                "length",
                "width",
                "depth",
                "extension",
                "diameter",
                "kerf",
                "cutting-length",
                "point-angle",
                "cut-multiple",
            ]
            .iter()
            .any(|slug| has(slug))
            {
                columns.push(CatalogueColumn::Dimensions);
            }
            if has("price") || kind_has_overlays(catalogue, Some(kind.code())) {
                columns.push(CatalogueColumn::Price);
            }
            if kind_has_overlays(catalogue, Some(kind.code())) {
                columns.push(CatalogueColumn::SupplierStock);
            }
            columns.push(CatalogueColumn::Folder);
            columns.push(CatalogueColumn::Archived);
        }
    } else if narrow {
        columns.push(CatalogueColumn::Size);
        columns.push(CatalogueColumn::Price);
        columns.push(CatalogueColumn::Kind);
    } else {
        columns.push(CatalogueColumn::Kind);
        columns.push(CatalogueColumn::Size);
        columns.push(CatalogueColumn::Price);
        if kind_has_overlays(catalogue, None) {
            columns.push(CatalogueColumn::SupplierStock);
        }
        columns.push(CatalogueColumn::Folder);
        columns.push(CatalogueColumn::Archived);
    }
    columns
}

/// The relative width, minimum and maximum of one column, in points.
fn column_width(column: CatalogueColumn) -> (f32, f32, f32) {
    match column {
        CatalogueColumn::Name => (0.20, 50.0, 180.0),
        CatalogueColumn::Kind => (0.12, 34.0, 100.0),
        CatalogueColumn::Article => (0.10, 34.0, 90.0),
        CatalogueColumn::Decor => (0.09, 30.0, 80.0),
        CatalogueColumn::Thickness => (0.13, 34.0, 100.0),
        CatalogueColumn::SheetSize => (0.16, 44.0, 130.0),
        CatalogueColumn::Dimensions => (0.22, 44.0, 170.0),
        CatalogueColumn::Size => (0.22, 44.0, 150.0),
        CatalogueColumn::Price => (0.17, 44.0, 130.0),
        CatalogueColumn::SupplierStock => (0.16, 40.0, 140.0),
        CatalogueColumn::Folder => (0.08, 26.0, 80.0),
        CatalogueColumn::Archived => (0.09, 20.0, 70.0),
    }
}

/// The relative width of one of the four priority columns at 720 px.
fn narrow_column_width(column: CatalogueColumn) -> f32 {
    match column {
        CatalogueColumn::Name => 0.28,
        CatalogueColumn::Price => 0.22,
        CatalogueColumn::Kind | CatalogueColumn::Article => 0.20,
        _ => 0.30,
    }
}

/// The property code a kind accepts under `slug`, when it accepts one.
fn property_code_for_kind(catalogue: &Catalogue, kind: &catalog::Kind, slug: &str) -> Option<PropertyCode> {
    let wanted = Slug::new(slug).ok()?;
    kind.accepts()
        .iter()
        .copied()
        .find(|code| catalogue.properties().get(*code).is_some_and(|row| row.slug() == &wanted))
}

/// Whether a kind accepts a property named by `slug`.
fn kind_accepts_slug(catalogue: &Catalogue, kind: &catalog::Kind, slug: &str) -> bool {
    property_code_for_kind(catalogue, kind, slug).is_some()
}

/// Whether any overlay names a record of `kind`, or any record when `kind` is `None`.
fn kind_has_overlays(catalogue: &Catalogue, kind: Option<KindCode>) -> bool {
    for overlay in catalogue.overlays() {
        let named = |id: ItemId| kind.is_none_or(|kind| catalogue.item(id).is_some_and(|item| item.kind() == kind));
        match overlay {
            catalog::Overlay::Stock(stock) => {
                if stock.rows().any(|(id, _)| named(id)) {
                    return true;
                }
            }
            catalog::Overlay::Prices(prices) => {
                if prices.rows().any(|(id, _)| named(id)) {
                    return true;
                }
            }
            catalog::Overlay::Variants(_) => {}
        }
    }
    false
}

/// A property value in the compact words a table cell and a card read.
fn property_value_text(catalogue: &Catalogue, row: &Property, value: &PropertyValue) -> String {
    match (row.ty(), value) {
        (PropertyType::Number { unit, .. }, PropertyValue::Number(number)) => {
            let unit_row = catalogue.units().by_slug(unit.as_str());
            let shown_number = shown(*number, unit_row);
            let unit_name = unit_row.map_or(unit.as_str(), |row| row.slug().as_str());
            format!("{} {}", number_text(shown_number), unit_name)
        }
        _ => describe(value),
    }
}

/// The compact dimensions of a record: its accepted length, section and tool facts in a row.
fn dimensions_text(catalogue: &Catalogue, item: &NomenclatureItem, lang: Lang) -> String {
    const SLUGS: [&str; 9] =
        ["length", "width", "depth", "extension", "diameter", "kerf", "cutting-length", "point-angle", "cut-multiple"];
    let Some(kind) = catalogue.kinds().get(item.kind()) else { return String::new() };
    let mut parts = Vec::new();
    for slug in SLUGS {
        let Some(code) = property_code_for_kind(catalogue, kind, slug) else { continue };
        let Some(value) = item.prop(code) else { continue };
        let Some(row) = catalogue.properties().get(code) else { continue };
        let label = property_label(row.slug().as_str(), row.label(), lang);
        parts.push(format!("{label} {}", property_value_text(catalogue, row, value)));
    }
    parts.join(" · ")
}

/// The sheet size a board is bought in, `2800 × 2070 mm`.
fn sheet_size_text(catalogue: &Catalogue, item: &NomenclatureItem) -> String {
    let length = property_of(catalogue, item, catalog::SHEET_LENGTH_SLUG);
    let width = property_of(catalogue, item, catalog::SHEET_WIDTH_SLUG);
    match (length, width) {
        (Some(PropertyValue::Length(length)), Some(PropertyValue::Length(width))) => {
            format!("{} × {} mm", number_text(length.millimetres_f64()), number_text(width.millimetres_f64()))
        }
        _ => String::new(),
    }
}

/// A key size cell chosen for a mixed-kind table row.
fn size_text(catalogue: &Catalogue, item: &NomenclatureItem, lang: Lang) -> String {
    let Some(kind) = catalogue.kinds().get(item.kind()) else { return String::new() };
    if kind.has(catalog::Trait::Sheet) {
        let thickness = property_of(catalogue, item, catalog::THICKNESS_SLUG).and_then(|value| match value {
            PropertyValue::Length(length) => Some(length.to_string()),
            _ => None,
        });
        let sheet = sheet_size_text(catalogue, item);
        return match (thickness, sheet.is_empty()) {
            (Some(thickness), false) => format!("{thickness} · {sheet}"),
            (Some(thickness), true) => thickness,
            (None, false) => sheet,
            (None, true) => String::new(),
        };
    }
    if let Some(value) = property_of(catalogue, item, catalog::THICKNESS_SLUG)
        && let PropertyValue::Length(length) = value
    {
        return length.to_string();
    }
    dimensions_text(catalogue, item, lang)
}

/// The localized word for what one price buys.
fn price_unit_label(unit: catalog::PriceUnit, lang: Lang) -> String {
    match unit {
        catalog::PriceUnit::Sheet => Message::CataloguePriceUnitSheet.text(lang).to_owned(),
        catalog::PriceUnit::Metre => Message::CataloguePriceUnitMetre.text(lang).to_owned(),
        catalog::PriceUnit::Piece => Message::CataloguePriceUnitPiece.text(lang).to_owned(),
        catalog::PriceUnit::Set => Message::CataloguePriceUnitSet.text(lang).to_owned(),
    }
}

/// A price with its currency and the unit its kind buys, for a table cell.
fn price_cell(catalogue: &Catalogue, item: &NomenclatureItem, lang: Lang) -> String {
    catalogue.price(item).map_or_else(String::new, |view| {
        format!(
            "{} {} / {}",
            view.price.currency().format_money(view.price.value()),
            view.price.currency().code(),
            price_unit_label(view.unit, lang)
        )
    })
}

/// The freshness sentence of a measured date, when the shell supplied the rule.
fn freshness_text(freshness: catalog::Freshness, lang: Lang) -> String {
    match freshness {
        catalog::Freshness::Stale { days, limit_days } => Message::PriceExpired.with(lang, [days, limit_days]),
        catalog::Freshness::Fresh { days } => Message::PriceFresh.with(lang, [days]),
        catalog::Freshness::Undated => Message::PriceUndated.text(lang).to_owned(),
    }
}

/// The compact supplier, stock and freshness summary for one table cell.
fn supplier_stock_text(
    catalogue: &Catalogue,
    item: &NomenclatureItem,
    preferred: Option<&str>,
    aging: PriceAging,
    lang: Lang,
) -> String {
    let mut quotes: Vec<&catalog::Quote> = catalogue.quotes(item.id()).collect();
    let mut stocks: Vec<&catalog::OnHand> = catalogue.stocks(item.id()).collect();
    if quotes.is_empty() && stocks.is_empty() {
        return String::new();
    }
    let rank = |source: &str| if Some(source) == preferred { 0 } else { 1 };
    quotes.sort_by_key(|quote| (rank(quote.source().as_str()), quote.source().as_str().to_owned()));
    stocks.sort_by_key(|stock| (rank(stock.source().as_str()), stock.source().as_str().to_owned()));
    let mut lines = Vec::new();
    for quote in quotes {
        let mut line = format!(
            "{} · {} {}",
            quote.source().as_str(),
            quote.currency().format_money(quote.amount()),
            quote.currency().code()
        );
        if let Some(freshness) = aging.freshness_of_date(quote.date()) {
            line.push_str(" · ");
            line.push_str(&freshness_text(freshness, lang));
        }
        lines.push(line);
    }
    for stock in stocks {
        let mut line = format!("{} · {}", stock.source().as_str(), stock.count());
        if let Some(freshness) = aging.freshness_of_date(stock.date()) {
            line.push_str(" · ");
            line.push_str(&freshness_text(freshness, lang));
        }
        lines.push(line);
    }
    lines.join("; ")
}

/// A form for adding or editing one supplier quote or stock count.
fn show_overlay_form(
    ui: &mut Ui,
    form: &mut OverlayEdit,
    systems: &[(String, String)],
    lang: Lang,
) -> OverlayFormAction {
    let quote = form.kind == OverlayEditKind::Quote;
    let selected_source = systems
        .iter()
        .find(|(id, _)| id == &form.source)
        .map_or_else(|| form.source.clone(), |(_, label)| label.clone());
    ui.horizontal(|ui| {
        card_label(ui, Message::CatalogueOverlaySource.text(lang), true);
        egui::ComboBox::from_id_salt("catalogue-overlay-source").selected_text(selected_source).show_ui(ui, |ui| {
            for (id, label) in systems {
                if ui.selectable_label(form.source == *id, label.as_str()).clicked() {
                    form.source = id.clone();
                    form.errors.remove(&OverlayField::Source);
                }
            }
        });
    });
    if let Some(error) = form.errors.get(&OverlayField::Source) {
        wrapped_error(ui, error);
    }
    if quote {
        ui.horizontal(|ui| {
            card_label(ui, Message::CatalogueOverlayAmount.text(lang), true);
            let decimals = catalog::Currency::for_code(form.currency.trim()).map(|c| c.decimals()).unwrap_or(2);
            let max = catalog::Currency::for_code(form.currency.trim())
                .map(|currency| u64::MAX as f64 / f64::from(currency.minor_scale()))
                .unwrap_or(1.0e12);
            let outcome = Scrub::new(&mut form.amount)
                .decimals(decimals)
                .width(80.0)
                .range(0.0..=max)
                .policy(CommitPolicy::Live)
                .show(ui);
            if outcome.commit {
                form.errors.remove(&OverlayField::Amount);
            }
        });
        if let Some(error) = form.errors.get(&OverlayField::Amount) {
            wrapped_error(ui, error);
        }
        ui.horizontal(|ui| {
            card_label(ui, Message::CatalogueOverlayCurrency.text(lang), true);
            let response = ui.add(TextEdit::singleline(&mut form.currency).desired_width(48.0));
            if response.changed() {
                form.errors.remove(&OverlayField::Currency);
            }
        });
        if let Some(error) = form.errors.get(&OverlayField::Currency) {
            wrapped_error(ui, error);
        }
    } else {
        ui.horizontal(|ui| {
            card_label(ui, Message::CatalogueOverlayCount.text(lang), true);
            let outcome = Scrub::new(&mut form.count)
                .decimals(0)
                .width(80.0)
                .range(0.0..=9.0e15)
                .policy(CommitPolicy::Live)
                .show(ui);
            if outcome.commit {
                form.errors.remove(&OverlayField::Count);
            }
        });
        if let Some(error) = form.errors.get(&OverlayField::Count) {
            wrapped_error(ui, error);
        }
    }
    ui.horizontal(|ui| {
        card_label(ui, Message::CatalogueOverlayDate.text(lang), true);
        let response = ui.add(
            TextEdit::singleline(&mut form.date)
                .desired_width(84.0)
                .hint_text(Message::CatalogueOverlayDateHint.text(lang)),
        );
        if response.changed() {
            form.errors.remove(&OverlayField::Date);
        }
    });
    if let Some(error) = form.errors.get(&OverlayField::Date) {
        wrapped_error(ui, error);
    }
    wrapped_small(ui, Message::CatalogueOverlayListNote.text(lang));
    if quote {
        wrapped_small(ui, Message::CatalogueOverlayCsvNote.text(lang));
    }
    let mut action = OverlayFormAction::None;
    ui.horizontal(|ui| {
        if ui.button(Message::CatalogueSave.text(lang)).clicked() {
            action = OverlayFormAction::Save;
        }
        if ui.button(Message::Cancel.text(lang)).clicked() {
            action = OverlayFormAction::Cancel;
        }
    });
    action
}

/// The quote form for `quote`, or a new quote form for `item`.
fn quote_edit_form(
    catalogue: &Catalogue,
    item: &NomenclatureItem,
    quote: Option<&catalog::Quote>,
    aging: PriceAging,
) -> OverlayEdit {
    let systems: Vec<String> = catalogue.systems().iter().map(|s| s.id().as_str().to_owned()).collect();
    let (overlay, source, amount, currency, date) = match quote {
        Some(quote) => (
            Some(quote.overlay().to_owned()),
            quote.source().as_str().to_owned(),
            quote.currency().major(quote.amount()),
            quote.currency().code().to_owned(),
            quote.date().iso(),
        ),
        None => (
            None,
            systems.first().cloned().unwrap_or_default(),
            0.0,
            catalogue
                .price(item)
                .map(|view| view.currency().code().to_owned())
                .or_else(|| catalogue.currency().map(|currency| currency.code().to_owned()))
                .unwrap_or_default(),
            aging.today.map(catalog::Date::iso).unwrap_or_default(),
        ),
    };
    OverlayEdit {
        kind: OverlayEditKind::Quote,
        item: item.id(),
        overlay,
        source,
        amount,
        currency,
        date,
        count: 0.0,
        errors: BTreeMap::new(),
        scroll_error: false,
    }
}

/// The stock form for `stock`, or a new stock form for `item`.
fn stock_edit_form(
    catalogue: &Catalogue,
    item: &NomenclatureItem,
    stock: Option<&catalog::OnHand>,
    aging: PriceAging,
) -> OverlayEdit {
    let systems: Vec<String> = catalogue.systems().iter().map(|s| s.id().as_str().to_owned()).collect();
    let (overlay, source, count, date) = match stock {
        Some(stock) => (
            Some(stock.overlay().to_owned()),
            stock.source().as_str().to_owned(),
            stock.count() as f64,
            stock.date().iso(),
        ),
        None => (
            None,
            systems.first().cloned().unwrap_or_default(),
            0.0,
            aging.today.map(catalog::Date::iso).unwrap_or_default(),
        ),
    };
    OverlayEdit {
        kind: OverlayEditKind::Stock,
        item: item.id(),
        overlay,
        source,
        amount: 0.0,
        currency: String::new(),
        date,
        count,
        errors: BTreeMap::new(),
        scroll_error: false,
    }
}

/// A known decor word as an RGB colour, or `None` when the value names an unknown colour.
pub(crate) fn decor_colour(text: &str) -> Option<[u8; 3]> {
    let lower = text.to_lowercase();
    let has = |word: &str| lower.contains(word);
    if has("white") || has("бел") {
        Some([235, 233, 226])
    } else if has("black") || has("черн") {
        Some([38, 38, 42])
    } else if has("oak") || has("дуб") {
        Some([176, 128, 72])
    } else if has("walnut") || has("орех") {
        Some([99, 68, 46])
    } else if has("beech") || has("бук") {
        Some([203, 158, 105])
    } else if has("raw") || has("сыр") {
        Some([198, 178, 144])
    } else if has("grey") || has("gray") || has("сер") {
        Some([132, 134, 136])
    } else if has("red") || has("красн") {
        Some([170, 55, 45])
    } else if has("blue") || has("син") {
        Some([62, 92, 162])
    } else if has("green") || has("зелен") {
        Some([70, 132, 76])
    } else if has("yellow") || has("желт") {
        Some([212, 182, 70])
    } else {
        None
    }
}

/// The swatch fill and initial of a record, from its render material or its decor.
fn swatch_visual(
    _ui: &Ui,
    materials: &materials::Catalog,
    appearance: Option<Appearance>,
    decor: Option<&str>,
    decor_rgb: Option<[u8; 3]>,
    fallback_name: &str,
) -> SwatchVisual {
    if let Some(base) = appearance.and_then(|appearance| materials::MaterialId::new(appearance.base().get()))
        && let Some(material) = materials.get(base)
        && let Some(base) = material.base()
    {
        let channels = base.colour();
        let to_byte = |value: f32| (value.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
        return SwatchVisual {
            fill: Some(egui::Color32::from_rgb(to_byte(channels[0]), to_byte(channels[1]), to_byte(channels[2]))),
            initial: None,
        };
    }
    if let Some([red, green, blue]) = decor_rgb {
        return SwatchVisual { fill: Some(egui::Color32::from_rgb(red, green, blue)), initial: None };
    }
    if let Some(text) = decor {
        if let Some([red, green, blue]) = decor_colour(text) {
            return SwatchVisual { fill: Some(egui::Color32::from_rgb(red, green, blue)), initial: None };
        }
        let initial = text.chars().find(|letter| letter.is_alphanumeric()).map(|letter| {
            let mut upper = letter.to_uppercase();
            upper.next().map_or_else(String::new, |letter| letter.to_string())
        });
        return SwatchVisual { fill: None, initial };
    }
    let initial = fallback_name.chars().find(|letter| letter.is_alphanumeric()).map(|letter| {
        let mut upper = letter.to_uppercase();
        upper.next().map_or_else(String::new, |letter| letter.to_string())
    });
    SwatchVisual { fill: None, initial }
}

/// The swatch of a stored record.
fn item_swatch(catalogue: &Catalogue, materials: &materials::Catalog, item: &NomenclatureItem) -> SwatchVisual {
    let decor = property_of(catalogue, item, catalog::COLOR_SLUG).and_then(|value| match value {
        PropertyValue::Text(text) => Some(text.as_str()),
        _ => None,
    });
    let decor_rgb = property_of(catalogue, item, catalog::COLOR_SLUG).and_then(|value| match value {
        PropertyValue::Color(rgb) => Some([rgb.red, rgb.green, rgb.blue]),
        _ => None,
    });
    if let Some(base) = item.appearance().and_then(|appearance| materials::MaterialId::new(appearance.base().get()))
        && let Some(material) = materials.get(base)
        && let Some(base) = material.base()
    {
        let channels = base.colour();
        let to_byte = |value: f32| (value.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
        return SwatchVisual {
            fill: Some(egui::Color32::from_rgb(to_byte(channels[0]), to_byte(channels[1]), to_byte(channels[2]))),
            initial: None,
        };
    }
    if let Some([red, green, blue]) = decor_rgb {
        return SwatchVisual { fill: Some(egui::Color32::from_rgb(red, green, blue)), initial: None };
    }
    if let Some(text) = decor
        && let Some([red, green, blue]) = decor_colour(text)
    {
        return SwatchVisual { fill: Some(egui::Color32::from_rgb(red, green, blue)), initial: None };
    }
    let source = decor.unwrap_or(item.name());
    let initial = source.chars().find(|letter| letter.is_alphanumeric()).map(|letter| {
        let mut upper = letter.to_uppercase();
        upper.next().map_or_else(String::new, |letter| letter.to_string())
    });
    SwatchVisual { fill: None, initial }
}

/// Draws one small swatch chip and answers its response.
fn draw_swatch(ui: &mut Ui, visual: &SwatchVisual) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let fill = visual.fill.unwrap_or_else(|| theme::control(ui));
    painter.rect_filled(rect, egui::CornerRadius::same(theme::RADIUS), fill);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(theme::RADIUS),
        egui::Stroke::new(1.0, theme::line(ui)),
        egui::StrokeKind::Inside,
    );
    if let Some(initial) = &visual.initial {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initial,
            egui::FontId::proportional(10.0),
            theme::text_dim(ui),
        );
    }
    response
}

/// The swatch of the open draft (its unsaved decor and render appearance).
fn draft_swatch(ui: &Ui, catalogue: &Catalogue, materials: &materials::Catalog, draft: &Draft) -> SwatchVisual {
    let kind = catalogue.kinds().get(draft.kind);
    let code = kind.and_then(|kind| property_code_for_kind(catalogue, kind, catalog::COLOR_SLUG));
    let value = code.and_then(|code| draft.values.get(&code));
    let decor = value.and_then(|value| match value {
        ValueDraft::Text(text) | ValueDraft::Choice(text) => Some(text.as_str()),
        ValueDraft::Kept(PropertyValue::Text(text)) => Some(text.as_str()),
        _ => None,
    });
    let decor_rgb = value.and_then(|value| match value {
        ValueDraft::Kept(PropertyValue::Color(rgb)) => Some([rgb.red, rgb.green, rgb.blue]),
        _ => None,
    });
    swatch_visual(ui, materials, draft.render_material, decor, decor_rgb, &draft.name)
}

/// What one row of the table says in one column, with the preferred source and price aging.
fn cell_in(
    catalogue: &Catalogue,
    item: &NomenclatureItem,
    column: CatalogueColumn,
    lang: Lang,
    preferred: Option<&str>,
    aging: PriceAging,
) -> String {
    match column {
        CatalogueColumn::Name => item.name().to_owned(),
        CatalogueColumn::Kind => catalogue
            .kinds()
            .get(item.kind())
            .map_or_else(String::new, |kind| kind_label(kind.slug().as_str(), kind.label(), lang)),
        CatalogueColumn::Article => {
            property_of(catalogue, item, "article").map_or_else(String::new, |value| match value {
                PropertyValue::Text(text) => text.clone(),
                _ => String::new(),
            })
        }
        CatalogueColumn::Decor => {
            property_of(catalogue, item, catalog::COLOR_SLUG).map_or_else(String::new, |value| match value {
                PropertyValue::Text(text) => text.clone(),
                _ => String::new(),
            })
        }
        CatalogueColumn::Thickness => {
            property_of(catalogue, item, catalog::THICKNESS_SLUG).map_or_else(String::new, |value| match value {
                PropertyValue::Length(length) => length.to_string(),
                _ => String::new(),
            })
        }
        CatalogueColumn::SheetSize => sheet_size_text(catalogue, item),
        CatalogueColumn::Dimensions => dimensions_text(catalogue, item, lang),
        CatalogueColumn::Size => size_text(catalogue, item, lang),
        CatalogueColumn::SupplierStock => supplier_stock_text(catalogue, item, preferred, aging, lang),
        CatalogueColumn::Price => price_cell(catalogue, item, lang),
        CatalogueColumn::Folder => item
            .folder()
            .and_then(|code| catalogue.folders().get(code))
            .map_or_else(|| Message::CatalogueUnfiled.text(lang).to_owned(), |folder| folder.label().to_owned()),
        // A retired record says so with one mark, because the column holds no sentence.
        CatalogueColumn::Archived => {
            if item.is_archived() {
                "\u{00b7}".to_owned()
            } else {
                String::new()
            }
        }
    }
}

/// What one row of the table says in one column, without overlays' preference.
#[cfg(test)]
fn cell(catalogue: &Catalogue, item: &NomenclatureItem, column: CatalogueColumn, lang: Lang) -> String {
    cell_in(catalogue, item, column, lang, None, PriceAging::default())
}

/// The value a record carries in the property with `slug`, when the directory declares it.
fn property_of<'a>(catalogue: &Catalogue, item: &'a NomenclatureItem, slug: &str) -> Option<&'a PropertyValue> {
    let code = catalogue.properties().by_slug(slug)?.code();
    item.prop(code)
}

/// The word a column's header carries.
fn column_label(column: CatalogueColumn, lang: Lang) -> String {
    match column {
        CatalogueColumn::Name => Message::CatalogueName.text(lang).to_owned(),
        CatalogueColumn::Kind => Message::CatalogueKind.text(lang).to_owned(),
        CatalogueColumn::Article => Message::CatalogueArticle.text(lang).to_owned(),
        CatalogueColumn::Decor => Message::CatalogueDecor.text(lang).to_owned(),
        CatalogueColumn::Thickness => Message::CatalogueThickness.text(lang).to_owned(),
        CatalogueColumn::SheetSize => Message::CatalogueSheetSize.text(lang).to_owned(),
        CatalogueColumn::Dimensions => Message::CatalogueDimensions.text(lang).to_owned(),
        CatalogueColumn::Size => Message::CatalogueSize.text(lang).to_owned(),
        CatalogueColumn::SupplierStock => Message::CatalogueSupplierStock.text(lang).to_owned(),
        CatalogueColumn::Price => Message::CataloguePriceColumn.text(lang).to_owned(),
        CatalogueColumn::Folder => Message::CatalogueFolder.text(lang).to_owned(),
        CatalogueColumn::Archived => Message::CatalogueArchived.text(lang).to_owned(),
    }
}

pub(crate) fn kind_label(slug: &str, label: &str, lang: Lang) -> String {
    let word = match slug {
        "sheet-material" => Message::KindSheetMaterial,
        "chipboard" => Message::KindChipboard,
        "mdf" => Message::KindMdf,
        "hdf" => Message::KindHdf,
        "glass" => Message::KindGlass,
        "edge-banding" => Message::KindEdgeBanding,
        "fastener" => Message::KindFastener,
        "drill" => Message::KindDrill,
        "saw-blade" => Message::KindSawBlade,
        "router-bit" => Message::KindRouterBit,
        "bar" => Message::KindBar,
        "profile" => Message::KindProfile,
        "component" => Message::KindComponent,
        "assembly" => Message::KindAssembly,
        _ => return label.to_owned(),
    };
    word.text(lang).to_owned()
}

/// The word a property is drawn with, under the same rule as [`kind_label`].
pub(crate) fn property_label(slug: &str, label: &str, lang: Lang) -> String {
    let word = match slug {
        "thickness" => Message::PropertyThickness,
        "width" => Message::PropertyWidth,
        "length" => Message::PropertyLength,
        "depth" => Message::PropertyDepth,
        "diameter" => Message::PropertyDiameter,
        "kerf" => Message::PropertyKerf,
        "cut-multiple" => Message::PropertyCutMultiple,
        "cutting-length" => Message::PropertyCuttingLength,
        "point-angle" => Message::PropertyPointAngle,
        "layout-rule" => Message::PropertyLayoutRule,
        "color" => Message::PropertyDecor,
        "sheet-length" => Message::PropertySheetLength,
        "sheet-width" => Message::PropertySheetWidth,
        "material" => Message::PropertyMadeOf,
        "group" => Message::PropertyStockGroup,
        "price" => Message::PropertyPrice,
        "article" => Message::PropertyArticle,
        "extension" => Message::PropertyExtension,
        "density" => Message::PropertyDensity,
        "textured" => Message::PropertyTextured,
        "emission" => Message::PropertyEmission,
        _ => return label.to_owned(),
    };
    word.text(lang).to_owned()
}

/// What a property's value is, in the interface's language, with the range it allows.
fn type_name(ty: &PropertyType, lang: Lang, unit: Option<&Unit>) -> String {
    match ty {
        PropertyType::Length { min, max } => {
            Message::TypeLength.with(lang, [min.millimetres_f64(), max.millimetres_f64()])
        }
        PropertyType::Count { max } => Message::TypeCount.with(lang, [max]),
        PropertyType::Money => Message::TypePrice.text(lang).to_owned(),
        PropertyType::Text { max_chars } => Message::TypeText.with(lang, [max_chars]),
        PropertyType::Enum(options) => Message::TypeOneOf.with(lang, [options.join(", ")]),
        PropertyType::Ref => Message::TypeAnotherItem.text(lang).to_owned(),
        PropertyType::Rule { .. } => Message::TypeRule.text(lang).to_owned(),
        PropertyType::Date => Message::TypeDate.text(lang).to_owned(),
        PropertyType::Color => Message::TypeColour.text(lang).to_owned(),
        PropertyType::Number { unit: row, min, max } => {
            let scale = unit.map_or(1.0, |unit| f64::from(unit.scale()));
            Message::TypeNumber
                .with(lang, [(*min as f64 / scale).to_string(), (*max as f64 / scale).to_string(), row.to_string()])
        }
        PropertyType::Bool => Message::TypeFlag.text(lang).to_owned(),
        PropertyType::Asset => Message::TypeFile.text(lang).to_owned(),
    }
}

/// A slug derived from a name: letters and digits, everything else a dash.
fn slug_of(name: &str) -> String {
    let mut slug = String::new();
    for letter in name.chars() {
        if letter.is_ascii_alphanumeric() {
            slug.push(letter.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

/// One heading of the directory, with how many rows it holds.
fn registry_section(ui: &mut Ui, title: Message, lang: Lang, count: usize) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.strong(title.text(lang));
        ui.small(count.to_string());
    });
}

/// A rule family in the interface's language.
fn family_name(family: RuleFamily, lang: Lang) -> String {
    match family {
        RuleFamily::Fastener => Message::CatalogueFamilyFastener.text(lang),
        RuleFamily::Hardware => Message::CatalogueFamilyHardware.text(lang),
    }
    .to_owned()
}

/// The owner of a rule table in the interface's language.
fn owner_name(owner: &RuleOwner, lang: Lang) -> String {
    match owner {
        RuleOwner::Standard => Message::CatalogueRuleStandard.text(lang).to_owned(),
        RuleOwner::Item(id) => Message::CatalogueRuleOfItem.with(lang, [id]),
        RuleOwner::Prototype(slug) => Message::CatalogueRuleOfPrototype.with(lang, [slug]),
    }
}

/// What an axis's values are read as, in the interface's language.
fn axis_type_name(ty: AxisType, lang: Lang) -> String {
    match ty {
        AxisType::Length => Message::CatalogueTypeLength.text(lang),
        AxisType::Number => Message::CatalogueTypeNumber.text(lang),
        AxisType::Slug => Message::CatalogueTypeSlug.text(lang),
    }
    .to_owned()
}

/// What a result field carries, in the interface's language.
fn field_type_name(ty: FieldType, lang: Lang) -> String {
    match ty {
        FieldType::Length => Message::CatalogueTypeLength.text(lang),
        FieldType::Number => Message::CatalogueTypeNumber.text(lang),
        FieldType::Count => Message::CatalogueTypeCount.text(lang),
        FieldType::Slug => Message::CatalogueTypeSlug.text(lang),
        FieldType::Item => Message::CatalogueTypeItem.text(lang),
        FieldType::Positions => Message::CatalogueTypePositions.text(lang),
    }
    .to_owned()
}

/// How an axis's domain is authored, in the interface's language.
fn domain_name(domain: Domain, lang: Lang) -> String {
    match domain {
        Domain::Values => Message::CatalogueDomainValues.text(lang),
        Domain::Steps => Message::CatalogueDomainSteps.text(lang),
        Domain::Range => Message::CatalogueDomainRange.text(lang),
    }
    .to_owned()
}

/// A number as a person reads it: no trailing zeros, no dot left behind.
fn number_text(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let mut text = format!("{value:.3}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

/// The parts of a comma-separated list, trimmed, without the blanks.
fn split_list(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|part| !part.is_empty())
}

/// Millimetres as the integer micrometres every length is stored in.
fn micrometres(millimetres: f64) -> i64 {
    if !millimetres.is_finite() {
        return 0;
    }
    let value = (millimetres * 1_000.0).round().clamp(i64::MIN as f64, i64::MAX as f64);
    value as i64
}

/// One value of an axis, read as the type the axis declares.
fn parse_axis_value(ty: AxisType, text: &str) -> Result<AxisValue, String> {
    match ty {
        AxisType::Length => Length::parse_millimetres(text).map(AxisValue::Length).map_err(|error| error.to_string()),
        AxisType::Number => {
            text.parse::<i64>().map(AxisValue::Number).map_err(|_| format!("`{text}` is not a whole number"))
        }
        AxisType::Slug => Slug::new(text).map(AxisValue::Slug).map_err(|error| error.to_string()),
    }
}

/// The value of a number axis at `number`, as the type it is read in.
fn number_axis_value(ty: AxisType, number: i64) -> AxisValue {
    match ty {
        AxisType::Length => AxisValue::Length(Length::from_micrometres(number)),
        AxisType::Number | AxisType::Slug => AxisValue::Number(number),
    }
}

/// The number behind an axis value, when it has one.
fn axis_value_number(value: &AxisValue) -> Option<i64> {
    match value {
        AxisValue::Length(length) => Some(length.micrometres()),
        AxisValue::Number(number) => Some(*number),
        AxisValue::Slug(_) => None,
    }
}

/// One value of an axis, in the unit the field shows it in.
fn shown_axis_value(value: &AxisValue) -> String {
    match value {
        AxisValue::Length(length) => number_text(length.millimetres_f64()),
        AxisValue::Number(number) => number.to_string(),
        AxisValue::Slug(slug) => slug.to_string(),
    }
}

/// The positions an axis names once its domain is read.
///
/// A grid of a million positions is a length, not a list: the window holds what the axis *is* and
/// asks it for the value at an index, so an axis too wide for a table costs nothing to refuse.
enum Positions {
    /// A closed list, in the axis's own order.
    Listed(Vec<AxisValue>),
    /// A grid, `min`, `min + step`, … and how many positions it holds.
    Steps { ty: AxisType, min: i64, step: i64, count: usize },
    /// A continuous interval, `min..max`, tiled by bands of `step`: a cell spans `[min, min+step)`,
    /// `[min+step, min+2*step)`, … and the last band ends on the range's own end.
    Range { ty: AxisType, min: i64, max: i64, step: i64 },
}

impl Positions {
    /// How many positions the axis holds.
    fn count(&self) -> usize {
        match self {
            Self::Listed(values) => values.len(),
            Self::Steps { count, .. } => *count,
            Self::Range { min, max, step, .. } => {
                if *step <= 0 {
                    return usize::MAX;
                }
                let span = usize::try_from(max.saturating_sub(*min)).unwrap_or(usize::MAX);
                span.div_ceil(*step as usize)
            }
        }
    }

    /// The value at `at`.
    fn value(&self, at: usize) -> Option<AxisValue> {
        match self {
            Self::Listed(values) => values.get(at).cloned(),
            Self::Steps { ty, min, step, count } => {
                if at >= *count {
                    return None;
                }
                let offset = i64::try_from(at).ok()?.saturating_mul(*step);
                Some(number_axis_value(*ty, min.saturating_add(offset)))
            }
            Self::Range { ty, min, step, .. } => {
                let offset = i64::try_from(at).ok()?.saturating_mul(*step);
                Some(number_axis_value(*ty, min.saturating_add(offset)))
            }
        }
    }

    /// The key a cell at `at` writes: a value, or a span when the axis is a continuous range.
    fn key(&self, at: usize) -> Option<AxisKey> {
        let from = self.value(at)?;
        match self {
            Self::Range { max, step, .. } => {
                let to = axis_value_number(&from)?.saturating_add(*step).min(*max);
                Some(AxisKey::span(from, number_axis_value(self.ty(), to)))
            }
            _ => Some(AxisKey::point(from)),
        }
    }

    /// What the axis's values are read as.
    fn ty(&self) -> AxisType {
        match self {
            Self::Listed(values) => match values.first() {
                Some(AxisValue::Length(_)) => AxisType::Length,
                Some(AxisValue::Slug(_)) => AxisType::Slug,
                _ => AxisType::Number,
            },
            Self::Steps { ty, .. } | Self::Range { ty, .. } => *ty,
        }
    }

    /// The value at `at`, in the words the header and the reader use.
    fn label(&self, at: usize) -> String {
        let Some(from) = self.value(at) else { return String::new() };
        let Self::Range { ty, max, step, .. } = self else {
            return shown_axis_value(&from);
        };
        let Some(number) = axis_value_number(&from) else { return shown_axis_value(&from) };
        let to = number.saturating_add(*step).min(*max);
        format!("{}–{}", shown_axis_value(&from), shown_axis_value(&number_axis_value(*ty, to)))
    }

    /// Where `value` stands on the axis.
    fn index_of(&self, value: &AxisValue) -> Option<usize> {
        match self {
            Self::Listed(values) => values.iter().position(|listed| listed == value),
            Self::Steps { min, step, .. } => {
                let number = axis_value_number(value)?;
                let offset = number.checked_sub(*min)?;
                if *step <= 0 || offset % *step != 0 {
                    return None;
                }
                usize::try_from(offset / *step).ok()
            }
            Self::Range { min, step, .. } => {
                let offset = axis_value_number(value)?.checked_sub(*min)?;
                if *step <= 0 || offset % *step != 0 {
                    return None;
                }
                usize::try_from(offset / *step).ok()
            }
        }
    }
}

/// How many answers the axes name together.
fn combinations(positions: &[Positions]) -> usize {
    positions.iter().fold(1usize, |total, axis| total.saturating_mul(axis.count()))
}

/// Which position of the axis at `at` the `ordinal`-th answer names.
fn component(ordinal: usize, positions: &[Positions], at: usize) -> usize {
    let stride =
        positions.iter().skip(at.saturating_add(1)).fold(1usize, |stride, axis| stride.saturating_mul(axis.count()));
    let count = positions.get(at).map_or(1, Positions::count).max(1);
    (ordinal / stride.max(1)) % count
}

/// How an axis's values are authored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Domain {
    /// A closed list, typed as one line of comma-separated values.
    Values,
    /// A grid whose ends are on it.
    Steps,
    /// A continuous interval.
    Range,
}

/// One axis of the rule being edited, as the form holds it.
#[derive(Clone, Debug)]
struct AxisDraft {
    key: String,
    ty: AxisType,
    domain: Domain,
    /// The closed list, comma separated, in the unit the field shows.
    values: String,
    min: f64,
    max: f64,
    step: f64,
}

impl AxisDraft {
    /// The thickness axis a new fastener rule starts on.
    fn thickness() -> Self {
        Self {
            key: "thickness".to_owned(),
            ty: AxisType::Length,
            domain: Domain::Steps,
            values: String::new(),
            min: 16.0,
            max: 16.0,
            step: 2.0,
        }
    }

    /// An axis the person adds: a closed list of two lengths.
    fn blank() -> Self {
        Self {
            key: "thickness".to_owned(),
            ty: AxisType::Length,
            domain: Domain::Values,
            values: "16, 18".to_owned(),
            min: 0.0,
            max: 0.0,
            step: 1.0,
        }
    }

    /// The axis this draft writes, or the sentence that says why it cannot be one.
    fn to_axis(&self) -> Result<RuleAxis, String> {
        let key = Slug::new(self.key.trim()).map_err(|error| error.to_string())?;
        let domain = match self.domain {
            Domain::Values => {
                let values = split_list(&self.values)
                    .map(|text| parse_axis_value(self.ty, text))
                    .collect::<Result<Vec<_>, _>>()?;
                AxisDomain::Values(values)
            }
            Domain::Steps => {
                if self.ty == AxisType::Slug {
                    return Err(format!("{}: a grid is a quantity; a closed list of words is a list", self.key));
                }
                AxisDomain::Steps {
                    min: axis_number(self.min, self.ty, &self.key)?,
                    max: axis_number(self.max, self.ty, &self.key)?,
                    step: axis_number(self.step, self.ty, &self.key)?,
                }
            }
            Domain::Range => {
                if self.ty == AxisType::Slug {
                    return Err(format!("{}: a range is a quantity; a closed list of words is a list", self.key));
                }
                AxisDomain::Range {
                    min: axis_number(self.min, self.ty, &self.key)?,
                    max: axis_number(self.max, self.ty, &self.key)?,
                }
            }
        };
        Ok(RuleAxis::of(key, self.ty, domain))
    }

    /// The positions the axis names, or the sentence that says why its domain cannot be read.
    fn positions(&self) -> Result<Positions, String> {
        match self.domain {
            Domain::Values => {
                let values = split_list(&self.values)
                    .map(|text| parse_axis_value(self.ty, text))
                    .collect::<Result<Vec<_>, _>>()?;
                if values.is_empty() {
                    return Err(format!("{}: it lists no value", self.key));
                }
                Ok(Positions::Listed(values))
            }
            Domain::Steps => {
                if self.ty == AxisType::Slug {
                    return Err(format!("{}: a grid is a quantity", self.key));
                }
                let min = axis_number(self.min, self.ty, &self.key)?;
                let max = axis_number(self.max, self.ty, &self.key)?;
                let step = axis_number(self.step, self.ty, &self.key)?;
                if step <= 0 {
                    return Err(format!("{}: its step has to be longer than zero", self.key));
                }
                if max < min {
                    return Err(format!("{}: its last position is before its first", self.key));
                }
                if max.saturating_sub(min) % step != 0 {
                    return Err(format!("{}: its last position is not on its step", self.key));
                }
                let count = usize::try_from(max.saturating_sub(min) / step).unwrap_or(usize::MAX).saturating_add(1);
                Ok(Positions::Steps { ty: self.ty, min, step, count })
            }
            Domain::Range => {
                if self.ty == AxisType::Slug {
                    return Err(format!("{}: a range is a quantity", self.key));
                }
                let min = axis_number(self.min, self.ty, &self.key)?;
                let max = axis_number(self.max, self.ty, &self.key)?;
                let step = axis_number(self.step, self.ty, &self.key)?;
                if min >= max {
                    return Err(format!("{}: its range has to end after it starts", self.key));
                }
                if step <= 0 {
                    return Err(format!("{}: its band has to be longer than zero", self.key));
                }
                Ok(Positions::Range { ty: self.ty, min, max, step })
            }
        }
    }

    /// The axis's fields, in the order a person reads them.
    fn show(&mut self, ui: &mut Ui, index: usize, lang: Lang) {
        ui.horizontal(|ui| {
            ui.small(format!("{} {}", index.saturating_add(1), Message::CatalogueAxis.text(lang)));
            ui.add(TextEdit::singleline(&mut self.key).desired_width(90.0));
            let mut ty = self.ty;
            egui::ComboBox::from_id_salt(("rule-axis-ty", index))
                .selected_text(axis_type_name(ty, lang))
                .width(80.0)
                .show_ui(ui, |ui| {
                    for option in [AxisType::Length, AxisType::Number, AxisType::Slug] {
                        ui.selectable_value(&mut ty, option, axis_type_name(option, lang));
                    }
                });
            if ty != self.ty {
                self.ty = ty;
                if ty == AxisType::Slug {
                    self.domain = Domain::Values;
                }
            }
            let mut domain = self.domain;
            egui::ComboBox::from_id_salt(("rule-axis-domain", index))
                .selected_text(domain_name(domain, lang))
                .width(90.0)
                .show_ui(ui, |ui| {
                    for option in [Domain::Values, Domain::Steps, Domain::Range] {
                        if self.ty == AxisType::Slug && option != Domain::Values {
                            continue;
                        }
                        ui.selectable_value(&mut domain, option, domain_name(option, lang));
                    }
                });
            self.domain = domain;
        });
        ui.horizontal(|ui| match self.domain {
            Domain::Values => {
                ui.add(
                    TextEdit::singleline(&mut self.values)
                        .hint_text(Message::CatalogueValueList.text(lang))
                        .desired_width(180.0),
                );
            }
            Domain::Steps => {
                axis_number_box(ui, Message::CatalogueFrom, &mut self.min, self.ty, lang);
                axis_number_box(ui, Message::CatalogueTo, &mut self.max, self.ty, lang);
                axis_number_box(ui, Message::CatalogueStep, &mut self.step, self.ty, lang);
            }
            Domain::Range => {
                axis_number_box(ui, Message::CatalogueFrom, &mut self.min, self.ty, lang);
                axis_number_box(ui, Message::CatalogueTo, &mut self.max, self.ty, lang);
                axis_number_box(ui, Message::CatalogueStep, &mut self.step, self.ty, lang);
            }
        });
    }
}

/// One number of an axis's domain, with its caption and the unit outside the box.
fn axis_number_box(ui: &mut Ui, label: Message, value: &mut f64, ty: AxisType, lang: Lang) {
    ui.small(label.text(lang));
    let unit = if ty == AxisType::Length { "mm" } else { "" };
    let decimals = if ty == AxisType::Length { 1 } else { 0 };
    let _ = Scrub::new(value).decimals(decimals).unit(unit).width(52.0).show(ui);
}

/// A domain's number as the base integer an axis stores.
fn axis_number(value: f64, ty: AxisType, key: &str) -> Result<i64, String> {
    match ty {
        AxisType::Length => Ok(micrometres(value)),
        AxisType::Number => {
            let number = value.round();
            if !number.is_finite() || number < i64::MIN as f64 || number > i64::MAX as f64 {
                return Err(format!("{key}: `{}` is not a whole number", number_text(value)));
            }
            Ok(number as i64)
        }
        AxisType::Slug => Err(format!("{key}: a closed list of words is a list of values")),
    }
}

/// One result field of the rule being edited.
#[derive(Clone, Debug)]
struct FieldDraft {
    key: String,
    ty: FieldType,
    required: bool,
    /// The closed list a slug field answers, comma separated.
    options: String,
}

impl FieldDraft {
    /// A field, before the table checks it.
    fn new(key: &str, ty: FieldType, required: bool) -> Self {
        Self { key: key.to_owned(), ty, required, options: String::new() }
    }

    /// The field this draft writes, or the sentence that says why it cannot be one.
    fn to_field(&self) -> Result<RuleField, String> {
        let key = Slug::new(self.key.trim()).map_err(|error| error.to_string())?;
        let field = RuleField::new(key, self.ty, self.required);
        if self.ty != FieldType::Slug {
            return Ok(field);
        }
        let values = split_list(&self.options)
            .map(Slug::new)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        Ok(field.with_values(values))
    }

    /// The field's rows, in the order a person reads them.
    fn show(&mut self, ui: &mut Ui, index: usize, lang: Lang) {
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut self.key).desired_width(90.0));
            let mut ty = self.ty;
            egui::ComboBox::from_id_salt(("rule-field-ty", index))
                .selected_text(field_type_name(ty, lang))
                .width(90.0)
                .show_ui(ui, |ui| {
                    for option in [
                        FieldType::Length,
                        FieldType::Number,
                        FieldType::Count,
                        FieldType::Slug,
                        FieldType::Item,
                        FieldType::Positions,
                    ] {
                        ui.selectable_value(&mut ty, option, field_type_name(option, lang));
                    }
                });
            self.ty = ty;
            ui.checkbox(&mut self.required, Message::CatalogueRequired.text(lang));
        });
        if self.ty == FieldType::Slug {
            ui.add(
                TextEdit::singleline(&mut self.options)
                    .hint_text(Message::CatalogueValueList.text(lang))
                    .desired_width(180.0),
            );
        }
    }
}

/// How many positions a pattern names.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CountDraft {
    /// As many as fit between the setback and the far edge.
    Fit,
    /// A count the table names.
    Fixed(f64),
}

/// A fastener pattern while the person is typing it: lengths in millimetres.
#[derive(Clone, Copy, Debug)]
struct PatternDraft {
    pitch: f64,
    setback: f64,
    min_corner: f64,
    count: CountDraft,
    align: PatternAlign,
}

impl Default for PatternDraft {
    fn default() -> Self {
        Self { pitch: 32.0, setback: 37.0, min_corner: 32.0, count: CountDraft::Fit, align: PatternAlign::Start }
    }
}

impl PatternDraft {
    /// The pattern this draft writes.
    fn to_pattern(self) -> Pattern {
        let setback = Length::from_micrometres(micrometres(self.setback));
        let corner = Length::from_micrometres(micrometres(self.min_corner));
        match (self.align, self.count) {
            (PatternAlign::Ends, _) => Pattern::from_ends(setback, corner, PatternCount::Fixed(2)),
            (PatternAlign::Start, CountDraft::Fit) => {
                Pattern::new(Length::from_micrometres(micrometres(self.pitch)), setback, corner, PatternCount::Fit)
            }
            (PatternAlign::Start, CountDraft::Fixed(count)) => {
                let count = count.max(0.0).round().clamp(0.0, u32::MAX as f64);
                Pattern::new(
                    Length::from_micrometres(micrometres(self.pitch)),
                    setback,
                    corner,
                    PatternCount::Fixed(count as u32),
                )
            }
        }
    }

    /// The draft of a pattern the table already holds.
    fn of(pattern: &Pattern) -> Self {
        Self {
            pitch: pattern.pitch().millimetres_f64(),
            setback: pattern.setback().millimetres_f64(),
            min_corner: pattern.min_corner().millimetres_f64(),
            count: match pattern.count() {
                PatternCount::Fit => CountDraft::Fit,
                PatternCount::Fixed(count) => CountDraft::Fixed(f64::from(*count)),
            },
            align: pattern.align(),
        }
    }
}

/// One answer of the rule being edited, as the form holds it.
#[derive(Clone, Debug)]
enum RuleValueDraft {
    /// A length in millimetres.
    Length(f64),
    /// An integer.
    Number(f64),
    /// An unsigned count.
    Count(f64),
    /// One word of the field's closed list.
    Slug(String),
    /// A record, written as its id.
    Item(String),
    /// A fastener pattern.
    Positions(PatternDraft),
}

impl RuleValueDraft {
    /// What kind of value the draft holds.
    const fn ty(&self) -> FieldType {
        match self {
            Self::Length(_) => FieldType::Length,
            Self::Number(_) => FieldType::Number,
            Self::Count(_) => FieldType::Count,
            Self::Slug(_) => FieldType::Slug,
            Self::Item(_) => FieldType::Item,
            Self::Positions(_) => FieldType::Positions,
        }
    }

    /// The value a field of this type starts at.
    fn default_for(ty: FieldType, options: &str) -> Self {
        match ty {
            FieldType::Length => Self::Length(0.0),
            FieldType::Number => Self::Number(0.0),
            FieldType::Count => Self::Count(0.0),
            FieldType::Slug => Self::Slug(split_list(options).next().unwrap_or_default().to_owned()),
            FieldType::Item => Self::Item(String::new()),
            FieldType::Positions => Self::Positions(PatternDraft::default()),
        }
    }

    /// The draft of a value the table already holds.
    fn of(field: &FieldDraft, value: Option<&RuleValue>) -> Self {
        let kind = field.ty;
        match (kind, value) {
            (FieldType::Length, Some(RuleValue::Length(length))) => Self::Length(length.millimetres_f64()),
            (FieldType::Number, Some(RuleValue::Number(number))) => Self::Number(*number as f64),
            (FieldType::Count, Some(RuleValue::Count(count))) => Self::Count(*count as f64),
            (FieldType::Slug, Some(RuleValue::Slug(slug))) => Self::Slug(slug.to_string()),
            (FieldType::Item, Some(RuleValue::Item(id))) => Self::Item(id.to_string()),
            (FieldType::Positions, Some(RuleValue::Positions(pattern))) => Self::Positions(PatternDraft::of(pattern)),
            _ => Self::default_for(kind, &field.options),
        }
    }

    /// The value this draft writes, or the sentence that says why it is not one.
    fn to_value(&self) -> Result<RuleValue, String> {
        match self {
            Self::Length(millimetres) => {
                if !millimetres.is_finite() {
                    return Err("a length that is not a number of millimetres".to_owned());
                }
                Ok(RuleValue::Length(Length::from_micrometres(micrometres(*millimetres))))
            }
            Self::Number(number) => {
                if !number.is_finite() || *number < i64::MIN as f64 || *number > i64::MAX as f64 {
                    return Err("a number that is not a whole number".to_owned());
                }
                Ok(RuleValue::Number(number.round() as i64))
            }
            Self::Count(count) => {
                if !count.is_finite() || *count < 0.0 || *count > u64::MAX as f64 {
                    return Err("a count that is not a whole number".to_owned());
                }
                Ok(RuleValue::Count(count.round() as u64))
            }
            Self::Slug(text) => Slug::new(text.trim()).map(RuleValue::Slug).map_err(|error| error.to_string()),
            Self::Item(text) => {
                ItemId::try_from(text.trim().to_owned()).map(RuleValue::Item).map_err(|error| error.to_string())
            }
            Self::Positions(pattern) => Ok(RuleValue::Positions(pattern.to_pattern())),
        }
    }

    /// The field, in the order a person reads it.
    fn show(&mut self, ui: &mut Ui, field: &FieldDraft, lang: Lang, row: usize, column: usize) {
        match self {
            Self::Length(millimetres) => {
                let _ = Scrub::new(millimetres).decimals(1).unit("mm").width(64.0).show(ui);
            }
            Self::Number(number) => {
                let _ = Scrub::new(number).decimals(0).width(56.0).show(ui);
            }
            Self::Count(count) => {
                let _ = Scrub::new(count).decimals(0).range(0.0..=u64::MAX as f64).width(56.0).show(ui);
            }
            Self::Slug(text) => {
                let options: Vec<String> = split_list(&field.options).map(str::to_owned).collect();
                let mut chosen = text.clone();
                egui::ComboBox::from_id_salt(("rule-cell-slug", row, column))
                    .selected_text(chosen.as_str())
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        for option in &options {
                            ui.selectable_value(&mut chosen, option.clone(), option.as_str());
                        }
                    });
                *text = chosen;
            }
            Self::Item(id) => {
                ui.add(TextEdit::singleline(id).desired_width(70.0));
            }
            Self::Positions(pattern) => {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        let _ = Scrub::new(&mut pattern.pitch).decimals(1).unit("mm").width(44.0).show(ui);
                        let _ = Scrub::new(&mut pattern.setback).decimals(1).unit("mm").width(44.0).show(ui);
                        let _ = Scrub::new(&mut pattern.min_corner).decimals(1).unit("mm").width(44.0).show(ui);
                    });
                    ui.horizontal(|ui| {
                        let mut fixed = matches!(pattern.count, CountDraft::Fixed(_));
                        if ui.checkbox(&mut fixed, Message::CataloguePatternFixed.text(lang)).changed() {
                            pattern.count = if fixed { CountDraft::Fixed(2.0) } else { CountDraft::Fit };
                        }
                        if let CountDraft::Fixed(count) = &mut pattern.count {
                            let _ = Scrub::new(count).decimals(0).range(0.0..=u32::MAX as f64).width(40.0).show(ui);
                        }
                        egui::ComboBox::from_id_salt(("rule-cell-align", row, column))
                            .selected_text(match pattern.align {
                                PatternAlign::Start => Message::CataloguePatternFromStart.text(lang),
                                PatternAlign::Ends => Message::CataloguePatternFromEnds.text(lang),
                            })
                            .width(110.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut pattern.align,
                                    PatternAlign::Start,
                                    Message::CataloguePatternFromStart.text(lang),
                                );
                                ui.selectable_value(
                                    &mut pattern.align,
                                    PatternAlign::Ends,
                                    Message::CataloguePatternFromEnds.text(lang),
                                );
                            });
                    });
                });
            }
        }
    }
}

/// One answer row of the rule being edited: one value per result field.
#[derive(Clone, Debug, Default)]
struct CellDraft {
    values: Vec<RuleValueDraft>,
}

impl Default for RuleValueDraft {
    fn default() -> Self {
        Self::Length(0.0)
    }
}

impl CellDraft {
    /// The answer a new fastener rule starts on: the starter's own numbers.
    fn fastener() -> Self {
        Self {
            values: vec![
                RuleValueDraft::Length(20.0),
                RuleValueDraft::Positions(PatternDraft::default()),
                RuleValueDraft::Length(4.0),
                RuleValueDraft::Length(12.0),
            ],
        }
    }
}

/// A rule table while a person is editing it.
///
/// The axes and the result are the table's *declaration*; the cells are one answer per combination,
/// read off the axes rather than out of a list, so a table the window wrote answers every combination
/// exactly once by construction (`RuleTable::new`'s completeness and overlap checks).
struct RuleDraft {
    id: String,
    label: String,
    family: RuleFamily,
    rule: String,
    owner: RuleOwner,
    /// The package whose `rules/` folder takes the table.
    package: String,
    axes: Vec<AxisDraft>,
    fields: Vec<FieldDraft>,
    cells: Vec<CellDraft>,
    is_new: bool,
}

impl RuleDraft {
    /// A new fastener table, with the starter's shape and numbers.
    fn new(package: String) -> Self {
        Self {
            id: "shop-pattern".to_owned(),
            label: "Shop pattern".to_owned(),
            family: RuleFamily::Fastener,
            rule: "side-panel-pattern".to_owned(),
            owner: RuleOwner::Standard,
            package,
            axes: vec![AxisDraft::thickness()],
            fields: vec![
                FieldDraft::new("length", FieldType::Length, true),
                FieldDraft::new("pattern", FieldType::Positions, true),
                FieldDraft::new("min-wall", FieldType::Length, true),
                FieldDraft::new("engagement", FieldType::Length, true),
            ],
            cells: vec![CellDraft::fastener()],
            is_new: true,
        }
    }

    /// The draft of a table the directory holds, or the sentence that says why this window cannot
    /// edit it: a table answered in spans or over a continuous range is somebody else's table.
    fn of(table: &RuleTable, package: String, lang: Lang) -> Result<Self, String> {
        let mut axes = Vec::new();
        for axis in table.axes() {
            let draft = match axis.domain() {
                AxisDomain::Values(values) => AxisDraft {
                    key: axis.key().to_string(),
                    ty: axis.ty(),
                    domain: Domain::Values,
                    values: values.iter().map(shown_axis_value).collect::<Vec<_>>().join(", "),
                    min: 0.0,
                    max: 0.0,
                    step: 1.0,
                },
                AxisDomain::Steps { min, max, step } => {
                    if axis.ty() == AxisType::Slug {
                        return Err(Message::CatalogueRuleNotEditable.text(lang).to_owned());
                    }
                    AxisDraft {
                        key: axis.key().to_string(),
                        ty: axis.ty(),
                        domain: Domain::Steps,
                        values: String::new(),
                        min: shown_number(*min, axis.ty()),
                        max: shown_number(*max, axis.ty()),
                        step: shown_number(*step, axis.ty()),
                    }
                }
                AxisDomain::Range { .. } => {
                    return Err(Message::CatalogueRuleNotEditable.text(lang).to_owned());
                }
            };
            axes.push(draft);
        }
        let mut draft = Self {
            id: table.id().to_string(),
            label: table.label().to_owned(),
            family: table.family(),
            rule: table.rule().to_string(),
            owner: table.owner().clone(),
            package,
            axes,
            fields: table
                .fields()
                .iter()
                .map(|field| FieldDraft {
                    key: field.key().to_string(),
                    ty: field.ty(),
                    required: field.required(),
                    options: field.values().iter().map(ToString::to_string).collect::<Vec<_>>().join(", "),
                })
                .collect(),
            cells: Vec::new(),
            is_new: false,
        };
        let positions = draft.positions()?;
        let total = combinations(&positions);
        if total > MAX_CELLS {
            return Err(Message::CatalogueRuleNotEditable.text(lang).to_owned());
        }
        let fields = draft.fields.clone();
        let mut cells: Vec<Option<CellDraft>> = vec![None; total];
        for cell in table.cells() {
            let mut ordinal = 0usize;
            for (at, axis) in positions.iter().enumerate() {
                let Some(AxisKey::Point(value)) = cell.keys().get(at) else {
                    return Err(Message::CatalogueRuleNotEditable.text(lang).to_owned());
                };
                let Some(index) = axis.index_of(value) else {
                    return Err(Message::CatalogueRuleNotEditable.text(lang).to_owned());
                };
                ordinal = ordinal.saturating_mul(axis.count()).saturating_add(index);
            }
            if ordinal >= total || cells.get(ordinal).is_some_and(Option::is_some) {
                return Err(Message::CatalogueRuleNotEditable.text(lang).to_owned());
            }
            let values = fields
                .iter()
                .map(|field| {
                    let key = Slug::new(field.key.as_str()).ok();
                    let value = key.as_ref().and_then(|key| cell.value(key));
                    RuleValueDraft::of(field, value)
                })
                .collect();
            if let Some(slot) = cells.get_mut(ordinal) {
                *slot = Some(CellDraft { values });
            }
        }
        if cells.iter().any(Option::is_none) {
            return Err(Message::CatalogueRuleNotEditable.text(lang).to_owned());
        }
        draft.cells = cells.into_iter().flatten().collect();
        Ok(draft)
    }

    /// The answers the axes name, in their own order.
    fn positions(&self) -> Result<Vec<Positions>, String> {
        self.axes.iter().map(AxisDraft::positions).collect()
    }

    /// Grows and shrinks the answer rows to the combinations the axes name, and gives every value the
    /// type its field declares, so a field whose type changed never writes the old type's value.
    fn resize(&mut self, total: usize) {
        self.cells.resize_with(total, CellDraft::default);
        let types: Vec<(FieldType, String)> =
            self.fields.iter().map(|field| (field.ty, field.options.clone())).collect();
        for cell in &mut self.cells {
            cell.values.resize_with(types.len(), RuleValueDraft::default);
            for (value, (ty, options)) in cell.values.iter_mut().zip(&types) {
                if value.ty() != *ty {
                    *value = RuleValueDraft::default_for(*ty, options);
                }
            }
        }
    }

    /// The table this draft writes, or the sentence that says why it cannot be one.
    fn table(&mut self, lang: Lang) -> Result<RuleTable, String> {
        let axes = self.axes.iter().map(AxisDraft::to_axis).collect::<Result<Vec<_>, _>>()?;
        let fields = self.fields.iter().map(FieldDraft::to_field).collect::<Result<Vec<_>, _>>()?;
        let positions = self.positions()?;
        let total = combinations(&positions);
        if total > MAX_CELLS {
            return Err(Message::CatalogueRuleTooLarge.with(lang, [total, MAX_CELLS]));
        }
        self.resize(total);
        let keys: Vec<Slug> = fields.iter().map(|field| field.key().clone()).collect();
        let mut cells = Vec::with_capacity(total);
        for ordinal in 0..total {
            let mut axis_keys = Vec::with_capacity(positions.len());
            for at in 0..positions.len() {
                let value = component(ordinal, &positions, at);
                let Some(axis) = positions.get(at) else { continue };
                let Some(key) = axis.key(value) else {
                    return Err(format!("an axis holds no position {value}"));
                };
                axis_keys.push(key);
            }
            let mut values = BTreeMap::new();
            for (column, key) in keys.iter().enumerate() {
                let Some(value) = self.cells.get(ordinal).and_then(|cell| cell.values.get(column)) else {
                    return Err("an answer row is missing".to_owned());
                };
                // A blank word or a blank record id is no answer at all: a word has no zero, so an
                // optional field left untouched is omitted rather than written as an empty slug.
                let blank =
                    matches!(value, RuleValueDraft::Slug(text) | RuleValueDraft::Item(text) if text.trim().is_empty());
                let required = self.fields.get(column).is_some_and(|field| field.required);
                if blank && !required {
                    continue;
                }
                values.insert(key.clone(), value.to_value()?);
            }
            cells.push(RuleCell::new(axis_keys, values));
        }
        let table = RuleTableParts {
            id: Slug::new(self.id.trim()).map_err(|error| error.to_string())?,
            label: self.label.clone(),
            family: self.family,
            rule: Slug::new(self.rule.trim()).map_err(|error| error.to_string())?,
            owner: self.owner.clone(),
            axes,
            fields,
            cells,
        };
        RuleTable::new(table).map_err(|error| error.to_string())
    }

    /// The table's head: its identity, its family, the rule it answers and where it is written.
    fn head(&mut self, ui: &mut Ui, lang: Lang) {
        ui.horizontal(|ui| {
            ui.small(Message::CatalogueIdentifier.text(lang));
            if self.is_new {
                ui.add(TextEdit::singleline(&mut self.id).desired_width(140.0));
            } else {
                ui.monospace(self.id.as_str());
            }
            ui.separator();
            ui.small(Message::CatalogueRuleFamily.text(lang));
            let mut family = self.family;
            egui::ComboBox::from_id_salt("rule-family").selected_text(family_name(family, lang)).width(150.0).show_ui(
                ui,
                |ui| {
                    for option in RuleFamily::ALL {
                        ui.selectable_value(&mut family, option, family_name(option, lang));
                    }
                },
            );
            self.family = family;
        });
        ui.horizontal(|ui| {
            ui.small(Message::CatalogueRuleName.text(lang));
            ui.add(TextEdit::singleline(&mut self.rule).desired_width(160.0));
        });
        ui.horizontal(|ui| {
            ui.small(Message::CatalogueName.text(lang));
            ui.add(TextEdit::singleline(&mut self.label).desired_width(180.0));
        });
        ui.horizontal(|ui| {
            ui.small(Message::CatalogueRuleOwner.text(lang));
            ui.label(owner_name(&self.owner, lang));
            ui.separator();
            ui.small(Message::CataloguePackage.text(lang));
            ui.monospace(self.package.as_str());
        });
    }

    /// The axes: the quantities a cell keys on, in the order a cell writes its keys.
    fn axes_ui(&mut self, ui: &mut Ui, lang: Lang) {
        let mut add = false;
        ui.horizontal(|ui| {
            ui.strong(Message::CatalogueRuleAxes.text(lang));
            if self.axes.len() < MAX_AXES && ui.button(Message::CatalogueAddAxis.text(lang)).clicked() {
                add = true;
            }
        });
        let mut remove = None;
        for (index, axis) in self.axes.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.button(Message::CatalogueRemove.text(lang)).clicked() {
                    remove = Some(index);
                }
            });
            axis.show(ui, index, lang);
        }
        if add {
            self.axes.push(AxisDraft::blank());
        }
        if let Some(index) = remove {
            self.axes.remove(index);
        }
    }

    /// The result fields: what each answer of the table carries.
    fn fields_ui(&mut self, ui: &mut Ui, lang: Lang) {
        let mut add = false;
        ui.horizontal(|ui| {
            ui.strong(Message::CatalogueRuleFields.text(lang));
            if self.fields.len() < MAX_FIELDS && ui.button(Message::CatalogueAddField.text(lang)).clicked() {
                add = true;
            }
        });
        let mut remove = None;
        for (index, field) in self.fields.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.button(Message::CatalogueRemove.text(lang)).clicked() {
                    remove = Some(index);
                }
            });
            field.show(ui, index, lang);
        }
        if add {
            self.fields.push(FieldDraft::new("length", FieldType::Length, false));
        }
        if let Some(index) = remove {
            self.fields.remove(index);
        }
    }

    /// One answer per combination of the axes, in the axes' own order.
    fn answers_ui(&mut self, ui: &mut Ui, lang: Lang) {
        ui.strong(Message::CatalogueRuleAnswers.text(lang));
        let positions = match self.positions() {
            Ok(positions) => positions,
            Err(sentence) => {
                ui.small(sentence);
                return;
            }
        };
        let total = combinations(&positions);
        if total > MAX_CELLS {
            ui.small(Message::CatalogueRuleTooLarge.with(lang, [total, MAX_CELLS]));
            return;
        }
        if self.axes.is_empty() || self.fields.is_empty() {
            return;
        }
        self.resize(total);
        let headers: Vec<String> = self
            .axes
            .iter()
            .map(|axis| axis.key.clone())
            .chain(self.fields.iter().map(|field| field.key.clone()))
            .collect();
        let fields = self.fields.clone();
        let cells = &mut self.cells;
        egui::Grid::new("catalogue-rule-answers").num_columns(headers.len()).striped(true).show(ui, |ui| {
            for header in &headers {
                ui.strong(header.as_str());
            }
            ui.end_row();
            for ordinal in 0..total {
                for at in 0..positions.len() {
                    let index = component(ordinal, &positions, at);
                    ui.monospace(positions.get(at).map_or_else(String::new, |axis| axis.label(index)));
                }
                if let Some(cell) = cells.get_mut(ordinal) {
                    for (column, field) in fields.iter().enumerate() {
                        if let Some(value) = cell.values.get_mut(column) {
                            // A grid cell itself refuses the spacing a scrub field puts beside its
                            // unit, so every cell draws in a row of its own.
                            ui.horizontal(|ui| value.show(ui, field, lang, ordinal, column));
                        }
                    }
                }
                ui.end_row();
            }
        });
    }
}

/// A stored base integer as the number a field shows: a length in millimetres, a number as itself.
fn shown_number(base: i64, ty: AxisType) -> f64 {
    match ty {
        AxisType::Length => base as f64 / 1_000.0,
        AxisType::Number | AxisType::Slug => base as f64,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use catalog::{KindWire, ManifestWire, PropertyTypeWire, PropertyWire, REGISTRY_VERSION, RegistryWire, Revision};
    use serde_json::json;

    use super::*;

    /// One package in a temporary folder: a sheet kind with a required thickness and a decor text.
    fn folder(name: &str) -> PathBuf {
        let root = testkit::scratch_dir(name);
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::write(root.join("directory.json"), json!({ "version": 1, "packages": ["starter"] }).to_string())
            .expect("the connected list");
        let manifest = ManifestWire::new(1, "Starter");
        std::fs::write(package.join("manifest.json"), serde_json::to_string(&manifest).expect("a manifest"))
            .expect("the manifest");
        let registry = RegistryWire {
            version: REGISTRY_VERSION,
            axes: Vec::new(),
            kinds: vec![KindWire {
                code: 1,
                slug: "sheet-material".to_owned(),
                label: "Sheet material".to_owned(),
                accepts: vec![1, 2],
                required: vec![1],
                sets: Vec::new(),
                axes: Vec::new(),
                traits: vec![serde_json::from_str("\"sheet\"").expect("a trait")],
            }],
            properties: vec![
                PropertyWire {
                    code: 1,
                    slug: "thickness".to_owned(),
                    label: "Thickness".to_owned(),
                    mode: catalog::PropertyMode::Single,
                    ty: PropertyTypeWire::Length { min_um: 1_000, max_um: 40_000 },
                },
                PropertyWire {
                    code: 2,
                    slug: "decor".to_owned(),
                    label: "Decor".to_owned(),
                    mode: catalog::PropertyMode::Single,
                    ty: PropertyTypeWire::Text { max_chars: 48 },
                },
            ],
            sets: Vec::new(),
            units: Vec::new(),
            folders: Vec::new(),
            families: Vec::new(),
            systems: Vec::new(),
        };
        std::fs::write(package.join("registry.json"), serde_json::to_string(&registry).expect("a registry"))
            .expect("the registry");
        root
    }

    #[test]
    fn a_new_item_with_properties_is_saved_and_read_back_on_a_new_revision() {
        // O6's Done: the person authors a record with its properties, saves it, and the editor reads
        // it back on a new revision.
        let root = folder("catalogue-save");
        let starter = FolderSource::at(&root);
        let before = starter.revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "the folder reads: {:?}", editor.refusal());

        editor.new_item(Lang::En);
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "Oak shelf".to_owned();
        draft.slug = slug_of(&draft.name);
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
        draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("oak".to_owned()));
        let id = editor.save(Lang::En).expect("the save");

        let after = FolderSource::at(&root).revision().expect("a stamp");
        assert_ne!(before, after, "the editor applies the new rows because the revision moved");
        let catalogue = editor.catalogue().expect("read back");
        let saved = catalogue.item(id).expect("the record the card wrote");
        assert_eq!(saved.name(), "Oak shelf");
        assert_eq!(saved.slug().as_str(), "oak-shelf");
        assert_eq!(
            saved.prop(PropertyCode::new(1).expect("a code")),
            Some(&PropertyValue::Length(Length::from_micrometres(18_000))),
            "the millimetres the field showed are micrometres in the record"
        );
        assert_eq!(editor.status(), Some(Message::CatalogueSaved.text(Lang::En)));
        assert_eq!(editor.open_item(), Some(id), "the card keeps the record it saved");
    }

    /// A package whose sheet kind is priced by the sheet, with one record an `erp` list knows.
    fn priced_folder(name: &str) -> PathBuf {
        let root = testkit::scratch_dir(name);
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::write(root.join("directory.json"), json!({ "version": 1, "packages": ["starter"] }).to_string())
            .expect("the connected list");
        let manifest = ManifestWire::new(1, "Starter");
        std::fs::write(package.join("manifest.json"), serde_json::to_string(&manifest).expect("a manifest"))
            .expect("the manifest");
        std::fs::write(
            package.join("registry.json"),
            json!({
                "version": REGISTRY_VERSION,
                "kinds": [{
                    "code": 1, "slug": "sheet-material", "label": "Sheet material",
                    "accepts": [1, 2], "required": [1], "traits": ["sheet", "price-sheet"]
                }],
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000 },
                    { "code": 2, "slug": "price", "label": "Price", "type": "money" }
                ],
                "systems": [{ "id": "erp", "label": "ERP" }]
            })
            .to_string(),
        )
        .expect("the registry");
        std::fs::write(
            package.join("items").join("sheet-material-1.json"),
            json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak board", "slug": "oak-board",
                "props": { "thickness": { "type": "length", "value": 18000 } },
                "external": [{ "system": "erp", "key": "A-1" }]
            })
            .to_string(),
        )
        .expect("the record");
        root
    }

    #[test]
    fn the_card_judges_a_price_by_the_day_and_the_limit_the_shell_gives_it() {
        // O8: a card warns about a price older than the workshop's limit, and says nothing at all
        // about the age when the shell supplied no rule.
        let system = catalog::ExternalSystemId::new("erp").expect("a system");
        let currency = catalog::Currency::new("RUB", 100).expect("a currency");
        let price = Price::imported(
            Money::from_minor(320_000),
            currency,
            system,
            catalog::Date::new(2026, 1, 1).expect("a date"),
        );
        let today = catalog::Date::new(2026, 11, 20).expect("a date");
        let aging = PriceAging { today: Some(today), max_age_days: Some(180) };
        assert_eq!(aging.freshness(&price), Some(catalog::Freshness::Stale { days: 323, limit_days: 180 }));
        let patient = PriceAging { max_age_days: Some(365), ..aging };
        assert_eq!(patient.freshness(&price), Some(catalog::Freshness::Fresh { days: 323 }));
        assert_eq!(PriceAging { max_age_days: None, ..aging }.freshness(&price), None, "no limit, no verdict");
        assert_eq!(PriceAging::default().freshness(&price), None, "and no day either");

        let mut editor = CatalogueEditor::open(folder("catalogue-aging"));
        editor.set_price_aging(Some(today), Some(180));
        assert_eq!(editor.price_aging, aging, "the window keeps the rule it was given and no other");
    }

    #[test]
    fn a_price_list_is_one_write_and_the_status_line_names_the_rows_it_refused() {
        // O8's Done, through the screen: the person picks a supplier's CSV, the batch prices what its
        // keys name, and the revision moves once — not once per row.
        let root = priced_folder("catalogue-prices");
        let list = root.join("prices.csv");
        std::fs::write(
            &list,
            "system,key,price_minor,currency,date\n\
             erp,A-1,320000,RUB,2026-11-20\n\
             erp,A-9,240000,RUB,2026-11-20\n\
             erp,A-1,1,eur,2026-11-20\n",
        )
        .expect("the price list");
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "the folder reads: {:?}", editor.refusal());
        let sentence = editor.import_prices(&list, Lang::En).expect("one row is a price");
        assert!(sentence.contains("1 prices written, 2 rows refused"), "{sentence}");
        assert_eq!(editor.status(), Some(sentence.as_str()), "the status line is the batch's own sentence");
        assert!(
            sentence.contains("A-9") || sentence.contains("ISO 4217"),
            "the refused rows are quoted by line: {sentence}"
        );

        let after = FolderSource::at(&root).revision().expect("a stamp");
        assert_ne!(before, after, "one overlay write moved the revision");
        let versions = FolderSource::at(&root).manifest("starter").expect("the manifest").package_version;
        assert_eq!(versions, 2, "the manifest moved once, not once per row");
        let catalogue = editor.catalogue().expect("read back");
        let id = ItemId::new(1, 1).expect("an id");
        let quote = catalogue.quotes(id).next().expect("the quote the batch wrote into its overlay");
        assert_eq!(quote.amount().minor(), 320_000);
        assert_eq!(quote.currency().code(), "RUB");
        assert_eq!(quote.source().as_str(), "erp");
        assert_eq!(quote.date(), catalog::Date::new(2026, 11, 20).expect("a date"));
        let record = catalogue.item(id).expect("the record");
        assert!(catalogue.price(record).is_none(), "the record's own price is untouched: a quote is an overlay");
    }

    #[test]
    fn a_price_list_that_writes_nothing_is_a_sentence_and_leaves_the_folder_alone() {
        let root = priced_folder("catalogue-prices-refused");
        let list = root.join("prices.csv");
        std::fs::write(&list, "system,key,price_minor,currency,date\nerp,A-9,240000,RUB,2026-11-20\n")
            .expect("the price list");
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        let refusal = editor.import_prices(&list, Lang::En).expect_err("no record is named A-9");
        assert!(refusal.contains("no price was written"), "{refusal}");
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), before, "nothing was written");
        assert!(editor.status().is_some_and(|status| status.contains("A-9")), "{:?} is the status", editor.status());
    }

    #[test]
    fn a_length_typed_in_millimetres_is_stored_as_micrometres() {
        let ty =
            PropertyType::Length { min: Length::from_micrometres(1_000), max: Length::from_micrometres(1_000_000) };
        let stored = PropertyValue::Length(Length::from_micrometres(18_500));
        let Some(ValueDraft::Number(millimetres)) = Some(ValueDraft::of(&ty, &stored, None)) else {
            panic!("a length is edited as a millimetre number");
        };
        assert!((millimetres - 18.5).abs() < 1e-9, "the card reads the file's micrometres as millimetres");
        let back = ValueDraft::Number(18.5).to_value(&ty, None).expect("a length inside the range");
        assert_eq!(back, stored, "and writes them back as the integer the file keeps");
    }

    #[test]
    fn a_measured_number_is_typed_in_its_unit_and_stored_in_the_base() {
        // A drill's point angle, the starter's first measured number: a person types 118 degrees and
        // the file holds the 118 000 millidegrees the unit scales to (`nomenclature.md` §5.4).
        let degree = Unit::new(
            catalog::UnitCode::new(1).expect("a unit code"),
            Slug::new("degree").expect("a slug"),
            "Degree",
            catalog::Quantity::Angle,
            1_000,
            0,
        )
        .expect("a unit");
        let ty = PropertyType::Number { unit: Slug::new("degree").expect("a slug"), min: 30_000, max: 180_000 };
        let Some(ValueDraft::Number(typed)) = Some(ValueDraft::of(&ty, &PropertyValue::Number(118_000), Some(&degree)))
        else {
            panic!("a measured number is edited as a number");
        };
        assert!((typed - 118.0).abs() < 1e-9, "the box shows degrees, not millidegrees");
        let back = ValueDraft::Number(118.0).to_value(&ty, Some(&degree)).expect("118° is inside the range");
        assert_eq!(back, PropertyValue::Number(118_000), "and writes the base integer the file keeps");
        let Some(ValueDraft::Number(start)) = Some(ValueDraft::default_for(&ty, None, Some(&degree))) else {
            panic!("a new record starts at the row's smallest number");
        };
        assert!((start - 30.0).abs() < 1e-9, "the range's own end, in the unit it is typed in");
        assert!(
            ValueDraft::Number(118.0).to_value(&ty, None).is_err(),
            "a number whose unit row is missing is refused rather than written unscaled"
        );
        assert_eq!(type_name(&ty, Lang::En, Some(&degree)), "number 30…180 degree");
    }

    #[test]
    fn a_value_outside_its_range_is_a_sentence_and_the_folder_does_not_move() {
        let root = folder("catalogue-refused");
        let before: Revision = FolderSource::at(&root).revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_item(Lang::En);
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "Too thick".to_owned();
        draft.slug = "too-thick".to_owned();
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(250.0));
        let refusal = editor.save(Lang::En).expect_err("a 250 mm sheet is not this package's row");
        assert!(refusal.contains("250"), "the sentence names the number: {refusal}");
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), before, "nothing was written");
    }

    #[test]
    fn the_card_edits_clears_and_names_a_lost_render_appearance() {
        // O46: a catalogue record names a base and an optional finish from the render library; the
        // card draws both, the save writes the references, clearing removes them, and a lost number
        // keeps its id with the danger sentence.
        let root = folder("catalogue-appearance");
        let base = model::MaterialRef::new(4).expect("a base material");
        let finish = model::MaterialRef::new(9).expect("a finish material");
        let library = materials::Catalog::from(
            materials::Library::new([
                materials::Material::of_base(
                    materials::MaterialId::new(4).expect("an id"),
                    "Oak veneer",
                    materials::Base::matte([0.5, 0.4, 0.25]).expect("a base"),
                )
                .expect("a material"),
                materials::Material::new(
                    materials::MaterialId::new(9).expect("an id"),
                    "Satin lacquer",
                    None,
                    Some(materials::Coat::glossed(85.0).expect("a coat")),
                )
                .expect("a material"),
            ])
            .expect("a library"),
        );
        let mut editor = CatalogueEditor::open(&root);
        editor.set_materials(library);
        editor.new_item(Lang::En);
        {
            let draft = editor.draft.as_mut().expect("a new record");
            draft.name = "Oak shelf".to_owned();
            draft.slug = "oak-shelf".to_owned();
            draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
            draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("oak".to_owned()));
            draft.render_material = Some(Appearance::new(base, Some(finish)));
        }
        let id = editor.save(Lang::En).expect("the record saves with its appearance");
        let catalogue = FolderSource::at(&root).snapshot().expect("the folder reloads");
        let saved = catalogue.item(id).expect("the saved record");
        assert_eq!(saved.appearance(), Some(Appearance::new(base, Some(finish))));
        let file = std::fs::read_to_string(root.join("packages/starter/items/sheet-material-1.json"))
            .expect("the record file");
        assert!(file.contains("\"render_material\""), "{file}");
        assert!(file.contains("\"base\": 4") && file.contains("\"finish\": 9"), "{file}");

        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let placed = frame(&context, &mut editor, Vec::new());
        let drawn = words(&placed);
        for word in ["Render look", "Base", "Oak veneer", "Finish", "Satin lacquer"] {
            assert!(drawn.iter().any(|text| text == word), "the card draws `{word}`: {drawn:?}");
        }
        click(&context, &mut editor, &placed, "Oak veneer");
        let opened = words(&frame(&context, &mut editor, Vec::new()));
        assert!(
            opened.iter().any(|text| text == "No material") && opened.iter().any(|text| text == "Satin lacquer"),
            "the base picker opens onto the clear row and the library's records: {opened:?}"
        );

        editor.draft.as_mut().expect("the open record").render_material = Some(Appearance::base_only(base));
        editor.save(Lang::En).expect("clearing the finish saves");
        let catalogue = FolderSource::at(&root).snapshot().expect("the folder reloads");
        assert_eq!(
            catalogue.item(id).and_then(NomenclatureItem::appearance),
            Some(Appearance::base_only(base)),
            "the base stays and only the finish is cleared"
        );

        editor.draft.as_mut().expect("the open record").render_material = None;
        editor.save(Lang::En).expect("clearing the appearance saves");
        let catalogue = FolderSource::at(&root).snapshot().expect("the folder reloads");
        assert_eq!(catalogue.item(id).and_then(NomenclatureItem::appearance), None, "the appearance is cleared");

        let lost = model::MaterialRef::new(99).expect("a lost material");
        editor.draft.as_mut().expect("the open record").render_material = Some(Appearance::base_only(lost));
        let drawn = words(&frame(&context, &mut editor, Vec::new()));
        assert!(drawn.iter().any(|text| text == "Missing material 99"), "{drawn:?}");
        assert!(drawn.iter().any(|text| text == "The library has no material 99; choose another one."), "{drawn:?}");
    }

    #[test]
    fn the_card_save_refuses_a_missing_render_material_by_name() {
        let root = folder("catalogue-appearance-missing");
        let mut editor = CatalogueEditor::open(&root);
        editor.set_materials(materials::Catalog::default());
        editor.new_item(Lang::En);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let blank = words(&frame(&context, &mut editor, Vec::new()));
        for word in ["Render look", "No material", "No finish", "Choose a base material first"] {
            assert!(blank.iter().any(|text| text == word), "an unset appearance draws `{word}`: {blank:?}");
        }
        {
            let draft = editor.draft.as_mut().expect("a new record");
            draft.name = "Oak shelf".to_owned();
            draft.slug = "oak-shelf".to_owned();
            draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
            draft.render_material = Some(Appearance::base_only(model::MaterialRef::new(7).expect("an id")));
        }
        let refusal = editor.save(Lang::En).expect_err("a missing material is refused");
        assert!(refusal.contains("7") && refusal.contains("base"), "{refusal}");
        assert_eq!(editor.status(), Some(refusal.as_str()));
        assert!(!root.join("packages/starter/items/sheet-material-1.json").exists(), "nothing was written");
    }

    #[test]
    fn the_card_draws_the_record_it_opened() {
        // Headless: the surface is driven through a raw input pass and the result is read back from
        // the frame's own shapes, so the screen is checked without taking the person's display.
        let root = folder("catalogue-draws");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_item(Lang::En);
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "White melamine".to_owned();
        draft.slug = "white-melamine".to_owned();
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
        draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("white".to_owned()));
        let id = editor.save(Lang::En).expect("the save");
        editor.select(id);

        let context = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))),
            ..Default::default()
        };
        let output = context.run_ui(input, |ui| editor.show(ui));
        let drawn = texts(&output.shapes);
        output.drop_without_applying_deltas();
        assert!(drawn.iter().any(|text| text.contains("White melamine")), "the card names the record: {drawn:?}");
        assert!(drawn.iter().any(|text| text.starts_with("18")), "and shows its thickness: {drawn:?}");
    }

    #[test]
    fn the_screen_speaks_the_language_the_context_carries() {
        // O19: every word of the screen comes from the message table in the language the shell set,
        // so a workshop that chose Russian reads a Russian window and nothing is a literal.
        let root = folder("catalogue-language");
        let mut editor = CatalogueEditor::open(&root);
        let russian = drawn_in(&mut editor, Lang::Ru);
        assert!(russian.iter().any(|text| text == "Справочник номенклатуры"), "the Russian title: {russian:?}");
        assert!(russian.iter().any(|text| text == "Новый предмет"), "the Russian new-item button: {russian:?}");
        let english = drawn_in(&mut editor, Lang::En);
        assert!(english.iter().any(|text| text == "Nomenclature catalogue"), "the English title: {english:?}");
        assert!(english.iter().any(|text| text == "New item"), "{english:?}");
    }

    /// One headless frame of the screen in `lang`, as the words it painted.
    fn drawn_in(editor: &mut CatalogueEditor, lang: Lang) -> Vec<String> {
        let context = egui::Context::default();
        crate::set_language(&context, lang);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))),
            ..Default::default()
        };
        let output = context.run_ui(input, |ui| editor.show(ui));
        let drawn = texts(&output.shapes);
        output.drop_without_applying_deltas();
        drawn
    }

    #[test]
    fn the_toolbar_asks_the_shell_for_a_hardware_set_folder() {
        let root = folder("catalogue-set-request");
        let mut editor = CatalogueEditor::open(&root);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        answer(&mut editor);
        wide_click(&context, &mut editor, "…");
        wide_click(&context, &mut editor, "Import hardware set");
        assert!(!editor.take_set_request(), "the import waits for the inline confirmation");
        let drawn = wide_frame(&context, &mut editor);
        assert!(
            words(&drawn).iter().any(|text| text == Message::CatalogueImportSetConfirm.text(Lang::En)),
            "the inline confirmation is drawn: {:?}",
            words(&drawn)
        );
        wide_click(&context, &mut editor, "Confirm");
        assert!(editor.take_set_request(), "the confirmed press becomes one request for the shell");
        assert!(!editor.take_set_request(), "and the request is taken once");
    }

    #[test]
    fn the_tabs_come_back_from_the_registries() {
        // X140: a selector drawn by the view it leaves is a window with no way back. The tabs are
        // the window's, so every surface carries the way back (ADR 0257).
        let root = folder("catalogue-registry-back");
        let mut editor = CatalogueEditor::open(&root);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::Ru);
        let first = frame(&context, &mut editor, Vec::new());
        assert!(words(&first).iter().any(|text| text == "Реестры"), "the tab is up: {:?}", words(&first));

        click(&context, &mut editor, &first, "Реестры");
        assert_eq!(editor.tab, Tab::Registries, "the registries opened");
        let registry = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&registry).iter().any(|text| text == "Библиотека"),
            "and the way back is drawn: {:?}",
            words(&registry)
        );

        click(&context, &mut editor, &registry, "Библиотека");
        assert_eq!(editor.tab, Tab::Library, "the library came back");
    }

    #[test]
    fn the_starter_rows_speak_the_interface_language() {
        // X140: the rows this build ships are ours, so they answer the language the window speaks.
        assert_eq!(kind_label("sheet-material", "Sheet material", Lang::Ru), "Листовой материал");
        assert_eq!(kind_label("sheet-material", "Sheet material", Lang::En), "Sheet material");
        assert_eq!(kind_label("edge-banding", "Edge banding", Lang::Ru), "Кромка");
        assert_eq!(kind_label("chipboard", "Chipboard", Lang::Ru), "ЛДСП");
        assert_eq!(kind_label("hdf", "HDF", Lang::Ru), "ХДФ");
        assert_eq!(kind_label("glass", "Glass", Lang::Ru), "Стекло");
        assert_eq!(kind_label("profile", "Profile", Lang::Ru), "Профиль");
        assert_eq!(kind_label("component", "Component", Lang::Ru), "Комплектующая");
        assert_eq!(kind_label("assembly", "Assembly", Lang::Ru), "Сборка");
        assert_eq!(kind_label("fastener", "Fastener", Lang::Ru), "Крепёж");
        assert_eq!(kind_label("drill", "Drill", Lang::Ru), "Сверло");
        assert_eq!(kind_label("saw-blade", "Saw blade", Lang::Ru), "Пильный диск");
        assert_eq!(kind_label("router-bit", "Router bit", Lang::Ru), "Фреза");
        assert_eq!(kind_label("bar", "Bar", Lang::Ru), "Штанга");
        assert_eq!(kind_label("plug", "Plug", Lang::Ru), "Plug", "a supplier's own word stays as it was written");
        assert_eq!(property_label("thickness", "Thickness", Lang::Ru), "Толщина");
        assert_eq!(property_label("length", "Length", Lang::Ru), "Длина");
        assert_eq!(property_label("article", "Article", Lang::Ru), "Артикул");
        assert_eq!(property_label("density", "Density", Lang::Ru), "Плотность");
        assert_eq!(property_label("color", "Decor", Lang::Ru), "Декор");
        assert_eq!(property_label("diameter", "Diameter", Lang::Ru), "Диаметр");
        assert_eq!(property_label("layout-rule", "Layout rule", Lang::Ru), "Правило расстановки");
        assert_eq!(property_label("kerf", "Kerf", Lang::Ru), "Пропил");
        assert_eq!(property_label("cut-multiple", "Cut multiple", Lang::Ru), "Кратность");
        assert_eq!(property_label("cutting-length", "Cutting length", Lang::Ru), "Длина реза");
        assert_eq!(property_label("point-angle", "Point angle", Lang::Ru), "Угол заточки");
        assert_eq!(property_label("depth", "Depth", Lang::Ru), "Глубина");
        assert_eq!(property_label("price", "Price", Lang::Ru), "Цена");
        let length =
            PropertyType::Length { min: Length::from_micrometres(1_000), max: Length::from_micrometres(40_000) };
        assert_eq!(type_name(&length, Lang::Ru, None), "длина 1…40 мм");
        assert_eq!(type_name(&length, Lang::En, None), "length 1…40 mm");
        assert_eq!(type_name(&PropertyType::Money, Lang::Ru, None), "цена");
    }

    #[test]
    fn changing_a_new_records_kind_gives_it_the_rows_that_kind_asks_for() {
        // O43: the kind combo wrote the draft's kind and left the old kind's rows in place, so a
        // fastener's own length, diameter and layout rule had no value, drew a dash and could not
        // be typed into — and a save would have filed a fastener carrying a sheet's properties.
        let root = folder("catalogue-kind-change");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(catalog::default_catalogue().expect("the starter package")));
        editor.new_item(Lang::En);
        let mut draft = editor.draft.take().expect("a new record");
        let catalogue = editor.catalogue.as_ref().expect("the starter package");
        let decor = catalogue.properties().by_slug("color").expect("the starter names a decor").code();
        draft.values.insert(decor, ValueDraft::Text("white".to_owned()));
        let fastener = catalogue
            .kinds()
            .iter()
            .find(|kind| kind.slug().as_str() == "fastener")
            .expect("the starter ships a fastener")
            .code();
        assert_ne!(draft.kind, fastener, "a new record starts on the first kind the package declares");

        draft.change_kind(fastener, catalogue);

        let kind = catalogue.kinds().get(fastener).expect("the fastener kind");
        for code in kind.accepts() {
            assert!(draft.values.contains_key(code), "the fastener's every row carries a value: {code}");
        }
        assert!(
            matches!(draft.values.get(&decor), Some(ValueDraft::Text(text)) if text == "white"),
            "a row both kinds accept survives the change: {:?}",
            draft.values.get(&decor)
        );
        for (slug, value) in [
            ("length", ValueDraft::Number(30.0)),
            ("diameter", ValueDraft::Number(8.0)),
            ("layout-rule", ValueDraft::Rule(Some("side-panel-pattern".to_owned()))),
        ] {
            let code = catalogue.properties().by_slug(slug).expect("the starter names the row").code();
            draft.values.insert(code, value);
        }
        draft.name = "Dowel 8 x 30".to_owned();
        draft.slug = "dowel-8-30".to_owned();

        // The card's rows become a record the directory accepts: the same check a save runs.
        let item = draft.to_item(catalogue).expect("the rows are a record");
        assert_eq!(item.kind(), fastener, "the record answers the kind it was given");
        item.check(catalogue).expect("the directory accepts the record");
    }

    #[test]
    fn the_card_of_a_changed_kind_draws_its_rows_in_the_interface_language() {
        // O43: the card drew `row.label()` while the registry drew `property_label`, so a Russian
        // window spoke English for the rows we ship ourselves.
        let root = folder("catalogue-kind-labels");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(catalog::default_catalogue().expect("the starter package")));
        editor.new_item(Lang::En);
        let mut draft = editor.draft.take().expect("a new record");
        let catalogue = editor.catalogue.as_ref().expect("the starter package");
        let fastener = catalogue
            .kinds()
            .iter()
            .find(|kind| kind.slug().as_str() == "fastener")
            .expect("the starter ships a fastener")
            .code();
        draft.change_kind(fastener, catalogue);
        editor.draft = Some(draft);

        let context = egui::Context::default();
        crate::set_language(&context, Lang::Ru);
        let drawn = words(&frame_size(&context, &mut editor, Vec::new(), egui::vec2(900.0, 720.0)));
        for word in ["Крепёж", "Длина", "Диаметр", "Правило расстановки"] {
            assert!(drawn.iter().any(|text| text.starts_with(word)), "the card draws `{word}`: {drawn:?}");
        }
        for word in ["Fastener", "Length", "Diameter", "Layout rule"] {
            assert!(!drawn.iter().any(|text| text.starts_with(word)), "and no English `{word}`: {drawn:?}");
        }
    }

    #[test]
    fn a_package_keeps_the_words_it_wrote() {
        // A supplier's own vocabulary is not ours to translate: a slug no table knows passes through.
        assert_eq!(kind_label("hinge", "Scharnier", Lang::Ru), "Scharnier");
        assert_eq!(property_label("bore", "Bohrung", Lang::Ru), "Bohrung");
    }

    /// Answers the query the window asked for, the way the shell's worker does but without a thread.
    ///
    /// The window never runs a query itself: it hands the shell one query and draws the answer it
    /// holds, so a headless frame answers exactly what the worker would have answered before it.
    fn answer(editor: &mut CatalogueEditor) {
        while let Some(query) = editor.take_query() {
            let Some(catalogue) = editor.catalogue_shared() else { return };
            let answer = catalogue.query(&query);
            editor.set_answer(query, answer);
        }
    }

    /// One headless frame of the screen, as every text it painted and where it landed.
    fn frame(
        context: &egui::Context,
        editor: &mut CatalogueEditor,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        frame_size(context, editor, events, egui::vec2(900.0, 600.0))
    }

    /// A wider frame for toolbar and directory controls that sit past the narrow window's edge.
    fn wide_frame(context: &egui::Context, editor: &mut CatalogueEditor) -> Vec<(String, egui::Rect)> {
        frame_size(context, editor, Vec::new(), egui::vec2(1500.0, 1200.0))
    }

    fn frame_size(
        context: &egui::Context,
        editor: &mut CatalogueEditor,
        events: Vec<egui::Event>,
        size: egui::Vec2,
    ) -> Vec<(String, egui::Rect)> {
        // What the worker handed over before this frame: the window draws it and asks for the next
        // one at the end of the frame, which is the order the shell runs in (ADR 0257).
        answer(editor);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let output = context.run_ui(input, |ui| editor.show(ui));
        let drawn = placed(&output.shapes);
        output.drop_without_applying_deltas();
        drawn
    }

    /// A pointer press and release on `word` in a wide frame, for toolbar controls.
    fn wide_click(context: &egui::Context, editor: &mut CatalogueEditor, word: &str) {
        let drawn = wide_frame(context, editor);
        let at = drawn
            .iter()
            .find(|(text, _)| text == word)
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| panic!("the wide frame painted no `{word}`"));
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = frame_size(context, editor, events, egui::vec2(1500.0, 1200.0));
        }
    }

    /// The texts of one frame.
    fn words(frame: &[(String, egui::Rect)]) -> Vec<String> {
        frame.iter().map(|(text, _)| text.clone()).collect()
    }

    /// A pointer press and release on the text `word` of the frame `drawn`.
    fn click(context: &egui::Context, editor: &mut CatalogueEditor, drawn: &[(String, egui::Rect)], word: &str) {
        let at = drawn
            .iter()
            .find(|(text, _)| text == word)
            .map(|(_, rect)| rect.center())
            .unwrap_or_else(|| panic!("the frame painted no `{word}`"));
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = frame(context, editor, events);
        }
    }

    /// Every text one frame painted and where it landed.
    fn placed(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
        let mut found = Vec::new();
        for shape in shapes {
            place(&shape.shape, &mut found);
        }
        found
    }

    fn place(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Text(text) => {
                let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                out.push((text.galley.text().to_owned(), rect));
            }
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    place(shape, out);
                }
            }
            _ => {}
        }
    }

    /// Every text one frame painted, so a headless test can read the screen.
    fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        let mut found = Vec::new();
        for shape in shapes {
            walk(&shape.shape, &mut found);
        }
        found
    }

    fn walk(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(text) => out.push(text.galley.text().to_owned()),
            egui::epaint::Shape::Vec(shapes) => {
                for shape in shapes {
                    walk(shape, out);
                }
            }
            _ => {}
        }
    }

    /// A directory of `count` boards, each with its own name, from the starter's own package.
    fn many_records(count: u32) -> Catalogue {
        let thickness = Length::from_micrometres(18_000);
        let mut starter = catalog::Starter::new();
        for serial in 1..=count {
            starter = starter.board("chipboard", serial, &format!("board {serial:06}"), "white", thickness);
        }
        starter.catalogue().expect("a generated package")
    }

    /// The names the table painted, which is what a viewport of it can hold.
    fn rows_of(frame: &[(String, egui::Rect)]) -> Vec<String> {
        frame.iter().map(|(text, _)| text.clone()).filter(|text| text.starts_with("board ")).collect()
    }

    #[test]
    fn a_table_of_a_hundred_thousand_records_draws_only_the_rows_inside_the_viewport() {
        // A million rows are navigated, not scrolled: the answer holds every match, and the frame
        // draws the slice a 600-pixel window shows (ADR 0257).
        let root = folder("catalogue-viewport");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(many_records(100_000)));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert_eq!(editor.answer.as_ref().map(|(_, answer)| answer.len()), Some(100_000), "the answer holds them all");
        let rows = rows_of(&drawn);
        assert!(!rows.is_empty(), "the table drew its viewport");
        assert!(rows.len() < 60, "and not the other 99 940 rows: {}", rows.len());
    }

    #[test]
    #[ignore = "builds a hundred thousand records; run it deliberately with `cargo test -p ui --lib a_frame_of_the_table -- --ignored --nocapture`"]
    fn a_frame_of_the_table_costs_the_viewport_and_not_the_answer() {
        // ADR 0257: a frame draws the slice of one answer its viewport shows, so the cost of a
        // hundred thousand matches is the cost of ten rows' worth of widgets.
        let root = folder("catalogue-frame-cost");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(many_records(100_000)));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let _ = frame(&context, &mut editor, Vec::new());
        let time = |editor: &mut CatalogueEditor| {
            let started = std::time::Instant::now();
            for _ in 0..10 {
                let _ = frame(&context, editor, Vec::new());
            }
            started.elapsed() / 10
        };
        let many = time(&mut editor);
        editor.filter = "board 0000".to_owned();
        let _ = frame(&context, &mut editor, Vec::new());
        let _ = frame(&context, &mut editor, Vec::new());
        let held = editor.answer.as_ref().map_or(0, |(_, answer)| answer.len());
        let few = time(&mut editor);
        println!("catalog window: a frame costs {many:.0?} over a 100 000-row answer and {few:.0?} over {held} rows");
        assert!(held < 100, "the filter narrowed the answer to ten rows");
    }

    #[test]
    fn a_keystroke_goes_to_the_worker_and_the_frame_keeps_the_last_answer() {
        // A keystroke costs the worker, not the frame: the filter writes view state, the frame draws
        // the answer it holds, and the shell is handed the question to run (ADR 0257).
        let root = folder("catalogue-worker");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(testkit::sample_catalog()));
        editor.filter = "board".to_owned();
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "Chipboard"), "the filter answered the sample board");
        assert_eq!(editor.answer.as_ref().map(|(_, answer)| answer.len()), Some(1));
        let held = editor.answer.as_ref().map(|(_, answer)| answer.len());

        let typed = egui::Event::Text("nothing matches this".to_owned());
        let _ = frame(&context, &mut editor, vec![typed]);
        assert_eq!(editor.answer.as_ref().map(|(_, answer)| answer.len()), held, "the frame drew what it held");
        assert!(editor.take_query().is_none(), "the filter is unchanged, so nothing is asked");
        editor.filter = "nothing matches this".to_owned();
        let _ = frame(&context, &mut editor, Vec::new());
        let asked = editor.take_query().expect("the shell is handed the new question");
        assert_eq!(asked.text, "nothing matches this", "and it carries the keystroke");
    }

    #[test]
    fn a_tab_switch_keeps_the_filter_the_kind_and_the_open_folder() {
        let root = folder("catalogue-keeps-place");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(testkit::sample_catalog()));
        editor.filter = "chip".to_owned();
        editor.kind = Some(KindCode::new(1).expect("a kind code"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "Chipboard"), "the filter and the kind answered the board");
        editor.folder = FolderFilter::Unfiled;

        click(&context, &mut editor, &drawn, "Registries");
        let registries = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &registries, "Library");
        let _ = frame(&context, &mut editor, Vec::new());
        assert_eq!(editor.filter, "chip", "the filter survived the switch");
        assert_eq!(editor.kind.map(|kind| kind.get()), Some(1), "and so did the kind");
        assert_eq!(editor.folder, FolderFilter::Unfiled, "and the open folder");
        assert_eq!(
            editor.answer.as_ref().map(|(_, answer)| answer.len()),
            Some(0),
            "the sample board is filed, so nothing is unfiled"
        );
    }

    #[test]
    fn the_keyboard_walks_the_table_and_enter_opens_the_card() {
        let root = folder("catalogue-keyboard");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(many_records(3)));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let _ = frame(&context, &mut editor, Vec::new());
        let ids: Vec<ItemId> = editor.answer.as_ref().expect("an answer").1.ids().to_vec();
        assert_eq!(ids.len(), 3);

        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(&context, &mut editor, vec![key(egui::Key::ArrowDown)]);
        let _ = frame(&context, &mut editor, vec![key(egui::Key::ArrowDown)]);
        assert_eq!(editor.cursor, Some(1), "the second row is the one the keyboard walked to");
        let _ = frame(&context, &mut editor, vec![key(egui::Key::Enter)]);
        assert_eq!(editor.open_item(), Some(ids[1]), "and Enter opened it in the card");
    }

    #[test]
    fn a_slug_follows_a_name_until_the_person_types_their_own() {
        assert_eq!(slug_of("White melamine 18 mm"), "white-melamine-18-mm");
        assert_eq!(slug_of("  Oak / veneer  "), "oak-veneer");
    }

    /// A package that carries one rule answered over a continuous range, as a supplier's table is.
    fn range_folder(name: &str) -> PathBuf {
        let root = folder(name);
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("rules")).expect("the rules folder");
        std::fs::write(
            package.join("rules").join("overlay-table.json"),
            json!({
                "version": 1,
                "id": "overlay-table",
                "rule": "overlay",
                "label": "Overlay table",
                "family": "hardware",
                "owner": { "kind": "standard" },
                "axes": [{ "kind": "range", "key": "overlay", "type": "length", "min": 0, "max": 24000 }],
                "result": [{ "key": "length", "type": "length", "required": true }],
                "cells": [{
                    "keys": [{ "from": 0, "to": 24000 }],
                    "result": { "length": 12000 }
                }]
            })
            .to_string(),
        )
        .expect("the rule table");
        let mut manifest = ManifestWire::new(1, "Starter");
        manifest.rules.push("overlay-table".to_owned());
        std::fs::write(package.join("manifest.json"), serde_json::to_string(&manifest).expect("a manifest"))
            .expect("the manifest");
        root
    }

    /// A writable package with a fastener kind and two rules, one fastener and one hardware.
    fn fastener_folder(name: &str) -> PathBuf {
        let root = folder(name);
        let package = root.join("packages").join("starter");
        std::fs::write(
            package.join("registry.json"),
            json!({
                "version": REGISTRY_VERSION,
                "properties": [
                    { "code": 1, "slug": "length", "label": "Length", "type": "length", "min_um": 1000, "max_um": 6000000 },
                    { "code": 2, "slug": "layout-rule", "label": "Layout rule", "type": "rule", "family": "fastener" }
                ],
                "kinds": [{
                    "code": 1, "slug": "fastener", "label": "Fastener",
                    "accepts": [1, 2], "required": [1, 2]
                }]
            })
            .to_string(),
        )
        .expect("the fastener registry");
        let rules = package.join("rules");
        std::fs::create_dir_all(&rules).expect("the rules folder");
        std::fs::write(
            rules.join("system-32-side.json"),
            json!({
                "version": 1,
                "id": "system-32-side",
                "rule": "side-panel-pattern",
                "label": "System 32 row on a side panel",
                "family": "fastener",
                "owner": { "kind": "standard" },
                "axes": [{ "kind": "values", "key": "thickness", "type": "length", "values": [18000] }],
                "result": [
                    { "key": "pattern", "type": "positions", "required": true },
                    { "key": "min-wall", "type": "length", "required": true },
                    { "key": "engagement", "type": "length", "required": true }
                ],
                "cells": [{
                    "keys": [18000],
                    "result": {
                        "pattern": { "pitch": 32000, "setback": 37000, "min_corner": 32000, "count": { "kind": "fit" } },
                        "min-wall": 4000,
                        "engagement": 12000
                    }
                }]
            })
            .to_string(),
        )
        .expect("the fastener rule");
        std::fs::write(
            rules.join("hinge-table.json"),
            json!({
                "version": 1,
                "id": "hinge-table",
                "rule": "overlay-rule",
                "label": "Hinge table",
                "family": "hardware",
                "owner": { "kind": "standard" },
                "axes": [{ "kind": "values", "key": "thickness", "type": "length", "values": [18000] }],
                "result": [{ "key": "length", "type": "length", "required": true }],
                "cells": [{ "keys": [18000], "result": { "length": 12000 } }]
            })
            .to_string(),
        )
        .expect("the hardware rule");
        let mut manifest = ManifestWire::new(1, "Starter");
        manifest.rules = vec!["system-32-side".to_owned(), "hinge-table".to_owned()];
        std::fs::write(package.join("manifest.json"), serde_json::to_string(&manifest).expect("a manifest"))
            .expect("the manifest");
        root
    }

    #[test]
    fn a_new_fastener_offers_the_fastener_rules_and_refuses_to_save_with_none() {
        // O45: the card picks the layout rule from the rules the package holds; a record with no
        // rule is refused before anything is written, and a picked rule survives the save.
        let root = fastener_folder("catalogue-fastener-rule");
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "the folder reads: {:?}", editor.refusal());
        editor.new_item(Lang::En);
        let rule_code = editor
            .catalogue()
            .and_then(|catalogue| catalogue.properties().by_slug("layout-rule"))
            .expect("the row")
            .code();
        let draft = editor.draft.as_mut().expect("a new fastener record");
        draft.name = "Dowel 8 x 30".to_owned();
        draft.slug = "dowel-8-30".to_owned();
        assert!(
            matches!(draft.values.get(&rule_code), Some(ValueDraft::Rule(None))),
            "a new record starts on no rule and has to choose one"
        );
        let refusal = editor.save(Lang::En).expect_err("no rule chosen is not a record");
        assert!(refusal.contains("layout-rule"), "the sentence names the row: {refusal}");
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), before, "nothing was written");

        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "No rule"), "the card draws the empty picker");
        click(&context, &mut editor, &drawn, "No rule");
        let opened = frame(&context, &mut editor, Vec::new());
        let offered = words(&opened);
        assert!(
            offered.iter().any(|text| text == "side-panel-pattern"),
            "the picker offers the fastener rule: {offered:?}"
        );
        assert!(!offered.iter().any(|text| text == "overlay-rule"), "and not a hardware rule: {offered:?}");

        let draft = editor.draft.as_mut().expect("the draft is still open");
        draft.values.insert(rule_code, ValueDraft::Rule(Some("side-panel-pattern".to_owned())));
        let id = editor.save(Lang::En).expect("a record naming a rule the package holds saves");
        let catalogue = editor.catalogue().expect("read back");
        let saved = catalogue.item(id).expect("the record the card wrote");
        assert_eq!(
            saved.prop(rule_code),
            Some(&PropertyValue::Rule("side-panel-pattern".to_owned())),
            "the file carries the rule reference"
        );
        assert_eq!(catalogue.rule_name(saved, "layout-rule"), Some("side-panel-pattern"));
    }

    #[test]
    fn a_rule_authored_in_the_registries_tab_is_saved_and_read_back() {
        // O44's Done: a rule is created in the window with its axes and its result, saved, reloaded.
        let root = folder("catalogue-rule-save");
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        assert!(!editor.read_only(), "a connected package is writable");
        editor.new_rule(Lang::En);
        let draft = editor.rule.as_mut().expect("a new fastener rule");
        assert_eq!(draft.axes.len(), 1, "a fastener family keys on the thickness");
        assert_eq!(draft.fields.len(), 4, "and answers its three results and the length");
        draft.id = "shop-side".to_owned();
        draft.label = "Shop row".to_owned();
        let saved = editor.save_rule(Lang::En).expect("the save");
        assert_eq!(saved, Message::CatalogueRuleSaved.text(Lang::En));
        assert_eq!(editor.status(), Some(saved.as_str()), "the sentence is the status line");

        let catalogue = editor.catalogue().expect("read back");
        let table = catalogue.rule("shop-side").expect("the rule the window wrote");
        assert_eq!(table.label(), "Shop row");
        assert_eq!(table.rule().as_str(), "side-panel-pattern");
        assert_eq!(table.cells().len(), 1, "one thickness, one answer");
        assert_eq!(editor.open_rule(), Some("shop-side"), "the editor keeps the table it saved");
        assert!(editor.rule.as_ref().is_some_and(|draft| !draft.is_new), "and it is no longer new");
        assert_ne!(FolderSource::at(&root).revision().expect("a stamp"), before, "the revision moved");
        let manifest = FolderSource::at(&root).manifest("starter").expect("the manifest");
        assert_eq!(manifest.rules, vec!["shop-side".to_owned()], "the package names the table");
    }

    #[test]
    fn a_wider_axis_answers_a_row_per_position_before_it_is_saved() {
        let root = folder("catalogue-rule-grid");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_rule(Lang::En);
        let draft = editor.rule.as_mut().expect("a new rule");
        draft.id = "shop-side".to_owned();
        draft.axes.first_mut().expect("the thickness axis").max = 20.0;
        let saved = editor.save_rule(Lang::En).expect("the save");
        assert_eq!(saved, Message::CatalogueRuleSaved.text(Lang::En));
        let table = editor.catalogue().and_then(|catalogue| catalogue.rule("shop-side")).expect("the table");
        assert_eq!(table.cells().len(), 3, "16, 18 and 20 mm are three answers, drawn from the axis");
        // The cell the draft started on keeps the starter's numbers; the two rows the wider axis
        // added are the person's to fill, and the table is complete without inventing numbers.
        let engagement = table.fields().iter().find(|field| field.key().as_str() == "engagement").expect("the field");
        let values: Vec<Option<&catalog::RuleValue>> =
            table.cells().iter().map(|cell| cell.value(engagement.key())).collect();
        assert_eq!(
            values.first().and_then(|value| *value),
            Some(&catalog::RuleValue::Length(Length::from_micrometres(12_000))),
            "the row the draft was created on keeps its number"
        );
        assert!(values.iter().all(Option::is_some), "every answer carries the required field");
    }

    #[test]
    fn a_table_the_reader_refuses_is_a_sentence_and_leaves_the_folder_alone() {
        let root = folder("catalogue-rule-refused");
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_rule(Lang::En);
        editor.rule.as_mut().expect("a new rule").fields.clear();
        let refusal = editor.save_rule(Lang::En).expect_err("a table with no result is refused");
        assert!(refusal.contains("no result"), "{refusal}");
        assert_eq!(editor.status(), Some(refusal.as_str()));
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), before, "nothing was written");
        assert!(!root.join("packages").join("starter").join("rules").exists(), "and no folder was made");
    }

    #[test]
    fn a_range_table_is_listed_but_the_window_says_it_does_not_edit_it() {
        // A supplier's hardware table is answered in bands; the window draws a grid of points, so it
        // reads the table and refuses the edit with a sentence rather than rewriting its spans.
        let root = range_folder("catalogue-rule-range");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some_and(|catalogue| catalogue.rule("overlay-table").is_some()), "it loads");
        editor.select_rule("overlay-table", Lang::En);
        assert!(editor.rule.is_none(), "the window opens no draft over spans");
        assert_eq!(editor.status(), Some(Message::CatalogueRuleNotEditable.text(Lang::En)));
    }

    #[test]
    fn the_registries_tab_lists_a_rule_with_its_axes_and_its_result() {
        let root = folder("catalogue-rule-listed");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_rule(Lang::En);
        let draft = editor.rule.as_mut().expect("a new rule");
        draft.id = "shop-side".to_owned();
        draft.label = "Shop row".to_owned();
        editor.save_rule(Lang::En).expect("the save");

        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Registries");
        let directory = frame(&context, &mut editor, Vec::new());
        let listed = words(&directory);
        assert!(listed.iter().any(|text| text.contains("Shop row")), "the row: {listed:?}");
        assert!(listed.iter().any(|text| text.contains("thickness")), "its axes: {listed:?}");
        assert!(listed.iter().any(|text| text.contains("min-wall")), "its result fields: {listed:?}");

        // The row opens the table, whose axes and fields the editor draws as its own headings.
        editor.select_rule("shop-side", Lang::En);
        let opened = frame(&context, &mut editor, Vec::new());
        let drawn_words = words(&opened);
        for word in ["thickness", "length", "pattern", "min-wall", "engagement", "Shop row"] {
            assert!(drawn_words.iter().any(|text| text == word), "the editor draws `{word}`: {drawn_words:?}");
        }
    }

    #[test]
    fn the_starter_package_is_read_only_and_the_window_says_so() {
        // Nomenclature §13: a folder that lists no package is the starter package; ADR 0148 makes the
        // bundled default read-only, so the first-run window lists its rule and writes nothing.
        let root = testkit::scratch_dir("catalogue-starter-read-only");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.read_only(), "the bundled package is read-only");
        assert_eq!(editor.catalogue().map(|catalogue| catalogue.rules().len()), Some(1), "it lists its own rule");
        editor.new_rule(Lang::En);
        assert_eq!(editor.status(), Some(Message::CatalogueStarterReadOnly.text(Lang::En)));
        assert!(editor.rule.is_none(), "no draft is opened to be lost");
        assert!(!root.join("lock").exists(), "the window never takes the lock of a package it cannot write");
        editor.new_item(Lang::En);
        assert_eq!(editor.status(), Some(Message::CatalogueStarterReadOnly.text(Lang::En)));
    }

    #[test]
    fn a_rule_answered_in_bands_is_authored_and_read_back() {
        // A continuous range is authored as bands: one cell per band, and the last band ends on the
        // range's own end, which is the half-open span a `Range` axis tiles with.
        let root = folder("catalogue-rule-bands");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_rule(Lang::En);
        {
            let draft = editor.rule.as_mut().expect("a new rule");
            draft.id = "overlay-bands".to_owned();
            draft.rule = "overlay".to_owned();
            draft.family = RuleFamily::Hardware;
            draft.fields = vec![FieldDraft::new("length", FieldType::Length, true)];
            let axis = draft.axes.first_mut().expect("an axis");
            axis.key = "overlay".to_owned();
            axis.ty = AxisType::Length;
            axis.domain = Domain::Range;
            axis.min = 0.0;
            axis.max = 24.0;
            axis.step = 6.0;
            draft.cells = vec![CellDraft::default(); 4];
            for cell in &mut draft.cells {
                cell.values = vec![RuleValueDraft::Length(2.0)];
            }
        }
        editor.save_rule(Lang::En).expect("the save");
        let table = editor.catalogue().and_then(|catalogue| catalogue.rule("overlay-bands")).expect("the table");
        assert_eq!(table.cells().len(), 4, "0-6, 6-12, 12-18 and 18-24 mm");
        let last = table.cells().last().and_then(|cell| cell.keys().first().cloned());
        assert_eq!(
            last,
            Some(AxisKey::span(
                AxisValue::Length(Length::from_micrometres(18_000)),
                AxisValue::Length(Length::from_micrometres(24_000))
            )),
            "the last band ends on the range's own end"
        );
    }

    #[test]
    fn a_new_rule_cannot_take_the_id_of_a_table_the_directory_holds() {
        let root = folder("catalogue-rule-duplicate");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_rule(Lang::En);
        editor.rule.as_mut().expect("a new rule").id = "shop-side".to_owned();
        editor.save_rule(Lang::En).expect("the first save");
        editor.new_rule(Lang::En);
        editor.rule.as_mut().expect("a second rule").id = "shop-side".to_owned();
        let refusal = editor.save_rule(Lang::En).expect_err("the id is taken");
        assert_eq!(refusal, Message::CatalogueRuleExists.with(Lang::En, ["shop-side"]));
        assert_eq!(
            editor.catalogue().and_then(|catalogue| catalogue.rule("shop-side")).map(|t| t.label()),
            Some("Shop pattern")
        );
    }

    #[test]
    fn the_shared_save_button_saves_the_tab_the_person_is_looking_at() {
        // One Save key: it writes the record the Library tab edits and the rule the Registries tab
        // edits, because the tab is a place and the person's press means what is on the screen.
        let root = folder("catalogue-save-tab");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_rule(Lang::En);
        editor.rule.as_mut().expect("a new rule").id = "shop-side".to_owned();
        editor.tab = Tab::Registries;
        editor.save_active(Lang::En).expect("the registries tab saves its rule");
        assert!(editor.catalogue().is_some_and(|catalogue| catalogue.rule("shop-side").is_some()));
        editor.tab = Tab::Library;
        assert!(editor.save_active(Lang::En).is_err(), "the library tab has no record open to write");
    }

    #[test]
    fn a_record_is_filed_moved_and_listed_under_unfiled() {
        let root = folder("catalogue-filing");
        // Add one folder row to the package so the card can file a record.
        let mut editor = CatalogueEditor::open(&root);
        let package = editor.packages[0].clone();
        let mut registry = package.registry.clone();
        registry.folders.push(catalog::FolderWire {
            code: 1,
            slug: "sheets".to_owned(),
            label: "Sheets".to_owned(),
            parent: None,
        });
        registry.folders.push(catalog::FolderWire {
            code: 2,
            slug: "oak".to_owned(),
            label: "Oak".to_owned(),
            parent: None,
        });
        editor.save_registry_from_wire("starter", &registry, Lang::En).expect("the folder rows land");
        assert!(editor.catalogue().is_some(), "{:?}", editor.refusal());

        editor.new_item(Lang::En);
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "Oak shelf".to_owned();
        draft.slug = "oak-shelf".to_owned();
        draft.folder = Some(FolderCode::new(1).expect("a code"));
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
        draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("oak".to_owned()));
        let id = editor.save(Lang::En).expect("save filed");
        assert_eq!(
            editor.catalogue().and_then(|c| c.item(id)).and_then(NomenclatureItem::folder),
            Some(FolderCode::new(1).expect("a code"))
        );

        editor.select(id);
        editor.draft.as_mut().expect("open").folder = Some(FolderCode::new(2).expect("a code"));
        editor.save(Lang::En).expect("move between folders");
        assert_eq!(
            editor.catalogue().and_then(|c| c.item(id)).and_then(NomenclatureItem::folder),
            Some(FolderCode::new(2).expect("a code"))
        );

        editor.select(id);
        editor.draft.as_mut().expect("open").folder = None;
        editor.save(Lang::En).expect("unfile");
        assert_eq!(editor.catalogue().and_then(|c| c.item(id)).and_then(NomenclatureItem::folder), None);
    }

    #[test]
    fn a_new_kind_with_a_set_starts_its_records_at_the_sets_default() {
        let root = folder("catalogue-kind-set");
        let mut editor = CatalogueEditor::open(&root);
        let package = editor.packages[0].clone();
        let mut registry = package.registry.clone();
        registry.sets.push(catalog::SetWire {
            code: 1,
            slug: "panel".to_owned(),
            label: "Panel".to_owned(),
            entries: vec![catalog::SetEntryWire {
                property: 1,
                required: true,
                default: Some(PropertyValue::Length(Length::from_micrometres(22_000))),
            }],
        });
        registry.kinds.push(KindWire {
            code: 2,
            slug: "panel-blank".to_owned(),
            label: "Panel blank".to_owned(),
            accepts: Vec::new(),
            required: Vec::new(),
            sets: vec!["panel".to_owned()],
            axes: Vec::new(),
            traits: Vec::new(),
        });
        editor.save_registry_from_wire("starter", &registry, Lang::En).expect("the kind and set land");

        let catalogue = editor.catalogue().expect("read").clone();
        let id = ItemId::new(1, 9).expect("an id");
        let draft = Draft::new(id, KindCode::new(2).expect("a code"), &catalogue);
        match draft.values.get(&PropertyCode::new(1).expect("a code")) {
            Some(ValueDraft::Number(millimetres)) => {
                assert!((millimetres - 22.0).abs() < 1e-9, "the set's 22 mm default: {millimetres}")
            }
            other => panic!("the default was copied from the set: {other:?}"),
        }
    }

    #[test]
    fn a_save_into_a_read_only_package_is_refused_with_a_sentence() {
        let root = folder("catalogue-read-only");
        // Mark the package read-only in the directory's own list.
        std::fs::write(
            root.join("directory.json"),
            json!({ "version": 1, "packages": ["starter"], "read_only": ["starter"] }).to_string(),
        )
        .expect("the listing");
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.read_only_packages(), "the package is marked read-only");
        editor.new_item(Lang::En);
        assert!(editor.draft.is_none(), "a read-only package opens no new record draft");
        assert_eq!(editor.status(), Some(Message::CataloguePackageReadOnly.with(Lang::En, ["starter"]).as_str()));
        // A draft the window did not open still refuses at the save gate.
        let catalogue = editor.catalogue().cloned().expect("a catalogue");
        let mut draft =
            Draft::new(ItemId::new(1, 9).expect("an id"), KindCode::new(1).expect("a kind code"), &catalogue);
        draft.name = "Blocked".to_owned();
        draft.slug = "blocked".to_owned();
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
        editor.draft = Some(draft);
        let refusal = editor.save(Lang::En).expect_err("a read-only package refuses");
        assert!(refusal.contains("starter") && refusal.contains("read-only"), "{refusal}");
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), before, "nothing was written");
    }

    #[test]
    fn a_registry_row_is_authored_through_the_editor_and_round_trips() {
        let root = folder("catalogue-registry-editor");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_registry_row(RegistryFields::folder(0));
        let mut edit = editor.registry_edit.clone().expect("an open editor");
        edit.fields =
            RegistryFields::Folder { code: 7, slug: "edge".to_owned(), label: "Edge".to_owned(), parent: None };
        editor.registry_edit = Some(edit);
        editor.save_registry_edit(Lang::En).expect("the folder row saves");
        let catalogue = editor.catalogue().expect("read back");
        let folder = catalogue.folders().by_slug("edge").expect("the folder read back");
        assert_eq!(folder.code().get(), 7);
        assert_eq!(folder.label(), "Edge");
    }

    #[test]
    fn a_record_is_filed_by_dragging_it_onto_a_folder() {
        let root = folder("catalogue-drag");
        let mut editor = CatalogueEditor::open(&root);
        let package = editor.packages[0].clone();
        let mut registry = package.registry.clone();
        registry.folders.push(catalog::FolderWire {
            code: 1,
            slug: "sheets".to_owned(),
            label: "Sheets".to_owned(),
            parent: None,
        });
        editor.save_registry_from_wire("starter", &registry, Lang::En).expect("the folder lands");
        editor.new_item(Lang::En);
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "Oak shelf".to_owned();
        draft.slug = "oak-shelf".to_owned();
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
        draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("oak".to_owned()));
        let id = editor.save(Lang::En).expect("the record lands unfiled");
        assert_eq!(editor.catalogue().and_then(|c| c.item(id)).and_then(NomenclatureItem::folder), None);

        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let second = frame(&context, &mut editor, Vec::new());
        let from = second
            .iter()
            .find(|(text, _)| text == "Oak shelf")
            .map(|(_, rect)| rect.center())
            .expect("the table draws the record");
        let to = second
            .iter()
            .find(|(text, _)| text == "Sheets")
            .map(|(_, rect)| rect.center())
            .expect("the navigator draws the folder");
        let pointer = |pos, pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ]
        };
        let _ = frame(&context, &mut editor, pointer(from, true));
        let _ = frame(&context, &mut editor, vec![egui::Event::PointerMoved(to)]);
        let _ = frame(&context, &mut editor, vec![egui::Event::PointerMoved(to)]);
        let _ = frame(&context, &mut editor, pointer(to, false));
        assert_eq!(
            editor.catalogue().and_then(|c| c.item(id)).and_then(NomenclatureItem::folder),
            Some(FolderCode::new(1).expect("a code")),
            "the drop filed the record: {:?}",
            editor.status()
        );
    }

    #[test]
    fn a_new_subfolder_is_drawn_at_once_and_a_delete_with_a_child_is_refused() {
        let root = folder("catalogue-subfolder");
        let mut editor = CatalogueEditor::open(&root);
        let package = editor.packages[0].clone();
        let mut registry = package.registry.clone();
        registry.folders.push(catalog::FolderWire {
            code: 1,
            slug: "materials".to_owned(),
            label: "Materials".to_owned(),
            parent: None,
        });
        editor.save_registry_from_wire("starter", &registry, Lang::En).expect("the folder lands");
        editor.folder = FolderFilter::Filed(FolderCode::new(1).expect("a code"));
        editor.open_new_subfolder(FolderCode::new(1).expect("a code"), Lang::En);
        let mut edit = editor.registry_edit.clone().expect("a subfolder draft");
        if let RegistryFields::Folder { slug, label, .. } = &mut edit.fields {
            *slug = "sheets".to_owned();
            *label = "Sheets".to_owned();
        }
        editor.registry_edit = Some(edit);
        editor.save_registry_edit(Lang::En).expect("the subfolder saves");
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "Materials"), "the parent is still drawn");
        // Expand the parent so the child row is drawn: open it through the frame button is fragile,
        // so the window state holds the branch open the way a press would.
        editor.open.insert(FolderCode::new(1).expect("a code"));
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&drawn).iter().any(|text| text == "Sheets"),
            "the new subfolder is drawn at once: {:?}",
            words(&drawn)
        );

        // Deleting the parent while it still has the child is refused and names it in the status line.
        let refusal = editor.delete_folder(FolderCode::new(1).expect("a code"), Lang::En).expect_err("the child stays");
        assert!(refusal.contains("folder") && refusal.contains("2"), "{refusal}");
        assert!(editor.status().is_some_and(|text| text.contains("folder")), "{:?}", editor.status());
    }

    #[test]
    fn a_hundred_records_take_one_edit_and_one_revision_and_the_bar_names_them() {
        let root = folder("catalogue-bulk-edit");
        let mut writer = FolderWriter::open(&root).expect("the lock");
        let package = "starter";
        let kind = KindCode::new(1).expect("a kind code");
        let mut items = Vec::new();
        for serial in 1..=100u32 {
            let props = BTreeMap::from([
                (PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(18_000))),
                (PropertyCode::new(2).expect("a code"), PropertyValue::Text(format!("decor-{serial:03}"))),
            ]);
            items.push(
                NomenclatureItem::new(
                    ItemId::new(1, serial).expect("an id"),
                    kind,
                    format!("Board {serial:03}"),
                    Slug::new(format!("board-{serial:03}")).expect("a slug"),
                    props,
                )
                .expect("a record"),
            );
        }
        writer.save_items(package, &items).expect("the records land");
        writer.close();
        let versions_before = FolderSource::at(&root).manifest(package).expect("manifest").package_version;

        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "{:?}", editor.refusal());
        let ids: Vec<ItemId> = (1..=100).map(|serial| ItemId::new(1, serial).expect("an id")).collect();
        editor.select_records(ids);
        assert_eq!(editor.selected_count(), 100);
        let fields = editor.bulk_fields();
        assert!(fields.contains(&PropertyCode::new(1).expect("a code")));
        assert!(fields.contains(&PropertyCode::new(2).expect("a code")));

        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text.contains("100 selected")), "{:?}", words(&drawn));

        let sentence = editor
            .apply_bulk_values(
                &[(PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(22_000)))],
                Lang::En,
            )
            .expect("one bulk write");
        assert!(sentence.contains("100"), "{sentence}");
        let versions_after = FolderSource::at(&root).manifest(package).expect("manifest").package_version;
        assert_eq!(versions_after, versions_before + 1, "one write moves the manifest once");
        let catalogue = editor.catalogue().expect("read back");
        assert_eq!(
            catalogue
                .items()
                .filter(|item| item.prop(PropertyCode::new(1).expect("a code"))
                    == Some(&PropertyValue::Length(Length::from_micrometres(22_000))))
                .count(),
            100,
            "every selected record was written"
        );
    }

    #[test]
    fn a_field_no_selected_kind_accepts_is_not_offered_and_a_refusal_writes_nothing() {
        let root = folder("catalogue-bulk-fields");
        let mut writer = FolderWriter::open(&root).expect("the lock");
        let package_folder = root.join("packages").join("starter");
        let mut registry: RegistryWire =
            serde_json::from_str(&std::fs::read_to_string(package_folder.join("registry.json")).expect("registry"))
                .expect("a registry");
        registry.kinds.push(KindWire {
            code: 2,
            slug: "decor-only".to_owned(),
            label: "Decor only".to_owned(),
            accepts: vec![2],
            required: vec![2],
            sets: Vec::new(),
            axes: Vec::new(),
            traits: Vec::new(),
        });
        writer.save_registry("starter", &registry).expect("the second kind lands");
        let one = NomenclatureItem::new(
            ItemId::new(1, 1).expect("an id"),
            KindCode::new(1).expect("a kind"),
            "Board".to_owned(),
            Slug::new("board").expect("a slug"),
            BTreeMap::from([
                (PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(18_000))),
                (PropertyCode::new(2).expect("a code"), PropertyValue::Text("oak".to_owned())),
            ]),
        )
        .expect("a record");
        let two = NomenclatureItem::new(
            ItemId::new(1, 2).expect("an id"),
            KindCode::new(2).expect("a kind"),
            "Decor".to_owned(),
            Slug::new("decor").expect("a slug"),
            BTreeMap::from([(PropertyCode::new(2).expect("a code"), PropertyValue::Text("white".to_owned()))]),
        )
        .expect("a record");
        writer.save_items("starter", &[one, two]).expect("the records land");
        writer.close();
        let versions_before = FolderSource::at(&root).manifest("starter").expect("manifest").package_version;

        let mut editor = CatalogueEditor::open(&root);
        editor.select_records([ItemId::new(1, 1).expect("an id"), ItemId::new(1, 2).expect("an id")]);
        let fields = editor.bulk_fields();
        assert!(fields.contains(&PropertyCode::new(2).expect("a code")), "both kinds accept the decor");
        assert!(!fields.contains(&PropertyCode::new(1).expect("a code")), "not every kind accepts a thickness");

        // A code a selected kind refuses is a refusal naming the record, and nothing is written.
        let refusal = editor
            .apply_bulk_values(
                &[(PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(18_000)))],
                Lang::En,
            )
            .expect_err("one kind refuses the field");
        assert!(refusal.contains("1-2"), "{refusal}");
        // A value outside the property's range is refused by the loader's own rules.
        let refusal = editor
            .apply_bulk_values(
                &[(PropertyCode::new(2).expect("a code"), PropertyValue::Text("x".repeat(60)))],
                Lang::En,
            )
            .expect_err("a 60-character decor is outside the row");
        assert!(!refusal.is_empty());
        assert_eq!(
            FolderSource::at(&root).manifest("starter").expect("manifest").package_version,
            versions_before,
            "no refused edit moved the revision"
        );
    }

    #[test]
    fn a_destructive_bulk_edit_asks_once_before_it_writes() {
        let root = folder("catalogue-bulk-archive");
        let mut writer = FolderWriter::open(&root).expect("the lock");
        let item = NomenclatureItem::new(
            ItemId::new(1, 1).expect("an id"),
            KindCode::new(1).expect("a kind"),
            "Board".to_owned(),
            Slug::new("board").expect("a slug"),
            BTreeMap::from([
                (PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(18_000))),
                (PropertyCode::new(2).expect("a code"), PropertyValue::Text("oak".to_owned())),
            ]),
        )
        .expect("a record");
        writer.save_items("starter", &[item]).expect("the record lands");
        writer.close();
        let versions_before = FolderSource::at(&root).manifest("starter").expect("manifest").package_version;
        let mut editor = CatalogueEditor::open(&root);
        editor.select_records([ItemId::new(1, 1).expect("an id")]);
        editor.bulk_confirm = Some((BulkConfirm::Archive, 1));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&drawn)
                .iter()
                .any(|text| text.contains("confirm") || text.contains("Confirm") || text.contains("archive")),
            "{:?}",
            words(&drawn)
        );
        assert_eq!(
            FolderSource::at(&root).manifest("starter").expect("manifest").package_version,
            versions_before,
            "the question itself writes nothing"
        );
        editor.confirm_bulk(Lang::En).expect("the confirmed archive writes");
        assert!(
            editor
                .catalogue()
                .and_then(|c| c.item(ItemId::new(1, 1).expect("an id")))
                .is_some_and(NomenclatureItem::is_archived)
        );
    }

    /// A package with one priced record and one supplier quote.
    fn priced_record_folder(
        name: &str,
        currency_code: &str,
        scale: u32,
        price_minor: u64,
        quote_minor: u64,
    ) -> PathBuf {
        let root = testkit::scratch_dir(name);
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::write(root.join("directory.json"), json!({ "version": 1, "packages": ["starter"] }).to_string())
            .expect("the connected list");
        let manifest = ManifestWire::new(1, "Starter");
        std::fs::write(package.join("manifest.json"), serde_json::to_string(&manifest).expect("a manifest"))
            .expect("the manifest");
        let registry = RegistryWire {
            version: REGISTRY_VERSION,
            axes: Vec::new(),
            kinds: vec![KindWire {
                code: 1,
                slug: "sheet-material".to_owned(),
                label: "Sheet material".to_owned(),
                accepts: vec![1, 2],
                required: vec![1],
                sets: Vec::new(),
                axes: Vec::new(),
                traits: vec![
                    serde_json::from_str("\"sheet\"").expect("a trait"),
                    serde_json::from_str("\"price-sheet\"").expect("a trait"),
                ],
            }],
            properties: vec![
                PropertyWire {
                    code: 1,
                    slug: "thickness".to_owned(),
                    label: "Thickness".to_owned(),
                    mode: catalog::PropertyMode::Single,
                    ty: PropertyTypeWire::Length { min_um: 1_000, max_um: 40_000 },
                },
                PropertyWire {
                    code: 2,
                    slug: "price".to_owned(),
                    label: "Price".to_owned(),
                    mode: catalog::PropertyMode::Single,
                    ty: PropertyTypeWire::Money,
                },
            ],
            sets: Vec::new(),
            units: Vec::new(),
            folders: Vec::new(),
            families: Vec::new(),
            systems: Vec::new(),
        };
        let mut registry = serde_json::to_value(&registry).expect("a registry");
        registry["systems"] = json!([{ "id": "erp", "label": "ERP" }]);
        std::fs::write(package.join("registry.json"), registry.to_string()).expect("the registry");
        let currency = Currency::new(currency_code, scale).expect("a currency");
        let price = Price::imported(
            Money::from_minor(price_minor),
            currency.clone(),
            catalog::ExternalSystemId::new("erp").expect("a system"),
            catalog::Date::new(2026, 11, 20).expect("a date"),
        );
        let props = json!({
            "thickness": { "type": "length", "value": 18000 },
            "price": serde_json::to_value(PropertyValue::Money(price)).expect("a price value")
        });
        std::fs::write(
            package.join("items").join("sheet-material-1.json"),
            json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak board", "slug": "oak-board",
                "props": props
            })
            .to_string(),
        )
        .expect("the record");
        let overlays = package.join("overlays");
        std::fs::create_dir_all(&overlays).expect("the overlays folder");
        std::fs::write(
            overlays.join("erp-prices.json"),
            json!({
                "version": 1, "kind": "price", "source": "erp", "currency": currency_code,
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "price_minor": quote_minor }]
            })
            .to_string(),
        )
        .expect("the quote");
        root
    }

    #[test]
    fn save_active_routes_an_open_registry_row_and_an_open_rule() {
        // O47: Registries Save and Ctrl+S route to the row the person is editing, not always the rule.
        let root = folder("catalogue-save-route");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_registry_row(RegistryFields::folder(0));
        let mut edit = editor.registry_edit.clone().expect("an open registry row");
        edit.fields =
            RegistryFields::Folder { code: 7, slug: "edge".to_owned(), label: "Edge".to_owned(), parent: None };
        editor.registry_edit = Some(edit);
        editor.tab = Tab::Registries;
        editor.save_active(Lang::En).expect("the open registry row saves");
        assert!(
            editor.catalogue().and_then(|c| c.folders().by_slug("edge")).is_some(),
            "the folder row reached the package"
        );
        assert!(editor.registry_edit.is_none(), "the saved row closes after the reload");

        editor.new_rule(Lang::En);
        editor.rule.as_mut().expect("a new rule").id = "shop-side-2".to_owned();
        editor.tab = Tab::Registries;
        editor.save_active(Lang::En).expect("the open rule saves");
        assert!(
            editor.catalogue().and_then(|c| c.rule("shop-side-2")).is_some(),
            "a rule still saves through the same tab"
        );
    }

    #[test]
    fn a_bulk_values_confirmation_names_the_fields_and_the_count() {
        // O47: the values confirmation is its own sentence, not the archive one.
        let root = folder("catalogue-bulk-values-confirm");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_item(Lang::En);
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "Oak shelf".to_owned();
        draft.slug = "oak-shelf".to_owned();
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
        draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("oak".to_owned()));
        let id = editor.save(Lang::En).expect("the record saves");
        editor.select_records([id]);
        editor.bulk_drafts.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("white".to_owned()));
        editor.bulk_dirty.insert(PropertyCode::new(2).expect("a code"));
        editor.apply_bulk_drafts(Lang::En).expect("the confirmation waits");
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = words(&frame(&context, &mut editor, Vec::new()));
        let expected = Message::CatalogueConfirmValues.with(Lang::En, [1]);
        let archive = Message::CatalogueConfirmArchive.with(Lang::En, [1]);
        assert!(drawn.iter().any(|text| text == &expected), "the values sentence is drawn: {drawn:?}");
        assert!(!drawn.iter().any(|text| text == &archive), "the archive sentence is not reused: {drawn:?}");
        editor.confirm_bulk(Lang::En).expect("the confirmed write runs");
        let saved = editor.catalogue().and_then(|c| c.item(id)).expect("the record");
        assert_eq!(saved.prop(PropertyCode::new(2).expect("a code")), Some(&PropertyValue::Text("white".to_owned())));
    }

    #[test]
    fn prices_are_shown_in_human_units_and_untouched_provenance_survives_a_save() {
        // O47: RUB 100 prints 1234.50 not 123450; the card scrubs major units and Where to buy quotes
        // them; a rename preserves the imported price's source and date; JPY scale 1 stays whole.
        let root = priced_record_folder("catalogue-price-human", "RUB", 100, 123_450, 999_050);
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "{:?}", editor.refusal());
        let id = ItemId::new(1, 1).expect("an id");
        editor.select(id);
        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(id).expect("the record");
        assert_eq!(cell(&catalogue, item, CatalogueColumn::Price, Lang::En), "1234.50 RUB / sheet");
        let original = match item.prop(PropertyCode::new(2).expect("a code")) {
            Some(PropertyValue::Money(price)) => price.clone(),
            other => panic!("the record carries a price: {other:?}"),
        };
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = words(&frame(&context, &mut editor, Vec::new()));
        assert!(drawn.iter().any(|text| text == "1234.5"), "the card shows major units: {drawn:?}");
        assert!(drawn.iter().any(|text| text == "RUB / sheet"), "the price row shows its currency and unit: {drawn:?}");
        assert!(
            drawn.iter().any(|text| text == "9990.50 RUB"),
            "the quote cell shows its amount in major units: {drawn:?}"
        );
        assert!(drawn.iter().any(|text| text == "2026-11-20"), "the quote row shows its date: {drawn:?}");
        for expected in ["Preferred source", "Add quote", "Add stock", "Quote", "On hand"] {
            assert!(drawn.iter().any(|text| text == expected), "the card draws `{expected}`: {drawn:?}");
        }
        assert!(!drawn.iter().any(|text| text.contains("999050")), "no raw minor units: {drawn:?}");
        assert!(!drawn.iter().any(|text| text == "123450" || text == "1234.50"), "no raw minor units");

        editor.draft.as_mut().expect("the open record").name = "Oak board renamed".to_owned();
        editor.save(Lang::En).expect("the rename saves");
        let saved = editor.catalogue().and_then(|c| c.item(id)).expect("saved record");
        let price = match saved.prop(PropertyCode::new(2).expect("a code")) {
            Some(PropertyValue::Money(price)) => price.clone(),
            other => panic!("the saved record carries its price: {other:?}"),
        };
        assert_eq!(price, original, "the untouched price keeps its amount, currency, source and date");

        let jpy = priced_record_folder("catalogue-price-yen", "JPY", 1, 1234, 5000);
        let mut yen = CatalogueEditor::open(&jpy);
        let catalogue = yen.catalogue().expect("read").clone();
        let item = catalogue.item(id).expect("the yen record");
        assert_eq!(cell(&catalogue, item, CatalogueColumn::Price, Lang::En), "1234 JPY / sheet");
        yen.select(id);
    }

    #[test]
    fn a_price_draft_preserves_an_untouched_import_and_types_an_edited_one() {
        let currency = Currency::new("RUB", 100).expect("a currency");
        let imported = Price::imported(
            Money::from_minor(123_450),
            currency,
            catalog::ExternalSystemId::new("erp").expect("a system"),
            catalog::Date::new(2026, 11, 20).expect("a date"),
        );
        let ty = PropertyType::Money;
        let draft = ValueDraft::of(&ty, &PropertyValue::Money(imported.clone()), None);
        assert_eq!(
            draft,
            ValueDraft::Money { minor: 123_450, price: Some(imported.clone()) },
            "the card reads the amount in whole minor units exactly"
        );
        assert_eq!(
            draft.to_value(&ty, None).expect("the untouched value"),
            PropertyValue::Money(imported.clone()),
            "an untouched price keeps its source and date"
        );
        let edited = ValueDraft::Money { minor: 123_451, price: Some(imported) };
        match edited.to_value(&ty, None).expect("the edited value") {
            PropertyValue::Money(price) => {
                assert_eq!(price.value().minor(), 123_451);
                assert_eq!(price.source(), &catalog::PriceSource::Typed, "an edited amount is typed");
                assert_eq!(price.date(), None);
                assert_eq!(price.currency().code(), "RUB");
            }
            other => panic!("a price value: {other:?}"),
        }
    }

    #[test]
    fn a_dirty_draft_is_shown_and_guards_a_switch_and_close() {
        let root = folder("catalogue-dirty-guard");
        let mut editor = CatalogueEditor::open(&root);
        let mut saved = Vec::new();
        for name in ["First", "Second"] {
            editor.new_item(Lang::En);
            let draft = editor.draft.as_mut().expect("a new record");
            draft.name = name.to_owned();
            draft.slug = slug_of(name);
            draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
            draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("oak".to_owned()));
            saved.push(editor.save(Lang::En).expect("the record saves"));
        }
        let [first, second] = saved.as_slice() else { panic!("two records") };
        editor.select(*first);
        editor.draft.as_mut().expect("the open record").name = "Edited".to_owned();
        assert!(editor.is_dirty(), "an edited draft is dirty");
        editor.select(*second);
        assert_eq!(editor.open_item(), Some(*first), "a dirty switch waits for the guard");
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        let painted = words(&drawn);
        assert!(painted.iter().any(|text| text == "Unsaved changes"), "the card says it is dirty: {painted:?}");
        assert!(painted.iter().any(|text| text == "Discard changes"), "the guard offers Discard: {painted:?}");
        click(&context, &mut editor, &drawn, "Discard changes");
        assert_eq!(editor.open_item(), Some(*second), "Discard continues to the other record");
        assert!(!editor.is_dirty());

        editor.draft.as_mut().expect("the open record").name = "Edited again".to_owned();
        editor.select(*first);
        assert_eq!(editor.open_item(), Some(*second), "the guard asks again");
        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Save and continue");
        assert_eq!(editor.open_item(), Some(*first), "Save continues after writing the draft");
        assert_eq!(
            editor.catalogue().and_then(|c| c.item(*second)).map(NomenclatureItem::name),
            Some("Edited again"),
            "the guard's Save wrote the edited record"
        );
        assert!(!editor.is_dirty());

        editor.draft.as_mut().expect("the open record").name = "Before close".to_owned();
        assert!(editor.request_close(), "a dirty close is intercepted");
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "Discard changes"), "{:?}", words(&drawn));
        click(&context, &mut editor, &drawn, "Discard changes");
        assert!(editor.take_close_request(), "Discard releases the close once");
        assert!(!editor.take_close_request());
    }

    #[test]
    fn a_dirty_draft_guards_new_item_and_reload() {
        let root = folder("catalogue-dirty-reload");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_item(Lang::En);
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "First".to_owned();
        draft.slug = "first".to_owned();
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
        draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("oak".to_owned()));
        let id = editor.save(Lang::En).expect("the record saves");
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);

        editor.select(id);
        editor.draft.as_mut().expect("open").name = "Changed".to_owned();
        wide_click(&context, &mut editor, "New item");
        assert_eq!(editor.open_item(), Some(id), "New item waits while the draft is dirty");
        assert_eq!(editor.draft.as_ref().map(|d| d.name.as_str()), Some("Changed"), "the edit is kept");
        let drawn = wide_frame(&context, &mut editor);
        assert!(words(&drawn).iter().any(|text| text == "Discard changes"), "{:?}", words(&drawn));
        click(&context, &mut editor, &drawn, "Discard changes");
        assert!(editor.open_item().is_some_and(|new_id| new_id != id), "Discard opens the new record");
        assert!(editor.draft.as_ref().is_some_and(|draft| draft.is_new));

        editor.select(id);
        editor.draft.as_mut().expect("open").name = "Changed again".to_owned();
        wide_click(&context, &mut editor, "Reload");
        assert_eq!(
            editor.draft.as_ref().map(|d| d.name.as_str()),
            Some("Changed again"),
            "Reload waits while the draft is dirty"
        );
        let drawn = wide_frame(&context, &mut editor);
        click(&context, &mut editor, &drawn, "Discard changes");
        assert_eq!(editor.draft.as_ref().map(|d| d.name.as_str()), Some("First"), "Discard reloads the saved values");
        assert!(!editor.is_dirty());
    }

    #[test]
    fn deleting_a_folder_asks_confirmation_first() {
        let root = folder("catalogue-delete-confirm");
        let mut editor = CatalogueEditor::open(&root);
        let package = editor.packages[0].clone();
        let mut registry = package.registry.clone();
        registry.folders.push(catalog::FolderWire {
            code: 1,
            slug: "sheets".to_owned(),
            label: "Sheets".to_owned(),
            parent: None,
        });
        editor.save_registry_from_wire("starter", &registry, Lang::En).expect("the folder lands");
        editor.folder = FolderFilter::Filed(FolderCode::new(1).expect("a code"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Delete folder");
        assert_eq!(editor.folder_delete, Some(FolderCode::new(1).expect("a code")));
        assert!(
            editor.catalogue().and_then(|c| c.folders().by_slug("sheets")).is_some(),
            "the press alone deletes nothing"
        );
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&drawn).iter().any(|text| text == "Delete folder `Sheets`?"),
            "the question names the folder: {:?}",
            words(&drawn)
        );
        click(&context, &mut editor, &drawn, "Cancel");
        assert!(editor.folder_delete.is_none());
        assert!(editor.catalogue().and_then(|c| c.folders().by_slug("sheets")).is_some());
        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Delete folder");
        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Confirm");
        assert!(
            editor.catalogue().and_then(|c| c.folders().by_slug("sheets")).is_none(),
            "the confirmed delete removes the folder"
        );
    }

    #[test]
    fn the_read_only_starter_disables_creation_and_editing_with_a_visible_reason() {
        let root = testkit::scratch_dir("catalogue-o47-read-only");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.read_only());
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = wide_frame(&context, &mut editor);
        let texts = words(&drawn);
        let reason = Message::CatalogueStarterReadOnly.text(Lang::En);
        assert!(texts.iter().any(|text| text == reason), "the reason is visible: {texts:?}");
        click(&context, &mut editor, &drawn, "New item");
        assert!(editor.open_item().is_none(), "the disabled New item creates nothing");
        assert_eq!(editor.status(), None, "and does not wait for a late click refusal");
        click(&context, &mut editor, &drawn, "Save");
        assert_eq!(editor.status(), None, "the disabled Save does nothing");

        click(&context, &mut editor, &drawn, "Registries");
        let registries = wide_frame(&context, &mut editor);
        let texts = words(&registries);
        assert!(texts.iter().any(|text| text == reason), "the registries tab says why: {texts:?}");
        click(&context, &mut editor, &registries, "New kind");
        assert!(editor.registry_edit.is_none(), "the disabled New kind opens no editor");
        assert_eq!(editor.status(), None);
    }

    #[test]
    fn the_toolbar_fits_the_minimum_width_in_both_languages() {
        for (lang, dirty) in
            [(Lang::En, Message::CatalogueDirty.text(Lang::En)), (Lang::Ru, Message::CatalogueDirty.text(Lang::Ru))]
        {
            let root = folder(match lang {
                Lang::En => "catalogue-720-en",
                Lang::Ru => "catalogue-720-ru",
            });
            let mut editor = CatalogueEditor::open(&root);
            editor.new_item(Lang::En);
            editor.draft.as_mut().expect("a new record").name = "Unsaved".to_owned();
            let context = egui::Context::default();
            crate::set_language(&context, lang);
            let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(720.0, 600.0));
            let texts = words(&drawn);
            for required in [
                Message::CatalogueTitle.text(lang),
                Message::CatalogueReload.text(lang),
                Message::CatalogueNewItem.text(lang),
                Message::CatalogueSave.text(lang),
                "…",
                dirty,
            ] {
                assert!(texts.iter().any(|text| text == required), "the 720 frame paints `{required}`: {texts:?}");
            }
            assert!(
                !texts.iter().any(|text| text == Message::CatalogueImportPrices.text(lang)),
                "the rare import stays inside the overflow menu at 720"
            );
            let widest = drawn
                .iter()
                .filter(|(_, rect)| rect.top() < 130.0 && rect.left() < 720.0)
                .map(|(text, rect)| (rect.right(), text.as_str()))
                .fold((0.0_f32, ""), |best, item| if item.0 > best.0 { item } else { best });
            assert!(widest.0 <= 721.0, "no toolbar text runs past 720 px: {:?}", widest);
            let revision_template = Message::CatalogueRevision.text(lang);
            let revision_prefix = revision_template.split("{}").next().unwrap_or("Revision ");
            assert!(
                texts.iter().any(|text| text.starts_with(revision_prefix)),
                "the directory revision is in the status line: {texts:?}"
            );
        }
    }

    #[test]
    fn the_filter_bar_has_one_view_selector_and_the_header_shows_the_sort_arrow() {
        let root = folder("catalogue-view-selector");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(many_records(3)));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(!words(&drawn).iter().any(|text| text == "All kinds"), "the duplicate kind ComboBox is gone");
        assert!(!words(&drawn).iter().any(|text| text == "Name ▲" || text == "Name ▼"));

        click(&context, &mut editor, &drawn, "Name");
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "Name ▲"), "an ascending column shows the up arrow");
        click(&context, &mut editor, &drawn, "Name ▲");
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "Name ▼"), "the descending column shows the down arrow");

        editor.sort = Sort::Column { column: CatalogueColumn::Name, descending: true };
        click(&context, &mut editor, &drawn, "By kind");
        assert_eq!(editor.sort, Sort::Kind, "switching the navigator sets its default sort");
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(words(&drawn).iter().any(|text| text == "All kinds"), "the kind tree keeps All kinds");
        click(&context, &mut editor, &drawn, "By folder");
        assert_eq!(editor.sort, Sort::Folder, "and the folder switch sets the folder sort");
    }

    #[test]
    fn the_count_line_reads_matched_of_total() {
        let root = folder("catalogue-matched-of");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(testkit::sample_catalog()));
        let catalogue = editor.catalogue.clone().expect("the sample catalogue");
        let board = catalogue.item(model::ItemId::new(1, 1).expect("an id")).expect("a board");
        editor.kind = Some(board.kind());
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&drawn).iter().any(|text| text == "1 of 2 matched"),
            "the line reads matched out of the total: {:?}",
            words(&drawn)
        );
    }

    #[test]
    fn the_registry_search_filters_rows_counts_them_and_clears_on_escape() {
        let root = folder("catalogue-registry-search");
        let mut editor = CatalogueEditor::open(&root);
        editor.tab = Tab::Registries;
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&drawn).iter().any(|text| text == "3 of 3 rows"),
            "the directory counts its rows: {:?}",
            words(&drawn)
        );
        editor.registry_filter = "thick".to_owned();
        let drawn = frame(&context, &mut editor, Vec::new());
        let texts = words(&drawn);
        assert!(texts.iter().any(|text| text == "1 of 3 rows"), "{texts:?}");
        assert!(texts.iter().any(|text| text.starts_with("Thickness")), "the matching row stays");
        assert!(!texts.iter().any(|text| text.starts_with("Decor")), "the others are hidden");
        editor.registry_filter = "nothing".to_owned();
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&drawn).iter().any(|text| text == Message::CatalogueRegistryNothingMatched.text(Lang::En)),
            "an empty search says so"
        );
        let escape = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(&context, &mut editor, vec![escape]);
        assert!(editor.registry_filter.is_empty(), "Escape clears the registry search");
    }

    #[test]
    fn packages_connect_disconnect_confirm_and_request_open_folder() {
        let root = folder("catalogue-packages-manage");
        let supplier = root.join("packages").join("supplier");
        std::fs::create_dir_all(supplier.join("items")).expect("supplier items");
        std::fs::write(
            supplier.join("manifest.json"),
            serde_json::to_string(&ManifestWire::new(2, "Supplier")).expect("manifest"),
        )
        .expect("manifest");
        std::fs::write(supplier.join("registry.json"), json!({ "version": REGISTRY_VERSION }).to_string())
            .expect("registry");
        let mut editor = CatalogueEditor::open(&root);
        assert_eq!(editor.packages.len(), 1);
        assert!(editor.available.iter().any(|entry| entry.folder == "supplier"), "the unconnected folder is listed");
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Packages");
        let drawn = frame(&context, &mut editor, Vec::new());
        let texts = words(&drawn);
        for expected in [
            "Connected packages",
            "Available packages",
            "Supplier",
            "Connect",
            "Open folder",
            "Disconnect",
            "version 1 · 0 rules · 0 records · updated —",
            "version 1 · 0 rules · updated —",
        ] {
            assert!(texts.iter().any(|text| text == expected), "the packages tab paints `{expected}`: {texts:?}");
        }
        click(&context, &mut editor, &drawn, "Connect");
        assert_eq!(editor.packages.len(), 2, "the package connected after the writer validated it");
        assert!(supplier.join("manifest.json").is_file());
        assert_eq!(editor.status(), Some(Message::CataloguePackageConnected.with(Lang::En, ["supplier"]).as_str()));

        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Open folder");
        assert_eq!(editor.take_open_folder_request(), Some(root.join("packages").join("starter")));
        assert!(editor.take_open_folder_request().is_none());

        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Disconnect");
        assert_eq!(editor.packages.len(), 2, "the press alone disconnects nothing");
        let drawn = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&drawn)
                .iter()
                .any(|text| text.as_str() == Message::CatalogueConfirmDisconnect.with(Lang::En, ["starter"]).as_str()),
            "the confirmation names the package: {:?}",
            words(&drawn)
        );
        click(&context, &mut editor, &drawn, "Cancel");
        assert_eq!(editor.packages.len(), 2);

        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Disconnect");
        let drawn = frame(&context, &mut editor, Vec::new());
        click(&context, &mut editor, &drawn, "Confirm");
        assert_eq!(editor.packages.len(), 1, "Disconnect hides the package");
        assert!(root.join("packages/starter").is_dir(), "its folder stays on disk");
        assert_eq!(editor.status(), Some(Message::CataloguePackageDisconnected.with(Lang::En, ["starter"]).as_str()));
    }

    #[test]
    fn local_shortcuts_new_find_and_escape_respect_text_focus() {
        let root = folder("catalogue-shortcuts");
        let mut editor = CatalogueEditor::open(&root);
        editor.catalogue = Some(Arc::new(many_records(2)));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame(&context, &mut editor, Vec::new());
        let command = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        let plain = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(&context, &mut editor, vec![command(egui::Key::F)]);
        assert_eq!(
            context.memory(|memory| memory.focused()),
            Some(egui::Id::unique("catalogue-filter")),
            "Ctrl+F focuses the Library filter"
        );
        let _ = frame(&context, &mut editor, vec![command(egui::Key::N)]);
        assert!(
            editor.open_item().is_none() && editor.draft.is_none(),
            "Ctrl+N does nothing while a text field has focus"
        );

        editor.registry_filter = "old".to_owned();
        editor.tab = Tab::Registries;
        let _ = frame(&context, &mut editor, vec![command(egui::Key::F)]);
        assert_eq!(
            context.memory(|memory| memory.focused()),
            Some(egui::Id::unique("catalogue-registry-search")),
            "Ctrl+F focuses the Registries search on that tab"
        );
        let _ = frame(&context, &mut editor, vec![plain(egui::Key::Escape)]);
        let _ = frame(&context, &mut editor, vec![plain(egui::Key::Escape)]);
        assert!(editor.registry_filter.is_empty(), "Escape clears the registry search once focus is released");

        editor.tab = Tab::Library;
        editor.filter = "old".to_owned();
        let _ = frame(&context, &mut editor, vec![plain(egui::Key::Escape)]);
        assert!(editor.filter.is_empty(), "Escape clears the Library filter");
        let _ = frame(&context, &mut editor, vec![command(egui::Key::N)]);
        assert!(editor.draft.is_some(), "Ctrl+N creates a new record when no text field owns the keyboard");
    }

    #[test]
    fn the_card_groups_facts_by_kind_and_hides_empty_rows() {
        let root = testkit::scratch_dir("catalogue-o49-card-kinds");
        let mut editor = CatalogueEditor::open(&root);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let catalogue = editor.catalogue().expect("the default catalogue").clone();
        let id_of =
            |name: &str| catalogue.items().find(|item| item.name() == name).unwrap_or_else(|| panic!("{name}")).id();
        let board = id_of("White melamine chipboard");
        let hardware = id_of("Adjustable leg 60 x 60 x 50");
        let tool = id_of("4 mm kerf blade");
        let band = id_of("Oak ABS edge");
        let frame_words = |editor: &mut CatalogueEditor, id: ItemId| {
            editor.select(id);
            let _ = frame_size(&context, editor, Vec::new(), egui::vec2(1200.0, 1200.0));
            words(&frame_size(&context, editor, Vec::new(), egui::vec2(1200.0, 1200.0)))
        };

        let board_words = frame_words(&mut editor, board);
        for expected in [
            "Main",
            "Dimensions",
            "Price and purchase",
            "Render look",
            "Decor (for cutting)",
            "Thickness *",
            "Sheet size",
            "Base",
            "Finish",
            "RUB / sheet",
        ] {
            assert!(
                board_words.iter().any(|text| text == expected),
                "the board card draws `{expected}`: {board_words:?}"
            );
        }
        assert!(!board_words.iter().any(|text| text == "Model"), "a board carries no model block");
        assert!(!board_words.iter().any(|text| text == "—"), "no placeholder dashes: {board_words:?}");

        let hardware_words = frame_words(&mut editor, hardware);
        for expected in ["Main", "Dimensions", "Length *", "Width *", "Depth *", "Price and purchase", "RUB / piece"] {
            assert!(
                hardware_words.iter().any(|text| text == expected),
                "the hardware card draws `{expected}`: {hardware_words:?}"
            );
        }
        for absent in ["Decor (for cutting)", "Render look", "Thickness *", "Sheet size", "Model"] {
            assert!(
                !hardware_words.iter().any(|text| text == absent),
                "the hardware card hides `{absent}`: {hardware_words:?}"
            );
        }
        assert!(!hardware_words.iter().any(|text| text == "—"), "no placeholder dashes: {hardware_words:?}");

        let tool_words = frame_words(&mut editor, tool);
        for expected in ["Main", "Dimensions", "Kerf *", "Cutting length", "Price and purchase"] {
            assert!(tool_words.iter().any(|text| text == expected), "the tool card draws `{expected}`: {tool_words:?}");
        }
        for absent in ["Decor (for cutting)", "Render look", "Model", "Sheet size"] {
            assert!(!tool_words.iter().any(|text| text == absent), "the tool card hides `{absent}`: {tool_words:?}");
        }

        let band_words = frame_words(&mut editor, band);
        for expected in ["Decor (for cutting)", "Render look", "Thickness *", "Width *", "RUB / m"] {
            assert!(band_words.iter().any(|text| text == expected), "the band card draws `{expected}`: {band_words:?}");
        }

        // A hardware record shows the render row only when it explicitly carries a render look.
        editor.select(hardware);
        editor.draft.as_mut().expect("the hardware draft").render_material =
            Some(Appearance::base_only(model::MaterialRef::new(1).expect("a material ref")));
        let _ = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 1200.0));
        let explicit = words(&frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 1200.0)));
        assert!(explicit.iter().any(|text| text == "Render look"), "an explicit render look is shown: {explicit:?}");
    }

    #[test]
    fn the_table_columns_follow_the_active_kind_and_narrow_priority() {
        let root = testkit::scratch_dir("catalogue-o49-table-kinds");
        let mut editor = CatalogueEditor::open(&root);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let catalogue = editor.catalogue().expect("the default catalogue").clone();
        let kind_code = |slug: &str| catalogue.kinds().by_slug(slug).unwrap_or_else(|| panic!("kind {slug}")).code();
        let board = kind_code("chipboard");
        let hardware = kind_code("component");
        let tool = kind_code("saw-blade");
        let render = |editor: &mut CatalogueEditor, size: egui::Vec2| {
            let _ = frame_size(&context, editor, Vec::new(), size);
            words(&frame_size(&context, editor, Vec::new(), size))
        };

        let kind_of = |code| catalogue.kinds().get(code).expect("a kind");
        assert_eq!(
            table_columns(&catalogue, Some(kind_of(board)), false),
            vec![
                CatalogueColumn::Name,
                CatalogueColumn::Kind,
                CatalogueColumn::Decor,
                CatalogueColumn::Thickness,
                CatalogueColumn::SheetSize,
                CatalogueColumn::Price,
                CatalogueColumn::Folder,
                CatalogueColumn::Archived,
            ]
        );
        assert_eq!(
            table_columns(&catalogue, Some(kind_of(hardware)), false),
            vec![
                CatalogueColumn::Name,
                CatalogueColumn::Kind,
                CatalogueColumn::Article,
                CatalogueColumn::Dimensions,
                CatalogueColumn::Price,
                CatalogueColumn::Folder,
                CatalogueColumn::Archived,
            ]
        );
        assert_eq!(
            table_columns(&catalogue, Some(kind_of(tool)), false),
            vec![
                CatalogueColumn::Name,
                CatalogueColumn::Kind,
                CatalogueColumn::Dimensions,
                CatalogueColumn::Price,
                CatalogueColumn::Folder,
                CatalogueColumn::Archived,
            ]
        );
        assert_eq!(
            table_columns(&catalogue, Some(kind_of(board)), true),
            vec![CatalogueColumn::Name, CatalogueColumn::SheetSize, CatalogueColumn::Price, CatalogueColumn::Kind,]
        );
        assert_eq!(
            table_columns(&catalogue, Some(kind_of(hardware)), true),
            vec![CatalogueColumn::Name, CatalogueColumn::Dimensions, CatalogueColumn::Price, CatalogueColumn::Article,]
        );

        editor.kind = Some(board);
        let wide = render(&mut editor, egui::vec2(1500.0, 900.0));
        for expected in ["Name", "Kind", "Decor", "Thickness", "Sheet size", "Price / unit", "Folder", "Archived"] {
            assert!(wide.iter().any(|text| text == expected), "the board table draws `{expected}`: {wide:?}");
        }
        assert!(!wide.iter().any(|text| text == "Dimensions"), "a board has no tool dimensions column");

        editor.kind = Some(hardware);
        let hardware_wide = render(&mut editor, egui::vec2(1500.0, 900.0));
        for expected in ["Name", "Kind", "Article", "Dimensions", "Price / unit", "Folder", "Archived"] {
            assert!(
                hardware_wide.iter().any(|text| text == expected),
                "the hardware table draws `{expected}`: {hardware_wide:?}"
            );
        }
        for absent in ["Decor", "Thickness", "Sheet size"] {
            assert!(
                !hardware_wide.iter().any(|text| text == absent),
                "the hardware table has no `{absent}` column: {hardware_wide:?}"
            );
        }

        editor.kind = Some(tool);
        let tool_wide = render(&mut editor, egui::vec2(1500.0, 900.0));
        for expected in ["Name", "Kind", "Dimensions", "Price / unit", "Folder", "Archived"] {
            assert!(tool_wide.iter().any(|text| text == expected), "the tool table draws `{expected}`: {tool_wide:?}");
        }
        for absent in ["Decor", "Thickness", "Sheet size"] {
            assert!(
                !tool_wide.iter().any(|text| text == absent),
                "the tool table has no `{absent}` column: {tool_wide:?}"
            );
        }

        // At 720 px the table keeps its four priority columns and drops Folder/Archived.
        editor.kind = Some(board);
        let narrow = render(&mut editor, egui::vec2(720.0, 600.0));
        for expected in ["Name", "Sheet size", "Price / unit", "Kind"] {
            assert!(narrow.iter().any(|text| text == expected), "the 720 board table draws `{expected}`: {narrow:?}");
        }
        for absent in ["Decor", "Thickness"] {
            assert!(!narrow.iter().any(|text| text == absent), "the 720 board table drops `{absent}`: {narrow:?}");
        }
        editor.kind = Some(hardware);
        let narrow_hardware = render(&mut editor, egui::vec2(720.0, 600.0));
        for expected in ["Name", "Dimensions", "Price / unit", "Article"] {
            assert!(
                narrow_hardware.iter().any(|text| text == expected),
                "the 720 hardware table draws `{expected}`: {narrow_hardware:?}"
            );
        }
        for absent in ["Decor", "Thickness", "Sheet size"] {
            assert!(
                !narrow_hardware.iter().any(|text| text == absent),
                "the 720 hardware table drops `{absent}`: {narrow_hardware:?}"
            );
        }

        // The filter and the order survive a kind switch and a save.
        editor.kind = Some(board);
        editor.filter = "oak".to_owned();
        editor.sort = Sort::Column { column: CatalogueColumn::Decor, descending: false };
        let _ = render(&mut editor, egui::vec2(1500.0, 900.0));
        assert_eq!(editor.filter, "oak");
        assert_eq!(editor.sort, Sort::Column { column: CatalogueColumn::Decor, descending: false });
    }

    #[test]
    fn table_cells_carry_kind_facts_and_localized_price_units() {
        let catalogue = catalog::default_catalogue().expect("the starter catalogue");
        let id_of =
            |name: &str| catalogue.items().find(|item| item.name() == name).unwrap_or_else(|| panic!("{name}")).id();
        let board = catalogue.item(id_of("White melamine chipboard")).expect("the board");
        assert_eq!(cell(&catalogue, board, CatalogueColumn::Decor, Lang::En), "white");
        assert_eq!(cell(&catalogue, board, CatalogueColumn::Thickness, Lang::En), "18 mm");
        assert_eq!(cell(&catalogue, board, CatalogueColumn::SheetSize, Lang::En), "2800 × 2070 mm");
        assert_eq!(cell(&catalogue, board, CatalogueColumn::Price, Lang::En), "2400.00 RUB / sheet");
        assert!(!cell(&catalogue, board, CatalogueColumn::Price, Lang::En).contains('₽'));

        let hardware = catalogue.item(id_of("Adjustable leg 60 x 60 x 50")).expect("the hardware");
        let dimensions = cell(&catalogue, hardware, CatalogueColumn::Dimensions, Lang::En);
        assert!(dimensions.contains("Length 60 mm"), "{dimensions}");
        assert!(dimensions.contains("Depth 50 mm"), "{dimensions}");
        assert_eq!(cell(&catalogue, hardware, CatalogueColumn::Price, Lang::En), "180.00 RUB / piece");
        assert_eq!(cell(&catalogue, hardware, CatalogueColumn::Decor, Lang::En), "");

        let tool = catalogue.item(id_of("4 mm kerf blade")).expect("the tool");
        let tool_dimensions = cell(&catalogue, tool, CatalogueColumn::Dimensions, Lang::En);
        assert!(tool_dimensions.contains("Kerf 4 mm"), "{tool_dimensions}");
        assert!(tool_dimensions.contains("Cutting length 30 mm"), "{tool_dimensions}");
        assert_eq!(cell(&catalogue, tool, CatalogueColumn::Decor, Lang::En), "");

        assert_eq!(price_unit_label(catalog::PriceUnit::Sheet, Lang::En), "sheet");
        assert_eq!(price_unit_label(catalog::PriceUnit::Metre, Lang::En), "m");
        assert_eq!(price_unit_label(catalog::PriceUnit::Piece, Lang::En), "piece");
        assert_eq!(price_unit_label(catalog::PriceUnit::Set, Lang::En), "set");
        assert_eq!(price_unit_label(catalog::PriceUnit::Sheet, Lang::Ru), "лист");
        assert_eq!(price_unit_label(catalog::PriceUnit::Metre, Lang::Ru), "м");
        assert_eq!(price_unit_label(catalog::PriceUnit::Piece, Lang::Ru), "шт");
        assert_eq!(price_unit_label(catalog::PriceUnit::Set, Lang::Ru), "комплект");
    }

    #[test]
    fn a_swatch_prefers_the_render_material_then_the_decor_colour_or_initial() {
        let catalogue = catalog::default_catalogue().expect("the starter catalogue");
        let board = catalogue.items().find(|item| item.name() == "White melamine chipboard").expect("the board");
        let empty = materials::Catalog::default();
        let white = item_swatch(&catalogue, &empty, board);
        assert_eq!(white.fill, Some(egui::Color32::from_rgb(235, 233, 226)));
        assert!(white.initial.is_none());

        let library = materials::Catalog::from(
            materials::Library::new([materials::Material::of_base(
                materials::MaterialId::new(4).expect("an id"),
                "Red lacquer",
                materials::Base::matte([1.0, 0.0, 0.0]).expect("a base"),
            )
            .expect("a material")])
            .expect("a library"),
        );
        let red = board.clone().with_appearance(Appearance::base_only(model::MaterialRef::new(4).expect("a ref")));
        let rendered = item_swatch(&catalogue, &library, &red);
        assert_eq!(rendered.fill, Some(egui::Color32::from_rgb(255, 0, 0)));

        let unknown = board.clone().with_prop(
            catalogue.properties().by_slug(catalog::COLOR_SLUG).expect("color").code(),
            PropertyValue::Text("graphite".to_owned()),
        );
        let initial = item_swatch(&catalogue, &empty, &unknown);
        assert!(initial.fill.is_none(), "an unknown decor has no colour");
        assert_eq!(initial.initial.as_deref(), Some("G"), "and falls back to an initial");
    }

    #[test]
    fn the_card_marks_every_invalid_required_field_and_keeps_the_input() {
        let root = folder("catalogue-o49-inline");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_item(Lang::En);
        let thickness = PropertyCode::new(1).expect("a code");
        let decor = PropertyCode::new(2).expect("a code");
        {
            let draft = editor.draft.as_mut().expect("a new record");
            draft.name = String::new();
            draft.slug = "oak-shelf".to_owned();
            draft.values.remove(&thickness);
            draft.values.insert(decor, ValueDraft::Text("oak".to_owned()));
        }
        let refusal = editor.save(Lang::En).expect_err("a blank name and missing thickness are refused");
        assert_eq!(refusal, Message::CatalogueNameRequired.text(Lang::En));
        assert_eq!(editor.status(), Some(refusal.as_str()));
        assert!(editor.field_errors.contains_key(&FieldKey::Name));
        assert!(editor.field_errors.contains_key(&FieldKey::Property(thickness)));
        assert_eq!(
            editor.draft.as_ref().and_then(|draft| draft.values.get(&decor)),
            Some(&ValueDraft::Text("oak".to_owned())),
            "the typed input stays after the refusal"
        );

        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = words(&frame_size(&context, &mut editor, Vec::new(), egui::vec2(900.0, 900.0)));
        assert!(drawn.iter().any(|text| text == Message::CatalogueNameRequired.text(Lang::En)), "{drawn:?}");
        let thickness_error = Message::CatalogueFieldRequired.with(Lang::En, ["Thickness", "thickness"]);
        assert!(drawn.iter().any(|text| text == &thickness_error), "every invalid field is marked: {drawn:?}");
        assert!(context.memory(|memory| memory.focused()).is_some(), "the first invalid field takes focus");

        {
            let draft = editor.draft.as_mut().expect("the open record");
            draft.name = "Oak shelf".to_owned();
            draft.values.insert(thickness, ValueDraft::Number(18.0));
        }
        editor.save(Lang::En).expect("the corrected record saves");
        assert!(editor.field_errors.is_empty(), "a successful save clears the inline errors");
    }

    #[test]
    fn the_card_keeps_unknown_accepted_properties_in_the_collapsible_advanced_section() {
        let root = folder("catalogue-o49-advanced");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_item(Lang::En);
        {
            let draft = editor.draft.as_mut().expect("a new record");
            draft.name = "Oak shelf".to_owned();
            draft.slug = "oak-shelf".to_owned();
            draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(18.0));
            draft.values.insert(PropertyCode::new(2).expect("a code"), ValueDraft::Text("white".to_owned()));
        }
        let id = editor.save(Lang::En).expect("the record saves");
        editor.select(id);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let _ = frame_size(&context, &mut editor, Vec::new(), egui::vec2(900.0, 1400.0));
        let collapsed = frame_size(&context, &mut editor, Vec::new(), egui::vec2(900.0, 1400.0));
        assert!(words(&collapsed).iter().any(|text| text == "More"), "the advanced section is closed by default");
        click(&context, &mut editor, &collapsed, "More");
        let opened = words(&frame_size(&context, &mut editor, Vec::new(), egui::vec2(900.0, 1400.0)));
        assert!(opened.iter().any(|text| text == "Decor"), "an unknown accepted property is not hidden: {opened:?}");
    }

    #[test]
    fn the_price_is_edited_once_and_supplier_stock_rows_show_amounts_and_controls() {
        let root = priced_record_folder("catalogue-o49-summary", "RUB", 100, 123_450, 999_050);
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("overlays")).expect("the overlays folder");
        std::fs::write(
            package.join("overlays").join("erp-stock.json"),
            json!({
                "version": 1, "kind": "stock", "source": "erp",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "on_hand": 24 }]
            })
            .to_string(),
        )
        .expect("the stock overlay");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "{:?}", editor.refusal());
        editor.set_price_aging(Some(catalog::Date::new(2026, 11, 20).expect("a date")), Some(365));
        editor.select(ItemId::new(1, 1).expect("an id"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let _ = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 1000.0));
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 1000.0));
        let texts = words(&drawn);
        assert!(texts.iter().any(|text| text == "RUB / sheet"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "1234.5"), "the one price scrub: {texts:?}");
        assert!(texts.iter().any(|text| text == "ERP"), "the matrix header names the source: {texts:?}");
        assert!(texts.iter().any(|text| text == "24"), "the on-hand cell shows the stock count: {texts:?}");
        assert!(texts.iter().any(|text| text == "9990.50 RUB"), "the quote cell shows its amount: {texts:?}");
        assert!(texts.iter().any(|text| text == "2026-11-20"), "the date row shows the date: {texts:?}");
        assert!(texts.iter().any(|text| text == "0 days old"), "the freshness row shows the age: {texts:?}");
        assert!(!texts.iter().any(|text| text.contains("999050")), "no raw minor units: {texts:?}");
        assert!(texts.iter().any(|text| text == "Add quote"), "the add-quote button is drawn");
        assert!(texts.iter().any(|text| text == "Add stock"), "the add-stock button is drawn");
    }
    /// Adds a second supplier system to a test package, so two sources can quote one record.
    fn add_dealer_system(root: &Path) {
        let path = root.join("packages").join("starter").join("registry.json");
        let mut registry: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("the registry")).expect("registry json");
        if let Some(systems) = registry["systems"].as_array_mut() {
            systems.push(json!({ "id": "dealer", "label": "Dealer" }));
        }
        std::fs::write(&path, registry.to_string()).expect("the registry with the dealer");
    }

    #[test]
    fn a_supplier_quote_is_added_edited_and_removed_and_its_last_row_removes_the_file() {
        let root = priced_record_folder("catalogue-o51-quote", "RUB", 100, 123_450, 999_050);
        add_dealer_system(&root);
        let package = root.join("packages").join("starter");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "{:?}", editor.refusal());
        editor.set_price_aging(Some(catalog::Date::new(2026, 11, 20).expect("a date")), Some(365));
        let id = ItemId::new(1, 1).expect("an id");
        editor.select(id);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1200.0, 1200.0);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        click(&context, &mut editor, &drawn, "Add quote");
        let mut form = editor.overlay_edit.take().expect("the add-quote form opens");
        assert_eq!(form.kind, OverlayEditKind::Quote);
        // A duplicate (item, source) is refused with the existing overlay named and keeps the input.
        let before = FolderSource::at(&root).revision().expect("a stamp");
        let mut duplicate = form.clone();
        duplicate.source = "erp".to_owned();
        let refusal = editor.write_overlay_edit(duplicate, Lang::En).expect_err("erp already quotes this item");
        assert!(refusal.contains("erp-prices"), "{refusal}");
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), before, "nothing was written");
        assert!(editor.overlay_edit.is_some(), "the form and its input stay open");

        form.source = "dealer".to_owned();
        form.amount = 3500.0;
        form.currency = "RUB".to_owned();
        form.date = "2026-11-21".to_owned();
        editor.overlay_edit = None;
        let sentence = editor.write_overlay_edit(form, Lang::En).expect("the dealer quote writes");
        assert_eq!(sentence, Message::CatalogueQuoteSaved.text(Lang::En));
        assert!(package.join("overlays").join("prices-dealer.json").is_file(), "one overlay per source");
        {
            let catalogue = editor.catalogue().expect("read back");
            let quote =
                catalogue.quotes(id).find(|quote| quote.source().as_str() == "dealer").expect("the dealer quote");
            assert_eq!(quote.amount().minor(), 350_000);
            assert_eq!(quote.date().iso(), "2026-11-21");
            assert_eq!(quote.currency().code(), "RUB");
        }

        // Edit an existing row: the shared header keeps its date and currency.
        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(id).expect("the record");
        let quote = catalogue.quotes(id).find(|quote| quote.source().as_str() == "erp").expect("the erp quote");
        let mut edit = quote_edit_form(&catalogue, item, Some(quote), editor.price_aging);
        edit.amount = 10_000.0;
        editor.write_overlay_edit(edit, Lang::En).expect("the erp quote edits");
        let catalogue = editor.catalogue().expect("read back").clone();
        let quote = catalogue.quotes(id).find(|quote| quote.source().as_str() == "erp").expect("the edited quote");
        assert_eq!(quote.amount().minor(), 1_000_000);
        assert_eq!(quote.date().iso(), "2026-11-20", "an amount edit keeps the list date");

        // Removing the last row of erp-prices removes its file.
        let erp_file = package.join("overlays").join("erp-prices.json");
        assert!(erp_file.is_file());
        let removal = OverlayRemoval {
            kind: OverlayEditKind::Quote,
            item: id,
            overlay: "erp-prices".to_owned(),
            source: "erp".to_owned(),
        };
        editor.confirm_overlay_removal(removal, Lang::En).expect("the quote is removed");
        assert!(!erp_file.exists(), "the last row removes the overlay file");
        assert!(
            editor.catalogue().expect("read back").quotes(id).all(|quote| quote.source().as_str() != "erp"),
            "the removed quote is gone"
        );
    }

    #[test]
    fn an_on_hand_count_is_added_edited_and_removed_and_its_last_row_removes_the_file() {
        let root = priced_record_folder("catalogue-o51-stock", "RUB", 100, 123_450, 999_050);
        let package = root.join("packages").join("starter");
        let mut editor = CatalogueEditor::open(&root);
        editor.set_price_aging(Some(catalog::Date::new(2026, 11, 20).expect("a date")), Some(365));
        let id = ItemId::new(1, 1).expect("an id");
        editor.select(id);
        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(id).expect("the record");
        let mut form = stock_edit_form(&catalogue, item, None, editor.price_aging);
        form.count = 24.0;
        form.date = "2026-11-20".to_owned();
        let sentence = editor.write_overlay_edit(form, Lang::En).expect("the stock count writes");
        assert_eq!(sentence, Message::CatalogueStockSaved.text(Lang::En));
        let file = package.join("overlays").join("stock-erp.json");
        assert!(file.is_file(), "manual stock lives in one overlay for the source");
        assert_eq!(editor.catalogue().expect("read").stocks(id).next().map(|stock| stock.count()), Some(24));

        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(id).expect("the record");
        let stock = catalogue.stocks(id).next().expect("the stock row");
        let mut edit = stock_edit_form(&catalogue, item, Some(stock), editor.price_aging);
        edit.count = 30.0;
        editor.write_overlay_edit(edit, Lang::En).expect("the stock count edits");
        assert_eq!(editor.catalogue().expect("read").stocks(id).next().map(|stock| stock.count()), Some(30));

        let removal = OverlayRemoval {
            kind: OverlayEditKind::Stock,
            item: id,
            overlay: "stock-erp".to_owned(),
            source: "erp".to_owned(),
        };
        editor.confirm_overlay_removal(removal, Lang::En).expect("the stock row is removed");
        assert!(!file.exists(), "the last stock row removes its overlay file");
        assert!(editor.catalogue().expect("read").stocks(id).next().is_none());
    }

    #[test]
    fn overlay_validation_keeps_the_input_and_writes_nothing() {
        let root = priced_record_folder("catalogue-o51-invalid", "RUB", 100, 123_450, 999_050);
        add_dealer_system(&root);
        let package = root.join("packages").join("starter");
        let mut editor = CatalogueEditor::open(&root);
        let id = ItemId::new(1, 1).expect("an id");
        editor.select(id);
        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(id).expect("the record");
        let revision = FolderSource::at(&root).revision().expect("a stamp");
        let mut form = quote_edit_form(&catalogue, item, None, editor.price_aging);
        form.source = "dealer".to_owned();
        form.amount = 12.0;
        form.currency = "RUB".to_owned();
        form.date = "2026-13-40".to_owned();
        let refusal = editor.write_overlay_edit(form, Lang::En).expect_err("a bad date is refused");
        assert_eq!(refusal, Message::CatalogueOverlayDateInvalid.with(Lang::En, ["2026-13-40"]));
        assert!(editor.overlay_edit.as_ref().is_some_and(|form| form.errors.contains_key(&OverlayField::Date)));
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), revision, "nothing was written");
        assert!(!package.join("overlays").join("prices-dealer.json").exists());

        editor.set_price_aging(Some(catalog::Date::new(2026, 11, 20).expect("a date")), Some(365));
        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(id).expect("the record");
        let mut form = stock_edit_form(&catalogue, item, None, editor.price_aging);
        form.count = 1.5;
        let refusal = editor.write_overlay_edit(form, Lang::En).expect_err("a fractional count is refused");
        assert_eq!(refusal, Message::CatalogueOverlayCountInvalid.text(Lang::En));
        assert!(editor.overlay_edit.as_ref().is_some_and(|form| form.errors.contains_key(&OverlayField::Count)));
    }

    #[test]
    fn preferred_source_sorts_marks_and_requests_settings_persistence() {
        let root = priced_record_folder("catalogue-o51-preferred", "RUB", 100, 123_450, 999_050);
        add_dealer_system(&root);
        let package = root.join("packages").join("starter");
        std::fs::write(
            package.join("overlays").join("dealer-prices.json"),
            json!({
                "version": 1, "kind": "price", "source": "dealer", "currency": "RUB",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "price_minor": 350_000 }]
            })
            .to_string(),
        )
        .expect("the dealer quote");
        let mut editor = CatalogueEditor::open(&root);
        editor.set_price_aging(Some(catalog::Date::new(2026, 11, 20).expect("a date")), Some(365));
        let id = ItemId::new(1, 1).expect("an id");
        editor.select(id);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1200.0, 1200.0);
        editor.set_preferred_source(Some("dealer".to_owned()));
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        let dealer_x = drawn
            .iter()
            .find(|(text, _)| text == "Preferred · Dealer")
            .map(|(_, rect)| rect.min.x)
            .expect("the preferred dealer column is marked");
        let erp_x =
            drawn.iter().find(|(text, _)| text == "ERP").map(|(_, rect)| rect.min.x).expect("the erp column is drawn");
        assert!(dealer_x < erp_x, "the preferred source sorts first in the matrix");

        editor.set_preferred_source(Some("missing".to_owned()));
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        let texts = words(&drawn);
        assert!(
            texts.iter().any(|text| text == "missing (not in this catalogue)"),
            "a stored id absent from the package is named: {texts:?}"
        );
        assert!(
            drawn.iter().find(|(text, _)| text == "Dealer").map(|(_, rect)| rect.min.x).expect("dealer column")
                < drawn.iter().find(|(text, _)| text == "ERP").map(|(_, rect)| rect.min.x).expect("erp column"),
            "a missing preference falls back to name order (dealer before erp)"
        );

        // Choosing a source in the window records one request for the shell to persist.
        editor.set_preferred_source(None);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        click(&context, &mut editor, &drawn, "No preference");
        let opened = frame_size(&context, &mut editor, Vec::new(), size);
        let at = opened
            .iter()
            .filter(|(text, _)| text == "Dealer")
            .map(|(_, rect)| rect.center())
            .next_back()
            .expect("the popup lists Dealer");
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = frame_size(&context, &mut editor, events, size);
        }
        assert_eq!(editor.preferred_source(), Some("dealer"));
        assert_eq!(editor.take_preferred_source_request(), Some(Some("dealer".to_owned())));
    }

    #[test]
    fn freshness_and_currency_are_localized_and_use_the_minor_scale() {
        let root = priced_record_folder("catalogue-o51-freshness", "JPY", 1, 1234, 5000);
        let mut editor = CatalogueEditor::open(&root);
        let today = catalog::Date::new(2027, 11, 21).expect("a later date");
        let quote_date = catalog::Date::new(2026, 11, 20).expect("a quote date");
        let days = u64::try_from(today.days_since_epoch() - quote_date.days_since_epoch()).expect("days");
        editor.set_price_aging(Some(today), Some(365));
        editor.select(ItemId::new(1, 1).expect("an id"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1200.0, 1200.0);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        let english = words(&drawn);
        assert!(english.iter().any(|text| text == "5000 JPY"), "JPY scale 1 is whole: {english:?}");
        assert!(!english.iter().any(|text| text.contains("5000.00")), "no forced two decimals: {english:?}");
        let expired = Message::PriceExpired.with(Lang::En, [days, 365]);
        assert!(english.contains(&expired), "English expired age: {english:?}");

        crate::set_language(&context, Lang::Ru);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        let russian = words(&drawn);
        let expired_ru = Message::PriceExpired.with(Lang::Ru, [days, 365]);
        assert!(russian.contains(&expired_ru), "Russian expired age: {russian:?}");
        assert!(russian.iter().any(|text| text == "Цена"), "{russian:?}");
    }

    #[test]
    fn editing_the_shared_overlay_header_updates_every_row_of_the_source() {
        let root = priced_record_folder("catalogue-o51-header", "RUB", 100, 123_450, 999_050);
        add_dealer_system(&root);
        let package = root.join("packages").join("starter");
        std::fs::write(
            package.join("items").join("sheet-material-2.json"),
            json!({
                "id": "1-2", "kind": "sheet-material", "name": "Birch board", "slug": "birch-board",
                "props": {
                    "thickness": { "type": "length", "value": 18000 },
                    "price": serde_json::to_value(PropertyValue::Money(Price::typed(
                        Money::from_minor(50_000),
                        Currency::new("RUB", 100).expect("a currency"),
                    )))
                    .expect("a price value")
                }
            })
            .to_string(),
        )
        .expect("the second record");
        let mut editor = CatalogueEditor::open(&root);
        editor.set_price_aging(Some(catalog::Date::new(2026, 11, 22).expect("a date")), Some(365));
        let first = ItemId::new(1, 1).expect("an id");
        let second = ItemId::new(1, 2).expect("an id");
        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(first).expect("the first record");
        let mut form = quote_edit_form(&catalogue, item, None, editor.price_aging);
        form.source = "dealer".to_owned();
        form.amount = 3500.0;
        form.currency = "RUB".to_owned();
        form.date = "2026-11-21".to_owned();
        editor.select(first);
        editor.write_overlay_edit(form, Lang::En).expect("the first dealer quote writes");

        let catalogue = editor.catalogue().expect("read").clone();
        let item = catalogue.item(second).expect("the second record");
        let mut form = quote_edit_form(&catalogue, item, None, editor.price_aging);
        form.source = "dealer".to_owned();
        form.amount = 4000.0;
        form.currency = "RUB".to_owned();
        form.date = "2026-11-22".to_owned();
        editor.select(second);
        editor.write_overlay_edit(form, Lang::En).expect("the second dealer quote joins the same list");
        let catalogue = editor.catalogue().expect("read").clone();
        assert_eq!(
            catalogue.quotes(first).find(|q| q.source().as_str() == "dealer").map(|q| q.date().iso()),
            Some("2026-11-22".to_owned())
        );
        assert_eq!(
            catalogue.quotes(second).find(|q| q.source().as_str() == "dealer").map(|q| q.date().iso()),
            Some("2026-11-22".to_owned())
        );
        let rows = catalog::FolderSource::at(&root)
            .snapshot()
            .expect("read back")
            .overlays()
            .iter()
            .find(|overlay| overlay.name() == "prices-dealer")
            .cloned()
            .expect("one prices-dealer overlay");
        assert_eq!(rows.name(), "prices-dealer");
    }

    #[test]
    fn read_only_and_no_system_packages_disable_overlay_controls_with_a_reason() {
        let root = priced_record_folder("catalogue-o51-readonly", "RUB", 100, 123_450, 999_050);
        let dir = root.join("directory.json");
        std::fs::write(&dir, json!({ "version": 1, "packages": ["starter"], "read_only": ["starter"] }).to_string())
            .expect("the read-only list");
        let mut editor = CatalogueEditor::open(&root);
        let id = ItemId::new(1, 1).expect("an id");
        editor.select(id);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 1200.0));
        let texts = words(&drawn);
        assert!(texts.iter().any(|text| text == "Add quote"), "the disabled control stays in place: {texts:?}");
        assert!(texts.iter().any(|text| text.contains("read-only")), "the reason is visible: {texts:?}");
        click(&context, &mut editor, &drawn, "Add quote");
        assert!(editor.overlay_edit.is_none(), "a disabled add button opens nothing");

        let no_system = priced_record_folder("catalogue-o51-no-systems", "RUB", 100, 123_450, 999_050);
        let package = no_system.join("packages").join("starter");
        std::fs::remove_dir_all(package.join("overlays")).expect("drop the overlay");
        let path = package.join("registry.json");
        let mut registry: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).expect("registry")).expect("registry json");
        registry["systems"] = json!([]);
        std::fs::write(&path, registry.to_string()).expect("the package without systems");
        let mut editor = CatalogueEditor::open(&no_system);
        assert!(editor.catalogue().is_some(), "{:?}", editor.refusal());
        editor.select(id);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 1200.0));
        let texts = words(&drawn);
        assert!(
            texts.iter().any(|text| text == "This package declares no supplier systems"),
            "the no-system reason is shown: {texts:?}"
        );
        click(&context, &mut editor, &drawn, "Add quote");
        assert!(editor.overlay_edit.is_none(), "Add quote is disabled without declared systems");
    }

    #[test]
    fn the_registry_tabs_speak_human_labels_and_localized_type_names() {
        let root = folder("catalogue-o50-labels");
        let mut editor = CatalogueEditor::open(&root);
        editor.tab = Tab::Registries;
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let english = words(&drawn);
        for expected in ["Main", "Kinds", "Fields", "Technical", "Workshop standards", "Search registries"] {
            assert!(
                english.iter().any(|text| text == expected),
                "the English directory draws `{expected}`: {english:?}"
            );
        }
        assert!(!english.iter().any(|text| text == "Slug" || text == "Traits" || text == "Params"), "{english:?}");
        assert!(
            !english.iter().any(|text| text.contains("(thickness)") || text.contains("(sheet-material)")),
            "directory rows do not print raw slugs in parentheses: {english:?}"
        );

        editor.open_registry_row(RegistryRow::Property(1));
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let opened = words(&drawn);
        for expected in ["Search name", "Name", "Type", "Length", "Minimum, mm", "Maximum, mm", "List of values"] {
            assert!(
                opened.iter().any(|text| text == expected),
                "the English property editor draws `{expected}`: {opened:?}"
            );
        }
        assert!(!opened.iter().any(|text| text == "Slug" || text == "Params" || text == "length"), "{opened:?}");

        crate::set_language(&context, Lang::Ru);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let russian = words(&drawn);
        for expected in [
            "Основное",
            "Виды",
            "Поля",
            "Техническое",
            "Стандарты мастерской",
            "Имя для поиска",
            "Тип",
            "Длина",
            "Минимум, мм",
            "Максимум, мм",
            "Список значений",
        ] {
            assert!(russian.iter().any(|text| text == expected), "the Russian editor draws `{expected}`: {russian:?}");
        }
        for code in ["Slug", "Traits", "Params"] {
            assert!(!russian.iter().any(|text| text == code), "{russian:?}");
        }
    }

    #[test]
    fn a_registry_property_round_trips_rule_family_and_list_mode() {
        let root = fastener_folder("catalogue-o50-rule-mode");
        let mut editor = CatalogueEditor::open(&root);
        assert!(editor.catalogue().is_some(), "{:?}", editor.refusal());
        let rule_code = editor
            .catalogue()
            .and_then(|catalogue| catalogue.properties().by_slug("layout-rule"))
            .expect("the rule property")
            .code();
        editor.open_registry_row(RegistryRow::Property(rule_code.get()));
        match &mut editor.registry_edit.as_mut().expect("the open row").fields {
            RegistryFields::Property { ty, list, .. } => {
                assert!(matches!(ty, FieldTypeDraft::Rule { family: RuleFamily::Fastener }));
                *ty = FieldTypeDraft::Rule { family: RuleFamily::Hardware };
                *list = true;
            }
            other => panic!("expected a property row, got {other:?}"),
        }
        editor.save_registry_edit(Lang::En).expect("the property saves");
        let property =
            editor.catalogue().and_then(|catalogue| catalogue.properties().by_slug("layout-rule")).expect("read back");
        assert_eq!(property.mode(), catalog::PropertyMode::Set, "the list mode is preserved and saved");
        assert_eq!(property.ty(), &PropertyType::Rule { family: RuleFamily::Hardware }, "the family round-trips");

        // The rule type picker fixes the starter's own Layout rule: it opens as Rule and saves back.
        let mut editor = CatalogueEditor::open(&root);
        editor.open_registry_row(RegistryRow::Property(rule_code.get()));
        match &editor.registry_edit.as_ref().expect("the open row").fields {
            RegistryFields::Property { ty, .. } => {
                assert_eq!(FieldTypeChoice::of(ty), FieldTypeChoice::Rule, "the type picker names Rule");
            }
            other => panic!("expected a property row, got {other:?}"),
        }
        editor.save_registry_edit(Lang::En).expect("a rule property saves without changing its type");
    }

    #[test]
    fn a_registry_editor_validates_all_fields_inline_and_keeps_input() {
        let root = folder("catalogue-o50-validation");
        let mut editor = CatalogueEditor::open(&root);
        editor.open_registry_row(RegistryRow::Property(1));
        match &mut editor.registry_edit.as_mut().expect("the open row").fields {
            RegistryFields::Property { slug, label, ty, .. } => {
                slug.clear();
                label.clear();
                *ty = FieldTypeDraft::Length { min: "50".to_owned(), max: "10".to_owned() };
            }
            other => panic!("expected a property row, got {other:?}"),
        }
        let refusal = editor.save_registry_edit(Lang::En).expect_err("all three fields are invalid");
        assert!(editor.registry_errors.contains_key(&RegistryErrorField::Slug), "{:?}", editor.registry_errors);
        assert!(editor.registry_errors.contains_key(&RegistryErrorField::Label), "{:?}", editor.registry_errors);
        assert!(editor.registry_errors.contains_key(&RegistryErrorField::FieldType), "{:?}", editor.registry_errors);
        assert!(refusal.contains(Message::CatalogueNameRequired.text(Lang::En)), "{refusal}");
        editor.tab = Tab::Registries;
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let texts = words(&drawn);
        assert!(texts.iter().any(|text| text == Message::CatalogueSearchNameInvalid.text(Lang::En)), "{texts:?}");
        assert!(texts.iter().any(|text| text == Message::CatalogueErrorRange.text(Lang::En)), "{texts:?}");
        assert!(texts.iter().any(|text| text == Message::CatalogueNameRequired.text(Lang::En)), "{texts:?}");
        assert!(context.memory(|memory| memory.focused()).is_some(), "the first invalid control takes focus");
        match &editor.registry_edit.as_ref().expect("the row stays open").fields {
            RegistryFields::Property { slug, label, .. } => {
                assert!(slug.is_empty() && label.is_empty(), "the refused input is kept");
            }
            other => panic!("expected a property row, got {other:?}"),
        }
    }

    #[test]
    fn a_registry_set_edits_defaults_and_shows_no_default_for_other_types() {
        let root = folder("catalogue-o50-set-defaults");
        let mut editor = CatalogueEditor::open(&root);
        let package = editor.packages[0].clone();
        let mut registry = package.registry.clone();
        registry.properties.push(PropertyWire {
            code: 3,
            slug: "price".to_owned(),
            label: "Price".to_owned(),
            mode: catalog::PropertyMode::Single,
            ty: PropertyTypeWire::Money,
        });
        editor.save_registry_from_wire("starter", &registry, Lang::En).expect("the money property lands");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_registry_row(RegistryFields::set(0));
        match &mut editor.registry_edit.as_mut().expect("the new set").fields {
            RegistryFields::Set { code, slug, label, entries } => {
                *code = 3;
                *slug = "panel".to_owned();
                *label = "Panel".to_owned();
                entries.push(SetEntryDraft {
                    property: PropertyCode::new(1).expect("a code"),
                    required: true,
                    default: DefaultDraft::Length("22".to_owned()),
                });
                entries.push(SetEntryDraft {
                    property: PropertyCode::new(2).expect("a code"),
                    required: false,
                    default: DefaultDraft::Text("oak".to_owned()),
                });
                entries.push(SetEntryDraft {
                    property: PropertyCode::new(3).expect("a code"),
                    required: false,
                    default: DefaultDraft::None,
                });
            }
            other => panic!("expected a set row, got {other:?}"),
        }
        editor.save_registry_edit(Lang::En).expect("the set saves");
        let set = editor.catalogue().and_then(|catalogue| catalogue.sets().by_slug("panel")).expect("read back");
        assert_eq!(set.entries().len(), 3);
        let length = set.entries().first().and_then(|entry| entry.default()).expect("the length default");
        assert_eq!(length, &PropertyValue::Length(Length::from_micrometres(22_000)));
        let text = set.entries().get(1).and_then(|entry| entry.default()).expect("the text default");
        assert_eq!(text, &PropertyValue::Text("oak".to_owned()));
        assert!(set.entries().get(2).and_then(|entry| entry.default()).is_none(), "price has no default");

        editor.tab = Tab::Registries;
        editor.open_registry_row(RegistryRow::Set(3));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let texts = words(&drawn);
        assert!(texts.iter().any(|text| text == Message::CatalogueNoDefaultForType.text(Lang::En)), "{texts:?}");
    }

    #[test]
    fn technical_groups_start_collapsed_and_search_expands_matching_rows() {
        let root = testkit::scratch_dir("catalogue-o50-groups");
        let mut editor = CatalogueEditor::open(&root);
        editor.tab = Tab::Registries;
        let context = egui::Context::default();
        context.all_styles_mut(|style| style.animation_time = 0.0);
        crate::set_language(&context, Lang::En);
        let tall = egui::vec2(1200.0, 4000.0);
        let collapsed = frame_size(&context, &mut editor, Vec::new(), tall);
        let texts = words(&collapsed);
        assert!(texts.iter().any(|text| text == "Technical"), "{texts:?}");
        assert!(texts.iter().any(|text| text == "Workshop standards"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "Millimetre"), "the unit row is hidden while collapsed: {texts:?}");
        assert!(
            !texts.iter().any(|text| text == "System 32 row on a side panel"),
            "the rule row is hidden while collapsed: {texts:?}"
        );

        editor.registry_filter = "Millimetre".to_owned();
        let searched = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let texts = words(&searched);
        assert!(texts.iter().any(|text| text == "Millimetre"), "search expands Technical: {texts:?}");
        editor.registry_filter.clear();
        let again = frame_size(&context, &mut editor, Vec::new(), tall);
        assert!(!words(&again).iter().any(|text| text == "Millimetre"), "clearing search collapses it again");

        let collapsed = frame_size(&context, &mut editor, Vec::new(), tall);
        let at = collapsed
            .iter()
            .find(|(text, _)| text == "Workshop standards")
            .map(|(_, rect)| rect.center())
            .expect("the standards header is drawn");
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = frame_size(&context, &mut editor, events, tall);
        }
        let opened = frame_size(&context, &mut editor, Vec::new(), tall);
        assert!(
            words(&opened).iter().any(|text| text == "System 32 row on a side panel"),
            "the standards group opens on a click: {:?}",
            words(&opened)
        );
    }

    #[test]
    fn a_read_only_package_disables_registry_creation_and_editing_with_a_badge() {
        let root = folder("catalogue-o50-read-only");
        std::fs::write(
            root.join("directory.json"),
            json!({ "version": 1, "packages": ["starter"], "read_only": ["starter"] }).to_string(),
        )
        .expect("the listing");
        let mut editor = CatalogueEditor::open(&root);
        editor.tab = Tab::Registries;
        editor.open_registry_row(RegistryRow::Property(1));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let texts = words(&drawn);
        assert!(texts.iter().any(|text| text == "(read-only)"), "the editor shows the read-only badge: {texts:?}");
        assert!(
            texts.iter().any(|text| text == Message::CataloguePackageReadOnly.with(Lang::En, ["starter"]).as_str()),
            "the editor shows why it cannot write: {texts:?}"
        );
        click(&context, &mut editor, &drawn, "Save row");
        assert_eq!(editor.status(), None, "the disabled Save row writes nothing");
        assert!(!editor.registry_errors.contains_key(&RegistryErrorField::Label));

        // Creation is disabled and opens no draft for a read-only package.
        editor.registry_edit = None;
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        click(&context, &mut editor, &drawn, "New property");
        assert!(editor.registry_edit.is_none(), "the disabled New property opens no draft");
        assert_eq!(editor.status(), None);
    }

    #[test]
    fn a_read_only_package_shows_in_the_package_list_but_not_the_creation_picker() {
        let root = folder("catalogue-o50-read-only-picker");
        let supplier = root.join("packages").join("supplier");
        std::fs::create_dir_all(supplier.join("items")).expect("supplier items");
        std::fs::write(
            supplier.join("manifest.json"),
            serde_json::to_string(&ManifestWire::new(2, "Supplier")).expect("manifest"),
        )
        .expect("manifest");
        std::fs::write(supplier.join("registry.json"), json!({ "version": REGISTRY_VERSION }).to_string())
            .expect("registry");
        std::fs::write(
            root.join("directory.json"),
            json!({ "version": 1, "packages": ["starter", "supplier"], "read_only": ["starter"] }).to_string(),
        )
        .expect("listing");
        let mut editor = CatalogueEditor::open(&root);
        assert_eq!(
            editor.writable_new_package().map(|package| package.folder.as_str()),
            Some("supplier"),
            "the creation target skips the read-only package"
        );
        editor.new_item(Lang::En);
        assert_eq!(editor.draft.as_ref().map(|draft| draft.id.package()), Some(2), "the new record goes to Supplier");

        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let drawn = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let texts = words(&drawn);
        assert!(
            texts.iter().any(|text| text == "Supplier"),
            "the creation picker names the writable package: {texts:?}"
        );
        assert!(
            !texts.iter().any(|text| text == "Starter"),
            "the creation picker excludes the read-only package: {texts:?}"
        );
        editor.tab = Tab::Packages;
        let packages = frame_size(&context, &mut editor, Vec::new(), egui::vec2(1200.0, 900.0));
        let listed = words(&packages);
        assert!(
            listed.iter().any(|text| text == "(read-only)"),
            "the package list still marks it read-only: {listed:?}"
        );
    }

    #[test]
    fn every_field_type_quantity_and_trait_has_words_in_both_languages() {
        for option in FieldTypeChoice::ALL {
            let en = option.label().text(Lang::En);
            let ru = option.label().text(Lang::Ru);
            assert!(!en.trim().is_empty() && !ru.trim().is_empty(), "{option:?}");
            assert_ne!(en, ru, "{option:?} has the same word in both languages");
        }
        for quantity in catalog::Quantity::ALL {
            let en = quantity_label(quantity, Lang::En);
            let ru = quantity_label(quantity, Lang::Ru);
            assert!(!en.trim().is_empty() && !ru.trim().is_empty(), "{quantity:?}");
            assert_ne!(en, ru, "{quantity:?} has the same word in both languages");
        }
        for trait_name in catalog::Trait::ALL {
            let en = trait_label(trait_name, Lang::En);
            let ru = trait_label(trait_name, Lang::Ru);
            assert!(!en.trim().is_empty() && !ru.trim().is_empty(), "{trait_name:?}");
            assert_ne!(en, ru, "{trait_name:?} has the same word in both languages");
        }
    }

    #[test]
    fn a_kind_picks_fields_and_groups_as_chips_without_csv_codes() {
        let root = folder("catalogue-o50-kind-chips");
        let mut editor = CatalogueEditor::open(&root);
        let package = editor.packages[0].clone();
        let mut registry = package.registry.clone();
        registry.properties.push(PropertyWire {
            code: 3,
            slug: "finish".to_owned(),
            label: "Coating".to_owned(),
            mode: catalog::PropertyMode::Single,
            ty: PropertyTypeWire::Text { max_chars: 32 },
        });
        registry.sets.push(SetWire {
            code: 1,
            slug: "sheet".to_owned(),
            label: "Sheet".to_owned(),
            entries: vec![SetEntryWire {
                property: 1,
                required: false,
                default: Some(PropertyValue::Length(Length::from_micrometres(18_000))),
            }],
        });
        editor.save_registry_from_wire("starter", &registry, Lang::En).expect("the fixture lands");
        let mut editor = CatalogueEditor::open(&root);
        editor.tab = Tab::Registries;
        editor.open_registry_row(RegistryRow::Kind(1));
        let context = egui::Context::default();
        context.all_styles_mut(|style| style.animation_time = 0.0);
        crate::set_language(&context, Lang::En);
        let drawn = frame(&context, &mut editor, Vec::new());
        let texts = words(&drawn);
        for expected in ["Fields", "Field groups", "Behaviour", "Add field…", "Add group…", "Required"] {
            assert!(texts.iter().any(|text| text == expected), "the kind editor draws `{expected}`: {texts:?}");
        }
        assert!(!texts.iter().any(|text| text == "Params" || text == "Traits" || text == "Sets"), "{texts:?}");
        assert!(!texts.iter().any(|text| text == "1, 2" || text == "1,2"), "no CSV codes: {texts:?}");

        click(&context, &mut editor, &drawn, "Add field…");
        let opened = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&opened).iter().any(|text| text == "Coating"),
            "the picker offers unaccepted fields: {:?}",
            words(&opened)
        );
        let at = opened
            .iter()
            .rev()
            .find(|(text, _)| text == "Coating")
            .map(|(_, rect)| rect.center())
            .expect("the popup offers Coating");
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = frame(&context, &mut editor, events);
        }
        let _ = frame(&context, &mut editor, Vec::new());
        match &editor.registry_edit.as_ref().expect("the kind stays open").fields {
            RegistryFields::Kind { accepts, .. } => {
                assert!(
                    accepts.contains(&PropertyCode::new(3).expect("a code")),
                    "the picked field is added: {accepts:?}"
                );
            }
            other => panic!("expected a kind row, got {other:?}"),
        }
        editor.save_registry_edit(Lang::En).expect("the kind saves");
        let kind = editor
            .catalogue()
            .and_then(|catalogue| catalogue.kinds().by_slug("sheet-material"))
            .expect("read back")
            .clone();
        assert!(kind.accepts().contains(&PropertyCode::new(3).expect("a code")), "the field and its chip round-trip");
    }

    #[test]
    fn chips_filter_by_kind_and_class_and_counts_follow_the_text_scope() {
        let root = folder("catalogue-o53-chips");
        let shelf: ClassCode = "10.11".parse().expect("a shelf class");
        let drawer: ClassCode = "10.12".parse().expect("a drawer class");
        let record = |serial, name: &str, slug: &str, class: ClassCode| {
            NomenclatureItem::new(
                ItemId::new(1, serial).expect("an id"),
                KindCode::new(1).expect("a kind"),
                name.to_owned(),
                Slug::new(slug).expect("a slug"),
                BTreeMap::from([
                    (PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(18_000))),
                    (PropertyCode::new(2).expect("a code"), PropertyValue::Text("oak".to_owned())),
                ]),
            )
            .expect("a record")
            .classed_as(class)
        };
        let mut writer = FolderWriter::open(&root).expect("the lock");
        writer
            .save_items(
                "starter",
                &[
                    record(1, "Oak shelf", "oak-shelf", shelf),
                    record(2, "Oak drawer", "oak-drawer", drawer),
                    record(3, "Pine shelf", "pine-shelf", shelf),
                ],
            )
            .expect("the records land");
        writer.close();
        let mut editor = CatalogueEditor::open(&root);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1400.0, 900.0);
        let _ = frame_size(&context, &mut editor, Vec::new(), size);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        let texts = words(&drawn);
        let shelf_label = format!(
            "{} (2)",
            shelf.row().map_or_else(|| shelf.to_string(), |row| row.label().text(Lang::En).to_owned())
        );
        let drawer_label = format!(
            "{} (1)",
            drawer.row().map_or_else(|| drawer.to_string(), |row| row.label().text(Lang::En).to_owned())
        );
        for expected in ["All (3)", "Sheet material (3)", shelf_label.as_str(), drawer_label.as_str()] {
            assert!(texts.iter().any(|text| text == expected), "the chips draw `{expected}`: {texts:?}");
        }

        click(&context, &mut editor, &drawn, &shelf_label);
        let _ = frame_size(&context, &mut editor, Vec::new(), size);
        assert_eq!(editor.class, Some(shelf));
        let filtered = words(&frame_size(&context, &mut editor, Vec::new(), size));
        assert!(filtered.iter().any(|text| text == "Oak shelf"), "{filtered:?}");
        assert!(filtered.iter().any(|text| text == "Pine shelf"), "{filtered:?}");
        assert!(!filtered.iter().any(|text| text == "Oak drawer"), "the class chip narrows the table: {filtered:?}");

        editor.filter = "pine".to_owned();
        let _ = frame_size(&context, &mut editor, Vec::new(), size);
        let narrowed = words(&frame_size(&context, &mut editor, Vec::new(), size));
        let shelf_one = format!(
            "{} (1)",
            shelf.row().map_or_else(|| shelf.to_string(), |row| row.label().text(Lang::En).to_owned())
        );
        assert!(narrowed.iter().any(|text| text == &shelf_one), "counts follow the filter text: {narrowed:?}");
    }

    #[test]
    fn template_apply_asks_before_overwrite_and_saves_a_new_set_row() {
        let root = priced_record_folder("catalogue-o53-template", "RUB", 100, 123_450, 999_050);
        let mut writer = FolderWriter::open(&root).expect("the lock");
        let mut registry = FolderSource::at(&root).registry("starter").expect("the registry");
        registry.sets.push(SetWire {
            code: 1,
            slug: "thick-preset".to_owned(),
            label: "Thick preset".to_owned(),
            entries: vec![SetEntryWire {
                property: 1,
                required: false,
                default: Some(PropertyValue::Length(Length::from_micrometres(22_000))),
            }],
        });
        writer.save_registry("starter", &registry).expect("the set lands");
        writer.close();
        let before = FolderSource::at(&root).manifest("starter").expect("manifest").package_version;
        let mut editor = CatalogueEditor::open(&root);
        editor.select(ItemId::new(1, 1).expect("an id"));
        editor.template_choice =
            editor.catalogue().and_then(|catalogue| catalogue.sets().by_slug("thick-preset")).map(catalog::Set::code);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1200.0, 1400.0);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        click(&context, &mut editor, &drawn, Message::CatalogueTemplateApply.text(Lang::En));
        let pending = editor.template_pending.expect("a differing value asks first");
        assert_eq!((pending.blanks, pending.conflicts), (0, 1));
        let confirm = words(&frame_size(&context, &mut editor, Vec::new(), size));
        let sentence = Message::CatalogueTemplateOverwriteConfirm.with(Lang::En, ["0", "1"]);
        assert!(confirm.iter().any(|text| text == &sentence), "the confirm shows applied/skipped counts: {confirm:?}");
        assert!(
            !words(&frame_size(&context, &mut editor, Vec::new(), size))
                .iter()
                .any(|text| text == "Applied 1 fields; skipped 0")
        );
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        click(&context, &mut editor, &drawn, Message::CatalogueTemplateOverwrite.text(Lang::En));
        let draft = editor.draft.as_ref().expect("the open record");
        assert_eq!(draft.values.get(&PropertyCode::new(1).expect("a code")), Some(&ValueDraft::Number(22.0)));
        assert_eq!(editor.template_pending, None);

        editor.save_template("Shop board", Lang::En).expect("the template saves");
        let saved = editor
            .catalogue()
            .and_then(|catalogue| catalogue.sets().by_slug("shop-board"))
            .expect("the new set is read back");
        assert_eq!(
            saved
                .entries()
                .iter()
                .find(|entry| entry.property() == PropertyCode::new(1).expect("a code"))
                .and_then(catalog::SetEntry::default),
            Some(&PropertyValue::Length(Length::from_micrometres(22_000)))
        );
        assert!(
            FolderSource::at(&root).manifest("starter").expect("manifest").package_version > before,
            "saving a template moves the revision"
        );
    }

    #[test]
    fn template_fills_empty_fields_and_skips_conflicting_ones_with_counts() {
        let root = folder("catalogue-o53-template-fill");
        let mut writer = FolderWriter::open(&root).expect("the lock");
        let item = NomenclatureItem::new(
            ItemId::new(1, 1).expect("an id"),
            KindCode::new(1).expect("a kind"),
            "Oak board".to_owned(),
            Slug::new("oak-board").expect("a slug"),
            BTreeMap::from([(
                PropertyCode::new(1).expect("a code"),
                PropertyValue::Length(Length::from_micrometres(18_000)),
            )]),
        )
        .expect("a record");
        writer.save_items("starter", &[item]).expect("the record lands");
        writer.close();
        let mut registry = FolderSource::at(&root).registry("starter").expect("the registry");
        registry.sets.push(SetWire {
            code: 1,
            slug: "finish-preset".to_owned(),
            label: "Finish preset".to_owned(),
            entries: vec![
                SetEntryWire {
                    property: 1,
                    required: false,
                    default: Some(PropertyValue::Length(Length::from_micrometres(22_000))),
                },
                SetEntryWire { property: 2, required: false, default: Some(PropertyValue::Text("white".to_owned())) },
            ],
        });
        let mut writer = FolderWriter::open(&root).expect("the lock");
        writer.save_registry("starter", &registry).expect("the set lands");
        writer.close();
        let mut editor = CatalogueEditor::open(&root);
        editor.select(ItemId::new(1, 1).expect("an id"));
        editor.template_choice =
            editor.catalogue().and_then(|catalogue| catalogue.sets().by_slug("finish-preset")).map(catalog::Set::code);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1200.0, 1400.0);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        click(&context, &mut editor, &drawn, Message::CatalogueTemplateApply.text(Lang::En));
        let pending = editor.template_pending.expect("the conflict asks first");
        assert_eq!((pending.blanks, pending.conflicts), (1, 1));
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        click(&context, &mut editor, &drawn, Message::CatalogueTemplateFillEmpty.text(Lang::En));
        let draft = editor.draft.as_ref().expect("the open record");
        assert_eq!(draft.values.get(&PropertyCode::new(1).expect("a code")), Some(&ValueDraft::Number(18.0)));
        assert_eq!(
            draft.values.get(&PropertyCode::new(2).expect("a code")),
            Some(&ValueDraft::Text("white".to_owned()))
        );
        assert_eq!(editor.status(), Some(Message::CatalogueTemplateApplied.with(Lang::En, ["1", "1"]).as_str()));
    }

    #[test]
    fn matrix_shows_stock_only_and_quote_only_columns_with_empty_marks() {
        let root = priced_record_folder("catalogue-o53-matrix", "RUB", 100, 123_450, 999_050);
        add_dealer_system(&root);
        let package = root.join("packages").join("starter");
        std::fs::write(
            package.join("overlays").join("dealer-stock.json"),
            json!({
                "version": 1, "kind": "stock", "source": "dealer",
                "date": { "year": 2026, "month": 11, "day": 20 },
                "rows": [{ "id": "1-1", "on_hand": 7 }]
            })
            .to_string(),
        )
        .expect("the dealer stock");
        let mut editor = CatalogueEditor::open(&root);
        editor.set_price_aging(Some(catalog::Date::new(2026, 11, 20).expect("a date")), Some(365));
        editor.select(ItemId::new(1, 1).expect("an id"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1200.0, 1200.0);
        let _ = frame_size(&context, &mut editor, Vec::new(), size);
        let drawn = frame_size(&context, &mut editor, Vec::new(), size);
        let texts = words(&drawn);
        for expected in ["ERP", "Dealer", "Quote", "On hand", "Date", "Freshness", "9990.50 RUB", "7"] {
            assert!(texts.iter().any(|text| text == expected), "the matrix draws `{expected}`: {texts:?}");
        }
        assert!(
            texts.iter().filter(|text| *text == "—").count() >= 2,
            "missing quote/stock cells show a dash: {texts:?}"
        );
        assert!(texts.iter().any(|text| text == "Dealer"), "a source with only stock keeps its column");
        let menus: Vec<egui::Pos2> =
            drawn.iter().filter(|(text, _)| text == "…").map(|(_, rect)| rect.center()).collect();
        assert!(menus.len() >= 3, "toolbar and both source headers carry a menu");
        let click_at = |editor: &mut CatalogueEditor, at: egui::Pos2| {
            for pressed in [true, false] {
                let events = vec![
                    egui::Event::PointerMoved(at),
                    egui::Event::PointerButton {
                        pos: at,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ];
                let _ = frame_size(&context, editor, events, size);
            }
        };
        // Dealer has only stock; its header menu offers the stock actions.
        click_at(&mut editor, menus[1]);
        let open = words(&frame_size(&context, &mut editor, Vec::new(), size));
        for expected in ["Edit stock", "Remove stock"] {
            assert!(open.iter().any(|text| text == expected), "the stock header menu offers `{expected}`: {open:?}");
        }
        let _ = frame_size(
            &context,
            &mut editor,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: Some(egui::Key::Escape),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
            size,
        );
        // ERP has only a quote; its header menu offers the quote actions.
        click_at(&mut editor, menus[2]);
        let open = words(&frame_size(&context, &mut editor, Vec::new(), size));
        for expected in ["Edit quote", "Remove quote"] {
            assert!(open.iter().any(|text| text == expected), "the quote header menu offers `{expected}`: {open:?}");
        }
    }

    #[test]
    fn detail_splitter_and_layout_clamp_the_card_and_keep_the_table_width() {
        let (navigator, card, table) = detail_columns(1400.0, false, CARD_DEFAULT);
        assert_eq!((navigator, card), (NAVIGATOR_WIDTH, CARD_DEFAULT));
        assert_eq!(table, 1400.0 - NAVIGATOR_WIDTH - CARD_DEFAULT - SPLITTER_WIDTH - 14.0);
        let (_, card, table) = detail_columns(1400.0, false, 9999.0);
        assert_eq!(card, CARD_MAX);
        assert!(table >= TABLE_MIN);
        let (_, card, table) = detail_columns(1400.0, false, 10.0);
        assert_eq!(card, CARD_MIN);
        assert!(table >= TABLE_MIN);
        let (navigator, card, table) = detail_columns(720.0, true, CARD_DEFAULT);
        assert_eq!((navigator, card), (160.0, CARD_NARROW));
        assert!(table >= TABLE_MIN_NARROW);

        let root = priced_record_folder("catalogue-o53-splitter", "RUB", 100, 123_450, 999_050);
        let mut editor = CatalogueEditor::open(&root);
        editor.select(ItemId::new(1, 1).expect("an id"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        let size = egui::vec2(1400.0, 900.0);
        let _ = frame_size(&context, &mut editor, Vec::new(), size);
        let rect = editor.list_drop_rect.expect("the list rectangle is recorded");
        let splitter = egui::pos2(rect.max.x + SPLITTER_WIDTH * 0.5, rect.center().y);
        // Press the splitter and drag far right, which shrinks the card to its minimum.
        let _ = frame_size(&context, &mut editor, vec![egui::Event::PointerMoved(splitter)], size);
        let _ = frame_size(
            &context,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: splitter,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            size,
        );
        let far = egui::pos2(splitter.x + 400.0, splitter.y);
        let _ = frame_size(&context, &mut editor, vec![egui::Event::PointerMoved(far)], size);
        let _ = frame_size(
            &context,
            &mut editor,
            vec![egui::Event::PointerButton {
                pos: far,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
            size,
        );
        assert!(editor.detail_width >= CARD_MIN - 0.01, "drag right clamps at the minimum: {}", editor.detail_width);
        assert!(editor.detail_width <= CARD_MAX + 0.01, "drag never exceeds the maximum: {}", editor.detail_width);
    }

    #[test]
    fn the_decor_column_draws_a_swatch_before_its_text() {
        let root = folder("catalogue-o53-decor-swatch");
        let registry_path = root.join("packages").join("starter").join("registry.json");
        let mut registry: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&registry_path).expect("the registry")).expect("json");
        registry["properties"][1]["slug"] = json!("color");
        std::fs::write(&registry_path, registry.to_string()).expect("the color property");
        let mut writer = FolderWriter::open(&root).expect("the lock");
        let item = NomenclatureItem::new(
            ItemId::new(1, 1).expect("an id"),
            KindCode::new(1).expect("a kind"),
            "White board".to_owned(),
            Slug::new("white-board").expect("a slug"),
            BTreeMap::from([
                (PropertyCode::new(1).expect("a code"), PropertyValue::Length(Length::from_micrometres(18_000))),
                (PropertyCode::new(2).expect("a code"), PropertyValue::Text("white".to_owned())),
            ]),
        )
        .expect("a record");
        writer.save_items("starter", &[item]).expect("the record lands");
        writer.close();
        let mut editor = CatalogueEditor::open(&root);
        editor.kind = Some(KindCode::new(1).expect("a kind"));
        let context = egui::Context::default();
        crate::set_language(&context, Lang::En);
        context.all_styles_mut(|style| style.animation_time = 0.0);
        let size = egui::vec2(1400.0, 900.0);
        let _ = frame_size(&context, &mut editor, Vec::new(), size);
        answer(&mut editor);
        let output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            },
            |ui| editor.show(ui),
        );
        fn swatches(shape: &egui::epaint::Shape, count: &mut usize) {
            match shape {
                egui::epaint::Shape::Rect(rect) => {
                    if rect.fill == egui::Color32::from_rgb(235, 233, 226) {
                        *count += 1;
                    }
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        swatches(shape, count);
                    }
                }
                _ => {}
            }
        }
        let mut count = 0usize;
        for shape in &output.shapes {
            swatches(&shape.shape, &mut count);
        }
        output.drop_without_applying_deltas();
        assert!(count >= 2, "the Name and Decor cells each draw the white decor swatch: {count}");
    }
}
