//! The catalogue application: the window that edits the workshop's catalogue.
//!
//! It is a second screen on the same stack, not a second editor (`docs/domain/nomenclature.md` §12,
//! ADR 0158): the editor reads the catalogue and never writes it, and this window does the opposite —
//! it owns a folder, one writer at a time, and no document at all. There is no scene, no selection of
//! nodes and no undo; a save is one record and one revision, and the editor applies it at its next
//! frame boundary (§13).
//!
//! Why a mode of the one binary rather than a second `[[bin]]`: the shell has no library — `app` is a
//! single binary root, so a second root could not read `settings.json` and would write the rule for
//! "where `nomenclature/` lives" a second time. `z3l catalogue` opens the same window with the same
//! rules, and the day `app` splits into a library and thin binaries (`plan/debt.md`), this window
//! moves without a rewrite.
//!
//! This screen has no settings of its own, so it speaks the language the shell's settings file names
//! (O19): a workshop that chose Russian in the editor reads a Russian second window, title included.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use catalog::{Answer, Catalogue, Query};
use eframe::egui;
use ui::CatalogueEditor;
use ui::theme;

use crate::file_picker::{Order, PickMode, Picker, Started, folder_of};
use crate::settings_store::SettingsStore;

/// How old a material's price may be before the card warns, in days.
///
/// A workshop's own number, so it belongs to the standards package O2 will bring; until that exists
/// the window carries the default every shop recognises, and `plan/debt.md` holds the gap.
const PRICE_MAX_AGE_DAYS: u32 = 365;

/// The day this window judges prices against, read once when it opens.
///
/// The directory has no clock (`docs/domain/nomenclature.md` §11): the shell reads today, the card
/// only compares it with the dates a price carries.
fn today() -> Option<catalog::Date> {
    let stamp = export::now_timestamp().ok()?;
    export::exported_on(&stamp)
}

/// The language this screen speaks: the one the workshop chose in the editor's settings (O19).
///
/// The window never carries a language of its own: it reads the same file the shell writes, and a
/// missing or unreadable file is the ordinary first run, which answers the default.
fn language_of(store: &SettingsStore) -> ui::Lang {
    store.load().settings.appearance.language.lang()
}

/// The words the window carries before it draws: the product name and the screen's own title.
fn title(lang: ui::Lang) -> String {
    format!("{} — {}", theme::PRODUCT_NAME, ui::Message::CatalogueTitle.text(lang))
}

/// The folder the catalogue lives in, as the store resolves it: beside the settings file.
fn default_root_of(store: &SettingsStore) -> PathBuf {
    store.catalogue_root().unwrap_or_default()
}

/// Opens the catalogue window on `root`, or on the folder the editor watches.
///
/// The window is the application: it stays open on a refused folder and says which file is wrong,
/// because the person holding a supplier's package has to read the line the reader complains about.
pub fn run(root: Option<PathBuf>) -> eframe::Result {
    let store = SettingsStore::for_workspace();
    let lang = language_of(&store);
    let folder = root.unwrap_or_else(|| default_root_of(&store));
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title(lang))
            .with_app_id(crate::APP_ID)
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([720.0, 480.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    options.wgpu_options = crate::preview::with_ray_query(options.wgpu_options);
    eframe::run_native(
        theme::PRODUCT_NAME,
        options,
        Box::new(move |cc| {
            ui::set_language(&cc.egui_ctx, lang);
            theme::install(&cc.egui_ctx);
            Ok(Box::new(CatalogueWindow::new(folder, &cc.egui_ctx)))
        }),
    )
}

/// One question for the worker: the directory as it stood, and what the window asks it.
struct Ask {
    catalogue: Arc<Catalogue>,
    query: Query,
}

/// One answer, and the question it answers.
struct Answered {
    query: Query,
    answer: Answer,
}

/// The worker that runs the window's queries off the frame path (ADR 0257).
///
/// The frame hands over one question at the end of a frame and takes one answer at the start of the
/// next, so a keystroke costs the worker and a frame costs its rows. A queue of requests collapses to
/// the last one: an older question answers a filter the person has already left.
struct Queries {
    requests: Sender<Ask>,
    answers: Receiver<Answered>,
}

impl Queries {
    /// Starts the worker, which wakes the window when an answer is ready.
    fn start(ctx: &egui::Context) -> Option<Self> {
        let (requests, asks) = mpsc::channel::<Ask>();
        let (answers, heard) = mpsc::channel::<Answered>();
        let wake = ctx.clone();
        let spawned = thread::Builder::new().name("z3l-catalogue-query".to_owned()).spawn(move || {
            while let Ok(mut ask) = asks.recv() {
                while let Ok(newer) = asks.try_recv() {
                    ask = newer;
                }
                let answered = Answered { query: ask.query.clone(), answer: ask.catalogue.query(&ask.query) };
                if answers.send(answered).is_err() {
                    return;
                }
                wake.request_repaint();
            }
        });
        match spawned {
            Ok(_) => Some(Self { requests, answers: heard }),
            Err(error) => {
                // No worker, no off-frame query: the window answers in the frame it asks, which is
                // slower but never a window that waits for a thread that does not exist.
                log::warn!("the catalogue's queries run in the frame: {error}");
                None
            }
        }
    }

    /// Hands the worker a question.
    fn ask(&self, catalogue: Arc<Catalogue>, query: Query) {
        if let Err(error) = self.requests.send(Ask { catalogue, query }) {
            log::warn!("the catalogue's query worker is gone: {error}");
        }
    }

    /// The answer waiting at this frame boundary, if the worker has finished one.
    fn take(&self) -> Option<Answered> {
        self.answers.try_recv().ok()
    }
}

/// The window's state: the editor, the file manager, and the worker that answers its queries.
///
/// The one key is Save, and it is the card's own action rather than a second way in: the card draws
/// the button, the key presses it.
struct CatalogueWindow {
    editor: CatalogueEditor,
    /// The workspace settings file, where the preferred supplier is persisted (O51).
    settings_store: SettingsStore,
    /// The system file manager, asked for one price list at a time (ADR 0182).
    picker: Picker,
    /// The query worker, or `None` when the platform refused a thread.
    queries: Option<Queries>,
    /// Whether Discard already released the close the OS asked for.
    closing: bool,
}

impl CatalogueWindow {
    fn new(folder: PathBuf, ctx: &egui::Context) -> Self {
        let mut editor = CatalogueEditor::open(folder);
        editor.set_price_aging(today(), Some(PRICE_MAX_AGE_DAYS));
        let store = SettingsStore::for_workspace();
        editor.set_preferred_source(store.load().settings.catalogue.preferred_source);
        let material_store = store.materials();
        let library = match materials::Catalog::open(material_store.as_ref()) {
            Ok(library) => library,
            Err(error) => {
                log::warn!("the workshop's render material library could not be read: {error}");
                materials::Catalog::standard().unwrap_or_default()
            }
        };
        editor.set_materials(library);
        Self { editor, settings_store: store, picker: Picker::new(), queries: Queries::start(ctx), closing: false }
    }

    /// Guards unsaved edits when the OS asks to close the window, and releases the close once the
    /// person discards them. A clean record closes at once without taking over the event.
    fn handle_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().close_requested()) && !self.closing && self.editor.request_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if self.editor.take_close_request() {
            self.closing = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Ctrl+S saves what the open tab edits through the same path as the Save button.
    fn shortcut(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.key_pressed(egui::Key::S) && input.modifiers.command) {
            let lang = ui::language(ctx);
            let _ = self.editor.save_active(lang);
        }
    }

    /// Turns the card's *Import prices* press into a request to the system file manager.
    ///
    /// The dialog opens in the folder the directory lives in and lists CSV files: a price list is a
    /// supplier's export, never a scene, and the editor itself creates no window (ADR 0158).
    fn ask_for_prices(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let order = Order { mode: PickMode::Prices, folder: folder_of(Some(self.editor.root())), name: None, lang };
        match self.picker.start(ctx, order) {
            Ok(Started::Asked | Started::Busy) => {}
            Err(reason) => log::warn!("the system file manager could not be opened: {reason}"),
        }
    }

    /// Turns the toolbar's *Import hardware set* press into a folder pick.
    fn ask_for_set(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let order =
            Order { mode: PickMode::CatalogueSet, folder: folder_of(Some(self.editor.root())), name: None, lang };
        match self.picker.start(ctx, order) {
            Ok(Started::Asked | Started::Busy) => {}
            Err(reason) => log::warn!("the system file manager could not be opened: {reason}"),
        }
    }

    /// Shows a package folder in the system file manager, the way the render page opens its own.
    fn open_folder(&mut self, folder: &std::path::Path) {
        let program = if cfg!(target_os = "windows") {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if let Err(error) = std::process::Command::new(program).arg(folder).spawn() {
            log::warn!(
                target: "z3l::shell",
                "the system file manager could not open {}: {error}",
                folder.display()
            );
            self.editor.set_status(error.to_string());
        }
    }

    /// Turns the card's *Choose a model file…* press into a request to the system file manager.
    fn ask_for_model(&mut self, ctx: &egui::Context) {
        let lang = ui::language(ctx);
        let order =
            Order { mode: PickMode::CatalogueModel, folder: folder_of(Some(self.editor.root())), name: None, lang };
        match self.picker.start(ctx, order) {
            Ok(Started::Asked | Started::Busy) => {}
            Err(reason) => log::warn!("the system file manager could not be opened: {reason}"),
        }
    }

    /// Reads and validates the chosen scene, then hands it to the editor to attach as the record's part.
    fn attach_chosen(&mut self, path: &std::path::Path, lang: ui::Lang) -> Result<(), String> {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        let name = path.file_name().map(std::path::PathBuf::from).unwrap_or_default();
        if let Err(error) = project::parse_part(&bytes, &name) {
            let sentence = error.to_string();
            self.editor.set_status(sentence.clone());
            return Err(sentence);
        }
        self.editor.attach_model(path, &bytes, lang).map(|_| ())
    }

    /// Takes the model file the person chose, once its answer has landed.
    fn take_model(&mut self, ctx: &egui::Context) {
        let Some((order, answer)) = self.picker.take() else { return };
        if order.mode != PickMode::CatalogueModel {
            return;
        }
        let Some(path) = answer else { return };
        let lang = ui::language(ctx);
        let _ = self.attach_chosen(&path, lang);
    }

    /// Reads the chosen set folder and installs it as one package, once its answer has landed.
    fn take_set(&mut self) {
        let Some((order, answer)) = self.picker.take() else { return };
        if order.mode != PickMode::CatalogueSet {
            return;
        }
        let Some(folder) = answer else { return };
        let Some(date) = today() else {
            self.editor.set_status("the system clock cannot name today".to_owned());
            return;
        };
        let root = self.editor.root().to_path_buf();
        let currency = match crate::hardware_set::currency_of(&root) {
            Ok(currency) => currency,
            Err(error) => {
                self.editor.set_status(error);
                return;
            }
        };
        match crate::hardware_set::import_folder(&root, &folder, date, currency) {
            Ok(imported) => {
                self.editor.set_status(imported.sentence());
                self.editor.reload();
            }
            Err(error) => self.editor.set_status(error),
        }
    }

    /// Hands the window's question to the worker, or answers it here when there is no worker.
    fn ask(&mut self, query: Query) {
        let Some(catalogue) = self.editor.catalogue_shared() else { return };
        match &self.queries {
            Some(queries) => queries.ask(catalogue, query),
            None => {
                let answer = catalogue.query(&query);
                self.editor.set_answer(query, answer);
            }
        }
    }

    /// Takes the price list the person chose, once its answer has landed.
    ///
    /// A cancelled pick answers nothing and says nothing: closing the dialog is not a failure, and the
    /// next *Import prices* still asks.
    fn take_prices(&mut self, ctx: &egui::Context) {
        let Some((order, answer)) = self.picker.take() else {
            return;
        };
        if order.mode != PickMode::Prices {
            return;
        }
        let Some(path) = answer else {
            return;
        };
        let lang = ui::language(ctx);
        // The refusal is the status line: `import_prices` writes its own sentence there.
        let _ = self.editor.import_prices(&path, lang);
    }
}

/// Attaches one dropped `.z3l` part through the same validated path as the file picker.
fn attach_dropped_models(
    editor: &mut CatalogueEditor,
    paths: &[std::path::PathBuf],
    pointer: Option<egui::Pos2>,
    lang: ui::Lang,
) {
    if paths.is_empty() {
        editor.set_status(ui::Message::CatalogueDropNoPath.text(lang).to_owned());
        return;
    }
    let path = match editor.dropped_model_path(paths, pointer, lang) {
        Ok(path) => path,
        Err(sentence) => {
            if !sentence.is_empty() {
                editor.set_status(sentence);
            }
            return;
        }
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            editor.set_status(error.to_string());
            return;
        }
    };
    let name = path.file_name().map(std::path::PathBuf::from).unwrap_or_default();
    if let Err(error) = project::parse_part(&bytes, &name) {
        editor.set_status(ui::Message::CatalogueDropNotPart.with(lang, [error.to_string().as_str()]));
        return;
    }
    let _ = editor.attach_model(&path, &bytes, lang);
}

/// Writes the preferred supplier into the workspace settings, keeping every other field.
fn save_preferred_source(store: &SettingsStore, preferred: Option<String>) -> Result<(), String> {
    let mut loaded = store.load();
    loaded.settings.catalogue.preferred_source = preferred;
    store.save(&loaded.settings)
}

impl eframe::App for CatalogueWindow {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.handle_close(ui.ctx());
        self.shortcut(ui.ctx());
        self.take_prices(ui.ctx());
        if self.editor.take_import_request() {
            self.ask_for_prices(ui.ctx());
        }
        self.take_model(ui.ctx());
        if self.editor.take_model_request() {
            self.ask_for_model(ui.ctx());
        }
        self.take_set();
        if self.editor.take_set_request() {
            self.ask_for_set(ui.ctx());
        }
        if let Some(folder) = self.editor.take_open_folder_request() {
            self.open_folder(&folder);
        }
        // The answer the worker finished, filed before the frame draws; then the frame, which asks
        // for the next one; then the question, which the worker takes (ADR 0257).
        if let Some(answered) = self.queries.as_ref().and_then(Queries::take) {
            self.editor.set_answer(answered.query, answered.answer);
        }
        self.editor.show(ui);
        let dropped: Vec<std::path::PathBuf> =
            ui.ctx().input(|input| input.raw.dropped_files.iter().map(|file| file.path().to_path_buf()).collect());
        if !dropped.is_empty() {
            let described: Vec<std::path::PathBuf> =
                dropped.into_iter().filter(|path| !path.as_os_str().is_empty()).collect();
            let pointer = ui.ctx().input(|input| input.pointer.hover_pos().or_else(|| input.pointer.interact_pos()));
            attach_dropped_models(&mut self.editor, &described, pointer, ui::language(ui.ctx()));
        }
        if let Some(preferred) = self.editor.take_preferred_source_request()
            && let Err(error) = save_preferred_source(&self.settings_store, preferred)
        {
            log::warn!("the preferred supplier could not be saved: {error}");
            self.editor.set_status(error);
        }
        self.handle_close(ui.ctx());
        if let Some(query) = self.editor.take_query() {
            self.ask(query);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;
    use ui::settings::{Language, Settings};

    /// A store over a settings file inside a scratch folder, written by `settings`.
    fn store_with(name: &str, settings: &Settings) -> SettingsStore {
        let root = testkit::scratch_dir(name);
        let store = SettingsStore::at(root.join("settings.json"));
        store.save(settings).expect("the settings file");
        store
    }

    #[test]
    fn the_worker_answers_the_question_the_window_last_asked() {
        // The frame hands over one question and takes one answer: a queue collapses to the last
        // question, because an older one answers a filter the person has already left (ADR 0257).
        let ctx = egui::Context::default();
        let queries = Queries::start(&ctx).expect("a query worker");
        let catalogue = Arc::new(testkit::sample_catalog());
        queries.ask(catalogue.clone(), Query { text: "chip".to_owned(), ..Query::all() });
        queries.ask(catalogue, Query { text: "nothing matches".to_owned(), ..Query::all() });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let answered = loop {
            if let Some(answered) = queries.take()
                && answered.query.text == "nothing matches"
            {
                break answered;
            }
            assert!(std::time::Instant::now() < deadline, "the worker answered the last question");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert!(answered.answer.is_empty(), "the question the window asked last is the one answered");
    }

    #[test]
    fn the_window_speaks_the_language_the_workshop_chose() {
        // O19: a workshop that chose Russian in the editor reads a Russian second window, and the
        // title is the same message table the body draws from — never a literal.
        let mut settings = Settings::default();
        settings.appearance.language = Language::Russian;
        let store = store_with("catalogue-russian", &settings);
        let lang = language_of(&store);
        assert_eq!(lang, ui::Lang::Ru, "the file names Russian");
        assert!(title(lang).contains("Справочник номенклатуры"), "the title follows the file: {}", title(lang));
    }

    #[test]
    fn a_workshop_with_no_settings_file_reads_the_default_language() {
        let root = testkit::scratch_dir("catalogue-no-settings");
        let store = SettingsStore::at(root.join("settings.json"));
        let lang = language_of(&store);
        assert_eq!(lang, ui::Lang::En, "the first run answers the default");
        assert!(title(lang).contains("Nomenclature catalogue"), "{}", title(lang));
        assert_ne!(title(ui::Lang::Ru), title(ui::Lang::En), "the title is the message, not one literal");
    }

    #[test]
    fn the_preferred_supplier_is_saved_into_the_workspace_settings() {
        let root = testkit::scratch_dir("catalogue-preferred-save");
        let store = SettingsStore::at(root.join("settings.json"));
        save_preferred_source(&store, Some("dealer".to_owned())).expect("the preference saves");
        assert_eq!(store.load().settings.catalogue.preferred_source.as_deref(), Some("dealer"));
        save_preferred_source(&store, None).expect("clearing the preference saves");
        assert_eq!(store.load().settings.catalogue.preferred_source, None);
    }

    #[test]
    fn the_folder_is_the_one_beside_the_settings_file() {
        let store = store_with("catalogue-root", &Settings::default());
        let root = default_root_of(&store);
        assert_eq!(root.file_name().and_then(|name| name.to_str()), Some(crate::catalogue_watch::CATALOGUE_DIR));
        assert_eq!(root.parent(), store.path().and_then(std::path::Path::parent));
    }

    #[test]
    fn a_chosen_scene_is_copied_into_the_package_linked_and_one_revision_moves() {
        let root = testkit::scratch_dir("catalogue-model-attach");
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::write(
            root.join("directory.json"),
            serde_json::json!({ "version": 1, "packages": ["starter"] }).to_string(),
        )
        .expect("the listing");
        std::fs::write(
            package.join("manifest.json"),
            serde_json::to_string(&catalog::ManifestWire::new(1, "Starter")).expect("a manifest"),
        )
        .expect("the manifest");
        std::fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": catalog::REGISTRY_VERSION,
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000 },
                    { "code": 2, "slug": "decor", "label": "Decor", "type": "text", "max_chars": 48 }
                ],
                "kinds": [{ "code": 1, "slug": "sheet-material", "label": "Sheet material", "accepts": [1, 2], "required": [1] }]
            })
            .to_string(),
        )
        .expect("the registry");
        std::fs::write(
            package.join("items").join("sheet-material-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak shelf", "slug": "oak-shelf",
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string(),
        )
        .expect("the record");

        // A valid scene outside the package.
        let outside = testkit::scratch_dir("catalogue-model-source");
        let scene = outside.join("drawer.z3l");
        let empty = model::Project::new(model::Container::new(
            model::Id::new(1).expect("a document id"),
            "Part",
            model::Placement::IDENTITY,
            Vec::new(),
        ))
        .expect("a document");
        project::SceneFile::new(empty).write(&scene).expect("the scene writes");
        let bytes = std::fs::read(&scene).expect("the scene reads back");

        let ctx = egui::Context::default();
        ui::set_language(&ctx, ui::Lang::En);
        let mut window = CatalogueWindow::new(root.clone(), &ctx);
        let id = model::ItemId::new(1, 1).expect("an id");
        window.editor.select(id);
        let before = catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version;
        window.attach_chosen(&scene, ui::Lang::En).expect("the scene attaches");
        let part = window
            .editor
            .catalogue()
            .and_then(|catalogue| catalogue.item(id))
            .and_then(catalog::NomenclatureItem::part)
            .expect("the record carries its part");
        assert_eq!(part.path().as_str(), "parts/drawer.z3l");
        assert_eq!(part.hash(), &catalog::ContentHash::of_bytes(&bytes));
        assert_eq!(std::fs::read(package.join("parts").join("drawer.z3l")).expect("the copied file"), bytes);
        assert_eq!(
            catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version,
            before + 1,
            "one write moves the manifest once"
        );
        assert_eq!(window.editor.status(), Some(ui::Message::CatalogueModelAttached.text(ui::Lang::En)));
    }

    #[test]
    fn a_file_this_build_cannot_open_as_a_scene_is_refused_and_writes_nothing() {
        let root = testkit::scratch_dir("catalogue-model-refused");
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::write(
            root.join("directory.json"),
            serde_json::json!({ "version": 1, "packages": ["starter"] }).to_string(),
        )
        .expect("the listing");
        std::fs::write(
            package.join("manifest.json"),
            serde_json::to_string(&catalog::ManifestWire::new(1, "Starter")).expect("a manifest"),
        )
        .expect("the manifest");
        std::fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": catalog::REGISTRY_VERSION,
                "properties": [{ "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000 }],
                "kinds": [{ "code": 1, "slug": "sheet-material", "label": "Sheet material", "accepts": [1], "required": [1] }]
            })
            .to_string(),
        )
        .expect("the registry");
        std::fs::write(
            package.join("items").join("sheet-material-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "sheet-material", "name": "Oak shelf", "slug": "oak-shelf",
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string(),
        )
        .expect("the record");
        let outside = testkit::scratch_dir("catalogue-model-broken");
        let bad = outside.join("drawer.z3l");
        std::fs::write(&bad, b"this is not a scene").expect("the broken file");
        let before = catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version;
        let ctx = egui::Context::default();
        ui::set_language(&ctx, ui::Lang::En);
        let mut window = CatalogueWindow::new(root.clone(), &ctx);
        window.editor.select(model::ItemId::new(1, 1).expect("an id"));
        let refusal = window.attach_chosen(&bad, ui::Lang::En).expect_err("not a scene");
        assert!(!refusal.is_empty(), "the sentence names why: {refusal}");
        assert_eq!(window.editor.status(), Some(refusal.as_str()));
        assert_eq!(
            catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version,
            before,
            "nothing was written"
        );
        assert!(!package.join("parts").exists(), "no part file was copied");
    }

    #[test]
    fn the_cards_model_request_reaches_the_shell_which_owns_the_dialog() {
        let root = testkit::scratch_dir("catalogue-model-request");
        let ctx = egui::Context::default();
        ui::set_language(&ctx, ui::Lang::En);
        let mut window = CatalogueWindow::new(root, &ctx);
        window.editor.request_model();
        assert!(window.editor.take_model_request());
        window.ask_for_model(&ctx);
        assert_eq!(window.picker.produced(), 1, "the shell asked the system file manager");
    }

    /// A one-kind package the window can edit.
    fn editable_package(name: &str) -> std::path::PathBuf {
        let root = testkit::scratch_dir(name);
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::write(
            root.join("directory.json"),
            serde_json::json!({ "version": 1, "packages": ["starter"] }).to_string(),
        )
        .expect("the listing");
        std::fs::write(
            package.join("manifest.json"),
            serde_json::to_string(&catalog::ManifestWire::new(1, "Starter")).expect("a manifest"),
        )
        .expect("the manifest");
        std::fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": catalog::REGISTRY_VERSION,
                "kinds": [{ "code": 1, "slug": "sheet-material", "label": "Sheet material", "accepts": [1, 2], "required": [1] }],
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000 },
                    { "code": 2, "slug": "decor", "label": "Decor", "type": "text", "max_chars": 48 }
                ]
            })
            .to_string(),
        )
        .expect("the registry");
        root
    }

    fn painted(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
        fn walk(shape: &egui::epaint::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::epaint::Shape::Text(text) => {
                    out.push((text.galley.text().to_owned(), egui::Rect::from_min_size(text.pos, text.galley.size())));
                }
                egui::epaint::Shape::Vec(shapes) => {
                    for shape in shapes {
                        walk(shape, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for shape in shapes {
            walk(&shape.shape, &mut out);
        }
        out
    }

    fn window_frame(
        ctx: &egui::Context,
        window: &mut CatalogueWindow,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1500.0, 1000.0))),
            events,
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| window.editor.show(ui));
        let drawn = painted(&output.shapes);
        output.drop_without_applying_deltas();
        drawn
    }

    fn window_click(ctx: &egui::Context, window: &mut CatalogueWindow, drawn: &[(String, egui::Rect)], word: &str) {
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
            let _ = window_frame(ctx, window, events);
        }
    }

    #[test]
    fn ctrl_s_saves_the_rule_the_registries_tab_has_open() {
        let root = editable_package("catalogue-app-shortcut");
        let ctx = egui::Context::default();
        ui::set_language(&ctx, ui::Lang::En);
        let mut window = CatalogueWindow::new(root, &ctx);
        let drawn = window_frame(&ctx, &mut window, Vec::new());
        window_click(&ctx, &mut window, &drawn, "Registries");
        window.editor.new_rule(ui::Lang::En);
        assert!(window.editor.open_rule().is_some(), "new_rule opened a draft");
        let input = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(egui::Modifiers::COMMAND),
                egui::Event::Key {
                    key: egui::Key::S,
                    physical_key: Some(egui::Key::S),
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::COMMAND,
                },
            ],
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| window.shortcut(ui.ctx()));
        output.drop_without_applying_deltas();
        assert!(
            window.editor.catalogue().is_some_and(|catalogue| catalogue.rule("shop-pattern").is_some()),
            "Ctrl+S ran the shared save_active path: {:?}",
            window.editor.status()
        );
    }

    #[test]
    fn a_close_request_waits_for_discard_when_the_draft_is_dirty() {
        let root = editable_package("catalogue-app-close");
        let ctx = egui::Context::default();
        ui::set_language(&ctx, ui::Lang::En);
        let mut window = CatalogueWindow::new(root, &ctx);
        window.editor.new_item(ui::Lang::En);
        let drawn = window_frame(&ctx, &mut window, Vec::new());
        let name = drawn
            .iter()
            .find(|(text, _)| text.starts_with("Name"))
            .map(|(_, rect)| *rect)
            .expect("the card paints the Name label");
        let field = egui::pos2(name.right() + 80.0, name.center().y);
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(field),
                egui::Event::PointerButton {
                    pos: field,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = window_frame(&ctx, &mut window, events);
        }
        let _ = window_frame(&ctx, &mut window, vec![egui::Event::Text("Draft".to_owned())]);
        assert!(window.editor.is_dirty(), "typing into the open record makes a dirty draft");

        let mut viewports = egui::ViewportIdMap::default();
        viewports.insert(
            egui::ViewportId::ROOT,
            egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() },
        );
        let output = ctx.run_ui(egui::RawInput { viewports, ..Default::default() }, |ui| {
            window.handle_close(ui.ctx());
        });
        assert!(
            output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| viewport.commands.contains(&egui::ViewportCommand::CancelClose)),
            "the OS close was cancelled to show the guard"
        );
        let drawn = window_frame(&ctx, &mut window, Vec::new());
        assert!(drawn.iter().any(|(text, _)| text == "Discard changes"), "the guard is painted");
        window_click(&ctx, &mut window, &drawn, "Discard changes");
        assert!(!window.editor.is_dirty());
        let output = ctx.run_ui(egui::RawInput::default(), |ui| window.handle_close(ui.ctx()));
        assert!(
            output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .is_some_and(|viewport| viewport.commands.contains(&egui::ViewportCommand::Close)),
            "Discard releases the close the OS asked for"
        );
        assert!(window.closing);
    }

    /// A package with one expandable record and a valid scene outside it for drop tests.
    fn droppable_scene(root: &std::path::Path, name: &str) -> std::path::PathBuf {
        let outside = testkit::scratch_dir(name);
        let scene = outside.join("drawer.z3l");
        let empty = model::Project::new(model::Container::new(
            model::Id::new(1).expect("a document id"),
            "Part",
            model::Placement::IDENTITY,
            Vec::new(),
        ))
        .expect("a document");
        project::SceneFile::new(empty).write(&scene).expect("the scene writes");
        let _ = root;
        scene
    }

    fn openeable_model_package(name: &str) -> std::path::PathBuf {
        let root = testkit::scratch_dir(name);
        let package = root.join("packages").join("starter");
        std::fs::create_dir_all(package.join("items")).expect("the package folder");
        std::fs::write(
            root.join("directory.json"),
            serde_json::json!({ "version": 1, "packages": ["starter"] }).to_string(),
        )
        .expect("the listing");
        std::fs::write(
            package.join("manifest.json"),
            serde_json::to_string(&catalog::ManifestWire::new(1, "Starter")).expect("a manifest"),
        )
        .expect("the manifest");
        std::fs::write(
            package.join("registry.json"),
            serde_json::json!({
                "version": catalog::REGISTRY_VERSION,
                "properties": [
                    { "code": 1, "slug": "thickness", "label": "Thickness", "type": "length", "min_um": 1000, "max_um": 40000 }
                ],
                "kinds": [{
                    "code": 1, "slug": "component", "label": "Component",
                    "accepts": [1], "required": [1], "traits": ["expandable"]
                }]
            })
            .to_string(),
        )
        .expect("the registry");
        std::fs::write(
            package.join("items").join("component-1.json"),
            serde_json::json!({
                "id": "1-1", "kind": "component", "name": "Drawer part", "slug": "drawer-part",
                "props": { "thickness": { "type": "length", "value": 18000 } }
            })
            .to_string(),
        )
        .expect("the record");
        root
    }

    #[test]
    fn a_dropped_z3l_part_attaches_and_refusals_write_nothing() {
        let root = openeable_model_package("catalogue-drop-part");
        let scene = droppable_scene(&root, "catalogue-drop-source");
        let ctx = egui::Context::default();
        ui::set_language(&ctx, ui::Lang::En);
        let mut window = CatalogueWindow::new(root.clone(), &ctx);
        let id = model::ItemId::new(1, 1).expect("an id");
        window.editor.select(id);
        let before = catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version;

        // Wrong extension and multiple files refuse readably without writing.
        let wrong = scene.with_extension("txt");
        std::fs::write(&wrong, b"not a scene").expect("the wrong file");
        attach_dropped_models(&mut window.editor, std::slice::from_ref(&wrong), None, ui::Lang::En);
        assert_eq!(window.editor.status(), Some(ui::Message::CatalogueDropWrongType.text(ui::Lang::En)));
        attach_dropped_models(&mut window.editor, &[scene.clone(), scene.clone()], None, ui::Lang::En);
        assert_eq!(window.editor.status(), Some(ui::Message::CatalogueDropOneFile.text(ui::Lang::En)));

        // A dirty draft refuses instead of writing its unsaved fields with the part.
        let drawn = window_frame(&ctx, &mut window, Vec::new());
        let name = drawn
            .iter()
            .find(|(text, _)| text.starts_with("Name"))
            .map(|(_, rect)| *rect)
            .expect("the card paints the Name label");
        let field = egui::pos2(name.right() + 80.0, name.center().y);
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(field),
                egui::Event::PointerButton {
                    pos: field,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::default(),
                },
            ];
            let _ = window_frame(&ctx, &mut window, events);
        }
        let _ = window_frame(&ctx, &mut window, vec![egui::Event::Text("Unsaved".to_owned())]);
        assert!(window.editor.is_dirty(), "typing into the open record makes a dirty draft");
        attach_dropped_models(&mut window.editor, std::slice::from_ref(&scene), None, ui::Lang::En);
        assert_eq!(window.editor.status(), Some(ui::Message::CatalogueModelSaveFirst.text(ui::Lang::En)));
        assert_eq!(
            catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version,
            before,
            "no refused drop wrote anything"
        );
        assert!(
            window
                .editor
                .catalogue()
                .and_then(|catalogue| catalogue.item(id))
                .and_then(catalog::NomenclatureItem::part)
                .is_none(),
            "a dirty draft attaches nothing"
        );

        // Discarding the rename lets the one dropped file attach through the same write.
        window.editor = ui::CatalogueEditor::open(&root);
        window.editor.select(id);
        attach_dropped_models(&mut window.editor, std::slice::from_ref(&scene), None, ui::Lang::En);
        assert_eq!(window.editor.status(), Some(ui::Message::CatalogueModelAttached.text(ui::Lang::En)));
        assert!(
            window
                .editor
                .catalogue()
                .and_then(|catalogue| catalogue.item(id))
                .and_then(catalog::NomenclatureItem::part)
                .is_some(),
            "the part is linked"
        );
        assert_eq!(catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version, before + 1);

        // A .z3l that is not a part is refused with a readable sentence and writes nothing.
        let bad = testkit::scratch_dir("catalogue-drop-bad").join("broken.z3l");
        std::fs::write(&bad, b"not a scene").expect("the broken file");
        let after = catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version;
        attach_dropped_models(&mut window.editor, &[bad], None, ui::Lang::En);
        assert!(
            window.editor.status().is_some_and(|status| status.starts_with("The dropped file is not a part")),
            "status names the refusal: {:?}",
            window.editor.status()
        );
        assert_eq!(catalog::FolderSource::at(&root).manifest("starter").expect("manifest").package_version, after);
    }
}
