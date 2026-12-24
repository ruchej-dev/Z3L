//! The assistant panel: the conversation, the person's mode switch and the one message a turn is.
//!
//! The panel is the shell's half of ADR 0186 — `mcp::chat` holds the port and the turn, this file
//! holds the state a person touches. It draws the conversation the turn appended to, the two modes
//! as one switch beside the words they change, the model's checklist, and one field with Send. It
//! never dispatches: a turn is driven at the frame boundary by [`crate::App::serve_chat`], so an
//! answer lands between frames and never inside a drag (ADR 0187), and the mode the switch sets
//! lives on the session, so it gates every agent door and not the person's own commands
//! (ADR 0190).
//!
//! Three states are visible without a tooltip, because a furniture maker must see them at a glance:
//! which mode the session is in (the chosen segment and its one sentence), whether the agent is
//! working (the words under the conversation and a Stop where Send was), and what the last answer
//! did to the document (the turn's own note line, which says *plan* or *one undo entry*).
//!
//! A backend that owns the model loop reports its work as it happens — the tool it called and what
//! came back — so those lines are drawn between the messages, dim and marked, instead of being
//! folded into the answer's own words (ADR 0230).
//!
//! It is a `Window`, like Settings and Home: the panel is not a document surface, it opens over the
//! scene and closes without touching it. Its one row in `HOST_OWNERS` is the surface it draws
//! (`xtask/src/ui_rules.rs`). The height is the person's: the rows under the conversation take what
//! they need from the bottom, and the transcript fills what is left, so a taller window reads more
//! of a long answer and a short one keeps the room those rows ask for (X131).
//!
//! One window, one tab: this state belongs to the tab payload (`crate::document::Document`), so two
//! open scenes hold two conversations, two backends and two turns, and a message sent in one is
//! never in the other (J24). The window itself is the workspace's — whether it is up, where it sits
//! and how wide it is come from the shell — so switching tabs changes what the panel *says* and not
//! whether it is on screen.
//!
//! Changes when: the panel's states, its words, its buttons or the turn's presentation change.

use std::collections::{HashMap, HashSet};

use eframe::egui::{self, Context, Id, RichText, Ui};
use engine::{AgentMode, BatchEffect, BatchReport, Code, EditScope, Finding, Session, Severity, SuggestedCommand};
use mcp::{ChatBackend, Conversation, Speaker, Turn};
use text::{Lang, Message};
use ui::settings::EndpointProblem;
use ui::theme;

/// The width and height the panel opens at, in points.
///
/// The height is only where the window opens: the transcript takes whatever the person drags the
/// window to, and the window never shrinks below the rows it draws beneath it (X131).
const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 520.0;

/// The narrowest the panel can be dragged, in points (U247).
///
/// The default opens at [`WIDTH`], and the input zone, blocks and action row still fit when a
/// person narrows the assistant beside the model.
const MIN_WIDTH: f32 = 320.0;

/// The tallest the findings list grows before it scrolls inside (U243, U247).
///
/// The panel sits between the chat header and the transcript; its bounded list leaves the
/// conversation and the pinned input zone readable even when the rules found thirty mistakes.
const FINDINGS_MAX_HEIGHT: f32 = 88.0;

/// The tallest an expanded reasoning block grows before its own inner scroll takes over (U246).
///
/// A model can think for tens of thousands of tokens; without a cap the block would push the
/// answer, the input and the rest of the conversation out of the window.
pub(crate) const REASONING_MAX_HEIGHT: f32 = 200.0;

/// The tallest expanded turn-detail panel grows before its own scroll takes over (J46).
const DETAIL_MAX_HEIGHT: f32 = 140.0;

/// What the panel's own voice last said about the turn, so an idle strip still reads truthfully.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Outcome {
    /// No turn has run yet.
    #[default]
    Ready,
    /// The last turn finished its answer.
    Done,
    /// The person stopped the last turn.
    Stopped,
    /// The backend failed the last turn.
    Error,
}

/// The live state the compact turn-status strip shows (J46).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TurnState {
    /// No model is connected.
    NoModel,
    /// Idle and ready for a message.
    Ready,
    /// The model is streaming reasoning or text.
    Thinking,
    /// A request is in flight before any piece arrived.
    Waiting,
    /// The turn is dispatching or answering a step.
    Executing,
    /// The person stopped the turn.
    Stopped,
    /// A backend error ended the turn.
    Error,
    /// The backend's idle timeout ended the turn.
    IdleTimeout,
    /// The turn paused at its configured reply limit.
    Limit(u32),
    /// The turn paused after repeated output-token truncations.
    OutputLimit,
}

/// Which severity of finding the panel lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SeverityFilter {
    /// Every finding.
    #[default]
    All,
    /// Only one severity.
    Only(Severity),
}

impl SeverityFilter {
    /// Whether `severity` belongs to this filter.
    fn accepts(self, severity: Severity) -> bool {
        match self {
            Self::All => true,
            Self::Only(only) => only == severity,
        }
    }
}

/// A suggested fix waiting for the person's explicit confirmation (U243).
#[derive(Clone, Debug, PartialEq)]
struct PendingFix {
    /// The row or child that asked for it, so its card sits under that row.
    key: String,
    /// The commands the finding's rule proposed; nothing runs until confirmed.
    commands: Vec<SuggestedCommand>,
}

/// The findings surface's own view state: hidden by default, filters, expanded groups and selection.
///
/// None of this is document data: closing, filtering, expanding and selecting leave the revision,
/// the history and `session.inspect()` untouched (ADR 0029, ADR 0191).
#[derive(Clone, Debug, Default)]
struct FindingsView {
    /// Whether the findings panel is shown under the chat header.
    open: bool,
    /// The severity chip chosen.
    severity: SeverityFilter,
    /// The rule-code chip chosen, or `None` for every rule.
    rule: Option<&'static str>,
    /// Aggregate rows the person expanded, by their key.
    expanded: HashSet<String>,
    /// The row or child last clicked, so its highlight stays readable.
    selected: Option<String>,
    /// A suggested fix waiting for confirmation.
    pending_fix: Option<PendingFix>,
    /// The panel's rectangle last frame, for headless geometry checks.
    last_panel_rect: Option<egui::Rect>,
    /// The scroll area's rectangle last frame, for headless height checks.
    last_scroll_rect: Option<egui::Rect>,
}

/// One row of the findings panel: either one finding or an aggregate of repeated findings.
#[derive(Clone, Debug)]
struct FindingRow {
    /// Stable view-state key built from code, severity and the node set.
    key: String,
    /// The rule code.
    code: Code,
    /// The severity.
    severity: Severity,
    /// The nodes the first finding blames.
    nodes: Vec<model::Id>,
    /// Indices into the derived findings list, in report order.
    indices: Vec<usize>,
}

/// The key that aggregates findings with the same code, severity and node set (U243).
fn aggregate_key(finding: &Finding) -> String {
    let mut nodes: Vec<u64> = finding.nodes.iter().map(|id| id.get()).collect();
    nodes.sort_unstable();
    nodes.dedup();
    let nodes = nodes.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
    format!("{}|{}|{}", finding.code.id(), finding.severity.word(), nodes)
}

/// Groups the derived findings by severity, rule code and same-node-set repetitions.
///
/// The report is already severity then code ordered; sorting after aggregation keeps that order even
/// when a test hands the panel findings in another order.
fn finding_groups(findings: &[Finding], severity: SeverityFilter, rule: Option<&str>) -> Vec<FindingRow> {
    let mut rows: Vec<FindingRow> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for (at, finding) in findings.iter().enumerate() {
        if !severity.accepts(finding.severity) {
            continue;
        }
        if let Some(rule) = rule
            && finding.code.id() != rule
        {
            continue;
        }
        let key = aggregate_key(finding);
        if let Some(&row) = index.get(&key) {
            if let Some(existing) = rows.get_mut(row) {
                existing.indices.push(at);
            }
        } else {
            index.insert(key.clone(), rows.len());
            rows.push(FindingRow {
                key,
                code: finding.code,
                severity: finding.severity,
                nodes: finding.nodes.clone(),
                indices: vec![at],
            });
        }
    }
    rows.sort_by_key(|row| (row.severity, row.code));
    rows
}

/// Counts findings by severity: errors, warnings and info.
fn severity_counts(findings: &[Finding]) -> (usize, usize, usize) {
    let mut errors = 0;
    let mut warnings = 0;
    let mut info = 0;
    for finding in findings {
        match finding.severity {
            Severity::Error => errors += 1,
            Severity::Warning => warnings += 1,
            Severity::Info => info += 1,
        }
    }
    (errors, warnings, info)
}

/// Distinct rule codes present under `severity` with their counts, in the code's stable order.
fn code_counts(findings: &[Finding], severity: SeverityFilter) -> Vec<(Code, usize)> {
    let mut counts: Vec<(Code, usize)> = Vec::new();
    for finding in findings.iter().filter(|finding| severity.accepts(finding.severity)) {
        if let Some((_, count)) = counts.iter_mut().find(|(code, _)| *code == finding.code) {
            *count = count.saturating_add(1);
        } else {
            counts.push((finding.code, 1));
        }
    }
    counts.sort_by_key(|(code, _)| *code);
    counts
}

/// The sentence a confirmed suggested fix leaves in the conversation.
pub(crate) fn fix_report_sentence(report: &BatchReport, lang: Lang) -> String {
    let counts =
        [report.created().len().to_string(), report.changed().len().to_string(), report.removed().len().to_string()];
    let mut sentence = match report.effect() {
        BatchEffect::Planned => Message::AssistantPlanLine.with(lang, counts),
        BatchEffect::Landed | BatchEffect::PartlyLanded => Message::AssistantLandedLine.with(lang, counts),
        BatchEffect::RolledBack => Message::AssistantRolledBackLine.with(lang, counts),
    };
    if let Some((_, error)) = report.refusal() {
        sentence.push(' ');
        sentence.push_str(&Message::AssistantRefusedPart.with(lang, [error.to_string()]));
    }
    sentence
}

/// The smallest and largest height of the message field's viewport, in points (U247).
///
/// The field can be dragged between one line's air and a tall prompt: 60 points is the readable
/// floor in the pinned zone and 320 the ceiling before the conversation loses all its room.
const INPUT_MIN_HEIGHT: f32 = 60.0;
const INPUT_MAX_HEIGHT: f32 = 320.0;

/// The height the message field opens at before the person drags its top edge (U247).
const INPUT_DEFAULT_HEIGHT: f32 = 84.0;

/// The most rows the field auto-grows to before it scrolls inside (U247).
const INPUT_MAX_ROWS: usize = 12;

/// The height of the input zone's vertical resize handle, in points (U247).
const INPUT_HANDLE_HEIGHT: f32 = 12.0;

/// The padding inside the framed input zone, in points (U247).
const INPUT_PADDING: i8 = 8;

/// The height of the field's action row, so the footer budget can reserve it (U247).
const INPUT_ROW_HEIGHT: f32 = 26.0;

/// The height of the small keyboard hint line under the action row (U247).
const INPUT_HINT_HEIGHT: f32 = 16.0;

/// The tallest the auxiliary footer block grows before it scrolls inside (U247).
///
/// Checklist, progress, consent and attachment chips sit between the transcript and the pinned
/// field; bounding this block keeps the field from being pushed or squeezed.
const FOOTER_AUX_MAX_HEIGHT: f32 = 120.0;

/// The transcript height kept while the footer spends its budget (U247).
const MIN_TRANSCRIPT_HEIGHT: f32 = 24.0;

/// The height reserved for the always-visible live status strip in the footer budget (J46).
const STATUS_STRIP_RESERVED_HEIGHT: f32 = 42.0;

/// The field's own id, so the caret the shell asks for on the frame the panel opens lands in the
/// message and in no other text edit on the screen (X122).
const FIELD_ID: &str = "assistant_field";

/// The id one chat keeps for the whole of its life, sent to an OpenCode Go gateway as
/// `x-opencode-session`. It is opaque to the gateway and only needs to be stable for one chat, so a
/// process counter and the wall clock make it unique without a dependency or a secret.
fn new_session_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SESSIONS: AtomicU64 = AtomicU64::new(1);
    let n = SESSIONS.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("z3l-{t:x}-{n:x}-{:x}", std::process::id())
}

/// What the panel asked the shell to do this frame, if anything.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum ChatAction {
    /// Nothing was clicked.
    #[default]
    None,
    /// Send what the person typed as one turn.
    Send,
    /// Stop the turn in flight at its next call boundary.
    Stop,
    /// Resume a turn paused at its configured reply limit (J46).
    Continue,
    /// Send the waiting message to the endpoint the panel just named.
    AllowEndpoint,
    /// Keep the message: the endpoint was named and the person said not now.
    DenyEndpoint,
    /// Put the session in this mode.
    Mode(AgentMode),
    /// Ask the shell for an image file to attach to the next message (J38).
    AttachImage,
    /// Send the last person message again as a new turn (J42).
    Retry,
    /// Open Settings › Assistant from the quick model badge (J42).
    OpenSettings,
    /// Close the panel.
    Close,
    /// Select, reveal and highlight these document nodes in the tree and inspector (U243).
    SelectNodes(Vec<model::Id>),
    /// Run these suggested commands after the person confirmed them (U243).
    SuggestedFix(Vec<SuggestedCommand>),
    /// Open a saved chat session by id (J47).
    OpenSession(String),
    /// Run the scene check and open/highlight the Findings list (U249).
    CheckScene,
}

/// The assistant's panel state: what a person typed, what was said and the turn in flight.
///
/// The backend is the model's adapter (ADR 0028): `None` is the state the feature is born in — no
/// endpoint, no request, no network — and the panel says so instead of pretending to think.
pub(crate) struct Chat {
    /// What the person has typed and not sent.
    pub(crate) input: String,
    /// The conversation, which is chat state and never document data (ADR 0187).
    pub(crate) conversation: Conversation,
    /// The model's adapter, if one is connected.
    pub(crate) backend: Option<Box<dyn ChatBackend>>,
    /// The turn in flight.
    turn: Option<Turn>,
    /// The edit scope of the turn in flight, so every answer of one message is one undo entry.
    scope: Option<EditScope>,
    /// The agent-process command this panel installed, so a frame can tell a change from the same one.
    agent: Option<mcp::Program>,
    /// The endpoint this panel installed, so a frame can tell a change from the same one.
    model: Option<mcp::Endpoint>,
    /// This conversation's stable id, sent as `x-opencode-session` to a Go gateway so its routing and
    /// prompt cache survive the backend being rebuilt. One chat, one id; the person never sees it.
    session: String,
    /// The endpoint a person has to agree to before the message they typed may leave the machine.
    consent: Option<String>,
    /// Whether the workspace names an agent process the window offers no channel to.
    blocked: bool,
    /// The clause that stops the workspace's address from being used, when the page named one.
    problem: Option<EndpointProblem>,
    /// The checklist the model last sent; it stays after the turn ends and dies with the tab.
    checklist: Vec<String>,
    /// What the turn last did — the command it dispatched or the tool it read with — so the progress
    /// line says what is happening instead of only that something is (J26).
    step: Option<String>,
    /// When the turn in flight was sent, so the panel can say how long the person has waited.
    ///
    /// A waiting person reads seconds and knows the program is working; a spinner says nothing about
    /// whether an answer is near (J26).
    started: Option<std::time::Instant>,
    /// Whether the field should take the caret the next time the panel draws.
    ///
    /// The shell asks once, when the window comes up, and the flag is spent in the frame that honours
    /// it: a field that asked every frame could never give the keyboard back to the inspector (X122).
    field_focus: bool,
    /// The rules' findings for the revision the panel last read.
    findings: Vec<Finding>,
    /// The revision [`Self::findings`] was derived from, so a frame polls the rules once.
    findings_revision: Option<u64>,
    /// Hidden-by-default findings panel state, filters, expansion and selection (U243).
    findings_view: FindingsView,
    /// The rectangle the panel drew last frame, so the shell can highlight it (J37).
    last_window_rect: Option<egui::Rect>,
    /// The rectangle the message field drew last frame, for the same highlight (J37).
    last_field_rect: Option<egui::Rect>,
    /// The height the person chose for the message field, in points (U247).
    ///
    /// This is view state: it lives with the tab's chat (never the document), survives frames and
    /// is the floor of the auto-growing field rather than a replacement for it.
    input_height: f32,
    /// The resize handle's rectangle last frame, for headless drag tests (U247).
    last_input_handle_rect: Option<egui::Rect>,
    /// The framed input zone's rectangle last frame (U247).
    last_input_zone_rect: Option<egui::Rect>,
    /// The last assistant UI action this tab's panel names while the highlight is live (J37).
    activity: Option<String>,
    /// Images attached to the next message, kept in chat state and never in the document (J38).
    attachments: Vec<mcp::ImageAttachment>,
    /// The last refusal while attaching an image, shown under the chips until the next attach.
    attachment_notice: Option<String>,
    /// Whether the expanded turn-detail panel above the status strip is open (J46).
    detail_open: bool,
    /// Configured reply limit for the next turn, from workspace settings (J46).
    configured_reply_limit: Option<u32>,
    /// Configured soft token warning threshold for the next turn (J46).
    configured_token_warning: Option<u64>,
    /// Configured soft cost warning threshold for the next turn (J46).
    configured_cost_warning: Option<f64>,
    /// The token warning threshold snapshotted by the current turn (J46).
    active_token_warning: Option<u64>,
    /// The cost warning threshold snapshotted by the current turn (J46).
    active_cost_warning: Option<f64>,
    /// What the last completed or stopped turn ended as (J46).
    outcome: Outcome,
    /// The live strip's rectangle last frame, so the bounded detail opens directly above it (J46).
    last_status_rect: Option<egui::Rect>,
    /// Token usage accumulated over the whole chat session.
    session_usage: mcp::Usage,
    /// Token usage of the last completed turn, when its backend reported any.
    last_turn_usage: Option<mcp::Usage>,
    /// Completed turns in this session.
    turns: u32,
    /// Replies the last completed turn used.
    last_turn_calls: u32,
    /// How long the last completed turn took.
    last_elapsed: Option<std::time::Duration>,
    /// The settings folder last handed to [`Self::apply_model`], so a new session can rebuild the
    /// endpoint backend with the new id without touching the workspace settings.
    key_folder: Option<std::path::PathBuf>,
    /// The configured per-read idle timeout of a streamed answer (J45), shared with J46's setting.
    idle_timeout: std::time::Duration,
    /// Which reasoning blocks the person has expanded, keyed by the reasoning line's index (J40).
    reasoning_open: std::collections::HashSet<usize>,
    /// The reasoning block's inner scroll rectangle last frame, for bounded-height checks (U246).
    last_reasoning_rect: Option<egui::Rect>,
    /// The reasoning block's inner scroll offset last frame, so streaming can prove it did not move (U246).
    last_reasoning_offset: f32,
    /// Whether the transcript was at its bottom on the last drawn frame (J42).
    at_bottom: bool,
    /// The transcript scroll offset carried between frames so a user scroll stays put (J42).
    scroll_offset: f32,
    /// The transcript's last known maximum scroll offset, for the jump-to-latest button (J42).
    max_scroll: f32,
    /// A click on Jump to latest asks the next frame to follow the bottom again (U246).
    jump_to_latest: bool,
    /// The epoch seconds each drawn line arrived, parallel to the conversation lines (J42).
    line_times: Vec<u64>,
    /// The last person prompt and its images, for Retry (J42).
    last_prompt: Option<(String, Vec<mcp::ImageAttachment>)>,
    /// The local sidecar store, handed in by the shell; absent in unit tests without persistence.
    session_store: Option<mcp::SessionStore>,
    /// The saved project path of the document this chat is attached to (J47).
    project_path: Option<std::path::PathBuf>,
    /// The live sidecar writer of the current session, if saving is enabled.
    saved: Option<mcp::SessionWriter>,
    /// A readable sentence when the last sidecar write failed; shown once, never as a log key.
    saved_error: Option<String>,
    /// Whether the restored transcript had a damaged final line recovered (J47).
    recovered_notice: bool,
    /// The saved project name and open project name when they differ (J47).
    project_mismatch: Option<(String, String)>,
    /// The open turn index used in transcript records (J47).
    turn_number: u32,
    /// The wall-clock time the open turn started (J47).
    turn_started_at: Option<u64>,
    /// Whether a TurnStart record is open and awaiting TurnEnd.
    saved_turn_open: bool,
    /// Whether the saved-chat list panel is open in the assistant window (J47).
    sessions_open: bool,
    /// The last loaded saved-chat summaries for the list panel.
    session_list: Vec<mcp::SessionSummary>,
    /// The list search field (J47).
    session_search: String,
    /// Whether the list needs a refresh after search or a sidecar change.
    session_search_dirty: bool,
    /// Inline rename target and draft text (J47).
    rename_session: Option<(String, String)>,
    /// Inline delete confirmation target (J47).
    confirm_delete_session: Option<String>,
    /// The last prune/delete sentence shown in the list/settings (J47).
    sessions_note: Option<String>,
    /// A background prune finishing through this channel (J47).
    prune_rx: Option<std::sync::mpsc::Receiver<Result<mcp::PruneReport, String>>>,
    /// The retention policy last applied from workspace settings (J47).
    retention: mcp::Retention,
    /// Whether the next prune result should be shown as a sentence (manual) or kept quiet (startup).
    prune_note_wanted: bool,
}

impl Default for Chat {
    fn default() -> Self {
        Self::new()
    }
}

/// Everything one frame's turn step needs from the shell, kept in one value so the call carries
/// no long parameter list (AGENTS.md §1.5).
pub(crate) struct ServeInput<'a> {
    /// The document session the batch edits.
    pub(crate) session: &'a mut Session,
    /// The interface language for notes.
    pub(crate) lang: Lang,
    /// The workshop material library for `materials` reads.
    pub(crate) workshop: &'a materials::Workshop,
    /// The running window's UI target snapshot when there is one.
    pub(crate) window: Option<&'a mcp::Window>,
    /// Where `ui_open` queues surfaces for the shell to open.
    pub(crate) surfaces: &'a mut Vec<mcp::Surface>,
    /// Where `ui_action` queues view operations for the shell.
    pub(crate) actions: &'a mut Vec<mcp::UiRequest>,
    /// The shell's picture port for `render_preview`, absent in a headless test.
    pub(crate) previewer: Option<&'a dyn mcp::Previewer>,
}

impl Chat {
    /// A panel with nothing said, nothing typed and no model connected.
    pub(crate) fn new() -> Self {
        Self {
            input: String::new(),
            conversation: Conversation::new(),
            backend: None,
            turn: None,
            scope: None,
            agent: None,
            model: None,
            consent: None,
            blocked: false,
            problem: None,
            session: new_session_id(),
            checklist: Vec::new(),
            step: None,
            started: None,
            field_focus: false,
            findings: Vec::new(),
            findings_revision: None,
            findings_view: FindingsView::default(),
            last_window_rect: None,
            last_field_rect: None,
            input_height: INPUT_DEFAULT_HEIGHT,
            last_input_handle_rect: None,
            last_input_zone_rect: None,
            activity: None,
            attachments: Vec::new(),
            attachment_notice: None,
            detail_open: false,
            configured_reply_limit: None,
            configured_token_warning: None,
            configured_cost_warning: None,
            active_token_warning: None,
            active_cost_warning: None,
            outcome: Outcome::Ready,
            last_status_rect: None,
            session_usage: mcp::Usage::default(),
            last_turn_usage: None,
            turns: 0,
            last_turn_calls: 0,
            last_elapsed: None,
            key_folder: None,
            idle_timeout: ui::settings::AssistantSettings::default().idle_timeout(),
            reasoning_open: std::collections::HashSet::new(),
            last_reasoning_rect: None,
            last_reasoning_offset: 0.0,
            at_bottom: true,
            scroll_offset: 0.0,
            max_scroll: 0.0,
            jump_to_latest: false,
            line_times: Vec::new(),
            last_prompt: None,
            session_store: None,
            project_path: None,
            saved: None,
            saved_error: None,
            recovered_notice: false,
            project_mismatch: None,
            turn_number: 0,
            turn_started_at: None,
            saved_turn_open: false,
            sessions_open: false,
            session_list: Vec::new(),
            session_search: String::new(),
            session_search_dirty: false,
            rename_session: None,
            confirm_delete_session: None,
            sessions_note: None,
            prune_rx: None,
            retention: mcp::Retention::default(),
            prune_note_wanted: false,
        }
    }

    /// The edit scope of the turn in flight, which is what makes a batch that arrives over the
    /// channel part of the message the person sent (ADR 0187, ADR 0230).
    pub(crate) fn scope(&self) -> Option<EditScope> {
        self.scope
    }

    /// Starts the agent process the workspace names, or lets it go.
    ///
    /// A process is started once per command and never per frame, and a command that was cleared
    /// ends its process. A backend this shell did not install — a test's script, a future adapter —
    /// is left alone: only a backend this panel created is the settings' to replace.
    ///
    /// With no channel open the panel installs nothing and says why: a process with no door to the
    /// document could talk and do nothing, which is worse than a sentence (ADR 0188).
    pub(crate) fn apply_agent(&mut self, command: Option<mcp::Program>, channel_open: bool) {
        self.blocked = command.is_some() && !channel_open;
        let wanted = command.filter(|_| channel_open);
        if wanted == self.agent {
            return;
        }
        // A turn in flight belongs to the process that is running it: the setting takes effect when
        // the message is finished, so nothing is cut in half.
        if self.turn.is_some() {
            return;
        }
        match wanted {
            Some(program) => {
                self.backend = Some(Box::new(mcp::Acp::new(program.clone())));
                self.agent = Some(program);
            }
            None => {
                if self.agent.take().is_some() {
                    self.backend = None;
                }
            }
        }
    }

    /// Installs the OpenAI-compatible backend the workspace names, or lets it go.
    ///
    /// Two ways to give the panel a model, one turn: an agent process owns the loop (ADR 0230) and
    /// this endpoint is the wire a cloud provider and a local server answer the same way (ADR 0189).
    /// The shell offers only one of them, so `None` here means "no process is configured" and not
    /// "forget what a test installed": a backend this shell did not create is left alone, exactly as
    /// [`Self::apply_agent`] leaves it.
    ///
    /// A turn in flight belongs to the backend that is running it, so the settings take effect when
    /// the message is finished. The key is not read here: it is the backend's to find when a message
    /// is sent, so no frame touches the file and a key written while the window runs is picked up by
    /// the next message (ADR 0189).
    pub(crate) fn apply_model(
        &mut self,
        wanted: Option<mcp::Endpoint>,
        key_folder: Option<std::path::PathBuf>,
        idle_timeout: std::time::Duration,
    ) {
        let same = match (&self.model, &wanted) {
            (Some(current), Some(next)) => current == next,
            // A backend this shell did not create is left alone.
            (None, None) => true,
            _ => false,
        };
        if (same && self.idle_timeout == idle_timeout) || self.turn.is_some() {
            return;
        }
        self.key_folder = key_folder.clone();
        self.idle_timeout = idle_timeout;
        self.backend = wanted.clone().map(|endpoint| {
            Box::new(
                mcp::OpenAi::with_session(endpoint, key_folder, self.session.clone()).with_idle_timeout(idle_timeout),
            ) as Box<dyn ChatBackend>
        });
        self.model = wanted;
    }

    /// Names the reason the workspace's model configuration cannot be used, or clears it.
    ///
    /// The settings page owns the rule and the shell reads it every frame, because the panel is what
    /// a person sees next: a message sent to a typed-but-unusable address answers the clause that is
    /// wrong instead of the generic "no model" sentence.
    pub(crate) fn apply_problem(&mut self, problem: Option<EndpointProblem>) {
        self.problem = problem;
    }

    /// Takes the optional limits from Settings -> Assistant; they apply to the next new turn (J46).
    pub(crate) fn apply_limits(&mut self, assistant: &ui::settings::AssistantSettings) {
        self.configured_reply_limit = assistant.turn_reply_limit;
        self.configured_token_warning = assistant.soft_token_limit;
        self.configured_cost_warning = assistant.soft_cost_limit;
        self.retention.days = assistant.session_retention_days;
        self.retention.max_count = assistant.session_max_count;
        self.retention.max_bytes = assistant.session_max_bytes;
        self.retention.active = self.saved.as_ref().map(|writer| writer.id().to_owned());
    }

    /// Hands this chat the shell's sidecar store and attaches it to the current document path (J47).
    pub(crate) fn apply_sessions(&mut self, store: mcp::SessionStore) {
        if self.session_store.as_ref() != Some(&store) {
            self.session_store = Some(store);
            self.refresh_sessions();
            self.session_search_dirty = true;
        }
    }

    /// Remembers the active document's saved path and keeps a project-named session following
    /// save-as/rename while it is not manually named (J47).
    pub(crate) fn set_project_path(&mut self, path: Option<&std::path::Path>) {
        let next = path.map(std::path::Path::to_path_buf);
        if self.project_path == next {
            return;
        }
        let previous_had_path = self.project_path.is_some();
        let was_unsaved = self.project_path.is_none();
        self.project_path = next;
        let binding = mcp::ProjectBinding::from_path(self.project_path.as_deref());
        let Some(writer) = self.saved.as_mut().filter(|writer| !writer.is_read_only()) else {
            return;
        };
        if let Some(old_name) = writer.meta.project.name.clone()
            && binding.name.as_deref().is_some_and(|name| name != old_name)
            && was_unsaved
        {
            let open_name = binding.name.clone().unwrap_or_default();
            self.project_mismatch = Some((old_name, open_name));
            return;
        }
        if writer.meta.project != binding && !(was_unsaved && writer.meta.project.name.is_some()) {
            if let Err(error) = writer.set_project(binding, mcp::sessions::now_millis()) {
                self.saved_error = Some(error.to_string());
            } else {
                self.project_mismatch = None;
                self.session_search_dirty = true;
            }
        }
        let _ = previous_had_path;
    }

    /// The localized current session name, if one is attached (J47).
    pub(crate) fn session_name(&self) -> Option<String> {
        self.saved.as_ref().map(|writer| writer.meta.display_name())
    }

    /// The open saved session's metadata, for tests and the shell's own checks (J47).
    #[cfg(test)]
    pub(crate) fn session(&self) -> &mcp::SessionMeta {
        &self.saved.as_ref().expect("a saved session").meta
    }

    /// Opens the saved-chat list for an offscreen shot or frame test (J47).
    #[cfg(test)]
    pub(crate) fn open_sessions_for_test(&mut self) {
        self.sessions_open = true;
        self.session_search_dirty = true;
    }

    /// Types a search string into the saved-chat list, for a headless frame test (J47).
    #[cfg(test)]
    pub(crate) fn search_sessions_for_test(&mut self, text: &str) {
        self.session_search = text.to_owned();
        self.session_search_dirty = true;
    }

    /// Whether the current session is open read-only because another window holds its lock (J47).
    pub(crate) fn session_locked(&self) -> bool {
        self.saved.as_ref().is_some_and(|writer| writer.is_read_only())
    }

    /// The backend identity stored with a turn (J47); endpoint URLs are sanitised.
    fn backend_info(&self) -> mcp::BackendInfo {
        if let Some(program) = &self.agent {
            mcp::BackendInfo::process(&program.program, &program.args)
        } else if let Some(endpoint) = &self.model {
            mcp::BackendInfo::endpoint(endpoint.base_url(), endpoint.model())
        } else {
            mcp::BackendInfo::none()
        }
    }

    /// Exact key values to redact from sidecar records, read from the key's two homes (J47).
    fn redactions(&self) -> Vec<String> {
        mcp::key(self.key_folder.as_deref()).map(|key| vec![key]).unwrap_or_default()
    }

    /// Refreshes the saved-chat list when the panel is open and the search or sidecars changed.
    pub(crate) fn refresh_sessions(&mut self) {
        let Some(store) = self.session_store.clone() else {
            self.session_list.clear();
            return;
        };
        let query = self.session_search.trim().to_owned();
        let rows = if query.is_empty() { store.list() } else { store.search(&query, false, 200) };
        self.session_list = rows.unwrap_or_else(|error| {
            self.saved_error = Some(error.to_string());
            Vec::new()
        });
        self.session_search_dirty = false;
    }

    /// Opens a saved session for viewing/continuation; refused while a turn is running (J47).
    pub(crate) fn open_saved_session(&mut self, id: &str, lang: Lang) -> bool {
        if self.is_busy() {
            self.note(Message::AssistantChatBusyOpen.text(lang).to_owned());
            return false;
        }
        let Some(store) = self.session_store.clone() else {
            return false;
        };
        let loaded = match store.load(id) {
            Ok(loaded) => loaded,
            Err(error) => {
                self.note(error.to_string());
                return false;
            }
        };
        let _ = self.sync_captured();
        let writer = match store.open_writer(id, self.redactions()) {
            Ok(writer) => writer,
            Err(mcp::StoreError::Locked(_)) => match store.open_read_only(id) {
                Ok(writer) => writer,
                Err(error) => {
                    self.note(error.to_string());
                    return false;
                }
            },
            Err(error) => {
                self.note(error.to_string());
                return false;
            }
        };
        self.saved = Some(writer);
        self.saved_error = None;
        self.recovered_notice = loaded.recovered_tail;
        self.project_mismatch = None;
        let saved_project = loaded.meta.project.name.clone();
        let open_project = mcp::ProjectBinding::from_path(self.project_path.as_deref()).name;
        if let (Some(saved), Some(open)) = (saved_project, open_project)
            && saved != open
        {
            self.project_mismatch = Some((saved, open));
        }
        let display = mcp::display_lines(&loaded.records);
        let lines: Vec<mcp::Line> = display
            .iter()
            .map(|line| mcp::Line {
                speaker: match line.speaker {
                    mcp::StoredSpeaker::Person => mcp::Speaker::Person,
                    mcp::StoredSpeaker::Agent => mcp::Speaker::Agent,
                    mcp::StoredSpeaker::Tool => mcp::Speaker::Tool,
                    mcp::StoredSpeaker::Note => mcp::Speaker::Note,
                    mcp::StoredSpeaker::Error => mcp::Speaker::Error,
                    mcp::StoredSpeaker::Reasoning => mcp::Speaker::Reasoning,
                },
                text: line.text.clone(),
            })
            .collect();
        let messages = mcp::wire_messages(&loaded.records);
        self.conversation.restore(lines, messages);
        self.line_times = display.iter().map(|line| line.at / 1000).collect();
        self.reasoning_open.clear();
        self.turn_number = loaded.meta.turns.saturating_add(1);
        self.turn_started_at = None;
        self.saved_turn_open = false;
        self.turns = loaded.meta.turns;
        self.session_usage = mcp::Usage {
            prompt_tokens: loaded.meta.usage.prompt_tokens,
            completion_tokens: loaded.meta.usage.completion_tokens,
            total_tokens: loaded.meta.usage.total_tokens,
            cached_tokens: loaded.meta.usage.cached_tokens,
            cost: match (loaded.meta.usage.cost_amount, loaded.meta.usage.cost_currency.clone()) {
                (Some(amount), Some(currency)) => Some(mcp::Cost { amount, currency }),
                _ => None,
            },
        };
        self.last_turn_usage = None;
        self.last_elapsed = None;
        self.outcome = Outcome::Ready;
        self.at_bottom = true;
        self.scroll_offset = 0.0;
        self.jump_to_latest = true;
        self.sessions_open = false;
        self.rename_session = None;
        self.confirm_delete_session = None;
        if self.saved.as_ref().is_some_and(|writer| !writer.is_read_only()) {
            let _ = store.set_last_active(id);
        }
        self.session_search_dirty = true;
        true
    }

    /// Restores the last active session on startup, without calling a model (J47).
    pub(crate) fn restore_last(&mut self, lang: Lang) {
        let Some(store) = self.session_store.clone() else {
            return;
        };
        let Some(id) = store.last_active_id() else {
            return;
        };
        if store.load(&id).is_ok() && self.open_saved_session(&id, lang) && self.saved.is_some() {
            self.sessions_note = Some(Message::AssistantChatRestored.text(lang).to_owned());
        }
    }

    /// Writes captured conversation events into the active sidecar writer (J47).
    fn sync_captured(&mut self) -> Result<(), String> {
        let captured = self.conversation.take_captured();
        let Some(writer) = self.saved.as_mut() else {
            return Ok(());
        };
        if writer.is_read_only() {
            return Ok(());
        }
        let turn = self.turn_number;
        for event in captured {
            writer.record_captured(turn, event).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Flushes pending streamed text once per second while a turn is open (J47).
    fn tick_sessions(&mut self) {
        let Some(writer) = self.saved.as_mut().filter(|writer| !writer.is_read_only()) else {
            return;
        };
        if let Err(error) = writer.tick(mcp::sessions::now_millis()) {
            self.saved_error = Some(error.to_string());
        }
    }

    /// Ensures a saved session exists and writes the open TurnStart record (J47).
    fn start_saved_turn(&mut self, session: &Session, text: &str, images: &[mcp::ImageAttachment], now: u64) {
        if self.saved.is_none() {
            let Some(store) = self.session_store.clone() else {
                return;
            };
            let project = mcp::ProjectBinding::from_path(self.project_path.as_deref());
            let meta = mcp::SessionMeta::new(mcp::sessions::new_session_id(), text, project, self.backend_info(), now);
            match store.create(meta, self.redactions()) {
                Ok(writer) => {
                    let id = writer.id().to_owned();
                    let _ = store.set_last_active(&id);
                    self.saved = Some(writer);
                    self.saved_error = None;
                }
                Err(error) => {
                    self.saved_error = Some(error.to_string());
                    return;
                }
            }
        }
        let backend = self.backend_info();
        let project = mcp::ProjectBinding::from_path(self.project_path.as_deref());
        let revision = Some(session.project().revision().get());
        let turn = self
            .saved
            .as_ref()
            .map_or(self.turn_number.saturating_add(1), |writer| writer.meta.turns.saturating_add(1));
        self.turn_number = turn;
        self.turn_started_at = Some(now);
        self.saved_turn_open = true;
        let attachments: Vec<mcp::AttachmentMeta> = images.iter().map(mcp::AttachmentMeta::of).collect();
        let Some(writer) = self.saved.as_mut() else {
            return;
        };
        if writer.is_read_only() {
            return;
        }
        if let Err(error) = writer.turn_start(
            turn,
            now,
            mcp::TurnStart { text: text.to_owned(), attachments, backend, project, revision },
        ) {
            self.saved_error = Some(error.to_string());
        }
    }

    /// Writes the TurnEnd record for the open turn and closes it (J47).
    fn finish_saved_turn(&mut self, outcome: &str, usage: &mcp::Usage) {
        let _ = self.sync_captured();
        if !self.saved_turn_open {
            return;
        }
        self.saved_turn_open = false;
        let duration_ms =
            self.turn_started_at.take().map(|started| mcp::sessions::now_millis().saturating_sub(started)).unwrap_or(0);
        let calls = self.last_turn_calls;
        let stored = mcp::StoredUsage::from_usage(usage);
        if let Some(writer) = self.saved.as_mut().filter(|writer| !writer.is_read_only())
            && let Err(error) =
                writer.turn_end(self.turn_number, mcp::sessions::now_millis(), outcome, duration_ms, calls, stored)
        {
            self.saved_error = Some(error.to_string());
        }
        self.session_search_dirty = true;
    }

    /// Renames the active session manually (or clears the manual name), through its live writer.
    pub(crate) fn rename_active(&mut self, name: Option<&str>) {
        if let Some(writer) = self.saved.as_mut().filter(|writer| !writer.is_read_only()) {
            if let Err(error) = writer.rename(name, mcp::sessions::now_millis()) {
                self.saved_error = Some(error.to_string());
            }
            self.session_search_dirty = true;
        }
    }

    /// Pins or unpins any saved session (J47).
    pub(crate) fn set_session_pinned(&mut self, id: &str, pinned: bool) {
        let now = mcp::sessions::now_millis();
        if self.saved.as_ref().is_some_and(|writer| writer.id() == id && !writer.is_read_only()) {
            if let Some(writer) = self.saved.as_mut()
                && let Err(error) = writer.set_pinned(pinned, now)
            {
                self.saved_error = Some(error.to_string());
            }
        } else if let Some(store) = self.session_store.clone()
            && let Err(error) = store.set_pinned(id, pinned)
        {
            self.saved_error = Some(error.to_string());
        }
        self.session_search_dirty = true;
    }

    /// Deletes a saved session; deleting the current idle chat clears the panel to a new chat (J47).
    pub(crate) fn delete_session(&mut self, id: &str, lang: Lang) -> bool {
        let current = self.saved.as_ref().is_some_and(|writer| writer.id() == id);
        if current && self.is_busy() {
            self.sessions_note = Some(Message::AssistantChatDeleteBusy.text(lang).to_owned());
            return false;
        }
        let Some(store) = self.session_store.clone() else {
            return false;
        };
        if current {
            let _ = self.sync_captured();
            self.saved = None;
            self.saved_turn_open = false;
            let _ = store.set_last_active("");
        }
        match store.delete(id) {
            Ok(()) => {
                self.sessions_note = Some(Message::AssistantChatDeleteDone.text(lang).to_owned());
                if current {
                    self.reset_after_current_delete();
                }
                self.session_search_dirty = true;
                true
            }
            Err(error) => {
                self.saved_error = Some(error.to_string());
                false
            }
        }
    }

    fn reset_after_current_delete(&mut self) {
        self.conversation.clear();
        self.input.clear();
        self.checklist.clear();
        self.step = None;
        self.started = None;
        self.attachments.clear();
        self.attachment_notice = None;
        self.session_usage = mcp::Usage::default();
        self.last_turn_usage = None;
        self.turns = 0;
        self.last_turn_calls = 0;
        self.last_elapsed = None;
        self.reasoning_open.clear();
        self.line_times.clear();
        self.last_prompt = None;
        self.turn_number = 0;
        self.turn_started_at = None;
        self.saved_turn_open = false;
        self.outcome = Outcome::Ready;
        self.project_mismatch = None;
        self.recovered_notice = false;
        self.sessions_open = true;
        self.session_search_dirty = true;
    }

    /// Spawns the startup background prune without leaving a result sentence in Settings (J47).
    pub(crate) fn start_startup_prune(&mut self) {
        self.prune_note_wanted = false;
        self.spawn_prune();
    }

    /// Spawns a background prune with the workspace's retention policy (J47).
    pub(crate) fn start_prune(&mut self) {
        self.prune_note_wanted = true;
        self.spawn_prune();
    }

    fn spawn_prune(&mut self) {
        let Some(store) = self.session_store.clone() else {
            return;
        };
        let mut policy = self.retention.clone();
        policy.active = self.saved.as_ref().map(|writer| writer.id().to_owned());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = store.prune(&policy, mcp::sessions::now_millis()).map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
        self.prune_rx = Some(rx);
    }

    /// Polls a background prune once per frame and keeps its sentence (J47).
    pub(crate) fn poll_prune(&mut self, lang: Lang) {
        let Some(rx) = &self.prune_rx else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the prune worker stopped".to_owned()),
        };
        self.prune_rx = None;
        match result {
            Ok(report) => {
                if self.prune_note_wanted || report.pinned_exceeds {
                    let mut sentence = Message::AssistantSessionsPruneDone.with(
                        lang,
                        [report.removed.to_string(), report.kept.to_string(), report.kept_pinned.to_string()],
                    );
                    if report.pinned_exceeds {
                        sentence.push_str(" · ");
                        sentence.push_str(Message::AssistantSessionsPinnedExceeds.text(lang));
                    }
                    self.sessions_note = Some(sentence);
                }
                self.session_search_dirty = true;
            }
            Err(error) => self.saved_error = Some(error),
        }
    }

    /// The last sessions sentence for Settings (J47).
    pub(crate) fn sessions_note(&self) -> Option<&str> {
        self.sessions_note.as_deref().or(self.saved_error.as_deref())
    }

    /// Renames any saved session; the active one goes through its live writer (J47).
    pub(crate) fn rename_session_by_id(&mut self, id: &str, name: Option<&str>) {
        if self.saved.as_ref().is_some_and(|writer| writer.id() == id) {
            self.rename_active(name);
            return;
        }
        if let Some(store) = self.session_store.clone() {
            match store.rename(id, name) {
                Ok(_) => {
                    self.session_search_dirty = true;
                    self.saved_error = None;
                }
                Err(error) => self.saved_error = Some(error.to_string()),
            }
        }
    }

    /// Draws the inline saved-chat list, search, inline rename and delete confirmation (J47).
    fn sessions_panel(&mut self, ui: &mut Ui, lang: Lang, action: &mut ChatAction) {
        if !self.sessions_open {
            return;
        }
        if self.rename_session.is_some() || self.confirm_delete_session.is_some() {
            let escape = ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if escape {
                self.rename_session = None;
                self.confirm_delete_session = None;
                ui.ctx().request_repaint();
                return;
            }
        }
        ui.add_space(theme::STEP);
        let mut open_id: Option<String> = None;
        let mut pinned: Option<(String, bool)> = None;
        let mut begin_rename: Option<(String, String)> = None;
        let mut commit_rename: Option<(String, String)> = None;
        let mut cancel_rename = false;
        let mut ask_delete: Option<String> = None;
        let mut confirm_delete: Option<String> = None;
        let mut cancel_delete = false;
        egui::Frame::new()
            .fill(theme::control(ui))
            .stroke(egui::Stroke::new(1.0, theme::line(ui)))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS))
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let search_changed = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.session_search)
                            .hint_text(Message::AssistantChatSearch.text(lang))
                            .desired_width(ui.available_width()),
                    )
                    .on_hover_text(Message::AssistantChatSearchHint.text(lang))
                    .changed();
                if search_changed {
                    self.session_search_dirty = true;
                }
                if self.session_search_dirty {
                    self.refresh_sessions();
                }
                let list = self.session_list.clone();
                if list.is_empty() {
                    let sentence = if self.session_search.trim().is_empty() {
                        Message::AssistantChatEmpty.text(lang).to_owned()
                    } else {
                        Message::AssistantChatNoMatch.text(lang).to_owned()
                    };
                    ui.label(RichText::new(sentence).small().color(theme::text_dim(ui)));
                    return;
                }
                let mut rename = self.rename_session.take();
                egui::ScrollArea::vertical()
                    .id_salt("assistant_sessions_scroll")
                    .max_height(220.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for row in &list {
                            let current = self.saved.as_ref().is_some_and(|writer| writer.id() == row.id);
                            if self.confirm_delete_session.as_deref() == Some(row.id.as_str()) {
                                ui.label(
                                    RichText::new(
                                        Message::AssistantChatDeleteTitle.with(lang, [row.display_name.clone()]),
                                    )
                                    .strong(),
                                );
                                ui.label(
                                    RichText::new(Message::AssistantChatDeleteBody.text(lang))
                                        .small()
                                        .color(theme::text_dim(ui)),
                                );
                                ui.horizontal(|ui| {
                                    let busy = current && self.is_busy();
                                    let button = ui.add_enabled(
                                        !busy,
                                        egui::Button::new(Message::AssistantChatDeleteConfirm.text(lang)),
                                    );
                                    let button = if busy {
                                        button.on_disabled_hover_text(Message::AssistantChatDeleteBusy.text(lang))
                                    } else {
                                        button
                                    };
                                    if button.clicked() {
                                        confirm_delete = Some(row.id.clone());
                                    }
                                    if ui.button(Message::AssistantSessionsPruneCancel.text(lang)).clicked() {
                                        cancel_delete = true;
                                    }
                                });
                                ui.separator();
                                continue;
                            }
                            if rename.as_ref().is_some_and(|(id, _)| id == &row.id) {
                                let Some((rid, mut draft)) = rename.clone() else { continue };
                                let mut done: Option<bool> = None;
                                ui.horizontal(|ui| {
                                    let response = ui.add(
                                        egui::TextEdit::singleline(&mut draft)
                                            .hint_text(Message::AssistantChatRenameField.text(lang))
                                            .desired_width((ui.available_width() - 120.0).max(80.0)),
                                    );
                                    response.request_focus();
                                    let enter = ui.input(|input| {
                                        input.events.iter().any(|event| {
                                            matches!(
                                                event,
                                                egui::Event::Key { key: egui::Key::Enter, pressed: true, .. }
                                            )
                                        })
                                    });
                                    let escape = ui.input(|input| {
                                        input.events.iter().any(|event| {
                                            matches!(
                                                event,
                                                egui::Event::Key { key: egui::Key::Escape, pressed: true, .. }
                                            )
                                        })
                                    });
                                    let ok = ui.button(Message::Done.text(lang)).clicked();
                                    let cancel = ui.button(Message::AssistantSessionsPruneCancel.text(lang)).clicked();
                                    if enter || ok {
                                        done = Some(true);
                                    } else if escape || cancel {
                                        done = Some(false);
                                    }
                                });
                                if done == Some(true) {
                                    commit_rename = Some((rid, draft));
                                    rename = None;
                                } else if done == Some(false) {
                                    cancel_rename = true;
                                    rename = None;
                                } else {
                                    rename = Some((rid, draft));
                                }
                                ui.label(
                                    RichText::new(Message::AssistantChatRenameHint.text(lang))
                                        .small()
                                        .color(theme::text_dim(ui)),
                                );
                                ui.separator();
                                continue;
                            }
                            ui.horizontal(|ui| {
                                let pin_label =
                                    if row.pinned { Message::AssistantChatUnpin } else { Message::AssistantChatPin };
                                let pin = ui::icons::icon_button_sized(
                                    ui,
                                    ui::icons::actions::PIN,
                                    20.0,
                                    ui::icons::ICON_POINT_SIZE,
                                    pin_label.text(lang),
                                    true,
                                    row.pinned,
                                );
                                if pin.clicked() {
                                    pinned = Some((row.id.clone(), !row.pinned));
                                }
                                let title = if current {
                                    format!("{} · {}", row.display_name, Message::AssistantChatCurrent.text(lang))
                                } else {
                                    row.display_name.clone()
                                };
                                let row_response = ui
                                    .add_enabled(
                                        !self.is_busy() || current,
                                        egui::Button::new(RichText::new(title).strong()).frame(false),
                                    )
                                    .on_hover_text(format!(
                                        "{} · {} · {} · {}",
                                        row.id,
                                        mcp::sessions::timestamp_of(row.last_activity_at),
                                        if row.model.is_empty() { "—" } else { &row.model },
                                        row.turns
                                    ));
                                if row_response.clicked() && !current {
                                    open_id = Some(row.id.clone());
                                }
                                if !current && self.is_busy() {
                                    let _ =
                                        row_response.on_disabled_hover_text(Message::AssistantChatBusyOpen.text(lang));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if self.is_busy() && current {
                                        // Delete of the current busy chat is disabled with a reason.
                                    } else if ui.small_button(Message::AssistantChatDelete.text(lang)).clicked() {
                                        ask_delete = Some(row.id.clone());
                                    }
                                    if (!self.session_locked() || !current)
                                        && ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(Message::AssistantChatRename.text(lang)).small(),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                    {
                                        begin_rename = Some((row.id.clone(), row.display_name.clone()));
                                    }
                                });
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {}",
                                    mcp::sessions::timestamp_of(row.last_activity_at),
                                    row.project_name.as_deref().unwrap_or("—"),
                                    if row.model.is_empty() { "—" } else { &row.model }
                                ))
                                .small()
                                .color(theme::text_dim(ui)),
                            );
                            ui.separator();
                        }
                    });
                if !cancel_rename && commit_rename.is_none() {
                    self.rename_session = rename;
                }
            });
        if let Some((id, pinned)) = pinned {
            self.set_session_pinned(&id, pinned);
        }
        if let Some((id, name)) = begin_rename {
            self.rename_session = Some((id, name));
            self.confirm_delete_session = None;
        }
        if let Some((id, name)) = commit_rename {
            let trimmed = name.trim();
            self.rename_session_by_id(&id, (!trimmed.is_empty()).then_some(trimmed));
            self.rename_session = None;
        }
        if cancel_rename {
            self.rename_session = None;
        }
        if let Some(id) = ask_delete {
            self.confirm_delete_session = Some(id);
            self.rename_session = None;
        }
        if let Some(id) = confirm_delete {
            self.delete_session(&id, lang);
            self.confirm_delete_session = None;
        }
        if cancel_delete {
            self.confirm_delete_session = None;
        }
        if let Some(id) = open_id {
            *action = ChatAction::OpenSession(id);
        }
        if let Some(note) = self.sessions_note() {
            ui.label(RichText::new(note.to_owned()).small().color(theme::text_dim(ui)));
        }
        ui.add_space(theme::STEP);
    }

    /// Small notices about the current saved session (J47).
    fn session_notices(&self, ui: &mut Ui, lang: Lang) {
        if self.session_locked() {
            ui.label(RichText::new(Message::AssistantChatLocked.text(lang)).small().color(theme::warn(ui)));
        }
        if let Some((saved, open)) = &self.project_mismatch {
            ui.label(
                RichText::new(Message::AssistantChatProjectMismatch.with(lang, [saved.clone(), open.clone()]))
                    .small()
                    .color(theme::warn(ui)),
            );
        }
        if self.recovered_notice {
            ui.label(RichText::new(Message::AssistantChatRecovered.text(lang)).small().color(theme::warn(ui)));
        }
        if let Some(error) = &self.saved_error {
            ui.label(
                RichText::new(Message::AssistantChatSaveError.with(lang, [error.clone()]))
                    .small()
                    .color(theme::warn(ui)),
            );
        }
    }

    /// Whether the panel is asking an endpoint rather than a process, which the shell asks before it
    /// names the key's homes: a process brings its own credentials.
    pub(crate) fn asks_an_endpoint(&self) -> bool {
        self.model.is_some()
    }

    /// The endpoint a message would leave for and that the person has not agreed to yet.
    ///
    /// It is asked before the message is dispatched, so a workspace with an endpoint still sends
    /// nothing until somebody says yes (ADR 0189). The consent list is the workspace's, so it is the
    /// shell that holds it and this panel only reports which endpoint its backend asks.
    pub(crate) fn unconsented(&self, assistant: &ui::settings::AssistantSettings) -> Option<String> {
        let endpoint = self.model.as_ref()?.base_url().trim();
        (!assistant.consents(endpoint)).then(|| endpoint.to_owned())
    }

    /// Holds the typed message back until the person answers the question the panel is drawing.
    pub(crate) fn request_consent(&mut self, endpoint: String) {
        self.consent = Some(endpoint);
    }

    /// The endpoint waiting for an answer, which the panel draws as one card above the field.
    pub(crate) fn consent_pending(&self) -> Option<&str> {
        self.consent.as_deref()
    }

    /// The endpoint the person just allowed, taken so one click cannot allow twice.
    pub(crate) fn take_consent(&mut self) -> Option<String> {
        self.consent.take()
    }

    /// The person said not now: the message stays in the field and nothing leaves.
    pub(crate) fn clear_consent(&mut self) {
        self.consent = None;
    }

    /// Says one line of the shell's own voice in the conversation, before any turn has begun.
    ///
    /// It is how a message that cannot be sent is answered: the missing key is a sentence a person
    /// reads in the panel they typed in, not a modal and not silence.
    pub(crate) fn note(&mut self, text: String) {
        self.conversation.push(Speaker::Note, text);
        if let Err(error) = self.sync_captured() {
            self.saved_error = Some(error);
        }
    }

    /// The findings the panel last read, in the report's own order.
    #[cfg(test)]
    pub(crate) fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Replaces the derived list with a fixture for headless UI tests, pinned to `revision`.
    #[cfg(test)]
    pub(crate) fn set_findings_for_test(&mut self, findings: Vec<Finding>, revision: u64) {
        self.findings = findings;
        self.findings_revision = Some(revision);
        self.findings_view = FindingsView::default();
    }

    /// Opens the findings panel for a headless screenshot.
    #[cfg(test)]
    pub(crate) fn open_findings_for_test(&mut self) {
        self.findings_view.open = true;
    }

    /// Whether the findings panel is visible, for headless tests.
    #[cfg(test)]
    pub(crate) fn findings_open(&self) -> bool {
        self.findings_view.open
    }

    /// The findings panel's rectangle last frame.
    #[cfg(test)]
    pub(crate) fn findings_panel_rect(&self) -> Option<egui::Rect> {
        self.findings_view.last_panel_rect
    }

    /// The findings scroll area's rectangle last frame.
    #[cfg(test)]
    pub(crate) fn findings_scroll_rect(&self) -> Option<egui::Rect> {
        self.findings_view.last_scroll_rect
    }

    /// The expanded reasoning block's inner scroll rectangle last frame (U246).
    #[cfg(test)]
    pub(crate) fn reasoning_scroll_rect(&self) -> Option<egui::Rect> {
        self.last_reasoning_rect
    }

    /// The expanded reasoning block's inner scroll offset last frame (U246).
    #[cfg(test)]
    pub(crate) const fn reasoning_scroll_offset(&self) -> f32 {
        self.last_reasoning_offset
    }

    /// The transcript's scroll offset last frame, for offset-stability checks (U246).
    #[cfg(test)]
    pub(crate) const fn scroll_offset(&self) -> f32 {
        self.scroll_offset
    }

    /// Expands one reasoning block for a headless screenshot or test (U246).
    #[cfg(test)]
    pub(crate) fn expand_reasoning_for_test(&mut self, index: usize) {
        self.reasoning_open.insert(index);
    }

    /// Sets the checklist for a headless layout test (U247).
    #[cfg(test)]
    pub(crate) fn set_checklist_for_test(&mut self, items: Vec<String>) {
        self.checklist = items;
    }

    /// The header button's label, so a test presses the same counts a person reads.
    pub(crate) fn findings_button_text(&self, lang: Lang) -> String {
        findings_button_text(&self.findings, lang)
    }

    /// Whether a turn is actually running; a paused turn is not busy until Continue.
    pub(crate) fn is_busy(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| !turn.is_paused())
    }

    /// Whether a turn is paused and offers Continue (J46, J59).
    pub(crate) fn is_paused(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.is_paused())
    }

    /// Whether a turn is paused at its configured reply limit and offers Continue (J46).
    #[cfg(test)]
    pub(crate) fn is_paused_at_limit(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.is_paused_at_limit())
    }

    /// Whether a turn is paused after repeated output-token truncations (J59).
    #[cfg(test)]
    pub(crate) fn is_paused_at_output_limit(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.is_paused_at_output_limit())
    }

    /// Whether a turn is paused; a test reads this after a limited turn stops.
    #[cfg(test)]
    pub(crate) fn turn_calls(&self) -> u32 {
        self.turn.as_ref().map_or(self.last_turn_calls, Turn::calls)
    }

    /// Asks for the caret in the field the next time the panel draws.
    ///
    /// Opening the panel is opening a field: the shell calls this from the one act that shows it, so
    /// the first key a person types is the message and not a viewport shortcut (X122).
    pub(crate) fn focus_field(&mut self) {
        self.field_focus = true;
    }

    /// Fills the message field with `text` as the assistant's `ui_action` asks (J37).
    pub(crate) fn set_input(&mut self, text: String) {
        self.input = text;
    }

    /// Attaches one image to the next message, enforcing the per-message count (J38).
    pub(crate) fn attach(&mut self, image: mcp::ImageAttachment) -> Result<(), mcp::AttachmentError> {
        if self.attachments.len() >= mcp::MAX_ATTACHMENTS {
            return Err(mcp::AttachmentError::TooMany);
        }
        self.attachments.push(image);
        self.attachment_notice = None;
        Ok(())
    }

    /// Shows the sentence that refused the last attach under the attachment chips (J38).
    pub(crate) fn refuse_attachment(&mut self, sentence: String) {
        self.attachment_notice = Some(sentence);
    }

    /// The images waiting to be sent with the next message.
    #[cfg(test)]
    pub(crate) fn attachments(&self) -> &[mcp::ImageAttachment] {
        &self.attachments
    }

    /// Clears the attachment chips and notice, which closing the panel or a sent message does.
    pub(crate) fn forget_attachments(&mut self) {
        self.attachments.clear();
        self.attachment_notice = None;
    }

    /// Clears the conversation and starts a new chat session (J39).
    ///
    /// Refused while a turn is in flight: clearing under an answer would leave its edits half
    /// accounted for. The workspace settings, backend choice and document are untouched; the
    /// conversation, brief, checklist, input, attachments, consent card, usage and session id are
    /// reset, and a shell-owned backend is rebuilt so the next message starts a fresh session.
    pub(crate) fn clear_session(&mut self) -> bool {
        if self.is_busy() {
            return false;
        }
        if self.saved_turn_open {
            let usage = self.last_turn_usage.clone().unwrap_or_default();
            self.finish_saved_turn("stopped", &usage);
        }
        let _ = self.sync_captured();
        if let Some(store) = self.session_store.clone() {
            let _ = store.set_last_active("");
        }
        self.saved = None;
        self.saved_turn_open = false;
        self.turn_number = 0;
        self.turn_started_at = None;
        self.project_mismatch = None;
        self.recovered_notice = false;
        self.sessions_note = None;
        self.session_search_dirty = true;
        self.turn = None;
        self.scope = None;
        self.conversation.clear();
        self.input.clear();
        self.input_height = INPUT_DEFAULT_HEIGHT;
        self.checklist.clear();
        self.step = None;
        self.started = None;
        self.consent = None;
        self.attachments.clear();
        self.attachment_notice = None;
        self.session_usage = mcp::Usage::default();
        self.last_turn_usage = None;
        self.turns = 0;
        self.last_turn_calls = 0;
        self.last_elapsed = None;
        self.reasoning_open.clear();
        self.last_reasoning_rect = None;
        self.last_reasoning_offset = 0.0;
        self.at_bottom = true;
        self.scroll_offset = 0.0;
        self.max_scroll = 0.0;
        self.jump_to_latest = false;
        self.line_times.clear();
        self.last_prompt = None;
        self.findings_view = FindingsView::default();
        self.detail_open = false;
        self.active_token_warning = None;
        self.active_cost_warning = None;
        self.outcome = Outcome::Ready;
        self.session = new_session_id();
        if let Some(endpoint) = self.model.clone() {
            self.backend = Some(Box::new(
                mcp::OpenAi::with_session(endpoint, self.key_folder.clone(), self.session.clone())
                    .with_idle_timeout(self.idle_timeout),
            ) as Box<dyn ChatBackend>);
        } else if let Some(program) = self.agent.clone() {
            self.backend = Some(Box::new(mcp::Acp::new(program)) as Box<dyn ChatBackend>);
        }
        self.field_focus = true;
        true
    }

    /// The token usage accumulated over this session (J39).
    #[cfg(test)]
    pub(crate) fn session_usage(&self) -> mcp::Usage {
        self.session_usage.clone()
    }

    /// How many turns this session has completed.
    #[cfg(test)]
    pub(crate) const fn turns(&self) -> u32 {
        self.turns
    }

    /// This chat's stable session id, for tests of clearing (J39).
    #[cfg(test)]
    pub(crate) fn session_id(&self) -> &str {
        &self.session
    }

    /// The lines the expanded turn-detail panel draws, in the interface's language (J39, J46).
    pub(crate) fn info_lines(&self, lang: Lang) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(program) = &self.agent {
            let mut words = program.program.clone();
            for arg in &program.args {
                words.push(' ');
                words.push_str(arg);
            }
            lines.push(Message::AssistantInfoProcess.with(lang, [words]));
        } else if let Some(endpoint) = &self.model {
            lines.push(
                Message::AssistantInfoEndpoint
                    .with(lang, [endpoint.base_url().to_owned(), endpoint.model().to_owned()]),
            );
        } else {
            lines.push(Message::AssistantInfoNone.text(lang).to_owned());
        }
        if self.backend.is_none() {
            if self.blocked {
                lines.push(Message::AssistantNoChannel.text(lang).to_owned());
            } else if let Some(problem) = self.problem {
                lines.push(Message::AssistantProblemFix.with(lang, [problem.sentence(lang)]));
            } else {
                lines.push(Message::AssistantNotConfigured.text(lang).to_owned());
            }
        }
        let elapsed = self.last_elapsed.map_or_else(|| "—".to_owned(), |elapsed| elapsed.as_secs().to_string());
        lines.push(Message::AssistantInfoCounts.with(
            lang,
            [
                self.conversation.lines().len().to_string(),
                self.turns.to_string(),
                self.last_turn_calls.to_string(),
                elapsed,
            ],
        ));
        let turn_usage = self.turn.as_ref().map(Turn::usage).or_else(|| self.last_turn_usage.clone());
        if let Some(usage) = &turn_usage {
            lines.push(Message::AssistantDetailsTurnUsage.with(lang, usage_numbers(usage)));
        }
        let session = self.session_usage_total();
        if session.is_empty() {
            lines.push(Message::AssistantInfoNoUsage.text(lang).to_owned());
        } else {
            lines.push(Message::AssistantDetailsSessionUsage.with(lang, usage_numbers(&session)));
        }
        let turn_cost = turn_usage.as_ref().and_then(|usage| usage.cost.as_ref()).filter(|cost| cost.is_valid());
        let session_cost = session.cost.as_ref().filter(|cost| cost.is_valid());
        if let Some(cost) = turn_cost {
            lines.push(Message::AssistantDetailsTurnCost.with(lang, [format_cost(cost)]));
        }
        if let Some(cost) = session_cost {
            lines.push(Message::AssistantDetailsSessionCost.with(lang, [format_cost(cost)]));
        }
        if turn_cost.is_none() && session_cost.is_none() {
            lines.push(Message::AssistantDetailsCostNone.text(lang).to_owned());
        }
        let step = self.step.as_deref().or_else(|| self.turn.as_ref().and_then(Turn::current));
        if let Some(step) = step {
            lines.push(Message::AssistantWorkingStep.with(lang, [step.to_owned()]));
        }
        if !self.checklist.is_empty() {
            lines.push(Message::AssistantChecklist.text(lang).to_owned());
            for item in &self.checklist {
                lines.push(format!("· {item}"));
            }
        }
        if !self.conversation.lines().iter().any(|line| line.speaker == Speaker::Reasoning) {
            lines.push(Message::AssistantReasoningNone.text(lang).to_owned());
        }
        lines.push(Message::AssistantInfoSession.with(lang, [self.session.clone()]));
        lines
    }

    /// The session tokens shown in the strip: completed turns plus the turn currently in flight.
    fn session_usage_total(&self) -> mcp::Usage {
        let mut total = self.session_usage.clone();
        if let Some(turn) = &self.turn {
            total.accumulate(turn.usage());
        }
        total
    }

    /// The live state the compact status strip displays (J46).
    fn turn_state(&self) -> TurnState {
        if self.backend.is_none() {
            return TurnState::NoModel;
        }
        if let Some(turn) = &self.turn {
            if turn.is_paused_at_limit() {
                return TurnState::Limit(turn.limit().unwrap_or(0));
            }
            if turn.is_paused_at_output_limit() {
                return TurnState::OutputLimit;
            }
            if turn.is_stopped() {
                return TurnState::Stopped;
            }
            if turn.is_thinking() {
                return TurnState::Thinking;
            }
            if turn.is_asking() {
                return TurnState::Waiting;
            }
            if turn.calls() == 0 {
                return TurnState::Waiting;
            }
            return TurnState::Executing;
        }
        match self.outcome {
            Outcome::Stopped => TurnState::Stopped,
            Outcome::Error => {
                let idle = self
                    .conversation
                    .lines()
                    .iter()
                    .rev()
                    .find(|line| line.speaker == Speaker::Error)
                    .is_some_and(|line| line.text.contains("idle timeout"));
                if idle { TurnState::IdleTimeout } else { TurnState::Error }
            }
            Outcome::Ready | Outcome::Done => TurnState::Ready,
        }
    }

    /// A soft threshold warning for the current turn, when reported usage/cost reached it (J46).
    fn threshold_warning(&self, lang: Lang) -> Option<String> {
        let turn = self.turn.as_ref()?;
        let usage = turn.usage();
        if let Some(limit) = self.active_token_warning
            && usage.total().is_some_and(|tokens| tokens >= limit)
        {
            return Some(
                Message::AssistantStatusWarning
                    .with(lang, [Message::AssistantMetricTokens.text(lang).to_owned(), limit.to_string()]),
            );
        }
        if let Some(limit) = self.active_cost_warning
            && let Some(cost) = usage.cost.as_ref().filter(|cost| cost.is_valid())
            && cost.amount >= limit
        {
            return Some(
                Message::AssistantStatusWarning
                    .with(lang, [Message::AssistantMetricCost.text(lang).to_owned(), format!("{limit:.2}")]),
            );
        }
        None
    }

    /// The compact one-line summary of the turn status strip (J46).
    fn status_summary(&self, state: TurnState, lang: Lang) -> String {
        let word = match state {
            TurnState::NoModel => Message::AssistantInfoNone.text(lang).to_owned(),
            TurnState::Ready => Message::AssistantStatusReady.text(lang).to_owned(),
            TurnState::Thinking => Message::AssistantStatusThinking.text(lang).to_owned(),
            TurnState::Waiting => Message::AssistantStatusWaiting.text(lang).to_owned(),
            TurnState::Executing => {
                let step = self
                    .step
                    .clone()
                    .or_else(|| self.turn.as_ref().and_then(|turn| turn.current().map(str::to_owned)))
                    .unwrap_or_else(|| "…".to_owned());
                Message::AssistantStatusExecuting.with(lang, [step])
            }
            TurnState::Stopped => Message::AssistantStatusStopped.text(lang).to_owned(),
            TurnState::Error => Message::AssistantStatusError.text(lang).to_owned(),
            TurnState::IdleTimeout => Message::AssistantStatusIdleTimeout.text(lang).to_owned(),
            TurnState::Limit(limit) => Message::AssistantStatusLimit.with(lang, [limit.to_string()]),
            TurnState::OutputLimit => Message::AssistantStatusOutputLimit.text(lang).to_owned(),
        };
        let mut parts = vec![word];
        if let Some(seconds) = self
            .started
            .filter(|_| self.turn.is_some())
            .map(|started| started.elapsed().as_secs())
            .or_else(|| self.last_elapsed.map(|elapsed| elapsed.as_secs()))
        {
            parts.push(format!("{seconds} s"));
        }
        let replies = self.turn.as_ref().map(Turn::calls).unwrap_or(self.last_turn_calls);
        if replies > 0 || matches!(state, TurnState::Thinking | TurnState::Waiting | TurnState::Executing) {
            parts.push(Message::AssistantStatusReplies.with(lang, [replies.to_string()]));
        }
        let turn_usage = self.turn.as_ref().map(Turn::usage).or_else(|| self.last_turn_usage.clone());
        let session = self.session_usage_total();
        let has_tokens = turn_usage.as_ref().is_some_and(|usage| {
            usage.prompt_tokens.is_some()
                || usage.completion_tokens.is_some()
                || usage.total_tokens.is_some()
                || usage.cached_tokens.is_some()
        }) || session.prompt_tokens.is_some()
            || session.completion_tokens.is_some()
            || session.total_tokens.is_some()
            || session.cached_tokens.is_some();
        if has_tokens {
            let turn_total =
                turn_usage.as_ref().and_then(mcp::Usage::total).map_or_else(|| "—".to_owned(), |n| n.to_string());
            let session_total = session.total().map_or_else(|| "—".to_owned(), |n| n.to_string());
            parts.push(Message::AssistantStatusTokens.with(lang, [turn_total, session_total]));
        }
        let cost = turn_usage
            .as_ref()
            .and_then(|usage| usage.cost.as_ref())
            .or(session.cost.as_ref())
            .filter(|cost| cost.is_valid());
        if let Some(cost) = cost {
            parts.push(Message::AssistantStatusCost.with(lang, [format_cost(cost)]));
        }
        parts.join(" · ")
    }

    /// The state word's ink in the strip, never colour alone because the word is always drawn.
    fn status_ink(ui: &Ui, state: TurnState) -> egui::Color32 {
        match state {
            TurnState::NoModel | TurnState::Stopped => theme::warn(ui),
            TurnState::Error | TurnState::IdleTimeout => theme::danger(ui),
            TurnState::Limit(_) | TurnState::OutputLimit => theme::warn(ui),
            TurnState::Thinking | TurnState::Waiting | TurnState::Executing => theme::accent(ui),
            TurnState::Ready => theme::text_dim(ui),
        }
    }

    /// Names the assistant's last UI action in the panel while its highlight is live (J37).
    pub(crate) fn set_activity(&mut self, activity: Option<String>) {
        self.activity = activity;
    }

    /// The rectangle the panel drew last frame, when it was open.
    pub(crate) const fn last_window_rect(&self) -> Option<egui::Rect> {
        self.last_window_rect
    }

    /// The rectangle the message field drew last frame.
    pub(crate) const fn last_field_rect(&self) -> Option<egui::Rect> {
        self.last_field_rect
    }

    /// The chosen height of the message field, in points (U247).
    #[cfg(test)]
    pub(crate) const fn input_height(&self) -> f32 {
        self.input_height
    }

    /// The resize handle's rectangle last frame (U247).
    #[cfg(test)]
    pub(crate) const fn last_input_handle_rect(&self) -> Option<egui::Rect> {
        self.last_input_handle_rect
    }

    /// The framed input zone's rectangle last frame (U247).
    #[cfg(test)]
    pub(crate) const fn last_input_zone_rect(&self) -> Option<egui::Rect> {
        self.last_input_zone_rect
    }

    /// Re-reads the rules when the document has moved since the last look.
    ///
    /// The pass is a derivation and costs a walk of the tree and a pair of boxes per part, so it runs
    /// once per revision and never per frame. Closing the panel keeps the list, like the
    /// conversation, and reopening on the same revision shows it without a second walk.
    pub(crate) fn refresh_findings(&mut self, session: &Session) {
        let revision = session.project().revision().get();
        if self.findings_revision == Some(revision) {
            return;
        }
        self.findings = session.inspect();
        self.findings_revision = Some(revision);
        self.findings_view.pending_fix = None;
    }

    /// Re-reads the rules immediately and opens the Findings panel, the explicit scene check (U249).
    pub(crate) fn check_findings(&mut self, session: &Session) {
        let revision = session.project().revision().get();
        self.findings = session.inspect();
        self.findings_revision = Some(revision);
        self.findings_view.open = true;
        self.findings_view.pending_fix = None;
        self.findings_view.severity = SeverityFilter::All;
        self.findings_view.rule = None;
        if let Some(first) = self.findings.first() {
            let key = aggregate_key(first);
            self.findings_view.selected = Some(key);
        }
    }

    /// The nodes of the finding the explicit check highlights first, if there is one.
    pub(crate) fn primary_finding_nodes(&self) -> Vec<model::Id> {
        self.findings.first().map(|finding| finding.nodes.clone()).unwrap_or_default()
    }

    /// A compact warning summary for the status bar, from the findings last read.
    pub(crate) fn warning_summary(&self, lang: Lang) -> Option<(usize, String)> {
        let visible: Vec<&Finding> =
            self.findings.iter().filter(|finding| finding.severity != Severity::Info).collect();
        let first = visible.first()?;
        let _ = lang;
        Some((visible.len(), first.code.id().to_owned()))
    }

    /// Starts a turn on `text`, or says why it cannot.
    ///
    /// A message with no model behind it leaves a note in the conversation rather than an empty
    /// field and no answer, and one turn at a time keeps the conversation and the history readable.
    pub(crate) fn begin(&mut self, session: &mut Session, text: String, lang: Lang) {
        let text = text.trim().to_owned();
        if (text.is_empty() && self.attachments.is_empty()) || self.is_busy() {
            return;
        }
        // A paused limit turn is finalized by the next message: its edits stay in history, its
        // scope closes, and the new message starts its own scope (J46, ADR 0187).
        if let Some(turn) = self.turn.take() {
            let usage = turn.usage();
            let outcome = if turn.is_paused_at_limit() {
                "limit"
            } else if turn.is_paused_at_output_limit() {
                "truncated"
            } else {
                "done"
            };
            if !usage.is_empty() {
                self.session_usage.accumulate(usage.clone());
                self.last_turn_usage = Some(usage.clone());
            }
            self.turns = self.turns.saturating_add(1);
            self.last_turn_calls = turn.calls();
            if let Some(started) = self.started {
                self.last_elapsed = Some(started.elapsed());
            }
            let _ = self.sync_captured();
            self.finish_saved_turn(outcome, &usage);
            session.end_edit();
            self.scope = None;
            self.started = None;
            self.outcome = Outcome::Done;
        }
        let was_locked = self.session_locked();
        let now = mcp::sessions::now_millis();
        let images = std::mem::take(&mut self.attachments);
        self.attachment_notice = None;
        self.last_prompt = Some((text.clone(), images.clone()));
        if was_locked {
            self.note(Message::AssistantChatLocked.text(lang).to_owned());
            return;
        }
        if let Err(error) = self.conversation.push_with_images(Speaker::Person, text.clone(), &images) {
            self.attachments = images;
            self.attachment_notice = Some(error.to_string());
            return;
        }
        self.start_saved_turn(session, &text, &images, now);
        let _ = self.sync_captured();
        self.tick_sessions();
        self.input.clear();
        if self.backend.is_none() {
            let sentence = match self.problem {
                Some(problem) => Message::AssistantProblemFix.with(lang, [problem.sentence(lang)]),
                None => Message::AssistantNotConfigured.text(lang).to_owned(),
            };
            self.conversation.push(Speaker::Note, sentence);
            let _ = self.sync_captured();
            self.finish_saved_turn("error", &mcp::Usage::default());
            return;
        }
        // The live scene is the model's map: the root id, the open product and the nodes. It is
        // replaced for every message, so the model never asks the person for an id the window already
        // knows (X125).
        self.conversation.set_brief(engine::scene_brief(session));
        self.scope = Some(session.edit_scope());
        self.checklist.clear();
        self.step = None;
        self.active_token_warning = self.configured_token_warning;
        self.active_cost_warning = self.configured_cost_warning;
        self.outcome = Outcome::Ready;
        self.started = Some(std::time::Instant::now());
        self.turn = Some(Turn::new().with_limit(self.configured_reply_limit));
    }

    /// The person's stop: it lands at the turn's next call boundary, never inside a batch, and the
    /// backend's request in flight is aborted at once instead of waiting for the next frame (J45).
    pub(crate) fn stop(&mut self) {
        if !self.is_busy() {
            return;
        }
        if let Some(turn) = self.turn.as_mut() {
            turn.stop();
        }
        if let Some(backend) = self.backend.as_deref_mut() {
            backend.cancel();
        }
    }

    /// Resumes a turn paused at its configured reply limit, keeping its history and edit scope (J46).
    pub(crate) fn continue_turn(&mut self) -> bool {
        if self.backend.is_none() {
            return false;
        }
        let Some(turn) = self.turn.as_mut() else {
            return false;
        };
        if !turn.resume_at_limit() {
            return false;
        }
        self.outcome = Outcome::Ready;
        true
    }

    /// Sends the last person message again as a new turn (J42).
    ///
    /// Refused while a turn is in flight or when no message was sent yet; the backend choice and
    /// settings stay untouched, and the retried message is a new undo entry like any other turn.
    pub(crate) fn retry(&mut self, session: &mut Session, lang: Lang) -> bool {
        if self.is_busy() || self.backend.is_none() {
            return false;
        }
        let Some((text, images)) = self.last_prompt.clone() else {
            return false;
        };
        self.attachments = images;
        self.begin(session, text, lang);
        self.turn.is_some()
    }

    /// Whether the transcript was at its bottom on the last drawn frame (J42).
    #[cfg(test)]
    pub(crate) const fn is_at_bottom(&self) -> bool {
        self.at_bottom
    }

    /// The short backend label the panel header shows, or `None` when no backend is connected (J42).
    pub(crate) fn quick_backend(&self) -> Option<String> {
        if let Some(program) = &self.agent {
            let mut words = program.program.clone();
            for arg in &program.args {
                words.push(' ');
                words.push_str(arg);
            }
            return Some(words);
        }
        self.model.as_ref().map(|endpoint| endpoint.model().to_owned())
    }

    /// Drives the turn one step, at the frame boundary.
    ///
    /// Every batch of the message lands in one scope, so `undo` takes the whole answer back in one
    /// step; the scope closes here when the turn is over, whether it spoke, failed, ran out of
    /// calls or was stopped. A turn that dispatches nothing leaves no entry at all.
    pub(crate) fn serve(&mut self, input: ServeInput<'_>) {
        let ServeInput { session, lang, workshop, window, surfaces, actions, previewer } = input;
        self.tick_sessions();
        self.poll_prune(lang);
        let Some(mut turn) = self.turn.take() else {
            return;
        };
        if turn.is_paused() {
            self.turn = Some(turn);
            return;
        }
        let Some(backend) = self.backend.as_deref_mut() else {
            self.turn = None;
            self.scope = None;
            return;
        };
        let scope = *self.scope.get_or_insert_with(|| session.edit_scope());
        {
            // The door the window is: every batch of the message in its one scope, the reads and
            // material operations answered by the functions the tool server publishes, and a view
            // operation queued for the shell to open after this step (J36).
            let images = self.conversation.images().to_vec();
            let conversation = &mut self.conversation;
            let mut door = mcp::MessageDoor::new(session, scope)
                .with_workshop(workshop)
                .with_surfaces(surfaces)
                .with_actions(actions)
                .with_images(&images);
            if let Some(window) = window {
                door = door.with_window(window);
            }
            if let Some(previewer) = previewer {
                door = door.with_previewer(previewer);
            }
            turn.advance(backend, conversation, lang, &mut door);
        }
        self.checklist = turn.checklist().to_vec();
        self.step = turn.current().map(str::to_owned);
        if turn.is_paused() {
            // Keep the turn and its edit scope alive so Continue resumes the same message.
            self.turn = Some(turn);
            return;
        }
        let _ = self.sync_captured();
        if turn.is_done() {
            let stopped = turn.is_stopped();
            let failed = turn.is_failed();
            let usage = turn.usage();
            if !usage.is_empty() {
                self.session_usage.accumulate(usage.clone());
                self.last_turn_usage = Some(usage.clone());
            }
            self.turns = self.turns.saturating_add(1);
            self.last_turn_calls = turn.calls();
            if let Some(started) = self.started {
                self.last_elapsed = Some(started.elapsed());
            }
            self.outcome = if stopped {
                Outcome::Stopped
            } else if failed {
                Outcome::Error
            } else {
                Outcome::Done
            };
            let outcome = if stopped {
                "stopped"
            } else if failed {
                "error"
            } else {
                "done"
            };
            self.finish_saved_turn(outcome, &usage);
            session.end_edit();
            self.scope = None;
            self.started = None;
        } else {
            self.turn = Some(turn);
        }
    }

    /// Draws the panel and answers the one action it asked for.
    ///
    /// `held` is the shell's gesture and not the turn: a drag or a pending question pauses the turn
    /// at the next frame boundary, so Send waits while it lasts. Whether the agent is working is the
    /// panel's own to read ([`Self::is_busy`]) — the Stop button is the turn's state and a shell
    /// flag anywhere else in the signature hid it for the whole life of a turn.
    pub(crate) fn show(
        &mut self,
        ctx: &Context,
        open: &mut bool,
        mode: AgentMode,
        lang: Lang,
        held: bool,
    ) -> ChatAction {
        let mut action = ChatAction::None;
        let shown = egui::Window::new(Message::SectionAssistant.text(lang))
            .id(Id::unique("assistant_panel"))
            .open(open)
            .default_size(egui::vec2(WIDTH, HEIGHT))
            .min_width(MIN_WIDTH)
            .resizable(true)
            .show(ctx, |ui| {
                action = self.body(ui, mode, lang, held);
            });
        self.last_window_rect = shown.map(|shown| shown.response.rect);
        if let Some(rect) = self.last_window_rect {
            ui::targets::register(
                ctx,
                ui::Target::new(
                    ui::targets::ids::SURFACE_ASSISTANT,
                    Message::SectionAssistant.text(lang),
                    ui::TargetKind::Surface,
                )
                .value(if self.is_busy() { "busy" } else { "idle" })
                .rect(rect.is_positive().then_some(rect)),
            );
        }
        if !*open {
            action = ChatAction::Close;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            // The findings panel is the innermost surface: Escape closes its confirmation first,
            // then the panel, and only then the chat window itself (U243).
            if self.findings_view.pending_fix.is_some() {
                self.findings_view.pending_fix = None;
            } else if self.detail_open {
                self.detail_open = false;
            } else if self.findings_view.open {
                self.findings_view.open = false;
            } else {
                action = ChatAction::Close;
            }
        }
        action
    }

    /// The panel's inside: the switch, the transcript, the findings, the checklist and the field.
    ///
    /// The rows under the conversation are laid out from the bottom as one panel, so the transcript
    /// gets exactly the height that is left: the window's height is the person's, and a taller
    /// window shows a taller transcript instead of blank space under the field (X131). Drawing the
    /// transcript first with a fixed cap is what pinned the window's height to its content in both
    /// directions, so a drag inward hit the cap and a drag outward ran off the screen.
    fn body(&mut self, ui: &mut Ui, mode: AgentMode, lang: Lang, held: bool) -> ChatAction {
        let mut action = ChatAction::None;
        self.header_controls(ui, lang, &mut action);
        self.sessions_panel(ui, lang, &mut action);
        self.session_notices(ui, lang);
        self.mode_switch(ui, mode, lang, &mut action);
        if self.findings_view.open {
            ui.add_space(theme::STEP);
            let Self { findings, findings_view, .. } = self;
            show_findings_panel(ui, lang, mode, findings, findings_view, &mut action);
        }
        ui.add_space(theme::STEP);
        ui.separator();
        let footer_budget = ui.available_height();
        egui::Panel::bottom("assistant_footer")
            .frame(egui::Frame::NONE)
            .show_separator_line(false)
            .show(ui, |ui| self.footer(ui, lang, held, &mut action, footer_budget));
        let count = self.conversation.lines().len();
        if self.line_times.len() < count {
            let now = epoch_seconds();
            self.line_times.resize(count, now);
        } else if self.line_times.len() > count {
            self.line_times.truncate(count);
        }
        // Follow only while the person is really at the bottom and not scrolling or dragging this
        // frame. A person who scrolled up pauses follow; new chunks keep arriving without moving the
        // offset, and only returning to the bottom or Jump to latest resumes it (U246).
        let user_scrolling = ui.input(|input| input.smooth_scroll_delta.y.abs() > 0.0);
        let jumping = std::mem::take(&mut self.jump_to_latest);
        let follow = self.at_bottom && !user_scrolling;
        let shown = egui::ScrollArea::vertical().animated(false).auto_shrink([false, false]).show(ui, |ui| {
            self.transcript(ui, lang);
            if jumping || follow {
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            }
        });
        let max_offset = shown.content_size.y - shown.inner_rect.height();
        self.max_scroll = max_offset.max(0.0);
        self.scroll_offset = shown.state.clamped_offset().y;
        self.at_bottom = self.scroll_offset >= (max_offset - 8.0).max(0.0);
        action
    }

    /// Everything under the conversation: the bounded auxiliary block, the always-visible live
    /// status strip and the pinned input zone (U243, U247, J46).
    ///
    /// Activity, backend notices, consent and attachment chips scroll inside their own bounded
    /// area; the live strip sits directly above the input handle, and the field rides above a
    /// draggable top edge whose height is view state. The full checklist is in the bounded detail.
    fn footer(&mut self, ui: &mut Ui, lang: Lang, held: bool, action: &mut ChatAction, budget: f32) {
        let spacing = ui.spacing().item_spacing.y;
        let chrome =
            INPUT_HANDLE_HEIGHT + INPUT_ROW_HEIGHT + INPUT_HINT_HEIGHT + f32::from(INPUT_PADDING) * 2.0 + spacing * 3.0;
        let status_reserve = STATUS_STRIP_RESERVED_HEIGHT + spacing;
        let rows = self.input.lines().count().clamp(1, INPUT_MAX_ROWS);
        let line_height = ui.text_style_height(&egui::TextStyle::Body);
        let auto_height = line_height * rows as f32 + 16.0;
        let max_for_budget = (budget - chrome - status_reserve).clamp(INPUT_MIN_HEIGHT, INPUT_MAX_HEIGHT);
        let field_height = self.input_height.max(auto_height).clamp(INPUT_MIN_HEIGHT, max_for_budget);
        let input_total = chrome + field_height + status_reserve;
        let aux_cap = (budget - input_total - MIN_TRANSCRIPT_HEIGHT).clamp(0.0, FOOTER_AUX_MAX_HEIGHT);
        // A consent card or the attachment refusal is the next thing the person must see, so the
        // bounded auxiliary block opens at its bottom while one is waiting instead of hiding it
        // under a long notice (U247).
        let aux_urgent = self.consent_pending().is_some() || self.attachment_notice.is_some();
        if self.has_footer_aux() && aux_cap >= 12.0 {
            egui::ScrollArea::vertical()
                .id_salt("assistant_footer_aux")
                .max_height(aux_cap)
                .min_scrolled_height(0.0)
                .auto_shrink([false, true])
                .animated(false)
                .show(ui, |ui| {
                    self.footer_aux(ui, lang, action);
                    if aux_urgent {
                        ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                    }
                });
        }

        self.status_strip(ui, lang, action);
        if self.detail_open {
            self.detail_overlay(ui, lang);
        }

        // The handle is the top edge of the input zone: dragging it up grows the field, dragging
        // it down shrinks it to a line, clamped to the same 60–320 pt range the stored height uses.
        let (handle_rect, handle) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), INPUT_HANDLE_HEIGHT), egui::Sense::drag());
        self.last_input_handle_rect = Some(handle_rect);
        let handle = handle.on_hover_text(Message::AssistantInputResize.text(lang));
        handle.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Splitter, true, Message::AssistantInputResize.text(lang))
        });
        if handle.hovered() || handle.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if handle.dragged() {
            self.input_height = (self.input_height - handle.drag_delta().y).clamp(INPUT_MIN_HEIGHT, INPUT_MAX_HEIGHT);
        }
        let grip_ink = if handle.hovered() || handle.dragged() { theme::accent(ui) } else { theme::text_dim(ui) };
        let grip = egui::Rect::from_center_size(handle_rect.center(), egui::vec2(40.0, 2.0));
        ui.painter().rect_filled(grip, 1.0, grip_ink);

        self.field(ui, lang, held, action, field_height);
    }

    /// Whether anything is drawn above the live strip and pinned field.
    fn has_footer_aux(&self) -> bool {
        self.activity.is_some()
            || self.backend.is_none()
            || self.consent_pending().is_some()
            || !self.attachments.is_empty()
            || self.attachment_notice.is_some()
    }

    /// The bounded middle block of the footer: activity, backend notice, consent and chips.
    fn footer_aux(&mut self, ui: &mut Ui, lang: Lang, action: &mut ChatAction) {
        let width = ui.available_width();
        ui.set_max_width(width);
        if let Some(activity) = &self.activity {
            ui.add(
                egui::Label::new(
                    RichText::new(Message::AssistantUiAction.with(lang, [activity.clone()])).color(theme::text_dim(ui)),
                )
                .wrap(),
            );
        }
        if self.backend.is_none() {
            let (words, ink) = if self.blocked {
                (Message::AssistantNoChannel.text(lang).to_owned(), theme::warn(ui))
            } else if let Some(problem) = self.problem {
                (Message::AssistantProblemFix.with(lang, [problem.sentence(lang)]), theme::warn(ui))
            } else {
                (Message::AssistantNotConfigured.text(lang).to_owned(), theme::warn(ui))
            };
            ui.add(egui::Label::new(RichText::new(words).color(ink)).wrap());
        }
        if let Some(endpoint) = self.consent_pending() {
            self.consent_card(ui, endpoint, lang, action);
        }
        self.attachment_strip(ui, lang);
    }

    /// The always-visible compact live turn-status strip with its Stop/Continue and detail toggle (J46).
    fn status_strip(&mut self, ui: &mut Ui, lang: Lang, action: &mut ChatAction) {
        if self.is_busy() {
            // A running stream and a moving clock are invisible without a repaint request.
            ui.ctx().request_repaint();
        }
        let state = self.turn_state();
        let summary = self.status_summary(state, lang);
        let ink = Self::status_ink(ui, state);
        let strip = ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.is_busy() {
                    let stop = ui.add(egui::Button::new(Message::AssistantStop.text(lang)));
                    ui::targets::register_control(
                        ui.ctx(),
                        ui::targets::ids::CONTROL_ASSISTANT_STOP,
                        Message::AssistantStop.text(lang),
                        true,
                        None,
                        &stop,
                    );
                    if stop.clicked() {
                        *action = ChatAction::Stop;
                    }
                } else if self.is_paused() {
                    let cont = ui
                        .add(egui::Button::new(RichText::new(Message::AssistantContinue.text(lang)).strong()))
                        .on_hover_text(Message::AssistantContinueHint.text(lang));
                    if cont.clicked() {
                        *action = ChatAction::Continue;
                    }
                }
                let detail_hint =
                    if self.detail_open { Message::AssistantDetailsCollapse } else { Message::AssistantDetailsExpand };
                let detail =
                    ui.small_button(Message::AssistantDetailsExpand.text(lang)).on_hover_text(detail_hint.text(lang));
                if detail.clicked() {
                    self.detail_open = !self.detail_open;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(format!("● {summary}")).small().color(ink)).truncate());
                });
            });
        });
        self.last_status_rect = Some(strip.response.rect);
        let notice = self.turn.as_ref().filter(|turn| turn.is_paused()).map(|turn| {
            let text = if turn.is_paused_at_output_limit() {
                Message::AssistantOutputLimitNotice.text(lang).to_owned()
            } else {
                Message::AssistantLimitNotice.with(lang, [turn.limit().unwrap_or(0).to_string()])
            };
            (text, theme::warn(ui))
        });
        let warning = self.threshold_warning(lang).map(|text| (text, theme::warn(ui)));
        let step = self.step.as_deref().or_else(|| self.turn.as_ref().and_then(Turn::current));
        let show_step = self.is_busy() || self.is_paused() || step.is_some() || !self.checklist.is_empty();
        if notice.is_some() || warning.is_some() || show_step {
            let lead = notice.map(|(text, _)| text).or_else(|| warning.map(|(text, _)| text));
            let mut parts = Vec::new();
            if let Some(text) = &lead {
                parts.push(text.clone());
            }
            if let Some(step) = step {
                parts.push(Message::AssistantWorkingStep.with(lang, [step.to_owned()]));
            } else if lead.is_none() {
                parts.push(Message::AssistantStatusNoStep.text(lang).to_owned());
            }
            if !self.checklist.is_empty() {
                parts.push(Message::AssistantStatusChecklist.with(lang, [self.checklist.len().to_string()]));
            }
            if !parts.is_empty() {
                let ink = if lead.is_some() { theme::warn(ui) } else { theme::text_dim(ui) };
                ui.add(egui::Label::new(RichText::new(parts.join(" · ")).small().color(ink)).truncate());
            }
        }
    }

    /// The bounded, scrollable expanded detail, anchored directly above the live strip (J46).
    ///
    /// It floats over the transcript so opening it never pushes the field out of a short window
    /// and never changes the pinned bottom zone's height.
    fn detail_overlay(&self, ui: &mut Ui, lang: Lang) {
        let Some(anchor) = self.last_status_rect else {
            return;
        };
        let width = anchor.width().max(260.0);
        let top = anchor.top() - DETAIL_MAX_HEIGHT - 6.0;
        let pos = egui::pos2(anchor.left(), top.max(ui.ctx().content_rect().top() + 6.0));
        egui::Area::new(Id::unique("assistant_detail")).order(egui::Order::Foreground).fixed_pos(pos).show(
            ui.ctx(),
            |ui| {
                ui.set_max_width(width);
                egui::Frame::new()
                    .fill(theme::control(ui))
                    .stroke(egui::Stroke::new(1.0, theme::line(ui)))
                    .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width((width - 12.0).max(120.0));
                        ui.label(RichText::new(Message::AssistantDetails.text(lang)).strong());
                        egui::ScrollArea::vertical()
                            .id_salt("assistant_detail_scroll")
                            .max_height(DETAIL_MAX_HEIGHT - 24.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for line in self.info_lines(lang) {
                                    ui.add(egui::Label::new(RichText::new(line).small()).wrap());
                                }
                            });
                    });
            },
        );
    }

    /// The panel's header controls: session info and the clear/new-chat button (J39).
    ///
    /// Clearing is refused while a turn runs: the button is disabled with that sentence as its hint
    /// and the method itself refuses too, so no click can cut an answer in half.
    fn header_controls(&mut self, ui: &mut Ui, lang: Lang, action: &mut ChatAction) {
        ui.horizontal(|ui| {
            let chats_label = if self.session_list.is_empty() {
                Message::AssistantChats.text(lang).to_owned()
            } else {
                Message::AssistantChatsCount.with(lang, [self.session_list.len().to_string()])
            };
            let fill = if self.sessions_open { theme::accent_fill(ui) } else { theme::control(ui) };
            let hint = match self.session_name() {
                Some(name) => format!("{} · {name}", Message::AssistantChatsHint.text(lang)),
                None => Message::AssistantChatsHint.text(lang).to_owned(),
            };
            let chats = ui.add(egui::Button::new(RichText::new(chats_label).small()).fill(fill)).on_hover_text(hint);
            if chats.clicked() {
                self.sessions_open = !self.sessions_open;
                self.session_search_dirty = true;
                self.confirm_delete_session = None;
                self.rename_session = None;
            }
            if !self.at_bottom && !self.conversation.is_empty() {
                let jump = ui
                    .button(Message::AssistantJumpLatest.text(lang))
                    .on_hover_text(Message::AssistantJumpLatestHint.text(lang));
                if jump.clicked() {
                    self.jump_to_latest = true;
                    ui.ctx().request_repaint();
                }
            }
            let findings_label = self.findings_button_text(lang);
            let (errors, warnings, info) = severity_counts(&self.findings);
            let findings_hint =
                Message::AssistantFindingsHint.with(lang, [errors.to_string(), warnings.to_string(), info.to_string()]);
            let findings_fill = if self.findings_view.open { theme::accent_fill(ui) } else { theme::control(ui) };
            let findings_button = ui
                .add(egui::Button::new(RichText::new(findings_label).small()).fill(findings_fill))
                .on_hover_text(findings_hint);
            if findings_button.clicked() {
                self.findings_view.open = !self.findings_view.open;
            }
            let label = self.quick_backend().map_or_else(
                || Message::AssistantQuickNone.text(lang).to_owned(),
                |model| {
                    if self.agent.is_some() {
                        Message::AssistantQuickProcess.with(lang, [model])
                    } else {
                        Message::AssistantQuickEndpoint.with(lang, [model])
                    }
                },
            );
            let badge = ui.button(RichText::new(label).small()).on_hover_text(Message::AssistantQuickHint.text(lang));
            if badge.clicked() {
                *action = ChatAction::OpenSettings;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let busy = self.is_busy();
                let retry = ui.add_enabled_ui(!busy && self.last_prompt.is_some() && self.backend.is_some(), |ui| {
                    ui.button(Message::AssistantRetry.text(lang))
                });
                let retry = retry.inner;
                let retry = if busy {
                    retry.on_disabled_hover_text(Message::AssistantRetryBusy.text(lang))
                } else if self.last_prompt.is_none() || self.backend.is_none() {
                    retry.on_disabled_hover_text(Message::AssistantRetryNone.text(lang))
                } else {
                    retry.on_hover_text(Message::AssistantRetryHint.text(lang))
                };
                if retry.clicked() {
                    *action = ChatAction::Retry;
                }
                let clear = ui.add_enabled_ui(!busy, |ui| {
                    ui::icons::flat_icon_button(
                        ui,
                        ui::icons::actions::FILE_NEW,
                        20.0,
                        ui::icons::ICON_POINT_SIZE,
                        Message::AssistantClear.text(lang),
                        !busy,
                    )
                });
                let clear = clear.inner;
                let clear = if busy {
                    clear.on_disabled_hover_text(Message::AssistantClearBusy.text(lang))
                } else {
                    clear.on_hover_text(Message::AssistantClearHint.text(lang))
                };
                if clear.clicked() {
                    self.clear_session();
                }
            });
        });
    }

    /// The attached-image chips above the field: each names its file and pixel size and has a remove
    /// button; a refusal from the last pick sits under them (J38).
    fn attachment_strip(&mut self, ui: &mut Ui, lang: Lang) {
        if self.attachments.is_empty() && self.attachment_notice.is_none() {
            return;
        }
        let mut remove = None;
        if !self.attachments.is_empty() {
            let width = ui.available_width();
            // One chip per row inside the bounded block: four chips never widen the panel at 420
            // pt or in Russian, and a long file name truncates with its full summary on hover.
            ui.vertical(|ui| {
                ui.set_max_width(width);
                for (index, image) in self.attachments.iter().enumerate() {
                    let chip = egui::Frame::new()
                        .fill(theme::control(ui))
                        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.set_max_width(width);
                            ui.horizontal(|ui| {
                                let summary =
                                    ui.add(egui::Label::new(RichText::new(image.summary()).small()).truncate());
                                summary.on_hover_text(image.summary());
                                let remove_label = Message::AssistantAttachmentRemove.text(lang);
                                if ui.small_button("×").on_hover_text(remove_label).clicked() {
                                    remove = Some(index);
                                }
                            });
                        });
                    let _ = chip;
                }
            });
        }
        if let Some(index) = remove
            && let Some(_) = self.attachments.get(index)
        {
            self.attachments.remove(index);
            if self.attachments.is_empty() {
                self.attachment_notice = None;
            }
        }
        if let Some(notice) = &self.attachment_notice {
            ui.add(egui::Label::new(RichText::new(notice.as_str()).small().color(theme::warn(ui))).wrap());
        }
    }

    /// The one question a message to a new endpoint asks, in the panel the person is already reading.
    ///
    /// It names the endpoint and what leaves the machine, and it is the only place the program asks:
    /// the answer is the workspace's, remembered per endpoint, so a second message to the same place
    /// does not ask again (ADR 0189). Nothing is sent while the card is drawn.
    fn consent_card(&self, ui: &mut Ui, endpoint: &str, lang: Lang, action: &mut ChatAction) {
        ui.separator();
        ui.add(egui::Label::new(RichText::new(Message::AssistantConsentTitle.text(lang)).strong()).wrap());
        let body = Message::AssistantConsentBody.with(lang, [endpoint.to_owned()]);
        ui.add(egui::Label::new(RichText::new(body).color(theme::warn(ui))).wrap());
        ui.horizontal(|ui| {
            if ui.button(RichText::new(Message::AssistantSend.text(lang)).strong()).clicked() {
                *action = ChatAction::AllowEndpoint;
            }
            if ui.button(Message::AssistantConsentDeny.text(lang)).clicked() {
                *action = ChatAction::DenyEndpoint;
            }
        });
    }

    /// The two modes as one switch: the chosen segment, and the sentence it stands for.
    fn mode_switch(&self, ui: &mut Ui, mode: AgentMode, lang: Lang, action: &mut ChatAction) {
        ui.horizontal(|ui| {
            for (candidate, words) in
                [(AgentMode::Plan, Message::AssistantPlanMode), (AgentMode::Build, Message::AssistantBuildMode)]
            {
                let chosen = candidate == mode;
                let fill = if chosen { theme::accent_fill(ui) } else { theme::control(ui) };
                let button = egui::Button::new(RichText::new(words.text(lang)).strong()).fill(fill);
                if ui.add(button).clicked() && !chosen {
                    *action = ChatAction::Mode(candidate);
                }
            }
        });
        let hint = match mode {
            AgentMode::Plan => Message::AssistantPlanHint,
            AgentMode::Build => Message::AssistantBuildHint,
        };
        ui.label(RichText::new(hint.text(lang)).color(theme::text_dim(ui)));
    }

    /// The conversation: who spoke, in the ink the speaker deserves, with each assistant turn's
    /// reasoning in a separate collapsible block (J40).
    fn transcript(&mut self, ui: &mut Ui, lang: Lang) {
        if self.conversation.is_empty() {
            ui.label(RichText::new(Message::AssistantPlaceholder.text(lang)).color(theme::text_dim(ui)));
            return;
        }
        let mut toggle = None;
        let mut reasoning_geometry = None;
        for (index, line) in self.conversation.lines().iter().enumerate() {
            if index > 0 {
                ui.add_space(theme::CHAT_BLOCK_GAP);
            }
            let stamp = self.line_times.get(index).map_or_else(String::new, |seconds| clock(*seconds));
            match line.speaker {
                Speaker::Person => dialogue_block(
                    ui,
                    lang,
                    Message::AssistantYou,
                    &line.text,
                    &stamp,
                    BlockStyle {
                        fill: theme::chat_person_fill(ui),
                        edge: theme::chat_person_edge(ui),
                        role_ink: theme::accent(ui),
                        body_ink: theme::text(ui),
                        compact: false,
                        small: false,
                        strong: true,
                    },
                ),
                Speaker::Agent => dialogue_block(
                    ui,
                    lang,
                    Message::AssistantAgent,
                    &line.text,
                    &stamp,
                    BlockStyle {
                        fill: theme::chat_agent_fill(ui),
                        edge: theme::chat_agent_edge(ui),
                        role_ink: theme::text(ui),
                        body_ink: theme::text(ui),
                        compact: false,
                        small: false,
                        strong: false,
                    },
                ),
                Speaker::Reasoning => {
                    let open = self.reasoning_open.contains(&index);
                    let word = format!("{} {}", if open { "▾" } else { "▸" }, Message::AssistantReasoning.text(lang));
                    egui::Frame::new()
                        .fill(theme::chat_reasoning_fill(ui))
                        .stroke(egui::Stroke::new(1.0, theme::chat_reasoning_edge(ui)))
                        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(word).strong().italics().color(theme::text(ui)),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_text(Message::AssistantReasoningHint.text(lang))
                                    .clicked()
                                {
                                    toggle = Some(index);
                                }
                                let copy = ui.small_button(Message::AssistantCopyMessage.text(lang));
                                if copy.clicked() {
                                    ui.ctx().copy_text(line.text.clone());
                                }
                            });
                            if open {
                                // The header stays outside this bounded inner scroll, so Collapse/Expand
                                // and Copy remain visible at any point of a long stream. No
                                // stick_to_bottom: new chunks must not move a reader who scrolled up.
                                let shown = egui::ScrollArea::vertical()
                                    .id_salt(("assistant_reasoning_scroll", index))
                                    .max_height(REASONING_MAX_HEIGHT)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(line.text.as_str()).italics().color(theme::text_dim(ui)),
                                            )
                                            .wrap(),
                                        );
                                    });
                                reasoning_geometry = Some((Some(shown.inner_rect), shown.state.clamped_offset().y));
                            } else {
                                reasoning_geometry = Some((None, 0.0));
                            }
                        });
                }
                Speaker::Tool => dialogue_block(
                    ui,
                    lang,
                    Message::AssistantTool,
                    &line.text,
                    &stamp,
                    BlockStyle {
                        fill: theme::chat_work_fill(ui),
                        edge: theme::chat_work_edge(ui),
                        role_ink: theme::text_dim(ui),
                        body_ink: theme::text_dim(ui),
                        compact: true,
                        small: true,
                        strong: false,
                    },
                ),
                Speaker::Note => dialogue_block(
                    ui,
                    lang,
                    Message::AssistantNote,
                    &line.text,
                    &stamp,
                    BlockStyle {
                        fill: theme::chat_work_fill(ui),
                        edge: theme::chat_work_edge(ui),
                        role_ink: theme::text_dim(ui),
                        body_ink: theme::text_dim(ui),
                        compact: true,
                        small: false,
                        strong: false,
                    },
                ),
                Speaker::Error => dialogue_block(
                    ui,
                    lang,
                    Message::AssistantError,
                    &line.text,
                    &stamp,
                    BlockStyle {
                        fill: theme::chat_error_fill(ui),
                        edge: theme::danger(ui),
                        role_ink: theme::danger(ui),
                        body_ink: theme::danger(ui),
                        compact: false,
                        small: false,
                        strong: false,
                    },
                ),
            }
        }
        if let Some((rect, offset)) = reasoning_geometry {
            self.last_reasoning_rect = rect;
            self.last_reasoning_offset = offset;
        }
        if let Some(index) = toggle
            && !self.reasoning_open.remove(&index)
        {
            self.reasoning_open.insert(index);
        }
    }

    /// The conversation as one text, for the copy button: the same lines the panel draws, with the
    /// speaker named so a reader outside the window knows who said what.
    pub(crate) fn transcript_text(&self, lang: Lang) -> String {
        let mut text = String::new();
        for line in self.conversation.lines() {
            let who = match line.speaker {
                Speaker::Person => Message::AssistantYou,
                Speaker::Agent => Message::AssistantAgent,
                Speaker::Tool => Message::AssistantTool,
                Speaker::Note => Message::AssistantNote,
                Speaker::Error => Message::AssistantError,
                Speaker::Reasoning => Message::AssistantReasoning,
            };
            text.push_str(who.text(lang));
            text.push_str(": ");
            text.push_str(&line.text);
            text.push('\n');
        }
        text
    }

    /// The one field and its one button row: Enter and Send are the same gesture.
    ///
    /// The field sits in a framed zone with a clear fill, border and padding so it never disappears
    /// at the bottom of the panel (U247). Its viewport is fixed to the height computed from the
    /// person's handle and the draft's lines; content beyond it scrolls inside. Send is the primary
    /// accent while a message can go, Stop takes its place while a turn runs, and Send/Copy/Attach
    /// share one right-measured row so the panel never widens by itself (X108).
    ///
    /// The field takes the caret the frame the window opens, so the person types instead of finding
    /// it: opening the panel is opening a field (X122). While a turn runs the field stays enabled — a
    /// person composes the next message instead of waiting for the answer — and only Stop changed.
    fn field(&mut self, ui: &mut Ui, lang: Lang, held: bool, action: &mut ChatAction, field_height: f32) {
        let working = self.is_busy();
        let enabled = self.backend.is_some() && !held;
        let ready = enabled && !working && (!self.input.trim().is_empty() || !self.attachments.is_empty());
        let caret = std::mem::take(&mut self.field_focus) && enabled;
        let rows = self.input.lines().count().clamp(1, INPUT_MAX_ROWS);
        let field_id = Id::unique(FIELD_ID);
        let focused = ui.memory(|memory| memory.has_focus(field_id));
        let edge = if focused { theme::chat_input_focus(ui) } else { theme::chat_input_edge(ui) };
        let mut field_rect = None;
        let mut entered = false;
        let zone = egui::Frame::new()
            .fill(theme::chat_input_fill(ui))
            .stroke(egui::Stroke::new(if focused { 1.5 } else { 1.0 }, edge))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS))
            .inner_margin(egui::Margin::same(INPUT_PADDING))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                let width = ui.available_width();
                let (viewport, _) = ui.allocate_exact_size(egui::vec2(width, field_height), egui::Sense::hover());
                let mut field_ui =
                    ui.new_child(egui::UiBuilder::new().id_salt("assistant_input_viewport").max_rect(viewport));
                field_ui.set_clip_rect(viewport.intersect(field_ui.clip_rect()));
                egui::ScrollArea::vertical()
                    .id_salt("assistant_input_scroll")
                    .max_height(field_height)
                    .min_scrolled_height(field_height)
                    .auto_shrink([false, false])
                    .show(&mut field_ui, |ui| {
                        let response = ui.add_enabled(
                            enabled,
                            egui::TextEdit::multiline(&mut self.input)
                                .id(field_id)
                                .hint_text(
                                    RichText::new(Message::AssistantPlaceholder.text(lang))
                                        .color(theme::chat_input_placeholder(ui)),
                                )
                                .text_color(theme::text(ui))
                                .frame(egui::Frame::NONE)
                                .margin(egui::Margin::same(2))
                                .desired_rows(rows)
                                .desired_width(ui.available_width())
                                .min_size(egui::vec2(ui.available_width(), field_height))
                                .return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)),
                        );
                        if caret {
                            response.request_focus();
                        }
                        entered = response.has_focus()
                            && ui.input(|input| {
                                input.events.iter().any(|event| {
                                    matches!(
                                        event,
                                        egui::Event::Key {
                                            key: egui::Key::Enter,
                                            pressed: true,
                                            modifiers,
                                            ..
                                        } if !modifiers.shift
                                    )
                                })
                            });
                    });
                field_rect = Some(viewport);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = RichText::new(Message::AssistantSend.text(lang)).strong();
                        let button = if ready {
                            egui::Button::new(label).fill(theme::accent_fill(ui))
                        } else {
                            egui::Button::new(label)
                        };
                        let send = ui.add_enabled(ready, button);
                        let send = if working {
                            send.on_disabled_hover_text(Message::AssistantSendBusy.text(lang))
                        } else if ready {
                            send
                        } else {
                            send.on_disabled_hover_text(Message::RefusalAssistantEmpty.text(lang))
                        };
                        if send.clicked() {
                            *action = ChatAction::Send;
                        }
                        let has_copy = !self.conversation.is_empty();
                        let copy = ui.add_enabled(has_copy, egui::Button::new(Message::AssistantCopy.text(lang)));
                        let copy = if has_copy {
                            copy
                        } else {
                            copy.on_disabled_hover_text(Message::RefusalAssistantNoCopy.text(lang))
                        };
                        if copy.clicked() {
                            let text = self.transcript_text(lang);
                            ui.ctx().copy_text(text);
                        }
                        let attach_enabled = enabled && self.attachments.len() < mcp::MAX_ATTACHMENTS;
                        let attach = ui.add_enabled_ui(attach_enabled, |ui| {
                            ui::icons::flat_icon_button(
                                ui,
                                ui::icons::actions::ATTACH,
                                20.0,
                                ui::icons::ICON_POINT_SIZE,
                                Message::AssistantAttach.text(lang),
                                attach_enabled,
                            )
                        });
                        let attach = attach.inner;
                        let attach = if self.attachments.len() >= mcp::MAX_ATTACHMENTS {
                            attach.on_disabled_hover_text(
                                Message::AssistantAttachmentLimit.with(lang, [mcp::MAX_ATTACHMENTS.to_string()]),
                            )
                        } else {
                            attach.on_hover_text(Message::AssistantAttachHint.text(lang))
                        };
                        if attach.clicked() {
                            *action = ChatAction::AttachImage;
                        }
                    });
                });
                let hint = ui.add(egui::Label::new(
                    RichText::new(Message::AssistantInputHint.text(lang)).small().color(theme::text_dim(ui)),
                ));
                hint.on_hover_text(Message::AssistantInputHint.text(lang));
            });
        self.last_field_rect = field_rect;
        if let Some(rect) = field_rect {
            ui::targets::register(
                ui.ctx(),
                ui::Target::new(
                    ui::targets::ids::FIELD_ASSISTANT_INPUT,
                    Message::AssistantPlaceholder.text(lang),
                    ui::TargetKind::Field,
                )
                .value(self.input.clone())
                .rect(rect.is_positive().then_some(rect)),
            );
        }
        self.last_input_zone_rect = Some(zone.response.rect);
        if entered && ready {
            self.field_focus = true;
            *action = ChatAction::Send;
        }
    }
}

/// The header button's text: the total and the non-zero severity counts, in the interface language.
fn findings_button_text(findings: &[Finding], lang: Lang) -> String {
    let (errors, warnings, info) = severity_counts(findings);
    let total = errors.saturating_add(warnings).saturating_add(info);
    if total == 0 {
        return Message::AssistantFindingsBadgeEmpty.text(lang).to_owned();
    }
    let mut parts = Vec::new();
    if errors > 0 {
        parts.push(Message::AssistantFindingsErrorShort.with(lang, [errors]));
    }
    if warnings > 0 {
        parts.push(Message::AssistantFindingsWarningShort.with(lang, [warnings]));
    }
    if info > 0 {
        parts.push(Message::AssistantFindingsInfoShort.with(lang, [info]));
    }
    Message::AssistantFindingsBadge.with(lang, [total.to_string(), parts.join(" ")])
}

/// The node list a finding row shows, in the document's own ids.
fn findings_nodes_label(nodes: &[model::Id], lang: Lang) -> String {
    let list = nodes.iter().map(|id| format!("#{}", id.get())).collect::<Vec<_>>().join(", ");
    Message::AssistantFindingsNodes.with(lang, [list])
}

/// The objects a finding row names, with their ids, falling back to the bare node list.
fn finding_objects_label(finding: &Finding, lang: Lang) -> String {
    if finding.objects.is_empty() {
        return findings_nodes_label(&finding.nodes, lang);
    }
    let list = finding
        .objects
        .iter()
        .map(|object| format!("{} (#{})", object.name, object.id.get()))
        .collect::<Vec<_>>()
        .join(", ");
    Message::AssistantFindingsNodes.with(lang, [list])
}

/// Where a geometric finding overlaps, in world coordinates and millimetres, when it carries one.
fn finding_location_label(finding: &Finding, lang: Lang) -> Option<String> {
    let location = finding.location.as_ref()?;
    let [x, y, z] = location.center_mm;
    let mut text = Message::FindingsLocation
        .with(lang, [format!("{x:.0}"), format!("{y:.0}"), format!("{z:.0}"), format!("{:.1}", location.depth_mm)]);
    if location.approximate {
        text.push_str(Message::FindingApproximateSuffix.text(lang));
    }
    Some(text)
}

/// The full one-line row text: rule code, sentence, objects and world location when present.
fn finding_row_text(finding: &Finding, lang: Lang) -> String {
    let mut text = format!("{} · {} · {}", finding.code.id(), finding.text(lang), finding_objects_label(finding, lang));
    if let Some(location) = finding_location_label(finding, lang) {
        text.push_str(" · ");
        text.push_str(&location);
    }
    text
}

/// The severity's colour and local word.
fn severity_ink(ui: &Ui, lang: Lang, severity: Severity) -> (egui::Color32, String) {
    let (ink, word) = match severity {
        Severity::Error => (theme::danger(ui), Message::FindingSeverityError),
        Severity::Warning => (theme::warn(ui), Message::FindingSeverityWarning),
        Severity::Info => (theme::text_dim(ui), Message::FindingSeverityInfo),
    };
    (ink, word.text(lang).to_owned())
}

/// Draws the hidden-by-default findings panel under the chat header (U243).
///
/// The rows are derived from `findings` (which came from `session.inspect()`); this function only
/// changes view state, and returns a shell action for a row click or a confirmed suggested fix.
fn show_findings_panel(
    ui: &mut Ui,
    lang: Lang,
    mode: AgentMode,
    findings: &[Finding],
    view: &mut FindingsView,
    action: &mut ChatAction,
) {
    let (errors, warnings, info) = severity_counts(findings);
    let total = errors.saturating_add(warnings).saturating_add(info);
    let panel = egui::Frame::new()
        .fill(theme::control(ui))
        .stroke(egui::Stroke::new(1.0, theme::line(ui)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(Message::AssistantFindingsTitle.with(lang, [total])).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button(Message::Close.text(lang)).clicked() {
                        view.open = false;
                    }
                    let check = ui.small_button(Message::FindingsCheckScene.text(lang));
                    ui::targets::register_control(
                        ui.ctx(),
                        ui::targets::ids::CONTROL_FINDINGS_CHECK,
                        Message::FindingsCheckScene.text(lang),
                        true,
                        Some(Message::FindingsCheckHint.text(lang).to_owned()),
                        &check,
                    );
                    if check.clicked() {
                        *action = ChatAction::CheckScene;
                    }
                });
            });
            if findings.is_empty() {
                ui.label(RichText::new(Message::AssistantFindingsNone.text(lang)).color(theme::text_dim(ui)));
                return;
            }

            // Severity filter chips with counts, then rule-code chips for the chosen severity.
            ui.horizontal_wrapped(|ui| {
                let choices = [
                    (SeverityFilter::All, Message::TreeFilterAll.text(lang).to_owned(), total),
                    (
                        SeverityFilter::Only(Severity::Error),
                        Message::FindingSeverityError.text(lang).to_owned(),
                        errors,
                    ),
                    (
                        SeverityFilter::Only(Severity::Warning),
                        Message::FindingSeverityWarning.text(lang).to_owned(),
                        warnings,
                    ),
                    (SeverityFilter::Only(Severity::Info), Message::FindingSeverityInfo.text(lang).to_owned(), info),
                ];
                for (filter, word, count) in choices {
                    let label = format!("{word} ({count})");
                    if ui.selectable_label(view.severity == filter, RichText::new(label).small()).clicked() {
                        view.severity = filter;
                        // If the chosen rule is not under this severity, keep it: the list then
                        // shows the filtered-empty sentence and All rules clears it.
                    }
                }
            });
            let codes = code_counts(findings, view.severity);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(
                        view.rule.is_none(),
                        RichText::new(Message::AssistantFindingsRuleAll.text(lang)).small(),
                    )
                    .clicked()
                {
                    view.rule = None;
                }
                for (code, count) in codes {
                    let chosen = view.rule == Some(code.id());
                    let label = format!("{} ({count})", code.id());
                    if ui.selectable_label(chosen, RichText::new(label).small()).clicked() {
                        view.rule = if chosen { None } else { Some(code.id()) };
                    }
                }
            });

            let rows = finding_groups(findings, view.severity, view.rule);
            if rows.is_empty() {
                ui.label(RichText::new(Message::AssistantFindingsNoMatch.text(lang)).color(theme::text_dim(ui)));
                return;
            }
            let shown = egui::ScrollArea::vertical()
                .id_salt("assistant_findings_scroll")
                .max_height(FINDINGS_MAX_HEIGHT)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let mut last_severity: Option<Severity> = None;
                    for row in &rows {
                        if last_severity != Some(row.severity) {
                            last_severity = Some(row.severity);
                            let (ink, word) = severity_ink(ui, lang, row.severity);
                            let count: usize = rows
                                .iter()
                                .filter(|other| other.severity == row.severity)
                                .map(|other| other.indices.len())
                                .sum();
                            ui.label(RichText::new(format!("{word} · {count}")).small().strong().color(ink));
                        }
                        let selected = view.selected.as_deref() == Some(row.key.as_str());
                        let expanded = view.expanded.contains(&row.key);
                        let first = row.indices.first().and_then(|at| findings.get(*at));
                        let repeated = row.indices.len() > 1;
                        let row_fill = if selected { theme::accent_fill(ui) } else { theme::surface(ui) };
                        let row_response = egui::Frame::new()
                            .fill(row_fill)
                            .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                            .inner_margin(egui::Margin::symmetric(5, 3))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                if repeated {
                                    let caret = if expanded { "▾" } else { "▸" };
                                    ui.horizontal(|ui| {
                                        if ui.small_button(caret).clicked() {
                                            toggle_expanded(view, &row.key);
                                        }
                                        let shape_word = match row.code {
                                            Code::ConnectionLost => {
                                                Message::AssistantFindingsConnections.with(lang, [row.indices.len()])
                                            }
                                            _ => Message::AssistantFindingsRepeated.with(lang, [row.indices.len()]),
                                        };
                                        let text = format!(
                                            "{} · {} · {}",
                                            row.code.id(),
                                            shape_word,
                                            findings_nodes_label(&row.nodes, lang)
                                        );
                                        let clicked = ui
                                            .add(
                                                egui::Label::new(RichText::new(text).strong())
                                                    .wrap()
                                                    .sense(egui::Sense::click()),
                                            )
                                            .clicked();
                                        if clicked {
                                            view.selected = Some(row.key.clone());
                                            toggle_expanded(view, &row.key);
                                            if !row.nodes.is_empty() {
                                                *action = ChatAction::SelectNodes(row.nodes.clone());
                                            }
                                        }
                                    });
                                } else if let Some(finding) = first {
                                    let text = finding_row_text(finding, lang);
                                    let clicked = ui
                                        .add(egui::Label::new(RichText::new(text)).wrap().sense(egui::Sense::click()))
                                        .clicked();
                                    if clicked {
                                        view.selected = Some(row.key.clone());
                                        if !finding.nodes.is_empty() {
                                            *action = ChatAction::SelectNodes(finding.nodes.clone());
                                        }
                                    }
                                }
                                let commands = group_commands(findings, row);
                                if !commands.is_empty() {
                                    ui.horizontal_wrapped(|ui| {
                                        let names = commands
                                            .iter()
                                            .map(|command| command.command.as_str())
                                            .collect::<Vec<_>>()
                                            .join(", ");
                                        let label = Message::AssistantFindingsCommands.with(lang, [names]);
                                        ui.label(RichText::new(label).small().color(theme::text_dim(ui)));
                                        if ui.small_button(Message::AssistantFindingsSuggestFix.text(lang)).clicked() {
                                            view.pending_fix =
                                                Some(PendingFix { key: row.key.clone(), commands: commands.clone() });
                                        }
                                    });
                                    if view.pending_fix.as_ref().is_some_and(|pending| pending.key == row.key) {
                                        show_fix_confirmation(ui, lang, mode, view, action);
                                    }
                                }
                                if repeated && expanded {
                                    for (child_index, at) in row.indices.iter().enumerate() {
                                        let Some(finding) = findings.get(*at) else { continue };
                                        let child_key = format!("{}/{}", row.key, child_index);
                                        let child_selected = view.selected.as_deref() == Some(child_key.as_str());
                                        ui.horizontal(|ui| {
                                            ui.add_space(14.0);
                                            let fill = if child_selected {
                                                theme::accent_fill(ui)
                                            } else {
                                                theme::control(ui)
                                            };
                                            egui::Frame::new()
                                                .fill(fill)
                                                .corner_radius(egui::CornerRadius::same(theme::RADIUS))
                                                .inner_margin(egui::Margin::symmetric(5, 2))
                                                .show(ui, |ui| {
                                                    ui.set_min_width(ui.available_width());
                                                    let text = finding_row_text(finding, lang);
                                                    let clicked = ui
                                                        .add(
                                                            egui::Label::new(RichText::new(text))
                                                                .wrap()
                                                                .sense(egui::Sense::click()),
                                                        )
                                                        .clicked();
                                                    if clicked {
                                                        view.selected = Some(child_key.clone());
                                                        if !finding.nodes.is_empty() {
                                                            *action = ChatAction::SelectNodes(finding.nodes.clone());
                                                        }
                                                    }
                                                    if !finding.suggested_commands.is_empty() {
                                                        ui.horizontal_wrapped(|ui| {
                                                            let names = finding
                                                                .suggested_commands
                                                                .iter()
                                                                .map(|command| command.command.as_str())
                                                                .collect::<Vec<_>>()
                                                                .join(", ");
                                                            let label =
                                                                Message::AssistantFindingsCommands.with(lang, [names]);
                                                            ui.label(
                                                                RichText::new(label).small().color(theme::text_dim(ui)),
                                                            );
                                                            if ui
                                                                .small_button(
                                                                    Message::AssistantFindingsSuggestFix.text(lang),
                                                                )
                                                                .clicked()
                                                            {
                                                                view.pending_fix = Some(PendingFix {
                                                                    key: child_key.clone(),
                                                                    commands: finding.suggested_commands.clone(),
                                                                });
                                                            }
                                                        });
                                                        if view
                                                            .pending_fix
                                                            .as_ref()
                                                            .is_some_and(|pending| pending.key == child_key)
                                                        {
                                                            show_fix_confirmation(ui, lang, mode, view, action);
                                                        }
                                                    }
                                                });
                                        });
                                    }
                                }
                            });
                        let rect = row_response.response.rect;
                        let nodes_value = row.nodes.iter().map(|id| id.get().to_string()).collect::<Vec<_>>().join(",");
                        let label =
                            first.map_or_else(|| row.code.id().to_owned(), |finding| finding_row_text(finding, lang));
                        ui::targets::register(
                            ui.ctx(),
                            ui::targets::Target::new(
                                format!("ui.findings.row.{}", row.key.replace('|', "-")),
                                label,
                                ui::TargetKind::Row,
                            )
                            .value(format!("nodes:{nodes_value}"))
                            .rect(rect.is_positive().then_some(rect)),
                        );
                    }
                    // A suggested-fix confirmation opens under its row and stays reachable even
                    // in the shorter list the pinned input leaves (U243, U247).
                    if view.pending_fix.is_some() {
                        ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                    }
                });
            view.last_scroll_rect = Some(shown.inner_rect);
        });
    view.last_panel_rect = Some(panel.response.rect);
    ui::targets::register(
        ui.ctx(),
        ui::targets::Target::new(
            ui::targets::ids::SURFACE_FINDINGS,
            Message::AssistantFindingsTitle.with(lang, [total]),
            ui::TargetKind::Surface,
        )
        .value(format!("{total}"))
        .rect(panel.response.rect.is_positive().then_some(panel.response.rect)),
    );
}

/// Flips one aggregate row's expansion.
fn toggle_expanded(view: &mut FindingsView, key: &str) {
    if !view.expanded.remove(key) {
        view.expanded.insert(key.to_owned());
    }
}

/// The distinct commands a row's findings propose, in report order.
fn group_commands(findings: &[Finding], row: &FindingRow) -> Vec<SuggestedCommand> {
    let mut commands: Vec<SuggestedCommand> = Vec::new();
    for at in &row.indices {
        let Some(finding) = findings.get(*at) else { continue };
        for command in &finding.suggested_commands {
            if !commands.iter().any(|seen| seen == command) {
                commands.push(command.clone());
            }
        }
    }
    commands
}

/// The inline confirmation card for one suggested fix: Plan never writes, Build lands one undo entry.
fn show_fix_confirmation(ui: &mut Ui, lang: Lang, mode: AgentMode, view: &mut FindingsView, action: &mut ChatAction) {
    let Some(pending) = view.pending_fix.clone() else { return };
    let count = pending.commands.len().to_string();
    let (sentence, confirm_word) = match mode {
        AgentMode::Plan => {
            (Message::AssistantFindingsFixPlan.with(lang, [count]), Message::AssistantFindingsFixConfirmPlan.text(lang))
        }
        AgentMode::Build => (
            Message::AssistantFindingsFixBuild.with(lang, [count]),
            Message::AssistantFindingsFixConfirmBuild.text(lang),
        ),
    };
    egui::Frame::new()
        .fill(theme::panel(ui))
        .stroke(egui::Stroke::new(1.0, theme::line(ui)))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(egui::Margin::same(5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(RichText::new(sentence).small().color(theme::text_dim(ui)));
            for command in &pending.commands {
                let text = format!("{} {}", command.command, command.params);
                ui.add(egui::Label::new(RichText::new(text).small().color(theme::text_dim(ui))).truncate());
            }
            ui.horizontal(|ui| {
                let confirm = ui.button(confirm_word);
                let cancel = ui.button(Message::Cancel.text(lang));
                if confirm.clicked() {
                    view.pending_fix = None;
                    *action = ChatAction::SuggestedFix(pending.commands.clone());
                } else if cancel.clicked() {
                    view.pending_fix = None;
                }
            });
        });
}

/// The inks and density one conversation block draws its role and body with (U247).
struct BlockStyle {
    /// The block's background fill.
    fill: egui::Color32,
    /// The block's one-point edge.
    edge: egui::Color32,
    /// The role caption's ink, so a reader tells Person, Agent, Tool/Note and Reasoning apart.
    role_ink: egui::Color32,
    /// The body text's ink.
    body_ink: egui::Color32,
    /// Tool calls and notes are quieter and take less vertical air.
    compact: bool,
    /// Tool calls use small type so the answer stays the primary reading.
    small: bool,
    /// A person's own message stands stronger than the answer.
    strong: bool,
}

/// Draws one chat dialogue as a framed block with a visible role caption and wrapped body text
/// (J41, U247).
fn dialogue_block(ui: &mut Ui, lang: Lang, role: Message, text: &str, stamp: &str, style: BlockStyle) {
    let margin = if style.compact { egui::Margin::symmetric(7, 3) } else { egui::Margin::symmetric(10, 7) };
    egui::Frame::new()
        .fill(style.fill)
        .stroke(egui::Stroke::new(1.0, style.edge))
        .corner_radius(egui::CornerRadius::same(theme::RADIUS))
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(role.text(lang)).small().strong().color(style.role_ink));
                if !stamp.is_empty() {
                    ui.label(RichText::new(format!("· {stamp}")).small().color(theme::text_dim(ui)));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let copy = ui.small_button(Message::AssistantCopyMessage.text(lang));
                    if copy.clicked() {
                        ui.ctx().copy_text(text.to_owned());
                    }
                });
            });
            let mut body = RichText::new(text).color(style.body_ink);
            if style.small {
                body = body.small();
            }
            if style.strong {
                body = body.strong();
            }
            ui.add(egui::Label::new(body).wrap());
        });
}

/// The UTC clock a chat timestamp shows, `HH:MM:SS`, derived from epoch seconds (J42).
fn clock(seconds: u64) -> String {
    let day = seconds % 86_400;
    format!("{:02}:{:02}:{:02} UTC", day / 3600, (day % 3600) / 60, day % 60)
}

/// The current wall-clock time in epoch seconds, zero when the platform clock is before the epoch.
fn epoch_seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|duration| duration.as_secs()).unwrap_or(0)
}

/// Four usage numbers as strings, with a dash for every field the backend did not report (J39).
fn usage_numbers(usage: &mcp::Usage) -> [String; 4] {
    let number = |value: Option<u64>| value.map_or_else(|| "—".to_owned(), |value| value.to_string());
    [number(usage.prompt_tokens), number(usage.completion_tokens), number(usage.total()), number(usage.cached_tokens)]
}

/// A backend-reported cost with its currency, keeping up to four decimal places without inventing
/// a currency or a symbol the backend did not report (J46).
fn format_cost(cost: &mcp::Cost) -> String {
    let mut amount = format!("{:.4}", cost.amount);
    while amount.ends_with('0') && amount.split('.').nth(1).is_some_and(|digits| digits.len() > 2) {
        amount.pop();
    }
    format!("{} {}", cost.currency.trim(), amount)
}

/// Reads a picked image file into an attachment, enforcing the file-size cap before reading (J38).
///
/// The bytes stay in the chat turn and the wire request; nothing writes them into the document, the
/// undo history, the repository or the log.
pub(crate) fn load_attachment(path: &std::path::Path) -> Result<mcp::ImageAttachment, String> {
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("the image {} could not be read: {error}", path.display()))?;
    if metadata.len() > mcp::MAX_ATTACHMENT_BYTES as u64 {
        return Err(format!(
            "the image {} is {} bytes; an attachment may be at most {} bytes",
            path.display(),
            metadata.len(),
            mcp::MAX_ATTACHMENT_BYTES
        ));
    }
    let file = std::fs::File::open(path)
        .map_err(|error| format!("the image {} could not be opened: {error}", path.display()))?;
    let mut bytes = Vec::new();
    {
        use std::io::Read as _;
        std::io::Read::take(file, mcp::MAX_ATTACHMENT_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("the image {} could not be read: {error}", path.display()))?;
    }
    if bytes.len() > mcp::MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "the image {} is larger than the {} byte attachment limit",
            path.display(),
            mcp::MAX_ATTACHMENT_BYTES
        ));
    }
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("image").to_owned();
    mcp::ImageAttachment::from_bytes(name, bytes).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conversation_copies_with_its_speakers() {
        // The copy button's text, so a person can hand a whole turn to another reader without
        // retyping it and without the window's colours: the speaker is a word, not an ink.
        let mut chat = Chat::new();
        chat.conversation.push(Speaker::Person, "создай куб 100 200 900");
        chat.conversation.push(Speaker::Agent, "Готово");
        chat.conversation.push(Speaker::Tool, "объект создан");
        chat.conversation.push(Speaker::Note, "одна запись истории");
        chat.conversation.push(
            Speaker::Error,
            "`https://api.example.com/v1` sent nothing; the local idle timeout stopped the answer",
        );

        let text = chat.transcript_text(Lang::En);

        assert!(text.contains("You: создай куб 100 200 900"), "{text}");
        assert!(text.contains("Agent: Готово"), "{text}");
        assert!(text.contains("Tool: объект создан"), "{text}");
        assert!(text.contains("Note: одна запись истории"), "{text}");
        assert!(text.contains("Error: `https://api.example.com/v1` sent nothing"), "{text}");
    }

    #[derive(Debug)]
    struct Cancellable(std::sync::Arc<std::sync::atomic::AtomicBool>);

    impl mcp::ChatBackend for Cancellable {
        fn ask(&mut self, _transcript: &mcp::Conversation) {}
        fn take(&mut self) -> Option<Result<mcp::Reply, mcp::BackendError>> {
            None
        }
        fn cancel(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn stop_cancels_the_backend_request_immediately() {
        let mut chat = Chat::new();
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        chat.backend = Some(Box::new(Cancellable(cancelled.clone())));
        chat.turn = Some(mcp::Turn::new());
        chat.stop();
        assert!(
            cancelled.load(std::sync::atomic::Ordering::SeqCst),
            "the stop reaches the backend on the click, before the next frame's serve"
        );
    }

    #[test]
    fn clearing_refuses_during_a_turn_and_resets_chat_state_without_touching_settings() {
        let mut chat = Chat::new();
        chat.conversation.push(Speaker::Person, "hello");
        chat.input = "draft".to_owned();
        chat.checklist = vec!["step".to_owned()];
        chat.session_usage = mcp::Usage { prompt_tokens: Some(10), completion_tokens: Some(5), ..Default::default() };
        chat.turns = 2;
        let old_session = chat.session_id().to_owned();
        chat.turn = Some(mcp::Turn::new());
        assert!(!chat.clear_session(), "a turn in flight refuses the clear");
        assert!(!chat.conversation.is_empty(), "and the conversation stays");
        chat.turn = None;
        chat.model = Some(mcp::Endpoint::new("https://api.example.com/v1", "m"));
        assert!(chat.clear_session(), "an idle chat clears");
        assert!(chat.conversation.is_empty());
        assert!(chat.input.is_empty());
        assert!(chat.checklist.is_empty());
        assert!(chat.attachments.is_empty());
        assert!(chat.session_usage().is_empty());
        assert_eq!(chat.turns(), 0);
        assert_ne!(chat.session_id(), old_session, "a new chat gets a new session id");
        assert_eq!(chat.model.as_ref().map(mcp::Endpoint::model), Some("m"), "settings/backend choice stay untouched");
    }

    #[test]
    fn the_info_lines_name_the_backend_and_show_usage_without_inventing_missing_numbers() {
        let mut chat = Chat::new();
        chat.model = Some(mcp::Endpoint::new("https://api.example.com/v1", "wood-model"));
        chat.conversation.push(Speaker::Person, "hi");
        chat.turns = 1;
        chat.last_turn_calls = 3;
        chat.last_elapsed = Some(std::time::Duration::from_secs(2));
        chat.session_usage = mcp::Usage {
            prompt_tokens: Some(11),
            completion_tokens: Some(7),
            total_tokens: Some(18),
            cached_tokens: Some(3),
            ..Default::default()
        };
        chat.last_turn_usage = Some(mcp::Usage { prompt_tokens: Some(11), ..Default::default() });
        let en = chat.info_lines(Lang::En).join("\n");
        assert!(en.contains("Endpoint: https://api.example.com/v1 · model: wood-model"), "{en}");
        assert!(en.contains("Messages: 1 · turns: 1 · last calls: 3 · last time: 2 s"), "{en}");
        assert!(en.contains("Turn tokens: 11 prompt, — completion, 11 total, — cached"), "{en}");
        assert!(en.contains("Session tokens: 11 prompt, 7 completion, 18 total, 3 cached"), "{en}");
        assert!(en.contains("Cost: not reported by this backend"), "{en}");
        assert!(en.contains("Session id:"), "{en}");
        let ru = chat.info_lines(Lang::Ru).join("\n");
        assert!(ru.contains("модель:"), "Russian info is translated: {ru}");
        assert!(ru.contains("Токены хода:"), "{ru}");
        assert!(ru.contains("Токены сеанса:"), "{ru}");
        assert!(ru.contains("Стоимость: этот backend её не сообщает"), "{ru}");
        assert!(ru.contains("Идентификатор сеанса:"), "{ru}");

        let empty = Chat::new();
        let en = empty.info_lines(Lang::En).join("\n");
        assert!(en.contains("No model connected"), "{en}");
        assert!(en.contains("Usage: not reported by this backend"), "{en}");
        assert!(en.contains("Reasoning: not reported by this backend"), "{en}");
        let ru = empty.info_lines(Lang::Ru).join("\n");
        assert!(ru.contains("Модель не подключена"), "{ru}");
        assert!(ru.contains("не сообщает"), "{ru}");
        assert!(ru.contains("Рассуждения: этот backend их не сообщает"), "{ru}");
    }
    /// One fixture finding with the fields the panel reads.
    fn fixture_finding(code: Code, severity: Severity, nodes: Vec<model::Id>, args: &[&str]) -> Finding {
        Finding {
            code,
            severity,
            nodes,
            message: match code {
                Code::ConnectionLost => Message::FindingConnectionLost,
                Code::EdgeBand => Message::FindingEdgeMissing,
                Code::CoplanarFaces => Message::FindingCoplanarFaces,
                _ => Message::FindingShelfWide,
            },
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            suggested_commands: Vec::new(),
            objects: Vec::new(),
            location: None,
        }
    }

    #[test]
    fn findings_aggregate_same_code_and_nodes_and_filter_by_severity_and_rule() {
        let a = model::Id::new(2).expect("id");
        let b = model::Id::new(4).expect("id");
        let mut findings = Vec::new();
        for _ in 0..100 {
            // Node order differs between findings of one set, and the key is the set.
            findings.push(fixture_finding(Code::ConnectionLost, Severity::Error, vec![a, b], &["7", "8"]));
        }
        for n in 0..15 {
            let other = model::Id::new(100 + n).expect("id");
            findings.push(fixture_finding(Code::ShelfFit, Severity::Warning, vec![a, other], &["Shelf", "1", "600"]));
        }
        for n in 0..5 {
            let other = model::Id::new(200 + n).expect("id");
            findings.push(fixture_finding(Code::EdgeBand, Severity::Warning, vec![a, other], &["Panel", "1"]));
        }
        for n in 0..3 {
            let other = model::Id::new(300 + n).expect("id");
            findings.push(fixture_finding(Code::CoplanarFaces, Severity::Info, vec![a, other], &["A", "B", "0", "1"]));
        }

        let all = finding_groups(&findings, SeverityFilter::All, None);
        assert_eq!(severity_counts(&findings), (100, 20, 3));
        let lost =
            all.iter().find(|row| row.code == Code::ConnectionLost).expect("the repeated code has one aggregate row");
        assert_eq!(lost.indices.len(), 100, "100 connection_lost findings collapse into one row");
        assert_eq!(all.len(), 1 + 15 + 5 + 3, "every distinct code/node set keeps its row");

        let warnings = finding_groups(&findings, SeverityFilter::Only(Severity::Warning), None);
        assert_eq!(warnings.len(), 20);
        assert!(warnings.iter().all(|row| row.severity == Severity::Warning));

        let edge = finding_groups(&findings, SeverityFilter::Only(Severity::Warning), Some("edge_band"));
        assert_eq!(edge.len(), 5);
        assert!(edge.iter().all(|row| row.code == Code::EdgeBand));

        let codes = code_counts(&findings, SeverityFilter::Only(Severity::Warning));
        assert_eq!(
            codes.iter().map(|(code, count)| (code.id(), *count)).collect::<Vec<_>>(),
            vec![("shelf_fit", 15), ("edge_band", 5)]
        );
        assert_eq!(finding_groups(&findings, SeverityFilter::All, Some("connection_lost"))[0].indices.len(), 100);
    }

    #[test]
    fn findings_header_counts_are_localized_in_english_and_russian() {
        let a = model::Id::new(2).expect("id");
        let mut chat = Chat::new();
        assert_eq!(chat.findings_button_text(Lang::En), "Findings 0");
        assert_eq!(chat.findings_button_text(Lang::Ru), "Замечания 0");
        chat.findings = vec![
            fixture_finding(Code::ConnectionLost, Severity::Error, vec![a], &["1", "2"]),
            fixture_finding(Code::ShelfFit, Severity::Warning, vec![a], &["Shelf", "1", "2"]),
            fixture_finding(Code::CoplanarFaces, Severity::Info, vec![a], &["A", "B", "0", "1"]),
        ];
        let en = chat.findings_button_text(Lang::En);
        assert!(en.contains("Findings 3") && en.contains("1E") && en.contains("1W") && en.contains("1I"), "{en}");
        let ru = chat.findings_button_text(Lang::Ru);
        assert!(ru.contains("Замечания 3") && ru.contains("1О") && ru.contains("1П") && ru.contains("1С"), "{ru}");
        assert!(
            Message::AssistantFindingsConnections.with(Lang::Ru, ["100"]).contains("100"),
            "the Russian aggregate label carries its count"
        );
    }

    #[test]
    fn reasoning_block_height_is_bounded_and_its_labels_exist_in_both_languages() {
        // U246: the expanded reasoning block stays within the 180-240 pt band and reuses the
        // existing translated controls rather than adding new English-only strings.
        assert!((180.0..=240.0).contains(&REASONING_MAX_HEIGHT), "{REASONING_MAX_HEIGHT}");
        for lang in [Lang::En, Lang::Ru] {
            for message in [
                Message::AssistantReasoning,
                Message::AssistantReasoningHint,
                Message::AssistantCopyMessage,
                Message::AssistantJumpLatest,
                Message::AssistantJumpLatestHint,
                Message::AssistantInputResize,
            ] {
                assert!(!message.text(lang).trim().is_empty(), "{message:?} in {lang:?}");
            }
        }
    }
}
