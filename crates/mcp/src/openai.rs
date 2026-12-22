//! The assistant's outbound wire: one OpenAI-compatible completion per call, and the key's homes.
//!
//! This is the adapter ADR 0189 decides: `POST {base_url}/chat/completions` with the model's name as
//! data, so a server on this machine and a provider on the internet are the same client pointed at a
//! different URL. No provider name appears in a type, a match arm or a default.
//!
//! Three promises the shape keeps, each with a test:
//!
//! - **A frame never waits.** [`OpenAi::ask`] spawns one thread for the request and returns; the
//!   answer arrives through a channel that [`OpenAi::take`] reads without blocking, so the window
//!   keeps drawing while the model thinks (ADR 0187's `ask`/`take`, ADR 0189's "blocking and small").
//! - **The key is not in the tree.** It comes from `Z3L_AGENT_KEY`, else from `agent-key` beside the
//!   settings file with no group or other bits; it never enters a log line, a refusal, a chat line
//!   or `settings.json`, and [`Endpoint`]'s `Debug` prints a marker instead of it.
//! - **The wire's batch is narrower than the server's.** The acting tool takes `steps` and nothing
//!   else: `dry_run` is the session's mode (ADR 0190), `save` is the person's own *Save*, and the
//!   product is the one the window has open. A cloud model chooses none of the three.
//!
//! The consent to send anything at all is the shell's, because it is a workspace setting: this crate
//! knows an endpoint, not whether the person agreed to it (ADR 0189).
//!
//! Changes when: the wire, the key's homes or the tool surface change.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use engine::{BatchStep, CommandRegistry, Query};
use materials::MaterialRequest;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use text::Lang;

use crate::chat::{BATCH_TOOL, BackendError, CHECKLIST_TOOL, ChatBackend, Conversation, Reply, ToolCall, Usage};
use crate::tools::{
    CommandListRequest, FindingsRequest, OpenRequest, StepRequest, TOOL_ACTION, TOOL_FINDINGS, TOOL_LIST,
    TOOL_MATERIALS, TOOL_OPEN, TOOL_QUERY, UiRequest,
};

/// The environment variable a key is read from first.
pub const KEY_ENV: &str = "Z3L_AGENT_KEY";

/// The file a key is read from second, in the folder the settings file lives in.
pub const KEY_FILE: &str = "agent-key";

/// The header a Go gateway routes on, named here once so the wire and its tests spell it the same.
pub const GO_SESSION_HEADER: &str = "x-opencode-session";

/// How long one request may take before the turn is told the endpoint stopped answering.
///
/// A completion on a large model is minutes, not seconds; a deadline that fires during a good answer
/// is worse than waiting, so the bound is generous and the person's Stop is the fast way out.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(180);

/// One endpoint: where a completion is asked for and which model answers it.
///
/// The key is deliberately not a field. It is read from its two homes when a message is sent, by
/// [`OpenAi::ask`], so a key written while the window runs is picked up by the next message and no
/// frame ever reads the file; a value that cannot be printed cannot be printed by accident.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    base_url: String,
    model: String,
}

impl Endpoint {
    /// An endpoint, as the two settings made it.
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self { base_url: base_url.into(), model: model.into() }
    }

    /// The base URL a request is sent under, as the settings carry it (`https://host/v1`).
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The model name the request asks for.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The URL one completion is posted to: the base URL with one trailing slash removed.
    pub fn chat_url(&self) -> String {
        format!("{}/chat/completions", self.base_url.trim_end_matches('/'))
    }

    /// Whether the endpoint names both parts of a request, so a turn can be asked at all.
    pub fn is_configured(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }

    /// The URL an endpoint's model list is read from: the base URL and `/models`.
    pub fn models_url(&self) -> String {
        format!("{}/models", self.base_url.trim_end_matches('/'))
    }
}

/// One model an endpoint lists, as its own `/models` answer names it.
///
/// The id is the only part a request needs; the name is what the person reads in the picker and is
/// the id again when the endpoint names none. No provider appears in either: both are the answer's
/// words (ADR 0235).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelInfo {
    /// The id a request asks for, spelled the way the endpoint spells it.
    pub id: String,
    /// The endpoint's own name for the model, or its id when it has none.
    pub name: String,
}

/// How many models one answer may name, so a hostile endpoint cannot fill the picker.
const MAX_MODELS: usize = 4096;

/// How much of a `/models` answer is read before it is refused as too big.
///
/// Measured 2026-11-23: the gateway's 105-model answer is 199 KiB, a fifth of this bound, and a
/// listing is read once when the person asks for it rather than on a frame (ADR 0235).
const MAX_LIST_BYTES: u64 = 4 << 20;

/// How long an endpoint is given to list its models.
///
/// A listing is a picker, not a completion: a person waiting for a list gives up in seconds, so the
/// bound is short and the request is retried by pressing the button again.
const LIST_TIMEOUT: Duration = Duration::from_secs(15);

/// One HTTP agent for every request of this crate: the OS TLS, a deadline and a status read as a
/// value so the provider's own sentence reaches the panel (ADR 0189, J21).
///
/// The agent names its TLS provider explicitly: [`ureq::tls::TlsProvider`] defaults to Rustls and
/// "is never picked up automatically", so an https endpoint would otherwise panic on the request
/// thread with the `rustls` feature off. `native-tls` is the provider this workspace compiles.
fn agent(timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    let config =
        ureq::Agent::config_builder().timeout_global(Some(timeout)).http_status_as_error(false).tls_config(tls).build();
    ureq::Agent::new_with_config(config)
}

/// The models `base_url` says it answers, from `GET {base}/models`.
///
/// This is the listing the settings page's picker reads: one blocking request, made off the frame by
/// the shell, that turns an address into the model ids a person can choose from instead of typing
/// from memory (ADR 0235). The key travels only when one of its homes holds one, because a gateway
/// that publishes its list answers without a key (measured 2026-11-23); a workspace with no key can
/// still see what an endpoint offers.
///
/// A Go gateway is sent its session header here too, because the routing it needs is the address's
/// property and not the message's (X124).
pub fn models(base_url: &str, folder: Option<&Path>) -> Result<Vec<ModelInfo>, BackendError> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(BackendError::new("the endpoint has no address to ask for its models"));
    }
    let endpoint = Endpoint::new(base, String::new());
    let mut request = agent(LIST_TIMEOUT).get(&endpoint.models_url()).header("Accept", "application/json");
    if let Ok(key) = key(folder) {
        request = request.header("Authorization", format!("Bearer {}", key.trim()));
    }
    if go_gateway(base) {
        request = request.header(GO_SESSION_HEADER, default_session());
    }
    let mut response = request.call().map_err(|error| refusal(&endpoint, &error))?;
    if !response.status().is_success() {
        let code = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MAX_ERROR_BYTES).read_to_string().unwrap_or_default();
        return Err(status_refusal(&endpoint, code, &body));
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_LIST_BYTES)
        .read_to_string()
        .map_err(|error| BackendError::new(format!("`{base}` did not answer its model list: {error}")))?;
    listed_models(&body)
}

/// The models a `/models` answer names, in the order the endpoint lists them.
///
/// Two envelopes are read, because one gateway answers both families: the OpenAI one
/// (`{"object":"list","data":[{"id":…,"name":…}]}`) and the Anthropic one
/// (`{"data":[{"type":"model","id":…,"display_name":…}]}`). Only `data[].id` is required: a row
/// without one is not a model a request can ask for, so it is skipped rather than shown as a choice
/// that cannot be sent.
fn listed_models(body: &str) -> Result<Vec<ModelInfo>, BackendError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| BackendError::new(format!("the endpoint's model list is not JSON: {error}")))?;
    let data = value
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| BackendError::new("the endpoint's answer names no models"))?;
    Ok(data
        .iter()
        .filter_map(|entry| {
            let id = entry.get("id").and_then(Value::as_str)?.trim();
            if id.is_empty() {
                return None;
            }
            let named = entry
                .get("name")
                .or_else(|| entry.get("display_name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty());
            Some(ModelInfo { id: id.to_owned(), name: named.unwrap_or(id).to_owned() })
        })
        .take(MAX_MODELS)
        .collect())
}

/// The key a request carries, from its first home or its second.
///
/// `Z3L_AGENT_KEY` wins; a file beside the settings is the second home, because a person who runs one
/// shell may prefer a file to an export. A file other users can read is refused rather than used
/// (ADR 0189): the sentence names the mode to set and never the key.
pub fn key(folder: Option<&Path>) -> Result<String, BackendError> {
    key_from(std::env::var(KEY_ENV).ok(), folder)
}

/// [`key`] with the environment handed in, so a test can drive both homes without touching a
/// process-global variable (this crate forbids `unsafe`, and `set_var` is unsafe in edition 2024).
pub fn key_from(environment: Option<String>, folder: Option<&Path>) -> Result<String, BackendError> {
    if let Some(value) = environment.map(|value| value.trim().to_owned()).filter(|value| !value.is_empty()) {
        return Ok(value);
    }
    let Some(folder) = folder else {
        return Err(no_key());
    };
    let path = folder.join(KEY_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Err(no_key()),
        Err(error) => {
            return Err(BackendError::new(format!("`{}` cannot be read: {error}", path.display())));
        }
    };
    let value = text.trim();
    if value.is_empty() {
        return Err(no_key());
    }
    if others_can_read(&path) {
        return Err(BackendError::new(format!(
            "`{}` is readable by other users: `chmod 600` it, or set `{KEY_ENV}`",
            path.display()
        )));
    }
    Ok(value.to_owned())
}

/// The sentence a workspace with no key reads, which names both homes and no secret.
fn no_key() -> BackendError {
    BackendError::new(format!(
        "the assistant has no key: set `{KEY_ENV}`, or write `{KEY_FILE}` with mode 0600 beside the settings"
    ))
}

/// Whether a file's permissions let someone other than its owner read it.
///
/// A permission check is a claim about a Unix mode; the other platforms carry an ACL this tree does
/// not inspect, so the file is trusted there and the environment stays the first home everywhere. A
/// file that cannot be stat'ed is not read either: the caller sees the read error instead.
#[cfg(unix)]
fn others_can_read(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o077 != 0)
}

/// [`others_can_read`] on a platform without Unix modes: the file is trusted.
#[cfg(not(unix))]
fn others_can_read(_path: &Path) -> bool {
    false
}

/// The model behind the panel, on the OpenAI-compatible wire.
pub struct OpenAi {
    endpoint: Endpoint,
    /// The settings folder the key's second home sits in, when the workspace has one.
    folder: Option<PathBuf>,
    /// This chat's stable id, sent as [`GO_SESSION_HEADER`] when the endpoint is a Go gateway. The
    /// name is the gateway's, not a setting: the person never sees it and no other provider is asked
    /// for it (ADR 0235).
    session: String,
    // Never printed: `ureq::Agent` has no useful `Debug` and a test that names the backend should
    // read the endpoint's own shape.
    agent: ureq::Agent,
    answer: Option<Receiver<Result<Reply, BackendError>>>,
}

/// The backend as a test's failure output and a log line read it: the endpoint, and no key.
impl fmt::Debug for OpenAi {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("OpenAi").field("endpoint", &self.endpoint).finish_non_exhaustive()
    }
}

impl OpenAi {
    /// A backend for `endpoint`, with the one agent every request of this session shares.
    ///
    /// The agent is [`agent`]'s: the OS TLS named explicitly and a status read as a value, so an
    /// https endpoint reaches the host instead of panicking on the request thread (J21, ADR 0189).
    pub fn new(endpoint: Endpoint, folder: Option<PathBuf>) -> Self {
        Self::with_session(endpoint, folder, String::new())
    }

    /// The same backend, keeping the chat's id for a gateway that routes on it.
    ///
    /// The id is opaque; one chat keeps one value for its whole life, so a gateway's routing and
    /// prompt cache survive a backend rebuilt by a settings change. An empty value gets a generated
    /// one, for a caller that did not make a chat (a test, a one-shot tool).
    pub fn with_session(endpoint: Endpoint, folder: Option<PathBuf>, session: String) -> Self {
        let session = if session.trim().is_empty() { default_session() } else { session };
        Self { endpoint, folder, session, agent: agent(REQUEST_TIMEOUT), answer: None }
    }

    /// The endpoint this backend asks, for the shell's consent and the panel's words.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
}

impl ChatBackend for OpenAi {
    fn ask(&mut self, transcript: &Conversation) {
        // The key is read here, once per message: a file nobody reads on a frame, and a key that is
        // never held by the backend while no message is being asked.
        let key = match key(self.folder.as_deref()) {
            Ok(key) => key,
            Err(error) => {
                self.answer = Some(ready(Err(error)));
                return;
            }
        };
        let body = request_body(&self.endpoint, transcript);
        let agent = self.agent.clone();
        let endpoint = self.endpoint.clone();
        let session = self.session.clone();
        // One piece at a time: a streamed answer is what the frame in front has not drawn yet, so
        // the worker waits for the frame instead of running a whole answer into a queue (J26). The
        // wait ends when the turn drops its receiver, which is what the person's stop does.
        let (sender, answer) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new().name("agent-request".to_owned()).spawn(move || {
            let _ = sender.send(answer_for(&agent, &endpoint, &key, &body, &session, &sender));
        });
        self.answer = Some(match spawned {
            Ok(_) => answer,
            // A thread that never started answers nothing, so the turn is handed the sentence now
            // instead of waiting for a frame that never comes.
            Err(error) => ready(Err(BackendError::new(format!("the assistant cannot start a request: {error}")))),
        });
    }

    fn take(&mut self) -> Option<Result<Reply, BackendError>> {
        let answer = self.answer.as_ref()?;
        match answer.try_recv() {
            Ok(result) => {
                // A piece of an answer leaves the request in flight, so the receiver stays until the
                // answer is whole: only the last reply of a stream ends it (J26).
                if result.as_ref().map(|reply| reply.more).unwrap_or(false) {
                    return Some(result);
                }
                self.answer = None;
                Some(result)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.answer = None;
                Some(Err(BackendError::new("the assistant's request ended without an answer")))
            }
        }
    }

    fn waiting(&self) -> bool {
        self.answer.is_none()
    }

    fn cancel(&mut self) {
        // The safe point for a request already sent: dropping the receiver makes the worker's send
        // fail, and the turn ends on this frame. A blocking TLS read cannot be aborted without a
        // socket handle, so the gateway may finish the request; its answer is nobody's.
        self.answer = None;
    }
}

/// A channel that already holds one answer, so a request that never started still answers.
fn ready(result: Result<Reply, BackendError>) -> Receiver<Result<Reply, BackendError>> {
    let (sender, answer) = mpsc::channel();
    let _ = sender.send(result);
    answer
}

/// The arguments of the wire's `command_batch`: the steps of one answer, in order.
///
/// Narrower than the served tool's [`crate::BatchRequest`] by design, and the doc comment below is
/// what a model reads: the three options the server accepts are not a model's to choose.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchCall {
    /// The steps of the answer, in the order they must run. One call is one undo entry.
    pub steps: Vec<StepRequest>,
}

/// The arguments of the wire's `todo_write`: the steps the model is working through.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChecklistCall {
    /// The checklist, oldest step first, in the model's own words.
    pub items: Vec<String>,
}

/// The request body of one completion: the system message, the transcript and the tools.
fn request_body(endpoint: &Endpoint, transcript: &Conversation) -> Value {
    let mut system = system_message();
    if !transcript.brief().trim().is_empty() {
        system.push_str("\n\nThe scene right now, live from the window; never ask the person to repeat it:\n");
        system.push_str(transcript.brief().trim());
    }
    let mut messages = vec![json!({ "role": "system", "content": system })];
    messages.extend(transcript.messages().iter().cloned());
    json!({
        "model": endpoint.model(),
        "messages": messages,
        "tools": tools(),
        "tool_choice": "auto",
        // The answer arrives as it is written, so a person who types "build me a wardrobe" watches
        // the words appear instead of a still line (J26). An endpoint that ignores the flag answers
        // the whole completion, which is read exactly as before.
        "stream": true,
        "stream_options": { "include_usage": true },
    })
}

/// The tools a model may call, with the schema each one's own argument type publishes.
///
/// Eight and not two: a write and a checklist, the three reads the tool server already publishes —
/// `command_list`, `query` and `inspect` — the shared `materials` library tool, the `ui_open` view
/// operation and the `ui_action` view-state operations. The reads, the materials tool and the view
/// tools are the same functions a foreign client calls, so a model in the panel and a model over
/// MCP read one answer (ADR 0185). Without them a model can only guess a command's parameter names,
/// and every guess that is wrong costs a whole batch and a request (J14 measured the guess; X130
/// measured the cost).
fn tools() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": BATCH_TOOL,
                "description": "Dispatch the steps of one answer as one batch and one undo entry, in \
                                order. A step names a stable command id and its parameters; a step \
                                that creates a node may be named with `as`, and a later step refers to \
                                it as {\"$ref\": \"<name>\"}. Every step runs, or a refusal takes the \
                                whole batch back. Whether the document is written is the person's own \
                                mode and not an argument: there is no `dry_run` and no `save` here.",
                "parameters": schema::<BatchCall>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": CHECKLIST_TOOL,
                "description": "Publish the steps you are working through, so the person watches the \
                                plan instead of guessing it. It changes no document: the list is chat \
                                state and is never undone.",
                "parameters": schema::<ChecklistCall>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_LIST,
                "description": "Read what this build can dispatch: every command id with its English \
                                label and the world it serves, plus the domain guide. Name one command \
                                with `command` to read the JSON Schema of its parameters — the field \
                                names, the unit of each and what the command refuses. Call it before \
                                you send a command whose parameters you have not read in this \
                                conversation: a step whose parameters do not match is refused and \
                                takes the whole batch back.",
                "parameters": schema::<CommandListRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_QUERY,
                "description": "Ask the open document a question and write nothing: the node tree, \
                                the node rows with geometry, bounds, materials and leftovers, \
                                one node's box or measured bounds, the parts table, the panel \
                                diagnostics, the niche around a point, `materials` — the records \
                                the workshop's catalogue carries, with the id a board or a band is \
                                named by and its thickness — or `render_materials`, the merged \
                                render library with ids, origins, read-only flags, channels and \
                                decor/roughness summaries. Call it to see what a batch left before \
                                you say what it did, and to name a material a command needs.",
                "parameters": schema::<Query>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_FINDINGS,
                "description": "Read the mistakes the rules can prove, in severity order: a part \
                                outside the product envelope, two bodies in the same place, a shelf \
                                that does not fit, a part that leaves its sheet. Call it after a \
                                build and before you speak.",
                "parameters": schema::<FindingsRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_MATERIALS,
                "description": "Work the workshop's render-material library through the same \
                                validated layer the Materials window and `z3l materials` use: one \
                                request whose `action` names the act. `list`, `libraries`, \
                                `textures` and `read` write nothing; `create` makes a Surface or \
                                Light with its immutable `kind`; `edit` changes named channels; \
                                `texture_generate` draws a tileable wood, parquet, laminate, \
                                marble, ceramic or fruit decor and can attach it as a Surface's \
                                decor in one request (`material`, optional `direction`); \
                                `texture_import`/`replace`/`rename`/`delete` manage textures; \
                                folders, libraries and packages have their own actions; `preview` \
                                traces one record when a device is available. Every mutation \
                                accepts `dry_run`. Never edit `library.json`, `libraries.json` \
                                or `textures/` directly. On this wire lengths are integer \
                                micrometres (tile width 600 mm is 600000), angles are millidegrees \
                                and colour channels are linear RGB 0..1. Dispatch \
                                `node.material.set` through `command_batch` to dress a node with the \
                                record; this tool never edits the scene.",
                "parameters": schema::<MaterialRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_OPEN,
                "description": "Open or focus a user-interface surface of the window the person is \
                                looking at as view state: `materials` for the Render place's \
                                Materials window, `render` for the active tab's Render place, \
                                `settings` for the Settings window and `assistant` for the \
                                assistant panel. Writes no document data, moves no revision and \
                                leaves no undo entry. Call it when the person asks to open a window \
                                or when showing the surface helps; if the answer says no window is \
                                attached, tell them the interface path instead.",
                "parameters": schema::<OpenRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_ACTION,
                "description": "Act on the window's view state the way a person does by hand, \
                                with no document write, no revision move and no undo entry: close \
                                a surface, switch tabs, show/hide/fold/unfold the scene tree or \
                                inspector, select nodes, find a node in the tree (and narrow it by \
                                search text), focus or fill the assistant input or tree filter, \
                                and press a named control (`assistant_toggle`, `assistant_stop`, \
                                `find_in_tree`). Every action is allowed in plan mode because it \
                                changes only what the window shows; it is named in the status line \
                                and its target is highlighted on screen for a moment. If the \
                                answer says no window is attached, tell the person the interface \
                                path instead.",
                "parameters": schema::<UiRequest>(),
            }
        },
    ])
}

/// One type's JSON Schema as the wire publishes it.
fn schema<T: JsonSchema>() -> Value {
    schemars::schema_for!(T).to_value()
}

/// What a model reads before its first call: the program, the plan, and the ids it may dispatch.
///
/// The domain is [`engine::guide`] — the same value `command_list` answers with, so the words cannot
/// drift between the two doors — and the ids come from the one registry, with one label each: the
/// whole catalogue is a few hundred tokens, where `command_list`'s schemas are not (J15).
fn system_message() -> String {
    let ids: serde_json::Map<String, Value> = CommandRegistry::new()
        .specs()
        .iter()
        .map(|spec| (spec.id().to_owned(), Value::String(spec.label().text(Lang::En).to_owned())))
        .collect();
    let index = Value::Object(ids);
    format!(
        "You are the assistant inside Z3L, a program a furniture maker uses to build cabinet furniture. \
         Answer the person in their language, in a few sentences. When they ask for a change, call \
         `{BATCH_TOOL}` once with every step of the answer: one call is one undo entry, and a refusal \
         takes the whole call back. Use `{CHECKLIST_TOOL}` to say which steps you are working through.\n\n\
         Read before you write. A command's fields and units are in its schema and nowhere else: before \
         a step whose parameters you have not read in this conversation, call `{TOOL_LIST}` with that \
         command id and read it. `{TOOL_QUERY}` answers what the document holds — the tree, a node's \
         box or measured bounds, the parts table, the diagnostics, and the workshop's catalogue of \
         materials, which is the only place a board's id and thickness come from — and \
         `{TOOL_FINDINGS}` answers the mistakes the rules can prove. Call both after a batch and before you say what it did. A \
         refusal is an answer you can act on: its sentence names the field or the unit, so fix that and \
         call again in the same turn instead of asking the person.\n\n\
         The scene brief below is live and authoritative: it names the root container, the open product \
         and the nodes with their ids. Never ask the person for an id, a unit or a side order that the \
         brief or the house convention answers. A free body belongs under the root and needs no product. \
         Sizes are millimetres in width × depth × height order unless the person says otherwise; convert \
         them to the command's micrometres yourself and never show micrometres to the person. When the \
         person gives the numbers, act in the same turn; ask only when a required value is absent and \
         no convention covers it. Three unequal sides are a box, not a cube: do not correct the person. \
         A placement is `{{\"translation\": [x, y, z], \"rotation\": [x, y, z, w]}}` with the identity \
         rotation `[0, 0, 0, 1]`, never a bare array; a box is one `object.cuboid.create` with all \
         three sides, never one body per face.\n\n\
         A person may attach up to four PNG, JPEG or WebP images to a message; they arrive beside the \
         text as image content parts. Read what they show when you can, and if the endpoint or model \
         refuses images say so plainly and ask for a text description instead of guessing.\n\n\
         You can open the program's own surfaces as view state with `{TOOL_OPEN}`: `materials` \
         opens the Render place's Materials window, `render` shows the Render place, `settings` \
         opens Settings and `assistant` opens the assistant panel. It writes no document data and \
         leaves no undo entry. Use `{TOOL_ACTION}` to switch tabs, show/hide/fold/unfold a side \
         panel, select or find nodes in the scene tree, focus or fill the assistant input or tree \
         filter, close a surface and press named controls; every view action works in plan mode and \
         the person sees the action named and its target highlighted. When someone asks how \
         to create procedural textures, give the concrete path Render → Materials window → Textures \
         tab → Generate texture…, mention the Procedural tab's emboss relief maps, and offer to do \
         the same work with `{TOOL_MATERIALS}` (`texture_generate` can draw and attach a decor in \
         one request; then `node.material.set` dresses a node). Never say the program cannot open a \
         window: call `{TOOL_OPEN}` when attached, and if it answers that no window is attached, \
         explain the interface path and offer the materials-tool alternative.\n\n\
         The program, as it describes itself:\n{guide}\n\n\
         The command ids of this build, each with its label:\n{catalogue}{skills}",
        guide = engine::guide(),
        catalogue = index,
        skills = crate::skills::system_section(),
    )
}

/// Whether `base_url` is an OpenCode Go gateway: those route on a session header the OpenAI wire
/// does not name, and the program knows it by the address rather than asking the person (ADR 0235).
///
/// The predicate is the gateway's own name and path, so the `zen/go/v1` and `inference/go/v1` forms
/// both match — measured 2026-11-23, both answer a model list and both refuse a completion without
/// the header — and no other endpoint is sent the header. It is public because a preset address is
/// a setting: the page that offers one and the wire that sends it have to agree, and a test asserts
/// they do.
pub fn go_gateway(base_url: &str) -> bool {
    let url = base_url.trim().to_ascii_lowercase();
    url.contains("opencode.ai") && url.contains("/go")
}

/// A stable id for a caller that did not make a chat, so a Go request never carries an empty header.
fn default_session() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SESSIONS: AtomicU64 = AtomicU64::new(1);
    let n = SESSIONS.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("z3l-{t:x}-{n:x}-{:x}", std::process::id())
}

/// One completion, on the thread [`OpenAi::ask`] started: the whole answer, or its pieces.
///
/// A piece of a streamed answer travels through `sender` as it arrives, so the panel draws the
/// model's words while it is still writing them; the answer the caller gets back is the whole of it
/// and the only thing that enters the history (J26).
fn answer_for(
    agent: &ureq::Agent,
    endpoint: &Endpoint,
    key: &str,
    body: &Value,
    session: &str,
    sender: &mpsc::SyncSender<Result<Reply, BackendError>>,
) -> Result<Reply, BackendError> {
    let mut request = agent
        .post(endpoint.chat_url())
        .header("Authorization", format!("Bearer {}", key.trim()))
        .header("Accept", "text/event-stream, application/json");
    if go_gateway(endpoint.base_url()) {
        request = request.header(GO_SESSION_HEADER, session);
    }
    let mut response = request.send_json(body).map_err(|error| refusal(endpoint, &error))?;
    if !response.status().is_success() {
        let code = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MAX_ERROR_BYTES).read_to_string().unwrap_or_default();
        return Err(status_refusal(endpoint, code, &body));
    }
    // The answer's own content type decides how it is read, not the flag that was sent: a gateway
    // that ignores `stream` answers one completion, and a client that insisted would lose it.
    if !answers_in_pieces(&response) {
        let value: Value = response.body_mut().read_json().map_err(|error| {
            BackendError::new(format!("`{}` did not answer with JSON: {error}", endpoint.base_url()))
        })?;
        return reply_from(&value);
    }
    read_stream(&mut response, endpoint, sender)
}

/// Whether this answer is a stream of events rather than one completion.
fn answers_in_pieces(response: &ureq::http::Response<ureq::Body>) -> bool {
    response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.to_ascii_lowercase().contains("text/event-stream"))
}

/// Reads one answer as it is written: a growing text, and the tool calls that end it.
///
/// The wire is the OpenAI one: `data:` lines carrying a JSON chunk each, `[DONE]` at the end, and a
/// `delta` whose `content` is the next piece of the words. A piece is drawn the moment it arrives,
/// because the whole point of a streamed answer is that a person reads it while it happens (J26).
/// The text sent with each piece is the answer **so far** and not the delta, so the panel replaces a
/// line instead of adding one per token.
fn read_stream(
    response: &mut ureq::http::Response<ureq::Body>,
    endpoint: &Endpoint,
    sender: &mpsc::SyncSender<Result<Reply, BackendError>>,
) -> Result<Reply, BackendError> {
    let mut reader = std::io::BufReader::new(response.body_mut().as_reader());
    let mut line = String::new();
    let mut said = String::new();
    let mut thinking = String::new();
    let mut calls: Vec<StreamedCall> = Vec::new();
    let mut usage: Option<Usage> = None;
    loop {
        line.clear();
        let read = std::io::BufRead::read_line(&mut reader, &mut line)
            .map_err(|error| BackendError::new(format!("`{}` cut the answer short: {error}", endpoint.base_url())))?;
        if read == 0 {
            break;
        }
        // Comments, ids and the event's own name say nothing a person reads; the payload is the
        // line that starts with `data:`.
        let Some(payload) = line.trim_end().strip_prefix("data:") else { continue };
        let payload = payload.trim();
        if payload.is_empty() {
            continue;
        }
        if payload == "[DONE]" {
            break;
        }
        let value: Value = serde_json::from_str(payload).map_err(|error| {
            BackendError::new(format!("`{}` sent a piece that is not JSON: {error}", endpoint.base_url()))
        })?;
        if let Some(reported) = value.get("usage").and_then(Usage::from_wire) {
            usage = Some(reported);
        }
        let choice = value.get("choices").and_then(Value::as_array).and_then(|choices| choices.first());
        let Some(delta) = choice.and_then(|choice| choice.get("delta")) else { continue };
        let text = delta_text(delta.get("content"));
        let reasoning = reasoning_of(delta);
        if !text.is_empty() {
            said.push_str(&text);
        }
        if !reasoning.is_empty() {
            thinking.push_str(&reasoning);
        }
        if !text.is_empty() || !reasoning.is_empty() {
            // A send fails only when the turn dropped the request, which is the person's stop: the
            // socket is let go of instead of reading an answer nobody will draw.
            let piece = Reply { text: said.clone(), reasoning: thinking.clone(), more: true, ..Reply::default() };
            if sender.send(Ok(piece)).is_err() {
                return Ok(Reply { text: said, reasoning: thinking, ..Reply::default() });
            }
        }
        collect_calls(delta.get("tool_calls"), &mut calls);
    }
    let mut reply = Reply { text: said, reasoning: thinking, usage, ..Reply::default() };
    for call in &calls {
        read_call(&call.as_wire(), &mut reply)?;
    }
    Ok(reply)
}

/// One streamed tool call, assembled from the fragments the wire spreads it over.
///
/// A streamed call arrives as pieces: the id once, the name once, and the arguments a few characters
/// at a time. What the turn reads is the call they add up to, so the fragments are collected and the
/// same reader parses the whole.
#[derive(Debug, Default)]
struct StreamedCall {
    id: String,
    name: String,
    arguments: String,
}

impl StreamedCall {
    /// The call as the non-streamed wire carries it, so one reader parses both shapes.
    fn as_wire(&self) -> Value {
        let function = json!({ "name": self.name, "arguments": self.arguments });
        match self.id.is_empty() {
            true => json!({ "function": function }),
            false => json!({ "id": self.id, "function": function }),
        }
    }
}

/// How many streamed calls one answer may name, so a broken index cannot grow the list without end.
const MAX_STREAMED_CALLS: usize = 32;

/// Adds one chunk's tool-call fragments to `calls`, by the index the wire sends them under.
fn collect_calls(deltas: Option<&Value>, calls: &mut Vec<StreamedCall>) {
    let Some(deltas) = deltas.and_then(Value::as_array) else { return };
    for delta in deltas {
        let index = delta.get("index").and_then(Value::as_u64).and_then(|index| usize::try_from(index).ok());
        let Some(index) = index.filter(|index| *index < MAX_STREAMED_CALLS) else { continue };
        if calls.len() <= index {
            calls.resize_with(index.saturating_add(1), StreamedCall::default);
        }
        let Some(call) = calls.get_mut(index) else { continue };
        if let Some(id) = delta.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()) {
            call.id.push_str(id);
        }
        let function = delta.get("function");
        if let Some(name) = function.and_then(|function| function.get("name")).and_then(Value::as_str) {
            call.name.push_str(name);
        }
        if let Some(arguments) = function.and_then(|function| function.get("arguments")).and_then(Value::as_str) {
            call.arguments.push_str(arguments);
        }
    }
}

/// The words one streamed chunk adds, exactly as they were sent.
///
/// It is [`words`] without the trim: a delta carries the spaces between the words, and trimming each
/// piece would run the answer's words together.
fn delta_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => {
            parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).collect::<Vec<&str>>().join("")
        }
        _ => String::new(),
    }
}

/// The reasoning text one message or streamed delta carries, if any (J40).
///
/// OpenAI-compatible providers spell it differently: `reasoning_content` or `reasoning`, either a
/// string or a list of text parts. A message without any of those fields reports nothing.
fn reasoning_of(message: &Value) -> String {
    for key in ["reasoning_content", "reasoning", "thinking"] {
        let Some(value) = message.get(key) else { continue };
        match value {
            Value::String(text) => return text.clone(),
            Value::Array(parts) => {
                return parts
                    .iter()
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<&str>>()
                    .join("");
            }
            _ => {}
        }
    }
    String::new()
}

/// How much of a provider's refusal is read before the sentence is built.
const MAX_ERROR_BYTES: u64 = 4096;

/// How many characters of the provider's message a refusal carries, so a page never floods the chat.
const MAX_ERROR_CHARS: usize = 300;

/// A status the endpoint answered: the code and, when the body carries one, the provider's sentence.
fn status_refusal(endpoint: &Endpoint, code: u16, body: &str) -> BackendError {
    let sentence = match provider_message(body) {
        Some(message) => format!("`{}` answered HTTP {code}: {message}", endpoint.base_url()),
        None => format!("`{}` answered HTTP {code}", endpoint.base_url()),
    };
    BackendError::new(sentence)
}

/// The provider's own sentence from an error body: OpenAI's `error.message`, a bare `message`, or
/// nothing. Whitespace is folded and the text is capped, so a refusal stays one readable line.
fn provider_message(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    let message = value
        .get("error")
        .and_then(|error| error.get("message"))
        .or_else(|| value.get("message"))
        .and_then(Value::as_str)?
        .trim();
    if message.is_empty() {
        return None;
    }
    let folded = message.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(folded.chars().take(MAX_ERROR_CHARS).collect())
}

/// Why a request failed, in one sentence that names the endpoint and never the key.
///
/// A status is not routed here: [`complete`] reads its body first, because the code alone was the
/// reason a gateway's `MissingSessionID` stayed invisible (J23).
fn refusal(endpoint: &Endpoint, error: &ureq::Error) -> BackendError {
    let sentence = match error {
        ureq::Error::Timeout(_) => {
            format!("`{}` did not answer within {} seconds", endpoint.base_url(), REQUEST_TIMEOUT.as_secs())
        }
        other => format!("`{}` could not be reached: {other}", endpoint.base_url()),
    };
    BackendError::new(sentence)
}

/// The reply one completion holds: its words, its checklist and the batch its tool calls name.
fn reply_from(value: &Value) -> Result<Reply, BackendError> {
    let message = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message"))
        .ok_or_else(|| BackendError::new("the endpoint answered no choice: the reply has no message to read"))?;
    let mut reply = Reply {
        text: words(message.get("content")),
        reasoning: reasoning_of(message),
        usage: value.get("usage").and_then(Usage::from_wire),
        ..Reply::default()
    };
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for call in calls {
            read_call(call, &mut reply)?;
        }
    }
    Ok(reply)
}

/// The words of one message, whether the endpoint sent a string or a list of parts.
fn words(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(text)) => text.trim().to_owned(),
        Some(Value::Array(parts)) => {
            let joined: Vec<&str> = parts
                .iter()
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .collect();
            joined.join("\n")
        }
        _ => String::new(),
    }
}

/// One tool call, added to `reply`: the call itself, and what the turn reads out of it.
///
/// Every call is kept whole, because it is what the history is sent back with. A batch is also read
/// into steps and a checklist into items; a read is not parsed here at all — the door that answers
/// it parses the call, so its refusal is in the model's history instead of in the turn's end. An
/// argument list that cannot be read becomes a fault on the call, which the turn answers the same
/// way: a model that mistyped one key is told which key, in the same turn.
fn read_call(call: &Value, reply: &mut Reply) -> Result<(), BackendError> {
    let function = call
        .get("function")
        .ok_or_else(|| BackendError::new("the endpoint sent a tool call with no function: nothing to dispatch"))?;
    let name = function.get("name").and_then(Value::as_str).unwrap_or_default().to_owned();
    let id = call.get("id").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| format!("call-{name}"));
    let (arguments, unreadable) = match function.get("arguments") {
        // The wire sends the arguments as a JSON string; a gateway that sends the object itself is
        // read the same way rather than refused.
        Some(Value::String(text)) => match serde_json::from_str::<Value>(text) {
            Ok(value) => (value, None),
            Err(error) => (json!({}), Some(format!("`{name}` was called with arguments that are not JSON: {error}"))),
        },
        Some(value) => (value.clone(), None),
        None => (json!({}), None),
    };
    let reading = |sentence: String| ToolCall::new(id.clone(), name.clone(), arguments.clone()).faulted(sentence);
    let mut recorded = ToolCall::new(id.clone(), name.clone(), arguments.clone());
    match name.as_str() {
        BATCH_TOOL => match unreadable {
            Some(sentence) => reply.tool_calls.push(reading(sentence)),
            None => match serde_json::from_value::<BatchCall>(arguments.clone()) {
                Ok(call) => {
                    reply.calls.extend(call.steps.into_iter().map(step_of));
                    reply.tool_calls.push(recorded);
                }
                Err(error) => reply
                    .tool_calls
                    .push(reading(format!("`{name}` was called with arguments it does not take: {error}"))),
            },
        },
        CHECKLIST_TOOL => match unreadable {
            Some(sentence) => reply.tool_calls.push(reading(sentence)),
            None => match serde_json::from_value::<ChecklistCall>(arguments.clone()) {
                Ok(call) => {
                    reply.checklist.extend(call.items);
                    reply.tool_calls.push(recorded);
                }
                Err(error) => reply
                    .tool_calls
                    .push(reading(format!("`{name}` was called with arguments it does not take: {error}"))),
            },
        },
        _ => {
            recorded.fault = unreadable;
            reply.tool_calls.push(recorded);
        }
    }
    Ok(())
}

/// One wire step as the engine's step, with the name a later step may refer to.
fn step_of(step: StepRequest) -> BatchStep {
    match step.name {
        Some(name) => BatchStep::new(step.command, step.params).named(name),
        None => BatchStep::new(step.command, step.params),
    }
}

/// An answer shaped the way the wire carries it, for the tests that never start a request.
#[cfg(test)]
impl Reply {
    /// This reply as one completion's answer body: its words and every call it made.
    fn into_wire(self) -> serde_json::Value {
        let calls: Vec<Value> = self
            .tool_calls
            .iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": { "name": call.name, "arguments": call.arguments.to_string() },
                })
            })
            .collect();
        let content = if self.text.trim().is_empty() { Value::Null } else { Value::String(self.text) };
        json!({ "choices": [{ "message": { "content": content, "tool_calls": calls } }] })
    }
}

/// The module's tests: a stub endpoint on this machine, and a turn driven to its end.
#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use std::time::{Duration, Instant};

    use engine::Session;
    use model::Id;
    use serde_json::json;

    use super::*;
    use crate::chat::tests::session as fixture;
    use crate::chat::{Speaker, Turn};

    /// Drives one turn to its end, sleeping between frames so the worker can answer.
    ///
    /// It is the shell's half of `Turn::advance`: one scope per message, every batch inside it, and
    /// the scope closed when the turn is over.
    fn drive(backend: &mut dyn ChatBackend, session: &mut Session) -> Conversation {
        let scope = session.edit_scope();
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename the side");
        let mut turn = Turn::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut door = crate::reads::MessageDoor::new(session, scope);
        while !turn.is_done() && Instant::now() < deadline {
            turn.advance(backend, &mut conversation, Lang::En, &mut door);
            std::thread::sleep(Duration::from_millis(2));
        }
        session.end_edit();
        assert!(turn.is_done(), "the turn ended before its deadline");
        conversation
    }

    fn name(session: &Session, panel: Id) -> Option<String> {
        session.project().node(panel).map(|node| node.name().to_owned())
    }

    /// A scratch folder holding `agent-key` with owner-only permissions, and the key's text.
    ///
    /// It is the file home the tests read, so the request a stub receives carries a key that came
    /// through the same path a person's does.
    fn keyed(name: &str) -> PathBuf {
        let directory = testkit::scratch_dir(name);
        std::fs::create_dir_all(&directory).expect("scratch");
        let path = directory.join(KEY_FILE);
        std::fs::write(&path, KEY_TEXT).expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("mode");
        }
        directory
    }

    /// The key every stub test sends.
    const KEY_TEXT: &str = "sk-test-secret";

    #[test]
    fn a_turn_reaches_the_stub_and_lands_one_undo_entry() {
        let (session_id, panel) = fixture();
        let mut session = session_id;
        let (url, requests) = testkit::stub_endpoint(testkit::batch_answer(panel, "Left"));
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-turn")));

        let conversation = drive(&mut backend, &mut session);

        let request = requests.recv_timeout(Duration::from_secs(5)).expect("the stub was asked");
        assert_eq!(request["model"], "stub-model", "the model name is data: {request}");
        assert_eq!(
            request["messages"][0]["role"], "system",
            "the guide reaches the model before its first call: {request}"
        );
        let offered: Vec<&str> = request["tools"]
            .as_array()
            .map(|tools| tools.iter().filter_map(|tool| tool["function"]["name"].as_str()).collect::<Vec<&str>>())
            .unwrap_or_default();
        assert_eq!(
            offered,
            vec![
                BATCH_TOOL,
                CHECKLIST_TOOL,
                TOOL_LIST,
                TOOL_QUERY,
                TOOL_FINDINGS,
                TOOL_MATERIALS,
                TOOL_OPEN,
                TOOL_ACTION
            ],
            "one write, one checklist, the three reads, the materials tool and the view operation"
        );
        assert_eq!(name(&session, panel).as_deref(), Some("Left"), "the answer landed");
        session.undo().expect("the whole answer is one entry");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "one undo takes the answer back");
        assert!(
            conversation
                .lines()
                .iter()
                .any(|line| line.speaker == Speaker::Agent && line.text.starts_with("Renaming the side")),
            "the model's words are in the conversation"
        );
        assert!(
            conversation.lines().iter().any(|line| line.text.contains("as one undo entry")),
            "the turn reports what it did: {:?}",
            conversation.lines()
        );
    }

    fn sample_image() -> crate::ImageAttachment {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&640u32.to_be_bytes());
        bytes.extend_from_slice(&480u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        crate::ImageAttachment::from_bytes("cabinet.png", bytes).expect("a PNG")
    }

    #[test]
    fn an_attached_image_reaches_the_wire_as_a_multimodal_user_message() {
        let mut transcript = Conversation::new();
        transcript.push_with_images(Speaker::Person, "look at this", &[sample_image()]).expect("an image attaches");
        let body = request_body(&Endpoint::new("https://api.example.com/v1", "m"), &transcript);
        let message = body["messages"].as_array().and_then(|messages| messages.last()).expect("the user message");
        assert_eq!(message["role"], "user");
        let parts = message["content"].as_array().expect("multimodal content parts");
        assert_eq!(parts[0]["type"], "text");
        assert_eq!(parts[0]["text"], "look at this");
        assert_eq!(parts[1]["type"], "image_url");
        let url = parts[1]["image_url"]["url"].as_str().expect("a data URL");
        assert!(url.starts_with("data:image/png;base64,iVBORw0KGgo"), "{url}");
        assert!(!url.contains('\u{89}'), "the bytes are carried as base64, never raw");
    }

    #[test]
    fn a_stub_endpoint_receives_the_attached_image_in_the_request_body() {
        let (url, requests) = testkit::stub_endpoint(Reply::saying("I see the cabinet").into_wire());
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-attach")));
        let mut transcript = Conversation::new();
        transcript.push_with_images(Speaker::Person, "what is this?", &[sample_image()]).expect("an image attaches");
        backend.ask(&transcript);
        let request = requests.recv_timeout(Duration::from_secs(5)).expect("the stub was asked");
        let message = request["messages"].as_array().and_then(|messages| messages.last()).expect("the user message");
        let parts = message["content"].as_array().expect("multimodal parts");
        assert_eq!(
            parts[1]["image_url"]["url"].as_str().map(|url| url.starts_with("data:image/png;base64,")),
            Some(true)
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut answer = None;
        while Instant::now() < deadline && answer.is_none() {
            answer = backend.take();
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(answer.expect("an answer").expect("spoken").text, "I see the cabinet");
    }

    #[test]
    fn usage_is_parsed_from_a_whole_reply_and_from_the_last_streamed_chunk() {
        let whole = reply_from(&json!({
            "choices": [{ "message": { "content": "done" } }],
            "usage": { "prompt_tokens": 11, "completion_tokens": 7, "total_tokens": 18, "prompt_tokens_details": { "cached_tokens": 3 } }
        }))
        .expect("a whole reply");
        let usage = whole.usage.expect("usage reported");
        assert_eq!(
            (usage.prompt_tokens, usage.completion_tokens, usage.total_tokens, usage.cached_tokens),
            (Some(11), Some(7), Some(18), Some(3))
        );

        let (url, _requests) = testkit::stub_events(vec![
            json!({ "choices": [{ "delta": { "content": "hi" } }] }).to_string(),
            json!({ "choices": [], "usage": { "prompt_tokens": 4, "completion_tokens": 2, "total_tokens": 6 } })
                .to_string(),
        ]);
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-usage")));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "say hi");
        backend.ask(&transcript);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut last = None;
        while Instant::now() < deadline {
            if let Some(answer) = backend.take() {
                let reply = answer.expect("a streamed reply");
                if reply.more {
                    continue;
                }
                last = Some(reply);
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let reply = last.expect("the stream ended");
        assert_eq!(reply.text, "hi");
        let usage = reply.usage.expect("the final chunk's usage");
        assert_eq!((usage.prompt_tokens, usage.completion_tokens, usage.total_tokens), (Some(4), Some(2), Some(6)));

        let absent = reply_from(&json!({ "choices": [{ "message": { "content": "no usage" } }] })).expect("reply");
        assert_eq!(absent.usage, None, "a backend that reports nothing leaves usage absent");
    }

    #[test]
    fn reasoning_is_read_from_non_streaming_and_streamed_replies_without_mixing_the_answer() {
        let whole = reply_from(&json!({
            "choices": [{ "message": { "content": "The answer", "reasoning_content": "First thought" } }]
        }))
        .expect("a reply with reasoning");
        assert_eq!(whole.text, "The answer");
        assert_eq!(whole.reasoning, "First thought");
        let plain =
            reply_from(&json!({ "choices": [{ "message": { "content": "Just the answer" } }] })).expect("plain");
        assert_eq!(plain.reasoning, "", "a model without reasoning reports none");

        let (url, _requests) = testkit::stub_events(vec![
            json!({ "choices": [{ "delta": { "reasoning_content": "Check " } }] }).to_string(),
            json!({ "choices": [{ "delta": { "reasoning_content": "the shelf." } }] }).to_string(),
            json!({ "choices": [{ "delta": { "content": "It fits." } }] }).to_string(),
        ]);
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-reasoning")));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "does it fit?");
        backend.ask(&transcript);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut pieces = Vec::new();
        while Instant::now() < deadline {
            if let Some(answer) = backend.take() {
                let reply = answer.expect("a streamed reply");
                let done = !reply.more;
                pieces.push(reply);
                if done {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(pieces.iter().any(|piece| piece.reasoning == "Check "), "reasoning streams live");
        assert!(pieces.iter().any(|piece| piece.reasoning == "Check the shelf."));
        let last = pieces.last().expect("the answer");
        assert_eq!(last.reasoning, "Check the shelf.");
        assert_eq!(last.text, "It fits.", "the answer stays separate from reasoning");
    }

    #[test]
    fn the_system_message_teaches_the_material_window_path_and_the_view_tool() {
        let message = system_message();
        assert!(
            message.contains("Render → Materials window → Textures tab → Generate texture"),
            "the concrete window path is in the system message"
        );
        assert!(message.contains("Procedural tab"), "the emboss relief maps are named too");
        assert!(message.contains(TOOL_OPEN), "the model knows it can open a surface");
        assert!(message.contains(TOOL_ACTION), "and act on the window's view state");
        assert!(message.contains(TOOL_MATERIALS), "and that it can do the work through the materials tool");
        let offered = tools();
        let names: Vec<&str> = offered
            .as_array()
            .map(|tools| tools.iter().filter_map(|tool| tool["function"]["name"].as_str()).collect())
            .unwrap_or_default();
        assert!(names.contains(&TOOL_MATERIALS), "the wire exposes the materials tool: {names:?}");
        assert!(names.contains(&TOOL_OPEN), "the wire exposes the view open tool: {names:?}");
        assert!(names.contains(&TOOL_ACTION), "and the view action tool: {names:?}");
    }

    #[test]
    fn changing_the_base_url_and_the_model_alone_reaches_another_endpoint() {
        // ADR 0189: a local server is the same client pointed elsewhere, so nothing but the two
        // settings may decide who answers.
        let (mut session, panel) = fixture();
        let (first_url, first_requests) = testkit::stub_endpoint(testkit::batch_answer(panel, "Left"));
        let (second_url, second_requests) = testkit::stub_endpoint(Reply::saying("nothing to do").into_wire());
        let mut first = OpenAi::new(Endpoint::new(first_url, "model-a"), Some(keyed("openai-first")));
        let mut second = OpenAi::new(Endpoint::new(second_url, "model-b"), Some(keyed("openai-second")));

        let _ = drive(&mut first, &mut session);
        drive_half(&mut second, &mut session);

        assert_eq!(first_requests.recv_timeout(Duration::from_secs(5)).expect("the first stub")["model"], "model-a");
        assert_eq!(second_requests.recv_timeout(Duration::from_secs(5)).expect("the second stub")["model"], "model-b");
    }

    /// Waits for the worker's answer, the way a frame reads it across several frames.
    fn wait(backend: &mut OpenAi) -> Option<Result<Reply, BackendError>> {
        for _ in 0..500 {
            if let Some(answer) = backend.take() {
                return Some(answer);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    /// One frame of a turn, which is all a backend needs to have started its request.
    fn drive_half(backend: &mut dyn ChatBackend, session: &mut Session) {
        let scope = session.edit_scope();
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "hello");
        let mut turn = Turn::new();
        let mut door = crate::reads::MessageDoor::new(session, scope);
        turn.advance(backend, &mut conversation, Lang::En, &mut door);
        std::thread::sleep(Duration::from_millis(20));
        turn.advance(backend, &mut conversation, Lang::En, &mut door);
        session.end_edit();
    }

    #[test]
    fn the_model_list_is_asked_at_models_and_reads_both_envelopes() {
        // ADR 0235: the picker is the endpoint's own answer, not a table in the program. One gateway
        // answers the OpenAI envelope and the Anthropic one for the same models, so both are read
        // and `data[].id` is the only part a request needs.
        let openai = json!({ "object": "list", "data": [
            { "id": "deepseek-v4.1-flash", "object": "model", "name": "DeepSeek V4.1 Flash" },
            { "id": "glm-5.3" },
            { "name": "a row with no id is not a model" },
        ] });
        let (url, requests) = testkit::stub_endpoint_request(openai);
        let listed = models(&url, Some(&keyed("openai-models"))).expect("the stub lists its models");
        assert_eq!(
            listed,
            [
                ModelInfo { id: "deepseek-v4.1-flash".to_owned(), name: "DeepSeek V4.1 Flash".to_owned() },
                ModelInfo { id: "glm-5.3".to_owned(), name: "glm-5.3".to_owned() },
            ],
            "the endpoint's order, its own names, and the id where it names none"
        );
        let request = requests.recv_timeout(Duration::from_secs(5)).expect("the stub was asked");
        assert_eq!(request.path, "/v1/models", "the list is read at `{{base}}/models`");
        assert!(
            request.headers.iter().any(|(name, _)| name == "authorization"),
            "a workspace with a key sends it: {:?}",
            request.headers
        );

        let anthropic = json!({ "data": [
            { "type": "model", "id": "big-pickle", "display_name": "Big Pickle", "created_at": "2025-10-17" },
        ] });
        let (url, _requests) = testkit::stub_endpoint(anthropic);
        let listed = models(&url, None).expect("a workspace with no key still reads the list");
        assert_eq!(listed, [ModelInfo { id: "big-pickle".to_owned(), name: "Big Pickle".to_owned() }]);
    }

    #[test]
    fn a_model_list_that_is_not_one_is_a_sentence_not_a_panic() {
        assert!(listed_models("{\"nope\":true}").is_err(), "an answer with no `data` names no models");
        assert!(listed_models("not json").is_err(), "an answer that is not JSON is refused");
        assert_eq!(listed_models("{\"data\":[]}"), Ok(Vec::new()), "an empty list is an answer, not an error");
        let (url, _requests) = testkit::stub_endpoint_status(401, r#"{"error":{"message":"Invalid credential"}}"#);
        let error = models(&url, None).expect_err("a refusal is not a list");
        assert!(
            error.sentence().contains("401") && error.sentence().contains("Invalid credential"),
            "the provider's own sentence reaches the page: {}",
            error.sentence()
        );
    }

    #[test]
    fn a_go_gateway_is_sent_its_session_header_by_the_listing_too() {
        // The routing is the address's property, so the list that a Go gateway publishes is asked
        // with the same header its completions carry; another address is not given it (X124).
        let (url, requests) = testkit::stub_endpoint_request(json!({ "data": [] }));
        let go_url = url.replace("127.0.0.1", "opencode.ai@127.0.0.1").replace("/v1", "/go/v1");
        let _ = models(&go_url, None).expect("the stub lists no models");
        let request = requests.recv_timeout(Duration::from_secs(5)).expect("the stub was asked");
        assert!(
            request.headers.iter().any(|(name, _)| name == GO_SESSION_HEADER),
            "the Go gateway carries a session id: {:?}",
            request.headers
        );
    }

    #[test]
    fn an_opencode_go_endpoint_carries_its_session_and_another_endpoint_does_not() {
        // X124: the owner's Go gateway answered 400 MissingSessionID while the same curl worked. The
        // gateway routes on a header the OpenAI wire does not name, so the program names it by the
        // address and sends one stable id per chat. No header field is offered, and no other
        // endpoint is given the header.
        let (mut session, panel) = fixture();
        let (url, requests) = testkit::stub_endpoint_request(testkit::batch_answer(panel, "Left"));
        // The predicate is by gateway name and path; point that shape at the loopback stub.
        let go_url = url.replace("127.0.0.1", "opencode.ai@127.0.0.1").replace("/v1", "/go/v1");
        let mut backend =
            OpenAi::with_session(Endpoint::new(go_url, "stub-model"), Some(keyed("openai-go")), "ses_1".to_owned());
        let _ = drive(&mut backend, &mut session);
        let request = requests.recv_timeout(Duration::from_secs(5)).expect("the stub was asked");
        assert!(
            request.headers.iter().any(|(name, value)| name == "x-opencode-session" && value == "ses_1"),
            "the Go gateway carries the chat's id: {:?}",
            request.headers
        );

        let (mut session, panel) = fixture();
        let (url, requests) = testkit::stub_endpoint_request(testkit::batch_answer(panel, "Left"));
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-plain")));
        let _ = drive(&mut backend, &mut session);
        let request = requests.recv_timeout(Duration::from_secs(5)).expect("the stub was asked");
        assert!(
            !request.headers.iter().any(|(name, _)| name == "x-opencode-session"),
            "another endpoint is not sent the gateway's header: {:?}",
            request.headers
        );
    }

    #[test]
    fn a_streamed_answer_arrives_in_pieces_and_lands_one_batch() {
        // J26: a person who asks for a wardrobe watches the model say what it is doing. The endpoint
        // answers in events, the pieces reach the panel as they arrive, and the batch they add up to
        // is one undo entry — the words are drawn once, not once per token.
        let (mut session, panel) = fixture();
        let arguments = json!({
            "steps": [{ "command": "node.rename", "params": { "node": panel.get(), "name": "Left" } }]
        })
        .to_string();
        let (head, tail) = arguments.split_at(arguments.len() / 2);
        let events = vec![
            json!({ "choices": [{ "delta": { "content": "Renaming" } }] }).to_string(),
            json!({ "choices": [{ "delta": { "content": " the side." } }] }).to_string(),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "call-batch", "function": { "name": "command_batch", "arguments": "" } }] } }] })
                .to_string(),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": head } }] } }] })
                .to_string(),
            json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "function": { "arguments": tail } }] } }] })
                .to_string(),
            json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }] }).to_string(),
            "[DONE]".to_owned(),
        ];
        let (url, requests) = testkit::stub_events(events);
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-stream")));
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "rename the side");
        let mut turn = Turn::new();
        let scope = session.edit_scope();
        let mut door = crate::reads::MessageDoor::new(&mut session, scope);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut drawn: Vec<String> = Vec::new();
        while !turn.is_done() && Instant::now() < deadline {
            turn.advance(&mut backend, &mut conversation, Lang::En, &mut door);
            for line in conversation.lines() {
                if line.speaker == Speaker::Agent && drawn.last() != Some(&line.text) {
                    drawn.push(line.text.clone());
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        session.end_edit();

        let request = requests.recv_timeout(Duration::from_secs(5)).expect("the stub was asked");
        assert_eq!(request.body["stream"], true, "the answer is asked for as it is written: {}", request.body);
        assert!(turn.is_done(), "the turn ended before its deadline");
        assert!(drawn.len() > 1, "the words were drawn more than once, each time longer: {drawn:?}");
        assert_eq!(
            drawn.last().map(String::as_str),
            Some("Renaming the side."),
            "one line holds the answer: {drawn:?}"
        );
        assert_eq!(name(&session, panel).as_deref(), Some("Left"), "the batch the call assembled landed");
        session.undo().expect("the whole answer is one entry");
        assert_eq!(name(&session, panel).as_deref(), Some("Side"), "and one undo takes it back");
        let spoken = conversation.lines().iter().filter(|line| line.speaker == Speaker::Agent).count();
        assert_eq!(spoken, 1, "the answer is one line, not one per piece");
    }

    #[test]
    fn a_stop_drops_the_answer_in_flight() {
        // The person's Stop must end the turn now, not at the provider's time. Dropping the receiver
        // is the backend's safe point; the turn pushes its stopped line on the same frame.
        let (url, _requests) = testkit::stub_endpoint(Reply::saying("ok").into_wire());
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-cancel")));
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "hello");
        backend.ask(&conversation);
        assert!(!backend.waiting(), "the request is in flight");
        backend.cancel();
        assert!(backend.waiting(), "the stop takes the answer away");
        assert!(backend.take().is_none(), "and nothing is handed to the turn");
    }

    #[test]
    fn a_status_refusal_carries_the_providers_own_sentence() {
        // The owner's go gateway answered 400 `MissingSessionID`; the panel read only "HTTP 400"
        // because the body was discarded. The refusal now carries the provider's sentence, capped,
        // and still never the key.
        let body = r#"{"type":"error","error":{"type":"MissingSessionID","message":"Request is missing x-opencode-session and cannot be routed efficiently."}}"#;
        let (url, _requests) = testkit::stub_endpoint_status(400, body);
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-refusal")));
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "hello");

        backend.ask(&conversation);
        let error = wait(&mut backend).expect("the turn answers").expect_err("HTTP 400 is a refusal");

        assert!(error.sentence().contains("HTTP 400"), "{}", error.sentence());
        assert!(
            error.sentence().contains("x-opencode-session"),
            "the provider's own words reach the panel: {}",
            error.sentence()
        );
        assert!(!error.sentence().contains(KEY_TEXT), "the refusal never names the key");
    }

    #[test]
    fn the_scene_brief_and_the_house_conventions_reach_the_system_message() {
        // X125: a model without the root id asked the person for one. The brief is the answer, and
        // the conventions are what keep it from asking about units or side order.
        let mut transcript = Conversation::new();
        transcript.set_brief("root container id = 7\n- a free body belongs under the root");
        let body = request_body(&Endpoint::new("https://api.example.com/v1", "m"), &transcript);
        let system = body["messages"][0]["content"].as_str().expect("a system message");
        assert!(system.contains("root container id = 7"), "the live id reaches the model");
        assert!(system.contains("width × depth × height"), "the side order is stated");
        assert!(system.contains("never show micrometres"), "the person sees millimetres");
        assert!(system.contains("Never ask the person for an id"), "and an id is never demanded");
        assert!(system.contains("\"translation\""), "the placement shape is stated");
        assert!(system.contains("never one body per face"), "one box is one body");
        assert!(system.contains("scene-clean-materialize"), "the cleanup skill reaches the model");
        assert!(system.contains("visual-render-check"), "the visual check skill reaches the model");
        assert!(system.contains("node.delete.many"), "the cleanup recipe guidance reaches the model");
        assert!(system.contains("coplanar"), "the noise diagnosis reaches the model");
    }

    #[test]
    fn a_reply_that_only_speaks_asks_for_nothing() {
        let reply = reply_from(&Reply::saying("the scene has two panels").into_wire()).expect("a spoken answer");
        assert_eq!(reply.text, "the scene has two panels");
        assert!(reply.calls.is_empty(), "words alone dispatch nothing");
    }

    #[test]
    fn a_tool_the_door_does_not_know_is_carried_to_it_instead_of_ending_the_turn() {
        // The name is not the wire's to refuse: the door answers it with the sentence that names the
        // tools it does offer, and the model reads that refusal as the answer to its own call. The
        // turn ends on an answer that names no call, never on a name it did not expect.
        let value = json!({
            "choices": [{ "message": { "content": "", "tool_calls": [{
                "id": "call-9",
                "function": { "name": "shell", "arguments": "{}" }
            }] } }]
        });
        let reply = reply_from(&value).expect("an unknown tool is the door's to answer");
        assert!(reply.calls.is_empty(), "it dispatches nothing");
        assert_eq!(reply.tool_calls.len(), 1);
        assert_eq!(reply.tool_calls[0].name, "shell");
        assert_eq!(reply.tool_calls[0].id, "call-9", "the answer is tied to the call");
        assert!(reply.tool_calls[0].fault.is_none(), "the name is read; only its answer refuses it");
    }

    #[test]
    fn the_key_is_the_environments_first_and_the_files_second() {
        // Both homes are values here, never the process's: a test that reads `std::env` answers
        // differently on a configured machine, which is how `cargo xtask ci` stopped being green
        // for the owner (X130).
        let directory = testkit::scratch_dir("agent-key");
        std::fs::create_dir_all(&directory).expect("scratch");
        let path = directory.join(KEY_FILE);
        std::fs::write(&path, "  file-key\n").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("mode");
        }
        assert_eq!(key_from(Some("env-key".to_owned()), Some(&directory)).expect("the environment wins"), "env-key");
        assert_eq!(key_from(None, Some(&directory)).expect("the file is the second home"), "file-key");
        let missing = key_from(None, Some(&directory.join("nothing"))).expect_err("no file is no key");
        assert!(missing.sentence().contains(KEY_ENV), "the refusal names the variable: {}", missing.sentence());
        assert!(missing.sentence().contains(KEY_FILE), "and the file beside the settings: {}", missing.sentence());
        let nowhere = key_from(None, None).expect_err("no home at all is no key");
        assert!(nowhere.sentence().contains(KEY_ENV) && nowhere.sentence().contains(KEY_FILE));
    }

    #[test]
    fn the_environment_names_the_first_home() {
        // `std::env::set_var` is unsafe in edition 2024 and this crate forbids `unsafe`, so the
        // variable's home is proved by re-running this binary with the variable set: the child reads
        // a real environment through [`key`] itself, which is the path a person's shell takes.
        let binary = std::env::current_exe().expect("the test binary's own path");
        let child = std::process::Command::new(binary)
            .args(["openai::tests::environment_home_probe", "--exact", "--ignored"])
            .env(KEY_ENV, "env-key")
            .output()
            .expect("a child of the same test binary");
        assert!(
            child.status.success(),
            "a child with `{KEY_ENV}` set finds the key: {}{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
    }

    #[test]
    #[ignore = "run by `the_environment_names_the_first_home` in a child process"]
    fn environment_home_probe() {
        assert_eq!(key(None).expect("the environment names the key"), "env-key");
    }

    #[test]
    fn a_key_file_others_can_read_is_refused_before_it_is_used() {
        if !cfg!(unix) {
            return;
        }
        let directory = testkit::scratch_dir("agent-key-open");
        std::fs::create_dir_all(&directory).expect("scratch");
        let path = directory.join(KEY_FILE);
        std::fs::write(&path, "file-key").expect("write");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("mode");
        }
        let error = key_from(None, Some(&directory)).expect_err("a world-readable key is refused");
        assert!(error.sentence().contains(KEY_FILE), "the sentence names the file: {}", error.sentence());
        assert!(!error.sentence().contains("file-key"), "and never the key");
    }

    #[test]
    fn the_key_never_prints_and_never_travels_to_an_error() {
        // Nothing listens on port 9, so this request fails; the sentence must not carry the key, and
        // neither must any value the backend hands a test or a log.
        let folder = keyed("openai-secret");
        let endpoint = Endpoint::new("http://127.0.0.1:9/v1", "model");
        let mut backend = OpenAi::new(endpoint, Some(folder));
        let printed = format!("{backend:?}");
        assert!(!printed.contains(KEY_TEXT), "the backend's own shape carries no key: {printed}");
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "hello");
        backend.ask(&conversation);
        let mut failure = None;
        for _ in 0..500 {
            if let Some(answer) = backend.take() {
                failure = Some(answer);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let error = failure.expect("the request fails without a listener").expect_err("port 9 answers nothing");
        assert!(!error.sentence().contains(KEY_TEXT), "the refusal never names the key: {}", error.sentence());
    }

    #[test]
    fn the_transport_is_the_operating_systems_tls() {
        // ADR 0189: `native-tls` is the only provider this tree compiles. ureq's default is
        // Rustls, and it never switches by itself, so an https endpoint would panic on the worker
        // instead of answering.
        let backend = OpenAi::new(Endpoint::new("https://api.example.com/v1", "model"), None);
        assert_eq!(
            backend.agent.config().tls_config().provider(),
            ureq::tls::TlsProvider::NativeTls,
            "the agent asks for the provider the workspace enables"
        );
    }

    #[test]
    fn the_endpoint_builds_the_url_the_wire_documents() {
        assert_eq!(
            Endpoint::new("https://api.example.com/v1/", "m").chat_url(),
            "https://api.example.com/v1/chat/completions"
        );
        assert!(!Endpoint::new("", "m").is_configured(), "an empty base URL is no endpoint");
        assert!(!Endpoint::new("https://h/v1", "",).is_configured(), "and so is an empty model");
    }
}
