//! The tools: what a client calls, what each takes, and what an answer is.
//!
//! A tool's arguments are typed structs that derive `serde` and `schemars`, and the schema a client
//! reads is derived from the struct the tool parses, so the two cannot drift apart — the same rule a
//! command's parameters follow (ADR 0185, ADR 0195). The names and the descriptions are English
//! prose because the reader is a model and not a person at the window: the interface's words come
//! from `text::Message`, and a sentence a client reads on the wire is the wire's own vocabulary, as
//! `CommandError`'s display already is.
//!
//! The tools are coarse and few on purpose. `command_list` is the discovery surface — the ids in
//! short rows, and one command's parameter schema for the id that is named, because sixty-six
//! schemas inline is more than a caller's context holds (J15) — `command_run` is one step,
//! `command_batch` is a list of steps that lands in one undo entry, `undo` takes one entry back,
//! `query` is the read model, `inspect` is the mistakes the rules prove and `render_preview` is the
//! scene as one picture. Two tools per command id would be a hundred names for no gain.

use std::collections::BTreeMap;
use std::sync::Arc;

use engine::Query;
use materials::MaterialRequest;

use crate::blueprint::{BlueprintCheckRequest, BlueprintVerifyRequest};
use model::Id;
use rmcp::model::{JsonObject, Tool};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The tool that lists what this build can dispatch.
pub const TOOL_LIST: &str = "command_list";
/// The tool that dispatches exactly one command.
pub const TOOL_RUN: &str = "command_run";
/// The tool that dispatches a list of commands as one operation.
pub const TOOL_BATCH: &str = "command_batch";
/// The tool that takes back the last undo entry.
pub const TOOL_UNDO: &str = "undo";
/// The tool that asks the scene a question and writes nothing.
pub const TOOL_QUERY: &str = "query";
/// The tool that reports the mistakes the rules can prove, and writes nothing.
pub const TOOL_FINDINGS: &str = "inspect";
/// The chat-only tool that records one line of working state and decisions between rounds (J54).
pub const TOOL_SCRATCHPAD: &str = "scratchpad";
/// The tool that reports the window's own state, which only an attached channel can answer.
pub const TOOL_INSPECT: &str = "ui_inspect";
/// The tool that draws the scene and answers the picture, which only a process with a device can.
pub const TOOL_PREVIEW: &str = "render_preview";
/// The read-only tool that crops and enlarges a chat image attachment (J58).
pub const TOOL_CROP: &str = "image_crop";
/// The tool that performs the material-library operations the window and the CLI share (J34).
pub const TOOL_MATERIALS: &str = "materials";
/// The tool that opens or focuses a user-interface surface of the running window (J36).
pub const TOOL_OPEN: &str = "ui_open";
/// The tool that acts on the running window's view state: tabs, panels, selection, fields and named
/// controls (J37).
pub const TOOL_ACTION: &str = "ui_action";
/// The read-only tool that lists, searches, shows and exports saved assistant sessions (J47).
pub const TOOL_SESSIONS: &str = "assistant_sessions";
/// The shared expression calculator every numeric field also uses (J48).
pub const TOOL_CALCULATE: &str = "calculate";
/// The read-only Furniture Blueprint validator (J53).
pub const TOOL_BLUEPRINT_CHECK: &str = "blueprint_check";
/// The read-only Blueprint-versus-scene verifier (J53).
pub const TOOL_BLUEPRINT_VERIFY: &str = "blueprint_verify";
/// The read-only Furniture Knowledge Base lookup (J55).
pub const TOOL_KNOWLEDGE: &str = "knowledge";

/// The sentence `ui_open` answers with in a process that has no window to open a surface in.
pub const NO_WINDOW_OPEN: &str = "this process serves a document without a window: `ui_open` asks the window a person is looking \
     at to open a surface, and there is none here";

/// The sentence `ui_action` answers with in a process that has no window to act on.
pub const NO_WINDOW_ACTION: &str = "this process serves a document without a window: `ui_action` asks the window a person is \
     looking at to change its view state, and there is none here";

/// The sentence `image_crop` answers a door with no chat image history.
pub const NO_CHAT_IMAGES: &str = "this door has no chat image attachments: `image_crop` reads an image from the \
     assistant conversation in the window, and a served or headless door carries none";

/// The sentence `ui_inspect` answers a chat turn with when the door has no window snapshot.
pub const NO_WINDOW_INSPECT: &str = "this turn has no window attached: `ui_inspect` reports the running window's view state \
     and UI target registry, and this door has neither; read the scene with `query` instead";

/// The longest `ui_inspect` filter, in characters (U245).
pub const MAX_FILTER_CHARS: usize = 128;
/// The default page size of `ui_inspect` (U245).
pub const DEFAULT_INSPECT_LIMIT: usize = 100;
/// The largest page size of `ui_inspect` (U245).
pub const MAX_INSPECT_LIMIT: usize = 200;

/// Checks a target kind wire word and returns it when it is known (U245).
pub fn target_kind(word: &str) -> Option<&'static str> {
    match word {
        "surface" => Some("surface"),
        "panel" => Some("panel"),
        "tab" => Some("tab"),
        "section" => Some("section"),
        "control" => Some("control"),
        "field" => Some("field"),
        "row" => Some("row"),
        "item" => Some("item"),
        "dialog" => Some("dialog"),
        "popover" => Some("popover"),
        _ => None,
    }
}

/// The arguments of `render_preview`: the size of the picture.
///
/// Both sides are pixels and both are bounded; a call that names no size asks for the default, and a
/// size outside the bounds is refused with the bound in the sentence rather than clamped into a
/// picture the caller did not ask for (ADR 0228).
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewRequest {
    /// The picture's width in pixels, from 64 to 1600.
    #[serde(default = "default_width")]
    pub width: u32,
    /// The picture's height in pixels, from 64 to 1600.
    #[serde(default = "default_height")]
    pub height: u32,
    /// Keep only this node and its descendants, framing its world bounds (U179).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Id>,
    /// Omit these nodes and their descendants from the picture (U179).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<Id>,
}

impl Default for PreviewRequest {
    fn default() -> Self {
        Self { width: default_width(), height: default_height(), only: None, hide: Vec::new() }
    }
}

impl PreviewRequest {
    /// The frame selection this request names, for the shell's previewer.
    pub fn selection(&self) -> engine::FrameSelection {
        engine::FrameSelection { only: self.only, hide: self.hide.clone() }
    }
}

/// The arguments of `image_crop`: one chat image attachment, a rectangle and an optional zoom (J58).
///
/// `attachment` is the 1-based position of the image among the conversation's image parts, in wire
/// order; `rect` is `[x0, y0, x1, y1]` with a top-left origin and exclusive right and bottom edges,
/// read as pixels or, when `normalized` is true, as fractions of the image width and height.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CropRequest {
    /// The 1-based number of the image attachment in this chat's history, in arrival order.
    pub attachment: u32,
    /// The crop rectangle `[x0, y0, x1, y1]`: top-left origin, right and bottom edges exclusive.
    pub rect: [f64; 4],
    /// Read `rect` as fractions of the image width and height (0..=1) instead of pixels.
    #[serde(default)]
    pub normalized: bool,
    /// Enlargement factor, default 1; the output scale is reduced when a side would pass 1024 px.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom: Option<f64>,
}

/// The width a call that names none asks for: 4:3, which is the viewport's own shape.
const fn default_width() -> u32 {
    640
}

/// The height a call that names none asks for.
const fn default_height() -> u32 {
    480
}

/// The arguments of `calculate`: one expression or a list of them, with named inputs (J48).
///
/// The same evaluator a numeric field uses, extended with units, functions and a program of
/// statements. `lang` chooses the language of a refusal sentence (`en` or `ru`, default `en`) so a
/// person and a model read the identical text the field shows.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CalculateRequest {
    /// One expression or a `;`-separated list of expressions and `name = expression` assignments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    /// Several expressions evaluated in order in one shared variable scope.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expressions: Vec<String>,
    /// Named input values, each a number or an expression string (including units, e.g. `10 cm`).
    #[serde(default, deserialize_with = "variables_of")]
    pub variables: BTreeMap<String, String>,
    /// The refusal language: `en` (default) or `ru`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

/// Reads variable values as numbers or strings so a model may send either shape.
fn variables_of<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error> {
    use serde::Deserialize;
    let raw = BTreeMap::<String, Value>::deserialize(deserializer)?;
    let mut variables = BTreeMap::new();
    for (name, value) in raw {
        let text = match value {
            Value::String(text) => text,
            Value::Number(number) => number.to_string(),
            _ => {
                return Err(serde::de::Error::custom(format!(
                    "variable `{name}` must be a number or an expression string"
                )));
            }
        };
        variables.insert(name, text);
    }
    Ok(variables)
}

/// The arguments of `inspect`: none.
///
/// The rules read the document, the catalogue and the profile the session already holds, so a
/// caller has nothing to pass and a mistyped key is refused instead of ignored.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindingsRequest {}

/// The arguments of `undo`: none.
///
/// Taking back the last entry is one act with no parameter: which entry it is is the history's
/// answer, and a caller that wants two entries back calls it twice.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UndoRequest {}

/// The read-only assistant-session request (J47): list, search, show or export a local sidecar.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionsRequest {
    /// The operation: `list`, `search`, `show` or `export`.
    pub action: String,
    /// The session id for `show` and `export`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The text matched by `search` against names, projects, models and transcript words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Restrict list/search to pinned sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// The export format: `jsonl` (default) or `markdown`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    /// Zero-based offset into the bounded rows or records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u32>,
    /// Maximum rows (at most 50) or records (at most 200) returned per call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The arguments of `command_list`: nothing, or the one command whose schema the answer carries.
///
/// An empty object rather than no arguments at all, so a client that sends `{}` and one that sends
/// nothing are the same call, and a misspelt key is refused instead of ignored.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommandListRequest {
    /// The one command id whose parameter schema the answer carries, instead of the domain guide.
    ///
    /// The short rows are the whole registry, which is the answer a caller reads once; a schema is
    /// read one id at a time, because sixty-six of them at once is an answer no context holds (J15).
    /// An id this build does not dispatch is refused with the ids that exist.
    #[serde(default)]
    pub command: Option<String>,
}

/// The arguments of `knowledge`: one stable topic id, or nothing for the bounded index (J55).
///
/// The lookup is read-only in Plan and Build: it takes no document, moves no revision and leaves no
/// undo entry. An unknown topic is refused readably with the known ids.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KnowledgeRequest {
    /// The stable topic id to read; omit it to list every topic and on-demand skill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
}

/// The arguments of the chat turn's `scratchpad`: the one-line state kept in the wire history.
///
/// It is chat state and never document data: the turn keeps it in its own conversation messages so
/// a later round reads the decisions instead of re-deriving them from scratch (J54).
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScratchpadCall {
    /// The one-line working state: what was learned, what changed, what is next.
    pub state: String,
    /// Optional next action, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// The arguments of `command_run`: one command, with the parameters its schema describes.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunRequest {
    /// The stable command id, as `command_list` prints it.
    pub command: String,
    /// The parameters the command takes: one JSON object whose keys the command's own schema
    /// describes, or an empty object when the command takes none.
    ///
    /// A client that serialises the object into a string is read the same way ([`params_of`]): a
    /// model writing JSON by hand nests one string too deep, and refusing that would be a refusal
    /// about the envelope instead of about the command. A value that is not an object — a bare
    /// string, an array, a number — is refused before the command runs, with a sentence that names
    /// `params` and the shape to send (J16). Read the object's keys with `command_list` and the
    /// command id.
    #[serde(default = "empty_params", deserialize_with = "params_of")]
    #[schemars(extend("type" = "object"))]
    pub params: Value,
    /// The product the command works in; the open one when it is absent.
    ///
    /// A furniture part is born only inside the open product (ADR 0098), and opening one is session
    /// view state: it moves no revision and leaves no undo entry, so naming a product is not a step.
    #[serde(default)]
    pub product: Option<Id>,
    /// Dispatch the command and write nothing, reporting what would have landed.
    #[serde(default)]
    pub dry_run: bool,
    /// Write the scene after the command lands, so the file holds what it did.
    ///
    /// The field a batch carries, said once here so a run and a batch of one are the same call
    /// (ADR 0185, ADR 0198).
    #[serde(default)]
    pub save: bool,
}

impl RunRequest {
    /// The batch the run is: the same call with one step.
    ///
    /// `command_run` is not a second path through the engine — a run that took a different route
    /// could report a different undo entry than a batch of one (ADR 0185, ADR 0198).
    pub fn batch(&self) -> BatchRequest {
        BatchRequest {
            steps: vec![StepRequest::new(self.command.clone(), self.params.clone())],
            product: self.product,
            atomic: true,
            dry_run: self.dry_run,
            save: self.save,
        }
    }
}

/// The arguments of `command_batch`: the steps, and how they land.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BatchRequest {
    /// The steps, dispatched in order.
    pub steps: Vec<StepRequest>,
    /// The product the batch works in; the open one when it is absent.
    ///
    /// A furniture part is born only inside the open product (ADR 0098), and opening one is session
    /// view state: it moves no revision and leaves no undo entry, so naming a product is not a step
    /// of the batch and a refusal does not take it back. A scene with two products and none named
    /// leaves the workspace as it was, and the first step that needs a product refuses in its own
    /// words.
    #[serde(default)]
    pub product: Option<Id>,
    /// Keep the batch whole: a refusal takes back every step before it.
    ///
    /// The default is the command line's recipe and a chat turn's promise, one operation or none.
    /// `false` keeps the steps that ran, which is what a caller measuring one after another asks
    /// for; the answer says which of the two happened.
    #[serde(default = "yes")]
    pub atomic: bool,
    /// Dispatch every step and write nothing, reporting what would have landed.
    #[serde(default)]
    pub dry_run: bool,
    /// Write the scene after the batch lands, so the file holds what the batch did.
    ///
    /// The document a person is looking at is written only when the caller asks: a landed batch
    /// leaves the tab dirty and the person's own *Save* is the write, because a file nobody asked
    /// for could overwrite work they have not saved yet (ADR 0005, X114). The save goes to the file
    /// the scene was opened from or last saved to, and a scene that has none refuses with the
    /// sentence that names the person's act — a caller never chooses a path (ADR 0188).
    ///
    /// A headless session (`z3l mcp serve <scene>`) is written on every landed batch whether this is
    /// set or not: naming the file when the process started is the same ask, made once.
    #[serde(default)]
    pub save: bool,
}

/// One step of a batch: a command id, the parameters it takes, and the name a later step calls what
/// it made.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepRequest {
    /// The stable command id.
    pub command: String,
    /// The parameters the command takes: one JSON object whose keys the command's own schema
    /// describes, or an empty object when it takes none.
    ///
    /// The string form is read too, for the reason [`params_of`] gives, and anything that is not
    /// an object is refused before the batch runs. Read the object's keys with `command_list` and
    /// the step's command id.
    #[serde(default = "empty_params", deserialize_with = "params_of")]
    #[schemars(extend("type" = "object"))]
    pub params: Value,
    /// The name this step gives the node it creates, so a later step of the same batch can refer to
    /// it as `{"$ref": "<name>"}` in place of an id it cannot know yet.
    ///
    /// A name belongs to the batch, not to the document: it is resolved as the batch runs and never
    /// serialized. A step that creates no node may be named and cannot be referred to, and a name a
    /// second step takes is refused rather than shadowing the first.
    #[serde(rename = "as", default)]
    pub name: Option<String>,
}

impl StepRequest {
    /// A step that dispatches `command` with `params` and names nothing.
    pub fn new(command: impl Into<String>, params: Value) -> Self {
        Self { command: command.into(), params, name: None }
    }

    /// The same step under `name`, which a later step of the batch refers to.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }
}

/// The empty parameter object a step with no parameters carries.
///
/// An omitted `params` is `{}` and not `null`: a null would reach the command's own parser and come
/// back as "invalid type: null", which says nothing about the command (the command line's recipe
/// reads a missing `params` the same way).
fn empty_params() -> Value {
    Value::Object(JsonObject::new())
}

/// The parameters a step carries, whether the wire sent the object or its JSON inside a string.
///
/// A model writing arguments by hand and a client that serialises every nested value produce
/// `"{\"node\": 2}"` where the schema says object, and the string form is parsed here so the
/// data reaches the command instead of the envelope refusing it (J28). What the string holds must
/// still be the one object a command takes: a string that is not JSON, a JSON array or any other
/// value is refused here with the field's name and the shape to send, instead of reaching the
/// command whose parser would name a Rust type the caller cannot see (J16).
fn params_of<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Value, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let params = match value {
        Value::String(text) => serde_json::from_str(&text).unwrap_or(Value::String(text)),
        other => other,
    };
    if params.is_object() {
        Ok(params)
    } else {
        Err(serde::de::Error::custom(format!(
            "`params` is one JSON object whose keys the command's own schema describes, not {}; read \
             that schema with `command_list` and the command id, and send the object",
            value_kind(&params)
        )))
    }
}

/// What a JSON value is, for the sentence that says what was sent instead of the object.
///
/// The words are the ones a caller can find in its own request: a string, an array, a number, a
/// flag or null.
const fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a flag",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

/// The default of a switch that is on, spelled out because `Default` is not `true`.
const fn yes() -> bool {
    true
}

/// What one tool answered: the JSON the client reads, whether the call failed, and the picture when
/// the tool drew one.
///
/// A refusal is a result and not a protocol error: the command's own sentence is what a model can
/// act on, so it travels inside the answer with `failed` set, and the client still sees the report
/// of what did and did not land (ADR 0185). The image is a block of its own beside the JSON, because
/// the protocol has one and a client draws it without decoding our answer (ADR 0228).
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    body: Value,
    failed: bool,
    image: Option<Vec<u8>>,
}

impl Answer {
    /// An answer that did what it was asked.
    pub const fn ok(body: Value) -> Self {
        Self { body, failed: false, image: None }
    }

    /// An answer that failed: a step refused, or the file could not be written.
    pub fn fail(body: Value) -> Self {
        Self { body, failed: true, image: None }
    }

    /// An answer that carries one sentence and nothing else, which is a refusal.
    pub fn refused(sentence: impl Into<String>) -> Self {
        Self::fail(json!({ "error": sentence.into() }))
    }

    /// The same answer with a PNG beside its report.
    pub fn with_image(mut self, png: Vec<u8>) -> Self {
        self.image = Some(png);
        self
    }

    /// The JSON the client reads.
    pub const fn body(&self) -> &Value {
        &self.body
    }

    /// The picture the answer carries, when the tool drew one.
    pub fn image(&self) -> Option<&[u8]> {
        self.image.as_deref()
    }

    /// Whether the call failed: a command refused, a step did not land, a save did not happen.
    pub const fn failed(&self) -> bool {
        self.failed
    }

    /// Whether the answer says the file holds the batch it reports.
    ///
    /// The wire's own word, read back where the file was written for the person: a save a caller
    /// asked for is their *Save*, performed on the document in front of them, so the shell clears
    /// the dirty marker on this answer and on nothing else (X114).
    pub fn written(&self) -> bool {
        self.body.get("written").and_then(Value::as_bool).unwrap_or(false)
    }
}

/// The tool list a headless session offers: the coarse tools and no window report.
pub fn definitions() -> Vec<Tool> {
    headless_definitions()
}

/// The coarse tools, with the schema each one's own argument type publishes.
///
/// A schema is built per call, the way a command's own is: discovery is not the frame path, and a
/// value that lived in a `static` would have to be built at startup for a client that may never
/// connect.
pub fn headless_definitions() -> Vec<Tool> {
    vec![
        Tool::new(
            TOOL_LIST,
            "List every command this build can dispatch: one short row per command with the stable id, \
             the English label, the world it serves (`furniture`, `geometry`, `tree`, `scene`) and what \
             it creates. The same answer carries `domain`: the guide a caller reads before it composes \
             anything, with the two worlds of the program, the order of a build from scratch, the \
             shapes a product frame takes, the stances of a panel, the semantic classes with the words \
             a person types for them, the units and the sides. The same answer carries `mode` and, in \
             plan mode, `mode_note`: check it as the first step of a turn, because plan and build are \
             the person's switch in the assistant panel (Ctrl+J). Call this first: the ids and the domain \
             come from here. Name one command with `command` to read the JSON Schema of its \
             parameters instead — the schema `command_run` parses, one id at a time, so the list stays \
             inside a caller's context. An id this build does not dispatch is refused with the ids that \
             exist.",
            object_schema::<CommandListRequest>(),
        ),
        Tool::new(
            TOOL_RUN,
            "Dispatch exactly one command by its stable id. The document change is one undo entry. \
             With `product` the command works in that product, and naming it opens the product first: \
             a furniture part is born only inside the open product. Opening is a view operation, not \
             an undo entry. With `dry_run` the command runs and nothing is written, so the answer is \
             the plan. With `save` the scene is written to the file it was opened from once the \
             command lands; without it the window's document is left unsaved, and a scene that has no \
             path yet refuses the save instead of writing a new file.",
            object_schema::<RunRequest>(),
        ),
        Tool::new(
            TOOL_BATCH,
            "Dispatch a list of commands as one operation: in order, and by default all or nothing, \
             so a refusal takes back every step before it and the whole list is one undo entry. A step \
             may name what it creates with `as`, and a later step may refer to that name as \
             {\"$ref\": \"<name>\"} wherever the command's schema wants an id, so one build is one \
             call and one undo entry. The answer reports which nodes the batch created, changed and \
             removed, what a file write did, and the `open_product` it ran in. With `product` the \
             batch works in that product, and naming it opens the product first: a furniture part is \
             born only inside the open product, and opening is a view operation rather than a step. \
             With `dry_run` every step runs and nothing is written. A session in plan mode answers \
             every batch this way whatever the request says; `command_list` names the mode. In plan \
             mode never call this tool to attempt a change and never try to work around the refusal: \
             study the task with reads, prepare the plan and tell the person to switch the chat to \
             Build in the assistant panel (Ctrl+J). Plan and \
             build are a person's switch, held by the session: no tool changes it, and a plan answer \
             carries the sentence that names the panel and the key in its `mode_note`. With `save` \
             the scene is written to the file it was opened from once the batch lands, which is how \
             an agent's build survives the window closing; without it the window's document stays \
             unsaved and its own Save is the write. A scene that has no path yet refuses the save \
             with the sentence that names the person's act, because a caller never chooses a path.",
            object_schema::<BatchRequest>(),
        ),
        Tool::new(
            TOOL_UNDO,
            "Take back the last undo entry of this session, so a turn that landed something wrong is 
             corrected instead of pushed further: the document returns to exactly what it held before 
             that entry, and the answer reports the revision it now holds and whether another entry is 
             left to take back. One message of a chat turn is one entry (ADR 0187), so this takes back 
             a whole message rather than one call of it. In plan mode never call this tool or try 
             to work around the refusal: plan and build are the switch a person turns in the 
             assistant panel (Ctrl+J), and undoing is a write; prepare the plan and tell the person 
             to switch to Build instead. A session with nothing to undo refuses with that sentence.",
            object_schema::<UndoRequest>(),
        ),
        Tool::new(
            TOOL_QUERY,
            "Ask the scene one question and write nothing: `tree`, `nodes`, `node`, `box`, `bounds`, \
             `parts`, `diagnostics`, `niche`, `materials` — the records the workshop's catalogue \
             carries, with the id a command names a board or a band by, its thickness, the sheet it \
             is bought in and the width a band covers, filtered and paged with `filter` (`text`, \
             `class`, `sheet`, `thickness`, `cursor`, `limit`; 100 rows by default) — or \
             `render_materials`, the merged render material library with each record's global id, \
             name, library origin, read-only flag, base channels and compact decor and roughness \
             summaries, narrowed by an optional \
             `filter` (`library`, `name`, `id`). `nodes` is one row per node with its geometry kind, \
             vertex and face counts, bounds, material and render material and its import leftover, \
             narrowed by an optional `filter` (`kind`, `geometry`, `group`, `missing_material`, \
             `under`, `in_bounds`, `near`, `limit`); the answer carries `total`, the bounded `nodes` \
             rows and the `leftovers` counts of the selection. `node` reads one node in detail; \
             `full` adds its placement, world matrix, outline segments with local and world \
             coordinates, banding, profiles, machining and materials. The answer is the report the \
             command line prints, so a caller and the window cannot disagree about the document.",
            object_schema::<Query>(),
        ),
        Tool::new(
            TOOL_FINDINGS,
            "Inspect the scene for the mistakes the rules can prove: a part that leaves its product's \
             envelope, two bodies that share volume, a shelf that does not fit the opening between \
             its uprights, a hanging rail in the wrong place, a visible edge with no banding or a \
             hidden one that carries it, a front whose gap or width is wrong, a part larger than the \
             sheet it is cut from, a fastener run that does not fit its board, hardware crossing a \
             panel outside declared machining (`hardware_inside_panel`), two hardware or fastener \
             bodies colliding (`hardware_overlap`), a joint whose panel \
             is gone, two joints stacked on one end or one whose contact patch is empty, two panels \
             whose broad faces lie in one world plane and overlap (`coplanar_faces`), and the scene's \
             import leftovers — closed paths, meshes under 5 mm, flat fragments, degenerate \
             extrusions and empty containers — counted once (`import_leftover`). The answer is one \
             list ordered by severity then code: every finding names the document ids it blames, \
             its `objects` (id, name, class, kind) and a world `location` when geometric, \
             says in one sentence what a person would see, and carries the commands a fix would \
             dispatch (an empty list when the fix is a decision rather than a command). The pass \
             writes nothing and moves no revision. Read this before explaining a scene: the rules \
             find the mistake and the model explains it.",
            object_schema::<FindingsRequest>(),
        ),
        Tool::new(
            TOOL_PREVIEW,
            "Draw the scene and answer the picture: one PNG of what this session holds, from the \
             document's own camera when it has one and otherwise framed to fit the whole scene. The \
             arguments are `width` and `height` in pixels, each from 64 to 1600, and the default is \
             640 by 480; a size outside the bounds is refused with the bound in the sentence, and a \
             picture that encodes to more than 4 MiB is refused rather than sent. Optional `only` \
             and `hide` by node id narrow a diagnostic picture: `only` keeps one node and its \
             descendants and frames its bounds, `hide` omits each named node's subtree, and an id \
             not in the scene is refused with the id. The answer carries the image as a block of its \
             own beside a JSON report of the width, height, byte count and revision it drew — a \
             picture is what a person would look at, so look at it before describing what you \
             built. The call writes nothing and moves no revision.",
            object_schema::<PreviewRequest>(),
        ),
        Tool::new(
            TOOL_CROP,
            "Read one region of a chat image attachment as an enlarged PNG image block. `attachment` \
             is the 1-based number of an image in this chat's history, in the order the images \
             arrived (the person's attachments, then tool pictures such as `render_preview` and \
             earlier crops). `rect` is `[x0, y0, x1, y1]` with a top-left origin and exclusive right \
             and bottom edges, in pixels unless `normalized` is true where the coordinates are \
             0..=1 fractions of the image size; an optional `zoom` (default 1, at most 16) \
             enlarges the crop. The output is capped at 1024 pixels a side — the scale is reduced \
             uniformly to fit — and at 1 MiB encoded, which refuses rather than sends an oversized \
             picture. Out-of-bounds, degenerate, non-finite, unknown, missing or undecodable \
             attachments are refused with a readable sentence naming the image size or count. \
             Read-only in Plan and Build: writes no document field, moves no revision, leaves no \
             undo entry and reads no file or disk path; the crop returns through the chat's own \
             image content-part path, so inspect sketches and dimensions with repeated crops.",
            object_schema::<CropRequest>(),
        ),
        Tool::new(
            TOOL_MATERIALS,
            "Work the workshop's render-material library the way the material window and `z3l \
             materials` do: one request whose `action` names the act. `list`, `libraries`, \
             `textures` and `read` write nothing. `create` makes a Surface or Light asset with its \
             explicit immutable `kind` and returns its full record (a channel alias for every \
             rendered channel lives in the schema; `emboss` is a preset code or a custom row, \
             `light` is the Light's colour/temperature, intensity, mask, spread, near fade and \
             two-sided flag). `edit` changes only the channels it names, `rename`, `duplicate`, \
             `delete`, `override_standard` and `reset_standard` follow the window's own rules, \
             including workspace overrides of standard records. `folder_create` and `folder_rename` \
             manage material folders; `texture_import`, `texture_replace`, `texture_rename`, \
             `texture_duplicate`, `texture_delete` and `texture_generate` manage the workspace \
             `textures/` assets (the generator draws a tileable wood, parquet, laminate, marble, \
             ceramic or fruit decor from physical numbers and a seed, and can attach it as a \
             Surface decor in the same request); \
             `library_connect`, `library_disconnect` and `library_rename` manage external read-only \
             libraries; `package_save`, `archive_export`, `archive_import` and `package_import` \
             move a whole library package; `upgrade` converts an older library schema; `preview` \
             traces one record to a PNG image block. Every write validates before touching a file, \
             keeps the old file byte for byte as a backup and returns the same JSON body the CLI \
             prints; `dry_run` validates and writes nothing. The assistant never edits \
             `library.json`, `libraries.json` or `textures/` directly. In plan mode use only the read actions \
             (`list`, `libraries`, `textures`, `read`, `preview`), never a mutating action or \
             workaround; prepare the plan and tell the person to switch the chat to Build (Ctrl+J). \
             To assign a material to a \
             node dispatch `node.material.set` with `command_run`, and after `create` or `edit` \
             reveal the written record with `ui_action` `show_material` using its returned `id` or \
             exact `name` (and optional `materials_tab`) so the person sees the row selected and \
             highlighted; never ask the person to open the window, switch tabs or click a row \
             manually. Read records back with `query` (`render_materials`) or this tool's \
             `read`/`list`. On this wire a length is \
             an integer count of micrometres (so `scale: 400` is 0.4 mm) and a colour channel is \
             linear RGB, 0 to 1.",
            object_schema::<MaterialRequest>(),
        ),
        Tool::new(
            TOOL_OPEN,
            "Open or focus a user-interface surface of the running window as view state: `materials` \
             opens the Render place's Materials window, `render` shows the active tab's Render place \
             and `settings` opens the Settings window. It changes no document data, moves no revision \
             and leaves no undo entry. A process with no window attached refuses it and says so: then \
             tell the person the surface's path in the interface instead.",
            object_schema::<OpenRequest>(),
        ),
        Tool::new(
            TOOL_ACTION,
            "Act on the running window's view state, mirroring what a person does by hand with no \
             document write, no revision move and no undo entry: `open` and `close` a surface \
             (`materials`, `render`, `settings`, `assistant`); `switch_tab` to the tab at `index` \
             (0-based, as `ui_inspect` lists them); `panel` shows, hides, folds or unfolds the \
             `scene` tree or `inspector`; `select` replaces the node selection with `nodes` (empty \
             clears); `find_in_tree` reveals and selects `node` and optionally filters by `text`; \
             `focus` and `type` act on `field` (`assistant_input` or `tree_filter`) and `type` \
             records the text the person sees filled in; `click` presses a named control \
             (`assistant_toggle`, `assistant_stop`, `find_in_tree`); `show_material` opens the \
             Materials window on `materials_tab` (`materials`, `textures` or `procedural`) and, \
             when `id` or exact `name` is given, unfolds its folder, selects the record and scrolls \
             its row into view with a visible highlight (a missing material is refused readably; \
             view state only, no library edit). After `materials` creates or edits a record, call \
             `show_material` yourself with that record's id or exact name and the tab; never ask \
             the person to open the window, switch tabs or click the row manually. The generalized \
             target actions `open_target`, `press`, `focus_target`, `type_target`, \
             `select_target`, `reveal` and `highlight` act on any stable id `ui_inspect` reports \
             across the editor header/ribbon/tree/inspector, the Materials window, Settings, the \
             Render place, the camera card, the assistant and dialogs; call `ui_inspect` first \
             (with `filter`/`kind`/`limit`) to find the control, field, tab, section, row or item \
             and then act on its id instead of asking the person to click, open or type. A \
             disabled, hidden or read-only command-backed control is refused with a readable \
             sentence; a command-backed control names its command id, so document changes keep \
             going through `command_run`. Existing action shapes are unchanged and every unknown \
             key is refused. Plan mode permits every view action: opening, navigating, focusing \
             and reading change no document, while every document-mutating command stays refused \
             by plan mode. Each action names itself in the status line and shows its target on \
             screen for a moment. A process with no window attached refuses it and says so.",
            object_schema::<UiRequest>(),
        ),
        Tool::new(
            TOOL_CALCULATE,
            "Evaluate arithmetic and unit math with the same calculator numeric fields use. Never \
             calculate dimensions, cutting layouts, areas, angles or percentages mentally: pass the \
             expression here. Supports + - * / ^, parentheses, unary minus, decimal comma, exponent \
             notation, postfix % (50% = 0.5), the functions sqrt/abs/min/max/floor/ceil/round/pow \
             and sin/cos/tan with an explicit angle (`sin(90 deg)`, `sin((pi/2) rad)`), the constant \
             pi, and units mm/cm/m, mm2/cm2/m2, deg/rad with explicit conversions (`1 m to cm`). \
             `expression` is one expression or a ;-separated list of expressions and assignments \
             (`a = 100; b = 2*a; b + 5`); `expressions` is a list evaluated in order sharing \
             variables; `variables` supplies named inputs (numbers or strings with units). The \
             answer carries the formatted result, every result, the remaining variables and one \
             readable step per statement. Errors name division by zero, non-finite results, \
             unknown functions/variables/units, mismatched units, bad arguments and the input/depth \
             limits; `lang` (`en` or `ru`) picks the refusal language. This tool writes nothing and \
             moves no revision.",
            object_schema::<CalculateRequest>(),
        ),
        Tool::new(
            TOOL_SESSIONS,
            "Read saved assistant chat sessions for local analysis: list, search, show or export one \
             session. The store is the local sidecar under the OS data directory; nothing is written, \
             no file is changed, no document revision or undo entry moves, and nothing is sent off the \
             machine. `list` and `search` return bounded summaries (at most 50), `show` returns metadata, \
             deterministic signals and a bounded transcript record page (at most 200 records), and \
             `export` returns JSONL or Markdown text (bounded; use the CLI `z3l assistant sessions export` \
             for very large sessions). Reasoning, tool calls and results, errors, notes, timestamps, model, \
             usage/cost, durations, project and revision binding are included; keys and secrets never are.",
            object_schema::<SessionsRequest>(),
        ),
        Tool::new(
            TOOL_BLUEPRINT_CHECK,
            "Validate a Furniture Blueprint (`z3l.furniture-blueprint/1`) before any CAD action. \
             Checks the typed schema (unknown keys refused), unique ids, statuses CONFIRMED/INFERRED/\
             UNKNOWN/ASSUMED/ASKED, no silent promotion of INFERRED, dimension chains closing within \
             0.5 mm, complete drawers (front + 2 sides + bottom + back), mezzanines with their own \
             bottom and top, fillers only CONFIRMED or ASKED, no parts in free space, registered Z3L \
             classes, blocking questions for unknowns and unclosed chains, and that every stated \
             part size fits its material's catalogue sheet (or the workshop fallback) in either turn \
             and that a cut list fits the sheets the catalogue stocks (`SHEET_FIT`, naming the parts \
             and the sheet). Schema failures name the field and its path (`SCHEMA_INVALID`). Returns \
             `{ok, issues}` where each issue is `{code, path, node_id, text}`. Read-only in Plan and \
             Build: writes no document field, moves no revision and leaves no undo entry.",
            object_schema::<BlueprintCheckRequest>(),
        ),
        Tool::new(
            TOOL_BLUEPRINT_VERIFY,
            "Compare a Furniture Blueprint with the actual document and return a PASS/FAIL/UNKNOWN \
             table and an overall `verdict`: the product envelope, node classes, the order package's \
             parts table (missing and extra parts), each Blueprint part's `at_mm` against world bounds, \
             stated sizes and thickness, sheet-fit and cut-list feasibility, panel diagnostics and \
             `inspect` findings. An empty `inspect` is never proof: a missing part, extra part or \
             wrong coordinate fails even when the inspector reports nothing, and only `verdict: PASS` \
             on the current scene allows declaring the build done. Pass an optional document `product` \
             id (or `product_id`); absent matches by name or the only product. Schema failures name \
             the field and path. Read-only in Plan and Build: writes nothing, moves no revision and \
             leaves no undo entry.",
            object_schema::<BlueprintVerifyRequest>(),
        ),
        Tool::new(
            TOOL_KNOWLEDGE,
            "Read the Furniture Knowledge Base by stable topic id: compact construction rules for \
             drawing semantics, product frames, panels, niches, carcass, shelves, fronts, drawers, \
             mezzanines, plinth, rails, back panels, materials, hardware, joints, workshop gaps, \
             real capabilities and verification gates. With no `topic` the answer is the bounded \
             index of topic ids, categories and summaries plus the on-demand render/material skills \
             (`skill.material-authoring`, `skill.material-library`, `skill.visual-render-check`, \
             `skill.scene-clean-materialize`). With `topic` the answer is one bounded card with \
             rules, class codes, command ids, guide keys, profile fields and source citations; an \
             unknown topic is refused readably with the known ids. Read-only in Plan and Build: it \
             takes no document, writes nothing, moves no revision and leaves no undo entry.",
            object_schema::<KnowledgeRequest>(),
        ),
    ]
}

/// The tool list an attached channel offers: the headless tools and the window's own report.
///
/// The list is built once per `tools/list`, and the names are the whole promise: a caller that reads
/// this list learns the same tools on either kind of window, with `ui_inspect` added for the one a
/// person is looking at.
pub fn attached_definitions() -> Vec<Tool> {
    let mut tools = headless_definitions();
    tools.push(Tool::new(
        TOOL_INSPECT,
        "Report the window a person is looking at: which scenes are open, which one is in front, its \
         path, whether it holds unsaved changes and its revision, the armed transform gesture, the \
         selected nodes, the sentence the status bar shows, the Materials window's state \
         (`materials`: `open`, active `tab` `materials`/`textures`/`procedural`, `selected` material \
         `{id, name}` and `visible_rows` each `{id, name, folder}` in drawing order), and a bounded \
         snapshot of registered UI targets (`targets`: id, label, kind, value, enabled, visible, \
         tooltip, rect and optional command). Filter the snapshot by `filter`, `kind`, \
         `include_hidden`, `cursor` and `limit` (1 to 200, default 100); the answer carries \
         `target_total`, `target_offset` and `target_truncated`. Targets cover the editor \
         (header, ribbon, scene tree, inspector cards), the Materials window (tabs, rows and the \
         selected material), Settings (sections and controls), the Render place (tabs, sections and \
         controls), the camera card, the assistant panel/field and confirmation dialogs, with each \
         target's `enabled`, `visible`, `value` and optional command-bound id so a caller can tell \
         what may be acted on now. Call this before dispatching: a command lands in the active \
         scene, and this says which one that is; call it before a generalized `ui_action` to read \
         the stable ids to open/press/focus/type/select/reveal/highlight instead of asking the \
         person. Call it after `ui_action` `show_material` to confirm the window opened, the tab \
         switched, the record is selected and its row is listed.",
        object_schema::<InspectRequest>(),
    ));
    tools
}

/// A user-interface surface of the running window that a view operation can open or focus (J36).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// The Render place's Materials window.
    Materials,
    /// The active tab's Render place.
    Render,
    /// The Settings window.
    Settings,
    /// The assistant panel.
    Assistant,
}

impl Surface {
    /// The wire word for the surface, the same on the channel and in the chat wire.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Materials => "materials",
            Self::Render => "render",
            Self::Settings => "settings",
            Self::Assistant => "assistant",
        }
    }

    /// Every surface, in the wire's order.
    pub const ALL: [Self; 4] = [Self::Materials, Self::Render, Self::Settings, Self::Assistant];
}

/// One tab of the Materials window a `show_material` action may select (U244).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MaterialsTab {
    /// The material records and their folders.
    Materials,
    /// The library's texture assets.
    Textures,
    /// The built-in and workspace procedural relief maps.
    Procedural,
}

impl MaterialsTab {
    /// The wire word for the tab.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Materials => "materials",
            Self::Textures => "textures",
            Self::Procedural => "procedural",
        }
    }
}

/// One of the window's two folding side panels (J37).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UiPanel {
    /// The scene tree on the left.
    Scene,
    /// The inspector card on the right.
    Inspector,
}

impl UiPanel {
    /// The wire word for the panel.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Scene => "scene",
            Self::Inspector => "inspector",
        }
    }
}

/// What a `panel` action asks of one side panel (J37).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UiPanelState {
    /// Show and unfold the panel.
    Show,
    /// Hide the panel.
    Hide,
    /// Fold the panel to its strip.
    Fold,
    /// Unfold the panel from its strip.
    Unfold,
}

impl UiPanelState {
    /// The wire word for the state.
    pub const fn word(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Hide => "hide",
            Self::Fold => "fold",
            Self::Unfold => "unfold",
        }
    }
}

/// One named field of the window the assistant may focus or type into (J37).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UiField {
    /// The assistant panel's message field.
    AssistantInput,
    /// The scene tree's search field.
    TreeFilter,
}

impl UiField {
    /// The wire word for the field.
    pub const fn word(self) -> &'static str {
        match self {
            Self::AssistantInput => "assistant_input",
            Self::TreeFilter => "tree_filter",
        }
    }
}

/// One named control of the window the assistant may press (J37).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UiControl {
    /// The header Assistant button and its key: show or hide the assistant panel.
    AssistantToggle,
    /// The assistant panel's Stop button: stop the turn in flight.
    AssistantStop,
    /// The tree's Find in tree button: reveal the selected node in the scene tree.
    FindInTree,
}

impl UiControl {
    /// The wire word for the control.
    pub const fn word(self) -> &'static str {
        match self {
            Self::AssistantToggle => "assistant_toggle",
            Self::AssistantStop => "assistant_stop",
            Self::FindInTree => "find_in_tree",
        }
    }
}

/// The arguments of `ui_action`: one view-state operation on the running window (J37).
///
/// Every variant is view state or a named control over it: none writes a document, moves a revision
/// or leaves an undo entry. The enum is internally tagged by `action`, so the action name and its
/// arguments are one flat JSON object as the person reads it in the interface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiRequest {
    /// Open or focus a surface; the same view operation as `ui_open`.
    Open {
        /// The surface to open or focus.
        surface: Surface,
    },
    /// Close a surface (the assistant panel, Settings, the Materials window or the Render place).
    Close {
        /// The surface to close.
        surface: Surface,
    },
    /// Switch to the tab at `index` (0-based, in `ui_inspect`'s tab order).
    SwitchTab {
        /// The tab's index in the window's tab row.
        index: usize,
    },
    /// Show, hide, fold or unfold one side panel.
    Panel {
        /// Which side panel.
        panel: UiPanel,
        /// What to do with it.
        state: UiPanelState,
    },
    /// Replace the viewport selection with `nodes`; an empty list clears it.
    Select {
        /// The node ids to select, oldest first; the last is primary.
        nodes: Vec<Id>,
    },
    /// Reveal one node in the scene tree, optionally narrowing the tree's search text.
    FindInTree {
        /// The node to select and reveal; the current primary when absent.
        #[serde(default)]
        node: Option<Id>,
        /// Search text to leave in the tree filter; clear when absent.
        #[serde(default)]
        text: Option<String>,
    },
    /// Give the keyboard focus to one named field of the window.
    Focus {
        /// The field to focus.
        field: UiField,
    },
    /// Fill a named field with `text` (after focusing it), showing the typed text as feedback.
    Type {
        /// The field to fill.
        field: UiField,
        /// The text the field now holds.
        text: String,
    },
    /// Press one named control of the window.
    Click {
        /// The control to press.
        control: UiControl,
    },
    /// Show the Materials window, switch its tab and optionally reveal and select one material.
    ShowMaterial {
        /// The material's stable id, when selecting by id.
        #[serde(default)]
        id: Option<u32>,
        /// The material's exact name, when selecting by name.
        #[serde(default)]
        name: Option<String>,
        /// The Materials window tab to show: `materials`, `textures` or `procedural`.
        #[serde(default)]
        materials_tab: Option<MaterialsTab>,
    },
    /// Open or focus the surface, panel, tab or section named by a registered target id (U245).
    OpenTarget {
        /// The stable target id, as `ui_inspect` reports it.
        id: String,
    },
    /// Press one registered view-state control by its target id (U245).
    Press {
        /// The stable target id of the control.
        id: String,
    },
    /// Give keyboard focus to one registered field by its target id (U245).
    FocusTarget {
        /// The stable target id of the field.
        id: String,
    },
    /// Fill one registered field by its target id (U245).
    TypeTarget {
        /// The stable target id of the field.
        id: String,
        /// The text the field now holds.
        text: String,
    },
    /// Select one registered row, tab or item by its target id (U245).
    SelectTarget {
        /// The stable target id of the row, tab or item.
        id: String,
    },
    /// Reveal and scroll one registered row or panel into view (U245).
    Reveal {
        /// The stable target id to reveal.
        id: String,
    },
    /// Highlight one registered target on screen with the transient assistant marker (U245).
    Highlight {
        /// The stable target id to highlight.
        id: String,
    },
}

/// The arguments of `ui_open`: the one surface to open or focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenRequest {
    /// The surface to open or focus: `materials` (the Render place's Materials window), `render`
    /// (the active tab's Render place) or `settings` (the Settings window). This is view state: it
    /// writes no document data, moves no revision and leaves no undo entry.
    pub surface: Surface,
}

/// The arguments of `ui_inspect`: an optional filter over the bounded target snapshot (U245).
///
/// An empty object asks for the default page of visible targets; every field is optional so an
/// existing client that sends `{}` keeps working.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectRequest {
    /// Substring matched without case against id, label, value and tooltip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// Keep one target kind: surface, panel, tab, section, control, field, row, item, dialog, popover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Include targets whose visible flag is false (default false).
    #[serde(default)]
    pub include_hidden: bool,
    /// Zero-based offset into the matching targets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u32>,
    /// Page size, 1 to 200 (default 100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The JSON Schema of one tool's arguments, as the object the protocol carries.
fn object_schema<T: JsonSchema>() -> Arc<JsonObject> {
    match schemars::schema_for!(T).to_value() {
        Value::Object(schema) => Arc::new(schema),
        // A struct's schema is an object by construction; a caller that reaches this arm would be
        // reading an empty schema, which the protocol allows and no test can construct.
        _ => Arc::new(JsonObject::new()),
    }
}

/// Reads a tool's arguments into the type its schema describes.
///
/// A malformed request is the caller's mistake and says so: the sentence names the tool and the
/// parser's own reading of the field, because the alternative is a command dispatched with
/// parameters nobody meant.
pub fn parse<T: DeserializeOwned>(tool: &str, arguments: Option<JsonObject>) -> Result<T, Answer> {
    let value = match arguments {
        Some(arguments) => Value::Object(arguments),
        None => Value::Object(JsonObject::new()),
    };
    serde_json::from_value(value)
        .map_err(|error| Answer::refused(format!("`{tool}` cannot read its arguments: {error}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn every_tool_publishes_a_schema_that_denies_a_key_it_does_not_read() {
        for tools in [headless_definitions(), attached_definitions()] {
            assert!(tools.len() >= 6, "the coarse tools");
            assert!(
                tools.iter().all(|tool| {
                    let schema = Value::Object((*tool.input_schema).clone());
                    schema.get("type").and_then(Value::as_str) == Some("object") || schema.get("oneOf").is_some()
                }),
                "every tool takes one object"
            );
            for tool in &tools {
                // A tool takes one object, or — `query` — one of the question objects the engine's
                // own enum describes. Either way every shape it accepts denies an unknown field, which
                // is the promise the parser keeps.
                let schema = Value::Object((*tool.input_schema).clone());
                let variants: Vec<&Value> = match schema.get("oneOf").and_then(Value::as_array) {
                    Some(variants) => variants.iter().collect(),
                    None => vec![&schema],
                };
                assert!(!variants.is_empty(), "{} describes no shape", tool.name);
                for shape in variants {
                    assert_eq!(shape.get("type").and_then(Value::as_str), Some("object"), "{}", tool.name);
                    assert_eq!(
                        shape.get("additionalProperties").and_then(Value::as_bool),
                        Some(false),
                        "{} refuses a key it does not read",
                        tool.name
                    );
                }
                assert!(
                    tool.description.as_ref().is_some_and(|text| !text.trim().is_empty()),
                    "{} says what it does",
                    tool.name
                );
            }
        }
        let headless = headless_definitions();
        let names: Vec<&str> = headless.iter().map(|tool| tool.name.as_ref()).collect();
        assert_eq!(
            names,
            vec![
                TOOL_LIST,
                TOOL_RUN,
                TOOL_BATCH,
                TOOL_UNDO,
                TOOL_QUERY,
                TOOL_FINDINGS,
                TOOL_PREVIEW,
                TOOL_CROP,
                TOOL_MATERIALS,
                TOOL_OPEN,
                TOOL_ACTION,
                TOOL_CALCULATE,
                TOOL_SESSIONS,
                TOOL_BLUEPRINT_CHECK,
                TOOL_BLUEPRINT_VERIFY,
                TOOL_KNOWLEDGE,
            ]
        );
        let offered = attached_definitions();
        let attached: Vec<&str> = offered.iter().map(|tool| tool.name.as_ref()).collect();
        assert_eq!(
            attached,
            vec![
                TOOL_LIST,
                TOOL_RUN,
                TOOL_BATCH,
                TOOL_UNDO,
                TOOL_QUERY,
                TOOL_FINDINGS,
                TOOL_PREVIEW,
                TOOL_CROP,
                TOOL_MATERIALS,
                TOOL_OPEN,
                TOOL_ACTION,
                TOOL_CALCULATE,
                TOOL_SESSIONS,
                TOOL_BLUEPRINT_CHECK,
                TOOL_BLUEPRINT_VERIFY,
                TOOL_KNOWLEDGE,
                TOOL_INSPECT,
            ],
            "an attached channel adds the window's own report to the same tools"
        );
    }

    #[test]
    fn the_calculate_tool_reads_numbers_strings_expressions_and_refuses_a_stray_key() {
        let arguments = serde_json::from_value::<JsonObject>(json!({
            "expression": "sqrt(9)",
            "variables": { "width": 1200, "depth": "600 mm" },
            "lang": "ru",
        }))
        .expect("an arguments object");
        let request: CalculateRequest = parse(TOOL_CALCULATE, Some(arguments)).expect("calculate parses");
        assert_eq!(request.expression.as_deref(), Some("sqrt(9)"));
        assert_eq!(request.variables.get("width").map(String::as_str), Some("1200"));
        assert_eq!(request.variables.get("depth").map(String::as_str), Some("600 mm"));
        assert_eq!(request.lang.as_deref(), Some("ru"));

        let stray = serde_json::from_value::<JsonObject>(json!({ "expression": "1+1", "nope": true }))
            .expect("an arguments object");
        assert!(parse::<CalculateRequest>(TOOL_CALCULATE, Some(stray)).is_err(), "an unknown key is refused");
    }

    #[test]
    fn the_open_tool_reads_its_three_surfaces_and_refuses_another() {
        let arguments =
            serde_json::from_value::<JsonObject>(json!({ "surface": "materials" })).expect("an arguments object");
        let request: OpenRequest = parse(TOOL_OPEN, Some(arguments)).expect("a surface parses");
        assert_eq!(request.surface, Surface::Materials);
        assert_eq!(Surface::Render.word(), "render");
        assert_eq!(Surface::Settings.word(), "settings");

        let arguments =
            serde_json::from_value::<JsonObject>(json!({ "surface": "library" })).expect("an arguments object");
        let refusal = parse::<OpenRequest>(TOOL_OPEN, Some(arguments)).expect_err("an unknown surface is refused");
        let sentence = refusal.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("library"), "the sentence names the value: {sentence}");
    }

    #[test]
    fn the_action_tool_reads_every_view_operation_and_refuses_an_unknown_one() {
        let parse_action = |value: Value| {
            let object: JsonObject = serde_json::from_value(value).expect("an arguments object");
            parse::<UiRequest>(TOOL_ACTION, Some(object))
        };
        assert_eq!(
            parse_action(json!({"action": "open", "surface": "assistant"})).expect("open"),
            UiRequest::Open { surface: Surface::Assistant }
        );
        assert_eq!(
            parse_action(json!({"action": "close", "surface": "settings"})).expect("close"),
            UiRequest::Close { surface: Surface::Settings }
        );
        assert_eq!(
            parse_action(json!({"action": "switch_tab", "index": 1})).expect("tab"),
            UiRequest::SwitchTab { index: 1 }
        );
        assert_eq!(
            parse_action(json!({"action": "panel", "panel": "scene", "state": "unfold"})).expect("panel"),
            UiRequest::Panel { panel: UiPanel::Scene, state: UiPanelState::Unfold }
        );
        assert_eq!(
            parse_action(json!({"action": "select", "nodes": [4, 5]})).expect("select"),
            UiRequest::Select { nodes: vec![Id::new(4).expect("id"), Id::new(5).expect("id")] }
        );
        assert_eq!(
            parse_action(json!({"action": "find_in_tree", "node": 4, "text": "front"})).expect("find"),
            UiRequest::FindInTree { node: Id::new(4), text: Some("front".to_owned()) }
        );
        assert_eq!(
            parse_action(json!({"action": "focus", "field": "assistant_input"})).expect("focus"),
            UiRequest::Focus { field: UiField::AssistantInput }
        );
        assert_eq!(
            parse_action(json!({"action": "type", "field": "tree_filter", "text": "front"})).expect("type"),
            UiRequest::Type { field: UiField::TreeFilter, text: "front".to_owned() }
        );
        assert_eq!(
            parse_action(json!({"action": "click", "control": "find_in_tree"})).expect("click"),
            UiRequest::Click { control: UiControl::FindInTree }
        );
        assert_eq!(
            parse_action(json!({"action": "show_material", "id": 17})).expect("show by id"),
            UiRequest::ShowMaterial { id: Some(17), name: None, materials_tab: None }
        );
        assert_eq!(
            parse_action(json!({"action": "show_material", "name": "Oak", "materials_tab": "textures"}))
                .expect("show by name and tab"),
            UiRequest::ShowMaterial {
                id: None,
                name: Some("Oak".to_owned()),
                materials_tab: Some(MaterialsTab::Textures),
            }
        );
        assert_eq!(
            parse_action(json!({"action": "show_material"})).expect("show a tab"),
            UiRequest::ShowMaterial { id: None, name: None, materials_tab: None }
        );
        assert_eq!(
            parse_action(json!({"action": "open_target", "id": "ui.surface.settings"})).expect("open target"),
            UiRequest::OpenTarget { id: "ui.surface.settings".to_owned() }
        );
        assert_eq!(
            parse_action(json!({"action": "press", "id": "ui.header.assistant"})).expect("press"),
            UiRequest::Press { id: "ui.header.assistant".to_owned() }
        );
        assert_eq!(
            parse_action(json!({"action": "focus_target", "id": "ui.assistant.field"})).expect("focus target"),
            UiRequest::FocusTarget { id: "ui.assistant.field".to_owned() }
        );
        assert_eq!(
            parse_action(json!({"action": "type_target", "id": "ui.panel.scene.filter", "text": "front"}))
                .expect("type target"),
            UiRequest::TypeTarget { id: "ui.panel.scene.filter".to_owned(), text: "front".to_owned() }
        );
        assert_eq!(
            parse_action(json!({"action": "select_target", "id": "ui.tree.node.4"})).expect("select target"),
            UiRequest::SelectTarget { id: "ui.tree.node.4".to_owned() }
        );
        assert_eq!(
            parse_action(json!({"action": "reveal", "id": "ui.tree.node.4"})).expect("reveal"),
            UiRequest::Reveal { id: "ui.tree.node.4".to_owned() }
        );
        assert_eq!(
            parse_action(json!({"action": "highlight", "id": "ui.header"})).expect("highlight"),
            UiRequest::Highlight { id: "ui.header".to_owned() }
        );
        let inspected = parse::<InspectRequest>(
            TOOL_INSPECT,
            Some(
                serde_json::from_value::<JsonObject>(json!({
                    "filter": "assistant",
                    "kind": "control",
                    "include_hidden": false,
                    "cursor": 0,
                    "limit": 20,
                }))
                .expect("an inspect object"),
            ),
        )
        .expect("the inspect request parses");
        assert_eq!(inspected.filter.as_deref(), Some("assistant"));
        assert_eq!(inspected.kind.as_deref(), Some("control"));
        assert_eq!(inspected.limit, Some(20));
        let refused = parse_action(json!({"action": "open", "surface": "materials", "extra": 1}))
            .expect_err("an unknown key is refused");
        let sentence = refused.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("extra"), "the sentence names the key: {sentence}");
        let unknown = parse_action(json!({"action": "teleport"})).expect_err("an unknown action is refused");
        assert!(unknown.failed());
    }

    #[test]
    fn the_action_and_inspect_descriptions_publish_show_material_and_its_state() {
        let headless = headless_definitions();
        let action = headless.iter().find(|tool| tool.name.as_ref() == TOOL_ACTION).expect("ui_action is offered");
        let action = action.description.as_deref().unwrap_or_default();
        for phrase in [
            "show_material",
            "materials_tab",
            "`id`",
            "`name`",
            "unfolds its folder",
            "selects the record",
            "visible highlight",
            "After `materials` creates or edits a record",
            "never ask the person to open the window",
            "unknown key is refused",
        ] {
            assert!(action.contains(phrase), "ui_action description names {phrase:?}: {action}");
        }
        let materials =
            headless.iter().find(|tool| tool.name.as_ref() == TOOL_MATERIALS).expect("materials is offered");
        let materials = materials.description.as_deref().unwrap_or_default();
        for phrase in ["show_material", "after `create` or `edit`", "never ask the person"] {
            assert!(materials.contains(phrase), "materials description names {phrase:?}: {materials}");
        }
        let attached = attached_definitions();
        let inspect = attached
            .iter()
            .find(|tool| tool.name.as_ref() == TOOL_INSPECT)
            .expect("ui_inspect is offered beside the window");
        let inspect = inspect.description.as_deref().unwrap_or_default();
        for phrase in [
            "`materials`",
            "`open`",
            "`tab`",
            "`materials`/`textures`/`procedural`",
            "`selected`",
            "`visible_rows`",
            "Call it after `ui_action` `show_material`",
        ] {
            assert!(inspect.contains(phrase), "ui_inspect description names {phrase:?}: {inspect}");
        }
    }

    #[test]
    fn show_material_round_trips_and_old_actions_stay_backward_compatible() {
        // J43: all three selectors are optional, so an old or bare action keeps parsing while a
        // misspelt or newer key is still refused under deny_unknown_fields.
        let request = UiRequest::ShowMaterial {
            id: Some(17),
            name: Some("Procedural Oak Demo".to_owned()),
            materials_tab: Some(MaterialsTab::Procedural),
        };
        let written = serde_json::to_value(&request).expect("show_material serialises");
        assert_eq!(
            written,
            json!({
                "action": "show_material",
                "id": 17,
                "name": "Procedural Oak Demo",
                "materials_tab": "procedural",
            }),
            "the wire shape stays flat and uses the documented field names"
        );
        let read: UiRequest = serde_json::from_value(written).expect("show_material reads back");
        assert_eq!(read, request, "the action round-trips unchanged");
        for (value, expected) in [
            (json!({"action": "show_material"}), UiRequest::ShowMaterial { id: None, name: None, materials_tab: None }),
            (
                json!({"action": "show_material", "id": 17}),
                UiRequest::ShowMaterial { id: Some(17), name: None, materials_tab: None },
            ),
            (
                json!({"action": "show_material", "name": "Oak"}),
                UiRequest::ShowMaterial { id: None, name: Some("Oak".to_owned()), materials_tab: None },
            ),
            (
                json!({"action": "show_material", "materials_tab": "textures"}),
                UiRequest::ShowMaterial { id: None, name: None, materials_tab: Some(MaterialsTab::Textures) },
            ),
            (
                json!({"action": "show_material", "materials_tab": "materials"}),
                UiRequest::ShowMaterial { id: None, name: None, materials_tab: Some(MaterialsTab::Materials) },
            ),
        ] {
            let parsed: UiRequest = serde_json::from_value(value).expect("an optional show_material shape parses");
            assert_eq!(parsed, expected);
        }
        let unknown_key = serde_json::from_value::<UiRequest>(json!({
            "action": "show_material", "id": 17, "unknown": true
        }))
        .expect_err("an unknown show_material key is refused");
        assert!(unknown_key.to_string().contains("unknown"), "{unknown_key}");
        let unknown_tab = serde_json::from_value::<UiRequest>(json!({
            "action": "show_material", "materials_tab": "lighting"
        }))
        .expect_err("an unknown tab is refused");
        assert!(unknown_tab.to_string().contains("lighting"), "{unknown_tab}");

        // Every old action keeps its previous flat shape and still refuses an extra key.
        let old_actions = [
            json!({"action": "open", "surface": "materials"}),
            json!({"action": "close", "surface": "assistant"}),
            json!({"action": "switch_tab", "index": 1}),
            json!({"action": "panel", "panel": "scene", "state": "fold"}),
            json!({"action": "select", "nodes": [4]}),
            json!({"action": "find_in_tree", "node": 4, "text": "Front"}),
            json!({"action": "focus", "field": "assistant_input"}),
            json!({"action": "type", "field": "tree_filter", "text": "Oak"}),
            json!({"action": "click", "control": "assistant_stop"}),
        ];
        for old in old_actions {
            let parsed: UiRequest = serde_json::from_value(old.clone()).expect("an old action parses");
            let mut with_extra = old;
            with_extra["future_field"] = json!(true);
            assert!(
                serde_json::from_value::<UiRequest>(with_extra).is_err(),
                "an old action refuses an unknown key: {parsed:?}"
            );
        }
    }

    #[test]
    fn the_ui_action_schema_lists_show_material_as_optional_fields() {
        let schema = serde_json::to_value(schemars::schema_for!(UiRequest)).expect("the schema is JSON");
        let variants = schema.get("oneOf").and_then(Value::as_array).expect("the action variants");
        let show = variants
            .iter()
            .find(|variant| {
                let action = &variant["properties"]["action"];
                action.get("const").and_then(Value::as_str) == Some("show_material")
                    || action
                        .get("enum")
                        .and_then(Value::as_array)
                        .is_some_and(|values| values == &[json!("show_material")])
            })
            .expect("the schema publishes show_material");
        let properties = show["properties"].as_object().expect("the variant properties");
        let mut keys: Vec<&str> = properties.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["action", "id", "materials_tab", "name"], "flat keys only: {keys:?}");
        assert_eq!(show["additionalProperties"], json!(false), "unknown keys stay refused: {show}");
        let required: Vec<&str> = show["required"]
            .as_array()
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        assert_eq!(required, vec!["action"], "only the action tag is required: {show}");
        let tab_schema = serde_json::to_string(&properties["materials_tab"]).expect("the tab schema");
        for word in ["materials", "textures", "procedural"] {
            assert!(tab_schema.contains(word), "the tab enum names {word}: {tab_schema}");
        }
    }

    #[test]
    fn the_generalized_target_actions_round_trip_and_publish_a_flat_schema() {
        let schema = serde_json::to_value(schemars::schema_for!(UiRequest)).expect("the schema is JSON");
        let variants = schema.get("oneOf").and_then(Value::as_array).expect("the action variants");
        let action_words: Vec<&str> = variants
            .iter()
            .flat_map(|variant| {
                let action = &variant["properties"]["action"];
                if let Some(word) = action.get("const").and_then(Value::as_str) {
                    vec![word]
                } else {
                    action
                        .get("enum")
                        .and_then(Value::as_array)
                        .map(|values| values.iter().filter_map(Value::as_str).collect())
                        .unwrap_or_default()
                }
            })
            .collect();
        for word in ["open_target", "press", "focus_target", "type_target", "select_target", "reveal", "highlight"] {
            assert!(action_words.contains(&word), "the schema publishes {word}: {action_words:?}");
        }
        let cases = [
            json!({"action": "open_target", "id": "ui.surface.settings"}),
            json!({"action": "press", "id": "ui.settings.done"}),
            json!({"action": "focus_target", "id": "ui.assistant.field"}),
            json!({"action": "type_target", "id": "ui.assistant.field", "text": "make a shelf"}),
            json!({"action": "select_target", "id": "ui.settings.section.scene"}),
            json!({"action": "reveal", "id": "ui.tree.node.4"}),
            json!({"action": "highlight", "id": "ui.header"}),
        ];
        for case in cases {
            let request: UiRequest = serde_json::from_value(case.clone()).expect("the action parses");
            let written = serde_json::to_value(&request).expect("the action serialises");
            assert_eq!(written, case, "the action round-trips as its flat wire shape");
        }
        let inspect = serde_json::to_value(schemars::schema_for!(InspectRequest)).expect("inspect schema");
        assert_eq!(inspect["additionalProperties"], json!(false), "an unknown inspect key is refused: {inspect}");
        let properties = inspect["properties"].as_object().expect("inspect properties");
        let mut keys: Vec<&str> = properties.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["cursor", "filter", "include_hidden", "kind", "limit"],
            "inspect publishes its bounded filter fields: {keys:?}"
        );
        let required = inspect.get("required").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
        assert_eq!(required, 0, "every inspect field is optional so `{{}}` keeps working: {inspect}");
    }

    #[test]
    fn the_action_and_inspect_descriptions_teach_the_registry_controls_and_limits() {
        let headless = headless_definitions();
        let action = headless.iter().find(|tool| tool.name.as_ref() == TOOL_ACTION).expect("ui_action offered");
        let action = action.description.as_deref().unwrap_or_default();
        for phrase in [
            "open_target",
            "press",
            "focus_target",
            "type_target",
            "select_target",
            "reveal",
            "highlight",
            "ui_inspect",
            "filter",
            "kind",
            "limit",
            "disabled",
            "hidden",
            "read-only",
            "command-backed",
            "instead of asking the person",
        ] {
            assert!(action.contains(phrase), "ui_action description names {phrase:?}: {action}");
        }
        let attached = attached_definitions();
        let inspect = attached.iter().find(|tool| tool.name.as_ref() == TOOL_INSPECT).expect("ui_inspect offered");
        let inspect = inspect.description.as_deref().unwrap_or_default();
        for phrase in [
            "Materials window",
            "Settings",
            "Render place",
            "camera card",
            "assistant panel/field",
            "confirmation dialogs",
            "enabled",
            "visible",
            "open/press/focus/type/select/reveal/highlight",
        ] {
            assert!(inspect.contains(phrase), "ui_inspect description names {phrase:?}: {inspect}");
        }
    }

    #[test]
    fn the_query_tool_reads_the_nodes_filter_and_refuses_an_unknown_key() {
        let arguments = serde_json::from_value::<JsonObject>(json!({
            "kind": "nodes",
            "filter": {"kind": "object", "geometry": "asset", "missing_material": true, "limit": 25},
        }))
        .expect("an arguments object");
        let query: Query = parse(TOOL_QUERY, Some(arguments)).expect("the nodes filter parses");
        assert_eq!(query.name(), "nodes");
        assert!(
            matches!(query, Query::Nodes { filter } if filter.limit == Some(25) && filter.geometry.is_some()),
            "the filter keeps its typed fields"
        );

        let arguments = serde_json::from_value::<JsonObject>(json!({
            "kind": "nodes",
            "filter": {"colour": "red"},
        }))
        .expect("an arguments object");
        let refusal = parse::<Query>(TOOL_QUERY, Some(arguments)).expect_err("an unknown filter key is refused");
        let sentence = refusal.body()["error"].as_str().unwrap_or_default();
        assert!(sentence.contains("colour"), "the sentence names the key: {sentence}");
        assert!(sentence.contains("missing_material"), "and lists the filter keys: {sentence}");

        let schema = serde_json::to_string(&schemars::schema_for!(Query)).expect("the schema is JSON");
        assert!(schema.contains("\"nodes\""), "the query tool publishes the nodes question: {schema}");
    }

    #[test]
    fn params_sent_as_json_inside_a_string_are_read_as_the_object_they_encode() {
        // A model writing arguments by hand nests one string too deep: `"{\"node\": 2}"` where the
        // schema says object. The data is right and only the envelope is wrong, so the string is
        // parsed here instead of reaching the command as a string it cannot read (J28).
        let arguments = serde_json::from_value::<JsonObject>(json!({
            "steps": [{
                "command": "node.rename",
                "params": "{\"node\": 2, \"name\": \"Left\"}",
            }],
        }))
        .expect("an arguments object");
        let batch: BatchRequest = parse(TOOL_BATCH, Some(arguments)).expect("a string params parses");
        assert_eq!(batch.steps[0].params, json!({"node": 2, "name": "Left"}));

        let arguments = serde_json::from_value::<JsonObject>(json!({
            "command": "node.rename",
            "params": "{\"node\": 2, \"name\": \"Left\"}",
        }))
        .expect("an arguments object");
        let run: RunRequest = parse(TOOL_RUN, Some(arguments)).expect("a run reads the same way");
        assert_eq!(run.params, json!({"node": 2, "name": "Left"}));
    }

    #[test]
    fn a_params_that_is_not_one_object_is_refused_with_the_field_and_the_shape_to_send() {
        // J16: the command's parser answers "invalid type: string …, expected struct …" — a Rust
        // type a caller cannot see and no word about the field. The envelope states its own rule.
        for params in [json!("not json"), json!("[]"), json!([1, 2]), json!(7), json!(true), Value::Null] {
            let arguments = serde_json::from_value::<JsonObject>(json!({
                "command": "node.rename",
                "params": params,
            }))
            .expect("an arguments object");
            let refusal = parse::<RunRequest>(TOOL_RUN, Some(arguments)).expect_err("a non-object is refused");
            let sentence = refusal.body().get("error").and_then(Value::as_str).expect("a sentence");
            assert!(sentence.contains("`params`"), "the sentence names the field: {sentence}");
            assert!(sentence.contains("one JSON object"), "and the shape to send: {sentence}");
            assert!(sentence.contains("`command_list`"), "and where the command's own schema is read: {sentence}");
            assert!(refusal.failed());
        }
    }

    #[test]
    fn tool_descriptions_require_checking_the_mode_and_forbid_edits_in_plan() {
        // J50: the headless tool descriptions carry the same rule as the chat system prompt.
        let tools = headless_definitions();
        let description = |name: &str| {
            tools
                .iter()
                .find(|tool| tool.name.as_ref() == name)
                .and_then(|tool| tool.description.as_deref())
                .unwrap_or_default()
                .to_owned()
        };
        let list = description(TOOL_LIST);
        for phrase in ["`mode` and, in plan mode, `mode_note`", "first step of a turn", "assistant panel (Ctrl+J)"] {
            assert!(list.contains(phrase), "command_list description names {phrase:?}: {list}");
        }
        let batch = description(TOOL_BATCH);
        for phrase in [
            "In plan mode never call this tool to attempt a change",
            "never try to work around the refusal",
            "switch the chat to Build in the assistant panel (Ctrl+J)",
        ] {
            assert!(batch.contains(phrase), "command_batch description names {phrase:?}: {batch}");
        }
        let undo = description(TOOL_UNDO);
        for phrase in ["In plan mode never call this tool", "switch to Build instead"] {
            assert!(undo.contains(phrase), "undo description names {phrase:?}: {undo}");
        }
        let materials = description(TOOL_MATERIALS);
        for phrase in ["In plan mode use only the read actions", "switch the chat to Build (Ctrl+J)"] {
            assert!(materials.contains(phrase), "materials description names {phrase:?}: {materials}");
        }
    }

    #[test]
    fn the_schema_says_params_is_the_object_a_command_describes() {
        // A free-form `params` left the caller to guess that one string too deep was the mistake
        // (J16): the schema states the shape, and the description says where the keys are named.
        for tool in headless_definitions() {
            let schema = Value::Object((*tool.input_schema).clone());
            let params = match tool.name.as_ref() {
                TOOL_RUN => schema.pointer("/properties/params").cloned(),
                TOOL_BATCH => schema.pointer("/$defs/StepRequest/properties/params").cloned(),
                _ => None,
            };
            let Some(params) = params else {
                continue;
            };
            assert_eq!(params.get("type").and_then(Value::as_str), Some("object"), "{}: {params}", tool.name);
            let description = params.get("description").and_then(Value::as_str).unwrap_or_default();
            assert!(description.contains("`command_list`"), "{}: {description}", tool.name);
            assert!(description.contains("object"), "{}: {description}", tool.name);
        }
    }

    #[test]
    fn a_run_names_the_size_of_the_picture_it_asks_for() {
        let asked =
            serde_json::from_value::<JsonObject>(json!({ "width": 320, "height": 200 })).expect("an arguments object");
        let asked: PreviewRequest = parse(TOOL_PREVIEW, Some(asked)).expect("both sides parse");
        assert_eq!((asked.width, asked.height), (320, 200));
        let default = parse::<PreviewRequest>(TOOL_PREVIEW, None).expect("a call that names no size parses");
        assert_eq!((default.width, default.height), (640, 480), "a preview has a default shape");
        let misspelt = serde_json::from_value::<JsonObject>(json!({ "widht": 320 })).expect("an arguments object");
        parse::<PreviewRequest>(TOOL_PREVIEW, Some(misspelt))
            .expect_err("a misspelt side is refused instead of ignored");

        // The diagnostic selectors parse as ids, and an absent selector keeps the default picture.
        let narrowed =
            serde_json::from_value::<JsonObject>(json!({ "only": 7, "hide": [11, 12] })).expect("an arguments object");
        let narrowed: PreviewRequest = parse(TOOL_PREVIEW, Some(narrowed)).expect("the selector parses");
        assert_eq!(
            narrowed.selection(),
            engine::FrameSelection {
                only: Some(Id::new(7).expect("id")),
                hide: vec![Id::new(11).expect("id"), Id::new(12).expect("id")]
            }
        );
        assert!(default.selection().is_empty(), "a call with no selector draws the full scene");
    }

    #[test]
    fn a_step_names_what_it_creates_and_a_later_step_refers_to_the_name() {
        let arguments: JsonObject = serde_json::from_value(json!({
            "steps": [
                {"command": "panel.create", "as": "side", "params": {"parent": 2}},
                {"command": "panel.edge_banding.set", "params": {"panel": {"$ref": "side"}}},
            ]
        }))
        .expect("an object of arguments");
        let request: BatchRequest = parse(TOOL_BATCH, Some(arguments)).expect("two steps");
        assert_eq!(request.steps.first().and_then(|step| step.name.as_deref()), Some("side"));
        assert_eq!(request.steps.get(1).and_then(|step| step.name.as_deref()), None);
        assert_eq!(
            request.steps.get(1).map(|step| step.params.clone()),
            Some(json!({"panel": {"$ref": "side"}})),
            "a reference is a value of the parameters, and the tool hands it on untouched"
        );
    }

    #[test]
    fn a_step_without_parameters_carries_an_empty_object() {
        let arguments: JsonObject =
            serde_json::from_value(json!({"steps": [{"command": "node.rename"}]})).expect("an object of arguments");
        let request: BatchRequest = parse(TOOL_BATCH, Some(arguments)).expect("the step names a command");
        let step = request.steps.first().expect("one step");
        assert_eq!(step.command, "node.rename");
        assert_eq!(step.params, json!({}), "an omitted `params` is an empty object, not null");
        assert!(request.atomic, "a batch is all or nothing unless the caller says otherwise");
        assert!(!request.dry_run);
    }

    #[test]
    fn a_key_the_tool_does_not_read_is_refused_with_its_name() {
        let arguments: JsonObject =
            serde_json::from_value(json!({"command": "node.rename", "param": {}})).expect("an object of arguments");
        let refusal = parse::<RunRequest>(TOOL_RUN, Some(arguments)).expect_err("`param` is not a key of a run");
        let message = refusal.body().get("error").and_then(Value::as_str).expect("a sentence");
        assert!(message.starts_with("`command_run` cannot read its arguments:"), "{message}");
        assert!(message.contains("param"), "the sentence names the key: {message}");
        assert!(refusal.failed());
    }

    #[test]
    fn a_run_is_a_batch_of_one_step() {
        let product = Id::new(2);
        let request = RunRequest {
            command: "node.rename".to_owned(),
            params: json!({"node": 1}),
            product,
            dry_run: true,
            save: true,
        };
        let batch = request.batch();
        assert_eq!(batch.steps.len(), 1);
        assert_eq!(batch.steps.first().map(|step| step.command.as_str()), Some("node.rename"));
        assert!(batch.atomic, "one step is whole by definition");
        assert!(batch.dry_run, "the run's own flag travels with it");
        assert!(batch.save, "and so does the save it asked for");
        assert_eq!(batch.product, product, "the product the run named travels with it");
    }
}
