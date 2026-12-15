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
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title(lang))
            .with_app_id(crate::APP_ID)
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([720.0, 480.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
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
    /// The system file manager, asked for one price list at a time (ADR 0182).
    picker: Picker,
    /// The query worker, or `None` when the platform refused a thread.
    queries: Option<Queries>,
}

impl CatalogueWindow {
    fn new(folder: PathBuf, ctx: &egui::Context) -> Self {
        let mut editor = CatalogueEditor::open(folder);
        editor.set_price_aging(today(), Some(PRICE_MAX_AGE_DAYS));
        let store = SettingsStore::for_workspace();
        editor.set_preferred_source(store.load().settings.catalogue.preferred_source);
        Self { editor, picker: Picker::new(), queries: Queries::start(ctx) }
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

impl eframe::App for CatalogueWindow {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.take_prices(ui.ctx());
        if self.editor.take_import_request() {
            self.ask_for_prices(ui.ctx());
        }
        if ui.input(|input| input.key_pressed(egui::Key::S) && input.modifiers.command) {
            let lang = ui::language(ui.ctx());
            // The refusal is the status line: the save writes its own sentence there, and the tab
            // says what it saves — the record or the rule table the Registries tab has open.
            let _ = self.editor.save_active(lang);
        }
        // The answer the worker finished, filed before the frame draws; then the frame, which asks
        // for the next one; then the question, which the worker takes (ADR 0257).
        if let Some(answered) = self.queries.as_ref().and_then(Queries::take) {
            self.editor.set_answer(answered.query, answered.answer);
        }
        self.editor.show(ui);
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
    fn the_folder_is_the_one_beside_the_settings_file() {
        let store = store_with("catalogue-root", &Settings::default());
        let root = default_root_of(&store);
        assert_eq!(root.file_name().and_then(|name| name.to_str()), Some(crate::catalogue_watch::CATALOGUE_DIR));
        assert_eq!(root.parent(), store.path().and_then(std::path::Path::parent));
    }
}
