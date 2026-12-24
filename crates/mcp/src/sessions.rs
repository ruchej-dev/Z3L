//! Local sidecar storage for assistant chat sessions (J47).
//!
//! Sessions are assistant data, not scene or workshop data: they live under the operating system's
//! data directory, one directory per session with an atomic `meta.json` and an append-only
//! `transcript.jsonl`. Nothing here ever writes a key, an authorization header or a secret; the
//! local owner-only sidecar keeps an attachment's data URL so restored wire history keeps its
//! `image_url` part (ADR 0413), and nothing here changes a document or an undo entry (ADR 0028,
//! ADR 0187, AGENTS §4.11, ADR 0402).
//!
//! Changes when: the sidecar schema, naming rule, retention policy or export format changes.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use thiserror::Error;

/// Current sidecar schema version.
pub const SESSION_VERSION: u32 = 1;
/// Export format tag written as the first JSONL line and named in the Markdown header.
pub const EXPORT_FORMAT: &str = "z3l-assistant-session";
/// Export format version.
pub const EXPORT_VERSION: u32 = 1;
/// The most UTF-8 bytes a tool argument or result record keeps.
pub const MAX_RESULT_BYTES: usize = 64 * 1024;

/// Where the session store lives when the caller does not hand one in: the OS data directory.
pub fn default_root() -> Option<PathBuf> {
    let app = "z3l";
    if cfg!(target_os = "windows") {
        return std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .map(|dir| dir.join(app).join("assistant").join("sessions"));
    }
    if cfg!(target_os = "macos") {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Library").join("Application Support").join(app).join("assistant").join("sessions"));
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from).map(|home| home.join(".local").join("share")))
        .map(|dir| dir.join(app).join("assistant").join("sessions"))
}

/// Milliseconds since the Unix epoch, saturating rather than failing on a pre-1970 clock.
pub fn now_millis() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)).unwrap_or(0)
}

/// UTC date `YYYY-MM-DD` from epoch milliseconds.
pub fn date_of(ms: u64) -> String {
    let days = i64::try_from(ms / 86_400_000).unwrap_or(0);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// UTC timestamp `YYYY-MM-DD HH:MM:SS UTC` from epoch milliseconds.
pub fn timestamp_of(ms: u64) -> String {
    let seconds = ms / 1000;
    let time = seconds % 86_400;
    format!("{} {:02}:{:02}:{:02} UTC", date_of(ms), time / 3600, (time % 3600) / 60, time % 60)
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m as u32, d as u32)
}

/// The store root and the read/write operations shared by the window, CLI and MCP tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionStore {
    root: Option<PathBuf>,
}

impl SessionStore {
    /// A store at an explicit directory (tests and callers that hand one in).
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: Some(root.into()) }
    }

    /// The store under the OS data directory.
    pub fn discover() -> Self {
        Self { root: default_root() }
    }

    /// The local sidecar directory, or `None` when the OS names no data directory.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    fn require_root(&self) -> Result<&Path, StoreError> {
        self.root.as_deref().ok_or(StoreError::NoRoot)
    }

    /// Creates the root with owner-only permissions where Unix carries them.
    fn ensure_root(&self) -> Result<&Path, StoreError> {
        let root = self.require_root()?;
        fs::create_dir_all(root).map_err(|error| StoreError::Io(format!("{}: {error}", root.display())))?;
        restrict_dir(root);
        Ok(root)
    }

    /// Lists every readable session, pinned first then newest activity first.
    pub fn list(&self) -> Result<Vec<SessionSummary>, StoreError> {
        let Some(root) = self.root.as_deref() else {
            return Ok(Vec::new());
        };
        if !root.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let entries = fs::read_dir(root).map_err(|error| StoreError::Io(format!("{}: {error}", root.display())))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            match self.read_meta(&path) {
                Ok(meta) => out.push(SessionSummary::from_meta(&meta, dir_size(&path))),
                Err(_) => continue,
            }
        }
        out.sort_by(|a, b| {
            b.pinned.cmp(&a.pinned).then(b.last_activity_at.cmp(&a.last_activity_at)).then(a.id.cmp(&b.id))
        });
        Ok(out)
    }

    /// Loads one session's metadata and records; a malformed middle line is an error, a truncated
    /// final line is reported as recovered and ignored.
    pub fn load(&self, id: &str) -> Result<LoadedSession, StoreError> {
        validate_id(id)?;
        let dir = self.dir(id)?;
        let meta = self.read_meta(&dir)?;
        let transcript = dir.join("transcript.jsonl");
        let mut records = Vec::new();
        let mut recovered_tail = false;
        if let Ok(text) = fs::read_to_string(&transcript) {
            let mut lines: Vec<&str> = text.split_inclusive('\n').collect();
            let total = lines.len();
            for (index, line) in lines.drain(..).enumerate() {
                let raw = line.strip_suffix('\n').unwrap_or(line).trim_end_matches('\r');
                if raw.trim().is_empty() {
                    continue;
                }
                match serde_json::from_str::<Record>(raw) {
                    Ok(record) => records.push(record),
                    Err(_) if index + 1 == total => recovered_tail = true,
                    Err(error) => {
                        return Err(StoreError::Corrupt(format!(
                            "session `{id}` has a damaged transcript at line {}: {error}",
                            index + 1
                        )));
                    }
                }
            }
            if !text.is_empty() && !text.ends_with('\n') {
                recovered_tail = true;
            }
        } else if transcript.exists() {
            return Err(StoreError::Io(format!("{} cannot be read", transcript.display())));
        }
        Ok(LoadedSession { meta, records, recovered_tail })
    }

    /// Searches session metadata and transcript text, case-insensitively; results are bounded.
    pub fn search(&self, query: &str, pinned_only: bool, limit: usize) -> Result<Vec<SessionSummary>, StoreError> {
        let needle = query.trim().to_lowercase();
        let mut out = Vec::new();
        for summary in self.list()? {
            if pinned_only && !summary.pinned {
                continue;
            }
            if out.len() >= limit {
                break;
            }
            let meta_match = needle.is_empty()
                || summary.display_name.to_lowercase().contains(&needle)
                || summary.project_name.as_deref().unwrap_or("").to_lowercase().contains(&needle)
                || summary.model.to_lowercase().contains(&needle);
            if meta_match {
                out.push(summary);
                continue;
            }
            let Ok(loaded) = self.load(&summary.id) else { continue };
            let text_match =
                loaded.records.iter().any(|record| record_text(&record.event).to_lowercase().contains(&needle));
            if text_match {
                out.push(summary);
            }
        }
        Ok(out)
    }

    /// Reads the last active id recorded on disk.
    pub fn last_active_id(&self) -> Option<String> {
        let root = self.root.as_deref()?;
        let text = fs::read_to_string(root.join("state.json")).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        value.get("last_active").and_then(Value::as_str).map(str::to_owned)
    }

    /// Records the last active id atomically; an empty id clears it.
    pub fn set_last_active(&self, id: &str) -> Result<(), StoreError> {
        let root = self.ensure_root()?;
        let value = if id.is_empty() { json!({}) } else { json!({ "last_active": id }) };
        write_atomic(&root.join("state.json"), serde_json::to_string(&value).unwrap_or_default().as_bytes())
    }

    /// Creates a new session directory and writer.
    pub fn create(&self, meta: SessionMeta, redactions: Vec<String>) -> Result<SessionWriter, StoreError> {
        validate_id(&meta.id)?;
        let root = self.ensure_root()?;
        let dir = root.join(&meta.id);
        fs::create_dir_all(&dir).map_err(|error| StoreError::Io(format!("{}: {error}", dir.display())))?;
        restrict_dir(&dir);
        let lock = open_lock(&dir.join("lock"), true)?;
        let transcript = open_append(&dir.join("transcript.jsonl"))?;
        let writer = SessionWriter {
            dir,
            meta,
            file: transcript,
            lock: Some(lock),
            seq: 0,
            pending: None,
            redactions: clean_redactions(redactions),
            read_only: false,
        };
        writer.write_meta()?;
        Ok(writer)
    }

    /// Opens an existing session for appending under its exclusive lock.
    pub fn open_writer(&self, id: &str, redactions: Vec<String>) -> Result<SessionWriter, StoreError> {
        validate_id(id)?;
        let dir = self.dir(id)?;
        let meta = self.read_meta(&dir)?;
        let lock = open_lock(&dir.join("lock"), true).map_err(|_| StoreError::Locked(id.to_owned()))?;
        let path = dir.join("transcript.jsonl");
        let seq =
            self.load(id).map(|loaded| loaded.records.iter().map(|record| record.seq).max().unwrap_or(0)).unwrap_or(0);
        let file = open_append(&path)?;
        Ok(SessionWriter {
            dir,
            meta,
            file,
            lock: Some(lock),
            seq,
            pending: None,
            redactions: clean_redactions(redactions),
            read_only: false,
        })
    }

    /// Opens a session for reading while another writer may hold it (no lock is taken).
    pub fn open_read_only(&self, id: &str) -> Result<SessionWriter, StoreError> {
        validate_id(id)?;
        let dir = self.dir(id)?;
        let meta = self.read_meta(&dir)?;
        let file = open_append(&dir.join("transcript.jsonl"))?;
        Ok(SessionWriter {
            dir,
            meta,
            file,
            lock: None,
            seq: 0,
            pending: None,
            redactions: Vec::new(),
            read_only: true,
        })
    }

    /// Deletes a session directory and everything in it.
    pub fn delete(&self, id: &str) -> Result<(), StoreError> {
        validate_id(id)?;
        let dir = self.dir(id)?;
        fs::remove_dir_all(&dir).map_err(|error| StoreError::Io(format!("{}: {error}", dir.display())))
    }

    /// Renames a session from outside the live writer (CLI/tests use this; the UI writes through the
    /// live writer). A blank name clears the manual name and follows the project or auto title.
    pub fn rename(&self, id: &str, name: Option<&str>) -> Result<SessionMeta, StoreError> {
        validate_id(id)?;
        let dir = self.dir(id)?;
        let mut meta = self.read_meta(&dir)?;
        meta.set_manual(name);
        meta.updated_at = now_millis();
        write_meta_in(&dir, &meta)?;
        Ok(meta)
    }

    /// Pins or unpins a session from outside the live writer.
    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<SessionMeta, StoreError> {
        validate_id(id)?;
        let dir = self.dir(id)?;
        let mut meta = self.read_meta(&dir)?;
        meta.pinned = pinned;
        meta.updated_at = now_millis();
        write_meta_in(&dir, &meta)?;
        Ok(meta)
    }

    /// Applies the retention policy and deletes eligible sessions. Pinned and active sessions are
    /// never removed; if pinned sessions alone break a limit the report says so.
    pub fn prune(&self, policy: &Retention, now: u64) -> Result<PruneReport, StoreError> {
        let list = self.list()?;
        let mut kept: Vec<SessionSummary> = Vec::new();
        let mut remove: Vec<String> = Vec::new();
        for session in list {
            if session.pinned || policy.active.as_deref() == Some(session.id.as_str()) {
                kept.push(session);
                continue;
            }
            let expired = policy.days.is_some_and(|days| {
                let cutoff = now.saturating_sub(u64::from(days).saturating_mul(86_400_000));
                session.last_activity_at < cutoff
            });
            if expired {
                remove.push(session.id);
            } else {
                kept.push(session);
            }
        }
        prune_over_limits(&mut kept, &mut remove, policy);
        let pinned_kept = kept.iter().filter(|session| session.pinned).count();
        let pinned_exceeds = policy.max_count.is_some_and(|max| kept.len() as u32 > max.max(1))
            || policy.max_bytes.is_some_and(|max| kept.iter().map(|s| s.size_bytes).sum::<u64>() > max.max(1));
        for id in &remove {
            let _ = self.delete(id);
        }
        let bytes = kept.iter().map(|s| s.size_bytes).sum();
        Ok(PruneReport { removed: remove.len(), kept: kept.len(), kept_pinned: pinned_kept, bytes, pinned_exceeds })
    }

    /// Exports one session as normalized JSONL or readable Markdown.
    pub fn export(&self, id: &str, format: ExportFormat) -> Result<String, StoreError> {
        let loaded = self.load(id)?;
        Ok(match format {
            ExportFormat::Jsonl => export_jsonl(&loaded),
            ExportFormat::Markdown => export_markdown(&loaded),
        })
    }

    fn dir(&self, id: &str) -> Result<PathBuf, StoreError> {
        Ok(self.require_root()?.join(id))
    }

    fn read_meta(&self, dir: &Path) -> Result<SessionMeta, StoreError> {
        let path = dir.join("meta.json");
        let text = fs::read_to_string(&path).map_err(|error| StoreError::Io(format!("{}: {error}", path.display())))?;
        let meta: SessionMeta =
            serde_json::from_str(&text).map_err(|error| StoreError::Corrupt(format!("{}: {error}", path.display())))?;
        if meta.version != SESSION_VERSION {
            return Err(StoreError::Version { path: path.display().to_string(), found: meta.version });
        }
        Ok(meta)
    }
}

fn prune_over_limits(kept: &mut Vec<SessionSummary>, remove: &mut Vec<String>, policy: &Retention) {
    let over_count = |kept: &[SessionSummary]| policy.max_count.is_some_and(|max| kept.len() as u64 > u64::from(max));
    let over_bytes = |kept: &[SessionSummary]| {
        policy.max_bytes.is_some_and(|max| kept.iter().map(|s| s.size_bytes).sum::<u64>() > max)
    };
    while over_count(kept) || over_bytes(kept) {
        let Some(index) = kept
            .iter()
            .enumerate()
            .filter(|(_, session)| !session.pinned && policy.active.as_deref() != Some(session.id.as_str()))
            .min_by_key(|(_, session)| session.last_activity_at)
            .map(|(index, _)| index)
        else {
            break;
        };
        let session = kept.remove(index);
        remove.push(session.id);
    }
}

/// A retention policy read by the shell from workspace settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Retention {
    /// Maximum age by last activity; `None` keeps forever.
    pub days: Option<u32>,
    /// Maximum saved sessions; `None` has no count cap.
    pub max_count: Option<u32>,
    /// Maximum total bytes; `None` has no size cap.
    pub max_bytes: Option<u64>,
    /// The session currently active in the window, which is never pruned.
    pub active: Option<String>,
}

/// What one prune pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PruneReport {
    /// Sessions deleted.
    pub removed: usize,
    /// Sessions remaining.
    pub kept: usize,
    /// Remaining sessions that are pinned.
    pub kept_pinned: usize,
    /// Total bytes of remaining sessions.
    pub bytes: u64,
    /// Pinned sessions alone exceed a configured limit.
    pub pinned_exceeds: bool,
}

impl PruneReport {
    /// The sentence Settings and the CLI print.
    pub fn sentence(&self) -> String {
        format!("Removed {} chats ({} remaining, {} pinned)", self.removed, self.kept, self.kept_pinned)
    }
}

/// A session's summary for lists and search.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub display_name: String,
    pub project_name: Option<String>,
    pub model: String,
    pub backend: String,
    pub created_at: u64,
    pub last_activity_at: u64,
    pub pinned: bool,
    pub turns: u32,
    pub size_bytes: u64,
    pub last_outcome: Option<String>,
}

impl SessionSummary {
    fn from_meta(meta: &SessionMeta, size_bytes: u64) -> Self {
        Self {
            id: meta.id.clone(),
            display_name: meta.display_name(),
            project_name: meta.project.name.clone(),
            model: meta.backend.model.clone(),
            backend: meta.backend.kind.clone(),
            created_at: meta.created_at,
            last_activity_at: meta.last_activity_at,
            pinned: meta.pinned,
            turns: meta.turns,
            size_bytes,
            last_outcome: meta.last_outcome.clone(),
        }
    }
}

/// One loaded session.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedSession {
    pub meta: SessionMeta,
    pub records: Vec<Record>,
    /// A damaged final line was ignored.
    pub recovered_tail: bool,
}

/// A naming state: explicit manual name, auto title, and the derived kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NameState {
    pub kind: NameKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<String>,
}

/// Which naming rule currently wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameKind {
    Manual,
    Project,
    Auto,
}

/// The saved project a session was bound to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ProjectBinding {
    /// A binding from a saved `.z3l` path: the stem is the display name.
    pub fn from_path(path: Option<&Path>) -> Self {
        match path {
            Some(path) => {
                let name = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().trim().to_owned())
                    .filter(|name| !name.is_empty());
                Self { path: Some(path.display().to_string()), name }
            }
            None => Self::default(),
        }
    }
}

/// Backend identity stored with a session and its turns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendInfo {
    pub kind: String,
    pub model: String,
    pub label: String,
}

impl BackendInfo {
    /// The backend label from a process command or an endpoint; endpoint URLs lose credentials,
    /// query strings and fragments before they are stored.
    pub fn endpoint(base_url: &str, model: &str) -> Self {
        let safe = sanitize_endpoint(base_url);
        Self { kind: "endpoint".to_owned(), model: model.to_owned(), label: format!("{safe} · {model}") }
    }

    /// A process backend: only the program name and arguments are kept.
    pub fn process(program: &str, args: &[String]) -> Self {
        let mut label = program.to_owned();
        for arg in args {
            label.push(' ');
            label.push_str(arg);
        }
        Self { kind: "process".to_owned(), model: program.to_owned(), label }
    }

    /// No backend configured.
    pub fn none() -> Self {
        Self { kind: "none".to_owned(), model: String::new(), label: String::new() }
    }
}

/// Token usage and backend-reported cost stored in metadata and turn-end records.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StoredUsage {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_amount: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_currency: Option<String>,
}

impl StoredUsage {
    /// Converts the chat's usage into the stored shape.
    pub fn from_usage(usage: &crate::chat::Usage) -> Self {
        let (cost_amount, cost_currency) = match &usage.cost {
            Some(cost) if cost.is_valid() => (Some(cost.amount), Some(cost.currency.clone())),
            _ => (None, None),
        };
        Self {
            prompt_tokens: usage.prompt_tokens,
            completion_tokens: usage.completion_tokens,
            total_tokens: usage.total_tokens,
            cached_tokens: usage.cached_tokens,
            cost_amount,
            cost_currency,
        }
    }

    /// Appends another usage record field by field.
    pub fn add(&mut self, other: &Self) {
        fn add(one: &mut Option<u64>, other: Option<u64>) {
            if let Some(value) = other {
                *one = Some(one.unwrap_or(0).saturating_add(value));
            }
        }
        add(&mut self.prompt_tokens, other.prompt_tokens);
        add(&mut self.completion_tokens, other.completion_tokens);
        add(&mut self.total_tokens, other.total_tokens);
        add(&mut self.cached_tokens, other.cached_tokens);
        if let (Some(amount), Some(currency)) = (other.cost_amount, &other.cost_currency)
            && amount.is_finite()
            && amount >= 0.0
        {
            match (&mut self.cost_amount, &self.cost_currency) {
                (Some(total), Some(have)) if have.eq_ignore_ascii_case(currency) => *total += amount,
                (Some(_), Some(_)) => {}
                _ => {
                    self.cost_amount = Some(amount);
                    self.cost_currency = Some(currency.clone());
                }
            }
        }
    }

    /// Whether any field was reported.
    pub fn is_empty(&self) -> bool {
        self.prompt_tokens.is_none()
            && self.completion_tokens.is_none()
            && self.total_tokens.is_none()
            && self.cached_tokens.is_none()
            && self.cost_amount.is_none()
    }
}

/// Session metadata stored in `meta.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub version: u32,
    pub id: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub last_activity_at: u64,
    pub name: NameState,
    pub project: ProjectBinding,
    pub pinned: bool,
    pub backend: BackendInfo,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_revision: Option<u64>,
    pub turns: u32,
    pub usage: StoredUsage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_outcome: Option<String>,
}

impl SessionMeta {
    /// A new session with an opaque id, auto title from its first message and no project binding.
    pub fn new(
        id: impl Into<String>,
        first_message: &str,
        project: ProjectBinding,
        backend: BackendInfo,
        now: u64,
    ) -> Self {
        let auto = auto_title(first_message, now);
        let kind = if project.name.is_some() { NameKind::Project } else { NameKind::Auto };
        Self {
            version: SESSION_VERSION,
            id: id.into(),
            created_at: now,
            updated_at: now,
            last_activity_at: now,
            name: NameState { kind, manual: None, auto: Some(auto) },
            project,
            pinned: false,
            backend,
            last_revision: None,
            turns: 0,
            usage: StoredUsage::default(),
            last_outcome: None,
        }
    }

    /// The visible title: manual > project stem > auto > fallback date title.
    pub fn display_name(&self) -> String {
        if let Some(manual) = self.name.manual.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            return manual.to_owned();
        }
        if let Some(project) = self.project.name.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            return project.to_owned();
        }
        if let Some(auto) = self.name.auto.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            return auto.to_owned();
        }
        format!("Chat {}", date_of(self.created_at))
    }

    /// Sets or clears the manual name, updating the derived kind.
    pub fn set_manual(&mut self, name: Option<&str>) {
        self.name.manual = name.map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
        self.name.kind = if self.name.manual.is_some() {
            NameKind::Manual
        } else if self.project.name.is_some() {
            NameKind::Project
        } else {
            NameKind::Auto
        };
    }

    /// Updates the project binding; a non-manual name follows the new project stem.
    pub fn set_project(&mut self, project: ProjectBinding) {
        self.project = project;
        if self.name.manual.is_none() {
            self.name.kind = if self.project.name.is_some() { NameKind::Project } else { NameKind::Auto };
        }
    }

    /// The naming kind currently displayed.
    pub const fn name_kind(&self) -> NameKind {
        if self.name.manual.is_some() {
            NameKind::Manual
        } else if self.project.name.is_some() {
            NameKind::Project
        } else {
            NameKind::Auto
        }
    }
}

/// A metadata attachment: name, media type, pixel size and encoded byte count; never the bytes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentMeta {
    pub name: String,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    /// The image as a data URL so restored wire history keeps its `image_url` content part (J54).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_url: Option<String>,
}

impl AttachmentMeta {
    /// Metadata for one image attachment.
    pub fn of(image: &crate::attachment::ImageAttachment) -> Self {
        Self {
            name: image.name.clone(),
            mime: image.mime.to_owned(),
            width: image.width,
            height: image.height,
            bytes: image.bytes().len() as u64,
            data_url: Some(image.data_url()),
        }
    }
}

/// One drawn speaker in the stored transcript.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoredSpeaker {
    Person,
    Agent,
    Tool,
    Note,
    Error,
    Reasoning,
}

/// The payload of one transcript record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    TurnStart {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentMeta>,
        backend: BackendInfo,
        project: ProjectBinding,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        revision: Option<u64>,
    },
    /// A complete non-streamed line (including process backend lines and program notes).
    Line {
        speaker: StoredSpeaker,
        text: String,
    },
    /// A streamed Agent/Reasoning snapshot (the whole text so far); replay replaces the open block.
    Stream {
        speaker: StoredSpeaker,
        text: String,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fault: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
    },
    ToolResult {
        id: String,
        ok: bool,
        result: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        original_bytes: Option<u64>,
    },
    /// A tool's picture block, kept as a data URL for restored wire history (J54).
    Image {
        call_id: String,
        attachment: AttachmentMeta,
    },
    Checklist {
        items: Vec<String>,
    },
    Note {
        text: String,
    },
    Error {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        class: Option<String>,
    },
    TurnEnd {
        outcome: String,
        duration_ms: u64,
        calls: u32,
        usage: StoredUsage,
    },
}

/// One JSONL record: envelope plus event payload.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub v: u32,
    pub seq: u64,
    pub at: u64,
    pub turn: u32,
    #[serde(flatten)]
    pub event: Event,
}

/// An event captured from the conversation before it reaches the store.
#[derive(Clone, Debug, PartialEq)]
pub enum Captured {
    Line { speaker: StoredSpeaker, text: String, at: u64 },
    Stream { speaker: StoredSpeaker, text: String, at: u64 },
    ToolCall { id: String, name: String, arguments: Value, fault: Option<String>, at: u64 },
    ToolResult { id: String, ok: bool, result: Value, at: u64 },
    Image { call_id: String, attachment: AttachmentMeta, at: u64 },
}

/// The complete start of one turn written into a sidecar transcript (J47).
#[derive(Clone, Debug, PartialEq)]
pub struct TurnStart {
    /// The person's message text.
    pub text: String,
    /// Attachment metadata (never bytes).
    pub attachments: Vec<AttachmentMeta>,
    /// The backend that serves the turn.
    pub backend: BackendInfo,
    /// The active saved project at turn start.
    pub project: ProjectBinding,
    /// The document revision at turn start.
    pub revision: Option<u64>,
}

/// A live writer holding one session's lock, file and metadata.
pub struct SessionWriter {
    dir: PathBuf,
    pub meta: SessionMeta,
    file: File,
    lock: Option<File>,
    seq: u64,
    pending: Option<(u32, StoredSpeaker, String, u64)>,
    redactions: Vec<String>,
    read_only: bool,
}

impl SessionWriter {
    /// Whether this writer is read-only (locked by another window).
    pub const fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// The session id.
    pub fn id(&self) -> &str {
        &self.meta.id
    }

    /// The local directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Writes `TurnStart` and updates activity metadata.
    pub fn turn_start(&mut self, turn: u32, at: u64, start: TurnStart) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        // The session-level binding follows a save-as/rename while the chat is live, not a turn
        // recorded in another open project: the turn event carries the active project and revision
        // while the session keeps its saved binding until the person changes it (J47).
        if self.meta.project.name.is_none() {
            self.meta.set_project(start.project.clone());
        }
        self.meta.backend = start.backend.clone();
        self.meta.last_revision = start.revision;
        self.meta.updated_at = at;
        self.meta.last_activity_at = at;
        self.write_meta()?;
        self.record(
            turn,
            at,
            Event::TurnStart {
                text: start.text,
                attachments: start.attachments,
                backend: start.backend,
                project: start.project,
                revision: start.revision,
            },
            true,
        )
    }

    /// Appends captured conversation events, coalescing streamed text into write-friendly blocks.
    pub fn record_captured(&mut self, turn: u32, captured: Captured) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        match captured {
            Captured::Line { speaker, text, at } => {
                if speaker == StoredSpeaker::Person {
                    return Ok(());
                }
                self.flush_pending()?;
                let event = match speaker {
                    StoredSpeaker::Note => Event::Note { text },
                    StoredSpeaker::Error => {
                        let lower = text.to_lowercase();
                        let class = if lower.contains("idle timeout") || lower.contains("тайм-аут") {
                            Some("idle_timeout".to_owned())
                        } else if lower.contains("gateway") {
                            Some("gateway".to_owned())
                        } else if lower.contains("refus") || lower.contains("отказ") {
                            Some("refusal".to_owned())
                        } else {
                            None
                        };
                        Event::Error { text, class }
                    }
                    other => Event::Line { speaker: other, text },
                };
                self.record(turn, at, event, matches!(speaker, StoredSpeaker::Error))
            }
            Captured::Stream { speaker, text, at } => {
                if !matches!(speaker, StoredSpeaker::Agent | StoredSpeaker::Reasoning) {
                    return Ok(());
                }
                let same = self.pending.as_ref().is_some_and(|(t, s, _, _)| *t == turn && *s == speaker);
                if same {
                    if let Some((_, _, held, _)) = self.pending.as_mut()
                        && held != &text
                    {
                        *held = text;
                    }
                } else {
                    self.flush_pending()?;
                    self.pending = Some((turn, speaker, text, at));
                }
                Ok(())
            }
            Captured::ToolCall { id, name, arguments, fault, at } => {
                self.flush_pending()?;
                let arguments = bound_value(arguments);
                self.record(turn, at, Event::ToolCall { id, name, arguments, fault, duration_ms: None }, true)
            }
            Captured::ToolResult { id, ok, result, at } => {
                self.flush_pending()?;
                let (result, original_bytes) = bound_result(result);
                self.record(turn, at, Event::ToolResult { id, ok, result, original_bytes }, true)
            }
            Captured::Image { call_id, attachment, at } => {
                self.flush_pending()?;
                self.record(turn, at, Event::Image { call_id, attachment }, true)
            }
        }
    }

    /// Appends a checklist update.
    pub fn checklist(&mut self, turn: u32, at: u64, items: Vec<String>) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        self.flush_pending()?;
        self.record(turn, at, Event::Checklist { items }, false)
    }

    /// Appends a program note or classified error.
    pub fn note(&mut self, turn: u32, at: u64, text: &str, class: Option<&str>) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        self.flush_pending()?;
        let event = match class {
            Some(class) => Event::Error { text: text.to_owned(), class: Some(class.to_owned()) },
            None => Event::Note { text: text.to_owned() },
        };
        self.record(turn, at, event, true)
    }

    /// Appends `TurnEnd`, updates totals and activity.
    pub fn turn_end(
        &mut self,
        turn: u32,
        at: u64,
        outcome: &str,
        duration_ms: u64,
        calls: u32,
        usage: StoredUsage,
    ) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        self.flush_pending()?;
        self.record(
            turn,
            at,
            Event::TurnEnd { outcome: outcome.to_owned(), duration_ms, calls, usage: usage.clone() },
            true,
        )?;
        self.meta.turns = self.meta.turns.saturating_add(1);
        self.meta.usage.add(&usage);
        self.meta.last_outcome = Some(outcome.to_owned());
        self.meta.updated_at = at;
        self.meta.last_activity_at = at;
        self.write_meta()
    }

    /// Sets or clears the manual name and writes metadata.
    pub fn rename(&mut self, name: Option<&str>, at: u64) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        self.meta.set_manual(name);
        self.meta.updated_at = at;
        self.write_meta()
    }

    /// Pins or unpins and writes metadata.
    pub fn set_pinned(&mut self, pinned: bool, at: u64) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        self.meta.pinned = pinned;
        self.meta.updated_at = at;
        self.write_meta()
    }

    /// Updates the project binding and writes metadata.
    pub fn set_project(&mut self, project: ProjectBinding, at: u64) -> Result<(), StoreError> {
        if self.read_only {
            return Ok(());
        }
        self.meta.set_project(project);
        self.meta.updated_at = at;
        self.write_meta()
    }

    /// Kept for callers; stream snapshots are coalesced in memory and written once per stream run
    /// at a semantic boundary or turn end, so the transcript is O(answer), not O(chunks) (J54).
    pub fn tick(&mut self, _now: u64) -> Result<(), StoreError> {
        Ok(())
    }

    fn flush_pending(&mut self) -> Result<(), StoreError> {
        let Some((turn, speaker, text, at)) = self.pending.take() else {
            return Ok(());
        };
        self.record(turn, at, Event::Stream { speaker, text }, false)
    }

    fn record(&mut self, turn: u32, at: u64, event: Event, sync: bool) -> Result<(), StoreError> {
        self.seq = self.seq.saturating_add(1);
        let record = Record { v: SESSION_VERSION, seq: self.seq, at, turn, event };
        let mut value = serde_json::to_value(&record).map_err(|error| StoreError::Io(error.to_string()))?;
        redact_value(&mut value, &self.redactions);
        let mut line = serde_json::to_string(&value).map_err(|error| StoreError::Io(error.to_string()))?;
        line.push('\n');
        self.file.write_all(line.as_bytes()).map_err(|error| StoreError::Io(error.to_string()))?;
        if sync {
            let _ = self.file.sync_data();
        }
        Ok(())
    }

    fn write_meta(&self) -> Result<(), StoreError> {
        write_meta_in(&self.dir, &self.meta)
    }
}

impl Drop for SessionWriter {
    fn drop(&mut self) {
        let _ = self.flush_pending();
        let _ = self.file.flush();
        if let Some(lock) = &self.lock {
            let _ = lock.unlock();
        }
    }
}

/// Why a session operation failed: always a sentence a person can read.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum StoreError {
    #[error("the session store has no local directory on this machine")]
    NoRoot,
    #[error("the session id names no session this build can open")]
    BadId,
    #[error("the session is open in another window")]
    Locked(String),
    #[error("the session file belongs to a newer build: {path} is version {found}, this build reads {SESSION_VERSION}")]
    Version { path: String, found: u32 },
    #[error("the session file is damaged: {0}")]
    Corrupt(String),
    #[error("the session store failed: {0}")]
    Io(String),
}

/// The export format of one session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Jsonl,
    Markdown,
}

impl ExportFormat {
    /// Parses `jsonl` or `markdown`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "jsonl" => Some(Self::Jsonl),
            "markdown" | "md" => Some(Self::Markdown),
            _ => None,
        }
    }
}

/// The filename extension for an export format.
pub const fn export_extension(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Jsonl => "jsonl",
        ExportFormat::Markdown => "md",
    }
}

fn validate_id(id: &str) -> Result<(), StoreError> {
    if id.is_empty()
        || id.len() > 128
        || id.starts_with('.')
        || id.contains('/')
        || id.contains('\\')
        || id.contains("..")
    {
        return Err(StoreError::BadId);
    }
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')) {
        return Err(StoreError::BadId);
    }
    Ok(())
}

/// A new opaque sortable id: epoch millis, process id and a counter.
pub fn new_session_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("chat-{:013x}-{:x}-{n:x}", now_millis(), std::process::id())
}

/// Local deterministic title from a first message: first meaningful line/sentence, trimmed of
/// greetings/imperatives in English and Russian, capped at 48 characters, with `Chat <date>`
/// fallback when no words remain. No model call.
pub fn auto_title(text: &str, now: u64) -> String {
    let first = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("");
    let first = first.split(['\n', '。', '!', '?', '.']).next().unwrap_or(first).trim();
    let mut words: Vec<&str> = first.split_whitespace().collect();
    const SKIP: &[&str] = &[
        "please",
        "pls",
        "hey",
        "hi",
        "hello",
        "ok",
        "okay",
        "can",
        "you",
        "could",
        "would",
        "сделай",
        "построй",
        "собери",
        "добавь",
        "пожалуйста",
        "привет",
        "здравствуй",
        "ну",
        "давай",
    ];
    while let Some(word) = words.first() {
        let clean: String = word.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        if clean.is_empty() || SKIP.contains(&clean.as_str()) {
            words.remove(0);
        } else {
            break;
        }
    }
    let joined = words.join(" ");
    let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned =
        collapsed.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '«' | '»' | '"' | '(' | ')')).trim();
    if cleaned.is_empty() {
        return format!("Chat {}", date_of(now));
    }
    let chars: Vec<char> = cleaned.chars().collect();
    if chars.len() <= 48 {
        return cleaned.to_owned();
    }
    let mut out: String = chars.into_iter().take(47).collect();
    out.push('…');
    out
}

/// Strips credentials, query and fragment from an endpoint URL before storing it.
pub fn sanitize_endpoint(url: &str) -> String {
    let trimmed = url.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_fragment.split('?').next().unwrap_or(without_fragment);
    if let Some(scheme) = without_query.find("://") {
        let (prefix, rest) = without_query.split_at(scheme + 3);
        let (authority, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, ""),
        };
        let host = authority.rsplit('@').next().unwrap_or(authority);
        format!("{prefix}{host}{path}")
    } else {
        without_query.to_owned()
    }
}

fn clean_redactions(values: Vec<String>) -> Vec<String> {
    values.into_iter().map(|value| value.trim().to_owned()).filter(|value| value.len() >= 4).collect()
}

fn redact_value(value: &mut Value, secrets: &[String]) {
    if secrets.is_empty() {
        return;
    }
    match value {
        Value::String(text) => {
            for secret in secrets {
                if text.contains(secret.as_str()) {
                    *text = text.replace(secret.as_str(), "[redacted]");
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| redact_value(item, secrets)),
        Value::Object(map) => map.values_mut().for_each(|item| redact_value(item, secrets)),
        _ => {}
    }
}

fn bound_value(value: Value) -> Value {
    let text = value.to_string();
    if text.len() <= MAX_RESULT_BYTES {
        return value;
    }
    let prefix: String = text.chars().take(MAX_RESULT_BYTES / 4).collect();
    json!({ "truncated": true, "original_bytes": text.len(), "prefix": prefix })
}

fn bound_result(result: Value) -> (Value, Option<u64>) {
    let text = result.to_string();
    if text.len() <= MAX_RESULT_BYTES {
        return (result, None);
    }
    let limit = MAX_RESULT_BYTES / 2;
    let mut prefix = String::new();
    for ch in text.chars() {
        if prefix.len() + ch.len_utf8() > limit {
            break;
        }
        prefix.push(ch);
    }
    (json!({ "truncated": true, "original_bytes": text.len(), "text": prefix }), Some(text.len() as u64))
}

fn record_text(event: &Event) -> &str {
    match event {
        Event::TurnStart { text, .. }
        | Event::Line { text, .. }
        | Event::Stream { text, .. }
        | Event::Note { text }
        | Event::Error { text, .. } => text,
        Event::ToolCall { name, .. } => name,
        Event::Image { attachment, .. } => &attachment.name,
        _ => "",
    }
}

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    total = total.saturating_add(dir_size(&path));
                } else {
                    total = total.saturating_add(meta.len());
                }
            }
        }
    }
    total
}

fn write_meta_in(dir: &Path, meta: &SessionMeta) -> Result<(), StoreError> {
    let text = serde_json::to_string_pretty(meta).map_err(|error| StoreError::Io(error.to_string()))?;
    write_atomic(&dir.join("meta.json"), text.as_bytes())
}

fn write_atomic(target: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| StoreError::Io(format!("{}: {error}", parent.display())))?;
    }
    let temp = target.with_extension(format!("tmp-{}", std::process::id()));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|error| StoreError::Io(format!("{}: {error}", target.display())))
}

fn open_append(path: &Path) -> Result<File, StoreError> {
    let mut options = OpenOptions::new();
    options.create(true).append(true).read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|error| StoreError::Io(format!("{}: {error}", path.display())))?;
    restrict_file(path);
    Ok(file)
}

fn open_lock(path: &Path, exclusive: bool) -> Result<File, StoreError> {
    let mut options = OpenOptions::new();
    options.create(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file = options.open(path).map_err(|error| StoreError::Io(format!("{}: {error}", path.display())))?;
    restrict_file(path);
    let locked = if exclusive { file.try_lock() } else { file.try_lock_shared() };
    match locked {
        Ok(()) => Ok(file),
        Err(_) => Err(StoreError::Locked(path.display().to_string())),
    }
}

fn restrict_dir(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn restrict_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Rebuilds the visible lines of a stored session in order (streamed blocks merged by snapshot).
pub fn display_lines(records: &[Record]) -> Vec<StoredLine> {
    let mut lines: Vec<StoredLine> = Vec::new();
    let mut open: Option<(u32, StoredSpeaker, usize)> = None;
    for record in records {
        match &record.event {
            Event::TurnStart { text, attachments, .. } => {
                open = None;
                let mut shown = text.clone();
                if !attachments.is_empty() {
                    let names: Vec<&str> = attachments.iter().map(|a| a.name.as_str()).collect();
                    if shown.trim().is_empty() {
                        shown = format!("[images: {}]", names.join(", "));
                    } else {
                        shown.push_str(&format!("\n[images: {}]", names.join(", ")));
                    }
                }
                lines.push(StoredLine {
                    speaker: StoredSpeaker::Person,
                    text: shown,
                    at: record.at,
                    turn: record.turn,
                });
            }
            Event::Line { speaker, text } => {
                open = None;
                if !matches!(speaker, StoredSpeaker::Person) {
                    lines.push(StoredLine { speaker: *speaker, text: text.clone(), at: record.at, turn: record.turn });
                }
            }
            Event::Stream { speaker, text } => {
                if !matches!(speaker, StoredSpeaker::Agent | StoredSpeaker::Reasoning) {
                    continue;
                }
                if let Some((turn, held, index)) = open
                    && turn == record.turn
                    && held == *speaker
                    && lines.get(index).is_some_and(|line| line.speaker == *speaker && line.turn == record.turn)
                {
                    if let Some(line) = lines.get_mut(index) {
                        line.text = text.clone();
                    }
                } else {
                    lines.push(StoredLine { speaker: *speaker, text: text.clone(), at: record.at, turn: record.turn });
                    open = Some((record.turn, *speaker, lines.len().saturating_sub(1)));
                }
            }
            Event::Note { text } => {
                open = None;
                lines.push(StoredLine {
                    speaker: StoredSpeaker::Note,
                    text: text.clone(),
                    at: record.at,
                    turn: record.turn,
                });
            }
            Event::Error { text, .. } => {
                open = None;
                lines.push(StoredLine {
                    speaker: StoredSpeaker::Error,
                    text: text.clone(),
                    at: record.at,
                    turn: record.turn,
                });
            }
            Event::ToolCall { .. }
            | Event::ToolResult { .. }
            | Event::Image { .. }
            | Event::Checklist { .. }
            | Event::TurnEnd { .. } => {}
        }
    }
    lines
}

/// One rebuilt display line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredLine {
    pub speaker: StoredSpeaker,
    pub text: String,
    pub at: u64,
    pub turn: u32,
}

/// Rebuilds the wire messages a continuing endpoint conversation needs: finalized user/assistant
/// text and tool calls/results only; reasoning, notes and display-only lines stay out.
pub fn wire_messages(records: &[Record]) -> Vec<Value> {
    let mut out = Vec::new();
    let mut pending_text = String::new();
    let mut pending_calls: Vec<Value> = Vec::new();
    let flush_assistant = |out: &mut Vec<Value>, text: &mut String, calls: &mut Vec<Value>| {
        if calls.is_empty() {
            if !text.trim().is_empty() {
                out.push(json!({ "role": "assistant", "content": text.clone() }));
                text.clear();
            }
            return;
        }
        let content = if text.trim().is_empty() { Value::Null } else { Value::String(text.clone()) };
        out.push(json!({ "role": "assistant", "content": content, "tool_calls": std::mem::take(calls) }));
        text.clear();
    };
    for record in records {
        match &record.event {
            Event::TurnStart { text, attachments, .. } => {
                flush_assistant(&mut out, &mut pending_text, &mut pending_calls);
                let mut parts = Vec::new();
                if !text.trim().is_empty() {
                    parts.push(json!({ "type": "text", "text": text }));
                }
                for attachment in attachments {
                    if let Some(url) = &attachment.data_url {
                        parts.push(json!({
                            "type": "image_url",
                            "image_url": { "url": url },
                        }));
                    }
                }
                if parts.iter().any(|part| part["type"] == "image_url") {
                    out.push(json!({ "role": "user", "content": parts }));
                } else {
                    let content = if text.trim().is_empty() && !attachments.is_empty() {
                        let names: Vec<&str> = attachments.iter().map(|a| a.name.as_str()).collect();
                        format!("[images: {}]", names.join(", "))
                    } else {
                        text.clone()
                    };
                    out.push(json!({ "role": "user", "content": content }));
                }
            }
            Event::Stream { speaker: StoredSpeaker::Agent, text } => pending_text = text.clone(),
            Event::Line { speaker: StoredSpeaker::Agent, text } => pending_text = text.clone(),
            Event::ToolCall { id, name, arguments, .. } => {
                pending_calls.push(json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": arguments.to_string() },
                }));
            }
            Event::ToolResult { id, result, .. } => {
                flush_assistant(&mut out, &mut pending_text, &mut pending_calls);
                out.push(json!({ "role": "tool", "tool_call_id": id, "content": result.to_string() }));
            }
            Event::Image { attachment, .. } => {
                if let Some(url) = &attachment.data_url {
                    out.push(json!({
                        "role": "user",
                        "content": [
                            { "type": "text", "text": format!(
                                "The program reports an image ({} x {}, {} bytes):",
                                attachment.width, attachment.height, attachment.bytes
                            ) },
                            { "type": "image_url", "image_url": { "url": url } },
                        ],
                    }));
                }
            }
            Event::TurnEnd { .. } => flush_assistant(&mut out, &mut pending_text, &mut pending_calls),
            _ => {}
        }
    }
    flush_assistant(&mut out, &mut pending_text, &mut pending_calls);
    out
}

/// Deterministic signals extracted from a session for local analysis: outcomes, error classes,
/// refusals, repeated tool calls and totals. Never calls a model or returns a secret.
pub fn signals(loaded: &LoadedSession) -> Value {
    let mut outcomes: Map<String, Value> = Map::new();
    let mut errors: Map<String, Value> = Map::new();
    let mut tool_calls = 0u64;
    let mut tool_failures = 0u64;
    let mut repeated = 0u64;
    let mut seen_per_turn: Vec<(u32, String, String)> = Vec::new();
    let mut total_duration_ms = 0u64;
    let mut outcome_counts: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let mut error_counts: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    let mut calls_by_id: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for record in &loaded.records {
        match &record.event {
            Event::Error { class, .. } => {
                let key = class.clone().unwrap_or_else(|| "error".to_owned());
                *error_counts.entry(key).or_default() += 1;
            }
            Event::ToolCall { id, name, arguments, .. } => {
                tool_calls += 1;
                calls_by_id.insert(id.clone(), name.clone());
                let signature = format!("{name}:{arguments}");
                if seen_per_turn.iter().any(|(turn, sig, _)| *turn == record.turn && *sig == signature) {
                    repeated += 1;
                }
                seen_per_turn.push((record.turn, signature, name.clone()));
            }
            Event::ToolResult { id, ok, result, .. } => {
                let failed = !*ok || result.get("error").is_some();
                if failed {
                    tool_failures += 1;
                }
                let _ = calls_by_id.get(id);
            }
            Event::TurnEnd { outcome, duration_ms, .. } => {
                *outcome_counts.entry(outcome.clone()).or_default() += 1;
                total_duration_ms = total_duration_ms.saturating_add(*duration_ms);
            }
            _ => {}
        }
    }
    for (key, count) in outcome_counts {
        outcomes.insert(key, json!(count));
    }
    for (key, count) in error_counts {
        errors.insert(key, json!(count));
    }
    json!({
        "turns": loaded.meta.turns,
        "outcomes": outcomes,
        "errors": errors,
        "tool_calls": tool_calls,
        "tool_failures": tool_failures,
        "repeated_tool_calls": repeated,
        "total_duration_ms": total_duration_ms,
        "usage": loaded.meta.usage,
        "last_outcome": loaded.meta.last_outcome,
    })
}

/// Normalized JSONL export: header line with summary/signals, then one record per line.
pub fn export_jsonl(loaded: &LoadedSession) -> String {
    let header = json!({
        "format": EXPORT_FORMAT,
        "version": EXPORT_VERSION,
        "session": loaded.meta,
        "signals": signals(loaded),
    });
    let mut out = serde_json::to_string(&header).unwrap_or_else(|_| "{}".to_owned());
    out.push('\n');
    for record in &loaded.records {
        if let Ok(line) = serde_json::to_string(record) {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

/// Readable Markdown export: metadata, turns and a Signals section.
pub fn export_markdown(loaded: &LoadedSession) -> String {
    let meta = &loaded.meta;
    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", meta.display_name()));
    out.push_str(&format!(
        "- Session: `{}`\n- Project: {}\n- Model: {} ({})\n- Created: {}\n- Last activity: {}\n- Turns: {}\n- Pinned: {}\n\n",
        meta.id,
        meta.project.name.as_deref().unwrap_or("—"),
        if meta.backend.model.is_empty() { "—" } else { &meta.backend.model },
        if meta.backend.kind.is_empty() { "—" } else { &meta.backend.kind },
        timestamp_of(meta.created_at),
        timestamp_of(meta.last_activity_at),
        meta.turns,
        if meta.pinned { "yes" } else { "no" },
    ));
    out.push_str("## Signals\n\n```json\n");
    out.push_str(&serde_json::to_string_pretty(&signals(loaded)).unwrap_or_else(|_| "{}".to_owned()));
    out.push_str("\n```\n\n## Transcript\n\n");
    let mut open_turn = None;
    for record in &loaded.records {
        match &record.event {
            Event::TurnStart { text, attachments, backend, project, revision } => {
                open_turn = Some(record.turn);
                out.push_str(&format!("### Turn {} — {}\n\n", record.turn, timestamp_of(record.at)));
                out.push_str(&format!(
                    "Model: {} · Project: {} · Revision: {}\n\n",
                    backend.label,
                    project.name.as_deref().unwrap_or("—"),
                    revision.map_or_else(|| "—".to_owned(), |r| r.to_string())
                ));
                out.push_str(&format!("**You:**\n\n{}\n\n", text));
                for attachment in attachments {
                    out.push_str(&format!(
                        "- Attachment: {} ({}×{}, {} bytes, {})\n",
                        attachment.name, attachment.width, attachment.height, attachment.bytes, attachment.mime
                    ));
                }
                if !attachments.is_empty() {
                    out.push('\n');
                }
            }
            Event::Line { speaker, text } => out.push_str(&format!("**{}:**\n\n{}\n\n", speaker_name(*speaker), text)),
            Event::Stream { speaker, text } => {
                out.push_str(&format!("**{}:**\n\n{}\n\n", speaker_name(*speaker), text))
            }
            Event::ToolCall { id, name, arguments, fault, duration_ms } => {
                out.push_str(&format!("**Tool call** `{name}` ({id})"));
                if let Some(ms) = duration_ms {
                    out.push_str(&format!(" · {ms} ms"));
                }
                out.push_str("\n\n```json\n");
                out.push_str(&serde_json::to_string_pretty(arguments).unwrap_or_default());
                out.push_str("\n```\n\n");
                if let Some(fault) = fault {
                    out.push_str(&format!("Fault: {fault}\n\n"));
                }
            }
            Event::ToolResult { id, ok, result, original_bytes } => {
                out.push_str(&format!("**Tool result** ({id}) — {}\n\n```json\n", if *ok { "ok" } else { "failed" }));
                out.push_str(&serde_json::to_string_pretty(result).unwrap_or_default());
                out.push_str("\n```\n\n");
                if let Some(bytes) = original_bytes {
                    out.push_str(&format!("Truncated from {bytes} bytes.\n\n"));
                }
            }
            Event::Image { call_id, attachment } => {
                out.push_str(&format!(
                    "**Image** ({call_id}): {} ({}×{}, {} bytes, {})\n\n",
                    attachment.name, attachment.width, attachment.height, attachment.bytes, attachment.mime
                ));
            }
            Event::Checklist { items } => {
                out.push_str("**Checklist:**\n\n");
                for item in items {
                    out.push_str(&format!("- {item}\n"));
                }
                out.push('\n');
            }
            Event::Note { text } => out.push_str(&format!("> Note: {text}\n\n")),
            Event::Error { text, class } => {
                out.push_str(&format!(
                    "> **Error{}:** {text}\n\n",
                    class.as_deref().map(|c| format!(" ({c})")).unwrap_or_default()
                ));
            }
            Event::TurnEnd { outcome, duration_ms, calls, usage } => {
                out.push_str(&format!(
                    "**Turn end:** {outcome} · {} ms · {calls} calls · tokens {}·{}·{}",
                    duration_ms,
                    usage.prompt_tokens.map_or_else(|| "—".to_owned(), |v| v.to_string()),
                    usage.completion_tokens.map_or_else(|| "—".to_owned(), |v| v.to_string()),
                    usage.total_tokens.map_or_else(|| "—".to_owned(), |v| v.to_string()),
                ));
                if let (Some(amount), Some(currency)) = (usage.cost_amount, &usage.cost_currency) {
                    out.push_str(&format!(" · cost {amount} {currency}"));
                }
                out.push_str("\n\n");
                let _ = open_turn;
            }
        }
    }
    out
}

fn speaker_name(speaker: StoredSpeaker) -> &'static str {
    match speaker {
        StoredSpeaker::Person => "You",
        StoredSpeaker::Agent => "Agent",
        StoredSpeaker::Tool => "Tool",
        StoredSpeaker::Note => "Note",
        StoredSpeaker::Error => "Error",
        StoredSpeaker::Reasoning => "Reasoning",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    fn store(name: &str) -> SessionStore {
        let dir = testkit::scratch_dir(&format!("assistant-{name}")).join("sessions");
        let _ = fs::remove_dir_all(&dir);
        SessionStore::at(dir)
    }

    fn backend() -> BackendInfo {
        BackendInfo::endpoint("https://user:secret@example.test/v1?key=abc#frag", "model-x")
    }

    #[test]
    fn a_session_saves_and_restores_the_complete_transcript_and_metadata() {
        let store = store("sessions-full");
        let now = 1_700_000_000_000;
        let project = ProjectBinding::from_path(Some(Path::new("/tmp/Kitchen-800.z3l")));
        let mut writer = store
            .create(
                SessionMeta::new(new_session_id(), "Build me a cabinet please", project, backend(), now),
                vec!["secret-key-value".to_owned()],
            )
            .expect("creates");
        writer
            .turn_start(
                1,
                now,
                TurnStart {
                    text: "Build me a cabinet please".into(),
                    attachments: vec![AttachmentMeta {
                        name: "plan.png".into(),
                        mime: "image/png".into(),
                        width: 10,
                        height: 10,
                        bytes: 42,
                        data_url: None,
                    }],
                    backend: backend(),
                    project: ProjectBinding::from_path(Some(Path::new("/tmp/Kitchen-800.z3l"))),
                    revision: Some(7),
                },
            )
            .expect("start");
        writer
            .record_captured(
                1,
                Captured::Stream {
                    speaker: StoredSpeaker::Reasoning,
                    text: "thinking secret-key-value".into(),
                    at: now + 10,
                },
            )
            .expect("reason");
        writer
            .record_captured(1, Captured::Stream { speaker: StoredSpeaker::Agent, text: "Done".into(), at: now + 20 })
            .expect("agent");
        writer
            .record_captured(
                1,
                Captured::ToolCall {
                    id: "c1".into(),
                    name: "command_batch".into(),
                    arguments: json!({"steps": []}),
                    fault: None,
                    at: now + 30,
                },
            )
            .expect("call");
        writer
            .record_captured(
                1,
                Captured::ToolResult { id: "c1".into(), ok: true, result: json!({"note": "built"}), at: now + 40 },
            )
            .expect("result");
        writer
            .record_captured(
                1,
                Captured::Line { speaker: StoredSpeaker::Error, text: "idle timeout".into(), at: now + 50 },
            )
            .expect("error");
        writer
            .turn_end(
                1,
                now + 60,
                "done",
                60,
                1,
                StoredUsage {
                    prompt_tokens: Some(3),
                    completion_tokens: Some(2),
                    total_tokens: Some(5),
                    cached_tokens: Some(1),
                    cost_amount: Some(0.25),
                    cost_currency: Some("USD".into()),
                },
            )
            .expect("end");
        writer.set_pinned(true, now + 70).expect("pin");
        let id = writer.id().to_owned();
        drop(writer);
        let loaded = store.load(&id).expect("loads");
        assert_eq!(loaded.meta.display_name(), "Kitchen-800");
        assert_eq!(loaded.meta.turns, 1);
        assert_eq!(loaded.meta.usage.total_tokens, Some(5));
        assert_eq!(loaded.meta.usage.cost_amount, Some(0.25));
        assert!(loaded.meta.pinned);
        let lines = display_lines(&loaded.records);
        assert!(lines.iter().any(|l| l.speaker == StoredSpeaker::Reasoning && l.text.contains("[redacted]")));
        assert!(lines.iter().any(|l| l.speaker == StoredSpeaker::Agent && l.text == "Done"));
        assert!(lines.iter().any(|l| l.speaker == StoredSpeaker::Error));
        let wire = wire_messages(&loaded.records);
        assert!(wire.iter().any(|m| m["role"] == "user"));
        assert!(wire.iter().any(|m| m["role"] == "assistant" && m.get("tool_calls").is_some()));
        assert!(wire.iter().any(|m| m["role"] == "tool"));
        let exported = store.export(&id, ExportFormat::Jsonl).expect("jsonl");
        assert!(exported.lines().count() >= 5);
        assert!(!exported.contains("secret-key-value"));
        let md = store.export(&id, ExportFormat::Markdown).expect("md");
        assert!(md.contains("## Signals") && md.contains("## Transcript"));
    }

    #[test]
    fn naming_priority_is_manual_then_project_then_auto_and_blank_returns() {
        let now = 1_700_000_000_000;
        let project = ProjectBinding::from_path(Some(Path::new("/tmp/Shelf.z3l")));
        let mut meta = SessionMeta::new(
            "id",
            "please build a tall cabinet quickly with shelves",
            ProjectBinding::default(),
            backend(),
            now,
        );
        assert_eq!(meta.name_kind(), NameKind::Auto);
        assert!(meta.display_name().starts_with("build a tall cabinet"));
        assert!(meta.display_name().chars().count() <= 48);
        meta.set_project(project.clone());
        assert_eq!(meta.display_name(), "Shelf");
        meta.set_manual(Some("My chat"));
        assert_eq!(meta.name_kind(), NameKind::Manual);
        assert_eq!(meta.display_name(), "My chat");
        meta.set_project(ProjectBinding::from_path(Some(Path::new("/tmp/Renamed.z3l"))));
        assert_eq!(meta.display_name(), "My chat");
        meta.set_manual(None);
        assert_eq!(meta.display_name(), "Renamed");
        meta.set_manual(Some("   "));
        assert_eq!(meta.name_kind(), NameKind::Project);
        assert_eq!(auto_title("   ", now), format!("Chat {}", date_of(now)));
        assert_eq!(auto_title("Сделай, пожалуйста, шкаф 800", now), "шкаф 800");
    }

    #[test]
    fn retention_prunes_by_age_count_and_size_but_never_pinned_or_active() {
        let store = store("sessions-retention");
        let now: u64 = 100 * 86_400_000;
        let mut ids = Vec::new();
        for (index, age_days) in [200u64, 3, 1, 0].into_iter().enumerate() {
            let at = now.saturating_sub(age_days * 86_400_000);
            let meta = SessionMeta::new(format!("chat-{index}"), "hello", ProjectBinding::default(), backend(), at);
            let mut writer = store.create(meta, Vec::new()).expect("creates");
            writer
                .turn_start(
                    1,
                    at,
                    TurnStart {
                        text: "hello".into(),
                        attachments: Vec::new(),
                        backend: backend(),
                        project: ProjectBinding::default(),
                        revision: None,
                    },
                )
                .expect("start");
            let id = writer.id().to_owned();
            if index == 1 {
                writer.set_pinned(true, at).expect("pin");
            }
            ids.push(id);
            drop(writer);
        }
        let policy = Retention { days: Some(90), max_count: None, max_bytes: None, active: Some("chat-3".into()) };
        let report = store.prune(&policy, now).expect("prunes");
        assert_eq!(report.removed, 1, "only the 200-day old unpinned chat is removed");
        assert!(store.load(&ids[0]).is_err());
        assert!(store.load(&ids[1]).is_ok(), "pinned survives");
        let policy = Retention { days: None, max_count: Some(1), max_bytes: None, active: Some("chat-3".into()) };
        let report = store.prune(&policy, now).expect("prunes count");
        assert!(report.kept >= 1);
        assert!(report.kept_pinned >= 1);
    }

    #[test]
    fn files_never_hold_keys_headers_or_image_data_and_are_owner_only() {
        let store = store("sessions-secrets");
        let now = now_millis();
        let key = "sk-super-secret-123456";
        let meta = SessionMeta::new(
            "chat-secret",
            "hello",
            ProjectBinding::default(),
            BackendInfo::endpoint("https://host/v1?token=abc", "m"),
            now,
        );
        let mut writer = store.create(meta, vec![key.to_owned()]).expect("creates");
        writer
            .turn_start(
                1,
                now,
                TurnStart {
                    text: format!("my key is {key}"),
                    attachments: Vec::new(),
                    backend: BackendInfo::endpoint("https://host/v1?token=abc", "m"),
                    project: ProjectBinding::default(),
                    revision: None,
                },
            )
            .expect("start");
        writer
            .record_captured(
                1,
                Captured::Line { speaker: StoredSpeaker::Note, text: "data:image/png;base64,AAAA".into(), at: now },
            )
            .expect("note");
        writer.turn_end(1, now, "done", 1, 0, StoredUsage::default()).expect("end");
        let dir = writer.dir().to_path_buf();
        drop(writer);
        let meta_text = fs::read_to_string(dir.join("meta.json")).expect("meta");
        let transcript = fs::read_to_string(dir.join("transcript.jsonl")).expect("transcript");
        assert!(!meta_text.contains("token=abc"));
        assert!(!transcript.contains(key));
        assert!(transcript.contains("[redacted]"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(dir.join("meta.json")).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let dir_mode = fs::metadata(&dir).expect("dir").permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }
        // Attachment metadata now keeps its data URL so restored history replays image_url (J54);
        // keys and headers still never enter the file, while a program note stays literal text.
    }

    #[test]
    fn streamed_snapshots_are_written_once_per_run_so_the_transcript_is_o_answer() {
        let store = store("sessions-stream-once");
        let now = 1_700_000_000_000;
        let meta = SessionMeta::new("chat-stream", "stream a long answer", ProjectBinding::default(), backend(), now);
        let mut writer = store.create(meta, Vec::new()).expect("creates");
        writer
            .turn_start(
                1,
                now,
                TurnStart {
                    text: "stream".into(),
                    attachments: Vec::new(),
                    backend: backend(),
                    project: ProjectBinding::default(),
                    revision: None,
                },
            )
            .expect("start");
        let mut text = String::new();
        for index in 1..=500u64 {
            text.push('x');
            writer
                .record_captured(
                    1,
                    Captured::Stream { speaker: StoredSpeaker::Agent, text: text.clone(), at: now + index },
                )
                .expect("stream snapshot");
            writer.tick(now + index * 2_000).expect("tick is quiet");
        }
        writer.turn_end(1, now + 2_000, "done", 1, 1, StoredUsage::default()).expect("end");
        let dir = writer.dir().to_path_buf();
        let id = writer.id().to_owned();
        drop(writer);

        let loaded = store.load(&id).expect("loads");
        let streams = loaded.records.iter().filter(|record| matches!(record.event, Event::Stream { .. })).count();
        assert_eq!(streams, 1, "the whole stream is one record, not one per snapshot");
        let transcript = fs::read_to_string(dir.join("transcript.jsonl")).expect("transcript");
        assert!(transcript.len() < 4_096, "the transcript stays O(answer), got {} bytes", transcript.len());
        let lines = display_lines(&loaded.records);
        assert!(
            lines.iter().any(|line| line.speaker == StoredSpeaker::Agent && line.text.len() == 500),
            "the final snapshot replays whole"
        );
    }

    #[test]
    fn restored_wire_history_keeps_image_url_attachments_and_tool_pictures() {
        let store = store("sessions-restore-image");
        let now = now_millis();
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&2u32.to_be_bytes());
        bytes.extend_from_slice(&2u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        let image = crate::ImageAttachment::from_bytes("plan.png", bytes).expect("a PNG");
        let meta = SessionMeta::new("chat-images", "look", ProjectBinding::default(), backend(), now);
        let mut writer = store.create(meta, Vec::new()).expect("creates");
        writer
            .turn_start(
                1,
                now,
                TurnStart {
                    text: "look at this".into(),
                    attachments: vec![AttachmentMeta::of(&image)],
                    backend: backend(),
                    project: ProjectBinding::default(),
                    revision: None,
                },
            )
            .expect("start");
        writer
            .record_captured(
                1,
                Captured::ToolCall {
                    id: "c1".into(),
                    name: "render_preview".into(),
                    arguments: json!({"width": 64, "height": 64}),
                    fault: None,
                    at: now + 1,
                },
            )
            .expect("call");
        writer
            .record_captured(
                1,
                Captured::ToolResult { id: "c1".into(), ok: true, result: json!({"bytes": 29}), at: now + 2 },
            )
            .expect("result");
        writer
            .record_captured(
                1,
                Captured::Image { call_id: "c1".into(), attachment: AttachmentMeta::of(&image), at: now + 3 },
            )
            .expect("image");
        writer.turn_end(1, now + 4, "done", 4, 1, StoredUsage::default()).expect("end");
        let dir = writer.dir().to_path_buf();
        let id = writer.id().to_owned();
        drop(writer);

        let loaded = store.load(&id).expect("loads");
        let transcript = fs::read_to_string(dir.join("transcript.jsonl")).expect("transcript");
        assert!(transcript.contains("image/png"));
        let wire = wire_messages(&loaded.records);
        let urls: Vec<&str> = wire
            .iter()
            .flat_map(|message| message["content"].as_array().into_iter().flatten())
            .filter(|part| part["type"] == "image_url")
            .filter_map(|part| part["image_url"]["url"].as_str())
            .collect();
        assert_eq!(urls.len(), 2, "the person's attachment and the tool picture both restore as image_url: {wire:?}");
        assert!(urls.iter().all(|url| url.starts_with("data:image/png;base64,")), "{urls:?}");
    }

    #[test]
    fn truncated_tail_recovers_and_damaged_middle_is_an_error() {
        let store = store("sessions-recovery");
        let now = now_millis();
        let meta = SessionMeta::new("chat-recover", "hello", ProjectBinding::default(), backend(), now);
        let mut writer = store.create(meta, Vec::new()).expect("creates");
        writer
            .turn_start(
                1,
                now,
                TurnStart {
                    text: "hello".into(),
                    attachments: Vec::new(),
                    backend: backend(),
                    project: ProjectBinding::default(),
                    revision: None,
                },
            )
            .expect("start");
        let id = writer.id().to_owned();
        let dir = writer.dir().to_path_buf();
        drop(writer);
        let mut text = fs::read_to_string(dir.join("transcript.jsonl")).expect("transcript");
        text.push_str("{\"v\":1,\"seq\":2");
        fs::write(dir.join("transcript.jsonl"), text).expect("write");
        let loaded = store.load(&id).expect("loads with truncated tail");
        assert!(loaded.recovered_tail);
        let mut text = fs::read_to_string(dir.join("transcript.jsonl")).expect("transcript");
        text.push_str("\nnot json\n{\"v\":1}\n");
        fs::write(dir.join("transcript.jsonl"), text).expect("write");
        assert!(matches!(store.load(&id), Err(StoreError::Corrupt(_))));
    }

    #[test]
    fn locked_session_opens_read_only() {
        let store = store("sessions-lock");
        let now = now_millis();
        let meta = SessionMeta::new("chat-lock", "hello", ProjectBinding::default(), backend(), now);
        let writer = store.create(meta, Vec::new()).expect("creates");
        let id = writer.id().to_owned();
        let ro = store.open_read_only(&id).expect("read only");
        assert!(ro.is_read_only());
        assert!(matches!(store.open_writer(&id, Vec::new()), Err(StoreError::Locked(_))));
        drop(writer);
        assert!(store.open_writer(&id, Vec::new()).is_ok());
    }

    #[test]
    fn search_matches_title_project_model_and_transcript_text() {
        let store = store("sessions-search");
        let now = now_millis();
        let meta = SessionMeta::new(
            "chat-a",
            "Build a wardrobe",
            ProjectBinding::from_path(Some(Path::new("/tmp/Oak.z3l"))),
            backend(),
            now,
        );
        let mut writer = store.create(meta, Vec::new()).expect("creates");
        writer
            .turn_start(
                1,
                now,
                TurnStart {
                    text: "Build a wardrobe with drawers".into(),
                    attachments: Vec::new(),
                    backend: backend(),
                    project: ProjectBinding::from_path(Some(Path::new("/tmp/Oak.z3l"))),
                    revision: None,
                },
            )
            .expect("start");
        let id = writer.id().to_owned();
        drop(writer);
        let found = store.search("drawers", false, 50).expect("search");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, id);
        assert_eq!(store.search("oak", false, 50).expect("project search").len(), 1);
        assert!(store.search("missing", false, 50).expect("none").is_empty());
    }

    #[test]
    fn timestamps_and_endpoint_sanitising_are_stable() {
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(sanitize_endpoint("https://user:pass@example.test:8443/v1?x=1#y"), "https://example.test:8443/v1");
        assert_eq!(
            auto_title("Please build a cabinet for the kitchen wall with many drawers and doors now", 0)
                .chars()
                .count(),
            48
        );
    }
}
