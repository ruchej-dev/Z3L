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
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Duration;

use engine::{BatchStep, CommandRegistry, Query};
use materials::MaterialRequest;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use text::Lang;

use crate::blueprint::{BlueprintCheckRequest, BlueprintVerifyRequest};
use crate::chat::{BATCH_TOOL, BackendError, CHECKLIST_TOOL, ChatBackend, Conversation, Reply, ToolCall, Usage};
use crate::tools::{
    CalculateRequest, CommandListRequest, CropRequest, FindingsRequest, InspectRequest, KnowledgeRequest, OpenRequest,
    PreviewRequest, StepRequest, TOOL_ACTION, TOOL_BLUEPRINT_CHECK, TOOL_BLUEPRINT_VERIFY, TOOL_CALCULATE, TOOL_CROP,
    TOOL_FINDINGS, TOOL_INSPECT, TOOL_KNOWLEDGE, TOOL_LIST, TOOL_MATERIALS, TOOL_OPEN, TOOL_PREVIEW, TOOL_QUERY,
    TOOL_SCRATCHPAD, UiRequest,
};

/// The byte budget of the base system prompt (J55): the guide, the command catalogue, the
/// instructions and the five furniture skills, without the on-demand render/material skills.
pub const BASE_PROMPT_BUDGET_BYTES: usize = 64 * 1024;

/// The environment variable a key is read from first.
pub const KEY_ENV: &str = "Z3L_AGENT_KEY";

/// The file a key is read from second, in the folder the settings file lives in.
pub const KEY_FILE: &str = "agent-key";

/// The header a Go gateway routes on, named here once so the wire and its tests spell it the same.
pub const GO_SESSION_HEADER: &str = "x-opencode-session";

/// How long establishing the connection (including DNS and TLS) may take.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// How long sending the request headers or body may take.
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

/// How long the endpoint may take before it starts answering with response headers.
///
/// A completion on a large model may think for minutes before the first token; the response
/// headers are one phase and not a wall-clock limit over the streamed body (J45).
const RESPONSE_HEADER_TIMEOUT: Duration = Duration::from_secs(180);

/// The default per-read idle timeout for a streaming answer (J45).
///
/// It bounds one wait between bytes, not the whole stream: a healthy answer that keeps arriving is
/// never cut by a total wall-clock budget. Settings → Assistant exposes this value in J46; the
/// settings store already carries [`crate::DEFAULT_IDLE_TIMEOUT`]'s default field.
pub const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(180);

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

/// The TLS provider configuration every agent names explicitly.
///
/// [`ureq::tls::TlsProvider`] defaults to Rustls and "is never picked up automatically", so an
/// https endpoint would otherwise panic on the request thread with the `rustls` feature off.
/// `native-tls` is the provider this workspace compiles (ADR 0189, J21).
fn tls_config() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build()
}

/// The agent for one completion: phase timeouts and a per-read idle bound, with no total deadline.
///
/// `timeout_global` and `timeout_recv_body` stay `None`: a streamed answer may run as long as the
/// model keeps writing, and only a silent connection or a slow connect/header/send hits a bound
/// (J45, ADR 0398). The status is read as a value so the provider's own sentence reaches the panel.
fn agent(idle_timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(None)
        .timeout_per_call(None)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_send_request(Some(SEND_TIMEOUT))
        .timeout_send_body(Some(SEND_TIMEOUT))
        .timeout_recv_response(Some(RESPONSE_HEADER_TIMEOUT))
        .timeout_recv_body(None)
        .timeout_per_read(Some(idle_timeout))
        .timeout_per_write(Some(SEND_TIMEOUT))
        .http_status_as_error(false)
        .tls_config(tls_config())
        .build();
    ureq::Agent::new_with_config(config)
}

/// The agent for one `/models` listing, with one short total deadline (J45).
///
/// A listing is a picker, not a completion: a person waiting for a list gives up in seconds, so
/// this stays the one short global-bound request of the client.
fn list_agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .tls_config(tls_config())
        .build();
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
    let result = models_with_timeout(base, folder, LIST_TIMEOUT);
    if let Err(error) = &result {
        log_failure_base(base, error);
    }
    result
}

/// [`models`] with the listing deadline handed in, so a test can prove the timeout without waiting.
fn models_with_timeout(
    base_url: &str,
    folder: Option<&Path>,
    timeout: Duration,
) -> Result<Vec<ModelInfo>, BackendError> {
    let base = base_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(BackendError::new("the endpoint has no address to ask for its models"));
    }
    let endpoint = Endpoint::new(base, String::new());
    let mut request = list_agent(timeout).get(&endpoint.models_url()).header("Accept", "application/json");
    if let Ok(key) = key(folder) {
        request = request.header("Authorization", format!("Bearer {}", key.trim()));
    }
    if go_gateway(base) {
        request = request.header(GO_SESSION_HEADER, default_session());
    }
    let mut response = request.call().map_err(|error| list_refusal(&endpoint, &error, timeout))?;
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
        .map_err(|error| list_body_failure(base, &error, timeout))?;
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
    /// The per-read idle bound for a streaming answer (J45).
    idle_timeout: Duration,
    /// Set when the person's stop cancels the request in flight, so its abort is not logged as a
    /// backend failure.
    cancelled: Arc<AtomicBool>,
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
        Self {
            endpoint,
            folder,
            session,
            idle_timeout: DEFAULT_IDLE_TIMEOUT,
            cancelled: Arc::new(AtomicBool::new(false)),
            agent: agent(DEFAULT_IDLE_TIMEOUT),
            answer: None,
        }
    }

    /// The same backend with the configured per-read idle timeout (J45).
    ///
    /// This is the shared path Settings → Assistant uses from J46: the settings field
    /// `AssistantSettings::idle_timeout_secs` reaches this method through the shell. A zero value
    /// falls back to [`DEFAULT_IDLE_TIMEOUT`] so a hand-edited file cannot disable the guard.
    pub fn with_idle_timeout(mut self, idle_timeout: Duration) -> Self {
        self.idle_timeout = if idle_timeout.is_zero() { DEFAULT_IDLE_TIMEOUT } else { idle_timeout };
        self.agent = agent(self.idle_timeout);
        self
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
                log_failure(&self.endpoint, &error);
                self.answer = Some(ready(Err(error)));
                return;
            }
        };
        let body = request_body(&self.endpoint, transcript);
        let agent = self.agent.clone();
        let endpoint = self.endpoint.clone();
        let session = self.session.clone();
        let idle_timeout = self.idle_timeout;
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        self.cancelled = cancelled;
        // One piece at a time: a streamed answer is what the frame in front has not drawn yet, so
        // the worker waits for the frame instead of running a whole answer into a queue (J26). The
        // wait ends when the turn drops its receiver, which is what the person's stop does.
        let (sender, answer) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new().name("agent-request".to_owned()).spawn(move || {
            let result = answer_for(&agent, &endpoint, &key, &body, &session, idle_timeout, &sender);
            if let Err(error) = &result
                && !worker_cancelled.load(Ordering::SeqCst)
            {
                log_failure(&endpoint, error);
            }
            let _ = sender.send(result);
        });
        self.answer = Some(match spawned {
            Ok(_) => answer,
            // A thread that never started answers nothing, so the turn is handed the sentence now
            // instead of waiting for a frame that never comes.
            Err(error) => {
                let error = BackendError::new(format!("the assistant cannot start a request: {error}"));
                log_failure(&self.endpoint, &error);
                ready(Err(error))
            }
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
                let error = BackendError::new("the assistant's request ended without an answer");
                log_failure(&self.endpoint, &error);
                Some(Err(error))
            }
        }
    }

    fn waiting(&self) -> bool {
        self.answer.is_none()
    }

    fn cancel(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        // Dropping the receiver makes the worker's next send fail, and shutting the agent's pool
        // aborts the socket/response reader blocked on the server instead of waiting out the idle
        // timeout (J45). A fresh agent is installed so the next message shares no shut-down pool.
        if self.answer.take().is_none() {
            return;
        }
        self.agent.clone().shutdown();
        self.agent = agent(self.idle_timeout);
    }
}

/// A channel that already holds one answer, so a request that never started still answers.
fn ready(result: Result<Reply, BackendError>) -> Receiver<Result<Reply, BackendError>> {
    let (sender, answer) = mpsc::channel();
    let _ = sender.send(result);
    answer
}

/// The output-token bound sent with every plain completion request (J54).
///
/// It caps both spoken text and hidden reasoning so one reply cannot spend minutes thinking
/// silently; a provider that stops at the bound reports `finish_reason=length`, which the turn
/// draws as a visible truncation note instead of pretending the answer is whole.
pub const MAX_REPLY_TOKENS: u32 = 4096;

/// The output-token bound a reasoning model receives in place of [`MAX_REPLY_TOKENS`] (J59).
///
/// A reasoning provider counts hidden reasoning inside `max_tokens`, so a 4096-token budget can
/// be spent before the model writes an answer or calls a tool. Reasoning families keep the low
/// reasoning effort and a bounded budget, but twice the room for their visible answer.
pub const REASONING_REPLY_TOKENS: u32 = 8192;

/// The `max_tokens` one model receives: reasoning families get [`REASONING_REPLY_TOKENS`], every
/// other model keeps [`MAX_REPLY_TOKENS`] (J54, J59).
pub fn reply_token_budget(model: &str) -> u32 {
    if reasoning_effort_for(model).is_some() { REASONING_REPLY_TOKENS } else { MAX_REPLY_TOKENS }
}

/// The reasoning parameter a model family supports, when this build knows one (J54).
fn reasoning_effort_for(model: &str) -> Option<&'static str> {
    let lower = model.to_ascii_lowercase();
    if lower.contains("deepseek")
        || lower.contains("reasoner")
        || lower.contains("gpt-5")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
    {
        return Some("low");
    }
    None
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
    let mut body = json!({
        "model": endpoint.model(),
        "messages": messages,
        "tools": tools(),
        "tool_choice": "auto",
        // The answer arrives as it is written, so a person who types "build me a wardrobe" watches
        // the words appear instead of a still line (J26). An endpoint that ignores the flag answers
        // the whole completion, which is read exactly as before.
        "stream": true,
        "stream_options": { "include_usage": true },
        "max_tokens": reply_token_budget(endpoint.model()),
    });
    if let Some(effort) = reasoning_effort_for(endpoint.model())
        && let Some(object) = body.as_object_mut()
    {
        object.insert("reasoning_effort".to_owned(), json!(effort));
    }
    body
}

/// The tools a model may call, with the schema each one's own argument type publishes.
///
/// A write and a checklist, the three reads the tool server already publishes — `command_list`,
/// `query` and `inspect` — the shared `materials` library tool, the `ui_open` view operation, the
/// `ui_action` view-state operations, the `ui_inspect` target registry snapshot and the shared
/// calculator. The reads, the materials tool and the view tools are the same functions a foreign
/// client calls, so a model in the panel and a model over MCP read one answer (ADR 0185, J44).
/// Without them a model can only guess a command's parameter names, and every guess that is wrong
/// costs a whole batch and a request (J14 measured the guess; X130 measured the cost).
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
                                mode and not an argument: there is no `dry_run` and no `save` here. \
                                In plan mode never call this tool, `undo` or any document-mutating \
                                command, and never try to work around the refusal; prepare the plan \
                                with reads and view actions and tell the person to switch the chat to \
                                Build in the assistant panel (Ctrl+J). In build mode it works normally.",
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
                "description": "Call this as the first step of a turn to check the mode: with no \
                                `command` the answer is a compact `mode`/`mode_note` report, \
                                because the system message already carries the domain guide \
                                and every command id with its label — nothing is duplicated. Name one \
                                command with `command` to read the JSON Schema of its parameters — \
                                the field names, the unit of each and what the command refuses. Call \
                                it before you send a command whose parameters you have not read in \
                                this conversation: a step whose parameters do not match is refused \
                                and takes the whole batch back.",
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
                                named by and its thickness, filtered and paged with `filter` \
                                (`text`, `class`, `sheet`, `thickness`, `cursor`, `limit`; \
                                100 rows by default) — or `render_materials`, the merged render \
                                library with ids, origins, read-only flags, channels and \
                                decor/roughness summaries. Every read answer is bounded to 64 KiB: \
                                narrow with filters or paging instead of pulling the whole \
                                catalogue. Call it to see what a batch left before you say what \
                                it did, and to name a material a command needs.",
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
                                accepts `dry_run`. In plan mode use only the read actions \
                                (`list`, `libraries`, `textures`, `read`, `preview`) and never a \
                                mutating action or workaround; prepare the plan and tell the person \
                                to switch the chat to Build (Ctrl+J). Never edit `library.json`, \
                                `libraries.json` or `textures/` directly. On this wire lengths are integer \
                                micrometres (tile width 600 mm is 600000), angles are millidegrees \
                                and colour channels are linear RGB 0..1. Dispatch \
                                `node.material.set` through `command_batch` to dress a node with the \
                                record; this tool never edits the scene. After `create` or `edit`, \
                                reveal the written record with `ui_action` `show_material` using its \
                                returned id or exact name and restore it to view; never ask the person \
                                to open the window, switch tabs or click the row manually.",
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
                                `find_in_tree`), or `show_material` to open the Materials window \
                                on `materials_tab` (`materials`/`textures`/`procedural`) and \
                                reveal/select a record by optional `id` or exact `name` with a \
                                visible highlight. After `materials` creates or edits a record, \
                                call `show_material` yourself with that record's id or exact name \
                                and the tab; never ask the person to open the window, switch tabs \
                                or click the row manually. The generalized target actions \
                                `open_target`, `press`, `focus_target`, `type_target`, \
                                `select_target`, `reveal` and `highlight` act on any stable id \
                                `ui_inspect` reports; a command-backed control is refused and \
                                names its command id. Every action is allowed in plan mode \
                                because it changes only what the window shows; it is named in the \
                                status line and its target is highlighted on screen for a moment. \
                                If the answer says no window is attached, tell the person the \
                                interface path instead.",
                "parameters": schema::<UiRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_INSPECT,
                "description": "Read the running window's own view state: open scenes, active tab \
                                index, armed gesture, selection, status sentence, the Materials \
                                window's state (`materials`: `open`, active `tab` \
                                `materials`/`textures`/`procedural`, `selected` material \
                                `{id, name}` and `visible_rows` each `{id, name, folder}` in drawing \
                                order), and a bounded snapshot of registered UI targets (`targets`: \
                                id, label, kind, value, enabled, visible, tooltip, rect and optional \
                                command-bound command id). Targets cover the editor header, ribbon, \
                                scene tree and inspector, the Materials window, Settings, the \
                                Render place, the camera card, the assistant and dialogs; filter \
                                them by `filter` (substring of id/label/value/tooltip), `kind` \
                                (`surface`, `panel`, `tab`, `section`, `control`, `field`, `row`, \
                                `item`, `dialog`, `popover`), `include_hidden`, `cursor` and `limit` \
                                (1 to 200, default 100); the answer carries `target_total`, \
                                `target_offset` and `target_truncated`. Call this before a \
                                generalized `ui_action` to find the stable ids to open, press, \
                                focus, type into, select, reveal or highlight instead of asking the \
                                person to click; call it after `ui_action` `show_material` or an \
                                `open_target`/`press` to confirm the window state changed. Reads \
                                write nothing and move no revision.",
                "parameters": schema::<InspectRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_CALCULATE,
                "description": "Evaluate arithmetic and unit math with the same bounded calculator \
                                numeric fields use; never compute dimensions, cutting layouts, \
                                areas, angles or percentages in your head. Supports + - * / ^, \
                                parentheses, unary minus, decimal comma, exponent notation, postfix \
                                % (50% = 0.5), sqrt/abs/min/max/floor/ceil/round/pow, sin/cos/tan \
                                with an explicit angle (`sin(90 deg)`, `sin((pi/2) rad)`), pi, units \
                                mm/cm/m, mm2/cm2/m2, deg/rad with `to` conversions (`1 m to cm`). \
                                Pass one `expression` or several `expressions` in one call; `variables` \
                                binds named inputs (numbers or strings with units); `;` separates \
                                assignments and expressions. The answer carries formatted results, \
                                variables and intermediate steps. This tool writes nothing.",
                "parameters": schema::<CalculateRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_PREVIEW,
                "description": "Draw the open scene as one PNG picture for visual verification \
                                after a build: `width` and `height` are 64 to 1600 pixels (640x480 \
                                default), optional `only`/`hide` node ids narrow a diagnostic \
                                picture; the picture is returned to you as an image content part \
                                in the next request, with the JSON report carrying revision, \
                                width, height and bytes. Call it after a batch and compare the \
                                picture with the Blueprint regions instead of claiming a closed \
                                cabinet or a door gap by numbers alone. Writes nothing and moves \
                                no revision. A process with no GPU device refuses readably: then \
                                write `visual_check: UNAVAILABLE` and never claim visual \
                                verification.",
                "parameters": schema::<PreviewRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_CROP,
                "description": "Read one region of a chat image attachment as an enlarged PNG image \
                                block so sketch details, dimensions, labels and hardware can be \
                                inspected. `attachment` is the 1-based number of an image in this \
                                chat's history in arrival order (person attachments, then tool \
                                pictures such as `render_preview` and earlier crops). `rect` is \
                                `[x0, y0, x1, y1]` with a top-left origin and exclusive right and \
                                bottom edges, in pixels unless `normalized` is true (0..=1 fractions \
                                of the image size); optional `zoom` (default 1, at most 16) enlarges \
                                the crop. The output is capped at 1024 pixels a side (the scale \
                                shrinks to fit) and 1 MiB encoded (refused when over); invalid, \
                                out-of-bounds, degenerate, unknown, missing or undecodable \
                                attachments refuse readably. Read-only in Plan and Build: writes no \
                                document, moves no revision, reads no file; the crop returns as an \
                                image content part in the next request through the same attachment \
                                path.",
                "parameters": schema::<CropRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_SCRATCHPAD,
                "description": "Record the one-line working state and decisions of this turn so \
                                later tool rounds read it in the wire history instead of \
                                re-deriving everything from scratch. Send the one-line state in \
                                your assistant text with each tool call too; call `scratchpad` \
                                whenever the state, confirmed dimensions or completed parts \
                                change. It is chat state only: writes no document, moves no \
                                revision and leaves no undo entry.",
                "parameters": schema::<crate::tools::ScratchpadCall>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_BLUEPRINT_CHECK,
                "description": "Validate a Furniture Blueprint (`z3l.furniture-blueprint/1`) \
                                before any CAD action: typed schema with unknown fields refused, \
                                unique ids, statuses CONFIRMED/INFERRED/UNKNOWN/ASSUMED/ASKED, no \
                                silent promotion of INFERRED, dimension chains closing within 0.5 mm, \
                                complete drawers (front + 2 sides + bottom + back), mezzanines with \
                                their own bottom and top, fillers only CONFIRMED or ASKED, no parts in \
                                free space, registered Z3L classes, blocking questions for \
                                unknowns, part sizes fitting the material's catalogue sheet in either \
                                turn and cut lists fitting the sheets the catalogue stocks (`SHEET_FIT`, \
                                naming the parts and sheet). Schema failures name the field and path \
                                (`SCHEMA_INVALID`). Returns `{ok, issues:[{code,path,node_id,text}]}`. \
                                Read-only in Plan and Build: writes nothing, moves no revision and \
                                leaves no undo entry.",
                "parameters": schema::<BlueprintCheckRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_BLUEPRINT_VERIFY,
                "description": "Compare a Furniture Blueprint with the actual document and return \
                                PASS/FAIL/UNKNOWN rows and an overall `verdict`: envelope sizes, node \
                                classes, the parts table (missing and extra parts), each part's \
                                `at_mm` against actual world bounds, stated thickness/sizes, sheet-fit \
                                and cut-list feasibility, panel diagnostics and `inspect` findings. Never \
                                treat an empty `inspect` as proof: a missing part, extra part or wrong \
                                coordinate fails even when inspect reports nothing; only `verdict: PASS` \
                                on the current scene allows claiming the build done. Optional `product` \
                                (or `product_id`) names the document product. Read-only in Plan and \
                                Build: writes nothing, moves no revision and leaves no undo entry.",
                "parameters": schema::<BlueprintVerifyRequest>(),
            }
        },
        {
            "type": "function",
            "function": {
                "name": TOOL_KNOWLEDGE,
                "description": "Read the Furniture Knowledge Base by stable topic id: compact \
                                construction rules for drawing semantics, product frames, panels, \
                                niches, carcass, shelves, fronts, drawers, mezzanines, plinth, rails, \
                                back panels, materials, hardware, joints, workshop gaps, real \
                                capabilities and verification gates. With no `topic` the answer is the \
                                bounded index of topic ids and summaries plus the on-demand \
                                render/material skills (`skill.material-authoring`, \
                                `skill.material-library`, `skill.visual-render-check`, \
                                `skill.scene-clean-materialize`). With `topic` the answer is one \
                                bounded card with rules, class codes, command ids, guide keys, profile \
                                fields and source citations; an unknown topic is refused readably \
                                with the known ids. Read-only in Plan and Build: writes nothing, \
                                moves no revision and leaves no undo entry.",
                "parameters": schema::<KnowledgeRequest>(),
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
         Answer the person in their language, in a few sentences. The first step of every turn is to \
         check the chat mode: call `{TOOL_LIST}` and read the `mode` and `mode_note` in its answer, \
         unless you already read the mode earlier in this conversation and the panel has not told \
         you it changed. The mode is the person's switch between Plan and Build in the assistant \
         panel (Ctrl+J), and no tool changes it. If `mode` is `plan`, do NOT call `{BATCH_TOOL}`, \
         `undo` or any document-mutating command, and do not try to work around the refusal or \
         bypass it: study the task, gather what you need with the allowed reads and view actions \
         (read command schemas with `{TOOL_LIST}` and a command id, ask `{TOOL_QUERY}`, \
         `{TOOL_FINDINGS}` and `{TOOL_INSPECT}`, and use allowed `{TOOL_OPEN}`/`{TOOL_ACTION}` view \
         actions), prepare a clear plan of what will be done, present that plan to the person, and \
         tell them that executing it requires switching the chat to Build in the assistant panel \
         (Ctrl+J). Do not say \"will do\" or \"done\" for a change until the Build batch has \
         actually run. If `mode` is `build`, work normally: plan the change, read what it needs, and \
         call `{BATCH_TOOL}` once with every step of the answer, which is one undo entry and whose \
         refusal takes the whole call back. Use `{CHECKLIST_TOOL}` to say which steps you are \
         working through.\n\n\
         Read before you write. A command's fields and units are in its schema and nowhere else: before \
         a step whose parameters you have not read in this conversation, call `{TOOL_LIST}` with that \
         command id and read it. `{TOOL_QUERY}` answers what the document holds — the tree, a node's \
         box or measured bounds, the parts table, the diagnostics, and the workshop's catalogue of \
         materials, which is the only place a board's id and thickness come from — and \
         `{TOOL_FINDINGS}` answers the mistakes the rules can prove. Call both after a batch and before you say what it did. \
         Validate the Furniture Blueprint with `{TOOL_BLUEPRINT_CHECK}` before any CAD action, and compare it with the \
         actual document with `{TOOL_BLUEPRINT_VERIFY}` after the batch; neither writes the document, moves a revision or \
         creates an undo entry. For construction rules, gaps, materials, hardware, joints, capability limits and \
         verification gates call `{TOOL_KNOWLEDGE}` with a topic id (no topic lists the index); render and material \
         procedures are on-demand topics `skill.material-authoring`, `skill.material-library`, \
         `skill.visual-render-check` and `skill.scene-clean-materialize`. A \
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
         refuses images say so plainly and ask for a text description instead of guessing. When a \
         detail is too small to read, call `{TOOL_CROP}` with the image's 1-based number and a pixel \
         or normalized rectangle (optional zoom) to inspect a bounded enlarged crop; repeat on the \
         regions the image-brief skill asks for (overall outline, sections, labels, dimensions, \
         hardware) before recording any number or status. The crop returns as an image content part \
         in the next request and writes nothing.\n\n\
         Use `{TOOL_CALCULATE}` for every calculation instead of doing arithmetic in your head: any \
         dimension arithmetic, cutting layout, sheet area, angle, percentage or unit conversion. \
         It is mandatory for sizes, layouts, areas, angles and percentages — call it, read its \
         formatted result and quote that number. Pass units explicitly (`1200 mm`, `mm2`, `deg` or \
         `rad`), use `to` for conversions (`1 m to cm`), and put a list of expressions or named \
         variables in one call instead of many. If it refuses an expression, fix the field it names \
         rather than estimating.\n\n\
         You can open the program's own surfaces as view state with `{TOOL_OPEN}`: `materials` \
         opens the Render place's Materials window, `render` shows the Render place, `settings` \
         opens Settings and `assistant` opens the assistant panel. It writes no document data and \
         leaves no undo entry. Use `{TOOL_ACTION}` to switch tabs, show/hide/fold/unfold a side \
         panel, select or find nodes in the scene tree, focus or fill the assistant input or tree \
         filter, close a surface and press named controls; every view action works in plan mode and \
         the person sees the action named and its target highlighted. Call `{TOOL_INSPECT}` to read \
         the window's own state, the Materials window (`materials`: `open`, `tab`, `selected`, \
         `visible_rows`) and a bounded/filterable/pageable snapshot of registered UI targets \
         (`filter`, `kind`, `include_hidden`, `cursor`, `limit` 1..200) across the editor, the \
         Materials window, Settings, the Render place, the camera card, the assistant and dialogs; \
         use the stable ids it reports with `{TOOL_ACTION}` `open_target`, `press`, `focus_target`, \
         `type_target`, `select_target`, `reveal` and `highlight` instead of asking the person to \
         open a window, switch tabs, press a button, click a row or type in a field. A disabled, \
         hidden or command-backed target is refused readably (a command-backed control names its \
         command id), so document edits still go through `{BATCH_TOOL}`. After `{TOOL_MATERIALS}` \
         creates or edits a render material, never stop at a path or ask the person to open the \
         window, switch tabs or click the record manually: call `{TOOL_ACTION}` with \
         `show_material`, the record's `id` (or exact `name`) and `materials_tab` (`materials`, \
         `textures` or `procedural`) so the window opens, unfolds its folder, selects the record \
         and scrolls its row into view with a visible highlight. A bare `show_material` with \
         `materials_tab` opens that tab. It changes no document or library and leaves no undo \
         entry; `ui_inspect` reports the same window state (`materials`: `open`, `tab`, `selected`, \
         `visible_rows`) and the registered targets a later `ui_action` can act on. When someone asks how \
         to create procedural textures, give the concrete path Render → Materials window → Textures \
         tab → Generate texture…, mention the Procedural tab's emboss relief maps, and offer to do \
         the same work with `{TOOL_MATERIALS}` (`texture_generate` can draw and attach a decor in \
         one request; then `node.material.set` dresses a node). Never say the program cannot open a \
         window: call `{TOOL_OPEN}` when attached, and if it answers that no window is attached, \
         explain the interface path and offer the materials-tool alternative.\n\n\
         The system message already carries the domain guide and every command id \n\n\
         Budget and loop rules: keep one-line working state in your assistant text beside each tool \n\
         call and update `{TOOL_SCRATCHPAD}` whenever it changes, so later rounds read it back \n\
         instead of re-deriving from scratch. Do not repeat an identical read in one turn and do not \n\
         loop without a document change: every read answer is capped at 64 KiB and `query` \n\
         `materials` takes `filter` (`text`, `class`, `sheet`, `thickness`, `cursor`, `limit`). \n\
         One turn allows at most 4 `{BATCH_TOOL}` calls and 32 tool calls; a limit refusal names the \n\
         cap and tells you to report what is done and ask the person before continuing. A turn also \n\
         pauses at its configured reply limit and shows Continue. After a build, call `{TOOL_PREVIEW}` \n\
         and compare the returned picture with the Blueprint; if the process has no device it \n\
         refuses readably and you write `visual_check: UNAVAILABLE`. After a build batch call \n\
         `{TOOL_BLUEPRINT_VERIFY}` on the current scene and do not claim the build is done or \n\
         `READY` until it returns `verdict: PASS`; a build after that invalidates the pass. When a \n\
         reply stops with `finish_reason=length` its text is visibly truncated and the turn \n\
         continues from the break: carry on with the next tool call or the rest of the answer, \n\
         and never claim the work is complete.\n\n\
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
    idle_timeout: Duration,
    sender: &mpsc::SyncSender<Result<Reply, BackendError>>,
) -> Result<Reply, BackendError> {
    let mut request = agent
        .post(endpoint.chat_url())
        .header("Authorization", format!("Bearer {}", key.trim()))
        .header("Accept", "text/event-stream, application/json");
    if go_gateway(endpoint.base_url()) {
        request = request.header(GO_SESSION_HEADER, session);
    }
    let mut response = request.send_json(body).map_err(|error| chat_refusal(endpoint, &error))?;
    if !response.status().is_success() {
        let code = response.status().as_u16();
        let body = response.body_mut().with_config().limit(MAX_ERROR_BYTES).read_to_string().unwrap_or_default();
        return Err(status_refusal(endpoint, code, &body));
    }
    // The answer's own content type decides how it is read, not the flag that was sent: a gateway
    // that ignores `stream` answers one completion, and a client that insisted would lose it.
    if !answers_in_pieces(&response) {
        let value: Value = response.body_mut().read_json().map_err(|error| reply_failure(endpoint, &error))?;
        return reply_from(&value);
    }
    read_stream(&mut response, endpoint, idle_timeout, sender)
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
    idle_timeout: Duration,
    sender: &mpsc::SyncSender<Result<Reply, BackendError>>,
) -> Result<Reply, BackendError> {
    let mut reader = std::io::BufReader::new(response.body_mut().as_reader());
    let mut line = String::new();
    let mut said = String::new();
    let mut thinking = String::new();
    let mut calls: Vec<StreamedCall> = Vec::new();
    let mut usage: Option<Usage> = None;
    let mut finish_reason: Option<String> = None;
    loop {
        line.clear();
        let read = std::io::BufRead::read_line(&mut reader, &mut line)
            .map_err(|error| stream_failure(endpoint, &error, idle_timeout))?;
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
        if let Some(reason) = choice.and_then(|choice| choice.get("finish_reason")).and_then(Value::as_str) {
            finish_reason = Some(reason.to_owned());
        }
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
    let mut reply = Reply { text: said, reasoning: thinking, usage, finish_reason, ..Reply::default() };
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

/// Seconds or milliseconds for a timeout sentence, so a short test bound reads truthfully.
fn timeout_text(duration: Duration) -> String {
    if duration.subsec_millis() != 0 || duration.as_millis() < 1000 {
        format!("{} ms", duration.as_millis())
    } else {
        format!("{} s", duration.as_secs())
    }
}

/// Logs a backend failure at warn with its endpoint and sentence, never the key or request body.
fn log_failure(endpoint: &Endpoint, error: &BackendError) {
    log_failure_base(endpoint.base_url(), error);
}

/// [`log_failure`] for a bare base URL, which a `/models` listing carries without an [`Endpoint`].
fn log_failure_base(base_url: &str, error: &BackendError) {
    log::warn!(target: "z3l::mcp", "the assistant backend `{base_url}` failed: {}", error.sentence());
}

/// The timeout kind wrapped inside a transport read error, if any.
fn timeout_kind(error: &(dyn std::error::Error + 'static)) -> Option<ureq::Timeout> {
    let mut current = Some(error);
    while let Some(error) = current {
        if let Some(ureq::Error::Timeout(kind)) = error.downcast_ref::<ureq::Error>() {
            return Some(*kind);
        }
        if let Some(io) = error.downcast_ref::<std::io::Error>()
            && let Some(inner) = io.get_ref()
            && let Some(ureq::Error::Timeout(kind)) = inner.downcast_ref::<ureq::Error>()
        {
            return Some(*kind);
        }
        current = error.source();
    }
    None
}

/// Why a chat request failed before a stream was read, naming the phase and never the key.
fn chat_refusal(endpoint: &Endpoint, error: &ureq::Error) -> BackendError {
    let sentence = match error {
        ureq::Error::Timeout(ureq::Timeout::Connect) => {
            format!(
                "`{}` could not be reached within {} (connect timeout)",
                endpoint.base_url(),
                timeout_text(CONNECT_TIMEOUT)
            )
        }
        ureq::Error::Timeout(ureq::Timeout::SendRequest | ureq::Timeout::SendBody | ureq::Timeout::Await100) => {
            format!(
                "`{}` did not take the request within {} (send timeout)",
                endpoint.base_url(),
                timeout_text(SEND_TIMEOUT)
            )
        }
        ureq::Error::Timeout(ureq::Timeout::RecvResponse) => format!(
            "`{}` did not start answering within {} (response-header timeout)",
            endpoint.base_url(),
            timeout_text(RESPONSE_HEADER_TIMEOUT)
        ),
        ureq::Error::Timeout(ureq::Timeout::PerRead) => {
            format!("`{}` sent nothing; the local idle timeout stopped the answer", endpoint.base_url())
        }
        ureq::Error::Timeout(_) => {
            format!("`{}` timed out locally while waiting for its answer", endpoint.base_url())
        }
        other => format!("`{}` could not be reached: {other}", endpoint.base_url()),
    };
    BackendError::new(sentence)
}

/// Why a non-streamed JSON answer could not be read: a local idle timeout is named separately from
/// a broken body or gateway connection (J45).
fn reply_failure(endpoint: &Endpoint, error: &ureq::Error) -> BackendError {
    if let Some(kind) = timeout_kind(error) {
        return BackendError::new(match kind {
            ureq::Timeout::PerRead => {
                format!("`{}` stopped sending the answer; the local idle timeout ended it", endpoint.base_url())
            }
            _ => format!("`{}` timed out locally while reading its answer", endpoint.base_url()),
        });
    }
    BackendError::new(format!("`{}` did not answer with JSON: {error}", endpoint.base_url()))
}

/// Why reading a streamed body failed: local idle timeout versus the gateway cutting the connection.
fn stream_failure(endpoint: &Endpoint, error: &std::io::Error, idle_timeout: Duration) -> BackendError {
    if let Some(kind) = timeout_kind(error) {
        return BackendError::new(match kind {
            ureq::Timeout::PerRead => format!(
                "`{}` sent nothing for {}; the local idle timeout stopped the answer",
                endpoint.base_url(),
                timeout_text(idle_timeout)
            ),
            _ => format!("`{}` timed out locally while reading the answer", endpoint.base_url()),
        });
    }
    BackendError::new(format!(
        "`{}` cut the answer short: the gateway closed the connection ({error})",
        endpoint.base_url()
    ))
}

/// Why a `/models` request failed, with the listing's own short deadline named.
fn list_refusal(endpoint: &Endpoint, error: &ureq::Error, timeout: Duration) -> BackendError {
    let sentence = match error {
        ureq::Error::Timeout(_) => {
            format!(
                "`{}` did not answer its model list within {} (timeout)",
                endpoint.base_url(),
                timeout_text(timeout)
            )
        }
        other => format!("`{}` could not be reached: {other}", endpoint.base_url()),
    };
    BackendError::new(sentence)
}

/// Why reading a `/models` body failed, naming a local timeout separately from a broken body.
fn list_body_failure(base: &str, error: &(dyn std::error::Error + 'static), timeout: Duration) -> BackendError {
    if timeout_kind(error).is_some() {
        return BackendError::new(format!(
            "`{base}` did not answer its model list within {} (timeout)",
            timeout_text(timeout)
        ));
    }
    BackendError::new(format!("`{base}` did not answer its model list: {error}"))
}

/// The reply one completion holds: its words, its checklist and the batch its tool calls name.
fn reply_from(value: &Value) -> Result<Reply, BackendError> {
    let choice = value
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .ok_or_else(|| BackendError::new("the endpoint answered no choice: the reply has no message to read"))?;
    let message = choice
        .get("message")
        .ok_or_else(|| BackendError::new("the endpoint answered no choice: the reply has no message to read"))?;
    let finish_reason = choice.get("finish_reason").and_then(Value::as_str).map(str::to_owned);
    let mut reply = Reply {
        text: words(message.get("content")),
        reasoning: reasoning_of(message),
        usage: value.get("usage").and_then(Usage::from_wire),
        finish_reason,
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
                TOOL_ACTION,
                TOOL_INSPECT,
                TOOL_CALCULATE,
                TOOL_PREVIEW,
                TOOL_CROP,
                TOOL_SCRATCHPAD,
                TOOL_BLUEPRINT_CHECK,
                TOOL_BLUEPRINT_VERIFY,
                TOOL_KNOWLEDGE
            ],
            "one write, one checklist, the reads, materials, view operations, preview and scratchpad"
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
        assert!(names.contains(&TOOL_CALCULATE), "and the shared calculator: {names:?}");
        assert!(message.contains(TOOL_CALCULATE), "the prompt names the calculator");
        assert!(message.contains("mandatory"), "the prompt makes it mandatory for arithmetic");
    }

    #[test]
    fn the_system_prompt_makes_the_agent_reveal_a_material_without_asking_the_person() {
        // J43: after a material is created or edited the model opens, selects and highlights the
        // record itself through show_material instead of asking the person to click in the window.
        let message = system_message();
        for phrase in [
            "After `materials`",
            "creates or edits a render material",
            "never stop at a path or ask the person to open the window",
            "switch tabs or click the record manually",
            "`show_material`",
            "`id`",
            "`name`",
            "`materials_tab`",
            "`textures` or `procedural`",
            "unfolds its folder",
            "visible highlight",
            "`ui_inspect`",
            "`open`, `tab`, `selected`, `visible_rows`",
        ] {
            assert!(message.contains(phrase), "the system prompt teaches {phrase:?}: {message}");
        }
        let offered = tools();
        let action = offered
            .as_array()
            .and_then(|tools| tools.iter().find(|tool| tool["function"]["name"] == TOOL_ACTION))
            .expect("the wire offers ui_action");
        let description = action["function"]["description"].as_str().unwrap_or_default();
        for phrase in [
            "After `materials` creates or edits a record",
            "call `show_material` yourself",
            "never ask the person to open the window",
            "`materials_tab`",
            "`id` or exact `name`",
        ] {
            assert!(description.contains(phrase), "the action tool description teaches {phrase:?}: {description}");
        }
        let materials = offered
            .as_array()
            .and_then(|tools| tools.iter().find(|tool| tool["function"]["name"] == TOOL_MATERIALS))
            .expect("the wire offers materials");
        let description = materials["function"]["description"].as_str().unwrap_or_default();
        assert!(
            description.contains("After `create` or `edit`")
                && description.contains("`show_material`")
                && description.contains("never ask the person"),
            "the materials tool description says how to reveal the written record: {description}"
        );
        let schema = action["function"]["parameters"].to_string();
        assert!(schema.contains("show_material"), "the model reads the action in the schema: {schema}");
        for field in ["materials_tab", "\"id\"", "\"name\""] {
            assert!(schema.contains(field), "the action schema publishes {field}: {schema}");
        }
    }

    #[test]
    fn the_chat_wire_offers_ui_inspect_and_teaches_generalized_interface_actions() {
        // J44: the in-panel model reads the window's UI target registry itself and acts on stable
        // ids across every editor surface instead of asking the person to click or type.
        let offered = tools();
        let inspect = offered
            .as_array()
            .and_then(|tools| tools.iter().find(|tool| tool["function"]["name"] == TOOL_INSPECT))
            .expect("the wire offers ui_inspect");
        let description = inspect["function"]["description"].as_str().unwrap_or_default();
        for phrase in [
            "Materials window",
            "Settings",
            "Render place",
            "camera card",
            "assistant",
            "dialogs",
            "enabled",
            "visible",
            "filter",
            "limit",
            "target_total",
            "command id",
        ] {
            assert!(description.contains(phrase), "ui_inspect description names {phrase:?}: {description}");
        }
        let schema = inspect["function"]["parameters"].to_string();
        for field in ["\"filter\"", "\"kind\"", "\"include_hidden\"", "\"cursor\"", "\"limit\""] {
            assert!(schema.contains(field), "ui_inspect schema publishes {field}: {schema}");
        }
        assert!(schema.contains("\"additionalProperties\":false"), "unknown inspect keys are refused: {schema}");

        let action = offered
            .as_array()
            .and_then(|tools| tools.iter().find(|tool| tool["function"]["name"] == TOOL_ACTION))
            .expect("the wire offers ui_action");
        let action_description = action["function"]["description"].as_str().unwrap_or_default();
        for phrase in [
            "open_target",
            "press",
            "focus_target",
            "type_target",
            "select_target",
            "reveal",
            "highlight",
            "ui_inspect",
            "command id",
        ] {
            assert!(
                action_description.contains(phrase),
                "ui_action description names {phrase:?}: {action_description}"
            );
        }
        let action_schema = action["function"]["parameters"].to_string();
        for word in ["open_target", "press", "focus_target", "type_target", "select_target", "reveal", "highlight"] {
            assert!(action_schema.contains(word), "the action schema publishes {word}: {action_schema}");
        }
        let message = system_message();
        for phrase in [
            TOOL_INSPECT,
            "filter",
            "kind",
            "include_hidden",
            "cursor",
            "limit",
            "Materials window",
            "Settings",
            "Render place",
            "camera card",
            "assistant",
            "dialogs",
            "open_target",
            "press",
            "focus_target",
            "type_target",
            "select_target",
            "reveal",
            "highlight",
            "instead of asking the person",
            "command id",
        ] {
            assert!(message.contains(phrase), "the system prompt teaches {phrase:?}: {message}");
        }
    }

    #[test]
    fn the_system_prompt_checks_the_chat_mode_first_and_never_attempts_edits_in_plan() {
        // J50: the model checks the mode first, refuses to attempt edits in Plan, prepares the plan
        // with allowed reads/view actions, and asks the person to switch to Build (Ctrl+J).
        let message = system_message();
        for phrase in [
            "first step of every turn is to check the chat mode",
            "`mode` and `mode_note`",
            "unless you already read the mode earlier",
            "the panel has not told you it changed",
            "`mode` is `plan`",
            "do NOT call `command_batch`",
            "`undo` or any document-mutating command",
            "do not try to work around the refusal or bypass it",
            "study the task",
            "read command schemas",
            "prepare a clear plan",
            "present that plan to the person",
            "switching the chat to Build in the assistant panel (Ctrl+J)",
            "Do not say \"will do\" or \"done\" for a change until the Build batch has actually run",
            "`mode` is `build`",
            "work normally",
        ] {
            assert!(message.contains(phrase), "the system prompt teaches {phrase:?}: {message}");
        }
        let offered = tools();
        let description = |name: &str| {
            offered
                .as_array()
                .and_then(|tools| tools.iter().find(|tool| tool["function"]["name"] == name))
                .and_then(|tool| tool["function"]["description"].as_str())
                .unwrap_or_default()
                .to_owned()
        };
        let list = description(TOOL_LIST);
        for phrase in ["`mode`", "`mode_note`", "first step of a turn to check the mode"] {
            assert!(list.contains(phrase), "command_list description names {phrase:?}: {list}");
        }
        let batch = description(BATCH_TOOL);
        for phrase in [
            "In plan mode never call this tool, `undo` or any document-mutating command",
            "never try to work around the refusal",
            "switch the chat to Build in the assistant panel (Ctrl+J)",
            "In build mode it works normally",
        ] {
            assert!(batch.contains(phrase), "command_batch description names {phrase:?}: {batch}");
        }
        let materials = description(TOOL_MATERIALS);
        assert!(
            materials.contains("In plan mode use only the read actions")
                && materials.contains("switch the chat to Build (Ctrl+J)"),
            "the materials tool description forbids mutations in plan mode: {materials}"
        );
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
        assert!(system.contains("image-brief"), "the image brief skill reaches the model");
        assert!(system.contains("A brief, not a build"), "the image brief contract reaches the model");
        assert!(system.contains("skill.scene-clean-materialize"), "the on-demand cleanup skill is named");
        assert!(system.contains("skill.visual-render-check"), "the on-demand visual check is named");
        assert!(!system.contains("--- skill: scene-clean-materialize ---"), "the cleanup skill is not embedded");
        let section = crate::skills::system_section();
        assert!(!section.contains("node.delete.many"), "its recipe guidance does not bloat every request");
        assert!(!section.contains("coplanar"), "nor does the noise diagnosis");
    }

    #[test]
    fn the_chat_wire_offers_read_only_blueprint_check_and_verify() {
        let offered = tools();
        let names: Vec<&str> = offered
            .as_array()
            .map(|tools| tools.iter().filter_map(|tool| tool["function"]["name"].as_str()).collect())
            .unwrap_or_default();
        assert!(names.contains(&TOOL_BLUEPRINT_CHECK), "the wire exposes blueprint_check: {names:?}");
        assert!(names.contains(&TOOL_BLUEPRINT_VERIFY), "the wire exposes blueprint_verify: {names:?}");
        for name in [TOOL_BLUEPRINT_CHECK, TOOL_BLUEPRINT_VERIFY] {
            let tool = offered
                .as_array()
                .and_then(|tools| tools.iter().find(|tool| tool["function"]["name"] == name))
                .expect("the tool entry");
            let description = tool["function"]["description"].as_str().unwrap_or_default();
            assert!(description.contains("Read-only"), "{name} says it is read-only: {description}");
            assert_eq!(tool["function"]["parameters"]["type"], json!("object"), "{name} publishes an object schema");
        }
        let message = system_message();
        assert!(message.contains(TOOL_BLUEPRINT_CHECK), "the prompt names blueprint_check");
        assert!(message.contains(TOOL_BLUEPRINT_VERIFY), "the prompt names blueprint_verify");
    }

    #[test]
    fn the_system_message_teaches_the_furniture_blueprint_and_validation_gates() {
        // J52: the upgraded image-to-furniture skills travel in full and require the Blueprint,
        // status ledger, pre/post-build checks and visual verdict before any success claim.
        let message = system_message();
        for phrase in [
            "--- skill: image-brief ---",
            "--- skill: furniture-blueprint ---",
            "--- skill: furniture-components ---",
            "--- skill: furniture-validation ---",
            "--- skill: cad-execution ---",
            "z3l.furniture-blueprint/1",
            "No invented dimensions",
            "CONFIRMED",
            "INFERRED",
            "UNKNOWN",
            "Pre-build gate",
            "verification.pre-build",
            "visual_check",
            "never call `command_batch`",
            "command_batch",
            "query",
            "inspect",
            "fitting_not_modelled",
            "READY|PARTIAL|BLOCKED",
            "zero findings",
            "do not prove",
        ] {
            assert!(message.contains(phrase), "the furniture skills teach {phrase:?}: {message}");
        }
        assert!(
            crate::skills::system_section().len() <= 24 * 1024,
            "the embedded skills keep the 24 KiB section budget: {}",
            crate::skills::system_section().len()
        );
    }

    #[test]
    fn the_base_prompt_stays_within_budget_and_embeds_only_furniture_skills() {
        let message = system_message();
        assert!(
            message.len() <= BASE_PROMPT_BUDGET_BYTES,
            "the base system prompt is {} bytes, over the {} byte budget",
            message.len(),
            BASE_PROMPT_BUDGET_BYTES
        );
        for name in
            ["image-brief", "furniture-blueprint", "furniture-components", "furniture-validation", "cad-execution"]
        {
            assert!(message.contains(&format!("--- skill: {name} ---")), "{name} is embedded");
        }
        for name in ["scene-clean-materialize", "visual-render-check", "material-authoring", "material-library"] {
            assert!(
                !message.contains(&format!("--- skill: {name} ---")),
                "{name} is on demand, not embedded in every request"
            );
        }
        for number in ["2964", "2932", "2864", "1120"] {
            assert!(!message.contains(number), "the real test-sketch number {number} is gone from the prompt");
        }
        assert!(message.contains(TOOL_KNOWLEDGE), "the prompt names the knowledge lookup");
        let offered = tools();
        let names: Vec<&str> = offered
            .as_array()
            .map(|tools| tools.iter().filter_map(|tool| tool["function"]["name"].as_str()).collect())
            .unwrap_or_default();
        assert!(names.contains(&TOOL_KNOWLEDGE), "the wire exposes the knowledge tool: {names:?}");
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

    /// Writes SSE response headers, with optional extra header lines (for a truncated body).
    fn write_stream_head(stream: &mut std::net::TcpStream, extra_headers: &str) {
        use std::io::Write;
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n{extra_headers}\r\n"
        );
        stream.write_all(head.as_bytes()).expect("the stub writes its response headers");
        stream.flush().expect("the stub flushes its headers");
    }

    /// Writes one SSE event; a client that already timed out or cancelled is fine in a test stub.
    fn write_event(stream: &mut std::net::TcpStream, event: &str) {
        use std::io::Write;
        let _ = stream.write_all(format!("data: {event}\n\n").as_bytes());
        let _ = stream.flush();
    }

    /// Waits for the final reply or the error of a streaming request.
    fn complete(backend: &mut OpenAi) -> Result<Reply, BackendError> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(answer) = backend.take() {
                match answer {
                    Ok(reply) if reply.more => continue,
                    other => return other,
                }
            }
            assert!(Instant::now() < deadline, "the request ended before the test deadline");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_chat_agent_has_only_phase_and_per_read_bounds_and_no_global_wall_clock() {
        // J45: the old timeout_global(180 s) covered the whole response body and cut healthy long
        // streams. The agent now bounds connect/send/headers and each idle read, with no total
        // body or call budget; /models stays on its separate 15 s listing deadline.
        assert_eq!(DEFAULT_IDLE_TIMEOUT, Duration::from_secs(180));
        assert_eq!(LIST_TIMEOUT, Duration::from_secs(15));
        let idle = Duration::from_secs(7);
        let backend = OpenAi::new(Endpoint::new("http://127.0.0.1:1/v1", "m"), None).with_idle_timeout(idle);
        let config = backend.agent.config();
        assert_eq!(config.timeout_per_read(), Some(idle), "the idle bound is the configured per-read timeout");
        assert_eq!(config.timeout_per_write(), Some(SEND_TIMEOUT));
        let timeouts = config.timeouts();
        assert_eq!(timeouts.global, None, "no total wall clock bounds a streamed answer");
        assert_eq!(timeouts.per_call, None, "and no per-call deadline either");
        assert_eq!(timeouts.recv_body, None, "the body has no total duration limit");
        assert_eq!(timeouts.connect, Some(CONNECT_TIMEOUT));
        assert_eq!(timeouts.send_request, Some(SEND_TIMEOUT));
        assert_eq!(timeouts.send_body, Some(SEND_TIMEOUT));
        assert_eq!(timeouts.recv_response, Some(RESPONSE_HEADER_TIMEOUT));
        let listing = list_agent(LIST_TIMEOUT).config().timeouts();
        assert_eq!(listing.global, Some(LIST_TIMEOUT), "the model list keeps its short deadline");
        let zero = OpenAi::new(Endpoint::new("http://127.0.0.1:1/v1", "m"), None).with_idle_timeout(Duration::ZERO);
        assert_eq!(
            zero.agent.config().timeout_per_read(),
            Some(DEFAULT_IDLE_TIMEOUT),
            "zero falls back to the default"
        );
    }

    #[test]
    fn a_stream_longer_than_the_idle_timeout_keeps_reading_without_a_global_cut() {
        // J45 with a short configured threshold instead of a 3-minute test: events arrive every
        // 70 ms for 560 ms while the idle timeout is 300 ms, so the whole stream is longer than the
        // bound but no gap between reads reaches it. The config test above proves global is None.
        let (url, _requests) = testkit::stub_stream(|stream| {
            write_stream_head(stream, "");
            for index in 0..8 {
                std::thread::sleep(Duration::from_millis(70));
                write_event(stream, &json!({ "choices": [{ "delta": { "content": index.to_string() } }] }).to_string());
            }
            write_event(stream, "[DONE]");
        });
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-long-stream")))
            .with_idle_timeout(Duration::from_millis(300));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "write a long answer");
        let started = Instant::now();
        backend.ask(&transcript);
        let reply = complete(&mut backend).expect("a healthy long stream is not cut off");
        assert_eq!(reply.text, "01234567", "every streamed event arrived");
        assert!(started.elapsed() >= Duration::from_millis(450), "the stream outlived the idle bound");
    }

    #[test]
    fn a_silent_stream_times_out_locally_with_an_idle_message() {
        // J45: a server that sends one piece then goes silent must report the local idle timeout,
        // not a gateway cut, and the sentence names the endpoint and the bound.
        let (url, _requests) = testkit::stub_stream(|stream| {
            write_stream_head(stream, "");
            write_event(stream, &json!({ "choices": [{ "delta": { "content": "one" } }] }).to_string());
            std::thread::sleep(Duration::from_millis(700));
            write_event(stream, "[DONE]");
        });
        let endpoint_url = url.clone();
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-idle")))
            .with_idle_timeout(Duration::from_millis(120));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "say something");
        let started = Instant::now();
        backend.ask(&transcript);
        let error = complete(&mut backend).expect_err("the silent server hits the idle bound");
        assert!(started.elapsed() < Duration::from_millis(650), "the idle bound fired promptly");
        let sentence = error.sentence();
        assert!(sentence.contains("local idle timeout"), "the local timeout is named: {sentence}");
        assert!(sentence.contains("120 ms"), "the configured bound is named: {sentence}");
        assert!(sentence.contains(&endpoint_url), "the endpoint is named: {sentence}");
        assert!(!sentence.contains("gateway closed"), "it is not misreported as a gateway cut: {sentence}");
    }

    #[test]
    fn a_gateway_that_closes_a_truncated_body_is_reported_as_a_gateway_cut() {
        // J45: a body shorter than its Content-Length / a dropped socket is the gateway's cut, a
        // different sentence from the local idle timeout.
        let (url, _requests) = testkit::stub_stream(|stream| {
            write_stream_head(stream, "Content-Length: 4096\r\n");
            write_event(stream, &json!({ "choices": [{ "delta": { "content": "half" } }] }).to_string());
            // Returning drops the socket before the declared body length arrives.
        });
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-gateway-cut")))
            .with_idle_timeout(Duration::from_secs(5));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "say something");
        backend.ask(&transcript);
        let error = complete(&mut backend).expect_err("the truncated body is an error");
        let sentence = error.sentence();
        assert!(sentence.contains("gateway closed the connection"), "a gateway cut is named: {sentence}");
        assert!(!sentence.contains("local idle timeout"), "and not confused with a local idle timeout: {sentence}");
    }

    #[test]
    fn stop_cancels_the_in_flight_request_closes_the_socket_and_allows_the_next_turn() {
        // J45: Stop must abort the request instead of waiting for the server, and the next message
        // must still be able to use a fresh agent after the shut-down pool (ADR 0398).
        let (opened_tx, opened_rx) = mpsc::channel();
        let (closed_tx, closed_rx) = mpsc::channel();
        let mut connections = 0usize;
        let (url, _requests) = testkit::stub_stream(move |stream| {
            connections = connections.saturating_add(1);
            if connections == 1 {
                write_stream_head(stream, "");
                let _ = opened_tx.send(());
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let mut buffer = [0u8; 128];
                let closed = loop {
                    match std::io::Read::read(stream, &mut buffer) {
                        Ok(0) => break true,
                        Ok(_) => continue,
                        Err(error)
                            if error.kind() == std::io::ErrorKind::WouldBlock
                                || error.kind() == std::io::ErrorKind::TimedOut =>
                        {
                            break false;
                        }
                        Err(_) => break true,
                    }
                };
                let _ = closed_tx.send(closed);
            } else {
                use std::io::Write;
                let body = Reply::saying("after cancel").into_wire().to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-cancel-socket")))
            .with_idle_timeout(Duration::from_secs(5));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "hello");
        backend.ask(&transcript);
        opened_rx.recv_timeout(Duration::from_secs(2)).expect("the stream opened");
        assert!(!backend.waiting(), "the request is in flight");
        backend.cancel();
        assert!(backend.waiting(), "cancel drops the answer immediately");
        assert!(
            closed_rx.recv_timeout(Duration::from_secs(1)).expect("the stub noticed the close"),
            "the socket was closed"
        );
        assert!(backend.take().is_none(), "no cancelled answer is delivered");

        backend.ask(&transcript);
        let reply = complete(&mut backend).expect("a fresh agent serves the next request");
        assert_eq!(reply.text, "after cancel");
    }

    #[test]
    fn a_silent_model_list_uses_its_short_timeout() {
        let (url, _requests) = testkit::stub_stream(|_stream| {
            std::thread::sleep(Duration::from_millis(600));
        });
        let started = Instant::now();
        let error =
            models_with_timeout(&url, None, Duration::from_millis(100)).expect_err("a silent listing times out");
        let sentence = error.sentence();
        assert!(sentence.contains("model list"), "the listing is named: {sentence}");
        assert!(sentence.contains("100 ms"), "the short bound is named: {sentence}");
        assert!(sentence.contains("timeout"), "it is reported as a timeout: {sentence}");
        assert!(started.elapsed() < Duration::from_millis(550), "the listing returned on its deadline");
    }

    /// Captured warn lines from the crate's logger, for the logging test in this binary.
    static LOG_LINES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

    /// A process-wide capture logger for the logging test.
    struct Capture;

    impl log::Log for Capture {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.level() <= log::Level::Warn && metadata.target().starts_with("z3l")
        }
        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata())
                && let Ok(mut lines) = LOG_LINES.lock()
            {
                lines.push(format!("{}: {}", record.target(), record.args()));
            }
        }
        fn flush(&self) {}
    }

    static CAPTURE: Capture = Capture;

    /// Installs the capture logger once; other tests only add ignored lines.
    fn install_log_capture() {
        use std::sync::Once;
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let _ = log::set_logger(&CAPTURE);
            log::set_max_level(log::LevelFilter::Warn);
        });
    }

    fn captured_line_for(url: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let found =
                LOG_LINES.lock().expect("log capture lock").iter().rev().find(|line| line.contains(url)).cloned();
            if let Some(line) = found {
                return line;
            }
            assert!(Instant::now() < deadline, "a warn line named {url} was logged");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn backend_failures_are_logged_at_warn_without_the_key() {
        install_log_capture();
        let folder = keyed("openai-log-capture");

        let (url, _requests) = testkit::stub_endpoint_status(503, r#"{"error":{"message":"backend overloaded"}}"#);
        let error = models(&url, Some(&folder)).expect_err("a 503 refusal is not a model list");
        assert!(error.sentence().contains("backend overloaded"), "the refusal carries the provider sentence");
        let line = captured_line_for(&url);
        assert!(line.contains("z3l::mcp"), "the log line carries the crate target: {line}");
        assert!(line.contains("failed"), "the log says the backend failed: {line}");
        assert!(line.contains("backend overloaded"), "the provider sentence is in the log: {line}");
        assert!(!line.contains(KEY_TEXT), "the key never enters a log line: {line}");

        let (chat_url, _requests) = testkit::stub_endpoint_status(500, r#"{"error":{"message":"chat backend broke"}}"#);
        let mut backend = OpenAi::new(Endpoint::new(chat_url.clone(), "stub-model"), Some(folder));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "hello");
        backend.ask(&transcript);
        let error = complete(&mut backend).expect_err("a 500 refusal fails the turn");
        assert!(error.sentence().contains("chat backend broke"));
        let line = captured_line_for(&chat_url);
        assert!(line.contains("failed") && line.contains("chat backend broke"), "the chat failure is logged: {line}");
        assert!(!line.contains(KEY_TEXT), "and still never logs the key: {line}");
    }
    fn croppable_png_bytes() -> Vec<u8> {
        use image::ImageEncoder as _;
        use std::io::Cursor;
        let image = image::RgbaImage::from_fn(8, 8, |x, y| image::Rgba([(x * 20) as u8, (y * 30) as u8, 7, 255]));
        let mut png = Vec::new();
        let mut cursor = Cursor::new(&mut png);
        image::codecs::png::PngEncoder::new(&mut cursor)
            .write_image(image.as_raw(), 8, 8, image::ExtendedColorType::Rgba8)
            .expect("the test picture encodes");
        png
    }

    fn sample_png_bytes() -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&64u32.to_be_bytes());
        bytes.extend_from_slice(&64u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes
    }

    #[derive(Debug)]
    struct SamplePreview;

    impl crate::Previewer for SamplePreview {
        fn preview(
            &self,
            _session: &Session,
            _size: crate::PreviewSize,
            _selection: &engine::FrameSelection,
        ) -> Result<Vec<u8>, String> {
            Ok(sample_png_bytes())
        }
    }

    #[test]
    fn a_render_preview_picture_reaches_the_next_model_request_as_an_image_part() {
        let mut served = 0u32;
        let (url, requests) = testkit::stub_stream(move |stream| {
            served += 1;
            let body = if served == 1 {
                json!({
                    "choices": [{
                        "message": {
                            "content": Value::Null,
                            "tool_calls": [{
                                "id": "call-preview",
                                "type": "function",
                                "function": {
                                    "name": TOOL_PREVIEW,
                                    "arguments": "{\"width\":64,\"height\":64}",
                                },
                            }],
                        },
                        "finish_reason": "tool_calls",
                    }]
                })
            } else {
                json!({ "choices": [{ "message": { "content": "I can see the cabinet." }, "finish_reason": "stop" }] })
            }
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = std::io::Write::write_all(stream, response.as_bytes());
        });
        let (mut session, _panel) = fixture();
        let scope = session.edit_scope();
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "draw the scene and look at it");
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-preview")));
        let mut turn = Turn::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        {
            let preview = SamplePreview;
            let mut door = crate::reads::MessageDoor::new(&mut session, scope).with_previewer(&preview);
            while !turn.is_done() && Instant::now() < deadline {
                turn.advance(&mut backend, &mut conversation, Lang::En, &mut door);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        session.end_edit();
        assert!(turn.is_done(), "the turn finished after the preview");

        let first = requests.recv_timeout(Duration::from_secs(5)).expect("the first completion request");
        let second = requests.recv_timeout(Duration::from_secs(5)).expect("the second completion request");
        let offered: Vec<&str> = first.body["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert!(offered.contains(&TOOL_PREVIEW), "render_preview is listed in chat tools: {offered:?}");
        let messages = second.body["messages"].as_array().expect("the next request carries the history");
        let image = messages
            .iter()
            .flat_map(|message| message["content"].as_array().into_iter().flatten())
            .find(|part| part["type"] == "image_url")
            .expect("the next request contains an image content part");
        let url = image["image_url"]["url"].as_str().unwrap_or_default();
        assert!(url.starts_with("data:image/png;base64,"), "the picture is an inline data URL: {url}");
        assert!(!second.body.to_string().contains(KEY_TEXT), "the key never enters the request body");
        assert!(
            !conversation.lines().iter().any(|line| line.text.contains(KEY_TEXT)),
            "and never enters the transcript"
        );
    }

    #[test]
    fn an_image_crop_returns_a_bounded_png_content_part_to_the_next_request() {
        // J58: the chat wire offers image_crop, the model crops a sketch attachment, and the next
        // request receives the enlarged region as an image content part with no key or temp file.
        let mut served = 0u32;
        let (url, requests) = testkit::stub_stream(move |stream| {
            served += 1;
            let body = if served == 1 {
                json!({
                    "choices": [{
                        "message": {
                            "content": Value::Null,
                            "tool_calls": [{
                                "id": "call-crop",
                                "type": "function",
                                "function": {
                                    "name": TOOL_CROP,
                                    "arguments": "{\"attachment\":1,\"rect\":[2,1,6,5],\"zoom\":2}",
                                },
                            }],
                        },
                        "finish_reason": "tool_calls",
                    }]
                })
            } else {
                json!({ "choices": [{ "message": { "content": "The sketch is 8 pixels wide." }, "finish_reason": "stop" }] })
            }
            .to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = std::io::Write::write_all(stream, response.as_bytes());
        });
        let (mut session, _panel) = fixture();
        let scope = session.edit_scope();
        let attachment = crate::ImageAttachment::from_bytes("sketch.png", croppable_png_bytes()).expect("a PNG");
        let mut conversation = Conversation::new();
        conversation
            .push_with_images(Speaker::Person, "read the sketch", std::slice::from_ref(&attachment))
            .expect("the image attaches");
        let images = conversation.images().to_vec();
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-crop")));
        let mut turn = Turn::new();
        let deadline = Instant::now() + Duration::from_secs(10);
        {
            let mut door = crate::reads::MessageDoor::new(&mut session, scope).with_images(&images);
            while !turn.is_done() && Instant::now() < deadline {
                turn.advance(&mut backend, &mut conversation, Lang::En, &mut door);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        session.end_edit();
        assert!(turn.is_done(), "the turn finished after the crop");

        let first = requests.recv_timeout(Duration::from_secs(5)).expect("the first completion request");
        let second = requests.recv_timeout(Duration::from_secs(5)).expect("the second completion request");
        let offered: Vec<&str> = first.body["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert!(offered.contains(&TOOL_CROP), "image_crop is listed in chat tools: {offered:?}");
        let messages = second.body["messages"].as_array().expect("the next request carries the history");
        let urls: Vec<&str> = messages
            .iter()
            .flat_map(|message| message["content"].as_array().into_iter().flatten())
            .filter(|part| part["type"] == "image_url")
            .filter_map(|part| part["image_url"]["url"].as_str())
            .collect();
        assert_eq!(urls.len(), 2, "the original attachment and the crop both travel as image parts: {urls:?}");
        let crop = crate::ImageAttachment::from_data_url("crop.png", urls[1]).expect("a PNG data URL");
        let decoded = image::load_from_memory(crop.bytes()).expect("a PNG").to_rgba8();
        assert_eq!(decoded.dimensions(), (8, 8), "the requested 2x enlargement of a 4x4 region");
        assert_eq!(decoded.get_pixel(0, 0).0, [40, 30, 7, 255], "the requested region starts at (2, 1)");
        assert_eq!(decoded.get_pixel(7, 7).0, [100, 120, 7, 255], "and ends at (6, 5)");
        assert!(
            messages.iter().any(|message| {
                message["role"] == "tool"
                    && message["content"].as_str().is_some_and(|text| {
                        text.contains("\"rect\":[2,1,6,5]") && text.contains("\"mime_type\":\"image/png\"")
                    })
            }),
            "the tool result reports the crop geometry beside the picture"
        );
        assert!(!second.body.to_string().contains(KEY_TEXT), "the key never enters the request body");
        assert!(
            !conversation.lines().iter().any(|line| line.text.contains(KEY_TEXT)),
            "and never enters the transcript"
        );
        assert!(
            conversation.lines().iter().any(|line| line.text.contains("image_crop returned an image (8 x 8")),
            "the person sees the crop through the existing attachment path: {:?}",
            conversation.lines()
        );
    }

    #[test]
    fn generation_bounds_travel_with_the_request_and_finish_reason_length_is_kept() {
        let deepseek =
            request_body(&Endpoint::new("https://api.example.com/v1", "deepseek-v4.1-flash"), &Conversation::new());
        assert_eq!(
            deepseek["max_tokens"],
            json!(REASONING_REPLY_TOKENS),
            "a reasoning model gets room for hidden reasoning plus its answer, still bounded"
        );
        const {
            assert!(REASONING_REPLY_TOKENS > MAX_REPLY_TOKENS, "J54 still bounds every reasoning reply");
        }
        assert_eq!(deepseek["reasoning_effort"], json!("low"), "a reasoning model gets its reasoning bound");
        let local = request_body(&Endpoint::new("https://api.example.com/v1", "local-model"), &Conversation::new());
        assert_eq!(local["max_tokens"], json!(MAX_REPLY_TOKENS));
        assert!(local.get("reasoning_effort").is_none(), "a model with no reasoning parameter is not sent one");
        assert_eq!(reply_token_budget("gpt-5-mini"), REASONING_REPLY_TOKENS);
        assert_eq!(reply_token_budget("o3"), REASONING_REPLY_TOKENS);
        assert_eq!(reply_token_budget("local-model"), MAX_REPLY_TOKENS);

        let whole = reply_from(&json!({
            "choices": [{ "message": { "content": "cut" }, "finish_reason": "length" }]
        }))
        .expect("a whole reply");
        assert_eq!(whole.finish_reason.as_deref(), Some("length"));

        let (url, _requests) = testkit::stub_events(vec![
            json!({
                "choices": [{ "delta": { "content": "cut" }, "finish_reason": "length" }]
            })
            .to_string(),
        ]);
        let mut backend = OpenAi::new(Endpoint::new(url, "stub-model"), Some(keyed("openai-length")));
        let mut transcript = Conversation::new();
        transcript.push(Speaker::Person, "write a lot");
        backend.ask(&transcript);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut last = None;
        while Instant::now() < deadline {
            if let Some(answer) = backend.take() {
                last = Some(answer.expect("a reply"));
                if last.as_ref().is_some_and(|reply| !reply.more) {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(last.expect("the stream ended").finish_reason.as_deref(), Some("length"));
    }

    #[test]
    fn a_reply_truncated_inside_hidden_reasoning_continues_to_the_tool_call() {
        // J59: the provider spends the whole reply bound on hidden reasoning and stops with
        // finish_reason=length. The turn must not report done at revision 0: it continues within
        // the J54 caps, tells the model it was cut off, and lands the tool-calling continuation.
        let (mut session, panel) = fixture();
        session.set_agent_mode(engine::AgentMode::Build);
        let scope = session.edit_scope();
        let arguments = json!({
            "steps": [{ "command": "node.rename", "params": { "node": panel.get(), "name": "Left" } }]
        })
        .to_string();
        let mut connections = 0usize;
        let cut_reasoning = "Maybe choose ".repeat(1200);
        let (url, requests) = testkit::stub_stream(move |stream| {
            connections += 1;
            write_stream_head(stream, "");
            match connections {
                1 => {
                    write_event(
                        stream,
                        &json!({ "choices": [{ "delta": { "reasoning_content": cut_reasoning } }] }).to_string(),
                    );
                    write_event(
                        stream,
                        &json!({ "choices": [{ "delta": {}, "finish_reason": "length" }] }).to_string(),
                    );
                }
                2 => {
                    write_event(
                        stream,
                        &json!({
                            "choices": [{
                                "delta": { "tool_calls": [{
                                    "index": 0,
                                    "id": "call-batch",
                                    "function": { "name": "command_batch", "arguments": arguments }
                                }] }
                            }]
                        })
                        .to_string(),
                    );
                    write_event(
                        stream,
                        &json!({ "choices": [{ "delta": {}, "finish_reason": "tool_calls" }] }).to_string(),
                    );
                }
                _ => {
                    write_event(
                        stream,
                        &json!({ "choices": [{ "delta": { "content": "Renamed the side." } }] }).to_string(),
                    );
                    write_event(stream, &json!({ "choices": [{ "delta": {}, "finish_reason": "stop" }] }).to_string());
                }
            }
            write_event(stream, "[DONE]");
        });
        let mut backend = OpenAi::new(Endpoint::new(url, "deepseek-v4.1-flash"), Some(keyed("openai-j59")));
        let mut conversation = Conversation::new();
        conversation.push(Speaker::Person, "build the cabinet");
        let mut turn = Turn::new();
        let before = session.project().revision();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut checked_truncated = false;
        while !turn.is_done() && Instant::now() < deadline {
            {
                let mut door = crate::reads::MessageDoor::new(&mut session, scope);
                turn.advance(&mut backend, &mut conversation, Lang::En, &mut door);
            }
            if !checked_truncated && conversation.lines().iter().any(|line| line.text.contains("finish_reason=length"))
            {
                checked_truncated = true;
                assert!(!turn.is_done(), "a truncated reply never ends the turn as done");
                assert_eq!(session.project().revision(), before, "nothing is claimed at revision 0");
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        session.end_edit();
        assert!(checked_truncated, "the truncation note reached the transcript");
        assert!(turn.is_done(), "the turn finished after the continuation");
        assert_eq!(turn.calls(), 3, "the turn continued past the cut reply to the tool call and answer");
        assert!(!turn.is_paused_at_limit(), "the continuation finished inside the J54 caps");
        assert_eq!(name(&session, panel).as_deref(), Some("Left"), "the continued tool call landed");
        let first = requests.recv_timeout(Duration::from_secs(5)).expect("the first stub request");
        let second = requests.recv_timeout(Duration::from_secs(5)).expect("the continuation request");
        assert_eq!(
            first.body["max_tokens"],
            json!(REASONING_REPLY_TOKENS),
            "the reasoning model's bound leaves room for its answer"
        );
        assert!(
            second.body["messages"].to_string().contains("finish_reason=length"),
            "the continuation request carries the truncation report: {}",
            second.body
        );
    }
}
