//! Where the workspace remembers itself: the platform config directory and an atomic write.
//!
//! Settings are workspace state, not scene data, so they live in one JSON file under the operating
//! system's config directory instead of inside the `.z3l`. The writer follows the same shape as
//! `project`: a temporary sibling is flushed, synced and renamed over the target, so a
//! crash during a save cannot leave a half-written file and the next run still reads the previous
//! one.
//!
//! A missing, unreadable or unknown-version file is not a failure the user has to solve: [`load`]
//! returns the defaults together with a one-line reason the shell shows in the status bar.
//!
//! The workshop's own numbers are the second file of the folder, `standards.json`
//! ([`StandardsStore`], O2): it sits beside `settings.json` for the same reason — a shop moves its
//! workspace by copying one folder — and is read through the same writer. It is its own file rather
//! than a section of the settings because the two have their own lives: the numbers a workshop
//! builds by do not change when the interface does, so they carry their own schema version.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use text::{Lang, Message};
use ui::settings::Settings;

use crate::APP_ID;

/// The name of the settings file inside the application's config directory.
const FILE_NAME: &str = "settings.json";

/// The name of the workshop standards file, beside the settings file (O2).
const STANDARDS_FILE: &str = "standards.json";

/// The folder beside the settings file that holds the interior asset library (N45).
pub(crate) const INTERIOR_DIR: &str = "interior";
/// The folder beside the settings file that holds the workshop's prototype records (Q3).
pub(crate) const PROTOTYPES_DIR: &str = catalog::PROTOTYPES_DIR;
/// The folder beside the settings file that holds the workshop's skill cards (J12).
pub(crate) const SKILL_CARDS_DIR: &str = catalog::SKILL_CARDS_DIR;

/// A settings location, resolved once when the application starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SettingsStore {
    path: Option<PathBuf>,
}

/// Why the workspace is running on its defaults, as a message that waits for a language.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notice {
    /// The platform named no config directory.
    NoLocation,
    /// The file does not exist yet; the first run is not an error.
    NoFile,
    /// The file exists but could not be read; the reason is the detail.
    ReadFailed(String),
    /// The file was read but this build cannot use it.
    Unusable(String),
    /// The file was read, but one value in it is not one this build knows.
    UnknownPalette(String),
    /// The workshop standards could not be read; the reason is the detail.
    StandardsReadFailed(String),
    /// The workshop standards are not ones this build reads: another version, an unknown key or a
    /// number outside its range. The detail is the model's own sentence.
    StandardsUnusable(String),
    /// The edited workshop standards did not pass the model's validation, so nothing was written.
    StandardsInvalid(String),
    /// The workshop standards could not be written; the file keeps its previous numbers.
    StandardsSaveFailed(String),
}

impl Notice {
    /// The sentence in `lang`.
    pub(crate) fn text(&self, lang: Lang) -> String {
        match self {
            Self::NoLocation => Message::NoticeNoSettingsLocation.text(lang).to_owned(),
            Self::NoFile => Message::NoticeNoSavedSettings.text(lang).to_owned(),
            Self::ReadFailed(detail) => Message::NoticeReadFailed.with(lang, [detail]),
            Self::Unusable(detail) => Message::NoticeUnusable.with(lang, [detail]),
            Self::UnknownPalette(name) => {
                Message::NoticeUnknownPalette.with(lang, [name, Message::PaletteGraphiteCopper.text(lang)])
            }
            Self::StandardsReadFailed(detail) => Message::NoticeStandardsReadFailed.with(lang, [detail]),
            Self::StandardsUnusable(detail) => Message::NoticeStandardsUnusable.with(lang, [detail]),
            Self::StandardsInvalid(detail) => Message::NoticeStandardsInvalid.with(lang, [detail]),
            Self::StandardsSaveFailed(detail) => Message::NoticeStandardsSaveFailed.with(lang, [detail]),
        }
    }

    /// Whether this notice is about `standards.json`, so the Workshop page and the status bar keep
    /// showing it and a settings save does not clear it.
    pub(crate) fn is_standards(&self) -> bool {
        matches!(
            self,
            Self::StandardsReadFailed(_)
                | Self::StandardsUnusable(_)
                | Self::StandardsInvalid(_)
                | Self::StandardsSaveFailed(_)
        )
    }

    /// The sentence in `lang` when the notice names the workshop standards.
    pub(crate) fn standards_text(&self, lang: Lang) -> Option<String> {
        self.is_standards().then(|| self.text(lang))
    }
}

/// The settings read from disk and the reason the defaults were used, if they were.
#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) settings: Settings,
    pub(crate) notice: Option<Notice>,
}

impl SettingsStore {
    /// The store under the operating system's config directory.
    ///
    /// The path is `None` only when the environment names no home directory at all; the application
    /// then works with in-memory defaults for this run.
    pub(crate) fn for_workspace() -> Self {
        Self { path: config_dir().map(|directory| directory.join(FILE_NAME)) }
    }

    /// A store at an explicit path, for tests and for a future command-line override.
    #[cfg(test)]
    pub(crate) fn at(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    /// The file this store reads and writes.
    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The folder the workspace lives in: the settings file, the nomenclature directory and the
    /// control channel's token file all sit in it, so a workshop moves them by copying one folder.
    pub(crate) fn folder(&self) -> Option<&Path> {
        self.path().and_then(Path::parent)
    }

    /// The workshop's render material library: `library.json` and the folder of decor pictures
    /// beside the settings file, so a shop carries its workspace by copying one folder (Y8).
    pub(crate) fn materials(&self) -> Option<materials::Store> {
        self.folder().map(materials::Store::at)
    }

    /// The folder the workshop's nomenclature directory lives in, beside the settings file.
    ///
    /// Settings and the directory sit beside each other in the application's config folder, so a
    /// workshop moves both by copying one folder — and a test that hands the shell a scratch settings
    /// file hands it a scratch directory too, instead of reaching into the developer's own.
    pub(crate) fn catalogue_root(&self) -> Option<PathBuf> {
        self.path().and_then(Path::parent).map(|folder| folder.join(crate::catalogue_watch::CATALOGUE_DIR))
    }

    /// The folder the workspace's interior asset library lives in, beside the catalogue (N45).
    pub(crate) fn interior_root(&self) -> Option<PathBuf> {
        self.folder().map(|folder| folder.join(INTERIOR_DIR))
    }

    /// The workspace's interior asset library store.
    pub(crate) fn interior(&self) -> Option<catalog::InteriorStore> {
        self.interior_root().map(catalog::InteriorStore::at)
    }
    /// The folder the workshop's prototype library lives in, beside the settings file (Q3).
    pub(crate) fn prototypes_root(&self) -> Option<PathBuf> {
        self.folder().map(|folder| folder.join(PROTOTYPES_DIR))
    }

    /// The workshop's prototype library store: built-ins plus `prototypes/<id>.json`.
    pub(crate) fn prototypes(&self) -> Option<catalog::PrototypeStore> {
        self.prototypes_root().map(catalog::PrototypeStore::at)
    }

    /// The folder the workshop's skill card library lives in, beside the settings file (J12).
    pub(crate) fn skill_cards_root(&self) -> Option<PathBuf> {
        self.folder().map(|folder| folder.join(SKILL_CARDS_DIR))
    }

    /// The workshop's skill card store: `skill-cards/<id>.json`.
    pub(crate) fn skill_cards(&self) -> Option<catalog::SkillCardStore> {
        self.skill_cards_root().map(catalog::SkillCardStore::at)
    }

    /// The reader that opens the part documents the directory's records and the workspace's
    /// interior assets carry (O13, N45).
    ///
    /// `engine` resolves an instance through a port and never opens a file; this hands it the folders
    /// the files live in, and a workspace with no folder behind it keeps answering that every part
    /// document is missing.
    pub(crate) fn parts(&self) -> Option<Arc<dyn engine::PartSource>> {
        let root = self.catalogue_root()?;
        let mut source = crate::part_source::PackageParts::at(root);
        if let Some(interior) = self.interior_root() {
            source = source.with_interior(interior);
        }
        let source: Arc<dyn engine::PartSource> = Arc::new(source);
        Some(source)
    }

    /// Reads the settings, or returns defaults with the reason they were used.
    ///
    /// A first run has no file yet; that is the ordinary case, not an error, and the notice simply
    /// says the defaults are in use.
    pub(crate) fn load(&self) -> Loaded {
        let Some(path) = self.path() else {
            return Loaded { settings: Settings::default(), notice: Some(Notice::NoLocation) };
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Loaded { settings: Settings::default(), notice: Some(Notice::NoFile) };
            }
            Err(error) => {
                return Loaded { settings: Settings::default(), notice: Some(Notice::ReadFailed(reason(&error))) };
            }
        };
        match Settings::read_json(&text) {
            Ok((settings, repairs)) => Loaded { settings, notice: repairs.into_iter().next().map(notice) },
            Err(error) => Loaded { settings: Settings::default(), notice: Some(Notice::Unusable(error.to_string())) },
        }
    }

    /// Writes the settings atomically, creating the config directory if it is missing.
    pub(crate) fn save(&self, settings: &Settings) -> Result<(), String> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        let text = settings.to_json().map_err(|error| error.to_string())?;
        write_atomically(path, text.as_bytes())
            .map_err(|error| format!("Could not save the workspace settings: {error}"))
    }
}

/// The sentence for a value the loader had to replace.
fn notice(repair: ui::settings::Repair) -> Notice {
    match repair {
        ui::settings::Repair::UnknownPalette(name) => Notice::UnknownPalette(name),
    }
}

/// A standards location: `standards.json` beside the settings file (O2).
///
/// The path is taken from the settings store rather than from [`config_dir`] again, so a test that
/// hands the shell a scratch settings file hands it a scratch standards file too, and the two can
/// never point at different folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StandardsStore {
    path: Option<PathBuf>,
}

/// The standards read from disk and the reason the record's numbers were used, if they were.
///
/// A workshop that never stated its numbers has no file, and that is the ordinary state until the
/// card that edits them lands (J12): the record's numbers are the expected answer, so a missing
/// file says nothing in the status bar. A file that is there and cannot be used is a sentence.
#[derive(Debug)]
pub(crate) struct StandardsLoaded {
    pub(crate) standards: model::Standards,
    pub(crate) notice: Option<Notice>,
}

impl StandardsStore {
    /// The store beside `settings`: `standards.json` in the same folder.
    ///
    /// A workspace with no config directory at all answers `None` here, and the settings store has
    /// already said so in the status bar in that case, so this loader stays quiet instead of
    /// repeating it.
    pub(crate) fn beside(settings: &SettingsStore) -> Self {
        Self { path: settings.folder().map(|folder| folder.join(STANDARDS_FILE)) }
    }

    /// A store at an explicit path, for tests.
    #[cfg(test)]
    pub(crate) fn at(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    /// The file this store reads and writes.
    pub(crate) fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Reads the standards, or returns the record's numbers with the reason they were used.
    ///
    /// A first run has no file yet; that is the ordinary case, not an error. A file from another
    /// version, a key this build does not read and a number outside its range each answer one
    /// sentence naming what is wrong, and the shop keeps measuring by the record's numbers rather
    /// than by a value it never chose.
    pub(crate) fn load(&self) -> StandardsLoaded {
        let Some(path) = self.path() else {
            return StandardsLoaded { standards: model::Standards::default(), notice: None };
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return StandardsLoaded { standards: model::Standards::default(), notice: None };
            }
            Err(error) => {
                let detail = reason(&error);
                return StandardsLoaded {
                    standards: model::Standards::default(),
                    notice: Some(Notice::StandardsReadFailed(detail)),
                };
            }
        };
        match model::Standards::read_json(&text) {
            Ok(standards) => StandardsLoaded { standards, notice: None },
            Err(error) => StandardsLoaded {
                standards: model::Standards::default(),
                notice: Some(Notice::StandardsUnusable(error.to_string())),
            },
        }
    }

    /// Writes the record's numbers when the file is not there yet, so a workshop can edit them.
    ///
    /// An existing file is never touched, not even one this build refused: the status bar already
    /// says what is wrong with it, and overwriting it would throw away the numbers the shop typed.
    pub(crate) fn ensure_file(&self) -> Result<(), String> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        if path.exists() {
            return Ok(());
        }
        self.save(&model::Standards::default())
    }

    /// Writes the standards atomically, creating the config directory if it is missing.
    ///
    /// The Workshop page in Settings writes here (J60); the returned detail is the short reason the
    /// shell wraps in a localized [`Notice::StandardsSaveFailed`].
    pub(crate) fn save(&self, standards: &model::Standards) -> Result<(), String> {
        let Some(path) = self.path() else {
            return Ok(());
        };
        let text = standards.to_json().map_err(|error| error.to_string())?;
        write_atomically(path, text.as_bytes()).map_err(|error| reason(&error))
    }
}

/// The application's config directory, following each platform's convention.
///
/// Every branch names the directory [`APP_ID`], so a rename moves one constant and nothing here
/// (ADR 0135). The shell reads the workspace settings and the nomenclature directory from it, so
/// both sit beside each other and a workshop copies one folder.
pub(crate) fn config_dir() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        return std::env::var_os("APPDATA").map(PathBuf::from).map(|appdata| appdata.join(APP_ID));
    }
    if cfg!(target_os = "macos") {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Library").join("Application Support").join(APP_ID));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|directory| directory.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from).map(|home| home.join(".config")))
        .map(|directory| directory.join(APP_ID))
}

/// Writes `bytes` to a temporary sibling, flushes it and renames it over `target`.
pub(crate) fn write_atomically(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(directory) = target.parent() {
        fs::create_dir_all(directory)?;
    }
    let temp = temp_path(target)?;
    let result = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// The sibling path a save writes before renaming: `<name>.tmp`.
fn temp_path(target: &Path) -> io::Result<PathBuf> {
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the settings path has no file name"))?;
    let mut temp = name.to_os_string();
    temp.push(".tmp");
    Ok(target.with_file_name(temp))
}

/// A short reason for the status bar that does not depend on the platform's error wording alone.
fn reason(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::PermissionDenied => "permission denied".to_owned(),
        io::ErrorKind::InvalidData => "the file is not text".to_owned(),
        _ => error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::path::PathBuf;

    use testkit::scratch_dir;
    use ui::settings::{SETTINGS_VERSION, ThemeChoice};
    use units::Length;

    use super::*;

    /// The 3D reading, which is not the default: a file from before the mode existed must open in the
    /// default, so the round trip is only proved by a value the default is not (U119).
    fn model_mode() -> model::SnapMode {
        model::SnapMode::Space
    }

    /// A scratch directory this test owns.
    fn scratch(name: &str) -> PathBuf {
        scratch_dir(&format!("settings-{name}"))
    }

    fn custom() -> Settings {
        let mut settings = Settings::default();
        settings.appearance.theme = ThemeChoice::Light;
        settings.appearance.accent = Some([0x11, 0x99, 0x44]);
        settings.appearance.ui_scale = 125;
        settings.viewport.grid_step_mm = 25;
        settings.snaps.planes = false;
        settings.snaps.frames = true;
        settings.snaps.tolerance_mm = 12;
        settings.snaps.floor = false;
        settings.snaps.mode = model_mode();
        settings.appearance.panel_opacity = 70;
        settings.recent.push(PathBuf::from("/tmp/cabinet.z3l"));
        settings
    }

    #[test]
    fn a_missing_file_yields_defaults_with_a_reason() {
        let store = SettingsStore::at(scratch("missing").join(FILE_NAME));
        let loaded = store.load();
        assert_eq!(loaded.settings, Settings::default());
        assert!(
            loaded.notice.as_ref().map(|notice| notice.text(Lang::En)).unwrap_or_default().contains("defaults"),
            "a first run explains that the defaults are in use: {loaded:?}"
        );
    }

    #[test]
    fn a_saved_file_round_trips_through_the_store() {
        let directory = scratch("round-trip");
        let store = SettingsStore::at(directory.join(FILE_NAME));
        let settings = custom();
        store.save(&settings).expect("save");

        let loaded = store.load();
        assert_eq!(loaded.settings, settings);
        assert_eq!(loaded.notice, None);
        assert_eq!(
            (
                loaded.settings.snaps.planes,
                loaded.settings.snaps.frames,
                loaded.settings.snaps.tolerance_mm,
                loaded.settings.snaps.floor,
            ),
            (false, true, 12, false),
            "the snapping section and its floor survive the file"
        );
        assert_eq!(loaded.settings.snaps.mode, model_mode(), "and the reading of a candidate above the plane does");
        assert!(!directory.join(format!("{FILE_NAME}.tmp")).exists(), "the temporary file is renamed away");
    }

    #[test]
    fn a_truncated_file_yields_defaults_with_the_reason() {
        let directory = scratch("truncated");
        let path = directory.join(FILE_NAME);
        fs::write(&path, "{\"version\": 1, \"appearance\": {").expect("write");
        let loaded = SettingsStore::at(path).load();
        assert_eq!(loaded.settings, Settings::default());
        assert!(
            loaded.notice.as_ref().map(|notice| notice.text(Lang::En)).unwrap_or_default().contains("using defaults"),
            "{loaded:?}"
        );
    }

    #[test]
    fn a_file_from_another_version_yields_defaults_with_the_reason() {
        let directory = scratch("version");
        let path = directory.join(FILE_NAME);
        let mut settings = custom();
        settings.version = SETTINGS_VERSION + 1;
        fs::write(&path, settings.to_json().expect("serialise")).expect("write");
        let loaded = SettingsStore::at(path).load();
        assert_eq!(loaded.settings, Settings::default());
        assert!(
            loaded.notice.as_ref().map(|notice| notice.text(Lang::En)).unwrap_or_default().contains("version"),
            "the reason names the version mismatch: {loaded:?}"
        );
    }

    #[test]
    fn an_unknown_palette_loads_the_default_look_with_one_notice() {
        let directory = scratch("palette");
        let path = directory.join(FILE_NAME);
        fs::write(&path, r#"{"version":1,"appearance":{"palette":"p3_graphite","ui_scale":125}}"#).expect("write");
        let loaded = SettingsStore::at(path).load();
        assert_eq!(loaded.settings.appearance.palette, ui::theme::ThemePreset::GraphiteCopper);
        assert_eq!(loaded.settings.appearance.ui_scale, 125, "the rest of the file is kept");
        let notice = loaded.notice.expect("one notice, not a silent replacement");
        assert_eq!(notice, Notice::UnknownPalette("p3_graphite".to_owned()));
        let text = notice.text(Lang::En);
        assert!(text.contains("p3_graphite"), "the notice names the value it replaced: {text}");
    }

    #[test]
    fn an_out_of_range_value_is_clamped_by_the_loader() {
        let directory = scratch("clamped");
        let path = directory.join(FILE_NAME);
        fs::write(&path, r#"{"version":1,"appearance":{"ui_scale":900}}"#).expect("write");
        let loaded = SettingsStore::at(path).load();
        assert_eq!(loaded.settings.appearance.ui_scale, ui::ui_scale::MAX_PERCENT);
        assert_eq!(loaded.notice, None);
    }

    #[test]
    fn the_settings_directory_is_named_by_the_app_id() {
        let Some(directory) = config_dir() else {
            return;
        };
        assert_eq!(
            directory.file_name().and_then(|name| name.to_str()),
            Some(APP_ID),
            "every platform branch names the same directory: {directory:?}"
        );
    }

    #[test]
    fn a_failed_save_leaves_no_temporary_file() {
        let directory = scratch("failed");
        // A directory where the file should be makes the rename fail after the temporary is written.
        let path = directory.join(FILE_NAME);
        fs::create_dir_all(&path).expect("directory in place of the file");
        let store = SettingsStore::at(path);
        assert!(store.save(&Settings::default()).is_err());
        assert!(!directory.join(format!("{FILE_NAME}.tmp")).exists());
    }

    /// A standards store in a scratch directory this test owns.
    fn standards(name: &str) -> StandardsStore {
        StandardsStore::at(scratch(name).join(STANDARDS_FILE))
    }

    fn standards_path(store: &StandardsStore) -> PathBuf {
        store.path().expect("a scratch path").to_path_buf()
    }

    #[test]
    fn the_standards_file_sits_beside_the_settings_file() {
        let directory = scratch("beside");
        let settings = SettingsStore::at(directory.join(FILE_NAME));
        let store = StandardsStore::beside(&settings);
        assert_eq!(
            store.path(),
            Some(directory.join(STANDARDS_FILE).as_path()),
            "one folder holds the settings, the standards, the library and the directory"
        );
    }

    #[test]
    fn a_standards_file_is_read_number_by_number() {
        let store = standards("standards-read");
        let text = format!(
            r#"{{"version": {}, "profile": {{"door_gap": 3000, "sheet": {{"length": 2750000, "width": 1830000}}}}}}"#,
            model::STANDARDS_VERSION
        );
        fs::write(standards_path(&store), text).expect("write");
        let loaded = store.load();
        assert_eq!(loaded.notice, None, "the file is one this build reads");
        assert_eq!(loaded.standards.profile.door_gap, Length::from_micrometres(3_000));
        assert_eq!(loaded.standards.profile.sheet.length, Length::from_micrometres(2_750_000));
        assert_eq!(
            loaded.standards.profile.rail_drop,
            model::WorkshopProfile::default().rail_drop,
            "a number the file leaves out keeps the record's"
        );
    }

    #[test]
    fn a_missing_standards_file_is_the_record_numbers_and_nothing_to_say() {
        let loaded = standards("standards-missing").load();
        assert_eq!(loaded.standards, model::Standards::default());
        assert_eq!(loaded.notice, None, "a shop that never stated its numbers is not a failure");
    }

    #[test]
    fn a_stale_standards_file_is_a_notice_and_the_record_numbers_stay() {
        let store = standards("standards-stale");
        let text = model::Standards::default().to_json().expect("serialise");
        let stale = text.replace(
            &format!("\"version\": {}", model::STANDARDS_VERSION),
            &format!("\"version\": {}", model::STANDARDS_VERSION + 1),
        );
        fs::write(standards_path(&store), stale).expect("write");
        let loaded = store.load();
        assert_eq!(loaded.standards, model::Standards::default(), "the shop measures by the record's numbers");
        let notice = loaded.notice.expect("a stale file is a notice, not a silent start");
        let Notice::StandardsUnusable(detail) = &notice else { panic!("a stale file is unusable: {notice:?}") };
        assert!(detail.contains("version"), "the detail is the model's sentence: {detail}");
        assert!(notice.text(Lang::En).contains("version"), "{notice:?}");
    }

    #[test]
    fn a_standards_number_out_of_range_is_a_notice_naming_the_field() {
        let store = standards("standards-range");
        let text = format!(r#"{{"version": {}, "profile": {{"shelf_gap": 200000}}}}"#, model::STANDARDS_VERSION);
        fs::write(standards_path(&store), text).expect("write");
        let loaded = store.load();
        assert_eq!(loaded.standards, model::Standards::default(), "an out-of-range number is not clamped into use");
        let notice = loaded.notice.expect("the refusal is a sentence");
        let text = notice.text(Lang::En);
        assert!(text.contains("shelf_gap"), "the sentence names the field a workshop must fix: {text}");
        assert!(text.contains("100 mm"), "and the range it must fall in: {text}");
    }

    #[test]
    fn a_standards_file_carries_the_factories_blanks() {
        // O38: a blank is a workshop's preset, so it lives in the file the shop edits and reaches the
        // session with the rest of its numbers — never through a scene.
        let store = standards("standards-blanks");
        let text = format!(
            r#"{{"version": {}, "profile": {{"blanks": [
                {{"label": "Наколка", "tool": "1-202", "tool_diameter": 7000,
                  "near": {{"diameter": 7000, "depth": "through"}}}},
                {{"label": "Конфирмат 7x50", "tool": "2-15", "tool_diameter": 7000,
                  "near": {{"diameter": 7000, "depth": {{"blind": 1000}}}},
                  "far": {{"diameter": 5000, "depth": {{"blind": 50000}}}}}}
            ]}}}}"#,
            model::STANDARDS_VERSION
        );
        fs::write(standards_path(&store), text).expect("write");
        let loaded = store.load();
        assert_eq!(loaded.notice, None, "the file is one this build reads");
        let blanks = loaded.standards.profile.blanks();
        assert_eq!(blanks.len(), 2, "the list keeps the file's order");
        assert_eq!(blanks[0].label().as_str(), "Наколка");
        assert_eq!(blanks[0].tool(), model::ItemId::new(1, 202).expect("a drill"));
        assert_eq!(blanks[1].label().as_str(), "Конфирмат 7x50");
        assert_eq!(loaded.standards.profile.blank(blanks[1].label()), Some(&blanks[1]));
    }

    #[test]
    fn a_blank_with_an_empty_label_is_a_notice_naming_the_field_and_the_record_numbers_stay() {
        let store = standards("standards-blank-label");
        let text = format!(
            r#"{{"version": {}, "profile": {{"door_gap": 3000, "blanks": [
                {{"label": "  ", "tool": "1-202", "tool_diameter": 7000,
                  "near": {{"diameter": 7000, "depth": "through"}}}}
            ]}}}}"#,
            model::STANDARDS_VERSION
        );
        fs::write(standards_path(&store), text).expect("write");
        let loaded = store.load();
        assert_eq!(loaded.standards, model::Standards::default(), "a blank this build refuses takes the file with it");
        let notice = loaded.notice.expect("the refusal is a sentence");
        let text = notice.text(Lang::En);
        assert!(text.contains("label"), "the sentence names the field a workshop must fix: {text}");
        assert!(text.contains("blank"), "and what it is in: {text}");
    }

    #[test]
    fn the_first_run_writes_the_file_a_workshop_then_edits() {
        let directory = scratch("standards-first-run");
        let store = StandardsStore::at(directory.join(STANDARDS_FILE));
        store.ensure_file().expect("the first run writes the file");
        let written = fs::read_to_string(directory.join(STANDARDS_FILE)).expect("the file is there");
        assert!(
            written.contains(&format!("\"version\": {}", model::STANDARDS_VERSION)),
            "the file a shop opens names its version: {written}"
        );
        assert_eq!(store.load().notice, None, "and the shell reads back what it wrote");
    }

    #[test]
    fn an_existing_standards_file_is_never_overwritten_even_when_it_is_refused() {
        let directory = scratch("standards-kept");
        let path = directory.join(STANDARDS_FILE);
        // A file this build cannot use is still the shop's numbers: the notice says what is wrong,
        // and a start that overwrote it would throw the typing away.
        let shop = r#"{"version": 1, "profile": {"shelf_gap": 200000}}"#;
        fs::write(&path, shop).expect("write");
        let store = StandardsStore::at(path.clone());
        store.ensure_file().expect("a later start writes nothing");
        assert_eq!(fs::read_to_string(&path).expect("the file reads"), shop);
    }

    #[test]
    fn saved_standards_round_trip_and_leave_no_temporary_file() {
        let directory = scratch("standards-save");
        let store = StandardsStore::at(directory.join(STANDARDS_FILE));
        let standards = model::Standards {
            profile: model::WorkshopProfile {
                shelf_gap: Length::from_millimetres(3).expect("a gap"),
                ..model::WorkshopProfile::default()
            },
            ..model::Standards::default()
        };
        store.save(&standards).expect("save");
        assert_eq!(store.load().standards, standards, "the file the card writes is the file the build reads");
        assert!(!directory.join(format!("{STANDARDS_FILE}.tmp")).exists(), "the temporary file is renamed away");
    }

    #[test]
    fn a_failed_standards_save_is_a_readable_notice_in_both_languages() {
        let directory = scratch("standards-save-failed");
        let path = directory.join(STANDARDS_FILE);
        fs::create_dir_all(&path).expect("a directory in place of the file makes the rename fail");
        let store = StandardsStore::at(path.clone());
        let error = store.save(&model::Standards::default()).expect_err("the save is refused");
        assert!(
            !error.contains("Could not save"),
            "the detail is the reason, not a duplicated English prefix: {error}"
        );
        assert!(!directory.join(format!("{STANDARDS_FILE}.tmp")).exists(), "a failed save leaves no temporary file");
        let notice = Notice::StandardsSaveFailed(error);
        assert!(notice.is_standards());
        assert!(notice.text(Lang::En).contains("standards"));
        assert!(notice.text(Lang::Ru).contains("стандарт"));
        assert!(notice.standards_text(Lang::Ru).is_some());
        assert!(Notice::ReadFailed(String::new()).standards_text(Lang::En).is_none());
    }
}
