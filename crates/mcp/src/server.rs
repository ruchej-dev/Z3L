//! The served session: one document, the coarse tools, and the protocol over a pair of streams.
//!
//! The server owns the one session a headless process has, behind a mutex because the protocol may
//! poll it from any thread and a person's window may hold the same handle later (ADR 0188). Every
//! tool dispatches synchronously inside the lock: the engine is synchronous by design, so a client
//! that calls two tools at once is serialized here instead of the document growing a second writer.
//!
//! A batch that lands is written through the [`SceneSink`] the shell installed, once, after the
//! engine installed it — the same order `z3l run` keeps. A headless session writes every landed
//! batch; the document a person is looking at is written only when the call asks with `save`, because
//! the tab is theirs and its dirty marker is the truth until they say otherwise. A write that fails,
//! and a save a scene with no path cannot take, are reported as failures and never as success: the
//! next client must not believe the file holds what it does not (ADR 0005, ADR 0188, X114).

use std::fmt;
use std::sync::{Arc, Mutex};

use engine::{AgentMode, BatchOptions, BatchStep, CommandRegistry, EditScope, Query, Session};
use materials::{MaterialRequest, Workshop};
use rmcp::RoleServer;
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::{MaybeSendFuture, RequestContext};
use serde_json::{Map, Value, json};
use text::{Lang, Message};
use units::expression::{self, ExpressionError};

use crate::SceneSink;
use crate::blueprint::{
    BlueprintCheckRequest, BlueprintVerifyRequest, check_answer_for_session, parse_check_arguments,
    parse_verify_arguments, schema_refusal, verify_answer,
};
use crate::preview::{MAX_BYTES, PreviewSize, Previewer, base64};
use crate::report::{self, Write};
use crate::sessions::{ExportFormat, SessionStore, signals};
use crate::tools::{
    Answer, BatchRequest, CalculateRequest, CommandListRequest, CropRequest, FindingsRequest, KnowledgeRequest,
    NO_CHAT_IMAGES, NO_WINDOW_ACTION, NO_WINDOW_OPEN, OpenRequest, PreviewRequest, RunRequest, SessionsRequest,
    StepRequest, TOOL_ACTION, TOOL_BATCH, TOOL_BLUEPRINT_CHECK, TOOL_BLUEPRINT_VERIFY, TOOL_CALCULATE, TOOL_CROP,
    TOOL_FINDINGS, TOOL_KNOWLEDGE, TOOL_LIST, TOOL_MATERIALS, TOOL_OPEN, TOOL_PREVIEW, TOOL_QUERY, TOOL_RUN,
    TOOL_SESSIONS, TOOL_UNDO, UiRequest, UndoRequest, parse,
};

/// What the server tells a client about the vocabulary it is about to use.
///
/// It is one paragraph of instructions because a model reads it once, before its first call, and
/// the alternative — a model guessing the parameter shape — is what the schemas exist to prevent.
const INSTRUCTIONS: &str = "\
These tools drive Z3L, a cabinet-furniture editor. Call `command_list` first: it names every \
command this build can dispatch in one short row — the id, the label, the world it serves and what \
it creates — and it carries the guide to the program's own vocabulary. Name one command with \
`command` to read the JSON Schema of its parameters, which is what a run parses: one id at a time, \
so the list stays small. Dispatch a change with \
`command_run` or, for several changes that must land together, `command_batch` — the whole batch is \
one undo entry, and by default a refusal takes back every step before it. A landed edit may carry \
non-blocking `warnings`: an overlap is accepted and the answer stays successful (`failed: false`, \
`effect: landed`), each warning naming the objects, the code and the world location; read them and \
resolve the overlap by moving or machining the part. Close contacts are silent, a tool-marked body \
passes, and a hardware body inside a declared cutout, groove, milling or bore is permitted. A step names what it \
creates with `as` and a later step refers to that name as `{\"$ref\": \"<name>\"}`, so a part and \
the machining on it are one call. A furniture part is born only inside the open product, so name one with `product` when the scene holds several: opening it \
is a view operation and not an undo entry, and the answer says which product the batch ran in. Call \
`undo` to take back the last entry a turn landed — the document returns to exactly what it held \
before it — and read the revision the answer reports rather than assuming one. Read \
the scene with `query` and never guess a number: a length is integer micrometres, a placement's \
translation is floating-point millimetres, and an angle is integer millidegrees — every schema \
annotates the `unit` of each such field, and every answer names it (`size_um`, `origin_mm`). Call \
`inspect` to hear the mistakes the rules can prove — a part outside its product's envelope, two \
bodies sharing volume, hardware crossing a panel outside declared machining, two hardware bodies \
colliding, with each finding carrying `objects` and a world `location` (box, centre, depth, normal, \
contact points and whether the reading is `approximate`), a shelf that does not fit, a rail in the wrong place, a missing or hidden edge \
band, a wrong front gap and a part larger than its sheet — each naming the nodes it blames and the \
commands a fix would dispatch: the rules find the mistake and the model explains it. A person \
describes a piece from in front of it — the front is +Y, up is +Z, so the side they see on their left \
is +X — and another person may read the same words the other way round: read the description from \
the front and say back which axis you put each group of parts on. A window's scene is written to the \
file it came from only \
when a call asks with `save`, and a scene that was never saved refuses that ask: the person names \
the file once, and every later save reaches it. The workshop's render-material library is worked \
through the `materials` tool: it lists, creates Surface or Light assets with immutable kinds, edits \
every rendered channel including emboss and Light controls, manages textures, folders, external \
libraries and library packages, and traces a material preview, with the same validation, backup \
and refusal sentences as the material window and `z3l materials`. Its length fields are integer \
micrometres on the wire, its angles integer millidegrees, and its colour channels linear RGB in \
0..=1. `ui_open` opens the Materials window, the Render place, Settings or the assistant panel in \
a running window as view state, and `ui_action` switches tabs, shows or hides panels, selects and \
reveals nodes, focuses or fills fields and presses named controls — including `show_material` \
with optional `id` or exact `name` and `materials_tab` (`materials`/`textures`/`procedural`), \
which also unfolds, selects and highlights the row in the Materials window; call it after \
`materials` creates or edits a record — never ask the person to click the material. \
`ui_inspect` on an attached window reports its `materials` state (`open`, `tab`, `selected`, \
`visible_rows`) and a bounded, filterable/pageable snapshot of registered UI targets (`filter`, \
`kind`, `include_hidden`, `cursor`, `limit` 1..200): stable ids, labels, kinds, values, `enabled`, \
`visible`, tooltip, rect and optional command-bound command id across the editor header, ribbon, \
scene tree and inspector, the Materials window, Settings, the Render place, the camera card, the \
assistant and dialogs. Read those ids first and then act on them with `open_target`, `press`, \
`focus_target`, `type_target`, `select_target`, `reveal` or `highlight` instead of asking the \
person to open a window, switch tabs, press a control, click a row or fill a field; disabled, \
hidden or command-backed targets are refused readably (a command-backed control names its command \
id), so document edits keep going through `command_run`/`command_batch`. All these view actions \
are allowed in plan mode and visible on screen; a process with no window refuses them and names \
the reason. The `calculate` tool is the shared expression calculator numeric fields also use: \
call it for every dimension calculation, cutting layout, area, angle or percentage instead of \
computing in your head — it handles arithmetic, parentheses, percentages, sqrt/abs/min/max/floor/ceil/round/pow, \
sin/cos/tan with explicit deg/rad, pi, units mm/cm/m and mm2/cm2/m2 with `to` conversions, and \
lists/variables in one call. The read-only \
`assistant_sessions` tool lists, searches, shows and exports saved local assistant chats for analysis \
of errors and train of thought; it writes nothing, moves no document revision and never sends data \
anywhere. The read-only `blueprint_check` tool validates a Furniture Blueprint (`schema`, ids, \
statuses, dimension chains, drawer/mezzanine completeness, fillers and free space) and \
`blueprint_verify` compares it with the actual document (envelope, classes, parts, coordinates, \
diagnostics, inspect findings) returning PASS/FAIL/UNKNOWN rows and a verdict; neither writes the \
document, moves a revision or creates an undo entry, in Plan or Build.";

/// The one session a served process dispatches into, where its document is written, and what draws
/// its pictures.
#[derive(Clone)]
pub struct CommandServer {
    session: Arc<Mutex<Session>>,
    sink: Option<Arc<dyn SceneSink>>,
    previewer: Option<Arc<dyn Previewer>>,
    workshop: Workshop,
    sessions: SessionStore,
}

impl std::fmt::Debug for CommandServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CommandServer")
            .field("sink", &self.sink.is_some())
            .field("previewer", &self.previewer.is_some())
            .field("workshop", &self.workshop.store().is_some())
            .finish()
    }
}

impl CommandServer {
    /// Serves one session, writing it through `sink` when a batch lands.
    ///
    /// The session is handed in as a handle rather than owned, so the window that shows the same
    /// document and the tool server can share it, and a test keeps its own way to read the history
    /// the tools moved (`AGENTS.md` §4.11).
    ///
    /// `sink` is `None` for a session served without a scene: its document lives in memory, and every
    /// answer says that the file was not written rather than pretending it was.
    ///
    /// `previewer` is `None` for a process that has no device to draw with — a machine with no
    /// adapter, or a caller that built the server without one. `render_preview` then refuses with
    /// that sentence instead of failing the protocol, so a client learns why there is no picture
    /// (ADR 0228).
    pub fn new(
        session: Arc<Mutex<Session>>,
        sink: Option<Arc<dyn SceneSink>>,
        previewer: Option<Arc<dyn Previewer>>,
    ) -> Self {
        Self { session, sink, previewer, workshop: Workshop::default(), sessions: SessionStore::discover() }
    }

    /// Hands the server the local assistant-session store to read (J47); tests point it at a
    /// scratch directory so no developer session is read.
    pub fn with_sessions(mut self, sessions: SessionStore) -> Self {
        self.sessions = sessions;
        self
    }

    /// The session store this server reads.
    pub const fn sessions_store(&self) -> &SessionStore {
        &self.sessions
    }

    /// The same server over a workshop material library, so the `materials` tool edits the same
    /// folder the window and the command line read (J34).
    pub fn with_workshop(mut self, workshop: Workshop) -> Self {
        self.workshop = workshop;
        self
    }

    /// The workshop material library this server holds.
    pub const fn workshop(&self) -> &Workshop {
        &self.workshop
    }

    /// The `command_list` answer: every command in short rows, or the schema of the one that was
    /// asked.
    pub fn list(&self, request: &CommandListRequest) -> Answer {
        let session = match self.session.lock() {
            Ok(session) => session,
            Err(_) => return Answer::refused(BUSY),
        };
        listing(&session, request.command.as_deref())
    }

    /// The `command_run` and `command_batch` answer: the report of one batch, and the write.
    pub fn dispatch(&self, request: &BatchRequest) -> Answer {
        let mut session = match self.session.lock() {
            Ok(session) => session,
            Err(_) => return Answer::refused(BUSY),
        };
        let sink = self.sink.as_deref();
        dispatch(&mut session, request, Door::Headless { sink })
    }

    /// The `materials` answer: one material-library operation over the workshop folder, or a traced
    /// material preview picture (J34).
    ///
    /// It shares the [`Workshop`] layer with the window and the CLI, so the JSON body, refusal sentence
    /// and backup rule are one implementation. The preview needs the shell's device and goes through
    /// the [`Previewer`] port like `render_preview`.
    pub fn material_request(
        request: &MaterialRequest,
        workshop: &Workshop,
        previewer: Option<&dyn Previewer>,
    ) -> Answer {
        if let MaterialRequest::Preview { id, width, height, samples } = request {
            let catalog = match workshop.catalog() {
                Ok(catalog) => catalog,
                Err(error) => return Answer::refused(error.to_string()),
            };
            let Some(id) = materials::MaterialId::new(*id) else {
                return Answer::refused(format!("material {id} names no material; a material id is a positive number"));
            };
            let Some(record) = catalog.get(id) else {
                return Answer::refused(format!("{id} is not in the material libraries this workspace reads"));
            };
            let width = width.unwrap_or(materials::PREVIEW_WIDTH);
            let height = height.unwrap_or(materials::PREVIEW_HEIGHT);
            let samples = samples.unwrap_or(materials::PREVIEW_SAMPLES);
            if !(64..=1600).contains(&width) || !(64..=1600).contains(&height) {
                return Answer::refused(format!(
                    "a material preview is {width} x {height} pixels; each side must be between 64 and 1600"
                ));
            }
            if samples == 0 || samples > 4096 {
                return Answer::refused(format!("a material preview takes 1 to 4096 samples per pixel, not {samples}"));
            }
            let Some(previewer) = previewer else {
                return Answer::refused(NO_DEVICE);
            };
            let png = match previewer.material_preview(record, &catalog, width, height, samples) {
                Ok(png) => png,
                Err(sentence) => return Answer::refused(sentence),
            };
            if png.len() > MAX_BYTES {
                return Answer::refused(format!(
                    "the picture encodes to {} bytes, over the {MAX_BYTES}-byte cap this tool sends: ask for a smaller size",
                    png.len()
                ));
            }
            return Answer::ok(json!({
                "id": id.get(),
                "name": record.name(),
                "width": width,
                "height": height,
                "samples": samples,
                "bytes": png.len(),
                "mime_type": MIME_PNG,
            }))
            .with_image(png);
        }
        match workshop.execute(request) {
            Ok(outcome) => Answer::ok(outcome.body),
            Err(error) => Answer::refused(error.to_string()),
        }
    }

    /// The `query` answer: the read model's own report, untouched.
    pub fn ask(&self, query: Query) -> Answer {
        let session = match self.session.lock() {
            Ok(session) => session,
            Err(_) => return Answer::refused(BUSY),
        };
        asking(&session, query)
    }

    /// The `undo` answer: one entry taken back, or the sentence that says why none was.
    pub fn undo(&self) -> Answer {
        let mut session = match self.session.lock() {
            Ok(session) => session,
            Err(_) => return Answer::refused(BUSY),
        };
        undo(&mut session)
    }

    /// Performs one tool call, naming the tool in the sentence a malformed request answers with.
    fn call(&self, name: &str, arguments: Option<Map<String, Value>>) -> Result<Answer, ErrorData> {
        match name {
            TOOL_LIST => {
                let request = parse::<CommandListRequest>(TOOL_LIST, arguments).map_err(tool_error)?;
                Ok(self.list(&request))
            }
            TOOL_RUN => {
                let request = parse::<RunRequest>(TOOL_RUN, arguments).map_err(tool_error)?;
                Ok(self.dispatch(&request.batch()))
            }
            TOOL_BATCH => {
                let request = parse::<BatchRequest>(TOOL_BATCH, arguments).map_err(tool_error)?;
                Ok(self.dispatch(&request))
            }
            TOOL_QUERY => {
                let query = parse::<Query>(TOOL_QUERY, arguments).map_err(tool_error)?;
                Ok(self.ask(query))
            }
            TOOL_UNDO => {
                let _: UndoRequest = parse(TOOL_UNDO, arguments).map_err(tool_error)?;
                Ok(self.undo())
            }
            TOOL_FINDINGS => {
                let _: FindingsRequest = parse(TOOL_FINDINGS, arguments).map_err(tool_error)?;
                Ok(self.findings())
            }
            TOOL_PREVIEW => {
                let request = parse::<PreviewRequest>(TOOL_PREVIEW, arguments).map_err(tool_error)?;
                Ok(self.preview(&request))
            }
            TOOL_CROP => {
                let _: CropRequest = parse::<CropRequest>(TOOL_CROP, arguments).map_err(tool_error)?;
                Ok(Answer::refused(NO_CHAT_IMAGES))
            }
            TOOL_MATERIALS => {
                let request = parse::<MaterialRequest>(TOOL_MATERIALS, arguments).map_err(tool_error)?;
                Ok(self.materials(&request))
            }
            TOOL_OPEN => {
                let _: OpenRequest = parse::<OpenRequest>(TOOL_OPEN, arguments).map_err(tool_error)?;
                Ok(Answer::refused(NO_WINDOW_OPEN))
            }
            TOOL_ACTION => {
                let _: UiRequest = parse::<UiRequest>(TOOL_ACTION, arguments).map_err(tool_error)?;
                Ok(Answer::refused(NO_WINDOW_ACTION))
            }
            TOOL_SESSIONS => {
                let request = parse::<SessionsRequest>(TOOL_SESSIONS, arguments).map_err(tool_error)?;
                Ok(self.assistant_sessions(&request))
            }
            TOOL_CALCULATE => {
                let request = parse::<CalculateRequest>(TOOL_CALCULATE, arguments).map_err(tool_error)?;
                Ok(calculate_answer(&request))
            }
            TOOL_BLUEPRINT_CHECK => {
                let value = arguments.map(Value::Object).unwrap_or_else(|| json!({}));
                match parse_check_arguments(&value) {
                    Ok(request) => Ok(self.blueprint_check(&request)),
                    Err(issue) => Ok(Answer::fail(schema_refusal(&issue))),
                }
            }
            TOOL_BLUEPRINT_VERIFY => {
                let value = arguments.map(Value::Object).unwrap_or_else(|| json!({}));
                match parse_verify_arguments(&value) {
                    Ok(request) => Ok(self.blueprint_verify(&request)),
                    Err(issue) => Ok(Answer::fail(schema_refusal(&issue))),
                }
            }
            TOOL_KNOWLEDGE => {
                let request = parse::<KnowledgeRequest>(TOOL_KNOWLEDGE, arguments).map_err(tool_error)?;
                Ok(crate::knowledge::answer(&request))
            }
            other => Err(ErrorData::invalid_params(
                format!(
                    "no tool is named `{other}`; this server offers {TOOL_LIST}, {TOOL_RUN}, {TOOL_BATCH}, \
                     {TOOL_UNDO}, {TOOL_QUERY}, {TOOL_FINDINGS}, {TOOL_PREVIEW}, {TOOL_MATERIALS}, {TOOL_OPEN}, \
                     {TOOL_ACTION}, {TOOL_CALCULATE}, {TOOL_SESSIONS}, {TOOL_BLUEPRINT_CHECK}, \
                     {TOOL_BLUEPRINT_VERIFY}, {TOOL_KNOWLEDGE}, {TOOL_CROP}"
                ),
                None,
            )),
        }
    }

    /// The read-only `assistant_sessions` answer (J47): list/search/show/export local sidecars.
    pub fn assistant_sessions(&self, request: &SessionsRequest) -> Answer {
        session_request(&self.sessions, request)
    }

    /// The `materials` answer: performs one shared material-library request (J34).
    pub fn materials(&self, request: &MaterialRequest) -> Answer {
        material_request(request, &self.workshop, self.previewer.as_deref())
    }

    /// The `inspect` answer: the rules' findings, and the revision they read.
    pub fn findings(&self) -> Answer {
        match self.session.lock() {
            Ok(mut session) => {
                session.resolve_instances();
                Answer::ok(findings(&session))
            }
            Err(_) => Answer::refused(BUSY),
        }
    }

    /// The read-only `blueprint_check` answer: validate one Blueprint against the session's
    /// workshop sheet, writing nothing (J53, J56).
    pub fn blueprint_check(&self, request: &BlueprintCheckRequest) -> Answer {
        match self.session.lock() {
            Ok(session) => Answer::ok(check_answer_for_session(&session, &request.blueprint)),
            Err(_) => Answer::refused(BUSY),
        }
    }

    /// The read-only `blueprint_verify` answer: compare the Blueprint with the scene (J53).
    pub fn blueprint_verify(&self, request: &BlueprintVerifyRequest) -> Answer {
        match self.session.lock() {
            Ok(session) => Answer::ok(verify_answer(&session, request)),
            Err(_) => Answer::refused(BUSY),
        }
    }

    /// The `render_preview` answer: the scene as one picture, or the sentence that says why none.
    pub fn preview(&self, request: &PreviewRequest) -> Answer {
        match self.session.lock() {
            Ok(session) => preview(&session, request, self.previewer.as_deref()),
            Err(_) => Answer::refused(BUSY),
        }
    }
}

/// Where a batch is served from, which is the one thing a window and a headless session do
/// differently.
///
/// A headless session may write the scene it was handed, so a landed batch reaches the file. The
/// window writes only the save a caller asked for: the tab is dirty on purpose, the path may not
/// exist yet, and a file nobody asked for could overwrite work the person has not saved. The report
/// says which of the three happened instead of leaving a caller to guess (ADR 0005, ADR 0188, X114).
#[derive(Clone, Copy)]
pub enum Door<'a> {
    /// A session a process serves, with the writer the shell handed in, if it handed one in.
    ///
    /// Every landed batch that changed the document is written without asking again: naming the
    /// scene on `z3l mcp serve <scene>` was that ask, made once when the process started.
    Headless {
        /// Where a landed batch is written; `None` serves a document that lives in memory.
        sink: Option<&'a dyn SceneSink>,
    },
    /// The document a person is looking at: written when the caller asked with `save`, and never
    /// otherwise.
    Window {
        /// The file a save the caller asked for is written to: the one the scene was opened from or
        /// last saved to. `None` while the scene has no path, which refuses the ask.
        sink: Option<&'a dyn SceneSink>,
        /// The edit scope of an assistant turn in flight, so a process that edits a document in
        /// several batches of one message still leaves one undo entry (ADR 0187, ADR 0230).
        ///
        /// It is the shell's answer and not the request's: a caller cannot name a scope, because a
        /// scope is a promise the person's window makes about its own history.
        scope: Option<EditScope>,
    },
}

impl Door<'_> {
    /// The turn this door lands inside, when one is running.
    const fn scope(self) -> Option<EditScope> {
        match self {
            Self::Headless { .. } => None,
            Self::Window { scope, .. } => scope,
        }
    }
}

impl fmt::Debug for Door<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Headless { sink } => formatter.debug_tuple("Headless").field(&sink.is_some()).finish(),
            Self::Window { sink, .. } => formatter.debug_tuple("Window").field(&sink.is_some()).finish(),
        }
    }
}

/// The `command_list` answer: every command this build dispatches in one short row, the domain
/// guide a caller reads once — or, when one id was named, that command's parameter schema instead.
///
/// The short list is the whole registry in about 80 bytes a command; the schemas are what a
/// thirty-nine thousand token answer was made of, and a caller that cannot hold an answer slices it
/// and reads the slice as a fact (J15). So the schema travels only for the id that was asked, and
/// it is the same value `command_run` parses, read from the same [`engine::CommandSpec`].
///
/// The answer carries no verdict per command: a command writes wherever its parameters are valid, so
/// a discovery surface that said "no" would refuse a request the dispatch accepts (ADR 0226). What
/// a session cannot do here is the session's own answer, and a plan-mode session says it once in
/// `mode_note` with the sentence a batch is refused with.
///
/// It is a free function because two doors ask it — the headless server and the attached window —
/// and a second copy of the projection is the second registry ADR 0185 forbids.
pub fn listing(session: &Session, command: Option<&str>) -> Answer {
    let mut body = Map::new();
    body.insert("revision".to_owned(), json!(session.project().revision().get()));
    body.insert("open_product".to_owned(), json!(session.active_product().map(|id| id.get())));
    body.insert("mode".to_owned(), json!(session.agent_mode().word()));
    if session.agent_mode() == AgentMode::Plan {
        // The mode is the person's, and only a plan needs the sentence: a build answer carries the
        // revision a caller acts on (ADR 0190).
        body.insert("mode_note".to_owned(), json!(report::PLAN_NOTE));
    }
    let registry = CommandRegistry::new();
    let rows: Vec<Value> = match command {
        Some(id) => match registry.get(id) {
            Some(spec) => vec![command_row(*spec, true)],
            None => return Answer::refused(unknown_command(id)),
        },
        None => {
            body.insert("domain".to_owned(), engine::guide());
            body.insert("schema_note".to_owned(), json!(SCHEMA_NOTE));
            registry.specs().iter().map(|spec| command_row(*spec, false)).collect()
        }
    };
    body.insert("commands".to_owned(), Value::Array(rows));
    Answer::ok(Value::Object(body))
}

/// The compact `command_list` answer a chat turn reads when it names no command (J54).
///
/// The system message already carries the domain guide and every command id with its label, so
/// repeating them here spent context on every round. This answer carries only the live mode and
/// revision; naming one `command` still returns its schema.
pub fn chat_listing(session: &Session) -> Answer {
    let mut body = Map::new();
    body.insert("revision".to_owned(), json!(session.project().revision().get()));
    body.insert("open_product".to_owned(), json!(session.active_product().map(|id| id.get())));
    body.insert("mode".to_owned(), json!(session.agent_mode().word()));
    if session.agent_mode() == AgentMode::Plan {
        body.insert("mode_note".to_owned(), json!(report::PLAN_NOTE));
    }
    body.insert(
        "note".to_owned(),
        json!("the system message already lists the domain guide and every command id; call `command_list` with `command` set to one id to read its parameter schema"),
    );
    Answer::ok(Value::Object(body))
}

/// The byte budget of the short `command_list` answer: every row, the domain guide and the envelope.
///
/// Measured 2026-11-21: one answer was 189 989 bytes, about 40 151 tokens, because every command
/// carried its full schema with its doc comments inline (J15). The short rows are 4 816 bytes for
/// sixty-six commands, the guide is 18 062 and the envelope under 200, so the answer sits at 23 KB.
/// Measured again 2026-12-19: 33 473 bytes for a hundred and eighteen commands, because the domain
/// guide grew as the sweep and the profile taught it new words; the budget was raised to 40 KiB,
/// which leaves room for about fifty more commands before the next review. The number is a promise
/// to a caller whose context is the cost, which is why the schema is read one id at a time.
pub const LIST_BUDGET_BYTES: usize = 40 * 1024;

/// The sentence the short list carries in place of the schemas: where one of them is read.
const SCHEMA_NOTE: &str = "Each row names the id, the English label, the world the command serves \
     and what it creates. Call `command_list` with `command` set to one id to read the JSON Schema \
     of that command's parameters: the schema `command_run` parses, one id at a time.";

/// The refusal an id this build does not dispatch answers with: the engine's own words and the ids
/// that exist, because a caller that asked for one is about to ask for another.
fn unknown_command(id: &str) -> String {
    let registry = CommandRegistry::new();
    let ids: Vec<&str> = registry.specs().iter().map(|spec| spec.id()).collect();
    format!("unknown command `{id}`: this build dispatches {} commands — {}", ids.len(), ids.join(", "))
}

/// The sentence the interface shows for a calculator refusal, in both languages.
fn calculate_message(error: &ExpressionError) -> Message {
    match error {
        ExpressionError::Invalid => Message::NumberInvalid,
        ExpressionError::DivideByZero => Message::NumberDivideByZero,
        ExpressionError::Overflow => Message::NumberOverflow,
        ExpressionError::NonFinite => Message::NumberNonFinite,
        ExpressionError::UnknownFunction(_) => Message::ExpressionUnknownFunction,
        ExpressionError::UnknownVariable(_) => Message::ExpressionUnknownVariable,
        ExpressionError::UnknownUnit(_) => Message::ExpressionUnknownUnit,
        ExpressionError::UnitMismatch => Message::ExpressionUnitMismatch,
        ExpressionError::Arguments => Message::ExpressionArguments,
        ExpressionError::TooLong => Message::ExpressionTooLong,
        ExpressionError::TooDeep => Message::ExpressionTooDeep,
        ExpressionError::TooMany => Message::ExpressionTooMany,
        ExpressionError::Domain => Message::ExpressionDomain,
        ExpressionError::AngleUnitRequired => Message::ExpressionAngleUnit,
    }
}

fn calculate_error(error: &ExpressionError, lang: Lang, detail: Option<String>) -> Answer {
    let mut body = json!({
        "error": calculate_message(error).text(lang),
        "code": error.code(),
    });
    let detail = detail.or_else(|| match error {
        ExpressionError::UnknownFunction(name)
        | ExpressionError::UnknownVariable(name)
        | ExpressionError::UnknownUnit(name) => Some(name.clone()),
        _ => None,
    });
    if let Some(detail) = detail {
        body["detail"] = Value::String(detail);
    }
    Answer::fail(body)
}

fn calculate_value_json(value: expression::Value) -> Value {
    json!({
        "value": value.number(),
        "unit": value.unit().word(),
        "formatted": value.format(),
    })
}

/// Answers one `calculate` request with the shared evaluator (J48). It reads no document and
/// writes nothing, so a model can call it before, during or outside a batch.
pub fn calculate_answer(request: &CalculateRequest) -> Answer {
    let lang = match request.lang.as_deref() {
        None | Some("") => Lang::En,
        Some(code) if code.eq_ignore_ascii_case("en") => Lang::En,
        Some(code) if code.eq_ignore_ascii_case("ru") => Lang::Ru,
        Some(other) => return Answer::refused(format!("`calculate` `lang` must be `en` or `ru`, not `{other}`")),
    };
    let source = match (&request.expression, request.expressions.is_empty()) {
        (Some(_), false) => {
            return Answer::refused("`calculate` takes `expression` or `expressions`, not both");
        }
        (Some(expression), true) => expression.clone(),
        (None, false) => request.expressions.join(";"),
        (None, true) => return Answer::refused("`calculate` needs an `expression` or `expressions`"),
    };
    let mut inputs = Vec::with_capacity(request.variables.len());
    for (name, text) in &request.variables {
        match expression::evaluate_value(text) {
            Ok(value) => inputs.push((name.clone(), value)),
            Err(error) => return calculate_error(&error, lang, Some(format!("variable `{name}`"))),
        }
    }
    match expression::evaluate_with(&source, &inputs) {
        Ok(evaluation) => {
            let results: Vec<Value> = evaluation.results.iter().copied().map(calculate_value_json).collect();
            let result = evaluation.result().map_or(Value::Null, calculate_value_json);
            let variables: Map<String, Value> =
                evaluation.variables.iter().map(|(name, value)| (name.clone(), calculate_value_json(*value))).collect();
            Answer::ok(json!({
                "result": result,
                "results": results,
                "variables": Value::Object(variables),
                "steps": evaluation.steps,
            }))
        }
        Err(error) => calculate_error(&error, lang, None),
    }
}

/// Answers one `assistant_sessions` request without touching the document (J47).
pub fn session_request(store: &SessionStore, request: &SessionsRequest) -> Answer {
    const MAX_LIST: u32 = 50;
    const MAX_RECORDS: u32 = 200;
    const MAX_RECORD_BYTES: usize = 128 * 1024;
    const MAX_EXPORT_BYTES: usize = 256 * 1024;
    let limit = request.limit.unwrap_or(MAX_LIST).clamp(1, MAX_LIST) as usize;
    let cursor = request.cursor.unwrap_or(0) as usize;
    match request.action.as_str() {
        "list" | "search" => {
            let pinned = request.pinned.unwrap_or(false);
            let rows = if request.action == "search" {
                match store.search(request.query.as_deref().unwrap_or(""), pinned, 1000) {
                    Ok(rows) => rows,
                    Err(error) => return Answer::refused(error.to_string()),
                }
            } else {
                match store.list() {
                    Ok(rows) => rows.into_iter().filter(|row| !pinned || row.pinned).collect(),
                    Err(error) => return Answer::refused(error.to_string()),
                }
            };
            let total = rows.len();
            let page: Vec<_> = rows.into_iter().skip(cursor).take(limit).collect();
            let next = cursor.saturating_add(page.len());
            Answer::ok(json!({
                "sessions": page,
                "total": total,
                "next_cursor": if next < total { Some(next) } else { None::<usize> },
            }))
        }
        "show" => {
            let Some(id) = request.id.as_deref() else {
                return Answer::refused("`assistant_sessions` show needs `id`");
            };
            let loaded = match store.load(id) {
                Ok(loaded) => loaded,
                Err(error) => return Answer::refused(error.to_string()),
            };
            let record_limit = request.limit.unwrap_or(100).clamp(1, MAX_RECORDS) as usize;
            let mut page = Vec::new();
            let mut bytes = 0usize;
            for record in loaded.records.iter().skip(cursor) {
                if page.len() >= record_limit {
                    break;
                }
                let value = serde_json::to_value(record).unwrap_or(Value::Null);
                let size = value.to_string().len();
                if !page.is_empty() && bytes.saturating_add(size) > MAX_RECORD_BYTES {
                    break;
                }
                bytes = bytes.saturating_add(size);
                page.push(value);
            }
            let next = cursor.saturating_add(page.len());
            Answer::ok(json!({
                "session": loaded.meta,
                "signals": signals(&loaded),
                "records": page,
                "total_records": loaded.records.len(),
                "next_cursor": if next < loaded.records.len() { Some(next) } else { None::<usize> },
                "recovered_tail": loaded.recovered_tail,
            }))
        }
        "export" => {
            let Some(id) = request.id.as_deref() else {
                return Answer::refused("`assistant_sessions` export needs `id`");
            };
            let format = match request.format.as_deref().map(ExportFormat::parse) {
                None => ExportFormat::Jsonl,
                Some(Some(format)) => format,
                Some(None) => return Answer::refused("`format` must be `jsonl` or `markdown`"),
            };
            let content = match store.export(id, format) {
                Ok(content) => content,
                Err(error) => return Answer::refused(error.to_string()),
            };
            if content.len() > MAX_EXPORT_BYTES {
                return Answer::refused(format!(
                    "the export is {} bytes, over the {MAX_EXPORT_BYTES}-byte tool bound: use `z3l assistant sessions export {id} --out <path>`",
                    content.len()
                ));
            }
            let name = match format {
                ExportFormat::Jsonl => "jsonl",
                ExportFormat::Markdown => "markdown",
            };
            Answer::ok(json!({
                "id": id,
                "format": name,
                "bytes": content.len(),
                "content": content,
            }))
        }
        other => Answer::refused(format!(
            "`{other}` is not an assistant session action; name `list`, `search`, `show` or `export`"
        )),
    }
}

/// The `command_run` and `command_batch` answer: the report of one batch, and what the file holds.
///
/// The batch goes through [`Session::agent_batch`], so the mode a person left the session in decides
/// what a call may do: `plan` runs the same steps with writing off and answers with the plan, and no
/// request field can talk it into writing (ADR 0190). The answer names the mode, so a model that was
/// answered a plan reads why nothing moved instead of guessing. Whether the file received the batch
/// is the door's rule and not the request's: see [`Door`].
pub fn dispatch(session: &mut Session, request: &BatchRequest, door: Door<'_>) -> Answer {
    if request.steps.is_empty() {
        return Answer::refused("a batch names at least one step; nothing was dispatched");
    }
    // Opening is a view operation and not a step (ADR 0098): it is done before the batch rather
    // than as one of its steps, so a refusal takes back the change and not the product the caller
    // works in. An id that is not a product is the only way this fails, and it writes nothing.
    if let Some(id) = request.product
        && let Err(refusal) = session.open_named_product(id)
    {
        return Answer::refused(refusal.to_string());
    }
    let steps: Vec<BatchStep> = request.steps.iter().map(step_of).collect();
    let options = BatchOptions::ALL_OR_NOTHING.atomic(request.atomic).dry_run(request.dry_run);
    // A turn's scope is what makes several batches of one message one undo entry: the first pushes
    // the state before the message and the rest replace the document inside it (ADR 0187).
    let report = match door.scope() {
        Some(scope) => session.agent_batch_in(scope, &steps, options),
        None => session.agent_batch(&steps, options),
    };
    let write = match door {
        Door::Headless { sink: Some(sink) } => write_landed(sink, session, &report),
        Door::Headless { sink: None } => Write::NoFile,
        Door::Window { sink, .. } => write_asked(sink, session, &report, request.save),
    };
    let body = report::batch(
        &report,
        &steps,
        &write,
        session.project().revision().get(),
        session.agent_mode(),
        session.active_product(),
    );
    if report.refusal().is_some() || write.failed() { Answer::fail(body) } else { Answer::ok(body) }
}

/// The engine step a request's step is: the command, the parameters, and the name a later step of
/// the same batch refers to what it made by.
pub(crate) fn step_of(step: &StepRequest) -> BatchStep {
    let engine_step = BatchStep::new(step.command.clone(), step.params.clone());
    match &step.name {
        Some(name) => engine_step.named(name.clone()),
        None => engine_step,
    }
}

/// The `undo` answer: the document took back one entry, and what it holds now.
///
/// It is a tool and not a command because a command is a step of a batch, and a batch is one undo
/// entry: taking one back from inside the entry it would be taking back is a contradiction. So the
/// history answers for itself, and the answer says the revision the document holds and whether
/// another entry is left, which is how a caller knows it undid exactly the turn it meant to.
///
/// [`AgentMode::Plan`] refuses it for the same reason it refuses a batch: undoing is a write, and plan
/// and build are the person's switch (ADR 0190). The sentence is the batch's own [`PLAN_NOTE`],
/// because a caller that reads it once should not have to learn a second wording for the same switch.
pub fn undo(session: &mut Session) -> Answer {
    if session.agent_mode() == AgentMode::Plan {
        return Answer::refused(report::PLAN_NOTE);
    }
    match session.undo() {
        Ok(()) => Answer::ok(json!({
            "revision": session.project().revision().get(),
            "can_undo": session.can_undo(),
        })),
        Err(error) => Answer::refused(error.to_string()),
    }
}

/// The `inspect` answer: the mistakes the rules prove, and the revision they read.
///
/// One pass, one list, ordered by severity then code (ADR 0191). Warnings are entries in that list
/// and are never repeated in a second array (X174). It is a free function because the window's door
/// and the headless door answer it, and a second copy of the report is the second reading ADR 0185
/// forbids. Nothing is written: the revision is the one the document already has.
pub fn findings(session: &Session) -> Value {
    let findings: Vec<Value> = session.inspect().iter().map(engine::Finding::wire).collect();
    json!({
        "revision": session.project().revision().get(),
        "findings": findings,
    })
}

/// The `render_preview` answer: the picture the shell drew, or the sentence that says why there is
/// none.
///
/// The bounds are checked in the order a caller pays for them: the size first, so a call asking for
/// a wall poster costs no upload and no render, and the encoded length after, because only an
/// encoder knows what a scene weighs. Both refuse — a clamp would answer a picture the call did not
/// ask for with nothing saying so (ADR 0228).
///
/// It is a free function because the window's door and the headless one answer it, and a second
/// reading of the caps is a second rule (§4.1 of `AGENTS.md`).
pub fn preview(session: &Session, request: &PreviewRequest, previewer: Option<&dyn Previewer>) -> Answer {
    let size = match PreviewSize::new(request.width, request.height) {
        Ok(size) => size,
        Err(sentence) => return Answer::refused(sentence),
    };
    let selection = request.selection();
    if let Err(sentence) = selection.validate(session.project()) {
        return Answer::refused(sentence);
    }
    let Some(previewer) = previewer else {
        return Answer::refused(NO_DEVICE);
    };
    let png = match previewer.preview(session, size, &selection) {
        Ok(png) => png,
        Err(sentence) => return Answer::refused(sentence),
    };
    if png.len() > MAX_BYTES {
        return Answer::refused(format!(
            "the picture encodes to {} bytes, over the {MAX_BYTES}-byte cap this tool sends: ask for a smaller size, or \
             read the scene with `query`",
            png.len()
        ));
    }
    Answer::ok(json!({
        "revision": session.project().revision().get(),
        "width": size.width,
        "height": size.height,
        "bytes": png.len(),
        "mime_type": MIME_PNG,
    }))
    .with_image(png)
}

/// The `materials` answer: one material-library operation over the workshop folder, or a traced
/// material preview picture (J34).
///
/// It shares the [`Workshop`] layer with the window and the CLI, so the JSON body, refusal sentence
/// and backup rule are one implementation. The preview needs the shell's device and goes through
/// the [`Previewer`] port like `render_preview`.
pub fn material_request(request: &MaterialRequest, workshop: &Workshop, previewer: Option<&dyn Previewer>) -> Answer {
    if let MaterialRequest::Preview { id, width, height, samples } = request {
        let catalog = match workshop.catalog() {
            Ok(catalog) => catalog,
            Err(error) => return Answer::refused(error.to_string()),
        };
        let Some(id) = materials::MaterialId::new(*id) else {
            return Answer::refused(format!("material {id} names no material; a material id is a positive number"));
        };
        let Some(record) = catalog.get(id) else {
            return Answer::refused(format!("{id} is not in the material libraries this workspace reads"));
        };
        let width = width.unwrap_or(materials::PREVIEW_WIDTH);
        let height = height.unwrap_or(materials::PREVIEW_HEIGHT);
        let samples = samples.unwrap_or(materials::PREVIEW_SAMPLES);
        if !(64..=1600).contains(&width) || !(64..=1600).contains(&height) {
            return Answer::refused(format!(
                "a material preview is {width} x {height} pixels; each side must be between 64 and 1600"
            ));
        }
        if samples == 0 || samples > 4096 {
            return Answer::refused(format!("a material preview takes 1 to 4096 samples per pixel, not {samples}"));
        }
        let Some(previewer) = previewer else {
            return Answer::refused(NO_DEVICE);
        };
        let png = match previewer.material_preview(record, &catalog, width, height, samples) {
            Ok(png) => png,
            Err(sentence) => return Answer::refused(sentence),
        };
        if png.len() > MAX_BYTES {
            return Answer::refused(format!(
                "the picture encodes to {} bytes, over the {MAX_BYTES}-byte cap this tool sends: ask for a smaller size",
                png.len()
            ));
        }
        return Answer::ok(json!({
            "id": id.get(),
            "name": record.name(),
            "width": width,
            "height": height,
            "samples": samples,
            "bytes": png.len(),
            "mime_type": MIME_PNG,
        }))
        .with_image(png);
    }
    match workshop.execute(request) {
        Ok(outcome) => Answer::ok(outcome.body),
        Err(error) => Answer::refused(error.to_string()),
    }
}

/// The `query` answer: the read model's own report, untouched.
pub fn asking(session: &Session, query: Query) -> Answer {
    match session.read(query) {
        Ok(answer) => Answer::ok(json!({
            "revision": session.project().revision().get(),
            "answer": answer,
        })),
        Err(error) => Answer::refused(error.to_string()),
    }
}

/// Writes a headless session's landed batch through `sink` and says what that came to.
///
/// A batch that left the document exactly as it was has nothing new to write, and a batch that did
/// not land — refused, rolled back, or planned — has nothing to write either.
fn write_landed(sink: &dyn SceneSink, session: &Session, report: &engine::BatchReport) -> Write {
    match report.landed() && report.content_changed() {
        true => write_through(sink, session),
        false => Write::Nothing,
    }
}

/// Writes the window's document when the caller asked, and refuses the ask when there is no path.
///
/// The tab is the person's, so a landed batch that nobody asked to save stays dirty: the answer says
/// `window` rather than writing a file behind their back (ADR 0005, X114). A caller that did ask is
/// answered with the file's own words, and a scene that was never saved is where the ask ends — a
/// caller cannot name a path, so the sentence names the person's act instead of a silent new file
/// (ADR 0188). A batch that landed and changed nothing still writes, because the document the
/// person is looking at may hold earlier work the caller is asking to keep.
fn write_asked(sink: Option<&dyn SceneSink>, session: &Session, report: &engine::BatchReport, asked: bool) -> Write {
    match (asked, report.landed(), sink) {
        (false, ..) => Write::Window,
        (true, false, _) => Write::Nothing,
        (true, true, None) => Write::NoPath,
        (true, true, Some(sink)) => write_through(sink, session),
    }
}

/// Hands the document to `sink` and says what the write came to.
fn write_through(sink: &dyn SceneSink, session: &Session) -> Write {
    match sink.save(session.project()) {
        Ok(()) => Write::Written,
        Err(message) => Write::Failed(message),
    }
}

/// The media type of the one picture this server sends.
const MIME_PNG: &str = "image/png";

/// The sentence `render_preview` answers with in a process that has no device behind it.
///
/// It names the machine's own answer — no adapter — because the caller's next move is either a
/// different door or a different machine, and neither is a retry.
const NO_DEVICE: &str = "this process has no device to draw with, so `render_preview` cannot answer: the picture is drawn by the shell, and this one has no GPU adapter. Every other tool works here";

/// The sentence a tool answers with when the session cannot be locked.
///
/// A poisoned lock means a call panicked while it held the document, which this tree denies; the
/// sentence exists so the client hears about it instead of a hung connection.
const BUSY: &str = "the session is unavailable: a previous call left it in a broken state";

/// One row of `command_list`: the id, the label, the world it serves and what it creates — and, for
/// the one id that was asked, the schema of its parameters.
///
/// There is no `enabled` column: a command writes wherever its own parameters are valid, and the
/// open product is the *interface's* condition, not the command's — a discovery surface that asked
/// it would tell a caller "no" about a request the dispatch accepts (ADR 0226). What the parameters
/// decide is left to `command_run`, whose refusal is the command's own sentence.
fn command_row(spec: engine::CommandSpec, schema: bool) -> Value {
    let mut row = json!({
        "id": spec.id(),
        "label": spec.label().text(Lang::En),
        "family": engine::Family::of(spec.id()).map(engine::Family::word),
    });
    if let Some(object) = row.as_object_mut() {
        if let Some(word) = spec.creation_word() {
            object.insert("creates".to_owned(), json!(word));
        }
        if schema {
            object.insert("params".to_owned(), spec.params_schema());
        }
    }
    row
}

/// The refusal a malformed request answers with, as the protocol's own invalid-parameters error.
pub(crate) fn tool_error(answer: Answer) -> ErrorData {
    let sentence =
        answer.body().get("error").and_then(Value::as_str).unwrap_or("the arguments cannot be read").to_owned();
    ErrorData::invalid_params(sentence, None)
}

/// The tool result a client reads: the JSON as text, the same JSON as a structured answer, and the
/// picture as a block of the protocol's own when the tool drew one.
pub(crate) fn result(answer: Answer) -> CallToolResult {
    let text = answer.body().to_string();
    let mut content = vec![ContentBlock::text(text)];
    if let Some(png) = answer.image() {
        content.push(ContentBlock::image(base64(png), MIME_PNG));
    }
    let mut result = if answer.failed() { CallToolResult::error(content) } else { CallToolResult::success(content) };
    result.structured_content = Some(answer.body().clone());
    result
}

impl ServerHandler for CommandServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(INSTRUCTIONS)
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, ErrorData>> + MaybeSendFuture + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(crate::tools::definitions())))
    }

    fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<CallToolResponse, ErrorData>> + MaybeSendFuture + '_ {
        std::future::ready(
            self.call(request.name.as_ref(), request.arguments).map(|answer| CallToolResponse::from(result(answer))),
        )
    }
}

/// A session handle and its sink, made from the pieces a caller already has.
///
/// A convenience for a door that owns a `Session` and a way to write it, so neither the command
/// line nor a test has to know how the server keeps them.
pub fn serve_session(
    session: Session,
    sink: Option<Arc<dyn SceneSink>>,
    previewer: Option<Arc<dyn Previewer>>,
) -> CommandServer {
    CommandServer::new(Arc::new(Mutex::new(session)), sink, previewer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_served_instructions_teach_show_material_and_the_inspect_state() {
        for phrase in [
            "show_material",
            "`id` or exact `name`",
            "`materials_tab`",
            "`materials`/`textures`/`procedural`",
            "never ask the person to click",
            "`ui_inspect`",
            "`open`, `tab`, `selected`",
            "`visible_rows`",
            "`filter`",
            "`kind`",
            "`include_hidden`",
            "`cursor`",
            "`limit`",
            "Materials window",
            "Settings",
            "Render place",
            "camera card",
            "assistant",
            "dialogs",
            "`open_target`",
            "`press`",
            "`focus_target`",
            "`type_target`",
            "`select_target`",
            "`reveal`",
            "`highlight`",
            "command-backed",
        ] {
            assert!(INSTRUCTIONS.contains(phrase), "the server instructions name {phrase:?}: {INSTRUCTIONS}");
        }
    }
}
