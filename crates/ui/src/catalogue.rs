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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use catalog::{
    Catalogue, CatalogueSource, Currency, FolderSource, FolderWriter, KindCode, Money, NomenclatureItem, Price,
    Property, PropertyCode, PropertyType, PropertyValue, Slug, Unit,
};
use egui::{Align, Layout, TextEdit, Ui, vec2};
use model::ItemId;
use text::{Lang, Message};
use units::Length;

use crate::scrub::{CommitPolicy, Scrub};

/// The width of the item tree's column.
const TREE_WIDTH: f32 = 260.0;
/// The room the status line keeps at the bottom.
const STATUS_HEIGHT: f32 = 26.0;
/// The narrowest the card may get before the tree gives way.
const MIN_BODY: f32 = 240.0;
/// How many refused rows the status line quotes: a list of forty lines is a report, not a sentence.
const REFUSALS_SHOWN: usize = 3;

/// Which half of the tree column is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum View {
    /// The items the package carries.
    #[default]
    Items,
    /// The registries those items are read through.
    Registry,
}

/// One package the catalogue connects: the folder it lives in and the number its items carry.
#[derive(Clone, Debug)]
struct PackageInfo {
    folder: String,
    id: u32,
    label: String,
}

/// A property's value while the person is typing it.
///
/// A length is held in millimetres because that is what the field shows and what the maker types; the
/// conversion to micrometres happens once, when the draft becomes a record (`AGENTS.md` §4.3).
#[derive(Clone, Debug)]
enum ValueDraft {
    /// A length in millimetres or a count.
    Number(f64),
    /// A price: the amount in minor units, and the record's price it was read from.
    ///
    /// The price keeps its currency and its provenance, so a card that rewrites the amount of an
    /// imported price keeps the currency the import wrote it in; the source turns into `Typed` only
    /// when the amount itself changes (`§11`).
    Money {
        /// The amount in whole minor units of the price's currency.
        minor: f64,
        /// The record's price, or `None` while the package names no currency to write one in.
        price: Option<Price>,
    },
    /// A text.
    Text(String),
    /// One slug of a closed list.
    Choice(String),
    /// A value the card has no field for, kept exactly as the record holds it.
    Kept(PropertyValue),
}

/// The record being edited: everything the card shows, before it is a record again.
struct Draft {
    id: ItemId,
    kind: KindCode,
    name: String,
    slug: String,
    archived: bool,
    /// Whether the slug follows the name: a new record derives one until the person types their own.
    slug_follows_name: bool,
    /// One value per property the kind accepts.
    values: BTreeMap<PropertyCode, ValueDraft>,
    /// Whether the record is not in the folder yet.
    is_new: bool,
}

/// The catalogue application's state and its one screen.
///
/// The state is view state: which item is open, what the filter says, on which half of the column the
/// person is looking. Nothing here is a document, and nothing here is written to a scene file.
pub struct CatalogueEditor {
    root: PathBuf,
    source: FolderSource,
    packages: Vec<PackageInfo>,
    catalogue: Option<Catalogue>,
    /// Why the folder did not read, when it did not.
    refusal: Option<String>,
    /// The item the card shows.
    selection: Option<ItemId>,
    draft: Option<Draft>,
    /// The package a new record goes into, as an index into [`CatalogueEditor::packages`].
    new_package: usize,
    filter: String,
    view: View,
    /// The last thing the application said, and whether it is good news.
    status: Option<String>,
    /// Whether the person asked for a price list this frame; the shell takes it and asks for a file.
    import_requested: bool,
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
    fn freshness(&self, price: &Price) -> Option<catalog::Freshness> {
        Some(price.freshness(self.today?, self.max_age_days?))
    }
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
            new_package: 0,
            filter: String::new(),
            view: View::Items,
            status: None,
            import_requested: false,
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
        self.catalogue.as_ref()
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

    /// Reads the folder again, keeping the open record when it still resolves.
    ///
    /// This is what the *Reload* button and a supplier's copied folder both do; the editor's own
    /// watcher does the same thing at a frame boundary (`app/src/catalogue_watch.rs`).
    pub fn reload(&mut self) {
        self.packages.clear();
        self.catalogue = None;
        self.refusal = None;
        match self.source.packages() {
            Ok(names) => {
                for folder in names {
                    match self.source.manifest(&folder) {
                        Ok(manifest) => {
                            self.packages.push(PackageInfo { folder, id: manifest.id, label: manifest.name })
                        }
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
            Ok(catalogue) => self.catalogue = Some(catalogue),
            Err(error) => self.refusal = Some(error.to_string()),
        }
        if let Some(id) = self.selection
            && self.catalogue.as_ref().is_none_or(|catalogue| catalogue.item(id).is_none())
        {
            self.selection = None;
            self.draft = None;
        }
    }

    /// Opens one record in the card.
    pub fn select(&mut self, id: ItemId) {
        let Some(catalogue) = self.catalogue.as_ref() else { return };
        let Some(item) = catalogue.item(id) else { return };
        self.selection = Some(id);
        self.draft = Some(Draft::of(catalogue, item, false));
        self.status = None;
    }

    /// Opens a record the folder does not carry yet: the next free serial of the chosen package.
    ///
    /// The serial is the package's next free number rather than a guess at a name, because the id is
    /// what a scene stores and a rename must not move it (§18.1 the id block is the package's).
    pub fn new_item(&mut self) {
        let Some(catalogue) = self.catalogue.as_ref() else { return };
        let Some(package) = self.packages.get(self.new_package).cloned() else { return };
        let serial = catalogue
            .items()
            .filter(|item| item.id().package() == package.id)
            .map(|item| item.id().serial())
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let Some(id) = ItemId::new(package.id, serial) else { return };
        let Some(kind) = catalogue.kinds().iter().next().map(|kind| kind.code()) else { return };
        self.selection = None;
        self.draft = Some(Draft::new(id, kind, catalogue));
        self.status = None;
    }

    /// Writes the open record into its package, and reads the folder again.
    ///
    /// One save is one record and one revision: the writer validates the whole candidate catalogue, so
    /// a value the reader would refuse is a sentence and an untouched folder, and the reader's stamp
    /// moves once, after the record is in place.
    pub fn save(&mut self, lang: Lang) -> Result<ItemId, String> {
        let draft = self.draft.as_ref().ok_or_else(|| Message::CataloguePickItem.text(lang))?;
        let catalogue = self.catalogue.as_ref().ok_or_else(|| Message::CatalogueEmpty.text(lang))?;
        let item = draft.to_item(catalogue)?;
        let id = item.id();
        let package = self
            .packages
            .iter()
            .find(|package| package.id == id.package())
            .map(|package| package.folder.clone())
            .ok_or_else(|| format!("no connected package carries the id {}", id.serial()))?;
        let mut writer = FolderWriter::open(&self.root).map_err(|error| error.to_string())?;
        if let Err(refusal) = writer.save_item(&package, &item) {
            let sentence = refusal.to_string();
            self.status = Some(sentence.clone());
            return Err(sentence);
        }
        writer.close();
        self.reload();
        self.select(id);
        if let Some(draft) = self.draft.as_mut() {
            draft.is_new = false;
            draft.slug_follows_name = false;
        }
        self.status = Some(Message::CatalogueSaved.text(lang).to_owned());
        Ok(id)
    }

    /// Sets the day a card judges a price against and the workshop's limit, in days.
    ///
    /// `None` in either half means "no verdict": a price is shown with its date and nothing is said
    /// about its age, because a rule the shell did not supply is not the card's to invent.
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
        let records = batch.records(catalogue);
        if records.is_empty() {
            let sentence = batch.sentence();
            let shown = if refused.is_empty() { String::new() } else { format!(" — {}", refused.join("; ")) };
            self.status = Some(format!("{sentence}{shown}"));
            return Err(sentence);
        }
        // One package, one revision: the batch is grouped because a package's manifest is its own
        // history, and a list may price records of several packages.
        let mut by_package: BTreeMap<u32, Vec<NomenclatureItem>> = BTreeMap::new();
        for record in records {
            by_package.entry(record.id().package()).or_default().push(record);
        }
        let mut writer = FolderWriter::open(&self.root).map_err(|error| error.to_string())?;
        for (package, records) in &by_package {
            let folder = self
                .packages
                .iter()
                .find(|info| info.id == *package)
                .map(|info| info.folder.clone())
                .ok_or_else(|| format!("no connected package carries the id prefix {package}"))?;
            if let Err(error) = writer.save_items(&folder, records) {
                let sentence = error.to_string();
                self.status = Some(sentence.clone());
                return Err(sentence);
            }
        }
        writer.close();
        self.reload();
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
        self.toolbar(ui, lang);
        ui.separator();
        let body = (ui.available_height() - STATUS_HEIGHT).max(MIN_BODY);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(vec2(TREE_WIDTH, body), Layout::top_down(Align::Min), |ui| {
                // The switch belongs to the window, not to one of the two bodies: a selector drawn
                // by the view it leaves is a window with no way back (X140).
                self.view_switch(ui, lang);
                ui.separator();
                egui::ScrollArea::vertical().id_salt("catalogue-tree").show(ui, |ui| match self.view {
                    View::Items => self.tree(ui, lang),
                    View::Registry => self.registry(ui, lang),
                });
            });
            ui.separator();
            ui.allocate_ui_with_layout(vec2(ui.available_width(), body), Layout::top_down(Align::Min), |ui| {
                egui::ScrollArea::vertical().id_salt("catalogue-card").show(ui, |ui| self.card(ui, lang));
            });
        });
        ui.separator();
        self.status_line(ui, lang);
    }

    /// The folder, the package a new record goes into, and the two actions.
    fn toolbar(&mut self, ui: &mut Ui, lang: Lang) {
        ui.horizontal(|ui| {
            ui.strong(Message::CatalogueTitle.text(lang));
            ui.separator();
            ui.small(Message::CatalogueFolder.text(lang));
            ui.monospace(self.root.to_string_lossy().to_string());
            if ui.button(Message::CatalogueReload.text(lang)).clicked() {
                self.reload();
            }
            ui.separator();
            if !self.packages.is_empty() {
                egui::ComboBox::from_id_salt("catalogue-package")
                    .selected_text(
                        self.packages.get(self.new_package).map_or_else(String::new, |package| package.label.clone()),
                    )
                    .show_ui(ui, |ui| {
                        for index in 0..self.packages.len() {
                            let label = self.packages.get(index).map_or_else(String::new, |p| p.label.clone());
                            ui.selectable_value(&mut self.new_package, index, label);
                        }
                    });
            }
            if ui.button(Message::CatalogueNewItem.text(lang)).clicked() {
                self.new_item();
            }
            if ui.button(Message::CatalogueSave.text(lang)).clicked() {
                // The refusal is already the status line: `save` writes its own sentence.
                let _ = self.save(lang);
            }
            if ui.button(Message::CatalogueImportPrices.text(lang)).clicked() {
                // The shell owns the system file manager, so the press becomes a request it takes.
                self.import_requested = true;
            }
        });
    }

    /// The two views, and the only place that chooses between them.
    fn view_switch(&mut self, ui: &mut Ui, lang: Lang) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.view, View::Items, Message::CatalogueItems.text(lang));
            ui.selectable_value(&mut self.view, View::Registry, Message::CatalogueRegistry.text(lang));
        });
    }

    /// The left column: the items the packages carry.
    fn tree(&mut self, ui: &mut Ui, lang: Lang) {
        ui.add(TextEdit::singleline(&mut self.filter).hint_text(Message::CatalogueFilter.text(lang)));
        let Some(catalogue) = self.catalogue.as_ref() else {
            ui.small(self.refusal.clone().unwrap_or_else(|| Message::CatalogueEmpty.text(lang).to_owned()));
            return;
        };
        let filter = self.filter.to_lowercase();
        let mut opened = None;
        for kind in catalogue.kinds().iter() {
            let mut items: Vec<(&str, ItemId, bool)> = catalogue
                .items_of_kind(kind.code())
                .map(|item| (item.name(), item.id(), item.is_archived()))
                .filter(|(name, _, _)| filter.is_empty() || name.to_lowercase().contains(&filter))
                .collect();
            items.sort_by(|left, right| left.0.cmp(right.0));
            if items.is_empty() {
                continue;
            }
            ui.add_space(4.0);
            ui.small(kind_label(kind.slug().as_str(), kind.label(), lang));
            for (name, id, archived) in items {
                let selected = self.draft.as_ref().is_some_and(|draft| draft.id == id);
                let label = if archived { format!("{name}  ·") } else { name.to_owned() };
                if ui.selectable_label(selected, label).clicked() {
                    opened = Some(id);
                }
            }
        }
        if let Some(id) = opened {
            self.select(id);
        }
    }

    /// The registry view: the kinds and the rows that make them, read-only.
    fn registry(&self, ui: &mut Ui, lang: Lang) {
        let Some(catalogue) = self.catalogue.as_ref() else {
            ui.small(Message::CatalogueEmpty.text(lang));
            return;
        };
        if catalogue.kinds().is_empty() {
            ui.small(Message::CatalogueNoRegistry.text(lang));
            return;
        }
        for kind in catalogue.kinds().iter() {
            ui.add_space(4.0);
            ui.strong(kind_label(kind.slug().as_str(), kind.label(), lang));
            ui.small(kind.slug().as_str());
            for code in kind.accepts() {
                let Some(row) = catalogue.properties().get(*code) else { continue };
                let required = if kind.required().contains(code) {
                    format!(" *  {}", Message::CatalogueRequired.text(lang))
                } else {
                    String::new()
                };
                let name = property_label(row.slug().as_str(), row.label(), lang);
                let unit = number_unit(catalogue, row.ty());
                ui.monospace(format!("{name}  {}{required}", type_name(row.ty(), lang, unit)));
            }
        }
    }

    /// The card: the open record, its kind's rows, and the one writing action.
    fn card(&mut self, ui: &mut Ui, lang: Lang) {
        let Some(catalogue) = self.catalogue.as_ref() else {
            ui.small(self.refusal.clone().unwrap_or_else(|| Message::CatalogueEmpty.text(lang).to_owned()));
            return;
        };
        let Some(mut draft) = self.draft.take() else {
            ui.small(Message::CataloguePickItem.text(lang));
            if self.status.is_some() {
                ui.separator();
                ui.small(self.status.clone().unwrap_or_default());
            }
            return;
        };

        let kinds: Vec<(KindCode, String)> = catalogue
            .kinds()
            .iter()
            .map(|kind| (kind.code(), kind_label(kind.slug().as_str(), kind.label(), lang)))
            .collect();
        ui.horizontal(|ui| {
            ui.small(Message::CatalogueIdentifier.text(lang));
            ui.monospace(format!("{}", draft.id));
            if draft.is_new {
                ui.separator();
                ui.small(Message::CatalogueKind.text(lang));
                let selected = kinds
                    .iter()
                    .find(|(code, _)| *code == draft.kind)
                    .map_or_else(String::new, |(_, label)| label.clone());
                // The combo writes a copy and the draft answers the new kind once, in one place:
                // writing `draft.kind` on its own left the old kind's rows in the draft, so the
                // rows the new kind accepts had no value and drew a dash nothing could be typed
                // into (O43).
                let mut chosen = draft.kind;
                egui::ComboBox::from_id_salt("catalogue-kind").selected_text(selected).show_ui(ui, |ui| {
                    for (code, label) in &kinds {
                        ui.selectable_value(&mut chosen, *code, label);
                    }
                });
                if chosen != draft.kind {
                    draft.change_kind(chosen, catalogue);
                }
            } else if let Some(kind) = catalogue.kinds().get(draft.kind) {
                ui.separator();
                ui.small(Message::CatalogueKind.text(lang));
                ui.label(kind_label(kind.slug().as_str(), kind.label(), lang));
            }
        });

        ui.horizontal(|ui| {
            ui.small(Message::CatalogueName.text(lang));
            ui.add(TextEdit::singleline(&mut draft.name));
        });
        ui.horizontal(|ui| {
            ui.small(Message::CatalogueSlug.text(lang));
            if ui.add(TextEdit::singleline(&mut draft.slug)).changed() {
                draft.slug_follows_name = false;
            }
        });
        ui.checkbox(&mut draft.archived, Message::CatalogueArchived.text(lang));
        ui.separator();

        ui.strong(Message::CatalogueProperties.text(lang));
        if let Some(kind) = catalogue.kinds().get(draft.kind) {
            let rows: Vec<Property> =
                kind.accepts().iter().filter_map(|code| catalogue.properties().get(*code).cloned()).collect();
            egui::Grid::new("catalogue-props").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                for row in rows {
                    let required = kind.required().contains(&row.code());
                    let name = property_label(row.slug().as_str(), row.label(), lang);
                    ui.label(if required { format!("{name} *") } else { name });
                    let value = draft.values.get(&row.code()).cloned();
                    // The number box draws its unit as a caption beside itself, which a grid cell
                    // cannot hold: a row of its own gives the field the layout it expects.
                    let mut written = None;
                    let aging = self.price_aging;
                    let unit = number_unit(catalogue, row.ty());
                    ui.horizontal(|ui| written = field(ui, row.ty(), value, aging, lang, unit));
                    if let Some(value) = written {
                        draft.values.insert(row.code(), value);
                    }
                    ui.end_row();
                }
            });
        }

        if draft.slug_follows_name && !draft.name.is_empty() {
            draft.slug = slug_of(&draft.name);
        }
        self.draft = Some(draft);
    }

    /// The status line: where the folder is, and what the application last said.
    fn status_line(&self, ui: &mut Ui, lang: Lang) {
        ui.horizontal(|ui| {
            if let Some(package) = self.packages.first() {
                ui.small(format!("{}: {}", Message::CataloguePackage.text(lang), package.label));
            }
            ui.separator();
            let sentence = self
                .status
                .clone()
                .or_else(|| self.refusal.clone())
                .unwrap_or_else(|| Message::CatalogueNothingSaved.text(lang).to_owned());
            ui.small(sentence);
        });
    }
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
            slug_follows_name: true,
            values: Self::values_for(kind, catalogue, &BTreeMap::new()),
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
                None => {
                    ValueDraft::default_for(property.ty(), catalogue.currency(), number_unit(catalogue, property.ty()))
                }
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
            slug_follows_name: false,
            values,
            is_new,
        }
    }

    /// The record this draft writes, or the sentence that says why it cannot be one.
    fn to_item(&self, catalogue: &Catalogue) -> Result<NomenclatureItem, String> {
        let mut props = BTreeMap::new();
        for (code, value) in &self.values {
            let Some(row) = catalogue.properties().get(*code) else { continue };
            // A row left blank is no value at all: a property refuses an empty text, so writing the
            // untouched field would refuse the record over a row the person never filled, and a
            // required row still reaches the directory's check and is named there (O43).
            if matches!(value, ValueDraft::Text(text) if text.trim().is_empty()) {
                continue;
            }
            props.insert(*code, value.to_value(row.ty(), number_unit(catalogue, row.ty()))?);
        }
        let slug = Slug::new(&self.slug).map_err(|error| error.to_string())?;
        let mut item = NomenclatureItem::new(self.id, self.kind, self.name.clone(), slug, props)
            .map_err(|error| error.to_string())?;
        if self.archived {
            item = item.archived();
        }
        Ok(item)
    }
}

impl ValueDraft {
    /// The value the card starts a row with when the record does not carry it.
    fn default_for(ty: &PropertyType, currency: Option<&Currency>, unit: Option<&Unit>) -> Self {
        match ty {
            PropertyType::Length { min, .. } => Self::Number(min.millimetres_f64()),
            PropertyType::Count { .. } => Self::Number(0.0),
            PropertyType::Money => {
                Self::Money { minor: 0.0, price: currency.map(|currency| Price::typed(Money::ZERO, currency.clone())) }
            }
            PropertyType::Text { .. } => Self::Text(String::new()),
            PropertyType::Enum(options) => Self::Choice(options.iter().next().cloned().unwrap_or_default()),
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
                Self::Money { minor: price.value().minor() as f64, price: Some(price.clone()) }
            }
            (PropertyType::Text { .. }, PropertyValue::Text(text)) => Self::Text(text.clone()),
            (PropertyType::Enum(_), PropertyValue::Enum(slug)) => Self::Choice(slug.clone()),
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
                let minor = minor.max(0.0).round();
                if !minor.is_finite() || minor > u64::MAX as f64 {
                    return Err("a price that is not a number of minor units".to_owned());
                }
                let amount = Money::from_minor(minor as u64);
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
            (_, Self::Kept(value)) => Ok(value.clone()),
            _ => Err("this row's value is not the type its registry declares".to_owned()),
        }
    }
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
fn field(
    ui: &mut Ui,
    ty: &PropertyType,
    value: Option<ValueDraft>,
    aging: PriceAging,
    lang: Lang,
    unit: Option<&Unit>,
) -> Option<ValueDraft> {
    let mut written = None;
    match (ty, value) {
        (PropertyType::Length { min, max }, Some(ValueDraft::Number(mut millimetres))) => {
            let range = min.millimetres_f64()..=max.millimetres_f64();
            let outcome =
                Scrub::new(&mut millimetres).decimals(1).unit("mm").range(range).policy(CommitPolicy::Live).show(ui);
            if outcome.commit {
                written = Some(ValueDraft::Number(millimetres));
            }
        }
        (PropertyType::Count { max }, Some(ValueDraft::Number(mut count))) => {
            let outcome =
                Scrub::new(&mut count).decimals(0).range(0.0..=*max as f64).policy(CommitPolicy::Live).show(ui);
            if outcome.commit {
                written = Some(ValueDraft::Number(count));
            }
        }
        (PropertyType::Number { min, max, .. }, Some(ValueDraft::Number(mut typed))) => {
            // The field shows what the unit says a person types, so a 118° point is 118 in the box and
            // 118 000 in the file (`§5.4`).
            match unit {
                Some(unit) => {
                    let scale = f64::from(unit.scale());
                    let range = (*min as f64 / scale)..=(*max as f64 / scale);
                    let outcome = Scrub::new(&mut typed)
                        .decimals(usize::from(unit.decimals()))
                        .unit(unit.slug().as_str())
                        .range(range)
                        .policy(CommitPolicy::Live)
                        .show(ui);
                    if outcome.commit {
                        written = Some(ValueDraft::Number(typed));
                    }
                }
                // A number whose unit row is missing cannot be scaled by the card, and the loader
                // refuses such a row before a record reaches it: a box that wrote an unscaled number
                // would file a value nothing can read.
                None => {
                    ui.small("—");
                }
            }
        }
        (PropertyType::Money, Some(ValueDraft::Money { mut minor, price })) => {
            ui.horizontal(|ui| {
                let outcome = Scrub::new(&mut minor).decimals(0).policy(CommitPolicy::Live).show(ui);
                match &price {
                    Some(price) => {
                        ui.small(format!("{} · {}", price.currency().code(), price.source()));
                        if let Some(date) = price.date() {
                            ui.small(date.iso());
                        }
                        // The age is said in the card's own words and only when the shell supplied
                        // both halves of the rule, so a card never invents a shelf life.
                        match aging.freshness(price) {
                            Some(catalog::Freshness::Stale { days, limit_days }) => {
                                ui.small(Message::PriceStale.with(lang, [days, limit_days]));
                            }
                            Some(catalog::Freshness::Fresh { days }) => {
                                ui.small(Message::PriceFresh.with(lang, [days]));
                            }
                            Some(catalog::Freshness::Undated) => {
                                ui.small(Message::PriceUndated.text(lang));
                            }
                            None => {}
                        }
                    }
                    None => {
                        ui.small(Message::PriceNoCurrency.text(lang));
                    }
                }
                if outcome.commit {
                    written = Some(ValueDraft::Money { minor, price });
                }
            });
        }
        (PropertyType::Text { .. }, Some(ValueDraft::Text(mut text))) => {
            if ui.add(TextEdit::singleline(&mut text)).changed() {
                written = Some(ValueDraft::Text(text));
            }
        }
        (PropertyType::Enum(options), Some(ValueDraft::Choice(mut chosen))) => {
            egui::ComboBox::from_id_salt(format!("catalogue-enum-{chosen}")).selected_text(chosen.clone()).show_ui(
                ui,
                |ui| {
                    for option in options {
                        ui.selectable_value(&mut chosen, option.clone(), option.clone());
                    }
                },
            );
            written = Some(ValueDraft::Choice(chosen));
        }
        (_, Some(ValueDraft::Kept(value))) => {
            ui.monospace(describe(&value));
        }
        (_, None) => {
            ui.small("—");
        }
        _ => {
            ui.small("—");
        }
    }
    written
}

/// A value in the words a person reads, for the rows the card cannot edit yet.
fn describe(value: &PropertyValue) -> String {
    match value {
        PropertyValue::Length(length) => format!("{} mm", length.millimetres_f64()),
        PropertyValue::Count(count) => format!("{count}"),
        PropertyValue::Money(price) => format!("{price}"),
        PropertyValue::Text(text) => text.clone(),
        PropertyValue::Enum(slug) => slug.clone(),
        PropertyValue::Number(number) => format!("{number}"),
        PropertyValue::Bool(flag) => format!("{flag}"),
        PropertyValue::Asset(asset) => format!("{} · {}", asset.path(), asset.hash()),
        PropertyValue::Set(values) => values.iter().map(describe).collect::<Vec<_>>().join(", "),
        PropertyValue::Ref(id) => format!("{id}"),
        PropertyValue::Date(date) => format!("{date:?}"),
        PropertyValue::Color(rgb) => format!("{} {} {}", rgb.red, rgb.green, rgb.blue),
    }
}

/// The type of a registry row, in the words the registry view prints.
/// The word a kind is drawn with.
///
/// The starter rows ship with this build, so their slugs are ours and answer the interface's
/// language; a slug no table knows keeps the label its package wrote, because a supplier's
/// vocabulary is the supplier's own (X140).
fn kind_label(slug: &str, label: &str, lang: Lang) -> String {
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
fn property_label(slug: &str, label: &str, lang: Lang) -> String {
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
            kinds: vec![KindWire {
                code: 1,
                slug: "sheet-material".to_owned(),
                label: "Sheet material".to_owned(),
                accepts: vec![1, 2],
                required: vec![1],
                sets: Vec::new(),
                traits: Vec::new(),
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

        editor.new_item();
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
        assert_ne!(before, after, "the batch moved the revision");
        let catalogue = editor.catalogue().expect("read back");
        let id = ItemId::new(1, 1).expect("an id");
        let price = catalogue.price(catalogue.item(id).expect("the record")).expect("the price the batch wrote");
        assert_eq!(price.value().minor(), 320_000);
        assert_eq!(price.currency().code(), "RUB");
        assert_eq!(price.price.source().system().map(|system| system.as_str()), Some("erp"));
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
        editor.new_item();
        let draft = editor.draft.as_mut().expect("a new record");
        draft.name = "Too thick".to_owned();
        draft.slug = "too-thick".to_owned();
        draft.values.insert(PropertyCode::new(1).expect("a code"), ValueDraft::Number(250.0));
        let refusal = editor.save(Lang::En).expect_err("a 250 mm sheet is not this package's row");
        assert!(refusal.contains("250"), "the sentence names the number: {refusal}");
        assert_eq!(FolderSource::at(&root).revision().expect("a stamp"), before, "nothing was written");
    }

    #[test]
    fn the_card_draws_the_record_it_opened() {
        // Headless: the surface is driven through a raw input pass and the result is read back from
        // the frame's own shapes, so the screen is checked without taking the person's display.
        let root = folder("catalogue-draws");
        let mut editor = CatalogueEditor::open(&root);
        editor.new_item();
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
    fn the_screen_comes_back_from_the_registry() {
        // X140: the two view selectors were drawn by the items view alone, so choosing *Registry*
        // left a window with no way back. Both views now carry the switch.
        let root = folder("catalogue-registry-back");
        let mut editor = CatalogueEditor::open(&root);
        let context = egui::Context::default();
        crate::set_language(&context, Lang::Ru);
        let first = frame(&context, &mut editor, Vec::new());
        assert!(words(&first).iter().any(|text| text == "Реестр"), "the switch is up: {:?}", words(&first));

        click(&context, &mut editor, &first, "Реестр");
        assert_eq!(editor.view, View::Registry, "the registry opened");
        let registry = frame(&context, &mut editor, Vec::new());
        assert!(
            words(&registry).iter().any(|text| text == "Предметы"),
            "and the way back is drawn: {:?}",
            words(&registry)
        );

        click(&context, &mut editor, &registry, "Предметы");
        assert_eq!(editor.view, View::Items, "the items came back");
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
        editor.catalogue = Some(catalog::default_catalogue().expect("the starter package"));
        editor.new_item();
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
            ("layout-rule", ValueDraft::Text("side-panel-pattern".to_owned())),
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
        editor.catalogue = Some(catalog::default_catalogue().expect("the starter package"));
        editor.new_item();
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
        let drawn = words(&frame(&context, &mut editor, Vec::new()));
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

    /// One headless frame of the screen, as every text it painted and where it landed.
    fn frame(
        context: &egui::Context,
        editor: &mut CatalogueEditor,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0))),
            events,
            ..Default::default()
        };
        let output = context.run_ui(input, |ui| editor.show(ui));
        let drawn = placed(&output.shapes);
        output.drop_without_applying_deltas();
        drawn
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

    #[test]
    fn a_slug_follows_a_name_until_the_person_types_their_own() {
        assert_eq!(slug_of("White melamine 18 mm"), "white-melamine-18-mm");
        assert_eq!(slug_of("  Oak / veneer  "), "oak-veneer");
    }
}
